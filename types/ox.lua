---@meta
-- LuaLS / lua-language-server definitions for oxshell's `ox` API.
-- Editors pick this up through the `.luarc.json` next to your shell.lua:
--   { "workspace.library": ["/path/to/oxshell/types"], "runtime.version": "Lua 5.4" }
-- (docs/api.md is the reference; these annotations mirror it.)

---@alias ox.Color string                         "#rgb" | "#rrggbb" | "#rrggbbaa"
---@alias ox.Gradient { [integer]: ox.Color, stops?: { [1]: number, [2]: ox.Color }[], angle?: number }
---@alias ox.Paint ox.Color|ox.Gradient
--- Gradient tables also take type = "linear" (default) | "radial" | "conical", center = {fx, fy} (fractions
--- of the box) and radius (fraction of half the longer side) for radial ones.
---@alias ox.Button "left"|"right"|"middle"|"back"|"forward"|"other"
---@alias ox.Argv string|string[]

---@class ox.TextOpts
---@field color? ox.Color
---@field font? string
---@field size? number
---@field bold? boolean
---@field italic? boolean
---@field maxw? number   ellipsize to this width
---@field wrap? number   wrap at this width
---@field align? "left"|"center"|"right"|"justify"   lines inside the wrap width
---@field line_height? number   multiple of the font size (default 1.3)
---@field letter_spacing? number   px

---@class ox.ImageOpts
---@field cover? boolean   crop to fill instead of fit
---@field opacity? number
---@field cache? boolean   keep one cover image cached
---@field radius? number   rounded corners
---@field tint? string      recolour the shape (keeps alpha): symbolic icons
---@field frame? integer    frame n of an animated GIF / WebP / APNG (1-based, wraps)
---@field grayscale? boolean|number   true or 0..1
---@field brightness? number   -1..1

---@class ox.AreaHandlers
---@field click? fun(button: ox.Button, x: number, y: number, count: integer, mods: ox.Mods)   count 2 = double click; mods = Ctrl/Shift/Alt/Super held
---@field wheel? fun(dir: "up"|"down"|"left"|"right", x: number, y: number)
---@field scroll? fun(dx: number, dy: number, notched: boolean, x: number, y: number, mods: ox.Mods)   pixels (touchpad) or notches (wheel)
---@field drag? fun(x: number, y: number)            left press, then motion until release
---@field release? fun(x?: number, y?: number)
---@field background? fun(button: ox.Button, x: number, y: number)
---@field cursor? "pointer"|"text"|"default"|"grab"|"move"|"crosshair"|"not-allowed"|"ew-resize"|"ns-resize"
---@field drop? fun(data: string|nil, mime_or_err: string, x: number, y: number)   Wayland drop target
---@field drop_mimes? string[]   accepted types, in order of preference (default uri-list + text)

---@class ox.UI
---@field w number            panel width (logical px)
---@field h number
---@field scale number        output scale (may be fractional)
---@field output string       output name
---@field mx number|nil       pointer x, nil when outside
---@field my number|nil
---@field down boolean        left button held
local UI = {}
---@param x number @param y number @param w number @param h number @param c ox.Color
function UI:rect(x, y, w, h, c) end
---@param r number radius @param c ox.Paint @param stroke? number stroke width (default: fill)
function UI:rrect(x, y, w, h, r, c, stroke) end
---@param g ox.Gradient @param radius? number
function UI:gradient(x, y, w, h, g, radius) end
---@param c ox.Paint @param stroke? number
function UI:circle(cx, cy, r, c, stroke) end
---@param pts number[] x1, y1, x2, y2, ...
function UI:polyline(pts, c, width) end
--- Affine transform for everything drawn until pop_transform (nests). Rotation in degrees, clockwise;
--- rotate / scale around `origin`. Areas, hover and push_clip use the transformed bounding box.
---@param t {translate?: number[], rotate?: number, scale?: number|number[], origin?: number[]}
function UI:push_transform(t) end
function UI:pop_transform() end
---@class ox.PathOpts
---@field fill? ox.Paint
---@field stroke? ox.Paint
---@field width? number      stroke width (default 1)
---@field cap? "butt"|"round"|"square"
---@field join? "miter"|"round"|"bevel"
---@field dash? number[]     on / off lengths in px
---@field dash_offset? number
---@field even_odd? boolean  fill rule (default non-zero)
---@field x? number          translate the path
---@field y? number
---@field scale? number      draw a path made in other units (e.g. a 24-unit icon)
--- SVG path data (M L H V C S Q T A Z, absolute + relative), or a table of commands and numbers.
---@param d string|(string|number)[] @param o? ox.PathOpts
function UI:path(d, o) end
--- Circular arc in degrees (0 = 3 o'clock, clockwise; -90 = 12 o'clock). With `width`: stroked
--- (round caps unless `o.cap`); without: a filled pie wedge.
---@param c ox.Paint @param width? number @param o? {cap?: "butt"|"round"|"square", dash?: number[], dash_offset?: number}
function UI:arc(cx, cy, r, from, to, c, width, o) end
---@param s string @param o? ox.TextOpts @return number width
function UI:text(x, y, s, o) end
---@param s string @param o? ox.TextOpts @return number w, number h
function UI:measure(s, o) end
---@param src string icon name, path, file:// URL or image key @param o? ox.ImageOpts @return boolean drawn
function UI:image(x, y, w, h, src, o) end
--- Set (absolute) or clear the clip rectangle.
---@param x? number @param y? number @param w? number @param h? number
function UI:clip(x, y, w, h) end
--- Intersect the clip with a rectangle; undo with pop_clip. With `radius`, the contents until the matching
--- pop_clip are clipped to a rounded rect (ClippingRectangle).
function UI:push_clip(x, y, w, h, radius) end
function UI:pop_clip() end
---@param t ox.AreaHandlers
function UI:area(x, y, w, h, t) end
---@return boolean
function UI:hover(x, y, w, h) end
---@return number? x, number? y
function UI:pointer() end
--- Make a rect take pointer input on an input = "areas" panel even without an area.
function UI:input(x, y, w, h) end
--- While a Wayland drag is over this panel: position, whether the area under it accepts, offered types.
---@return number? x, number? y, boolean? accepted, string[]? mimes
function UI:drag() end
--- Text cursor position, for input-method candidate windows.
function UI:ime_cursor(x, y, w, h) end

