//! The device: bus reset, endpoint 0 through [`Control`], and EP1's two 64-byte interrupt endpoints. Polled: call
//! [`Usbd::poll`] from the USB low-priority interrupt (IRQ 20, USB_LP / CAN1_RX0) or a loop. The registers go through
//! [`Regs`], so the host tests run the same code against a model of the block ([`tests`]).

use crate::control::{Action, Control, Effects};
use crate::desc;
use crate::frame::REPORT_LEN;
use crate::regs::*;

/// Register and packet-memory access (16-bit; offsets from [`USB_BASE`], packet addresses the block's own).
pub trait Regs {
    fn read(&self, off: u32) -> u16;
    fn write(&mut self, off: u32, v: u16);
    fn pma_read(&self, addr: u16) -> u16;
    fn pma_write(&mut self, addr: u16, v: u16);
}

/// What [`Usbd::poll`] saw, for the caller's log or screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Seen {
    pub resets: u32,
    pub setups: u32,
    pub reports_in: u32,
    pub reports_out: u32,
}

pub struct Usbd<R: Regs> {
    pub regs: R,
    ctl: Control,
    out: Option<[u8; REPORT_LEN]>,
    in_busy: bool,
    pub seen: Seen,
}

/// The interrupts the device takes: transfers and bus reset (stock also takes suspend, wake-up, errors and the
/// frame interrupts; nothing here needs them).
pub const CNTR_RUN: u16 = CNTR_CTRM | CNTR_RESETM;

impl<R: Regs> Usbd<R> {
    /// `uid`: the chip's unique ID ([`crate::at32::uid`]), for stock's serial number string.
    pub fn new(regs: R, uid: [u32; 3]) -> Self {
        Self { regs, ctl: Control::new(desc::serial(uid)), out: None, in_busy: false, seen: Seen::default() }
    }

    /// The block out of power-down and reset, interrupts on (stock's 0x0801CC90). The USB clock must run first.
    /// The host sees the device when the pull-up on D+ comes on with the block (see [`crate::at32`]).
    pub fn power_on(&mut self) {
        self.regs.write(CNTR, CNTR_FRES);
        // tSTARTUP (1 us) between leaving power-down and leaving reset: plenty at any clock.
        for _ in 0..200 {
            core::hint::spin_loop();
        }
        self.regs.write(CNTR, 0);
        self.regs.write(ISTR, 0);
        self.regs.write(CNTR, CNTR_RUN);
    }

    /// Reset and power down (the pull-up goes, the host sees a disconnect).
    pub fn power_off(&mut self) {
        self.regs.write(CNTR, CNTR_FRES);
        self.regs.write(ISTR, 0);
        self.regs.write(CNTR, CNTR_FRES | CNTR_PDWN);
        self.ctl.reset();
    }

    pub fn configured(&self) -> bool {
        self.ctl.configured()
    }

    /// Handles everything pending.
    pub fn poll(&mut self) {
        for _ in 0..64 {
            let istr = self.regs.read(ISTR);
            if istr & ISTR_RESET != 0 {
                self.regs.write(ISTR, !ISTR_RESET);
                self.bus_reset();
            } else if istr & ISTR_CTR != 0 {
                match (istr & ISTR_EP_ID) as u8 {
                    0 => self.ep0(),
                    1 => self.ep1(),
                    n => {
                        // Not ours: clear both flags so it can't hold the loop.
                        let e = self.regs.read(epr(n));
                        self.regs.write(epr(n), clear_ctr_rx(e) & !EP_CTR_TX);
                    }
                }
            } else {
                // Anything else stock would act on: clear and ignore.
                let other = istr & (ISTR_PMAOVR | ISTR_ERR | ISTR_WKUP | ISTR_SUSP | ISTR_SOF | ISTR_ESOF);
                if other != 0 {
                    self.regs.write(ISTR, !other);
                }
                return;
            }
        }
    }

    /// A report from the host (EP1 OUT or SET_REPORT), once. Taking it lets the next one in.
    pub fn take_report(&mut self) -> Option<[u8; REPORT_LEN]> {
        if let Some(r) = self.ctl.take_report() {
            return Some(r);
        }
        let r = self.out.take()?;
        if self.ctl.configured() {
            self.set_rx(1, Stat::Valid);
        }
        Some(r)
    }

