//! Bluetooth / Link OTA staging in SPI flash (`0x301000..0x3FE000`, inside `UPDATE_AREA`).
//!
//! `0x300000..0x300FFF` is deliberately left untouched so the stock bootloader's broken `0xA55A` handler
//! never triggers. Each 4 KB sector holds two 2 KB chunks, programmed with SAFE-1.4 page read-back verification.

use crate::io::Flash;
use crate::{Nor, NorError, Result, SECTOR};
#[cfg(target_arch = "arm")]
use ferrite_core::ota::APP_BASE;
use ferrite_core::ota::{
    check_image_header, err, DetoolsDecoder, CHUNK_SIZE, MAX_IMAGE, MIN_FLASH_BYTES, SPI_BASE, SPI_END,
};
use ferrite_core::sha256::Sha256;

/// Read-only XIP slice of the currently running MCU application image (`0x08003000..0x08100000`) on ARM.
#[cfg(target_arch = "arm")]
fn current_mcu_image() -> &'static [u8] {
    // SAFETY: AT32F403A 1 MB internal flash is mapped read-only at 0x08000000..0x08100000.
    unsafe { core::slice::from_raw_parts(APP_BASE as *const u8, MAX_IMAGE) }
}

#[cfg(not(target_arch = "arm"))]
fn current_mcu_image() -> &'static [u8] {
    &[]
}

/// Whether the mounted SPI flash is large enough to hold a staged OTA image (≥ 4 MB).
pub fn flash_ok<N: Nor>(f: &Flash<N>) -> bool {
    f.nor().size() >= MIN_FLASH_BYTES
}

/// Erases the 4 KB SPI sector containing chunk `idx` at `base_addr` when starting an even 2 KB chunk (if not blank).
pub fn erase_chunk<N: Nor>(f: &Flash<N>, base_addr: u32, idx: u16) -> Result {
    if !flash_ok(f) || (base_addr & (SECTOR - 1)) != 0 {
        return Err(NorError);
    }
    if !idx.is_multiple_of(2) {
        return Ok(());
    }
    let addr = base_addr.checked_add((idx as u32) * (CHUNK_SIZE as u32)).ok_or(NorError)?;
    if addr < SPI_BASE || addr + SECTOR > SPI_END {
        return Err(NorError);
    }
    if !f.blank(addr, SECTOR)? {
        f.erase(addr)?;
    }
    Ok(())
}

/// Programs a page slice (at `off` inside chunk `idx` at `base_addr`) with SAFE-1.4 read-back verification.
pub fn program_chunk_slice<N: Nor>(f: &Flash<N>, base_addr: u32, idx: u16, off: usize, data: &[u8]) -> Result {
    if !flash_ok(f) || off + data.len() > CHUNK_SIZE {
        return Err(NorError);
    }
    let addr = base_addr
        .checked_add((idx as u32) * (CHUNK_SIZE as u32))
        .and_then(|a| a.checked_add(off as u32))
        .ok_or(NorError)?;
    if addr < SPI_BASE || addr + data.len() as u32 > SPI_END {
        return Err(NorError);
    }
    f.program(addr, data)
}

/// Applies a tail-staged `detools` sequential heatshrink patch at `patch_base..patch_base+patch_len` against
/// the running MCU flash (`0x08003000..`), writing the reconstructed full image to `SPI_BASE..SPI_BASE+raw_len`.
pub fn apply_detools_patch<N: Nor>(
    f: &Flash<N>,
    patch_base: u32,
    patch_len: u32,
    raw_len: u32,
) -> core::result::Result<(), u8> {
    apply_detools_patch_with_base(f, current_mcu_image(), patch_base, patch_len, raw_len)
}

