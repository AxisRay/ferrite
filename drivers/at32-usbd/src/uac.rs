//! The RM-08's USB sound card (USB Audio Class 1, LINK-78): 16 kHz mono 16-bit each way. This is the sample path, with
//! no registers in it (here rather than in ferrite-core so the RT-950 Pro's build never sees it); the descriptors and
//! endpoints are [`crate::desc`]'s and [`crate::device`]'s, the glue the RM-08's link task's.
//!
//! - **Radio to PC** (the receive audio the decoders hear, PA2 through ADC1): the DSP task's 24 kHz decoder samples
//!   (`ferrite_core::audio::Decim`'s output, already low-passed to about 5 kHz) are taken to 16 kHz by [`To16k`] (2:3: each
//!   third input passed through, a cubic half-band point between the other two), scaled by the stream's
//!   gain (LINK-13.8's `ferrite_core::rxlevel::Agc`), silent while nothing is heard, and queued in a [`Ring`] the USB
//!   interrupt empties one isochronous packet a millisecond.
//! - **Asynchronous** (the radio's sample clock is its crystal's, the host's frame clock its own): each packet carries
//!   15, 16 or 17 samples, chosen by [`Pacer`] from the ring's level, so over time the packets carry exactly what the
//!   ADC made. A host takes the varying size as UAC1's asynchronous source allows; no feedback endpoint is needed for
//!   an IN stream.
//! - **PC to radio**: taken and counted ([`OutStats`]), then dropped: transmit audio (LINK-13.2) is a later step, and
//!   nothing here keys the transmitter. Its endpoint is adaptive (the radio would follow the host's rate).

use core::sync::atomic::{AtomicU16, AtomicU32, Ordering::*};

/// The stream's rate each way.
pub const RATE_HZ: u32 = 16_000;
/// Samples in a nominal 1 ms packet.
pub const FRAME: usize = (RATE_HZ / 1000) as usize;
/// The most samples a packet carries (the endpoints' wMaxPacketSize is twice this).
pub const MAX_FRAME: usize = FRAME + 1;
/// Bytes in the largest packet.
pub const MAX_PACKET: usize = 2 * MAX_FRAME;
const _: () = assert!(MAX_PACKET == crate::desc::AUDIO_PACKET);

/// 24 kHz to 16 kHz: of each three inputs, the first is an output, and the point halfway between the second and third
/// another, interpolated from the four inputs around it (a cubic half-band step, taps -1 9 9 -1 over 16; 0.5 dB
/// down at 5 kHz where a plain mean of the two is 2 dB down and leaves an image). One input of delay.
/// Never -32768: a receiver may use 0x8000 to mark an empty slot (the remote head does), so the stream never sends it.
#[derive(Debug, Clone, Copy, Default)]
pub struct To16k {
    phase: u8,
    h: [i16; 4],
}

impl To16k {
    pub const fn new() -> Self {
        To16k { phase: 0, h: [0; 4] }
    }

    pub fn push(&mut self, x: i16, mut out: impl FnMut(i16)) {
        self.h = [self.h[1], self.h[2], self.h[3], x];
        let [a, b, c, d] = self.h.map(|v| v as i32);
        match self.phase {
            // halfway between the inputs two and one back (the last triple's second and third)
            0 => out(((9 * (b + c) - a - d + 8) >> 4).clamp(-32767, 32767) as i16),
            // the input one back (this triple's first)
            1 => out(self.h[2]),
            _ => {}
        }
        self.phase = (self.phase + 1) % 3;
    }
}

/// Samples between one producer (the DSP task) and one consumer (the USB interrupt), lock free: each side moves only
/// its own index. `N` a power of two. Full: the newest are dropped (counted); empty: the consumer gets silence.
pub struct Ring<const N: usize> {
    buf: [AtomicU16; N],
    head: AtomicU32,
    tail: AtomicU32,
    /// Samples the producer found no room for.
    pub dropped: AtomicU32,
    /// Samples the consumer wanted and didn't find (sent as silence).
    pub short: AtomicU32,
}

impl<const N: usize> Default for Ring<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Ring<N> {
    const OK: () = assert!(N.is_power_of_two());

    pub const fn new() -> Self {
        #[allow(clippy::let_unit_value)]
        let _ = Self::OK;
        Ring {
            buf: [const { AtomicU16::new(0) }; N],
            head: AtomicU32::new(0),
            tail: AtomicU32::new(0),
            dropped: AtomicU32::new(0),
            short: AtomicU32::new(0),
        }
    }

