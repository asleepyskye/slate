use lib::protocol::{Header, Metadata, Sendable};
use nusb::{Interface, list_devices, MaybeFuture};
use nusb::io::{EndpointRead, EndpointWrite};
use nusb::transfer::{Bulk, In, Out, ControlOut, ControlType, Recipient};
use std::io::{Error, ErrorKind, IoSlice, Read, Write};
use std::time::Duration;

pub struct SlateDevice {
    interface: Interface,
    writer:  EndpointWrite<Bulk>,
    reader: EndpointRead<Bulk>,
    seq_tx: u32,
    seq_rx: u32,
}
impl SlateDevice {
    pub fn new() -> anyhow::Result<SlateDevice> {
        let device = list_devices().wait()?
            .find(|dev| dev.vendor_id() == lib::VENDOR_ID && dev.product_id() == lib::PRODUCT_ID)
            .ok_or(Error::new(ErrorKind::NotFound, "device not found"))?;

        let device = device.open().wait()?;

        let interface = device.claim_interface(0).wait()?;
        let writer = interface.endpoint::<Bulk, Out>(lib::VENDOR_ITF_SLATE_RX)?.writer(4096);
        let reader = interface.endpoint::<Bulk, In>(lib::VENDOR_ITF_SLATE_TX)?.reader(4096);

        return Ok(SlateDevice{
            interface,
            writer,
            reader,
            seq_tx: 0,
            seq_rx: 0,
        })
    }

    pub fn send(&mut self, metadata: &impl Sendable, payload: &[u8]) -> anyhow::Result<()> {
        let hdr = Header::new(metadata, self.seq_tx, Some(payload.len() as u32));
        self.seq_tx = self.seq_tx.wrapping_add(1);
        self.writer.write_all_vectored(&mut [
            IoSlice::new(hdr.to_bytes()),
            IoSlice::new(metadata.to_bytes()),
            IoSlice::new(payload)
        ])?;
        Ok(())
    }
}
