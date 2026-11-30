use bytemuck::{Pod, Zeroable};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum MsgKind {
    Frame = 1,
    DirectFrame = 2,
    Config = 3,
    TouchInput = 4,
}

impl MsgKind {
    pub const fn max_metadata_len() -> usize {
        let mut max: usize = 0;
        // no, we have EnumIter at home!
        // EnumIter at home:
        let mut i = 1u8;
        while i < u8::MAX {
            if let Some(m) = MsgKind::from_u8(i) {
                if m.metadata_len() > max {
                    max = m.metadata_len();
                }
            } else {
                break;
            }
            i += 1;
        }
        return max;
    }
    pub const fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => Self::Frame,
            2 => Self::DirectFrame,
            3 => Self::Config,
            4 => Self::TouchInput,
            _ => return None,
        })
    }
    pub const fn metadata_len(self) -> usize {
        match self {
            Self::Frame => std::mem::size_of::<Frame>(),
            Self::DirectFrame => std::mem::size_of::<DirectFrame>(),
            Self::Config => std::mem::size_of::<Config>(),
            Self::TouchInput => std::mem::size_of::<TouchInput>(),
        }
    }
}

pub const MAGIC: u32 = 0xF09FA68A;
pub const MAX_BODY_LEN: u32 = 1280 * 720 * 3;

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Header {
    pub magic: u32,
    pub kind: u8,
    _padding: [u8; 3], // 3 byte padding
    pub seq: u32,
    pub body_len: u32, // this should be the metadata size (Frame/Direct/Config) + the body payload size
}
impl Header {
    pub const LEN: usize = std::mem::size_of::<Header>();
    pub fn new(evt: &impl Sendable, last_seq: u32, payload_size: Option<u32>) -> Header {
        Header {
            magic: MAGIC,
            kind: evt.kind() as u8,
            _padding: [0; 3],
            seq: last_seq.wrapping_add(1),
            body_len: evt.size() as u32 + payload_size.unwrap_or(0u32),
        }
    }
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < Self::LEN {
            return None;
        }
        let h: Header = bytemuck::pod_read_unaligned(&b[..Self::LEN]);
        if h.magic != MAGIC {
            return None;
        }
        let kind = MsgKind::from_u8(h.kind)?;
        if (h.body_len as usize) < kind.metadata_len() || h.body_len > MAX_BODY_LEN {
            return None;
        }
        Some(h)
    }
    pub fn to_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Frame {
    pub flags: u8,
}
impl Sendable for Frame {
    fn kind(&self) -> MsgKind {
        MsgKind::Frame
    }
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct DirectFrame {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}
impl Sendable for DirectFrame {
    fn kind(&self) -> MsgKind {
        MsgKind::DirectFrame
    }
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Config {
    pub pixel_format: u8,
    pub reset_reason: u8,
    pub _reserved: [u8; 2],
    pub width: u16,
    pub height: u16,
}

pub const PIXEL_RGB565: u8 = 1;
pub const PIXEL_RGB888: u8 = 2;

pub fn reset_reason_name(r: u8) -> &'static str {
    match r {
        1 => "power on",
        2 => "reset pin",
        3 => "software restart",
        4 => "panic",
        5 => "interrupt watchdog",
        6 => "task watchdog",
        7 => "watchdog",
        8 => "deep sleep",
        9 => "brownout",
        10 => "sdio",
        11 => "usb",
        12 => "jtag",
        13 => "efuse",
        14 => "power glitch",
        15 => "cpu lockup",
        _ => "not reported",
    }
}
impl Sendable for Config {
    fn kind(&self) -> MsgKind {
        MsgKind::Config
    }
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct TouchPoint {
    pub x: u16,
    pub y: u16,
    pub size: u16,
}
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct TouchInput {
    pub count: u16,
    pub points: [TouchPoint; 5],
}
impl Sendable for TouchInput {
    fn kind(&self) -> MsgKind {
        MsgKind::TouchInput
    }
}

pub trait Sendable
where
    Self: Sized,
    Self: Pod,
{
    fn parse(b: &[u8]) -> Option<Self> {
        bytemuck::try_pod_read_unaligned::<Self>(b).ok()
    }
    fn to_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }
    fn size(&self) -> usize {
        std::mem::size_of::<Self>()
    }
    fn kind(&self) -> MsgKind;
}

#[derive(Clone, Copy, Debug)]
pub enum Metadata {
    Frame(Frame),
    DirectFrame(DirectFrame),
    Config(Config),
    TouchInput(TouchInput),
}
impl Metadata {
    pub fn parse(kind: MsgKind, b: &[u8]) -> Option<Self> {
        Some(match kind {
            MsgKind::Frame => Self::Frame(Frame::parse(b)?),
            MsgKind::DirectFrame => Self::DirectFrame(DirectFrame::parse(b)?),
            MsgKind::Config => Self::Config(Config::parse(b)?),
            MsgKind::TouchInput => Self::TouchInput(TouchInput::parse(b)?),
        })
    }
}

/*
 *
 * don't forget about resync -> validate the jpeg before attempting to decode it
 */