    /// Queues a report on EP1 IN; false while the last one hasn't gone yet (or not configured).
    pub fn send_report(&mut self, r: &[u8; REPORT_LEN]) -> bool {
        if !self.ctl.configured() || self.in_busy {
            return false;
        }
        self.pma_put(EP1_TX, r);
        self.regs.pma_write(count_tx(1), REPORT_LEN as u16);
        self.set_tx(1, Stat::Valid);
        self.in_busy = true;
        self.seen.reports_in += 1;
        true
    }

    /// EP1 IN can take a report now.
    pub fn can_send(&self) -> bool {
        self.ctl.configured() && !self.in_busy
    }

    /// Moves reports between the device and a [`crate::console::Pipe`] ([`crate::Console`]): call after
    /// [`poll`](Self::poll).
    pub fn pump<const TX: usize, const RX: usize>(&mut self, con: &mut crate::console::Pipe<TX, RX>) {
        if con.can_take() {
            if let Some(r) = self.take_report() {
                con.on_report(&r);
            }
        }
        if self.can_send() {
            if let Some(r) = con.next_report() {
                self.send_report(&r);
            }
        }
    }

    fn bus_reset(&mut self) {
        self.seen.resets += 1;
        self.ctl.reset();
        self.out = None;
        self.in_busy = false;
        self.regs.write(BTABLE, BTABLE_ADDR);
        for (n, tx, rx) in [(0u8, EP0_TX, EP0_RX), (1, EP1_TX, EP1_RX)] {
            self.regs.pma_write(addr_tx(n), tx);
            self.regs.pma_write(count_tx(n), 0);
            self.regs.pma_write(addr_rx(n), rx);
            self.regs.pma_write(count_rx(n), count_rx_blocks(64));
        }
        // A bus reset clears every EPnR; EP0 is a control endpoint, ready for a SETUP.
        let e = self.regs.read(epr(0));
        self.regs.write(epr(0), with_type(e, TYPE_CONTROL, 0));
        self.set_rx(0, Stat::Valid);
        self.set_tx(0, Stat::Nak);
        self.ep1_off();
        self.regs.write(DADDR, DADDR_EF);
    }

    fn ep1_on(&mut self) {
        let e = self.regs.read(epr(1));
        self.regs.write(epr(1), with_type(e, TYPE_INTERRUPT, 1));
        let e = self.regs.read(epr(1));
        self.regs.write(epr(1), reset_dtogs(e));
        self.in_busy = false;
        self.set_tx(1, Stat::Nak);
        self.set_rx(1, if self.out.is_none() { Stat::Valid } else { Stat::Nak });
    }

    fn ep1_off(&mut self) {
        self.set_tx(1, Stat::Disabled);
        self.set_rx(1, Stat::Disabled);
        self.in_busy = false;
    }

    fn set_tx(&mut self, n: u8, s: Stat) {
        let e = self.regs.read(epr(n));
        self.regs.write(epr(n), with_stat_tx(e, s));
    }

    fn set_rx(&mut self, n: u8, s: Stat) {
        let e = self.regs.read(epr(n));
        self.regs.write(epr(n), with_stat_rx(e, s));
    }

    fn pma_put(&mut self, at: u16, b: &[u8]) {
        for (i, p) in b.chunks(2).enumerate() {
            let w = p[0] as u16 | (*p.get(1).unwrap_or(&0) as u16) << 8;
            self.regs.pma_write(at + 2 * i as u16, w);
        }
    }

    fn pma_get(&self, at: u16, b: &mut [u8]) {
        for i in 0..b.len().div_ceil(2) {
            let w = self.regs.pma_read(at + 2 * i as u16);
            b[2 * i] = w as u8;
            if 2 * i + 1 < b.len() {
                b[2 * i + 1] = (w >> 8) as u8;
            }
        }
    }

