//! Device-side Bluetooth / Link OTA session state machine.
//!
//! Enforces:
//! - Physical-key-only confirmation on `BEGIN` (remote `KEY` is rejected on the confirm screen).
//! - Exclusive silent mode (`RadioCmd::OtaQuiet(true)`) while authorized: RX paused, PTT blocked, screen awake.
//! - 2 KB Heatshrink/Raw chunk assembly with CRC-32 and a 64-byte resume bitmap.
//! - Hard battery floor (`MIN_BATTERY_PCT`) and full SHA-256 + header check before committing to RAM Flasher.

use ferrite_core::ota::{
    self, algo, bitmap_count, bitmap_get, bitmap_set, chunk_count, chunk_raw_len, err, heatshrink_decompress,
    patch_spi_base, state, BITMAP_BYTES, CHUNK_SIZE, CONFIRM_TIMEOUT_MS, FRAG_MAX, IDLE_TIMEOUT_MS, MAX_IMAGE,
    MAX_VER_LEN, SPI_BASE,
};

/// Shared OTA working memory stored inside [`crate::radio_data::RadioData`] in place of `AprsLive`
/// while an OTA session is active (~4.3 KB, reusing the ~7.8 KB APRS live buffer with 0 extra static SRAM).
pub struct OtaArena {
    pub state: OtaState,
    pub rx_buf: [u8; CHUNK_SIZE],
    pub stage_buf: [u8; CHUNK_SIZE],
    pub verify_sha: [u8; 32],
}

impl Default for OtaArena {
    fn default() -> Self {
        Self::new()
    }
}

impl OtaArena {
    pub const fn new() -> Self {
        OtaArena {
            state: OtaState::new(),
            rx_buf: [0; CHUNK_SIZE],
            stage_buf: [0xFF; CHUNK_SIZE],
            verify_sha: [0; 32],
        }
    }

    pub fn chunk_data(&mut self, idx: u16, off: u16, data: &[u8], now: u32) -> Result<(), u8> {
        if self.state.active() && !self.state.parts_only && self.state.chunk_done(idx) {
            return Ok(());
        }
        if self.state.state != state::AUTHORIZED || self.state.cur_idx != Some(idx) {
            return Err(err::NOT_AUTHORIZED);
        }
        let end = (off as usize).saturating_add(data.len());
        if end > self.state.cur_comp_len as usize || end > CHUNK_SIZE {
            return Err(err::BAD_CHUNK);
        }
        self.rx_buf[off as usize..end].copy_from_slice(data);
        if (off as usize).is_multiple_of(FRAG_MAX) {
            let fi = (off as usize) / FRAG_MAX;
            let expect_len = (self.state.cur_comp_len as usize - off as usize).min(FRAG_MAX);
            if fi < 16 && data.len() == expect_len {
                self.state.cur_frag_mask |= 1u16 << fi;
            }
        }
        self.state.since_ms = now;
        Ok(())
    }

    /// Validates fragment completeness, decompresses Heatshrink from `rx_buf` into `stage_buf`,
    /// verifies CRC-32, and returns `(patch_base, raw_len)`.
    /// On `BAD_CHUNK`, returns `Err((err::BAD_CHUNK, missing_or_full_mask))` where `mask == u16::MAX`
    /// indicates a CRC/decompress failure rather than missing fragments.
    pub fn stage_ready_chunk(&mut self, idx: u16, now: u32) -> Result<(u32, u16), (u8, u16)> {
        if self.state.state != state::AUTHORIZED || self.state.cur_idx != Some(idx) {
            return Err((err::NOT_AUTHORIZED, 0));
        }
        let mask = self.state.cur_frag_mask;
        if mask != self.state.expected_frag_mask() {
            return Err((err::BAD_CHUNK, mask));
        }
        self.state.since_ms = now;
        let comp = &self.rx_buf[..self.state.cur_comp_len as usize];
        let rlen = self.state.cur_raw_len as usize;
        if rlen == 0 || rlen > CHUNK_SIZE {
            return Err((err::BAD_CHUNK, u16::MAX));
        }
        match self.state.cur_flags {
            algo::HEATSHRINK => {
                let dlen = heatshrink_decompress(comp, &mut self.stage_buf[..rlen]).ok_or((err::BAD_CHUNK, u16::MAX))?;
                if dlen != rlen {
                    return Err((err::BAD_CHUNK, u16::MAX));
                }
            }
            algo::RAW if comp.len() == rlen => {
                self.stage_buf[..rlen].copy_from_slice(comp);
            }
            _ => return Err((err::BAD_CHUNK, u16::MAX)),
        }
        if ferrite_core::reader::crc32(0, &self.stage_buf[..rlen]) != self.state.cur_crc32 {
            return Err((err::BAD_CHUNK, u16::MAX));
        }
        Ok((self.state.patch_base, self.state.cur_raw_len))
    }
}

