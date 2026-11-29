use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "u16")]
pub enum Rotation {
    R0,
    #[default]
    R90,
    R180,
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

    #[cfg(test)]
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

pub fn encode_jpeg(rgb: &[u8], w: u32, h: u32, quality: u8) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(rgb.len() / 8);
    let mut enc = Encoder::new(&mut out, quality.clamp(1, 100));
    enc.set_sampling_factor(SamplingFactor::R_4_2_0);
    enc.encode(rgb, w as u16, h as u16, ColorType::Rgb)?;
    Ok(out)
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
        let jpg = encode_jpeg(&rgb, w, h, 85).unwrap();
        assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
        assert_eq!(&jpg[jpg.len() - 2..], &[0xFF, 0xD9]);
        assert!(jpg.windows(2).any(|m| m == [0xFF, 0xC0]), "baseline SOF0");
        assert!(!jpg.windows(2).any(|m| m == [0xFF, 0xC2]), "not progressive");
        assert!(jpg.len() < lib::protocol::MAX_BODY_LEN as usize);
    }

    #[test]
    fn parses_rotation_from_degrees() {
        assert_eq!(Rotation::try_from(270), Ok(Rotation::R270));
        assert!(Rotation::try_from(45).is_err());
    }
}
