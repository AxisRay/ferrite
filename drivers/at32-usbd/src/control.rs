//! Endpoint 0: the standard and HID class requests, as a state machine with no registers in it (the device layer
//! moves the packets). Enough for enumeration on Linux, macOS and Windows and for HidLibrary / hidapi: the
//! descriptors, SET_ADDRESS, SET/GET_CONFIGURATION, GET_STATUS, SET_IDLE, SET_PROTOCOL, and SET_REPORT through
//! EP0 (a host without the interrupt OUT path uses it). Anything else stalls.

use crate::desc;
use crate::frame::REPORT_LEN;

pub const MAX_PACKET: usize = 64;

/// A decoded SETUP packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setup {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

impl Setup {
    pub fn parse(b: &[u8; 8]) -> Self {
        Self {
            request_type: b[0],
            request: b[1],
            value: u16::from_le_bytes([b[2], b[3]]),
            index: u16::from_le_bytes([b[4], b[5]]),
            length: u16::from_le_bytes([b[6], b[7]]),
        }
    }
    fn is_in(&self) -> bool {
        self.request_type & 0x80 != 0
    }
}

/// What endpoint 0 does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Load this IN packet (data stage) and send it; the status OUT may come any time after.
    In(Chunk),
    /// Send a zero-length IN packet (the status stage of a request without data or with OUT data).
    StatusIn,
    /// Receive OUT data (SET_REPORT's data stage).
    ReceiveOut,
    /// Wait for the host (the status OUT of a read, or the next SETUP).
    Wait,
    /// Stall both directions until the next SETUP.
    Stall,
}

/// One IN packet: `len` bytes from `Control::chunk`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk {
    pub len: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Src {
    Static(&'static [u8]),
    Serial,
    Scratch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// Sending `src[off..len]`; `zlp`: end with a zero-length packet (a multiple of 64 shorter than asked for).
    DataIn { src: Src, off: u16, len: u16, zlp: bool },
    /// SET_REPORT data coming: bytes so far.
    DataOut { got: u16, want: u16 },
    /// Our status ZLP is out; on its completion apply `address` (SET_ADDRESS).
    StatusIn,
}

/// GET_DESCRIPTOR, GET_CONFIGURATION, ... (USB 2.0 chapter 9).
const GET_STATUS: u8 = 0x00;
const CLEAR_FEATURE: u8 = 0x01;
const SET_FEATURE: u8 = 0x03;
const SET_ADDRESS: u8 = 0x05;
const GET_DESCRIPTOR: u8 = 0x06;
const GET_CONFIGURATION: u8 = 0x08;
const SET_CONFIGURATION: u8 = 0x09;
const GET_INTERFACE: u8 = 0x0A;
const SET_INTERFACE: u8 = 0x0B;
/// HID class requests.
const HID_GET_REPORT: u8 = 0x01;
const HID_GET_IDLE: u8 = 0x02;
const HID_GET_PROTOCOL: u8 = 0x03;
const HID_SET_REPORT: u8 = 0x09;
const HID_SET_IDLE: u8 = 0x0A;
const HID_SET_PROTOCOL: u8 = 0x0B;

/// What the device layer must do to the hardware after a request (besides endpoint 0 itself).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Effects {
    /// Program this device address (after the status stage).
    pub address: Option<u8>,
    /// The configuration changed to this (1: set up EP1; 0: EP1 off).
    pub configured: Option<u8>,
    /// EP1 IN or OUT halt changed: (endpoint address, halted).
    pub halt: Option<(u8, bool)>,
}

pub struct Control {
    stage: Stage,
    pending_address: Option<u8>,
    config: u8,
    idle: u8,
    protocol: u8,
    halted_in: bool,
    halted_out: bool,
    serial: [u8; desc::SERIAL_LEN],
    scratch: [u8; 2],
    report: [u8; REPORT_LEN],
    report_ready: bool,
}

impl Control {
    pub fn new(serial: [u8; desc::SERIAL_LEN]) -> Self {
        Self {
            stage: Stage::Idle,
            pending_address: None,
            config: 0,
            idle: 0,
            protocol: 1,
            halted_in: false,
            halted_out: false,
            serial,
            scratch: [0; 2],
            report: [0; REPORT_LEN],
            report_ready: false,
        }
    }

    /// A bus reset: unconfigured, address 0.
    pub fn reset(&mut self) {
        let serial = self.serial;
        *self = Self::new(serial);
    }

    pub fn configured(&self) -> bool {
        self.config != 0
    }

