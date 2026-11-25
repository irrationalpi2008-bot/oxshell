# Session changelog — 2026-11-25 (autonomous session)

All measurements: `oxshell -p examples/termshell` in a nested niri window
(winit output 945×1026 @ scale 1; started with `contrib/nested.sh`), so the
absolute RSS is lower than on a real 1080p+ output. Compare rows, not with
older numbers. CPU over 60 s with `contrib/bench.sh`, clock ticking, no input.

## Phase 0 — baseline

- `contrib/bench.sh PID [secs]`: CPU % from /proc/PID/stat, Rss/Pss/Anonymous
  from smaps_rollup.
- `OXSHELL_STATS=1`: prints `frames= bytes_damaged= draws=` every 10 s.
- `contrib/nested.sh`: nested niri sandbox (own XDG_RUNTIME_DIR for IPC
  sockets, private D-Bus session, scratch HOME, NIRI_SOCKET → nested niri).
  Validates the scratch niri config first because niri falls back to its
  default config (which spawns programs) on a parse error.

Baseline (termshell, nested):

| metric | value |
|---|---|
| CPU idle | 0.48 % |
| RSS / PSS / Anon | 20.8 / 13.5 / 2.9 MB |
| commits per 10 s | ~43 (bar redraws on every Lua callback: sys poller, clock) |
| bytes damaged per 10 s | ~4.2 MB (whole bar, 945×26×4, every commit) |

## Phase 1 — skip identical frames

- `Op::same` / `frame::same_ops`: cheap structural comparison (Rect/Clip field
  equality, Text key+pos+colour, Image `Rc::ptr_eq`+geometry, Shape
  bounds/points/verbs+colour/stroke).
- `Panel.prev_ops` + `prev_geom (pw, ph, scale)`: if `draw()` produced the same
  ops at the same geometry, no rasterize / attach / commit / frame callback;
  hit areas are still replaced (handlers are new closures each draw).
- Ops are not kept when they would be the only owner of an image (uncached
  wallpaper cover) — that panel simply doesn't get frame skipping, instead of
  holding an extra full-screen pixmap.

| metric | before | after |
|---|---|---|
| draw() calls / 10 s | ~43 | ~43 |
| commits / 10 s | ~43 | ~12 (clock + sys poller changes) |
| bytes damaged / 10 s | ~4.2 MB | ~1.2 MB |
| CPU idle | 0.48 % | 0.40 % |
| RSS / PSS / Anon | 20.8 / 13.5 / 2.9 MB | 21.0 / 13.7 / 3.0 MB |

## Phase 2 — damage tracking

- `frame::op_bounds`: device-pixel bounds per op (text = shaped line box +
  size/3 px padding for overhanging glyphs; shapes = path bounds + stroke/2 + 1,
  not clipped because shapes are drawn without the clip; images ±2 px).
- `frame::diff`: index-wise compare (op differs *or* its clipped bounds differ
  → damage old ∪ new bounds). That is exact for lists of different lengths
  too, so the "damage everything after the first difference" rule wasn't
  needed. `merge`: ≤ 4 rects, near/overlapping rects joined, > 50 % → full.
- `frame::render`: full damage = old path (rasterize + swizzle the whole
  buffer); partial = per rect, draw ops whose bounds hit it into a rect-sized
  pixmap with an integer offset, then copy back with the RGBA→BGRA swizzle
  (only damaged pixels are touched). Byte-identical to a full redraw at scale
  1, 1.25 and 2 (unit test, plus a mutation check that tight bounds fail it).
- Buffers: two persistent buffers per panel from one SlotPool (2× size);
  a buffer is only drawn when `slot::Buffer::canvas()` returns Some (SCTK
  returns None until `wl_buffer.release`). Buffer age: each buffer accumulates
  the damage of frames drawn into the other one and repaints
  `damage ∪ pending`. If both are held, wait for a release (it wakes the loop)
  for up to 300 ms, then fall back to a one-off buffer with a full redraw.
- One `damage_buffer` per rect. Lazy panels keep the old path (fresh pool,
  no persistent buffers, malloc_trim). Lock surfaces use the layer path.
- Visual test: 5 min nested with `theme next` every 3 s, launcher toggles and
  `bar cycle` (100 iterations); final screenshot vs fresh start differs only
  in time-dependent text (clock, uptime, mem/battery values). Hover could not
  be exercised (no safe pointer injection into the nested compositor);
  op-insertion cases that hover causes are covered by unit tests.

| metric | phase 1 | phase 2 |
|---|---|---|
| commits / 10 s | ~12 | ~12 |
| bytes damaged / 10 s | ~1.2 MB | ~77 KB (clock tick ≈ 70×14 px) |
| CPU idle | 0.40 % | 0.38 % (now dominated by Lua draw calls, ~43 / 10 s) |
| RSS / PSS / Anon | 21.0 / 13.7 / 3.0 MB | 20.7 / 13.4 / 3.0 MB |
| after 5 min stress | — | 23.1 / 15.3 / 4.0 MB |

## Phase 3 — layout & widgets

- Rust: `ui.down` (left button held), area handlers get `(button|dir, x, y)`,
  new `drag(x, y)` / `release(x, y)` handlers with a pointer grab from the
  press until release, and areas are clipped by the current `ui:clip`.
- Prelude: `ox.layout` (pure flex math), `ox.row` / `ox.col`, `ox.theme`,
  `ox.button`, `ox.slider`, `ox.toggle`, `ox.progress`, `ox.scroll`.
- `examples/widgets`: gallery of every widget (screenshot checked nested).
- Tests: flex math + row/col boxes, widget handler behaviour (Lua via mlua).

## Phase 4 — text input

- `ox.textedit(state, name, text, mods, opts)`: pure editing state machine
  (codepoint cursor/selection, word moves/deletes, Shift selection, Ctrl+A,
  Ctrl+C/X/V through wl-copy/wl-paste or an injected clipboard, submit/cancel).
- `ox.textfield(...)`: draws text, cursor, selection; horizontal scrolling
  keeps the cursor visible; click places the cursor, drag selects (pointer
  positions are resolved in the next draw because `ui:measure` only exists
  during draw). Prefix measuring goes through the shaped-line cache; each
  distinct prefix is shaped once and dropped after 8 unused frames.
- Not wired into the termshell launcher: its input is append-only with an
  inline `run ❯ query` prompt and Ctrl+U; a textfield would change both look
  and behaviour, so it ships in `examples/widgets` only.
- Tested: Lua unit test of the state machine; nested, wtype into the widgets
  panel (exclusive keyboard, nested compositor only): UTF-8 deletes, typing
  "✓", Ctrl+Left, Shift selection, long text scrolls horizontally.
- IME (text-input-v3) is out of scope (documented).

## Phase 5 — docs & tutorial

- `docs/tutorial.md`: clock → workspaces → volume slider → launcher, using
  `ox.row`, `ox.button`, `ox.slider`, `ox.textfield`/`ox.textedit`,
  `ox.scroll`. Each step is a complete config in `examples/tutorial/N-*`;
  all four were started nested and screenshotted (launcher opened over IPC,
  typed into with wtype in the nested compositor, filtered list checked).
  wpctl isn't reachable from the sandbox (separate runtime dir), so the volume
  slider was checked for rendering only — by design it can't touch the real
  volume during tests.
- Row/col `padding` now also takes `{ x =, y = }` (the tutorial bar needs
  end padding without shrinking the items vertically).
- README: feature list, rendering notes, nested before/after numbers.

## Phase 6 — self-review

Re-read `git diff 43f6ff8..`. Fixed:
- A configure is now always answered with a full redraw + commit (the last
  frame is forgotten); before, a configure with unchanged size could be
  "skipped" as an identical frame, leaving the ack without a commit.
- Frames whose ops changed but whose damage is empty (only off-panel or fully
  clipped ops changed) are treated like identical frames instead of
  committing a buffer with no damage.
- `docs/PLAN-next.md` (the owner's untracked plan) had been swept into the
  widgets commit with `git add docs`; untracked again (file left on disk).

Checked, no change needed: buffers are only written after
`slot::Buffer::canvas()` returns Some (= released); geometry changes drop the
old buffers (SCTK destroys a held buffer on release); zero-size rects are
filtered by `merge` and `Pixmap::new` → skip; Lua errors in widget handlers
go through `App::call` (printed, panel keeps running).

Nested checks after the fixes: scale 1.25 — 60 s stress, end vs fresh start
differs only in the clock's seconds digit; lock screen (`msg lock now`,
unlocked with `msg shell eval ox.unlock()`, no PAM) draws and the cursor
blink repaints; `examples/minimal`, `examples/widgets`, all tutorial steps
start and render.

Known limitations / not done:
- Hover/drag were not exercised with a real pointer (no safe way to inject
  pointer events into the nested compositor without touching real input
  devices); covered by unit tests of the handlers only.
- Clips don't nest (`ui:clip()` resets to none), so `ox.scroll` /
  `ox.textfield` must not be put inside another clipped widget.
- Text bounds use a padding heuristic (font size / 3 + 1 px); a font with
  glyphs overhanging more than that could leave stale pixels. Test fonts pass.
- Idle CPU is now dominated by Lua `draw()` calls (~43 / 10 s for termshell
  because every Lua callback marks every panel dirty); a per-panel dirty
  tracking API would be the next win.

Final numbers (termshell, nested 945×1026 @1, 60 s idle):

| metric | session start | end |
|---|---|---|
| CPU idle | 0.48 % | 0.30–0.38 % |
| RSS / PSS / Anon | 20.8 / 13.5 / 2.9 MB | 20.8 / 13.5 / 3.1 MB |
| commits / 10 s | ~43 | ~12 |
| bytes damaged / 10 s | ~4.2 MB | ~75 KB |
| tests | 8 | 15 |

## Extra 1 — ox.stats()

`ox.stats()` returns `{frames, bytes_damaged, draws, rss_kb}` (totals since
start; RSS from /proc/self/statm). App mirrors its counters into the Lua host
on each commit.

## Extra 2 — Bluetooth and network modules

`require("ox.bluetooth")` (BlueZ ObjectManager: adapter, devices, battery) and
`require("ox.network")` (NetworkManager: state, connectivity, primary
connection, Wi-Fi SSID/strength). Read-only; any signal from the service is
debounced (250/300 ms) into a full re-read, then `ox.emit("bluetooth"|"network")`.
Checked nested against the real system bus (read-only calls): adapter + 2
devices, Wi-Fi SSID and strength, events fire. RSS +~1 MB with both loaded.

## Extra 3 — GPU design doc

`docs/gpu.md`: seam (`frame::render` + buffer handling behind a `Backend`
trait; op list, diff and damage stay), EGL/GLES sketch (scissor clips, SDF
shapes, glyph atlas, buffer-age damage), RAM cost, `gpu` cargo feature +
per-panel `renderer = "gpu"` opt-in. Recommendation: only for large animated
surfaces. No code.

# Marathon session (2026-11-25, 6 h)

## Pointer tests

