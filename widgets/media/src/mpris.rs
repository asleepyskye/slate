use std::collections::HashMap;
use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::mpsc;
use zbus::fdo::{DBusProxy, PropertiesProxy};
use zbus::message::Type;
use zbus::names::InterfaceName;
use zbus::{Connection, MatchRule, MessageStream, ObjectPath, OwnedVariant, Variant};

use crate::state::{Caps, Repeat, Status, Track};

pub const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
pub trait Player {
    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;
    fn seek(&self, offset: i64) -> zbus::Result<()>;
    fn set_position(&self, track_id: &ObjectPath<'_>, position: i64) -> zbus::Result<()>;
    #[zbus(property)]
    fn volume(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn set_volume(&self, value: f64) -> zbus::Result<()>;
    #[zbus(property)]
    fn shuffle(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_shuffle(&self, value: bool) -> zbus::Result<()>;
    #[zbus(property)]
    fn loop_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_loop_status(&self, value: &str) -> zbus::Result<()>;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    pub identity: String,
    pub status: Status,
    pub track: Track,
    pub position: Duration,
    pub rate: f64,
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub volume: Option<f64>,
    pub caps: Caps,
}

#[derive(Debug)]
pub enum Event {
    Upsert { name: String, player: Player },
    Seeked { name: String, position: Duration },
    Removed { name: String },
}

fn unwrap<'a>(v: &'a Variant<'a>) -> &'a Variant<'a> {
    match v {
        Variant::Variant(inner) => unwrap(inner),
        v => v,
    }
}

fn as_str(v: &Variant<'_>) -> Option<String> {
    match unwrap(v) {
        Variant::Str(s) => Some(s.to_string()),
        Variant::ObjectPath(p) => Some(p.to_string()),
        _ => None,
    }
}

fn as_i64(v: &Variant<'_>) -> Option<i64> {
    match unwrap(v) {
        Variant::I64(x) => Some(*x),
        Variant::U64(x) => i64::try_from(*x).ok(),
        Variant::I32(x) => Some(*x as i64),
        Variant::U32(x) => Some(*x as i64),
        Variant::F64(x) => Some(*x as i64),
        _ => None,
    }
}

fn as_f64(v: &Variant<'_>) -> Option<f64> {
    match unwrap(v) {
        Variant::F64(x) => Some(*x),
        v => as_i64(v).map(|x| x as f64),
    }
}

fn as_bool(v: &Variant<'_>) -> Option<bool> {
    match unwrap(v) {
        Variant::Bool(b) => Some(*b),
        _ => None,
    }
}

fn as_str_list(v: &Variant<'_>) -> Vec<String> {
    match unwrap(v) {
        Variant::Array(a) => a.inner().iter().filter_map(as_str).collect(),
        v => as_str(v).into_iter().collect(),
    }
}

fn micros(us: i64) -> Duration {
    Duration::from_micros(us.max(0) as u64)
}

pub fn parse_metadata(v: &Variant<'_>) -> Track {
    let mut t = Track::default();
    let Variant::Dict(d) = unwrap(v) else {
        return t;
    };
    for (k, v) in d.iter() {
        let Some(k) = as_str(k) else { continue };
        match k.as_str() {
            "mpris:trackid" => t.id = as_str(v),
            "xesam:title" => t.title = as_str(v).unwrap_or_default(),
            "xesam:artist" => t.artists = as_str_list(v),
            "xesam:album" => t.album = as_str(v).unwrap_or_default(),
            "mpris:length" => t.length = as_i64(v).filter(|x| *x > 0).map(micros),
            "mpris:artUrl" => t.art_url = as_str(v).filter(|s| !s.is_empty()),
            _ => {}
        }
    }
    t
}

pub fn parse_player(
    root: &HashMap<String, OwnedVariant>,
    props: &HashMap<String, OwnedVariant>,
) -> Player {
    let get = |k: &str| props.get(k).map(|v| &**v);
    let flag = |k: &str| get(k).and_then(as_bool).unwrap_or(false);
    Player {
        identity: root
            .get("Identity")
            .and_then(|v| as_str(v))
            .unwrap_or_default(),
        status: get("PlaybackStatus")
            .and_then(as_str)
            .map(|s| Status::parse(&s))
            .unwrap_or_default(),
        track: get("Metadata").map(parse_metadata).unwrap_or_default(),
        position: get("Position").and_then(as_i64).map(micros).unwrap_or_default(),
        rate: get("Rate").and_then(as_f64).unwrap_or(1.0),
        shuffle: get("Shuffle").and_then(as_bool),
        repeat: get("LoopStatus")
            .and_then(as_str)
            .and_then(|s| Repeat::from_mpris(&s)),
        volume: get("Volume").and_then(as_f64),
        caps: Caps {
            play: flag("CanPlay"),
            pause: flag("CanPause"),
            next: flag("CanGoNext"),
            previous: flag("CanGoPrevious"),
            seek: flag("CanSeek"),
            control: flag("CanControl"),
        },
    }
}

async fn fetch(conn: &Connection, name: &str) -> zbus::Result<Player> {
    let props = PropertiesProxy::builder(conn)
        .destination(name.to_owned())
        .path(PATH)
        .build()
        .await?;
    let player = props
        .get_all(InterfaceName::from_static_str_unchecked(PLAYER_IFACE))
        .await?;
    let root = props
        .get_all(InterfaceName::from_static_str_unchecked(ROOT_IFACE))
        .await
        .unwrap_or_default();
    Ok(parse_player(&root, &player))
}

async fn refresh(conn: &Connection, name: &str, tx: &mpsc::Sender<Event>) {
    match fetch(conn, name).await {
        Ok(player) => {
            let _ = tx
                .send(Event::Upsert {
                    name: name.to_owned(),
                    player,
                })
                .await;
        }
        Err(e) => tracing::debug!("mpris: refresh {name} failed: {e}"),
    }
}

fn wanted(name: &str, ignore: &[String]) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|suffix| !ignore.iter().any(|i| suffix == i || suffix.starts_with(&format!("{i}."))))
}