pub fn apply_detools_patch_with_base<N: Nor>(
    f: &Flash<N>,
    old: &[u8],
    patch_base: u32,
    patch_len: u32,
    raw_len: u32,
) -> core::result::Result<(), u8> {
    if !flash_ok(f) || patch_len == 0 || raw_len == 0 || (raw_len as usize) > MAX_IMAGE {
        return Err(err::BAD_HEADER);
    }
    let patch_end = patch_base.checked_add(patch_len).ok_or(err::BAD_CHUNK)?;
    if patch_base < SPI_BASE || patch_end > SPI_END || (patch_base & (SECTOR - 1)) != 0 {
        return Err(err::BAD_CHUNK);
    }

    // Buffered sequential SPI reader over patch_base..patch_end.
    struct PatchReader<'a, N: Nor> {
        f: &'a Flash<N>,
        addr: u32,
        end: u32,
        buf: [u8; 256],
        pos: usize,
        len: usize,
        spi_err: bool,
    }
    impl<N: Nor> PatchReader<'_, N> {
        fn next(&mut self) -> Option<u8> {
            if self.pos >= self.len {
                if self.addr >= self.end {
                    return None;
                }
                let n = (self.end - self.addr).min(self.buf.len() as u32) as usize;
                if self.f.raw_read(self.addr, &mut self.buf[..n]).is_err() {
                    self.spi_err = true;
                    return None;
                }
                self.addr += n as u32;
                self.pos = 0;
                self.len = n;
            }
            let b = self.buf[self.pos];
            self.pos += 1;
            Some(b)
        }
        /// Current SPI address of the next unread patch byte (lower bound for safe sector erases).
        fn unread_addr(&self) -> u32 {
            self.addr - (self.len - self.pos) as u32
        }
    }

    let mut pr = PatchReader {
        f,
        addr: patch_base,
        end: patch_end,
        buf: [0u8; 256],
        pos: 0,
        len: 0,
        spi_err: false,
    };

    // Track consumed bytes rather than the SPI read cursor, which can be a page ahead.
    let unread = core::cell::Cell::new(patch_base);
    let mut decoder = DetoolsDecoder::new(
        old,
        || {
            let byte = pr.next();
            unread.set(pr.unread_addr());
            byte
        },
        raw_len as usize,
    )?;

    let mut out_off = 0u32;
    let mut page = [0; 256];
    let mut erased_until = SPI_BASE;

    fn flush_page<N: Nor>(
        f: &Flash<N>,
        out_addr: u32,
        data: &[u8],
        unread_addr: u32,
        patch_end: u32,
        erased_until: &mut u32,
    ) -> core::result::Result<(), u8> {
        const BLOCK_64K: u32 = 65_536;
        let sector = out_addr & !(SECTOR - 1);
        if (out_addr & (SECTOR - 1)) == 0 {
            // Hard invariant: never erase a sector that still holds unread patch bytes!
            if unread_addr < patch_end && sector + SECTOR > unread_addr && sector < patch_end {
                return Err(err::BAD_CHUNK);
            }
            // Always yield at least once per 4 KB sector so executor.poll() returns to feed WDT and service Link/UI.
            N::pause();
            if sector >= *erased_until {
                // Use 64 KB block erase (0xD8) on 64 KB aligned boundaries inside SPI_BASE..SPI_END when the entire
                // 64 KB block is free of unread patch bytes (automatically skips 0x300000..0x30FFFF and tail overlap).
                let can_block64 = (sector & (BLOCK_64K - 1)) == 0
                    && sector + BLOCK_64K <= SPI_END
                    && (sector + BLOCK_64K <= unread_addr || sector >= patch_end);
                if can_block64 && f.erase_block64(sector).is_ok() {
                    *erased_until = sector + BLOCK_64K;
                } else if !f.blank(sector, SECTOR).map_err(|_| err::SPI_ERROR)? {
                    f.erase(sector).map_err(|_| err::SPI_ERROR)?;
                }
            }
        }
        f.program(out_addr, data).map_err(|_| err::SPI_ERROR)
    }

    loop {
        let len = decoder.read(&mut page)?;
        if len == 0 {
            break;
        }
        flush_page(f, SPI_BASE + out_off, &page[..len], unread.get(), patch_end, &mut erased_until)?;
        out_off += len as u32;
    }
    Ok(())
}

