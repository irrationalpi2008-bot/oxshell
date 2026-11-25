# oxshell Lua API

Everything lives in the global `ox` table. Config entry point is `shell.lua`;
`require("x")` loads `x.lua` from the same directory. Coordinates are logical
pixels; colours are `"#rgb"`, `"#rrggbb"` or `"#rrggbbaa"` strings.

**Redraw rule:** after any Lua callback (timer, process line, click, key, IPC,
D-Bus/service event, async callback) every panel without `lazy = true` is
redrawn at its next frame callback. Lazy panels redraw only on
`panel:redraw()`, configure, input and scale changes.

**Editor support:** `types/ox.lua` has lua-language-server annotations for
the whole API (completion, signatures, type checks). Point your config's
`.luarc.json` at it: `{"runtime.version": "Lua 5.4", "workspace.library":
["/path/to/oxshell/types"]}` (the repo's own `.luarc.json` does this for the
examples).


**Contents**

- [Panels](#panels)
  - [Windows and popups](#windows-and-popups)
  - [Reactive panels and ox.state](#reactive-panels-and-oxstate)
- [The ui object (inside draw)](#the-ui-object-inside-draw)
- [Layout helpers (prelude)](#layout-helpers-prelude)
  - [Rich text and shadows](#rich-text-and-shadows)
  - [Flex layout](#flex-layout)
  - [Widgets](#widgets)
  - [Text input](#text-input)
- [Timers, processes, sockets](#timers-processes-sockets)
- [Files, JSON, time, misc](#files-json-time-misc)
- [Screenshots](#screenshots)
- [Clipboard](#clipboard)
- [Windows of other apps, idle](#windows-of-other-apps-idle)
- [Events](#events)
- [IPC](#ipc)
- [Services (start on demand)](#services-start-on-demand)
- [Generic D-Bus](#generic-d-bus)
- [Lock screen](#lock-screen)
- [greetd greeter](#greetd-greeter)
- [Built-in modules](#built-in-modules)

---

## Panels

```lua
local p = ox.panel{
  draw = function(ui) ... end,        -- required
  key = function(name, text, mods) end, -- keyboard input (needs keyboard ~= "none")
  ime = function(ev) end,             -- input-method events (see Text input)
  key_up = function(name, mods) end,  -- key releases (e.g. hold-to-show overlays)
  anchor = "top left right",          -- any of top bottom left right, or "all"; "" = centred
  width = 0, height = 30,             -- 0 along an anchored pair = stretch
  layer = "top",                      -- background | bottom | top | overlay
  exclusive = false,                  -- true = reserve own size, number = explicit zone, -1 = ignore others
  margin = 0 | { top=, right=, bottom=, left= },
  keyboard = "none",                  -- none | ondemand | exclusive
  screen = nil,                       -- nil = compositor's choice (focused), "all", or an output name
  namespace = "oxshell",
  passthrough = false,                -- empty input region (click-through)
  input = "all",                      -- "none" = passthrough; "areas": only this frame's input areas
                                      -- (and ui:input(x, y, w, h) rects) take the pointer, everything
                                      -- else clicks through (Quickshell `mask: Region { item: … }`)
  lazy = false,                       -- only redraw on panel:redraw(); single fresh buffer (wallpapers)
  reactive = false,                   -- redraw only when ox.state keys read by draw change (see below)
  opacity = 1,                        -- whole-panel opacity 0..1 (fades: ox.animate + p:set{opacity})
  blur = false,                       -- true or {{x, y, w, h}, ...}: compositor blurs what's behind
                                      -- (ext-background-effect; draw translucent colours to see it)
  visible = true,
}
p:show()  p:hide()  p:toggle() -> bool  p.visible  p.id
p:set{ ...same options... }   -- size/margin/exclusive change in place; others recreate the surface
p:redraw()
```

`key(name, text, mods)`: `name` is the xkb keysym name (`"Return"`, `"Escape"`,
`"BackSpace"`, `"Down"`, `"a"`, `"Next"` = PageDown, `"Prior"` = PageUp…),
`text` the UTF-8 it produces (nil for control keys), `mods = {ctrl, alt, shift, super}`.
Key repeat is handled for you.

### Windows and popups

```lua
local win = ox.window{
  title = "Settings", app_id = "my.settings",   -- for the compositor's window rules
  width = 480, height = 320, min_width =, min_height =,
  draw = function(ui) end, key = function(name, text, mods) end,
  close = function() win:hide() end,          -- compositor asked to close (default: hide)
  visible = true,
}

local menu = ox.popup{
  parent = bar,                                -- a panel, window or popup
  rect = { x = 4, y = 0, w = 80, h = 26 },     -- area of the parent to attach to (e.g. a button)
  anchor = "bottom left",                     -- point of `rect` to attach to
  gravity = "bottom right",                   -- direction the popup extends from there
  offset = { 0, 4 }, width = 200, height = 150,
  grab = true,                                 -- take input; a click elsewhere dismisses it
  draw = function(ui) end, key = ..., close = function() end,   -- close: dismissed
  visible = false,
}
menu:show() / menu:hide() / menu:toggle()
```

Windows are ordinary `xdg_toplevel`s: the compositor tiles, decorates and
sizes them (`ui.w`/`ui.h` follow its configure). Popups are `xdg_popup`s:
they can extend outside the parent surface, the compositor flips/slides them
to stay on screen, and with `grab` they receive keyboard input and are
dismissed on an outside click (then `close` runs and `visible` becomes
false). A popup is attached to the instance of its parent that was clicked
last (bars on several outputs). Changing a popup's options with `p:set{}`
moves/resizes it in place (xdg_popup.reposition). Windows take
`win:set{ title = … }` in place and `win:maximize(on)`, `win:fullscreen(on)`,
`win:minimize()` requests. Both use the same `draw` / `ui` / damage machinery
as panels.
See `examples/windows`.

### Reactive panels and `ox.state`

```lua
local S = ox.state{ cpu = 0, title = "" }   -- tracked table
local bar = ox.panel{ reactive = true, draw = function(ui) ... S.cpu ... end }
S.cpu = 42        -- redraws `bar` only if its last draw read S.cpu and the value changed
bar:redraw()      -- explicit redraw for data that isn't in a state table (e.g. a clock)
ox.raw(S)         -- the plain table behind S (for ox.json.encode etc.)
```

Normal panels redraw after every Lua callback (cheap thanks to frame skipping
and damage tracking, but `draw` still runs). A `reactive` panel skips that:
it redraws when a top-level key it read during its last draw gets a different
value, on input that hits it (click, wheel, drag, keys), on configure /
scale changes, and on `panel:redraw()`. Nested tables are not tracked: assign
a new table (`S.list = new`) or call `redraw()`. Assigning a table always
counts as a change.

## The `ui` object (inside `draw`)

| call | does |
|------|------|
| `ui.w`, `ui.h`, `ui.scale`, `ui.output` | panel size, scale (may be fractional), output name |
| `ui.mx`, `ui.my` | pointer position or nil |
| `ui.down` | left button held (pressed on this panel) |
| `ui:ime_cursor(x, y, w, h)` | text cursor position for the input method's candidate window |
| `ui:rect(x, y, w, h, color)` | filled rectangle |
| `ui:rrect(x, y, w, h, radius, color, stroke?)` | rounded rectangle (filled, or stroked with width); `color` may be a gradient |
| `ui:gradient(x, y, w, h, gradient, radius?)` | gradient-filled (rounded) rectangle |
| `ui:circle(cx, cy, r, color, stroke?)` | circle (`color` may be a gradient) |
| `ui:polyline({x1, y1, x2, y2, ...}, color, width?)` | stroked open path with round caps (e.g. a checkmark) |
| `ui:path(d, {fill, stroke, width, cap, join, dash, dash_offset, even_odd, x, y, scale})` | vector path (QML `Shape` / `Canvas`): `d` is SVG path data — `"M10 10 L50 10 A20 20 0 0 1 90 10 Z"` — or a table `{"M", 10, 10, "L", 50, 10, ...}`; all of M L H V C S Q T A Z, absolute and relative. `fill` / `stroke` take a colour or gradient; `cap` `"butt"` (default) / `"round"` / `"square"`, `join` `"miter"` / `"round"` / `"bevel"`, `dash = {on, off, …}` (px); `x`, `y`, `scale` place a path drawn in its own units (icons) |
| `ui:arc(cx, cy, r, from, to, color, width?, {cap, dash})` | circular arc, degrees, 0 = 3 o'clock, clockwise (−90 = 12 o'clock). With `width`: a stroked arc with round caps (progress rings); without: a filled pie wedge |
| `ui:text(x, y, s, opts) -> w` | text at top-left `x,y`; returns width |
| `ui:measure(s, opts) -> w, h` | size without drawing |
| `ui:image(x, y, w, h, src, {cover, opacity, cache}) -> ok` | icon name, file path, `file://` URL, or `ox.argb` key; SVG/PNG/JPEG/WebP. Default fit is *contain*; `cover = true` crops to fill; `radius = r` rounds the corners (r = w/2: circle avatar). Effects (QML `ColorOverlay` / `MultiEffect`): `tint = "#rrggbb[aa]"` recolours the image's shape (symbolic icons in the theme colour), `grayscale = true | 0..1`, `brightness = -1..1`; recoloured copies are cached per source. Cover images are not cached (use them in `lazy` panels); `cache = true` keeps one, e.g. for a lock screen wallpaper |
| `ui:push_transform{translate = {dx, dy}, rotate = deg, scale = s \| {sx, sy}, origin = {ox, oy}}` / `ui:pop_transform()` | affine transforms for everything drawn in between (QML `rotation`, `scale`, `transform`), nesting; rotation / scale happen around `origin`. Shapes and paths stay vector-exact; text and images go through a small layer (text is rasterised at the final scale). Areas, `ui:hover` and `ui:push_clip` use the transformed rect's bounding box (exact for translate / scale); handler coordinates stay in panel pixels |
| `ui:clip(x, y, w, h)` / `ui:clip()` | set / clear the clip rectangle (absolute; areas are clipped too) |
| `ui:push_clip(x, y, w, h, radius?)` / `ui:pop_clip()` | nested clipping: intersect with the current clip / restore the previous one. With a `radius`, everything up to the matching `pop_clip` is clipped to an anti-aliased rounded rect (Quickshell `ClippingRectangle`: rounded cards with scrolling content, circular avatars of anything); input areas use the rect |
| `ui:area(x, y, w, h, handlers)` | pointer handlers, see below |
| `ui:hover(x, y, w, h) -> bool` | pointer inside? (panels redraw on motion) |
| `ui:pointer() -> x, y` | pointer position in the panel, nil when it is elsewhere |

Text opts: `{ color, font, size, bold, italic, maxw (ellipsize), wrap (wrap width), align = "left" | "center" |
"right" | "justify" (lines inside the wrap width), line_height (multiple of the size, default 1.3), letter_spacing
(px) }` (QML `horizontalAlignment`, `lineHeight`, `font.letterSpacing`).

Everything — shapes, paths, text, images — is clipped by `ui:clip` / `ui:push_clip`.

Gradients: `{ "#from", "#via", "#to", angle = deg }` (evenly spaced) or
`{ stops = { {0, "#a"}, {0.3, "#b"}, {1, "#c"} }, angle = deg }`; angle 0 =
left → right, 90 = top → bottom, across the shape's box. `type = "radial"` (with `center = {fx, fy}` as fractions
of the box, default the middle, and `radius` as a fraction of half the longer side, default 1) and
`type = "conical"` (a sweep around `center` starting at `angle`, QML `ConicalGradient`) work everywhere a
gradient does: rects, circles, paths, arcs, also under transforms.
Buttons are `"left" | "right" | "middle" | "back" | "forward"`; wheel dirs `"up" | "down" | "left" | "right"`.
Areas added later win (per handler name: an area without `wheel` doesn't block
the wheel for areas below it). Parts of an area outside the current `ui:clip`
take no input.

Area handlers (x, y are panel-local logical coordinates; on touch screens
the first finger acts as the left button: tap = `click`, moving = `drag`):

| handler | fires |
|---|---|
| `click(button, x, y, count)` | on button press; `count` = 2 for a double click, 3 for triple (same button, < 400 ms, < 5 px apart) |
| `scroll(dx, dy, notched, x, y)` | raw scroll distance: pixels from touchpads (`notched` = false), notches from wheels; `ox.scroll` uses it for smooth touchpad scrolling |
| `wheel(dir, x, y)` | per wheel notch / 15 px of touchpad scroll; `dir` = `"up" \| "down" \| "left" \| "right"` |
| `drag(x, y)` | left press on the area, then every motion until release, even outside the area (pointer grab) |
| `release(x, y)` | end of a drag (x, y nil if the pointer left the surface) |
| `background(button, x, y)` | clicks that hit no `click` handler |

Areas with `click` or `drag` show a hand cursor; set `cursor = "text" |
"pointer" | "default" | "grab" | "move" | "crosshair" | "not-allowed" |
"ew-resize" | "ns-resize"` in the handler table to choose
(wp-cursor-shape-v1; compositors without it keep their default cursor).

## Layout helpers (prelude)

```lua
ox.hbox(ui, items, { x, y = 0, h = ui.h, align = "left"|"right"|"center", spacing = 0,
                     color, size, font }) -> x0, width
ox.hbox_width(ui, items, opts) -> width
ox.textc(ui, x, y, h, s, opts) -> w        -- vertically centred text
```

Items: a string, or
`{ text, color, bold, size, font, maxw, pad, bg, hover_bg, hover_color, on = {click=, wheel=} }`,
`{ gap = px }`, `{ image = src, size = px, on = ... }`,
`{ group = {items...}, spacing, pad, bg, on = ... }`,
`{ draw = function(ui, x, y, h) end, w = px }`. Falsy entries are skipped,
so `cond and item` works inline.

### Rich text and shadows

```lua
ox.spans(ui, x, y, { "plain ", { "bold", bold = true }, { " red", color = "#f00", italic = true, size = 14 } },
         { color, size, font, maxw }) -> w, h        -- one line, mixed styles, bottoms aligned
ox.markup(ui, x, y, "<b>bold</b> <i>it</i> <span color='#f00'>red</span>\nline 2",
          { color, size, link = "#7aa2f7", line_gap = 2 }) -> w, h
ox.parse_markup(s) -> lines of spans                 -- for your own layout
ox.shadow(ui, x, y, w, h, radius, { size = 8, alpha = 0.35, color = "#000000", dx = 0, dy = 2 })
```

Markup understands `<b> <strong> <i> <em> <u> <a> <br>`, `<span color|foreground
weight="bold" style="italic" size=pango-units>` and the XML entities — what
notification bodies use. `ox.shadow` stacks translucent rounded rects; draw
it before the box it belongs to. See `examples/render`.

### Flex layout

```lua
ox.row(ui, items, { x, y, w, h, spacing = 0, padding = 0 | {x=, y=}, align = "start", cross = "stretch" }) -> w, h
ox.col(ui, items, opts) -> w, h            -- same, vertical
ox.layout(sizes, grows, avail, { spacing, padding, align, n }) -> pos[], size[], total   -- pure math
ox.grid(ui, items, { x, y, w, cols = 2, col_w = {px, ...}, row_h, spacing, hspacing, vspacing, padding }) -> w, h
ox.flow(ui, items, { x, y, w, spacing = 4, row_spacing }) -> w, h      -- wraps like QML Flow
```

Items: `{ w =, h =, grow = weight, cross =, draw = function(ui, x, y, w, h) end }` or
`{ text = s, color =, size =, font =, bold = }` (measured, drawn vertically centred).
Leftover main-axis space goes to `grow` items by weight; when nothing grows,
`align` = `"start" | "center" | "end" | "between"` positions the items.
`cross` = `"stretch" | "start" | "center" | "end"` (per item or for all).
Without `w`/`h` the natural size is used. Falsy items are skipped.

### Widgets

One-page overview of every widget and the state each needs: [widgets.md](widgets.md). The
reference below covers buttons, sliders (range, vertical), toggle, checkbox, radio, dropdown, spinbox,
tabbar, dialog, progress / spinner, list, table, scroll, menu, tooltip, calendar, shortcuts, themes,
animation helpers and the layout helpers.

Colours default to `ox.theme` (`fg bg hover pressed accent track knob radius`);
override fields globally or pass them per call. `ox.theme_apply("tokyonight")` copies a preset (`default`, `tokyonight`, `gruvbox`, `nord`,
`catppuccin`, `light`; add your own to `ox.themes`) into `ox.theme`.
A button given its own `bg`
(as `#rrggbb`) but no `hover`/`pressed` gets lightened variants of it.

```lua
ox.button(ui, x, y, w, h, { label, icon, icon_size, bg, hover, pressed, color, radius,
                            size, font, bold, disabled, tooltip = "text", parent = panel,
                            on_click = fn(btn) }) -> hovered
ox.slider(ui, x, y, w, h, value, { min = 0, max = 1, step, accent, track, knob,
                                   on_change = fn(v) })   -- drag / click / wheel
                                   -- vertical = true: min at the bottom (volume OSD)
ox.rangeslider(ui, x, y, w, h, st, { min, max, step, minimum_gap, on_change = fn(lo, hi) })  -- st = { lo, hi }
ox.toggle(ui, x, y, w, h, on, { accent, track, knob, on_change = fn(new) })
ox.checkbox(ui, x, y, w, h, checked, { label, on_change = fn(new), focus, id })   -- checked may be "partial" (tristate dash)
ox.radio(ui, x, y, w, h, selected, { label, on_select = fn(), focus, id })
ox.dropdown(ui, x, y, w, h, st, { parent = panel, items = {"a", {label = "B", value = 2}},
            on_change = fn(value, i), placeholder, focus, id })   -- st = { value }
ox.progress(ui, x, y, w, h, value01 | nil, { accent, track, radius, speed })  -- nil = indeterminate; label = true | text | fn(v)
ox.spinner(ui, x, y, size, { color, track, width, speed })              -- busy indicator (redraws itself)
ox.scroll(ui, x, y, w, h, content_h, state, function(ui, x, y_shifted) ... end,
          { step = 40, bar = true, bar_color, smooth = false | true | ms, redraw = fn })
                                          -- state.offset persists; smooth glides between wheel notches
                                          -- (`redraw` is for reactive panels; ox.list passes its options through)
ox.list(ui, x, y, w, h, items, st, { row_h = 24, label = fn(item), on_activate = fn(item, i),
        draw_row = fn(ui, item, x, y, w, h, selected, hovered), double_click })
ox.list_key(st, items, key_name, { on_activate, page }) -> handled
ox.tooltip(ui, x, y, w, h, text, { parent = panel, delay = 500, size, color, bg, border }) -> shown
```

`ox.list` is a virtualised list view (QML `ListView`): only visible rows are
drawn, `st = { sel, offset }` persists, a click selects and activates (with
`double_click = true` only a double click activates). Call `ox.list_key`
from the panel's `key` handler: Up/Down, Page_Up/Page_Down, Home/End move the
selection and the next draw scrolls it into view; Return activates.
`empty = "No results"` is drawn when the list has no items. Items `{ header = "Title" }` are section headers (dim, bold) and `{ disabled = true }` items are greyed-out: neither can be selected, clicked or activated, and keyboard moves jump over them.
With `on_reorder = fn(from, to)` rows can be dragged (and, passing the key `mods` and the same `on_reorder` to `ox.list_key`, moved with Alt+Up / Alt+Down) over each other; move the
item in your array in the callback (the selection follows, and the click that
ends a drag does not activate).

`ox.table(ui, x, y, w, h, rows, st, { columns = {{ title, key | get, w | grow, align, format }}, sort = { col, desc }, on_sort = fn(col), on_activate })`
(QML `TableView`) is a header with click-to-sort arrows over a virtualised `ox.list` of rows;
`ox.table_sorted(rows, key_or_fn, desc)` returns a stable sorted copy. You own the sorting:
`on_sort` tells you the column, you re-sort and pass the new `sort`. Keyboard: `ox.table_key(st, rows, name, { columns = n, on_sort, on_activate })` (Up/Down/Page/Home/End/Return like `ox.list_key`, Left/Right choose a header column in `st.col`, Space sorts by it). `resizable = true` lets the user drag the gap right of a header to set that column's width (kept in `st.colw`). See the Data tab of `examples/settings`.

`ox.menu{ parent = panel, items = {...} | fn() }` is a popup menu (QML
`Menu`): items are `"-"` (separator) or `{ label, on_click, checked, radio, icon, disabled,
shortcut, items = submenu }`. `m:open(rect)` / `m:toggle(rect)` show it under
`rect` (parent coordinates); `m:close()`, `m.visible`. It grows to fit its
labels, submenus open on hover (and close after 250 ms on another item), and
the keyboard works: Up/Down, Return/space, Right/Left into/out of submenus,
Escape. See `examples/windows`.

`ox.dropdown` (QML `ComboBox`; items may be `{label, value, disabled = true}`) is a button showing the current value that
opens an `ox.menu` below it with a checkmark on the selected item; `st.value`
holds the selection (a string item is its own value). While focused and
closed, Left/Right (or Up/Down) and the wheel step through the items.
`ox.spinbox(ui, x, y, w, h, value, { min, max, step, format, on_change })`
(QML `SpinBox`: − value +, wheel steps), `ox.tabbar(ui, x, y, w, h, tabs,
active, { on_select = fn(i, tab) })` (QML `TabBar`; returns the x range of
each tab; `closable = true` adds × buttons and middle-click closing via `on_close(i, tab)`, a tab `{label, closable = false}` opts out; `ox.tabbar_key(tabs, active, name, mods, {on_reorder, on_select, on_close})` adds Ctrl+Left/Right (move), Ctrl+W (close) and Ctrl+Page_Up/Down (select); `on_reorder = fn(from, to)` (with an `id`) lets tabs be dragged over each other — move the entry in `tabs` in the callback; remove the tab in `on_close` and keep `active` in range — the bar clamps it for drawing) and `ox.dialog(ui, { title, text, buttons = {{label, on_click,
primary}}, on_cancel, field = {text, cursor} })` (QML `Dialog`; with `field` it is a prompt — a text field under the message, read `d.field.text` in the button callbacks and forward key text as `ox.dialog_key(d, name, mods, text)`, `d.on_change = fn` redraws lazy / reactive panels after async pastes: modal box on a dimmed backdrop, draw it
last; forward keys with `ox.dialog_key(d, name, mods)`: Return = primary
button, Escape = cancel, Tab/Left/Right move) are built the same way.
`ox.calendar(ui, x, y, w, h, st, { week_start = 1, on_select = fn(y, m, d) })` is a month
grid for clock popups (`st = { year, month, sel }`, header arrows change the month,
today outlined; with `focus` you forward keys: `ox.calendar_key(st, name, { on_select })` from the key handler: arrows move by day / week, Page_Up / Page_Down by month, Home = today, Return selects); `ox.calendar_weeks(y, m)` is
the pure 6×7 day matrix behind it.

`ox.splitter(ui, x, y, w, h, st, { vertical, min = 40, handle = 6 })` (QML `SplitView`) draws a draggable divider
(`st.pos` = size of the first pane) and returns the two pane rects.

**Wrapped rich text and Markdown.** `ox.richtext(ui, x, y, w, spans, { align, line_gap, on_link })` lays out
spans with word wrapping (QML `Text { wrapMode: Text.Wrap }`): a span is a string or `{ text, bold, italic, color,
size, font, code, link = url, underline, strike }`, `"\n"` breaks, over-long words break between characters, links
are clickable (default `xdg-open`). It returns the height. `ox.markdown(ui, x, y, w, text, { size, color, mono,
on_link })` renders Markdown (`Text.MarkdownText`): ATX / setext headings, paragraphs, `-` / `1.` / `- [x]` lists
(nested by indentation), `>` quotes, fenced code, `---` rules, and inline `**bold**`, `*italic*`, `` `code` ``,
`~~strike~~`, `[links](url)`, `<url>`, backslash escapes. The parse is cached per text.
`ox.parse_markdown(text)` / `ox.parse_inline(text)` expose the block and span lists.

**Sounds.** `ox.sound("message-new-instant" | path, { volume = 0..1, theme })` plays an event sound
from the freedesktop sound theme (names fall back by dropping the last dash part) or a file, through
`pw-play` / `paplay` / `aplay` (QtMultimedia `SoundEffect`); `ox.sound_file(name)` only looks it up.

**Page navigation.** `local S = ox.stackview{ initial = "home", transition = "slide" | "fade" | "none", duration,
redraw }` is QML `StackView`: `S:push(name, data)`, `S:pop()`, `S:replace(name, data)`, `S:clear(name, data)`,
`S:current() -> name, data`, `S.depth`, `S.busy`; draw it with `S:draw(ui, x, y, w, h, pages)` where
`pages[name] = fn(ui, x, y, w, h, data, S)`. Push slides the new page in over the old one, pop slides it out.
`ox.swipeview(ui, x, y, w, h, st, { page_fn, … }, { indicator = true, threshold = 0.25, on_change })` is
`SwipeView` + `PageIndicator`: drag or flick between pages (rubber band at the ends), Shift+wheel / touchpad,
click a dot; `st.index`; `ox.swipeview_go(st, i)`, `ox.swipeview_key(st, name, n)`. Page areas win over the swipe,
so buttons on a page stay clickable.

**Drag and drop (Wayland).** Any area can be a drop target (QML `DropArea`): `ui:area(x, y, w, h, { drop =
fn(data, mime, x, y), drop_mimes = {"text/uri-list", …} })` — the first offered type in `drop_mimes` (default
`text/uri-list` and plain text) is accepted while the pointer is over that area, and `drop` gets the data
(`ox.uri_list_paths(data)` turns a file manager's `text/uri-list` into paths; data arrives as raw bytes, so
`image/png` drops work too). Only the first `ox.drag` per press starts a drag. `ui:drag() -> x, y, accepted, mimes`
is non-nil while something is dragged over the panel, for highlighting drop zones. To drag *out* of the shell
(QML `Drag`), call `ox.drag(data | { [mime] = data, … }, fn(ok, action))` from an area's `drag` handler: the
compositor takes over the pointer, other apps (or another oxshell panel) receive the data, and the callback
reports whether it was dropped ("copy" / "move") or cancelled.

**File dialogs.** `ox.portal.open_file({ title, multiple, directory, filters = {{"Images", {"*.png", "image/jpeg"}}},
folder, accept_label }, fn(paths, err))` and `ox.portal.save_file({ title, name, folder, filters }, fn(path, err))`
open the desktop's own file dialog through xdg-desktop-portal (what Qt's `FileDialog` uses on Wayland); `err` is
`"cancelled"` when the user cancels. Without a portal (greeters, lock screens) use the in-shell browser:
`ox.filepicker(ui, x, y, w, h, st, { filter = {"*.png"} | fn(name, is_dir), dirs_only, hidden, on_pick, on_select })`
with `st = { dir = "~" }` and keys through `ox.filepicker_key(st, name, mods, o)` (list keys, Return enters / picks,
BackSpace goes up, Ctrl+H shows hidden files). `ox.glob_match(glob, name)`; `ox.filepicker_refresh(st)` re-reads the
folder. Tested against `contrib/fake-portal.py` (run it inside the same `dbus-run-session` as the shell).

**Animated images.** `ox.animated(ui, x, y, w, h, src, st, { playing, speed, loop = true, redraw, …image opts })`
plays an animated GIF, WebP or APNG (QML `AnimatedImage`): it picks the frame for the elapsed time and schedules
the next redraw itself; `st.playing = false` pauses, `st.frame` is the current frame, `ox.animated_reset(st)`
restarts. Still images draw normally. Lower level: `ox.image_frames(src, px) -> {delay_ms, …}` and
`ui:image(…, { frame = n })`. Frames are decoded once at the drawn size (≤ 500 frames, 64 MB; a few animations
cached).

**Colours from images.** `ox.palette(src, { count = 6, size = 64 })` returns the dominant colours of an image file,
icon or in-memory image (`ox.screenshot` key) by median cut — `{"#rrggbb", …}, {weight, …}`, most common first,
transparent pixels ignored (Quickshell `ColorQuantizer`; wallpaper-based themes). `ox.luminance(hex)` and
`ox.contrast_color(bg, light, dark)` pick readable text for a colour.

`ox.theme_from_image(src, { dark = true, apply = false })` builds a whole `ox.theme` (bg, fg, accent, hover,
pressed, track, knob) from an image's palette — the most vivid colour becomes the accent, the dominant one tints
the background (wallpaper-based theming like matugen / Material You).

**Colour picker.** `ox.colorpicker(ui, x, y, w, h, st, { alpha, swatches = {"#hex", …}, on_change = fn(hex, st) })`
(QML `ColorDialog`, inline): saturation / value square, hue bar, optional alpha bar over a checkerboard, a preview
with the hex value and swatches. `st = { h, s, v, a }`; assign `st.color = "#rrggbb"` to load one. Helpers:
`ox.hsv_to_hex(h, s, v, a?)`, `ox.hex_to_hsv(hex) -> h, s, v, a`.

**Flickable.** `ox.flick(ui, x, y, w, h, content_w, content_h, st, draw(ui, cx, cy), { step, drag = true, kinetic =
true, bars = true, redraw })` scrolls content larger than the view in both directions (QML `Flickable`): the wheel
scrolls vertically, Shift+wheel or a horizontal wheel / touchpad sideways (with only horizontal overflow the plain
wheel scrolls sideways), dragging the background pans and a fast release keeps gliding, both scroll bars drag.
`st = { x, y }`; `ox.flick_to(st, x, y)`, `ox.flick_stop(st)`. Area `scroll` handlers get the modifier table as a
6th argument.

**Grid and tree views.** `ox.gridview(ui, x, y, w, h, items, st, { cell_w = 96, cell_h = 96, cols, spacing,
fill = true, draw_cell, on_activate, double_click, empty })` is a virtualised grid (QML `GridView`); the default
cell draws `item.image` (cover) or `item.icon` above `item.label`. `ox.gridview_key(st, items, name, { on_activate })`
moves by cell / row / page. `ox.tree(ui, x, y, w, h, roots, st, { on_activate, on_toggle, on_select, key, label,
icon, double_click })` (QML `TreeView`): nodes are `{ label, icon, children = {...} | fn(node), open = true }`, lazy
children are asked for once when first opened; `st.sel` is the selected node's key (`node.id` or its index path
`"1/2"`), `st.open[key]` the expansion. `ox.tree_key(st, name)`: Up/Down, Right opens / enters, Left closes / goes
to the parent, space toggles, Return activates. `ox.tree_rows(roots, st)` gives the visible rows for custom views.

**Press and hold.** `ox.pressable(ui, x, y, w, h, st, { on_click, on_hold, hold_ms = 500, slop = 8 })` is QML
`MouseArea` with `onClicked` + `onPressAndHold`: a quick press clicks on release (inside the area), a still press
of `hold_ms` holds instead, moving more than `slop` px cancels both. Returns `pressed, held` for visuals.

**Autocomplete.** `ox.autocomplete(ui, x, y, w, h, st, { parent = panel, items = {…} | fn(query), key, max = 8,
placeholder, on_select = fn(item, text), on_change })` is an editable combo box (QML `ComboBox { editable: true }`):
fuzzy-ranked suggestions with highlighted matches drop down in a non-grabbing popup while typing; forward keys
with `ox.autocomplete_key(st, name, text, mods, o)` (Up / Down choose, Return / Tab accept, Escape closes, Down
reopens). `st = { text, cursor }`.

**Selectable text.** `ox.selectable(ui, x, y, w, h, st, { size, color })` draws read-only, word-wrapped text
(`st = { text = "…" }`) that can be selected with the mouse (drag, double / triple click) and copied with
`ox.selectable_key(st, name, text, mods)` (Ctrl+A, Ctrl+C, Shift+arrows) — QML `TextEdit { readOnly: true;
selectByMouse: true }`. `ox.textarea` also takes `plain = true` (no frame) and `readonly = true` (no caret).

**Anchors.** `ox.place(parent, { left, right, top, bottom, hcenter, vcenter, center, fill, w, h, margin,
margins = {l, t, r, b} }) -> x, y, w, h` positions a rect the way QML `anchors` do (edge distances, both edges of a
pair stretch, centring with an optional offset); `parent` is `{x, y, w, h}` or four numbers. `ox.inset(rect, l, t,
r, b)` and `ox.split_rect(rect, "h" | "v", px | fraction)` cut rects up.

**Fuzzy matching.** `ox.fuzzy(query, items, { key = "name" | fn(item), limit })` ranks items fzf-style (word
starts, camelCase humps and consecutive runs score higher; smart case) and returns `{ item, score, positions, text }`
best first — an empty query keeps every item in order. `ox.fuzzy_spans(text, positions, { color, match_color })`
gives spans for `ox.richtext` / `ox.spans` with the matched letters highlighted; `ox.fuzzy_score(query, text)`
scores one string. About 3 ms per keystroke for 200 launcher entries.

**Drawers.** `local d = ox.drawer{ edge = "right" | "left" | "top" | "bottom", size = 360, draw = fn(ui, x, y, w,
h, d), modal = true, dim = 0.35, duration = 220, key, on_open, on_close }` is QML `Drawer` on layer-shell: a side
panel that slides in from a screen edge (`d:open()`, `d:close()`, `d:toggle()`, `d.is_open`, `d.t`). Modal drawers
dim the screen and close on a backdrop click or Escape; the panel only exists while open or animating.

**Pie, ring, toasts, small helpers.** `ox.pie(ui, x, y, w, h, data, { donut = 0.6, gap, start, legend, hover,
format, center })` draws a pie or donut (QtCharts `PieSeries`) with a legend and a hover tooltip, returning the
hovered slice. `ox.ring(ui, cx, cy, r, value | nil, { width, color, track, start = -225, sweep = 270, label })` is a
circular gauge / progress ring (nil = indeterminate). `ox.toast(text, { timeout = 3000, action = {"Undo", fn} })`
queues a snackbar message; `ox.toasts(ui, x, y, w, { align = "bottom" | "top" })` draws the live ones in any
panel (they expire and fade on their own); `ox.toast_dismiss(id)`. `ox.ago(t)` → "5 min ago" / "yesterday" /
"Mar 3" (notification times). `ox.tr("Battery %d%%", n)` translates through `<config>/i18n/<lang>.lua` (language
from `$LANG` / `$LC_MESSAGES`, or `ox.set_language`), falling back to the source text (QML `qsTr`).

**Springs and easing curves.** `ox.spring(st, key, target, { stiffness = 170, damping = 26, mass = 1, redraw })`
returns a value that moves toward `target` physically (QML `SpringAnimation`): it can overshoot and settle, and
changing the target mid-flight keeps the motion continuous. Like `ox.smooth` it schedules its own redraws while
moving. `ox.spring_velocity(st, key)`. `ox.ease.bezier(x1, y1, x2, y2)` builds a CSS-style cubic-bezier easing
(`Easing.BezierSpline`) for `ox.animate` / `ox.smooth`; presets `ox.ease.in_out`, `ox.ease.standard`,
`ox.ease.out_quint`.

**Charts.** `ox.chart(ui, x, y, w, h, data, o)` draws line, area and bar series (QtCharts-lite): `data` is a list
of numbers or of series `{ values, label, color, kind = "line" | "area" | "bar" }`. Options: `min` / `max` (auto with
"nice" ticks otherwise), `labels` (x axis, thinned to fit), `format = fn(v)`, `stacked` bars, `title`, `legend`,
`grid`, `axis`, `points`. `nil` values (pass `n`) leave gaps. With the pointer over the plot it draws a guide line and
a tooltip with every series' value at that index; it returns the plot rect and that index. `ox.sparkline(ui, x, y, w,
h, values, { fill = true })` is the axis-less version for bars. Helpers: `ox.nice_ticks(lo, hi, n)`,
`ox.alpha("#rrggbb", 0.3)`.

**Multi-select.** `ox.list` and `ox.table` take `multi = true`: click selects one row, Ctrl+click toggles, Shift+click
selects the range from the anchor (the click handler's 5th argument is the modifier table `{ctrl, shift, alt, super}`);
the set is `st.selected = { [index] = true }` (`st.anchor` = range start, `st.sel` = keyboard cursor).
`ox.list_key` / `ox.table_key` (pass `mods`) add Shift+Up/Down to extend, Ctrl+A to select all and Ctrl+Space to
toggle the cursor row. `ox.list_selected(st, rows)` returns the selected rows and their indices; the set is by
index, so call `ox.select_clear(st)` after re-sorting or replacing the rows. Ctrl/Shift clicks only select (they
don't fire `on_activate`).

**Menu mnemonics.** An `ox.menu` item label may contain `&`: `"&File"` shows *File* with the F underlined; Alt+F (or
just F while the menu is open) activates it — one match activates, several cycle the selection; `&&` is a literal
ampersand. Items without a mnemonic keep the first-letter type-ahead.

`ox.imageview(ui, x, y, w, h, src, st, { max_zoom = 16, no_upscale, empty = "No image" })` is a picture viewer
(QML `Flickable` + `Image`): `st.zoom` 1 fits the view, the wheel / touchpad zooms around the pointer, dragging pans,
double-click toggles fit and actual size. It returns the on-screen scale (or nil if the file can't be read);
`ox.imageview_key(st, name, mods)` handles `+` `-` `0` (fit) `1` (actual size) and arrows. `ox.image_size(src)` gives
the natural pixel size of a file, icon or in-memory image. Pictures are decoded to ~1024 px on the long side, so
very deep zooms of large photos look soft.

`ox.shortcuts{ ["ctrl+q"] = fn, F5 = fn }` returns a key handler for a panel's `key`
(QML `Shortcut`): exact modifiers, letters match either case, returning `false`
from a handler lets the key through; `ox.shortcut_label("ctrl+q")` -> "Ctrl+Q"
for menu items.

`ox.toggle` and `ox.tabbar` take `animate = true` (knob / underline glide over `animate_ms`,
default 140, through `ox.smooth`). It needs an `id` that is unique across panels (`scope = "panel"`
separates equal ids); without an `id` the widget is drawn without animation. `redraw = fn` for reactive panels.

Every control accepts `disabled = true` (QML `enabled: false`): drawn dimmed,
no input areas, skipped by `ox.focus`.
`ox.checkbox` / `ox.radio` make the whole box (label included) clickable and
register with `ox.focus` (Return / space toggle).

`ox.textarea(ui, x, y, w, h, st, { placeholder, pad, size, focus, id, ... })`
(QML `TextArea`) is a word-wrapped multi-line editor with `st = { text, cursor,
sel, offset }`. Keys go through `ox.textedit(st, name, text, mods, { multiline =
true })`: Return inserts a newline (Ctrl+Return = submit), Up/Down/Page keys
move by wrapped line (keeping the column), Home/End go to the line start/end.
Click, drag and double click (word) select, the wheel scrolls and the view
follows the cursor. IME works like in `ox.textfield`. `line_numbers = true` adds a gutter with the logical line numbers (shown on the first row of wrapped lines; `gutter_color`).

`ox.tooltip` shows `text` (may contain `\n`) once the pointer has rested on
the box for `delay` ms. With `parent` set to the panel being drawn it is a
non-grabbing popup below the box, so bar tooltips can extend past the bar;
without it it is drawn inside the panel next to the pointer (call it last).
`ox.hbox` items take `tooltip = "text"` (pass `tooltip_parent = panel` to
`ox.hbox`). `ui:pointer()` returns the pointer position in the panel, or nil.

Widgets are stateless: keep values in your own tables and update them in
`on_change`. `ox.scroll` and `ox.textfield` use `push_clip`/`pop_clip`, so
they nest inside each other and inside your own clips. See `examples/widgets`.

### Keyboard focus

```lua
local F = ox.focus()
F:set("field")                                   -- optional initial focus
ox.panel{ keyboard = "exclusive",
  key = function(name, text, mods)
    if F:key(name, mods) then return end         -- Tab/Shift+Tab, Return/space, arrows
    if F:is("field") then ox.textedit(field, name, text, mods) end
  end,
  draw = function(ui)
    F:begin()                                    -- every frame, before the widgets
    ox.button(ui, ..., { label = "OK", focus = F, on_click = ... })   -- id = label
    ox.slider(ui, ..., { focus = F, id = "vol", on_change = ... })   -- arrows adjust
    ox.toggle(ui, ..., { focus = F, id = "wifi", on_change = ... })
    ox.textfield(ui, ..., field, { focus = F, id = "field" })         -- focused when F:is
  end }
F:item(id, activate, adjust)  F:is(id)  F:ring(ui, id, x, y, w, h, r)   -- for your own widgets
```

Widgets register in drawing order; the focused one gets an accent ring.

### Text input

```lua
local field = { text = "", cursor = 0 }            -- cursor / sel are codepoint indices
ox.textfield(ui, x, y, w, h, field, { focused = true, placeholder, color, bg, border,
             accent, sel_color, size, font, pad = 6, on_click = fn(),
             secret = false, mask = "•" })              -- secret: passwords (shows bullets)
-- in the panel's key handler:
ox.textedit(field, name, text, mods, { on_submit = fn(text), on_cancel = fn(),
            on_change = fn(text), clipboard = { copy = fn(s), paste = fn(cb) } })
  -> "edit" | "move" | "submit" | "cancel" | nil
```

`ox.textedit` options `secret = true` (password fields: no copy / cut, no word jumps — pass it
next to `ox.textfield{secret}`; dialog prompts with `secret` do it for you), `readonly = true` (moves and copy work, edits are refused), `maxlength = n`
(codepoints; paste / IME are truncated) and `filter = "%d"` (a Lua character-class pattern tested per ASCII character, malformed patterns raise a clear error; or
`fn(text) -> text`, which also sees multibyte text; QML `validator` for digits-only fields) apply to typing, paste and IME alike;
pass the same table to `ox.textedit_ime`.

`ox.textedit` has undo / redo built in: Ctrl+Z, Ctrl+Shift+Z / Ctrl+Y (typing
runs and a paste are one step each; up to 100 steps kept in `field._undo`).

Input methods (fcitx5, ibus — text-input-v3): give the panel an `ime`
handler and pass its events to the field; `ox.textfield` shows the preedit
underlined and tells the IME where the cursor is (`ui:ime_cursor`):

```lua
ox.panel{ ..., keyboard = "exclusive",
  ime = function(ev) ox.textedit_ime(field, ev) end,   -- ev = {commit, preedit, preedit_cursor,
                                                       --       delete_before, delete_after}
  key = function(name, text, mods) ox.textedit(field, name, text, mods) end }
```

Keys: Left/Right (Ctrl = by word), Home/End, Shift + movement selects,
BackSpace/Delete (Ctrl = word), Ctrl+A, Ctrl+C/X/V (`ox.clipboard`, falling
back to `wl-copy` / `wl-paste`; paste is asynchronous and calls `on_change`), Return, Escape, printable text
replaces the selection. Click places the cursor, drag selects. The field
scrolls horizontally to keep the cursor visible (`field.scroll`). Helpers for
your own editors: `ox.te.len/sub/insert/range/selected/word_left/word_right`.
Surrounding text isn't sent to the IME yet (some IMEs use it for
reconversion).

## Timers, processes, sockets

```lua
local id = ox.timer(ms, fn)            -- once
local id = ox.every(ms, fn, now?)      -- repeating (now = fire immediately too)
ox.cancel(id)
ox.debounce(ms, fn) -> wrapped fn

ox.exec(argv, opts?)                   -- detached; argv = "shell string" or {"prog", "arg"...}
ox.run(argv, function(stdout, code) end, opts?)   -- collect output
-- opts (exec / run / spawn): { cwd = "~/dir", env = { NAME = "v", DROP_ME = false }, clear_env = false }
local id = ox.spawn(argv, { line = fn(l), exit = fn(code), stdin = false })  -- stream lines
ox.send(id, data) -> ok, n             -- with stdin = true: one non-blocking write; when ok is false,
                                       -- only the first n bytes went out: resend data:sub(n + 1) later
ox.close_stdin(id)                     -- EOF
ox.kill(id)
ox.sh(argv) -> stdout                  -- BLOCKING; only for tiny one-off reads
ox.fetch(url, { method, headers = {}, body, timeout = 15 }, function(res, err) end)
                                       -- HTTP via curl: res = {status, body, json} (text)
ox.download(url, path, function(ok, err) end, { timeout = 60, headers = {} })   -- binary-safe, atomic

local s = ox.socket(path, { line = fn(l), exit = fn() })   -- persistent unix socket
local srv = ox.serve(path, { connect = fn(conn), line = fn(conn, l), close = fn(conn) })
                                                -- unix socket server (Quickshell SocketServer): reply with
                                                -- ox.send(conn, s) -> ok, bytes (never blocks: a client that
                                                -- doesn't read gets a partial write; resend the rest),
                                                -- drop a client with ox.kill(conn), stop with ox.kill(srv)
                                                -- (removes the socket file; an existing non-socket file is
                                                -- refused, never deleted)
-- { i3 = true } reads i3/sway IPC frames instead: line("<type>\t<payload>"); send frames with ox.send (see ox.sway)
ox.send(s, data) -> ok
ox.request(path, data, function(reply, err) end)          -- connect, send, read to EOF
```

Spawned children lead their own process group (`ox.kill` and reload terminate whole pipelines) and get `PR_SET_PDEATHSIG`; `ox.exec` double-forks so launched apps are never the shell's zombies. Output is read as lossy UTF-8; argv may contain arbitrary bytes.

## Files, JSON, time, misc

```lua
ox.read(path) -> string|nil     ox.write(path, s) -> ok (creates dirs; atomic: temp file + rename)
ox.exists(path)  ox.ls(dir) -> {names}  ox.stat(path) -> {size, mtime, dir}|nil
ox.watch(path, fn(contents), ms=1000) -> id   -- fires now and on change (inotify;
                                               -- /proc, /sys poll every ms); ox.cancel(id)
ox.json.decode(s) -> value|nil  ox.json.encode(v) -> string   (JSON null -> nil)
local st = ox.store(path, defaults); st.k = v; ox.save(st)   -- persisted JSON table
ox.env(name)  ox.time(fmt?, epoch?)  ox.now() -> seconds (float)
ox.font(family?, size?)          -- defaults for text opts
ox.icon(name) -> path|nil        -- icon theme lookup
ox.argb(key, w, h, bytes)        -- register raw ARGB32 pixels as an image
ox.outputs() -> {names}  ox.config_dir  ox.pid
ox.outputs_info() -> {{name, description, make, model, x, y, width, height,   -- logical px
                       pixel_width, pixel_height, refresh, scale, physical_mm, transform}...}
ox.quit()  ox.reload()
ox.split(s, sep)  ox.trim(s)  ox.lines(s)  ox.pad(v, n)  ox.gauge(pct, cells)
ox.lerp(a, b, t)  ox.mix(c1, c2, t)
ox.animate(ms, fn(t), { ease = ox.ease.out_cubic, done = fn }) -> cancel()
ox.smooth(st, key, target, ms = 150, { ease, redraw }) -> current   -- QML `Behavior on`: eases toward target, drives its own redraws
   -- ox.ease.linear / out_cubic / in_out_cubic / out_back
ox.popup_margin{ x, w, screen_w, bar_h, bottom, gap } -> { anchor, margin }
```

`ox.stats() -> { frames, bytes_damaged, draws, rss_kb }`: render counters
since start (commits, bytes repainted and sent as damage, `draw()` calls;
updated on each commit) and current RSS. `OXSHELL_STATS=1` prints the same
counters to stderr every 10 s.

## Screenshots

```lua
ox.screenshot(output_name | nil, { scale = 0.25, blur = 0, key = "screen:<name>" },
              function(key, err) end)      -- then ui:image(x, y, w, h, key, {cover = true})
ox.forget_image(key)                       -- free it again
-- region = { x, y, w, h } (logical px within the output) captures just that part
ox.image_pixel(key, x, y) -> "#rrggbb", alpha  -- read a pixel of an in-memory image
ox.pick_color(output | nil, x, y, function(hex, err) end)   -- colour of one screen pixel
```

```lua
local m = ox.mirror(output | nil, { fps = 2, scale = 0.2, blur = 0 })   -- live view
ui:image(x, y, w, h, m.key, { cover = true })      ...      m.stop()
```

Captures an output with wlr-screencopy, downscales it (box filter), applies
the output's transform and an optional blur (3 × box ≈ gaussian, radius in
pixels after scaling), and keeps it in memory under `key`. Typical use: a
blurred desktop behind the lock screen — capture just before `ox.lock{}`,
draw it with `cover = true`, `ox.forget_image` after unlocking
(`examples/lockscreen` does exactly that). A 1080p
capture at `scale = 0.25` keeps ~0.5 MB; the full-size shm copy is freed
right away.

## Clipboard

```lua
ox.clipboard.get(function(text, mime_or_err) end, { primary = false, mime = nil })
ox.clipboard.set(text, { primary = false, mimes = { "text/plain;charset=utf-8", ... } })
ox.clipboard.watch()                       -- then:
ox.on("clipboard", function(e) end)        -- e = {primary, mimes} on every selection change
```

Uses wlr-data-control (niri, Hyprland, sway, labwc…): works without focus and
without spawning wl-copy / wl-paste; good enough for a clipboard history.
`get` picks the best text type unless `mime` is given; data set with `set`
is served by oxshell until something else takes the selection. Text fields
use it for Ctrl+C/X/V (falling back to wl-copy / wl-paste).

## Windows of other apps, idle

```lua
ox.toplevels() -> { {id, title, app_id, activated, maximized, minimized, fullscreen,
                     outputs = {names}, parent}... }
ox.on("toplevels", function(list) end)     -- after any change (first ox.toplevels() call enables it)
ox.toplevel(id, "activate" | "close" | "minimize" | "unminimize" | "maximize" | "unmaximize"
                | "fullscreen" | "unfullscreen")

local id = ox.idle(ms, { idle = function() end, resume = function() end })  -- user idle for ms
ox.idle_cancel(id)
panel:inhibit_idle(true | false)           -- no idling while this panel is visible
```

```lua
ox.workspaces() -> { {id, name, wid, coords, active, urgent, hidden, outputs}... }   -- sorted by coords
ox.on("workspaces", function(list) end)
ox.workspace(id, "activate" | "deactivate" | "remove")
```

Workspaces use ext-workspace-v1 (niri, sway ≥ 1.11, labwc, …): a workspace bar
that doesn't need a compositor-specific module (`examples/minimal` falls back
to it when neither niri nor Hyprland IPC is around).
Toplevels use wlr-foreign-toplevel-management (niri, Hyprland, sway, labwc…),
so a taskbar works the same on every such compositor. `ox.idle` uses
ext-idle-notify-v1 and respects inhibitors (video players, `inhibit_idle`).
`examples/taskbar` is a window list bar.

## Events

```lua
ox.on(name, fn)        ox.emit(name, ...)
```

Built-in event names: `notification`, `notification-close`, `mpris`, `tray`,
`tray-menu`, `locked`, `unlocked`, `lock-failed`. Your own names work too.

## IPC

```lua
ox.ipc("panel", { toggle = function(name) ... return "reply" end })
```

```bash
oxshell -c NAME msg panel toggle launcher   # args arrive as strings; return value is printed
oxshell -c NAME msg shell ping | reload | quit | stats | eval <lua>   # stats: JSON counters + RSS
```

Socket: `$XDG_RUNTIME_DIR/oxshell/NAME.sock` (one JSON array per connection).
A reply starting with `error:` makes `msg` exit 1.

## Services (start on demand)

```lua
ox.services.notifications() -> bus_name    -- org.freedesktop.Notifications
ox.on("notification", function(n) end)     -- n = {id, replaces, app, icon, summary, body,
                                           --      actions = {{key, text}}, urgency, timeout, desktop_entry, time,
                                           --      image, category, transient, resident, value, stack_tag}
-- n.stack_tag: x-canonical-private-synchronous / x-dunst-stack-tag — replace the
-- previous notification with the same tag (volume/brightness OSD notifications)
-- n.image: an image-path, or "notif:<id>" for raw image-data (avatars; ≤128 px,
-- freed by notification_closed) — draw with ui:image; n.value: progress hint 0..100
-- n.body may contain markup: draw it with ox.markup
-- sending (notify-send): works with any notification daemon, including this one
ox.notify(summary, body, { urgency = "critical", icon, timeout = ms, actions = {{"open", "Open"}},
          on_action = fn(key), on_close = fn(reason), replaces = id, category, image, sound }, fn(id, err))
ox.notify_close(id)
-- n.inline_reply / n.reply_placeholder: the sender accepts a typed answer (KDE's inline-reply, as Quickshell's
-- inlineReplySupported) — send it with ox.services.notification_reply(id, text) (emits NotificationReplied)
ox.services.notification_closed(id, reason)   -- 1 expired, 2 dismissed, 3 closed
ox.services.notification_action(id, key)

ox.services.mpris()
ox.on("mpris", function(players) end)  -- {bus, name, identity, status, playing, title, artist, album, art,
                                       --  position, length (s), rate, updated (unix s), track_id, can_seek,
                                       --  can_next, can_previous, shuffle, loop, volume}
ox.services.mpris_call(bus, "PlayPause" | "Next" | "Previous" | ...)
ox.services.mpris_seek(bus, seconds_delta)
ox.services.mpris_set_position(bus, track_id, seconds)
ox.services.mpris_set(bus, "Shuffle" | "LoopStatus" | "Volume", value)
-- players don't signal position changes: show position + (ox.now() - updated) * rate while playing

ox.services.tray() -> owns_watcher
ox.on("tray", function(items) end)     -- {key, service, path, id, title, status, icon, menu, item_is_menu}
ox.services.tray_activate(service, path, method?)  -- "Activate" | "SecondaryActivate" | "ContextMenu"
ox.services.tray_menu(key, service, menu)          -- -> ox.on("tray-menu", {key, service, menu, items})
ox.services.tray_menu_click(service, menu, id)
ox.services.polkit()                       -- become the session's polkit agent (system bus)
ox.on("polkit", function(req) end)         -- req = {id, action_id, message, icon, details, users}
ox.services.polkit_respond(id, user, password)  -- runs polkit-agent-helper-1 (PAM) for `user`
ox.on("polkit-message", fn{id, kind, text})  ox.on("polkit-done", fn{id, ok})   -- ok=false: retry or cancel
ox.services.polkit_cancel(id)              ox.on("polkit-cancel", fn{id})      -- requester gave up
ox.services.polkit_stop()                  -- unregister (also automatic on exit)
```

If another daemon owns a well-known name (e.g. a running notification
daemon), the service still starts and stays reachable at its unique name.

## Generic D-Bus

```lua
ox.dbus.get({ bus = "system", dest = "org.freedesktop.UPower",
              path = "/org/freedesktop/UPower/devices/DisplayDevice",
              iface = "org.freedesktop.UPower.Device", prop = "Percentage" },
            function(value, err) end)
ox.dbus.get_all({ bus, dest, path, iface }, function(props, err) end)
ox.dbus.call({ bus, dest, path, iface, method, sig = "su", args = { "x", 1 } },
             function(results, err) end)          -- results is a list
local w = ox.dbus.watch({ bus, rule = "type='signal',interface='...'" },
              function(msg) end)                  -- {sender, path, iface, member, args}
ox.dbus.unwatch(w)                                -- stop it (callbacks stop at once; the
                                                  -- watcher thread exits at the next matching
                                                  -- message, so prefer long-lived watches)
```

Signatures support basic types, `v` (inferred), arrays, `a{..}` dicts and
structs. `ox.dbus.typed("y", 2)` forces a variant's type where inference would guess
wrong (inside `v` / `a{sv}`). Results: variants unwrapped, dicts → tables, structs → lists.

## Lock screen

```lua
ox.lock{ draw = function(ui) end, key = function(name, text, mods) end }
ox.authenticate(password, function(ok, err) end [, pam_service])
ox.unlock()
ox.on("locked", fn)  ox.on("unlocked", fn)  ox.on("lock-failed", fn)
```

Uses `ext-session-lock-v1`; one surface per output (including hotplugged
ones). PAM service: `/etc/pam.d/oxshell` if present, else `swaylock`, else
`login`. Hot reload and quit are refused while locked, and `ox.unlock()` before the compositor confirms the lock is applied as soon as it does — oxshell never exits with the session locked on its own.

## greetd greeter

```lua
ox.greetd(request, function(reply, err) end)  -- raw greetd IPC ($GREETD_SOCK), connection kept open
local G = require("ox.greeter")               -- login flow on top of it:
G.cmd, G.env = { "niri-session" }, { "XDG_SESSION_TYPE=wayland" }  -- start automatically when authenticated
G.login(user)  G.answer(text)  G.start(cmd, env)  G.cancel()
-- G.state: idle | prompt | busy | authenticated | starting | started | error
-- G.prompt, G.secret, G.messages {kind, text}, G.error      events: ox.on("greeter", fn(G))
```

Requests are greetd's JSON (`{type = "create_session", username = ...}` etc.).
`examples/greeter` is a complete greeter; its header shows the greetd and
niri configuration to run it.

## Built-in modules

```lua
local niri = require("ox.niri")        -- niri.workspaces, niri.windows, niri.focused, niri.overview,
                                        -- niri.on_output(name), niri.title(), niri.app_id(),
                                        -- niri.action(...), niri.focus_workspace(idx), niri.request(tbl, fn)
                                        -- keyboard: niri.layouts {names}, niri.layout_idx (0-based), niri.layout(),
                                        -- niri.switch_layout("next" | "prev" | idx)
                                        -- events: ox.on("niri", fn(event_name, data))
local hypr = require("ox.hyprland")    -- hypr.available, hypr.workspaces, hypr.monitors, hypr.active,
                                        -- hypr.on_monitor(name), hypr.title(), hypr.class(),
                                        -- hypr.request("j/clients", fn), hypr.dispatch("workspace", "3")
                                        -- keyboard: hypr.layout, hypr.layout_keyboard, hypr.switch_layout("next")
                                        -- events: ox.on("hyprland", fn(event, data))
                                        -- (tested against a fake Hyprland IPC, not a real Hyprland)
local sway = require("ox.sway")        -- sway / i3 ($SWAYSOCK / $I3SOCK): sway.available, sway.workspaces,
                                        -- sway.outputs, sway.active_ws, sway.active, sway.mode, sway.title(),
                                        -- sway.class(), sway.on_monitor(name), sway.command("workspace number 2", fn),
                                        -- sway.focus_workspace(n); events: ox.on("sway", fn(event, data))
                                        -- (tested against contrib/fake-sway.py, not a real sway)
local up = require("ox.upower")        -- up.percent, up.state, up.time_to_empty, up.time_to_full, up.present
                                        -- events: ox.on("upower", fn(U))
local apps = require("ox.apps")        -- apps.list() -> entries; apps.launch(entry, {terminal = {"kitty"}})
local bt = require("ox.bluetooth")     -- bt.available, bt.powered, bt.adapter {path, name, address, powered, discovering},
                                        -- bt.devices {path, name, address, icon, paired, connected, trusted, battery},
                                        -- bt.connected(), bt.refresh()      events: ox.on("bluetooth", fn(B))
                                        -- bt.set_powered(on), bt.scan(on), bt.connect(dev), bt.disconnect(dev),
                                        -- bt.pair(dev), bt.trust(dev, on), bt.forget(dev)   (optional fn(err) last)
local audio = require("ox.audio")      -- audio.sink / audio.source {name, description, volume 0..1.5, muted},
                                        -- audio.sinks, audio.sources, audio.streams {index, app, name, icon, volume, muted, sink},
                                        -- audio.set_volume(v [, "sink"|"source"|name]), audio.change_volume(d), audio.set_muted(b),
                                        -- audio.toggle_muted(), audio.set_default(name), audio.set_stream_volume(i, v),
                                        -- audio.set_stream_muted(i, b), audio.move_stream(i, sink)   events: ox.on("audio", fn(A))
                                        -- audio.watch_streams = true keeps audio.streams live (off by default)
local bl = require("ox.backlight")     -- bl.available, bl.device, bl.percent, bl.set(pct), bl.change(d)
                                        -- (sysfs read, logind SetBrightness write)  events: ox.on("backlight", fn(B))
local sess = require("ox.session")     -- sess.suspend(), hibernate(), hybrid_sleep(), reboot(), poweroff(),
                                        -- logout(), lock(), can(fn(caps)) via logind (optional fn(err) last)
                                        -- events: ox.on("session-lock"), ("session-unlock"), ("prepare-sleep", fn(before))
local net = require("ox.network")      -- net.available, net.state ("connected"|"connecting"|"disconnected"|...),
                                        -- net.connectivity ("full"|"limited"|"portal"|"none"), net.wifi_enabled,
                                        -- net.primary {id, type = "wifi"|"ethernet"|"vpn"|..., device},
                                        -- net.wifi {ssid, strength, frequency}, net.refresh()
                                        -- net.set_wifi(on), net.scan(), net.access_points(fn(list)),
                                        -- net.connect_wifi(ssid, password|nil, fn(ok, out)) (nmcli, password via stdin),
                                        -- net.disconnect()
                                        -- events: ox.on("network", fn(N))
local pp = require("ox.power_profiles")  -- pp.available, pp.active, pp.profiles, pp.degraded, pp.holds,
                                        -- pp.set(name, fn(err)), pp.cycle(), pp.hold(profile, reason, fn(cookie)),
                                        -- pp.release(cookie)   events: ox.on("power-profiles", fn(P))
                                        -- (power-profiles-daemon; OXSHELL_PP_BUS=session for a fake one)
local H = require("ox.cliphist").start{ max = 100, file = "~/.local/state/oxshell/cliphist.json" }
                                        -- clipboard history: H.items {{text, time, pinned}}, H.copy(i), H.remove(i),
                                        -- H.pin(i, on), H.clear() (keeps pinned), H.search(q); password-manager
                                        -- copies are skipped   events: ox.on("cliphist", fn(H))
local N = require("ox.notifcenter").start{ max = 100, timeout = 5000, popups = 3 }
                                        -- notification centre: N.history, N.popups (expire; critical stay),
                                        -- N.dnd / N.set_dnd(true | "all"), N.unread, N.mark_read(), N.groups(),
                                        -- N.dismiss(id), N.dismiss_popup(id), N.invoke(id, key), N.reply(id, text), N.clear()
                                        -- (stack-tag / replaces updates in place)  events: ox.on("notifcenter", fn(N))
local W = require("ox.wallpaper")      -- W.set(path, { transition = "fade" | "wipe" | "grow" | "slide" | "none",
                                        --   duration = 700, fit = "cover" | "contain", bg, screen = "all" }),
                                        -- W.current, W.busy, W.state_file = "~/.local/state/…" + W.restore()
                                        -- (one lazy background-layer panel per screen)  events: ox.on("wallpaper", fn(path))
local S = require("ox.sysinfo").start{ interval = 2000, history = 60, disks = { "/", "~" } }
                                        -- S.cpu %, S.cores {%...}, S.mem {total, used, available, percent}, S.swap,
                                        -- S.load {1, 5, 15}, S.uptime, S.net {rx_rate, tx_rate, ifaces}, S.disks[path]
                                        -- {total, used, avail, percent}, S.temps {{name, label, value}}, S.cpu_temp,
                                        -- S.history {cpu, mem, rx, tx} (for ox.chart / ox.sparkline), S.human(bytes),
                                        -- S.rate(bps), S.sample(), S.stop()      events: ox.on("sysinfo", fn(S))
                                        -- (reads /proc and /sys; disk usage via ox.statvfs(path) -> {total, free, avail})
```

`ox.bluetooth` and `ox.network` watch BlueZ / NetworkManager over the system
bus (signals are debounced into a full re-read) and expose the common
actions. `OXSHELL_BLUEZ_BUS=session` / `OXSHELL_NM_BUS=session` point them
at fake services for testing.
