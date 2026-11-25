# Porting a Quickshell config to oxshell

oxshell covers what Quickshell configs use day to day, with a different
model: **immediate mode** instead of a QML object tree. This page maps the
concepts; [api.md](api.md) is the reference and
[`examples/termshell`](../examples/termshell) is a complete port of a real
Quickshell shell.

## The model in one paragraph

QML keeps a tree of items with bindings that re-evaluate when properties
change. oxshell keeps *your* state in plain Lua tables, and each panel has one
`draw(ui)` function that describes the whole panel from that state. After any
Lua callback (timer, process output, click, key, IPC, D-Bus event) panels are
redrawn; frames that come out identical are skipped and changed frames only
repaint the changed pixels, so "redraw everything" is cheap. Where you want
finer control, `reactive = true` panels redraw only when the `ox.state` keys
they read change. There are no bindings to debug and no item lifetimes:
if it isn't drawn this frame, it doesn't exist.

## Concept map

| Quickshell / QML | oxshell |
|---|---|
| `ShellRoot`, `shell.qml` | `shell.lua` (`require("x")` loads `x.lua` next to it) |
| `PanelWindow { anchors.top: true … }` | `ox.panel{ anchor = "top left right", height = 30, exclusive = true }` |
| `WlrLayershell.layer / keyboardFocus` | `layer = "overlay"`, `keyboard = "exclusive" \| "ondemand"` |
| `Variants { model: Quickshell.screens }` | `screen = "all"` (one instance per output; `ui.output` says which) |
| `FloatingWindow` | `ox.window{ title, app_id, width, height }` |
| `PopupWindow` / `anchor.item` | `ox.popup{ parent = panel, rect = {...}, anchor, gravity }` |
| `mask: Region {}` | `passthrough = true` (or `input = "none"`) |
| `mask: Region { item: button }` (click-through except some items) | `input = "areas"` (+ `ui:input(x, y, w, h)`) |
| `Rectangle { radius; color; border }` | `ui:rrect(x, y, w, h, r, color[, stroke])` |
| `RadialGradient`, `ConicalGradient` | `{ "#a", "#b", type = "radial" \| "conical", center, radius, angle }` |
| `gradient: Gradient {}` | `ui:gradient(...)` or a gradient table as the colour |
| `Text { text; font; elide }` | `ui:text(x, y, s, { size, bold, italic, maxw, wrap })` |
| `Text { wrapMode: Text.Wrap }` with mixed styles | `ox.richtext(ui, x, y, w, spans, { align })` |
| `Text.textFormat: MarkdownText` | `ox.markdown(ui, x, y, w, text)` |
| `Text { horizontalAlignment; lineHeight; font.letterSpacing }` | `ui:text(x, y, s, { wrap = w, align = "center", line_height = 1.5, letter_spacing = 2 })` |
| `TextEdit { readOnly: true; selectByMouse: true }` | `ox.selectable(ui, x, y, w, h, st)` + `ox.selectable_key` |
| `Text.textFormat: RichText` | `ox.markup(ui, x, y, "<b>…</b>")`, `ox.spans` |
| `ColorOverlay`, `MultiEffect { colorization; saturation; brightness }`, `Desaturate` | `ui:image(…, { tint = "#fff", grayscale = true, brightness = 0.2 })` |
| `AnimatedImage` | `ox.animated(ui, x, y, w, h, "spinner.gif", st)` (GIF, WebP, APNG) |
| `Image` / `IconImage` | `ui:image(x, y, w, h, path_or_icon, { cover, radius })` |
| `anchors.fill / centerIn / left / right / margins` | `ox.place(parent, { fill, center, left, right, margin })` |
| `RowLayout` / `ColumnLayout` | `ox.row` / `ox.col` (`grow`, `spacing`, `padding`, `align`) |
| `GridLayout` / `Flow` | `ox.grid` (`cols`, `col_w`) / `ox.flow` (wraps) |
| `MouseArea { onClicked; onWheel; hoverEnabled }` | `ui:area(x, y, w, h, { click, wheel, drag, release })`, `ui:hover(...)` |
| `cursorShape: Qt.PointingHandCursor` | automatic over clickable areas, or `cursor = "text"` |
| `Flickable` (both axes, `contentWidth`) | `ox.flick(ui, x, y, w, h, content_w, content_h, st, draw)` |
| `Flickable` / `ScrollView` | `ox.scroll(ui, x, y, w, h, content_h, state, draw)` |
| `ListView` + `currentIndex` + key navigation | `ox.list(ui, x, y, w, h, items, st, o)` + `ox.list_key` |
| `Menu` / `MenuItem` / `MenuSeparator` | `ox.menu{ parent, items }` + `m:open(rect)` |
| `ToolTip` | `ox.tooltip(ui, x, y, w, h, text, { parent = panel })`, or `tooltip =` on `ox.hbox` items |
| `TextField` / `TextInput` | `ox.textfield` + `ox.textedit` (+ `ox.textedit_ime` for input methods) |
| `TextArea` | `ox.textarea` + `ox.textedit(…, { multiline = true })` |
| `ComboBox` | `ox.dropdown(ui, x, y, w, h, st, { parent, items })` |
| `CheckBox` / `RadioButton` | `ox.checkbox` / `ox.radio` |
| `FileDialog` / `FolderDialog` | `ox.portal.open_file{ filters, multiple, directory }` / `save_file` (xdg-desktop-portal), or the in-shell `ox.filepicker` |
| `FolderListModel` | `ox.ls(dir)` + `ox.stat`, or `ox.filepicker` |
| `ColorQuantizer { source; depth }` | `ox.palette(src, { count })` |
| `ColorDialog` | `ox.colorpicker(ui, x, y, w, h, st, { alpha, on_change })` (inline) |
| `StackView` (push / pop) | `ox.stackview{ initial }` + `S:push(name, data)` / `S:pop()` / `S:draw(ui, …, pages)` |
| `SwipeView` + `PageIndicator` | `ox.swipeview(ui, x, y, w, h, st, pages)` |
| QtCharts `PieSeries` | `ox.pie(ui, x, y, w, h, data, { donut })` |
| `CircularGauge`, circular `ProgressBar` | `ox.ring(ui, cx, cy, r, value, { label = true })` |
| Snackbar / transient messages | `ox.toast(text, { action })` + `ox.toasts(ui, x, y, w)` |
| `qsTr("…")` | `ox.tr("…", ...)` with `i18n/<lang>.lua` tables |
| `ComboBox { editable: true }` / completer | `ox.autocomplete(ui, x, y, w, h, st, { parent, items })` + `ox.autocomplete_key` |
| `Dial` | `ox.dial(ui, cx, cy, r, value, { min, max, step, on_change })` |
| `Tumbler` (time / date pickers) | `ox.tumbler(ui, x, y, w, h, items, st, { wrap })` |
| `DelayButton` | `ox.delaybutton(ui, x, y, w, h, st, { delay, on_activate })` |
| `GroupBox` / `Frame` | `ox.groupbox(ui, x, y, w, h, title)` → inner rect |
| `MenuBar` | `ox.menubar(ui, x, y, w, h, st, menus, { parent })` + `ox.menubar_key` |
| `SwipeDelegate` | `ox.swipe_row(ui, x, y, w, h, st, { draw, actions })` |
| `Drawer` | `ox.drawer{ edge = "right", size, draw }` + `d:open()` |
| `GridView` | `ox.gridview(ui, x, y, w, h, items, st, { cell_w, cell_h })` + `ox.gridview_key` |
| `TreeView` | `ox.tree(ui, x, y, w, h, roots, st, { on_activate })` + `ox.tree_key` |
| `TableView` | `ox.table` (+ `ox.table_sorted`) |
| `RangeSlider` | `ox.rangeslider` |
| `BusyIndicator` / `ProgressBar.indeterminate` | `ox.spinner` / `ox.progress(…, nil)` |
| `DropArea` (`onDropped`, `containsDrag`) | `ui:area(…, { drop = fn(data, mime), drop_mimes })`, `ui:drag()` |
| `Drag` / `Drag.active` (out of the shell) | `ox.drag({ ["text/uri-list"] = … }, fn(ok, action))` from a `drag` handler |
| `MouseArea { onPressAndHold }` | `ox.pressable(ui, x, y, w, h, st, { on_click, on_hold })` |
| `Shortcut` | `ox.shortcuts{ ["ctrl+q"] = fn }` |
| `SpringAnimation` / `SmoothedAnimation` | `ox.spring(st, key, target, { stiffness, damping })` |
| `Easing.BezierSpline` / custom curves | `ox.ease.bezier(x1, y1, x2, y2)` |
| `Behavior on x` | `ox.smooth(st, key, target, ms)` |
| `SpinBox` / `TabBar` | `ox.spinbox` / `ox.tabbar` |
| `Dialog` / `Popup { modal: true }` | `ox.dialog(ui, { title, text, buttons })` + `ox.dialog_key` |
| `Slider` (also `orientation: Vertical`), `Switch`, `Button`, `ProgressBar` | `ox.slider` (`vertical = true`), `ox.toggle`, `ox.button`, `ox.progress` |
| `layer.effect: DropShadow` | `ox.shadow(ui, ...)` before the box |
| background blur (Hyprland `layerrule = blur`) | `blur = true` on the panel (ext-background-effect, e.g. niri) |
| `Shape` / `ShapePath` / `PathSvg`, `Canvas` (paths) | `ui:path("M… L… A… Z", { fill, stroke, width, dash, cap, join })` |
| QtCharts `ChartView` (`LineSeries`, `AreaSeries`, `BarSeries`) | `ox.chart(ui, x, y, w, h, series, { labels, stacked })`, `ox.sparkline` |
| `PathAngleArc` / circular progress | `ui:arc(cx, cy, r, from_deg, to_deg, color, width)` |
| `rotation`, `scale`, `transform: [Rotation, Scale, Translate]`, `transformOrigin` | `ui:push_transform{ rotate, scale, translate, origin }` … `ui:pop_transform()` |
| `ClippingRectangle` | `ui:push_clip(x, y, w, h, radius)` … `ui:pop_clip()` (any content), `{radius}` on images |
| `opacity` on a window | `opacity = 0..1` on the panel, `p:set{ opacity = … }` |
| `NumberAnimation`, `Behavior on x` | `ox.animate(ms, fn(t), { ease })` updating your state |
| property bindings | read state in `draw`; for reactive panels use `ox.state{}` |
| `Connections { target: …; function onX() }` | `ox.on("event", fn)` |
| `Timer`, `SystemClock` | `ox.timer`, `ox.every`, `ox.time` |
| `Process` + `StdioCollector` / `SplitParser` | `ox.run(argv, fn(out, code))`, `ox.spawn(argv, { line, exit, stdin })` |
| `SocketServer` | `ox.serve(path, { connect, line = fn(conn, l), close })` + `ox.send(conn, s)` |
| `Socket` | `ox.socket(path, { line })`, `ox.send` |
| `FileView` + `JsonAdapter` | `ox.read/write/watch`, `ox.store(path, defaults)` + `ox.save` |
| `IpcHandler` + `qs ipc call` | `ox.ipc(target, { fn… })` + `oxshell msg target fn args` |
| `PersistentProperties` | `ox.store` (survives restarts and hot reloads) |
| `Quickshell.Services.Notifications` | `ox.services.notifications()` + `ox.on("notification")` |
| `Mpris` | `ox.services.mpris()` + `ox.on("mpris")`, `mpris_call/seek/set_position/set` |
| `SystemTray` (+ `QsMenuOpener`) | `ox.services.tray()`, `tray_menu`, `tray_menu_click` |
| `UPower` | `require("ox.upower")` |
| `PowerProfiles` | `require("ox.power_profiles")` (`active`, `profiles`, `set`, `cycle`, `hold`) |
| `Pipewire` | `require("ox.audio")` (through pactl) |
| `Bluetooth`, `Networking` | `require("ox.bluetooth")`, `require("ox.network")` (state + actions) |
| `Hyprland` / `I3` IPC | `require("ox.hyprland")`, `require("ox.sway")` (i3/sway), `require("ox.niri")`, or generic `ox.workspaces()` |
| `ToplevelManager` | `ox.toplevels()`, `ox.toplevel(id, action)` |
| `WlSessionLock` + `PamContext` | `ox.lock{ draw, key }`, `ox.authenticate`, `ox.unlock` |
| `Greetd` | `ox.greetd`, `require("ox.greeter")` |
| `PolkitAgent` | `ox.services.polkit()` + `examples/polkit` |
| `IdleMonitor` / `IdleInhibitor` | `ox.idle(ms, { idle, resume })`, `panel:inhibit_idle(true)` |
| `ScreencopyView` | `ox.screenshot(output, { scale, blur })` → `ui:image(key)`; live: `ox.mirror(output, { fps })` |
| `DesktopEntries` | `require("ox.apps").list()` / `.launch` |
| `Quickshell.execDetached` | `ox.exec(argv)` |
| `XMLHttpRequest` / `fetch` | `ox.fetch(url, opts, fn(res, err))` (curl underneath) |
| `Screen` properties | `ox.outputs_info()` |
| `Process.workingDirectory`, `environment` | `cwd`, `env` options of `ox.run` / `ox.spawn` / `ox.exec` |
| `notify-send` / sending notifications | `ox.notify(summary, body, { urgency, actions, on_action })` |
| QtMultimedia `SoundEffect` | `ox.sound("message-new-instant")` (sound theme or file) |
| `Qt.openUrlExternally` | `ox.exec({ "xdg-open", url })` |
| clipboard via `wl-copy` | `ox.clipboard.get/set/watch` (wlr-data-control) |
| hot reload | built in (any `.lua` change re-execs; never while locked) |