pub fn with_ota<R>(d: &dyn crate::data::Data, f: impl FnOnce(&OtaArena) -> R) -> Option<R> {
    let mut out = None;
    let mut f = Some(f);
    d.ota_ref(&mut |a| {
        if let Some(f) = f.take() {
            out = Some(f(a));
        }
    });
    out
}

pub fn with_ota_mut<R>(d: &dyn crate::data::Data, f: impl FnOnce(&mut OtaArena) -> R) -> Option<R> {
    let mut out = None;
    let mut f = Some(f);
    d.ota_mut(&mut |a| {
        if let Some(f) = f.take() {
            out = Some(f(a));
        }
    });
    out
}

#[derive(Clone, Copy)]
pub(crate) struct Resume {
    raw_len: u32,
    algo: u8,
    patch_len: u32,
    sha256: [u8; 32],
    bitmap: [u8; BITMAP_BYTES],
}

pub struct OtaState {
    pub state: u8,
    pub err: u8,
    pub raw_len: u32,
    pub algo: u8,
    pub patch_len: u32,
    pub patch_base: u32,
    pub sha256: [u8; 32],
    pub total_chunks: u16,
    pub bitmap: [u8; BITMAP_BYTES],
    pub ver_len: u8,
    pub ver: [u8; MAX_VER_LEN],
    pub since_ms: u32,
    /// First Bluetooth STATUS response queued while flashing is pending.
    pub flashing_seen_at: Option<u32>,
    /// True when `BEGIN` was for SPI parts only (`raw_len == 0`).
    pub parts_only: bool,
    /// A delta can overwrite its staged patch as it is applied.
    pub patch_started: bool,
    pub cancel_after_job: Option<bool>,
    failed_chunk: Option<u16>,
    // Single-chunk assembly state (incoming fragments stored in `OTA_RX_BUF`)
    cur_idx: Option<u16>,
    cur_comp_len: u16,
    cur_raw_len: u16,
    cur_flags: u8,
    cur_crc32: u32,
    cur_frag_mask: u16,
}

impl Default for OtaState {
    fn default() -> Self {
        Self::new()
    }
}

impl OtaState {
    pub const fn new() -> Self {
        OtaState {
            state: state::IDLE,
            err: err::NONE,
            raw_len: 0,
            algo: algo::RAW,
            patch_len: 0,
            patch_base: SPI_BASE,
            sha256: [0; 32],
            total_chunks: 0,
            bitmap: [0; BITMAP_BYTES],
            ver_len: 0,
            ver: [0; MAX_VER_LEN],
            since_ms: 0,
            flashing_seen_at: None,
            parts_only: false,
            patch_started: false,
            cancel_after_job: None,
            failed_chunk: None,
            cur_idx: None,
            cur_comp_len: 0,
            cur_raw_len: 0,
            cur_flags: 0,
            cur_crc32: 0,
            cur_frag_mask: 0,
        }
    }

    /// True while authorized to write chunks / SPI parts or committing (exclusive silent mode).
    pub fn active(&self) -> bool {
        matches!(self.state, state::AUTHORIZED | state::VERIFYING | state::FLASHING | state::FAILED)
    }

