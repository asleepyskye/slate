use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Chroma {
    #[serde(rename = "420")]
    S420,
    #[serde(rename = "422")]
    S422,
    #[default]
    #[serde(rename = "444")]
    S444,
}

impl Chroma {
    fn factor(self) -> SamplingFactor {
        match self {
            Self::S420 => SamplingFactor::F_2_2,
            Self::S422 => SamplingFactor::F_2_1,
            Self::S444 => SamplingFactor::F_1_1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Panel {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "rgb565")]
    Rgb565,
    #[serde(rename = "rgb888")]
    Rgb888,
}

impl Panel {
    pub fn resolve(self, reported: u8) -> Panel {
        match (self, reported) {
            (Panel::Auto, lib::protocol::PIXEL_RGB888) => Panel::Rgb888,
            (Panel::Auto, _) => Panel::Rgb565,
            (p, _) => p,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "u16")]
pub enum Rotation {
    R0,
    R90,
    R180,
    #[default]
    R270,
}

impl TryFrom<u16> for Rotation {
    type Error = String;
    fn try_from(deg: u16) -> Result<Self, String> {
        Ok(match deg {
            0 => Self::R0,
            90 => Self::R90,
            180 => Self::R180,
            270 => Self::R270,
            d => return Err(format!("rotation must be 0, 90, 180 or 270, not {d}")),
        })
    }
}

impl Rotation {
    pub fn output_size(self, w: u32, h: u32) -> (u32, u32) {
        match self {
            Self::R0 | Self::R180 => (w, h),
            Self::R90 | Self::R270 => (h, w),
        }
    }

    pub fn forward(self, w: u32, h: u32, x: u32, y: u32) -> (u32, u32) {
        match self {
            Self::R0 => (x, y),
            Self::R90 => (h - 1 - y, x),
            Self::R180 => (w - 1 - x, h - 1 - y),
            Self::R270 => (y, w - 1 - x),
        }
    }

