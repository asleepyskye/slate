pub mod ipc;
mod state;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::{mpsc, watch};

pub use state::{Avatar, Channel, DiscordState, Member, Status};

pub const SCOPES: [&str; 3] = ["rpc", "rpc.voice.read", "rpc.voice.write"];
const CHANNEL_EVENTS: [&str; 5] = [
    "VOICE_STATE_CREATE",
    "VOICE_STATE_UPDATE",
    "VOICE_STATE_DELETE",
    "SPEAKING_START",
    "SPEAKING_STOP",
];

#[derive(Clone, Debug)]
pub struct Config {
    pub client_id: String,
    pub client_secret: String,
    pub token_file: PathBuf,
    pub token_url: String,
    pub redirect_uri: Option<String>,
    pub cdn: String,
    pub runtime_dir: Option<PathBuf>,
    pub retry: Duration,
}

impl Config {
    pub fn new(client_id: String, client_secret: String) -> Self {
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            client_id,
            client_secret,
            token_file: state.join("slate/discord-token.json"),
            token_url: "https://discord.com/api/oauth2/token".into(),
            redirect_uri: None,
            cdn: "https://cdn.discordapp.com".into(),
            runtime_dir: None,
            retry: Duration::from_secs(5),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: u64,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Token {
    fn expired(&self) -> bool {
        now_secs() + 300 >= self.expires_at
    }

    fn load(path: &std::path::Path) -> Option<Token> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(&serde_json::to_vec(self)?)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    ToggleMute,
    ToggleDeafen,
}

#[derive(Clone)]
pub struct Discord {
    rx: watch::Receiver<DiscordState>,
    cmd: mpsc::Sender<Command>,
}

impl Discord {
    pub fn spawn(cfg: Config) -> Self {
        let (tx, rx) = watch::channel(DiscordState::default());
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        tokio::spawn(run(cfg, tx, cmd_rx));
        Self { rx, cmd: cmd_tx }
    }

    pub fn subscribe(&self) -> watch::Receiver<DiscordState> {
        self.rx.clone()
    }

    pub async fn send(&self, c: Command) -> anyhow::Result<()> {
        self.cmd.send(c).await.context("discord task stopped")
    }
}

async fn run(cfg: Config, tx: watch::Sender<DiscordState>, mut cmds: mpsc::Receiver<Command>) {
    loop {
        let result = Session::open(&cfg, &tx).await;
        let status = match result {
            Ok(mut s) => match s.serve(&mut cmds).await {
                Ok(()) => Status::NoClient,
                Err(e) => {
                    tracing::debug!("discord: session ended: {e:#}");
                    Status::NoClient
                }
            },
            Err(e) if e.to_string().contains("no discord ipc socket") => Status::NoClient,
            Err(e) => Status::Error(format!("{e:#}")),
        };
        tx.send_replace(DiscordState {
            status,
            ..DiscordState::default()
        });
        let sleep = tokio::time::sleep(cfg.retry);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                c = cmds.recv() => if c.is_none() { return },
            }
        }
    }
}

struct Session<'a> {
    cfg: &'a Config,
    tx: &'a watch::Sender<DiscordState>,
    writer: OwnedWriteHalf,
    frames: mpsc::Receiver<(u32, Value)>,
    nonce: u64,
    st: DiscordState,
    avatars_tx: mpsc::Sender<(String, String, Arc<image::RgbaImage>)>,
    avatars_rx: mpsc::Receiver<(String, String, Arc<image::RgbaImage>)>,
    pending: HashSet<(String, String)>,
    http: reqwest::Client,
}