    pub fn parts_activity(&mut self, now: u32) -> bool {
        if self.state == state::AUTHORIZED && self.parts_only {
            self.since_ms = now;
            return true;
        }
        false
    }

    pub fn version_bytes(&self) -> &[u8] {
        let n = (self.ver_len as usize).min(MAX_VER_LEN);
        &self.ver[..n]
    }

    pub fn done_chunks(&self) -> u16 {
        bitmap_count(&self.bitmap, self.total_chunks)
    }

    pub fn pct(&self) -> u8 {
        if self.total_chunks == 0 {
            return 0;
        }
        ((self.done_chunks() as u32 * 100) / self.total_chunks as u32).min(100) as u8
    }

    /// Starts or resumes an OTA session, moving to `WAIT_CONFIRM`. Returns how many chunks are already staged.
    pub fn begin(&mut self, req: &ota::BeginReq, now: u32) -> u16 {
        let same_image = !self.patch_started
            && req.raw_len > 0
            && self.raw_len == req.raw_len
            && self.sha256 == req.sha256
            && self.algo == req.algo
            && self.patch_len == req.patch_len;
        if !same_image {
            self.bitmap = [0; BITMAP_BYTES];
        }
        self.raw_len = req.raw_len;
        self.algo = req.algo;
        self.patch_len = req.patch_len;
        self.patch_base = if req.algo == algo::DETOOLS {
            patch_spi_base(req.patch_len).unwrap_or(SPI_BASE)
        } else {
            SPI_BASE
        };
        self.sha256 = req.sha256;
        self.parts_only = req.raw_len == 0;
        let xfer_len = if req.algo == algo::DETOOLS { req.patch_len } else { req.raw_len };
        self.total_chunks = if req.raw_len == 0 { 0 } else { chunk_count(xfer_len) };
        self.ver_len = req.ver_len;
        self.ver = req.ver;
        self.cur_idx = None;
        self.flashing_seen_at = None;
        self.patch_started = false;
        self.cancel_after_job = None;
        self.failed_chunk = None;
        self.err = err::NONE;
        self.state = state::WAIT_CONFIRM;
        self.since_ms = now;
        self.done_chunks()
    }

    /// Physical OK on the confirmation screen.
    pub fn confirm(&mut self, now: u32) -> bool {
        if self.state != state::WAIT_CONFIRM {
            return false;
        }
        self.state = state::AUTHORIZED;
        self.err = err::NONE;
        self.since_ms = now;
        if self.all_chunks_written() {
            self.state = state::VERIFYING;
        }
        true
    }

    /// Physical BACK or timeout on the confirmation screen.
    pub fn reject(&mut self, reason: u8) {
        self.state = state::REJECTED;
        self.err = reason;
        self.cur_idx = None;
    }

    /// Checks confirmation & idle timeouts. Returns `Some(true)` if exclusive mode should be exited.
    pub fn check_timeout(&mut self, now: u32) -> Option<bool> {
        if self.since_ms == 0 && matches!(self.state, state::WAIT_CONFIRM | state::AUTHORIZED) {
            self.since_ms = now;
            return None;
        }
        let elapsed = now.wrapping_sub(self.since_ms);
        match self.state {
            state::WAIT_CONFIRM if elapsed >= CONFIRM_TIMEOUT_MS => {
                self.reject(err::TIMEOUT);
                Some(false)
            }
            state::AUTHORIZED | state::FAILED | state::VERIFYING
                if (self.state != state::VERIFYING || self.err == err::LOW_BATTERY) && elapsed >= IDLE_TIMEOUT_MS =>
            {
                self.reject(err::TIMEOUT);
                Some(true)
            }
            _ => None,
        }
    }

