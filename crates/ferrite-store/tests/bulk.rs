//! ferrite#780: bulk channel writes over the link on a full radio, on a simulated clock:
//! the chip takes the time the radio's does, and the link is polled from inside every wait for it, as the firmware's
//! `thread_pause` polls the UI task. So a test sees what Ferrite Console sees: how long each frame takes, how long the
//! radio says nothing, and the reads, programs and erases it all costs. Times are estimates: the read and transfer
//! times are the bus's (15 MHz), a page program 0.7 ms and a sector erase 75 ms (a 4 KB rewrite then takes the 0.2 s
//! measured on the bench radio, two erases and 32 programs).

use ferrite_app::chan::{channel, ChanWrite, ChannelStore, ZoneId, MAX_CHANNELS, NO_ZONE};
use ferrite_app::data::{NoData, Pos, ZoneCfg};
use ferrite_app::link::Session;
use ferrite_app::screens::alert::AlertInfo;
use ferrite_app::settings::Settings;
use ferrite_app::slot::DEFAULT_CFG;
use ferrite_app::term::Sink;
use ferrite_app::App;
use ferrite_core::link::{self as wire, msg, what, Status, MAX_PAYLOAD, MAX_WIRE};
use ferrite_core::msg::{Device, LiveAll};
use ferrite_store::sim::SimFlash;
use ferrite_store::{FlashStore, Nor, Result};
use std::cell::{Cell, RefCell};

const PROGRAM_US: u64 = 700;
const ERASE_US: u64 = 75_000;
/// What Console waits for an answer on the cable, and how long and how often it asks again while told `busy`
/// (console `core/src/timing.rs`).
const CONSOLE_US: u64 = 2_000_000;
const BUSY_RETRY_US: u64 = 3_000_000;
const BUSY_SLEEP_US: u64 = 50_000;

thread_local! {
    static CLOCK: Cell<u64> = const { Cell::new(0) };
    /// The radio polled from inside a flash wait.
    static HOOK: Cell<Option<*const Radio>> = const { Cell::new(None) };
}

fn now() -> u64 {
    CLOCK.with(Cell::get)
}

fn pass(us: u64) {
    CLOCK.with(|c| c.set(c.get() + us));
}

/// The simulated chip, with the radio's times.
struct Timed {
    f: SimFlash,
    until: u64,
    /// `SimFlash::ops` after each program and erase, while a power-cut sweep asks for them.
    marks: Option<Vec<u64>>,
}

impl Timed {
    fn new(f: SimFlash) -> Self {
        Timed { f, until: 0, marks: None }
    }
    fn mark(&mut self) {
        let n = self.f.ops;
        self.marks.iter_mut().for_each(|m| m.push(n));
    }
}

impl Nor for Timed {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result {
        pass(2 + (4 + buf.len() as u64) * 8 / 15);
        self.f.read(addr, buf)
    }
    fn start_program(&mut self, addr: u32, data: &[u8]) -> Result {
        pass((4 + data.len() as u64) * 8 / 15);
        self.until = now() + PROGRAM_US;
        let r = self.f.start_program(addr, data);
        self.mark();
        r
    }
    fn start_erase(&mut self, addr: u32) -> Result {
        self.until = now() + ERASE_US;
        let r = self.f.start_erase(addr);
        self.mark();
        r
    }
    fn busy(&mut self) -> Result<bool> {
        self.f.busy().map(|b| b || now() < self.until)
    }
    fn pause() {
        pass(1000 - now() % 1000);
        if let Some(r) = HOOK.with(Cell::get) {
            // SAFETY: set in `Radio::turn` around the store's work only, while the radio is borrowed shared
            unsafe { &*r }.poll();
        }
    }
    async fn pause_async() {}
}

type Store = FlashStore<Timed, NoData>;

struct Out(Vec<u8>);

