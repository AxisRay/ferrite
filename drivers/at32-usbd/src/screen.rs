//! The screen mirror's stream (LINK-80): what the drawing code sends the panel (a window, then pixels row by row),
//! coded small and sent to a PC in [`crate::frame::SCREEN`] reports, where a viewer keeps the picture
//! (`tools/rm08_screen.py`). The firmware draws as it always does; the panel's three calls are also given to an
//! [`Enc`], so the radio holds no frame buffer and no description of what it drew: the PC does all the rendering.
//!
//! The ops, one byte each first (`last` is the colour of the last pixel, `cache` 64 recent colours by [`hash`]):
//!
//! | Byte | Op |
//! | --- | --- |
//! | `00`-`3F` | INDEX: one pixel of `cache[b]` |
//! | `40`-`7F` | RUN: `(b & 0x3F) + 1` pixels of `last` |
//! | `80`-`BF` n | LONG RUN: `((b & 0x3F) << 8 \| n) + 1` pixels of `last` (to 16384) |
//! | `C0` lo hi | COLOR: one pixel of RGB565 `hi:lo`, put in the cache |
//! | `C1` x0 y0 x1 y1 | WINDOW, each u16 LE, inclusive: the next pixels fill it row by row from (x0, y0), wrapping to its top after its last row, as the panel does |
//! | `C2` `S` `Y` `N` | SYNC: the cache all 0, `last` 0; a whole screen follows (the firmware redraws everything) |
//!
//! Pixels outside a window never come. A viewer that starts (or restarts) reads past everything up to the first
//! SYNC: a stream joined part way through an op can't be read, and the four bytes are not found inside one. The
//! panel's own operations are already runs (`push(colour, count)`), the antialiased text's few shades fall in the
//! cache, so a screen is far fewer bytes than its pixels.

/// The ops' first bytes.
pub const OP_COLOR: u8 = 0xC0;
pub const OP_WINDOW: u8 = 0xC1;
pub const SYNC: [u8; 4] = [0xC2, b'S', b'Y', b'N'];
/// The longest op (a WINDOW).
pub const MAX_OP: usize = 9;
/// The longest run one op says.
const LONG: u32 = 1 << 14;

/// The cache slot of an RGB565 colour (QOI's weights).
#[inline(always)]
pub fn hash(c: u16) -> usize {
    let (r, g, b) = ((c >> 11) as usize, (c >> 5 & 63) as usize, (c & 31) as usize);
    (r * 3 + g * 5 + b * 7) & 63
}

/// The coder: the colours the viewer has, so a pixel is one byte where it can be. Each call hands whole ops to
/// `out`, which returns false when it dropped one (the stream is then broken until the next [`Enc::sync`]).
pub struct Enc {
    cache: [u16; 64],
    last: u16,
}

impl Default for Enc {
    fn default() -> Self {
        Self::new()
    }
}

impl Enc {
    pub const fn new() -> Self {
        Self { cache: [0; 64], last: 0 }
    }

    /// Starts the stream over (the viewer's cache emptied too).
    pub fn sync(&mut self, out: &mut impl FnMut(&[u8]) -> bool) -> bool {
        *self = Self::new();
        out(&SYNC)
    }

    pub fn window(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, out: &mut impl FnMut(&[u8]) -> bool) -> bool {
        let w = |v: i32| (v.clamp(0, 0xFFFF) as u16).to_le_bytes();
        let ([a, b], [c, d], [e, f], [g, h]) = (w(x0), w(y0), w(x1), w(y1));
        out(&[OP_WINDOW, a, b, c, d, e, f, g, h])
    }

    /// `count` pixels of `c`.
    pub fn push(&mut self, c: u16, mut count: u32, out: &mut impl FnMut(&[u8]) -> bool) -> bool {
        if count == 0 {
            return true;
        }
        if c != self.last {
            let i = hash(c);
            let ok = if self.cache[i] == c {
                out(&[i as u8])
            } else {
                self.cache[i] = c;
                out(&[OP_COLOR, c as u8, (c >> 8) as u8])
            };
            self.last = c;
            count -= 1;
            if !ok {
                return false;
            }
        }
        while count > 0 {
            let n = count.min(LONG);
            let ok = if n <= 64 { out(&[0x40 | (n - 1) as u8]) } else { out(&[0x80 | ((n - 1) >> 8) as u8, (n - 1) as u8]) };
            if !ok {
                return false;
            }
            count -= n;
        }
        true
    }

    /// Pixels one by one (an icon, a band of a canvas): equal neighbours as runs.
    pub fn pixels(&mut self, px: &[u16], out: &mut impl FnMut(&[u8]) -> bool) -> bool {
        let mut i = 0;
        while i < px.len() {
            let c = px[i];
            let mut n = 1;
            while i + n < px.len() && px[i + n] == c {
                n += 1;
            }
            if !self.push(c, n as u32, out) {
                return false;
            }
            i += n;
        }
        true
    }
}

