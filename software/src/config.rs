use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

use crate::frame::{Chroma, Panel, Rotation};

pub const DEFAULT: &str = include_str!("../default-config.toml");

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub quality: u8,
    pub chroma: Chroma,
    pub panel: Panel,
    pub rotation: Rotation,
    pub font: String,
    pub mono_font: String,
    pub grid: Grid,
    pub theme: Theme,
    pub cider: Cider,
    pub discord: Option<DiscordConfig>,
    pub mixer: MixerConfig,
    pub mirror: MirrorConfig,
    pub background: Background,
    pub plugins_dir: Option<PathBuf>,
    pub pages: Vec<Page>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            fps: 30,
            quality: 90,
            chroma: Chroma::S444,
            panel: Panel::Auto,
            rotation: Rotation::R270,
            font: "system".into(),
            mono_font: "system".into(),
            grid: Grid::default(),
            theme: Theme::default(),
            cider: Cider::default(),
            discord: None,
            mixer: MixerConfig::default(),
            mirror: MirrorConfig::default(),
            background: Background::default(),
            plugins_dir: None,
            pages: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grid {
    pub cols: u32,
    pub rows: u32,
    pub gap: f32,
    pub padding: f32,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            cols: 4,
            rows: 2,
            gap: 16.0,
            padding: 20.0,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub background: String,
    pub tile: String,
    pub tile_active: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub warn: String,
    pub media_accent: MediaAccent,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MediaAccent {
    #[default]
    Art,
    Theme,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: "#0c0c0e".into(),
            tile: "#17171a".into(),
            tile_active: "#25252a".into(),
            text: "#f4f2f1".into(),
            muted: "#8d8b92".into(),
            accent: "#ff7eb3".into(),
            warn: "#ff5c5c".into(),
            media_accent: MediaAccent::Art,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscordConfig {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub client_secret_file: Option<PathBuf>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub channels: Vec<String>,
    #[serde(default)]
    pub notifications: bool,
    #[serde(default)]
    pub cdn: Option<String>,
}

impl DiscordConfig {
    pub fn secret(&self) -> Option<String> {
        if let Some(s) = &self.client_secret {
            return Some(s.clone());
        }
        let p = expand_home(self.client_secret_file.as_ref()?);
        match std::fs::read_to_string(&p) {
            Ok(s) => Some(s.trim().to_owned()),
            Err(e) => {
                eprintln!("config: can't read discord client_secret_file {}: {e}", p.display());
                None
            }
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MirrorConfig {
    pub listen: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Gradient {
    pub from: String,
    pub to: String,
    #[serde(default = "default_angle")]
    pub angle: f32,
}

fn default_angle() -> f32 {
    160.0
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Background {
    pub color: Option<String>,
    pub gradient: Option<Gradient>,
    pub image: Option<PathBuf>,
    pub blur: bool,
    pub dim: f32,
    pub art: bool,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            color: None,
            gradient: None,
            image: None,
            blur: false,
            dim: 0.3,
            art: true,
        }
    }
}

pub fn expand_home(p: &Path) -> PathBuf {
    match (p.strip_prefix("~"), std::env::var_os("HOME")) {
        (Ok(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => p.to_path_buf(),
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MixerConfig {
    pub hide: Vec<String>,
}

pub fn resolve_font(name: &str, generic: &str) -> String {
    if name != "system" {
        return name.to_owned();
    }
    std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", generic])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| generic.to_owned())
}

pub fn hex(s: &str) -> u32 {
    parse_hex(s).unwrap_or(0xff00ff)
}

pub fn parse_hex(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#')?;
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten()
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cider {
    pub enabled: Option<bool>,
    pub url: Option<String>,
    pub token: Option<String>,
    pub token_file: Option<PathBuf>,
    pub storefront: Option<String>,
}

impl Cider {
    pub fn token(&self) -> Option<String> {
        if let Some(t) = &self.token {
            return Some(t.clone());
        }
        let path = self.token_file.as_ref()?;
        match std::fs::read_to_string(path) {
            Ok(t) => Some(t.trim().to_owned()),
            Err(e) => {
                eprintln!("config: can't read cider token_file {}: {e}", path.display());
                None
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub name: String,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub tiles: Vec<TileConfig>,
    #[serde(default)]
    pub hero: Option<ItemConfig>,
    #[serde(default)]
    pub glances: Vec<ItemConfig>,
    #[serde(default)]
    pub dock: Vec<ItemConfig>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    #[default]
    Grid,
    Hero,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ItemConfig {
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(flatten)]
    pub kind: TileKind,
}

impl Page {
    pub fn items(&self) -> Vec<TileConfig> {
        match self.layout {
            Layout::Grid => self.tiles.clone(),
            Layout::Hero => self
                .hero
                .iter()
                .chain(&self.glances)
                .chain(&self.dock)
                .map(|i| TileConfig {
                    at: [0, 0],
                    size: [1, 1],
                    accent: i.accent.clone(),
                    kind: i.kind.clone(),
                })
                .collect(),
        }
    }
}

pub const MAX_GLANCES: usize = 5;
pub const MAX_DOCK: usize = 6;

fn one() -> [u32; 2] {
    [1, 1]
}

#[derive(Clone, Debug, Deserialize)]
pub struct TileConfig {
    pub at: [u32; 2],
    #[serde(default = "one")]
    pub size: [u32; 2],
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(flatten)]
    pub kind: TileKind,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Cpu,
    Mem,
    Gpu,
    Net,
    Disk,
    Temp,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TileKind {
    Clock {
        #[serde(default)]
        seconds: bool,
    },
    Command {
        label: String,
        command: String,
    },
    Page {
        label: String,
        page: usize,
    },
    Media,
    Stat {
        metric: Metric,
        #[serde(default)]
        sensor: Option<String>,
    },
    Stats,
    Mic,
    Volume,
    Mixer,
    Discord,
    Plugin {
        path: PathBuf,
        #[serde(default)]
        config: toml::Table,
        #[serde(default)]
        allow: Vec<String>,
    },
}

impl Config {
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let cfg: Config = toml::from_str(text)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.pages.is_empty(), "config has no pages");
        anyhow::ensure!(self.fps > 0 && self.fps <= 60, "fps must be 1..=60");
        anyhow::ensure!(self.grid.cols > 0 && self.grid.rows > 0, "grid needs cols and rows");
        let b = &self.background;
        anyhow::ensure!((0.0..=1.0).contains(&b.dim), "background.dim must be 0..1");
        for c in b.color.iter().chain(b.gradient.iter().flat_map(|g| [&g.from, &g.to])) {
            anyhow::ensure!(parse_hex(c).is_some(), "background colours must look like #rrggbb, got {c:?}");
        }
        let t = &self.theme;
        for (name, c) in [
            ("background", &t.background),
            ("tile", &t.tile),
            ("tile_active", &t.tile_active),
            ("text", &t.text),
            ("muted", &t.muted),
            ("accent", &t.accent),
            ("warn", &t.warn),
        ] {
            anyhow::ensure!(parse_hex(c).is_some(), "theme.{name} must look like #rrggbb, got {c:?}");
        }
        for (pi, page) in self.pages.iter().enumerate() {
            if page.layout == Layout::Hero {
                anyhow::ensure!(page.hero.is_some(), "page {:?}: hero layout needs a hero", page.name);
                anyhow::ensure!(
                    page.tiles.is_empty(),
                    "page {:?}: hero layout uses hero/glances/dock, not tiles",
                    page.name
                );
                anyhow::ensure!(
                    page.glances.len() <= MAX_GLANCES && page.dock.len() <= MAX_DOCK,
                    "page {:?}: at most {MAX_GLANCES} glances and {MAX_DOCK} dock items",
                    page.name
                );
                for item in page.hero.iter().chain(&page.glances).chain(&page.dock) {
                    if let Some(a) = &item.accent {
                        anyhow::ensure!(parse_hex(a).is_some(), "page {:?}: bad accent {a:?}", page.name);
                    }
                    if let TileKind::Page { page: target, .. } = item.kind {
                        anyhow::ensure!(target < self.pages.len(), "page {pi}: page item points at page {target}");
                    }
                }
                continue;
            }
            let mut used = vec![false; (self.grid.cols * self.grid.rows) as usize];
            for t in &page.tiles {
                let [x, y] = t.at;
                let [w, h] = t.size;
                anyhow::ensure!(
                    w > 0 && h > 0 && x + w <= self.grid.cols && y + h <= self.grid.rows,
                    "page {:?}: tile at {:?} size {:?} doesn't fit a {}x{} grid",
                    page.name,
                    t.at,
                    t.size,
                    self.grid.cols,
                    self.grid.rows
                );
                for cy in y..y + h {
                    for cx in x..x + w {
                        let i = (cy * self.grid.cols + cx) as usize;
                        anyhow::ensure!(
                            !used[i],
                            "page {:?}: tiles overlap at [{cx}, {cy}]",
                            page.name
                        );
                        used[i] = true;
                    }
                }
                if let Some(a) = &t.accent {
                    anyhow::ensure!(
                        parse_hex(a).is_some(),
                        "page {:?}: tile accent must look like #rrggbb, got {a:?}",
                        page.name
                    );
                }
                if let TileKind::Page { page: target, .. } = t.kind {
                    anyhow::ensure!(
                        target < self.pages.len(),
                        "page {pi}: page tile points at page {target}, there are only {}",
                        self.pages.len()
                    );
                }
            }
        }
        Ok(())
    }
}

pub fn default_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("slate/config.toml")
}

pub struct Watched {
    pub path: Option<PathBuf>,
    stamp: Option<(SystemTime, PathBuf)>,
}

fn mtime(p: &Path) -> Option<(SystemTime, PathBuf)> {
    let modified = std::fs::metadata(p).and_then(|m| m.modified()).ok()?;
    let target = std::fs::canonicalize(p).ok()?;
    Some((modified, target))
}

impl Watched {
    pub fn load(path: Option<PathBuf>) -> anyhow::Result<(Self, Config)> {
        match path {
            Some(p) if p.exists() => {
                let cfg = Config::parse(&std::fs::read_to_string(&p)?)
                    .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?;
                Ok((
                    Self {
                        stamp: mtime(&p),
                        path: Some(p),
                    },
                    cfg,
                ))
            }
            missing => Ok((
                Self {
                    path: missing,
                    stamp: None,
                },
                Config::parse(DEFAULT)?,
            )),
        }
    }

    pub fn poll(&mut self) -> Option<anyhow::Result<Config>> {
        let p = self.path.as_ref()?;
        let now = mtime(p);
        if now == self.stamp {
            return None;
        }
        self.stamp = now;
        Some(
            std::fs::read_to_string(p)
                .map_err(Into::into)
                .and_then(|t| Config::parse(&t)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let c = Config::parse(DEFAULT).unwrap();
        assert!(c.pages.len() >= 2);
        assert_eq!(c.rotation, Rotation::R270);
    }

    #[test]
    fn rejects_overlaps_and_out_of_bounds() {
        let overlap = r#"
            [[pages]]
            name = "a"
            tiles = [
              { kind = "media", at = [0, 0], size = [2, 2] },
              { kind = "clock", at = [1, 1] },
            ]
        "#;
        assert!(Config::parse(overlap).unwrap_err().to_string().contains("overlap"));

        let oob = r#"
            [[pages]]
            name = "a"
            tiles = [{ kind = "clock", at = [5, 0] }]
        "#;
        assert!(Config::parse(oob).unwrap_err().to_string().contains("doesn't fit"));

        let bad_page = r#"
            [[pages]]
            name = "a"
            tiles = [{ kind = "page", label = "x", page = 3, at = [0, 0] }]
        "#;
        assert!(Config::parse(bad_page).is_err());
    }

    #[test]
    fn colours_and_fonts() {
        assert_eq!(parse_hex("#ff7eb3"), Some(0xff7eb3));
        assert_eq!(parse_hex("ff7eb3"), None);
        assert_eq!(parse_hex("#fff"), None);
        let bad_accent = r##"
            [theme]
            accent = "pink"
            [[pages]]
            name = "a"
        "##;
        assert!(Config::parse(bad_accent).unwrap_err().to_string().contains("theme.accent"));
        let tile_accent = r##"
            [[pages]]
            name = "a"
            tiles = [{ kind = "clock", at = [0, 0], accent = "#00ff00" }]
        "##;
        assert_eq!(
            Config::parse(tile_accent).unwrap().pages[0].tiles[0].accent.as_deref(),
            Some("#00ff00")
        );
        assert_eq!(resolve_font("Comic Sans", "sans-serif"), "Comic Sans");
        assert!(!resolve_font("system", "sans-serif").is_empty());
    }

    #[test]
    fn backgrounds_and_mirror() {
        let c = Config::parse(
            r##"
            [background]
            gradient = { from = "#2a1240", to = "#0c0c0e" }
            image = "~/wall.png"
            dim = 0.5
            [mirror]
            listen = "127.0.0.1:9999"
            [[pages]]
            name = "a"
        "##,
        )
        .unwrap();
        assert_eq!(c.background.gradient.as_ref().unwrap().angle, 160.0);
        assert!(c.background.art);
        assert_eq!(c.mirror.listen.as_deref(), Some("127.0.0.1:9999"));
        let bad = "[background]\ncolor = \"red\"\n[[pages]]\nname = \"a\"";
        assert!(Config::parse(bad).is_err());
        let dim = "[background]\ndim = 2.0\n[[pages]]\nname = \"a\"";
        assert!(Config::parse(dim).is_err());
        if let Some(home) = std::env::var_os("HOME") {
            assert_eq!(expand_home(Path::new("~/x.png")), PathBuf::from(home).join("x.png"));
        }
        assert_eq!(expand_home(Path::new("/abs.png")), PathBuf::from("/abs.png"));
    }

    #[test]
    fn hero_pages() {
        let ok = r#"
            [[pages]]
            name = "home"
            layout = "hero"
            hero = { kind = "media" }
            glances = [{ kind = "clock" }, { kind = "stat", metric = "cpu" }]
            dock = [{ kind = "command", label = "term", command = "ghostty", icon = "terminal" }, { kind = "mic" }]
        "#;
        let c = Config::parse(ok).unwrap();
        assert_eq!(c.pages[0].layout, Layout::Hero);
        assert_eq!(c.pages[0].dock[0].icon.as_deref(), Some("terminal"));
        let no_hero = r#"
            [[pages]]
            name = "home"
            layout = "hero"
        "#;
        assert!(Config::parse(no_hero).is_err());
        let too_many = format!(
            "[[pages]]\nname = \"h\"\nlayout = \"hero\"\nhero = {{ kind = \"clock\" }}\nglances = [{}]",
            vec!["{ kind = \"clock\" }"; 6].join(", ")
        );
        assert!(Config::parse(&too_many).is_err());
    }

    #[test]
    fn rejects_typos() {
        let typo = r#"
            fsp = 30
            [[pages]]
            name = "a"
        "#;
        assert!(Config::parse(typo).is_err());
        let bad_kind = r#"
            [[pages]]
            name = "a"
            tiles = [{ kind = "clok", at = [0, 0] }]
        "#;
        assert!(Config::parse(bad_kind).is_err());
    }

    #[test]
    fn hot_reload_sees_edits() {
        let dir = std::env::temp_dir().join(format!("slate-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.toml");
        std::fs::write(&p, DEFAULT).unwrap();
        let (mut w, _) = Watched::load(Some(p.clone())).unwrap();
        assert!(w.poll().is_none());
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&p, DEFAULT.replace("fps = 30", "fps = 20")).unwrap();
        let filetime = std::fs::File::options().write(true).open(&p).unwrap();
        filetime
            .set_modified(SystemTime::now() + std::time::Duration::from_secs(1))
            .unwrap();
        let cfg = w.poll().expect("change seen").unwrap();
        assert_eq!(cfg.fps, 20);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hot_reload_follows_symlink_swaps() {
        let dir = std::env::temp_dir().join(format!("slate-cfg-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("old.toml");
        let new = dir.join("new.toml");
        std::fs::write(&old, DEFAULT).unwrap();
        std::fs::write(&new, DEFAULT.replace("fps = 30", "fps = 12")).unwrap();
        let epoch = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1);
        for f in [&old, &new] {
            std::fs::File::options().write(true).open(f).unwrap().set_modified(epoch).unwrap();
        }
        let link = dir.join("config.toml");
        std::os::unix::fs::symlink(&old, &link).unwrap();
        let (mut w, _) = Watched::load(Some(link.clone())).unwrap();
        assert!(w.poll().is_none());
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&new, &link).unwrap();
        assert_eq!(w.poll().expect("swap seen").unwrap().fps, 12);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn falls_back_to_default_without_a_file() {
        let dir = std::env::temp_dir().join(format!("slate-cfg-late-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.toml");
        let (mut w, cfg) = Watched::load(Some(p.clone())).unwrap();
        assert!(!cfg.pages.is_empty());
        assert!(w.poll().is_none(), "still missing, nothing to reload");
        std::fs::write(&p, DEFAULT.replace("fps = 30", "fps = 24")).unwrap();
        assert_eq!(w.poll().expect("created later").unwrap().fps, 24);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
