//! Host only (the `clipcheck` feature): one thing on a screen drawn over another. [`crate::clipcheck`] sees text that
//! doesn't fit its room; this sees what covers what. A text paints its font's whole line box in its background colour,
//! not just its ink, so a text a few rows from its neighbour can cut the neighbour's letters, a box's border or a bar.
//!
//! After every render that changed something the App hands its whole screen here ([`frame`]), drawn from blank. The
//! drawing primitives are recorded ([`crate::canvas::Record`]) and painted again one by one, each pixel keeping which
//! of them it belongs to, and the pairs that spoil each other are noted with clipcheck's cuts:
//!
//! - **over:** the ink of a text, an icon or a line partly covered by something drawn later.
//! - **hidden:** a text wholly covered by something drawn later.
//! - **nick:** a text's background partly over a box or a bar.
//! - **touch:** a text's ink against something that isn't its background, with no clear pixel between.
//! - **rows:** a text's letters without their top or bottom rows: the rows it was given, or its region, end inside them.
//!
//! Two plain rules or ticks may cross. What is meant to cover the screen (a popup, a toast, the quick menu: anything drawn with
//! [`crate::canvas::banded_over`], or the toast's own [`crate::clipcheck::HintArea`]) covers without a fault, though the
//! texts inside it are checked. A drawing that means to overlap says so with [`crate::widgets::overlap_ok`],
//! and a box drawn into a screen over its rows with [`crate::widgets::over_screen`].
//!
//! Not seen: drawing the App doesn't do (the boot screen, unless a test calls [`frame`]), a wrong place that touches
//! nothing, and pixels left over from an earlier frame (the repaint check, DISP-31).
//!
//! The radio's image never has this module.

use crate::font4::{Font4, Mask4};
use crate::gfx::Gfx;
use crate::panel::{Panel, H, W};
use core::cell::{Cell, RefCell};
use core::panic::Location;
use std::collections::{BTreeMap, HashSet};
use std::string::String;
use std::vec::Vec;

type Rect = (i32, i32, i32, i32);
type At = Option<&'static Location<'static>>;

/// One recorded primitive, as the drawing gave it.
#[derive(Clone, Hash)]
enum Op {
    Fill(Rect, u16),
    /// A region's background ([`crate::canvas::banded`]).
    Region(Rect, u16),
    Rounded(bool, Rect, i32, u16),
    Text { x: i32, base: i32, s: Vec<u8>, f: usize, fg: u16, bg: u16, y0: i32, y1: i32 },
    Mask { x: i32, y: i32, m: usize, c: u16, m2: Option<(usize, u16)>, bg: u16 },
    Icon { x: i32, y: i32, alt: bool, code: u8, c: u16, bg: u16 },
    /// Pixels the drawing wrote itself.
    Raw(Rect, Vec<u16>),
}

struct Item {
    op: Op,
    at: At,
    site: At,
    /// Inside something meant to cover the screen.
    cover: u32,
    /// The [`Allow`] it is drawn in, 0 none.
    ok: u32,
    /// The outermost region it is drawn in, whose edges cut it.
    clip: Option<Rect>,
}

#[derive(Default)]
struct Rec {
    items: Vec<Item>,
    /// The regions being drawn, outermost first.
    regions: Vec<Rect>,
}

std::thread_local! {
    static REC: RefCell<Option<Rec>> = const { RefCell::new(None) };
    static AT: Cell<At> = const { Cell::new(None) };
    static COVER: Cell<u32> = const { Cell::new(0) };
    static COVERS: Cell<u32> = const { Cell::new(0) };
    static ALLOW: Cell<u32> = const { Cell::new(0) };
    static ALLOWS: Cell<u32> = const { Cell::new(0) };
    static OFF: Cell<bool> = const { Cell::new(false) };
    static SEEN: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static LAST: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
}

/// Where the primitive about to be recorded was called.
pub(crate) fn at(l: &'static Location<'static>) {
    AT.with(|a| a.set(Some(l)));
}

/// Something meant to cover what is under it, while it draws ([`crate::widgets::over_screen`]).
pub(crate) struct Cover(u32);

impl Cover {
    pub(crate) fn new() -> Self {
        let was = COVER.with(|c| c.get());
        if was == 0 {
            COVERS.with(|n| {
                n.set(n.get() + 1);
                COVER.with(|c| c.set(n.get()));
            });
        }
        Cover(was)
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        COVER.with(|c| c.set(self.0));
    }
}

/// A drawing whose own parts overlap on purpose, while it draws ([`crate::widgets::overlap_ok`]): what is drawn under
/// one guard may cover the rest of it, not what is around it.
pub(crate) struct Allow(u32);