    /// A report the host sent through SET_REPORT (once).
    pub fn take_report(&mut self) -> Option<[u8; REPORT_LEN]> {
        core::mem::take(&mut self.report_ready).then_some(self.report)
    }

    /// The bytes of the IN packet [`Action::In`] asked for.
    pub fn chunk(&self) -> &[u8] {
        match self.stage {
            Stage::DataIn { src, off, len, .. } => {
                let all = self.src(src);
                let end = (off as usize + MAX_PACKET).min(len as usize);
                &all[off as usize..end]
            }
            _ => &[],
        }
    }

    fn src(&self, s: Src) -> &[u8] {
        match s {
            Src::Static(b) => b,
            Src::Serial => &self.serial,
            Src::Scratch => &self.scratch,
        }
    }

    /// A SETUP packet arrived (always accepted: it ends whatever was going on).
    pub fn setup(&mut self, raw: &[u8; 8], fx: &mut Effects) -> Action {
        let s = Setup::parse(raw);
        self.stage = Stage::Idle;
        self.pending_address = None;
        match (s.request_type & 0x60, s.request) {
            (0x00, _) => self.standard(s, fx),
            (0x20, _) => self.class(s),
            _ => Action::Stall,
        }
    }

    fn standard(&mut self, s: Setup, fx: &mut Effects) -> Action {
        let recipient = s.request_type & 0x1F;
        match (s.is_in(), s.request) {
            (true, GET_DESCRIPTOR) => self.descriptor(s),
            (true, GET_CONFIGURATION) => self.send_scratch(&[self.config], s.length),
            (true, GET_INTERFACE) if self.config != 0 => self.send_scratch(&[0], s.length),
            (true, GET_STATUS) => {
                let v: u16 = match (recipient, s.index as u8) {
                    (0, _) => 1, // self-powered (CONFIG's 0xC0), no remote wake-up
                    (1, _) => 0,
                    (2, 0x81) => self.halted_in as u16,
                    (2, 0x01) => self.halted_out as u16,
                    (2, 0x00 | 0x80) => 0,
                    _ => return Action::Stall,
                };
                self.send_scratch(&v.to_le_bytes(), s.length)
            }
            (false, SET_ADDRESS) if s.value < 128 => {
                self.pending_address = Some(s.value as u8);
                self.status_in()
            }
            (false, SET_CONFIGURATION) if s.value <= 1 => {
                self.config = s.value as u8;
                self.halted_in = false;
                self.halted_out = false;
                fx.configured = Some(self.config);
                self.status_in()
            }
            (false, SET_INTERFACE) if self.config != 0 && s.value == 0 && s.index == 0 => self.status_in(),
            (false, CLEAR_FEATURE | SET_FEATURE) if recipient == 2 && s.value == 0 => {
                let halt = s.request == SET_FEATURE;
                match s.index as u8 {
                    0x81 => self.halted_in = halt,
                    0x01 => self.halted_out = halt,
                    0x00 | 0x80 => return self.status_in(),
                    _ => return Action::Stall,
                }
                fx.halt = Some((s.index as u8, halt));
                self.status_in()
            }
            // Remote wake-up isn't offered (CONFIG says so): device features stall.
            _ => Action::Stall,
        }
    }

    fn class(&mut self, s: Setup) -> Action {
        if s.request_type & 0x1F != 1 || s.index != 0 {
            return Action::Stall;
        }
        match (s.is_in(), s.request) {
            (false, HID_SET_IDLE) => {
                self.idle = (s.value >> 8) as u8;
                self.status_in()
            }
            (false, HID_SET_PROTOCOL) => {
                self.protocol = s.value as u8;
                self.status_in()
            }
            (true, HID_GET_IDLE) => self.send_scratch(&[self.idle], s.length),
            (true, HID_GET_PROTOCOL) => self.send_scratch(&[self.protocol], s.length),
            // Output report 0xF0 (type 2) through EP0: 64 bytes with the ID.
            (false, HID_SET_REPORT) if s.value == 0x02F0 && s.length as usize == REPORT_LEN => {
                self.stage = Stage::DataOut { got: 0, want: s.length };
                Action::ReceiveOut
            }
            // GET_REPORT has nothing to give (replies come on EP1 IN): stall, as Artery's demo does for 0xF0.
            (true, HID_GET_REPORT) => Action::Stall,
            _ => Action::Stall,
        }
    }

