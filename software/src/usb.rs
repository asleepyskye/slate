use lib::protocol::{Frame, Header, Metadata, Sendable, TouchInput};
use lib::stream::Parser;
use nusb::io::{EndpointRead, EndpointWrite};
use nusb::transfer::{Bulk, In, Out};
use nusb::{Interface, MaybeFuture, list_devices};
use std::io::{Error, ErrorKind, IoSlice, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const KEEPALIVE: Duration = Duration::from_secs(1);
const SLOW_SEND: Duration = Duration::from_millis(500);

pub struct SlateDevice {
    _interface: Interface,
    writer: EndpointWrite<Bulk>,
    reader: Option<EndpointRead<Bulk>>,
    seq_tx: u32,
}

impl SlateDevice {
    pub fn new() -> anyhow::Result<SlateDevice> {
        let device = list_devices()
            .wait()?
            .find(|dev| dev.vendor_id() == lib::VENDOR_ID && dev.product_id() == lib::PRODUCT_ID)
            .ok_or(Error::new(ErrorKind::NotFound, "device not found"))?;

        let device = device.open().wait()?;

        let interface = device.claim_interface(0).wait()?;
        let mut writer = interface
            .endpoint::<Bulk, Out>(lib::EP_SLATE_OUT)?
            .writer(16384);
        writer.set_write_timeout(Duration::from_secs(2));
        let mut reader = interface.endpoint::<Bulk, In>(lib::EP_SLATE_IN)?.reader(4096);
        reader.set_read_timeout(Duration::from_millis(500));

        Ok(SlateDevice {
            _interface: interface,
            writer,
            reader: Some(reader),
            seq_tx: 0,
        })
    }

    pub fn send(&mut self, metadata: &impl Sendable, payload: &[u8]) -> anyhow::Result<()> {
        let hdr = Header::new(metadata, self.seq_tx, Some(payload.len() as u32));
        self.seq_tx = hdr.seq;
        self.writer.write_all_vectored(&mut [
            IoSlice::new(hdr.to_bytes()),
            IoSlice::new(metadata.to_bytes()),
            IoSlice::new(payload),
        ])?;
        self.writer.flush()?;
        Ok(())
    }
}

pub struct Slot<T> {
    value: Mutex<Option<T>>,
    cv: Condvar,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            value: Mutex::new(None),
            cv: Condvar::new(),
        }
    }
}

impl<T> Slot<T> {
    pub fn put(&self, v: T) {
        *self.value.lock().unwrap() = Some(v);
        self.cv.notify_one();
    }

    pub fn take_timeout(&self, d: Duration) -> Option<T> {
        let guard = self.value.lock().unwrap();
        let (mut guard, _) = self.cv.wait_timeout_while(guard, d, |v| v.is_none()).unwrap();
        guard.take()
    }
}

pub struct Link {
    pub frames: Arc<Slot<Vec<u8>>>,
    pub pixel_format: Arc<AtomicU8>,
    pub sent: Arc<AtomicU32>,
}

fn read_touches(
    mut reader: EndpointRead<Bulk>,
    touches: Sender<TouchInput>,
    alive: Arc<AtomicBool>,
    pixel_format: Arc<AtomicU8>,
) {
    let mut parser = Parser::new();
    let mut buf = [0u8; 512];
    while alive.load(Ordering::Relaxed) {
        match reader.read(&mut buf) {
            Ok(0) => {}
            Ok(n) => {
                for msg in parser.feed(&buf[..n]) {
                    match msg.metadata {
                        Metadata::TouchInput(t) => {
                            if touches.send(t).is_err() {
                                return;
                            }
                        }
                        Metadata::Config(c) => {
                            if pixel_format.swap(c.pixel_format, Ordering::Relaxed) != c.pixel_format {
                                eprintln!(
                                    "usb: device is {}x{}, pixel format {}, last reset: {}",
                                    c.width,
                                    c.height,
                                    c.pixel_format,
                                    lib::protocol::reset_reason_name(c.reset_reason)
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            Err(e) if e.kind() == ErrorKind::TimedOut => {}
            Err(e) => {
                eprintln!("usb: read failed: {e}");
                break;
            }
        }
    }
    alive.store(false, Ordering::Relaxed);
}

fn serve(
    mut dev: SlateDevice,
    frames: &Slot<Vec<u8>>,
    last: &mut Option<Vec<u8>>,
    sent: &AtomicU32,
    touches: &Sender<TouchInput>,
    pixel_format: &Arc<AtomicU8>,
) {
    let alive = Arc::new(AtomicBool::new(true));
    let reader = dev.reader.take().expect("reader");
    let reader_alive = alive.clone();
    let touches = touches.clone();
    let pf = pixel_format.clone();
    let reader = std::thread::Builder::new()
        .name("usb-rx".into())
        .spawn(move || read_touches(reader, touches, reader_alive, pf))
        .expect("spawn usb-rx");
    let mut sent_at: Option<Instant> = None;
    while alive.load(Ordering::Relaxed) {
        match frames.take_timeout(Duration::from_millis(250)) {
            Some(jpeg) => *last = Some(jpeg),
            None if sent_at.is_none_or(|t| t.elapsed() >= KEEPALIVE) => {}
            None => continue,
        }
        let Some(jpeg) = last.as_deref() else {
            continue;
        };
        let t = Instant::now();
        if let Err(e) = dev.send(&Frame { flags: 0 }, jpeg) {
            eprintln!("usb: send failed after {:?}: {e}", t.elapsed());
            break;
        }
        if t.elapsed() > SLOW_SEND {
            eprintln!("usb: sending one frame took {:?}", t.elapsed());
        }
        sent_at = Some(Instant::now());
        sent.fetch_add(1, Ordering::Relaxed);
    }
    alive.store(false, Ordering::Relaxed);
    let _ = reader.join();
}

pub fn spawn(touches: Sender<TouchInput>) -> Link {
    let frames: Arc<Slot<Vec<u8>>> = Arc::default();
    let pixel_format = Arc::new(AtomicU8::new(0));
    let sent = Arc::new(AtomicU32::new(0));
    let link = Link {
        frames: frames.clone(),
        pixel_format: pixel_format.clone(),
        sent: sent.clone(),
    };
    std::thread::Builder::new()
        .name("usb".into())
        .spawn(move || {
            let mut announced = false;
            let mut last = None;
            loop {
                match SlateDevice::new() {
                    Ok(dev) => {
                        eprintln!("usb: slate connected");
                        announced = false;
                        serve(dev, &frames, &mut last, &sent, &touches, &pixel_format);
                        pixel_format.store(0, Ordering::Relaxed);
                        eprintln!("usb: slate disconnected");
                    }
                    Err(e) => {
                        if !announced {
                            eprintln!("usb: waiting for slate ({e})");
                            announced = true;
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
            }
        })
        .expect("spawn usb");
    link
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_keeps_only_the_latest() {
        let s: Slot<u32> = Slot::default();
        s.put(1);
        s.put(2);
        assert_eq!(s.take_timeout(Duration::from_millis(10)), Some(2));
        assert_eq!(s.take_timeout(Duration::from_millis(10)), None);
    }

    #[test]
    fn slot_wakes_a_waiter() {
        let s: Arc<Slot<u32>> = Arc::default();
        let s2 = s.clone();
        let t = std::thread::spawn(move || s2.take_timeout(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(50));
        s.put(7);
        assert_eq!(t.join().unwrap(), Some(7));
    }
}