pub async fn watch(
    conn: Connection,
    tx: mpsc::Sender<Event>,
    ignore: Vec<String>,
) -> anyhow::Result<()> {
    let dbus = DBusProxy::new(&conn).await?;
    let mut owners = dbus.receive_name_owner_changed().await?;
    let changed = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .path(PATH)
        .build()?;
    let seeked = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(PLAYER_IFACE)
        .member("Seeked")
        .path(PATH)
        .build()?;
    let mut changed = MessageStream::for_match_rule(changed, &conn, None).await?;
    let mut seeked = MessageStream::for_match_rule(seeked, &conn, None).await?;

    let mut owner_of: HashMap<String, String> = HashMap::new();
    for name in dbus.list_names().await? {
        if !wanted(&name, &ignore) {
            continue;
        }
        if let Ok(owner) = dbus.get_name_owner(name.as_ref()).await {
            owner_of.insert(owner.to_string(), name.to_string());
            refresh(&conn, &name, &tx).await;
        }
    }

    loop {
        tokio::select! {
            Some(sig) = owners.next() => {
                let args = sig.args()?;
                let name = args.name().to_string();
                if !wanted(&name, &ignore) {
                    continue;
                }
                if let Some(old) = args.old_owner().as_ref() {
                    owner_of.remove(old.as_str());
                }
                match args.new_owner().as_ref() {
                    Some(new) => {
                        owner_of.insert(new.to_string(), name.clone());
                        refresh(&conn, &name, &tx).await;
                    }
                    None => {
                        let _ = tx.send(Event::Removed { name }).await;
                    }
                }
            }
            Some(msg) = changed.next() => {
                let Ok(msg) = msg else { continue };
                let hdr = msg.header();
                let Some(name) = hdr.sender().and_then(|s| owner_of.get(s.as_str())) else {
                    continue;
                };
                let Ok((iface, _, _)) = msg
                    .body()
                    .deserialize::<(String, HashMap<String, OwnedVariant>, Vec<String>)>()
                else {
                    continue;
                };
                if iface == PLAYER_IFACE || iface == ROOT_IFACE {
                    refresh(&conn, name, &tx).await;
                }
            }
            Some(msg) = seeked.next() => {
                let Ok(msg) = msg else { continue };
                let hdr = msg.header();
                let Some(name) = hdr.sender().and_then(|s| owner_of.get(s.as_str())) else {
                    continue;
                };
                if let Ok(us) = msg.body().deserialize::<i64>() {
                    let _ = tx
                        .send(Event::Seeked { name: name.clone(), position: micros(us) })
                        .await;
                }
            }
            else => break,
        }
    }
    Ok(())
}

