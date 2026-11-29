pub mod art;
pub mod cider;
pub mod mpris;
mod state;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use image::RgbaImage;
use tokio::sync::{Notify, mpsc, watch};
use zbus::Connection;

pub use state::*;

const ART_CACHE: usize = 32;

#[derive(Clone, Debug)]
pub struct Config {
    pub cider_url: Option<String>,
    pub cider_token: Option<String>,
    pub cider_poll: Duration,
    pub cider_storefront: String,
    pub ignore_players: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            cider_url: Some(cider::DEFAULT_URL.to_owned()),
            cider_token: None,
            cider_poll: Duration::from_secs(1),
            cider_storefront: "us".to_owned(),
            ignore_players: vec!["playerctld".to_owned()],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    SeekTo(Duration),
    SeekBy(f64),
    SetVolume(f64),
    ToggleShuffle,
    CycleRepeat,
    Rate(Rating),
    AddToLibrary,
    Pin(Option<PlayerId>),
    CyclePlayer,
}

#[derive(Clone)]
pub struct Media {
    state: watch::Receiver<State>,
    cmd: mpsc::Sender<Command>,
}

impl Media {
    pub async fn spawn(cfg: Config) -> anyhow::Result<Self> {
        let conn = match Connection::session().await {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!("media: no session bus, mpris disabled: {e}");
                None
            }
        };
        let (mpris_tx, mpris_rx) = mpsc::channel(64);
        if let Some(conn) = conn.clone() {
            let ignore = cfg.ignore_players;
            tokio::spawn(async move {
                if let Err(e) = mpris::watch(conn, mpris_tx, ignore).await {
                    tracing::warn!("media: mpris watcher stopped: {e}");
                }
            });
        }

        let poke = Arc::new(Notify::new());
        let (cider_tx, cider_rx) = mpsc::channel(4);
        let cider = cfg
            .cider_url
            .map(|url| cider::Client::new(url, cfg.cider_token));
        if let Some(client) = cider.clone() {
            tokio::spawn(cider::poll(
                client,
                cfg.cider_poll,
                cfg.cider_storefront.clone(),
                poke.clone(),
                cider_tx,
            ));
        }

        let (state_tx, state_rx) = watch::channel(State::default());
        let (cmd_tx, cmd_rx) = mpsc::channel(16);
        let (art_tx, art_rx) = mpsc::channel(8);
        let core = Core {
            conn,
            cider,
            poke,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()?,
            epoch: Instant::now(),
            players: BTreeMap::new(),
            cider_snap: None,
            pinned: None,
            art: HashMap::new(),
            art_pending: HashSet::new(),
            art_tx,
            state: state_tx,
        };
        tokio::spawn(core.run(mpris_rx, cider_rx, cmd_rx, art_rx));
        Ok(Self {
            state: state_rx,
            cmd: cmd_tx,
        })
    }

    pub fn subscribe(&self) -> watch::Receiver<State> {
        self.state.clone()
    }

    pub fn state(&self) -> State {
        self.state.borrow().clone()
    }

    pub async fn send(&self, c: Command) -> anyhow::Result<()> {
        self.cmd.send(c).await.context("media core stopped")
    }
}

struct Entry {
    player: mpris::Player,
    position: Position,
    last_active: Instant,
}

struct CiderEntry {
    snap: cider::Snapshot,
    position: Position,
    last_active: Instant,
}

struct Core {
    conn: Option<Connection>,
    cider: Option<cider::Client>,
    poke: Arc<Notify>,
    http: reqwest::Client,
    epoch: Instant,
    players: BTreeMap<String, Entry>,
    cider_snap: Option<CiderEntry>,
    pinned: Option<PlayerId>,
    art: HashMap<String, Arc<RgbaImage>>,
    art_pending: HashSet<String>,
    art_tx: mpsc::Sender<(String, Option<Arc<RgbaImage>>)>,
    state: watch::Sender<State>,
}

pub fn is_cider(name: &str, identity: &str) -> bool {
    name.to_lowercase().contains("cider") || identity.to_lowercase().contains("cider")
}

impl Core {
    async fn run(
        mut self,
        mut mpris_rx: mpsc::Receiver<mpris::Event>,
        mut cider_rx: mpsc::Receiver<Option<cider::Snapshot>>,
        mut cmd_rx: mpsc::Receiver<Command>,
        mut art_rx: mpsc::Receiver<(String, Option<Arc<RgbaImage>>)>,
    ) {
        loop {
            tokio::select! {
                Some(e) = mpris_rx.recv() => self.on_mpris(e),
                Some(s) = cider_rx.recv() => self.on_cider(s),
                Some((url, img)) = art_rx.recv() => {
                    self.art_pending.remove(&url);
                    if let Some(img) = img {
                        if self.art.len() >= ART_CACHE {
                            self.art.clear();
                        }
                        self.art.insert(url, img);
                    }
                }
                Some(c) = cmd_rx.recv() => {
                    self.command(c).await;
                    continue;
                }
                else => return,
            }
            self.publish();
        }
    }

