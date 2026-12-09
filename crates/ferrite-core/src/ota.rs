//! Bluetooth / Link OTA firmware staging protocol and 2 KB chunked Heatshrink codec.
//!
//! The RT-950 Pro's stock bootloader (Ver 1.0) has a broken SPI update handler when `0xA55A` is written at
//! `0x300000`. Instead, Ferrite stages the verified plaintext MCU image at [`SPI_BASE`] (`0x301000`, leaving
//! `0x300000` untouched so the stock bootloader never triggers), verifies the full SHA-256 and image header
//! plus real-time battery level, and flashes `0x08003000` up from SRAM before resetting.

use crate::layout::UPDATE_AREA;

/// One OTA chunk is 2 KB (half a 4 KB SPI sector, matching one AT32F403A MCU flash page) to keep SRAM usage low.
pub const CHUNK_SIZE: usize = 2048;
/// Maximum MCU application image size (1,012 KB: `0x08003000..0x08100000`).
pub const MAX_IMAGE: usize = 1012 * 1024;
/// Maximum number of 2 KB chunks in an image (`MAX_IMAGE / CHUNK_SIZE`).
pub const MAX_CHUNKS: usize = MAX_IMAGE / CHUNK_SIZE;
/// Bitmap length in bytes to track up to [`MAX_CHUNKS`] chunks.
pub const BITMAP_BYTES: usize = MAX_CHUNKS.div_ceil(8);
/// Maximum compressed/raw bytes per `CHUNK_DATA` Link frame (1 op + 2 idx + 2 off + 224 = 229 <= 240).
pub const FRAG_MAX: usize = 224;
/// First SPI sector of the staged plaintext MCU image (`0x300000..0x300FFF` stays untouched/erased).
pub const SPI_BASE: u32 = UPDATE_AREA.start + 4096;
/// Exclusive end of the staged image area (`0x301000 + 1012 KB = 0x3FE000 <= 0x400000`).
pub const SPI_END: u32 = SPI_BASE + MAX_IMAGE as u32;
/// Minimum SPI flash chip size required for OTA staging (4 MB).
pub const MIN_FLASH_BYTES: u32 = 4 << 20;
/// Hard firmware battery floor (%) required to start or commit an OTA flash.
pub const MIN_BATTERY_PCT: u8 = 30;
/// Maximum time (ms) to wait for physical confirmation on the radio.
pub const CONFIRM_TIMEOUT_MS: u32 = 60_000;
/// Maximum idle time (ms) without OTA traffic before auto-exiting exclusive mode.
pub const IDLE_TIMEOUT_MS: u32 = 180_000;
/// Maximum version string length carried in `BEGIN`.
pub const MAX_VER_LEN: usize = 24;

pub const APP_BASE: u32 = 0x0800_3000;
pub const MODEL_OFF: usize = 0x3E0;
pub const MODEL_OFF_BOOT: usize = 0x7E0;
pub const MODEL_TAG: &[u8; 12] = b"RT-950      ";

const _: () = assert!(SPI_END <= UPDATE_AREA.end);
const _: () = assert!(MAX_CHUNKS == 506);
const _: () = assert!(BITMAP_BYTES == 64);

/// `msg::OTA` sub-operations.
pub mod op {
    pub const BEGIN: u8 = 0x00;
    pub const STATUS: u8 = 0x01;
    pub const CHUNK_BEGIN: u8 = 0x02;
    pub const CHUNK_DATA: u8 = 0x03;
    pub const CHUNK_END: u8 = 0x04;
    // 0x05 was COMMIT. Leave it unassigned.
    pub const ABORT: u8 = 0x06;
    /// Same payload as `CHUNK_DATA`, but the radio sends no reply frame (pipelined inside a chunk; `CHUNK_END` verifies CRC-32).
    pub const CHUNK_DATA_NOACK: u8 = 0x07;
    /// SHA-256 of a bounded range of the running MCU application image (offset and length, little-endian u32).
    pub const IMAGE_HASH: u8 = 0x08;
    /// Read capabilities and the delta base fingerprint without opening an OTA session.
    pub const CAPABILITIES: u8 = 0x09;
}

