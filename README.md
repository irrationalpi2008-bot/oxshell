# oxshell

A tiny Wayland desktop-shell toolkit — the Quickshell idea, rebuilt with a
**Rust core** and **Lua configs**. Bars, launchers, notification popups, OSDs,
lock screens, trays, wallpapers: you describe them in Lua, oxshell draws them
on the CPU into layer-shell surfaces.

No Qt, no QML, no JavaScript engine, no GPU context.

```
termshell port (bar + backdrop + 7 menus + OSD + notifications + tray + MPRIS + lock)
                         RSS      PSS      anonymous
Quickshell (inir)        ~90 MB   —        ~21 MB
oxshell (termshell)      ~28 MB   ~18 MB   ~4-5 MB      0.4% CPU idle, 8 threads
oxshell (hello bar)      ~14 MB   ~9 MB    ~1.8 MB      2 threads

termshell in a nested niri window (945×1026), contrib/bench.sh, 60 s idle:
                         RSS      PSS      anonymous   CPU     bar commits   damaged bytes
before damage tracking   20.8 MB  13.5 MB  2.9 MB      0.48%   ~4.3/s        ~420 KB/s
damage tracking          20.7 MB  13.4 MB  3.0 MB      0.38%   ~1.2/s        ~8 KB/s
+ events, exact glyphs   22.3 MB  15.0 MB  3.6 MB      0.20%   ~1.0/s        ~2.5 KB/s
(the last row also runs the audio + network event watchers; no periodic
process spawns any more)

other examples (nested, after startup): hello 14.6 MB, widgets 16.5 MB (now with every control), settings 19 MB,
taskbar 14.1 MB, greeter 17.8 MB, lockscreen 14.8 MB after an unlock
```

Most of what remains is shared memory the compositor is displaying (the
full-screen wallpaper buffer alone is ~8 MB at 1080p) and the binary itself.

Rendering is CPU-only and lazy: panels are redrawn from Lua after any
callback, but a frame identical to the last one is never committed, and a
changed frame only repaints and sends the rectangles that changed (two
buffers per panel, buffer-age damage). A ticking clock costs a ~70×14 px
repaint per second. `OXSHELL_STATS=1` prints commit / damage counters.

## Build

```bash
cargo build --release
```

Needs Rust ≥ 1.85 (edition 2024), `libwayland-client`, `libxkbcommon`,
`fontconfig`-discoverable fonts and `libpam` (for lock screens). The binary
(`target/release/oxshell`, ~9 MB stripped) has no other runtime dependencies;
Lua 5.4 is vendored.

## Quick start

`~/.config/oxshell/default/shell.lua`:

```lua
ox.font("JetBrainsMono Nerd Font", 12)

ox.panel{
  screen = "all", anchor = "top left right", height = 26, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#101418")
    ox.hbox(ui, {
      { text = " λ ", bold = true, color = "#101418", bg = "#3dff7f",
        on = { click = function() ox.exec("fuzzel") end } },
      "hello from " .. ui.output,
    }, { x = 0, h = ui.h, spacing = 8, color = "#d0f0d8" })
    ox.hbox(ui, { { text = ox.time("%H:%M:%S"), bold = true } },
      { x = ui.w - 10, align = "right", h = ui.h, color = "#3dff7f" })
  end,
}
ox.every(1000, function() end)  -- any callback triggers a redraw
```

```bash
oxshell                    # runs ~/.config/oxshell/default/shell.lua
oxshell -c termshell       # ~/.config/oxshell/termshell/shell.lua
oxshell -p ./examples/hello
oxshell -c termshell msg panel toggle launcher   # IPC
oxshell -c termshell msg shell reload
oxshell -c termshell check                       # syntax-check every .lua file
oxshell list                                     # running instances
```

Editing any `.lua` file in the config directory hot-reloads the shell. A
change with a syntax error doesn't: the running shell stays up and shows the
error in a small panel (also shown when the config fails at startup).
`oxshell -c NAME check` syntax-checks a config without starting it.

## How it works

* **Immediate mode.** Each panel has a `draw(ui)` function. After any Lua
  callback runs (timer, process output, click, IPC, D-Bus event) every
  non-`lazy` panel is redrawn at the next frame callback. State is plain Lua
  tables — there is no binding/reactivity system to learn or pay for.
