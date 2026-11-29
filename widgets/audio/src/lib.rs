pub mod graph;

use std::collections::HashMap;
use std::io::BufReader;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::Context;
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use graph::Graph;
pub use graph::{Device, Mixer, Stream};

pub const MAX_VOLUME: f32 = 1.5;

#[derive(Clone, Debug)]
pub struct Config {
    pub pw_dump: String,
    pub wpctl: String,
    pub coalesce: Duration,
    pub optimistic_for: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pw_dump: "pw-dump".into(),
            wpctl: "wpctl".into(),
            coalesce: Duration::from_millis(50),
            optimistic_for: Duration::from_secs(1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    SetVolume(u32, f32),
    SetMute(u32, bool),
    ToggleMute(u32),
    SetDefault(u32),
}

#[derive(Clone)]
pub struct Audio {
    rx: watch::Receiver<Mixer>,
    cmd: mpsc::Sender<Command>,
}

enum Msg {
    Reset,
    Batch(Vec<Value>),
}

impl Audio {
    pub fn spawn(cfg: Config) -> Self {
        let (batch_tx, batch_rx) = mpsc::channel(64);
        let bin = cfg.pw_dump.clone();
        std::thread::Builder::new()
            .name("pw-dump".into())
            .spawn(move || reader(&bin, batch_tx))
            .expect("spawn pw-dump reader");

        let (run_tx, run_rx) = mpsc::unbounded_channel();
        tokio::spawn(runner(cfg.wpctl.clone(), run_rx));

        let (state_tx, state_rx) = watch::channel(Mixer::default());
        let (cmd_tx, cmd_rx) = mpsc::channel(64);
        let core = Core {
            cfg,
            graph: Graph::default(),
            overrides: HashMap::new(),
            pending: HashMap::new(),
            run: run_tx,
            state: state_tx,
        };
        tokio::spawn(core.run(batch_rx, cmd_rx));
        Self {
            rx: state_rx,
            cmd: cmd_tx,
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<Mixer> {
        self.rx.clone()
    }

    pub fn mixer(&self) -> Mixer {
        self.rx.borrow().clone()
    }

    pub async fn send(&self, c: Command) -> anyhow::Result<()> {
        self.cmd.send(c).await.context("audio core stopped")
    }
}

fn reader(bin: &str, tx: mpsc::Sender<Msg>) {
    let mut backoff = Duration::from_millis(500);
    loop {
        match std::process::Command::new(bin)
            .args(["--monitor", "--no-colors"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                if tx.blocking_send(Msg::Reset).is_err() {
                    let _ = child.kill();
                    return;
                }
                let out = BufReader::new(child.stdout.take().expect("piped stdout"));
                for batch in serde_json::Deserializer::from_reader(out).into_iter::<Vec<Value>>() {
                    match batch {
                        Ok(b) => {
                            backoff = Duration::from_millis(500);
                            if tx.blocking_send(Msg::Batch(b)).is_err() {
                                let _ = child.kill();
                                let _ = child.wait();
                                return;
                            }
                        }
                        Err(e) => {
                            tracing::warn!("audio: bad pw-dump output: {e}");
                            break;
                        }
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            Err(e) => tracing::warn!("audio: couldn't start {bin}: {e}"),
        }
        if tx.is_closed() {
            return;
        }
        std::thread::sleep(backoff);
        backoff = (backoff * 2).min(Duration::from_secs(10));
    }
}

async fn runner(wpctl: String, mut rx: mpsc::UnboundedReceiver<Vec<String>>) {
    while let Some(args) = rx.recv().await {
        match tokio::process::Command::new(&wpctl)
            .args(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .await
        {
            Ok(out) if out.status.success() => {}
            Ok(out) => tracing::warn!(
                "audio: wpctl {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ),
            Err(e) => tracing::warn!("audio: couldn't run {wpctl}: {e}"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Override {
    volume: Option<f32>,
    muted: Option<bool>,
    until: Instant,
}

struct Core {
    cfg: Config,
    graph: Graph,
    overrides: HashMap<u32, Override>,
    pending: HashMap<u32, f32>,
    run: mpsc::UnboundedSender<Vec<String>>,
    state: watch::Sender<Mixer>,
}

fn find(m: &Mixer, id: u32) -> Option<(Option<f32>, bool)> {
    m.sinks
        .iter()
        .chain(&m.sources)
        .find(|d| d.id == id)
        .map(|d| (d.volume, d.muted))
        .or_else(|| {
            m.playback
                .iter()
                .chain(&m.recording)
                .find(|s| s.id == id)
                .map(|s| (s.volume, s.muted))
        })
}

impl Core {
    async fn run(mut self, mut batches: mpsc::Receiver<Msg>, mut cmds: mpsc::Receiver<Command>) {
        let mut flush = tokio::time::interval(self.cfg.coalesce);
        flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                Some(msg) = batches.recv() => {
                    match msg {
                        Msg::Reset => self.graph = Graph::default(),
                        Msg::Batch(b) => self.graph.apply(&b),
                    }
                    self.publish();
                }
                Some(c) = cmds.recv() => self.command(c),
                _ = flush.tick() => self.flush(),
                else => return,
            }
        }
    }

    fn wpctl(&self, args: &[&str]) {
        let _ = self.run.send(args.iter().map(|s| s.to_string()).collect());
    }

    fn flush(&mut self) {
        for (id, v) in self.pending.drain() {
            let _ = self.run.send(vec![
                "set-volume".into(),
                id.to_string(),
                format!("{v:.3}"),
            ]);
        }
        let now = Instant::now();
        let before = self.overrides.len();
        self.overrides.retain(|_, o| o.until > now);
        if self.overrides.len() != before {
            self.publish();
        }
    }

    fn command(&mut self, c: Command) {
        let until = Instant::now() + self.cfg.optimistic_for;
        match c {
            Command::SetVolume(id, v) => {
                let v = v.clamp(0.0, MAX_VOLUME);
                self.pending.insert(id, v);
                let o = self.overrides.entry(id).or_insert(Override {
                    volume: None,
                    muted: None,
                    until,
                });
                o.volume = Some(v);
                o.until = until;
            }
            Command::SetMute(id, m) => self.set_mute(id, m, until),
            Command::ToggleMute(id) => {
                let cur = find(&self.state.borrow(), id).map(|(_, m)| m);
                if let Some(cur) = cur {
                    self.set_mute(id, !cur, until);
                }
            }
            Command::SetDefault(id) => self.wpctl(&["set-default", &id.to_string()]),
        }
        self.publish();
    }

    fn set_mute(&mut self, id: u32, m: bool, until: Instant) {
        self.wpctl(&["set-mute", &id.to_string(), if m { "1" } else { "0" }]);
        let o = self.overrides.entry(id).or_insert(Override {
            volume: None,
            muted: None,
            until,
        });
        o.muted = Some(m);
        o.until = until;
    }

    fn publish(&mut self) {
        let mut m = self.graph.mixer();
        self.overrides.retain(|&id, o| {
            let Some((vol, muted)) = find(&m, id) else {
                return false;
            };
            let vol_ok = o
                .volume
                .is_none_or(|v| vol.is_some_and(|cur| (cur - v).abs() < 0.005));
            let mute_ok = o.muted.is_none_or(|want| want == muted);
            !(vol_ok && mute_ok)
        });
        for (&id, o) in &self.overrides {
            if let Some(v) = o.volume {
                m.set_volume(id, v);
            }
            if let Some(mu) = o.muted {
                m.set_muted(id, mu);
            }
        }
        self.state.send_if_modified(|s| {
            if *s == m {
                false
            } else {
                *s = m;
                true
            }
        });
    }
}
