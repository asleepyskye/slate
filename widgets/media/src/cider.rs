use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

use crate::state::{CiderExtras, LyricLine, QueueItem, Repeat, Track};

pub const DEFAULT_URL: &str = "http://localhost:10767";
const ART_SIZE: u32 = 600;
const UP_NEXT: usize = 5;

#[derive(Clone, Debug)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    token: Option<String>,
    warned: Arc<AtomicBool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Artwork {
    url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayParams {
    id: Option<Value>,
    catalog_id: Option<Value>,
    reporting_id: Option<Value>,
}

impl PlayParams {
    fn catalog_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for v in [&self.reporting_id, &self.catalog_id, &self.id].into_iter().flatten() {
            if let Some(id) = id_string(v)
                && !id.is_empty()
                && !id.starts_with("i.")
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
        ids
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NowPlayingInfo {
    name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration_in_millis: Option<f64>,
    current_playback_time: Option<f64>,
    in_library: Option<bool>,
    in_favorites: Option<bool>,
    shuffle_mode: Option<i64>,
    repeat_mode: Option<i64>,
    has_lyrics: Option<bool>,
    has_time_synced_lyrics: Option<bool>,
    artwork: Option<Artwork>,
    play_params: Option<PlayParams>,
}

#[derive(Debug, Deserialize)]
struct NowPlayingResponse {
    info: NowPlayingInfo,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub track: Track,
    pub position: Duration,
    pub playing: bool,
    pub volume: Option<f64>,
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub extras: CiderExtras,
}

pub fn art_url(template: &str, size: u32) -> String {
    template
        .replace("{w}", &size.to_string())
        .replace("{h}", &size.to_string())
        .replace("{f}", "jpg")
}

fn id_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

impl NowPlayingInfo {
    pub fn into_snapshot(self) -> Snapshot {
        let catalog_ids = self.play_params.as_ref().map(PlayParams::catalog_ids).unwrap_or_default();
        Snapshot {
            track: Track {
                id: self
                    .play_params
                    .and_then(|p| p.id)
                    .as_ref()
                    .and_then(id_string),
                title: self.name.unwrap_or_default(),
                artists: self.artist_name.into_iter().collect(),
                album: self.album_name.unwrap_or_default(),
                length: self
                    .duration_in_millis
                    .filter(|ms| *ms > 0.0)
                    .map(|ms| Duration::from_secs_f64(ms / 1000.0)),
                art_url: self
                    .artwork
                    .and_then(|a| a.url)
                    .filter(|u| !u.is_empty())
                    .map(|u| art_url(&u, ART_SIZE)),
            },
            position: Duration::from_secs_f64(self.current_playback_time.unwrap_or(0.0).max(0.0)),
            playing: false,
            volume: None,
            shuffle: self.shuffle_mode.map(|m| m != 0),
            repeat: self.repeat_mode.and_then(Repeat::from_cider),
            extras: CiderExtras {
                liked: self.in_favorites,
                in_library: self.in_library,
                has_lyrics: self.has_lyrics.unwrap_or(false),
                has_synced_lyrics: self.has_time_synced_lyrics.unwrap_or(false),
                catalog_ids,
                queue: Vec::new(),
                lyrics: None,
            },
        }
    }
}

fn item_field<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item.get("attributes")
        .and_then(|a| a.get(key))
        .or_else(|| item.get(key))
        .and_then(Value::as_str)
}

fn item_id(item: &Value) -> Option<String> {
    item.get("attributes")
        .and_then(|a| a.get("playParams"))
        .or_else(|| item.get("playParams"))
        .and_then(|p| p.get("id"))
        .or_else(|| item.get("id"))
        .and_then(id_string)
}

fn parse_ttml_time(t: &str) -> Option<Duration> {
    let t = t.trim().trim_end_matches('s');
    let mut secs = 0.0f64;
    for part in t.split(':') {
        secs = secs * 60.0 + part.parse::<f64>().ok()?;
    }
    (secs >= 0.0).then(|| Duration::from_secs_f64(secs))
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')?;
    Some(&tag[start..start + end])
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

pub fn parse_ttml(ttml: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    let mut rest = ttml;
    while let Some(open) = rest.find("<p ") {
        rest = &rest[open..];
        let Some(tag_end) = rest.find('>') else { break };
        let tag = &rest[..tag_end];
        let Some(close) = rest.find("</p>") else { break };
        let body = &rest[tag_end + 1..close];
        let start = attr(tag, "begin").and_then(parse_ttml_time);
        let end = attr(tag, "end").and_then(parse_ttml_time);
        let text = unescape(strip_tags(body).trim());
        if let (Some(start), Some(end)) = (start, end)
            && !text.is_empty()
        {
            lines.push(LyricLine { start, end, text });
        }
        rest = &rest[close + 4..];
    }
    lines.sort_by_key(|l| l.start);
    lines
}

pub fn up_next(queue: &Value, current: Option<&str>) -> Vec<QueueItem> {
    let Some(items) = queue.as_array() else {
        return Vec::new();
    };
    let start = current
        .and_then(|id| items.iter().position(|i| item_id(i).as_deref() == Some(id)))
        .map(|i| i + 1)
        .unwrap_or(0);
    items[start.min(items.len())..]
        .iter()
        .filter_map(|i| {
            Some(QueueItem {
                title: item_field(i, "name")?.to_owned(),
                artist: item_field(i, "artistName").unwrap_or_default().to_owned(),
            })
        })
        .take(UP_NEXT)
        .collect()
}

impl Client {
    pub fn new(base: impl Into<String>, token: Option<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(2))
                .build()
                .expect("reqwest client"),
            base: base.into().trim_end_matches('/').to_owned(),
            token,
            warned: Arc::new(AtomicBool::new(false)),
        }
    }

    fn req(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let r = self
            .http
            .request(method, format!("{}/api/v1/playback{path}", self.base));
        match &self.token {
            Some(t) => r.header("apptoken", t),
            None => r,
        }
    }

    async fn get(&self, path: &str) -> anyhow::Result<Value> {
        Ok(self
            .req(Method::GET, path)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn post(&self, path: &str, body: Option<Value>) -> anyhow::Result<()> {
        let r = self.req(Method::POST, path);
        let r = match body {
            Some(b) => r.json(&b),
            None => r,
        };
        r.send().await?.error_for_status()?;
        Ok(())
    }

    pub async fn active(&self) -> bool {
        match self.req(Method::GET, "/active").send().await {
            Ok(r) if r.status().is_success() => true,
            Ok(r) => {
                let s = r.status();
                if matches!(s.as_u16(), 401 | 403) && !self.warned.swap(true, Ordering::Relaxed) {
                    let why = if self.token.is_some() { "rejected the token" } else { "needs a token" };
                    tracing::warn!(
                        "cider: {why} ({s}), so slate only sees it as a basic media player (no lyrics, likes or queue). \
                         copy the token from cider's settings → connectivity and set [cider] token_file in the config"
                    );
                }
                tracing::debug!("cider: /active returned {s}");
                false
            }
            Err(_) => false,
        }
    }

    pub async fn snapshot(&self) -> anyhow::Result<Snapshot> {
        let np: NowPlayingResponse = serde_json::from_value(self.get("/now-playing").await?)?;
        let mut snap = np.info.into_snapshot();
        snap.playing = self
            .get("/is-playing")
            .await?
            .get("is_playing")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        snap.volume = self
            .get("/volume")
            .await
            .ok()
            .and_then(|v| v.get("volume").and_then(Value::as_f64));
        Ok(snap)
    }

    pub async fn queue(&self, current: Option<&str>) -> anyhow::Result<Vec<QueueItem>> {
        Ok(up_next(&self.get("/queue").await?, current))
    }

    pub async fn lyrics(&self, id: &str, storefront: &str) -> anyhow::Result<Vec<LyricLine>> {
        let r: Value = self
            .http
            .post(format!("{}/api/v1/amapi/run-v3", self.base))
            .timeout(Duration::from_secs(8))
            .header("apptoken", self.token.clone().unwrap_or_default())
            .json(&json!({ "path": format!("/v1/catalog/{storefront}/songs/{id}/lyrics") }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let ttml = r
            .pointer("/data/data/0/attributes/ttml")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("no lyrics in response"))?;
        Ok(parse_ttml(ttml))
    }

    pub async fn lyrics_any(&self, ids: &[String], storefront: &str) -> anyhow::Result<Vec<LyricLine>> {
        let mut last = anyhow::anyhow!("no catalog id for this track");
        for id in ids {
            match self.lyrics(id, storefront).await {
                Ok(l) if !l.is_empty() => return Ok(l),
                Ok(_) => last = anyhow::anyhow!("empty lyrics for {id}"),
                Err(e) => last = e.context(format!("song {id}")),
            }
        }
        Err(last)
    }

    pub async fn play_pause(&self) -> anyhow::Result<()> {
        self.post("/playpause", None).await
    }
    pub async fn next(&self) -> anyhow::Result<()> {
        self.post("/next", None).await
    }
    pub async fn previous(&self) -> anyhow::Result<()> {
        self.post("/previous", None).await
    }
    pub async fn seek(&self, to: Duration) -> anyhow::Result<()> {
        self.post("/seek", Some(json!({ "position": to.as_secs_f64() })))
            .await
    }
    pub async fn set_volume(&self, v: f64) -> anyhow::Result<()> {
        self.post("/volume", Some(json!({ "volume": v.clamp(0.0, 1.0) })))
            .await
    }
    pub async fn toggle_shuffle(&self) -> anyhow::Result<()> {
        self.post("/toggle-shuffle", None).await
    }
    pub async fn toggle_repeat(&self) -> anyhow::Result<()> {
        self.post("/toggle-repeat", None).await
    }
    pub async fn set_rating(&self, rating: i8) -> anyhow::Result<()> {
        self.post("/set-rating", Some(json!({ "rating": rating })))
            .await
    }
    pub async fn add_to_library(&self) -> anyhow::Result<()> {
        self.post("/add-to-library", None).await
    }
}

const LYRICS_TRIES: u32 = 5;
const LYRICS_RETRY: Duration = Duration::from_secs(5);
const GONE_AFTER: u32 = 3;

#[derive(Debug, Default)]
struct LyricsFetch {
    track: Option<String>,
    lines: Option<Arc<Vec<LyricLine>>>,
    attempts: u32,
    retry_at: Option<std::time::Instant>,
    none: bool,
}

impl LyricsFetch {
    fn want(&mut self, track: &Option<String>, has_lyrics: bool, now: std::time::Instant) -> bool {
        if self.track != *track {
            *self = Self {
                track: track.clone(),
                ..Self::default()
            };
        }
        has_lyrics
            && track.is_some()
            && self.lines.is_none()
            && !self.none
            && self.attempts < LYRICS_TRIES
            && self.retry_at.is_none_or(|t| now >= t)
    }

    fn got(&mut self, r: anyhow::Result<Vec<LyricLine>>, now: std::time::Instant) {
        self.attempts += 1;
        match r {
            Ok(l) if !l.is_empty() => self.lines = Some(Arc::new(l)),
            Ok(_) => self.none = true,
            Err(e) => {
                tracing::debug!("cider: lyrics attempt {} failed: {e}", self.attempts);
                self.retry_at = Some(now + LYRICS_RETRY);
            }
        }
    }
}

pub async fn poll(
    client: Client,
    interval: Duration,
    storefront: String,
    poke: Arc<Notify>,
    tx: mpsc::Sender<Option<Snapshot>>,
) {
    let mut queue_for: Option<Option<String>> = None;
    let mut queue = Vec::new();
    let mut lyrics = LyricsFetch::default();
    let mut failures = 0u32;
    loop {
        let snap = if client.active().await {
            match client.snapshot().await {
                Ok(s) => Some(s),
                Err(e) => {
                    tracing::debug!("cider: snapshot failed: {e}");
                    None
                }
            }
        } else {
            None
        };
        let snap = match snap {
            Some(mut s) => {
                failures = 0;
                if queue_for.as_ref() != Some(&s.track.id) {
                    queue = client
                        .queue(s.track.id.as_deref())
                        .await
                        .unwrap_or_default();
                    queue_for = Some(s.track.id.clone());
                }
                let now = std::time::Instant::now();
                if lyrics.want(&s.track.id, s.extras.has_lyrics, now) {
                    let r = client.lyrics_any(&s.extras.catalog_ids, &storefront).await;
                    lyrics.got(r, now);
                }
                s.extras.queue = queue.clone();
                s.extras.lyrics = lyrics.lines.clone();
                Some(s)
            }
            None => {
                failures += 1;
                if failures < GONE_AFTER {
                    tokio::select! {
                        _ = tokio::time::sleep(interval) => {}
                        _ = poke.notified() => {}
                    }
                    continue;
                }
                queue_for = None;
                None
            }
        };
        let wait = match &snap {
            Some(s) if s.playing => interval,
            Some(_) => interval * 3,
            None => interval * 5,
        };
        if tx.send(snap).await.is_err() {
            return;
        }
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = poke.notified() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW_PLAYING: &str = include_str!("../tests/fixtures/now-playing.json");
    const QUEUE: &str = include_str!("../tests/fixtures/queue.json");

    #[test]
    fn parses_now_playing() {
        let np: NowPlayingResponse = serde_json::from_str(NOW_PLAYING).unwrap();
        let s = np.info.into_snapshot();
        assert_eq!(s.track.title, "Espresso");
        assert_eq!(s.track.artist(), "Sabrina Carpenter");
        assert_eq!(s.track.album, "Espresso - Single");
        assert_eq!(s.track.id.as_deref(), Some("1738363766"));
        assert_eq!(s.track.length, Some(Duration::from_millis(175_459)));
        assert_eq!(s.position, Duration::from_secs_f64(42.5));
        assert_eq!(
            s.track.art_url.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/Music/x/600x600bb.jpg")
        );
        assert_eq!(s.shuffle, Some(false));
        assert_eq!(s.repeat, Some(Repeat::Playlist));
        assert_eq!(s.extras.liked, Some(true));
        assert_eq!(s.extras.in_library, Some(false));
        assert!(s.extras.has_lyrics && s.extras.has_synced_lyrics);
    }

    #[test]
    fn tolerates_sparse_now_playing() {
        let np: NowPlayingResponse =
            serde_json::from_str(r#"{"status":"ok","info":{"name":"x"}}"#).unwrap();
        let s = np.info.into_snapshot();
        assert_eq!(s.track.title, "x");
        assert_eq!(s.track.length, None);
        assert_eq!(s.repeat, None);
    }

    #[test]
    fn up_next_starts_after_current() {
        let q: Value = serde_json::from_str(QUEUE).unwrap();
        let next = up_next(&q, Some("1738363766"));
        assert_eq!(
            next.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
            ["Please Please Please", "Taste"]
        );
        assert_eq!(next[0].artist, "Sabrina Carpenter");

        let all = up_next(&q, Some("not-in-queue"));
        assert_eq!(all.len(), 4);
        assert_eq!(up_next(&Value::Null, None), Vec::new());
    }

    #[test]
    fn parses_line_timed_ttml() {
        let ttml = r#"<tt><body dur="00:01:00.000"><div begin="0.5" end="60">
            <p begin="00:00:00.500" end="00:00:02.250">first made-up line</p>
            <p begin="00:00:02.250" end="1:05.5">second &amp; <span begin="1">spanned</span> line</p>
            <p begin="bad" end="00:00:09.000">dropped, bad time</p>
            <p begin="00:00:09.000" end="00:00:10.000">   </p>
        </div></body></tt>"#;
        let lines = parse_ttml(ttml);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].start, Duration::from_millis(500));
        assert_eq!(lines[0].text, "first made-up line");
        assert_eq!(lines[1].text, "second & spanned line");
        assert_eq!(lines[1].end, Duration::from_millis(65_500));
    }

    #[test]
    fn library_tracks_use_catalog_ids_for_lyrics() {
        let lib: NowPlayingInfo = serde_json::from_value(json!({
            "name": "x",
            "hasLyrics": true,
            "playParams": { "catalogId": "1740856394", "id": "i.xrX58alSMxB0ApD", "isLibrary": true, "kind": "song", "reportingId": "1887716030" }
        }))
        .unwrap();
        let s = lib.into_snapshot();
        assert_eq!(s.track.id.as_deref(), Some("i.xrX58alSMxB0ApD"));
        assert_eq!(s.extras.catalog_ids, ["1887716030", "1740856394"]);

        let cat: NowPlayingInfo =
            serde_json::from_value(json!({ "playParams": { "id": 1738363766, "kind": "song" } })).unwrap();
        assert_eq!(cat.into_snapshot().extras.catalog_ids, ["1738363766"]);
    }

    #[test]
    fn lyrics_fetch_retries_then_gives_up() {
        let t0 = std::time::Instant::now();
        let id = Some("1".to_string());
        let mut f = LyricsFetch::default();
        assert!(f.want(&id, true, t0));
        f.got(Err(anyhow::anyhow!("slow")), t0);
        assert!(!f.want(&id, true, t0 + Duration::from_secs(1)));
        assert!(f.want(&id, true, t0 + LYRICS_RETRY));
        for i in 1..LYRICS_TRIES {
            f.got(Err(anyhow::anyhow!("slow")), t0 + LYRICS_RETRY * i);
        }
        assert!(!f.want(&id, true, t0 + Duration::from_secs(600)), "gives up after {LYRICS_TRIES}");
        let other = Some("2".to_string());
        assert!(f.want(&other, true, t0), "a new track starts over");
        assert!(!f.want(&other, false, t0), "no lyrics flag, no fetch");
        f.got(Ok(vec![LyricLine { start: Duration::ZERO, end: Duration::from_secs(1), text: "x".into() }]), t0);
        assert!(f.lines.is_some() && !f.want(&other, true, t0 + Duration::from_secs(60)));
        let mut empty = LyricsFetch::default();
        empty.want(&id, true, t0);
        empty.got(Ok(Vec::new()), t0);
        assert!(!empty.want(&id, true, t0 + Duration::from_secs(60)), "empty lyrics aren't retried");
    }

    #[test]
    fn art_template() {
        assert_eq!(art_url("a/{w}x{h}bb.{f}", 300), "a/300x300bb.jpg");
        assert_eq!(art_url("a/plain.jpg", 300), "a/plain.jpg");
    }
}
