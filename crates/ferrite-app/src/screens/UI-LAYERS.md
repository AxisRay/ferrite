# UI layers

An image is built with exactly one UI. A UI is a screen size and a set of text roles: the drawing for every screen
can differ per UI, while the keys, the state and the logic are the same code for all of them.

| UI | Feature | Screen | Text | Goldens | Tests |
|---|---|---|---|---|---|
| `rt950` (default) | `ui-rt950`, or none | 240×320 portrait | 12/14/15 px | `sim/golden/` | `just test` |
| `rm08` | `ui-rm08` (on with `radio-rm08`) | 320×240 landscape | 16/18/20 px | `sim/golden/rm08/` | `just test rm08` |
| `rt950xl` (Ferrite XL) | `ui-rt950xl` | 240×320 portrait | 16/18/20 px | `sim/golden/rt950xl/` | `just test rt950xl` |

## How a UI is chosen

- **The feature.** `ferrite-ui` has one `ui-*` feature per UI, and it is the only switch: `radio-rm08` turns on
  `ui-rm08`; the simulator and the firmware have `ui-rt950xl` for Ferrite XL. Two at once is a compile error, and so
  is `radio-rm08` without `ui-rm08`. ferrite-ui's `build.rs` publishes the UI (`links` metadata, `cargo:ui=`), and
  ferrite-app's `build.rs` reads it (`DEP_FERRITE_UI_UI`), so ferrite-app follows whoever turned the feature on
  (the reader and restorer images reach it through `ferrite-store`). ferrite-app's `build.rs` also sets
  `cfg(ui = "...")`, which only `screens/mod.rs` uses.
- **The text roles and bars.** `ferrite_ui::fonts` has one `mod pick` per UI: its name (`fonts::UI`), its fonts for
  the roles (`BODY`, `BODY_B`, `MENU`, `TITLE`), the bars' heights and the few per-UI metrics shared helpers need
  (`TAG_EXTRA`). Nothing else names a UI.