* **CPU rendering.** `tiny-skia` for shapes, `cosmic-text` for shaping and
  glyph rasterisation (with a per-frame cache of shaped lines), straight into
  `wl_shm` buffers. A 1920×26 bar redraw takes well under a millisecond.
* **One thread for UI.** calloop drives Wayland, timers, child processes,
  IPC and service events; helper threads only do blocking I/O.
* **Memory discipline.** Panels own their shm pools (hiding a panel frees its
  memory), large images are decoded on demand and not cached, glibc's dynamic
  mmap threshold is pinned so big temporary buffers go back to the kernel.

## What's included

| Quickshell                        | oxshell                                               |
|-----------------------------------|-------------------------------------------------------|
| `PanelWindow` / `WlrLayershell`   | `ox.panel{anchor, layer, exclusive, keyboard, margin}`|
| `FloatingWindow`                  | `ox.window{title, app_id, width, height}` (xdg_toplevel) |
| `PopupWindow`                     | `ox.popup{parent, rect, anchor, gravity, grab}` (xdg_popup) |
| `Variants { model: screens }`     | `screen = "all"` (follows hotplug)                     |
| `mask: Region {}`                 | `passthrough = true`; partial masks: `input = "areas"` |
| `Process` / `StdioCollector`      | `ox.run`, `ox.spawn{line=}`, `ox.exec`, `ox.sh`       |
| `SplitParser`                     | `ox.spawn(cmd, {line = fn})`                          |
| QtQuick Controls (`TextArea`, `ComboBox`, `CheckBox`, `SpinBox`, `TabBar`, `TableView`, `Dialog`, …) | `ox.textarea`, `ox.dropdown`, `ox.checkbox`, `ox.spinbox`, `ox.tabbar`, `ox.table`, `ox.dialog`, `ox.imageview`, `ox.dial`, `ox.tumbler`, `ox.menubar`, `ox.drawer`, … — [docs/widgets.md](docs/widgets.md) |
| `Timer`, `SystemClock`            | `ox.timer`, `ox.every`, `ox.time`                     |
| `IpcHandler` + `qs ipc call`      | `ox.ipc(target, {fn...})` + `oxshell msg`             |
| `FileView` / `JsonAdapter`        | `ox.read/write/watch`, `ox.store/save`, `ox.json`     |
| `NotificationServer`              | `ox.services.notifications()` → `ox.on("notification")` |
| `Mpris`                           | `ox.services.mpris()` → `ox.on("mpris")`              |
| `SystemTray` (+ menus)            | `ox.services.tray()` → `ox.on("tray")`, DBusMenu      |
| `WlSessionLock` + PAM             | `ox.lock{draw, key}`, `ox.authenticate`, `ox.unlock`  |
| `PolkitAgent`                     | `ox.services.polkit()` + `examples/polkit`            |
| `Greetd`                          | `ox.greetd`, `require("ox.greeter")`, `examples/greeter` |
| workspaces (per-compositor modules) | `ox.workspaces()` / `ox.workspace()` (ext-workspace-v1) + `ox.niri`, `ox.hyprland` |
| `ToplevelManager`                 | `ox.toplevels()`, `ox.toplevel(id, action)`           |
| `IdleMonitor` / `IdleInhibitor`   | `ox.idle(ms, {idle, resume})`, `panel:inhibit_idle()` |
| clipboard (`Quickshell.Io` + wl-clipboard) | `ox.clipboard.get/set/watch` (wlr-data-control) |
| `ScreencopyView`                  | `ox.screenshot(output, {scale, blur})`, live: `ox.mirror(output, {fps})` |
| `Pipewire`                        | `require("ox.audio")` (via pactl)                     |
| `IconImage`, `Image`              | `ui:image` (icon themes, PNG/JPEG/WebP/SVG, cover)    |
| `DesktopEntries`                  | `require("ox.apps")` (`list`, `launch`)               |
| `UPower`                          | `require("ox.upower")`                                |
| `PowerProfiles`                   | `require("ox.power_profiles")` (power-profiles-daemon) |
| `Bluetooth`, `Networking`         | `require("ox.bluetooth")`, `require("ox.network")` (state + actions) |
| power menu (systemctl / loginctl) | `require("ox.session")` (logind: suspend, reboot, lock requests…) |
| brightness (brightnessctl)        | `require("ox.backlight")` (sysfs + logind)            |
| wallpaper daemon (swww / hyprpaper) | `require("ox.wallpaper")` (transitions: fade, wipe, grow, slide) + `ox.theme_from_image` |
| clipboard history (cliphist)      | `require("ox.cliphist")` (wlr-data-control, persistent, pins) |
| notification centre (swaync / dunst history) | `require("ox.notifcenter")` (history, popups, DND, groups) |
| system monitor (btop / `/proc` scripts) | `require("ox.sysinfo")` (CPU, memory, load, net rates, disks, temperatures + history) |
| `SocketServer`                    | `ox.serve(path, {connect, line, close})`              |
| `Hyprland`/`I3` IPC               | `ox.socket`, `ox.send`, `ox.request` (+ Lua module)   |
| `Quickshell.Io` D-Bus bits        | `ox.dbus.call/get/get_all/watch` (session & system)   |
| `NumberAnimation`, `Behavior`     | `ox.animate(ms, fn(t), {ease})`, `ox.mix`, `ox.lerp`  |
| hot reload                        | built in (re-exec on change, never while locked)      |
| fractional scaling                | `wp_fractional_scale_v1` + `wp_viewporter`            |

