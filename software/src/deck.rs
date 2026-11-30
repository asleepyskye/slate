use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, FontWeight, ImageSource, IntoElement, ObjectFit, ParentElement,
    PathBuilder, Render, linear_color_stop, linear_gradient, RenderImage, Rgba, SharedString, Styled, StyledImage, Window, canvas,
    div, img, point, px, relative, rgb, rgba, svg,
};

use crate::assets;
use crate::config::{
    Background, Config, Layout, MediaAccent, Metric, Page, TileConfig, TileKind, expand_home, hex,
};
use crate::plugins::Plugins;
use crate::services::{RunHandle, Services, run_label};
use crate::touch::{Dir, Gesture, P};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, p: P) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }
    pub fn local(&self, p: P) -> P {
        P::new(p.x - self.x, p.y - self.y)
    }
    fn grow(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
}

pub fn tile_rect(cfg: &Config, t: &TileConfig) -> Rect {
    let g = &cfg.grid;
    let cw = (cfg.width as f32 - 2.0 * g.padding - (g.cols - 1) as f32 * g.gap) / g.cols as f32;
    let ch = (cfg.height as f32 - 2.0 * g.padding - (g.rows - 1) as f32 * g.gap) / g.rows as f32;
    let [x, y] = t.at;
    let [w, h] = t.size;
    Rect {
        x: g.padding + x as f32 * (cw + g.gap),
        y: g.padding + y as f32 * (ch + g.gap),
        w: w as f32 * cw + (w - 1) as f32 * g.gap,
        h: h as f32 * ch + (h - 1) as f32 * g.gap,
    }
}

#[derive(Clone, Copy)]
struct Colors {
    bg: u32,
    tile: u32,
    active: u32,
    text: u32,
    muted: u32,
    accent: u32,
    warn: u32,
}

fn alpha(c: u32, a: f32) -> Rgba {
    rgba((c << 8) | (a.clamp(0.0, 1.0) * 255.0) as u32)
}

