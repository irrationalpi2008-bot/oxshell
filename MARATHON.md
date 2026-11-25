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
- [ ] Reuse a scratch pixmap for shape damage rects instead of allocating per frame

## Needs human
- Run `contrib/install-termshell-ox.sh` / `cargo install` to try it on the real session (owner's call)
- Push the repo / publish anything
- polkit agent on the real system bus (`oxshell -p examples/polkit`, then `pkexec true`)
- Multi-monitor check (nested niri has one output); backlight `set`; `connect_wifi` on a real network
