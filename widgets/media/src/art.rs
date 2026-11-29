use std::sync::Arc;

use anyhow::bail;
use image::RgbaImage;

const MAX_SIZE: u32 = 600;

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

fn file_path(url: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let path = url.strip_prefix("file://")?;
    Some(std::ffi::OsString::from_vec(percent_decode(path)).into())
}

pub async fn load(http: &reqwest::Client, url: &str) -> anyhow::Result<Arc<RgbaImage>> {
    let bytes = if let Some(path) = file_path(url) {
        tokio::fs::read(path).await?
    } else if url.starts_with("http://") || url.starts_with("https://") {
        http.get(url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?
            .to_vec()
    } else {
        bail!("unsupported art url: {url}");
    };
    let img = tokio::task::spawn_blocking(move || -> anyhow::Result<RgbaImage> {
        let img = image::load_from_memory(&bytes)?;
        let img = if img.width() > MAX_SIZE || img.height() > MAX_SIZE {
            img.thumbnail(MAX_SIZE, MAX_SIZE)
        } else {
            img
        };
        Ok(img.to_rgba8())
    })
    .await??;
    Ok(Arc::new(img))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_urls() {
        assert_eq!(
            file_path("file:///home/me/My%20Music/c%C3%B6ver.png").unwrap(),
            std::path::PathBuf::from("/home/me/My Music/cöver.png")
        );
        assert_eq!(
            file_path("file:///a/100%.png").unwrap(),
            std::path::PathBuf::from("/a/100%.png")
        );
        assert!(file_path("https://x").is_none());
    }

    #[tokio::test]
    async fn loads_and_shrinks_local_art() {
        let dir = std::env::temp_dir().join(format!("media-art-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big art.png");
        RgbaImage::from_pixel(1200, 800, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        let url = format!("file://{}", path.display()).replace(' ', "%20");
        let img = load(&reqwest::Client::new(), &url).await.unwrap();
        assert_eq!(img.dimensions(), (600, 400));
        assert_eq!(img.get_pixel(10, 10).0, [255, 0, 0, 255]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
