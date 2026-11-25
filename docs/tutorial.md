# Tutorial: a bar with workspaces, clock, volume slider and launcher

Five small steps, each a complete config you can run. The full files live in
[`examples/tutorial/`](../examples/tutorial); every snippet below is taken
from them.

```bash
cargo build --release
target/release/oxshell -p examples/tutorial/1-clock      # step 1 … 5-popup
```

Save any `.lua` file while it runs and oxshell hot-reloads.

Two ideas carry the whole tutorial:

1. **Immediate mode.** A panel's `draw(ui)` describes the whole panel from
   your Lua state every time. There is no widget tree to keep in sync: change
   a variable, and the next frame shows it.
2. **Any Lua callback redraws.** After a timer, process output, click, key or
   IPC call, panels are redrawn. Frames that come out identical are skipped,
   and changed frames only repaint the pixels that changed, so redrawing
   "too often" is cheap.

## 1. A clock

[`1-clock/shell.lua`](../examples/tutorial/1-clock/shell.lua):

```lua
ox.font("monospace", 12)

ox.panel{
  namespace = "tutorial-bar", anchor = "top left right", height = 28, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#1a1b26")
    ox.row(ui, {
      { grow = 1 },                                         -- push the clock to the right
      { text = ox.time("%a %d %b  %H:%M:%S"), color = "#c0caf5" },
    }, { x = 0, y = 0, w = ui.w, h = ui.h, padding = { x = 8 } })
  end,
}

ox.every(1000, function() end)
```

- `anchor = "top left right"` + `height` makes a full-width bar;
  `exclusive = true` reserves its space so windows don't cover it.
- `ox.row` lays items out left to right. `{ grow = 1 }` is an empty item
  that takes all the leftover width, so everything after it is pushed to the
  right edge. `{ text = ... }` items are measured and drawn vertically
  centred. `padding = { x = 8 }` pads the left/right ends only.
- The empty `ox.every` callback exists only to cause a redraw every second.

## 2. Workspaces

[`2-workspaces/shell.lua`](../examples/tutorial/2-workspaces/shell.lua) adds
niri workspaces as buttons. `require("ox.niri")` keeps `niri.workspaces` up
to date from niri's event stream (and redraws when it changes):

```lua
local niri = require("ox.niri")

local function workspaces(ui)
  local items = {}
  for _, ws in ipairs(niri.on_output(ui.output)) do
    local name = ws.name or tostring(ws.idx)
    items[#items + 1] = { w = 26, draw = function(ui, x, y, w, h)
      ox.button(ui, x, y + 4, w, h - 8, {
        label = name, radius = 4,
        bg = ws.is_active and "#7aa2f7" or "#24283b",
        color = ws.is_active and "#1a1b26" or "#c0caf5",
        on_click = function() niri.focus_workspace(ws.idx) end,
      })
    end }
  end
  return items
end
```

A row item with a `draw` function gets its box (`x, y, w, h`) from the
layout. The bar puts a row inside the row:

```lua
  screen = "all",          -- one bar per output; ui.output says which
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#1a1b26")
    local ws = workspaces(ui)
    ox.row(ui, {
      -- a row inside a row: fixed width = 26 per button + 4 px gaps
      { w = math.max(0, #ws * 30 - 4), draw = function(ui, x, y, w, h)
        ox.row(ui, ws, { x = x, y = y, h = h, spacing = 4 })
      end },
      { grow = 1 },
      { text = ox.time("%a %d %b  %H:%M:%S"), color = "#c0caf5" },
    }, { x = 0, y = 0, w = ui.w, h = ui.h, padding = { x = 8 } })
  end,
```

`ox.button` draws the background (hover and pressed colours come from
`ox.theme` unless you pass `hover` / `pressed`) and registers the click area.

## 3. Volume slider

[`3-volume/shell.lua`](../examples/tutorial/3-volume/shell.lua) reads the
volume with `wpctl` and sets it with a slider. State lives in a plain table:

```lua
local vol = { level = 0, muted = false }
local function read_volume()
  ox.run({ "wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@" }, function(out)
    local v = out:match("([%d%.]+)")
    if v then vol.level = tonumber(v) end
    vol.muted = out:find("MUTED") ~= nil
  end)
end
-- don't spawn one wpctl per pixel while dragging: send the last value at most every 50 ms
local set_volume = ox.debounce(50, function(v)
  ox.exec({ "wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", string.format("%.2f", v) })
end)
read_volume()
ox.every(5000, read_volume)
```

`ox.run` is asynchronous: the callback runs when `wpctl` exits, and since it
is a Lua callback the bar redraws with the new value. The slider:

```lua
local function volume_items()
  return {
    { text = vol.muted and "mute" or string.format("vol %3d%%", math.floor(vol.level * 100 + 0.5)),
      color = vol.muted and "#565f89" or "#c0caf5" },
    { w = 100, draw = function(ui, x, y, w, h)
      ox.slider(ui, x, y + 9, w, h - 18, vol.level, { max = 1, accent = "#7aa2f7", track = "#3b4261",
        knob = "#c0caf5", on_change = function(v) vol.level = v; set_volume(v) end })
    end },
  }
end
```

Widgets don't own state: `ox.slider` draws `vol.level` and calls
`on_change` while you drag (press, then move — the slider keeps the pointer
until release) or scroll the wheel over it. Updating `vol.level` right away
makes the knob follow the pointer without waiting for `wpctl`.

The items are appended to the bar's row after the `{ grow = 1 }` spacer.

## 4. Launcher

[`4-launcher/shell.lua`](../examples/tutorial/4-launcher/shell.lua) adds a
centred panel with a search field and a scrolling list of desktop entries,
opened from a `λ` button or over IPC:

```bash
target/release/oxshell -p examples/tutorial/4-launcher msg launcher toggle
```

The panel takes the keyboard while visible (`keyboard = "exclusive"`) and
starts hidden:

```lua
launcher = ox.panel{
  namespace = "tutorial-launcher", anchor = "", width = 480, height = 360, layer = "overlay",
  keyboard = "exclusive", visible = false,
  key = function(name, text, mods)
    -- Up / Down / Page keys move the list selection (and scroll it into view)
    if (name == "Down" or name == "Up" or name == "Prior" or name == "Next")
       and ox.list_key(L.list, L.shown, name) then return end
    local r = ox.textedit(L.field, name, text, mods, { on_submit = accept, on_cancel = close,
                                                     on_change = refilter })
    if r == "edit" then L.list.sel, L.list.offset = 1, 0; refilter() end
  end,
```

`anchor = ""` centres a layer surface. `ox.textedit` implements the editing
keys (cursor movement, word jumps with Ctrl, Shift selection, Ctrl+A/C/X/V,
BackSpace/Delete) on a `{ text, cursor, sel }` table and reports what
happened; Return and Escape go to `on_submit` / `on_cancel`.

Drawing is a text field plus a list:

```lua
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 8, "#1a1b26")
    ui:rrect(0, 0, ui.w, ui.h, 8, "#7aa2f7", 1)
    ox.textfield(ui, 12, 12, ui.w - 24, 30, L.field, { placeholder = "search apps", accent = "#7aa2f7",
      bg = "#24283b", color = "#c0caf5" })
    ox.list(ui, 12, 52, ui.w - 24, ui.h - 64, L.shown, L.list, {
      row_h = 24, on_activate = function() accept() end,
      draw_row = function(ui, e, x, y, w, h, selected, hovered)
        if selected or hovered then ui:rect(x, y, w, h, selected and "#3b4261" or "#24283b") end
        if e.icon then ui:image(x + 4, y + 4, 16, 16, e.icon) end
        ox.textc(ui, x + 26, y, h, e.name, { color = "#c0caf5", maxw = w - 40 })
      end,
    })
  end,
```

`ox.list` is a virtualised list: it draws only the visible rows, scrolls with
the wheel and a draggable bar, keeps `L.list = { sel, offset }`, and reports
clicks through `on_activate`. `ox.list_key` (above) moves the selection and the
next draw scrolls it into view. Only the row drawing is yours (`draw_row`).

Opening resets the query and loads the desktop entries once
(`require("ox.apps").list()`):

```lua
local function toggle_launcher()
  if not launcher.visible then
    L.all = L.all or apps.list()
    L.field.text, L.field.cursor, L.field.sel, L.list.sel, L.list.offset = "", 0, nil, 1, 0
    refilter()
  end
  launcher:toggle()
end
ox.ipc("launcher", { toggle = toggle_launcher })
```

`ox.ipc` exposes Lua functions to `oxshell msg`, which is how you bind the
launcher to a compositor key, e.g. in niri:

```kdl
Mod+D { spawn "oxshell" "-p" "/path/to/examples/tutorial/4-launcher" "msg" "launcher" "toggle"; }
```

## 5. A popup

[`5-popup/shell.lua`](../examples/tutorial/5-popup/shell.lua) turns the
clock into a button that opens a calendar *popup*: a surface attached to
the bar, allowed to extend below it, closed by clicking anywhere else.

```lua
cal = ox.popup{
  parent = bar,
  rect = { x = 0, y = 3, w = 100, h = 22 }, anchor = "bottom right", gravity = "bottom left",
  offset = { 0, 6 }, width = 7 * 32 + 24, height = 7 * 28 + 52, visible = false,
  draw = function(ui)
    ...
    ui:area(0, 0, ui.w, ui.h, { wheel = function(dir) cal_month = cal_month + (dir == "down" and 1 or -1) end })
  end,
}
```