Drawing covers rects, rounded rects, circles, linear gradients, drop
shadows, compositor-side background blur (`blur = true`), SVG-style vector
paths and arcs (`ui:path`, `ui:arc`), affine transforms (`ui:push_transform`:
rotate / scale / translate), rectangular and rounded clipping, images (icons,
PNG/JPEG/WebP/SVG, cover/contain, rounded corners, tint / grayscale /
brightness), text with bold/italic, alignment, line height and letter
spacing, word-wrapped rich text, Markdown and Pango-style markup.

Plus, beyond Quickshell's core:
- flex, grid and flow layout (`ox.row` / `ox.col` / `ox.grid` / `ox.flow`) and
  widgets (`ox.button`, `ox.slider`, `ox.toggle`, `ox.checkbox`, `ox.radio`,
  `ox.dropdown`, `ox.spinbox`, `ox.tabbar`, `ox.progress`, `ox.scroll`,
  `ox.list`, `ox.menu`, `ox.tooltip`, `ox.dialog`) with keyboard focus
  (`ox.focus`: Tab / Shift+Tab, Return, arrows)
- text fields and a wrapping multi-line text area with selection, clipboard and
  input-method support (`ox.textfield` / `ox.textarea` / `ox.textedit` /
  `ox.textedit_ime`)
- views and dialogs: `ox.table`, `ox.gridview`, `ox.tree`, `ox.flick` (2D
  scrolling with kinetic drag), `ox.stackview` / `ox.swipeview`,
  `ox.colorpicker`, `ox.filepicker` + xdg-desktop-portal file dialogs
  (`ox.portal.open_file` / `save_file`), `ox.chart` / `ox.sparkline`,
  `ox.richtext` / `ox.markdown`
- `require("ox.sysinfo")` (CPU, memory, network, disks, temperatures with
  history), `ox.palette` (dominant colours of an image), `ox.notify` /
  `ox.sound`, `ox.serve` (socket server), `ox.spring` / bezier easing
- compositor IPC modules for niri, Hyprland and sway / i3
- panel `opacity` (fades), compositor `blur`, drag handlers with pointer
  grabs, click counts, horizontal wheel, `key_up`, touch (first finger)
- reactive panels (`ox.state`) that redraw only when their data changes
- `ox.fetch` (HTTP via curl), `ox.watch` (inotify), `ox.pick_color`,
  `ox.mirror` (live output view), `ox.outputs_info`
- `require("ox.session")` power menu actions, `ox.backlight`, `ox.audio`,
  Bluetooth / Wi-Fi actions
- safety: broken configs never take the running shell down (hot reload
  checks syntax first, errors show on screen), `os.exit` can't leave a
  locked session behind, state files are written atomically