impl Sink for Out {
    fn room(&self) -> usize {
        1 << 16
    }
    fn put(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
}

type Rec = (u16, Vec<u8>);

/// Ferrite Console writing records of one kind (`Link.writeRecords`, `writeMany`): as many to a frame as fit, the next
/// one once the last is answered, `busy` asked again from the first record not applied.
#[derive(Default)]
struct Console {
    what: u8,
    recs: Vec<Rec>,
    /// Records applied; those in the frame out now.
    at: usize,
    run: usize,
    /// When the frame out went, and when the next one goes.
    sent: Option<u64>,
    next: u64,
    /// When `busy` stops being asked again.
    end: u64,
    /// The PC's side and the wire, between an answer and the next frame.
    gap: u64,
    seq: u8,
    /// The longest a frame waited for its answer; `busy` answers; what stopped it.
    silent: u64,
    busy: u32,
    frames: u32,
    stopped: Option<(u8, String)>,
}

struct Ui {
    app: App,
    link: Session,
    out: Out,
    pc: Console,
}

struct Radio {
    st: Store,
    ui: RefCell<Ui>,
}

/// The flash's work, and the time it took.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Work {
    reads: u64,
    programs: u64,
    erases: u64,
    us: u64,
}

/// What a bulk write cost: its work until the last answer, then until the store was quiet; Console's side.
struct Cost {
    all: Work,
    us: u64,
    silent: u64,
    busy: u32,
    done: usize,
    stopped: Option<(u8, String)>,
}

impl Radio {
    fn ui() -> RefCell<Ui> {
        let set: &'static mut Settings = Box::leak(Box::new(Settings::DEFAULT));
        let alert: &'static mut AlertInfo = Box::leak(Box::new(AlertInfo::NONE));
        RefCell::new(Ui { app: App::new(set, alert), link: Session::new(true), out: Out(Vec::new()), pc: Console::default() })
    }

    fn new(f: SimFlash) -> Self {
        let r = Radio { st: FlashStore::mount(Timed::new(f), NoData), ui: Self::ui() };
        r.st.mark_saved(&r.ui.borrow().app);
        r.st.set_deferred(true);
        r
    }

    fn chip(self) -> SimFlash {
        self.st.into_parts().0.f
    }

    fn work(&self) -> Work {
        let n = self.st.nor();
        Work { reads: n.f.reads, programs: n.f.programs, erases: n.f.erases.iter().map(|&e| e as u64).sum(), us: now() }
    }

    /// A pass of the UI task, and Console at the other end of the cable.
    fn poll(&self) {
        let ms = (now() / 1000) as u32;
        let ui = &mut *self.ui.borrow_mut();
        ui.pc.turn(&mut ui.link, &mut ui.out);
        ui.link.poll(&mut ui.app, &self.st, &Device::default(), &LiveAll::default(), ms, &mut ui.out);
        while let Some(w) = ui.app.pop_write() {
            assert!(self.st.apply(w));
        }
        self.st.autosave(ms, &ui.app);
    }

    /// The main loop once: the tasks, then one piece of the store's work with the tasks polled in its waits.
    fn turn(&self) {
        self.poll();
        match self.st.next_job() {
            Some(j) => {
                HOOK.with(|h| h.set(Some(self)));
                assert!(self.st.run(j));
                HOOK.with(|h| h.set(None));
            }
            None => pass(1000),
        }
    }

    /// Console writes `recs` of `what`, the first `gap` from now, until it is done or stopped.
    fn send(&self, what: u8, recs: Vec<Rec>, gap: u64) {
        let next = now() + gap;
        self.ui.borrow_mut().pc = Console { what, recs, gap, next, end: next + BUSY_RETRY_US, ..Console::default() };
        while !self.ui.borrow().pc.done() {
            self.turn();
        }
    }

    /// [`Radio::send`], then the radio is left until its store has been quiet for 5 s.
    fn write(&self, what: u8, recs: Vec<Rec>, gap: u64) -> Cost {
        let w0 = self.work();
        self.send(what, recs, gap);
        let us = now() - w0.us;
        let (mut quiet, limit) = (now(), now() + 120_000_000);
        while now() - quiet < 5_000_000 {
            if self.st.has_jobs() {
                quiet = now();
            }
            self.turn();
            assert!(now() < limit, "the store never goes quiet");
        }
        let w = self.work();
        let ui = self.ui.borrow();
        Cost {
            all: Work { reads: w.reads - w0.reads, programs: w.programs - w0.programs, erases: w.erases - w0.erases, us: w.us - w0.us },
            us,
            silent: ui.pc.silent,
            busy: ui.pc.busy,
            done: ui.pc.at,
            stopped: ui.pc.stopped.clone(),
        }
    }
}