pub async fn proxy<'a>(conn: &Connection, name: &'a str) -> zbus::Result<PlayerProxy<'a>> {
    PlayerProxy::builder(conn)
        .destination(name)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

pub async fn seek_to(
    p: &PlayerProxy<'_>,
    track_id: Option<&str>,
    current: Duration,
    target: Duration,
) -> zbus::Result<()> {
    match track_id.and_then(|id| ObjectPath::try_from(id).ok()) {
        Some(id) => p.set_position(&id, target.as_micros() as i64).await,
        None => {
            let offset = target.as_micros() as i64 - current.as_micros() as i64;
            p.seek(offset).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ov(v: Variant<'static>) -> OwnedVariant {
        OwnedVariant::try_from(v).unwrap()
    }

    fn metadata() -> Variant<'static> {
        let mut m: HashMap<String, Variant<'static>> = HashMap::new();
        m.insert(
            "mpris:trackid".into(),
            Variant::ObjectPath(ObjectPath::try_from("/org/mpris/track/7").unwrap()),
        );
        m.insert("xesam:title".into(), Variant::from("bad idea right?"));
        m.insert(
            "xesam:artist".into(),
            Variant::from(vec!["olivia".to_string(), "someone".to_string()]),
        );
        m.insert("xesam:album".into(), Variant::from("guts"));
        m.insert("mpris:length".into(), Variant::U64(184_000_000));
        m.insert("mpris:artUrl".into(), Variant::from("file:///tmp/a.png"));
        Variant::from(m)
    }

    #[test]
    fn parses_metadata() {
        let t = parse_metadata(&metadata());
        assert_eq!(t.id.as_deref(), Some("/org/mpris/track/7"));
        assert_eq!(t.title, "bad idea right?");
        assert_eq!(t.artists, ["olivia", "someone"]);
        assert_eq!(t.artist(), "olivia, someone");
        assert_eq!(t.album, "guts");
        assert_eq!(t.length, Some(Duration::from_secs(184)));
        assert_eq!(t.art_url.as_deref(), Some("file:///tmp/a.png"));
    }

    #[test]
    fn parses_player() {
        let mut props = HashMap::new();
        props.insert("PlaybackStatus".into(), ov(Variant::from("Playing")));
        props.insert("Metadata".into(), ov(metadata()));
        props.insert("Position".into(), ov(Variant::I64(12_500_000)));
        props.insert("LoopStatus".into(), ov(Variant::from("Track")));
        props.insert("Shuffle".into(), ov(Variant::Bool(true)));
        props.insert("Volume".into(), ov(Variant::F64(0.4)));
        props.insert("CanGoNext".into(), ov(Variant::Bool(true)));
        let mut root = HashMap::new();
        root.insert("Identity".into(), ov(Variant::from("Cider")));

        let p = parse_player(&root, &props);
        assert_eq!(p.identity, "Cider");
        assert_eq!(p.status, Status::Playing);
        assert_eq!(p.position, Duration::from_millis(12_500));
        assert_eq!(p.rate, 1.0);
        assert_eq!(p.repeat, Some(Repeat::Track));
        assert_eq!(p.shuffle, Some(true));
        assert_eq!(p.volume, Some(0.4));
        assert!(p.caps.next && !p.caps.previous);
        assert_eq!(p.track.title, "bad idea right?");
    }

    #[test]
    fn ignores_players() {
        let ignore = vec!["playerctld".to_string()];
        assert!(!wanted("org.mpris.MediaPlayer2.playerctld", &ignore));
        assert!(!wanted("org.mpris.MediaPlayer2.playerctld.instance42", &ignore));
        assert!(wanted("org.mpris.MediaPlayer2.cider", &ignore));
        assert!(wanted("org.mpris.MediaPlayer2.playerctldx", &ignore));
        assert!(!wanted("org.freedesktop.Notifications", &ignore));
    }

    #[test]
    fn missing_everything_is_fine() {
        let p = parse_player(&HashMap::new(), &HashMap::new());
        assert_eq!(p.status, Status::Stopped);
        assert_eq!(p.track, Track::default());
        assert_eq!(p.shuffle, None);
    }
}