fn rgb_to_hsl(c: u32) -> (f32, f32, f32) {
    let r = ((c >> 16) & 0xff) as f32 / 255.0;
    let g = ((c >> 8) & 0xff) as f32 / 255.0;
    let b = (c & 0xff) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> u32 {
    let f = |n: f32| {
        let k = (n + h * 12.0) % 12.0;
        let a = s * l.min(1.0 - l);
        let v = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (v.clamp(0.0, 1.0) * 255.0).round() as u32
    };
    (f(0.0) << 16) | (f(8.0) << 8) | f(4.0)
}

fn art_accent(img: &image::RgbaImage) -> u32 {
    const BINS: usize = 18;
    let small = image::imageops::thumbnail(img, 24, 24);
    let mut weight = [0.0f32; BINS];
    let mut sum = [[0.0f32; 3]; BINS];
    for p in small.pixels() {
        let c = ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32;
        let (h, s, l) = rgb_to_hsl(c);
        if s < 0.2 || !(0.15..=0.9).contains(&l) {
            continue;
        }
        let w = s * (1.0 - (l - 0.5).abs());
        let b = ((h * BINS as f32) as usize).min(BINS - 1);
        weight[b] += w;
        for (i, ch) in [p[0], p[1], p[2]].into_iter().enumerate() {
            sum[b][i] += ch as f32 * w;
        }
    }
    let Some(best) = (0..BINS)
        .filter(|&b| weight[b] > 0.0)
        .max_by(|&a, &b| weight[a].total_cmp(&weight[b]))
    else {
        return 0xe8e6ea;
    };
    let avg = |i: usize| (sum[best][i] / weight[best]).round() as u32;
    let (h, s, _) = rgb_to_hsl((avg(0) << 16) | (avg(1) << 8) | avg(2));
    hsl_to_rgb(h, s.max(0.55), 0.72)
}

fn to_bgra(mut img: image::RgbaImage) -> Arc<RenderImage> {
    for px in img.pixels_mut() {
        px.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

fn load_background(b: &Background) -> Option<Arc<RenderImage>> {
    let path = expand_home(b.image.as_ref()?);
    let img = match image::open(&path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("background: couldn't load {}: {e}", path.display());
            return None;
        }
    };
    let filled = img
        .resize_to_fill(W as u32, H as u32, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let mut out = if b.blur {
        let tiny = image::imageops::resize(&filled, 32, 18, image::imageops::FilterType::Triangle);
        image::imageops::resize(&tiny, W as u32 / 2, H as u32 / 2, image::imageops::FilterType::CatmullRom)
    } else {
        filled
    };
    let keep = 1.0 - b.dim.clamp(0.0, 1.0);
    for p in out.pixels_mut() {
        for c in 0..3 {
            p[c] = (p[c] as f32 * keep) as u8;
        }
    }
    Some(to_bgra(out))
}

fn backdrop(art: &image::RgbaImage, w: u32, h: u32) -> Arc<RenderImage> {
    let tiny = image::imageops::resize(art, 12, 12, image::imageops::FilterType::Triangle);
    let mut big = image::imageops::resize(&tiny, w / 4, h / 4, image::imageops::FilterType::CatmullRom);
    for p in big.pixels_mut() {
        for c in 0..3 {
            p[c] = (p[c] as f32 * 0.38) as u8;
        }
    }
    to_bgra(big)
}

struct Art {
    url: Option<String>,
    image: Option<Arc<RenderImage>>,
    backdrop: Option<Arc<RenderImage>>,
    accent: Option<u32>,
    stale: Vec<Arc<RenderImage>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Tile,
    Hero,
    Glance,
    Dock,
}

struct Placed {
    cfg: TileConfig,
    rect: Rect,
    run: RunHandle,
    style: Style,
    icon: Option<String>,
}

const SCENE_MARGIN: f32 = 32.0;
const DOCK_H: f32 = 76.0;
const DOCK_Y: f32 = H - SCENE_MARGIN - DOCK_H;
const HERO_RECT: Rect = Rect::new(SCENE_MARGIN, SCENE_MARGIN, 744.0, DOCK_Y - SCENE_MARGIN - 28.0);
const GLANCE_X: f32 = HERO_RECT.x + HERO_RECT.w + 44.0;
const GLANCE_W: f32 = W - SCENE_MARGIN - GLANCE_X;

fn dock_width(item: &crate::config::ItemConfig) -> f32 {
    let label = match &item.kind {
        TileKind::Command { label, .. } | TileKind::Page { label, .. } => label.chars().count(),
        TileKind::Mic => 5,
        TileKind::Discord => 7,
        _ => 6,
    };
    26.0 + 30.0 + 12.0 + label as f32 * 12.5 + 30.0
}

fn hero_layout(page: &Page) -> Vec<(Rect, Style, Option<String>)> {
    let mut out = Vec::new();
    if let Some(h) = &page.hero {
        out.push((HERO_RECT, Style::Hero, h.icon.clone()));
    }
    let n = page.glances.len().max(1) as f32;
    let row_h = (HERO_RECT.h / n).min(150.0);
    for (i, g) in page.glances.iter().enumerate() {
        out.push((
            Rect::new(GLANCE_X, HERO_RECT.y + i as f32 * row_h, GLANCE_W, row_h),
            Style::Glance,
            g.icon.clone(),
        ));
    }
    let mut x = SCENE_MARGIN;
    for d in &page.dock {
        let w = dock_width(d);
        out.push((Rect::new(x, DOCK_Y, w, DOCK_H), Style::Dock, d.icon.clone()));
        x += w + 16.0;
    }
    out
}

struct HeroMedia {
    art: Rect,
    text_x: f32,
    progress: Rect,
    prev: Rect,
    play: Rect,
    next: Rect,
}

fn hero_discord_buttons(r: Rect) -> (Rect, Rect) {
    let y = r.y + r.h - 36.0 - 84.0;
    (Rect::new(r.x + 36.0, y, 240.0, 84.0), Rect::new(r.x + 36.0 + 256.0, y, 240.0, 84.0))
}

fn round_avatar(src: &image::RgbaImage) -> Arc<RenderImage> {
    let s = 160;
    let mut img = image::imageops::resize(src, s, s, image::imageops::FilterType::Triangle);
    let r = s as f32 / 2.0;
    for (x, y, p) in img.enumerate_pixels_mut() {
        let d = ((x as f32 + 0.5 - r).powi(2) + (y as f32 + 0.5 - r).powi(2)).sqrt();
        p[3] = (p[3] as f32 * (r - d).clamp(0.0, 1.0)) as u8;
    }
    to_bgra(img)
}

fn name_color(id: &str) -> u32 {
    let mut h = id.bytes().fold(0x811c9dc5u32, |a, b| (a ^ b as u32).wrapping_mul(0x01000193));
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    hsl_to_rgb((h % 12) as f32 / 12.0, 0.42, 0.42)
}

fn hero_media_layout(r: Rect) -> HeroMedia {
    let pad = 36.0;
    let side = 280.0;
    let art = Rect::new(r.x + pad, r.y + pad, side, side);
    let cy = r.y + r.h - 72.0;
    let cx = r.x + r.w / 2.0;
    HeroMedia {
        art,
        text_x: art.x + side + 32.0,
        progress: Rect::new(r.x + pad, r.y + r.h - 158.0, r.w - 2.0 * pad, 6.0),
        prev: Rect::new(cx - 44.0 - 150.0, cy - 40.0, 80.0, 80.0),
        play: Rect::new(cx - 44.0, cy - 44.0, 88.0, 88.0),
        next: Rect::new(cx + 44.0 + 70.0, cy - 40.0, 80.0, 80.0),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Full {
    Media,
    Mixer,
    System,
    Clock,
    Discord,
    Plugin(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Anim {
    Page {
        from: f32,
        to: f32,
        start: Instant,
        dur: Duration,
    },
    Open {
        from: Rect,
        start: Instant,
        dur: Duration,
    },
    Close {
        to: Rect,
        view: (usize, Full),
        start: Instant,
        dur: Duration,
    },
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::new(lerp(a.x, b.x, t), lerp(a.y, b.y, t), lerp(a.w, b.w, t), lerp(a.h, b.h, t))
}

const FULL: Rect = Rect::new(0.0, 0.0, W, H);
const PAGE_ANIM: Duration = Duration::from_millis(240);
const LYRIC_ANIM: Duration = Duration::from_millis(420);
const LYRIC_SIZE: f32 = 40.0;
const LYRIC_LINE_H: f32 = LYRIC_SIZE * 1.2;
const LYRIC_GAP: f32 = 22.0;
const OPEN_ANIM: Duration = Duration::from_millis(260);
const CLOSE_ANIM: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq)]
enum DragTarget {
    Volume(u32),
    Seek,
}

const W: f32 = 1280.0;
const H: f32 = 720.0;
const BACK: Rect = Rect::new(20.0, 20.0, 72.0, 72.0);
const CONTENT: Rect = Rect::new(40.0, 112.0, W - 80.0, H - 112.0 - 36.0);
const STREAM_SETTLE: Duration = Duration::from_millis(1500);

const ART: Rect = Rect::new(72.0, 112.0, 496.0, 496.0);
const PANEL_X: f32 = 632.0;
const PANEL_W: f32 = W - PANEL_X - 72.0;
const PROGRESS: Rect = Rect::new(PANEL_X, 452.0, PANEL_W, 8.0);
const CONTROLS_Y: f32 = 512.0;
const SHUFFLE: Rect = Rect::new(PANEL_X - 8.0, CONTROLS_Y + 24.0, 64.0, 64.0);
const PREV: Rect = Rect::new(PANEL_X + 92.0, CONTROLS_Y, 112.0, 112.0);
const PLAY: Rect = Rect::new(PANEL_X + 232.0, CONTROLS_Y, 112.0, 112.0);
const NEXT: Rect = Rect::new(PANEL_X + 372.0, CONTROLS_Y, 112.0, 112.0);
const REPEAT: Rect = Rect::new(PANEL_X + PANEL_W - 56.0, CONTROLS_Y + 24.0, 64.0, 64.0);
const HEART: Rect = Rect::new(W - 112.0, 24.0, 72.0, 72.0);

#[derive(Clone, Copy, Debug)]
struct MediaLayout {
    art: Rect,
    info: Rect,
    progress: Rect,
    shuffle: Rect,
    prev: Rect,
    play: Rect,
    next: Rect,
    repeat: Rect,
    lyrics: Option<Rect>,
    icon: f32,
}

fn media_layout(lyrics: bool) -> MediaLayout {
    if !lyrics {
        return MediaLayout {
            art: ART,
            info: Rect::new(PANEL_X, ART.y + 8.0, PANEL_W, PROGRESS.y - ART.y - 40.0),
            progress: PROGRESS,
            shuffle: SHUFFLE,
            prev: PREV,
            play: PLAY,
            next: NEXT,
            repeat: REPEAT,
            lyrics: None,
            icon: 48.0,
        };
    }
    let x = 56.0;
    let w = 500.0;
    let side = 272.0;
    let y = 560.0;
    let b = 96.0;
    let mid = x + w / 2.0;
    MediaLayout {
        art: Rect::new(mid - side / 2.0, 104.0, side, side),
        info: Rect::new(x, 396.0, w, 70.0),
        progress: Rect::new(x, 494.0, w, 8.0),
        shuffle: Rect::new(x - 8.0, y + 20.0, 56.0, 56.0),
        prev: Rect::new(mid - b * 1.5 - 12.0, y, b, b),
        play: Rect::new(mid - b / 2.0, y, b, b),
        next: Rect::new(mid + b / 2.0 + 12.0, y, b, b),
        repeat: Rect::new(x + w - 48.0, y + 20.0, 56.0, 56.0),
        lyrics: Some(Rect::new(616.0, 104.0, W - 616.0 - 56.0, H - 104.0 - 40.0)),
        icon: 40.0,
    }
}
const LYRICS: Rect = Rect::new(W - 200.0, 24.0, 72.0, 72.0);

const OUTPUT_PILL: Rect = Rect::new(W - 520.0, 30.0, 480.0, 52.0);
const VOICE_BTN_Y: f32 = H - 36.0 - 96.0;
const DISCORD_AREA: Rect = Rect::new(CONTENT.x, CONTENT.y, CONTENT.w, VOICE_BTN_Y - CONTENT.y - 24.0);
const SHEET_SLIDER: Rect = Rect::new(40.0, VOICE_BTN_Y, 760.0, 96.0);
const SHEET_MUTE: Rect = Rect::new(820.0, VOICE_BTN_Y, 260.0, 96.0);
const SHEET_DONE: Rect = Rect::new(1100.0, VOICE_BTN_Y, 140.0, 96.0);
const TOAST: Rect = Rect::new(W / 2.0 - 540.0, 24.0, 1080.0, 156.0);
const TOAST_FOR: Duration = Duration::from_secs(6);
const VOLUME_SETTLE: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq)]
enum VoiceBtn {
    Mute,
    Deafen,
    Leave,
}

fn voice_buttons(in_call: bool) -> Vec<(Rect, VoiceBtn)> {
    let all: &[VoiceBtn] = if in_call {
        &[VoiceBtn::Mute, VoiceBtn::Deafen, VoiceBtn::Leave]
    } else {
        &[VoiceBtn::Mute, VoiceBtn::Deafen]
    };
    let (w, gap) = (260.0, 20.0);
    let total = all.len() as f32 * w + (all.len() - 1) as f32 * gap;
    all.iter()
        .enumerate()
        .map(|(i, b)| (Rect::new((W - total) / 2.0 + i as f32 * (w + gap), VOICE_BTN_Y, w, 96.0), *b))
        .collect()
}

fn voice_grid(n: usize) -> (f32, Vec<Rect>) {
    let (size, per_row, max) = match n {
        0..=5 => (150.0, 5, 5),
        6..=10 => (116.0, 5, 10),
        _ => (84.0, 8, 24),
    };
    let shown = n.min(max);
    let (cell, gap) = (size + 48.0, 24.0);
    let rows = shown.div_ceil(per_row);
    let total_h = rows as f32 * cell + rows.saturating_sub(1) as f32 * gap;
    let y0 = DISCORD_AREA.y + (DISCORD_AREA.h - total_h) / 2.0;
    let rects = (0..shown)
        .map(|i| {
            let (row, col) = (i / per_row, i % per_row);
            let in_row = per_row.min(shown - row * per_row);
            let row_w = in_row as f32 * cell + (in_row - 1) as f32 * gap;
            Rect::new(
                DISCORD_AREA.x + (DISCORD_AREA.w - row_w) / 2.0 + col as f32 * (cell + gap),
                y0 + row as f32 * (cell + gap),
                cell,
                cell,
            )
        })
        .collect();
    (size, rects)
}

fn join_rects(n: usize) -> Vec<Rect> {
    (0..n)
        .map(|i| Rect::new(W / 2.0 - 380.0, 200.0 + i as f32 * 100.0, 760.0, 84.0))
        .collect()
}
const MIXER_TRACK_TOP: f32 = CONTENT.y + 72.0;
const MIXER_TRACK_BOTTOM: f32 = CONTENT.y + CONTENT.h - 64.0;

pub struct Deck {
    cfg: Arc<Config>,
    colors: Colors,
    font: SharedString,
    mono: SharedString,
    page: usize,
    pages: Vec<Vec<Placed>>,
    pressed: Option<usize>,
    full: Option<(usize, Full)>,
    back_pressed: bool,
    drag: Option<DragTarget>,
    seek_preview: Option<f32>,
    volume_preview: Option<(u32, f32)>,
    pub services: Services,
    pub plugins: Plugins,
    art: Art,
    first_seen: HashMap<u32, Instant>,
    lyrics_mode: bool,
    lyric_line: Option<usize>,
    anim: Option<Anim>,
    page_offset: f32,
    last_tick: i64,
    last_media_sig: String,
    stats_fast: bool,
    lyric_changed: Option<Instant>,
    lyric_heights: [f32; 2],
    bg_image: Option<Arc<RenderImage>>,
    avatars: HashMap<String, Arc<RenderImage>>,
    discord_sel: Option<String>,
    discord_vol: Option<(f32, Option<Instant>)>,
    toast: Option<(u64, Instant)>,
    seen_note: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Needs {
    media: bool,
    stats: bool,
    mixer: bool,
    discord: bool,
    minutes: bool,
    seconds: bool,
}

fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

fn human_rate(b: f64) -> String {
    const UNITS: [&str; 4] = ["B", "K", "M", "G"];
    let mut v = b;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v >= 100.0 || i == 0 {
        format!("{v:.0}{}", UNITS[i])
    } else {
        format!("{v:.1}{}", UNITS[i])
    }
}

fn gib(b: u64) -> String {
    format!("{:.1}", b as f64 / (1u64 << 30) as f64)
}

fn icon(name: &str, size: f32, color: u32) -> gpui::Svg {
    svg()
        .path(assets::path(name))
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}

fn chart(values: Vec<f32>, max: f32, color: u32) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if values.len() < 2 || max <= 0.0 {
                return;
            }
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let step = w / (values.len() - 1) as f32;
            let at = |i: usize, v: f32| {
                let y = h - (v / max).clamp(0.0, 1.0) * (h - 3.0) - 1.5;
                point(
                    bounds.origin.x + px(i as f32 * step),
                    bounds.origin.y + px(y),
                )
            };
            let mut area = PathBuilder::fill();
            area.move_to(point(bounds.origin.x, bounds.origin.y + px(h)));
            for (i, v) in values.iter().enumerate() {
                area.line_to(at(i, *v));
            }
            area.line_to(point(bounds.origin.x + px(w), bounds.origin.y + px(h)));
            area.close();
            if let Ok(p) = area.build() {
                window.paint_path(
                    p,
                    linear_gradient(
                        180.0,
                        linear_color_stop(alpha(color, 0.30), 0.0),
                        linear_color_stop(alpha(color, 0.0), 1.0),
                    ),
                );
            }
            let mut line = PathBuilder::stroke(px(2.5));
            line.move_to(at(0, values[0]));
            for (i, v) in values.iter().enumerate().skip(1) {
                line.line_to(at(i, *v));
            }
            if let Ok(p) = line.build() {
                window.paint_path(p, rgb(color));
            }
        },
    )
    .size_full()
    .into_any_element()
}

fn bar(frac: f32, color: u32, track: u32, h: f32) -> AnyElement {
    div()
        .w_full()
        .h(px(h))
        .rounded(px(h / 2.0))
        .bg(rgb(track))
        .child(
            div()
                .h_full()
                .w(relative(frac.clamp(0.0, 1.0)))
                .rounded(px(h / 2.0))
                .bg(rgb(color)),
        )
        .into_any_element()
}

fn at(r: Rect) -> gpui::Div {
    div()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
}

impl Deck {
    pub fn new(cfg: Arc<Config>, services: Services, plugins: Plugins) -> Self {
        let mut d = Self {
            colors: Self::colors(&cfg),
            font: SharedString::default(),
            mono: SharedString::default(),
            pages: Vec::new(),
            page: 0,
            pressed: None,
            full: None,
            back_pressed: false,
            drag: None,
            seek_preview: None,
            volume_preview: None,
            services,
            plugins,
            art: Art {
                url: None,
                image: None,
                backdrop: None,
                accent: None,
                stale: Vec::new(),
            },
            first_seen: HashMap::new(),
            lyrics_mode: false,
            lyric_line: None,
            anim: None,
            page_offset: 0.0,
            last_tick: 0,
            last_media_sig: String::new(),
            lyric_changed: None,
            lyric_heights: [0.0; 2],
            bg_image: None,
            avatars: HashMap::new(),
            discord_sel: None,
            discord_vol: None,
            toast: None,
            seen_note: 0,
            stats_fast: true,
            cfg: cfg.clone(),
        };
        d.reconfigure(cfg);
        d
    }

    fn colors(cfg: &Config) -> Colors {
        let t = &cfg.theme;
        Colors {
            bg: hex(&t.background),
            tile: hex(&t.tile),
            active: hex(&t.tile_active),
            text: hex(&t.text),
            muted: hex(&t.muted),
            accent: hex(&t.accent),
            warn: hex(&t.warn),
        }
    }

    pub fn reconfigure(&mut self, cfg: Arc<Config>) {
        self.colors = Self::colors(&cfg);
        if let Some(c) = cfg.background.color.as_deref() {
            self.colors.bg = hex(c);
        }
        self.art.stale.extend(self.bg_image.take());
        self.bg_image = load_background(&cfg.background);
        self.font = crate::config::resolve_font(&cfg.font, "sans-serif").into();
        self.mono = crate::config::resolve_font(&cfg.mono_font, "monospace").into();
        self.pages = cfg
            .pages
            .iter()
            .map(|p| match p.layout {
                Layout::Grid => p
                    .tiles
                    .iter()
                    .map(|t| Placed {
                        rect: tile_rect(&cfg, t),
                        cfg: t.clone(),
                        run: Arc::new(Mutex::new(None)),
                        style: Style::Tile,
                        icon: None,
                    })
                    .collect(),
                Layout::Hero => p
                    .items()
                    .into_iter()
                    .zip(hero_layout(p))
                    .map(|(cfg, (rect, style, icon))| Placed {
                        cfg,
                        rect,
                        run: Arc::new(Mutex::new(None)),
                        style,
                        icon,
                    })
                    .collect(),
            })
            .collect();
        self.plugins.configure(&cfg);
        self.page = self.page.min(self.pages.len().saturating_sub(1));
        self.cfg = cfg;
        self.close();
    }

    pub fn set_page(&mut self, page: usize) {
        if page < self.pages.len() {
            self.page = page;
            self.page_offset = 0.0;
            self.anim = None;
            self.close();
        }
    }

    pub fn animating(&self) -> bool {
        self.anim.is_some() || self.page_offset != 0.0 || self.lyric_anim().is_some()
    }

    pub fn wake_in(&self) -> Option<Duration> {
        if !(self.lyrics_mode && matches!(self.full, Some((_, Full::Media)))) {
            return None;
        }
        let np = self.services.now_playing.active.as_ref()?;
        if np.status != media::Status::Playing {
            return None;
        }
        let lines = self.lyrics()?;
        let pos = np.position();
        let next = lines.iter().find(|l| l.start > pos)?;
        Some(next.start - pos)
    }

    fn lyric_anim(&self) -> Option<f32> {
        if !(self.lyrics_mode && matches!(self.full, Some((_, Full::Media)))) {
            return None;
        }
        let since = self.lyric_changed?.elapsed();
        (since < LYRIC_ANIM).then(|| ease_out(since.as_secs_f32() / LYRIC_ANIM.as_secs_f32()))
    }

    fn anim_progress(start: Instant, dur: Duration, now: Instant) -> f32 {
        ease_out(now.duration_since(start).as_secs_f32() / dur.as_secs_f32())
    }

    fn step_anim(&mut self, now: Instant) {
        let Some(anim) = self.anim else { return };
        let (start, dur) = match anim {
            Anim::Page { start, dur, .. } | Anim::Open { start, dur, .. } | Anim::Close { start, dur, .. } => {
                (start, dur)
            }
        };
        let t = Self::anim_progress(start, dur, now);
        if let Anim::Page { from, to, .. } = anim {
            self.page_offset = lerp(from, to, t);
        }
        if now.duration_since(start) < dur {
            return;
        }
        self.anim = None;
        if let Anim::Page { to, .. } = anim {
            let n = self.pages.len();
            if to <= -W + 1.0 {
                self.set_page((self.page + 1) % n);
            } else if to >= W - 1.0 {
                self.set_page((self.page + n - 1) % n);
            }
            self.page_offset = 0.0;
        }
    }

    fn slide_to(&mut self, to: f32) {
        self.anim = Some(Anim::Page {
            from: self.page_offset,
            to,
            start: Instant::now(),
            dur: PAGE_ANIM,
        });
    }

    fn close_animated(&mut self) {
        if let Some((i, view)) = self.full {
            let to = self
                .pages
                .get(self.page)
                .and_then(|p| p.get(i))
                .map(|t| t.rect)
                .unwrap_or(FULL);
            self.anim = Some(Anim::Close {
                to,
                view: (i, view),
                start: Instant::now(),
                dur: CLOSE_ANIM,
            });
        }
        self.close();
    }

    fn close(&mut self) {
        self.full = None;
        self.pressed = None;
        self.drag = None;
        self.back_pressed = false;
        self.seek_preview = None;
        self.volume_preview = None;
        self.discord_sel = None;
        self.discord_vol = None;
        self.update_needs();
    }

    fn update_needs(&self) {
        let wants_top = matches!(self.full, Some((_, Full::System)));
        self.services.top_processes(wants_top);
    }

    fn tile_accent(&self, t: &Placed) -> u32 {
        t.cfg
            .accent
            .as_deref()
            .map(hex)
            .unwrap_or(self.colors.accent)
    }

    fn media_accent(&self) -> u32 {
        match self.cfg.theme.media_accent {
            MediaAccent::Art => self.art.accent.unwrap_or(self.colors.accent),
            MediaAccent::Theme => self.colors.accent,
        }
    }

    fn needs(&self) -> Needs {
        let mut n = Needs::default();
        let now = Instant::now();
        match self.full {
            Some((_, Full::Media)) => n.media = true,
            Some((_, Full::Mixer)) => n.mixer = true,
            Some((_, Full::System)) => n.stats = true,
            Some((_, Full::Clock)) => n.minutes = true,
            Some((_, Full::Discord)) => n.discord = true,
            Some((_, Full::Plugin(_))) => {}
            None => {
                for t in &self.pages[self.page] {
                    match &t.cfg.kind {
                        TileKind::Media => n.media = true,
                        TileKind::Stat { .. } | TileKind::Stats => n.stats = true,
                        TileKind::Mic | TileKind::Volume | TileKind::Mixer => n.mixer = true,
                        TileKind::Clock { seconds } => {
                            n.minutes = true;
                            n.seconds |= *seconds;
                        }
                        TileKind::Command { .. } => {
                            n.seconds |= run_label(*t.run.lock().unwrap(), now).is_some()
                        }
                        TileKind::Discord => n.discord = true,
                        TileKind::Page { .. } | TileKind::Plugin { .. } => {}
                    }
                }
            }
        }
        n
    }

    fn media_sig(&self) -> String {
        let Some(np) = &self.services.now_playing.active else {
            return String::new();
        };
        let extras = np.cider.as_ref();
        format!(
            "{:?}|{:?}|{}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{:?}",
            np.player,
            np.status,
            np.track.title,
            np.track.artist(),
            np.track.album,
            np.art.as_ref().map(|a| &a.url),
            np.shuffle,
            np.repeat,
            extras.and_then(|e| e.liked),
            extras.map(|e| e.lyrics.is_some()),
            np.position().as_secs(),
            self.lyric_line.filter(|_| self.lyrics_mode && matches!(self.full, Some((_, Full::Media)))),
        )
    }

    pub fn poll(&mut self) -> bool {
        let was_animating = self.animating();
        self.step_anim(Instant::now());
        let need = self.needs();
        let got = self.services.poll();
        let mut changed = was_animating;

        if need.stats != self.stats_fast {
            self.stats_fast = need.stats;
            self.services.stats_interval(Duration::from_secs(if need.stats { 1 } else { 5 }));
        }
        changed |= need.stats && got.stats;
        changed |= need.mixer && got.mixer;
        changed |= need.discord && got.discord;
        let voice = &self.services.voice;
        if voice.notified > self.seen_note {
            self.seen_note = voice.notified;
            if let Some(n) = voice.notifications.last() {
                self.toast = Some((n.seq, Instant::now()));
                changed = true;
            }
        }
        if self.toast.is_some_and(|(_, at)| at.elapsed() >= TOAST_FOR) {
            self.toast = None;
            changed = true;
        }
        if let Some((_, Some(at))) = self.discord_vol
            && at.elapsed() >= VOLUME_SETTLE
        {
            self.discord_vol = None;
            changed = true;
        }

        let now = chrono::Local::now().timestamp();
        let tick = if need.seconds { now } else { now / 60 };
        if (need.seconds || need.minutes) && tick != self.last_tick {
            self.last_tick = tick;
            changed = true;
        }
        if self.plugins.poll() {
            changed = true;
        }
        if need.media {
            let line = self.current_lyric().map(|(_, i)| i);
            if line != self.lyric_line {
                self.lyric_line = line;
                self.lyric_changed = Some(Instant::now());
            }
            let sig = self.media_sig();
            if sig != self.last_media_sig {
                self.last_media_sig = sig;
                changed = true;
            }
        }
        if need.mixer {
            let at = Instant::now();
            let ids: Vec<u32> = self.services.mixer.playback.iter().map(|s| s.id).collect();
            self.first_seen.retain(|id, _| ids.contains(id));
            for id in ids {
                self.first_seen.entry(id).or_insert(at);
            }
            let settling = |t: &Instant| {
                let age = at.duration_since(*t);
                age >= STREAM_SETTLE && age < STREAM_SETTLE + Duration::from_millis(150)
            };
            if self.first_seen.values().any(settling) {
                changed = true;
            }
        }
        changed
    }

    fn lyrics(&self) -> Option<std::sync::Arc<Vec<media::LyricLine>>> {
        self.services
            .now_playing
            .active
            .as_ref()?
            .cider
            .as_ref()?
            .lyrics
            .clone()
    }

    fn current_lyric(&self) -> Option<(std::sync::Arc<Vec<media::LyricLine>>, usize)> {
        let lines = self.lyrics()?;
        let pos = self.services.now_playing.active.as_ref()?.position();
        let i = media::current_line(&lines, pos)?;
        Some((lines, i))
    }

    fn hit(&self, p: P) -> Option<usize> {
        self.pages[self.page].iter().position(|t| t.rect.contains(p))
    }

    pub fn gesture(&mut self, g: Gesture) {
        if let Gesture::Tap(p) = g
            && self.toast.is_some()
            && TOAST.contains(p)
        {
            self.toast = None;
            return;
        }
        if let Some((i, view)) = self.full {
            self.full_gesture(i, view, g);
            return;
        }
        match g {
            Gesture::Down(p) => self.pressed = self.hit(p),
            Gesture::Tap(p) => {
                self.pressed = None;
                if let Some(i) = self.hit(p)
                    && !self.hero_media_tap(i, p)
                    && !self.hero_discord_tap(i, p)
                {
                    self.activate(i);
                }
            }
            Gesture::LongPress(p) => {
                if let Some(i) = self.hit(p)
                    && matches!(self.pages[self.page][i].cfg.kind, TileKind::Media)
                {
                    self.services.media(media::Command::CyclePlayer);
                }
            }
            Gesture::DragStart { start, pos } | Gesture::Drag { start, pos } => {
                self.pressed = None;
                if self.pages.len() > 1 && (pos.x - start.x).abs() > (pos.y - start.y).abs() {
                    self.anim = None;
                    self.page_offset = (pos.x - start.x).clamp(-W, W);
                }
            }
            Gesture::DragEnd { start, pos } => {
                if self.page_offset != 0.0 {
                    let dx = pos.x - start.x;
                    if dx.abs() > W * 0.22 {
                        self.slide_to(if dx < 0.0 { -W } else { W });
                    } else {
                        self.slide_to(0.0);
                    }
                }
            }
            Gesture::Swipe { dir, .. } => {
                if self.pages.len() < 2 {
                    return;
                }
                match dir {
                    Dir::Left => self.slide_to(-W),
                    Dir::Right => self.slide_to(W),
                    _ => {}
                }
            }
        }
    }

    fn activate(&mut self, i: usize) {
        let t = &self.pages[self.page][i];
        let view = match t.cfg.kind.clone() {
            TileKind::Command { command, .. } => {
                let run = t.run.clone();
                self.services.run(&command, &run);
                return;
            }
            TileKind::Page { page, .. } => {
                let n = self.pages.len();
                if page == (self.page + 1) % n {
                    self.slide_to(-W);
                } else if page == (self.page + n - 1) % n {
                    self.slide_to(W);
                } else {
                    self.set_page(page);
                }
                return;
            }
            TileKind::Mic => {
                if let Some(d) = self.services.mixer.default_source() {
                    self.services.audio(audio::Command::ToggleMute(d.id));
                }
                return;
            }
            TileKind::Media if self.services.now_playing.active.is_none() && t.style == Style::Hero => {
                Full::Clock
            }
            TileKind::Media => Full::Media,
            TileKind::Mixer | TileKind::Volume => Full::Mixer,
            TileKind::Stat { .. } | TileKind::Stats => Full::System,
            TileKind::Clock { .. } if t.style == Style::Glance && self.hero_idle(self.page) => Full::Media,
            TileKind::Clock { .. } => Full::Clock,
            TileKind::Discord if t.style == Style::Dock => {
                self.services.discord(discord::Command::ToggleMute);
                return;
            }
            TileKind::Discord => Full::Discord,
            TileKind::Plugin { .. } => Full::Plugin(i),
        };
        self.anim = Some(Anim::Open {
            from: t.rect,
            start: Instant::now(),
            dur: OPEN_ANIM,
        });
        self.full = Some((i, view));
        self.update_needs();
    }

    fn hero_idle(&self, page: usize) -> bool {
        self.services.now_playing.active.is_none()
            && self.pages[page]
                .iter()
                .any(|t| t.style == Style::Hero && matches!(t.cfg.kind, TileKind::Media))
    }

    fn hero_media_tap(&mut self, i: usize, p: P) -> bool {
        let t = &self.pages[self.page][i];
        if t.style != Style::Hero || !matches!(t.cfg.kind, TileKind::Media) {
            return false;
        }
        let Some(np) = self.services.now_playing.active.clone() else {
            return false;
        };
        let l = hero_media_layout(t.rect);
        let cmd = if l.play.grow(8.0).contains(p) {
            media::Command::PlayPause
        } else if l.prev.grow(8.0).contains(p) {
            media::Command::Previous
        } else if l.next.grow(8.0).contains(p) {
            media::Command::Next
        } else if l.progress.grow(24.0).contains(p) {
            let frac = ((p.x - l.progress.x) / l.progress.w).clamp(0.0, 1.0);
            media::Command::SeekTo(np.track.length.unwrap_or_default().mul_f32(frac))
        } else {
            return false;
        };
        self.services.media(cmd);
        true
    }

    fn hero_discord_tap(&mut self, i: usize, p: P) -> bool {
        let t = &self.pages[self.page][i];
        if t.style != Style::Hero || !matches!(t.cfg.kind, TileKind::Discord) {
            return false;
        }
        let (mute, deaf) = hero_discord_buttons(t.rect);
        let cmd = if mute.grow(8.0).contains(p) {
            discord::Command::ToggleMute
        } else if deaf.grow(8.0).contains(p) {
            discord::Command::ToggleDeafen
        } else {
            return false;
        };
        self.services.discord(cmd);
        true
    }

    fn discord_gesture(&mut self, g: Gesture) {
        let v = &self.services.voice;
        let sel = self
            .discord_sel
            .clone()
            .filter(|id| v.members.iter().any(|m| &m.id == id));
        let slider = |p: P| ((p.x - SHEET_SLIDER.x - 48.0) / (SHEET_SLIDER.w - 96.0)).clamp(0.0, 1.0) * 200.0;
        let on_slider = |p: P| SHEET_SLIDER.grow(24.0).contains(p);
        if let Some(id) = sel.clone() {
            match g {
                Gesture::DragStart { start, pos } | Gesture::Drag { start, pos } if on_slider(start) => {
                    self.discord_vol = Some((slider(pos), None));
                    return;
                }
                Gesture::DragEnd { start, pos } if on_slider(start) => {
                    let x = slider(pos);
                    self.discord_vol = Some((x, Some(Instant::now())));
                    self.services.discord(discord::Command::SetUserVolume(id, x));
                    return;
                }
                Gesture::Tap(p) if on_slider(p) => {
                    let x = slider(p);
                    self.discord_vol = Some((x, Some(Instant::now())));
                    self.services.discord(discord::Command::SetUserVolume(id, x));
                    return;
                }
                Gesture::Tap(p) if SHEET_MUTE.grow(8.0).contains(p) => {
                    self.services.discord(discord::Command::ToggleUserMute(id));
                    return;
                }
                Gesture::Tap(p) if SHEET_DONE.grow(8.0).contains(p) => {
                    self.discord_sel = None;
                    self.discord_vol = None;
                    return;
                }
                _ => {}
            }
        }
        let Gesture::Tap(p) = g else { return };
        let in_call = v.channel.is_some();
        if in_call {
            let (_, rects) = voice_grid(v.members.len());
            let overflow = v.members.len() > rects.len();
            if let Some(i) = rects.iter().position(|r| r.contains(p)) {
                if !(overflow && i == rects.len() - 1)
                    && let Some(m) = v.members.get(i)
                    && v.user_id.as_ref() != Some(&m.id)
                {
                    let id = m.id.clone();
                    self.discord_sel = if sel.as_ref() == Some(&id) { None } else { Some(id) };
                    self.discord_vol = None;
                }
                return;
            }
        } else if v.status == discord::Status::Ready {
            let targets = self.join_targets();
            if let Some(i) = join_rects(targets.len()).iter().position(|r| r.contains(p)) {
                self.services.discord(discord::Command::Join(targets[i].0.id.clone()));
                return;
            }
        }
        if sel.is_some() {
            return;
        }
        if let Some((_, b)) = voice_buttons(in_call).into_iter().find(|(r, _)| r.grow(8.0).contains(p)) {
            self.services.discord(match b {
                VoiceBtn::Mute => discord::Command::ToggleMute,
                VoiceBtn::Deafen => discord::Command::ToggleDeafen,
                VoiceBtn::Leave => discord::Command::Leave,
            });
        }
    }

    fn full_gesture(&mut self, i: usize, view: Full, g: Gesture) {
        match g {
            Gesture::Down(p) => self.back_pressed = BACK.grow(16.0).contains(p),
            Gesture::Tap(p) if BACK.grow(16.0).contains(p) => return self.close_animated(),
            Gesture::Swipe {
                start,
                dir: Dir::Down,
            } if start.y < 120.0 => return self.close_animated(),
            _ => {}
        }
        if !matches!(g, Gesture::Down(_)) {
            self.back_pressed = false;
        }
        match view {
            Full::Media => self.media_gesture(g),
            Full::Mixer => self.mixer_gesture(g),
            Full::Discord => self.discord_gesture(g),
            Full::Plugin(idx) => {
                let (what, p) = match g {
                    Gesture::Tap(p) => ("tap", p),
                    Gesture::LongPress(p) => ("long-press", p),
                    Gesture::Drag { pos, .. } | Gesture::DragStart { pos, .. } => ("drag", pos),
                    Gesture::DragEnd { pos, .. } => ("drag-end", pos),
                    _ => return,
                };
                let _ = i;
                self.plugins
                    .event(idx, self.page, what, CONTENT.local(p), CONTENT.w, CONTENT.h);
            }
            Full::System | Full::Clock => {}
        }
    }

    fn media_gesture(&mut self, g: Gesture) {
        let Some(np) = self.services.now_playing.active.clone() else {
            return;
        };
        let l = media_layout(self.lyrics_mode && self.lyrics().is_some());
        let seek_zone = l.progress.grow(28.0);
        match g {
            Gesture::Tap(p) => {
                let cmd = if l.play.contains(p) || l.art.contains(p) {
                    media::Command::PlayPause
                } else if l.prev.contains(p) {
                    media::Command::Previous
                } else if l.next.contains(p) {
                    media::Command::Next
                } else if l.shuffle.contains(p) && np.shuffle.is_some() {
                    media::Command::ToggleShuffle
                } else if l.repeat.contains(p) && np.repeat.is_some() {
                    media::Command::CycleRepeat
                } else if LYRICS.contains(p) && self.lyrics().is_some() {
                    self.lyrics_mode = !self.lyrics_mode;
                    return;
                } else if HEART.contains(p) && np.cider.is_some() {
                    let liked = np.cider.as_ref().and_then(|c| c.liked).unwrap_or(false);
                    media::Command::Rate(if liked {
                        media::Rating::Unset
                    } else {
                        media::Rating::Like
                    })
                } else if seek_zone.contains(p) {
                    let frac = ((p.x - l.progress.x) / l.progress.w).clamp(0.0, 1.0);
                    let len = np.track.length.unwrap_or_default();
                    media::Command::SeekTo(len.mul_f32(frac))
                } else {
                    return;
                };
                self.services.media(cmd);
            }
            Gesture::LongPress(_) => self.services.media(media::Command::CyclePlayer),
            Gesture::DragStart { start, pos } if seek_zone.contains(start) => {
                self.drag = Some(DragTarget::Seek);
                self.seek_preview = Some(((pos.x - l.progress.x) / l.progress.w).clamp(0.0, 1.0));
            }
            Gesture::Drag { pos, .. } if self.drag == Some(DragTarget::Seek) => {
                self.seek_preview = Some(((pos.x - l.progress.x) / l.progress.w).clamp(0.0, 1.0));
            }
            Gesture::DragEnd { pos, .. } if self.drag == Some(DragTarget::Seek) => {
                let frac = ((pos.x - l.progress.x) / l.progress.w).clamp(0.0, 1.0);
                let len = np.track.length.unwrap_or_default();
                self.services.media(media::Command::SeekTo(len.mul_f32(frac)));
                self.drag = None;
                self.seek_preview = None;
            }
            Gesture::Swipe { dir, .. } if self.drag.is_none() => match dir {
                Dir::Left => self.services.media(media::Command::Next),
                Dir::Right => self.services.media(media::Command::Previous),
                _ => {}
            },
            Gesture::DragEnd { .. } => self.drag = None,
            _ => {}
        }
    }

    fn mixer_entries(&self) -> Vec<(u32, String, Option<f32>, bool)> {
        let m = &self.services.mixer;
        let hide = &self.cfg.mixer.hide;
        let now = Instant::now();
        let mut out = Vec::new();
        if let Some(d) = m.default_sink() {
            out.push((d.id, "master".to_string(), d.volume, d.muted));
        }
        let mut streams: Vec<_> = m
            .playback
            .iter()
            .filter(|s| {
                self.first_seen
                    .get(&s.id)
                    .is_some_and(|t| now.duration_since(*t) >= STREAM_SETTLE)
            })
            .filter(|s| {
                let app = s.app.to_lowercase();
                !hide.iter().any(|h| app.contains(&h.to_lowercase()))
            })
            .collect();
        streams.sort_by_key(|s| (self.first_seen.get(&s.id).copied(), s.id));
        for s in streams.into_iter().take(7) {
            out.push((s.id, s.app.clone(), s.volume, s.muted));
        }
        out
    }

    fn mixer_columns(n: usize) -> Vec<Rect> {
        if n == 0 {
            return Vec::new();
        }
        let col_w = (CONTENT.w / n as f32).min(180.0);
        let total = col_w * n as f32;
        let x0 = CONTENT.x + (CONTENT.w - total) / 2.0;
        (0..n)
            .map(|i| Rect::new(x0 + i as f32 * col_w, CONTENT.y, col_w, CONTENT.h))
            .collect()
    }

    fn track_value(y: f32) -> f32 {
        (1.0 - (y - MIXER_TRACK_TOP) / (MIXER_TRACK_BOTTOM - MIXER_TRACK_TOP)).clamp(0.0, 1.0)
    }

    fn mixer_gesture(&mut self, g: Gesture) {
        let entries = self.mixer_entries();
        let cols = Self::mixer_columns(entries.len());
        let column = |p: P| cols.iter().position(|c| c.contains(p)).map(|i| entries[i].0);
        let in_track = |p: P| p.y >= MIXER_TRACK_TOP - 24.0 && p.y <= MIXER_TRACK_BOTTOM + 24.0;
        match g {
            Gesture::Tap(p) if OUTPUT_PILL.contains(p) => self.cycle_sink(),
            Gesture::Tap(p) => {
                if let Some(id) = column(p) {
                    if in_track(p) {
                        self.services
                            .audio(audio::Command::SetVolume(id, Self::track_value(p.y)));
                    } else {
                        self.services.audio(audio::Command::ToggleMute(id));
                    }
                }
            }
            Gesture::DragStart { start, pos } => {
                if let Some(id) = column(start) {
                    self.drag = Some(DragTarget::Volume(id));
                    let v = Self::track_value(pos.y);
                    self.volume_preview = Some((id, v));
                    self.services.audio(audio::Command::SetVolume(id, v));
                }
            }
            Gesture::Drag { pos, .. } => {
                if let Some(DragTarget::Volume(id)) = self.drag {
                    let v = Self::track_value(pos.y);
                    self.volume_preview = Some((id, v));
                    self.services.audio(audio::Command::SetVolume(id, v));
                }
            }
            Gesture::DragEnd { pos, .. } => {
                if let Some(DragTarget::Volume(id)) = self.drag.take() {
                    self.services
                        .audio(audio::Command::SetVolume(id, Self::track_value(pos.y)));
                }
                self.volume_preview = None;
            }
            _ => {}
        }
    }

    fn cycle_sink(&self) {
        let sinks = &self.services.mixer.sinks;
        if sinks.len() < 2 {
            return;
        }
        let cur = sinks.iter().position(|s| s.is_default).unwrap_or(0);
        let next = &sinks[(cur + 1) % sinks.len()];
        self.services.audio(audio::Command::SetDefault(next.id));
    }

    fn refresh_art(&mut self) {
        let art = self
            .services
            .now_playing
            .active
            .as_ref()
            .and_then(|np| np.art.as_ref());
        let url = art.map(|a| a.url.clone());
        if url == self.art.url {
            return;
        }
        self.art.stale.extend(self.art.image.take());
        self.art.stale.extend(self.art.backdrop.take());
        if let Some(a) = art {
            self.art.image = Some(to_bgra((*a.image).clone()));
            self.art.backdrop = Some(backdrop(&a.image, W as u32, H as u32));
            self.art.accent = Some(art_accent(&a.image));
        } else {
            self.art.accent = None;
        }
        self.art.url = url;
    }

    fn refresh_avatars(&mut self) {
        let mut live = Vec::new();
        for m in &self.services.voice.members {
            if let (Some(a), Some(h)) = (&m.avatar, &m.avatar_hash) {
                let key = format!("{}/{h}", m.id);
                if !self.avatars.contains_key(&key) {
                    self.avatars.insert(key.clone(), round_avatar(&a.0));
                }
                live.push(key);
            }
        }
        for n in &self.services.voice.notifications {
            if let Some(a) = &n.icon {
                let key = format!("note/{}", n.seq);
                if !self.avatars.contains_key(&key) {
                    self.avatars.insert(key.clone(), round_avatar(&a.0));
                }
                live.push(key);
            }
        }
        let gone: Vec<String> = self.avatars.keys().filter(|k| !live.contains(k)).cloned().collect();
        for k in gone {
            self.art.stale.extend(self.avatars.remove(&k));
        }
    }
}

impl Deck {
    fn label(&self, s: impl Into<SharedString>) -> gpui::Div {
        div()
            .text_size(px(19.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(self.colors.muted))
            .child(s.into())
    }

    fn number(&self, value: impl Into<SharedString>, unit: &str, size: f32, color: u32) -> gpui::Div {
        div()
            .flex()
            .items_baseline()
            .gap(px(4.0))
            .child(
                div()
                    .font_family(self.mono.clone())
                    .text_size(px(size))
                    .line_height(px(size))
                    .text_color(rgb(color))
                    .child(value.into()),
            )
            .children((!unit.is_empty()).then(|| {
                div()
                    .text_size(px(size * 0.4))
                    .text_color(rgb(self.colors.muted))
                    .child(unit.to_string())
            }))
    }

    fn frame(&self, top: Option<AnyElement>, right: Option<AnyElement>, bottom: AnyElement) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_start()
                    .children(top)
                    .children(right),
            )
            .child(bottom)
            .into_any_element()
    }

    fn stat_values(&self, metric: Metric, sensor: Option<&str>) -> Option<(String, String, String, String, Vec<f32>, f32)> {
        let stats = self.services.system.as_ref()?;
        let l = &stats.latest;
        let hist = &stats.history;
        Some(match metric {
            Metric::Cpu => (
                "cpu".into(),
                format!("{:.0}", l.cpu.total),
                "%".into(),
                format!("{:.1} GHz", l.cpu.freq_mhz as f32 / 1000.0),
                hist.cpu.iter().collect(),
                100.0,
            ),
            Metric::Mem => (
                "memory".into(),
                gib(l.mem.used),
                "GB".into(),
                format!("of {}", gib(l.mem.total)),
                hist.mem.iter().collect(),
                100.0,
            ),
            Metric::Gpu => {
                let g = l.gpus.first();
                (
                    "gpu".into(),
                    g.and_then(|g| g.busy)
                        .map(|b| format!("{b:.0}"))
                        .unwrap_or_else(|| "–".into()),
                    "%".into(),
                    g.and_then(|g| g.temp)
                        .map(|t| format!("{t:.0}°"))
                        .unwrap_or_default(),
                    hist.gpu.iter().collect(),
                    100.0,
                )
            }
            Metric::Net => {
                let (rx, tx) = l.net_total();
                (
                    "network".into(),
                    human_rate(rx),
                    "/s".into(),
                    format!("up {}/s", human_rate(tx)),
                    hist.net_rx.iter().collect(),
                    hist.net_rx.max().max(4096.0),
                )
            }
            Metric::Disk => {
                let (r, w) = l.disk_total();
                (
                    "disk".into(),
                    human_rate(r),
                    "/s".into(),
                    format!("write {}/s", human_rate(w)),
                    hist.disk_read.iter().collect(),
                    hist.disk_read.max().max(4096.0),
                )
            }
            Metric::Temp => {
                let t = match sensor {
                    Some(s) => l.temps.iter().find(|t| t.label.contains(s)),
                    None => l.temps.iter().max_by(|a, b| a.celsius.total_cmp(&b.celsius)),
                };
                (
                    "temperature".into(),
                    t.map(|t| format!("{:.0}", t.celsius))
                        .unwrap_or_else(|| "–".into()),
                    "°C".into(),
                    t.map(|t| t.label.clone()).unwrap_or_default(),
                    Vec::new(),
                    0.0,
                )
            }
        })
    }

    fn tile_body(&self, page: usize, idx: usize, t: &Placed) -> AnyElement {
        let c = self.colors;
        let accent = self.tile_accent(t);
        let (w, h) = (t.rect.w, t.rect.h);
        let pad = 22.0;
        let inner = |e: AnyElement| div().size_full().p(px(pad)).child(e).into_any_element();
        match &t.cfg.kind {
            TileKind::Clock { seconds } => {
                let n = chrono::Local::now();
                let time = n.format(if *seconds { "%H:%M:%S" } else { "%H:%M" }).to_string();
                inner(self.frame(
                    Some(self.label(n.format("%a %-d %b").to_string().to_lowercase()).into_any_element()),
                    None,
                    self.number(time, "", (w / 3.6).min(h * 0.42), c.text).into_any_element(),
                ))
            }
            TileKind::Command { label, .. } => {
                let status = run_label(*t.run.lock().unwrap(), Instant::now());
                inner(self.frame(
                    Some(self.label("run").into_any_element()),
                    status.map(|(s, bad)| {
                        div()
                            .text_size(px(17.0))
                            .text_color(rgb(if bad { c.warn } else { accent }))
                            .child(s)
                            .into_any_element()
                    }),
                    div()
                        .text_size(px(34.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(c.text))
                        .line_clamp(2)
                        .child(label.clone())
                        .into_any_element(),
                ))
            }
            TileKind::Page { label, .. } => inner(self.frame(
                Some(self.label("page").into_any_element()),
                Some(icon("forward", 30.0, accent).into_any_element()),
                div()
                    .text_size(px(34.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(c.text))
                    .child(label.clone())
                    .into_any_element(),
            )),
            TileKind::Media => self.media_tile(t),
            TileKind::Stat { metric, sensor } => {
                let Some((name, value, unit, sub, series, max)) = self.stat_values(*metric, sensor.as_deref())
                else {
                    return inner(self.label("no stats").into_any_element());
                };
                div()
                    .size_full()
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(78.0))
                            .w_full()
                            .h(px((h - 78.0 - (h * 0.3).min(76.0) - 40.0).max(0.0)))
                            .child(chart(series, max, accent)),
                    )
                    .child(inner(self.frame(
                        Some(self.label(name).into_any_element()),
                        Some(
                            div()
                                .text_size(px(16.0))
                                .text_color(rgb(c.muted))
                                .child(sub)
                                .into_any_element(),
                        ),
                        self.number(value, &unit, (h * 0.3).min(76.0), c.text).into_any_element(),
                    )))
                    .into_any_element()
            }
            TileKind::Stats => {
                let Some(stats) = &self.services.system else {
                    return inner(self.label("no stats").into_any_element());
                };
                let l = &stats.latest;
                let row = |name: &str, frac: f32, val: String| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .child(self.label(name.to_string()))
                                .child(
                                    div()
                                        .font_family(self.mono.clone())
                                        .text_size(px(19.0))
                                        .text_color(rgb(c.text))
                                        .child(val),
                                ),
                        )
                        .child(bar(frac, accent, c.active, 6.0))
                };
                let mem = l.mem.used as f32 / l.mem.total.max(1) as f32;
                let gpu = l.gpus.first().and_then(|g| g.busy).unwrap_or(0.0);
                inner(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(row("cpu", l.cpu.total / 100.0, format!("{:.0}%", l.cpu.total)))
                        .child(row("memory", mem, format!("{:.0}%", mem * 100.0)))
                        .child(row("gpu", gpu / 100.0, format!("{gpu:.0}%")))
                        .into_any_element(),
                )
            }
            TileKind::Mic => {
                let src = self.services.mixer.default_source();
                let muted = src.map(|d| d.muted).unwrap_or(true);
                div()
                    .size_full()
                    .bg(if muted { alpha(c.warn, 0.16) } else { alpha(c.tile, 0.0) })
                    .child(inner(self.frame(
                        Some(self.label("microphone").into_any_element()),
                        Some(
                            icon(if muted { "mic-off" } else { "mic" }, 32.0, if muted { c.warn } else { accent })
                                .into_any_element(),
                        ),
                        div()
                            .text_size(px(44.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if muted { c.warn } else { c.text }))
                            .child(if src.is_none() {
                                "none"
                            } else if muted {
                                "muted"
                            } else {
                                "live"
                            })
                            .into_any_element(),
                    )))
                    .into_any_element()
            }
            TileKind::Volume => {
                let sink = self.services.mixer.default_sink();
                let v = sink.and_then(|d| d.volume).unwrap_or(0.0);
                let muted = sink.map(|d| d.muted).unwrap_or(false);
                div()
                    .size_full()
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .bottom_0()
                            .w_full()
                            .h(relative(v.clamp(0.0, 1.0)))
                            .bg(alpha(if muted { c.warn } else { accent }, 0.14)),
                    )
                    .child(inner(self.frame(
                        Some(self.label("volume").into_any_element()),
                        Some(
                            icon(if muted { "volume-off" } else { "volume" }, 32.0, if muted { c.warn } else { accent })
                                .into_any_element(),
                        ),
                        if muted {
                            div()
                                .text_size(px(44.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(c.warn))
                                .child("muted")
                                .into_any_element()
                        } else {
                            self.number(format!("{:.0}", v * 100.0), "%", (h * 0.3).min(76.0), c.text)
                                .into_any_element()
                        },
                    )))
                    .into_any_element()
            }
            TileKind::Mixer => {
                let entries = self.mixer_entries();
                inner(self.frame(
                    Some(self.label("mixer").into_any_element()),
                    Some(
                        div()
                            .text_size(px(16.0))
                            .text_color(rgb(c.muted))
                            .child(format!("{} playing", entries.len().saturating_sub(1)))
                            .into_any_element(),
                    ),
                    div()
                        .h(px(h * 0.5))
                        .flex()
                        .items_end()
                        .gap(px(10.0))
                        .children(entries.iter().map(|(_, _, v, muted)| {
                            div()
                                .w(px(14.0))
                                .h_full()
                                .rounded(px(7.0))
                                .bg(rgb(c.active))
                                .flex()
                                .flex_col()
                                .justify_end()
                                .child(
                                    div()
                                        .w_full()
                                        .h(relative(v.unwrap_or(0.0).clamp(0.0, 1.0)))
                                        .rounded(px(7.0))
                                        .bg(rgb(if *muted { c.warn } else { accent })),
                                )
                        }))
                        .into_any_element(),
                ))
            }
            TileKind::Discord => {
                let v = &self.services.voice;
                let flag = (v.self_mute || v.self_deaf).then(|| {
                    icon(if v.self_deaf { "headphones-off" } else { "mic-off" }, 30.0, c.warn).into_any_element()
                });
                let bottom = match self.discord_note() {
                    Some(note) => div()
                        .text_size(px(22.0))
                        .text_color(rgb(c.muted))
                        .line_clamp(2)
                        .child(note)
                        .into_any_element(),
                    None => div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(28.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(c.text))
                                .truncate()
                                .child(v.channel.as_ref().map(|ch| ch.name.clone()).unwrap_or_default()),
                        )
                        .child(self.faces(((w - 2.0 * pad) / 50.0) as usize, (h * 0.2).clamp(32.0, 52.0), accent))
                        .into_any_element(),
                };
                inner(self.frame(Some(self.label("discord").into_any_element()), flag, bottom))
            }
            TileKind::Plugin { .. } => self
                .plugins
                .render(page, idx, w - 2.0 * pad, h - 2.0 * pad, c.text, c.muted, accent, c.warn)
                .map(inner)
                .unwrap_or_else(|| inner(self.label("plugin").into_any_element())),
        }
        .into_any_element()
    }

    fn background_layer(&self, with_art: bool) -> Vec<AnyElement> {
        let c = self.colors;
        let mut layers = Vec::new();
        if let Some(i) = &self.bg_image {
            layers.push(
                img(ImageSource::Render(i.clone()))
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
            );
        } else if let Some(g) = &self.cfg.background.gradient {
            layers.push(
                div()
                    .absolute()
                    .size_full()
                    .bg(linear_gradient(
                        g.angle,
                        linear_color_stop(rgb(hex(&g.from)), 0.0),
                        linear_color_stop(rgb(hex(&g.to)), 1.0),
                    ))
                    .into_any_element(),
            );
        }
        if with_art
            && self.cfg.background.art
            && self.services.now_playing.active.is_some()
            && let Some(b) = self.art.backdrop.clone()
        {
            layers.push(
                div()
                    .absolute()
                    .size_full()
                    .child(img(ImageSource::Render(b)).size_full().object_fit(ObjectFit::Cover))
                    .child(div().absolute().size_full().bg(alpha(c.bg, 0.35)))
                    .into_any_element(),
            );
        }
        layers
    }

    fn hero_body(&self, page: usize, idx: usize, t: &Placed, r: Rect) -> AnyElement {
        let c = self.colors;
        let accent = self.tile_accent(t);
        let clock = || {
            let n = chrono::Local::now();
            div()
                .size_full()
                .p(px(44.0))
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(8.0))
                .child(self.number(n.format("%H:%M").to_string(), "", 176.0, c.text))
                .child(
                    div()
                        .text_size(px(32.0))
                        .text_color(alpha(c.text, 0.6))
                        .child(n.format("%A %-d %B").to_string().to_lowercase()),
                )
                .into_any_element()
        };
        match &t.cfg.kind {
            TileKind::Media => match &self.services.now_playing.active {
                Some(np) => self.hero_media(np, r),
                None => clock(),
            },
            TileKind::Clock { .. } => clock(),
            TileKind::Stats | TileKind::Stat { .. } => {
                let rows: Vec<AnyElement> = [Metric::Cpu, Metric::Mem, Metric::Gpu]
                    .into_iter()
                    .filter_map(|m| self.stat_values(m, None))
                    .map(|(name, value, unit, _, series, max)| {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(24.0))
                            .child(
                                div()
                                    .w(px(200.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(self.label(name))
                                    .child(self.number(value, &unit, 56.0, c.text)),
                            )
                            .child(div().flex_1().h(px(90.0)).child(chart(series, max, accent)))
                            .into_any_element()
                    })
                    .collect();
                div()
                    .size_full()
                    .p(px(36.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .children(rows)
                    .into_any_element()
            }
            TileKind::Mixer | TileKind::Volume => {
                let entries = self.mixer_entries();
                div()
                    .size_full()
                    .p(px(36.0))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(self.label("mixer"))
                    .children(entries.into_iter().map(|(_, name, v, muted)| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(20.0))
                            .child(
                                div()
                                    .w(px(180.0))
                                    .text_size(px(24.0))
                                    .text_color(rgb(c.text))
                                    .truncate()
                                    .child(name),
                            )
                            .child(div().flex_1().child(bar(
                                v.unwrap_or(0.0),
                                if muted { c.warn } else { accent },
                                alpha_u32(c.text, 0.15),
                                10.0,
                            )))
                    }))
                    .into_any_element()
            }
            TileKind::Discord => self.hero_discord(r, accent),
            TileKind::Plugin { .. } => self
                .plugins
                .render(page, idx, r.w - 72.0, r.h - 72.0, c.text, c.muted, accent, c.warn)
                .map(|e| div().size_full().p(px(36.0)).child(e).into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            _ => div().size_full().p(px(36.0)).child(self.tile_body(page, idx, t)).into_any_element(),
        }
    }

    fn hero_media(&self, np: &media::NowPlaying, r: Rect) -> AnyElement {
        let c = self.colors;
        let accent = self.media_accent();
        let l = hero_media_layout(r);
        let rel = |x: Rect| Rect::new(x.x - r.x, x.y - r.y, x.w, x.h);
        let playing = np.status == media::Status::Playing;
        let len = np.track.length.unwrap_or_default();
        let pos = np.position();
        let frac = if len.is_zero() { 0.0 } else { pos.as_secs_f32() / len.as_secs_f32() };
        let art = match &self.art.image {
            Some(i) => img(ImageSource::Render(i.clone()))
                .size_full()
                .rounded(px(18.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div().size_full().rounded(px(18.0)).bg(alpha(c.text, 0.08)).into_any_element(),
        };
        let pr = rel(l.progress);
        div()
            .size_full()
            .relative()
            .child(at(rel(l.art)).child(art))
            .child(
                div()
                    .absolute()
                    .left(px(l.text_x - r.x))
                    .top(px(l.art.y - r.y + 4.0))
                    .w(px(r.x + r.w - l.text_x - 36.0))
                    .h(px(l.art.h))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .text_color(alpha(c.text, 0.55))
                            .child(np.identity.to_lowercase()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(40.0))
                            .line_height(px(46.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(c.text))
                            .line_clamp(3)
                            .child(np.track.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(24.0))
                            .text_color(alpha(c.text, 0.78))
                            .truncate()
                            .child(np.track.artist()),
                    ),
            )
            .child(at(pr).child(bar(frac, accent, alpha_u32(c.text, 0.16), pr.h)))
            .child(
                div()
                    .absolute()
                    .left(px(pr.x))
                    .top(px(pr.y + 16.0))
                    .w(px(pr.w))
                    .flex()
                    .justify_between()
                    .font_family(self.mono.clone())
                    .text_size(px(16.0))
                    .text_color(alpha(c.text, 0.55))
                    .child(mmss(pos))
                    .child(if len.is_zero() { String::new() } else { mmss(len) }),
            )
            .child(at(rel(l.prev)).flex().items_center().justify_center().child(icon("prev", 40.0, c.text)))
            .child(
                at(rel(l.play))
                    .rounded(px(l.play.w / 2.0))
                    .bg(rgb(accent))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(if playing { "pause" } else { "play" }, 42.0, c.bg)),
            )
            .child(at(rel(l.next)).flex().items_center().justify_center().child(icon("next", 40.0, c.text)))
            .into_any_element()
    }

    fn glance_body(&self, page: usize, idx: usize, t: &Placed, r: Rect) -> AnyElement {
        let c = self.colors;
        let accent = self.tile_accent(t);
        let last = self.pages[page].iter().filter(|p| p.style == Style::Glance).last().map(|p| p.rect.y);
        let divider = (last != Some(t.rect.y)).then(|| {
            div()
                .absolute()
                .left_0()
                .bottom_0()
                .w_full()
                .h(px(1.0))
                .bg(alpha(c.text, 0.08))
        });
        let row = |left: AnyElement, right: Option<AnyElement>| {
            div()
                .size_full()
                .relative()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(left)
                .children(right)
                .children(divider)
                .into_any_element()
        };
        let stacked = |label: String, value: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(self.label(label))
                .child(value)
                .into_any_element()
        };
        let value_size = (r.h * 0.34).min(44.0);
        match &t.cfg.kind {
            TileKind::Clock { .. } if self.hero_idle(page) => row(
                div()
                    .flex()
                    .flex_col()
                    .child(self.label("music"))
                    .child(
                        div()
                            .text_size(px(26.0))
                            .text_color(alpha(c.text, 0.6))
                            .child("nothing playing"),
                    )
                    .into_any_element(),
                Some(icon("play", 30.0, accent).into_any_element()),
            ),
            TileKind::Clock { seconds } => {
                let n = chrono::Local::now();
                let time = n.format(if *seconds { "%H:%M:%S" } else { "%H:%M" }).to_string();
                row(
                    div()
                        .flex()
                        .flex_col()
                        .child(self.number(time, "", (r.h * 0.5).min(72.0), c.text))
                        .child(
                            div()
                                .text_size(px(20.0))
                                .text_color(alpha(c.text, 0.55))
                                .child(n.format("%A %-d %B").to_string().to_lowercase()),
                        )
                        .into_any_element(),
                    None,
                )
            }
            TileKind::Stat { metric, sensor } => {
                let Some((name, value, unit, _, series, max)) = self.stat_values(*metric, sensor.as_deref())
                else {
                    return row(self.label("no stats").into_any_element(), None);
                };
                let graph = (!series.is_empty()).then(|| {
                    div()
                        .w(px(170.0))
                        .h(px((r.h * 0.45).min(56.0)))
                        .child(chart(series, max, accent))
                        .into_any_element()
                });
                row(stacked(name, self.number(value, &unit, value_size, c.text).into_any_element()), graph)
            }
            TileKind::Volume | TileKind::Mixer => {
                let sink = self.services.mixer.default_sink();
                let v = sink.and_then(|d| d.volume).unwrap_or(0.0);
                let muted = sink.is_some_and(|d| d.muted);
                let value = if muted {
                    div()
                        .text_size(px(value_size * 0.8))
                        .text_color(rgb(c.warn))
                        .child("muted")
                        .into_any_element()
                } else {
                    self.number(format!("{:.0}", v * 100.0), "%", value_size, c.text).into_any_element()
                };
                row(
                    stacked("volume".into(), value),
                    Some(
                        div()
                            .w(px(170.0))
                            .child(bar(v, if muted { c.warn } else { accent }, alpha_u32(c.text, 0.15), 8.0))
                            .into_any_element(),
                    ),
                )
            }
            TileKind::Mic => {
                let muted = self.services.mixer.default_source().is_none_or(|d| d.muted);
                row(
                    stacked(
                        "microphone".into(),
                        div()
                            .text_size(px(value_size * 0.8))
                            .text_color(rgb(if muted { c.warn } else { c.text }))
                            .child(if muted { "muted" } else { "live" })
                            .into_any_element(),
                    ),
                    Some(icon(if muted { "mic-off" } else { "mic" }, 30.0, if muted { c.warn } else { accent }).into_any_element()),
                )
            }
            TileKind::Stats => {
                let v = |m| self.stat_values(m, None).map(|x| format!("{}{}", x.1, x.2)).unwrap_or_default();
                row(
                    stacked(
                        "system".into(),
                        div()
                            .font_family(self.mono.clone())
                            .text_size(px(24.0))
                            .text_color(rgb(c.text))
                            .child(format!("cpu {} · gpu {}", v(Metric::Cpu), v(Metric::Gpu)))
                            .into_any_element(),
                    ),
                    None,
                )
            }
            TileKind::Media => {
                let (title, sub, playing) = match &self.services.now_playing.active {
                    Some(np) => (np.track.title.clone(), np.track.artist(), np.status == media::Status::Playing),
                    None => ("nothing playing".into(), String::new(), false),
                };
                row(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(26.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(c.text)).truncate().child(title))
                        .child(div().text_size(px(19.0)).text_color(alpha(c.text, 0.6)).truncate().child(sub))
                        .into_any_element(),
                    Some(icon(if playing { "pause" } else { "play" }, 30.0, c.text).into_any_element()),
                )
            }
            TileKind::Command { label, .. } | TileKind::Page { label, .. } => row(
                div().text_size(px(28.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(c.text)).child(label.clone()).into_any_element(),
                Some(icon("forward", 26.0, accent).into_any_element()),
            ),
            TileKind::Discord => {
                let v = &self.services.voice;
                let text = self.discord_note().unwrap_or_else(|| {
                    format!(
                        "{} · {}",
                        v.channel.as_ref().map(|ch| ch.name.as_str()).unwrap_or("voice"),
                        v.members.len()
                    )
                });
                let right = if v.self_mute || v.self_deaf {
                    icon(if v.self_deaf { "headphones-off" } else { "mic-off" }, 30.0, c.warn).into_any_element()
                } else {
                    self.faces(3, 44.0, accent)
                };
                row(
                    stacked(
                        "discord".into(),
                        div()
                            .text_size(px(24.0))
                            .text_color(rgb(c.text))
                            .truncate()
                            .child(text)
                            .into_any_element(),
                    ),
                    Some(right),
                )
            }
            TileKind::Plugin { .. } => self
                .plugins
                .render(page, idx, r.w - 40.0, r.h, c.text, c.muted, accent, c.warn)
                .unwrap_or_else(|| div().into_any_element()),
        }
    }

    fn dock_body(&self, t: &Placed) -> AnyElement {
        let c = self.colors;
        let accent = self.tile_accent(t);
        let (name, label, color): (String, String, u32) = match &t.cfg.kind {
            TileKind::Command { label, .. } => (
                t.icon.clone().unwrap_or_else(|| "terminal".into()),
                label.clone(),
                c.text,
            ),
            TileKind::Page { label, .. } => (t.icon.clone().unwrap_or_else(|| "grid".into()), label.clone(), c.text),
            TileKind::Mic => {
                let muted = self.services.mixer.default_source().is_none_or(|d| d.muted);
                (
                    if muted { "mic-off" } else { "mic" }.into(),
                    if muted { "muted" } else { "live" }.into(),
                    if muted { c.text } else { accent },
                )
            }
            TileKind::Volume | TileKind::Mixer => ("volume".into(), "mixer".into(), c.text),
            TileKind::Media => ("play".into(), "music".into(), c.text),
            TileKind::Discord => {
                let muted = self.services.voice.self_mute;
                (
                    if muted { "mic-off" } else { "headphones" }.into(),
                    if muted { "muted" } else { "discord" }.into(),
                    if muted { c.text } else { accent },
                )
            }
            _ => (t.icon.clone().unwrap_or_else(|| "grid".into()), String::new(), c.text),
        };
        let status = match &t.cfg.kind {
            TileKind::Command { .. } => run_label(*t.run.lock().unwrap(), Instant::now()),
            _ => None,
        };
        div()
            .size_full()
            .px(px(26.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(icon(&name, 28.0, color))
            .child(
                div()
                    .text_size(px(22.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(c.text))
                    .child(status.map(|(s, _)| s).unwrap_or(label)),
            )
            .into_any_element()
    }

    fn media_tile(&self, t: &Placed) -> AnyElement {
        let c = self.colors;
        let (w, h) = (t.rect.w, t.rect.h);
        let accent = self.media_accent();
        let Some(np) = &self.services.now_playing.active else {
            return div()
                .size_full()
                .p(px(22.0))
                .child(self.frame(
                    Some(self.label("music").into_any_element()),
                    None,
                    div()
                        .text_size(px(30.0))
                        .text_color(rgb(c.muted))
                        .child("nothing playing")
                        .into_any_element(),
                ))
                .into_any_element();
        };
        let playing = np.status == media::Status::Playing;
        let len = np.track.length.unwrap_or_default();
        let frac = if len.is_zero() {
            0.0
        } else {
            np.position().as_secs_f32() / len.as_secs_f32()
        };
        let art_side = h - 44.0;
        let art = match &self.art.image {
            Some(i) => img(ImageSource::Render(i.clone()))
                .size(px(art_side))
                .rounded(px(10.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size(px(art_side))
                .rounded(px(10.0))
                .bg(rgb(c.active))
                .into_any_element(),
        };
        let wide = w > h * 1.4;
        div()
            .size_full()
            .relative()
            .children(self.art.backdrop.clone().map(|b| {
                img(ImageSource::Render(b))
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
            }))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .p(px(22.0))
                    .flex()
                    .gap(px(22.0))
                    .children(wide.then_some(art))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .items_center()
                                    .child(self.label(np.identity.to_lowercase()))
                                    .child(icon(if playing { "pause" } else { "play" }, 26.0, c.text)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(30.0))
                                            .line_height(px(36.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(c.text))
                                            .line_clamp(2)
                                            .child(np.track.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(21.0))
                                            .text_color(alpha(c.text, 0.72))
                                            .truncate()
                                            .child(np.track.artist()),
                                    )
                                    .child(div().pt(px(10.0)).child(bar(frac, accent, alpha_u32(c.text, 0.16), 5.0))),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn alpha_u32(c: u32, a: f32) -> u32 {
    let mix = |x: u32| ((x as f32) * a) as u32;
    (mix((c >> 16) & 0xff) << 16) | (mix((c >> 8) & 0xff) << 8) | mix(c & 0xff)
}

impl Deck {
    fn chrome(&self, title: &str, right: Option<AnyElement>) -> AnyElement {
        let c = self.colors;
        div()
            .absolute()
            .left_0()
            .top_0()
            .w_full()
            .h(px(112.0))
            .child(
                at(BACK)
                    .rounded(px(BACK.w / 2.0))
                    .bg(rgb(if self.back_pressed { c.active } else { c.tile }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("back", 32.0, c.text)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(BACK.x + BACK.w + 22.0))
                    .top(px(BACK.y))
                    .h(px(BACK.h))
                    .flex()
                    .items_center()
                    .text_size(px(30.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(c.text))
                    .child(title.to_string()),
            )
            .children(right)
            .into_any_element()
    }

    fn full_media(&self) -> AnyElement {
        let c = self.colors;
        let accent = self.media_accent();
        let base = div().size_full().relative().bg(rgb(c.bg));
        let Some(np) = &self.services.now_playing.active else {
            return base
                .child(self.chrome("music", None))
                .child(
                    at(CONTENT)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(36.0))
                        .text_color(rgb(c.muted))
                        .child("nothing playing"),
                )
                .into_any_element();
        };
        let playing = np.status == media::Status::Playing;
        let show_lyrics = self.lyrics_mode && self.lyrics().is_some();
        let l = media_layout(show_lyrics);
        let len = np.track.length.unwrap_or_default();
        let pos = np.position();
        let frac = self.seek_preview.unwrap_or(if len.is_zero() {
            0.0
        } else {
            pos.as_secs_f32() / len.as_secs_f32()
        });
        let shown_pos = if self.seek_preview.is_some() {
            len.mul_f32(frac)
        } else {
            pos
        };
        let liked = np.cider.as_ref().and_then(|x| x.liked);
        let art = match &self.art.image {
            Some(i) => img(ImageSource::Render(i.clone()))
                .size_full()
                .rounded(px(18.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div().size_full().rounded(px(18.0)).bg(rgb(c.tile)).into_any_element(),
        };
        let small = |r: Rect, name: &str, on: bool| {
            at(r).flex().items_center().justify_center().child(icon(
                name,
                30.0,
                if on { accent } else { alpha_u32(c.text, 0.55) },
            ))
        };
        let knob_x = l.progress.x + l.progress.w * frac.clamp(0.0, 1.0);
        let (repeat_icon, repeat_on) = match np.repeat {
            Some(media::Repeat::Track) => ("repeat-one", true),
            Some(media::Repeat::Playlist) => ("repeat", true),
            _ => ("repeat", false),
        };
        base.children(self.art.backdrop.clone().map(|b| {
            img(ImageSource::Render(b))
                .absolute()
                .size_full()
                .object_fit(ObjectFit::Cover)
        }))
        .child(at(l.art).child(art))
        .children(self.lyrics().map(|_| {
            at(LYRICS).flex().items_center().justify_center().child(icon(
                "lyrics",
                34.0,
                if self.lyrics_mode { accent } else { alpha_u32(c.text, 0.7) },
            ))
        }))
        .child(if show_lyrics {
            div()
                .absolute()
                .left(px(l.info.x))
                .top(px(l.info.y))
                .w(px(l.info.w))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(c.text))
                        .truncate()
                        .child(np.track.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(20.0))
                        .text_color(alpha(c.text, 0.75))
                        .truncate()
                        .child(np.track.artist()),
                )
                .into_any_element()
        } else {
            div()
                .absolute()
                .left(px(l.info.x))
                .top(px(l.info.y))
                .w(px(l.info.w))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(19.0))
                        .text_color(alpha(c.text, 0.6))
                        .child(format!("playing on {}", np.identity.to_lowercase())),
                )
                .child(
                    div()
                        .text_size(px(52.0))
                        .line_height(px(60.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(c.text))
                        .line_clamp(2)
                        .child(np.track.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(30.0))
                        .text_color(alpha(c.text, 0.82))
                        .truncate()
                        .child(np.track.artist()),
                )
                .child(
                    div()
                        .text_size(px(22.0))
                        .text_color(alpha(c.text, 0.5))
                        .truncate()
                        .child(np.track.album.clone()),
                )
                .into_any_element()
        })
        .children(l.lyrics.map(|r| self.lyrics_panel(r, accent)))
        .child(at(l.progress).child(bar(frac, accent, alpha_u32(c.text, 0.18), l.progress.h)))
        .child(
            div()
                .absolute()
                .left(px(knob_x - 10.0))
                .top(px(l.progress.y + l.progress.h / 2.0 - 10.0))
                .size(px(20.0))
                .rounded(px(10.0))
                .bg(rgb(c.text)),
        )
        .child(
            div()
                .absolute()
                .left(px(l.progress.x))
                .top(px(l.progress.y + 22.0))
                .w(px(l.progress.w))
                .flex()
                .justify_between()
                .font_family(self.mono.clone())
                .text_size(px(18.0))
                .text_color(alpha(c.text, 0.6))
                .child(mmss(shown_pos))
                .child(if len.is_zero() { String::new() } else { format!("-{}", mmss(len.saturating_sub(shown_pos))) }),
        )
        .children(np.shuffle.map(|on| small(l.shuffle, "shuffle", on)))
        .child(at(l.prev).flex().items_center().justify_center().child(icon("prev", l.icon, c.text)))
        .child(
            at(l.play)
                .rounded(px(l.play.w / 2.0))
                .bg(rgb(accent))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(if playing { "pause" } else { "play" }, l.icon + 4.0, c.bg)),
        )
        .child(at(l.next).flex().items_center().justify_center().child(icon("next", l.icon, c.text)))
        .children(np.repeat.map(|_| small(l.repeat, repeat_icon, repeat_on)))
        .children(liked.map(|l| {
            at(HEART).flex().items_center().justify_center().child(icon(
                if l { "heart-filled" } else { "heart" },
                38.0,
                if l { accent } else { alpha_u32(c.text, 0.7) },
            ))
        }))
        .child(
            at(BACK)
                .rounded(px(BACK.w / 2.0))
                .bg(alpha(c.bg, if self.back_pressed { 0.7 } else { 0.4 }))
                .flex()
                .items_center()
                .justify_center()
                .child(icon("back", 32.0, c.text)),
        )
        .into_any_element()
    }

    fn measure_lyrics(&mut self, window: &Window) {
        let (Some(lines), Some(r)) = (self.lyrics(), media_layout(true).lyrics) else {
            return;
        };
        let anchor = self.lyric_line.unwrap_or(0);
        let mut font = gpui::font(self.font.clone());
        font.weight = FontWeight::SEMIBOLD;
        for (slot, back) in [(0, 2), (1, 1)] {
            let text = anchor
                .checked_sub(back)
                .and_then(|i| lines.get(i))
                .map(|l| l.text.clone())
                .unwrap_or_default();
            let run = gpui::TextRun {
                len: text.len(),
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let rows = window
                .text_system()
                .shape_text(text.into(), px(LYRIC_SIZE), &[run], Some(px(r.w)), None)
                .map(|ls| ls.iter().map(|l| l.wrap_boundaries().len() + 1).sum::<usize>())
                .unwrap_or(1);
            self.lyric_heights[slot] = rows.max(1) as f32 * LYRIC_LINE_H;
        }
    }

    fn lyrics_panel(&self, r: Rect, accent: u32) -> AnyElement {
        const SIZE: f32 = LYRIC_SIZE;
        const LINE_H: f32 = LYRIC_LINE_H;
        const GAP: f32 = LYRIC_GAP;
        let c = self.colors;
        let lines = self.lyrics().unwrap_or_default();
        let cur = self.lyric_line;
        let t = self.lyric_anim().unwrap_or(1.0);
        let anchor = cur.unwrap_or(0) as isize;
        let text_at = |idx: isize| -> String {
            (idx >= 0)
                .then(|| lines.get(idx as usize))
                .flatten()
                .map(|l| l.text.clone())
                .unwrap_or_default()
        };
        let rows: Vec<AnyElement> = (-2isize..=5)
            .map(|d| {
                let rest = match d.abs() {
                    1 => 0.42,
                    2 => 0.26,
                    _ => 0.16,
                };
                let fade = match (d, cur.is_some()) {
                    (0, true) => lerp(0.42, 1.0, t),
                    (-1, true) => lerp(1.0, 0.42, t),
                    _ => rest,
                };
                div()
                    .flex_none()
                    .text_size(px(SIZE))
                    .line_height(px(LINE_H))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(alpha(c.text, fade))
                    .child(text_at(anchor + d))
                    .into_any_element()
            })
            .collect();
        let [two_up, one_up] = self.lyric_heights;
        let shift = (1.0 - t) * (one_up + GAP);
        let above = two_up + one_up + 2.0 * GAP;
        let top = r.h * 0.34 - above + shift;
        at(r)
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(top))
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    .children(rows)
                    .children((cur.is_none()).then(|| {
                        div().text_size(px(36.0)).text_color(rgb(accent)).child("♪")
                    })),
            )
            .into_any_element()
    }

    fn full_mixer(&self) -> AnyElement {
        let c = self.colors;
        let accent = self.colors.accent;
        let entries = self.mixer_entries();
        let cols = Self::mixer_columns(entries.len());
        let sink = self.services.mixer.default_sink();
        let many_sinks = self.services.mixer.sinks.len() > 1;
        let pill = at(OUTPUT_PILL)
            .rounded(px(OUTPUT_PILL.h / 2.0))
            .bg(rgb(c.tile))
            .px(px(22.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(18.0))
                    .text_color(rgb(c.text))
                    .truncate()
                    .child(sink.map(|s| s.label.clone()).unwrap_or_else(|| "no output".into())),
            )
            .children(many_sinks.then(|| icon("forward", 20.0, c.muted)))
            .into_any_element();
        let track_h = MIXER_TRACK_BOTTOM - MIXER_TRACK_TOP;
        div()
            .size_full()
            .relative()
            .child(self.chrome("mixer", Some(pill)))
            .children(entries.iter().zip(cols).map(|((id, name, vol, muted), col)| {
                let v = match self.volume_preview {
                    Some((pid, pv)) if pid == *id => pv,
                    _ => vol.unwrap_or(0.0),
                };
                let color = if *muted { c.warn } else { accent };
                let slider_w = (col.w * 0.42).clamp(40.0, 72.0);
                at(col)
                    .child(
                        div()
                            .absolute()
                            .top(px(MIXER_TRACK_TOP - CONTENT.y - 56.0))
                            .w_full()
                            .flex()
                            .justify_center()
                            .child(if *muted {
                                div()
                                    .text_size(px(22.0))
                                    .text_color(rgb(c.warn))
                                    .child("muted")
                                    .into_any_element()
                            } else {
                                self.number(format!("{:.0}", v * 100.0), "%", 30.0, c.text)
                                    .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(MIXER_TRACK_TOP - CONTENT.y))
                            .left(px((col.w - slider_w) / 2.0))
                            .w(px(slider_w))
                            .h(px(track_h))
                            .rounded(px(slider_w / 2.0))
                            .bg(rgb(c.tile))
                            .flex()
                            .flex_col()
                            .justify_end()
                            .overflow_hidden()
                            .child(
                                div()
                                    .w_full()
                                    .h(relative(v.clamp(0.0, 1.0)))
                                    .bg(alpha(color, if *muted { 0.5 } else { 1.0 })),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(MIXER_TRACK_BOTTOM - CONTENT.y + 18.0))
                            .w_full()
                            .px(px(6.0))
                            .flex()
                            .justify_center()
                            .text_size(px(19.0))
                            .text_color(rgb(if name == "master" { c.text } else { c.muted }))
                            .child(div().truncate().child(name.clone())),
                    )
            }))
            .into_any_element()
    }

    fn full_system(&self) -> AnyElement {
        let c = self.colors;
        let accent = c.accent;
        let panel_w = (CONTENT.w - 2.0 * 16.0) / 3.0;
        let panel_h = (CONTENT.h - 16.0) / 2.0;
        let panel = |col: usize, row: usize| {
            Rect::new(
                CONTENT.x + col as f32 * (panel_w + 16.0),
                CONTENT.y + row as f32 * (panel_h + 16.0),
                panel_w,
                panel_h,
            )
        };
        let card = |r: Rect, metric: Metric| {
            let Some((name, value, unit, sub, series, max)) = self.stat_values(metric, None) else {
                return at(r).into_any_element();
            };
            at(r)
                .rounded(px(16.0))
                .bg(rgb(c.tile))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(72.0))
                        .w_full()
                        .h(px((r.h - 72.0 - 104.0).max(0.0)))
                        .child(chart(series, max, accent)),
                )
                .child(div().absolute().size_full().p(px(22.0)).child(self.frame(
                    Some(self.label(name).into_any_element()),
                    Some(
                        div()
                            .text_size(px(16.0))
                            .text_color(rgb(c.muted))
                            .child(sub)
                            .into_any_element(),
                    ),
                    self.number(value, &unit, 64.0, c.text).into_any_element(),
                )))
                .into_any_element()
        };
        let procs = self
            .services
            .system
            .as_ref()
            .map(|s| s.latest.top.clone())
            .unwrap_or_default();
        let temps = self
            .services
            .system
            .as_ref()
            .map(|s| {
                let mut t = s.latest.temps.clone();
                t.sort_by(|a, b| b.celsius.total_cmp(&a.celsius));
                t.truncate(5);
                t
            })
            .unwrap_or_default();
        let list = |r: Rect, title: &str, rows: Vec<(String, String)>| {
            at(r)
                .rounded(px(16.0))
                .bg(rgb(c.tile))
                .p(px(22.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(self.label(title.to_string()))
                .children(rows.into_iter().map(|(k, v)| {
                    div()
                        .flex()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(19.0))
                                .text_color(rgb(c.text))
                                .truncate()
                                .child(k),
                        )
                        .child(
                            div()
                                .font_family(self.mono.clone())
                                .text_size(px(19.0))
                                .text_color(rgb(c.muted))
                                .child(v),
                        )
                }))
                .into_any_element()
        };
        div()
            .size_full()
            .relative()
            .child(self.chrome("system", None))
            .child(card(panel(0, 0), Metric::Cpu))
            .child(card(panel(1, 0), Metric::Mem))
            .child(card(panel(2, 0), Metric::Gpu))
            .child(card(panel(0, 1), Metric::Net))
            .child(list(
                panel(1, 1),
                "temperatures",
                temps
                    .into_iter()
                    .map(|t| (t.label, format!("{:.0}°", t.celsius)))
                    .collect(),
            ))
            .child(list(
                panel(2, 1),
                "busiest",
                procs
                    .into_iter()
                    .map(|p| (p.name, format!("{:.0}%", p.cpu)))
                    .collect(),
            ))
            .into_any_element()
    }

    fn full_clock(&self) -> AnyElement {
        let c = self.colors;
        let n = chrono::Local::now();
        div()
            .size_full()
            .relative()
            .child(self.chrome("", None))
            .child(
                at(Rect::new(0.0, 0.0, W, H))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.0))
                    .child(self.number(n.format("%H:%M").to_string(), "", 240.0, c.text))
                    .child(
                        div()
                            .text_size(px(36.0))
                            .text_color(rgb(c.muted))
                            .child(n.format("%A %-d %B").to_string().to_lowercase()),
                    ),
            )
            .into_any_element()
    }

    fn discord_note(&self) -> Option<String> {
        if self.services.discord.is_none() {
            return Some("add [discord] to the config".into());
        }
        let v = &self.services.voice;
        Some(match &v.status {
            discord::Status::NoClient => "discord isn't running".into(),
            discord::Status::Connecting => "connecting…".into(),
            discord::Status::WaitingForApproval => "approve slate in discord".into(),
            discord::Status::Error(e) => e.clone(),
            discord::Status::Ready if v.channel.is_none() => "not in a voice channel".into(),
            discord::Status::Ready => return None,
        })
    }

    fn avatar(&self, m: &discord::Member, size: f32, ring: u32) -> AnyElement {
        let c = self.colors;
        let key = m.avatar_hash.as_ref().map(|h| format!("{}/{h}", m.id));
        let face = match key.and_then(|k| self.avatars.get(&k)) {
            Some(i) => img(ImageSource::Render(i.clone())).size_full().into_any_element(),
            None => div()
                .size_full()
                .rounded(px(size / 2.0))
                .bg(rgb(name_color(&m.id)))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(size * 0.42))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(c.text))
                .child(m.name.chars().next().map(|ch| ch.to_uppercase().to_string()).unwrap_or_default())
                .into_any_element(),
        };
        let badge = (m.muted || m.deafened).then(|| {
            let b = (size * 0.36).max(20.0);
            div()
                .absolute()
                .right(px(-3.0))
                .bottom(px(-3.0))
                .w(px(b))
                .h(px(b))
                .rounded(px(b / 2.0))
                .bg(rgb(c.bg))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(if m.deafened { "headphones-off" } else { "mic-off" }, b * 0.58, c.warn))
        });
        let o = (size * 0.05).max(4.0) + 3.0;
        div()
            .relative()
            .flex_none()
            .w(px(size))
            .h(px(size))
            .children(m.speaking.then(|| {
                div()
                    .absolute()
                    .left(px(-o))
                    .top(px(-o))
                    .w(px(size + 2.0 * o))
                    .h(px(size + 2.0 * o))
                    .rounded(px(size / 2.0 + o))
                    .border_4()
                    .border_color(rgb(ring))
            }))
            .child(face)
            .children(badge)
            .into_any_element()
    }

    fn faces(&self, max: usize, size: f32, ring: u32) -> AnyElement {
        let c = self.colors;
        let members = &self.services.voice.members;
        let extra = members.len().saturating_sub(max.max(1));
        let shown = if extra > 0 { max.max(1) - 1 } else { members.len() };
        let more = (extra > 0).then(|| {
            div()
                .flex_none()
                .w(px(size))
                .h(px(size))
                .rounded(px(size / 2.0))
                .bg(rgb(c.active))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(size * 0.36))
                .text_color(rgb(c.text))
                .child(format!("+{}", extra + 1))
        });
        div()
            .flex()
            .items_center()
            .gap(px(size * 0.22))
            .children(members.iter().take(shown).map(|m| self.avatar(m, size, ring)))
            .children(more)
            .into_any_element()
    }

    fn voice_card(&self, m: &discord::Member, size: f32, ring: u32) -> AnyElement {
        let c = self.colors;
        div()
            .w(px(size + 48.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .child(self.avatar(m, size, ring))
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .text_size(px(if size > 100.0 { 22.0 } else { 18.0 }))
                    .text_color(rgb(if m.speaking { c.text } else { c.muted }))
                    .child(div().truncate().child(m.name.clone())),
            )
            .into_any_element()
    }

    fn voice_cards(&self, max: usize, size: f32, ring: u32) -> Vec<AnyElement> {
        let c = self.colors;
        let members = &self.services.voice.members;
        let extra = members.len().saturating_sub(max);
        let shown = if extra > 0 { max - 1 } else { members.len() };
        let mut out: Vec<AnyElement> = members.iter().take(shown).map(|m| self.voice_card(m, size, ring)).collect();
        if extra > 0 {
            out.push(
                div()
                    .w(px(size + 48.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .w(px(size))
                            .h(px(size))
                            .rounded(px(size / 2.0))
                            .bg(rgb(c.active))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(size * 0.32))
                            .text_color(rgb(c.text))
                            .child(format!("+{}", extra + 1)),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    fn voice_button(&self, r: Rect, b: VoiceBtn) -> AnyElement {
        let c = self.colors;
        let v = &self.services.voice;
        let ready = v.status == discord::Status::Ready;
        let on = match b {
            VoiceBtn::Mute => v.self_mute,
            VoiceBtn::Deafen => v.self_deaf,
            VoiceBtn::Leave => false,
        };
        let (name, label) = match (b, on) {
            (VoiceBtn::Mute, false) => ("mic", "mute"),
            (VoiceBtn::Mute, true) => ("mic-off", "muted"),
            (VoiceBtn::Deafen, false) => ("headphones", "deafen"),
            (VoiceBtn::Deafen, true) => ("headphones-off", "deafened"),
            (VoiceBtn::Leave, _) => ("leave", "leave"),
        };
        let warn = on || b == VoiceBtn::Leave;
        at(r)
            .rounded(px(r.h / 2.0))
            .bg(if on {
                alpha(c.warn, 0.28)
            } else if warn {
                alpha(c.warn, 0.14)
            } else {
                alpha(c.text, 0.08)
            })
            .border_1()
            .border_color(alpha(c.text, 0.09))
            .opacity(if ready { 1.0 } else { 0.4 })
            .flex()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .child(icon(name, 32.0, if warn { c.warn } else { c.text }))
            .child(
                div()
                    .text_size(px(26.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(c.text))
                    .child(label),
            )
            .into_any_element()
    }

    fn join_targets(&self) -> Vec<(discord::Channel, bool)> {
        let v = &self.services.voice;
        let mut out = Vec::new();
        if let Some(l) = &v.last_channel
            && !v.favourites.iter().any(|f| f.id == l.id)
        {
            out.push((l.clone(), true));
        }
        out.extend(v.favourites.iter().map(|f| (f.clone(), false)));
        out.truncate(4);
        out
    }

    fn join_pill(&self, ch: &discord::Channel, last: bool, r: Rect) -> AnyElement {
        let c = self.colors;
        at(r)
            .rounded(px(r.h / 2.0))
            .bg(alpha(c.text, 0.08))
            .border_1()
            .border_color(alpha(c.text, 0.09))
            .px(px(32.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .child(icon("headphones", 30.0, c.accent))
                    .child(
                        div()
                            .text_size(px(28.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(c.text))
                            .truncate()
                            .child(ch.name.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(22.0))
                    .text_color(rgb(c.muted))
                    .child(if last {
                        "rejoin".to_string()
                    } else if ch.people == 0 {
                        "empty".to_string()
                    } else {
                        format!("{} in here", ch.people)
                    }),
            )
            .into_any_element()
    }

    fn person_sheet(&self, m: &discord::Member) -> AnyElement {
        let c = self.colors;
        let vol = self.discord_vol.map(|x| x.0).unwrap_or(m.volume);
        let (h, inner_w) = (SHEET_SLIDER.h, SHEET_SLIDER.w - SHEET_SLIDER.h);
        let frac = (vol / 200.0).clamp(0.0, 1.0);
        let fill = if m.local_mute { c.warn } else { c.accent };
        let slider = at(SHEET_SLIDER)
            .rounded(px(h / 2.0))
            .bg(alpha(c.text, 0.08))
            .border_1()
            .border_color(alpha(c.text, 0.09))
            .children((frac > 0.0).then(|| {
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(px(h + inner_w * frac))
                    .rounded(px(h / 2.0))
                    .bg(alpha(fill, 0.35))
            }))
            .child(
                div()
                    .absolute()
                    .left(px(h / 2.0 + inner_w * 0.5))
                    .top(px(22.0))
                    .w(px(2.0))
                    .h(px(h - 44.0))
                    .bg(alpha(c.text, 0.25)),
            )
            .child(
                div()
                    .absolute()
                    .size_full()
                    .px(px(32.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(26.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(c.text))
                            .truncate()
                            .child(m.name.clone()),
                    )
                    .child(self.number(format!("{vol:.0}"), "%", 30.0, c.text)),
            );
        let mute = at(SHEET_MUTE)
            .rounded(px(SHEET_MUTE.h / 2.0))
            .bg(if m.local_mute { alpha(c.warn, 0.28) } else { alpha(c.text, 0.08) })
            .border_1()
            .border_color(alpha(c.text, 0.09))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(icon(
                if m.local_mute { "volume-off" } else { "volume" },
                30.0,
                if m.local_mute { c.warn } else { c.text },
            ))
            .child(
                div()
                    .text_size(px(22.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(c.text))
                    .child(if m.local_mute { "muted for you" } else { "mute for me" }),
            );
        let done = at(SHEET_DONE)
            .rounded(px(SHEET_DONE.h / 2.0))
            .bg(alpha(c.text, 0.08))
            .border_1()
            .border_color(alpha(c.text, 0.09))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(24.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(c.text))
            .child("done");
        div()
            .absolute()
            .size_full()
            .child(slider)
            .child(mute)
            .child(done)
            .into_any_element()
    }

    fn toast_view(&self) -> Option<AnyElement> {
        let c = self.colors;
        let (seq, _) = self.toast?;
        let n = self.services.voice.notifications.iter().find(|n| n.seq == seq)?;
        let size = 108.0;
        let face = match self.avatars.get(&format!("note/{seq}")) {
            Some(i) => img(ImageSource::Render(i.clone())).size_full().into_any_element(),
            None => div()
                .size_full()
                .rounded(px(size / 2.0))
                .bg(alpha(c.accent, 0.2))
                .flex()
                .items_center()
                .justify_center()
                .child(icon("message", 48.0, c.accent))
                .into_any_element(),
        };
        Some(
            at(TOAST)
                .rounded(px(36.0))
                .bg(rgb(c.tile))
                .border_1()
                .border_color(alpha(c.text, 0.12))
                .px(px(24.0))
                .flex()
                .items_center()
                .gap(px(26.0))
                .child(div().flex_none().w(px(size)).h(px(size)).child(face))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(30.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(c.text))
                                .truncate()
                                .child(n.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(26.0))
                                .line_height(px(34.0))
                                .text_color(alpha(c.text, 0.75))
                                .line_clamp(2)
                                .child(n.body.clone()),
                        ),
                )
                .into_any_element(),
        )
    }

    fn hero_discord(&self, r: Rect, accent: u32) -> AnyElement {
        let c = self.colors;
        let v = &self.services.voice;
        let (mute, deaf) = hero_discord_buttons(r);
        let rel = |x: Rect| Rect::new(x.x - r.x, x.y - r.y, x.w, x.h);
        let title = v.channel.as_ref().map(|ch| ch.name.clone()).unwrap_or_else(|| "voice".into());
        let body = match self.discord_note() {
            Some(note) => div()
                .text_size(px(28.0))
                .text_color(rgb(c.muted))
                .line_clamp(3)
                .child(note)
                .into_any_element(),
            None => div().flex().gap(px(22.0)).children(self.voice_cards(4, 96.0, accent)).into_any_element(),
        };
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .absolute()
                    .left(px(36.0))
                    .top(px(36.0))
                    .w(px(r.w - 72.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(self.label("discord"))
                    .child(
                        div()
                            .text_size(px(40.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(c.text))
                            .truncate()
                            .child(title),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(36.0))
                    .top(px(166.0))
                    .w(px(r.w - 72.0))
                    .child(body),
            )
            .child(self.voice_button(rel(mute), VoiceBtn::Mute))
            .child(self.voice_button(rel(deaf), VoiceBtn::Deafen))
            .into_any_element()
    }

    fn full_discord(&self) -> AnyElement {
        let c = self.colors;
        let v = &self.services.voice;
        let title = v.channel.as_ref().map(|ch| ch.name.clone()).unwrap_or_else(|| "discord".into());
        let info: Vec<String> = [v.channel.as_ref().and(v.ping).map(|p| format!("{p} ms")), v.user.clone()]
            .into_iter()
            .flatten()
            .collect();
        let right = (!info.is_empty()).then(|| {
            at(OUTPUT_PILL)
                .flex()
                .items_center()
                .justify_end()
                .text_size(px(20.0))
                .text_color(rgb(c.muted))
                .child(info.join("  ·  "))
                .into_any_element()
        });
        let sel = self
            .discord_sel
            .as_ref()
            .and_then(|id| v.members.iter().find(|m| &m.id == id));
        let mut root = div().size_full().relative().child(self.chrome(&title, right));
        let not_in_call = v.status == discord::Status::Ready && v.channel.is_none();
        match self.discord_note() {
            Some(_) if not_in_call => {
                let targets = self.join_targets();
                root = root
                    .child(
                        at(Rect::new(0.0, 120.0, W, 50.0))
                            .flex()
                            .justify_center()
                            .text_size(px(26.0))
                            .text_color(rgb(c.muted))
                            .child(if targets.is_empty() {
                                "not in a voice channel"
                            } else {
                                "not in a voice channel · tap one to join"
                            }),
                    )
                    .children(
                        targets
                            .iter()
                            .zip(join_rects(targets.len()))
                            .map(|((ch, last), r)| self.join_pill(ch, *last, r)),
                    );
            }
            Some(note) => {
                root = root.child(
                    at(DISCORD_AREA)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(30.0))
                        .text_color(rgb(c.muted))
                        .child(note),
                );
            }
            None => {
                let (size, rects) = voice_grid(v.members.len());
                let cards = self.voice_cards(rects.len(), size, c.accent);
                root = root.children(cards.into_iter().zip(rects).enumerate().map(|(i, (card, r))| {
                    let picked = sel.is_some_and(|m| v.members.get(i).is_some_and(|x| x.id == m.id));
                    at(r)
                        .rounded(px(24.0))
                        .bg(alpha(c.text, if picked { 0.1 } else { 0.0 }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card)
                }));
            }
        }
        match sel {
            Some(m) => root.child(self.person_sheet(m)).into_any_element(),
            None => root
                .children(
                    voice_buttons(v.channel.is_some())
                        .into_iter()
                        .map(|(r, b)| self.voice_button(r, b)),
                )
                .into_any_element(),
        }
    }

    fn full_plugin(&self, idx: usize) -> AnyElement {
        let c = self.colors;
        let accent = self.tile_accent(&self.pages[self.page][idx]);
        div()
            .size_full()
            .relative()
            .child(self.chrome("", None))
            .child(at(CONTENT).children(self.plugins.render(
                self.page, idx, CONTENT.w, CONTENT.h, c.text, c.muted, accent, c.warn,
            )))
            .into_any_element()
    }
}

impl Render for Deck {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_art();
        self.refresh_avatars();
        if self.lyrics_mode && matches!(self.full, Some((_, Full::Media))) {
            self.measure_lyrics(window);
        }
        for old in self.art.stale.drain(..) {
            let _ = window.drop_image(old);
        }
        let c = self.colors;
        let root = div()
            .size_full()
            .relative()
            .font_family(self.font.clone())
            .bg(rgb(c.bg));
        let now = Instant::now();
        let full_view = |view: Full| match view {
            Full::Media => self.full_media(),
            Full::Mixer => self.full_mixer(),
            Full::System => self.full_system(),
            Full::Clock => self.full_clock(),
            Full::Discord => self.full_discord(),
            Full::Plugin(idx) => self.full_plugin(idx),
        };
        let overlay = match (self.anim, self.full) {
            (Some(Anim::Open { from, start, dur }), Some((_, view))) => {
                Some((lerp_rect(from, FULL, Self::anim_progress(start, dur, now)), Self::anim_progress(start, dur, now), view))
            }
            (Some(Anim::Close { to, view: (_, view), start, dur }), None) => {
                let t = Self::anim_progress(start, dur, now);
                Some((lerp_rect(FULL, to, t), 1.0 - t, view))
            }
            _ => None,
        };
        if let (Some((_, view)), None) = (self.full, overlay) {
            return root
                .children(self.background_layer(false))
                .child(full_view(view))
                .children(self.toast_view());
        }

        let n = self.pages.len();
        let grid = |page: usize, dx: f32| -> Vec<AnyElement> {
            self.pages[page]
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let pressed = page == self.page && self.pressed == Some(i);
                    let r = Rect { x: t.rect.x + dx, ..t.rect };
                    match t.style {
                        Style::Tile => at(r)
                            .rounded(px(18.0))
                            .bg(rgb(if pressed { c.active } else { c.tile }))
                            .overflow_hidden()
                            .child(self.tile_body(page, i, t))
                            .into_any_element(),
                        Style::Hero => at(r)
                            .rounded(px(32.0))
                            .bg(alpha(c.text, if pressed { 0.11 } else { 0.07 }))
                            .border_1()
                            .border_color(alpha(c.text, 0.09))
                            .overflow_hidden()
                            .child(self.hero_body(page, i, t, r))
                            .into_any_element(),
                        Style::Glance => at(r)
                            .rounded(px(20.0))
                            .bg(alpha(c.text, if pressed { 0.08 } else { 0.0 }))
                            .px(px(20.0))
                            .child(self.glance_body(page, i, t, r))
                            .into_any_element(),
                        Style::Dock => {
                            let warn = match t.cfg.kind {
                                TileKind::Mic => self.services.mixer.default_source().is_none_or(|d| d.muted),
                                TileKind::Discord => self.services.voice.self_mute,
                                _ => false,
                            };
                            at(r)
                                .rounded(px(DOCK_H / 2.0))
                                .bg(if warn {
                                    alpha(c.warn, if pressed { 0.4 } else { 0.28 })
                                } else {
                                    alpha(c.text, if pressed { 0.16 } else { 0.08 })
                                })
                                .border_1()
                                .border_color(alpha(c.text, 0.09))
                                .child(self.dock_body(t))
                                .into_any_element()
                        }
                    }
                })
                .collect()
        };
        let off = self.page_offset;
        let is_hero = self.cfg.pages.get(self.page).is_some_and(|p| p.layout == Layout::Hero);
        let backdrop = self.background_layer(is_hero);
        let mut tiles = grid(self.page, off);
        if off < 0.0 && n > 1 {
            tiles.extend(grid((self.page + 1) % n, off + W));
        } else if off > 0.0 && n > 1 {
            tiles.extend(grid((self.page + n - 1) % n, off - W));
        }
        let dots = (n > 1).then(|| {
            div()
                .absolute()
                .bottom(px(6.0))
                .w_full()
                .flex()
                .justify_center()
                .gap(px(8.0))
                .children((0..n).map(|i| {
                    div()
                        .w(px(if i == self.page { 20.0 } else { 6.0 }))
                        .h(px(6.0))
                        .rounded(px(3.0))
                        .bg(rgb(if i == self.page { c.text } else { c.active }))
                }))
        });
        let overlay = overlay.map(|(r, t, view)| {
            at(r)
                .rounded(px(lerp(18.0, 0.0, t)))
                .overflow_hidden()
                .bg(rgb(c.bg))
                .children(
                    self.background_layer(false)
                        .into_iter()
                        .map(|l| div().absolute().left(px(-r.x)).top(px(-r.y)).w(px(W)).h(px(H)).child(l)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(-r.x))
                        .top(px(-r.y))
                        .w(px(W))
                        .h(px(H))
                        .opacity(t.clamp(0.0, 1.0))
                        .child(full_view(view)),
                )
        });
        root.children(backdrop)
            .children(tiles)
            .children(dots)
            .children(overlay)
            .children(self.toast_view())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_grid_exactly() {
        let cfg = Config::parse(crate::config::DEFAULT).unwrap();
        let tile = |at: [u32; 2], size: [u32; 2]| TileConfig {
            at,
            size,
            accent: None,
            kind: TileKind::Media,
        };
        let a = tile_rect(&cfg, &tile([0, 0], [1, 1]));
        let b = tile_rect(&cfg, &tile([cfg.grid.cols - 1, cfg.grid.rows - 1], [1, 1]));
        assert_eq!((a.x, a.y), (cfg.grid.padding, cfg.grid.padding));
        assert!((b.x + b.w - (cfg.width as f32 - cfg.grid.padding)).abs() < 0.01);
        assert!((b.y + b.h - (cfg.height as f32 - cfg.grid.padding)).abs() < 0.01);
        let big = tile_rect(&cfg, &tile([0, 0], [2, 2]));
        assert!((big.w - (2.0 * a.w + cfg.grid.gap)).abs() < 0.01);
    }

    #[test]
    fn easing_and_lerp() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert!(ease_out(0.5) > 0.5);
        let r = lerp_rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rect::new(10.0, 20.0, 30.0, 50.0), 0.5);
        assert_eq!(r, Rect::new(5.0, 10.0, 20.0, 30.0));
    }

    #[test]
    fn human_rates() {
        assert_eq!(human_rate(512.0), "512B");
        assert_eq!(human_rate(1536.0), "1.5K");
        assert_eq!(human_rate(250.0 * 1024.0 * 1024.0), "250M");
    }

    #[test]
    fn rect_contains_and_local() {
        let r = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert!(r.contains(P::new(10.0, 20.0)));
        assert!(!r.contains(P::new(110.0, 20.0)));
        assert_eq!(r.local(P::new(60.0, 45.0)), P::new(50.0, 25.0));
    }

    #[test]
    fn hsl_roundtrip_and_art_accent() {
        for c in [0xff7eb3, 0x204080, 0x000000, 0xffffff, 0x12ab34] {
            let (h, s, l) = rgb_to_hsl(c);
            let back = hsl_to_rgb(h, s, l);
            for shift in [16, 8, 0] {
                let a = ((c >> shift) & 0xff) as i32;
                let b = ((back >> shift) & 0xff) as i32;
                assert!((a - b).abs() <= 1, "{c:06x} -> {back:06x}");
            }
        }
        let grey = image::RgbaImage::from_pixel(32, 32, image::Rgba([90, 90, 90, 255]));
        assert_eq!(art_accent(&grey), 0xe8e6ea);
        let mut pink = image::RgbaImage::from_pixel(48, 48, image::Rgba([235, 90, 160, 255]));
        for x in 0..4 {
            for y in 0..4 {
                pink.put_pixel(x, y, image::Rgba([255, 230, 0, 255]));
            }
        }
        let (h, s, l) = rgb_to_hsl(art_accent(&pink));
        assert!(h > 0.85 || h < 0.02, "dominant pink should win over a bright yellow detail, hue {h}");
        assert!(s >= 0.55 && (l - 0.72).abs() < 0.02);
    }

    #[test]
    fn mixer_columns_fit_and_center() {
        let cols = Deck::mixer_columns(3);
        assert_eq!(cols.len(), 3);
        let left = cols[0].x - CONTENT.x;
        let right = CONTENT.x + CONTENT.w - (cols[2].x + cols[2].w);
        assert!((left - right).abs() < 0.01);
        assert!(Deck::mixer_columns(0).is_empty());
        assert!((Deck::track_value(MIXER_TRACK_TOP) - 1.0).abs() < 1e-6);
        assert_eq!(Deck::track_value(MIXER_TRACK_BOTTOM + 50.0), 0.0);
    }

    #[test]
    fn avatars_are_round_and_names_get_different_colours() {
        let a = round_avatar(&image::RgbaImage::from_pixel(64, 64, image::Rgba([10, 20, 30, 255])));
        let f = a.as_bytes(0).unwrap();
        let px = |x: usize, y: usize| f[(y * 160 + x) * 4 + 3];
        assert_eq!(px(0, 0), 0);
        assert_eq!(px(159, 159), 0);
        assert_eq!(px(80, 80), 255);
        assert_eq!(px(80, 2), 255);
        let hues: std::collections::HashSet<u32> =
            (1..=6).map(|i| (rgb_to_hsl(name_color(&i.to_string())).0 * 12.0).round() as u32).collect();
        assert!(hues.len() >= 4, "{hues:?}");
    }

    #[test]
    fn media_hit_targets_dont_overlap() {
        for lyrics in [false, true] {
            let l = media_layout(lyrics);
            let mut targets = vec![l.shuffle, l.prev, l.play, l.next, l.repeat, l.progress.grow(28.0), l.art];
            targets.extend(l.lyrics);
            for (i, a) in targets.iter().enumerate() {
                for b in &targets[i + 1..] {
                    let overlap =
                        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                    assert!(!overlap, "lyrics={lyrics}: {a:?} overlaps {b:?}");
                }
                assert!(a.x >= 0.0 && a.x + a.w <= W && a.y + a.h <= H, "{a:?}");
            }
        }
    }
}
