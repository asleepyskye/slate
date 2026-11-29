use esp_idf_svc::sys::{
    EspError, esp, rs_tusb_conf, tinyusb_driver_install, tud_vendor_n_mounted, tud_vendor_n_read,
    tud_vendor_n_write, tud_vendor_n_write_flush,
};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver as ChanRx, RecvTimeoutError, SyncSender};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use lib::protocol::{Header, Metadata, MsgKind, Sendable};

const VENDOR_ITF: u8 = 0;
const READ_CHUNK: usize = 512;
const WAIT_FOR_BUFFER: Duration = Duration::from_millis(500);

static RX_READY: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

enum ReceiverState {
    Header {
        rxd: usize,
    },
    Metadata {
        hdr: Header,
        rxd: usize,
    },
    Payload {
        hdr: Header,
        mda: Metadata,
        rxd: usize,
        target: Option<usize>,
    },
}

const fn hmd_buffer_size() -> usize {
    if Header::LEN > MsgKind::max_metadata_len() {
        return Header::LEN;
    }
    return MsgKind::max_metadata_len();
}

pub enum Event {
    FrameReady { buf: usize, len: usize, seq: u32 },
}

pub struct Receiver {
    state: ReceiverState,
    hmd_buffer: [u8; hmd_buffer_size()],
    buffers: [*mut u8; 2],
    buffer_cap: usize,
    free: ChanRx<usize>,
    free_tx: SyncSender<usize>,
    last_seq: u32,
    tx: SyncSender<Event>,
}