impl Console {
    fn done(&self) -> bool {
        self.stopped.is_some() || self.at == self.recs.len()
    }

    fn turn(&mut self, link: &mut Session, out: &mut Out) {
        if let (Some(t), false) = (self.sent, out.0.is_empty()) {
            let mut a = std::mem::take(&mut out.0);
            let k = a.len() - 1;
            let f = wire::parse(&mut a[..k]).unwrap();
            assert_eq!((f.ty, f.seq), (msg::WRITE_MANY | wire::ANSWER, self.seq));
            self.silent = self.silent.max(now() - t);
            self.sent = None;
            let ok = f.payload[0] == Status::Ok as u8;
            let applied = f.payload.get(1).map_or(0, |&n| n as usize);
            assert!(!ok || applied == self.run, "{applied} of {} applied", self.run);
            self.at += applied;
            self.next = now() + self.gap;
            if ok {
                self.end = now() + BUSY_RETRY_US;
            } else if f.payload[0] == Status::Busy as u8 && now() < self.end {
                self.busy += 1;
                self.next = now() + BUSY_SLEEP_US;
            } else {
                self.stopped = Some((f.payload[0], String::from_utf8_lossy(f.payload.get(2..).unwrap_or_default()).into()));
            }
        }
        if self.sent.is_none() && !self.done() && now() >= self.next && link.ready() {
            let mut p = vec![self.what];
            self.run = 0;
            while let Some((i, r)) = self.recs.get(self.at + self.run).filter(|(_, r)| p.len() + 3 + r.len() <= MAX_PAYLOAD) {
                p.extend_from_slice(&i.to_le_bytes());
                p.push(r.len() as u8);
                p.extend_from_slice(r);
                self.run += 1;
            }
            self.seq = self.seq.wrapping_add(1);
            self.frames += 1;
            let mut w = [0u8; MAX_WIRE];
            let n = wire::build(msg::WRITE_MANY, self.seq, &p, &mut w).unwrap();
            w[..n].iter().for_each(|&b| link.feed(b, (now() / 1000) as u32));
            self.sent = Some(now());
        }
    }
}

fn show(name: &str, c: &Cost) {
    println!(
        "{name}: {:.1} s to the last answer, {:.1} s in all; longest silence {:.2} s, {} busy; {} reads, {} programs, {} erases",
        c.us as f64 / 1e6,
        (c.all.us as f64 - 5e6) / 1e6,
        c.silent as f64 / 1e6,
        c.busy,
        c.all.reads,
        c.all.programs,
        c.all.erases
    );
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }
}

// ---- the channels: ferrite#780 ----

const ZONES: ZoneId = 510;

/// 510 zones, no channels.
fn zoned() -> SimFlash {
    let s: FlashStore<SimFlash, NoData> = FlashStore::mount(SimFlash::new(), NoData);
    for _ in 0..ZONES {
        assert!(s.add_zone(b"Z", &ZoneCfg { shown: true, ..ZoneCfg::default() }));
    }
    s.into_parts().0
}

fn chan(n: u16, z: ZoneId) -> Rec {
    let mut b = [&n.to_le_bytes()[..], &z.to_le_bytes(), &(43_000_000 + n as u32 * 250).to_le_bytes(), format!("CH{n:04}").as_bytes()].concat();
    b.resize(41, 0);
    (n, b)
}