/// Number of leading bytes of the MCU image (`0x08003000..`) hashed to produce the 8-byte base fingerprint.
pub const BASE_FP_LEN: usize = 65_536;

/// Feature flags returned as the optional 4th byte of `BEGIN` response.
pub mod caps {
    pub const NOACK_DATA: u8 = 1 << 0;
    /// Radio accepts `algo::DETOOLS` patches against its running MCU flash and returns an 8-byte
    /// base fingerprint in `BEGIN` response bytes `4..12`.
    pub const DELTA: u8 = 1 << 1;
    pub const AUTO_STATUS: u8 = 1 << 2;
}

/// Device OTA session states reported by `STATUS`.
pub mod state {
    pub const IDLE: u8 = 0;
    pub const WAIT_CONFIRM: u8 = 1;
    pub const AUTHORIZED: u8 = 2;
    pub const REJECTED: u8 = 3;
    pub const FLASHING: u8 = 4;
    pub const VERIFYING: u8 = 5;
    pub const FAILED: u8 = 6;
}

/// Compression / delta algorithm identifiers.
pub mod algo {
    pub const RAW: u8 = 0;
    /// Per-chunk Heatshrink (`W=10, L=4`) compression (reuses the same decoder as `DETOOLS`).
    pub const HEATSHRINK: u8 = 1;
    /// Standard `detools` sequential bsdiff + heatshrink whole-image patch, tail-staged in `UPDATE_AREA`.
    pub const DETOOLS: u8 = 2;
}

/// Detailed OTA error codes carried in OTA responses.
pub mod err {
    pub const NONE: u8 = 0;
    pub const LOW_BATTERY: u8 = 1;
    pub const BAD_SHA256: u8 = 2;
    pub const BAD_HEADER: u8 = 3;
    pub const INCOMPLETE: u8 = 4;
    pub const SPI_ERROR: u8 = 5;
    pub const NOT_AUTHORIZED: u8 = 6;
    pub const BAD_CHUNK: u8 = 7;
    pub const FLASH_TOO_SMALL: u8 = 8;
    pub const TIMEOUT: u8 = 9;
    pub const USER_CANCELLED: u8 = 10;
    /// Failed SPI write invalidated both halves of its 4 KB sector.
    pub const RETRY_SECTOR: u8 = 11;
}

/// Number of 2 KB chunks for an image of `raw_len` bytes.
pub const fn chunk_count(raw_len: u32) -> u16 {
    ((raw_len as usize).div_ceil(CHUNK_SIZE)) as u16
}

/// Expected uncompressed length of chunk `idx` in an image of `raw_len` bytes.
pub const fn chunk_raw_len(raw_len: u32, idx: u16) -> usize {
    let off = (idx as usize) * CHUNK_SIZE;
    if off >= raw_len as usize {
        0
    } else {
        let rem = raw_len as usize - off;
        if rem < CHUNK_SIZE { rem } else { CHUNK_SIZE }
    }
}

/// SPI flash address for chunk `idx`.
pub const fn chunk_spi_addr(idx: u16) -> u32 {
    SPI_BASE + (idx as u32) * (CHUNK_SIZE as u32)
}

/// Bitmap helpers for tracking written 2 KB chunks.
pub fn bitmap_get(map: &[u8; BITMAP_BYTES], idx: u16) -> bool {
    let i = idx as usize;
    i < MAX_CHUNKS && (map[i / 8] & (1 << (i % 8))) != 0
}

pub fn bitmap_set(map: &mut [u8; BITMAP_BYTES], idx: u16) {
    let i = idx as usize;
    if i < MAX_CHUNKS {
        map[i / 8] |= 1 << (i % 8);
    }
}

pub fn bitmap_count(map: &[u8; BITMAP_BYTES], total: u16) -> u16 {
    let mut n = 0u16;
    for i in 0..total.min(MAX_CHUNKS as u16) {
        if bitmap_get(map, i) {
            n += 1;
        }
    }
    n
}