    fn descriptor(&mut self, s: Setup) -> Action {
        let (ty, idx) = ((s.value >> 8) as u8, s.value as u8);
        let src = match (ty, idx) {
            (1, 0) => Src::Static(&desc::DEVICE),
            (2, 0) => Src::Static(&desc::CONFIG),
            (3, 0) => Src::Static(&desc::LANG),
            (3, 1) => Src::Static(&desc::MANUFACTURER),
            (3, 2) => Src::Static(&desc::PRODUCT),
            (3, 3) => Src::Serial,
            (0x21, 0) => Src::Static(&desc::CONFIG[desc::HID_OFFSET..desc::HID_OFFSET + 9]),
            (0x22, 0) => Src::Static(&desc::REPORT),
            _ => return Action::Stall,
        };
        self.send(src, s.length)
    }

    fn send_scratch(&mut self, b: &[u8], asked: u16) -> Action {
        self.scratch = [0; 2];
        self.scratch[..b.len()].copy_from_slice(b);
        // `src` for Scratch is the whole 2-byte array: cut to what was put there.
        let len = (b.len() as u16).min(asked);
        self.stage = Stage::DataIn { src: Src::Scratch, off: 0, len, zlp: false };
        self.first_in()
    }

    fn send(&mut self, src: Src, asked: u16) -> Action {
        let total = self.src(src).len() as u16;
        let len = total.min(asked);
        let zlp = len < asked && len.is_multiple_of(MAX_PACKET as u16);
        self.stage = Stage::DataIn { src, off: 0, len, zlp };
        self.first_in()
    }

    fn first_in(&mut self) -> Action {
        match self.stage {
            Stage::DataIn { off, len, .. } => Action::In(Chunk { len: (len - off).min(MAX_PACKET as u16) as u8 }),
            _ => Action::Wait,
        }
    }

    fn status_in(&mut self) -> Action {
        self.stage = Stage::StatusIn;
        Action::StatusIn
    }

    /// The IN packet we loaded went out (the host acknowledged it).
    pub fn in_done(&mut self, fx: &mut Effects) -> Action {
        match self.stage {
            Stage::DataIn { src, off, len, zlp } => {
                let sent = (len - off).min(MAX_PACKET as u16);
                let off = off + sent;
                if off < len {
                    self.stage = Stage::DataIn { src, off, len, zlp };
                    Action::In(Chunk { len: (len - off).min(MAX_PACKET as u16) as u8 })
                } else if zlp {
                    self.stage = Stage::DataIn { src, off, len, zlp: false };
                    Action::In(Chunk { len: 0 })
                } else {
                    // The last packet: the host's status OUT comes next.
                    self.stage = Stage::DataIn { src, off, len, zlp: false };
                    Action::Wait
                }
            }
            Stage::StatusIn => {
                fx.address = self.pending_address.take();
                self.stage = Stage::Idle;
                Action::Wait
            }
            _ => Action::Wait,
        }
    }

