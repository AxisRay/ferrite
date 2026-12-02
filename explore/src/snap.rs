//! What the pages show: one plain struct the image fills from the hardware (src/main.rs) and the PC fills by hand
//! (tests/render.rs). The byte logs (mic bursts, serial lines) are kept here too, so their logic is tested on the PC.
use ferrite_core::mic;

pub const MIC_BURSTS: usize = 7;
pub const BURST_MAX: usize = 8;
pub const LINES: usize = 3;
pub const LINE_MAX: usize = 46;
/// 64 KB blocks: 16 MB at most (the 24-bit address commands' reach).
pub const MAX_BLOCKS: usize = 256;
pub const BLOCK: u32 = 0x1_0000;

/// A receive-only port's counters (STS error bits as the interrupt saw them).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Uart {
    pub bytes: u32,
    pub framing: u32,
    pub overrun: u32,
    pub noise: u32,
}

/// Bytes that came together: a gap of [`MIC_GAP_MS`] or more starts a new burst (stock's 10 ms frame end).
#[derive(Clone, Copy, Default, Debug)]
pub struct Burst {
    /// Bytes in the burst (only the first [`BURST_MAX`] are kept).
    pub len: u16,
    pub b: [u8; BURST_MAX],
}

impl Burst {
    pub fn bytes(&self) -> &[u8] {
        &self.b[..(self.len as usize).min(BURST_MAX)]
    }
}

pub const MIC_GAP_MS: u32 = 10;

/// The mic's wire: bursts newest first, and stock's frame parser on the byte stream.
#[derive(Default)]
pub struct MicLog {
    pub uart: Uart,
    pub bursts: [Burst; MIC_BURSTS],
    pub n_bursts: u32,
    pub frames_ok: u32,
    /// Four-byte bursts starting A5 whose sum is wrong.
    pub frames_bad: u32,
    pub last_ok: Option<[u8; 4]>,
    parser: mic::Parser,
    open: bool,
}

impl MicLog {
    /// One received byte; `gap` true when it came [`MIC_GAP_MS`] or more after the one before.
    pub fn push(&mut self, b: u8, gap: bool) {
        if gap || !self.open {
            self.close();
            self.bursts.copy_within(0..MIC_BURSTS - 1, 1);
            self.bursts[0] = Burst::default();
            self.n_bursts += 1;
            self.open = true;
        }
        let cur = &mut self.bursts[0];
        if (cur.len as usize) < BURST_MAX {
            cur.b[cur.len as usize] = b;
        }
        cur.len = cur.len.saturating_add(1);
        if let Some((_, f)) = self.parser.push(b) {
            self.frames_ok += 1;
            self.last_ok = Some(f);
        }
    }

    /// The newest burst is over (its gap has passed): counted as bad if it looks like a frame and isn't one.
    pub fn close(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        let c = &self.bursts[0];
        if c.len == 4 && c.b[0] == mic::START && !sum_ok(&c.b[..4]) {
            self.frames_bad += 1;
        }
    }
}

pub fn sum_ok(f: &[u8]) -> bool {
    f.len() == 4 && f[0].wrapping_add(f[1]).wrapping_add(f[2]) == f[3]
}

/// Text lines from a serial port (NMEA, the Bluetooth module's own messages), newest first; other bytes as `.`.
#[derive(Default)]
pub struct LineLog {
    pub uart: Uart,
    pub lines: [Line; LINES],
    pub cur: Line,
}

#[derive(Clone, Copy)]
pub struct Line {
    pub len: u8,
    pub b: [u8; LINE_MAX],
}

impl Default for Line {
    fn default() -> Self {
        Line { len: 0, b: [0; LINE_MAX] }
    }
}

impl Line {
    pub fn bytes(&self) -> &[u8] {
        &self.b[..self.len as usize]
    }
    fn push(&mut self, c: u8) {
        if (self.len as usize) < LINE_MAX {
            self.b[self.len as usize] = c;
            self.len += 1;
        }
    }
}