---@class ox.ImeEvent
---@field commit? string
---@field preedit string          "" when there is none
---@field preedit_cursor? integer[]
---@field delete_before? integer  bytes
---@field delete_after? integer

---@class ox.Mods
---@field ctrl boolean
---@field alt boolean
---@field shift boolean
---@field super boolean

---@class ox.PanelOpts
---@field draw fun(ui: ox.UI)
---@field key? fun(name: string, text: string|nil, mods: ox.Mods)
---@field ime? fun(ev: ox.ImeEvent)
---@field key_up? fun(name: string, mods: ox.Mods)
---@field close? fun()              windows / popups: closed by the compositor
---@field anchor? string            "top left right", "all", "" (centred), …
---@field width? integer
---@field height? integer
---@field layer? "background"|"bottom"|"top"|"overlay"
---@field exclusive? boolean|integer
---@field margin? integer|{top?: integer, right?: integer, bottom?: integer, left?: integer}
---@field keyboard? "none"|"ondemand"|"exclusive"
---@field screen? string|"all"
---@field namespace? string
---@field passthrough? boolean
---@field input? "all"|"none"|"areas"   "areas": only input areas (+ ui:input rects) take the pointer
---@field lazy? boolean
---@field reactive? boolean
---@field opacity? number   0..1
---@field blur? boolean|{x: number, y: number, w: number, h: number}[]
---@field visible? boolean

---@class ox.WindowOpts: ox.PanelOpts
---@field title? string
---@field app_id? string
---@field min_width? integer
---@field min_height? integer

---@class ox.PopupOpts: ox.PanelOpts
---@field parent ox.Panel
---@field rect? {x: number, y: number, w: number, h: number}
---@field gravity? string
---@field offset? number[]
---@field grab? boolean

---@class ox.Panel
---@field visible boolean
---@field id integer
local Panel = {}
function Panel:show() end
function Panel:hide() end
---@return boolean visible
function Panel:toggle() end
---@param o ox.PanelOpts
function Panel:set(o) end
function Panel:redraw() end
---@param on? boolean
function Panel:inhibit_idle(on) end
--- windows only
---@param on? boolean
function Panel:maximize(on) end
---@param on? boolean
function Panel:fullscreen(on) end
function Panel:minimize() end

---@class ox.TextState
---@field text string
---@field cursor? integer   codepoint index
---@field sel? integer      selection anchor
---@field scroll? number
---@field preedit? string

---@class ox.Toplevel
---@field id integer
---@field title string
---@field app_id string
---@field activated boolean
---@field maximized boolean
---@field minimized boolean
---@field fullscreen boolean
---@field outputs string[]
---@field parent integer|nil

---@class ox.Workspace
---@field id integer
---@field name string
---@field wid string
---@field coords integer[]
---@field active boolean
---@field urgent boolean
---@field hidden boolean
---@field outputs string[]

---@class ox
ox = {}

-- ── surfaces ────────────────────────────────────────────────────────────────
---@param o ox.PanelOpts @return ox.Panel
function ox.panel(o) end
---@param o ox.WindowOpts @return ox.Panel
function ox.window(o) end
---@param o ox.PopupOpts @return ox.Panel
function ox.popup(o) end
---@param o {draw: fun(ui: ox.UI), key?: fun(name: string, text: string|nil, mods: ox.Mods), ime?: fun(ev: ox.ImeEvent)}
function ox.lock(o) end
function ox.unlock() end
---@param password string @param cb fun(ok: boolean, err: string|nil) @param service? string
function ox.authenticate(password, cb, service) end

-- ── state / events ──────────────────────────────────────────────────────────
---@generic T: table
---@param init? T @return T
function ox.state(init) end
---@param s table @return table
function ox.raw(s) end
---@param name string @param fn fun(...)
function ox.on(name, fn) end
---@param name string
function ox.emit(name, ...) end
---@param name string @param fns table<string, fun(...): any>
function ox.ipc(name, fns) end

-- ── timers / processes ──────────────────────────────────────────────────────
---@param ms integer @param fn fun() @return integer id
function ox.timer(ms, fn) end
---@param ms integer @param fn fun() @param now? boolean @return integer id
function ox.every(ms, fn, now) end
---@param id integer
function ox.cancel(id) end
---@param ms integer @param fn function @return function
function ox.debounce(ms, fn) end
---@alias ox.ProcOpts {cwd?: string, env?: table<string, string|false>, clear_env?: boolean}
---@param argv ox.Argv @param o? ox.ProcOpts
function ox.exec(argv, o) end
---@param argv ox.Argv @param cb fun(stdout: string, code: integer) @param o? ox.ProcOpts @return integer id
function ox.run(argv, cb, o) end
---@param argv ox.Argv @param o? {line?: fun(l: string), exit?: fun(code: integer), stdin?: boolean, cwd?: string, env?: table<string, string|false>, clear_env?: boolean} @return integer id
function ox.spawn(argv, o) end
---@param id integer
function ox.kill(id) end
---@param argv ox.Argv @return string stdout   BLOCKING
function ox.sh(argv) end
---@param url string @param o? {method?: string, headers?: table<string, string>, body?: string, timeout?: number, json?: boolean} @param cb fun(res: {status: integer, body: string, json: any}|nil, err: string|nil)
function ox.fetch(url, o, cb) end
---@param cb? fun(ok: boolean, err: string|nil) @param o? {timeout?: number, headers?: table<string, string>}
function ox.download(url, path, cb, o) end
---@param path string @param o? {line?: fun(l: string), exit?: fun()} @return integer id
function ox.socket(path, o) end
---@param id integer @param data string @return boolean ok, integer written
function ox.send(id, data) end
---@param id integer
function ox.close_stdin(id) end
---@param path string @param data string @param cb fun(reply: string|nil, err: string|nil)
function ox.request(path, data, cb) end

