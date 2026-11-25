# Marathon backlog — goal: a complete Quickshell/Qt replacement (or more)

Details and numbers for finished items: docs/CHANGELOG-session.md.

## Done
- [x] Virtual pointer + fake input method test tooling (contrib/nested.sh pointer)
- [x] Reactive panels (`ox.state`), nested clips, exact glyph damage, damage fuzz test (+3 fixes)
- [x] `ox.window`, `ox.popup` (incl. popups of popups)
- [x] Toplevels, ext-workspace, idle notify/inhibit, cursor shapes, clipboard, screencopy + blur, text-input-v3
- [x] Audio, greetd, polkit agent, backlight, Bluetooth/network state + actions, notification images, MPRIS seek, process stdin
- [x] Gradients, rounded images, italics, markup/spans, shadows, compositor blur
- [x] Generic font families via fontconfig (−15 MB), termshell event-driven (0.20 % CPU)
- [x] LuaLS types, porting guide, examples index, review-subagent fixes

## Backlog (top first)
- [x] Draw errors: rate-limit the message and keep the last good frame instead of committing a half-drawn one
- [x] Pointer: horizontal scroll (`wheel` dir "left"/"right") and click count (double-click) for `click`
- [x] Keyboard: `key_up` handler (key releases, e.g. hold-to-show overlays)
- [x] Tests for `ox.parse_markup` / `ox.spans` / `ox.layout` edge cases
- [x] `ox.mirror(output, {fps, scale})`: throttled live screencopy view
- [x] examples/minimal: tray menu as a real `ox.popup` under the icon
- [x] Tutorial chapter: popups and windows
- [x] Profile termshell startup — config loads in ~8 ms; the earlier ~1 s was a cold first run + sandbox script sleep; nothing to trim
- [x] Hot reload: syntax-check every .lua before re-exec; keep the running shell if the new config is broken
- [x] Config errors visible: when shell.lua fails to load, show an error panel with the message
- [x] `oxshell check [-c NAME | -p PATH]`: syntax-check a config without starting it
- [x] `ox.dbus.watch` returns an id; `ox.dbus.unwatch(id)` stops delivery
- [x] Scratch pixmap reuse — investigated, not done: `Pixmap::new` gets fresh zeroed pages (calloc → lazy page faults), a reused buffer would need a full memset per frame and pin up to a screen-sized buffer in RSS
- [x] Windows: change title in place (no recreate) and request maximize / fullscreen / minimize
- [x] Popups: move/resize in place with xdg_popup.reposition instead of recreating
- [x] Fuzz test: add wrapped text and nested push/pop clips
- [x] Lua GC generational vs incremental — no difference worth a change (Lua heap ~0.7 MB after a 60 s stress either way; RSS 25.5 vs 25.6 MB, idle CPU 6 vs 7 ticks/30 s)
- [x] README: troubleshooting section (nothing shows, fonts, scale, IPC, logs)
- [x] `ox.outputs_info()`: name, description, make/model, size, scale, position (QML `Screen` properties)
- [x] Processes: `cwd` and `env` options for `ox.run` / `ox.spawn` / `ox.exec` (QML `Process.workingDirectory/environment`)
- [x] `ox.watch` on inotify instead of 1 s stat polling (QML `FileView.watchChanges`)
- [x] `ox.fetch(url, opts, fn)`: HTTP via curl without blocking (QML `XMLHttpRequest`)
- [x] Touch input: first finger → click / drag (compiles; UNTESTED — no virtual touch device in nested niri)
- [x] Safety: `os.exit` from a config must not kill the shell while the session is locked (route through `ox.quit`)
- [x] Icon/image cache: bound it (drop entries unused for a while) — today it only grows
- [x] `contrib/regress.sh`: screenshot regression run of static examples against stored references
- [x] docs/api.md: table of contents (the page is long now)
- [x] `ox.sway` module (i3/sway IPC frames via `ox.socket{i3 = true}`), tested against contrib/fake-sway.py
- [x] `ox.grid` (GridLayout) and `ox.flow` (Flow) layouts
- [x] Tutorial step 6: a form (examples/tutorial/6-form, docs/tutorial.md); disabled buttons with a custom bg dim too
- [x] `ox.table` / `ox.table_sorted` (sortable header + virtualised rows), Data tab in examples/settings
- [x] Drag-and-drop: panels are drop targets (`drop` area handler, `ui:drag()`) and drag sources (`ox.drag`); tested oxshell → oxshell across two windows
- [x] Region screenshots (`{region = {x, y, w, h}}`) + `ox.pick_color(output, x, y, fn(hex))`
- [x] Panel `opacity` (0..1, e.g. fade-in/out with `ox.animate`), exact under damage tracking
- [x] Notifications: expose `synchronous` / `x-canonical-private-synchronous` (OSD-style replace) hints
- [x] `oxshell list`: running instances (sockets that answer)
- [x] `require("ox.session")`: lock / suspend / hibernate / reboot / poweroff / logout through logind (fake-tested)
- [x] examples/minimal: notifications with the same `stack_tag` replace each other
- [x] Keyboard focus helper for widgets (Tab / Shift+Tab cycles, Enter/Space activates)
- [x] Second independent review (aceb892..) — 7 findings, all fixed or mitigated (see changelog)
- [x] `ox.write` / `ox.save`: atomic (temp file + rename) so a crash never leaves a half-written state file
- [x] `oxshell msg shell stats`: render counters + RSS from the command line
- [x] examples/minimal: power menu popup (lock / suspend / reboot / poweroff via ox.session, with confirm)
- [x] README feature list: focus, opacity, blur, pick_color, fetch, session, mirror
- [x] Hyprland module: test against a fake Hyprland (socket + socket2 in the sandbox runtime dir) and fix what breaks
- [x] 20-minute soak run of termshell under stress: anon flat at ~4.9 MB min 7–20, no leak
- [x] Warn once when a config calls blocking `os.execute` / `io.popen` (they freeze the shell)
- [x] docs/SUMMARY.md: short what's-new for the owner (the changelog is long)
- [x] `contrib/check-api.sh`: runtime `ox.*` vs `types/ox.lua` (found and fixed `ox.redraw`)
- [x] `ox.download(url, path, fn)` for binary downloads (ox.fetch is text-only)
- [x] regress.sh: add the windows example's bar + an open popup (golden: windows-menu.png)
- [x] `ox.textfield{secret = true}` (password fields; lockscreen / greeter / polkit examples use it)
- [x] Smooth touchpad scrolling: `scroll(dx, dy, notched)` area handler; `ox.scroll` pixel-exact on touchpads
- [x] `ox.list` / `ox.list_key`: virtualised list view with keyboard selection (QML ListView)
- [x] `ox.tooltip` + `ui:pointer()` (hover delay; non-grabbing popup so bar tooltips extend below the bar); minimal uses it on tray icons + clock
- [x] `ox.menu{parent, items}`: popup menus with separators, checkmarks, disabled items, shortcuts, hover submenus, keyboard (QML Menu); windows example uses it
- [x] `ox.dropdown` (combo box) built on ox.menu (QML ComboBox)
- [x] `ox.checkbox` / `ox.radio` widgets, focusable (QML CheckBox / RadioButton)
- [x] `ox.textarea`: multi-line text editing (wrap, Up/Down by visual line, scroll) (QML TextArea)
- [x] Vertical `ox.slider{vertical = true}` (volume OSD-style)
- [x] examples/widgets: show the new controls (menu button, dropdown, checkbox, radio, textarea, tooltip)