/// Checks the first 2 KB chunk of an unpacked plaintext MCU image before committing to MCU flash.
pub fn check_image_header(first_chunk: &[u8], total_len: u32) -> bool {
    let len = total_len as usize;
    if len < MODEL_OFF_BOOT + MODEL_TAG.len() || len > MAX_IMAGE || first_chunk.len() < MODEL_OFF_BOOT + MODEL_TAG.len() {
        return false;
    }
    let sp = u32::from_le_bytes([first_chunk[0], first_chunk[1], first_chunk[2], first_chunk[3]]);
    let reset = u32::from_le_bytes([first_chunk[4], first_chunk[5], first_chunk[6], first_chunk[7]]);
    if sp & 0x2FFE_0000 != 0x2000_0000 {
        return false;
    }
    let r = reset & !1;
    if reset & 1 == 0 || r < APP_BASE || (r as u64) >= (APP_BASE as u64) + (len as u64) {
        return false;
    }
    if &first_chunk[MODEL_OFF..MODEL_OFF + 12] != MODEL_TAG {
        return false;
    }
    if &first_chunk[MODEL_OFF_BOOT..MODEL_OFF_BOOT + 12] != MODEL_TAG {
        return false;
    }
    true
}

// ---- Protocol payload codecs ----

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeginReq {
    pub raw_len: u32,
    pub sha256: [u8; 32],
    pub chunk_size: u16,
    pub algo: u8,
    pub ver_len: u8,
    pub ver: [u8; MAX_VER_LEN],
    /// Non-zero only for `algo::DETOOLS`: length of the tail-staged whole-image patch in bytes.
    pub patch_len: u32,
}

impl BeginReq {
    pub fn version_str(&self) -> &str {
        let n = (self.ver_len as usize).min(MAX_VER_LEN);
        core::str::from_utf8(&self.ver[..n]).unwrap_or("")
    }
}

/// Tail-aligned SPI base address for a `DETOOLS` patch of `patch_len` bytes inside `SPI_BASE..SPI_END`.
pub const fn patch_spi_base(patch_len: u32) -> Option<u32> {
    if patch_len == 0 || patch_len > (SPI_END - SPI_BASE) {
        return None;
    }
    let aligned = (patch_len + 4095) & !4095;
    if aligned > (SPI_END - SPI_BASE) {
        return None;
    }
    Some(SPI_END - aligned)
}

/// Encodes `BEGIN` request payload into `out` (needs `41 + ver.len()` bytes, or `+ 4` when `patch_len > 0`).
pub fn encode_begin(raw_len: u32, sha256: &[u8; 32], algo: u8, ver: &str, out: &mut [u8]) -> Option<usize> {
    encode_begin_with_patch(raw_len, sha256, algo, ver, 0, out)
}

pub fn encode_begin_with_patch(
    raw_len: u32,
    sha256: &[u8; 32],
    algo: u8,
    ver: &str,
    patch_len: u32,
    out: &mut [u8],
) -> Option<usize> {
    let vb = ver.as_bytes();
    let vlen = vb.len().min(MAX_VER_LEN);
    let extra = if algo == algo::DETOOLS { 4 } else { 0 };
    let total = 1 + 4 + 32 + 2 + 1 + 1 + vlen + extra;
    if out.len() < total {
        return None;
    }
    out[0] = op::BEGIN;
    out[1..5].copy_from_slice(&raw_len.to_le_bytes());
    out[5..37].copy_from_slice(sha256);
    out[37..39].copy_from_slice(&(CHUNK_SIZE as u16).to_le_bytes());
    out[39] = algo;
    out[40] = vlen as u8;
    out[41..41 + vlen].copy_from_slice(&vb[..vlen]);
    if extra == 4 {
        out[41 + vlen..45 + vlen].copy_from_slice(&patch_len.to_le_bytes());
    }
    Some(total)
}

