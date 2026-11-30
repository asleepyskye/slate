use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::watch;

use crate::config::Config;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RunState {
    Running(Instant),
    Exited(Instant, Option<i32>),
    Failed(Instant),
}

pub type RunHandle = Arc<Mutex<Option<RunState>>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub media: bool,
    pub stats: bool,
    pub mixer: bool,
    pub discord: bool,
}

pub struct Services {
    pub rt: tokio::runtime::Runtime,
    pub media: Option<media::Media>,
    pub stats: Option<sysstats::SysStats>,
    pub audio: audio::Audio,
    pub discord: Option<discord::Discord>,
    discord_rx: Option<watch::Receiver<discord::DiscordState>>,
    pub voice: discord::DiscordState,
    media_rx: Option<watch::Receiver<media::State>>,
    stats_rx: Option<watch::Receiver<Arc<sysstats::Stats>>>,
    audio_rx: watch::Receiver<audio::Mixer>,
    pub now_playing: media::State,
    pub system: Option<Arc<sysstats::Stats>>,
    pub mixer: audio::Mixer,
}

impl Services {
    pub fn start(cfg: &Config) -> anyhow::Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let _guard = rt.enter();

        let cider_on = cfg.cider.enabled.unwrap_or(true);
        let media = rt
            .block_on(media::Media::spawn(media::Config {
                cider_url: cider_on.then(|| {
                    cfg.cider
                        .url
                        .clone()
                        .unwrap_or_else(|| media::cider::DEFAULT_URL.into())
                }),
                cider_token: cfg.cider.token(),
                cider_storefront: cfg.cider.storefront.clone().unwrap_or_else(|| "us".into()),
                ..media::Config::default()
            }))
            .map_err(|e| eprintln!("media: disabled: {e}"))
            .ok();

        let stats = sysstats::SysStats::spawn(sysstats::Config::default())
            .map_err(|e| eprintln!("sysstats: disabled: {e}"))
            .ok();

        let audio = audio::Audio::spawn(audio::Config::default());

        let discord = cfg.discord.as_ref().and_then(|d| match d.secret() {
            Some(secret) => {
                let mut c = discord::Config::new(d.client_id.clone(), secret);
                c.redirect_uri = d.redirect_uri.clone();
                c.favourites = d.channels.clone();
                c.notifications = d.notifications;
                if let Some(cdn) = &d.cdn {
                    c.cdn = cdn.trim_end_matches('/').to_owned();
                }
                Some(discord::Discord::spawn(c))
            }
            None => {
                eprintln!("discord: needs client_secret or client_secret_file");
                None
            }
        });

        Ok(Self {
            media_rx: media.as_ref().map(|m| m.subscribe()),
            stats_rx: stats.as_ref().map(|s| s.subscribe()),
            audio_rx: audio.subscribe(),
            discord_rx: discord.as_ref().map(|d| d.subscribe()),
            voice: discord::DiscordState::default(),
            discord,
            now_playing: media::State::default(),
            system: stats.as_ref().map(|s| s.latest()),
            mixer: audio::Mixer::default(),
            media,
            stats,
            audio,
            rt,
        })
    }

    pub fn poll(&mut self) -> Changes {
        let mut c = Changes::default();
        if let Some(rx) = &mut self.media_rx
            && rx.has_changed().unwrap_or(false)
        {
            self.now_playing = rx.borrow_and_update().clone();
            c.media = true;
        }
        if let Some(rx) = &mut self.stats_rx
            && rx.has_changed().unwrap_or(false)
        {
            self.system = Some(rx.borrow_and_update().clone());
            c.stats = true;
        }
        if self.audio_rx.has_changed().unwrap_or(false) {
            self.mixer = self.audio_rx.borrow_and_update().clone();
            c.mixer = true;
        }
        if let Some(rx) = &mut self.discord_rx
            && rx.has_changed().unwrap_or(false)
        {
            self.voice = rx.borrow_and_update().clone();
            c.discord = true;
        }
        c
    }

    pub fn stats_interval(&self, d: Duration) {
        if let Some(s) = &self.stats {
            s.set_interval(d);
        }
    }

    pub fn media(&self, c: media::Command) {
        if let Some(m) = self.media.clone() {
            self.rt.spawn(async move {
                let _ = m.send(c).await;
            });
        }
    }

    pub fn audio(&self, c: audio::Command) {
        let a = self.audio.clone();
        self.rt.spawn(async move {
            let _ = a.send(c).await;
        });
    }

    pub fn discord(&self, c: discord::Command) {
        if let Some(d) = self.discord.clone() {
            self.rt.spawn(async move {
                let _ = d.send(c).await;
            });
        }
    }

    pub fn top_processes(&self, on: bool) {
        if let Some(s) = &self.stats {
            s.set_top_processes(on);
        }
    }

    pub fn run(&self, command: &str, handle: &RunHandle) {
        let started = Instant::now();
        let child = Command::new("sh")
            .arg("-c")
            .arg(command)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                eprintln!("command {command:?}: {e}");
                *handle.lock().unwrap() = Some(RunState::Failed(started));
                return;
            }
        };
        *handle.lock().unwrap() = Some(RunState::Running(started));
        let handle = handle.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code());
            *handle.lock().unwrap() = Some(RunState::Exited(Instant::now(), code));
        });
    }
}

pub fn run_label(state: Option<RunState>, now: Instant) -> Option<(String, bool)> {
    match state? {
        RunState::Running(at) if now.duration_since(at) < Duration::from_secs(1) => {
            Some(("started".into(), false))
        }
        RunState::Running(_) => Some(("running".into(), false)),
        RunState::Exited(at, code) if now.duration_since(at) < Duration::from_secs(4) => match code
        {
            Some(0) => Some(("done".into(), false)),
            Some(c) => Some((format!("exit {c}"), true)),
            None => Some(("killed".into(), true)),
        },
        RunState::Failed(at) if now.duration_since(at) < Duration::from_secs(4) => {
            Some(("failed".into(), true))
        }
        _ => None,
    }
}