- [x] Unit test for `ox.menu` (keyboard skips separators/disabled, submenu open/close timing)
- [x] `ox.spinbox`, `ox.tabbar`, `ox.dialog` / message box (QML SpinBox, TabBar, Dialog)

- [x] Review-agent findings on controls round 2 (textarea wrap, grid, dialog, dropdown keys, tabbar, polyline damage)
- [x] Review leftovers: checkbox/radio focus ring centring, dropdown menu keeps first width / `false` item values, KP_Prior/KP_Next in textarea
- [x] Undo / redo (Ctrl+Z / Ctrl+Shift+Z) in `ox.textedit` (QML TextField/TextArea have it)
- [x] LuaLS types for the `ox.*` modules (sway, hyprland, niri, audio, network, bluetooth, upower, session)
- [x] Scrollbar drag in `ox.scroll` (thumb drag, hover highlight)
- [x] Textarea: `tab` option, triple-click selects the logical line
- [x] Unit tests for `ox.textfield` pointer selection, secret fields and IME preedit
- [x] `examples/settings`: tabbar + grid + flow + dropdown + textarea + dialog in a window (checked live)

- [x] Check the new widgets at output scale 1.5 / 2 (nested niri `SCALE=`)
- [x] Reorderable list: `ox.list{reorder = true}` with a drag handle (pure Lua, no Wayland DnD)
- [x] Smooth wheel scrolling in `ox.scroll` (animate between notches, opt-in)
- [x] Startup: `first_frame_ms` in `msg shell stats` (≈55–70 ms hello/minimal/widgets, termshell ≈45 ms; noisy). Tried a background font preload + face warm-up thread: no measurable gain, reverted
- [x] `ox.menu` (so `ox.dropdown`) type-ahead: a letter jumps to the next item starting with it

