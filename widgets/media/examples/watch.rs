use std::time::Duration;

use media::{Command, Config, Media, NowPlaying, Rating, State, Status};
use tokio::io::{AsyncBufReadExt, BufReader};

fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

fn line(np: &NowPlaying, with_pos: bool) -> String {
    let icon = match np.status {
        Status::Playing => "▶",
        Status::Paused => "⏸",
        Status::Stopped => "⏹",
    };
    let mut out = format!(
        "[{}] {icon} {} — {} ({})",
        np.identity,
        np.track.title,
        np.track.artist(),
        np.track.album,
    );
    if with_pos {
        let len = np.track.length.map(mmss).unwrap_or_else(|| "?".into());
        out += &format!(" {}/{len}", mmss(np.position()));
    }
    if let Some(v) = np.volume {
        out += &format!(" vol {:.0}%", v * 100.0);
    }
    if let Some(s) = np.shuffle {
        out += if s { " shuffle" } else { "" };
    }
    if let Some(r) = np.repeat {
        out += &format!(" repeat:{r:?}");
    }
    if let Some(a) = &np.art {
        let (w, h) = a.image.dimensions();
        out += &format!(" art:{w}x{h}");
    }
    if let Some(c) = &np.cider {
        out += &format!(
            " | cider liked:{:?} library:{:?} lyrics:{}",
            c.liked, c.in_library, c.has_synced_lyrics
        );
        if !c.queue.is_empty() {
            let next: Vec<_> = c.queue.iter().map(|q| q.title.as_str()).collect();
            out += &format!(" next: {}", next.join(", "));
        }
    }
    out
}

fn summary(s: &State, with_pos: bool) -> String {
    let players: Vec<_> = s.players.iter().map(|(_, n)| n.as_str()).collect();
    match &s.active {
        Some(np) => format!("{}   players: {}", line(np, with_pos), players.join(", ")),
        None => "nothing playing".into(),
    }
}

const HELP: &str = "commands: p play/pause, n next, b previous, f/r ±10s, s <secs> seek, + / - volume, \
                    sh shuffle, rp repeat, l like, d dislike, u unset rating, a add to library, c cycle player, q quit";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let media = Media::spawn(Config {
        cider_url: Some(std::env::var("CIDER_URL").unwrap_or_else(|_| media::cider::DEFAULT_URL.into())),
        cider_token: std::env::var("CIDER_TOKEN").ok(),
        ..Config::default()
    })
    .await?;
    let mut rx = media.subscribe();
    let mut stdin = BufReader::new(tokio::io::stdin()).lines();
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    let mut last = String::new();
    println!("{HELP}");
    println!("{}", summary(&rx.borrow(), true));

    loop {
        tokio::select! {
            r = rx.changed() => {
                r?;
                let (key, full) = {
                    let s = rx.borrow_and_update();
                    (summary(&s, false), summary(&s, true))
                };
                if key != last {
                    println!("{full}");
                    last = key;
                }
            }
            _ = tick.tick() => {
                if let Some(np) = &rx.borrow().active {
                    println!("  {} / {}", mmss(np.position()), np.track.length.map(mmss).unwrap_or_default());
                }
            }
            l = stdin.next_line() => {
                let Some(l) = l? else { return Ok(()) };
                let mut parts = l.split_whitespace();
                let vol = media.state().active.and_then(|a| a.volume).unwrap_or(0.5);
                let cmd = match (parts.next(), parts.next()) {
                    (Some("p"), _) => Command::PlayPause,
                    (Some("n"), _) => Command::Next,
                    (Some("b"), _) => Command::Previous,
                    (Some("f"), _) => Command::SeekBy(10.0),
                    (Some("r"), _) => Command::SeekBy(-10.0),
                    (Some("s"), Some(t)) => Command::SeekTo(Duration::from_secs_f64(t.parse().unwrap_or(0.0))),
                    (Some("+"), _) => Command::SetVolume(vol + 0.05),
                    (Some("-"), _) => Command::SetVolume(vol - 0.05),
                    (Some("sh"), _) => Command::ToggleShuffle,
                    (Some("rp"), _) => Command::CycleRepeat,
                    (Some("l"), _) => Command::Rate(Rating::Like),
                    (Some("d"), _) => Command::Rate(Rating::Dislike),
                    (Some("u"), _) => Command::Rate(Rating::Unset),
                    (Some("a"), _) => Command::AddToLibrary,
                    (Some("c"), _) => Command::CyclePlayer,
                    (Some("q"), _) => return Ok(()),
                    _ => {
                        println!("{HELP}");
                        continue;
                    }
                };
                media.send(cmd).await?;
            }
        }
    }
}
