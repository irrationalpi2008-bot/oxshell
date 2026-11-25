# What changed on 2026-11-25 (short version)

See the "Controls round 2 and 3" section below for the second half of the day. 120 commits in total since `43f6ff8`, nothing pushed. The full log with numbers and
test notes is [CHANGELOG-session.md](CHANGELOG-session.md); the working
backlog is [../MARATHON.md](../MARATHON.md).

## Evening: Qt / Quickshell parity rounds 3 and 4

About 30 more commits, nothing pushed. Everything was unit-tested and checked in the nested sandbox; two independent review passes (8 + round-4 findings) were fixed.

- **Drawing:** `ui:path` (SVG path data) and `ui:arc`; affine transforms (`ui:push_transform`); rounded clipping (`ui:push_clip(…, radius)`); shapes now respect clips; image `tint` / `grayscale` / `brightness`; text `align` / `line_height` / `letter_spacing`.
- **Views:** `ox.chart` + `ox.sparkline`, `ox.richtext` + `ox.markdown`, `ox.gridview`, `ox.tree`, `ox.flick` (2D, kinetic), `ox.stackview`, `ox.swipeview`, `ox.colorpicker`, `ox.filepicker`.
- **Services:** `require("ox.sysinfo")`, `require("ox.power_profiles")`, `ox.notify` (send, with actions), `ox.sound`, `ox.portal.open_file` / `save_file`, `ox.serve` (socket server), `ox.palette` (ColorQuantizer).
- **Animation:** `ox.spring`, `ox.ease.bezier`.
- **Try it:** `contrib/nested.sh run -p examples/gallery` (five tabs).
- **Still missing:** drag-and-drop onto panels, toplevel thumbnails, perspective transforms, native PipeWire. The "Needs human" list in MARATHON.md is unchanged.

## Try it (without touching your desktop)

```bash
cargo build --release
contrib/nested.sh start                     # nested niri window, isolated
contrib/nested.sh run -p examples/widgets   # or minimal, windows, taskbar, render, lockscreen …
contrib/nested.sh pointer click 120 100     # virtual pointer, nested only
contrib/regress.sh                          # screenshot regression
contrib/nested.sh stop
```

## New for configs

- **Surfaces:** `ox.window{}` (normal windows), `ox.popup{parent=…}` (real
  popups, nested, repositioned in place), panel `opacity`, compositor `blur`,
  `reactive = true` panels with `ox.state{}`.
- **Drawing:** gradients, shadows, rounded images, italics, markup / spans,
  nested clips (`push_clip` / `pop_clip`).
- **Widgets:** row/col layout, button, slider, toggle, progress, scroll, text
  field (selection, clipboard, input methods), keyboard focus (`ox.focus`).
- **Input:** drag/release handlers, double clicks, horizontal wheel,
  `key_up`, cursor shapes, touch (untested).
- **Desktop:** window list (`ox.toplevels`), workspaces on any compositor
  (`ox.workspaces`), idle detection / inhibit, clipboard (`ox.clipboard`),
  screenshots / live mirror / colour picker, output info.
- **Services & modules:** audio (pactl), Bluetooth + Wi-Fi actions, backlight,
  power menu (`ox.session`), greetd greeter, polkit agent, notification
  images / progress / stack tags, MPRIS position + seek, `ox.fetch`,
  inotify `ox.watch`, process stdin / cwd / env.
- **Safety:** broken edits don't kill the running shell (error panel
  instead), draw errors keep the last good frame, `os.exit` can't leave a
  locked session behind, atomic state writes, a crash from malformed
  notification images fixed.
- **Tooling:** `oxshell check`, `oxshell list`, `msg shell stats`,
  lua-language-server types (`types/ox.lua`), porting guide from Quickshell
  (`docs/porting.md`), tutorial step 5 (popups).

## Controls round 2 and 3 (afternoon)

- **New widgets:** `ox.dropdown`, `ox.checkbox`, `ox.radio`, `ox.spinbox`,
  `ox.tabbar`, `ox.dialog` (modal), `ox.textarea` (wrapping multi-line editor),
  `ox.calendar`, `ox.rangeslider`, vertical `ox.slider`, `ox.spinner` and an
  indeterminate `ox.progress`; layouts `ox.grid` / `ox.flow`.
- **Behaviour:** undo / redo in every text editor, draggable scroll bar, smooth
  wheel scrolling (opt-in), drag-to-reorder lists, menu type-ahead,
  `disabled = true` everywhere, `tooltip =` on buttons, `ox.smooth` (QML
  `Behavior`), `ox.shortcuts`, `ox.theme_apply` presets.
- **Compositors:** `require("ox.sway")` (i3/sway IPC) next to niri and Hyprland.
- **Examples:** `examples/settings` (tabs + grid + dropdown + text area +
  calendar + dialog in a window); `examples/widgets` shows the rest;
  examples/minimal opens a calendar from the clock.
- **Tooling:** `msg shell stats` now has `draw_avg_us`, `draw_max_us`,
  `first_frame_ms`; LuaLS types for every `ox.*` module; fake sway for tests.
- **Quality:** 54 unit tests (was 30); two independent review passes (about 20
  findings, all fixed); golden screenshots refreshed.
- **Numbers:** widgets gallery (every control on one 460×640 panel) ≈ 16.5 MB
  RSS, 0 idle CPU, ≈ 1.8 ms per redraw; first frame ≈ 55–70 ms after start.

## Numbers (nested niri, 945×1026)

- termshell idle: 0.48 % → 0.20 % CPU, no periodic process spawns, damaged
  bytes per 10 s 4.2 MB → ~25 KB.
- Configs using generic font names: ~30 MB → ~14 MB RSS.
- Every example: 12–24 MB RSS.
- Tests: 8 → 30 (incl. a randomized pixel-exact damage test).

## Needs you

- Try termshell-ox / `cargo install` on the real session (I never touched it).
- polkit agent for real: `oxshell -p examples/polkit`, then `pkexec true`.
- Real Hyprland and real sway (only fake IPC so far), multi-monitor, touch
  screen, `backlight.set`, `network.connect_wifi` — tested against fakes or not
  at all.