/// Verifies the staged plaintext MCU image at [`SPI_BASE`] (yielding every 8 KB so WDT and Link stay responsive):
/// 1. Checks the first 2 KB header (SP, Reset vector, both `"RT-950      "` model tags).
/// 2. Reads back all `raw_len` bytes and verifies SHA-256 equals `expected_sha`.
pub fn verify_async<N: Nor>(f: &Flash<N>, raw_len: u32, expected_sha: &[u8; 32]) -> core::result::Result<(), u8> {
    if !flash_ok(f) {
        return Err(err::FLASH_TOO_SMALL);
    }
    if raw_len == 0 || (raw_len as usize) > MAX_IMAGE {
        return Err(err::BAD_HEADER);
    }
    let mut sha = Sha256::new();
    let first_n = (raw_len as usize).min(2048);
    {
        // Keep the 2 KB header buffer out of the async state machine across awaits.
        let mut first = [0u8; 2048];
        f.raw_read(SPI_BASE, &mut first[..first_n]).map_err(|_| err::SPI_ERROR)?;
        if !check_image_header(&first[..first_n], raw_len) {
            return Err(err::BAD_HEADER);
        }
        sha.update(&first[..first_n]);
    }
    let mut off = first_n as u32;
    let mut buf = [0u8; 256];
    let mut pages = 0u32;
    while off < raw_len {
        let n = (raw_len - off).min(buf.len() as u32) as usize;
        f.raw_read(SPI_BASE + off, &mut buf[..n]).map_err(|_| err::SPI_ERROR)?;
        sha.update(&buf[..n]);
        off += n as u32;
        pages += 1;
        if (pages & 31) == 0 {
            N::pause();
        }
    }
    if &sha.finish() != expected_sha {
        return Err(err::BAD_SHA256);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_core::ota::{patch_spi_base, DETOOLS_HDR_SEQ_HEATSHRINK, HS_LOOKAHEAD_SZ2, HS_WINDOW_SZ2};

    struct OtaSimFlash {
        mem: std::vec::Vec<u8>,
        erases_4k: usize,
        erases_64k: usize,
        fail_program: Option<u32>,
    }
    impl OtaSimFlash {
        fn new() -> Self {
            Self { mem: std::vec![0xFF; MIN_FLASH_BYTES as usize], erases_4k: 0, erases_64k: 0, fail_program: None }
        }
    }
    impl Nor for OtaSimFlash {
        fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result {
            let a = addr as usize;
            buf.copy_from_slice(&self.mem[a..a + buf.len()]);
            Ok(())
        }
        fn start_program(&mut self, addr: u32, data: &[u8]) -> Result {
            let end = addr + data.len() as u32;
            assert!((addr >= SPI_BASE && end <= SPI_END)
                || ferrite_core::layout::WRITABLE.iter().any(|r| addr >= r.start && end <= r.end));
            if self.fail_program == Some(addr) {
                return Err(NorError);
            }
            let a = addr as usize;
            for (d, &b) in self.mem[a..a + data.len()].iter_mut().zip(data) {
                *d &= b;
            }
            Ok(())
        }
        fn start_erase(&mut self, addr: u32) -> Result {
            assert_eq!(addr & (SECTOR - 1), 0);
            assert!((addr >= SPI_BASE && addr + SECTOR <= SPI_END)
                || ferrite_core::layout::WRITABLE.iter().any(|r| addr >= r.start && addr + SECTOR <= r.end));
            let a = addr as usize;
            self.mem[a..a + SECTOR as usize].fill(0xFF);
            if addr >= SPI_BASE {
                self.erases_4k += 1;
            }
            Ok(())
        }
        fn start_erase_block64(&mut self, addr: u32) -> Result {
            assert!(addr >= SPI_BASE && addr + 65_536 <= SPI_END && (addr & 0xFFFF) == 0);
            let a = addr as usize;
            self.mem[a..a + 65_536].fill(0xFF);
            self.erases_64k += 1;
            Ok(())
        }
        fn busy(&mut self) -> Result<bool> { Ok(false) }
        fn pause() {}
        async fn pause_async() {}
        fn size(&self) -> u32 { self.mem.len() as u32 }
    }

    #[test]
    fn confirms_ota_chunks_only_after_write_and_rewinds_a_failed_half_sector() {
        use ferrite_app::{data::Data, ota::with_ota_mut, radio_data::RadioData};
        use ferrite_core::ota::{algo, err, BeginReq, ChunkBeginReq, MAX_VER_LEN};

        let store = crate::FlashStore::mount(OtaSimFlash::new(), RadioData::new());
        store.set_deferred(true);
        assert!(store.ota_enter());
        let len = CHUNK_SIZE as u16;
        with_ota_mut(&store, |arena| {
            let req = BeginReq {
                raw_len: 2 * CHUNK_SIZE as u32,
                sha256: [0; 32],
                chunk_size: len,
                algo: algo::RAW,
                ver_len: 0,
                ver: [0; MAX_VER_LEN],
                patch_len: 0,
            };
            arena.state.begin(&req, 0);
            assert!(arena.state.confirm(1));
            arena.stage_buf.fill(0xA5);
        });

        let result = |idx| with_ota_mut(&store, |arena| arena.state.chunk_result(idx, 2)).flatten();
        let write = |idx| {
            store.ota_write_chunk(SPI_BASE, idx, len).unwrap();
            assert!(store.ota_busy());
            assert_eq!(result(idx), None);
            let ok = store.run(store.next_job().unwrap());
            assert!(!store.ota_busy());
            ok
        };

        assert!(write(0));
        assert_eq!(result(0), Some(Ok(1)));
        assert_eq!(result(0), Some(Ok(1))); // a lost CHUNK_END reply is safe to ask for again
        store.nor().fail_program = Some(SPI_BASE + CHUNK_SIZE as u32);
        assert!(!write(1));
        assert_eq!(result(0), None);
        assert_eq!(result(1), Some(Err(err::RETRY_SECTOR)));
        assert_eq!(with_ota_mut(&store, |arena| arena.state.state), Some(ferrite_core::ota::state::AUTHORIZED));

        store.nor().fail_program = None;
        with_ota_mut(&store, |arena| {
            let mut req = ChunkBeginReq { idx: 1, comp_len: len, raw_len: len, flags: algo::RAW, raw_crc32: 0 };
            assert_eq!(arena.state.chunk_begin(req, 3), Err(err::RETRY_SECTOR));
            req.idx = 0;
            assert_eq!(arena.state.chunk_begin(req, 3), Ok(()));
        });
        assert!(write(0));
        assert!(write(1));
        assert_eq!(result(1), Some(Ok(2)));
        assert_eq!(with_ota_mut(&store, |arena| arena.state.state), Some(ferrite_core::ota::state::VERIFYING));
        assert_eq!(store.nor().erases_4k, 1);
    }

    #[test]
    fn apply_detools_patch_staged_at_tail_roundtrips() {
        // Minimal valid detools sequential heatshrink patch:
        // old = [10, 20, 30, 40, ...], new = [11, 22, 33, 44, ... 512 bytes]
        let old = [0x10u8; 512];
        let mut new = [0x10u8; 512];
        for i in 0..512 {
            new[i] = old[i].wrapping_add((i & 7) as u8);
        }
        // Build detools stream: diff_sz=512 (0x80, 0x08), 512 diff bytes, heatshrink literals
        let mut stream = std::vec::Vec::new();
        stream.push(0x80);
        stream.push(0x08); // 512 = 0 | (8 << 6)
        for i in 0..512 {
            stream.push((i & 7) as u8);
        }
        // Heatshrink literal-only encoding (1-bit tag 1 + 8-bit literal)
        let mut patch = std::vec![DETOOLS_HDR_SEQ_HEATSHRINK, 0x80, 0x08, HS_WINDOW_SZ2, HS_LOOKAHEAD_SZ2];
        let mut bit_buf = 0u32;
        let mut bit_cnt = 0u8;
        for b in stream {
            bit_buf = (bit_buf << 9) | 0x100 | (b as u32);
            bit_cnt += 9;
            while bit_cnt >= 8 {
                bit_cnt -= 8;
                patch.push(((bit_buf >> bit_cnt) & 0xFF) as u8);
            }
        }
        if bit_cnt > 0 {
            patch.push(((bit_buf << (8 - bit_cnt)) & 0xFF) as u8);
        }

        let mut overlapping = OtaSimFlash::new();
        let start = SPI_BASE as usize;
        overlapping.mem[start..start + patch.len()].copy_from_slice(&patch);
        let overlapping = Flash::new(overlapping);
        assert_eq!(
            apply_detools_patch_with_base(&overlapping, &old, SPI_BASE, patch.len() as u32, 512),
            Err(err::BAD_CHUNK)
        );
        assert_eq!(&overlapping.nor().mem[start..start + patch.len()], patch.as_slice());

        let f = Flash::new(OtaSimFlash::new());
        let pbase = patch_spi_base(patch.len() as u32).unwrap();
        erase_chunk(&f, pbase, 0).unwrap();
        for (i, page) in patch.chunks(256).enumerate() {
            program_chunk_slice(&f, pbase, 0, i * 256, page).unwrap();
        }
        apply_detools_patch_with_base(&f, &old, pbase, patch.len() as u32, 512).unwrap();

        let mut got = [0u8; 512];
        f.raw_read(SPI_BASE, &mut got).unwrap();
        assert_eq!(got, new);
    }

    #[test]
    fn apply_detools_uses_64k_block_erase_past_0x310000() {
        // 132 KB image spans 0x301000..0x322000: 0x301000..0x30FFFF uses 4 KB erases, 0x310000..0x31FFFF uses 64 KB!
        const LEN: usize = 132 * 1024;
        let old = std::vec![0x55u8; LEN];
        // Build detools varint for LEN = 135168 (0x21000): 6 bits + 7 bits + 7 bits = 0x80, 0x80, 0x10?
        // Encode unsigned detools size:
        let mut sz = std::vec::Vec::new();
        let mut v = LEN;
        let mut b = (v & 0x3F) as u8;
        v >>= 6;
        if v > 0 { b |= 0x80; }
        sz.push(b);
        while v > 0 {
            let mut nb = (v & 0x7F) as u8;
            v >>= 7;
            if v > 0 { nb |= 0x80; }
            sz.push(nb);
        }
        // Heatshrink stream: sz bytes (diff_sz = LEN) + 1 zero literal + backreferences of length 16, dist 1
        let mut patch = std::vec![DETOOLS_HDR_SEQ_HEATSHRINK];
        patch.extend_from_slice(&sz);
        patch.push(HS_WINDOW_SZ2);
        patch.push(HS_LOOKAHEAD_SZ2);
        let mut bit_buf = 0u32;
        let mut bit_cnt = 0u8;
        let mut push_bits = |val: u32, n: u8, out: &mut std::vec::Vec<u8>| {
            bit_buf = (bit_buf << n) | (val & ((1 << n) - 1));
            bit_cnt += n;
            while bit_cnt >= 8 {
                bit_cnt -= 8;
                out.push(((bit_buf >> bit_cnt) & 0xFF) as u8);
            }
        };
        for &sb in &sz {
            push_bits(0x100 | sb as u32, 9, &mut patch);
        }
        // First zero diff byte as literal, then (LEN - 1) zeros as heatshrink backrefs (dist=1 => 0, len=16 => 15)
        push_bits(0x100, 9, &mut patch);
        let mut rem = LEN - 1;
        while rem > 0 {
            let take = rem.min(16);
            push_bits(0, 1, &mut patch); // backref tag
            push_bits(0, HS_WINDOW_SZ2, &mut patch); // dist - 1 = 0
            push_bits((take - 1) as u32, HS_LOOKAHEAD_SZ2, &mut patch);
            rem -= take;
        }
        if bit_cnt > 0 {
            patch.push(((bit_buf << (8 - bit_cnt)) & 0xFF) as u8);
        }

        let mut sim = OtaSimFlash::new();
        // Fill target region with non-blank data so erases actually run; put sentinel at 0x300000
        sim.mem[0x300000..0x301000].fill(0xAA);
        sim.mem[SPI_BASE as usize..SPI_BASE as usize + LEN].fill(0x11);
        let f = Flash::new(sim);
        let pbase = patch_spi_base(patch.len() as u32).unwrap();
        for (idx, chunk) in patch.chunks(CHUNK_SIZE).enumerate() {
            erase_chunk(&f, pbase, idx as u16).unwrap();
            for (pi, page) in chunk.chunks(256).enumerate() {
                program_chunk_slice(&f, pbase, idx as u16, pi * 256, page).unwrap();
            }
        }
        apply_detools_patch_with_base(&f, &old, pbase, patch.len() as u32, LEN as u32).unwrap();

        let mut got = std::vec![0u8; LEN];
        f.raw_read(SPI_BASE, &mut got).unwrap();
        assert_eq!(got, old);
        assert_eq!(f.nor().erases_64k, 2, "expected 64 KB block erases at 0x310000 and 0x320000");
        assert!(f.nor().mem[0x300000..0x301000].iter().all(|&b| b == 0xAA), "0x300000 must stay untouched");
    }
}