- [x] `disabled = true` on widgets (QML `enabled: false`): button, toggle, slider, checkbox, radio, dropdown, spinbox, textfield — dimmed, no input, skipped by ox.focus
- [x] `ox.smooth(st, key, target, ms)`: QML `Behavior on` — a value that eases toward its target between draws, schedules its own redraws
- [x] `tooltip = text` option on ox.button / checkbox / radio (QML ToolTip.text on controls)
- [x] `ox.themes` presets (tokyonight, gruvbox, nord, light) + `ox.theme.apply(name)`
- [x] Long-text perf: `ox.textarea_layout` caches the wrapping per logical line (an edit re-wraps only the touched line)

- [x] `ox.calendar` / `ox.calendar_weeks` (month grid for clock popups; checked live in examples/settings)
- [x] Refresh docs/SUMMARY.md for the owner (controls, sway, perf numbers, what needs them)
- [x] `ox.calendar` in examples/minimal: click the clock
- [x] `ox.rangeslider` (two handles, minimum gap) — QML RangeSlider

- [x] Third review pass fixed (rangeslider, table, shortcuts, calendar keys, spinner ticks)
- [x] Tutorial launcher (4-launcher) on `ox.list` + `ox.list_key`
- [x] `ox.table_key` helper: Up/Down/Page/Home/End/Return plus sort-column keys
- [x] Column resizing by dragging header edges in `ox.table` (`resizable = true`)
- [x] `ox.toggle` knob slide and `ox.tabbar` underline glide through `ox.smooth` (opt-in `animate = true`)
- [x] docs/widgets.md: one-page widget reference with state shapes

- [x] Robustness test: every widget at 36 width×height combinations (0, negative, 1, 3, 17, 1e6) and with empty data — no errors, no hangs
- [x] regress.sh: settings window golden
- [x] Property tests: textedit fuzz, textarea layout, ox.layout, calendar weeks

