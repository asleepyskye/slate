use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::Deserialize;
use serde_json::Value as Json;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

use crate::config::{self, Config};

pub const MASK: &str = "••••••••";

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Seg {
    Index(usize),
    Key(String),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    Set { path: Vec<Seg>, value: Json },
    Remove { path: Vec<Seg> },
    Insert { path: Vec<Seg>, index: usize, value: Json },
    Move { path: Vec<Seg>, from: usize, to: usize },
}

fn json_to_value(j: &Json) -> anyhow::Result<Value> {
    Ok(match j {
        Json::Bool(b) => Value::from(*b),
        Json::Number(n) => match n.as_i64() {
            Some(i) => Value::from(i),
            None => Value::from(n.as_f64().context("bad number")?),
        },
        Json::String(s) => Value::from(s.as_str()),
        Json::Array(a) => {
            let mut arr = Array::new();
            for v in a {
                arr.push(json_to_value(v)?);
            }
            Value::Array(arr)
        }
        Json::Object(o) => {
            let mut t = InlineTable::new();
            for (k, v) in o {
                if !v.is_null() {
                    t.insert(k, json_to_value(v)?);
                }
            }
            Value::InlineTable(t)
        }
        Json::Null => bail!("null isn't a toml value"),
    })
}

fn merge_table(t: &mut Table, j: &Json) -> anyhow::Result<()> {
    let Json::Object(o) = j else {
        bail!("expected an object");
    };
    let stale: Vec<String> = t
        .iter()
        .map(|(k, _)| k.to_owned())
        .filter(|k| !o.contains_key(k))
        .collect();
    for k in stale {
        t.remove(&k);
    }
    for (k, v) in o {
        if v.is_null() {
            t.remove(k);
        } else {
            set_in_table(t, k, v, false)?;
        }
    }
    Ok(())
}

fn set_in_table(t: &mut Table, k: &str, j: &Json, root: bool) -> anyhow::Result<()> {
    if j.is_null() {
        t.remove(k);
        return Ok(());
    }
    match t.get_mut(k) {
        Some(Item::Table(existing)) if j.is_object() => merge_table(existing, j),
        Some(Item::Value(old)) => {
            let decor = old.decor().clone();
            let mut v = json_to_value(j)?;
            *v.decor_mut() = decor;
            *old = v;
            Ok(())
        }
        _ if root && j.is_object() => {
            let mut nt = Table::new();
            merge_table(&mut nt, j)?;
            t.insert(k, Item::Table(nt));
            Ok(())
        }
        _ => {
            t.insert(k, Item::Value(json_to_value(j)?));
            Ok(())
        }
    }
}

fn like_neighbour(arr: &Array, mut v: Value) -> Value {
    if let Some(first) = arr.get(0) {
        *v.decor_mut() = first.decor().clone();
    }
    v
}

enum Node<'a> {
    Table(&'a mut Table, bool),
    Item(&'a mut Item),
    Value(&'a mut Value),
}

fn step<'a>(node: Node<'a>, seg: &Seg, create: bool) -> anyhow::Result<Node<'a>> {
    match (node, seg) {
        (Node::Item(Item::Table(t)), s) => step(Node::Table(t, false), s, create),
        (Node::Item(Item::Value(v)), s) => step(Node::Value(v), s, create),
        (Node::Item(Item::ArrayOfTables(a)), Seg::Index(i)) => {
            let len = a.len();
            Ok(Node::Table(
                a.get_mut(*i)
                    .with_context(|| format!("index {i} out of range ({len})"))?,
                false,
            ))
        }
        (Node::Table(t, root), Seg::Key(k)) => {
            if !t.contains_key(k) {
                if !create {
                    bail!("no key {k:?}");
                }
                if root {
                    t.insert(k, Item::Table(Table::new()));
                } else {
                    t.insert(k, Item::Value(Value::InlineTable(InlineTable::new())));
                }
            }
            Ok(Node::Item(t.get_mut(k).expect("just inserted")))
        }
        (Node::Value(Value::InlineTable(t)), Seg::Key(k)) => {
            if !t.contains_key(k) {
                if !create {
                    bail!("no key {k:?}");
                }
                t.insert(k, Value::InlineTable(InlineTable::new()));
            }
            Ok(Node::Value(t.get_mut(k).expect("just inserted")))
        }
        (Node::Value(Value::Array(a)), Seg::Index(i)) => {
            let len = a.len();
            Ok(Node::Value(
                a.get_mut(*i)
                    .with_context(|| format!("index {i} out of range ({len})"))?,
            ))
        }
        (_, s) => bail!("can't step into {s:?} here"),
    }
}