    pub fn chunk_begin(&mut self, req: ota::ChunkBeginReq, now: u32) -> Result<(), u8> {
        if self.active() && !self.parts_only && self.chunk_done(req.idx) {
            return Ok(());
        }
        if self.state != state::AUTHORIZED || self.parts_only {
            return Err(err::NOT_AUTHORIZED);
        }
        if req.idx >= self.total_chunks {
            return Err(err::BAD_CHUNK);
        }
        if !req.idx.is_multiple_of(2) && !self.chunk_done(req.idx - 1) {
            return Err(err::RETRY_SECTOR);
        }
        let xfer_len = if self.algo == algo::DETOOLS { self.patch_len } else { self.raw_len };
        let expect_raw = chunk_raw_len(xfer_len, req.idx) as u16;
        if req.raw_len != expect_raw || req.comp_len == 0 || (req.comp_len as usize) > CHUNK_SIZE {
            return Err(err::BAD_CHUNK);
        }
        if !matches!(req.flags, algo::RAW | algo::HEATSHRINK) {
            return Err(err::BAD_CHUNK);
        }
        if req.flags == algo::RAW && req.comp_len != req.raw_len {
            return Err(err::BAD_CHUNK);
        }
        self.failed_chunk = None;
        self.cur_idx = Some(req.idx);
        self.cur_comp_len = req.comp_len;
        self.cur_raw_len = req.raw_len;
        self.cur_flags = req.flags;
        self.cur_crc32 = req.raw_crc32;
        self.cur_frag_mask = 0;
        self.since_ms = now;
        Ok(())
    }

    pub(crate) fn expected_frag_mask(&self) -> u16 {
        let n = (self.cur_comp_len as usize).div_ceil(FRAG_MAX);
        if n >= 16 { u16::MAX } else { (1u16 << n) - 1 }
    }

    /// Called only after the storage task finishes the erase, program and read-back.
    pub fn chunk_written(&mut self, idx: u16, ok: bool) {
        self.cur_idx = None;
        if !ok {
            let even = (idx & !1) as usize;
            self.bitmap[even / 8] &= !(3 << (even % 8));
            self.failed_chunk = Some(idx);
            return;
        }
        bitmap_set(&mut self.bitmap, idx);
        if self.all_chunks_written() {
            self.state = state::VERIFYING;
        }
    }

    /// Idempotent answer to CHUNK_END after the storage task finishes.
    pub fn chunk_result(&mut self, idx: u16, now: u32) -> Option<Result<u16, u8>> {
        if self.active() && !self.parts_only {
            if self.state == state::AUTHORIZED {
                self.since_ms = now;
            }
            if self.state == state::FAILED {
                return Some(Err(self.err));
            }
            if self.chunk_done(idx) {
                return Some(Ok(self.done_chunks()));
            }
            if self.failed_chunk == Some(idx) {
                return Some(Err(err::RETRY_SECTOR));
            }
        }
        None
    }

    pub fn start_flashing(&mut self, now: u32) {
        self.state = state::FLASHING;
        self.since_ms = now;
        self.flashing_seen_at = None;
    }

    pub fn flash_ready(&self, now: u32, tx_idle: bool) -> bool {
        self.state == state::FLASHING
            && (now.wrapping_sub(self.since_ms) >= 1_500
                || (tx_idle && self.flashing_seen_at.is_some_and(|at| now.wrapping_sub(at) >= 150)))
    }

    pub(crate) fn resume(&self) -> Option<Resume> {
        (self.raw_len != 0 && !self.patch_started && self.done_chunks() > 0).then_some(Resume {
            raw_len: self.raw_len,
            algo: self.algo,
            patch_len: self.patch_len,
            sha256: self.sha256,
            bitmap: self.bitmap,
        })
    }

    pub(crate) fn restore(&mut self, resume: Resume) {
        self.raw_len = resume.raw_len;
        self.algo = resume.algo;
        self.patch_len = resume.patch_len;
        self.sha256 = resume.sha256;
        self.bitmap = resume.bitmap;
    }

    pub fn all_chunks_written(&self) -> bool {
        !self.parts_only && self.total_chunks > 0 && self.done_chunks() == self.total_chunks
    }

    pub fn can_begin_len(raw_len: u32) -> bool {
        raw_len == 0 || (raw_len as usize) <= MAX_IMAGE
    }

