use std::io::{BufRead, BufReader, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use discord::{Command, Config, Discord, DiscordState, Status, ipc};
use serde_json::{Value, json};
use tokio::net::UnixListener;
use tokio::sync::watch;

fn token_server(exchanges: Arc<AtomicUsize>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for conn in l.incoming().flatten() {
            let mut r = BufReader::new(conn.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap();
            let ok = body.contains("grant_type=authorization_code")
                && body.contains("code=the-code")
                && body.contains("client_secret=sekrit")
                && body.contains("client_id=12345");
            let reply = if ok {
                exchanges.fetch_add(1, Ordering::SeqCst);
                r#"{"access_token":"tok","refresh_token":"ref","expires_in":604800}"#
            } else {
                r#"{"error":"invalid_grant"}"#
            };
            let status = if ok { "200 OK" } else { "400 Bad Request" };
            let mut w = conn;
            write!(w, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        }
    });
    format!("http://{addr}/token")
}

fn channel() -> Value {
    json!({
        "id": "100", "name": "hangout",
        "voice_states": [
            { "user": { "id": "1", "username": "me" }, "voice_state": {} },
            { "user": { "id": "2", "username": "owl", "global_name": "Owl" }, "voice_state": { "self_mute": true } }
        ]
    })
}

async fn fake_arrpc(listener: UnixListener, hits: Arc<AtomicUsize>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else { return };
        hits.fetch_add(1, Ordering::SeqCst);
        let (mut r, mut w) = stream.into_split();
        let _ = ipc::read_frame(&mut r).await;
        ipc::write_frame(&mut w, ipc::FRAME, &json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }))
            .await
            .unwrap();
        while let Ok((_, msg)) = ipc::read_frame(&mut r).await {
            let cmd = msg["cmd"].as_str().unwrap_or_default().to_owned();
            let err = json!({ "cmd": cmd, "evt": "ERROR", "nonce": msg["nonce"], "data": { "code": 4000, "message": format!("Unknown command: {cmd}") } });
            ipc::write_frame(&mut w, ipc::FRAME, &err).await.unwrap();
        }
    }
}

async fn fake_discord(listener: UnixListener, authorizes: Arc<AtomicUsize>, sessions: Arc<AtomicUsize>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else { return };
        sessions.fetch_add(1, Ordering::SeqCst);
        let (mut r, mut w) = stream.into_split();
        let (op, hs) = ipc::read_frame(&mut r).await.unwrap();
        assert_eq!(op, ipc::HANDSHAKE);
        assert_eq!(hs["client_id"], "12345");
        ipc::write_frame(&mut w, ipc::FRAME, &json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }))
            .await
            .unwrap();
        let (mut mute, mut subs, mut joined) = (false, 0, true);
        while let Ok((_, msg)) = ipc::read_frame(&mut r).await {
            let cmd = msg["cmd"].as_str().unwrap_or_default().to_owned();
            let nonce = msg["nonce"].clone();
            let data = match cmd.as_str() {
                "AUTHORIZE" => {
                    authorizes.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(msg["args"]["scopes"], json!(["rpc", "rpc.voice.read", "rpc.voice.write"]));
                    json!({ "code": "the-code" })
                }
                "AUTHENTICATE" => {
                    if msg["args"]["access_token"] != "tok" {
                        let err = json!({ "cmd": cmd, "evt": "ERROR", "nonce": nonce, "data": { "message": "bad token" } });
                        ipc::write_frame(&mut w, ipc::FRAME, &err).await.unwrap();
                        continue;
                    }
                    json!({ "user": { "username": "me", "global_name": "Me" } })
                }
                "GET_SELECTED_VOICE_CHANNEL" => {
                    if joined {
                        channel()
                    } else {
                        Value::Null
                    }
                }
                "GET_CHANNEL" => {
                    if msg["args"]["channel_id"] != "100" {
                        let err = json!({ "cmd": cmd, "evt": "ERROR", "nonce": nonce, "data": { "message": "Invalid channel id" } });
                        ipc::write_frame(&mut w, ipc::FRAME, &err).await.unwrap();
                        continue;
                    }
                    channel()
                }
                "SELECT_VOICE_CHANNEL" => {
                    joined = !msg["args"]["channel_id"].is_null();
                    if joined {
                        assert_eq!(msg["args"]["channel_id"], "100");
                    }
                    let data = if joined { channel() } else { Value::Null };
                    let evt = json!({ "cmd": "DISPATCH", "evt": "VOICE_CHANNEL_SELECT", "data": { "channel_id": data.get("id") } });
                    ipc::write_frame(&mut w, ipc::FRAME, &evt).await.unwrap();
                    data
                }
                "SET_USER_VOICE_SETTINGS" => {
                    let a = &msg["args"];
                    json!({ "user_id": a["user_id"], "volume": a.get("volume").cloned().unwrap_or(json!(100.0)), "mute": a.get("mute").cloned().unwrap_or(json!(false)) })
                }
                "GET_VOICE_SETTINGS" => json!({ "mute": mute, "deaf": false }),
                "SUBSCRIBE" | "UNSUBSCRIBE" => {
                    subs += 1;
                    json!({ "evt": msg["evt"] })
                }
                "SET_VOICE_SETTINGS" => {
                    if let Some(m) = msg["args"]["mute"].as_bool() {
                        mute = m;
                    }
                    json!({ "mute": mute, "deaf": false })
                }
                other => panic!("unexpected {other}"),
            };
            ipc::write_frame(&mut w, ipc::FRAME, &json!({ "cmd": cmd, "nonce": nonce, "data": data }))
                .await
                .unwrap();
            if cmd == "SUBSCRIBE" && subs == 7 {
                let evt = json!({ "cmd": "DISPATCH", "evt": "SPEAKING_START", "data": { "user_id": "2" } });
                ipc::write_frame(&mut w, ipc::FRAME, &evt).await.unwrap();
            }
            if cmd == "SET_VOICE_SETTINGS" {
                break;
            }
        }
    }
}