/// The viewer's side, for the tests (`tools/rm08_screen.py` is the PC's, the same logic): a frame buffer `w` x `h` the ops draw into.
#[cfg(test)]
pub struct Dec {
    pub w: usize,
    pub h: usize,
    pub px: [u16; 320 * 320],
    cache: [u16; 64],
    last: u16,
    win: (usize, usize, usize, usize),
    at: (usize, usize),
    op: [u8; MAX_OP],
    n: usize,
    synced: bool,
    /// How far into [`SYNC`] the bytes before the first one have matched.
    hunt: usize,
}

#[cfg(test)]
impl Dec {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, px: [0; 320 * 320], cache: [0; 64], last: 0, win: (0, 0, w - 1, h - 1), at: (0, 0), op: [0; MAX_OP], n: 0, synced: false, hunt: 0 }
    }

    fn put(&mut self, c: u16, n: u32) {
        let (x0, y0, x1, y1) = self.win;
        for _ in 0..n {
            let (x, y) = self.at;
            if x < self.w && y < self.h {
                self.px[y * self.w + x] = c;
            }
            self.at = if x >= x1 { (x0, if y >= y1 { y0 } else { y + 1 }) } else { (x + 1, y) };
        }
        self.last = c;
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if !self.synced {
                self.hunt = if b == SYNC[self.hunt] { self.hunt + 1 } else { (b == SYNC[0]) as usize };
                if self.hunt == SYNC.len() {
                    (self.synced, self.cache, self.last, self.n) = (true, [0; 64], 0, 0);
                }
                continue;
            }
            self.op[self.n] = b;
            self.n += 1;
            let o = self.op;
            let need = match o[0] {
                0x80..=0xBF => 2,
                OP_COLOR => 3,
                OP_WINDOW => 9,
                0xC2 => 4,
                _ => 1,
            };
            if self.n < need {
                continue;
            }
            self.n = 0;
            let u = |i: usize| u16::from_le_bytes([o[i], o[i + 1]]) as usize;
            match o[0] {
                i @ 0x00..=0x3F => self.put(self.cache[i as usize], 1),
                r @ 0x40..=0x7F => self.put(self.last, (r & 0x3F) as u32 + 1),
                r @ 0x80..=0xBF => self.put(self.last, (((r & 0x3F) as u32) << 8 | o[1] as u32) + 1),
                OP_COLOR => {
                    let c = u16::from_le_bytes([o[1], o[2]]);
                    self.cache[hash(c)] = c;
                    self.put(c, 1);
                }
                OP_WINDOW => {
                    self.win = (u(1), u(3), u(5), u(7));
                    self.at = (u(1), u(3));
                }
                _ if o[..4] == SYNC => (self.cache, self.last) = ([0; 64], 0),
                _ => self.synced = false, // not an op: lost, hunt for the next SYNC
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panel that draws into a frame buffer as the radio's does, and the same calls coded; the decoder's picture
    /// must be the panel's, pixel for pixel.
    struct Both {
        enc: Enc,
        wire: Vec<u8>,
        truth: Vec<u16>,
        win: (usize, usize, usize, usize),
        at: (usize, usize),
    }

    const W: usize = 320;
    const H: usize = 240;

    impl Both {
        fn new() -> Self {
            let mut b = Self { enc: Enc::new(), wire: Vec::new(), truth: vec![0; W * H], win: (0, 0, W - 1, H - 1), at: (0, 0) };
            let w = &mut b.wire;
            b.enc.sync(&mut |o| {
                w.extend_from_slice(o);
                true
            });
            b
        }
        fn window(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) {
            (self.win, self.at) = ((x0, y0, x1, y1), (x0, y0));
            let w = &mut self.wire;
            self.enc.window(x0 as i32, y0 as i32, x1 as i32, y1 as i32, &mut |o| {
                w.extend_from_slice(o);
                true
            });
        }
        fn put(&mut self, c: u16) {
            let (x, y) = self.at;
            self.truth[y * W + x] = c;
            let (x0, y0, x1, y1) = self.win;
            self.at = if x >= x1 { (x0, if y >= y1 { y0 } else { y + 1 }) } else { (x + 1, y) };
        }
        fn push(&mut self, c: u16, n: u32) {
            for _ in 0..n {
                self.put(c);
            }
            let w = &mut self.wire;
            self.enc.push(c, n, &mut |o| {
                w.extend_from_slice(o);
                true
            });
        }
        fn pixels(&mut self, px: &[u16]) {
            for &c in px {
                self.put(c);
            }
            let w = &mut self.wire;
            self.enc.pixels(px, &mut |o| {
                w.extend_from_slice(o);
                true
            });
        }
        fn check(&self, wire: &[u8]) {
            let mut d = Box::new(Dec::new(W, H));
            d.feed(wire);
            assert!(d.px[..W * H] == self.truth[..], "the viewer's picture differs");
        }
    }

    /// A pseudo-random sequence (no dependency): xorshift.
    fn rng(s: &mut u32) -> u32 {
        *s ^= *s << 13;
        *s ^= *s >> 17;
        *s ^= *s << 5;
        *s
    }

    #[test]
    fn a_screen_round_trips() {
        let mut b = Both::new();
        b.window(0, 0, W - 1, H - 1);
        b.push(0x0841, (W * H) as u32); // a whole-screen fill: one colour, three runs
        let fill = b.wire.len();
        assert!(fill <= 26, "{fill} bytes for a fill: sync, window, colour, five long runs");
        // text-like: a glyph box of antialiased shades between two colours
        let mut s = 0x1234_5678;
        for g in 0..200usize {
            let (x, y) = (g * 9 % 300, g * 13 % 220);
            b.window(x, y, x + 7, y + 11);
            let px: Vec<u16> = (0..96).map(|_| [0x0000, 0xFFFF, 0x7BEF, 0x39E7, 0xBDF7][(rng(&mut s) % 5) as usize]).collect();
            b.pixels(&px);
        }
        // icons with arbitrary colours, a window that wraps, odd runs
        for _ in 0..50 {
            let (x, y) = ((rng(&mut s) % 300) as usize, (rng(&mut s) % 220) as usize);
            b.window(x, y, x + 15, y + 15);
            for _ in 0..40 {
                b.push(rng(&mut s) as u16, rng(&mut s) % 300);
            }
        }
        b.window(0, 0, W - 1, H - 1);
        b.push(0xF800, 100_000); // longer than the window: wraps to its top
        b.check(&b.wire);
    }

    /// A viewer joining part way through an op reads nothing until the next SYNC, then the picture.
    #[test]
    fn joining_late_waits_for_a_sync() {
        let mut b = Both::new();
        b.window(10, 10, 20, 20);
        b.push(0x1234, 50);
        let mut wire = b.wire[SYNC.len() + 3..].to_vec(); // inside the WINDOW op
        // the restart: SYNC, then the whole screen again
        let mut e = Enc::new();
        let mut again = Vec::new();
        let mut o = |x: &[u8]| {
            again.extend_from_slice(x);
            true
        };
        e.sync(&mut o);
        e.window(0, 0, W as i32 - 1, H as i32 - 1, &mut o);
        e.push(0x0841, (W * H) as u32, &mut o);
        e.window(10, 10, 20, 20, &mut o);
        e.push(0x1234, 50, &mut o);
        wire.extend_from_slice(&again);
        let mut truth = Both::new();
        truth.window(0, 0, W - 1, H - 1);
        truth.push(0x0841, (W * H) as u32);
        truth.window(10, 10, 20, 20);
        truth.push(0x1234, 50);
        truth.check(&wire);
    }

    /// The coder stops at the op its sink refused (the firmware's ring full past its wait).
    #[test]
    fn a_refused_op_stops_the_call() {
        let mut e = Enc::new();
        let mut n = 0;
        assert!(!e.push(0x1234, 1000, &mut |_| {
            n += 1;
            n < 2
        }));
        assert_eq!(n, 2);
    }

    /// The vector `tools/tests/test_rm08_screen.py` decodes too: the same bytes on both sides.
    #[test]
    fn shared_vector() {
        let mut e = Enc::new();
        let mut w = Vec::new();
        let mut o = |x: &[u8]| {
            w.extend_from_slice(x);
            true
        };
        e.sync(&mut o);
        e.window(1, 2, 3, 3, &mut o);
        e.push(0xF800, 5, &mut o);
        e.push(0x07E0, 1, &mut o);
        e.push(0xF800, 1, &mut o);
        assert_eq!(
            w,
            [0xC2, b'S', b'Y', b'N', 0xC1, 1, 0, 2, 0, 3, 0, 3, 0, 0xC0, 0x00, 0xF8, 0x43, 0xC0, 0xE0, 0x07, 0x1D]
        );
    }

    #[test]
    fn one_byte_per_cached_pixel() {
        let mut e = Enc::new();
        let mut w = Vec::new();
        let mut o = |x: &[u8]| {
            w.extend_from_slice(x);
            true
        };
        e.pixels(&[0xAAAA, 0x5555, 0xAAAA, 0x5555, 0xAAAA], &mut o);
        assert_eq!(w.len(), 3 + 3 + 1 + 1 + 1);
    }
}
