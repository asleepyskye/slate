use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use audio::{Audio, Command, Config, Mixer};
use tokio::sync::watch;

struct Fakes {
    dir: PathBuf,
    log: PathBuf,
    cfg: Config,
}

impl Drop for Fakes {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn fakes(name: &str) -> Fakes {
    let dir = std::env::temp_dir().join(format!("audio-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dump.json");
    let log = dir.join("wpctl.log");
    script(
        &dir.join("pw-dump"),
        &format!("cat '{}'\nexec sleep 30", fixture.display()),
    );
    script(&dir.join("wpctl"), &format!("echo \"$@\" >> '{}'", log.display()));
    Fakes {
        cfg: Config {
            pw_dump: dir.join("pw-dump").display().to_string(),
            wpctl: dir.join("wpctl").display().to_string(),
            coalesce: Duration::from_millis(50),
            optimistic_for: Duration::from_millis(400),
        },
        dir,
        log,
    }
}

async fn wait(rx: &mut watch::Receiver<Mixer>, what: &str, f: impl FnMut(&Mixer) -> bool) {
    tokio::time::timeout(Duration::from_secs(5), rx.wait_for(f))
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
        .unwrap();
}

fn log_lines(f: &Fakes) -> Vec<String> {
    std::fs::read_to_string(&f.log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn coalesces_volume_and_runs_wpctl() {
    let f = fakes("coalesce");
    let audio = Audio::spawn(f.cfg.clone());
    let mut rx = audio.subscribe();
    wait(&mut rx, "initial dump", |m| m.default_sink().is_some()).await;

    for i in 1..=20 {
        audio.send(Command::SetVolume(38, i as f32 * 0.05)).await.unwrap();
    }
    wait(&mut rx, "optimistic volume", |m| {
        m.default_sink().unwrap().volume == Some(1.0)
    })
    .await;

    tokio::time::sleep(Duration::from_millis(250)).await;
    let lines = log_lines(&f);
    let sets: Vec<_> = lines.iter().filter(|l| l.starts_with("set-volume 38")).collect();
    assert!(!sets.is_empty() && sets.len() < 5, "{sets:?}");
    assert_eq!(sets.last().unwrap().as_str(), "set-volume 38 1.000");

    wait(&mut rx, "override expiry", |m| {
        m.default_sink().unwrap().volume == Some(0.0)
    })
    .await;
}

#[tokio::test]
async fn mute_default_and_clamp() {
    let f = fakes("mute");
    let audio = Audio::spawn(f.cfg.clone());
    let mut rx = audio.subscribe();
    wait(&mut rx, "initial dump", |m| m.default_source().is_some()).await;

    audio.send(Command::ToggleMute(80)).await.unwrap();
    wait(&mut rx, "optimistic mute", |m| m.default_source().unwrap().muted).await;
    audio.send(Command::SetDefault(38)).await.unwrap();
    audio.send(Command::SetVolume(80, 9.0)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let lines = log_lines(&f);
    assert!(lines.contains(&"set-mute 80 1".to_string()), "{lines:?}");
    assert!(lines.contains(&"set-default 38".to_string()), "{lines:?}");
    assert!(lines.contains(&"set-volume 80 1.500".to_string()), "{lines:?}");
}