-- ── files / misc ────────────────────────────────────────────────────────────
---@return string|nil
function ox.read(path) end
---@return boolean
function ox.write(path, s) end
---@return boolean
function ox.exists(path) end
---@return string[]
function ox.ls(dir) end
---@return {size: integer, mtime: integer, dir: boolean}|nil
function ox.stat(path) end
---@param fn fun(contents: string|nil) @param ms? integer @return integer id
function ox.watch(path, fn, ms) end
---@generic T: table
---@param path string @param defaults T @return T
function ox.store(path, defaults) end
---@param t table @return boolean
function ox.save(t) end
ox.json = {}
---@return any
function ox.json.decode(s) end
---@return string
function ox.json.encode(v) end
---@return string|nil
function ox.env(name) end
---@param fmt? string @param epoch? number @return string
function ox.time(fmt, epoch) end
---@return number seconds
function ox.now() end
---@param family? string @param size? number
function ox.font(family, size) end
---@return string|nil
function ox.icon(name) end
---@param key string @param w integer @param h integer @param bytes string
function ox.argb(key, w, h, bytes) end
---@return string[]
function ox.outputs() end
---@return {name: string, description: string, make: string, model: string, x: integer, y: integer, width: integer, height: integer, pixel_width: integer, pixel_height: integer, refresh: number, scale: integer, physical_mm: integer[], transform: string}[]
function ox.outputs_info() end
---@type string
ox.config_dir = nil
---@type integer
ox.pid = nil
function ox.quit() end
--- Request a redraw of all non-lazy, non-reactive panels (any Lua callback does that anyway).
function ox.redraw() end
function ox.reload() end
---@return {frames: integer, bytes_damaged: integer, draws: integer, rss_kb: integer|nil}
function ox.stats() end
---@return string[]
function ox.split(s, sep) end
---@return string
function ox.trim(s) end
---@return string[]
function ox.lines(s) end
---@return string
function ox.pad(v, n) end
---@return string
function ox.gauge(pct, cells) end
---@return number
function ox.lerp(a, b, t) end
---@return ox.Color
function ox.mix(c1, c2, t) end
---@param ms integer @param fn fun(t: number) @param o? {ease?: fun(t: number): number, done?: fun()} @return fun() cancel
function ox.animate(ms, fn, o) end
---@param st table @param key string @param target number @param ms? number @param o? {ease?: fun(t: number): number, redraw?: fun()} @return number
function ox.smooth(st, key, target, ms, o) end
ox.ease = { linear = function(t) end, out_cubic = function(t) end, in_out_cubic = function(t) end, out_back = function(t) end }

-- ── screenshots / clipboard / windows / idle ────────────────────────────────
---@param output string|nil @param o? {scale?: number, blur?: integer, key?: string, region?: {x: integer, y: integer, w: integer, h: integer}} @param cb fun(key: string|nil, err: string|nil)
function ox.screenshot(output, o, cb) end
---@return string|nil hex, integer|nil alpha
function ox.image_pixel(key, x, y) end
---@param cb fun(hex: string|nil, err: string|nil)
function ox.pick_color(output, x, y, cb) end
---@param key string
function ox.forget_image(key) end
---@param output string|nil @param o? {fps?: number, scale?: number, blur?: integer, key?: string}
---@return {key: string, frames: integer, error?: string, stop: fun()}
function ox.mirror(output, o) end
ox.clipboard = {}
---@param cb fun(text: string|nil, mime_or_err: string) @param o? {primary?: boolean, mime?: string}
function ox.clipboard.get(cb, o) end
---@param text string @param o? {primary?: boolean, mimes?: string[]}
function ox.clipboard.set(text, o) end
function ox.clipboard.watch() end
---@return ox.Toplevel[]
function ox.toplevels() end
---@param action "activate"|"close"|"minimize"|"unminimize"|"maximize"|"unmaximize"|"fullscreen"|"unfullscreen"
function ox.toplevel(id, action) end
---@return ox.Workspace[]
function ox.workspaces() end
---@param action "activate"|"deactivate"|"remove"
function ox.workspace(id, action) end
---@param ms integer @param h {idle?: fun(), resume?: fun()} @return integer id
function ox.idle(ms, h) end
function ox.idle_cancel(id) end
---@param req table @param cb fun(reply: table|nil, err: string|nil)
function ox.greetd(req, cb) end

-- ── layout / widgets (prelude) ──────────────────────────────────────────────
---@class ox.FlexItem
---@field w? number
---@field h? number
---@field grow? number
---@field cross? "stretch"|"start"|"center"|"end"
---@field text? string
---@field draw? fun(ui: ox.UI, x: number, y: number, w: number, h: number)

---@class ox.FlexOpts
---@field x? number
---@field y? number
---@field w? number
---@field h? number
---@field spacing? number
---@field padding? number|{x?: number, y?: number}
---@field align? "start"|"center"|"end"|"between"
---@field cross? "stretch"|"start"|"center"|"end"