    fn ep0(&mut self) {
        let e = self.regs.read(epr(0));
        let mut fx = Effects::default();
        if e & EP_CTR_TX != 0 {
            self.regs.write(epr(0), clear_ctr_tx(e));
            let a = self.ctl.in_done(&mut fx);
            self.effects(fx);
            self.ep0_do(a);
            return;
        }
        if e & EP_CTR_RX != 0 {
            let n = (self.regs.pma_read(count_rx(0)) & 0x3FF).min(64) as usize;
            let mut buf = [0u8; 64];
            self.pma_get(EP0_RX, &mut buf[..n]);
            self.regs.write(epr(0), clear_ctr_rx(e));
            let a = if e & EP_SETUP != 0 {
                self.seen.setups += 1;
                let mut s = [0u8; 8];
                s.copy_from_slice(&buf[..8]);
                self.ctl.setup(&s, &mut fx)
            } else {
                self.ctl.out(&buf[..n])
            };
            self.effects(fx);
            self.ep0_do(a);
        }
    }

    fn ep0_do(&mut self, a: Action) {
        match a {
            Action::In(c) => {
                let mut b = [0u8; 64];
                let n = c.len as usize;
                b[..n].copy_from_slice(self.ctl.chunk());
                self.pma_put(EP0_TX, &b[..n]);
                self.regs.pma_write(count_tx(0), n as u16);
                self.set_tx(0, Stat::Valid);
                self.set_rx(0, Stat::Valid);
            }
            Action::StatusIn => {
                self.regs.pma_write(count_tx(0), 0);
                self.set_tx(0, Stat::Valid);
                self.set_rx(0, Stat::Valid);
            }
            Action::ReceiveOut | Action::Wait => self.set_rx(0, Stat::Valid),
            Action::Stall => {
                self.set_tx(0, Stat::Stall);
                self.set_rx(0, Stat::Stall);
            }
        }
    }

    fn effects(&mut self, fx: Effects) {
        if let Some(a) = fx.address {
            self.regs.write(DADDR, DADDR_EF | a as u16);
        }
        match fx.configured {
            Some(0) => self.ep1_off(),
            Some(_) => self.ep1_on(),
            None => {}
        }
        if let Some((ep, halt)) = fx.halt {
            if halt {
                if ep == 0x81 {
                    self.set_tx(1, Stat::Stall)
                } else {
                    self.set_rx(1, Stat::Stall)
                }
            } else {
                self.ep1_on();
            }
        }
    }