- [x] Fourth review pass fixed (animate ids, table resize, list sections, single-line newlines, tighter tests)
- [x] docs/api.md Widgets section points at widgets.md and lists everything it covers (TOC anchors unchanged); covers the new sections (controls, table, calendar, shortcuts, themes)
- [x] `readonly`, `maxlength` and `filter` (QML validator) for `ox.textedit` / `ox.textedit_ime`; (was: `readonly` and `maxlength` (QML TextField.readOnly / maxLength)
- [x] Termshell launcher on `ox.list` — n/a: termshell has no scrolling list (its menus are fixed-size)
- [x] input filter — done as `filter` above
- [x] README table: QtQuick Controls row, drag-and-drop caveat with the new widget list

- [x] `ox.slider{snap = true}`: drag snaps to `step` (QML Slider.snapMode)
- [x] `ox.checkbox` tristate: `checked = "partial"` draws a dash, click goes partial → on (QML tristate)
- [x] `ox.progress` `label` option (centred percentage text)
- [x] Soak: examples/settings, 520 frames of scripted input, RSS 19.9 -> 20.0 MB, Lua heap flat
- [x] Final pass: check-api (fixed missing table types), regress, all examples start, docs links resolve

- [x] Fifth review pass fixed (readonly undo/paste, undo bookkeeping, filter policy, snap max, label nil)
- [x] `ox.list{empty = "No results"}`: placeholder text when there are no items (launchers, notification lists)
- [x] `ox.dropdown` items with `disabled = true` (greyed, unselectable) through ox.menu
- [x] `ox.table_key(st, rows, name, o)`: list keys + Left/Right to move the sort column, Space to sort
- [x] `ox.menu` items with `icon` (left gutter)
- [x] Test: 3000 random keys through focus + dialog + textfield/textarea + dropdown + slider + spinbox + tabs + list + calendar — invariants hold

- [x] docs/testing.md: test layers, how to write a widget test, review habit
- [x] `ox.tabbar` closable tabs (`close = true`, `on_close(i)`, middle-click closes)
- [x] Prompt: `ox.dialog{field = {text, cursor}}` = dialog with a text field (checked live)
- [x] `cargo build --release`: 0 warnings (clippy shows only style lints: collapsible ifs, chunks_exact)
- [x] Termshell re-soak with the new prelude: 24.9 MB RSS, Lua heap 0.65 -> 0.73 MB, ~0.3 % CPU idle (10 ticks in 30 s), 34 frames in 30 s

- [x] Sixth review pass fixed (secret textedit, prompt redraw, menu icon + check, dropdown disabled, table_key clamp, tab clamp)
- [x] `ox.tabbar{on_reorder}` drag-to-reorder tabs (one call per tab crossed; needs an id; checked live)
- [x] `ox.table` / `ox.list` multi-select (Ctrl/Shift click + keys, `st.selected` set); click handlers now get `mods`
- [x] `ox.textarea{line_numbers = true}` gutter (checked live: numbers only on the first row of wrapped lines, clicks map correctly)
- [x] `ox.menu` keyboard mnemonics (`&File` underline + Alt+letter / plain letter; Alt keypress unit-tested only)
- [x] clippy `--fix` pass (collapsible ifs etc., 53+/78- lines in 8 files): tests, damage fuzz, regress and examples unchanged

- [x] Remaining clippy lints: 0 warnings (aliases, small rewrites, two justified `allow(too_many_arguments)`)
- [x] `ox.list_key` Alt+Up/Down reorder and `ox.tabbar_key` (Ctrl+Left/Right move, Ctrl+W close, Ctrl+PgUp/PgDn select)
- [x] `ox.menu` radio items (`radio = true` + `checked`: a dot; exclusivity is the caller's `checked` bookkeeping)
- [x] `ox.splitter` draggable divider (unit-tested, checked live)
- [x] `ox.imageview` helper: fit / zoom / pan with wheel and drag (+ `ox.image_size`)

## Round 3 backlog — Qt parity (top first)
- [x] Shapes (rrect, circle, polyline, gradients) honour `push_clip` like text and images do
- [x] `ui:path{...}` vector paths (move/line/quad/cubic/arc/close, fill + stroke, caps, joins, dashes) and `ui:arc` (QML Shape / Canvas)
- [x] `ox.chart` line / area / bar charts + `ox.sparkline` (QtCharts-lite, for system monitors)
- [x] `require("ox.sysinfo")`: CPU (total + per core), memory, swap, load, uptime, network rates, disk usage, temperatures
- [x] `ox.notify(summary, body, opts)`: send desktop notifications over D-Bus (notify-send) with actions
- [x] `ox.sound(name | path)`: freedesktop sound theme lookup + playback (QtMultimedia SoundEffect)
- [x] `ox.markdown` / `ox.parse_markdown`: headings, emphasis, code, lists, links (Text.MarkdownText)
- [x] `ox.gridview` virtualised grid + keyboard (QML GridView: app grids, wallpaper pickers)
- [x] `ox.tree` + `ox.tree_key` (QML TreeView): expand / collapse, keyboard
- [x] Horizontal + 2D scrolling: `ox.flick` (QML Flickable with contentWidth / contentHeight), horizontal `ox.list`
- [x] `ox.colorpicker` (QML ColorDialog): HSV square, hue + alpha bars, hex field
- [x] File chooser: `ox.portal.open_file / save_file` (xdg-desktop-portal, like Qt's FileDialog) + `ox.filepicker` widget fallback
- [x] `ox.stack` page transitions (as `ox.stackview` + `ox.swipeview`) (StackView / SwipeView: push / pop / slide)
- [x] Transforms: `ui:push_transform{rotate, scale, translate, origin}` for shapes, images and text
- [x] Text: alignment of wrapped text (center / right), line height, letter spacing
- [ ] Review pass over round 3, then docs (api, widgets, porting, README) and examples

## Round 4 backlog — remaining Quickshell / Qt types
- [x] Review pass over round 3 (subagent) and fixes — 8 findings, all fixed
- [x] `ox.palette(src, n)`: dominant colours of an image (Quickshell ColorQuantizer, wallpaper theming)
- [x] `require("ox.power_profiles")` (Quickshell PowerProfiles: power-profiles-daemon over D-Bus)
- [x] `ox.serve(path, {line, connect, close})`: Unix socket server (Quickshell SocketServer)
- [x] Image effects on `ui:image`: tint (symbolic icons / ColorOverlay), grayscale, brightness (MultiEffect)
- [x] `ox.spring` (SpringAnimation) and `ox.ease.bezier(x1, y1, x2, y2)` (custom easing curves)
- [x] Rounded clipping: `ui:push_clip(x, y, w, h, radius)` (Quickshell ClippingRectangle)
- [x] Docs: porting table / README / SUMMARY for rounds 3–4, gallery example

## Round 5 backlog
- [x] Wayland drag-and-drop (drop targets + drag sources)
- [x] Animated images (GIF / WebP / APNG) + frame-callback stall wake-up fix
- [x] `ox.cliphist` clipboard history, `ox.notifcenter` notification centre
- [x] Keyboard layouts in `ox.niri` / `ox.hyprland`
- [x] `ox.drawer` (slide-in side panels)
- [x] `ox.pressable` (press and hold)
- [x] Radial and conical gradients
- [x] `ox.place` / `ox.inset` / `ox.split_rect` (anchors), `ox.autocomplete`
- [x] `ox.wallpaper` (transitions) + `ox.theme_from_image`
- [x] Controls round 4: `ox.dial`, `ox.tumbler`, `ox.delaybutton`, `ox.groupbox`, `ox.menubar`, `ox.swipe_row`
- [x] `ox.fuzzy` / `ox.fuzzy_spans` (fzf-style launcher matching)
- [x] Input masks: `input = "areas"` + `ui:input` (Quickshell `mask: Region { item }`)
- [x] `ox.pie`, `ox.ring`, `ox.toast` / `ox.toasts`, `ox.ago`, `ox.tr`

## Next session — start here
The backlog is empty except the deferred item above. Everything below needs a real machine or the owner:
1. Run the "Needs human" checks on the real session (polkit, Hyprland / sway, touch, multi-monitor, backlight, Wi-Fi).
2. Check popup keyboard handling (menu type-ahead, Alt+mnemonics) with a real mouse click: the nested sandbox's virtual pointer does not give popups a keyboard grab.
3. Drag-and-drop from a real file manager onto a panel (only oxshell → oxshell was tested).
4. More compositor modules? (labwc / river / dwl via ext-workspace already work through `ox.workspaces()`.)

## Needs human
- Run `contrib/install-termshell-ox.sh` / `cargo install` to try it on the real session (owner's call)
- Push the repo / publish anything
- polkit agent on the real system bus (`oxshell -p examples/polkit`, then `pkexec true`)
- Real Hyprland and real sway session checks (modules were only tested against fake IPC servers: contrib/fake-hyprland.py, contrib/fake-sway.py)
- Touch screen check (tap = click, drag = drag handlers)
- Multi-monitor check (nested niri has one output); backlight `set`; `connect_wifi` on a real network
