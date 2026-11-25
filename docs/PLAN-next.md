# oxshell — next work session (6–7 h, autonomous)

You are continuing **oxshell**: a Rust + Lua replacement for Quickshell (Wayland
layer-shell toolkit, CPU rendering) at `~/ME/Programming/projects/shells/oxshell`.
The owner is away. Work through the phases below **in order**, commit after each
one, and keep going until the list is done or time runs out. Do not stop to ask
questions; when a choice is unclear, pick the simpler option, write the reason
in the commit message, and continue.

Read first (15 min max): `README.md`, `docs/api.md`, `src/app.rs` (`flush`,
`draw`), `src/frame.rs` (`Op`, `Frame`, `rasterize`), `src/prelude.lua`,
`examples/hello/shell.lua`, `examples/termshell/bar.lua`.

---

## Hard rules (never break these)

1. **Never touch the live desktop session.** The owner's real shell is running.
   Run test instances inside a nested niri window:
   `niri -c <scratch>.kdl` (minimal config, no `spawn-at-startup`), then start
   oxshell with `WAYLAND_DISPLAY` pointed at the nested socket. Session-lock and
   output-scale tests **only** nested.
2. **Never send keystrokes (`wtype`, `ydotool`) unless an oxshell panel in the
   nested compositor holds keyboard focus.** A stray key once typed into the
   owner's chat window.
3. **Never PAM-authenticate as the real user** (faillock can lock them out).
4. **Do not edit** anything under `~/.config/quickshell`, `~/.config/niri`
   (outside a scratch dir), or `~/shell-switcher`. Do not re-run
   `contrib/install-termshell-ox.sh` or `cargo install` — `~/.cargo/bin/oxshell`
   may be the owner's running shell.
5. **Commits:** small, descriptive, one per phase or sub-step. **No AI
   attribution lines** (no `Co-Authored-By: Claude`, no "Generated with").
   Do not push; there is no remote.
6. **Machine is low on RAM and the network is flaky.** One `cargo build` at a
   time, no parallel agents/workflows, no new heavy dependencies. If a crate
   download fails, retry once, then design around it.
7. `cargo` is not on PATH in the tool shell: `export PATH=$HOME/.cargo/bin:$PATH`.
   Interactive shell is fish; scripts should be bash.
8. Don't use `pkill -f oxshell` (it matches your own shell commands); kill by
   the PID you started.

## Definition of done for every phase

- `cargo build --release` has no warnings; `cargo test` passes (8 tests today —
  keep them passing and add new ones).
- `examples/termshell` and `examples/minimal` still start in nested niri and
  render (take a `grim` screenshot of the nested output and look at it).
- RSS of `oxshell -c termshell` stays **≤ 32 MB** (`smaps_rollup`). Today:
  ~29 MB RSS / ~20 MB PSS / ~5.5 MB anonymous, 0.4 % idle CPU.
- `docs/api.md` updated for any new Lua API.
- Append a short entry to `docs/CHANGELOG-session.md` (create it): what
  changed, numbers before/after, anything left undone.

---

## Phase 0 — Baseline measurements (20 min)

Write `contrib/bench.sh` (bash) that, given a PID, samples for 60 s:
- CPU: delta of utime+stime from `/proc/PID/stat` → percent.
- Memory: `Rss`, `Pss`, `Anonymous` from `/proc/PID/smaps_rollup`.
- Frames: count of commits — add an env var `OXSHELL_STATS=1` that makes
  oxshell print `frames=N bytes_damaged=M` to stderr every 10 s (counters in
  `App`, cheap, off by default).

Run termshell in nested niri with the clock ticking; record baseline numbers in
the changelog. Commit.

## Phase 1 — Skip identical frames (45 min)

Goal: if a panel's `draw()` produces the same op list as last time, do not
rasterize, attach, or commit.

