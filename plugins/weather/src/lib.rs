use std::sync::Mutex;

use serde::Deserialize;

wit_bindgen::generate!({
    path: "../../plugin-api/wit",
    world: "tile",
});

use slate::plugin::types::{Color, EventKind, NodeKind, TextNode};

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    weather_code: u32,
    wind_speed_10m: f64,
}

#[derive(Deserialize)]
struct Response {
    current: Current,
}

struct State {
    name: String,
    url: String,
    refresh_ms: u64,
    last_fetch: Option<u64>,
    current: Option<Current>,
    error: Option<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn describe(code: u32) -> &'static str {
    match code {
        0 => "clear",
        1 => "mostly clear",
        2 => "partly cloudy",
        3 => "overcast",
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        56 | 57 => "freezing drizzle",
        61 | 63 | 65 => "rain",
        66 | 67 => "freezing rain",
        71 | 73 | 75 | 77 => "snow",
        80..=82 => "showers",
        85 | 86 => "snow showers",
        95..=99 => "thunderstorm",
        _ => "?",
    }
}

fn text(content: String, size: f32, color: Color, bold: bool) -> Node {
    Node {
        parent: Some(0),
        kind: NodeKind::Text(TextNode {
            content,
            size,
            color,
            bold,
        }),
    }
}

fn fetch(s: &mut State, now: u64) {
    s.last_fetch = Some(now);
    match http_get(&s.url).and_then(|body| {
        serde_json::from_str::<Response>(&body).map_err(|e| format!("bad response: {e}"))
    }) {
        Ok(r) => {
            s.current = Some(r.current);
            s.error = None;
        }
        Err(e) => {
            log(&format!("fetch failed: {e}"));
            s.error = Some(e);
        }
    }
}

struct Weather;

impl Guest for Weather {
    fn init(config: Vec<(String, String)>) -> Result<(), String> {
        let get = |k: &str| config.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        let lat: f64 = get("latitude")
            .ok_or("config needs latitude")?
            .parse()
            .map_err(|_| "latitude isn't a number")?;
        let lon: f64 = get("longitude")
            .ok_or("config needs longitude")?
            .parse()
            .map_err(|_| "longitude isn't a number")?;
        let minutes: u64 = get("refresh_minutes")
            .and_then(|m| m.parse().ok())
            .unwrap_or(15)
            .max(5);
        *STATE.lock().unwrap() = Some(State {
            name: get("name").unwrap_or_else(|| "weather".into()),
            url: format!(
                "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}\
                 &current=temperature_2m,weather_code,wind_speed_10m"
            ),
            refresh_ms: minutes * 60_000,
            last_fetch: None,
            current: None,
            error: None,
        });
        Ok(())
    }

    fn render(size: Size) -> Vec<Node> {
        let guard = STATE.lock().unwrap();
        let Some(s) = guard.as_ref() else {
            return Vec::new();
        };
        let mut nodes = vec![
            Node {
                parent: None,
                kind: NodeKind::Column,
            },
            text(s.name.clone(), 17.0, Color::Muted, false),
        ];
        match (&s.current, &s.error) {
            (Some(c), _) => {
                nodes.push(text(
                    format!("{:.0}°", c.temperature_2m),
                    (size.height * 0.3).min(56.0),
                    Color::Text,
                    true,
                ));
                nodes.push(text(describe(c.weather_code).into(), 18.0, Color::Text, false));
                nodes.push(text(
                    format!("wind {:.0} km/h", c.wind_speed_10m),
                    14.0,
                    Color::Muted,
                    false,
                ));
            }
            (None, Some(e)) => nodes.push(text(e.clone(), 13.0, Color::Warn, false)),
            (None, None) => nodes.push(text("loading…".into(), 16.0, Color::Muted, false)),
        }
        nodes
    }

    fn on_event(e: Event) -> bool {
        if e.kind != EventKind::Tap {
            return false;
        }
        let mut guard = STATE.lock().unwrap();
        let Some(s) = guard.as_mut() else {
            return false;
        };
        fetch(s, now_ms());
        true
    }

    fn tick(now: u64) -> bool {
        let mut guard = STATE.lock().unwrap();
        let Some(s) = guard.as_mut() else {
            return false;
        };
        if s.last_fetch.is_some_and(|t| now.saturating_sub(t) < s.refresh_ms) {
            return false;
        }
        fetch(s, now);
        true
    }
}

export!(Weather);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_wmo_codes() {
        assert_eq!(describe(0), "clear");
        assert_eq!(describe(63), "rain");
        assert_eq!(describe(96), "thunderstorm");
        assert_eq!(describe(1234), "?");
    }
}