pub fn decode_begin(p: &[u8]) -> Option<BeginReq> {
    if p.len() < 41 || p[0] != op::BEGIN {
        return None;
    }
    let raw_len = u32::from_le_bytes([p[1], p[2], p[3], p[4]]);
    let mut sha256 = [0u8; 32];
    sha256.copy_from_slice(&p[5..37]);
    let chunk_size = u16::from_le_bytes([p[37], p[38]]);
    let algo = p[39];
    let ver_len = p[40];
    if ver_len as usize > MAX_VER_LEN {
        return None;
    }
    let base_len = 41 + ver_len as usize;
    let patch_len = if algo == algo::DETOOLS {
        if p.len() != base_len + 4 {
            return None;
        }
        u32::from_le_bytes([p[base_len], p[base_len + 1], p[base_len + 2], p[base_len + 3]])
    } else {
        if p.len() != base_len {
            return None;
        }
        0
    };
    let mut ver = [0u8; MAX_VER_LEN];
    ver[..ver_len as usize].copy_from_slice(&p[41..base_len]);
    Some(BeginReq { raw_len, sha256, chunk_size, algo, ver_len, ver, patch_len })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkBeginReq {
    pub idx: u16,
    pub comp_len: u16,
    pub raw_len: u16,
    pub flags: u8,
    pub raw_crc32: u32,
}

pub fn encode_chunk_begin(req: ChunkBeginReq) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[0] = op::CHUNK_BEGIN;
    b[1..3].copy_from_slice(&req.idx.to_le_bytes());
    b[3..5].copy_from_slice(&req.comp_len.to_le_bytes());
    b[5..7].copy_from_slice(&req.raw_len.to_le_bytes());
    b[7] = req.flags;
    b[8..12].copy_from_slice(&req.raw_crc32.to_le_bytes());
    b
}

pub fn decode_chunk_begin(p: &[u8]) -> Option<ChunkBeginReq> {
    if p.len() != 12 || p[0] != op::CHUNK_BEGIN {
        return None;
    }
    Some(ChunkBeginReq {
        idx: u16::from_le_bytes([p[1], p[2]]),
        comp_len: u16::from_le_bytes([p[3], p[4]]),
        raw_len: u16::from_le_bytes([p[5], p[6]]),
        flags: p[7],
        raw_crc32: u32::from_le_bytes([p[8], p[9], p[10], p[11]]),
    })
}

pub fn encode_chunk_data(idx: u16, off: u16, data: &[u8], no_ack: bool, out: &mut [u8]) -> Option<usize> {
    if data.is_empty() || data.len() > FRAG_MAX || out.len() < 5 + data.len() {
        return None;
    }
    out[0] = if no_ack { op::CHUNK_DATA_NOACK } else { op::CHUNK_DATA };
    out[1..3].copy_from_slice(&idx.to_le_bytes());
    out[3..5].copy_from_slice(&off.to_le_bytes());
    out[5..5 + data.len()].copy_from_slice(data);
    Some(5 + data.len())
}

pub fn decode_chunk_data(p: &[u8]) -> Option<(u16, u16, &[u8])> {
    if p.len() < 6 || (p[0] != op::CHUNK_DATA && p[0] != op::CHUNK_DATA_NOACK) {
        return None;
    }
    let idx = u16::from_le_bytes([p[1], p[2]]);
    let off = u16::from_le_bytes([p[3], p[4]]);
    let data = &p[5..];
    if data.len() > FRAG_MAX {
        return None;
    }
    Some((idx, off, data))
}

pub fn encode_chunk_end(idx: u16) -> [u8; 3] {
    let mut b = [0u8; 3];
    b[0] = op::CHUNK_END;
    b[1..3].copy_from_slice(&idx.to_le_bytes());
    b
}

pub fn decode_chunk_end(p: &[u8]) -> Option<u16> {
    if p.len() != 3 || p[0] != op::CHUNK_END {
        return None;
    }
    Some(u16::from_le_bytes([p[1], p[2]]))
}

/// Decompresses a heatshrink (`W=10, L=4`) block from `src` into exactly `dst.len()` bytes.
/// Returns `Some(dst.len())` on success, or `None` if `src` is truncated.
pub fn heatshrink_decompress(src: &[u8], dst: &mut [u8]) -> Option<usize> {
    let mut pos = 0usize;
    let mut hs = HeatshrinkReader::new(|| {
        let b = *src.get(pos)?;
        pos += 1;
        Some(b)
    });
    for b in dst.iter_mut() {
        *b = hs.next_byte()?;
    }
    Some(dst.len())
}

/// Returns the range requested by IMAGE_HASH, bounded to 64 KiB of the running application.
pub fn decode_image_hash(p: &[u8]) -> Option<core::ops::Range<usize>> {
    let [op::IMAGE_HASH, a, b, c, d, e, f, g, h] = *p else { return None };
    let start = u32::from_le_bytes([a, b, c, d]) as usize;
    let len = u32::from_le_bytes([e, f, g, h]) as usize;
    let end = start.checked_add(len)?;
    (len > 0 && len <= BASE_FP_LEN && end <= MAX_IMAGE).then_some(start..end)
}