- `rect` is the part of the parent the popup hangs from (the clock button,
  in bar coordinates); `anchor` picks the point of that rect, `gravity` the
  direction the popup grows. The compositor flips or slides it to keep it
  on screen.
- Popups grab input by default: a click outside closes them (`visible`
  becomes false), which is exactly what a calendar or menu wants.
- The clock's position depends on the bar width, so the popup is
  re-anchored just before it opens:

```lua
function toggle_calendar()
  if not cal.visible then
    cal_month = 0
    cal:set{ rect = { x = clock_x - 6, y = 3, w = 100, h = 22 } }
  end
  cal:toggle()
end
```

`clock_x` is remembered by the bar's `draw`. For a regular, movable window
instead (settings dialogs and the like) use `ox.window{ title = ..., draw = ... }`
— see [`examples/windows`](../examples/windows).

## 6. A form

[`6-form/shell.lua`](../examples/tutorial/6-form/shell.lua) is a window with
the usual controls — text field, dropdown, checkbox, radio buttons, a text
area — and a Save button that stays disabled until the name is filled in.

```lua
local F = ox.focus()                 -- one per window
...
draw = function(ui)
  F:begin()                          -- controls register in drawing order
  ox.textfield(ui, x, y, w, h, form.name, { focus = F, id = "name" })
  ox.dropdown(ui, x, y, w, h, form.role, { parent = win, focus = F, id = "role", items = { ... } })
  ox.button(ui, x, y, w, h, { label = "Save", focus = F, disabled = form.name.text == "" })
  if form.confirm then ox.dialog(ui, dialog) end     -- modal: draw it last
end,
key = function(name, text, mods)
  if form.confirm then return ox.dialog_key(dialog, name, mods) end   -- the dialog owns the keys
  if keys(name, text, mods) then return end                           -- ox.shortcuts
  if F:key(name, mods) then return end                                -- Tab, Return, arrows
  if F:is("name") then ox.textedit(form.name, name, text, mods) end   -- typing
end,
```

- Controls don't own state: you hold the values (`form.notify`, `form.role.value`)
  and pass them in every frame; `on_change` tells you what the user did.
- `ox.focus` gives Tab / Shift+Tab / Return for free; for text controls you
  forward the keys yourself to `ox.textedit` (undo with Ctrl+Z included).
- `disabled = true` dims a control, drops its input areas and skips it in the
  Tab order. `parent = win` lets the dropdown menu and tooltips be real popups.

## 7. A control centre

[`7-control/shell.lua`](../examples/tutorial/7-control/shell.lua) adds a drawer that slides in from the
right with live system charts, a memory gauge and the notification history:

```lua
local S = require("ox.sysinfo").start{ interval = 1000, history = 60 }   -- a module: data + events
local N = require("ox.notifcenter").start{}                              -- become the notification daemon

local cc = ox.drawer{ edge = "right", size = 320, draw = function(ui, x, y, w, h)
  ox.ring(ui, x + 60, y + 90, 40, S.mem.percent / 100, { label = true })
  ox.chart(ui, x + 120, y + 50, w - 136, 110, { { values = S.history.cpu, kind = "area" } }, { min = 0, max = 100 })
  for i, n in ipairs(N.history) do
    n._row = n._row or {}                                                -- per-row state
    ox.swipe_row(ui, x + 16, y + 214 + (i - 1) * 48, w - 32, 44, n._row,
      { actions = { { label = "Dismiss", on_click = function() N.dismiss(n.id) end } }, draw = … })
  end
end }
ox.button(ui, …, { label = "≡", on_click = function() cc:toggle() end })   -- in the bar
```

- Modules (`require("ox.…")`) own a piece of the system and keep their data up to date; `ox.on("notifcenter",
  fn)` tells you when something changed, so the bar can show the unread count.
- `ox.drawer` is a whole panel: it appears, slides in, closes on Escape or a click outside, and goes away
  again — the draw function only paints its content.
- Charts take plain arrays; `S.history.cpu` is one, refreshed every second.

## Where next

- [`docs/api.md`](api.md): everything on `ui` and `ox`.
- [`docs/widgets.md`](widgets.md): every widget on one page, with the state each one needs.
- [`docs/testing.md`](testing.md): the test layers (unit / property, nested compositor, screenshots, API drift) and how to write a widget test.
- [`examples/widgets`](../examples/widgets): every widget on one panel; [`examples/gallery`](../examples/gallery):
  charts, Markdown, views, drawing, colours and more in six tabs.
- [`examples/desktop`](../examples/desktop): a complete small desktop built from the modules.
- [`examples/termshell`](../examples/termshell): a complete shell (bar,
  launcher, notifications, tray, OSD, lock screen).
