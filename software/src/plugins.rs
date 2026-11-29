use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Styled, div, px, rgb};
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::config::{Config, TileKind};
use crate::touch::P;

wasmtime::component::bindgen!({
    path: "../plugin-api/wit",
    world: "tile",
});

use slate::plugin::types::{Color, EventKind, NodeKind};

const FUEL_PER_CALL: u64 = 200_000_000;
const TICK: Duration = Duration::from_secs(1);

struct HostState {
    name: String,
    allow_http: bool,
    wasi: WasiCtx,
    table: ResourceTable,
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl slate::plugin::types::Host for HostState {}

impl TileImports for HostState {
    fn log(&mut self, msg: String) {
        eprintln!("plugin {}: {msg}", self.name);
    }

    fn now_ms(&mut self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    fn http_get(&mut self, url: String) -> Result<String, String> {
        if !self.allow_http {
            return Err("http not allowed for this plugin (add allow = [\"http\"])".into());
        }
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err("only http(s) urls".into());
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .into();
        agent
            .get(&url)
            .call()
            .map_err(|e| e.to_string())?
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .map_err(|e| e.to_string())
    }
}

enum ToPlugin {
    Event(Event),
    Resize(Size),
}

struct Instance {
    tx: Sender<ToPlugin>,
    rx: Receiver<Result<Vec<Node>, String>>,
    nodes: Result<Vec<Node>, String>,
    size: std::cell::Cell<Option<(f32, f32)>>,
}

fn guest_call<R>(
    store: &mut Store<HostState>,
    f: impl FnOnce(&mut Store<HostState>) -> wasmtime::Result<R>,
) -> Result<R, String> {
    store.set_fuel(FUEL_PER_CALL).map_err(|e| e.to_string())?;
    f(store).map_err(|e| format!("{e:#}"))
}

fn run_plugin(
    engine: Engine,
    path: PathBuf,
    config: Vec<(String, String)>,
    allow_http: bool,
    rx: Receiver<ToPlugin>,
    tx: Sender<Result<Vec<Node>, String>>,
) {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let setup = || -> Result<(Store<HostState>, Tile), String> {
        let component = Component::from_file(&engine, &path).map_err(|e| format!("{e:#}"))?;
        let mut linker: Linker<HostState> = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| e.to_string())?;
        Tile::add_to_linker::<_, HasSelf<_>>(&mut linker, |s| s).map_err(|e| e.to_string())?;
        let mut store = Store::new(
            &engine,
            HostState {
                name: name.clone(),
                allow_http,
                wasi: WasiCtx::builder().build(),
                table: ResourceTable::new(),
            },
        );
        store.set_fuel(FUEL_PER_CALL).map_err(|e| e.to_string())?;
        let tile = Tile::instantiate(&mut store, &component, &linker).map_err(|e| format!("{e:#}"))?;
        guest_call(&mut store, |s| tile.call_init(s, &config))??;
        Ok((store, tile))
    };
    let (mut store, tile) = match setup() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("plugin {name}: {e}");
            let _ = tx.send(Err(e));
            return;
        }
    };

    let mut size = Size {
        width: 200.0,
        height: 200.0,
    };
    let mut dirty = true;
    let mut next_tick = Instant::now();
    loop {
        if dirty {
            dirty = false;
            let out = guest_call(&mut store, |s| tile.call_render(s, size));
            let failed = out.is_err();
            if tx.send(out).is_err() || failed {
                return;
            }
        }
        let wait = next_tick.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(ToPlugin::Event(e)) => match guest_call(&mut store, |s| tile.call_on_event(s, e)) {
                Ok(d) => dirty |= d,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            },
            Ok(ToPlugin::Resize(s)) => {
                size = s;
                dirty = true;
            }
            Err(RecvTimeoutError::Timeout) => {
                next_tick = Instant::now() + TICK;
                let now = store.data_mut().now_ms();
                match guest_call(&mut store, |s| tile.call_tick(s, now)) {
                    Ok(d) => dirty |= d,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn flatten(table: &toml::Table) -> Vec<(String, String)> {
    table
        .iter()
        .map(|(k, v)| {
            let v = match v {
                toml::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            (k.clone(), v)
        })
        .collect()
}

pub struct Plugins {
    engine: Engine,
    instances: HashMap<(usize, usize), Instance>,
    dir: Option<PathBuf>,
}

impl Default for Plugins {
    fn default() -> Self {
        let mut cfg = wasmtime::Config::new();
        cfg.consume_fuel(true);
        Self {
            engine: Engine::new(&cfg).expect("wasmtime engine"),
            instances: HashMap::new(),
            dir: None,
        }
    }
}

impl Plugins {
    fn resolve(&self, path: &Path) -> PathBuf {
        match &self.dir {
            Some(d) if path.is_relative() => d.join(path),
            _ => path.to_path_buf(),
        }
    }

    pub fn configure(&mut self, cfg: &Config) {
        self.instances.clear();
        self.dir = cfg.plugins_dir.clone();
        for (pi, page) in cfg.pages.iter().enumerate() {
            for (ti, t) in page.items().iter().enumerate() {
                let TileKind::Plugin {
                    path,
                    config,
                    allow,
                } = &t.kind
                else {
                    continue;
                };
                let (to_tx, to_rx) = mpsc::channel();
                let (from_tx, from_rx) = mpsc::channel();
                let engine = self.engine.clone();
                let path = self.resolve(path);
                let config = flatten(config);
                let allow_http = allow.iter().any(|a| a == "http");
                let spawned = std::thread::Builder::new()
                    .name(format!("plugin-{pi}-{ti}"))
                    .spawn(move || run_plugin(engine, path, config, allow_http, to_rx, from_tx));
                if let Err(e) = spawned {
                    eprintln!("plugin: couldn't start thread: {e}");
                    continue;
                }
                self.instances.insert(
                    (pi, ti),
                    Instance {
                        tx: to_tx,
                        rx: from_rx,
                        nodes: Ok(Vec::new()),
                        size: std::cell::Cell::new(None),
                    },
                );
            }
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for inst in self.instances.values_mut() {
            while let Ok(nodes) = inst.rx.try_recv() {
                inst.nodes = nodes;
                changed = true;
            }
        }
        changed
    }

    pub fn event(&mut self, tile: usize, page: usize, what: &str, at: P, _w: f32, _h: f32) {
        let Some(inst) = self.instances.get(&(page, tile)) else {
            return;
        };
        let kind = match what {
            "tap" => EventKind::Tap,
            "long-press" => EventKind::LongPress,
            "drag" => EventKind::Drag,
            _ => EventKind::DragEnd,
        };
        let _ = inst.tx.send(ToPlugin::Event(Event {
            kind,
            x: at.x,
            y: at.y,
        }));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        page: usize,
        tile: usize,
        w: f32,
        h: f32,
        text: u32,
        muted: u32,
        accent: u32,
        warn: u32,
    ) -> Option<AnyElement> {
        let inst = self.instances.get(&(page, tile))?;
        if inst.size.get() != Some((w, h)) {
            inst.size.set(Some((w, h)));
            let _ = inst.tx.send(ToPlugin::Resize(Size {
                width: w,
                height: h,
            }));
        }
        let palette = Palette {
            text,
            muted,
            accent,
            warn,
        };
        Some(match &inst.nodes {
            Ok(nodes) => build(nodes, &palette),
            Err(e) => div()
                .size_full()
                .text_size(px(13.0))
                .text_color(rgb(warn))
                .child(format!("plugin error: {}", e.lines().next().unwrap_or(e)))
                .into_any_element(),
        })
    }
}

struct Palette {
    text: u32,
    muted: u32,
    accent: u32,
    warn: u32,
}

impl Palette {
    fn get(&self, c: Color) -> u32 {
        match c {
            Color::Text => self.text,
            Color::Muted => self.muted,
            Color::Accent => self.accent,
            Color::Warn => self.warn,
        }
    }
}

fn build(nodes: &[Node], palette: &Palette) -> AnyElement {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        match n.parent.map(|p| p as usize) {
            Some(p) if p < i => children[p].push(i),
            _ => roots.push(i),
        }
    }
    fn element(i: usize, nodes: &[Node], children: &[Vec<usize>], palette: &Palette) -> AnyElement {
        let kids = children[i]
            .iter()
            .map(|&c| element(c, nodes, children, palette));
        match &nodes[i].kind {
            NodeKind::Column => div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(kids)
                .into_any_element(),
            NodeKind::Row => div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .children(kids)
                .into_any_element(),
            NodeKind::Text(t) => {
                let d = div()
                    .text_size(px(t.size.clamp(8.0, 120.0)))
                    .text_color(rgb(palette.get(t.color)))
                    .child(t.content.clone());
                if t.bold {
                    d.font_weight(FontWeight::BOLD).into_any_element()
                } else {
                    d.into_any_element()
                }
            }
            NodeKind::Bar(frac) => div()
                .w_full()
                .h(px(6.0))
                .rounded(px(3.0))
                .bg(rgb(palette.muted))
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(frac.clamp(0.0, 1.0)))
                        .rounded(px(3.0))
                        .bg(rgb(palette.accent)),
                )
                .into_any_element(),
            NodeKind::Spacer => div().flex_1().into_any_element(),
        }
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .children(roots.into_iter().map(|r| element(r, nodes, &children, palette)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built_plugin(name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins");
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "--release", "--target", "wasm32-wasip2", "-p", name])
            .current_dir(&root)
            .status()
            .expect("run cargo");
        assert!(status.success(), "building {name} plugin failed");
        root.join(format!("target/wasm32-wasip2/release/{name}.wasm"))
    }

    fn texts(nodes: &[Node]) -> Vec<String> {
        nodes
            .iter()
            .filter_map(|n| match &n.kind {
                NodeKind::Text(t) => Some(t.content.clone()),
                _ => None,
            })
            .collect()
    }

    fn wait_for(p: &mut Plugins, key: (usize, usize), f: impl Fn(&Result<Vec<Node>, String>) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            p.poll();
            if f(&p.instances[&key].nodes) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out, last state: {:?}", p.instances[&key].nodes);
    }

    fn config_with(path: &Path, extra: &str) -> Config {
        Config::parse(&format!(
            r#"
            [[pages]]
            name = "p"
            tiles = [{{ kind = "plugin", path = "{}", at = [0, 0], config = {{ label = "hits" }} {extra} }}]
            "#,
            path.display()
        ))
        .unwrap()
    }

    #[test]
    fn counter_plugin_renders_and_reacts() {
        let wasm = built_plugin("counter");
        let mut p = Plugins::default();
        p.configure(&config_with(&wasm, ""));
        wait_for(&mut p, (0, 0), |n| {
            n.as_ref().is_ok_and(|n| texts(n).first().map(String::as_str) == Some("hits"))
        });
        assert_eq!(texts(p.instances[&(0, 0)].nodes.as_ref().unwrap())[1], "0");

        p.event(0, 0, "tap", P::new(5.0, 5.0), 100.0, 100.0);
        p.event(0, 0, "tap", P::new(5.0, 5.0), 100.0, 100.0);
        wait_for(&mut p, (0, 0), |n| n.as_ref().is_ok_and(|n| texts(n)[1] == "2"));

        p.event(0, 0, "long-press", P::new(5.0, 5.0), 100.0, 100.0);
        wait_for(&mut p, (0, 0), |n| n.as_ref().is_ok_and(|n| texts(n)[1] == "0"));
    }

    #[test]
    fn missing_plugin_reports_an_error() {
        let mut p = Plugins::default();
        p.configure(&config_with(Path::new("/nope/missing.wasm"), ""));
        wait_for(&mut p, (0, 0), |n| n.is_err());
    }

    #[test]
    fn http_needs_permission() {
        let mut state = HostState {
            name: "t".into(),
            allow_http: false,
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
        };
        let err = state.http_get("https://example.com".into()).unwrap_err();
        assert!(err.contains("not allowed"));
        state.allow_http = true;
        assert!(state.http_get("file:///etc/passwd".into()).is_err());
    }

    #[test]
    fn flattens_config() {
        let t: toml::Table = toml::from_str("city = \"oslo\"\nlat = 59.9\nmetric = true").unwrap();
        let mut f = flatten(&t);
        f.sort();
        assert_eq!(
            f,
            [
                ("city".to_string(), "oslo".to_string()),
                ("lat".to_string(), "59.9".to_string()),
                ("metric".to_string(), "true".to_string()),
            ]
        );
    }
}