impl Allow {
    pub(crate) fn new() -> Self {
        let was = ALLOW.with(|a| a.get());
        if was == 0 {
            ALLOWS.with(|n| {
                n.set(n.get() + 1);
                ALLOW.with(|a| a.set(n.get()));
            });
        }
        Allow(was)
    }
}

impl Drop for Allow {
    fn drop(&mut self) {
        ALLOW.with(|a| a.set(self.0));
    }
}

/// No overlap check on this thread, whatever [`crate::clipcheck::start`] says: a test that counts what a render reads
/// from the store (the check draws each screen again).
pub fn off() {
    OFF.with(|o| o.set(true));
}

fn put(op: Op) {
    REC.with(|r| {
        if let Some(r) = &mut *r.borrow_mut() {
            r.items.push(Item {
                op,
                at: AT.with(|a| a.get()),
                site: crate::clipcheck::site(),
                cover: COVER.with(|c| c.get()),
                ok: ALLOW.with(|a| a.get()),
                clip: r.regions.first().copied(),
            });
        }
    });
}

/// Whether this thread is recording a frame: the canvas's recording calls below take the primitives then.
pub(crate) fn recording() -> bool {
    REC.with(|r| r.borrow().is_some())
}

pub(crate) fn fill(x: i32, y: i32, w: i32, h: i32, c: u16) {
    put(Op::Fill((x, y, w, h), c));
}

pub(crate) fn rounded(frame: bool, x: i32, y: i32, w: i32, h: i32, r: i32, c: u16) {
    put(Op::Rounded(frame, (x, y, w, h), r, c));
}

pub(crate) fn text(x: i32, base: i32, s: &[u8], f: &'static Font4, fg: u16, bg: u16, y0: i32, y1: i32) {
    put(Op::Text { x, base, s: s.to_vec(), f: f as *const Font4 as usize, fg, bg, y0, y1 });
}

pub(crate) fn mask(x: i32, y: i32, m: &'static Mask4, c: u16, m2: Option<(&'static Mask4, u16)>, bg: u16) {
    put(Op::Mask { x, y, m: m as *const Mask4 as usize, c, m2: m2.map(|(m, c)| (m as *const Mask4 as usize, c)), bg });
}

pub(crate) fn icon(x: i32, y: i32, alt: bool, code: u8, c: u16, bg: u16) {
    put(Op::Icon { x, y, alt, code, c, bg });
}

pub(crate) fn region(x: i32, y: i32, w: i32, h: i32, bg: u16) {
    REC.with(|r| {
        if let Some(r) = &mut *r.borrow_mut() {
            r.regions.push((x, y, w, h));
        }
    });
    AT.with(|a| a.set(None)); // (its caller isn't known here)
    put(Op::Region((x, y, w, h), bg));
}

/// The panel a frame is drawn into: the primitives are taken above, pixels written directly here.
struct Listen;

impl Panel for Listen {
    fn window(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        put(Op::Raw((x0, y0, x1 - x0 + 1, y1 - y0 + 1), Vec::new()));
    }
    fn push(&mut self, c: u16, n: u32) {
        self.push_buf(&std::vec![c; n as usize]);
    }
    fn push_buf(&mut self, px: &[u16]) {
        REC.with(|r| {
            if let Some(Item { op: Op::Raw(_, v), .. }) = r.borrow_mut().as_mut().and_then(|r| r.items.last_mut()) {
                v.extend_from_slice(px);
            }
        });
    }
    fn offscreen(&self) -> bool {
        true
    }
    fn rec(&mut self) -> Option<&mut dyn crate::canvas::Record> {
        Some(self)
    }
}

/// Only a region's end comes here as bytes (canvas.rs's `region`).
impl crate::canvas::Record for Listen {
    fn put(&mut self, _: &[u8]) {
        REC.with(|r| {
            if let Some(r) = &mut *r.borrow_mut() {
                r.regions.pop();
            }
        });
    }
    fn fail(&mut self) {}
}