    fn on_mpris(&mut self, e: mpris::Event) {
        match e {
            mpris::Event::Upsert { name, player } => {
                let playing = player.status == Status::Playing;
                let old = self.players.get(&name);
                let same_track = old.is_some_and(|o| {
                    o.player.track.id == player.track.id && o.player.track.title == player.track.title
                });
                let position = smooth_position(
                    old.map(|o| &o.position),
                    Position::new(player.position, player.rate, playing),
                    same_track,
                );
                let last_active = match self.players.get(&name) {
                    Some(old) if old.player.status == Status::Playing || !playing => {
                        old.last_active
                    }
                    _ if playing => Instant::now(),
                    _ => self.epoch,
                };
                self.players.insert(
                    name,
                    Entry {
                        player,
                        position,
                        last_active,
                    },
                );
            }
            mpris::Event::Seeked { name, position } => {
                if let Some(e) = self.players.get_mut(&name) {
                    e.position = Position::new(
                        position,
                        e.player.rate,
                        e.player.status == Status::Playing,
                    );
                }
            }
            mpris::Event::Removed { name } => {
                self.players.remove(&name);
            }
        }
    }

    fn on_cider(&mut self, snap: Option<cider::Snapshot>) {
        self.cider_snap = snap.map(|snap| {
            let last_active = match &self.cider_snap {
                Some(old) if old.snap.playing || !snap.playing => old.last_active,
                _ if snap.playing => Instant::now(),
                _ => self.epoch,
            };
            let old = self.cider_snap.as_ref();
            let same_track = old.is_some_and(|o| o.snap.track.id == snap.track.id);
            CiderEntry {
                position: smooth_position(
                    old.map(|o| &o.position),
                    Position::new(snap.position, 1.0, snap.playing),
                    same_track,
                ),
                snap,
                last_active,
            }
        });
    }

    fn cider_has_mpris(&self) -> bool {
        self.players
            .iter()
            .any(|(n, e)| is_cider(n, &e.player.identity))
    }

    fn candidates(&self) -> Vec<Candidate> {
        let mut c: Vec<Candidate> = self
            .players
            .iter()
            .map(|(name, e)| Candidate {
                id: PlayerId::Mpris(name.clone()),
                status: e.player.status,
                last_active: e.last_active,
            })
            .collect();
        if let Some(ce) = &self.cider_snap
            && !self.cider_has_mpris()
        {
            c.push(Candidate {
                id: PlayerId::CiderRpc,
                status: if ce.snap.playing {
                    Status::Playing
                } else {
                    Status::Paused
                },
                last_active: ce.last_active,
            });
        }
        c
    }

    fn now_playing(&self, id: &PlayerId) -> Option<NowPlaying> {
        let extras = self.cider_snap.as_ref().map(|c| c.snap.extras.clone());
        match id {
            PlayerId::Mpris(name) => {
                let e = self.players.get(name)?;
                let p = &e.player;
                let cider = is_cider(name, &p.identity);
                let mut track = p.track.clone();
                if cider && let Some(c) = &self.cider_snap {
                    if track.art_url.is_none() {
                        track.art_url = c.snap.track.art_url.clone();
                    }
                    if track.length.is_none() {
                        track.length = c.snap.track.length;
                    }
                }
                Some(NowPlaying {
                    player: id.clone(),
                    identity: if p.identity.is_empty() {
                        id.to_string()
                    } else {
                        p.identity.clone()
                    },
                    status: p.status,
                    track,
                    art: None,
                    position: e.position,
                    shuffle: p.shuffle,
                    repeat: p.repeat,
                    volume: p.volume,
                    caps: p.caps,
                    cider: if cider { extras } else { None },
                })
            }
            PlayerId::CiderRpc => {
                let c = self.cider_snap.as_ref()?;
                Some(NowPlaying {
                    player: id.clone(),
                    identity: "Cider".to_owned(),
                    status: if c.snap.playing {
                        Status::Playing
                    } else {
                        Status::Paused
                    },
                    track: c.snap.track.clone(),
                    art: None,
                    position: c.position,
                    shuffle: c.snap.shuffle,
                    repeat: c.snap.repeat,
                    volume: c.snap.volume,
                    caps: Caps {
                        play: true,
                        pause: true,
                        next: true,
                        previous: true,
                        seek: true,
                        control: true,
                    },
                    cider: extras,
                })
            }
        }
    }