## A bar, side by side

Quickshell:

```qml
PanelWindow {
  anchors { top: true; left: true; right: true }
  implicitHeight: 30
  color: "#1a1b26"
  RowLayout {
    anchors.fill: parent; anchors.margins: 6
    Repeater {
      model: Hyprland.workspaces
      Rectangle {
        width: 24; height: 20; radius: 4
        color: modelData.focused ? "#7aa2f7" : "#24283b"
        Text { anchors.centerIn: parent; text: modelData.name }
        MouseArea { anchors.fill: parent; onClicked: modelData.activate() }
      }
    }
    Item { Layout.fillWidth: true }
    Text { text: Qt.formatTime(clock.date, "hh:mm"); color: "#c0caf5" }
  }
  SystemClock { id: clock; precision: SystemClock.Minutes }
}
```

oxshell (works on any compositor with ext-workspace):

```lua
local spaces = ox.workspaces()
ox.on("workspaces", function(l) spaces = l end)

ox.panel{
  anchor = "top left right", height = 30, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#1a1b26")
    local items = {}
    for _, ws in ipairs(spaces) do
      items[#items + 1] = { w = 24, draw = function(ui, x, y, w, h)
        ox.button(ui, x, y + 5, w, h - 10, { label = ws.name, radius = 4,
          bg = ws.active and "#7aa2f7" or "#24283b",
          on_click = function() ox.workspace(ws.id, "activate") end })
      end }
    end
    items[#items + 1] = { grow = 1 }
    items[#items + 1] = { text = ox.time("%H:%M"), color = "#c0caf5" }
    ox.row(ui, items, { w = ui.w, h = ui.h, padding = { x = 6 }, spacing = 4 })
  end,
}
ox.every(30000, function() end)  -- minute clock
```

## Habits that translate badly

- **Don't keep widget objects around.** Widgets are function calls; keep
  only data (numbers, strings, tables) between frames.
- **Don't fight the redraw.** Computing a little in `draw` is fine; a
  frame that doesn't change costs a Lua call and a list comparison.
- **Slow work goes async.** `ox.sh` blocks the shell; use `ox.run` /
  `ox.spawn` / `ox.dbus.*` with callbacks, then update state in the callback.
- **Hover needs no state.** `ui:hover(x, y, w, h)` is true while the pointer
  is inside; panels redraw on motion.
- **Units are logical pixels**, as in QML; fractional scaling is handled.

## What's still missing

GPU-only effects (shaders; background blur needs a compositor with ext-background-effect; 3D / perspective
transforms — affine ones exist), per-window thumbnails (needs a toplevel capture protocol niri doesn't offer),
and native PipeWire bindings (`ox.audio` uses `pactl`). QtQuick Controls are covered type by type (see the map
above); purely decorative containers (Pane, Page, ToolBar, Frame) are plain rects / `ox.groupbox` here. See
the README's "Not (yet) included".