    /// Samples waiting.
    pub fn level(&self) -> usize {
        self.head.load(Acquire).wrapping_sub(self.tail.load(Acquire)) as usize
    }

    /// The producer's side.
    pub fn push(&self, x: i16) {
        let h = self.head.load(Relaxed);
        if h.wrapping_sub(self.tail.load(Acquire)) as usize >= N {
            self.dropped.fetch_add(1, Relaxed);
            return;
        }
        self.buf[h as usize % N].store(x as u16, Relaxed);
        self.head.store(h.wrapping_add(1), Release);
    }

    /// The consumer's side: the next sample, or `None`.
    pub fn pop(&self) -> Option<i16> {
        let t = self.tail.load(Relaxed);
        if t == self.head.load(Acquire) {
            return None;
        }
        let x = self.buf[t as usize % N].load(Relaxed) as i16;
        self.tail.store(t.wrapping_add(1), Release);
        Some(x)
    }

    /// The consumer's side: everything waiting dropped (a stream starting).
    pub fn clear(&self) {
        self.tail.store(self.head.load(Acquire), Release);
    }
}

/// The DSP task's samples come eight milliseconds at a time (128 at 16 kHz); the interrupt takes about 16 each
/// millisecond. The ring is kept near this level, so it neither runs dry before the next block nor fills.
pub const TARGET: usize = 192;
/// The ring's size: 64 ms.
pub const RING: usize = 1024;

/// How many samples each packet carries: [`FRAME`] at the [`TARGET`] level, one more or one fewer as the level's
/// average (taken over about 64 packets, so the eight-millisecond saw tooth of the DSP task's blocks averages out)
/// sits above or below it. Until the ring first reaches [`TARGET`] (a stream starting) packets carry silence.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pacer {
    /// The level's average, x64.
    avg: u32,
    primed: bool,
}

impl Pacer {
    pub const fn new() -> Self {
        Pacer { avg: (TARGET as u32) << 6, primed: false }
    }

    /// The samples the next packet carries from the ring (0 while not primed: send [`FRAME`] of silence), given the
    /// ring's level now.
    pub fn next(&mut self, level: usize) -> usize {
        if !self.primed {
            if level < TARGET {
                return 0;
            }
            self.primed = true;
        }
        self.avg = self.avg - (self.avg >> 6) + level as u32;
        let a = (self.avg >> 6) as usize;
        if a > TARGET + FRAME {
            MAX_FRAME
        } else if a + FRAME < TARGET {
            FRAME - 1
        } else {
            FRAME
        }
    }
}

/// One IN packet: up to [`MAX_FRAME`] samples, little-endian, from `ring` as `pacer` says. Its length in bytes.
pub fn fill<const N: usize>(ring: &Ring<N>, pacer: &mut Pacer, out: &mut [u8; MAX_PACKET]) -> usize {
    let n = pacer.next(ring.level());
    let take = if n == 0 { FRAME } else { n };
    for i in 0..take {
        let x = if n == 0 {
            0
        } else {
            ring.pop().unwrap_or_else(|| {
                ring.short.fetch_add(1, Relaxed);
                0
            })
        };
        out[2 * i..2 * i + 2].copy_from_slice(&x.to_le_bytes());
    }
    2 * take
}

/// What came from the PC (counted, then dropped: LINK-13.2's hook): packets, bytes and the loudest sample of the
/// last packet, for a readback.
pub struct OutStats {
    pub packets: AtomicU32,
    pub bytes: AtomicU32,
    pub peak: AtomicU16,
}

impl Default for OutStats {
    fn default() -> Self {
        Self::new()
    }
}

impl OutStats {
    pub const fn new() -> Self {
        OutStats { packets: AtomicU32::new(0), bytes: AtomicU32::new(0), peak: AtomicU16::new(0) }
    }