/// Computes the 8-byte fingerprint of an unpacked MCU image (SHA-256 prefix of the first `BASE_FP_LEN` bytes).
pub fn base_fingerprint(img: &[u8]) -> [u8; 8] {
    let n = img.len().min(BASE_FP_LEN);
    let h = crate::sha256::sha256(&img[..n]);
    let mut fp = [0u8; 8];
    fp.copy_from_slice(&h[..8]);
    fp
}

// ---- Standard `detools` Sequential Patch + Heatshrink Decoder (no_std, zero heap) ----
//
// Format (Erik Moqvist's MIT-licensed `detools` sequential patch with heatshrink compression):
//   Header (uncompressed):
//     byte 0 : 0x03 (patch_type = 0 sequential, compression = 3 heatshrink)
//     varint : to_size (unpacked target image length, detools unsigned size encoding)
//     byte   : window_sz2 (fixed 10 -> 1024 B sliding window)
//     byte   : lookahead_sz2 (fixed 4 -> 1..16 B match length)
//   Body (heatshrink bitstream, MSB-first):
//     1-bit tag: 1 => 8-bit literal; 0 => window_sz2-bit (dist - 1) + lookahead_sz2-bit (len - 1)
//   Decoded bsdiff stream (repeats until `out_pos == to_size`):
//     diff_size  (unsigned detools size) -> `diff_size` bytes added to `old[old_pos..]`
//     extra_size (unsigned detools size) -> `extra_size` literal bytes
//     adjustment (signed detools size)   -> `old_pos += adjustment`

pub const DETOOLS_HDR_SEQ_HEATSHRINK: u8 = 0x03;
pub const HS_WINDOW_SZ2: u8 = 10;
pub const HS_LOOKAHEAD_SZ2: u8 = 4;
const HS_WINDOW_SIZE: usize = 1 << HS_WINDOW_SZ2;
const HS_WINDOW_MASK: usize = HS_WINDOW_SIZE - 1;

/// Streaming heatshrink decoder backed by a byte-source closure (`W=10`, `L=4`, ~1 KB RAM).
struct HeatshrinkReader<F> {
    read_byte: F,
    bit_buf: u32,
    bit_count: u8,
    window: [u8; HS_WINDOW_SIZE],
    wpos: usize,
    match_pos: usize,
    match_rem: u8,
}

impl<F: FnMut() -> Option<u8>> HeatshrinkReader<F> {
    fn new(read_byte: F) -> Self {
        Self {
            read_byte,
            bit_buf: 0,
            bit_count: 0,
            window: [0u8; HS_WINDOW_SIZE],
            wpos: 0,
            match_pos: 0,
            match_rem: 0,
        }
    }

    fn get_bits(&mut self, n: u8) -> Option<u16> {
        while self.bit_count < n {
            let b = (self.read_byte)()?;
            self.bit_buf = (self.bit_buf << 8) | (b as u32);
            self.bit_count += 8;
        }
        self.bit_count -= n;
        let mask = (1u32 << n) - 1;
        Some(((self.bit_buf >> self.bit_count) & mask) as u16)
    }

    fn next_byte(&mut self) -> Option<u8> {
        if self.match_rem > 0 {
            let b = self.window[self.match_pos & HS_WINDOW_MASK];
            self.match_pos = (self.match_pos + 1) & HS_WINDOW_MASK;
            self.match_rem -= 1;
            self.window[self.wpos & HS_WINDOW_MASK] = b;
            self.wpos = (self.wpos + 1) & HS_WINDOW_MASK;
            return Some(b);
        }
        let tag = self.get_bits(1)?;
        if tag == 1 {
            let b = self.get_bits(8)? as u8;
            self.window[self.wpos & HS_WINDOW_MASK] = b;
            self.wpos = (self.wpos + 1) & HS_WINDOW_MASK;
            Some(b)
        } else {
            let dist = (self.get_bits(HS_WINDOW_SZ2)? as usize) + 1;
            let len = (self.get_bits(HS_LOOKAHEAD_SZ2)? as u8) + 1;
            self.match_pos = self.wpos.wrapping_sub(dist) & HS_WINDOW_MASK;
            let b = self.window[self.match_pos];
            self.match_pos = (self.match_pos + 1) & HS_WINDOW_MASK;
            self.match_rem = len - 1;
            self.window[self.wpos & HS_WINDOW_MASK] = b;
            self.wpos = (self.wpos + 1) & HS_WINDOW_MASK;
            Some(b)
        }
    }