    fn ep1(&mut self) {
        let e = self.regs.read(epr(1));
        if e & EP_CTR_TX != 0 {
            self.regs.write(epr(1), clear_ctr_tx(e));
            self.in_busy = false;
        }
        let e = self.regs.read(epr(1));
        if e & EP_CTR_RX != 0 {
            let n = (self.regs.pma_read(count_rx(1)) & 0x3FF).min(64) as usize;
            let mut b = [0xFFu8; REPORT_LEN];
            self.pma_get(EP1_RX, &mut b[..n]);
            self.regs.write(epr(1), clear_ctr_rx(e));
            self.seen.reports_out += 1;
            // The endpoint stays NAKed (the hardware set it) until the report is taken.
            self.out = Some(b);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::console::Console;
    use crate::frame::{self, ACK, APP_HELLO, CONSOLE, FERRITE_HELLO, HANDSHAKE};

    /// A model of the USB block: EPnR write rules (CTR bits cleared by 0, toggles flipped by 1, the rest written),
    /// ISTR's clear-by-0 flags, 512 bytes of packet memory; and a host that drives transactions through it.
    pub struct Model {
        pub ep: [u16; 8],
        pub cntr: u16,
        pub istr_flags: u16,
        pub daddr: u16,
        pub btable: u16,
        pub pma: [u16; 256],
    }

    impl Model {
        pub fn new() -> Self {
            Self { ep: [0; 8], cntr: CNTR_FRES | CNTR_PDWN, istr_flags: 0, daddr: 0, btable: 0, pma: [0; 256] }
        }
        fn ctr_ep(&self) -> Option<u8> {
            (0..8).find(|&n| self.ep[n as usize] & (EP_CTR_RX | EP_CTR_TX) != 0)
        }
        fn stat_tx(&self, n: u8) -> u16 {
            (self.ep[n as usize] & EP_STAT_TX) >> 4
        }
        fn stat_rx(&self, n: u8) -> u16 {
            (self.ep[n as usize] & EP_STAT_RX) >> 12
        }
        fn buf_rd(&self, at: u16, n: usize) -> Vec<u8> {
            (0..n).map(|i| (self.pma[(at as usize + i) / 2] >> (8 * ((at as usize + i) % 2))) as u8).collect()
        }
        fn buf_wr(&mut self, at: u16, b: &[u8]) {
            for (i, &c) in b.iter().enumerate() {
                let w = &mut self.pma[(at as usize + i) / 2];
                if (at as usize + i).is_multiple_of(2) {
                    *w = *w & 0xFF00 | c as u16;
                } else {
                    *w = *w & 0x00FF | (c as u16) << 8;
                }
            }
        }
        fn entry(&self, a: u16) -> u16 {
            self.pma[(self.btable + a) as usize / 2]
        }
    }

    impl Regs for Model {
        fn read(&self, off: u32) -> u16 {
            match off {
                0x00..=0x1C => self.ep[off as usize / 4],
                CNTR => self.cntr,
                ISTR => {
                    let mut v = self.istr_flags;
                    if let Some(n) = self.ctr_ep() {
                        v |= ISTR_CTR | n as u16;
                        if self.ep[n as usize] & EP_CTR_RX != 0 {
                            v |= 1 << 4;
                        }
                    }
                    v
                }
                DADDR => self.daddr,
                BTABLE => self.btable,
                _ => 0,
            }
        }
        fn write(&mut self, off: u32, v: u16) {
            match off {
                0x00..=0x1C => {
                    let c = self.ep[off as usize / 4];
                    let ctr = c & v & (EP_CTR_RX | EP_CTR_TX);
                    let tog = (c ^ v) & (EP_DTOG_RX | EP_STAT_RX | EP_DTOG_TX | EP_STAT_TX);
                    let rw = v & (EP_TYPE | EP_KIND | EP_EA);
                    self.ep[off as usize / 4] = ctr | tog | rw | (c & EP_SETUP);
                }
                CNTR => self.cntr = v,
                ISTR => self.istr_flags &= v,
                DADDR => self.daddr = v,
                BTABLE => self.btable = v,
                _ => {}
            }
        }
        fn pma_read(&self, addr: u16) -> u16 {
            self.pma[addr as usize / 2]
        }
        fn pma_write(&mut self, addr: u16, v: u16) {
            self.pma[addr as usize / 2] = v;
        }
    }

    /// The host side of the model: transactions as the hardware completes them.
    pub struct Host {
        pub dev: Usbd<Model>,
        pub nak: u32,
    }

    #[derive(Debug, PartialEq)]
    pub enum Hs {
        Ack,
        Nak,
        Stall,
    }

    impl Host {
        pub fn new() -> Self {
            let mut dev = Usbd::new(Model::new(), [0x1234_5678, 0x9ABC_DEF0, 0x1111_1111]);
            dev.power_on();
            assert_eq!(dev.regs.cntr, CNTR_RUN);
            Self { dev, nak: 0 }
        }

        pub fn reset(&mut self) {
            self.dev.regs.ep = [0; 8];
            self.dev.regs.daddr = 0;
            self.dev.regs.istr_flags |= ISTR_RESET;
            self.dev.poll();
            assert_eq!(self.dev.regs.istr_flags & ISTR_RESET, 0);
        }

        fn rx(&mut self, n: u8, data: &[u8], setup: bool) -> Hs {
            let m = &mut self.dev.regs;
            // The hardware takes a SETUP whatever STAT_RX says (unless disabled).
            if !setup {
                match m.stat_rx(n) {
                    1 => return Hs::Stall,
                    2 => {
                        self.nak += 1;
                        return Hs::Nak;
                    }
                    0 => panic!("OUT to a disabled endpoint"),
                    _ => {}
                }
            }
            let at = m.entry(addr_rx(n));
            m.buf_wr(at, data);
            let cnt = m.entry(count_rx(n)) & 0xFC00 | data.len() as u16;
            let i = (m.btable + count_rx(n)) as usize / 2;
            m.pma[i] = cnt;
            let e = &mut m.ep[n as usize];
            // Received: CTR_RX, STAT_RX -> NAK; a SETUP also sets STAT_TX NAK and the SETUP bit.
            *e = *e & !EP_STAT_RX | (2 << 12) | EP_CTR_RX;
            if setup {
                *e = (*e & !EP_STAT_TX) | (2 << 4) | EP_SETUP;
            } else {
                *e ^= EP_DTOG_RX;
                *e &= !EP_SETUP;
            }
            self.dev.poll();
            Hs::Ack
        }

        fn tx(&mut self, n: u8) -> Result<Vec<u8>, Hs> {
            let m = &mut self.dev.regs;
            match m.stat_tx(n) {
                1 => return Err(Hs::Stall),
                3 => {}
                _ => {
                    self.nak += 1;
                    return Err(Hs::Nak);
                }
            }
            let at = m.entry(addr_tx(n));
            let len = m.entry(count_tx(n)) & 0x3FF;
            let d = m.buf_rd(at, len as usize);
            let e = &mut m.ep[n as usize];
            *e = *e & !EP_STAT_TX | (2 << 4) | EP_CTR_TX;
            *e ^= EP_DTOG_TX;
            self.dev.poll();
            Ok(d)
        }

        /// A control read: SETUP, IN packets until a short one, status OUT.
        pub fn control_in(&mut self, setup: [u8; 8]) -> Result<Vec<u8>, Hs> {
            assert_eq!(self.rx(0, &setup, true), Hs::Ack);
            let mut all = Vec::new();
            loop {
                let p = self.tx(0)?;
                all.extend_from_slice(&p);
                if p.len() < 64 || all.len() >= u16::from_le_bytes([setup[6], setup[7]]) as usize {
                    break;
                }
            }
            assert_eq!(self.rx(0, &[], false), Hs::Ack);
            Ok(all)
        }

        /// A control write without data: SETUP, then the status IN (zero length).
        pub fn control_out(&mut self, setup: [u8; 8], data: &[u8]) -> Result<(), Hs> {
            assert_eq!(self.rx(0, &setup, true), Hs::Ack);
            for c in data.chunks(64) {
                match self.rx(0, c, false) {
                    Hs::Ack => {}
                    h => return Err(h),
                }
            }
            let z = self.tx(0)?;
            assert!(z.is_empty());
            Ok(())
        }

        pub fn enumerate(&mut self) {
            self.reset();
            let d = self.control_in([0x80, 6, 0, 1, 0, 0, 64, 0]).unwrap();
            assert_eq!(d, desc::DEVICE);
            self.reset();
            self.control_out([0x00, 5, 0x0B, 0, 0, 0, 0, 0], &[]).unwrap();
            assert_eq!(self.dev.regs.daddr, DADDR_EF | 0x0B);
            assert_eq!(self.control_in([0x80, 6, 0, 1, 0, 0, 18, 0]).unwrap(), desc::DEVICE);
            assert_eq!(self.control_in([0x80, 6, 0, 2, 0, 0, 9, 0]).unwrap(), &desc::CONFIG[..9]);
            assert_eq!(self.control_in([0x80, 6, 0, 2, 0, 0, 0xFF, 0]).unwrap(), desc::CONFIG);
            let s = self.control_in([0x80, 6, 3, 3, 0x09, 0x04, 0xFF, 0]).unwrap();
            assert_eq!(s, desc::serial([0x1234_5678, 0x9ABC_DEF0, 0x1111_1111]));
            self.control_out([0x00, 9, 1, 0, 0, 0, 0, 0], &[]).unwrap();
            assert!(self.dev.configured());
            self.control_out([0x21, 0x0A, 0, 0, 0, 0, 0, 0], &[]).unwrap();
            let r = self.control_in([0x81, 6, 0, 0x22, 0, 0, 0xBE, 0]).unwrap();
            assert_eq!(r, desc::REPORT);
        }

        pub fn out_report(&mut self, r: &[u8; 64]) -> Hs {
            self.rx(1, r, false)
        }
        pub fn in_report(&mut self) -> Result<Vec<u8>, Hs> {
            self.tx(1)
        }
    }

    #[test]
    fn enumerates_with_stock_identity() {
        let mut h = Host::new();
        h.enumerate();
        assert_eq!(h.dev.regs.stat_rx(1), 3);
        assert_eq!(h.dev.regs.stat_tx(1), 2);
        assert_eq!(h.dev.regs.ep[1] & EP_TYPE, TYPE_INTERRUPT);
        assert_eq!(h.dev.regs.ep[1] & EP_EA, 1);
        assert_eq!(h.dev.seen.resets, 2);
    }

    #[test]
    fn unknown_requests_stall_and_the_next_setup_clears_it() {
        let mut h = Host::new();
        h.enumerate();
        assert_eq!(h.control_in([0x80, 6, 0xEE, 3, 0, 0, 0x12, 0]), Err(Hs::Stall));
        assert_eq!(h.control_in([0x80, 6, 0, 1, 0, 0, 18, 0]).unwrap(), desc::DEVICE);
    }

    #[test]
    fn console_round_trip_over_ep1() {
        let mut h = Host::new();
        h.enumerate();
        let mut con = Console::new();
        assert_eq!(h.out_report(&frame::encode(HANDSHAKE, 0, APP_HELLO, 0xFF)), Hs::Ack);
        // Not taken yet: the next OUT is NAKed.
        assert_eq!(h.out_report(&frame::encode(CONSOLE, 0, b"sys\r", 0xFF)), Hs::Nak);
        h.dev.pump(&mut con);
        let r = h.in_report().unwrap();
        let f = frame::decode(&r).unwrap();
        assert_eq!((f.cmd, f.arg, f.data), (HANDSHAKE, ACK as u16, FERRITE_HELLO));
        assert_eq!(h.out_report(&frame::encode(CONSOLE, 0, b"sys\r", 0xFF)), Hs::Ack);
        h.dev.pump(&mut con);
        let line: Vec<u8> = core::iter::from_fn(|| con.read()).collect();
        assert_eq!(line, b"sys\r");
        // A long answer in several reports, each sent as the last one is collected.
        let answer: Vec<u8> = (0..200u32).map(|i| b'a' + (i % 26) as u8).collect();
        con.write(&answer);
        let mut got = Vec::new();
        for _ in 0..10 {
            h.dev.pump(&mut con);
            match h.in_report() {
                Ok(r) => got.extend_from_slice(frame::decode(&r).unwrap().data),
                Err(Hs::Nak) => break,
                Err(e) => panic!("{e:?}"),
            }
        }
        assert_eq!(got, answer);
        assert_eq!(h.dev.seen.reports_out, 2);
    }

    #[test]
    fn set_report_through_ep0() {
        let mut h = Host::new();
        h.enumerate();
        let r = frame::encode(CONSOLE, 0, b"flash\r", 0xFF);
        h.control_out([0x21, 0x09, 0xF0, 0x02, 0, 0, 64, 0], &r).unwrap();
        let mut con = Console::new();
        h.dev.pump(&mut con);
        let line: Vec<u8> = core::iter::from_fn(|| con.read()).collect();
        assert_eq!(line, b"flash\r");
    }

    #[test]
    fn a_bus_reset_unconfigures() {
        let mut h = Host::new();
        h.enumerate();
        h.reset();
        assert!(!h.dev.configured());
        assert!(!h.dev.send_report(&[0; 64]));
        assert_eq!(h.dev.regs.daddr, DADDR_EF);
    }

    #[test]
    fn halt_and_clear_on_ep1_in() {
        let mut h = Host::new();
        h.enumerate();
        h.control_out([0x02, 3, 0, 0, 0x81, 0, 0, 0], &[]).unwrap();
        assert_eq!(h.in_report(), Err(Hs::Stall));
        h.control_out([0x02, 1, 0, 0, 0x81, 0, 0, 0], &[]).unwrap();
        assert_eq!(h.dev.regs.ep[1] & (EP_DTOG_TX | EP_DTOG_RX), 0);
        assert!(h.dev.send_report(&[0xF0; 64]));
        assert_eq!(h.in_report().unwrap()[0], 0xF0);
    }

    #[test]
    fn power_off_is_reset_and_power_down() {
        let mut h = Host::new();
        h.dev.power_off();
        assert_eq!(h.dev.regs.cntr, CNTR_FRES | CNTR_PDWN);
    }
}
