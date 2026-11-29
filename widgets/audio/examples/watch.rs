use audio::{Audio, Command, Config, Mixer};
use tokio::io::{AsyncBufReadExt, BufReader};

fn vol(v: Option<f32>) -> String {
    v.map(|v| format!("{:3.0}%", v * 100.0))
        .unwrap_or_else(|| "  ?".into())
}

fn print(m: &Mixer) {
    println!("---");
    for (title, devs) in [("outputs", &m.sinks), ("inputs", &m.sources)] {
        println!("{title}:");
        for d in devs {
            println!(
                "  {}{:>4} {} {}{}",
                if d.is_default { "*" } else { " " },
                d.id,
                vol(d.volume),
                d.label,
                if d.muted { " [muted]" } else { "" }
            );
        }
    }
    for (title, streams) in [("playing", &m.playback), ("recording", &m.recording)] {
        println!("{title}:");
        for s in streams {
            println!(
                "   {:>4} {} {} — {}{}",
                s.id,
                vol(s.volume),
                s.app,
                s.title,
                if s.muted { " [muted]" } else { "" }
            );
        }
    }
}

const HELP: &str = "commands: v <id> <0-150> set volume %, m <id> toggle mute, d <id> set default, q quit";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let audio = Audio::spawn(Config::default());
    let mut rx = audio.subscribe();
    let mut stdin = BufReader::new(tokio::io::stdin()).lines();
    println!("{HELP}");
    loop {
        tokio::select! {
            r = rx.changed() => {
                r?;
                print(&rx.borrow_and_update());
            }
            l = stdin.next_line() => {
                let Some(l) = l? else { return Ok(()) };
                let p: Vec<&str> = l.split_whitespace().collect();
                let id = p.get(1).and_then(|s| s.parse::<u32>().ok());
                let cmd = match (p.first().copied(), id, p.get(2).and_then(|s| s.parse::<f32>().ok())) {
                    (Some("v"), Some(id), Some(pct)) => Command::SetVolume(id, pct / 100.0),
                    (Some("m"), Some(id), _) => Command::ToggleMute(id),
                    (Some("d"), Some(id), _) => Command::SetDefault(id),
                    (Some("q"), _, _) => return Ok(()),
                    _ => {
                        println!("{HELP}");
                        continue;
                    }
                };
                audio.send(cmd).await?;
            }
        }
    }
}
