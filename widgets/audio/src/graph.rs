use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

pub const NODE: &str = "PipeWire:Interface:Node";
pub const METADATA: &str = "PipeWire:Interface:Metadata";
pub const DEFAULT_SINK: &str = "default.audio.sink";
pub const DEFAULT_SOURCE: &str = "default.audio.source";

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: u32,
    pub name: String,
    pub label: String,
    pub volume: Option<f32>,
    pub muted: bool,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub icon: Option<String>,
    pub volume: Option<f32>,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mixer {
    pub sinks: Vec<Device>,
    pub sources: Vec<Device>,
    pub playback: Vec<Stream>,
    pub recording: Vec<Stream>,
}

impl Mixer {
    pub fn default_sink(&self) -> Option<&Device> {
        self.sinks.iter().find(|d| d.is_default)
    }
    pub fn default_source(&self) -> Option<&Device> {
        self.sources.iter().find(|d| d.is_default)
    }
    pub fn set_volume(&mut self, id: u32, v: f32) {
        self.each(id, |vol, _| *vol = Some(v));
    }
    pub fn set_muted(&mut self, id: u32, m: bool) {
        self.each(id, |_, muted| *muted = m);
    }
    fn each(&mut self, id: u32, mut f: impl FnMut(&mut Option<f32>, &mut bool)) {
        for d in self.sinks.iter_mut().chain(self.sources.iter_mut()) {
            if d.id == id {
                f(&mut d.volume, &mut d.muted);
            }
        }
        for s in self.playback.iter_mut().chain(self.recording.iter_mut()) {
            if s.id == id {
                f(&mut s.volume, &mut s.muted);
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    nodes: BTreeMap<u32, Value>,
    defaults: HashMap<String, String>,
}

fn s<'a>(props: &'a Value, key: &str) -> Option<&'a str> {
    props.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

pub fn linear_to_display(linear: f32) -> f32 {
    linear.max(0.0).cbrt()
}

fn volume(node: &Value) -> (Option<f32>, bool) {
    let props = node
        .pointer("/info/params/Props")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|p| {
            p.get("channelVolumes")
                .and_then(Value::as_array)
                .is_some_and(|v| !v.is_empty())
        });
    let Some(p) = props else {
        return (None, false);
    };
    let vols: Vec<f64> = p["channelVolumes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .collect();
    let avg = (!vols.is_empty()).then(|| vols.iter().sum::<f64>() / vols.len() as f64);
    let muted = p.get("mute").and_then(Value::as_bool).unwrap_or(false);
    (avg.map(|a| linear_to_display(a as f32)), muted)
}

impl Graph {
    pub fn apply(&mut self, batch: &[Value]) {
        for o in batch {
            let Some(id) = o.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let id = id as u32;
            if o.get("info").is_some_and(Value::is_null) {
                self.nodes.remove(&id);
                continue;
            }
            match o.get("type").and_then(Value::as_str) {
                Some(NODE) => {
                    self.nodes.insert(id, o.clone());
                }
                Some(METADATA)
                    if o.pointer("/props/metadata.name").and_then(Value::as_str)
                        == Some("default") =>
                {
                    for m in o.get("metadata").and_then(Value::as_array).into_iter().flatten() {
                        if m.get("subject").and_then(Value::as_u64).unwrap_or(0) != 0 {
                            continue;
                        }
                        let Some(key) = m.get("key").and_then(Value::as_str) else {
                            continue;
                        };
                        match m.pointer("/value/name").and_then(Value::as_str) {
                            Some(name) => {
                                self.defaults.insert(key.to_owned(), name.to_owned());
                            }
                            None => {
                                self.defaults.remove(key);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn mixer(&self) -> Mixer {
        let mut m = Mixer::default();
        let default_sink = self.defaults.get(DEFAULT_SINK);
        let default_source = self.defaults.get(DEFAULT_SOURCE);
        for (&id, node) in &self.nodes {
            let Some(props) = node.pointer("/info/props") else {
                continue;
            };
            let Some(class) = s(props, "media.class") else {
                continue;
            };
            let (volume, muted) = volume(node);
            let name = s(props, "node.name").unwrap_or_default().to_owned();
            let device = |default: Option<&String>| Device {
                id,
                label: s(props, "node.description")
                    .or_else(|| s(props, "node.nick"))
                    .unwrap_or(&name)
                    .to_owned(),
                is_default: default == Some(&name),
                name: name.clone(),
                volume,
                muted,
            };
            let stream = || Stream {
                id,
                app: s(props, "application.name")
                    .or_else(|| s(props, "node.description"))
                    .unwrap_or(&name)
                    .to_owned(),
                title: s(props, "media.name").unwrap_or_default().to_owned(),
                icon: s(props, "application.icon-name").map(str::to_owned),
                volume,
                muted,
            };
            match class {
                c if c.starts_with("Audio/Sink") => m.sinks.push(device(default_sink)),
                c if c.starts_with("Audio/Source") => m.sources.push(device(default_source)),
                "Stream/Output/Audio" => m.playback.push(stream()),
                "Stream/Input/Audio"
                    if props.get("stream.monitor").and_then(Value::as_bool) != Some(true) =>
                {
                    m.recording.push(stream())
                }
                _ => {}
            }
        }
        m
    }
}

pub fn batches(text: &str) -> impl Iterator<Item = serde_json::Result<Vec<Value>>> + '_ {
    serde_json::Deserializer::from_str(text).into_iter::<Vec<Value>>()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = include_str!("../tests/fixtures/dump.json");
    const MONITOR: &str = include_str!("../tests/fixtures/monitor.json");

    fn close(a: Option<f32>, b: f32) -> bool {
        a.is_some_and(|a| (a - b).abs() < 0.001)
    }

    #[test]
    fn parses_a_real_dump() {
        let mut g = Graph::default();
        g.apply(&serde_json::from_str::<Vec<Value>>(DUMP).unwrap());
        let m = g.mixer();
        assert_eq!(m.sinks.len(), 1);
        assert_eq!(m.sources.len(), 1);
        assert!(m.playback.is_empty() && m.recording.is_empty());

        let sink = m.default_sink().unwrap();
        assert_eq!(sink.id, 38);
        assert_eq!(sink.label, "Ryzen HD Audio Controller Analog Stereo");
        assert!(close(sink.volume, 0.0) && !sink.muted);

        let src = m.default_source().unwrap();
        assert_eq!(src.id, 80);
        assert!(close(src.volume, 0.013026f32.cbrt()));
        assert!(close(src.volume, 0.235));
    }

    #[test]
    fn follows_a_monitor_stream() {
        let mut g = Graph::default();
        let mut states = Vec::new();
        for b in batches(MONITOR) {
            g.apply(&b.unwrap());
            states.push(g.mixer());
        }
        assert!(states[0].playback.is_empty());

        let appeared = &states[1].playback;
        assert_eq!(appeared.len(), 1);
        assert_eq!(appeared[0].app, "slate-test");
        assert_eq!(appeared[0].title, "slate silence");
        assert_eq!(appeared[0].volume, None);

        assert!(close(states[2].playback[0].volume, 1.0));

        let muted = states
            .iter()
            .find_map(|s| s.playback.first().filter(|p| p.muted))
            .expect("a muted state");
        assert!(close(muted.volume, 0.5));

        let i = states.iter().position(|s| s.default_sink().is_none()).unwrap();
        assert!(i > 1);
        assert_eq!(states[i + 1].default_sink().map(|d| d.id), Some(38));

        let last = states.last().unwrap();
        assert!(last.playback.is_empty());
        assert_eq!(last.sinks.len(), 1);
    }

    #[test]
    fn skips_monitor_streams_and_odd_objects() {
        let mut g = Graph::default();
        g.apply(&[
            serde_json::json!({"id": 1, "type": NODE, "info": {"props": {"media.class": "Stream/Input/Audio", "stream.monitor": true, "node.name": "peak"}}}),
            serde_json::json!({"id": 2, "type": NODE, "info": {"props": {"media.class": "Stream/Input/Audio", "application.name": "discord"}}}),
            serde_json::json!({"id": 3, "type": NODE, "info": {"props": {"media.class": "Video/Source"}}}),
            serde_json::json!({"id": 4, "type": NODE, "info": {"props": {}}}),
            serde_json::json!({"type": NODE}),
            serde_json::json!({"id": 99, "info": null}),
        ]);
        let m = g.mixer();
        assert_eq!(m.recording.len(), 1);
        assert_eq!(m.recording[0].app, "discord");
        assert!(m.sinks.is_empty() && m.sources.is_empty() && m.playback.is_empty());
    }

    #[test]
    fn optimistic_patches() {
        let mut g = Graph::default();
        g.apply(&serde_json::from_str::<Vec<Value>>(DUMP).unwrap());
        let mut m = g.mixer();
        m.set_volume(38, 0.7);
        m.set_muted(80, true);
        assert_eq!(m.default_sink().unwrap().volume, Some(0.7));
        assert!(m.default_source().unwrap().muted);
    }
}
