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
            seq: last_seq + 1,
            body_len: evt.size() as u32 + payload_size.unwrap_or(0u32),
        }
    }
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < Self::LEN {
            return None;
        }
        let p32 = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        if p32(0) != MAGIC {
            return None;
        }

        let h: &Header = bytemuck::from_bytes(b);

        // todo: set a max body size and validate

        Some(h.clone())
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
pub struct Config {}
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
    fn parse(b: &[u8]) -> &Self {
        bytemuck::try_from_bytes::<Self>(b).unwrap()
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
}

/*
 *
 * don't forget about resync -> validate the jpeg before attempting to decode it
 */