`src/bin/oxtest.rs` + `contrib/nested.sh pointer ...`: a virtual pointer
(zwlr_virtual_pointer_v1) in the nested compositor. The binary refuses to run
unless OXTEST_DISPLAY == WAYLAND_DISPLAY, which only nested.sh sets. Verified
on examples/widgets: hover highlight, button clicks, slider drag, toggle,
wheel on slider, text-field drag selection, scroll-box wheel.

## Reactive panels

`ox.panel{reactive = true}` + `ox.state{}`: a reactive panel is excluded from
the redraw-after-every-callback rule; writes to `ox.state` keys it read during
its last draw call `panel:redraw()` (value-changed only). Input now always
marks the panel it hits dirty (fire() and key()), so reactive and lazy panels
react to clicks/keys. examples/widgets is reactive: 0 draws per 10 s idle
(was one draw per Lua callback). Unit test covers tracking, same-value writes,
watch reset, errors in draw. Note: one wtype run produced 10 repeated "!" —
wtype uploads a new keymap for shifted symbols; not reproducible with plain
keys, not an oxshell issue as far as I can tell.

## Nested clips, exact text bounds, damage fuzzing

- `ui:push_clip` / `ui:pop_clip` (intersecting clip stack; `ui:clip` keeps its
  absolute meaning). `ox.scroll` and `ox.textfield` now nest.
- Text damage bounds are the real glyph ink (rasterised once per shaped line,
  cached in the line entry) + 1 px, instead of line box + size/3 padding.
  termshell bytes damaged per 10 s: ~75 KB → ~25 KB.
- New `damage_fuzz` test (random frames + random edits at scales 1/1.25/1.5/2,
  1000 pairs; also ran 4 other seeds) found three real partial-redraw bugs,
  all fixed:
  1. ops after a Clip whose rect missed the temp pixmap were skipped — but
     shapes ignore clips, so a shape vanished in partial redraws;
  2. bilinear image scaling differs by ±1 with the pixmap origin → images are
     now scaled at the origin and blitted at an integer offset;
  3. tiny-skia's anti-aliased path filling is not translation-invariant (and a
     pixmap edge cutting a shape changes coverage several px away) → damage
     rects that touch a shape are painted in a scratch pixmap with the
     buffer's origin that fully contains those shapes. Other rects still use
     a rect-sized pixmap (+4 px margin).

## Windows and popups

- `ox.window{}`: xdg_toplevel windows (title, app_id, min size, `close`
  callback; default close = hide). Size follows the compositor's configure.
- `ox.popup{parent = panel, rect, anchor, gravity, offset, grab}`: real
  xdg_popups attached to a layer surface (or window/popup) with an
  xdg_positioner (flip + slide constraints). With `grab`, the popup grabs the
  seat using the latest button/key serial and is dismissed by an outside
  click (`close` callback, `visible` → false). Popups whose parent isn't
  mapped yet are retried every flush; popups are destroyed before their
  parent (`remove_panels`).
- examples/windows: bar → popup menu, bar → settings window. Tested with the
  virtual pointer: popup opens below the button and outside the bar, item
  click picks + hides, outside click dismisses; window opens tiled by niri,
  slider drag + typing inside it work, close button and niri's close-window
  both hide it. Lock screen still fine.
- Found while testing: in a nested niri, wtype key releases sometimes arrive
  late (alacritty repeats the same way), so contrib/nested.sh now sets
  `repeat-delay 3000`.

## Toplevels, idle, cursors

- `ox.toplevels()` / `ox.on("toplevels")` / `ox.toplevel(id, action)` over
  wlr-foreign-toplevel-management (title, app_id, states, outputs, parent;
  activate/close/minimize/maximize/fullscreen). Data is kept from startup; Lua
  events start with the first `ox.toplevels()` call.
- `ox.idle(ms, {idle, resume})` / `ox.idle_cancel` (ext-idle-notify-v1) and
  `panel:inhibit_idle(bool)` (idle-inhibit-unstable-v1).
- Cursor shapes (wp-cursor-shape-v1): hand over click/drag areas, `cursor =`
  per area, text cursor in `ox.textfield`. Before this oxshell never set a
  cursor (whatever the last surface left was shown).
- examples/taskbar: window buttons (click focus / minimize, middle-click
  close, wheel), caffeine toggle, idle indicator.
- Tested nested: list + events with two alacritty windows, activate and close
  through buttons, idle fires after 1.5 s and resumes on pointer motion, no
  idle while an inhibiting panel is shown, hand/arrow cursors (grim -c).

## Audio

`require("ox.audio")`: default sink/source, device lists, per-app streams,
volume/mute/default/move controls, all through `pactl` (pipewire-pulse). One
long-running `pactl subscribe`; device/server events re-read everything
(4 × pactl, debounced 150 ms), stream events only re-read streams (1 × pactl,
250 ms) — playback produces ~1 stream event/s. Parser unit test from real
`pactl -f json` output; read-only live check against the real PipeWire
(PULSE_SERVER pointed at it, no set calls).

## greetd greeter

- `ox.greetd(req, fn(reply, err))`: greetd IPC (u32 length + JSON) on a
  worker thread over one persistent connection (`src/greetd.rs`, unit test
  with a fake server thread).
- `require("ox.greeter")`: login state machine (prompts, info/error messages
  auto-acknowledged, auto start_session with G.cmd/G.env, cancel on error).
- examples/greeter: full-screen greeter (user + password fields, PAM
  messages, clock). Tested nested against a fake greetd (python, in the
  sandbox): password typed before the prompt, wrong password → error and
  cleared field, retry → success → `start_session` with the configured
  command/env → greeter exits. No PAM involved.

## polkit agent

- `src/services/polkit.rs`: AuthenticationAgent object on the system bus,
  registered for $XDG_SESSION_ID. BeginAuthentication is an async zbus method
  that waits (async-channel, already a zbus dependency — no download) until
  Lua answers. `polkit_respond` runs polkit-agent-helper-1 (cookie on stdin,
  password on the PAM prompt, SUCCESS/FAILURE), password bytes zeroed after.
- examples/polkit: dialog with queueing, PAM messages, retry, cancel.
  `OXSHELL_POLKIT_DRYRUN=1` skips registration (for theming / tests).
- Tested: helper conversation with a fake helper (unit test); dialog in
  dry-run with fake events (request → failure message → cancel).
- NOT tested: registering on the real system bus and a real request. The
  session has no polkit agent right now, so a test registration would have
  received real prompts; the attempt was blocked by the tool's permission
  policy and I didn't work around it. Needs a manual check:
  `oxshell -p examples/polkit` then `pkexec true` (cancel or type your password).

## termshell: events instead of polling

`examples/termshell/sys.lua` takes volume from `ox.audio` events and the
network from `ox.network` (connection name, same text nmcli showed), and
reads brightness from /sys/class/backlight directly. The old wpctl /
brightnessctl / nmcli polling stays as the fallback when those services are
missing. Before: 2 processes every 2 s + nmcli every 10 s (~1.1 spawns/s);
now: one long-lived `pactl subscribe` and no periodic spawns. `ox.audio`
only re-reads playback streams when `watch_streams = true` (stream events
arrive ~1/s during playback). Checked nested with PULSE_SERVER pointed at the
real PipeWire (read-only): vol 36 %, wlan connection name shown.

## Rendering: gradients, rounded images, italics, spans/markup, shadows

- Linear gradients for `ui:rrect` / `ui:circle` colours and `ui:gradient`
  (colour list or explicit stops, angle). Op::Shape gained `grad`.
- `ui:image(..., {radius = r})`: rounded corners via a Pattern-shaded rounded
  rect; counted as an anti-aliased path for exact partial redraws.
- `italic` text option (Key gained `italic`).
- Prelude: `ox.spans`, `ox.parse_markup` / `ox.markup` (Pango subset used by
  notifications), `ox.shadow` (stacked translucent rounded rects).
- The fuzz test now generates gradient shapes and rounded images; 1000 pairs
  × 4 seeds pass. examples/render shows everything (screenshot checked).
- Note: an earlier build attempt was OOM-killed while another project's
  memory-pressure benchmark held most of the RAM; later builds use
  `nice -n 10 cargo build -j 2`.

## Clipboard

