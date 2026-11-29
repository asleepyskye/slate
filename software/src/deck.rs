use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, FontWeight, ImageSource, IntoElement, ObjectFit, ParentElement, Render,
    RenderImage, SharedString, Styled, StyledImage, Window, div, img, px, rgb, rgba,
};

use crate::config::{Config, Metric, TileConfig, TileKind, hex};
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
    pub fn contains(&self, p: P) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }
    pub fn local(&self, p: P) -> P {
        P::new(p.x - self.x, p.y - self.y)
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

struct Placed {
    cfg: TileConfig,
    rect: Rect,
    run: RunHandle,
    drag: Option<f32>,
}

struct ArtCache {
    url: Option<String>,
    image: Option<Arc<RenderImage>>,
    stale: Vec<Arc<RenderImage>>,
}

pub struct Deck {
    cfg: Arc<Config>,
    colors: Colors,
    page: usize,
    pages: Vec<Vec<Placed>>,
    pressed: Option<usize>,
    drag_owner: Option<usize>,
    last_drag_consumed: bool,
    pub services: Services,
    pub plugins: Plugins,
    art: ArtCache,
    last_second: i64,
}

const MEDIA_CONTROLS_H: f32 = 0.30;

fn to_render_image(rgba: &image::RgbaImage) -> Arc<RenderImage> {
    let mut bgra = rgba.clone();
    for px in bgra.pixels_mut() {
        px.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(bgra)]))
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
    format!("{:.1}G", b as f64 / (1u64 << 30) as f64)
}