static TX_LAST_SEQ: AtomicU32 = AtomicU32::new(0);
pub fn send(evt: &impl Sendable) -> Result<(), EspError> {
    if !unsafe { tud_vendor_n_mounted(VENDOR_ITF) } {
        return Ok(());
    }

    let last_seq = TX_LAST_SEQ.fetch_add(1, Ordering::Relaxed);
    let hdr = Header::new(evt, last_seq, None);

    let mut buffer: Vec<u8> = Vec::from(hdr.to_bytes());
    buffer.extend_from_slice(evt.to_bytes());

    let mut off = 0;
    let mut stalls = 0;
    while off < buffer.len() {
        let n = unsafe {
            tud_vendor_n_write(
                VENDOR_ITF,
                buffer[off..].as_ptr() as *const c_void,
                (buffer.len() - off) as u32,
            )
        } as usize;
        unsafe { tud_vendor_n_write_flush(VENDOR_ITF) };
        off += n;
        if n == 0 {
            stalls += 1;
            if stalls > 50 {
                log::warn!("usb tx stalled, dropped {} bytes", buffer.len() - off);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    Ok(())
}

impl Receiver {
    pub fn new(
        buffers: [*mut u8; 2],
        buffer_cap: usize,
        free: ChanRx<usize>,
        free_tx: SyncSender<usize>,
        tx: SyncSender<Event>,
    ) -> Result<Receiver, EspError> {
        Ok(Receiver {
            state: ReceiverState::Header { rxd: 0 },
            hmd_buffer: [0; hmd_buffer_size()],
            buffers,
            buffer_cap,
            free,
            free_tx,
            last_seq: 0,
            tx,
        })
    }

    fn take_buffer(&self, kind: MsgKind, size: usize) -> Option<usize> {
        if kind != MsgKind::Frame {
            if size > 0 {
                log::warn!("dropping {size} byte {kind:?} payload (unsupported)");
            }
            return None;
        }
        if size > self.buffer_cap {
            log::warn!("frame of {size} bytes doesn't fit {}", self.buffer_cap);
            return None;
        }
        match self.free.recv_timeout(WAIT_FOR_BUFFER) {
            Ok(i) => Some(i),
            Err(RecvTimeoutError::Timeout) => {
                log::warn!("no free decode buffer, dropping frame");
                None
            }
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    fn handle_data(&mut self, mut data: &[u8]) {
        loop {
            match &mut self.state {
                ReceiverState::Header { rxd } => {
                    let i = data.len().min(Header::LEN - *rxd);
                    self.hmd_buffer[*rxd..*rxd + i].copy_from_slice(&data[..i]);
                    *rxd += i;
                    data = &data[i..];
                    if *rxd < Header::LEN {
                        return;
                    }
                    match Header::parse(&self.hmd_buffer[..Header::LEN]) {
                        Some(h) => self.state = ReceiverState::Metadata { hdr: h, rxd: 0 },
                        None => {
                            self.hmd_buffer.copy_within(1..Header::LEN, 0);
                            *rxd = Header::LEN - 1;
                        }
                    }
                }
                ReceiverState::Metadata { hdr, rxd } => {
                    let hdr = *hdr;
                    let Some(kind) = MsgKind::from_u8(hdr.kind) else {
                        self.state = ReceiverState::Header { rxd: 0 };
                        continue;
                    };
                    let m_len = kind.metadata_len();
                    let i = data.len().min(m_len - *rxd);
                    self.hmd_buffer[*rxd..*rxd + i].copy_from_slice(&data[..i]);
                    *rxd += i;
                    data = &data[i..];
                    if *rxd < m_len {
                        return;
                    }
                    let Some(mda) = Metadata::parse(kind, &self.hmd_buffer[..m_len]) else {
                        log::warn!("bad {kind:?} metadata");
                        self.state = ReceiverState::Header { rxd: 0 };
                        continue;
                    };
                    let size = hdr.body_len as usize - m_len;
                    let target = self.take_buffer(kind, size);
                    self.state = ReceiverState::Payload {
                        hdr,
                        mda,
                        rxd: 0,
                        target,
                    };
                }
                ReceiverState::Payload {
                    hdr,
                    mda,
                    rxd,
                    target,
                } => {
                    let kind = MsgKind::from_u8(hdr.kind).unwrap();
                    let payload_size = hdr.body_len as usize - kind.metadata_len();
                    let i = data.len().min(payload_size - *rxd);
                    if let Some(t) = *target {
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                data.as_ptr(),
                                self.buffers[t].add(*rxd),
                                i,
                            );
                        }
                    }
                    *rxd += i;
                    data = &data[i..];
                    if *rxd < payload_size {
                        return;
                    }
                    let seq = hdr.seq;
                    if seq != self.last_seq.wrapping_add(1) {
                        log::warn!("jumped seq: {} to {}", self.last_seq, seq);
                    }
                    self.last_seq = seq;
                    if let (Some(buf), Metadata::Frame(_)) = (*target, *mda) {
                        let evt = Event::FrameReady {
                            buf,
                            len: payload_size,
                            seq,
                        };
                        if self.tx.try_send(evt).is_err() {
                            log::warn!("event channel full!");
                            let _ = self.free_tx.try_send(buf);
                        }
                    }
                    self.state = ReceiverState::Header { rxd: 0 };
                }
            }
        }
    }

    pub fn run(&mut self) -> Result<(), EspError> {
        unsafe {
            let tusb_cfg = rs_tusb_conf();
            esp!(tinyusb_driver_install(&tusb_cfg))?;
        }

        let mut scratch = [0u8; READ_CHUNK];
        let (lock, cvar) = &RX_READY;
        loop {
            {
                let ready = lock.lock().unwrap();
                let (mut ready, _) = cvar
                    .wait_timeout_while(ready, Duration::from_millis(20), |r| !*r)
                    .unwrap();
                *ready = false;
            }
            loop {
                let n = unsafe {
                    tud_vendor_n_read(
                        VENDOR_ITF,
                        scratch.as_mut_ptr() as *mut c_void,
                        scratch.len() as u32,
                    )
                } as usize;
                if n == 0 {
                    break;
                }
                self.handle_data(&scratch[..n]);
            }
        }
    }
}

unsafe impl Send for Receiver {}

#[unsafe(no_mangle)]
pub extern "C" fn tud_vendor_rx_cb(itf: u8, _buffer: *const u8, _bufsize: u16) {
    if itf != VENDOR_ITF {
        return;
    }
    let (lock, cvar) = &RX_READY;
    if let Ok(mut ready) = lock.lock() {
        *ready = true;
        cvar.notify_one();
    }
}