`ox.clipboard.get/set/watch` over wlr-data-control (`src/clipboard.rs`):
offers tracked per data-control offer, reads through a pipe on a worker
thread (3 s timeout, 64 MB cap), sources served from memory until cancelled.
The device is created as soon as the seat appears (a device created on first
use doesn't know the selection yet — found by the paste test). Text fields
now use it for Ctrl+C/X/V with wl-copy/wl-paste as fallback. Tested nested:
wl-copy → watch event + get (UTF-8), set → wl-paste, Ctrl+A/C and Ctrl+V in
the widgets text field.

## ext-workspace

`ox.workspaces()` / `ox.on("workspaces")` / `ox.workspace(id, action)` over
ext-workspace-v1 (groups → outputs, state bits, coordinates; sorted by
coordinates). The toplevel / workspace caches are filled right after Lua
starts (the first lists arrive during the startup roundtrips, before the Lua
host exists — `ox.workspaces()` returned `{}` before that fix).
examples/minimal uses it when neither niri nor Hyprland IPC is present;
`OXSHELL_NESTED_NO_NIRI=1 contrib/nested.sh run …` hides niri's socket to
test that path. Tested: list, events on niri focus changes, activate from Lua
and by clicking the generic bar.

## Screenshots + blur

`ox.screenshot(output, {scale, blur, key}, fn(key, err))` (wlr-screencopy):
shm capture → box-filter downscale → output transform → 3-pass box blur →
stored as an in-memory image; `ui:image(key, {cover = true})` now also
covers in-memory images; `ox.forget_image(key)`.
Two things found while testing nested:
- niri rejects screencopy buffers from a pool larger than stride × height
  ("invalid buffer" protocol error), so captures use an exact-size RawPool
  instead of a SlotPool (which rounds slots up and grows).
- Captures came out upside down: screencopy buffers are in the output's
  native orientation and the nested winit output is `flipped-180`; grim
  applies the wl_output transform, now oxshell does too (all 8 transforms).
Unit test for conversion, blur, y-invert and transforms; nested capture of
another client's surfaces checked upright.

## Process stdin, MPRIS position/seek

- `ox.spawn(argv, {stdin = true})` + `ox.send(id, data)` / `ox.close_stdin(id)`
  (non-blocking pipe; `send` returns false instead of blocking the shell).
- MPRIS snapshots carry position/length/rate/updated, track id, can_* flags,
  shuffle, loop, volume; new `mpris_seek`, `mpris_set_position`, `mpris_set`.
  Tested against a fake MPRIS player (python/Gio) on the sandbox's private
  session bus — no real players touched.

## Review fixes (marathon)

- Removing a surface now removes all popups below it, deepest first
  (xdg-shell requires the topmost popup to be destroyed first; popups of
  popups were left alive before), and marks those descendants hidden so they
  don't reappear by themselves with the parent. examples/windows gained a
  "More ▸" submenu (popup of a popup); tested open → pick → both gone, reopen
  → submenu stays closed.
- A Wayland protocol error left the process idling on a dead connection (seen
  during the screencopy work); the main loop now exits on
  `protocol_error()` / a failed flush. Compositor shutdown → exit verified.

## Generic font families: −15 MB per config

Configs using `"monospace"` / `"sans"` / `"serif"` made cosmic-text consider
every matching face on the system — 96 font files (~15 MB) mapped on this
machine (lots of Nerd Font variants). Generic names are now resolved once
through `fc-match` to a single family (glyph fallback for missing characters
still works). RSS, nested, after startup:

| example | before | after |
|---|---|---|
| tutorial/1-clock | 30.4 MB (PSS 24.8) | 14.0 MB (PSS 8.9) |
| widgets | 31.7 MB | 15.3 MB |
| greeter | 34.2 MB | 17.8 MB |
| tutorial/4-launcher | 30.8 MB | 14.3 MB |

(termshell names its font explicitly and was not affected: 21.6 MB.)

## Notifications: images and more hints

`image-data` / `image_data` / `icon_data` hints (raw pixels, used by chat apps
for avatars) are decoded, box-downscaled to ≤128 px and stored as
`notif:<id>` (`n.image`), freed by `notification_closed`; `image-path` goes
to `n.image` too. Also `category`, `transient`, `resident`, `value`
(progress). Tested with a python/Gio sender on the sandbox bus (300×300
gradient → correct colours, drawn, freed after close).

## Input methods (text-input-v3)

Panels with an `ime` handler enable text-input-v3 when they get keyboard
focus; preedit / commit / delete-surrounding are batched per `done` and
passed to Lua; `ox.textedit_ime` applies them to a field (byte lengths
converted to codepoints) and `ox.textfield` draws the preedit underlined and
reports the cursor rectangle via `ui:ime_cursor`. `oxtest ime PREEDIT COMMIT`
acts as an input method (input-method-v2) in the nested compositor: the
widgets field showed "nihon" underlined, then "日本" committed. Surrounding
text isn't sent yet.

## Editor support

`types/ox.lua`: lua-language-server (`---@meta`) annotations for the whole
API — panels/windows/popups, `ui`, widgets, services, protocols — plus a
repo `.luarc.json` for the examples. Syntax-checked with `luac -p`; no
language server installed here to check the annotations against the examples.

## Backlight module, blurred lock screen example

- `require("ox.backlight")`: percent from sysfs (1 s read poll, events only
  on change), `set`/`change` through logind `SetBrightness` (no root; falls
  back to brightnessctl). Reading checked against the real device; setting
  was not run (it would change the real screen).
- examples/lockscreen: screenshots every output (scale 0.25, blur 10) before
  `ox.lock`, draws them as the background, password field + PAM via
  `ox.authenticate`, frees the images on unlock. Tested nested with another
  client on screen (blurred background, masked input), unlocked through
  `ox.unlock()` eval — no password submitted. RSS after unlock 14.8 MB.

## Porting guide

`docs/porting.md`: Quickshell/QML → oxshell concept map (≈45 rows), the same
bar in QML and Lua, habits that translate badly. The Lua snippet was run
nested (generic ext-workspace path). It showed that `ox.button`'s theme hover
colour hid a custom `bg` (e.g. the active workspace) under the pointer; a
custom `bg` now gets lightened hover/pressed variants.

## Fixes from an independent review of the marathon diff

A read-only review subagent went through `c198d7c..` (src/). Fixed:
1. **Crash from D-Bus input:** a notification with a negative `image-data`
   stride wrapped the bounds check and indexed out of range → panic → abort
   (with `panic = "abort"`, even while locked). Strides are now validated
   with checked arithmetic; unit test with negative/short strides and short
   data.
2. **Screencopy hang:** with no ARGB/XRGB8888 shm offer the copy was never
   requested, so the capture (and its callback) waited forever. Now fails
   right away with an error callback.
3. Cursor-shape device kept after the pointer capability went away (stale
   device for the new pointer) → destroyed and recreated.
4. Re-capturing a screenshot under the same key kept showing the old image
   through the single cover cache → the cover copy is dropped with its source.
5. **Memory:** pre-scaling images allocated a full scaled copy on every
   repaint (a 960×540 screenshot drawn scaled ≈ 33 MB per damage rect).
   Scaled copies are now cached across frames (keyed by image + scale, LRU,
   ≤ 16 entries / 16 MB, dropped with their source); larger ones are drawn
   through a transform. (Scaling only the visible part was tried first and
   failed the pixel-exact fuzz test by ±1, so caching it is.) Fuzz: 4 seeds
   × 1000 pairs pass.
6. `ox.send` to a non-blocking stdin could write part of the data and report
   plain failure (a retry duplicated the written part) → now one write,
   returns `ok, bytes_written`.
Also: the clipboard device and its offers are destroyed on `finished`, and
clipboard writers give up after 5 s instead of blocking forever on a reader
that never reads.
Rechecked nested: lockscreen screenshot + blur, render gallery (rounded
image), widgets copy/paste.

## Marathon summary (checkpoint, 11:30)

Added since the first session: virtual-pointer/IME test tooling; reactive
panels; nested clips; exact glyph damage + randomized pixel-exact fuzz test
(found and fixed 3 partial-redraw bugs); xdg windows and popups (incl.
popups of popups); foreign toplevels, ext-workspace, idle notify/inhibit,
cursor shapes, wlr-data-control clipboard, screencopy + blur, text-input-v3;
audio (pactl), greetd, polkit agent, backlight, notification images, MPRIS
position/seek, process stdin; gradients, rounded images, italics,
markup/spans, shadows; LuaLS types, porting guide, examples index.
Memory: generic font families −15 MB per config; termshell idle CPU
0.48 % → 0.20 % with no periodic process spawns.
Not verified live (by design or blocked): polkit registration on the real
system bus, backlight/BT/NM setters on real hardware, multi-output layouts
(nested niri has one output), real IMEs (tested with a fake input method).

## Bluetooth and network control

`ox.bluetooth`: set_powered, scan, connect, disconnect, pair, trust, forget.
`ox.network`: set_wifi, scan, access_points (deduplicated by SSID, strongest
first, secure flag), connect_wifi (nmcli `--ask`, password over stdin so it
never shows in the process list), disconnect. `ox.dbus` now accepts an empty
Lua table for `a{..}` arguments. Tested against fake BlueZ + NetworkManager
services (python/Gio) on the sandbox's private bus via
`OXSHELL_BLUEZ_BUS=session` / `OXSHELL_NM_BUS=session` — every D-Bus action
arrived with the right arguments and the state followed. Not tested:
`connect_wifi` (it would talk to the real NetworkManager).

## Background blur

Panel option `blur = true | {{x, y, w, h}, ...}` asks the compositor to blur
what's behind the surface (ext-background-effect-v1, niri supports it). The
region is double-buffered with the next commit; changing it with `p:set{}`
forces a commit even when the drawn frame is identical; the effect object
is destroyed before its surface. Tested nested: translucent panel over the
render gallery, blurred vs not.

## Final state (marathon end)

- `cargo build --release`: no warnings. `cargo test`: 23 passed (was 8 at
  the start of the first session).
- All 14 example configs start nested without errors, 12–22 MB RSS.
- termshell: 0.20 % idle CPU, 22 MB RSS idle, 26 MB after a 60 s stress run
  (theme cycling, launcher, bar cycle); screen after stress = fresh start
  except the clock's seconds digit.
- Live-untested on purpose: polkit registration on the real system bus,
  backlight `set`, Wi-Fi `connect_wifi` (real NetworkManager), real IMEs and
  real BlueZ/NM (fakes used), multi-output setups.

## Draw errors

A failing `draw()` is reported once per distinct message (then at most every
10 s with a repeat count) and the panel keeps its last good frame instead of
committing a half-drawn one (first frames are still committed). Tested: a
panel failing from frame 6 at 10 redraws/s → 1 log line in 3 s, screen kept
the last good frame.

## Horizontal scroll, click counts

`wheel` handlers now also get `"left"`/`"right"` (horizontal axis, own
accumulator); `click` handlers get a 4th argument `count` (2 = double click:
same button, < 400 ms, < 5 px). oxtest gained `dclick` and `hwheel`. Tested
nested: single click → 1, double click → 1 then 2, hwheel left/right, wheel.

## key_up

Panels/windows/popups take `key_up = fn(name, mods)` for key releases.
Tested nested with wtype: a, shift+b → down/up pairs with modifiers.

## ox.mirror

Throttled live output view on top of `ox.screenshot` (never two captures in
flight). Tested nested: fps 4 → ~20 captures in 7.5 s (capture-bound), live
content (dragged slider) visible, RSS steady ~14 MB, freed by `stop()`.

## minimal: tray menus as popups

Right-clicking a tray icon in examples/minimal opens its DBusMenu as an
`ox.popup` under the icon (check/radio marks, separators, disabled items,
mnemonic underscores removed); clicking an item sends the DBusMenu event and
closes it. Tested with injected `tray` / `tray-menu` events and the virtual
pointer (the sandbox bus has no tray apps).

## Tutorial step 5: popups

examples/tutorial/5-popup + docs/tutorial.md chapter: clock button →
calendar popup anchored under it (re-anchored before opening), wheel
changes the month, outside click closes. Checked nested (Nov/Dec 2026
layouts correct, today highlighted).

## Safer hot reload, visible config errors, `oxshell check`

- Hot reload compiles every `.lua` file first; with a syntax error the
  running shell stays up and an error panel (top right, click to dismiss)
  shows the message. Tested: append a broken line → same PID keeps running +
  panel; remove it → reloads.
- A config that fails at startup (syntax or runtime error) shows the error
  and traceback in that panel instead of leaving an empty screen.
- `oxshell [-c NAME | -p PATH] check`: syntax-checks the config, exit 1 on
  errors (termshell: ok; a broken file: file:line message).

## ox.dbus.unwatch

`ox.dbus.watch` returns an id; `ox.dbus.unwatch(id)` drops the callback and
the watcher thread ends (removing its match rule) at the next message.
Tested with gdbus-emitted signals on the sandbox bus: 3 delivered, unwatch,
3 more ignored.

## Windows and popups updated in place

`win:set{title, app_id, min_*}` updates the live toplevel; `win:maximize`,
`win:fullscreen`, `win:minimize` send the requests; `popup:set{rect, size,
anchor…}` repositions the live popup (xdg_popup.reposition, xdg-shell ≥ 3;
older compositors still recreate it). Tested nested: title seen by niri,
fullscreen → 945×1026, popup moved/resized with one reposition request and
no new get_popup.

## GC experiment, README troubleshooting

Generational vs incremental Lua GC on termshell (60 s stress + 30 s idle):
Lua heap ~0.7 MB either way, RSS 25.5 vs 25.6 MB, idle CPU 6 vs 7 ticks —
kept the default. README gained a troubleshooting section.

## ox.outputs_info

Per-output name, description, make/model, logical position/size, mode
(pixels, refresh), scale, physical size, transform. Checked nested.

## Process cwd / env

`ox.exec(argv, opts)`, `ox.run(argv, fn, opts)`, `ox.spawn(argv, {..., cwd,
env, clear_env})`; env values `false` remove a variable. `expand("~")` now
means HOME (only `~/…` worked). Tested nested for all three.

## ox.watch on inotify

One watcher thread per `ox.watch` on the parent directory (sees writes,
rename-replacements, deletes, re-creates), debounced 50 ms; /proc and /sys
(no inotify events) keep polling. `ox.cancel(id)` stops it. Tested: v2 /
mv-replace v3 / rm / v4 each reported ~50 ms after the change; after cancel
no more callbacks and the thread is gone.

## ox.fetch

HTTP through curl in the background: method, headers, body (over stdin),
timeout, JSON decoding; network errors vs HTTP status kept apart. Tested
against a local python http.server: GET with header + JSON, 404, POST body
with a newline, connection refused → error.

## Touch input (untested)

wl_touch: the first finger acts as the left button (tap → click with
serial/grab like a press, moving → drag, lift → release; other fingers are
ignored; cancel ends the grab). Compiles and pointer input still works, but
there is no virtual touch device in the nested compositor to test it with.

## os.exit safety

`os.exit` in a config now goes through `ox.quit` (refused while locked).
Tested: lock → `os.exit(1)` → still running and locked; unlock → `os.exit`
→ exits.

## Image cache budget

The decoded-image cache was capped at 512 entries (then cleared entirely);
512 album covers at 300 px would be ~180 MB. Now LRU with a 16 MB byte
budget and 1024 entries. Unit test: ten 1024 px images → 4 kept, LRU order
respected.

## Screenshot regression

`contrib/regress.sh [--update]`: runs examples/render and examples/widgets
nested, crops their panels and compares with tests/golden (pass: ≤ 0.2 % of
pixels differ by more than 8). Rendering is deterministic (0 px differ run
to run); a one-step accent change (#7aa2f7 → #7ab2f7) fails it (1.3 %).

## Region screenshots, colour picking

`ox.screenshot(..., {region = {x, y, w, h}})` (capture_output_region),
`ox.image_pixel(key, x, y)`, `ox.pick_color(output, x, y, fn(hex))`. Four
picks on the render gallery matched grim exactly. Found while testing: two
picks in the same instant shared a key (now a counter), and tiny-skia's
`Pixmap::pixel` only checks the linear index (x = width wrapped to the next
row) — `image_pixel` bounds-checks (unit test).

## Panel opacity

`opacity = 0..1` (and `p:set{opacity}`): every written pixel is scaled
(premultiplied) when copied into the shm buffer, identically in full and
partial redraws; an opacity change forces full damage and is never skipped as
an identical frame. Unit test (partial at 128 == full at 128 at scales
1/1.25); nested: red at 0.5 over #404040 → (160,32,32), animated to 1 →
(255,0,0).

## Notification stack tags

`n.stack_tag` from x-canonical-private-synchronous / synchronous /
x-dunst-stack-tag (OSD-style replace). Tested with notify-send on the
sandbox bus.

## oxshell list

Lists running instances (sockets that answer; stale ones skipped). Tested
in the sandbox runtime dir with two instances and a stale socket.

## ox.session

logind power/session actions (suspend, hibernate, hybrid sleep, reboot,
poweroff, logout, lock, can*) and events for logind Lock/Unlock and
PrepareForSleep; examples/lockscreen now locks on `loginctl lock-session`.
Tested against a fake logind (python/Gio) on the sandbox bus via
`OXSHELL_LOGIN1_BUS=session` — no real power actions were run.
- Fix right after: Lock/Unlock are now watched only on this session's real
  object path (GetSessionByPID); before, another session's lock request would
  have locked this one. Fake logind emits a Lock for session _9 then _7 →
  exactly one event.

## minimal: stacked notifications, images, progress

examples/minimal replaces notifications with the same replaces-id or
`stack_tag`, shows `n.image` (rounded) and a progress bar for `n.value`, and
has `msg notifications list`. Tested: 3 stacked volume notifications + 1
plain → 2 entries; single-notification screenshot OK. Observed: the nested
niri answered layer configures only every ~1.5–3 s at this point (its host
window throttled), so screenshots of rapidly resizing popups lagged — an
environment artifact, not reproducible with steady content.

## Keyboard focus

`ox.focus()`: widgets with `{focus = F, id}` register per frame; `F:key`
handles Tab / Shift+Tab (ISO_Left_Tab), Return/space activation and arrow
adjustment; the focused widget gets an accent ring; text fields focus with
the ring (and on click). examples/widgets uses it. Unit test of the cycle;
nested: Tab → button, Return → clicked, Tab×2 → slider ring, Right×2 →
0.40 → 0.50, Shift+Tab wraps; regress.sh unchanged.

## Fixes from the second independent review (aceb892..)

1. **Crash:** `ox.screenshot` with a small `region` and the default scale
   (2×2 at 0.25 → step 4) read past the shm buffer → abort. Step and indices
   are clamped (unit test).
2. `ox.fetch` truncated request bodies larger than the pipe buffer (one
   non-blocking write, result ignored) → bodies are pumped in pieces;
   tested with 1 MB (all 1,000,004 echoed bytes back). Documented that
   response bodies are text lines.
3. `blur = true` on a compositor without ext-background-effect made every
   frame look changed (never idle) → wanted blur counts as none there.
4. Image cache could thrash (evict + re-decode every frame) when one frame
   draws more than the 16 MB budget → entries used this or the previous
   frame are never evicted; unit test (6 × 4 MB images, second frame hits
   the cache, later trimmed back under budget).
5. `ox.dbus.unwatch`: the unwatched-id set no longer grows forever; the
   watcher thread still only exits at its next matching message
   (documented — zbus's blocking iterator can't be interrupted).
6. `ox.watch` on a symlink never fired for edits of the target, a removed
   parent directory killed the watch silently, and same-second same-size
   edits were missed → watches the link's and the target's directory, falls
   back to polling on IN_IGNORED, compares whole contents. Tested all three.
7. `ox.mirror` `stop()` during an in-flight capture leaked the pixmap → a
   stopped flag frees late captures.
Everything re-verified: 29 tests, regress.sh unchanged, termshell clean.

## Atomic writes

`ox.write` (and so `ox.save`) writes a temp file next to the target,
fsyncs and renames it over: a crash or a reader never sees half a file;
symlinks are followed, permissions kept. Unit test.

## msg shell stats

`oxshell -c NAME msg shell stats` → JSON with frames, bytes_damaged, draws,
rss_kb, panels, lua_kb. Checked on examples/hello.

## minimal: power menu

⏻ in the bar opens a popup (lock, log out, suspend, reboot, power off via
ox.session); log out / reboot / power off need a second click ("Really
reboot?"). Tested only against the fake logind (OXSHELL_LOGIN1_BUS=session):
first Reboot click sent nothing, second sent Reboot(true), Suspend sent at
once.

## Hyprland module tested (fake IPC)

`contrib/fake-hyprland.py RUNTIME_DIR SIGNATURE LOG` serves both Hyprland
sockets. examples/minimal under it (`OXSHELL_NESTED_NO_NIRI=1
HYPRLAND_INSTANCE_SIGNATURE=…`): workspaces 1–3 with the active one, title
from j/activewindow, title update from an `activewindow>>` event, click →
`dispatch workspace 2` → event → highlight moves. No changes were needed.
A real Hyprland is still untested.

## Blocking-call warning, per-instance sandbox logs

`os.execute` / `io.popen` still work but print a one-time warning that they
freeze the shell (pointing at ox.exec / ox.run / ox.spawn). nested.sh writes
one log per config (`$SB/log-NAME.log`, `oxshell.log` → latest) so
concurrent instances don't clobber each other. Note: around 12:55 the nested
niri became very slow (bare wayland-info 6.3 s, grim 9 s) — its host window
was probably occluded (GL swaps block); tests still pass, just slowly, and
startup timings from then on are not meaningful.

## API / types consistency check

`contrib/check-api.sh` lists every `ox.*` function at runtime (in the
sandbox) and fails if `types/ox.lua` lacks one. Found `ox.redraw` missing;
now annotated; check passes.

## ox.download

Binary-safe download via curl to `path.part`, renamed when complete; HTTP
errors fail. Tested: 300 KB random file byte-identical; a 404 → (false,
"curl exit 22") and no partial file left.

## Option parsing test; regress guard

Unit test for panel/window/popup option parsing and merging (`set{}`),
including clamping (opacity, NaN), rect rounding, blur forms. regress.sh now
refuses to run while other sandbox instances exist: a running termshell's
exclusive zone shifted panels by 26 px and made two cases fail spuriously.

## Password fields

`ox.textfield(..., {secret = true, mask = "•"})` draws and hit-tests bullets
for the real text (cursor/selection are codepoint indices, so they map 1:1).
The lockscreen, greeter (masked only for PAM "secret" prompts) and polkit
examples use it instead of hand-rolled masking. Checked nested: "héllo" → 5
bullets, cursor moves correctly.

## Smooth scrolling

New area handler `scroll(dx, dy, notched, x, y)`: pixel deltas from
touchpads, notch counts from wheels. `ox.scroll` uses it (notch → `step`,
touchpad → exact pixels). oxtest gained `pxscroll` (finger source, no
notches). Nested: one notch → offset 40, then 23 px of touchpad → 63.

## 20-minute soak

termshell in the nested sandbox under constant stress (OSD, notifications,
menus opening/closing, IPC every second; ~4600 draws, 2700 frames, 3.6 GB of
damaged pixels in total). RSS/anonymous memory sampled every minute:

| min | 0 | 1 | 5 | 7 | 10 | 15 | 20 |
|---|---|---|---|---|---|---|---|
| RSS MB | 24.1 | 26.4 | 26.4 | 30.6 | 30.6 | 30.5 | 30.6 |
| anon MB | 3.4 | 4.5 | 4.6 | 4.9 | 4.9 | 4.9 | 5.0 |

Anonymous memory is flat (±0.08 MB) from minute 7 to 20; the one RSS step at
minute 7 is file-backed (a font/icon mapped in when a menu first showed it).
Lua heap oscillates 0.7–1.0 MB with GC. No leak found.

## List view

`ox.list(ui, x, y, w, h, items, st, o)` draws only visible rows, keeps
`{sel, offset}`, selects + activates on click (optionally double click only);
`ox.list_key` handles Up/Down/Page/Home/End/Return and the next draw scrolls
the selection into view. Unit test covers paging, clamping, clicks, empty list.

## Tooltips

`ox.tooltip(ui, x, y, w, h, text, {parent})` (QML `ToolTip`): after a 500 ms
rest it shows a non-grabbing popup below the box (with `parent`) or draws
inside the panel near the pointer (`ui:pointer()`, new). Popups now attach to
the parent instance under the pointer first, then the one clicked last.
`ox.hbox` items take `tooltip =`; examples/minimal shows tray titles and the
full date on the clock. Nested: popup appears after the delay, the compositor
slides it on screen, it hides on leave, a 0.2 s pass shows nothing. Unit test
for delay / reset / edge placement.

## Menus

`ox.menu{parent, items}` (QML `Menu`): separators, checkmarks, disabled
items, shortcuts, submenus (hover opens, 250 ms rest elsewhere closes),
keyboard navigation, auto width. examples/windows now uses it; the
windows-menu golden was regenerated. Nested: menu renders, clicking
"Suspend" sets `picked` and closes the menu. Keyboard/submenu paths not
yet exercised nested and there is no unit test yet.

## Controls round 2: dropdown, checkbox, radio, textarea, vertical slider

- `ox.menu` unit test with a stubbed `ox.popup` (keyboard skips disabled
  rows and separators, wraps; Right/Left/Escape; hover submenu closes after
  250 ms; function items re-read on every open).
- `ox.dropdown(ui, x, y, w, h, st, {parent, items, on_change})` (QML
  `ComboBox`) on top of `ox.menu`; checkmark on the current item, wheel /
  arrows step through the values while closed.
- `ox.checkbox` / `ox.radio` (whole row clickable, focusable); new
  `ui:polyline(pts, color, width)` primitive (round caps) draws the tick.
- `ox.slider{vertical = true}` (min at the bottom).
- `ox.textarea` (QML `TextArea`): word wrap (`ox.textarea_layout` is pure and
  tested), Up/Down/Page keep the column over wrapped lines, Home/End per
  visual line, view follows the cursor, click / drag / double click, IME
  preedit. `ox.textedit(..., {multiline = true})`: Return inserts a newline,
  Ctrl+Return submits, paste keeps newlines. Vertical moves are resolved on
  the next draw (the layout is only known there).
- examples/widgets shows all of it; golden refreshed (crop is now 460×640).
- Tests: 38 (was 35). Checked live in the nested niri: popup list opens,
  choosing an item updates the button, textarea wraps and scrolls.

`ox.spinbox`, `ox.tabbar` (returns the tab x ranges), `ox.dialog` +
`ox.dialog_key` (modal box over a dimmed, click-swallowing backdrop; Return =
primary, Escape = cancel, Tab / arrows move between buttons). Unit-tested;
the widgets gallery has a spinbox and a "quit…" confirmation dialog (checked
live). Tests: 39.

## ox.sway

`require("ox.sway")` speaks i3/sway IPC ($SWAYSOCK / $I3SOCK): workspaces,
outputs, focused window, binding mode, `command()`, `focus_workspace()`,
`ox.on("sway", …)` events, reconnect after 2 s. `ox.socket(path, {i3 = true})`
reads the binary frames (unit-tested `i3_frames`). Checked against
`contrib/fake-sway.py` in the nested sandbox (workspace switch round trip,
title event); not against a real sway. Tests: 40.

`ox.grid` (QML GridLayout: equal or fixed-width columns, rows as tall as
their tallest cell) and `ox.flow` (QML Flow: wrap when the next item would
overflow). Both reuse the row/col item format; unit-tested. Tests: 41.

## Review of controls round 2 (independent subagent) — fixed

- `ox.textarea_layout`: forced mid-word breaks hid the last character of each
  line; a fit ending right before a space cut a character and added an empty
  line; negative / tiny widths now terminate.
- `ox.grid`: `cols = 0` looped forever; nil holes dropped later items (use
  `false`/nil with `items.n`).
- `ox.dialog`: the selection resets after Escape / activation, so reopening
  starts on the primary button again.
- `ox.dropdown`: Up/Down step the way the list reads (focus adjust callbacks
  now also receive the key name).
- `ox.tabbar`: no error without an active tab, can't select a tab that is not
  drawn. `ox.flow` width excludes the trailing spacing.
- `ui:polyline`: stroke damage bounds cover miter tips (no stale pixels at
  sharp corners). `ox.sway`: `active_ws` is updated before the event fires.
- Regression test `review_fixes`. Tests: 42.

`ox.textedit` undo / redo (Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y): snapshots with
typing runs coalesced, paste as one step, bounded to 100, redo cleared by a
new edit; review leftovers (checkbox/radio ring centred, dropdown rebuilds its
menu when the width changes and accepts `false` values, KP_Prior/KP_Next in
the text area). Tests: 43.

## Draw timing in `msg shell stats`

`draw_avg_us` / `draw_max_us` (also in the `OXSHELL_STATS` 10 s line): time
spent in `draw()` per committed frame — Lua draw callback, rasterisation,
damage, commit. Gallery (460×640, every widget) on hover changes in the nested
niri: ~1.8 ms per frame steady state; the first frame costs ~35 ms (font
loading), minimal ~54 ms cold. Also: `ox.scroll` has a draggable scroll bar
(thumb drag / track click, highlight on hover); tests: 45.

Text area: `ox.textedit(..., {multiline = true, tab = "    "})` inserts the tab
string on Tab (feed Tab to `ox.focus` only when the area is not focused);
triple click selects the whole logical line (between newlines), double click a
word. Tests: 46.

## Startup measurement

`msg shell stats` now reports `first_frame_ms` (process start → first committed
frame): ~55–70 ms for hello / minimal / widgets and ~45 ms for termshell in the
nested niri (occasional outliers of 0.3–1 s are the compositor / a still-exiting
previous instance, not oxshell). `Text::new` costs ~23 ms (font scan) + ~29 ms
(three `fc-match` runs, serial); a background preload thread plus a face
warm-up shape pass did not change the first-frame time measurably (the machine
was noisy, ±40 ms), so it was reverted rather than kept as unproven complexity.

`ox.list{on_reorder = fn(from, to)}`: drag rows over each other; `ox.scroll{smooth = true | ms}`
glides between wheel notches (accumulating, touchpad input stays immediate and cancels the glide).
Tests: 48.

`ox.menu` type-ahead (letters jump to the next usable item starting with them; dropdowns inherit it). Tests: 48.

`disabled = true` on button, toggle, slider, checkbox, radio, dropdown, spinbox
and textfield: dimmed, no input areas, skipped by ox.focus (test
`disabled_widgets`; the gallery has a disabled checkbox). Tests: 49.

`ox.smooth(st, key, target, ms)` (QML Behavior): an eased value per key, own redraw timer while moving, continues from the current value when retargeted. Tests: 50.

`tooltip = "text"` (+ `parent = panel`) on ox.button / checkbox / radio. Tests: 50.

`ox.textarea_layout(measure, text, width, cache)`: per-logical-line wrapping cache
(the textarea keeps one while width / font stay equal), so editing a long text
re-wraps only the touched line instead of the whole text (tested: second layout
measures nothing; an edit measures < 40 substrings out of ~350). Tests: 51.

`ox.shortcuts` / `ox.shortcut_label` (QML Shortcut), `ox.spinner` (BusyIndicator) and indeterminate `ox.progress(…, nil)`; examples/settings uses them (Escape, Ctrl+R). Tests: 52.

## Review of round 3 (second independent subagent) — fixed

- textarea wrap cache: a logical line named `n` collided with the counter and
  killed the draw; a space exactly at the wrap point lost the last (empty) row.
- Scroll bar press no longer also clicks the content under it; every writer of
  `offset` (bar, list follow, textarea follow) ends a smooth glide first.
- `ox.list{on_reorder}`: `on_reorder` is called once per row crossed; activation
  moved to release (a press without movement), so a drag never activates and
  nothing stays swallowed.
- Undo: IME commits are their own step; text replaced behind the editor's back
  drops the stale history; a caret jump ends a typing run; a synchronous paste is
  one step. Dropdown resize updates the menu instead of leaking popups; disabled
  widgets release keyboard focus; menu type-ahead ignores Ctrl/Alt/Super.
- Tests: 52 (extended).

`ox.calendar` + `ox.calendar_weeks` (month grid, week start, today outline, header arrows, focusable). Tests: 53.
examples/minimal: clicking the clock opens an `ox.calendar` popup (checked live).

`ox.rangeslider(ui, x, y, w, h, st{lo,hi}, {min,max,step,minimum_gap,on_change})`: a press grabs the nearer handle, handles can't cross (or get closer than the gap). Tests: 54.

Tutorial step 6 (a form in a window: focus, dropdown, checkbox, radio, text area, disabled Save, dialog, shortcuts). A disabled `ox.button` with its own `bg` now dims the background too.

Text shaping check (nested niri, no code change): colour emoji (Noto Color Emoji, skin-tone sequences), bidi (Arabic / Hebrew reorder correctly), Devanagari conjuncts (हिन्दी), CJK and ligatures (fi ffi) all render correctly through cosmic-text.

`ox.calendar_key`: keyboard for a focused calendar (day / week / month moves with clamping, Home = today, Return selects). Tests: 54 (calendar test extended).

`ox.table` (header with click-to-sort arrows, fixed / growing / aligned columns, formatters, virtualised rows via ox.list) and `ox.table_sorted`; examples/settings has a Data tab. Tests: 55.

## Review of round 4 (third independent subagent) — fixed

- `ox.rangeslider`: handles sitting on the same value no longer lock (the first
  movement picks the handle); dragging snaps to `step`; disabled releases focus.
- Spinner / indeterminate progress: one pending 33 ms tick instead of a new chain
  per draw, and `redraw = fn` for reactive panels.
- `ox.table`: `false` values render, `format` may return nil / non-strings,
  right / centre alignment measures the elided width and can't spill into the
  neighbouring column, `redraw` / `step` reach the inner list.
  `ox.table_sorted` has a total order across mixed types, booleans and NaN.
- `ox.shortcuts`: key names match in any case, `shift+Tab`, `ctrl++`, duplicate
  specs run once (deterministically).
- `ox.calendar_key` continues from the month being shown (header arrows and keys
  agree); Return switches the view; invalid months are normalised; weekday
  labels honour `size`. examples/settings window is taller so the calendar fits.
- Test `review_round4_fixes`. Tests: 56.

`ox.table{resizable = true}`: drag the gap right of a header to resize that column (widths in `st.colw`, min `min_col_w`); the settings Data tab uses it. Tutorial launcher now uses `ox.list`; docs/widgets.md is the one-page widget reference. Tests: 56.

`animate = true` on `ox.toggle` (knob slides, colour fades) and `ox.tabbar` (underline glides) through `ox.smooth`, opt-in; examples/settings uses both. Tests: 57.

Large-text check: a textarea with 20 000 characters (500 lines) typed into in the nested niri: 1.3 ms per keystroke frame (the per-line wrap cache), first layout 10–19 ms; Lua heap 0.5 → 1.0 MB after ten edits (undo snapshots, capped at 100).

Test `widgets_survive_degenerate_sizes`: 25 widgets × 36 size combinations (0, negative, 1, 3, 17, 1e6) plus empty-data cases — nothing errors or hangs. Tests: 58. regress.sh also checks the settings window.

Property / fuzz tests (deterministic seeds): `textedit_fuzz_invariants` (4000 random keys / IME / paste / undo steps ×2 modes: cursor in range, valid UTF-8, bounded undo), `textarea_layout_properties` (400 random texts × widths: contiguous lines, no visible character lost, cache equals plain), `layout_and_calendar_properties` (ox.layout never overlaps / fills; calendar weeks consecutive, month lengths incl. leap years, week_start). All passed on first run. Tests: 61.

The damage fuzz now also draws open stroked polylines (sharp miter corners, widths 1/2/4). Mutation check: reverting the stroke padding to the old `stroke / 2 + 1` makes it fail, so the review's stale-pixel finding is now covered by a test.

ox.sway reconnect checked: after the fake sway server was killed and restarted, the module re-subscribed within ~2 s and a `focus_workspace` round trip worked again.

`ox.list` section headers (`{header = "Title"}`) and disabled rows (`{disabled = true}`): not selectable / clickable, keyboard moves skip them, initial selection settles on the first selectable row. Tests: 62.

## Review of round 5 (fourth independent subagent) — fixed

- `animate = true` needs an `id` (optionally `scope`); without one there is no shared entry, so two panels can't fight over a key; `ox.smooth` stops restarting when a target flips every frame (no endless 60 Hz redraw); `#fff`-style colours no longer raise in the animated toggle.
- `ox.table` resize: a bare press moves nothing (grab offset), handles are registered after every sort area, widths are capped so the other columns keep their minimum, the header is clipped to the table.
- `ox.list`: header / disabled rows can't be dragged with `on_reorder`; `sections = false` (used by `ox.table`) disables the header / disabled-row convention so data rows with a `disabled` field stay clickable.
- Single-line text fields never receive newlines from typed text or IME commits (`ox.textedit_ime(st, ev, {multiline})`).
- Tests tightened (fuzz assertion that was dead, layout fill, cache equality, all-headers case) plus `review_round5_fixes`. Tests: 63.

`ox.textedit` / `ox.textedit_ime` options `readonly`, `maxlength` (codepoints; paste / IME truncated; a selection frees room) and `filter` (character-class pattern or function; QML validator): applied uniformly to typing, paste, IME, Tab and Return; refused edits leave no undo step. Tests: 64.

`ox.slider{snap = true}` (drag snaps to `step`, end stays reachable), tristate `ox.checkbox` (`checked = "partial"` draws a dash, a click turns it on), `ox.progress{label}`. Tests: 65.

Final pass: check-api found ox.table / ox.table_sorted missing from types/ox.lua (fixed); all 14 examples start; goldens match; no broken doc links; a 6-round scripted soak of examples/settings (~520 frames of hover + tab clicks) kept RSS at 19.9 → 20.0 MB and the Lua heap at 0.5–0.7 MB (flat).

## Review of round 6 (fifth subagent) — fixed

Undo / redo keys and late async pastes respect `readonly`; refused paste / IME input no longer clears the redo stack or drops the oldest undo step (the undo entry is only pushed once the input is accepted); string filters are ASCII character classes with a clear error for malformed patterns; a stale selection can't push IME text past `maxlength`; slider `snap` still reaches `max`; progress `label` functions returning nil draw nothing; readonly fields show no IME preedit. Test `review_round6_fixes`. Tests: 66.

`ox.list{empty = "…"}` placeholder, dropdown items with `disabled = true` (menu greys them, wheel / arrows skip them), `ox.table_key` (list keys + Left/Right column + Space sorts). Tests: 68.

`ox.menu` items take `icon = "name-or-path"` (drawn in the left gutter). Tests: 68.

Test `keyboard_interplay_fuzz`: 3000 random keys (Tab, arrows, Return, text, Ctrl / Shift) through ox.focus with a dialog, text field (maxlength), text area, dropdown with a disabled item, toggle, snapping slider, spinbox, tab bar, list with header / disabled rows and a calendar — no errors; selections, ranges and maxlength stay valid. Tests: 69.

Termshell re-check with everything above: 24.9 MB RSS (flat over 30 s), Lua heap 0.65 → 0.73 MB, idle CPU ~0.3 % (10 clock ticks in 30 s; README's 0.20 % was measured on a quieter sandbox), 34 committed frames in 30 s, 1.4 ms average draw.

`ox.tabbar{closable = true, on_close}`: × button per tab (hover highlight), middle-click closes, per-tab `closable = false` overrides (checked live). Tests: 70.

`ox.dialog{field = {text, cursor}, placeholder, secret}`: a prompt — text field under the message, typing / editing goes through `ox.dialog_key(d, name, mods, text)`, Return presses the primary button, Tab moves between buttons (checked live). Tests: 71.

## Review of round 7 (sixth subagent) — fixed

`secret` option for `ox.textedit` (no clipboard copy / cut, no word jumps; dialog prompts with `secret` use it); prompt `d.on_change` for lazy / reactive panels; checked menu items with icons keep a check mark at the right edge; a dropdown whose items are all disabled never erases its value or fires `on_change(nil, 0)`; `ox.table_key` clamps `st.col`, ignores empty column sets and Ctrl/Alt shortcuts (5th argument `mods`); `ox.tabbar` clamps an out-of-range `active`. The keyboard fuzz now includes a secret prompt with a text field and no longer exempts the inert-row check. Test `review_round7_fixes`. Tests: 72.

`ox.textarea{line_numbers = true}`: logical line-number gutter (first row of wrapped lines only), caret / click mapping adjusted (checked live). Tests: 73.

`ox.tabbar{on_reorder = fn(from, to), id}`: drag a tab over its neighbours (one call per tab crossed). Tests: 74.

Tab reorder checked live in the nested niri: dragging `main.lua` from the first tab to the far right gave `notes.md, todo.txt, main.lua`.

clippy --fix pass (style only: collapsible ifs and similar, 8 files): 74 tests incl. the damage fuzz, the screenshot regression and the minimal / termshell examples are unchanged.

`ox.splitter(ui, x, y, w, h, st{pos}, {vertical, min, handle})` (QML SplitView): draggable divider, returns the two pane rects, clamps so both panes keep their minimum (unit-tested; not tried live). Tests: 75.

Splitter checked live in the nested niri: starts at the middle (pos 197 of 400), dragging the handle 100 px left gave pos 97.

`ox.menu` items with `radio = true` show a dot instead of a tick when `checked` (the caller keeps one checked per group). Tests: 75.

`ox.list_key(st, items, name, {on_reorder}, mods)`: Alt+Up / Alt+Down move the selected row (never onto a header / disabled row, clamped at the ends). Tests: 76.

`ox.tabbar_key`: Ctrl+Left / Right move the active tab, Ctrl+W closes it, Ctrl+PageUp / PageDown select neighbours (unit-tested). Tests: 77.

## Backlog cleared (final pass)

Click handlers get the keyboard modifiers as a 5th argument (`ox.Mods`), which makes Ctrl / Shift clicks possible in pure Lua.

`ox.list{multi = true}` / `ox.table{multi = true}`: click selects, Ctrl+click toggles, Shift+click selects the range from the anchor (headers and disabled rows are skipped); `st.selected = {[index] = true}`. `ox.list_key` / `ox.table_key` (with `mods`): Shift+Up/Down extend, Ctrl+A selects all, Ctrl+Space toggles the cursor row. Helpers: `ox.list_selected`, `ox.select_all`, `ox.select_clear`; stale indices are pruned when the rows shrink. The settings example's Data tab uses it (a keyboard cursor outline shows when the cursor row is outside the selection). Checked live: click row 3, Shift+Down twice gave rows 3-5. Tests: 78.

`ox.menu` mnemonics: `"&File"` underlines F, Alt+F or a plain F while the menu is open activates it (one match activates, several cycle), `&&` is a literal ampersand, `ox.parse_mnemonic(label)` is the pure parser. Underlines checked live; the Alt+letter keypress itself is only unit-tested, because the nested sandbox's virtual pointer click does not give the popup a keyboard grab (keys went to the window below, same as the existing menu keys). Tests: 79.

`ox.imageview` + `ox.imageview_key` + `ox.image_size`: fit / zoom / pan picture viewer (wheel zooms around the pointer, drag pans, double-click toggles fit and 1:1, `+ - 0 1` and arrows). `ox.image_size(src)` reads only file headers (cached, bounded). Checked live: wheel zoom, drag pan, `0` to refit. Decoding is capped at ~1024 px on the long side (an existing `Images::get` limit), so deep zooms of large photos are soft. Tests: 80.

clippy: 0 warnings (was 12). Type aliases for the image / scaled caches, `checked_div`, `as_chunks`, struct-literal Paint, `&Path`; the two hot-path / D-Bus functions with 9 arguments carry a justified `#[allow(clippy::too_many_arguments)]` instead of a params struct. Release build, 80 tests, check-api and regress (4 goldens) all pass.

## Round 3 — Qt parity

Shapes honour the clip. Before, `rrect` / `circle` / `polyline` / gradients ignored `ui:push_clip` (a rounded row in an `ox.scroll` could paint over the header above it). A shape cut by the clip is now rasterised into a scratch pixmap the size of its visible part and blended in; shapes inside the clip still go straight into the buffer. Whether a shape takes the scratch path depends only on its bounds against the clip cut to the panel, so a partial (damaged) redraw rasterises it exactly like a full one — the first version decided against the unclipped rect and the damage fuzz caught a 1-LSB gradient difference. Fuzz passes at 6000 iterations; regress goldens unchanged.

`ui:path(d, opts)`: SVG path data (M L H V C S Q T A Z, absolute and relative, compact numbers / arc flags), from a string or a table of tokens; fill and / or stroke with colour or gradient, caps, joins, dashes, even-odd, `x` / `y` / `scale` for icons drawn in their own units. `ui:arc(cx, cy, r, from, to, color, width?)`: stroked arcs (progress rings) or pie wedges. New `src/path.rs` (parser + elliptical-arc → Bézier conversion, unit-tested incl. garbage input). The damage fuzz now also draws dashed / butt / square / bevel / round-join / even-odd strokes. Checked live in the nested niri. Tests: 83.

`ox.chart` (line / area / bar, mixed series, grouped or stacked bars, nice ticks, thinned x labels, legend, hover guide + tooltip, nil gaps), `ox.sparkline`, `ox.nice_ticks`, `ox.alpha`. Pure Lua over `ui:path`; unit-tested incl. degenerate sizes and empty data, checked live (hover tooltip on a stacked bar). Tests: 84.

`require("ox.sysinfo")`: CPU total + per core, memory, swap, load, uptime, network rates (counter resets never go negative), disk usage through the new `ox.statvfs`, hwmon temperatures with a CPU-package pick (k10temp Tctl / coretemp Package before acpitz), bounded history for charts. Pure parsers unit-tested against fake /proc and /sys; checked live as a small dashboard with real data. Tests: 85.

`ox.notify` / `ox.notify_close` (Notify with actions, urgency as a real byte through the new `ox.dbus.typed(sig, v)`, one shared signal watch for ActionInvoked / NotificationClosed) and `ox.sound` / `ox.sound_file` (freedesktop sound theme with name fallback, pw-play / paplay / aplay). Checked live: an oxshell notification server and `ox.notify` in the same sandbox — received with urgency 2 and the action, `on_action("open")` and `on_close(2)` fired. Tests: 87.

`ox.richtext` (word-wrapped spans with code boxes, underline / strike, clickable links, alignment, long-word breaking) and `ox.markdown` on top of it (headings, paragraphs, nested / ordered / task lists, quotes, fenced code, rules, inline styles, links), with `ox.parse_markdown` / `ox.parse_inline`. snake_case underscores and lone `*` stay literal. Checked live (link click reached `on_link`). Tests: 88.

`ox.gridview` + `ox.gridview_key` (virtualised cells, columns fit or fixed, stretched cells, keyboard by cell / row / page, view follows the selection) and `ox.tree` + `ox.tree_key` + `ox.tree_rows` (expand / collapse with the arrow, lazy children asked once, selection by key so it survives rows moving, Right / Left enter / leave like Qt). Checked live: a launcher grid of the real `ox.apps` entries and a lazy directory tree, both driven by keys. Tests: 90.

`ox.flick` (QML Flickable): 2D content, wheel / Shift+wheel / touchpad on both axes, background drag-to-pan with a kinetic fling (exponential decay, no fling when the pointer rested before release), two draggable bars, `ox.flick_to` / `ox.flick_stop`. Area `scroll` handlers now get the modifiers too. Checked live (wheel 3 notches + drag → exactly 200, 220). Tests: 91.

`ox.colorpicker` (SV square from two alpha gradients over the hue, hue bar, checkerboard alpha bar, preview + hex, swatches) and `ox.hsv_to_hex` / `ox.hex_to_hsv` (round-trip tested). Checked live. Tests: 92.

File dialogs: `ox.portal.open_file` / `save_file` over org.freedesktop.portal.FileChooser (handle_token, Response signal matched by request path, filters as a typed `a(sa(us))` — globs 0, MIME types 1 — folder as a NUL-terminated byte array, URIs percent-decoded). New `contrib/fake-portal.py` (GDBus); the whole round trip — filters, folder, multiple, two files incl. a space, save with the suggested name, cancel — checked against it inside one `dbus-run-session`. `ox.filepicker` / `ox.filepicker_key` is the in-shell fallback (folders first, glob filter, hidden toggle, up selects the folder you came from, path bar elides from the left; checked live in the repo). Tests: 93.

`ox.stackview` (push / pop / replace / clear with slide-over + parallax or crossfade, clicks swallowed mid-transition) and `ox.swipeview` (drag with rubber band, threshold or flick to change page, Shift+wheel / touchpad, page dots; page areas win so buttons work) + `ox.swipeview_go` / `_key`. Checked live (swipe to page 2, push from a page button). Tests: 94.

Transforms: `ui:push_transform{translate, rotate, scale, origin}` / `ui:pop_transform`. Shapes, rects (become paths) and gradients have their geometry transformed (stroke widths and dashes follow the scale); text and images become a new `Op::Layer` — inner ops painted into a scratch pixmap, drawn with the affine transform (bilinear) through the same clip-aware path as shapes (factored into `clipped()`). Scaled-up text layers are rasterised at the final size (key size × scale, layer shrunk back) so 2× text is crisp. Areas / hover / push_clip map through the transform as bounding boxes. Damage: layer bounds are the transformed box; the damage fuzz now generates rotated / scaled text and image layers (6000 iterations clean). Found while testing: a blanket `ops.push` → `push_op` rename made push_op recurse (stack overflow) — fixed. Checked live: vertical label, a fan of rotated cards with text, 2× icon + button (hover on the scaled box), rotated text under a clip; regress goldens unchanged. Tests: 95.

Text options `align` (left / center / right / justify inside the wrap width, via cosmic-text line alignment), `line_height` (multiple of the size) and `letter_spacing` (px → em) — part of the shaping key, so they cache like everything else. Unit-tested through measure / ink, checked live. Tests: 96.

## Round 4

`ox.palette` (median cut in Rust over a ≤64 px decode, subsampled to ~16k pixels, transparent pixels skipped; boxes are cut at a value boundary so one colour never shows up twice — the first version split a flat red into two "reds") + `ox.luminance` / `ox.contrast_color`. Live: the Arch logo gives #1693d1 at 90 %. Tests: 97.

`require("ox.power_profiles")`: active profile, list, degraded reason, holds; `set` (Properties.Set), `cycle`, `hold` / `release`; falls back from org.freedesktop.UPower.PowerProfiles to net.hadess.PowerProfiles. Unit-tested with a stubbed bus; read-only live check against the real daemon (performance / 3 profiles) — never switched the profile on the real system. Tests: 98.

### Review of round 3 (subagent) — 8 findings, all fixed
1. `ox.notify` without actions failed: an empty Lua table reaches D-Bus encoding as a JSON object, so `as` (and a filter with no patterns in `a(sa(us))`) could not be encoded. Arrays now accept an empty object (Rust test); checked live — a plain notification reaches the server. My earlier live test only used actions.
2. `ui:arc` wrote stroke / fill / width / cap into the caller's options table; it now works on a copy.
3. `ox.flick`: a horizontal bar made necessary by the vertical one didn't shrink the viewport, hiding the last 8 px.
4. Markdown: an `_` inside a word closed an open italic (`*see my_var here*`).
5. Markdown: `# Using C#` lost the `#`; closing hashes are stripped only after a space.
6. `ox.filepicker_key`: Alt+Left was unreachable behind the modifier early-return.
7. `ox.tree` row areas covered 4 px of the scroll bar.
8. Charts: ±infinity produced NaN geometry; non-finite values are now gaps everywhere in the chart code.
Tests: 101 (new: review_round3_fixes, arc_leaves_options_alone, empty_tables_are_empty_arrays).

`ox.serve(path, {connect, line, close})` (Quickshell SocketServer): a listener thread parks accepted streams and wakes a persistent Lua callback, which registers each client as a connection id in the existing socket / line machinery (so `ox.send` and `ox.kill` work on it); connection ids start at 2^48 so they never collide with other ids. A stale socket file is replaced, a live one is an error; `ox.kill(server)` stops listening and removes the file. Checked live with Python clients: two concurrent clients, unicode lines, a server-side `ox.kill(conn)`, close events, socket gone after stop.

Image effects on `ui:image`: `tint` (shape in a colour, translucent tints scale the alpha), `grayscale` (true / amount, Rec. 709 on premultiplied data), `brightness` (-1..1, clamped to the alpha so it stays premultiplied). Results are cached per (source, effect) with weak source refs (≤ 32), so the op keeps the same pixmap pointer across frames and damage tracking sees no change. Unit-tested on exact pixel values; checked live. Tests: 102.

`ox.spring` / `ox.spring_velocity` (semi-implicit Euler in ≤ 4 ms sub-steps, capped 100 ms gaps, settles to the exact target, stops its redraw timer) and `ox.ease.bezier` (Newton + bisection fallback) with presets. Unit-tested: settling time, overshoot vs damping, continuity on retarget, long gaps, CSS "ease" at 0.5 ≈ 0.802, monotonicity, overshooting curves.
Note from live testing: in the nested sandbox, animations (ox.smooth too) only advance in bursts — the nested niri gets no frames from the host while its window isn't visible, so it sends no frame callbacks and oxshell falls back to its 1 s stall timer. That is the test environment, not the animation code.

Rounded clipping: `ui:push_clip(x, y, w, h, radius)`. Ops recorded until the matching `pop_clip` are moved into an `Op::Rounded` group (a draw function that forgets the pop is closed by `Frame::finish`), painted into a scratch pixmap over the group's box through the same `paint` (its own clips shifted), masked with an anti-aliased rounded rect (`apply_mask`), and blended in via `clipped()`. Bounds = the box ∩ the outer clip, so a change inside a group damages only the group. The damage fuzz generates groups (6000 iterations clean); unit test checks recording, nesting, unbalanced pops, corner pixels and damage confinement. Checked live: a scrolling list in a rounded card, a circular clip of an image with an overlay. Tests: 104.

`examples/gallery`: five tabs (charts on live sysinfo, Markdown + aligned text, grid / tree / swipe, drawing features, colours + palette), checked tab by tab. A false alarm while testing: the gallery "quit" when switching tabs because `wtype -k Tab` occasionally arrives as Escape (keymap race in the test tool: the key comes before the client switches to wtype's keymap, and keycode 9 is Escape in the default map) — `GALLERY_TAB=n` opens a tab directly for screenshots.

### Review of round 4 (second subagent) — 7 findings, all fixed
1. HIGH `ox.serve` deleted any existing file it couldn't connect to (a regular file refuses connections): now only stale sockets are replaced, anything else is an error. Checked live: the file survived.
2. HIGH an abandoned `ox.spring` (popup closed mid-animation) kept its 16 ms timer forever, redrawing every panel at 60 Hz: the timer now stops itself 0.25 s after the last read (test).
3. Image effects cache: no byte budget (a fading 4K wallpaper could pin ~1 GB) and 32 entries thrashed with many tinted icons: now ≤ 256 entries and 24 MB (test).
4. `ox.send` to a server client blocked the shell when the client stopped reading: server connections now use `send(MSG_DONTWAIT)` and return ok + bytes written. Live: 20 × 64 KB to a client that never reads returns at once (3 fit).
5. A rounded clip allocated a scratch buffer for its whole rect (a 10000 px scrolled card, or 40 GB for a huge rect): the box is cut to the outer clip and the panel first — both identical in full and partial redraws (test with a 1e5 px rect).
6. The accept loop spun on persistent errors (EMFILE) and the wake-up connect in `ox.kill(server)` could block: back-off sleep, wake-up from a thread.
7. Clients accepted just before `ox.kill(server)` were left hanging: pending streams are now shut down on kill.

## Round 5

Wayland drag-and-drop (new `src/dnd.rs` + App `dnd_*`): one wl_data_device per seat (v3). As a target, the area under the pointer with a `drop` handler decides acceptance by its `drop_mimes` on enter / motion (accept + set_actions), the drop reads the data through a pipe off the main thread, calls the handler, then finishes the offer (Msg::DndFinish); `ui:drag()` exposes the hovering drag for highlights. As a source, `ox.drag(data | {mime = data}, cb)` from a `drag` handler starts wl_data_device.start_drag with the latest press serial, serves `send` requests from a writer thread, and reports dnd_finished / cancelled with the negotiated action. `ox.uri_list_paths`. The long-deferred item needed no fake drag source after all: oxshell is its own source. Checked live with two windows of one config and the virtual pointer: drop at the right local position, uri decoded, source told "copy". (The virtual-pointer helper itself doesn't return after a DnD drag — the compositor's grab — so the test reads results over IPC.) Not tested: drops from GTK / Qt file managers.

Animated images: `ox.animated` (frame by elapsed time, pause / resume in place, speed, no-loop, one pending timer), `ox.image_frames`, `ui:image{frame = n}`; Rust decodes GIF (new: the `image` crate's `gif` feature — fetched gif 0.14 / weezl / color_quant once, builds stay offline), animated WebP and APNG frames at the drawn size, browser-style minimum delays, ≤ 500 frames / 64 MB per animation, ≤ 4 animations / 48 MB cached. Tests: Rust encodes and decodes a 3-frame GIF; Lua timing. Tests: 106.

Main loop fix found while testing it: the 1 s fallback for a frame callback that never arrives (hidden / throttled surfaces) was only checked when something else woke the event loop, so a panel waiting on one could stay stale indefinitely (a one-shot animation timer, a single state change). A wake-up timer is now armed at the stall deadline. In the sandbox (whose nested compositor gets no host frames) animations now advance about once a second instead of freezing.



`require("ox.cliphist")` (clipboard history: dedupe to the top, pins survive max / clear, search, atomic persistence, password-manager hint and non-text skipped) and `require("ox.notifcenter")` (history + popups with expiry, critical / resident stay, transient never stored and closed on expiry, replacement by id / replaces / stack tag, do-not-disturb with "all", unread, groups, dismiss / invoke / clear, sender closes). Live: three wl-copy copies recorded newest first; notify-send normal + critical → history 2, critical popup only after expiry. Found live: notify-send sends an empty stack tag, which matched every other empty tag — empty tags are now no tag. Note for testing: if notify-send runs before oxshell owns org.freedesktop.Notifications, dbus-daemon activates the system's own daemon instead. Tests: 107.

Keyboard layouts in the compositor modules: `ox.niri` follows KeyboardLayoutsChanged / KeyboardLayoutSwitched (`layouts`, `layout_idx`, `layout()`, `switch_layout`), `ox.hyprland` the `activelayout` event (`layout`, `layout_keyboard`, `switch_layout` via switchxkblayout). Live: niri reports "English (US)"; the fake Hyprland (now also emitting activelayout) gives "German (Neo 2)" and receives `switchxkblayout all next`.

Small widgets: `ox.pie` (pie / donut with gaps, legend, hover pull-out + tooltip, safe on zero / negative / NaN data), `ox.ring` (gauge / progress ring, indeterminate spin), `ox.toast` + `ox.toasts` (snackbar queue, fade, action, self-expiring), `ox.ago`, `ox.tr` (qsTr-style tables per language, loaded in an empty sandbox env). Unit-tested; pie / donut / ring / toasts checked live. Tests: 108.

`ox.drawer` (QML Drawer on layer-shell: slides in from any edge, modal backdrop with click / Escape to close, panel hidden after the closing slide). First version used `open` both as the state flag and the method, so the method replaced the flag — now `is_open`. Unit-tested; checked live. Tests: 109.

### Review of round 5 (third subagent) — 9 findings, all fixed
No protocol violations found (accept serials, actions, finish only after an accepted v3 drop, leave-after-drop). Fixed: (1) several `ox.drag` calls from one press (one per motion event before the command queue ran) destroyed the first drag and leaked its callback — only the first starts now; (2) starting a drag skipped the area's `release` handler — it now runs (`end_grab`); (3) the animation cache (4 entries) re-decoded every file every frame with 5 animations playing — 16 entries / 128 MB, entries used this frame or the last never evicted, stills remembered in a separate set; (4) notifcenter treated `timeout = 0` as the default instead of "never"; (5) `ox.hyprland` layout was blank until the first switch — read from `j/devices` at startup (fake Hyprland answers it: "Czech"); (6) odd drop paths leaked the offer (taken before the else branch) or its map entry; (7) drop data went through UTF-8 conversion — raw bytes now (`Msg::Dropped`); (8) notifcenter: evicted / silenced transient popups are closed, silenced timers stop, resident notifications stay after an action; (9) Hyprland `activelayout` splits at the last comma. Tests extended.

Test tooling: `oxtest pointer drag` did a roundtrip per motion step, which a compositor-owned DnD grab answers very slowly (the first DnD run took over a minute), and then released within milliseconds of entering the target — before our accept reached the compositor, which then (correctly) cancelled the drop. Steps now flush and pace at 12 ms, with a 250 ms pause before release: the DnD round trip runs in under a second, repeatably. Regress goldens unchanged.

Input masks: panels with `input = "areas"` set their wl_surface input region each frame to the union of their input areas plus `ui:input(x, y, w, h)` rects (applied only when it changes, with a bare commit when nothing else is committed), so a full-screen overlay can have clickable widgets and let every other click through — Quickshell's `mask: Region { item: … }`. `input = "none"` is `passthrough`. Checked live: a click on the overlay's button reached it, a click beside it reached the window below.

`ox.fuzzy` / `ox.fuzzy_score` / `ox.fuzzy_spans`: fzf-style subsequence scoring by dynamic programming (word-start, camelCase and run bonuses, gap penalty, earlier and shorter wins, smart case, UTF-8 positions) for launchers, with highlight spans. Ranking tested on a list of app names; ~30 ms per query over 2000 long entries in plain Lua 5.4.

`ox.pressable` (press-and-hold on top of drag / release + a timer: click on release inside, hold after hold_ms, slop cancels). Unit-tested; live the click and the hold both work. Sandbox caveat chased down: a press that changes the panel's visuals made the test tool's release arrive ~1 s late, so every click became a hold. Shortening oxshell's own stall timer to 300 ms didn't change the 1 s, so it is the nested niri (no host frames → about one cycle a second), not oxshell. Tests: 112.

Controls round 4 — the QtQuick Controls types that were still missing: `ox.dial` (+ `dial_key`), `ox.tumbler` (drag / wheel with settle animation, wrap, `tumbler_key`), `ox.delaybutton` (hold to fire, drains on early release), `ox.groupbox`, `ox.menubar` (+ open / close / key: click, hover-switch, Alt+mnemonic, F10), `ox.swipe_row` (SwipeDelegate). Unit test covers all six; checked live (menu-bar menu open, tumbler, swiped row showing its actions). The Controls catalogue is now covered except decorative types (Pane, Page, ToolBar) that are plain rects here. Tests: 112.

`require("ox.wallpaper")`: one lazy background-layer panel per screen, transitions fade / wipe / grow (a growing rounded clip) / slide / none, cover or contain, remembered in a state file. The cover-image cache now keeps the two most recent copies (a crossfade draws two wallpapers per frame; one slot meant decoding one of them every frame). `ox.theme_from_image` makes a full dark or light theme from an image's palette. Checked live with two 1920×1080 wallpapers: the grow transition mid-way and the end state; RSS 25.7 MB with a full-screen wallpaper showing. Tests: 113.

`ox.place` (QML anchors: edges, stretching pairs, centring with offsets, margins), `ox.inset`, `ox.split_rect`. Tests: 114. (First committed as `ox.split`, which silently replaced the existing string `ox.split` and broke four tests — I had run only the new test; the round-6 reviewer caught it. Renamed.)

`ox.autocomplete` + `ox.autocomplete_key` (editable combo box over `ox.fuzzy`, suggestions in a non-grabbing popup sized to the matches, click or keys to accept). Live: suggestions for "bn" showed Blender / Bluetooth Manager with highlights, Return picked Blender. Tests: 116.

### Review of round 6 (fourth subagent) — 7 findings + 1 blocker, all fixed
Blocker: the anchors commit defined a rect `ox.split`, replacing the string `ox.split` (4 tests failed; I had only run the new test before committing) — renamed `ox.split_rect`. Then: (1) an open `ox.swipe_row` registered its area 80 px to the left of what you see; (2) switching a panel from `input = "areas"` back to "all" never restored full input — the region is cleared now; (3) `ox.fuzzy` / `fuzzy_spans` raised on invalid UTF-8 (Latin-1 names) — tolerant char splitting; (4) a swipe row without actions swallowed the next tap; (5) a long drag on a wrapping tumbler glided the long way round; (6) `ox.dial_key(nil, …)` raised; (7) the input-region bare commit also ran in frames that commit a buffer anyway (could show a stale-size frame on resize) — it now rides on the frame's commit, with a bare commit only when nothing else is committed. Input mask re-checked live (overlay 1 / below 1).

Radial and conical (sweep) gradients: `type = "radial" | "conical"` with `center` / `radius` / `angle` in any gradient table (tiny-skia RadialGradient / SweepGradient); transforms move the centre, scale the radius and rotate the sweep. The damage fuzz now draws all three kinds. Checked live (radial rect, conical circle, radial path, rotated conical rrect). Colour emoji also checked live: colour glyphs, flags and skin tones render; two emoji pick a monochrome symbol font through font fallback (not addressed); mixed-script bidi text shapes correctly.

Colour emoji: text containing emoji is shaped in runs, emoji runs (pictographs, flags, anything with U+FE0F, plus joiners / skin tones / keycaps) in fontconfig's emoji family — fallback had picked DejaVu's monochrome 😀 and ignored the emoji selector on ❤️. Text without emoji keeps the single-run fast path. Unit test for the run splitting; checked live (😀 ❤️ 🇮🇳 👍🏽 in colour). Gallery chart tooltips now round the percentage.

`examples/desktop`: a complete small desktop built only from rounds 3–6 — ox.wallpaper + ox.theme_from_image, a bar (niri workspaces, keyboard layout, CPU ring, notification bell with unread count), notification popups on an `input = "areas"` overlay, a control-centre drawer (volume dial, power profiles from the real daemon, DND toggle, sysinfo chart, history with swipe-to-dismiss), a fuzzy launcher over the real desktop entries and a clipboard-history picker. Checked live piece by piece. Testing note: `timeout … dbus-run-session -- bash script` with a backgrounded oxshell inside leaves that oxshell running — quit it over IPC.

Tutorial step 7 (`examples/tutorial/7-control`, docs/tutorial.md): a control-centre drawer with an `ox.sysinfo` gauge and chart and the `ox.notifcenter` history with swipe-to-dismiss; checked live. Soak: the gallery's live Charts tab for ~8 minutes went 23.7 → 22.6 MB RSS, Lua heap 1.5 → 1.0 MB — no growth.

`ox.selectable` / `ox.selectable_key` (read-only selectable, copyable wrapped text) via new `plain` / `readonly` options on `ox.textarea`. Tests: 117.

Screenshot regression covers tonight's renderer work: new `examples/drawing` (paths, dashes, even-odd, arcs, radial / conical gradients, rotated text layers, rounded clip, donut, aligned text, Markdown + colour emoji) and `tests/golden/drawing.png`; existing goldens unchanged, the new case reproduces with 0 px difference.

Notification inline replies (Quickshell `inlineReplySupported`): the server advertises `inline-reply`, flags notifications carrying that action (`n.inline_reply`, `n.reply_placeholder` from x-kde-reply-placeholder-text, the action itself hidden from the buttons), and `ox.services.notification_reply(id, text)` / `N.reply` emits `NotificationReplied`. Checked live with gdbus + dbus-monitor.