/// Checks a whole screen: `draw` draws it from blank into the panel given. Nothing when the check is off
/// ([`crate::clipcheck::start`]) or this very screen was checked already.
pub fn frame(draw: impl FnOnce(&mut dyn Panel)) {
    if !crate::clipcheck::on() || OFF.with(|o| o.get()) {
        return;
    }
    let (cover, allow) = (COVER.with(|c| c.replace(0)), ALLOW.with(|a| a.replace(0)));
    REC.with(|r| *r.borrow_mut() = Some(Rec::default()));
    draw(&mut Listen);
    let rec = REC.with(|r| r.borrow_mut().take()).unwrap_or_default();
    COVER.with(|c| c.set(cover));
    ALLOW.with(|a| a.set(allow));
    use core::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (crate::theme::get(), crate::theme::color()).hash(&mut h);
    rec.items.iter().for_each(|i| i.op.hash(&mut h));
    let new = SEEN.with(|s| s.borrow_mut().insert(h.finish()));
    if new {
        let mut b = Board::new(&rec.items);
        for k in 0..rec.items.len() {
            b.paint(k);
        }
        b.judge();
        LAST.with(|l| *l.borrow_mut() = b.px);
    } else {
        LAST.with(|l| l.borrow_mut().clear());
    }
}

/// The screen as [`frame`] last drew it from blank, W x H; None when that very screen was checked before.
pub fn last() -> Option<Vec<u16>> {
    LAST.with(|l| Some(l.borrow().clone()).filter(|l| !l.is_empty()))
}

/// What a primitive is, to what covers it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// The screen's or a region's background: may be drawn over.
    Ground,
    /// A box, a bar, a picture: drawn on, but not nicked by a text's background.
    Shape,
    /// 1 or 2 px wide: a frame, a rule, a tick.
    Line,
    Text,
    Icon,
}

/// A primitive's pixels, one at a time, in drawing order.
struct Cap<'a>(Rect, (i32, i32), &'a mut dyn FnMut(i32, i32, u16));

impl Panel for Cap<'_> {
    fn window(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.0 = (x0, y0, x1, y1);
        self.1 = (x0, y0);
    }
    fn push(&mut self, c: u16, n: u32) {
        for _ in 0..n {
            let (x, y) = self.1;
            if (0..W).contains(&x) && (0..H).contains(&y) {
                self.2(x, y, c);
            }
            self.1 = if x + 1 > self.0 .2 { (self.0 .0, y + 1) } else { (x + 1, y) };
        }
    }
    fn push_buf(&mut self, px: &[u16]) {
        px.iter().for_each(|&c| self.push(c, 1));
    }
    fn offscreen(&self) -> bool {
        true
    }
}

/// The distance between two colours: 0 to 93.
fn dist(a: u16, b: u16) -> i32 {
    let ch = |c: u16| [(c >> 11) as i32, ((c >> 6) & 31) as i32, (c & 31) as i32];
    ch(a).iter().zip(ch(b)).map(|(a, b)| (a - b).abs()).sum()
}

/// A pixel's state: which primitive painted it last, and whether as clear ink (not a text's background, nor the faint
/// edge of a letter).
#[derive(Clone, Copy)]
struct Own {
    k: usize,
    ink: bool,
    paper: bool,
}

const NONE: usize = usize::MAX;

struct Board<'a> {
    items: &'a [Item],
    px: Vec<u16>,
    own: Vec<Own>,
    kind: Vec<Kind>,
    /// Each text's or icon's background as drawn.
    paper: Vec<u16>,
    ink: Vec<u16>,
    painted: Vec<u32>,
    /// (covered, by) -> the pixels lost.
    lost: BTreeMap<(usize, usize), Vec<(i32, i32)>>,
    nick: BTreeMap<(usize, usize), Vec<(i32, i32)>>,
    /// A text's clear ink outside the rows it may paint.
    rows: BTreeMap<usize, Vec<(i32, i32)>>,
}

impl<'a> Board<'a> {
    fn new(items: &'a [Item]) -> Self {
        let n = (W * H) as usize;
        Board {
            items,
            px: std::vec![0; n],
            own: std::vec![Own { k: NONE, ink: false, paper: false }; n],
            kind: items.iter().map(kind).collect(),
            paper: Vec::new(),
            ink: Vec::new(),
            painted: Vec::new(),
            lost: BTreeMap::new(),
            nick: BTreeMap::new(),
            rows: BTreeMap::new(),
        }
    }