- tooling: `oxshell check`, `oxshell list`, `msg shell stats`,
  lua-language-server types, a nested test sandbox with a virtual pointer
  and fake input method, screenshot regression tests

Coming from Quickshell: [docs/porting.md](docs/porting.md) maps QML
concepts to oxshell. Full API: [docs/api.md](docs/api.md); editor completion via
lua-language-server annotations in [`types/ox.lua`](types/ox.lua). Tutorial: [docs/tutorial.md](docs/tutorial.md)
(bar → workspaces → volume slider → launcher, runnable steps in
[`examples/tutorial`](examples/tutorial)). Widget galleries:
`oxshell -p examples/widgets` and `oxshell -p examples/gallery`.

## Example: termshell

[`examples/termshell`](examples/termshell) is a complete port of a
terminal-styled niri shell: tmux-like bar (workspaces from niri's IPC
socket, focused-window prompt, cpu/mem gauges, volume, brightness, battery,
network, tray, clock), CRT backdrop with a fetch block, launcher with icons,
clipboard (cliphist), session menu, shell switcher, theme picker with live
preview, keybind cheatsheet parsed from `binds.kdl`, volume/brightness OSD,
crosshair overlay, notification popups and a tty-style lock screen.

```bash
ln -s "$PWD/examples/termshell" ~/.config/oxshell/termshell
oxshell -c termshell
examples/termshell/termshell-ox launcher       # CLI compatible with `termshell`
```

## Not (yet) included

Native PipeWire bindings (`ox.audio` drives `pactl`), window (toplevel) thumbnails (niri has no toplevel capture protocol), perspective (3D) transforms (affine `ui:push_transform` exists), blur on compositors without
ext-background-effect (niri has it: `blur = true`),
GPU rendering, Wi-Fi enterprise / VPN setup (use nmcli or nm-connection-editor).

## Troubleshooting

- **Nothing appears.** Run `oxshell -c NAME check` for syntax errors, then
  start it in a terminal: Lua errors are printed (and shown in a small error
  panel). `layer-shell` is required (niri, Hyprland, sway, river, labwc,
  KDE; not GNOME).
- **"already running".** Each config has one instance; talk to it with
  `oxshell -c NAME msg shell quit` (or `reload`).
- **Wrong or boxy font.** `ox.font("Family Name", size)` takes a fontconfig
  family name (`fc-list : family`); generic `"monospace"` / `"sans"` resolve
  through `fc-match`. Missing glyphs fall back automatically.
- **Blurry at fractional scale.** The compositor must offer
  `wp_fractional_scale_v1` + `wp_viewporter`; otherwise oxshell renders at
  the next integer scale.
- **A click/scroll does nothing.** Areas added later win per handler; areas
  outside the current `ui:clip` are inactive; popups grab input until
  dismissed.
- **Performance numbers.** `OXSHELL_STATS=1` prints commits / damaged bytes /
  `draw()` calls every 10 s; `ox.stats()` gives the same from Lua;
  `contrib/bench.sh PID` samples CPU and memory.
- **Testing without touching your desktop.** `contrib/nested.sh` runs a
  nested niri with an isolated runtime dir, D-Bus session and HOME (see
  `examples/README.md`).

## Layout

```
src/main.rs        CLI, event loop, hot reload
src/app.rs         Wayland: layer-shell + session-lock surfaces, input, frame pacing, fractional scale
src/frame.rs       the `ui` object: recorded draw ops → frame diff / damage → tiny-skia rasteriser
src/text.rs        cosmic-text shaping + glyph cache
src/image.rs       PNG/JPEG/WebP/SVG decoding, freedesktop icon lookup
src/lua.rs         the `ox` API, processes, timers, sockets, panels
src/prelude.lua    Lua helpers: layout (hbox, row/col), widgets, text editing, events, store, animate…
src/ipc.rs         unix-socket IPC
src/pam.rs         PAM authentication
src/services/      D-Bus: notifications, mpris, tray (SNI + DBusMenu), generic ox.dbus
contrib/nested.sh  test sandbox: nested niri + isolated runtime dir / D-Bus / HOME
contrib/bench.sh   CPU + memory sampler for a running oxshell
```

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
Contributions are accepted under the same terms.