/// Each zone's count: as the store gives it, as a fresh count of the records says, and as the records keep it.
fn counts_agree(s: &Store, what: &str) {
    let mut per = vec![0u16; ZONES as usize];
    for n in 0..MAX_CHANNELS {
        if let Some(c) = s.get(n).filter(|c| c.zone != NO_ZONE) {
            per[c.zone as usize] += 1;
        }
    }
    for z in 0..s.zones() {
        assert_eq!(s.zone_len(z), per[z as usize], "{what}: zone {z}");
        let mut b = [0u8; ferrite_store::records::ZONE_LEN];
        s.nor().read(ferrite_store::records::zone_addr(z), &mut b).unwrap();
        assert_eq!(ferrite_store::records::zone_count(&b), Some(per[z as usize]), "{what}: zone {z}'s record");
    }
}

/// ferrite#780: 4,000 channels, neighbours in different zones or grouped by zone, cost the same: no pass over every
/// channel for a zone's count (3,490 of them, 170 s), and the counts written after it take one rewrite a zone sector
/// (5), with the link answered in time all along.
#[test]
fn channel_writes_dont_depend_on_the_zones_order() {
    let mut took = Vec::new();
    for (name, zone) in [("grouped by zone", (|n| n / 8) as fn(u16) -> ZoneId), ("every one in another zone", |n| n % ZONES)] {
        let r = Radio::new(zoned());
        let c = r.write(what::CHANNEL, (0..MAX_CHANNELS).map(|n| chan(n, zone(n))).collect(), 1000);
        show(&format!("4,000 channels, {name}"), &c);
        assert_eq!((c.done, c.stopped), (4000, None));
        assert!(c.silent < CONSOLE_US, "silent for {} us", c.silent);
        assert!(!r.st.counts_pending());
        counts_agree(&r.st, name);
        assert!(!FlashStore::mount(r.chip(), NoData).counts_pending(), "{name}: a mount finds them right");
        took.push(c.all);
    }
    let (g, s) = (took[0], took[1]);
    assert!(s.us < g.us * 11 / 10 && s.reads < g.reads * 11 / 10, "{s:?} against {g:?}");
    assert!(g.erases <= 15 && s.erases <= 15, "5 zone sectors: {} and {} erases", g.erases, s.erases);
}

/// ferrite#780: what Console asks right after a bulk write that touched every zone is answered while it still waits:
/// the zone counts are being written then.
#[test]
fn the_link_answers_while_the_counts_are_written() {
    let r = Radio::new(zoned());
    r.send(what::CHANNEL, (0..MAX_CHANNELS).map(|n| chan(n, n % ZONES)).collect(), 1000);
    // the counts' write begins 2 s after the last channel's; the next request comes just after that
    let c = r.write(what::CHANNEL, vec![chan(3, 9)], 2_300_000);
    show("one more while the counts are written", &c);
    assert!(c.silent > 100_000, "it did come while the store worked");
    assert!(c.silent < CONSOLE_US && c.stopped.is_none(), "silent for {} us", c.silent);
    counts_agree(&r.st, "after");
}

/// CHAN-35, CHAN-36: random channel writes and deletes in a few hundred zones, over the link and off it: after each lot
/// the counts are what a fresh count of the records gives, and full zones stay at 256.
#[test]
fn counts_follow_every_write() {
    let mut r = Rng(0x0780_0002);
    let radio = Radio::new(zoned());
    for round in 0..12 {
        let recs: Vec<Rec> = (0..400)
            .map(|_| {
                let n = r.below(MAX_CHANNELS as u64) as u16;
                match r.below(5) {
                    0 => (n, vec![]),
                    1 => chan(n, NO_ZONE),
                    2 => chan(n, r.below(3) as u16),
                    _ => chan(n, r.below(ZONES as u64) as u16),
                }
            })
            .collect();
        let c = radio.write(what::CHANNEL, recs, 1000);
        assert!(c.stopped.is_none_or(|s| s.1.contains("full")), "round {round}");
        counts_agree(&radio.st, &format!("round {round}"));
    }
    let s = radio.st;
    s.set_deferred(false);
    assert!(s.apply(ChanWrite::Put { ch: channel(1, 5, 14_400_000, "x", DEFAULT_CFG), from: None }));
}

