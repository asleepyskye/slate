use std::io::{BufRead, BufReader};
use std::process::{Child, Command as Proc, Stdio};
use std::time::Duration;

use media::{Command, Config, Media, PlayerId, State, Status};
use mpris_server::{Metadata, PlaybackStatus, Player, Time};
use tokio::sync::{oneshot, watch};

const BUS_CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

struct Bus(Child, std::path::PathBuf);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_file(&self.1);
    }
}

fn private_bus() -> Option<Bus> {
    let cfg = std::env::temp_dir().join(format!("media-test-bus-{}.conf", std::process::id()));
    std::fs::write(&cfg, BUS_CONFIG).ok()?;
    let mut child = Proc::new("dbus-daemon")
        .arg(format!("--config-file={}", cfg.display()))
        .args(["--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut addr = String::new();
    BufReader::new(child.stdout.take()?).read_line(&mut addr).ok()?;
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", addr.trim()) };
    Some(Bus(child, cfg))
}

fn fake_player(ready: oneshot::Sender<()>, quit: oneshot::Receiver<()>) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let local = tokio::task::LocalSet::new();
    local.block_on(&rt, async move {
        let player = Player::builder("slatetest")
            .identity("Slate Test")
            .can_play(true)
            .can_pause(true)
            .can_go_next(true)
            .can_seek(true)
            .playback_status(PlaybackStatus::Paused)
            .metadata(
                Metadata::builder()
                    .trackid(mpris_server::TrackId::try_from("/org/slate/track/1").unwrap())
                    .title("first")
                    .artist(["someone"])
                    .album("tests")
                    .length(Time::from_secs(200))
                    .build(),
            )
            .build()
            .await
            .unwrap();
        let (tx, mut actions) = tokio::sync::mpsc::unbounded_channel();
        player.connect_play_pause({
            let tx = tx.clone();
            move |_| {
                let _ = tx.send(None);
            }
        });
        player.connect_set_position(move |_, _, to| {
            let _ = tx.send(Some(to));
        });
        let run = player.run();
        tokio::pin!(run);
        let mut quit = quit;
        ready.send(()).unwrap();
        loop {
            tokio::select! {
                _ = &mut run => break,
                _ = &mut quit => break,
                Some(action) = actions.recv() => match action {
                    None => {
                        let next = match player.playback_status() {
                            PlaybackStatus::Playing => PlaybackStatus::Paused,
                            _ => PlaybackStatus::Playing,
                        };
                        player.set_playback_status(next).await.unwrap();
                    }
                    Some(to) => {
                        player.set_position(to);
                        player.seeked(to).await.unwrap();
                    }
                },
            }
        }
    });
}

async fn wait(rx: &mut watch::Receiver<State>, what: &str, f: impl FnMut(&State) -> bool) {
    tokio::time::timeout(Duration::from_secs(5), rx.wait_for(f))
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn follows_a_real_mpris_player() {
    let Some(_bus) = private_bus() else {
        eprintln!("dbus-daemon not available, skipping");
        return;
    };

    let (ready_tx, ready_rx) = oneshot::channel();
    let (quit_tx, quit_rx) = oneshot::channel();
    let thread = std::thread::spawn(move || fake_player(ready_tx, quit_rx));
    ready_rx.await.unwrap();

    let media = Media::spawn(Config {
        cider_url: None,
        ..Config::default()
    })
    .await
    .unwrap();
    let mut rx = media.subscribe();

    wait(&mut rx, "player discovered", |s| {
        s.active.as_ref().is_some_and(|a| {
            a.track.title == "first" && a.status == Status::Paused && a.identity == "Slate Test"
        })
    })
    .await;
    let s = media.state();
    let a = s.active.unwrap();
    assert_eq!(a.player, PlayerId::Mpris("org.mpris.MediaPlayer2.slatetest".into()));
    assert_eq!(a.track.artist(), "someone");
    assert_eq!(a.track.length, Some(Duration::from_secs(200)));
    assert!(a.caps.next && a.caps.seek);
    assert_eq!(s.players.len(), 1);

    media.send(Command::PlayPause).await.unwrap();
    wait(&mut rx, "playing", |s| {
        s.active.as_ref().is_some_and(|a| a.status == Status::Playing)
    })
    .await;

    media.send(Command::SeekTo(Duration::from_secs(60))).await.unwrap();
    wait(&mut rx, "seek", |s| {
        s.active.as_ref().is_some_and(|a| {
            let p = a.position();
            p >= Duration::from_secs(60) && p < Duration::from_secs(62)
        })
    })
    .await;

    media.send(Command::PlayPause).await.unwrap();
    wait(&mut rx, "paused again", |s| {
        s.active.as_ref().is_some_and(|a| a.status == Status::Paused)
    })
    .await;

    quit_tx.send(()).unwrap();
    thread.join().unwrap();
    wait(&mut rx, "player gone", |s| s.active.is_none() && s.players.is_empty()).await;
}