impl Deck {
    pub fn new(cfg: Arc<Config>, services: Services, plugins: Plugins) -> Self {
        let mut d = Self {
            colors: Self::colors(&cfg),
            pages: Vec::new(),
            page: 0,
            pressed: None,
            drag_owner: None,
            last_drag_consumed: false,
            services,
            plugins,
            art: ArtCache {
                url: None,
                image: None,
                stale: Vec::new(),
            },
            last_second: 0,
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
        self.pages = cfg
            .pages
            .iter()
            .map(|p| {
                p.tiles
                    .iter()
                    .map(|t| Placed {
                        rect: tile_rect(&cfg, t),
                        cfg: t.clone(),
                        run: Arc::new(Mutex::new(None)),
                        drag: None,
                    })
                    .collect()
            })
            .collect();
        self.plugins.configure(&cfg);
        self.page = self.page.min(self.pages.len().saturating_sub(1));
        self.cfg = cfg;
        self.pressed = None;
        self.drag_owner = None;
        self.update_page_needs();
    }

    pub fn set_page(&mut self, page: usize) {
        if page < self.pages.len() {
            self.page = page;
            self.pressed = None;
            self.drag_owner = None;
            self.update_page_needs();
        }
    }

    fn update_page_needs(&self) {
        let wants_top = self.pages[self.page]
            .iter()
            .any(|p| matches!(p.cfg.kind, TileKind::Stats) && p.cfg.size[1] >= 2);
        self.services.top_processes(wants_top);
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = self.services.poll();
        let now = chrono::Local::now().timestamp();
        if now != self.last_second {
            self.last_second = now;
            changed = true;
        }
        if self.plugins.poll() {
            changed = true;
        }
        changed
    }

    fn hit(&self, p: P) -> Option<usize> {
        self.pages[self.page].iter().position(|t| t.rect.contains(p))
    }

    pub fn gesture(&mut self, g: Gesture) {
        match g {
            Gesture::Down(p) => self.pressed = self.hit(p),
            Gesture::Tap(p) => {
                self.pressed = None;
                if let Some(i) = self.hit(p) {
                    let local = self.pages[self.page][i].rect.local(p);
                    self.tap(i, local);
                }
            }
            Gesture::LongPress(p) => {
                if let Some(i) = self.hit(p) {
                    let local = self.pages[self.page][i].rect.local(p);
                    self.long_press(i, local);
                }
            }
            Gesture::DragStart { start, pos } => {
                self.last_drag_consumed = false;
                self.drag_owner = self
                    .hit(start)
                    .filter(|&i| self.wants_drag(i, self.pages[self.page][i].rect.local(start)));
                if let Some(i) = self.drag_owner {
                    self.last_drag_consumed = true;
                    self.drag(i, start, pos, false);
                } else {
                    self.pressed = None;
                }
            }
            Gesture::Drag { start, pos } => {
                if let Some(i) = self.drag_owner {
                    self.drag(i, start, pos, false);
                }
            }
            Gesture::DragEnd { start, pos } => {
                if let Some(i) = self.drag_owner.take() {
                    self.drag(i, start, pos, true);
                }
                self.pressed = None;
            }
            Gesture::Swipe { dir, .. } => {
                if self.last_drag_consumed {
                    return;
                }
                let n = self.pages.len();
                match dir {
                    Dir::Left => self.set_page((self.page + 1) % n),
                    Dir::Right => self.set_page((self.page + n - 1) % n),
                    _ => {}
                }
            }
        }
    }

    fn wants_drag(&self, i: usize, local: P) -> bool {
        let t = &self.pages[self.page][i];
        match &t.cfg.kind {
            TileKind::Volume | TileKind::Mixer => true,
            TileKind::Media => {
                local.y < t.rect.h * (1.0 - MEDIA_CONTROLS_H) || t.cfg.size == [1, 1]
            }
            TileKind::Plugin { .. } => true,
            _ => false,
        }
    }

    fn tap(&mut self, i: usize, local: P) {
        let t = &self.pages[self.page][i];
        let (w, h) = (t.rect.w, t.rect.h);
        match t.cfg.kind.clone() {
            TileKind::Command { command, .. } => {
                let run = t.run.clone();
                self.services.run(&command, &run);
            }
            TileKind::Page { page, .. } => self.set_page(page),
            TileKind::Media => self.media_tap(t.cfg.size, w, h, local),
            TileKind::Mic => {
                if let Some(d) = self.services.mixer.default_source() {
                    self.services.audio(audio::Command::ToggleMute(d.id));
                }
            }
            TileKind::Volume => {
                if let Some(d) = self.services.mixer.default_sink() {
                    self.services.audio(audio::Command::ToggleMute(d.id));
                }
            }
            TileKind::Mixer => {
                if local.y < MIXER_HEADER {
                    self.cycle_sink();
                } else if let Some(id) = self.mixer_column(w, local.x) {
                    self.services.audio(audio::Command::ToggleMute(id));
                }
            }
            TileKind::Plugin { .. } => self.plugins.event(i, self.page, "tap", local, w, h),
            TileKind::Clock { .. } | TileKind::Stat { .. } | TileKind::Stats => {}
        }
    }

    fn long_press(&mut self, i: usize, local: P) {
        let t = &self.pages[self.page][i];
        let (w, h) = (t.rect.w, t.rect.h);
        match &t.cfg.kind {
            TileKind::Media => self.services.media(media::Command::CyclePlayer),
            TileKind::Plugin { .. } => self.plugins.event(i, self.page, "long-press", local, w, h),
            _ => {}
        }
    }

    fn media_tap(&mut self, size: [u32; 2], w: f32, h: f32, local: P) {
        let Some(np) = self.services.now_playing.active.clone() else {
            return;
        };
        if size == [1, 1] {
            self.services.media(media::Command::PlayPause);
            return;
        }
        if np.cider.is_some() && local.x > w - 70.0 && local.y < 70.0 {
            let liked = np.cider.as_ref().and_then(|c| c.liked).unwrap_or(false);
            self.services.media(media::Command::Rate(if liked {
                media::Rating::Unset
            } else {
                media::Rating::Like
            }));
            return;
        }
        if local.y >= h * (1.0 - MEDIA_CONTROLS_H) {
            let third = w / 3.0;
            let cmd = if local.x < third {
                media::Command::Previous
            } else if local.x < 2.0 * third {
                media::Command::PlayPause
            } else {
                media::Command::Next
            };
            self.services.media(cmd);
        } else {
            self.services.media(media::Command::PlayPause);
        }
    }

    fn drag(&mut self, i: usize, start: P, pos: P, end: bool) {
        let rect = self.pages[self.page][i].rect;
        let kind = self.pages[self.page][i].cfg.kind.clone();
        let (ls, lp) = (rect.local(start), rect.local(pos));
        match kind {
            TileKind::Volume => {
                let v = (1.0 - lp.y / rect.h).clamp(0.0, 1.0);
                self.pages[self.page][i].drag = (!end).then_some(v);
                if let Some(d) = self.services.mixer.default_sink() {
                    self.services.audio(audio::Command::SetVolume(d.id, v));
                }
            }
            TileKind::Mixer => {
                if let Some(id) = self.mixer_column(rect.w, ls.x) {
                    let (top, bottom) = mixer_track(rect.h);
                    let v = (1.0 - (lp.y - top) / (bottom - top)).clamp(0.0, 1.0);
                    self.services.audio(audio::Command::SetVolume(id, v));
                }
            }
            TileKind::Media if end => {
                let dx = lp.x - ls.x;
                if dx.abs() > 60.0 {
                    self.services.media(if dx < 0.0 {
                        media::Command::Next
                    } else {
                        media::Command::Previous
                    });
                }
            }
            TileKind::Plugin { .. } => {
                let what = if end { "drag-end" } else { "drag" };
                self.plugins
                    .event(i, self.page, what, lp, rect.w, rect.h);
            }
            _ => {}
        }
    }

    fn mixer_entries(&self) -> Vec<(u32, String, Option<f32>, bool)> {
        let m = &self.services.mixer;
        let mut out = Vec::new();
        if let Some(d) = m.default_sink() {
            out.push((d.id, "master".to_string(), d.volume, d.muted));
        }
        for s in m.playback.iter().take(7) {
            out.push((s.id, s.app.clone(), s.volume, s.muted));
        }
        out
    }

    fn mixer_column(&self, w: f32, x: f32) -> Option<u32> {
        let entries = self.mixer_entries();
        if entries.is_empty() {
            return None;
        }
        let col = ((x / w) * entries.len() as f32).floor() as usize;
        entries.get(col.min(entries.len() - 1)).map(|e| e.0)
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
        if let Some(old) = self.art.image.take() {
            self.art.stale.push(old);
        }
        self.art.image = art.map(|a| to_render_image(&a.image));
        self.art.url = url;
    }
}

const MIXER_HEADER: f32 = 44.0;

fn mixer_track(h: f32) -> (f32, f32) {
    (MIXER_HEADER + 40.0, h - 44.0)
}

fn label(c: &Colors, s: impl Into<SharedString>) -> gpui::Div {
    div().text_size(px(17.0)).text_color(rgb(c.muted)).child(s.into())
}

fn sparkline(values: impl ExactSizeIterator<Item = f32>, max: f32, h: f32, w: f32, color: u32) -> AnyElement {
    let n = ((w / 5.0) as usize).max(1);
    let vals: Vec<f32> = values.collect();
    let start = vals.len().saturating_sub(n);
    div()
        .flex()
        .items_end()
        .gap(px(1.0))
        .h(px(h))
        .w_full()
        .children(vals[start..].iter().map(|v| {
            let frac = if max > 0.0 { (v / max).clamp(0.0, 1.0) } else { 0.0 };
            div()
                .w(px(4.0))
                .h(px((frac * h).max(1.0)))
                .rounded(px(1.5))
                .bg(rgb(color))
        }))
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
                .w(gpui::relative(frac.clamp(0.0, 1.0)))
                .rounded(px(h / 2.0))
                .bg(rgb(color)),
        )
        .into_any_element()
}