impl LineLog {
    pub fn push(&mut self, c: u8) {
        match c {
            b'\r' => {}
            b'\n' => {
                if self.cur.len > 0 {
                    self.lines.copy_within(0..LINES - 1, 1);
                    self.lines[0] = self.cur;
                    self.cur = Line::default();
                }
            }
            0x20..=0x7E => self.cur.push(c),
            _ => self.cur.push(b'.'),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Analog {
    /// Taken at least once.
    pub valid: bool,
    pub pa0: u16,
    pub pa1: u16,
    pub pa2: u16,
    /// PA2's lowest and highest over the last second (receive audio swings).
    pub pa2_min: u16,
    pub pa2_max: u16,
    pub temp: u16,
    pub vref: u16,
}

pub struct Flash {
    pub jedec: u32,
    pub status: u8,
    pub uid: [u8; 8],
    /// Bytes, from the JEDEC ID (0: unknown, no CRCs then).
    pub size: u32,
    pub crcs: [u32; MAX_BLOCKS],
    /// Blocks whose CRC is done.
    pub done: u16,
    /// The whole chip's CRC-32, once every block is done.
    pub whole: Option<u32>,
}

impl Default for Flash {
    fn default() -> Self {
        Flash { jedec: 0, status: 0, uid: [0; 8], size: 0, crcs: [0; MAX_BLOCKS], done: 0, whole: None }
    }
}

impl Flash {
    pub fn blocks(&self) -> usize {
        ((self.size / BLOCK) as usize).min(MAX_BLOCKS)
    }
}

/// The CRC-32 of a blank (all 0xFF) 64 KB block: shown as `-` so changed blocks stand out.
pub fn blank_crc() -> u32 {
    let ff = [0xFFu8; 256];
    let mut c = 0;
    for _ in 0..BLOCK / 256 {
        c = ferrite_core::reader::crc32(c, &ff);
    }
    c
}

/// One BK4829's REG_00 reads: the ID found in either bit alignment, and the value read with the one found.
#[derive(Clone, Copy, Default)]
pub struct Bk {
    pub read: bool,
    pub reg00: u16,
    pub id_found: bool,
    /// Data bit 15 valid after the first falling edge (else with SCK still high).
    pub after_fall: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Sys {
    pub idcode: u32,
    pub flash_kb: u32,
    pub uid: [u32; 3],
    pub reset_cause: u32,
    pub mhz: u32,
}

#[derive(Default)]
pub struct Snap {
    pub now_ms: u32,
    /// GPIOA-GPIOE input data registers.
    pub idr: [u16; 5],
    /// Debounced front keys (bit i: [`crate::nav::KEY_PIN`] i held down).
    pub keys: u8,
    /// Keys armed by the exit logic (seen up since start-up).
    pub armed: u8,
    /// The channel knob's running count (every valid quadrature edge), and bad transitions (both lines at once).
    pub enc: i32,
    pub enc_bad: u32,
    pub mic: MicLog,
    pub analog: Analog,
    pub flash: Flash,
    pub bk: [Bk; 2],
    pub gps_on: bool,
    pub gps: LineLog,
    pub bt_on: bool,
    pub bt: LineLog,
    pub sys: Sys,
    /// An exit being held and the ms left ([`crate::nav::Nav::hold`]).
    pub hold: Option<(crate::nav::Hold, u32)>,
    /// A line from the last power-off attempt (PC15 low didn't switch the radio off).
    pub note: Option<&'static str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mic_bursts_and_frames() {
        let mut m = MicLog::default();
        for (i, b) in [0xA5u8, 0x10, 0x0A, 0xBF].into_iter().enumerate() {
            m.push(b, i == 0);
        }
        for (i, b) in [0xA5u8, 0x80, 0x0A, 0x00].into_iter().enumerate() {
            m.push(b, i == 0);
        }
        m.push(0x55, true);
        assert_eq!(m.n_bursts, 3);
        assert_eq!(m.frames_ok, 1);
        assert_eq!(m.frames_bad, 1);
        assert_eq!(m.bursts[0].bytes(), &[0x55]);
        assert_eq!(m.bursts[2].bytes(), &[0xA5, 0x10, 0x0A, 0xBF]);
        assert_eq!(m.last_ok, Some([0xA5, 0x10, 0x0A, 0xBF]));
    }

    #[test]
    fn long_burst_keeps_its_count() {
        let mut m = MicLog::default();
        for i in 0..20 {
            m.push(i, i == 0);
        }
        assert_eq!(m.bursts[0].len, 20);
        assert_eq!(m.bursts[0].bytes().len(), BURST_MAX);
    }

    #[test]
    fn lines() {
        let mut l = LineLog::default();
        for &c in b"$GPGGA,1\r\n\x01x\r\n" {
            l.push(c);
        }
        assert_eq!(l.lines[0].bytes(), b".x");
        assert_eq!(l.lines[1].bytes(), b"$GPGGA,1");
    }

    #[test]
    fn blank_block_crc() {
        // zlib's CRC-32 of 65536 bytes of 0xFF
        assert_eq!(blank_crc(), 0xDEAB_7E4E);
    }
}