fn walk<'a>(doc: &'a mut DocumentMut, path: &[Seg], create: bool) -> anyhow::Result<Node<'a>> {
    let mut node = Node::Table(doc.as_table_mut(), true);
    for seg in path {
        node = step(node, seg, create)?;
    }
    Ok(node)
}

fn split(path: &[Seg]) -> anyhow::Result<(&[Seg], &Seg)> {
    path.split_last()
        .map(|(last, parent)| (parent, last))
        .context("empty path")
}

pub fn apply(doc: &mut DocumentMut, op: &Op) -> anyhow::Result<()> {
    match op {
        Op::Set { path, value } => {
            let (parent, last) = split(path)?;
            match (walk(doc, parent, true)?, last) {
                (Node::Table(t, root), Seg::Key(k)) => set_in_table(t, k, value, root),
                (Node::Item(Item::Table(t)), Seg::Key(k)) => set_in_table(t, k, value, false),
                (Node::Item(Item::ArrayOfTables(a)), Seg::Index(i)) => {
                    let t = a.get_mut(*i).context("index out of range")?;
                    merge_table(t, value)
                }
                (Node::Item(Item::Value(Value::Array(a))), Seg::Index(i))
                | (Node::Value(Value::Array(a)), Seg::Index(i)) => {
                    anyhow::ensure!(*i < a.len(), "index out of range");
                    let decor = a.get(*i).map(|v| v.decor().clone()).unwrap_or_default();
                    let mut v = json_to_value(value)?;
                    *v.decor_mut() = decor;
                    a.replace_formatted(*i, v);
                    Ok(())
                }
                (Node::Item(Item::Value(Value::InlineTable(t))), Seg::Key(k))
                | (Node::Value(Value::InlineTable(t)), Seg::Key(k)) => {
                    if value.is_null() {
                        t.remove(k);
                    } else {
                        t.insert(k, json_to_value(value)?);
                    }
                    Ok(())
                }
                (_, s) => bail!("can't set {s:?} here"),
            }
        }
        Op::Remove { path } => {
            let (parent, last) = split(path)?;
            match (walk(doc, parent, false)?, last) {
                (Node::Table(t, _), Seg::Key(k)) | (Node::Item(Item::Table(t)), Seg::Key(k)) => {
                    t.remove(k);
                }
                (Node::Item(Item::ArrayOfTables(a)), Seg::Index(i)) => {
                    anyhow::ensure!(*i < a.len(), "index out of range");
                    a.remove(*i);
                }
                (Node::Item(Item::Value(Value::Array(a))), Seg::Index(i))
                | (Node::Value(Value::Array(a)), Seg::Index(i)) => {
                    anyhow::ensure!(*i < a.len(), "index out of range");
                    a.remove(*i);
                }
                (Node::Item(Item::Value(Value::InlineTable(t))), Seg::Key(k))
                | (Node::Value(Value::InlineTable(t)), Seg::Key(k)) => {
                    t.remove(k);
                }
                (_, s) => bail!("can't remove {s:?} here"),
            }
            Ok(())
        }
        Op::Insert { path, index, value } => {
            if let (parent, Seg::Key(k)) = split(path)?
                && let Node::Table(t, _) | Node::Item(Item::Table(t)) = walk(doc, parent, true)?
                && !t.contains_key(k)
            {
                t.insert(k, Item::Value(Value::Array(Array::new())));
            }
            match walk(doc, path, false)? {
                Node::Item(Item::ArrayOfTables(a)) => {
                    let mut t = Table::new();
                    merge_table(&mut t, value)?;
                    a.insert((*index).min(a.len()), t);
                }
                Node::Item(Item::Value(Value::Array(a))) | Node::Value(Value::Array(a)) => {
                    let v = like_neighbour(a, json_to_value(value)?);
                    a.insert_formatted((*index).min(a.len()), v);
                }
                _ => bail!("insert needs an array"),
            }
            Ok(())
        }
        Op::Move { path, from, to } => {
            match walk(doc, path, false)? {
                Node::Item(Item::ArrayOfTables(a)) => {
                    anyhow::ensure!(*from < a.len() && *to < a.len(), "index out of range");
                    let t = a.remove(*from);
                    a.insert(*to, t);
                }
                Node::Item(Item::Value(Value::Array(a))) | Node::Value(Value::Array(a)) => {
                    anyhow::ensure!(*from < a.len() && *to < a.len(), "index out of range");
                    let v = a.remove(*from);
                    a.insert_formatted(*to, v);
                }
                _ => bail!("move needs an array"),
            }
            Ok(())
        }
    }
}