impl<'a> Session<'a> {
    async fn open(cfg: &'a Config, tx: &'a watch::Sender<DiscordState>) -> anyhow::Result<Session<'a>> {
        let mut stream = None;
        for path in ipc::socket_candidates(cfg.runtime_dir.as_deref()) {
            if let Ok(s) = UnixStream::connect(&path).await {
                stream = Some(s);
                break;
            }
        }
        let stream = stream.context("no discord ipc socket (is discord running?)")?;
        let (mut reader, writer) = stream.into_split();
        let (ftx, frames) = mpsc::channel(64);
        tokio::spawn(async move {
            while let Ok(f) = ipc::read_frame(&mut reader).await {
                if ftx.send(f).await.is_err() {
                    break;
                }
            }
        });
        let (avatars_tx, avatars_rx) = mpsc::channel(16);
        let mut s = Session {
            cfg,
            tx,
            writer,
            frames,
            nonce: 0,
            st: DiscordState {
                status: Status::Connecting,
                ..DiscordState::default()
            },
            avatars_tx,
            avatars_rx,
            pending: HashSet::new(),
            http: reqwest::Client::builder().timeout(Duration::from_secs(10)).build()?,
        };
        s.publish();
        ipc::write_frame(&mut s.writer, ipc::HANDSHAKE, &json!({ "v": 1, "client_id": cfg.client_id })).await?;
        loop {
            let (op, v) = s.next_frame(Duration::from_secs(10)).await?;
            if op == ipc::CLOSE {
                bail!("discord closed the connection: {}", v.get("message").and_then(Value::as_str).unwrap_or("?"));
            }
            if v.get("evt").and_then(Value::as_str) == Some("READY") {
                break;
            }
        }
        s.login().await?;
        Ok(s)
    }

    fn publish(&self) {
        let st = self.st.clone();
        self.tx.send_if_modified(|s| {
            if *s == st {
                false
            } else {
                *s = st;
                true
            }
        });
    }

    async fn next_frame(&mut self, timeout: Duration) -> anyhow::Result<(u32, Value)> {
        tokio::time::timeout(timeout, self.frames.recv())
            .await
            .context("discord didn't answer")?
            .context("discord disconnected")
    }

    async fn request(&mut self, cmd: &str, args: Value, evt: Option<&str>, timeout: Duration) -> anyhow::Result<Value> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        let mut msg = json!({ "cmd": cmd, "args": args, "nonce": nonce });
        if let Some(e) = evt {
            msg["evt"] = json!(e);
        }
        ipc::write_frame(&mut self.writer, ipc::FRAME, &msg).await?;
        loop {
            let (op, v) = self.next_frame(timeout).await?;
            if op == ipc::CLOSE {
                bail!("discord closed the connection");
            }
            if op == ipc::PING {
                ipc::write_frame(&mut self.writer, ipc::PONG, &v).await?;
                continue;
            }
            if v.get("nonce").and_then(Value::as_str) == Some(nonce.as_str()) {
                if v.get("evt").and_then(Value::as_str) == Some("ERROR") {
                    bail!(
                        "{cmd}: {}",
                        v.pointer("/data/message").and_then(Value::as_str).unwrap_or("error")
                    );
                }
                return Ok(v.get("data").cloned().unwrap_or(Value::Null));
            }
            self.dispatch(&v).await?;
        }
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> anyhow::Result<Token> {
        let mut form: Vec<(&str, &str)> = form.to_vec();
        form.push(("client_id", &self.cfg.client_id));
        form.push(("client_secret", &self.cfg.client_secret));
        if let Some(r) = &self.cfg.redirect_uri {
            form.push(("redirect_uri", r));
        }
        let r: Value = self
            .http
            .post(&self.cfg.token_url)
            .form(&form)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(Token {
            access_token: r.get("access_token").and_then(Value::as_str).context("no access_token")?.into(),
            refresh_token: r.get("refresh_token").and_then(Value::as_str).map(str::to_owned),
            expires_at: now_secs() + r.get("expires_in").and_then(Value::as_u64).unwrap_or(3600),
        })
    }

    async fn authorize(&mut self) -> anyhow::Result<Token> {
        self.st.status = Status::WaitingForApproval;
        self.publish();
        let data = self
            .request(
                "AUTHORIZE",
                json!({ "client_id": self.cfg.client_id, "scopes": SCOPES }),
                None,
                Duration::from_secs(300),
            )
            .await?;
        let code = data.get("code").and_then(Value::as_str).context("no code from discord")?.to_owned();
        self.token_request(&[("grant_type", "authorization_code"), ("code", &code)]).await
    }

    async fn login(&mut self) -> anyhow::Result<()> {
        let mut token = Token::load(&self.cfg.token_file);
        if let Some(t) = token.clone().filter(|t| t.expired())
            && let Some(refresh) = &t.refresh_token
        {
            token = self
                .token_request(&[("grant_type", "refresh_token"), ("refresh_token", refresh)])
                .await
                .ok();
            if let Some(t) = &token {
                t.save(&self.cfg.token_file)?;
            }
        }
        for attempt in 0..2 {
            let t = match token.take().filter(|t| !t.expired()) {
                Some(t) => t,
                None => {
                    let t = self.authorize().await?;
                    t.save(&self.cfg.token_file)?;
                    t
                }
            };
            match self
                .request("AUTHENTICATE", json!({ "access_token": t.access_token }), None, Duration::from_secs(10))
                .await
            {
                Ok(data) => {
                    self.st.user = data
                        .pointer("/user/global_name")
                        .or_else(|| data.pointer("/user/username"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    self.st.status = Status::Ready;
                    return Ok(());
                }
                Err(e) if attempt == 0 => {
                    tracing::debug!("discord: stored token rejected ({e}), authorizing again");
                    let _ = std::fs::remove_file(&self.cfg.token_file);
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }

    async fn channel_events(&mut self, cmd: &str) -> anyhow::Result<()> {
        if let Some(id) = self.st.channel.as_ref().map(|c| c.id.clone()) {
            for evt in CHANNEL_EVENTS {
                self.request(cmd, json!({ "channel_id": id }), Some(evt), Duration::from_secs(10))
                    .await?;
            }
        }
        Ok(())
    }

    async fn load_channel(&mut self) -> anyhow::Result<()> {
        let ch = self
            .request("GET_SELECTED_VOICE_CHANNEL", json!({}), None, Duration::from_secs(10))
            .await?;
        self.st.set_channel(&ch);
        self.fetch_avatars();
        self.publish();
        Ok(())
    }

    fn fetch_avatars(&mut self) {
        for m in &self.st.members {
            let Some(hash) = &m.avatar_hash else { continue };
            let key = (m.id.clone(), hash.clone());
            if m.avatar.is_some() || !self.pending.insert(key.clone()) {
                continue;
            }
            let url = format!("{}/avatars/{}/{}.png?size=128", self.cfg.cdn, key.0, key.1);
            let http = self.http.clone();
            let tx = self.avatars_tx.clone();
            tokio::spawn(async move {
                let img = async {
                    let bytes = http.get(&url).send().await?.error_for_status()?.bytes().await?;
                    anyhow::Ok(image::load_from_memory(&bytes)?.to_rgba8())
                }
                .await;
                match img {
                    Ok(i) => {
                        let _ = tx.send((key.0, key.1, Arc::new(i))).await;
                    }
                    Err(e) => tracing::debug!("discord: avatar {url}: {e}"),
                }
            });
        }
    }

    async fn dispatch(&mut self, v: &Value) -> anyhow::Result<()> {
        let Some(evt) = v.get("evt").and_then(Value::as_str) else {
            return Ok(());
        };
        let data = v.get("data").cloned().unwrap_or(Value::Null);
        if evt == "VOICE_CHANNEL_SELECT" {
            Box::pin(self.channel_events("UNSUBSCRIBE")).await.ok();
            Box::pin(self.load_channel()).await?;
            Box::pin(self.channel_events("SUBSCRIBE")).await?;
            return Ok(());
        }
        if self.st.apply_event(evt, &data) {
            self.fetch_avatars();
            self.publish();
        }
        Ok(())
    }

    async fn serve(&mut self, cmds: &mut mpsc::Receiver<Command>) -> anyhow::Result<()> {
        self.load_channel().await?;
        let vs = self
            .request("GET_VOICE_SETTINGS", json!({}), None, Duration::from_secs(10))
            .await?;
        self.st.apply_event("VOICE_SETTINGS_UPDATE", &vs);
        self.publish();
        for evt in ["VOICE_CHANNEL_SELECT", "VOICE_SETTINGS_UPDATE"] {
            self.request("SUBSCRIBE", json!({}), Some(evt), Duration::from_secs(10))
                .await?;
        }
        self.channel_events("SUBSCRIBE").await?;
        loop {
            tokio::select! {
                f = self.frames.recv() => {
                    let Some((op, v)) = f else { return Ok(()) };
                    match op {
                        ipc::CLOSE => return Ok(()),
                        ipc::PING => ipc::write_frame(&mut self.writer, ipc::PONG, &v).await?,
                        _ => self.dispatch(&v).await?,
                    }
                }
                c = cmds.recv() => {
                    let Some(c) = c else { return Ok(()) };
                    let args = match c {
                        Command::ToggleMute => json!({ "mute": !self.st.self_mute }),
                        Command::ToggleDeafen => json!({ "deaf": !self.st.self_deaf }),
                    };
                    let data = self.request("SET_VOICE_SETTINGS", args, None, Duration::from_secs(10)).await?;
                    self.st.apply_event("VOICE_SETTINGS_UPDATE", &data);
                    self.publish();
                }
                a = self.avatars_rx.recv() => {
                    if let Some((id, hash, img)) = a {
                        for m in self.st.members.iter_mut().filter(|m| m.id == id && m.avatar_hash.as_deref() == Some(hash.as_str())) {
                            m.avatar = Some(Avatar(img.clone()));
                        }
                        self.publish();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_expiry_and_storage() {
        let dir = std::env::temp_dir().join(format!("discord-token-{}", std::process::id()));
        let p = dir.join("slate/discord-token.json");
        let t = Token {
            access_token: "a".into(),
            refresh_token: Some("r".into()),
            expires_at: now_secs() + 3600,
        };
        assert!(!t.expired());
        t.save(&p).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Token::load(&p), Some(t));
        let soon = Token {
            access_token: "a".into(),
            refresh_token: None,
            expires_at: now_secs() + 60,
        };
        assert!(soon.expired(), "refreshes 5 minutes early");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