    /// Decodes a `detools` signed/unsigned size varint (bit 7 = more, bit 6 of first byte = sign).
    fn read_size(&mut self) -> Option<i64> {
        let mut b = self.next_byte()?;
        let neg = (b & 0x40) != 0;
        let mut val = (b & 0x3F) as i64;
        let mut shift = 6u32;
        while (b & 0x80) != 0 {
            if shift >= 56 {
                return None;
            }
            b = self.next_byte()?;
            val |= ((b & 0x7F) as i64) << shift;
            shift += 7;
        }
        Some(if neg { -val } else { val })
    }
}

/// Decodes a raw (uncompressed) `detools` unsigned size varint from a byte-source closure.
fn detools_read_raw_size<F: FnMut() -> Option<u8>>(read_byte: &mut F) -> Option<usize> {
    let mut b = read_byte()?;
    if (b & 0x40) != 0 {
        return None;
    }
    let mut val = (b & 0x3F) as usize;
    let mut shift = 6u32;
    while (b & 0x80) != 0 {
        if shift >= 28 {
            return None;
        }
        b = read_byte()?;
        val |= ((b & 0x7F) as usize) << shift;
        shift += 7;
    }
    Some(val)
}

/// Produces the next bytes of a DETOOLS patch without reading ahead past the requested output.
pub struct DetoolsDecoder<'a, R> {
    old: &'a [u8],
    input: HeatshrinkReader<R>,
    old_pos: isize,
    remaining: usize,
    run: DetoolsRun,
}

enum DetoolsRun {
    NextDiff,
    Diff(usize),
    Extra(usize),
}

impl<'a, R: FnMut() -> Option<u8>> DetoolsDecoder<'a, R> {
    pub fn new(old: &'a [u8], mut source: R, expected_len: usize) -> Result<Self, u8> {
        if source() != Some(DETOOLS_HDR_SEQ_HEATSHRINK) {
            return Err(err::BAD_CHUNK);
        }
        let remaining = detools_read_raw_size(&mut source).ok_or(err::BAD_CHUNK)?;
        if remaining != expected_len || remaining == 0 || remaining > MAX_IMAGE {
            return Err(err::BAD_HEADER);
        }
        if source() != Some(HS_WINDOW_SZ2) || source() != Some(HS_LOOKAHEAD_SZ2) {
            return Err(err::BAD_CHUNK);
        }
        Ok(Self { old, input: HeatshrinkReader::new(source), old_pos: 0, remaining, run: DetoolsRun::NextDiff })
    }

    fn run_len(&mut self) -> Result<usize, u8> {
        let size = self.input.read_size().ok_or(err::BAD_CHUNK)?;
        let len = usize::try_from(size).map_err(|_| err::BAD_CHUNK)?;
        if len > self.remaining {
            return Err(err::BAD_CHUNK);
        }
        Ok(len)
    }