- **The screen size.** `ferrite_ui::panel::{W, H}`, from `ferrite_core::model::MODEL`. Shared code never writes 240
  or 320; a layout file may (it is one screen's drawing for one size).
- **Each screen's drawing.** `build.rs` writes, for every screen directory with layouts, the `mod layout;` line that
  builds this UI's file or its fallback's. The screen's `mod.rs` reads it with `layout!("<screen>")`.

## Fallbacks

`build.rs` holds the one table (`FALLBACK`): which UIs a UI's screens fall back to, in order, where a screen has no
file of its own.

```rust
const FALLBACK: &[(&str, &[&str])] = &[("rt950", &[]), ("rm08", &["rt950"]), ("rt950xl", &["rm08", "rt950"])];
```

`rt950.rs` is every split screen's base. Ferrite XL tries the RM-08's file before the RT-950's because the RM-08's
layouts are written for the 16 px roles; the RT-950's 12 px numbers would cut XL's text off. A layout that only
works landscape (home's `rm08.rs`) means XL needs its own file for that screen.

## The per-screen contract

A split screen is a directory:

```
screens/<screen>/mod.rs          the state, keys, hints and helpers: the same for every UI
screens/<screen>/rt950.rs        the RT-950 Pro's drawing (required: every UI's last fallback)
screens/<screen>/rm08.rs         the RM-08's drawing (optional)
screens/<screen>/rt950xl.rs      Ferrite XL's drawing (optional)
screens/<screen>/<ui>/...        a layout's own submodules (`#[path = "<ui>/x.rs"] mod x;` in `<ui>.rs`)
screens/<screen>/<ui>_tests.rs   a UI's own tests of its drawing, on crate::tests's harness (optional)
screens/<screen>/<ui>_cov.rs     the same on screens::cov's harness (optional)
```

- **A layout file** starts with `use crate::screens::<screen>::*;`, so it sees everything in `mod.rs` without
  listing imports. It provides exactly the items the screen's `mod.rs` lists in its contract comment next to
  `layout!`, and nothing else is reached from outside. For every screen that includes `render`; most add a few
  named consts or fns the logic needs (rows per page, where a row sits).
- **`mod.rs`** never names a radio or UI, never tests `LARGE` or `W > H`, and never writes a literal screen size.
  Helpers other screens call stay in `mod.rs` and must not depend on the layout. A per-UI number such a helper needs
  goes in `ferrite_ui::fonts`'s `pick` (as `TAG_EXTRA` did for `home::head_right_w`).
- **Tests.** A UI's test files are built only in that UI, never as a fallback, as `ui::<screen>` under their
  harness. A test of one UI's drawing goes there whole. A shared test whose setup is the same everywhere but whose
  pixel checks differ calls a probe every UI's test file provides (`ui::home::receiving_drawn(&fb)`,
  `ui::home::hint_area(layout)`), or asks the screen's contract (home's `slot_rect`). Never another layout's items,
  and never `W > H`: what a build has is asked of its features (`cfg!(feature = "drive-view")`).
- **Rules.** `ferrite-checks`' `ui_cfg_stays_in_its_places` keeps `feature = "ui-` in `fonts.rs` and `cfg(ui = ...)`
  in `screens/mod.rs`; `split_screens_share_no_screen_size` keeps 240, 320, `LARGE` and `W > H` out of every split
  screen's `mod.rs`; a screen's `rt950.rs` may name the 12 px fonts.

Home's contract (`screens/home/mod.rs`): `render(app, band, cx)` (after `mod.rs` has cleared a new page),
`uncover(app, lcd, rect)`, `hint_strip(app, lcd, cx)` (the frame asks it before drawing the hints: the RM-08 draws
C's strip there), and for tests `slot_rect(s, active)`. The RM-08's layout has its rows and drive view as
submodules (`home/rm08/land.rs`, `home/rm08/drive.rs`); no other UI builds them. Home's probes for shared tests:
`receiving_drawn`, `hint_area`, `off_slot_drawn`, `muted_rx_drawn`, `a_border_px` (`<ui>_tests.rs`) and `meter_at`
(`<ui>_cov.rs`).

## Adding a UI or a screen size

1. **Features.** `ui-<name> = []` in `crates/ferrite-ui/Cargo.toml`, its line in ferrite-ui's `build.rs`, and
   `ui-<name> = ["ferrite-ui/ui-<name>"]` in `sim/Cargo.toml` and `firmware/Cargo.toml`. Add it to the one-UI
   `compile_error!` in `fonts.rs`.
2. **Fonts and bars.** A `mod pick` block in `fonts.rs` with `UI = "<name>"`, the role fonts and the metrics.
3. **Screen size.** A new radio's size comes from its `ferrite_core::model` entry; a new UI on an existing radio
   keeps the radio's.
4. **Fallback.** A line in `build.rs`'s `FALLBACK`: which UI's files this one starts from.
5. **Tests and goldens.** A line in the justfile's `_radio_features` for `just test <name>`. The simulator's goldens
   go in `sim/golden/<name>/` by themselves (`fonts::UI`); write them with `FERRITE_BLESS=1 just golden <name>`
   once the screens pass the clip check.
6. **Screens.** Each screen falls back until it has its own `<name>.rs`; add them where the fallback's drawing
   doesn't fit.

## Splitting a screen

1. Move `screens/<screen>.rs` to `screens/<screen>/mod.rs`; take the drawing out into `rt950.rs` (upstream's code
   as it was) and the other UIs' files.
2. Add `layout!("<screen>")` to `mod.rs` and list the contract in a comment beside it.
3. Move tests that check one UI's geometry into `<ui>_tests.rs`; make shared tests ask through the contract.
4. Check the RT-950's code (below), run `just test` and `just test rm08`; the RM-08's goldens must not change, and
   the RT-950's are never re-blessed.

## The RT-950's cost: zero, except listed deltas

The rule: **every function of the RT-950 Pro's image has the same instructions** (branch offsets and literal-pool
addresses aside: the linker orders functions by symbol name, so moving a function into a layout module moves it in
the image), **and the image is no bigger**, except for the deltas listed below. A delta is allowed only when it buys
cleaner separation: a clearer contract, less duplication, a helper moved behind the layout boundary, or `rt950.rs`
no longer having to stay upstream's code verbatim. Each one is recorded here with its commit, its bytes and what it
bought.

The check, per split (builds with a fixed build id, `FERRITE_COMMIT=cmp0000`):

1. Build both trees' RT-950 images (tx and receive) and keep the ELFs.
2. Compare each symbol's size (`llvm-nm -S`, with the layout module's path segment normalised away).
3. Compare the disassembly per function with addresses, immediates and data words stripped: only branch-target
   labels may differ.
4. The SPI parts (`target/parts/`) are identical.

| Commit | Bytes (tx and receive images) | Functions | Separation bought |
|---|---|---|---|
| 811a4852 | +48 | `Home::render` +116, `home::render` (the layout's) −68 | home's page change (HOME-3.1) back in `mod.rs` once, not copied into every UI's `render` |

Running total: **+48 B**.