    fn publish(&mut self) {
        let cands = self.candidates();
        let mut active = pick(&cands, self.pinned.as_ref()).and_then(|id| self.now_playing(&id));
        if let Some(np) = &mut active
            && let Some(url) = np.track.art_url.clone()
        {
            match self.art.get(&url) {
                Some(image) => {
                    np.art = Some(Art {
                        url,
                        image: image.clone(),
                    })
                }
                None if self.art_pending.insert(url.clone()) => {
                    let http = self.http.clone();
                    let tx = self.art_tx.clone();
                    tokio::spawn(async move {
                        let img = match art::load(&http, &url).await {
                            Ok(img) => Some(img),
                            Err(e) => {
                                tracing::debug!("media: art {url} failed: {e}");
                                None
                            }
                        };
                        let _ = tx.send((url, img)).await;
                    });
                }
                None => {}
            }
        }
        let players = cands
            .iter()
            .map(|c| {
                let name = match &c.id {
                    PlayerId::Mpris(n) => self
                        .players
                        .get(n)
                        .map(|e| e.player.identity.clone())
                        .filter(|i| !i.is_empty())
                        .unwrap_or_else(|| c.id.to_string()),
                    PlayerId::CiderRpc => "Cider".to_owned(),
                };
                (c.id.clone(), name)
            })
            .collect();
        let new = State { active, players };
        self.state.send_if_modified(|s| {
            if *s == new {
                false
            } else {
                *s = new;
                true
            }
        });
    }

    async fn command(&mut self, c: Command) {
        let active = self.state.borrow().active.clone();
        match c {
            Command::Pin(p) => {
                self.pinned = p;
                self.publish();
                return;
            }
            Command::CyclePlayer => {
                let players = self.state.borrow().players.clone();
                let cur = active.as_ref().map(|a| &a.player);
                let idx = players.iter().position(|(id, _)| Some(id) == cur);
                self.pinned = match idx {
                    Some(i) => players.get((i + 1) % players.len()).map(|p| p.0.clone()),
                    None => players.first().map(|p| p.0.clone()),
                };
                self.publish();
                return;
            }
            _ => {}
        }
        let Some(np) = active else { return };
        let c = match c {
            Command::SeekBy(secs) => {
                let cur = np.position().as_secs_f64();
                Command::SeekTo(Duration::from_secs_f64((cur + secs).max(0.0)))
            }
            c => c,
        };
        let res = match &np.player {
            PlayerId::Mpris(name) if !matches!(c, Command::Rate(_) | Command::AddToLibrary) => {
                self.mpris_command(name, &np, &c).await
            }
            _ => self.cider_command(&np, &c).await,
        };
        if let Err(e) = res {
            tracing::warn!("media: {c:?} failed: {e}");
        }
        self.poke.notify_one();
    }

    async fn mpris_command(&self, name: &str, np: &NowPlaying, c: &Command) -> anyhow::Result<()> {
        let conn = self.conn.as_ref().context("no session bus")?;
        let p = mpris::proxy(conn, name).await?;
        match c {
            Command::PlayPause => p.play_pause().await?,
            Command::Next => p.next().await?,
            Command::Previous => p.previous().await?,
            Command::SeekTo(t) => {
                mpris::seek_to(&p, np.track.id.as_deref(), np.position(), *t).await?
            }
            Command::SetVolume(v) => p.set_volume(v.clamp(0.0, 1.0)).await?,
            Command::ToggleShuffle => p.set_shuffle(!np.shuffle.unwrap_or(false)).await?,
            Command::CycleRepeat => {
                p.set_loop_status(np.repeat.unwrap_or(Repeat::Off).next().to_mpris())
                    .await?
            }
            c => bail!("{c:?} isn't an mpris command"),
        }
        Ok(())
    }

    async fn cider_command(&self, np: &NowPlaying, c: &Command) -> anyhow::Result<()> {
        if np.cider.is_none() {
            bail!("{c:?} needs cider, and {} isn't cider", np.identity);
        }
        let client = self.cider.as_ref().context("cider rpc disabled")?;
        match c {
            Command::PlayPause => client.play_pause().await,
            Command::Next => client.next().await,
            Command::Previous => client.previous().await,
            Command::SeekTo(t) => client.seek(*t).await,
            Command::SetVolume(v) => client.set_volume(*v).await,
            Command::ToggleShuffle => client.toggle_shuffle().await,
            Command::CycleRepeat => client.toggle_repeat().await,
            Command::Rate(r) => client.set_rating(r.to_cider()).await,
            Command::AddToLibrary => client.add_to_library().await,
            c => bail!("{c:?} isn't a cider command"),
        }
    }
}