    /// One OUT packet (16-bit little-endian samples).
    pub fn packet(&self, b: &[u8]) {
        self.packets.fetch_add(1, Relaxed);
        self.bytes.fetch_add(b.len() as u32, Relaxed);
        let p = b.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c).unsigned_abs()).max().unwrap_or(0);
        self.peak.store(p, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_thirds_the_rate_and_the_shape_kept() {
        let mut r = To16k::new();
        let mut out = Vec::new();
        for i in 0..2400 {
            // a 1 kHz sine at 24 kHz
            let x = (10_000.0 * (2.0 * core::f64::consts::PI * 1000.0 * i as f64 / 24_000.0).sin()) as i16;
            r.push(x, |y| out.push(y));
        }
        assert_eq!(out.len(), 1600);
        // compared with the same sine at 16 kHz (one input late: output k is at input 1.5 (k - 1)): within the
        // interpolation's error
        let worst = out
            .iter()
            .enumerate()
            .skip(4)
            .map(|(k, &y)| {
                let t = 1.5 * (k as f64 - 1.0);
                (y as f64 - 10_000.0 * (2.0 * core::f64::consts::PI * 1000.0 * t / 24_000.0).sin()).abs()
            })
            .fold(0.0, f64::max);
        assert!(worst < 20.0, "{worst}");
        // a 5 kHz tone (the decoders' top) keeps its level on the in-between points
        let mut r = To16k::new();
        let mut out = Vec::new();
        for i in 0..2400 {
            let x = (10_000.0 * (2.0 * core::f64::consts::PI * 5000.0 * i as f64 / 24_000.0).sin()) as i16;
            r.push(x, |y| out.push(y));
        }
        let worst = out
            .iter()
            .enumerate()
            .skip(4)
            .map(|(k, &y)| {
                let t = 1.5 * (k as f64 - 1.0);
                (y as f64 - 10_000.0 * (2.0 * core::f64::consts::PI * 5000.0 * t / 24_000.0).sin()).abs()
            })
            .fold(0.0, f64::max);
        assert!(worst < 700.0, "{worst}"); // the mean was 2,100 off
        let mut dc = To16k::new();
        let mut d = Vec::new();
        for _ in 0..12 {
            dc.push(-1234, |y| d.push(y));
        }
        assert_eq!(d.len(), 8);
        assert_eq!(d[2..], [-1234; 6]);
    }

    #[test]
    fn ring_in_order_drops_the_newest_and_counts() {
        let r = Ring::<8>::new();
        assert_eq!(r.pop(), None);
        for i in 0..10 {
            r.push(i);
        }
        assert_eq!(r.level(), 8);
        assert_eq!(r.dropped.load(Relaxed), 2);
        assert_eq!((0..8).map(|_| r.pop().unwrap()).collect::<Vec<_>>(), (0..8).collect::<Vec<i16>>());
        r.push(-5);
        r.clear();
        assert_eq!(r.level(), 0);
    }

    /// The DSP task's 128 samples each 8 ms against a host taking a packet each ms, with the radio's clock 0.1 %
    /// fast or slow: the ring settles near its target, never empties nor fills, and the packets carry it all.
    #[test]
    fn the_pacer_follows_either_clock() {
        for ppm in [-1000i64, 0, 1000] {
            let ring = Ring::<RING>::new();
            let mut p = Pacer::new();
            let (mut made, mut sent_samples, mut silent) = (0i64, 0usize, 0usize);
            let mut pkt = [0u8; MAX_PACKET];
            let mut lo = usize::MAX;
            let mut hi = 0;
            for ms in 0..60_000i64 {
                // samples the radio has made by now, in blocks of 128
                let due = (ms * 16 * (1_000_000 + ppm) / 1_000_000) / 128 * 128;
                while made < due {
                    ring.push(1);
                    made += 1;
                }
                let n = fill(&ring, &mut p, &mut pkt) / 2;
                if pkt[..2 * n].iter().all(|&b| b == 0) {
                    silent += 1;
                } else {
                    sent_samples += n;
                }
                if ms > 5_000 {
                    lo = lo.min(ring.level());
                    hi = hi.max(ring.level());
                }
            }
            assert_eq!(ring.short.load(Relaxed), 0, "{ppm}: ran dry");
            assert_eq!(ring.dropped.load(Relaxed), 0, "{ppm}: overflowed");
            assert!(lo > 16 && hi < RING - 16, "{ppm}: {lo}..{hi}");
            assert!(silent < 30, "{ppm}: {silent} silent packets while priming");
            assert!((made as usize - sent_samples) < RING, "{ppm}");
        }
    }

    #[test]
    fn out_stats() {
        let s = OutStats::new();
        s.packet(&[0x10, 0x00, 0x00, 0x80]);
        assert_eq!(s.packets.load(Relaxed), 1);
        assert_eq!(s.bytes.load(Relaxed), 4);
        assert_eq!(s.peak.load(Relaxed), 32768);
    }
}