    pub fn chunk_done(&self, idx: u16) -> bool {
        bitmap_get(&self.bitmap, idx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chan::{Channel, ChannelStore};
    use crate::data::Data;
    use crate::radio_data::RadioData;
    use crate::remote::BY_BT;
    use crate::screens::link::{Link, LinkPage};
    use crate::{App, Screen};
    use ferrite_core::keys::Key;
    use ferrite_core::msg::RadioCmd;

    struct OtaTestStore(RadioData);
    impl ChannelStore for OtaTestStore {
        fn zones(&self) -> crate::chan::ZoneId {
            0
        }
        fn zone_name(&self, _: crate::chan::ZoneId) -> Option<crate::chan::Name> {
            None
        }
        fn zone_len(&self, _: crate::chan::ZoneId) -> u16 {
            0
        }
        fn zone_at(&self, _: crate::chan::ZoneId, _: u16) -> Option<Channel> {
            None
        }
        fn count(&self) -> u16 {
            0
        }
        fn get(&self, _: u16) -> Option<Channel> {
            None
        }
        fn data(&self) -> &dyn Data {
            &self.0
        }
    }

    fn test_app() -> App {
        App::new(crate::tests::set(), crate::tests::alert())
    }

    #[test]
    fn ota_stops_hf_before_quiet_and_restarts_it_after_cancel() {
        let mut app = test_app();
        let st = OtaTestStore(RadioData::new());
        app.open(crate::screens::nav::Dest::HfMode);
        while app.pop_cmd().is_some() {}
        assert!(st.data().ota_enter());
        with_ota_mut(st.data(), |a| a.state.state = state::WAIT_CONFIRM);
        app.ota_ask_confirm(100);
        app.ota_ask_confirm(110); // Retrying BEGIN must keep the original screen for BACK.
        app.out.sync(0);
        app.ota_confirm(&st);
        let mut cmds = core::iter::from_fn(|| app.pop_cmd());
        assert!(cmds.any(|c| matches!(c, RadioCmd::Hf { on: false, .. })));
        assert!(cmds.any(|c| c == RadioCmd::OtaQuiet(true)));
        assert!(!cmds.any(|c| matches!(c, RadioCmd::TuneSlot { .. })));

        assert!(app.ota_abort(false, &st));
        assert!(matches!(app.screen, Screen::Hf(_)));
        let mut cmds = core::iter::from_fn(|| app.pop_cmd());
        assert!(cmds.any(|c| c == RadioCmd::OtaQuiet(false)));
        assert!(cmds.any(|c| matches!(c, RadioCmd::Hf { on: true, .. })));
        assert!(cmds.any(|c| matches!(c, RadioCmd::TuneSlot { slot: 0, .. })));
    }

    #[test]
    fn confirming_a_complete_image_verifies_again_and_flashes_with_or_without_status() {
        let mut ota = OtaState::new();
        let req = ota::BeginReq {
            raw_len: CHUNK_SIZE as u32,
            sha256: [0x11; 32],
            chunk_size: CHUNK_SIZE as u16,
            algo: algo::RAW,
            ver_len: 0,
            ver: [0; MAX_VER_LEN],
            patch_len: 0,
        };
        assert_eq!(ota.begin(&req, 100), 0);
        assert!(ota.confirm(120));
        assert_eq!(ota.state, state::AUTHORIZED);
        ota.chunk_written(0, true);
        assert_eq!(ota.chunk_result(0, 150), Some(Ok(1)));
        assert_eq!(ota.state, state::VERIFYING);
        assert_eq!(ota.begin(&req, 200), 1);
        assert!(ota.confirm(220));
        assert_eq!(ota.state, state::VERIFYING);

        ota.start_flashing(300);
        assert!(!ota.flash_ready(1799, true));
        assert!(ota.flash_ready(1800, false));
        ota.flashing_seen_at = Some(350);
        assert!(!ota.flash_ready(499, true));
        assert!(!ota.flash_ready(500, false));
        assert!(ota.flash_ready(500, true));
    }

    #[test]
    fn keeps_resume_when_returning_aprs_memory_and_can_clear_it() {
        let mut app = test_app();
        let st = OtaTestStore(RadioData::new());
        let mut req = ota::BeginReq {
            raw_len: 8192,
            sha256: [0x11; 32],
            chunk_size: CHUNK_SIZE as u16,
            algo: algo::HEATSHRINK,
            ver_len: 0,
            ver: [0; MAX_VER_LEN],
            patch_len: 0,
        };
        st.0.enter_ota();
        with_ota_mut(&st.0, |arena| {
            assert_eq!(arena.state.begin(&req, 100), 0);
            assert!(arena.state.confirm(100));
            arena.state.chunk_written(0, true);
            arena.state.chunk_written(1, true);
        });
        assert!(app.ota_abort(false, &st));
        assert!(st.0.aprs().is_some());

        st.0.enter_ota();
        with_ota_mut(&st.0, |arena| {
            assert_eq!(arena.state.begin(&req, 200), 2);
            req.sha256[0] ^= 1;
            assert_eq!(arena.state.begin(&req, 200), 0);
            assert!(arena.state.confirm(200));
            arena.state.chunk_written(0, true);
        });
        assert!(app.ota_abort(false, &st));
        assert!(app.ota_abort(true, &st));
        st.0.enter_ota();
        assert_eq!(with_ota_mut(&st.0, |arena| arena.state.begin(&req, 300)), Some(0));
    }

    #[test]
    fn remote_key_cannot_confirm_ota_physical_key_can() {
        let mut app = test_app();
        let st = OtaTestStore(RadioData::new());
        let req = ota::BeginReq {
            raw_len: 8192,
            sha256: [0x11; 32],
            chunk_size: CHUNK_SIZE as u16,
            algo: algo::HEATSHRINK,
            ver_len: 7,
            ver: {
                let mut v = [0u8; MAX_VER_LEN];
                v[..7].copy_from_slice(b"v0.9.11");
                v
            },
            patch_len: 0,
        };
        assert!(st.data().ota_enter());
        with_ota_mut(st.data(), |a| a.state.begin(&req, 100));
        app.screen = Screen::Link(Link::new(LinkPage::OtaConfirm));

        // Remote MENU key (code 13 = Key::Menu) must be rejected!
        let r = app.remote_press(13, crate::remote::Press::Short, BY_BT, 200, &st);
        assert!(r.is_err(), "remote key must not confirm OTA");
        assert_eq!(with_ota(st.data(), |a| a.state.state), Some(state::WAIT_CONFIRM));

        // Physical MENU key confirms and enters exclusive quiet mode!
        app.key_down(Key::Menu, 250, &st);
        app.key_up(Key::Menu, 300, &st);
        assert_eq!(with_ota(st.data(), |a| a.state.state), Some(state::AUTHORIZED));
        assert!(app.ota_active(&st));
        assert!(app.ota_keep_awake());
        assert!(matches!(app.screen, Screen::Link(l) if l.page == LinkPage::OtaProgress));
        let mut saw_quiet = false;
        while let Some(c) = app.out.pop() {
            if matches!(c, RadioCmd::OtaQuiet(true)) {
                saw_quiet = true;
            }
        }
        assert!(saw_quiet, "confirm must emit RadioCmd::OtaQuiet(true)");

        // Abort exits exclusive quiet mode, returns arena to APRS, and returns Home
        app.ota_abort(false, &st);
        assert_eq!(with_ota(st.data(), |a| a.state.state), None);
        assert!(st.0.aprs().is_some());
        assert!(matches!(app.screen, Screen::Home));
        let mut saw_unquiet = false;
        while let Some(c) = app.out.pop() {
            if matches!(c, RadioCmd::OtaQuiet(false)) {
                saw_unquiet = true;
            }
        }
        assert!(saw_unquiet, "abort must emit RadioCmd::OtaQuiet(false)");
    }
}