async fn wait(rx: &mut watch::Receiver<DiscordState>, what: &str, f: impl FnMut(&DiscordState) -> bool) {
    let ok = tokio::time::timeout(Duration::from_secs(10), rx.wait_for(f)).await.is_ok();
    assert!(ok, "timed out waiting for {what}: {:?}", rx.borrow());
}

#[tokio::test(flavor = "multi_thread")]
async fn full_flow_against_a_fake_discord() {
    let dir = std::env::temp_dir().join(format!("discord-fake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let arrpc = UnixListener::bind(dir.join("discord-ipc-0")).unwrap();
    let listener = UnixListener::bind(dir.join("discord-ipc-1")).unwrap();
    let (authorizes, sessions, exchanges) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let arrpc_hits = Arc::new(AtomicUsize::new(0));
    tokio::spawn(fake_arrpc(arrpc, arrpc_hits.clone()));
    tokio::spawn(fake_discord(listener, authorizes.clone(), sessions.clone()));

    let mut cfg = Config::new("12345".into(), "sekrit".into());
    cfg.runtime_dir = Some(dir.clone());
    cfg.token_file = dir.join("state/discord-token.json");
    cfg.token_url = token_server(exchanges.clone());
    cfg.retry = Duration::from_millis(200);
    cfg.favourites = vec!["100".into(), "gone".into()];

    let d = Discord::spawn(cfg.clone());
    let mut rx = d.subscribe();
    wait(&mut rx, "ready in a channel", |s| s.status == Status::Ready && s.members.len() == 2).await;
    let s = rx.borrow().clone();
    assert_eq!(s.user.as_deref(), Some("Me"));
    assert_eq!(s.channel.as_ref().unwrap().name, "hangout");
    assert!(s.members[1].muted);
    wait(&mut rx, "speaking event", |s| s.members.get(1).is_some_and(|m| m.speaking)).await;
    assert!(std::fs::read_to_string(&cfg.token_file).unwrap().contains("\"tok\""));
    assert!(arrpc_hits.load(Ordering::SeqCst) >= 1, "tried the arrpc socket first");
    wait(&mut rx, "favourites", |s| s.favourites.len() == 1).await;
    assert_eq!(rx.borrow().favourites[0].people, 2);

    d.send(Command::Leave).await.unwrap();
    wait(&mut rx, "left", |s| s.channel.is_none() && s.members.is_empty()).await;
    assert_eq!(rx.borrow().last_channel.as_ref().unwrap().name, "hangout");
    d.send(Command::Join("100".into())).await.unwrap();
    wait(&mut rx, "rejoined", |s| s.channel.is_some() && s.members.len() == 2).await;

    d.send(Command::SetUserVolume("2".into(), 150.0)).await.unwrap();
    wait(&mut rx, "owl louder", |s| s.members[1].volume == 150.0).await;
    d.send(Command::ToggleUserMute("2".into())).await.unwrap();
    wait(&mut rx, "owl muted for me", |s| s.members[1].local_mute).await;

    d.send(Command::ToggleMute).await.unwrap();
    wait(&mut rx, "muted", |s| s.self_mute).await;

    wait(&mut rx, "reconnected", |s| s.status == Status::Ready && !s.self_mute).await;
    assert!(sessions.load(Ordering::SeqCst) >= 2);
    assert_eq!(authorizes.load(Ordering::SeqCst), 1, "second session reuses the saved token");
    assert_eq!(exchanges.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn no_discord_means_no_client() {
    let dir = std::env::temp_dir().join(format!("discord-none-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut cfg = Config::new("1".into(), "s".into());
    cfg.runtime_dir = Some(dir.clone());
    cfg.retry = Duration::from_millis(50);
    let d = Discord::spawn(cfg);
    let mut rx = d.subscribe();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rx.borrow_and_update().status, Status::NoClient);
    std::fs::remove_dir_all(dir).unwrap();
}
