use std::sync::Mutex;

wit_bindgen::generate!({
    path: "../../plugin-api/wit",
    world: "tile",
});

use slate::plugin::types::{Color, EventKind, NodeKind, TextNode};

struct State {
    label: String,
    count: u64,
    ticks: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    label: String::new(),
    count: 0,
    ticks: 0,
});

fn text(parent: Option<u32>, content: String, size: f32, color: Color, bold: bool) -> Node {
    Node {
        parent,
        kind: NodeKind::Text(TextNode {
            content,
            size,
            color,
            bold,
        }),
    }
}

struct Counter;

impl Guest for Counter {
    fn init(config: Vec<(String, String)>) -> Result<(), String> {
        let mut s = STATE.lock().unwrap();
        s.label = config
            .iter()
            .find(|(k, _)| k == "label")
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| "taps".into());
        log(&format!("counter ready ({})", s.label));
        Ok(())
    }

    fn render(size: Size) -> Vec<Node> {
        let s = STATE.lock().unwrap();
        vec![
            Node {
                parent: None,
                kind: NodeKind::Column,
            },
            text(Some(0), s.label.clone(), 17.0, Color::Muted, false),
            text(
                Some(0),
                s.count.to_string(),
                (size.height * 0.3).min(64.0),
                Color::Text,
                true,
            ),
            text(Some(0), format!("up {}s", s.ticks), 14.0, Color::Accent, false),
        ]
    }

    fn on_event(e: Event) -> bool {
        let mut s = STATE.lock().unwrap();
        match e.kind {
            EventKind::Tap => s.count += 1,
            EventKind::LongPress => s.count = 0,
            _ => return false,
        }
        true
    }

    fn tick(_now_ms: u64) -> bool {
        STATE.lock().unwrap().ticks += 1;
        true
    }
}

export!(Counter);