    fn paint(&mut self, k: usize) {
        use crate::theme::{ink_on, map, map_bg};
        let it = &self.items[k];
        let (bg, fg) = match it.op {
            Op::Text { fg, bg, .. } => (map_bg(bg), ink_on(map(fg), map_bg(bg))),
            Op::Mask { c, bg, .. } | Op::Icon { c, bg, .. } => (map_bg(bg), ink_on(map(c), map_bg(bg))),
            _ => (0, 0),
        };
        self.paper.push(bg);
        self.ink.push(fg);
        self.painted.push(0);
        let lettered = matches!(self.kind[k], Kind::Text | Kind::Icon);
        let full = dist(fg, bg);
        let clip = it.clip;
        let mut each = |x: i32, y: i32, c: u16| {
            if clip.is_some_and(|(a, b, w, h)| x < a || y < b || x >= a + w || y >= b + h) {
                return; // cut by its region's edge
            }
            let i = (y * W + x) as usize;
            let paper = lettered && c == bg;
            // clear ink: 2/5 of the way from the background to the text's colour (a letter's faint edge isn't)
            let ink = !lettered || dist(c, bg) * 5 >= full * 2;
            let (was, o) = (self.px[i], self.own[i]);
            if was == c && paper {
                return; // the background already there: the pixel stays whose it was
            }
            if was != c && o.k != NONE {
                match self.kind[o.k] {
                    Kind::Text | Kind::Icon | Kind::Line if o.ink => self.lost.entry((o.k, k)).or_default().push((x, y)),
                    Kind::Shape if paper => self.nick.entry((o.k, k)).or_default().push((x, y)),
                    _ => {}
                }
            }
            self.painted[k] += 1;
            self.px[i] = c;
            self.own[i] = Own { k, ink: ink && !paper, paper };
        };
        let mut cap = Cap((0, 0, 0, 0), (0, 0), &mut each);
        // SAFETY: every pointer was recorded from a `&'static` font or mask just before.
        let font = |f: usize| unsafe { &*(f as *const Font4) };
        let m4 = |m: usize| unsafe { &*(m as *const Mask4) };
        match &it.op {
            Op::Fill((x, y, w, h), c) | Op::Region((x, y, w, h), c) => cap.fill(*x, *y, *w, *h, *c),
            Op::Rounded(true, (x, y, w, h), r, c) => cap.frame_r(*x, *y, *w, *h, *r, *c),
            Op::Rounded(false, (x, y, w, h), r, c) => cap.fill_r(*x, *y, *w, *h, *r, *c),
            Op::Text { x, base, s, f, fg, bg, y0, y1 } => {
                cap.text4_rows(*x, *base, s, font(*f), *fg, *bg, *y0, *y1);
            }
            Op::Mask { x, y, m, c, m2, bg } => cap.mask4(*x, *y, m4(*m), *c, m2.map(|(m, c)| (m4(m), c)), *bg),
            Op::Icon { x, y, alt, code, c, bg } => cap.sym_icon(*x, *y, *alt, *code, *c, *bg),
            Op::Raw((x, y, w, h), v) => {
                cap.window(*x, *y, x + w - 1, y + h - 1);
                cap.push_buf(v);
            }
        }
        // the letters' own rows, whatever the text was given
        if let Op::Text { x, base, s, f, fg: c, bg: b, y0, y1 } = &it.op {
            let (top, end) = clip.map_or((*y0, *y1), |(_, y, _, h)| ((*y0).max(y), (*y1).min(y + h)));
            let mut out = Vec::new();
            let mut each = |x: i32, y: i32, c: u16| {
                if (y < top || y >= end) && c != bg && dist(c, bg) * 5 >= full * 2 {
                    out.push((x, y));
                }
            };
            Cap((0, 0, 0, 0), (0, 0), &mut each).text4(*x, *base, s, font(*f), *c, *b);
            if !out.is_empty() {
                self.rows.insert(k, out);
            }
        }
    }

    fn covered(&self, x: i32, y: i32, under: u32) -> bool {
        let k = self.own[(y * W + x) as usize].k;
        k != NONE && self.items[k].cover != 0 && self.items[k].cover != under
    }

    /// Whether `by` may cover `k`: something meant to cover the screen, or parts of a drawing that said so.
    fn meant(&self, k: usize, by: usize) -> bool {
        let (a, b) = (&self.items[k], &self.items[by]);
        (a.ok != 0 && a.ok == b.ok) || (b.cover != 0 && a.cover != b.cover)
    }