    /// An OUT packet (not a SETUP): SET_REPORT data, or the status OUT that ends a read.
    pub fn out(&mut self, data: &[u8]) -> Action {
        match self.stage {
            Stage::DataOut { got, want } => {
                let n = data.len().min((want - got) as usize);
                self.report[got as usize..got as usize + n].copy_from_slice(&data[..n]);
                let got = got + n as u16;
                if got >= want || data.len() < MAX_PACKET {
                    self.report_ready = got == want;
                    self.status_in()
                } else {
                    self.stage = Stage::DataOut { got, want };
                    Action::ReceiveOut
                }
            }
            _ => {
                self.stage = Stage::Idle;
                Action::Wait
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctl() -> Control {
        Control::new(desc::serial([1, 2, 3]))
    }

    fn get(c: &mut Control, ty: u8, idx: u8, len: u16) -> Vec<u8> {
        let mut fx = Effects::default();
        let raw = [0x80, GET_DESCRIPTOR, idx, ty, 0, 0, len as u8, (len >> 8) as u8];
        let mut a = c.setup(&raw, &mut fx);
        let mut out = Vec::new();
        let mut packets = 0;
        while let Action::In(ch) = a {
            assert_eq!(c.chunk().len(), ch.len as usize);
            out.extend_from_slice(c.chunk());
            packets += 1;
            a = c.in_done(&mut fx);
        }
        assert_eq!(a, Action::Wait);
        assert!(packets >= 1);
        assert_eq!(c.out(&[]), Action::Wait);
        out
    }

    #[test]
    fn descriptors() {
        let mut c = ctl();
        assert_eq!(get(&mut c, 1, 0, 64), desc::DEVICE);
        assert_eq!(get(&mut c, 1, 0, 8), &desc::DEVICE[..8]);
        assert_eq!(get(&mut c, 2, 0, 9), &desc::CONFIG[..9]);
        assert_eq!(get(&mut c, 2, 0, 0xFF), desc::CONFIG);
        assert_eq!(get(&mut c, 0x22, 0, 0x1FF), desc::REPORT);
        assert_eq!(get(&mut c, 0x21, 0, 9)[1], 0x21);
        assert_eq!(get(&mut c, 3, 3, 255), desc::serial([1, 2, 3]));
        let mut fx = Effects::default();
        assert_eq!(c.setup(&[0x80, 6, 0xEE, 3, 0, 0, 0x12, 0], &mut fx), Action::Stall);
    }

    #[test]
    fn exact_multiple_of_64_ends_with_a_zlp() {
        static B128: [u8; 128] = [7; 128];
        let mut c = ctl();
        let mut fx = Effects::default();
        c.setup(&[0x80, 6, 0, 1, 0, 0, 0, 1], &mut fx);
        c.stage = Stage::Idle;
        assert_eq!(c.send(Src::Static(&B128), 256), Action::In(Chunk { len: 64 }));
        assert_eq!(c.in_done(&mut fx), Action::In(Chunk { len: 64 }));
        assert_eq!(c.in_done(&mut fx), Action::In(Chunk { len: 0 }));
        assert_eq!(c.in_done(&mut fx), Action::Wait);
        // Asked for exactly 128: no ZLP.
        assert_eq!(c.send(Src::Static(&B128), 128), Action::In(Chunk { len: 64 }));
        assert_eq!(c.in_done(&mut fx), Action::In(Chunk { len: 64 }));
        assert_eq!(c.in_done(&mut fx), Action::Wait);
    }

    #[test]
    fn address_after_the_status_stage() {
        let mut c = ctl();
        let mut fx = Effects::default();
        assert_eq!(c.setup(&[0x00, SET_ADDRESS, 9, 0, 0, 0, 0, 0], &mut fx), Action::StatusIn);
        assert_eq!(fx.address, None);
        c.in_done(&mut fx);
        assert_eq!(fx.address, Some(9));
    }

    #[test]
    fn configuration_and_status() {
        let mut c = ctl();
        let mut fx = Effects::default();
        assert_eq!(c.setup(&[0x00, SET_CONFIGURATION, 1, 0, 0, 0, 0, 0], &mut fx), Action::StatusIn);
        assert_eq!(fx.configured, Some(1));
        assert!(c.configured());
        assert_eq!(c.setup(&[0x80, GET_CONFIGURATION, 0, 0, 0, 0, 1, 0], &mut fx), Action::In(Chunk { len: 1 }));
        assert_eq!(c.chunk(), &[1]);
        assert_eq!(c.setup(&[0x80, GET_STATUS, 0, 0, 0, 0, 2, 0], &mut fx), Action::In(Chunk { len: 2 }));
        assert_eq!(c.chunk(), &[1, 0]);
        assert_eq!(c.setup(&[0x02, SET_FEATURE, 0, 0, 0x81, 0, 0, 0], &mut fx), Action::StatusIn);
        assert_eq!(fx.halt, Some((0x81, true)));
        c.setup(&[0x82, GET_STATUS, 0, 0, 0x81, 0, 2, 0], &mut fx);
        assert_eq!(c.chunk(), &[1, 0]);
        assert_eq!(c.setup(&[0x00, SET_CONFIGURATION, 2, 0, 0, 0, 0, 0], &mut fx), Action::Stall);
        assert_eq!(c.setup(&[0x00, SET_FEATURE, 1, 0, 0, 0, 0, 0], &mut fx), Action::Stall);
    }

    #[test]
    fn hid_requests() {
        let mut c = ctl();
        let mut fx = Effects::default();
        assert_eq!(c.setup(&[0x21, HID_SET_IDLE, 0, 0, 0, 0, 0, 0], &mut fx), Action::StatusIn);
        assert_eq!(c.setup(&[0xA1, HID_GET_REPORT, 0xF0, 1, 0, 0, 64, 0], &mut fx), Action::Stall);
        // SET_REPORT 0xF0 output, 64 bytes in one packet.
        assert_eq!(c.setup(&[0x21, HID_SET_REPORT, 0xF0, 2, 0, 0, 64, 0], &mut fx), Action::ReceiveOut);
        let mut r = [0u8; 64];
        r[0] = 0xF0;
        r[1] = 5;
        assert_eq!(c.out(&r), Action::StatusIn);
        assert_eq!(c.take_report(), Some(r));
        assert_eq!(c.take_report(), None);
        // Other reports stall.
        assert_eq!(c.setup(&[0x21, HID_SET_REPORT, 0x02, 2, 0, 0, 64, 0], &mut fx), Action::Stall);
    }
}
