use crate::protocol::{Header, Metadata, MsgKind};

#[derive(Clone, Debug)]
pub struct Message {
    pub header: Header,
    pub metadata: Metadata,
    pub payload: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct Parser {
    buf: Vec<u8>,
    pub skipped: usize,
}

impl Parser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, data: &[u8]) -> Vec<Message> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            if self.buf.len() < Header::LEN {
                break;
            }
            let Some(header) = Header::parse(&self.buf) else {
                self.buf.remove(0);
                self.skipped += 1;
                continue;
            };
            let total = Header::LEN + header.body_len as usize;
            if self.buf.len() < total {
                break;
            }
            let kind = MsgKind::from_u8(header.kind).expect("validated by Header::parse");
            let m_end = Header::LEN + kind.metadata_len();
            match Metadata::parse(kind, &self.buf[Header::LEN..m_end]) {
                Some(metadata) => out.push(Message {
                    header,
                    metadata,
                    payload: self.buf[m_end..total].to_vec(),
                }),
                None => self.skipped += total,
            }
            self.buf.drain(..total);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Frame, Sendable, TouchInput, TouchPoint};

    fn bytes(meta: &impl Sendable, seq: u32, payload: &[u8]) -> Vec<u8> {
        let h = Header::new(meta, seq, Some(payload.len() as u32));
        [h.to_bytes(), meta.to_bytes(), payload].concat()
    }

    fn touch(x: u16, y: u16) -> TouchInput {
        let mut points = [TouchPoint { x: 0, y: 0, size: 0 }; 5];
        points[0] = TouchPoint { x, y, size: 9 };
        TouchInput { count: 1, points }
    }

    #[test]
    fn splits_a_stream_fed_byte_by_byte() {
        let stream = [
            bytes(&touch(1, 2), 0, &[]),
            bytes(&Frame { flags: 3 }, 1, &[9, 9, 9]),
            bytes(&touch(700, 1200), 2, &[]),
        ]
        .concat();
        let mut p = Parser::new();
        let mut msgs = Vec::new();
        for b in &stream {
            msgs.extend(p.feed(std::slice::from_ref(b)));
        }
        assert_eq!(msgs.len(), 3);
        assert!(matches!(msgs[1].metadata, Metadata::Frame(Frame { flags: 3 })));
        assert_eq!(msgs[1].payload, [9, 9, 9]);
        let Metadata::TouchInput(t) = msgs[2].metadata else { panic!() };
        assert_eq!((t.points[0].x, t.points[0].y), (700, 1200));
        assert_eq!(p.skipped, 0);
    }

    #[test]
    fn resyncs_after_garbage() {
        let mut stream = vec![0xde, 0xad, 0xbe, 0xef, 0x00];
        stream.extend(bytes(&touch(5, 6), 0, &[]));
        let mut p = Parser::new();
        let msgs = p.feed(&stream);
        assert_eq!(msgs.len(), 1);
        assert_eq!(p.skipped, 5);
    }
}