impl Deck {
    fn tile_body(&self, t: &Placed, window: &mut Window) -> AnyElement {
        let c = &self.colors;
        let (w, h) = (t.rect.w, t.rect.h);
        let now = Instant::now();
        match &t.cfg.kind {
            TileKind::Clock { seconds } => {
                let n = chrono::Local::now();
                let time = if *seconds {
                    n.format("%H:%M:%S").to_string()
                } else {
                    n.format("%H:%M").to_string()
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .text_size(px((h * 0.30).min(w * 0.26)))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(c.text))
                            .child(time),
                    )
                    .child(label(c, n.format("%a %-d %b").to_string().to_lowercase()))
                    .into_any_element()
            }
            TileKind::Command { label: l, .. } | TileKind::Page { label: l, .. } => {
                let status = match &t.cfg.kind {
                    TileKind::Command { .. } => run_label(*t.run.lock().unwrap(), now),
                    _ => Some(("→".into(), false)),
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(26.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(c.text))
                            .child(l.clone()),
                    )
                    .children(status.map(|(s, bad)| {
                        div()
                            .text_size(px(17.0))
                            .text_color(rgb(if bad { c.warn } else { c.accent }))
                            .child(s)
                    }))
                    .into_any_element()
            }
            TileKind::Media => self.media_body(t, window),
            TileKind::Stat { metric, sensor } => self.stat_body(*metric, sensor.as_deref(), w, h),
            TileKind::Stats => self.stats_body(w, h),
            TileKind::Mic => {
                let src = self.services.mixer.default_source();
                let muted = src.map(|d| d.muted).unwrap_or(true);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .gap(px(4.0))
                    .child(label(c, "mic"))
                    .child(
                        div()
                            .text_size(px(38.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(if muted { c.warn } else { c.text }))
                            .child(if src.is_none() {
                                "none"
                            } else if muted {
                                "muted"
                            } else {
                                "live"
                            }),
                    )
                    .children(src.and_then(|d| d.volume).map(|v| {
                        label(c, format!("{:.0}%", v * 100.0))
                    }))
                    .into_any_element()
            }
            TileKind::Volume => {
                let sink = self.services.mixer.default_sink();
                let v = t.drag.or(sink.and_then(|d| d.volume)).unwrap_or(0.0);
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
                            .h(gpui::relative(v.clamp(0.0, 1.0)))
                            .bg(rgba((if muted { c.warn } else { c.accent }) << 8 | 0x40)),
                    )
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .items_center()
                            .child(label(c, "volume"))
                            .child(
                                div()
                                    .text_size(px(40.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(if muted { c.warn } else { c.text }))
                                    .child(if muted {
                                        "muted".to_string()
                                    } else {
                                        format!("{:.0}%", v * 100.0)
                                    }),
                            ),
                    )
                    .into_any_element()
            }
            TileKind::Mixer => self.mixer_body(w, h),
            TileKind::Plugin { path, .. } => {
                let idx = self.pages[self.page]
                    .iter()
                    .position(|p| std::ptr::eq(p, t))
                    .unwrap_or(0);
                self.plugins
                    .render(self.page, idx, w, h, c.text, c.muted, c.accent, c.warn)
                    .unwrap_or_else(|| {
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .items_center()
                            .child(label(c, "plugin"))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .text_color(rgb(c.warn))
                                    .child(
                                        path.file_name()
                                            .map(|f| f.to_string_lossy().into_owned())
                                            .unwrap_or_default(),
                                    ),
                            )
                            .into_any_element()
                    })
            }
        }
    }

    fn media_body(&self, t: &Placed, _window: &mut Window) -> AnyElement {
        let c = &self.colors;
        let (w, h) = (t.rect.w, t.rect.h);
        let Some(np) = &self.services.now_playing.active else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .child(label(c, "nothing playing"))
                .into_any_element();
        };
        let playing = np.status == media::Status::Playing;
        let art = |side: f32| -> AnyElement {
            match &self.art.image {
                Some(image) => img(ImageSource::Render(image.clone()))
                    .w(px(side))
                    .h(px(side))
                    .rounded(px(12.0))
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => div()
                    .w(px(side))
                    .h(px(side))
                    .rounded(px(12.0))
                    .bg(rgb(c.active))
                    .into_any_element(),
            }
        };
        let play_glyph = if playing { "❚❚" } else { "▶" };

        if t.cfg.size == [1, 1] {
            return div()
                .size_full()
                .relative()
                .child(art(w.min(h) - 28.0))
                .child(
                    div()
                        .absolute()
                        .right(px(4.0))
                        .bottom(px(4.0))
                        .text_size(px(30.0))
                        .text_color(rgb(c.text))
                        .child(play_glyph),
                )
                .into_any_element();
        }

        let length = np.track.length.unwrap_or_default();
        let pos = np.position();
        let frac = if length.is_zero() {
            0.0
        } else {
            pos.as_secs_f32() / length.as_secs_f32()
        };
        let controls_h = h * MEDIA_CONTROLS_H;
        let top_h = h - controls_h;
        let art_side = (top_h - 56.0).min(w * 0.45).max(40.0);
        let liked = np.cider.as_ref().and_then(|x| x.liked);

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(top_h - 44.0))
                    .flex()
                    .gap(px(16.0))
                    .child(art(art_side))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .child(label(c, np.identity.to_lowercase()))
                                    .children(liked.map(|l| {
                                        div()
                                            .text_size(px(30.0))
                                            .text_color(rgb(if l { c.warn } else { c.muted }))
                                            .child(if l { "♥" } else { "♡" })
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(26.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(c.text))
                                    .line_clamp(2)
                                    .child(np.track.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(19.0))
                                    .text_color(rgb(c.text))
                                    .truncate()
                                    .child(np.track.artist()),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .text_color(rgb(c.muted))
                                    .truncate()
                                    .child(np.track.album.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .h(px(44.0))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(6.0))
                    .child(bar(frac, c.accent, c.active, 6.0))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(14.0))
                            .text_color(rgb(c.muted))
                            .child(mmss(pos))
                            .child(if length.is_zero() { String::new() } else { mmss(length) }),
                    ),
            )
            .child(
                div()
                    .h(px(controls_h))
                    .flex()
                    .items_center()
                    .justify_around()
                    .text_color(rgb(c.text))
                    .child(div().text_size(px(30.0)).child("◀◀"))
                    .child(
                        div()
                            .w(px(76.0))
                            .h(px(76.0))
                            .rounded(px(38.0))
                            .bg(rgb(c.accent))
                            .text_color(rgb(c.bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(30.0))
                            .child(play_glyph),
                    )
                    .child(div().text_size(px(30.0)).child("▶▶")),
            )
            .into_any_element()
    }

    fn stat_body(&self, metric: Metric, sensor: Option<&str>, w: f32, h: f32) -> AnyElement {
        let c = &self.colors;
        let Some(stats) = &self.services.system else {
            return label(c, "no stats").into_any_element();
        };
        let l = &stats.latest;
        let hist = &stats.history;
        let (name, value, sub, series, max): (&str, String, String, Option<&sysstats::Ring>, f32) =
            match metric {
                Metric::Cpu => (
                    "cpu",
                    format!("{:.0}%", l.cpu.total),
                    format!("{} cores · {:.1} GHz", l.cpu.cores.len(), l.cpu.freq_mhz as f32 / 1000.0),
                    Some(&hist.cpu),
                    100.0,
                ),
                Metric::Mem => (
                    "memory",
                    format!(
                        "{:.0}%",
                        l.mem.used as f64 / l.mem.total.max(1) as f64 * 100.0
                    ),
                    format!("{} / {}", gib(l.mem.used), gib(l.mem.total)),
                    Some(&hist.mem),
                    100.0,
                ),
                Metric::Gpu => {
                    let g = l.gpus.first();
                    (
                        "gpu",
                        g.and_then(|g| g.busy)
                            .map(|b| format!("{b:.0}%"))
                            .unwrap_or_else(|| "–".into()),
                        g.map(|g| {
                            format!(
                                "{} · {}",
                                g.temp.map(|t| format!("{t:.0}°")).unwrap_or_default(),
                                g.watts.map(|w| format!("{w:.0} W")).unwrap_or_default()
                            )
                        })
                        .unwrap_or_default(),
                        Some(&hist.gpu),
                        100.0,
                    )
                }
                Metric::Net => {
                    let (rx, tx) = l.net_total();
                    (
                        "network",
                        format!("↓{}", human_rate(rx)),
                        format!("↑{}/s", human_rate(tx)),
                        Some(&hist.net_rx),
                        hist.net_rx.max().max(1024.0),
                    )
                }
                Metric::Disk => {
                    let (r, wr) = l.disk_total();
                    (
                        "disk",
                        format!("r {}", human_rate(r)),
                        format!("w {}/s", human_rate(wr)),
                        Some(&hist.disk_read),
                        hist.disk_read.max().max(1024.0),
                    )
                }
                Metric::Temp => {
                    let t = match sensor {
                        Some(s) => l.temps.iter().find(|t| t.label.contains(s)),
                        None => l
                            .temps
                            .iter()
                            .max_by(|a, b| a.celsius.total_cmp(&b.celsius)),
                    };
                    (
                        "temp",
                        t.map(|t| format!("{:.0}°", t.celsius))
                            .unwrap_or_else(|| "–".into()),
                        t.map(|t| t.label.clone()).unwrap_or_default(),
                        None,
                        0.0,
                    )
                }
            };
        let inner_w = w - 28.0;
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(label(c, name))
                    .child(
                        div()
                            .text_size(px((h * 0.22).min(44.0)))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(c.text))
                            .child(value),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .text_color(rgb(c.muted))
                            .truncate()
                            .child(sub),
                    ),
            )
            .children(series.map(|s| sparkline(s.iter(), max, h * 0.28, inner_w, c.accent)))
            .into_any_element()
    }

    fn stats_body(&self, _w: f32, h: f32) -> AnyElement {
        let c = &self.colors;
        let Some(stats) = &self.services.system else {
            return label(c, "no stats").into_any_element();
        };
        let l = &stats.latest;
        let row = |name: &str, frac: f32, text: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(label(c, name.to_string()))
                        .child(div().text_size(px(16.0)).text_color(rgb(c.text)).child(text)),
                )
                .child(bar(frac, c.accent, c.active, 5.0))
        };
        let mem = l.mem.used as f32 / l.mem.total.max(1) as f32;
        let gpu = l.gpus.first();
        let hottest = l.temps.iter().max_by(|a, b| a.celsius.total_cmp(&b.celsius));
        let (rx, tx) = l.net_total();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(row("cpu", l.cpu.total / 100.0, format!("{:.0}%", l.cpu.total)))
            .child(row("mem", mem, gib(l.mem.used)))
            .children(gpu.map(|g| {
                let b = g.busy.unwrap_or(0.0);
                row("gpu", b / 100.0, format!("{b:.0}%"))
            }))
            .children(hottest.map(|t| {
                row("temp", t.celsius / 100.0, format!("{:.0}°", t.celsius))
            }))
            .child(
                div()
                    .text_size(px(15.0))
                    .text_color(rgb(c.muted))
                    .child(format!("↓{}/s ↑{}/s", human_rate(rx), human_rate(tx))),
            )
            .children((h > 300.0).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .children(l.top.iter().take(5).map(|p| {
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(14.0))
                            .child(div().text_color(rgb(c.text)).truncate().child(p.name.clone()))
                            .child(div().text_color(rgb(c.muted)).child(format!("{:.0}%", p.cpu)))
                    }))
            }))
            .into_any_element()
    }

    fn mixer_body(&self, w: f32, h: f32) -> AnyElement {
        let c = &self.colors;
        let entries = self.mixer_entries();
        let sink = self.services.mixer.default_sink();
        let (top, bottom) = mixer_track(h);
        let track_h = bottom - top;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(MIXER_HEADER - 14.0))
                    .flex()
                    .justify_between()
                    .child(label(c, "mixer"))
                    .child(
                        div()
                            .text_size(px(16.0))
                            .text_color(rgb(c.text))
                            .truncate()
                            .child(sink.map(|s| s.label.clone()).unwrap_or_else(|| "no output".into())),
                    ),
            )
            .child(if entries.is_empty() {
                label(c, "nothing to mix").into_any_element()
            } else {
                div()
                    .flex_1()
                    .flex()
                    .children(entries.iter().map(|(_, name, vol, muted)| {
                        let v = vol.unwrap_or(0.0);
                        let color = if *muted { c.warn } else { c.accent };
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .h(px(28.0))
                                    .text_size(px(18.0))
                                    .text_color(rgb(if *muted { c.warn } else { c.text }))
                                    .child(if *muted {
                                        "muted".into()
                                    } else {
                                        format!("{:.0}%", v * 100.0)
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(((w / entries.len() as f32) * 0.35).clamp(18.0, 44.0)))
                                    .h(px(track_h))
                                    .rounded(px(10.0))
                                    .bg(rgb(c.active))
                                    .flex()
                                    .flex_col()
                                    .justify_end()
                                    .child(
                                        div()
                                            .w_full()
                                            .h(gpui::relative(v.clamp(0.0, 1.0) / 1.0))
                                            .rounded(px(10.0))
                                            .bg(rgb(color)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .text_color(rgb(c.muted))
                                    .truncate()
                                    .max_w(px(w / entries.len() as f32 - 8.0))
                                    .child(name.clone()),
                            )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }
}

impl Render for Deck {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_art();
        for old in self.art.stale.drain(..) {
            let _ = window.drop_image(old);
        }
        let c = self.colors;
        let font: SharedString = self.cfg.font.clone().into();
        let tiles: Vec<AnyElement> = self.pages[self.page]
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let pressed = self.pressed == Some(i);
                div()
                    .absolute()
                    .left(px(t.rect.x))
                    .top(px(t.rect.y))
                    .w(px(t.rect.w))
                    .h(px(t.rect.h))
                    .rounded(px(20.0))
                    .bg(rgb(if pressed { c.active } else { c.tile }))
                    .overflow_hidden()
                    .p(px(14.0))
                    .child(self.tile_body(t, window))
                    .into_any_element()
            })
            .collect();
        let n = self.pages.len();
        let dots = (n > 1).then(|| {
            div()
                .absolute()
                .bottom(px(5.0))
                .w_full()
                .flex()
                .justify_center()
                .gap(px(8.0))
                .children((0..n).map(|i| {
                    div()
                        .w(px(if i == self.page { 18.0 } else { 7.0 }))
                        .h(px(7.0))
                        .rounded(px(4.0))
                        .bg(rgb(if i == self.page { c.accent } else { c.muted }))
                }))
        });
        div()
            .size_full()
            .relative()
            .font_family(font)
            .bg(rgb(c.bg))
            .children(tiles)
            .children(dots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_grid_exactly() {
        let cfg = Config::parse(crate::config::DEFAULT).unwrap();
        let first = TileConfig {
            at: [0, 0],
            size: [1, 1],
            kind: TileKind::Media,
        };
        let last = TileConfig {
            at: [cfg.grid.cols - 1, cfg.grid.rows - 1],
            size: [1, 1],
            kind: TileKind::Media,
        };
        let a = tile_rect(&cfg, &first);
        let b = tile_rect(&cfg, &last);
        assert_eq!((a.x, a.y), (cfg.grid.padding, cfg.grid.padding));
        assert!((b.x + b.w - (cfg.width as f32 - cfg.grid.padding)).abs() < 0.01);
        assert!((b.y + b.h - (cfg.height as f32 - cfg.grid.padding)).abs() < 0.01);
        let big = tile_rect(
            &cfg,
            &TileConfig {
                at: [0, 0],
                size: [2, 2],
                kind: TileKind::Media,
            },
        );
        assert!((big.w - (2.0 * a.w + cfg.grid.gap)).abs() < 0.01);
    }

    #[test]
    fn human_rates() {
        assert_eq!(human_rate(512.0), "512B");
        assert_eq!(human_rate(1536.0), "1.5K");
        assert_eq!(human_rate(250.0 * 1024.0 * 1024.0), "250M");
    }

    #[test]
    fn rect_contains_and_local() {
        let r = Rect { x: 10.0, y: 20.0, w: 100.0, h: 50.0 };
        assert!(r.contains(P::new(10.0, 20.0)));
        assert!(!r.contains(P::new(110.0, 20.0)));
        assert_eq!(r.local(P::new(60.0, 45.0)), P::new(50.0, 25.0));
    }
}