const SECRETS: [(&str, &str); 2] = [("cider", "token"), ("discord", "client_secret")];

fn secret(doc: &DocumentMut, table: &str, key: &str) -> Option<String> {
    doc.get(table)?.get(key)?.as_str().map(str::to_owned)
}

#[cfg(test)]
fn token(doc: &DocumentMut) -> Option<String> {
    secret(doc, "cider", "token")
}

pub fn redact(text: &str) -> String {
    let Ok(mut doc) = text.parse::<DocumentMut>() else {
        return text.to_owned();
    };
    for (table, key) in SECRETS {
        if secret(&doc, table, key).is_some()
            && let Some(t) = doc.get_mut(table).and_then(|c| c.get_mut(key))
            && let Some(v) = t.as_value_mut()
        {
            let decor = v.decor().clone();
            *v = Value::from(MASK);
            *v.decor_mut() = decor;
        }
    }
    doc.to_string()
}

fn unredact(doc: &mut DocumentMut, original: &str) {
    let original = original.parse::<DocumentMut>().ok();
    for (table, key) in SECRETS {
        if secret(doc, table, key).as_deref() != Some(MASK) {
            continue;
        }
        let real = original.as_ref().and_then(|d| secret(d, table, key));
        if let Some(c) = doc.get_mut(table).and_then(|c| c.as_table_like_mut()) {
            match real {
                Some(t) => {
                    c.insert(key, Item::Value(Value::from(t)));
                }
                None => {
                    c.remove(key);
                }
            }
        }
    }
}

pub fn catalog() -> Json {
    let fonts: Vec<String> = std::process::Command::new("fc-list")
        .args([":", "family"])
        .output()
        .ok()
        .map(|o| {
            let mut f: Vec<String> = String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.split(',').next())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            f.sort();
            f.dedup();
            f
        })
        .unwrap_or_default();
    serde_json::json!({
        "kinds": {
            "media": [], "clock": ["seconds:bool"], "stat": ["metric:metric", "sensor:string?"],
            "stats": [], "volume": [], "mixer": [], "mic": [], "discord": [],
            "command": ["label:string", "command:string"], "page": ["label:string", "page:int"],
            "plugin": ["path:string", "allow:list?"],
        },
        "metrics": ["cpu", "mem", "gpu", "net", "disk", "temp"],
        "icons": ["terminal", "folder", "grid", "globe", "power", "play", "volume", "mic", "lyrics", "heart", "headphones", "users"],
        "fonts": fonts,
        "rotations": [0, 90, 180, 270],
    })
}

pub struct Editor {
    pub path: PathBuf,
}