/// Decision 227, LINK-53: two queued writes to one channel that share its sector's rewrite land in order: a position
/// sent right behind its channel's own write lands on that channel as written (it was put on the record before it, and
/// the write lost), and the zones' counts and the slots' lists follow both.
#[test]
fn two_writes_to_one_channel_in_one_rewrite() {
    let s: FlashStore<SimFlash, NoData> = FlashStore::mount(zoned(), NoData);
    let put = |z, name| ChanWrite::Put { ch: channel(70, z, 14_500_000, name, DEFAULT_CFG), from: None };
    let pos = Pos { lat: 490_000_000, lon: -1_230_000_000 };
    assert!(s.apply(put(1, "Old")));
    s.slot_zones([1, 2, 3]);
    s.set_deferred(true);
    // the first of each lot runs, the ones behind it are merged into its rewrite
    let lots: [(&[ChanWrite], ZoneId, &str); 3] = [
        (&[put(2, "New"), ChanWrite::Pos { num: 70, pos: Some(pos) }], 2, "New"),
        (&[put(3, "A"), ChanWrite::Delete(71), put(1, "B")], 1, "B"),
        (&[ChanWrite::Delete(70), ChanWrite::Delete(71), put(3, "C")], 3, "C"),
    ];
    for (k, (lot, zone, name)) in lots.into_iter().enumerate() {
        let erases = s.nor().erases.iter().sum::<u32>();
        assert!(lot.iter().all(|&w| s.apply(w)));
        while let Some(j) = s.next_job() {
            assert!(s.run(j));
        }
        assert_eq!(s.nor().erases.iter().sum::<u32>() - erases, 2, "lot {k}: one rewrite");
        let c = s.get(70).unwrap();
        assert_eq!((c.zone, c.name()), (zone, name.as_bytes()), "lot {k}");
        assert_eq!(s.position(70), (k < 2).then_some(pos), "lot {k}");
        for z in 1..4 {
            assert_eq!((s.zone_len(z), s.zone_at(z, 0).map(|c| c.num)), ((z == zone) as u16, (z == zone).then_some(70)), "lot {k}: zone {z}");
        }
    }
}

// ---- power cuts ----

fn done(s: &Store) {
    while let Some(j) = s.next_job() {
        s.run(j);
    }
}

/// ferrite#780, CHAN-36: a cut at any program or erase of the counts' write (every zone's, all 5 sectors) loses no zone
/// and no channel, and the next mount has every count right.
#[test]
fn a_cut_in_the_counts_write_loses_nothing() {
    let r = Radio::new(zoned());
    r.send(what::CHANNEL, (0..700).map(|n| chan(n, n % ZONES)).collect(), 1000);
    done(&r.st);
    let base = r.chip();
    let fresh = |f: SimFlash| {
        let s = FlashStore::mount(Timed::new(f), NoData);
        s.set_deferred(true);
        s
    };
    let run = |cut: Option<u64>| {
        let s = fresh(base.clone());
        assert!(s.counts_pending());
        let mut n = s.nor();
        (n.marks, n.f.cut_at) = (Some(vec![n.f.ops]), cut);
        drop(n);
        settle(&s);
        let mut n = s.into_parts().0;
        n.f.power_on();
        (n.f, n.marks.unwrap())
    };
    let marks = run(None).1;
    assert!(marks.len() > 5 * 28, "all 5 sectors: {} commands", marks.len());
    for w in marks.windows(2).step_by(3) {
        let s = fresh(run(Some((w[0] + w[1]).div_ceil(2))).0);
        assert_eq!((s.zones(), s.count()), (ZONES, 700), "cut at {}", w[0]);
        settle(&s);
        assert!(!s.counts_pending());
        for z in (0..ZONES).step_by(7) {
            assert_eq!(s.zone_len(z), 1 + (z < 190) as u16, "zone {z}, cut at {}", w[0]);
        }
        counts_agree(&s, "after the cut");
    }
}

/// The store alone until its counts are written.
fn settle(s: &Store) {
    let ui = Radio::ui();
    for ms in (0..20_000).step_by(1000) {
        s.autosave(ms, &ui.borrow().app);
        done(s);
    }
}