    /// Returns one reconstructed byte, or `None` after the declared output length.
    pub fn next_byte(&mut self) -> Result<Option<u8>, u8> {
        if self.remaining == 0 {
            return Ok(None);
        }
        loop {
            let byte = match self.run {
                DetoolsRun::NextDiff => {
                    let len = self.run_len()?;
                    if len != 0
                        && (self.old_pos < 0
                            || self.old_pos.checked_add(len as isize).is_none_or(|end| end > self.old.len() as isize))
                    {
                        return Err(err::BAD_CHUNK);
                    }
                    self.run = DetoolsRun::Diff(len);
                    continue;
                }
                DetoolsRun::Diff(0) => {
                    self.run = DetoolsRun::Extra(self.run_len()?);
                    continue;
                }
                DetoolsRun::Extra(0) => {
                    let adj = self.input.read_size().and_then(|n| isize::try_from(n).ok()).ok_or(err::BAD_CHUNK)?;
                    self.old_pos = self.old_pos.checked_add(adj).ok_or(err::BAD_CHUNK)?;
                    self.run = DetoolsRun::NextDiff;
                    continue;
                }
                DetoolsRun::Diff(len) => {
                    let diff = self.input.next_byte().ok_or(err::BAD_CHUNK)?;
                    let byte = self.old[self.old_pos as usize].wrapping_add(diff);
                    self.old_pos += 1;
                    self.run = DetoolsRun::Diff(len - 1);
                    byte
                }
                DetoolsRun::Extra(len) => {
                    let byte = self.input.next_byte().ok_or(err::BAD_CHUNK)?;
                    self.run = DetoolsRun::Extra(len - 1);
                    byte
                }
            };
            self.remaining -= 1;
            return Ok(Some(byte));
        }
    }

