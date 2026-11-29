#![feature(write_all_vectored)]

mod assets;
mod config;
mod deck;
mod editor;
mod frame;
mod mirror;
mod plugins;
mod services;
mod splash;
mod touch;
mod usb;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, HeadlessAppContext, px, size};

use crate::frame::Rotation;
use crate::touch::{P, Recognizer, Tuning};
use crate::usb::Slot;

struct Args {
    config: Option<PathBuf>,
    png: Option<PathBuf>,
    frames: u32,
    page: Option<usize>,
    usb: bool,
    taps: Vec<P>,
    tap_every: u32,
    splash: Option<PathBuf>,
    debug_touch: bool,
    device_preview: bool,
    mirror: bool,
    editor: bool,
}

const HELP: &str = "slate [--config FILE] [--no-usb] [--png OUT.png [--frames N] [--page N] [--tap X,Y]... [--tap-every FRAMES]] [--splash OUT.jpg] [--debug-touch] [--device-preview] [--mirror] [--editor]";

fn args() -> anyhow::Result<Args> {
    let mut a = Args {
        config: None,
        png: None,
        frames: 3,
        page: None,
        usb: true,
        taps: Vec::new(),
        tap_every: 1,
        splash: None,
        debug_touch: false,
        device_preview: false,
        mirror: false,
        editor: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().ok_or_else(|| anyhow::anyhow!("{arg} needs a value\n{HELP}"));
        match arg.as_str() {
            "--config" => a.config = Some(val()?.into()),
            "--png" => a.png = Some(val()?.into()),
            "--frames" => a.frames = val()?.parse()?,
            "--page" => a.page = Some(val()?.parse()?),
            "--no-usb" => a.usb = false,
            "--debug-touch" => a.debug_touch = true,
            "--mirror" => a.mirror = true,
            "--editor" => a.editor = true,
            "--device-preview" => a.device_preview = true,
            "--tap-every" => a.tap_every = val()?.parse::<u32>()?.max(1),
            "--splash" => a.splash = Some(val()?.into()),
            "--tap" => {
                let v = val()?;
                let (x, y) = v
                    .split_once(',')
                    .ok_or_else(|| anyhow::anyhow!("--tap wants X,Y"))?;
                a.taps.push(P::new(x.trim().parse()?, y.trim().parse()?));
            }
            "-h" | "--help" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown argument {other}\n{HELP}"),
        }
    }
    Ok(a)
}

fn native_to_logical(cfg: &config::Config, t: &lib::protocol::TouchInput) -> Option<P> {
    if t.count == 0 {
        return None;
    }
    let (ow, oh) = cfg.rotation.output_size(cfg.width, cfg.height);
    let x = (t.points[0].x as u32).min(ow - 1);
    let y = (t.points[0].y as u32).min(oh - 1);
    let (lx, ly) = cfg.rotation.inverse(cfg.width, cfg.height, x, y);
    Some(P::new(lx as f32, ly as f32))
}

struct EncodeJob {
    img: Arc<image::RgbaImage>,
    rotation: Rotation,
    quality: u8,
    chroma: frame::Chroma,
    panel: frame::Panel,
    moving: bool,
}

const IDLE_WAIT: Duration = Duration::from_millis(100);
const KEYFRAME: Duration = Duration::from_secs(3);

fn spawn_encoder(
    input: Arc<Slot<EncodeJob>>,
    output: Arc<Slot<Vec<u8>>>,
    last_jpeg: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    pixel_format: Arc<std::sync::atomic::AtomicU8>,
    stats: mpsc::Sender<Duration>,
) {
    std::thread::Builder::new()
        .name("encoder".into())
        .spawn(move || {
            loop {
                let Some(job) = input.take_timeout(Duration::from_secs(1)) else {
                    continue;
                };
                let start = Instant::now();
                let (mut rgb, w, h) =
                    frame::rotate_to_rgb(job.img.as_raw(), job.img.width(), job.img.height(), job.rotation);
                let reported = pixel_format.load(std::sync::atomic::Ordering::Relaxed);
                if !job.moving && job.panel.resolve(reported) == frame::Panel::Rgb565 {
                    frame::dither_565(&mut rgb, w);
                }
                match frame::encode_jpeg(&rgb, w, h, job.quality, job.chroma) {
                    Ok(jpeg) => {
                        if !job.moving {
                            *last_jpeg.lock().unwrap() = Some(jpeg.clone());
                        }
                        output.put(jpeg);
                        let _ = stats.send(start.elapsed());
                    }
                    Err(e) => eprintln!("encoder: {e}"),
                }
            }
        })
        .expect("spawn encoder");
}

const DEFAULT_MIRROR: &str = "127.0.0.1:7373";