    fn judge(&self) {
        // each primitive's clear ink still on the screen
        let mut left = std::vec![0u32; self.items.len()];
        for o in &self.own {
            if o.k != NONE && o.ink {
                left[o.k] += 1;
            }
        }
        for (&(k, by), px) in &self.lost {
            let plain = |i: usize| matches!(self.items[i].op, Op::Fill(..)) && self.kind[i] == Kind::Line;
            if self.meant(k, by) || (plain(k) && plain(by)) {
                continue;
            }
            // what a popup covers anyway doesn't show
            let px: Vec<_> = px.iter().copied().filter(|&(x, y)| !self.covered(x, y, self.items[k].cover)).collect();
            if px.is_empty() {
                continue;
            }
            match (left[k], self.kind[k]) {
                (0, Kind::Text) => self.note("hidden", k, by, &px),
                (0, _) => {}
                _ => self.note("over", k, by, &px),
            }
        }
        for (&k, px) in &self.rows {
            if left[k] > 0 {
                self.note("rows", k, k, px);
            }
        }
        for (&(k, by), px) in &self.nick {
            // a text on a box of its own colour (a picked cell, a key cap): all of its background is on the shape
            if self.meant(k, by) || px.len() as u32 * 10 >= self.painted[by] * 6 {
                continue;
            }
            let px: Vec<_> = px.iter().copied().filter(|&(x, y)| !self.covered(x, y, self.items[k].cover)).collect();
            if !px.is_empty() && left[k] > 0 {
                self.note("nick", k, by, &px);
            }
        }
        let mut touch: BTreeMap<(usize, usize), Vec<(i32, i32)>> = BTreeMap::new();
        for y in 0..H {
            for x in 0..W {
                let o = self.own[(y * W + x) as usize];
                if o.k == NONE || !o.ink || self.kind[o.k] != Kind::Text {
                    continue;
                }
                for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if !(0..W).contains(&nx) || !(0..H).contains(&ny) {
                        continue;
                    }
                    let i = (ny * W + nx) as usize;
                    let n = self.own[i];
                    if n.k == o.k || n.k == NONE || n.paper || !n.ink {
                        continue;
                    }
                    // against something its own background doesn't show around it
                    if dist(self.px[i], self.paper[o.k]) * 4 < dist(self.ink[o.k], self.paper[o.k]) || self.meant(n.k, o.k) || self.meant(o.k, n.k) {
                        continue;
                    }
                    touch.entry((o.k, n.k)).or_default().push((x, y));
                }
            }
        }
        for (&(k, by), px) in &touch {
            if self.kind[by] == Kind::Text && k > by && touch.contains_key(&(by, k)) {
                continue; // the pair, noted once
            }
            self.note("touch", k, by, px);
        }
    }

    fn note(&self, kind: &'static str, k: usize, by: usize, px: &[(i32, i32)]) {
        let (a, b, c, d) = px.iter().fold((W, H, 0, 0), |(a, b, c, d), &(x, y)| (a.min(x), b.min(y), c.max(x), d.max(y)));
        let verb = match kind {
            "touch" => "against",
            "nick" => "cut by the background of",
            _ => "under",
        };
        if kind == "rows" {
            let text = std::format!("{} without rows {b}..{d}, at x {a}..{c}", name(&self.items[k]));
            return crate::clipcheck::found(kind, text, px.len() as i32, self.items[k].site.or(self.items[k].at));
        }
        let text = std::format!("{} {verb} {}, at x {a}..{c}, y {b}..{d}", name(&self.items[k]), name(&self.items[by]));
        crate::clipcheck::found(kind, text, px.len() as i32, self.items[by].site.or(self.items[by].at));
    }
}

fn kind(i: &Item) -> Kind {
    match &i.op {
        Op::Region(..) => Kind::Ground,
        Op::Fill((_, _, w, h), c) => match (*w).min(*h) {
            ..=2 => Kind::Line,
            _ if *c == crate::gfx::BG => Kind::Ground,
            _ => Kind::Shape,
        },
        Op::Rounded(true, ..) => Kind::Line,
        Op::Rounded(false, ..) | Op::Raw(..) => Kind::Shape,
        Op::Text { .. } => Kind::Text,
        Op::Mask { .. } | Op::Icon { .. } => Kind::Icon,
    }
}

fn name(i: &Item) -> String {
    let what = match &i.op {
        Op::Fill((x, y, w, h), c) => std::format!("the fill {x},{y} {w}x{h} #{c:04X}"),
        Op::Region((x, y, w, h), _) => std::format!("the region {x},{y} {w}x{h}"),
        Op::Rounded(f, (x, y, w, h), _, c) => std::format!("the {} {x},{y} {w}x{h} #{c:04X}", if *f { "frame" } else { "box" }),
        Op::Text { s, x, base, .. } => std::format!("{:?} ({x},{base})", String::from_utf8_lossy(s)),
        Op::Mask { x, y, .. } | Op::Icon { x, y, .. } => std::format!("the icon at {x},{y}"),
        Op::Raw((x, y, w, h), _) => std::format!("the pixels {x},{y} {w}x{h}"),
    };
    match i.at {
        Some(l) => std::format!("{what} [{}:{}]", l.file().rsplit('/').next().unwrap_or(""), l.line()),
        None => what,
    }
}
