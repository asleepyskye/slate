use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

const FILL: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path fill="#000" d="{}"/></svg>"##;
const STROKE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" d="{}"/></svg>"##;

fn icon(name: &str) -> Option<String> {
    let (template, d) = match name {
        "play" => (FILL, "M8 5.4v13.2a1 1 0 0 0 1.52.85l10.6-6.6a1 1 0 0 0 0-1.7L9.52 4.55A1 1 0 0 0 8 5.4z"),
        "pause" => (FILL, "M7 4.5h2.5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1v-13a1 1 0 0 1 1-1zm7.5 0H17a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-2.5a1 1 0 0 1-1-1v-13a1 1 0 0 1 1-1z"),
        "next" => (FILL, "M4.5 6v12a1 1 0 0 0 1.55.83L14.5 13.2V18a1 1 0 0 0 2 0V6a1 1 0 0 0-2 0v4.8L6.05 5.17A1 1 0 0 0 4.5 6zM19 5a1 1 0 0 1 1 1v12a1 1 0 0 1-2 0V6a1 1 0 0 1 1-1z"),
        "prev" => (FILL, "M19.5 6v12a1 1 0 0 1-1.55.83L9.5 13.2V18a1 1 0 0 1-2 0V6a1 1 0 0 1 2 0v4.8l8.45-5.63A1 1 0 0 1 19.5 6zM5 5a1 1 0 0 1 1 1v12a1 1 0 0 1-2 0V6a1 1 0 0 1 1-1z"),
        "back" => (STROKE, "M15 5l-7 7 7 7"),
        "forward" => (STROKE, "M9 5l7 7-7 7"),
        "heart" => (STROKE, "M12 20s-7.5-4.6-9.1-9.2C1.8 7.6 3.9 4.5 7.2 4.5c2 0 3.6 1.1 4.8 2.9 1.2-1.8 2.8-2.9 4.8-2.9 3.3 0 5.4 3.1 4.3 6.3C19.5 15.4 12 20 12 20z"),
        "heart-filled" => (FILL, "M12 20.6s-7.9-4.8-9.6-9.7C1.2 7.3 3.5 3.9 7.2 3.9c2 0 3.6 1 4.8 2.6 1.2-1.6 2.8-2.6 4.8-2.6 3.7 0 6 3.4 4.8 7-1.7 4.9-9.6 9.7-9.6 9.7z"),
        "mic" => (STROKE, "M12 3a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21"),
        "mic-off" => (STROKE, "M12 3a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M4 4l16 16"),
        "volume" => (STROKE, "M4 9.5h3l5-4v13l-5-4H4zM16 9a4 4 0 0 1 0 6M18.5 6.5a7.5 7.5 0 0 1 0 11"),
        "volume-off" => (STROKE, "M4 9.5h3l5-4v13l-5-4H4zM16 9.5l5 5M21 9.5l-5 5"),
        "shuffle" => (STROKE, "M3 7h3.5c4 0 6.5 10 10.5 10H21M18 14l3 3-3 3M3 17h3.5c1.6 0 2.9-1.6 4-3.6M13.5 9.6C14.6 8.2 15.6 7 17 7h4M18 4l3 3-3 3"),
        "repeat" => (STROKE, "M17 3l3 3-3 3M4 12v-1a5 5 0 0 1 5-5h11M7 21l-3-3 3-3M20 12v1a5 5 0 0 1-5 5H4"),
        "terminal" => (STROKE, "M4 5h16v14H4zM7.5 9.5l3 2.5-3 2.5M13 15h4"),
        "folder" => (STROKE, "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"),
        "grid" => (STROKE, "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z"),
        "globe" => (STROKE, "M12 3a9 9 0 1 0 0 18 9 9 0 1 0 0-18zM3 12h18M12 3c3 3.5 3 14.5 0 18M12 3c-3 3.5-3 14.5 0 18"),
        "power" => (STROKE, "M12 3v9M6.3 6.3a8 8 0 1 0 11.4 0"),
        "headphones" => (STROKE, "M4 15v-3a8 8 0 0 1 16 0v3M4 15a2 2 0 0 1 2-2h1v7H6a2 2 0 0 1-2-2zM20 15a2 2 0 0 0-2-2h-1v7h1a2 2 0 0 0 2-2z"),
        "headphones-off" => (STROKE, "M4 15v-3a8 8 0 0 1 16 0v3M4 15a2 2 0 0 1 2-2h1v7H6a2 2 0 0 1-2-2zM20 15a2 2 0 0 0-2-2h-1v7h1a2 2 0 0 0 2-2zM3 3l18 18"),
        "leave" => (STROKE, "M9 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h3M16 17l5-5-5-5M21 12H9"),
        "message" => (STROKE, "M21 12a8 8 0 0 1-11.6 7.1L4 20.5l1.4-4.9A8 8 0 1 1 21 12z"),
        "users" => (STROKE, "M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM2 21a7 7 0 0 1 14 0M16 3.5a4 4 0 0 1 0 7.5M18 14a6 6 0 0 1 4 7"),
        "lyrics" => (STROKE, "M4 6h16M4 10.5h11M4 15h16M4 19.5h8"),
        "repeat-one" => (STROKE, "M17 3l3 3-3 3M4 12v-1a5 5 0 0 1 5-5h11M7 21l-3-3 3-3M20 12v1a5 5 0 0 1-5 5H4M12 10v4"),
        _ => return None,
    };
    Some(template.replace("{}", d))
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let name = path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"));
        Ok(name
            .and_then(icon)
            .map(|svg| Cow::Owned(svg.into_bytes())))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn path(name: &str) -> SharedString {
    format!("icons/{name}.svg").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_valid_svg() {
        for name in [
            "play", "pause", "next", "prev", "back", "forward", "heart", "heart-filled", "mic",
            "mic-off", "volume", "volume-off", "shuffle", "repeat", "repeat-one", "lyrics", "terminal", "folder", "grid", "globe", "power", "headphones", "headphones-off", "users", "leave", "message",
        ] {
            let bytes = Assets.load(&path(name)).unwrap().expect(name);
            let svg = std::str::from_utf8(&bytes).unwrap();
            assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"), "{name}");
            assert!(!svg.contains("{}"), "{name}");
        }
        assert!(Assets.load("icons/nope.svg").unwrap().is_none());
        assert!(Assets.load("other/play.svg").unwrap().is_none());
    }
}
