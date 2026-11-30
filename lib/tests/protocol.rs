use lib::protocol::*;

fn encode(meta: &impl Sendable, seq: u32, payload: &[u8], offset: usize) -> Vec<u8> {
    let hdr = Header::new(meta, seq, Some(payload.len() as u32));
    let mut buf = vec![0xAA; offset];
    buf.extend_from_slice(hdr.to_bytes());
    buf.extend_from_slice(meta.to_bytes());
    buf.extend_from_slice(payload);
    buf
}

fn roundtrip(meta: &impl Sendable, payload: &[u8]) -> (Header, Metadata, Vec<u8>) {
    let mut out = None;
    for offset in [0, 1, 3] {
        let buf = encode(meta, 41, payload, offset);
        let b = &buf[offset..];
        let hdr = Header::parse(b).expect("header");
        assert_eq!(hdr.seq, 42);
        let kind = MsgKind::from_u8(hdr.kind).expect("kind");
        assert_eq!(kind, meta.kind());
        let m_len = kind.metadata_len();
        assert_eq!(hdr.body_len as usize, m_len + payload.len());
        let mda = Metadata::parse(kind, &b[Header::LEN..Header::LEN + m_len]).expect("metadata");
        out = Some((hdr, mda, b[Header::LEN + m_len..].to_vec()));
    }
    out.unwrap()
}

#[test]
fn frame() {
    let (_, mda, payload) = roundtrip(&Frame { flags: 7 }, &[1, 2, 3, 4, 5]);
    assert!(matches!(mda, Metadata::Frame(Frame { flags: 7 })));
    assert_eq!(payload, [1, 2, 3, 4, 5]);
}

#[test]
fn direct_frame() {
    let (_, mda, _) = roundtrip(
        &DirectFrame {
            x: 10,
            y: 20,
            w: 300,
            h: 400,
        },
        &[9; 64],
    );
    let Metadata::DirectFrame(d) = mda else {
        panic!("{mda:?}")
    };
    assert_eq!((d.x, d.y, d.w, d.h), (10, 20, 300, 400));
}

#[test]
fn config() {
    let (_, mda, _) = roundtrip(
        &Config {
            pixel_format: PIXEL_RGB888,
            reset_reason: 9,
            _reserved: [0; 2],
            width: 720,
            height: 1280,
        },
        &[],
    );
    let Metadata::Config(c) = mda else { panic!("{mda:?}") };
    assert_eq!((c.pixel_format, c.width, c.height), (PIXEL_RGB888, 720, 1280));
    assert_eq!(reset_reason_name(c.reset_reason), "brownout");
}

#[test]
fn touch_input() {
    let mut points = [TouchPoint { x: 0, y: 0, size: 0 }; 5];
    points[0] = TouchPoint {
        x: 100,
        y: 200,
        size: 30,
    };
    points[1] = TouchPoint {
        x: 700,
        y: 1200,
        size: 12,
    };
    let (_, mda, _) = roundtrip(&TouchInput { count: 2, points }, &[]);
    let Metadata::TouchInput(t) = mda else {
        panic!("{mda:?}")
    };
    assert_eq!(t.count, 2);
    assert_eq!((t.points[1].x, t.points[1].y, t.points[1].size), (700, 1200, 12));
}

#[test]
fn max_metadata_len_covers_every_kind() {
    for k in [
        MsgKind::Frame,
        MsgKind::DirectFrame,
        MsgKind::Config,
        MsgKind::TouchInput,
    ] {
        assert!(k.metadata_len() <= MsgKind::max_metadata_len());
        assert_eq!(MsgKind::from_u8(k as u8), Some(k));
    }
}

#[test]
fn seq_wraps() {
    let hdr = Header::new(&Frame { flags: 0 }, u32::MAX, None);
    assert_eq!(hdr.seq, 0);
}

#[test]
fn rejects_bad_headers() {
    let good = encode(&Frame { flags: 0 }, 0, &[0; 8], 0);
    assert!(Header::parse(&good[..Header::LEN - 1]).is_none());

    let mut bad_magic = good.clone();
    bad_magic[0] ^= 0xFF;
    assert!(Header::parse(&bad_magic).is_none());

    let mut bad_kind = good.clone();
    bad_kind[4] = 0xEE;
    assert!(Header::parse(&bad_kind).is_none());

    let mut too_big = good.clone();
    too_big[12..16].copy_from_slice(&(MAX_BODY_LEN + 1).to_le_bytes());
    assert!(Header::parse(&too_big).is_none());

    let mut too_small = good.clone();
    let touch_len = MsgKind::TouchInput.metadata_len() as u32;
    too_small[4] = MsgKind::TouchInput as u8;
    too_small[12..16].copy_from_slice(&(touch_len - 1).to_le_bytes());
    assert!(Header::parse(&too_small).is_none());
}
