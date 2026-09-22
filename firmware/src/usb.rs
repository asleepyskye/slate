use esp_idf_svc::sys::{
    EspError, esp, rs_tusb_conf, tinyusb_driver_install, tud_vendor_n_mounted, tud_vendor_n_read,
    tud_vendor_n_write, tud_vendor_n_write_flush,
};
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};

use lib::protocol::{Frame, Header, Metadata, MsgKind, Sendable, TouchInput};

static USB_TX: OnceLock<SyncSender<Box<[u8]>>> = OnceLock::new();

// todo: probably move this to shim?
const VENDOR_ITF: u8 = 0;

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
    },
}

const fn hmd_buffer_size() -> usize {
    if Header::LEN > MsgKind::max_metadata_len() {
        return Header::LEN;
    }
    return MsgKind::max_metadata_len();
}

pub enum Event {
    FrameReady {
        len: usize,
        seq: u32,
        meta: Metadata,
    },
}

pub struct Receiver {
    state: ReceiverState,
    hmd_buffer: [u8; hmd_buffer_size()], // shared between header and metadata
    frame: *mut u8,
    last_seq: u32,
    tx: SyncSender<Event>,
}

static TX_LAST_SEQ: AtomicU32 = AtomicU32::new(0);
pub fn send(evt: &impl Sendable) -> Result<(), EspError> {
    if !unsafe { tud_vendor_n_mounted(VENDOR_ITF) } {
        log::warn!("vendor not mounted, skipping send");
        return Ok(());
    }

    let last_seq = TX_LAST_SEQ.load(Ordering::Relaxed);
    let hdr = Header::new(evt, last_seq, None);
    let tot = hdr.body_len + Header::LEN as u32;

    // todo: there's prob a better way to do this
    let mut buffer: Vec<u8> = Vec::from(hdr.to_bytes());
    buffer.extend_from_slice(evt.to_bytes());

    unsafe {
        _ = tud_vendor_n_write(VENDOR_ITF, buffer.as_ptr() as *const c_void, tot);
        tud_vendor_n_write_flush(VENDOR_ITF);
    }
    Ok(())
}

impl Receiver {
    pub fn new(decoder_buffer: *mut u8, tx: SyncSender<Event>) -> Result<Receiver, EspError> {
        Ok(Receiver {
            state: ReceiverState::Header { rxd: 0 },
            hmd_buffer: [0; hmd_buffer_size()],
            frame: decoder_buffer,
            last_seq: 0,
            tx,
        })
    }

    // luckily we don't need to handle any errors here!
    // cause if there are errors, we. really. fucked up.
    // ...yeah i think i have a problem with state machines
    fn handle_data(&mut self, mut data: &[u8]) {
        loop {
            match &mut self.state {
                ReceiverState::Header { rxd } => {
                    let i = data.len().min(Header::LEN - *rxd);
                    self.hmd_buffer[*rxd..*rxd + i].copy_from_slice(&data[..i]);
                    *rxd += i;
                    data = &data[i..];
                    if *rxd == Header::LEN {
                        if let Some(h) = Header::parse(&self.hmd_buffer[0..Header::LEN]) {
                            self.state = ReceiverState::Metadata { hdr: h, rxd: 0 };
                            continue;
                        } else {
                            // todo: reset and try to resync
                            *rxd = 0;
                            return;
                        }
                    } else {
                        return;
                    }
                }
                ReceiverState::Metadata { hdr, rxd } => {
                    let p_len = MsgKind::from_u8(hdr.kind).unwrap().metadata_len();
                    let i = data.len().min(p_len - *rxd);
                    self.hmd_buffer[*rxd..*rxd + i].copy_from_slice(&data[..i]);
                    *rxd += i;
                    data = &data[i..];
                    if *rxd == p_len {
                        // todo: parse
                        self.state = ReceiverState::Payload {
                            hdr: *hdr,
                            mda: Metadata::Frame(Frame { flags: 0 }),
                            rxd: 0,
                        };
                        continue;
                    } else {
                        return;
                    }
                }
                ReceiverState::Payload { hdr, mda, rxd } => {
                    let m_len = MsgKind::from_u8(hdr.kind).unwrap().metadata_len();
                    let payload_size = hdr.body_len as usize - m_len;
                    let i = data.len().min(payload_size - *rxd);
                    unsafe {
                        std::ptr::copy_nonoverlapping(data.as_ptr(), self.frame.add(*rxd), i);
                    }
                    *rxd += i;
                    data = &data[i..];
                    if *rxd == payload_size {
                        let seq = hdr.seq;
                        if seq != self.last_seq.wrapping_add(1) {
                            log::warn!("jumped seq: {} to {}", self.last_seq, seq);
                        }
                        self.last_seq = seq;
                        if self
                            .tx
                            .try_send(Event::FrameReady {
                                len: payload_size,
                                seq: seq,
                                meta: *mda,
                            })
                            .is_err()
                        {
                            log::warn!("event channel full!");
                        }
                        self.state = ReceiverState::Header { rxd: 0 };
                    } else {
                        return;
                    }
                }
            }
        }
    }

    pub fn run(&mut self) -> Result<(), EspError> {
        let (utx, urx) = sync_channel::<Box<[u8]>>(8);
        let _ = USB_TX.set(utx);
        unsafe {
            let tusb_cfg = rs_tusb_conf();
            esp!(tinyusb_driver_install(&tusb_cfg))?;
        }

        // yeah this... is a mess
        for chunk in urx {
            self.handle_data(&*chunk);
        }
        Ok(())
    }
}

unsafe impl Send for Receiver {}

#[unsafe(no_mangle)]
pub extern "C" fn tud_vendor_rx_cb(itf: u8, buffer: *const u8, bufsize: u16) {
    if itf != VENDOR_ITF {
        return;
    }

    if !buffer.is_null() && bufsize > 0 {
        log::warn!("no usb buffer!");
        return;
    }

    unsafe {
        let mut scratch = [0u8; 512];
        loop {
            let n = tud_vendor_n_read(
                itf,
                scratch.as_mut_ptr() as *mut c_void,
                scratch.len() as u32,
            );
            if n == 0 {
                break;
            }

            if let Some(tx) = USB_TX.get() {
                if tx
                    .try_send(scratch[..n as usize].to_vec().into_boxed_slice())
                    .is_err()
                {
                    // this. shouldn't happen
                    // if it does, we have a problem
                    // todo: figure out how to handle that problem
                    log::warn!("usb data tx err!");
                }
            }
        }
    }
}