---@param items (ox.FlexItem|false)[] @param o? ox.FlexOpts @return number w, number h
function ox.row(ui, items, o) end
---@param items (ox.FlexItem|false)[] @param o? ox.FlexOpts @return number w, number h
function ox.col(ui, items, o) end
---@return number[] pos, number[] size, number total
function ox.layout(sizes, grows, avail, o) end
---@return number x0, number width
function ox.hbox(ui, items, o) end
---@return number
function ox.hbox_width(ui, items, o) end
---@param o? {x?: number, y?: number, w?: number, cols?: integer, col_w?: number[], row_h?: number, spacing?: number, hspacing?: number, vspacing?: number, padding?: number}
---@return number w, number h
function ox.grid(ui, items, o) end
---@param o? {x?: number, y?: number, w?: number, spacing?: number, row_spacing?: number}
---@return number w, number h
function ox.flow(ui, items, o) end
---@return number
function ox.textc(ui, x, y, h, s, o) end
---@type table<string, table>
ox.themes = {}
---@param name string @return table theme
function ox.theme_apply(name) end
ox.theme = { fg = "", bg = "", hover = "", pressed = "", accent = "", track = "", knob = "", radius = 4 }
---@param o? {label?: string, icon?: string, icon_size?: number, bg?: ox.Color, hover?: ox.Color, pressed?: ox.Color, color?: ox.Color, radius?: number, size?: number, font?: string, bold?: boolean, disabled?: boolean, tooltip?: string, parent?: ox.Panel, on_click?: fun(b: ox.Button)} @return boolean hovered
function ox.button(ui, x, y, w, h, o) end
---@param o? {min?: number, max?: number, step?: number, vertical?: boolean, accent?: ox.Color, track?: ox.Color, knob?: ox.Color, on_change?: fun(v: number)}
function ox.slider(ui, x, y, w, h, value, o) end
---@param o? {accent?: ox.Color, track?: ox.Color, knob?: ox.Color, animate?: boolean, animate_ms?: number, id?: string, on_change?: fun(on: boolean)}
function ox.toggle(ui, x, y, w, h, on, o) end
---@param o? {label?: string, size?: number, size_text?: number, color?: ox.Color, accent?: ox.Color, on_change?: fun(checked: boolean), focus?: ox.Focus, id?: string}
function ox.checkbox(ui, x, y, w, h, checked, o) end
---@param o? {label?: string, size?: number, size_text?: number, color?: ox.Color, accent?: ox.Color, on_select?: fun(), focus?: ox.Focus, id?: string}
function ox.radio(ui, x, y, w, h, selected, o) end
---@param st {value?: any}
---@param o {parent: ox.Panel, items: (string|{label: string, value?: any})[]|fun(): table, on_change?: fun(value: any, i: integer), placeholder?: string, color?: ox.Color, focus?: ox.Focus, id?: string, row_h?: number, bg?: ox.Color, fg?: ox.Color, hover?: ox.Color, accent?: ox.Color}
function ox.dropdown(ui, x, y, w, h, st, o) end
---@param o? {min?: number, max?: number, step?: number, format?: fun(v: number): string, on_change?: fun(v: number), focus?: ox.Focus, id?: string, color?: ox.Color, bg?: ox.Color}
function ox.spinbox(ui, x, y, w, h, value, o) end
---@param tabs (string|{label: string})[] @param o? {on_select?: fun(i: integer, tab: any), closable?: boolean, on_close?: fun(i: integer, tab: any), on_reorder?: fun(from: integer, to: integer), pad?: number, accent?: ox.Color, color?: ox.Color, focus?: ox.Focus, id?: string}
---@return number[][] ranges x0, x1 of each tab
function ox.tabbar(ui, x, y, w, h, tabs, active, o) end
---@param d {field?: ox.TextState, placeholder?: string, secret?: boolean, title?: string, text?: string, buttons: {label: string, on_click?: fun(b: table), primary?: boolean}[], width?: number, on_cancel?: fun(), bg?: ox.Color, border?: ox.Color, dim?: ox.Color, sel?: integer}
function ox.dialog(ui, d) end
---@return boolean handled
function ox.dialog_key(d, name, mods, text) end
---@param value number|nil nil = indeterminate
---@param st {year?: integer, month?: integer, sel?: {y: integer, m: integer, d: integer}}
---@param o? {week_start?: integer, on_select?: fun(y: integer, m: integer, d: integer), focus?: ox.Focus, id?: string, color?: ox.Color, accent?: ox.Color, size?: number, today?: table}
function ox.calendar(ui, x, y, w, h, st, o) end
---@return boolean handled
function ox.calendar_key(st, name, o) end
---@return {y: integer, m: integer, d: integer, inmonth: boolean}[][]
function ox.calendar_weeks(year, month, week_start) end
---@param st {lo?: number, hi?: number}
---@param o? {min?: number, max?: number, step?: number, minimum_gap?: number, accent?: ox.Color, track?: ox.Color, knob?: ox.Color, on_change?: fun(lo: number, hi: number), disabled?: boolean, focus?: ox.Focus, id?: string}
function ox.rangeslider(ui, x, y, w, h, st, o) end
---@param st {pos?: number}
---@param o? {vertical?: boolean, min?: number, handle?: number, color?: ox.Color, hot_color?: ox.Color}
---@return {x: number, y: number, w: number, h: number} a, {x: number, y: number, w: number, h: number} b
function ox.splitter(ui, x, y, w, h, st, o) end
---@class ox.ChartSeries
---@field values (number|nil)[]
---@field n? integer           length when values has nil gaps
---@field label? string
---@field color? ox.Color
---@field kind? "line"|"area"|"bar"
---@field width? number
---@field points? boolean
---@class ox.ChartOpts
---@field kind? "line"|"area"|"bar"   default for series without one
---@field min? number @field max? number
---@field zero? boolean        include 0 in the auto range (default true)
---@field ticks? integer       about how many y steps (default 4)
---@field grid? boolean @field axis? boolean @field legend? boolean @field hover? boolean
---@field labels? any[]        x labels, one per index
---@field label_every? integer
---@field format? fun(v: number): string
---@field stacked? boolean     stack bar series
---@field title? string @field color? ox.Color @field grid_color? ox.Color
---@field bar_gap? number      fraction of a slot (default 0.2)
---@field width? number        line width (default 2)
---@field points? boolean
--- Line / area / bar chart with axes, grid, legend and a hover readout (QtCharts-lite).
---@param data number[]|ox.ChartSeries|ox.ChartSeries[] @param o? ox.ChartOpts
---@return {x: number, y: number, w: number, h: number} plot, integer|nil hovered_index
function ox.chart(ui, x, y, w, h, data, o) end
---@param values (number|nil)[] @param o? {color?: ox.Color, width?: number, fill?: boolean|ox.Paint, min?: number, max?: number, dot?: boolean}
function ox.sparkline(ui, x, y, w, h, values, o) end
---@class ox.RichSpan
---@field [1]? string @field text? string
---@field bold? boolean @field italic? boolean @field color? ox.Color @field size? number @field font? string
---@field code? boolean      monospace on a tinted box
---@field link? string       clickable (on_link or xdg-open)
---@field underline? boolean @field strike? boolean
---@class ox.RichOpts
---@field color? ox.Color @field size? number @field font? string @field mono? string
---@field line_gap? number @field align? "left"|"center"|"right"
---@field link_color? ox.Color @field code_bg? ox.Color
---@field on_link? fun(url: string)
--- Word-wrapped rich text. @return number height, number width_used
---@param spans (string|ox.RichSpan)[] @param o? ox.RichOpts
function ox.richtext(ui, x, y, w, spans, o) end
--- Markdown: headings, lists (incl. task lists), quotes, code blocks, rules, inline styles and links. @return number height
---@param o? ox.RichOpts|{gap?: number}
function ox.markdown(ui, x, y, w, text, o) end
---@return {kind: "h"|"p"|"li"|"code"|"quote"|"hr", level?: integer, spans?: ox.RichSpan[], ordered?: boolean, n?: integer, depth?: integer, checked?: boolean, text?: string, lang?: string}[]
function ox.parse_markdown(text) end
---@return ox.RichSpan[]
function ox.parse_inline(text) end
---@param st {sel?: integer, offset?: number}
---@param o? {cell_w?: number, cell_h?: number, cols?: integer, spacing?: number, fill?: boolean, draw_cell?: fun(ui: ox.UI, item: any, x: number, y: number, w: number, h: number, selected: boolean, hovered: boolean, i: integer), on_activate?: fun(item: any, i: integer), double_click?: boolean, empty?: string, label?: fun(item: any): string, icon?: fun(item: any): string, image?: fun(item: any): string, icon_size?: number, size?: number, color?: ox.Color, sel_color?: ox.Color}
---@return integer columns
function ox.gridview(ui, x, y, w, h, items, st, o) end
---@param o? {on_activate?: fun(item: any, i: integer)} @return boolean handled
function ox.gridview_key(st, items, name, o) end
---@class ox.TreeNode
---@field label? string @field name? string @field icon? string @field id? any
---@field children? ox.TreeNode[]|fun(node: ox.TreeNode): ox.TreeNode[]
---@field open? boolean   initially expanded
---@param roots ox.TreeNode[] @param st {sel?: any, open?: table<any, boolean>, offset?: number}
---@param o? {row_h?: number, indent?: number, key?: fun(node: any, path: string): any, label?: fun(node: any): string, icon?: fun(node: any): string, on_activate?: fun(node: any, key: any), on_toggle?: fun(node: any, open: boolean), on_select?: fun(node: any, key: any), double_click?: boolean, color?: ox.Color, sel_color?: ox.Color}
---@return {node: any, key: any, depth: integer, parent: table|nil, has: boolean, open: boolean}[] rows
function ox.tree(ui, x, y, w, h, roots, st, o) end
---@return boolean handled
function ox.tree_key(st, name, o) end
function ox.tree_rows(roots, st, o) end
---@param st {x?: number, y?: number} @param draw fun(ui: ox.UI, cx: number, cy: number)
---@param o? {step?: number, drag?: boolean, kinetic?: boolean, bars?: boolean, redraw?: fun(), bar_color?: ox.Color, bar_hot_color?: ox.Color}
function ox.flick(ui, x, y, w, h, content_w, content_h, st, draw, o) end
function ox.flick_to(st, x, y) end
function ox.flick_stop(st) end
---@param st {playing?: boolean, frame?: integer}
---@param o? {playing?: boolean, speed?: number, loop?: boolean, redraw?: fun(), cover?: boolean, radius?: number, tint?: string, opacity?: number}
---@return integer frame, integer count
function ox.animated(ui, x, y, w, h, src, st, o) end
function ox.animated_reset(st) end
---@return integer[]|nil delays_ms
function ox.image_frames(src, px) end
---@param o? {count?: integer, size?: integer}
---@return string[] colors, number[] weights
function ox.palette(src, o) end
---@param o? {dark?: boolean, apply?: boolean}
---@return table|nil theme
function ox.theme_from_image(src, o) end
---@return number 0..1
function ox.luminance(hex) end
---@return string
function ox.contrast_color(bg, light, dark) end
---@return string hex
function ox.hsv_to_hex(h, s, v, a) end
---@return number|nil h, number s, number v, number a
function ox.hex_to_hsv(hex) end
---@param st {h?: number, s?: number, v?: number, a?: number, color?: string}
---@param o? {alpha?: boolean, swatches?: string[], on_change?: fun(hex: string, st: table), bar?: number, color?: ox.Color}
---@return string hex
function ox.colorpicker(ui, x, y, w, h, st, o) end
---@class ox.portal
ox.portal = {}
---@param o? {title?: string, multiple?: boolean, directory?: boolean, filters?: {[1]: string, [2]: string[]}[], folder?: string, accept_label?: string, modal?: boolean}
---@param cb fun(paths: string[]|nil, err: string|nil)
function ox.portal.open_file(o, cb) end
---@param o? {title?: string, name?: string, folder?: string, filters?: {[1]: string, [2]: string[]}[], accept_label?: string, modal?: boolean}
---@param cb fun(path: string|nil, err: string|nil)
function ox.portal.save_file(o, cb) end
---@return string|nil
function ox.portal.uri_to_path(uri) end
---@param st {dir?: string, sel?: integer, offset?: number, hidden?: boolean}
---@param o? {filter?: string[]|fun(name: string, is_dir: boolean): boolean, dirs_only?: boolean, hidden?: boolean, on_pick?: fun(path: string), on_select?: fun(path: string), row_h?: number, color?: ox.Color}
---@return string|nil selected_path
function ox.filepicker(ui, x, y, w, h, st, o) end
---@return boolean handled
function ox.filepicker_key(st, name, mods, o) end
function ox.filepicker_refresh(st) end
---@return boolean
function ox.glob_match(glob, name) end
---@class ox.StackView
---@field depth integer
---@field busy boolean
---@field push fun(self: ox.StackView, name: string, data?: any)
---@field pop fun(self: ox.StackView): boolean
---@field replace fun(self: ox.StackView, name: string, data?: any)
---@field clear fun(self: ox.StackView, name: string, data?: any)
---@field current fun(self: ox.StackView): string|nil, any
---@field draw fun(self: ox.StackView, ui: ox.UI, x: number, y: number, w: number, h: number, pages: table<string, fun(ui: ox.UI, x: number, y: number, w: number, h: number, data: any, S: ox.StackView)>)
---@param o? {initial?: string, data?: any, duration?: integer, transition?: "slide"|"fade"|"none", redraw?: fun(), bg?: ox.Color}
---@return ox.StackView
function ox.stackview(o) end
---@param st {index?: integer} @param pages fun(ui: ox.UI, x: number, y: number, w: number, h: number, i: integer)[]
---@param o? {indicator?: boolean, duration?: integer, threshold?: number, redraw?: fun(), on_change?: fun(i: integer), color?: ox.Color}
---@return integer index
function ox.swipeview(ui, x, y, w, h, st, pages, o) end
function ox.swipeview_go(st, i, n) end
---@return boolean handled
function ox.swipeview_key(st, name, n) end
--- Start a Wayland drag from the current press (call from a `drag` area handler).
---@param data string|table<string, string> @param cb? fun(ok: boolean, action: string)
function ox.drag(data, cb) end
---@return string[]
function ox.uri_list_paths(text) end
---@param data (number|{value: number, label?: string, color?: ox.Color})[]
---@param o? {donut?: number, gap?: number, start?: number, legend?: boolean, hover?: boolean, format?: fun(v: number, share: number): string, center?: string|fun(slice: table|nil): string, color?: ox.Color}
---@return integer|nil hovered
function ox.pie(ui, x, y, w, h, data, o) end
---@param value number|nil 0..1, nil = indeterminate
---@param o? {width?: number, color?: ox.Color, track?: ox.Color, start?: number, sweep?: number, label?: string|boolean, size?: number, text_color?: ox.Color, redraw?: fun()}
function ox.ring(ui, cx, cy, r, value, o) end
---@param o? {timeout?: integer, action?: {[1]: string, [2]: fun()}, color?: ox.Color}
---@return integer id
function ox.toast(text, o) end
---@param o? {gap?: number, align?: "bottom"|"top", redraw?: fun()}
function ox.toasts(ui, x, y, w, o) end
---@return boolean
function ox.toast_dismiss(id) end
---@return string
function ox.ago(t, now) end
---@return string
function ox.tr(s, ...) end
function ox.set_language(lang) end
---@class ox.Drawer
---@field is_open boolean
---@field t number   slide progress 0..1
---@field panel ox.Panel
---@field open fun(self: ox.Drawer)
---@field close fun(self: ox.Drawer)
---@field toggle fun(self: ox.Drawer): boolean
---@param o {edge?: "left"|"right"|"top"|"bottom", size?: number, draw?: fun(ui: ox.UI, x: number, y: number, w: number, h: number, d: ox.Drawer), modal?: boolean, dim?: number, duration?: integer, screen?: string, namespace?: string, keyboard?: string, layer?: string, bg?: ox.Color, key?: fun(name: string, text?: string, mods?: ox.Mods), on_open?: fun(), on_close?: fun()}
---@return ox.Drawer
function ox.drawer(o) end
---@return number|nil score, integer[] positions
function ox.fuzzy_score(query, text) end
---@param o? {key?: string|fun(item: any): string, limit?: integer}
---@return {item: any, score: number, positions: integer[], text: string, index: integer}[]
function ox.fuzzy(query, items, o) end
---@param o? {color?: ox.Color, match_color?: ox.Color, bold?: boolean}
---@return ox.RichSpan[]
function ox.fuzzy_spans(text, positions, o) end
---@param st table
---@param o? {on_click?: fun(x: number, y: number), on_hold?: fun(x: number, y: number), hold_ms?: integer, slop?: number, cursor?: string}
---@return boolean pressed, boolean held
function ox.pressable(ui, x, y, w, h, st, o) end
---@param o? {min?: number, max?: number, step?: number, start?: number, sweep?: number, on_change?: fun(v: number), color?: ox.Color, track?: ox.Color, bg?: ox.Color, label?: boolean|string, format?: fun(v: number): string, disabled?: boolean}
function ox.dial(ui, cx, cy, r, value, o) end
---@return number|nil
function ox.dial_key(value, name, o) end
---@param st {index?: integer} @param o? {visible?: integer, wrap?: boolean, on_change?: fun(i: integer, item: any), format?: fun(item: any): string, color?: ox.Color, size?: number, redraw?: fun()}
function ox.tumbler(ui, x, y, w, h, items, st, o) end
---@return boolean
function ox.tumbler_key(st, items, name, o) end
---@param o? {label?: string, delay?: integer, on_activate?: fun(), color?: ox.Color, accent?: ox.Color, radius?: number, disabled?: boolean, redraw?: fun()}
function ox.delaybutton(ui, x, y, w, h, st, o) end
---@return number x, number y, number w, number h
function ox.groupbox(ui, x, y, w, h, title, o) end
---@param menus {title: string, items: table, width?: number}[] @param o? {parent?: ox.Panel, color?: ox.Color, bg?: ox.Color}
function ox.menubar(ui, x, y, w, h, st, menus, o) end
---@return boolean
function ox.menubar_open(st, i) end
function ox.menubar_close(st) end
---@return boolean
function ox.menubar_key(st, name, mods) end
---@param o? {draw?: fun(ui: ox.UI, x: number, y: number, w: number, h: number), actions?: {label: string, color?: ox.Color, on_click?: fun()}[], action_w?: number, on_click?: fun(), bg?: ox.Color, redraw?: fun()}
function ox.swipe_row(ui, x, y, w, h, st, o) end
--- QML-style anchors. @return number x, number y, number w, number h
function ox.place(parent_or_x, o_or_y, w, h, o) end
---@return {x: number, y: number, w: number, h: number}
function ox.inset(rect, l, t, r, b) end
---@param dir "h"|"v" @return {x: number, y: number, w: number, h: number} a, {x: number, y: number, w: number, h: number} b
function ox.split_rect(rect, dir, at) end
---@param st {text?: string, cursor?: integer}
---@param o? {parent?: ox.Panel, items?: any[]|fun(query: string): any[], key?: string|fun(item: any): string, max?: integer, row_h?: number, placeholder?: string, on_select?: fun(item: any, text: string), on_change?: fun(text: string), show_empty?: boolean, color?: ox.Color, bg?: ox.Color}
function ox.autocomplete(ui, x, y, w, h, st, o) end
---@return boolean handled
function ox.autocomplete_key(st, name, text, mods, o) end
---@param st {text: string} @param o? {size?: number, color?: ox.Color, font?: string, sel_color?: ox.Color, focus?: ox.Focus, id?: string}
function ox.selectable(ui, x, y, w, h, st, o) end
function ox.selectable_key(st, name, text, mods) end
---@class ox.NotifyOpts
---@field app? string @field icon? string @field image? string @field sound? string
---@field urgency? "low"|"normal"|"critical"
---@field timeout? integer   ms; -1 server default, 0 never
---@field replaces? integer
---@field actions? {[1]: string, [2]: string}[]   {{"id", "Label"}, ...}
---@field on_action? fun(key: string)
---@field on_close? fun(reason: integer)   1 expired, 2 dismissed, 3 closed by call
---@field category? string @field transient? boolean @field resident? boolean
---@field hints? table<string, any>
---@param o? ox.NotifyOpts|fun(id: integer|nil, err: string|nil) @param cb? fun(id: integer|nil, err: string|nil)
function ox.notify(summary, body, o, cb) end
function ox.notify_close(id) end
---@param o? {volume?: number, theme?: string, player?: string} @return boolean played
function ox.sound(name_or_path, o) end
---@return string|nil path
function ox.sound_file(name, theme) end
--- Unix socket server; returns its id (ox.kill(id) stops it). Each client is a connection id for ox.send / ox.kill.
---@param o? {connect?: fun(conn: integer), line?: fun(conn: integer, line: string), close?: fun(conn: integer)}
---@return integer
function ox.serve(path, o) end
---@return {total: number, free: number, avail: number}|nil
function ox.statvfs(path) end
---@param o? {stiffness?: number, damping?: number, mass?: number, redraw?: fun(), epsilon?: number}
---@return number
function ox.spring(st, key, target, o) end
---@return number
function ox.spring_velocity(st, key) end
---@return number[] ticks, number lo, number hi
function ox.nice_ticks(lo, hi, n) end
---@param c ox.Color @param a number 0..1 @return string
function ox.alpha(c, a) end
---@param o? {on_reorder?: fun(from: integer, to: integer), on_select?: fun(i: integer, tab: any), on_close?: fun(i: integer, tab: any)} @return boolean handled
function ox.tabbar_key(tabs, active, name, mods, o) end
function ox.progress(ui, x, y, w, h, value, o) end
---@param o? {color?: ox.Color, track?: ox.Color, width?: number, speed?: number}
function ox.spinner(ui, x, y, size, o) end
---@param map table<string, fun(): boolean|nil> @return fun(name: string, text?: string, mods?: table): boolean
function ox.shortcuts(map) end
---@return string
function ox.shortcut_label(spec) end
---@param state {offset?: number} @param draw fun(ui: ox.UI, x: number, y: number)
function ox.scroll(ui, x, y, w, h, content_h, state, draw, o) end
---@param st {sel?: integer, offset?: number, colw?: number[], selected?: table<integer, boolean>, anchor?: integer}
---@param o {columns: {title?: string, key?: any, get?: fun(row: any): any, w?: number, grow?: number, align?: "left"|"right"|"center", format?: fun(v: any, row: any): any}[], row_h?: number, header_h?: number, sort?: {col: integer, desc: boolean}, resizable?: boolean, min_col_w?: number, on_sort?: fun(col: integer), on_activate?: fun(row: any, i: integer), multi?: boolean, smooth?: boolean, redraw?: fun(), color?: ox.Color, header_color?: ox.Color}
function ox.table(ui, x, y, w, h, rows, st, o) end
---@param o? {columns?: integer|table, on_sort?: fun(col: integer), on_activate?: fun(row: any, i: integer), page?: integer, multi?: boolean} @return boolean handled
function ox.table_key(st, rows, name, o, mods) end
---@param key any|fun(row: any): any @return any[]
function ox.table_sorted(rows, key, desc) end
---@param st {sel?: integer, offset?: number, selected?: table<integer, boolean>, anchor?: integer}
---@param o? {multi?: boolean, row_h?: number, label?: fun(item: any): string, on_activate?: fun(item: any, i: integer), draw_row?: fun(ui: ox.UI, item: any, x: number, y: number, w: number, h: number, selected: boolean, hovered: boolean, index: integer, cursor: boolean), empty?: string, empty_color?: ox.Color, double_click?: boolean, on_reorder?: fun(from: integer, to: integer), color?: ox.Color, sel_color?: ox.Color}
function ox.list(ui, x, y, w, h, items, st, o) end
---@return boolean handled
function ox.list_key(st, items, name, o, mods) end
--- Clear a multi-selection (after re-sorting or replacing the rows).
function ox.select_clear(st) end
function ox.select_all(st, items, o) end
---@return any[] rows, integer[] indices
function ox.list_selected(st, items) end
---@param label string "&File" -> "File", "f" (mnemonic), "" (text before it), "F"
---@return string display, string|nil mnemonic, string|nil before, string|nil char
function ox.parse_mnemonic(label) end
---@param src string @return integer|nil w, integer|nil h natural pixels
function ox.image_size(src) end
---@param st {zoom?: number, px?: number, py?: number}
---@param o? {max_zoom?: number, no_upscale?: boolean, empty?: string, bg?: ox.Color, radius?: number, opacity?: number}
---@return number|nil scale, integer|nil iw, integer|nil ih
function ox.imageview(ui, x, y, w, h, src, st, o) end
---@param mods? ox.Mods @return boolean handled
function ox.imageview_key(st, name, mods) end
---@param o? {parent?: ox.Panel, delay?: number, size?: number, color?: ox.Color, bg?: ox.Color, border?: ox.Color}
---@return boolean shown
function ox.tooltip(ui, x, y, w, h, text, o) end
---@class ox.Menu
---@field visible boolean
---@field subs table<integer, ox.Menu>
---@field open fun(self: ox.Menu, rect?: {x: number, y: number, w: number, h: number})
---@field toggle fun(self: ox.Menu, rect?: {x: number, y: number, w: number, h: number})
---@field close fun(self: ox.Menu)
---@param o {parent: ox.Panel, items: table|fun(): table, anchor?: string, gravity?: string, offset?: number[], width?: number, row_h?: number, bg?: ox.Color, fg?: ox.Color, dim?: ox.Color, hover?: ox.Color, accent?: ox.Color, on_close?: fun()}
---@return ox.Menu
function ox.menu(o) end
---@param st ox.TextState
function ox.textfield(ui, x, y, w, h, st, o) end
---@param st ox.TextState|{offset?: number}
---@param o? {line_numbers?: boolean, gutter_color?: ox.Color, focused?: boolean, placeholder?: string, color?: ox.Color, bg?: ox.Color, border?: ox.Color, accent?: ox.Color, sel_color?: ox.Color, size?: number, font?: string, pad?: number, focus?: ox.Focus, id?: string, on_click?: fun()}
function ox.textarea(ui, x, y, w, h, st, o) end
---@param measure fun(s: string): number
---@return {a: integer, e: integer, next: integer, hard: boolean}[]
function ox.textarea_layout(measure, text, width) end
---@class ox.Focus
---@field current string|nil
local Focus = {}
function Focus:begin() end
---@param activate? fun() @param adjust? fun(dir: integer)
function Focus:item(id, activate, adjust) end
---@return boolean
function Focus:is(id) end
function Focus:set(id) end
---@return boolean handled
function Focus:key(name, mods) end
function Focus:ring(ui, id, x, y, w, h, r) end
---@return ox.Focus
function ox.focus() end
---@class ox.TextEditOpts
---@field clipboard? {copy: fun(s: string), paste: fun(cb: fun(s: string))}
---@field on_submit? fun(text: string)
---@field on_cancel? fun()
---@field on_change? fun(text: string)
---@field multiline? boolean
---@field tab? boolean|string
---@field readonly? boolean
---@field maxlength? integer
---@field filter? string|fun(text: string): string
---@param st ox.TextState @param o? ox.TextEditOpts @return "edit"|"move"|"submit"|"cancel"|nil
function ox.textedit(st, name, text, mods, o) end
---@param st ox.TextState @param ev ox.ImeEvent @param o? ox.TextEditOpts @return boolean changed
function ox.textedit_ime(st, ev, o) end
---@return number w, number h
function ox.spans(ui, x, y, spans, o) end
---@return number w, number h
function ox.markup(ui, x, y, s, o) end
function ox.parse_markup(s, o) end
function ox.shadow(ui, x, y, w, h, radius, o) end
function ox.popup_margin(o) end

-- ── services ────────────────────────────────────────────────────────────────
ox.services = {}
---@return string bus_name
function ox.services.notifications() end
function ox.services.notification_closed(id, reason) end
function ox.services.notification_action(id, key) end
function ox.services.mpris() end
function ox.services.mpris_call(bus, method) end
function ox.services.mpris_seek(bus, seconds) end
function ox.services.mpris_set_position(bus, track_id, seconds) end
function ox.services.mpris_set(bus, prop, value) end
function ox.services.tray() end
function ox.services.tray_activate(service, path, method) end
function ox.services.tray_menu(key, service, menu) end
function ox.services.tray_menu_click(service, menu, id) end
function ox.services.polkit() end
function ox.services.polkit_respond(id, user, password) end
function ox.services.polkit_cancel(id) end
function ox.services.polkit_stop() end
ox.dbus = {}
function ox.dbus.get(q, cb) end
function ox.dbus.get_all(q, cb) end
function ox.dbus.call(q, cb) end
---@return integer id
function ox.dbus.watch(q, cb) end
function ox.dbus.unwatch(id) end
--- A value with an explicit D-Bus type for `v` / `a{sv}` slots: ox.dbus.typed("y", 2)
---@param sig string @return table
function ox.dbus.typed(sig, value) end