- Make ops comparable. Add a cheap `fn same(&self, other: &Op) -> bool`
  (don't derive `PartialEq` on `tiny_skia::Path`):
  - `Rect`, `Clip`: field equality.
  - `Text`: `Key` equality + position + colour.
  - `Image`: `Rc::ptr_eq` + geometry + opacity + cover.
  - `Shape`: compare the path's `bounds()` and `points()` slices + colour/stroke.
- Store the previous frame's ops in `Panel` (`prev_ops: Vec<Op>`). Areas must
  still be updated from the new frame even when skipping (handlers may be new
  closures).
- If identical and the size/scale didn't change: set `dirty = false`, free the
  new ops, return early — **no frame callback is requested**, so idle panels
  go fully quiet.
- Test: a Rust unit test that builds two frames with identical ops → `same`
  is true; change one colour → false.
- Measure with `OXSHELL_STATS=1`: the termshell bar should now commit ~1×/s
  (clock) instead of on every Lua callback. Commit.

## Phase 2 — Damage tracking (2–2.5 h) — main task

Goal: redraw and send only the changed rectangles.

Design:
1. **Op bounds.** `fn bounds(&self, frame: &Frame) -> Option<IRect>` in device
   pixels (after `scale`), clipped by the active `Clip`. Text bounds: use the
   shaped line's width/height from `text.rs` (expose it); pad 1 px for
   anti-aliasing. Shapes: `path.bounds()` + stroke/2 + 1 px.
2. **Diff.** Walk old and new op lists in parallel (index-wise). For each index
   where ops differ, add old bounds ∪ new bounds to the damage set. If lengths
   differ, damage the bounds of every op from the first differing index on. If
   >50 % of the panel area is damaged, or the size/scale changed, fall back to
   full damage. Merge damage into at most 4 rectangles (union overlapping /
   close ones; when over the limit, union everything into one).
3. **Buffer reuse.** Partial redraw needs the previous pixels. `SlotPool`
   gives a new slot each time, so keep **two persistent buffers per panel**
   (front/back) created from the pool, track each buffer's "age", and when
   drawing into a buffer repaint `damage_now ∪ damage_since_that_buffer_was_last_drawn`
   (classic buffer-age scheme). If the compositor hasn't released the buffer
   (`wl_buffer.release` not seen), allocate a third or fall back to full redraw
   into a fresh one — never write into a buffer the compositor still holds.
   Check how SCTK 0.21's `slot::Buffer` exposes release state before designing
   around it.
4. **Rasterize with a clip.** Change `rasterize` to take a list of damage
   rects: for each rect, clear that rect to transparent, then draw every op
   whose bounds intersect it, with a `tiny_skia::Mask` or a clip rect limiting
   output to the damage rect. Rect ops can just be intersected manually (they
   already clip). Glyph blits in `text.rs` need the clip passed through.
5. **Swizzle only damaged pixels.** The RGBA→BGRA loop must only touch damaged
   rows/columns — today it walks the whole buffer every frame.
6. **Tell the compositor.** Replace the single
   `damage_buffer(0,0,pw,ph)` with one call per damage rect.
7. **Lazy panels** (wallpaper) keep today's behaviour: full redraw, fresh pool,
   `malloc_trim`. Don't keep two full-screen buffers for them.
8. **Lock surfaces**: same path as layer panels; verify nested.

Tests:
- Unit: diff of two op lists → expected damage rects (text change in the
  middle of a bar damages only that region; op inserted at start → falls back
  correctly; >50 % → full).
- Unit: rasterize full vs rasterize-with-damage on top of the previous image
  produce **byte-identical** pixmaps for a few scripted frame pairs (this is
  the key correctness test — write it before the optimisation).
- Visual: run termshell nested for 5 min with theme changes
  (`oxshell -c termshell msg theme next` every few seconds), launcher open/close,
  hover over bar items. Screenshot at the end and compare with a fresh start —
  no stale pixels, no garbage.
- Numbers: bench before/after. Expect idle CPU and `bytes_damaged` to drop a lot
  for the bar; RSS may rise slightly from the second buffer — must stay ≤ 32 MB
  (bars are small; that's ~2 × w × 26 × 4 bytes).

Commit in steps (bounds, diff, buffers, clipped rasterize, wiring), each building
and passing tests.

## Phase 3 — Layout & widget helpers in Lua (1.5 h)

Today shells lay out by hand (`ox.hbox`, manual x/y). Add to `src/prelude.lua`
(pure Lua, no new Rust unless needed):
- `ox.row(ui, items, opts)` / `ox.col(ui, items, opts)`: items are `{w=, h=,
  grow=, draw=function(ui, x, y, w, h)}`; supports `spacing`, `padding`,
  `align`, and `grow` to share leftover space. Returns total size.
- `ox.button(ui, x, y, w, h, opts)`: label/icon, hover and pressed colours,
  `on_click`.
- `ox.slider(ui, x, y, w, h, value, opts)`: drag via `ui:area` press/motion,
  wheel to step, `on_change(v)`.
- `ox.toggle(...)`, `ox.progress(...)`.
- `ox.scroll(ui, x, y, w, h, content_h, state, draw)`: clip + wheel offset
  stored in `state`.
Check what pointer events `ui:area` already delivers (press/release/motion?);
if drag needs a new event, add it in `app.rs` pointer handling and document it.
Add `examples/widgets/shell.lua` showing every widget; screenshot it nested.
Unit-test the layout math with a Lua test run from a Rust test (mlua).

## Phase 4 — Text input field (1.5 h)

`ox.textfield(ui, x, y, w, h, state, opts)` where `state = {text=, cursor=,
sel=}`:
- Cursor movement (Left/Right/Home/End, Ctrl+Left/Right by word), Backspace,
  Delete, Ctrl+Backspace, selection with Shift, Ctrl+A, Ctrl+C/V/X via
  `wl-copy`/`wl-paste` (`ox.exec`), UTF-8-safe (move by codepoint; use
  `utf8` library in Lua 5.4).
- Rendering: text, cursor bar, selection highlight; scroll horizontally when
  text is wider than the field (needs `ui:measure` of a prefix — check it's
  cheap with the text cache).
- Wire it into the termshell launcher (replace the hand-rolled input) **only if**
  behaviour stays identical; otherwise just ship it in `examples/widgets`.
- IME (text-input-v3) is out of scope; note it in docs.
Tests: a Lua-level unit test for the editing state machine (pure functions,
no Wayland).

## Phase 5 — Docs & tutorial (45 min)

- `docs/tutorial.md`: from zero to a bar with workspaces, clock, volume slider
  and a launcher, using the new widgets. Every snippet must actually run —
  copy them into `examples/tutorial/` and start it nested.
- Update `README.md` feature list and the RAM numbers from the bench.

## Phase 6 — Self-review (30 min, last)

Re-read the whole diff since the start of this session (`git diff <start>..`)
looking for: buffers written while held by the compositor, off-by-one in damage
rects at fractional scale (test 1.25 nested), panics on zero-size rects,
regressions in lock-screen redraw, Lua errors that would kill a panel. Fix what
you find, run everything again, final commit, and finish the changelog with:
what's done, numbers, what's left.

---

## If you finish early

Pick from this list in order, one commit each:
1. `OXSHELL_STATS` → also expose `ox.stats()` to Lua.
2. Bluetooth and network wrappers in `src/lib/` over `ox.dbus` (BlueZ,
   NetworkManager) — read-only state + `on change` events, documented.
3. Optional GPU backend **design doc only** (`docs/gpu.md`): where the seam is,
   RAM cost, feature flag. No code.

## If you get stuck

- On one approach for > 45 min: write what you tried in the changelog, take the
  simpler fallback (e.g. full redraw but skip identical frames is already a big
  win), and move to the next phase.
- If the nested compositor won't start, keep going with unit tests and say so
  in the changelog; never fall back to testing on the live session.