#[derive(serde::Serialize)]
pub struct State {
    pub path: String,
    pub writable: bool,
    pub exists: bool,
    pub text: String,
    pub config: Json,
}

fn writable(path: &Path) -> bool {
    match std::fs::canonicalize(path) {
        Ok(real) if real.starts_with("/nix/store") => false,
        Ok(real) => !std::fs::metadata(real).map(|m| m.permissions().readonly()).unwrap_or(true),
        Err(_) => true,
    }
}

impl Editor {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn read(&self) -> (String, bool) {
        match std::fs::read_to_string(&self.path) {
            Ok(t) => (t, true),
            Err(_) => (config::DEFAULT.to_owned(), false),
        }
    }

    pub fn state(&self) -> anyhow::Result<State> {
        let (text, exists) = self.read();
        let text = redact(&text);
        let value: toml::Value = toml::from_str(&text)?;
        Ok(State {
            path: self.path.display().to_string(),
            writable: writable(&self.path),
            exists,
            config: serde_json::to_value(value)?,
            text,
        })
    }

    fn write(&self, doc: DocumentMut, original: &str, existed: bool) -> anyhow::Result<()> {
        anyhow::ensure!(
            writable(&self.path),
            "{} is read-only (managed by nix?)",
            self.path.display()
        );
        let text = doc.to_string();
        Config::parse(&text)?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if existed {
            std::fs::write(self.path.with_extension("toml.bak"), original)?;
        }
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, &text)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn apply_ops(&self, ops: &[Op]) -> anyhow::Result<()> {
        let (original, existed) = self.read();
        let mut doc: DocumentMut = original.parse()?;
        for op in ops {
            apply(&mut doc, op).with_context(|| format!("{op:?}"))?;
        }
        unredact(&mut doc, &original);
        self.write(doc, &original, existed)
    }

    pub fn save_text(&self, text: &str) -> anyhow::Result<()> {
        let (original, existed) = self.read();
        let mut doc: DocumentMut = text.parse()?;
        unredact(&mut doc, &original);
        self.write(doc, &original, existed)
    }