    /// Fills `out` or stops at the end of the reconstructed image.
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, u8> {
        let len = out.len().min(self.remaining);
        for byte in &mut out[..len] {
            *byte = self.next_byte()?.ok_or(err::BAD_CHUNK)?;
        }
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heatshrink_decompress_rejects_truncated() {
        let mut dst = [0u8; 8];
        assert!(heatshrink_decompress(&[], &mut dst).is_none());
        assert!(heatshrink_decompress(&[0xFF], &mut dst).is_none());
    }

    #[test]
    fn begin_and_chunk_codecs_roundtrip() {
        let sha = [0xABu8; 32];
        let mut buf = [0u8; 80];
        let n = encode_begin(512_000, &sha, algo::HEATSHRINK, "v0.9.11", &mut buf).unwrap();
        let req = decode_begin(&buf[..n]).unwrap();
        assert_eq!(req.raw_len, 512_000);
        assert_eq!(req.sha256, sha);
        assert_eq!(req.chunk_size, CHUNK_SIZE as u16);
        assert_eq!(req.algo, algo::HEATSHRINK);
        assert_eq!(req.version_str(), "v0.9.11");

        let cb = ChunkBeginReq { idx: 7, comp_len: 1200, raw_len: 2048, flags: algo::HEATSHRINK, raw_crc32: 0x1234_5678 };
        assert_eq!(decode_chunk_begin(&encode_chunk_begin(cb)), Some(cb));

        let mut d = [0u8; 240];
        let dn = encode_chunk_data(7, 224, &[1, 2, 3, 4], false, &mut d).unwrap();
        assert_eq!(decode_chunk_data(&d[..dn]), Some((7, 224, &[1, 2, 3, 4][..])));
        let dn2 = encode_chunk_data(7, 224, &[1, 2, 3, 4], true, &mut d).unwrap();
        assert_eq!(d[0], op::CHUNK_DATA_NOACK);
        assert_eq!(decode_chunk_data(&d[..dn2]), Some((7, 224, &[1, 2, 3, 4][..])));
        assert_eq!(decode_chunk_end(&encode_chunk_end(7)), Some(7));
    }

    #[test]
    fn image_header_validation() {
        let mut img = [0xFFu8; CHUNK_SIZE];
        img[0..4].copy_from_slice(&0x2001_8000u32.to_le_bytes());
        img[4..8].copy_from_slice(&0x0800_3801u32.to_le_bytes());
        img[MODEL_OFF..MODEL_OFF + 12].copy_from_slice(MODEL_TAG);
        img[MODEL_OFF_BOOT..MODEL_OFF_BOOT + 12].copy_from_slice(MODEL_TAG);
        assert!(check_image_header(&img, 65536));

        // Bad tag at 0x7E0
        img[MODEL_OFF_BOOT] = b'X';
        assert!(!check_image_header(&img, 65536));
    }

    #[test]
    fn running_image_hash_bounded_to_application_flash() {
        let request = |offset: u32, len: u32| {
            let mut bytes = [op::IMAGE_HASH; 9];
            bytes[1..5].copy_from_slice(&offset.to_le_bytes());
            bytes[5..].copy_from_slice(&len.to_le_bytes());
            bytes
        };
        let start = (MAX_IMAGE - BASE_FP_LEN) as u32;
        assert_eq!(decode_image_hash(&request(start, BASE_FP_LEN as u32)), Some(start as usize..MAX_IMAGE));
        assert_eq!(decode_image_hash(&request(start + 1, BASE_FP_LEN as u32)), None);
        assert_eq!(decode_image_hash(&request(0, 0)), None);
        assert_eq!(decode_image_hash(&request(0, BASE_FP_LEN as u32 + 1)), None);
        assert_eq!(decode_image_hash(&request(u32::MAX, 2)), None);
    }

    #[test]
    fn bitmap_tracking() {
        let mut map = [0u8; BITMAP_BYTES];
        assert!(!bitmap_get(&map, 0));
        bitmap_set(&mut map, 0);
        bitmap_set(&mut map, 505);
        assert!(bitmap_get(&map, 0));
        assert!(bitmap_get(&map, 505));
        assert!(!bitmap_get(&map, 1));
        assert_eq!(bitmap_count(&map, 506), 2);
    }

    #[test]
    fn detools_begin_and_heatshrink_stream_decode() {
        // Test DETOOLS BEGIN codec with patch_len
        let sha = [0x42u8; 32];
        let mut buf = [0u8; 80];
        let n = encode_begin_with_patch(850_000, &sha, algo::DETOOLS, "v0.9.11", 192_000, &mut buf).unwrap();
        let req = decode_begin(&buf[..n]).unwrap();
        assert_eq!(req.algo, algo::DETOOLS);
        assert_eq!(req.patch_len, 192_000);
        assert_eq!(patch_spi_base(192_000), Some(SPI_END - 192_512));

        // Build a tiny literal-only heatshrink-wrapped detools stream:
        // diff_size=4 (diff=[0,1,2,0]), extra_size=2 ("HI"), adj=+10, diff_size=2 ([0,0])
        let mut old = [0u8; 64];
        for (i, b) in old.iter_mut().enumerate() {
            *b = i as u8;
        }
        let body: &[u8] = &[4, 0, 1, 2, 0, 2, b'H', b'I', 10, 2, 0, 0];
        // Pack header: 0x03, to_size=8, W=10, L=4, then heatshrink literals (tag=1 + 8 bits each)
        let mut patch = [0u8; 64];
        let mut pi = 0usize;
        patch[pi] = DETOOLS_HDR_SEQ_HEATSHRINK;
        pi += 1;
        patch[pi] = 8; // to_size
        pi += 1;
        patch[pi] = HS_WINDOW_SZ2;
        pi += 1;
        patch[pi] = HS_LOOKAHEAD_SZ2;
        pi += 1;
        let mut bitbuf = 0u32;
        let mut bits = 0u8;
        for &b in body {
            bitbuf = (bitbuf << 9) | 0x100 | (b as u32);
            bits += 9;
            while bits >= 8 {
                bits -= 8;
                patch[pi] = ((bitbuf >> bits) & 0xFF) as u8;
                pi += 1;
            }
        }
        if bits > 0 {
            patch[pi] = ((bitbuf << (8 - bits)) & 0xFF) as u8;
            pi += 1;
        }

        let mut input = patch[..pi].iter().copied();
        let mut decoder = DetoolsDecoder::new(&old, || input.next(), 8).unwrap();
        let mut chunk = [0; 3];
        // Pause inside both a diff run and an extra run, then read the short tail.
        assert_eq!(decoder.read(&mut chunk), Ok(3));
        assert_eq!(chunk, [0, 2, 4]);
        assert_eq!(decoder.read(&mut chunk[..2]), Ok(2));
        assert_eq!(&chunk[..2], &[3, b'H']);
        assert_eq!(decoder.read(&mut chunk[..2]), Ok(2));
        assert_eq!(&chunk[..2], &[b'I', 14]);
        assert_eq!(decoder.read(&mut chunk), Ok(1));
        assert_eq!(chunk[0], 15);
        assert_eq!(decoder.read(&mut chunk), Ok(0));

        let mut truncated = patch[..pi - 1].iter().copied();
        let mut decoder = DetoolsDecoder::new(&old, || truncated.next(), 8).unwrap();
        assert_eq!(decoder.read(&mut [0; 8]), Err(err::BAD_CHUNK));
    }
}