    pub fn inverse(self, w: u32, h: u32, ox: u32, oy: u32) -> (u32, u32) {
        match self {
            Self::R0 => (ox, oy),
            Self::R90 => (oy, h - 1 - ox),
            Self::R180 => (w - 1 - ox, h - 1 - oy),
            Self::R270 => (w - 1 - oy, ox),
        }
    }
}

pub fn rotate_to_rgb(rgba: &[u8], w: u32, h: u32, rot: Rotation) -> (Vec<u8>, u32, u32) {
    let (ow, oh) = rot.output_size(w, h);
    let mut out = vec![0u8; (ow * oh * 3) as usize];
    for oy in 0..oh {
        for ox in 0..ow {
            let (x, y) = rot.inverse(w, h, ox, oy);
            let s = ((y * w + x) * 4) as usize;
            let d = ((oy * ow + ox) * 3) as usize;
            out[d..d + 3].copy_from_slice(&rgba[s..s + 3]);
        }
    }
    (out, ow, oh)
}

pub fn encode_jpeg(
    rgb: &[u8],
    w: u32,
    h: u32,
    quality: u8,
    chroma: Chroma,
) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(rgb.len() / 8);
    let mut enc = Encoder::new(&mut out, quality.clamp(1, 100));
    enc.set_sampling_factor(chroma.factor());
    enc.encode(rgb, w as u16, h as u16, ColorType::Rgb)?;
    Ok(out)
}

pub fn to_video_ycbcr(rgb: &mut [u8]) {
    for px in rgb.chunks_exact_mut(3) {
        let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
        px[0] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
        px[1] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
        px[2] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
    }
}

pub fn encode_device_jpeg(
    rgb: &mut [u8],
    w: u32,
    h: u32,
    quality: u8,
    chroma: Chroma,
) -> anyhow::Result<Vec<u8>> {
    to_video_ycbcr(rgb);
    let mut out = Vec::with_capacity(rgb.len() / 8);
    let mut enc = Encoder::new(&mut out, quality.clamp(1, 100));
    enc.set_sampling_factor(chroma.factor());
    enc.encode(rgb, w as u16, h as u16, ColorType::Ycbcr)?;
    Ok(out)
}

fn expand_video_range(v: u8) -> u8 {
    ((v as i32 - 16) * 255 / 219).clamp(0, 255) as u8
}

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

pub fn dither_565(rgb: &mut [u8], w: u32) {
    let w = w as usize;
    for (y, row) in rgb.chunks_exact_mut(w * 3).enumerate() {
        let bayer = &BAYER[y & 3];
        for (x, px) in row.chunks_exact_mut(3).enumerate() {
            let t = bayer[x & 3] as u16;
            let r = ((px[0] as u16 + (t >> 1)).saturating_sub(4) >> 3).min(31);
            let g = ((px[1] as u16 + (t >> 2)).saturating_sub(2) >> 2).min(63);
            let b = ((px[2] as u16 + (t >> 1)).saturating_sub(4) >> 3).min(31);
            px[0] = (r * 8 + 4) as u8;
            px[1] = (g * 4 + 2) as u8;
            px[2] = (b * 8 + 4) as u8;
        }
    }
}

pub fn device_view(
    frame: &image::RgbaImage,
    rot: Rotation,
    quality: u8,
    chroma: Chroma,
    panel: Panel,
) -> anyhow::Result<(image::RgbaImage, usize)> {
    let (w, h) = frame.dimensions();
    let (mut rgb, ow, oh) = rotate_to_rgb(frame.as_raw(), w, h, rot);
    if panel.resolve(0) == Panel::Rgb565 {
        dither_565(&mut rgb, ow);
    }
    let jpeg = encode_device_jpeg(&mut rgb, ow, oh, quality, chroma)?;
    let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)?.to_rgb8();
    let mut out = image::RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = rot.forward(w, h, x, y);
            let p = decoded.get_pixel(nx, ny).0.map(expand_video_range);
            let q = match panel.resolve(0) {
                Panel::Rgb888 | Panel::Auto => p,
                Panel::Rgb565 => [
                    (p[0] >> 3) << 3 | p[0] >> 5,
                    (p[1] >> 2) << 2 | p[1] >> 6,
                    (p[2] >> 3) << 3 | p[2] >> 5,
                ],
            };
            out.put_pixel(x, y, image::Rgba([q[0], q[1], q[2], 255]));
        }
    }
    Ok((out, jpeg.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Rotation; 4] = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];

    #[test]
    fn inverse_undoes_forward() {
        let (w, h) = (7, 3);
        for rot in ALL {
            let (ow, oh) = rot.output_size(w, h);
            for y in 0..h {
                for x in 0..w {
                    let (ox, oy) = rot.forward(w, h, x, y);
                    assert!(ox < ow && oy < oh, "{rot:?} {x},{y} -> {ox},{oy}");
                    assert_eq!(rot.inverse(w, h, ox, oy), (x, y), "{rot:?}");
                }
            }
        }
    }

    #[test]
    fn rotates_pixels_where_forward_says() {
        let (w, h) = (4, 2);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let mark = |x: u32, y: u32| ((y * w + x) * 4) as usize;
        rgba[mark(3, 0)..mark(3, 0) + 4].copy_from_slice(&[255, 1, 2, 255]);
        for rot in ALL {
            let (rgb, ow, _) = rotate_to_rgb(&rgba, w, h, rot);
            let (ox, oy) = rot.forward(w, h, 3, 0);
            let d = ((oy * ow + ox) * 3) as usize;
            assert_eq!(&rgb[d..d + 3], &[255, 1, 2], "{rot:?}");
            assert_eq!(rgb.iter().filter(|&&b| b == 255).count(), 1, "{rot:?}");
        }
    }

    #[test]
    fn r90_turns_landscape_into_portrait() {
        assert_eq!(Rotation::R90.output_size(1280, 720), (720, 1280));
        assert_eq!(Rotation::R90.forward(1280, 720, 0, 0), (719, 0));
        assert_eq!(Rotation::R90.forward(1280, 720, 1279, 719), (0, 1279));
    }

    #[test]
    fn encodes_a_baseline_jpeg() {
        let (w, h) = (720u32, 1280u32);
        let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i % 251) as u8).collect();
        let jpg = encode_jpeg(&rgb, w, h, 85, Chroma::S420).unwrap();
        assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
        assert_eq!(&jpg[jpg.len() - 2..], &[0xFF, 0xD9]);
        assert!(jpg.windows(2).any(|m| m == [0xFF, 0xC0]), "baseline SOF0");
        assert!(!jpg.windows(2).any(|m| m == [0xFF, 0xC2]), "not progressive");
        assert!(jpg.len() < lib::protocol::MAX_BODY_LEN as usize);
    }

    #[test]
    fn device_view_round_trips_orientation() {
        let mut img = image::RgbaImage::from_pixel(64, 32, image::Rgba([0, 0, 0, 255]));
        for y in 0..8 {
            for x in 0..8 {
                img.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        for rot in ALL {
            let (out, size) = device_view(&img, rot, 90, Chroma::S444, Panel::Rgb565).unwrap();
            assert_eq!(out.dimensions(), (64, 32));
            assert!(size > 0);
            assert!(out.get_pixel(2, 2)[0] > 200, "{rot:?}");
            assert!(out.get_pixel(60, 28)[0] < 40, "{rot:?}");
        }
    }

    fn p4_decode(jpeg: &[u8]) -> Vec<[u8; 3]> {
        let rgb = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).unwrap().to_rgb8();
        rgb.pixels()
            .map(|p| {
                let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
                let y = (0.299 * r + 0.587 * g + 0.114 * b).round();
                let u = (128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b).round();
                let v = (128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b).round();
                let row = |a: f32, b: f32, c: f32, d: f32| ((a * y + b * u + c * v + d) / 256.0).round().clamp(0.0, 255.0) as u8;
                [row(298.0, 0.0, 409.0, -56906.0), row(298.0, -100.0, -208.0, 34707.0), row(298.0, 516.0, 0.0, -70836.0)]
            })
            .collect()
    }

    #[test]
    fn dark_greys_survive_the_p4_decoder() {
        let levels = [0u8, 6, 10, 16, 24, 32, 48, 64, 128, 200, 255];
        let (w, h) = (levels.len() as u32 * 16, 16u32);
        let mut rgb = Vec::new();
        for _ in 0..h {
            for &l in &levels {
                for _ in 0..16 {
                    rgb.extend_from_slice(&[l, l, l]);
                }
            }
        }
        let full = p4_decode(&encode_jpeg(&rgb, w, h, 95, Chroma::S444).unwrap());
        let ten = (2 * 16 + 8) as usize + 8 * w as usize;
        assert_eq!(full[ten][0], 0, "full-range jpegs lose the darkest greys on the p4");
        let mut ycc = rgb.clone();
        let fixed = p4_decode(&encode_device_jpeg(&mut ycc, w, h, 95, Chroma::S444).unwrap());
        for (i, &l) in levels.iter().enumerate() {
            let got = fixed[i * 16 + 8 + 8 * w as usize];
            for c in got {
                assert!((c as i32 - l as i32).abs() <= 3, "grey {l} came out as {got:?}");
            }
        }
    }

    #[test]
    fn video_range_endpoints() {
        let mut px = vec![0, 0, 0, 255, 255, 255];
        to_video_ycbcr(&mut px);
        assert_eq!(px, [16, 128, 128, 235, 128, 128]);
    }

    #[test]
    fn panel_565_quantises() {
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([13, 13, 13, 255]));
        let (q, _) = device_view(&img, Rotation::R0, 100, Chroma::S444, Panel::Rgb565).unwrap();
        let p = q.get_pixel(8, 8);
        assert_eq!(p[0] & 0b111, p[0] >> 5);
        assert_eq!(p[1] & 0b11, p[1] >> 6);
    }

    #[test]
    fn dither_lands_mid_bucket() {
        let mut rgb = vec![101u8; 4 * 4 * 3];
        dither_565(&mut rgb, 4);
        for px in rgb.chunks_exact(3) {
            assert_eq!(px[0] % 8, 4, "red sits mid-bucket");
            assert_eq!(px[1] % 4, 2, "green sits mid-bucket");
            assert!((px[0] as i32 - 101).abs() <= 8);
        }
        let reds: std::collections::HashSet<u8> = rgb.chunks_exact(3).map(|p| p[0]).collect();
        assert_eq!(reds.len(), 2, "a between-levels value dithers across two levels");
        let avg: f32 = rgb.chunks_exact(3).map(|p| p[0] as f32).sum::<f32>() / 16.0;
        assert!((avg - 101.0).abs() < 3.0, "dither keeps the average, got {avg}");
        let mut white = vec![255u8; 3];
        dither_565(&mut white, 1);
        assert_eq!(white, [252, 254, 252]);
    }

    #[test]
    fn panel_auto_follows_the_device() {
        assert_eq!(Panel::Auto.resolve(0), Panel::Rgb565);
        assert_eq!(Panel::Auto.resolve(lib::protocol::PIXEL_RGB888), Panel::Rgb888);
        assert_eq!(Panel::Rgb565.resolve(lib::protocol::PIXEL_RGB888), Panel::Rgb565);
    }

    #[test]
    fn parses_rotation_from_degrees() {
        assert_eq!(Rotation::try_from(270), Ok(Rotation::R270));
        assert!(Rotation::try_from(45).is_err());
    }
}
