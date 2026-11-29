use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl Status {
    pub fn parse(s: &str) -> Self {
        match s {
            "Playing" => Self::Playing,
            "Paused" => Self::Paused,
            _ => Self::Stopped,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Off,
    Track,
    Playlist,
}

impl Repeat {
    pub fn from_mpris(s: &str) -> Option<Self> {
        Some(match s {
            "None" => Self::Off,
            "Track" => Self::Track,
            "Playlist" => Self::Playlist,
            _ => return None,
        })
    }
    pub fn to_mpris(self) -> &'static str {
        match self {
            Self::Off => "None",
            Self::Track => "Track",
            Self::Playlist => "Playlist",
        }
    }
    pub fn from_cider(v: i64) -> Option<Self> {
        Some(match v {
            0 => Self::Off,
            1 => Self::Track,
            2 => Self::Playlist,
            _ => return None,
        })
    }
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Playlist,
            Self::Playlist => Self::Track,
            Self::Track => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub pos: Duration,
    pub at: Instant,
    pub rate: f64,
    pub playing: bool,
}

impl Position {
    pub fn new(pos: Duration, rate: f64, playing: bool) -> Self {
        Self {
            pos,
            at: Instant::now(),
            rate,
            playing,
        }
    }
    pub fn now(&self, length: Option<Duration>) -> Duration {
        let pos = if self.playing {
            self.pos + self.at.elapsed().mul_f64(self.rate.max(0.0))
        } else {
            self.pos
        };
        match length {
            Some(len) if !len.is_zero() => pos.min(len),
            _ => pos,
        }
    }
}

pub const POSITION_JITTER: Duration = Duration::from_millis(1500);

pub fn smooth_position(old: Option<&Position>, new: Position, same_track: bool) -> Position {
    let Some(old) = old else { return new };
    if !(same_track && old.playing && new.playing && (old.rate - new.rate).abs() < 1e-3) {
        return new;
    }
    let predicted = old.now(None);
    let diff = if predicted > new.pos {
        predicted - new.pos
    } else {
        new.pos - predicted
    };
    if diff < POSITION_JITTER { *old } else { new }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub play: bool,
    pub pause: bool,
    pub next: bool,
    pub previous: bool,
    pub seek: bool,
    pub control: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub id: Option<String>,
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub length: Option<Duration>,
    pub art_url: Option<String>,
}

impl Track {
    pub fn artist(&self) -> String {
        self.artists.join(", ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rating {
    Dislike,
    Unset,
    Like,
}

impl Rating {
    pub fn to_cider(self) -> i8 {
        match self {
            Self::Dislike => -1,
            Self::Unset => 0,
            Self::Like => 1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueueItem {
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub start: Duration,
    pub end: Duration,
    pub text: String,
}

pub fn current_line(lines: &[LyricLine], at: Duration) -> Option<usize> {
    lines.iter().rposition(|l| l.start <= at)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CiderExtras {
    pub liked: Option<bool>,
    pub in_library: Option<bool>,
    pub has_lyrics: bool,
    pub has_synced_lyrics: bool,
    pub catalog_ids: Vec<String>,
    pub queue: Vec<QueueItem>,
    pub lyrics: Option<Arc<Vec<LyricLine>>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlayerId {
    Mpris(String),
    CiderRpc,
}

impl fmt::Display for PlayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mpris(name) => f.write_str(name.strip_prefix(crate::mpris::PREFIX).unwrap_or(name)),
            Self::CiderRpc => f.write_str("cider (rpc)"),
        }
    }
}

#[derive(Clone)]
pub struct Art {
    pub url: String,
    pub image: Arc<image::RgbaImage>,
}

impl PartialEq for Art {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url && Arc::ptr_eq(&self.image, &other.image)
    }
}

impl fmt::Debug for Art {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Art")
            .field("url", &self.url)
            .field("size", &self.image.dimensions())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub player: PlayerId,
    pub identity: String,
    pub status: Status,
    pub track: Track,
    pub art: Option<Art>,
    pub position: Position,
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub volume: Option<f64>,
    pub caps: Caps,
    pub cider: Option<CiderExtras>,
}

impl NowPlaying {
    pub fn position(&self) -> Duration {
        self.position.now(self.track.length)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub active: Option<NowPlaying>,
    pub players: Vec<(PlayerId, String)>,
}

#[derive(Clone, Debug)]
pub(crate) struct Candidate {
    pub id: PlayerId,
    pub status: Status,
    pub last_active: Instant,
}

pub(crate) fn pick(cands: &[Candidate], pinned: Option<&PlayerId>) -> Option<PlayerId> {
    if let Some(p) = pinned.filter(|p| cands.iter().any(|c| &c.id == *p)) {
        return Some(p.clone());
    }
    cands
        .iter()
        .max_by_key(|c| (c.status == Status::Playing, c.last_active))
        .map(|c| c.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(name: &str, status: Status, ago: u64) -> Candidate {
        Candidate {
            id: PlayerId::Mpris(name.into()),
            status,
            last_active: Instant::now() - Duration::from_secs(ago),
        }
    }

    #[test]
    fn position_paused_holds() {
        let mut p = Position::new(Duration::from_secs(30), 1.0, false);
        p.at -= Duration::from_secs(5);
        assert_eq!(p.now(None), Duration::from_secs(30));
    }

    #[test]
    fn position_playing_advances_and_clamps() {
        let mut p = Position::new(Duration::from_secs(30), 1.0, true);
        p.at -= Duration::from_secs(5);
        let now = p.now(None);
        assert!(now >= Duration::from_secs(35) && now < Duration::from_secs(36));
        assert_eq!(p.now(Some(Duration::from_secs(32))), Duration::from_secs(32));

        p.rate = 2.0;
        assert!(p.now(None) >= Duration::from_secs(40));
    }

    #[test]
    fn small_position_reports_dont_reset_playback() {
        let mut old = Position::new(Duration::from_secs(10), 1.0, true);
        old.at -= Duration::from_secs(5);
        let lagging = Position::new(Duration::from_millis(14_400), 1.0, true);
        assert_eq!(smooth_position(Some(&old), lagging, true), old);
        let seek = Position::new(Duration::from_secs(60), 1.0, true);
        assert_eq!(smooth_position(Some(&old), seek, true), seek);
        assert_eq!(smooth_position(Some(&old), lagging, false), lagging);
        let paused = Position::new(Duration::from_millis(14_400), 1.0, false);
        assert_eq!(smooth_position(Some(&old), paused, true), paused);
        assert_eq!(smooth_position(None, lagging, true), lagging);
    }

    #[test]
    fn repeat_cycles_back_to_off() {
        let mut r = Repeat::Off;
        for _ in 0..3 {
            r = r.next();
        }
        assert_eq!(r, Repeat::Off);
        for r in [Repeat::Off, Repeat::Track, Repeat::Playlist] {
            assert_eq!(Repeat::from_mpris(r.to_mpris()), Some(r));
        }
    }

    #[test]
    fn pick_prefers_playing_then_recent() {
        let cands = [
            cand("a", Status::Paused, 1),
            cand("b", Status::Playing, 100),
            cand("c", Status::Playing, 10),
        ];
        assert_eq!(pick(&cands, None), Some(PlayerId::Mpris("c".into())));

        let paused = [cand("a", Status::Paused, 50), cand("b", Status::Stopped, 5)];
        assert_eq!(pick(&paused, None), Some(PlayerId::Mpris("b".into())));

        assert_eq!(pick(&[], None), None);
    }

    #[test]
    fn current_line_tracks_position() {
        let l = |s: u64, e: u64| LyricLine {
            start: Duration::from_secs(s),
            end: Duration::from_secs(e),
            text: String::new(),
        };
        let lines = [l(2, 4), l(4, 7), l(9, 12)];
        assert_eq!(current_line(&lines, Duration::from_secs(1)), None);
        assert_eq!(current_line(&lines, Duration::from_secs(3)), Some(0));
        assert_eq!(current_line(&lines, Duration::from_secs(8)), Some(1));
        assert_eq!(current_line(&lines, Duration::from_secs(60)), Some(2));
    }

    #[test]
    fn pick_respects_pin_only_if_present() {
        let cands = [cand("a", Status::Paused, 1), cand("b", Status::Playing, 1)];
        let a = PlayerId::Mpris("a".into());
        assert_eq!(pick(&cands, Some(&a)), Some(a));
        let gone = PlayerId::Mpris("gone".into());
        assert_eq!(pick(&cands, Some(&gone)), Some(PlayerId::Mpris("b".into())));
    }
}