fn spawn_mirror_encoder(input: Arc<Slot<Arc<image::RgbaImage>>>, mirror: mirror::Mirror) {
    std::thread::Builder::new()
        .name("mirror-enc".into())
        .spawn(move || {
            loop {
                let Some(img) = input.take_timeout(Duration::from_secs(1)) else {
                    continue;
                };
                let (rgb, w, h) = frame::rotate_to_rgb(img.as_raw(), img.width(), img.height(), Rotation::R0);
                match frame::encode_jpeg(&rgb, w, h, 85, frame::Chroma::S444) {
                    Ok(jpeg) => mirror.publish(jpeg),
                    Err(e) => eprintln!("mirror: {e}"),
                }
            }
        })
        .expect("spawn mirror encoder");
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn,wgpu=error,naga=error".into()),
        )
        .with_target(false)
        .without_time()
        .with_writer(std::io::stderr)
        .init();
    let a = args()?;
    let path = a.config.clone().unwrap_or_else(config::default_path);
    let (mut watched, cfg) = config::Watched::load(Some(path))?;
    match &watched.path {
        Some(p) if p.exists() => eprintln!("config: {}", p.display()),
        Some(p) => eprintln!("config: built-in default ({} doesn't exist yet)", p.display()),
        None => eprintln!("config: built-in default"),
    }
    if let Some(out) = &a.splash {
        return splash::render(&cfg, out);
    }
    let mut cfg = Arc::new(cfg);

    let services = services::Services::start(&cfg)?;
    let plugins = plugins::Plugins::default();

    let text = Arc::new(gpui_wgpu::CosmicTextSystem::new(&config::resolve_font(
        &cfg.font,
        "sans-serif",
    )));
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(assets::Assets), || {
        Ok(Some(Box::new(gpui_wgpu::WgpuHeadlessRenderer::new()?)
            as Box<dyn gpui::PlatformHeadlessRenderer>))
    });
    let deck_cfg = cfg.clone();
    let window = cx.open_window(
        size(px(cfg.width as f32), px(cfg.height as f32)),
        move |_, cx| cx.new(|_| deck::Deck::new(deck_cfg, services, plugins)),
    )?;
    let any: AnyWindowHandle = window.into();
    cx.simulate_window_scale_factor_change(any, 1.0);
    if let Some(p) = a.page {
        cx.update(|app| window.update(app, |d, _, _| d.set_page(p)))?;
    }

    let (touch_tx, touch_rx) = mpsc::channel();
    let link = a
        .usb
        .then(|| a.png.is_none())
        .filter(|&b| b)
        .map(|_| usb::spawn(touch_tx));
    let to_encode: Arc<Slot<EncodeJob>> = Arc::default();
    let last_jpeg: Arc<std::sync::Mutex<Option<Vec<u8>>>> = Arc::default();
    let (enc_tx, enc_rx) = mpsc::channel();
    if let Some(link) = &link {
        spawn_encoder(
            to_encode.clone(),
            link.frames.clone(),
            last_jpeg.clone(),
            link.pixel_format.clone(),
            enc_tx,
        );
    }
    let job = |img: Arc<image::RgbaImage>, cfg: &config::Config, moving: bool| EncodeJob {
        img,
        rotation: cfg.rotation,
        quality: if moving { cfg.quality.min(75) } else { cfg.quality },
        chroma: cfg.chroma,
        panel: cfg.panel,
        moving,
    };

    let mirror_addr = cfg
        .mirror
        .listen
        .clone()
        .or_else(|| (a.mirror || a.editor).then(|| DEFAULT_MIRROR.to_owned()))
        .filter(|_| a.png.is_none());
    let to_mirror: Arc<Slot<Arc<image::RgbaImage>>> = Arc::default();
    let editor_path = watched.path.clone().unwrap_or_else(|| {
        a.config.clone().unwrap_or_else(config::default_path)
    });
    let mirror = match mirror_addr {
        Some(addr) => match mirror::Mirror::start(&addr, Some(editor::Editor::new(editor_path))) {
            Ok(m) => {
                eprintln!("mirror: http://{}  editor: http://{}/config", m.addr, m.addr);
                spawn_mirror_encoder(to_mirror.clone(), m.clone());
                Some(m)
            }
            Err(e) => {
                eprintln!("mirror: couldn't listen on {addr}: {e}");
                None
            }
        },
        None => None,
    };
    let mut was_watching = false;

    let mut recognizer = Recognizer::new(Tuning::default());
    let mut last_tick = Instant::now();
    let mut last_frame: Option<Arc<image::RgbaImage>> = None;
    let mut early_touches: Vec<lib::protocol::TouchInput> = Vec::new();
    let mut was_moving = false;
    let mut last_sent = Instant::now();
    let mut frame_no: u32 = 0;
    let mut window_start = Instant::now();
    let mut drawn = 0u32;
    let mut render_time = Duration::ZERO;
    let mut pending_taps = a.taps.clone().into_iter();
    let mut tap_down = false;

    loop {
        let start = Instant::now();

        if frame_no % cfg.fps.max(1) == 0
            && let Some(r) = watched.poll()
        {
            match r {
                Ok(new) => {
                    eprintln!("config: reloaded");
                    cfg = Arc::new(new);
                    let c = cfg.clone();
                    cx.update(|app| window.update(app, |d, _, cx| {
                        d.reconfigure(c);
                        cx.notify();
                    }))?;
                }
                Err(e) => eprintln!("config: not reloaded: {e}"),
            }
        }

        let mut gestures = Vec::new();
        let touches: Vec<_> = early_touches.drain(..).chain(touch_rx.try_iter()).collect();
        for t in touches {
            let logical = native_to_logical(&cfg, &t);
            if a.debug_touch {
                eprintln!(
                    "touch: count {} native ({}, {}) -> logical {:?}",
                    t.count, t.points[0].x, t.points[0].y, logical
                );
            }
            gestures.extend(recognizer.touch(logical, start));
        }
        if frame_no >= 1 && (tap_down || (frame_no - 1) % a.tap_every == 0) {
            if tap_down {
                gestures.extend(recognizer.touch(None, start));
                tap_down = false;
            } else if let Some(p) = pending_taps.next() {
                gestures.extend(recognizer.touch(Some(p), start));
                tap_down = true;
            }
        }
        gestures.extend(recognizer.tick(start));
        if a.debug_touch {
            for g in &gestures {
                eprintln!("gesture: {g:?}");
            }
        }

        let had_input = !gestures.is_empty();
        let (dirty, animating) = cx.update(|app| {
            window.update(app, |d, _, cx| {
                for g in gestures {
                    d.gesture(g);
                }
                let changed = d.poll() || had_input;
                if changed {
                    cx.notify();
                }
                (changed, d.animating())
            })
        })?;
        let frame_dt = Duration::from_secs_f64(1.0 / if animating { 60.0 } else { cfg.fps as f64 });

        cx.advance_clock(start - last_tick);
        last_tick = start;
        cx.run_until_parked();

        let settled = was_moving && !animating;
        was_moving = animating;
        if dirty || frame_no == 0 || settled {
            let t = Instant::now();
            let img = cx.update_window(any, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.render_to_image()
            })??;
            render_time += t.elapsed();
            drawn += 1;
            let changed = last_frame
                .as_ref()
                .is_none_or(|l| l.as_raw() != img.as_raw());
            if changed || settled {
                let img = Arc::new(img);
                last_frame = Some(img.clone());
                if mirror.as_ref().is_some_and(|m| m.watching()) {
                    to_mirror.put(img.clone());
                }
                if link.is_some() {
                    to_encode.put(job(img, &cfg, animating));
                    last_sent = start;
                }
            }
        }

        if a.png.is_some() && frame_no + 1 >= a.frames.max(1) + (a.tap_every + 1) * a.taps.len() as u32 + 1 {
            if let (Some(out), Some(img)) = (&a.png, &last_frame) {
                if a.device_preview {
                    let (sim, bytes) =
                        frame::device_view(img, cfg.rotation, cfg.quality, cfg.chroma, cfg.panel)?;
                    sim.save(out)?;
                    eprintln!("wrote {} (device preview, jpeg {} bytes)", out.display(), bytes);
                } else {
                    img.save(out)?;
                    eprintln!("wrote {}", out.display());
                }
            }
            return Ok(());
        }

        let watching = mirror.as_ref().is_some_and(|m| m.watching());
        if watching
            && !was_watching
            && let Some(img) = &last_frame
        {
            to_mirror.put(img.clone());
        }
        was_watching = watching;

        if let Some(link) = &link
            && link.connected.load(std::sync::atomic::Ordering::Relaxed)
            && start.duration_since(last_sent) > KEYFRAME
        {
            if let Some(jpeg) = last_jpeg.lock().unwrap().clone() {
                link.frames.put(jpeg);
            }
            last_sent = start;
        }

        if window_start.elapsed() >= Duration::from_secs(10) {
            let enc: Vec<Duration> = enc_rx.try_iter().collect();
            let avg_enc = enc.iter().sum::<Duration>() / enc.len().max(1) as u32;
            eprintln!(
                "frames: {drawn} drawn in 10s, {:?} avg render, {} encoded, {:?} avg encode",
                render_time / drawn.max(1),
                enc.len(),
                avg_enc
            );
            window_start = Instant::now();
            drawn = 0;
            render_time = Duration::ZERO;
        }

        frame_no = frame_no.wrapping_add(1);
        if animating || a.png.is_some() || link.is_none() {
            if let Some(rest) = frame_dt.checked_sub(start.elapsed()) {
                std::thread::sleep(rest);
            }
        } else {
            let wait = IDLE_WAIT.saturating_sub(start.elapsed());
            match touch_rx.recv_timeout(wait) {
                Ok(t) => early_touches.push(t),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(wait),
            }
        }
    }
}