    pub fn validate_text(text: &str) -> anyhow::Result<()> {
        let mut doc: DocumentMut = text.parse()?;
        unredact(&mut doc, "");
        Config::parse(&doc.to_string()).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SAMPLE: &str = r##"# my deck
fps = 30

[theme]
# the pink one
accent = "#ff7eb3"

[cider]
token = "secret123"

[[pages]]
name = "home"
layout = "hero"
hero = { kind = "media" }
glances = [
  { kind = "clock" },
  { kind = "stat", metric = "cpu" }, # cpu row
]
dock = [{ kind = "mic" }]
"##;

    fn doc() -> DocumentMut {
        SAMPLE.parse().unwrap()
    }

    fn ops(j: Json) -> Vec<Op> {
        serde_json::from_value(j).unwrap()
    }

    #[test]
    fn edits_keep_comments() {
        let mut d = doc();
        for op in ops(json!([
            { "op": "set", "path": ["theme", "accent"], "value": "#00ffaa" },
            { "op": "set", "path": ["pages", 0, "glances", 1], "value": { "kind": "stat", "metric": "gpu" } },
            { "op": "insert", "path": ["pages", 0, "glances"], "index": 2, "value": { "kind": "volume" } },
            { "op": "move", "path": ["pages", 0, "glances"], "from": 0, "to": 2 },
            { "op": "set", "path": ["background", "gradient"], "value": { "from": "#111111", "to": "#222222" } },
            { "op": "insert", "path": ["pages", 0, "dock"], "index": 0, "value": { "kind": "command", "label": "t", "command": "ghostty", "icon": "terminal" } },
        ])) {
            apply(&mut d, &op).unwrap();
        }
        let out = d.to_string();
        assert!(out.starts_with("# my deck"));
        assert!(out.contains("# the pink one\naccent = \"#00ffaa\""));
        assert!(out.contains("# cpu row"));
        assert!(out.contains("[background]"));
        let cfg = Config::parse(&out).unwrap();
        let kinds: Vec<String> = cfg.pages[0]
            .glances
            .iter()
            .map(|g| format!("{:?}", g.kind).split_whitespace().next().unwrap().to_owned())
            .collect();
        assert_eq!(kinds, ["Stat", "Volume", "Clock"]);
        assert_eq!(cfg.pages[0].dock.len(), 2);
        assert_eq!(cfg.background.gradient.unwrap().to, "#222222");
    }

    #[test]
    fn remove_and_null_set() {
        let mut d = doc();
        for op in ops(json!([
            { "op": "remove", "path": ["pages", 0, "glances", 0] },
            { "op": "set", "path": ["fps"], "value": null },
            { "op": "insert", "path": ["pages"], "index": 1, "value": { "name": "two", "layout": "hero", "hero": { "kind": "clock" } } },
        ])) {
            apply(&mut d, &op).unwrap();
        }
        let cfg = Config::parse(&d.to_string()).unwrap();
        assert_eq!(cfg.pages.len(), 2);
        assert_eq!(cfg.pages[0].glances.len(), 1);
        assert_eq!(cfg.fps, 30);
        assert!(!d.to_string().contains("fps ="));
    }

    #[test]
    fn bad_paths_fail_cleanly() {
        let mut d = doc();
        for bad in ops(json!([
            { "op": "remove", "path": ["pages", 5] },
            { "op": "set", "path": ["pages", 0, "glances", 9], "value": { "kind": "clock" } },
            { "op": "move", "path": ["theme"], "from": 0, "to": 1 },
            { "op": "set", "path": [], "value": 1 },
        ])) {
            assert!(apply(&mut d, &bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn token_is_redacted_and_restored() {
        let red = redact(SAMPLE);
        assert!(!red.contains("secret123") && red.contains(MASK));
        let mut d: DocumentMut = red.parse().unwrap();
        unredact(&mut d, SAMPLE);
        assert_eq!(token(&d).as_deref(), Some("secret123"));
        let mut changed: DocumentMut = red.replace(MASK, "newtoken").parse().unwrap();
        unredact(&mut changed, SAMPLE);
        assert_eq!(token(&changed).as_deref(), Some("newtoken"));

        let with_discord = format!("{SAMPLE}\n[discord]\nclient_id = \"1\"\nclient_secret = \"hush\"\n");
        let red = redact(&with_discord);
        assert!(!red.contains("hush") && !red.contains("secret123"));
        let mut d: DocumentMut = red.parse().unwrap();
        apply(&mut d, &ops(json!([{ "op": "set", "path": ["discord", "client_id"], "value": "2" }]))[0]).unwrap();
        unredact(&mut d, &with_discord);
        assert_eq!(secret(&d, "discord", "client_secret").as_deref(), Some("hush"));
        assert_eq!(token(&d).as_deref(), Some("secret123"));
    }

    #[test]
    fn saves_atomically_with_backup_and_validation() {
        let dir = std::env::temp_dir().join(format!("slate-editor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("slate/config.toml");
        let ed = Editor::new(path.clone());
        let st = ed.state().unwrap();
        assert!(!st.exists && st.writable);
        ed.apply_ops(&ops(json!([{ "op": "set", "path": ["theme", "accent"], "value": "#123456" }])))
            .unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("#123456"));
        assert!(!path.with_extension("toml.bak").exists(), "nothing to back up the first time");

        let bad = ed.apply_ops(&ops(json!([{ "op": "set", "path": ["fps"], "value": 500 }])));
        assert!(bad.is_err());
        assert!(std::fs::read_to_string(&path).unwrap().contains("#123456"), "invalid edits don't write");

        ed.save_text(&std::fs::read_to_string(&path).unwrap().replace("#123456", "#654321"))
            .unwrap();
        assert!(std::fs::read_to_string(path.with_extension("toml.bak")).unwrap().contains("#123456"));
        assert!(Editor::validate_text("fps = 500").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
