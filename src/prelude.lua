-- oxshell prelude: small helpers layered over the native `ox` API.

-- ── event bus ───────────────────────────────────────────────────────────────
local handlers = {}
function ox.on(name, fn)
  handlers[name] = handlers[name] or {}
  table.insert(handlers[name], fn)
end
function ox.emit(name, ...)
  for _, fn in ipairs(handlers[name] or {}) do
    local ok, err = pcall(fn, ...)
    if not ok then io.stderr:write("oxshell: handler '" .. name .. "': " .. tostring(err) .. "\n") end
  end
end

-- ── strings ─────────────────────────────────────────────────────────────────
function ox.split(s, sep)
  local out = {}
  sep = sep or "%s+"
  local i = 1
  while true do
    local a, b = s:find(sep, i)
    if not a then table.insert(out, s:sub(i)); break end
    table.insert(out, s:sub(i, a - 1))
    i = b + 1
  end
  return out
end
function ox.trim(s) return (s:gsub("^%s+", ""):gsub("%s+$", "")) end
function ox.lines(s)
  local t = {}
  for l in (s or ""):gmatch("[^\n]+") do t[#t + 1] = l end
  return t
end
function ox.gauge(pct, cells)
  local f = math.floor(math.max(0, math.min(100, pct)) / 100 * cells + 0.5)
  return string.rep("█", f) .. string.rep("░", cells - f)
end
function ox.pad(s, n) s = tostring(s); return string.rep(" ", n - #s) .. s end

-- ── timing ──────────────────────────────────────────────────────────────────
function ox.debounce(ms, fn)
  local id
  return function(...)
    local args = table.pack(...)
    if id then ox.cancel(id) end
    id = ox.timer(ms, function() id = nil; fn(table.unpack(args, 1, args.n)) end)
  end
end

-- ── persisted json state ────────────────────────────────────────────────────
-- local s = ox.store("~/.local/state/x/state.json", {a = 1}); s.a = 2; ox.save(s)
local store_paths = setmetatable({}, { __mode = "k" })
function ox.store(path, defaults)
  local data = ox.json.decode(ox.read(path) or "") or {}
  if type(data) ~= "table" then data = {} end
  for k, v in pairs(defaults or {}) do if data[k] == nil then data[k] = v end end
  store_paths[data] = path
  return data
end
function ox.save(data) return ox.write(store_paths[data], ox.json.encode(data)) end

-- ── layout ──────────────────────────────────────────────────────────────────
-- Items for ox.hbox:
--   "text"
--   { text=, color=, bold=, size=, font=, maxw=, bg=, hover_bg=, hover_color=, pad=, on={click=,wheel=} }
--   { gap = px }
--   { image = path|icon, size = px, on = ... }
--   { group = {items...}, spacing=, pad=, bg=, on=... }
--   { draw = function(ui, x, y, h) ... end, w = px }
--   false / nil-ish entries are skipped (use `cond and item`).
local function topts(it, d)
  return { font = it.font or d.font, size = it.size or d.size, bold = it.bold, maxw = it.maxw,
           color = it.color or d.color }
end

local box_width
local function item_width(ui, it, d)
  if type(it) == "string" then it = { text = it } end
  local pad = it.pad or 0
  if it.gap then return it.gap end
  if it.w then return it.w end
  if it.group then return box_width(ui, it.group, it.spacing or 0, d) + 2 * pad end
  if it.image then return (it.size or 16) + 2 * pad end
  local w = ui:measure(it.text or "", topts(it, d))
  return w + 2 * pad
end

box_width = function(ui, items, spacing, d)
  local w, n = 0, 0
  for _, it in ipairs(items) do
    if it then
      w = w + item_width(ui, it, d)
      n = n + 1
    end
  end
  return w + math.max(0, n - 1) * spacing
end

local draw_items
local function draw_item(ui, it, x, y, h, d)
  if type(it) == "string" then it = { text = it } end
  local w = item_width(ui, it, d)
  if it.gap then return w end
  local hov = (it.on or it.hover_bg or it.hover_color) and ui:hover(x, y, w, h)
  local bg = hov and it.hover_bg or it.bg
  if bg then ui:rect(x, y, w, h, bg) end
  local pad = it.pad or 0
  if it.group then
    local sub = setmetatable({ color = (hov and it.hover_color) or it.color or d.color }, { __index = d })
    draw_items(ui, it.group, x + pad, y, h, it.spacing or 0, sub)
  elseif it.image then
    local s = it.size or 16
    ui:image(x + pad, y + (h - s) / 2, s, s, it.image)
  elseif it.draw then
    it.draw(ui, x, y, h)
  else
    local o = topts(it, d)
    if hov and it.hover_color then o.color = it.hover_color end
    local _, th = ui:measure(it.text or "", o)
    ui:text(x + pad, y + math.floor((h - th) / 2), it.text or "", o)
  end
  if it.on then ui:area(x, y, w, h, it.on) end
  return w
end

draw_items = function(ui, items, x, y, h, spacing, d)
  local first = true
  for _, it in ipairs(items) do
    if it then
      if not first then x = x + spacing end
      first = false
      x = x + draw_item(ui, it, x, y, h, d)
    end
  end
  return x
end

-- ox.hbox(ui, items, {x=0, y=0, h=ui.h, align="left"|"right"|"center", spacing=0,
--                     color=, size=, font=}) -> x0, width
function ox.hbox(ui, items, o)
  o = o or {}
  local d = { color = o.color, size = o.size, font = o.font }
  local spacing = o.spacing or 0
  local w = box_width(ui, items, spacing, d)
  local x = o.x or 0
  if o.align == "right" then x = x - w elseif o.align == "center" then x = x - w / 2 end
  x = math.floor(x)
  draw_items(ui, items, x, o.y or 0, o.h or ui.h, spacing, d)
  return x, w
end

function ox.hbox_width(ui, items, o)
  o = o or {}
  return box_width(ui, items, o.spacing or 0, { color = o.color, size = o.size, font = o.font })
end

-- Text vertically centred in [y, y+h]. Returns width.
function ox.textc(ui, x, y, h, s, o)
  local _, th = ui:measure(s, o)
  return ui:text(x, y + math.floor((h - th) / 2), s, o)
end

-- ── files ───────────────────────────────────────────────────────────────────
-- ox.watch(path, fn(contents), ms=1000): call fn now and whenever the file changes.
function ox.watch(path, fn, ms)
  local last
  local function check()
    local st = ox.stat(path)
    local key = st and (st.mtime .. ":" .. st.size) or "missing"
    if key ~= last then
      last = key
      fn(ox.read(path))
    end
  end
  check()
  return ox.every(ms or 1000, check)
end

-- ── animation ───────────────────────────────────────────────────────────────
ox.ease = {
  linear = function(t) return t end,
  out_cubic = function(t) return 1 - (1 - t) ^ 3 end,
  in_out_cubic = function(t) return t < 0.5 and 4 * t ^ 3 or 1 - (-2 * t + 2) ^ 3 / 2 end,
  out_back = function(t) local c = 1.70158; return 1 + (c + 1) * (t - 1) ^ 3 + c * (t - 1) ^ 2 end,
}

-- ox.animate(ms, fn(t), {ease=ox.ease.out_cubic, done=fn}) -> cancel()
-- Calls fn with eased progress 0..1 at ~60 fps; every call triggers a redraw.
function ox.animate(ms, fn, o)
  o = o or {}
  local ease = o.ease or ox.ease.out_cubic
  local t0 = ox.now()
  local id
  fn(0)
  id = ox.every(16, function()
    local t = math.min(1, (ox.now() - t0) * 1000 / ms)
    fn(ease(t))
    if t >= 1 then
      ox.cancel(id)
      if o.done then o.done() end
    end
  end)
  return function() ox.cancel(id) end
end

function ox.lerp(a, b, t) return a + (b - a) * t end

-- ox.mix("#rrggbb", "#rrggbb", t) -> "#rrggbb"
function ox.mix(a, b, t)
  local function ch(c, i) return tonumber(c:sub(i, i + 1), 16) end
  local out = "#"
  for i = 2, 6, 2 do
    out = out .. string.format("%02x", math.floor(ch(a, i) + (ch(b, i) - ch(a, i)) * t + 0.5))
  end
  return out
end

-- ── popups ──────────────────────────────────────────────────────────────────
-- Position a panel as a popup under (or above) a bar item:
--   ox.popup_margin{x=item_x, w=popup_w, screen_w=ui.w, bar_h=26, bottom=false, gap=6}
-- returns anchor + margin options for ox.panel / panel:set.
function ox.popup_margin(o)
  local left = math.max(0, math.min(o.screen_w - o.w, math.floor(o.x)))
  local gap = o.gap or 6
  if o.bottom then
    return { anchor = "bottom left", margin = { left = left, bottom = (o.bar_h or 0) + gap } }
  end
  return { anchor = "top left", margin = { left = left, top = (o.bar_h or 0) + gap } }
end

-- ── flex layout ─────────────────────────────────────────────────────────────
-- Pure layout math (no ui): sizes[i] = fixed size (number) or nil,
-- grows[i] = weight sharing leftover space. Returns positions, sizes, total.
--   align = "start" | "center" | "end" | "between" (when nothing grows)
function ox.layout(sizes, grows, avail, o)
  o = o or {}
  local n = o.n or #sizes  -- pass n when sizes has holes
  local spacing, pad = o.spacing or 0, o.padding or 0
  local fixed, wsum = 0, 0
  for i = 1, n do
    fixed = fixed + (sizes[i] or 0)
    wsum = wsum + (grows[i] or 0)
  end
  local natural = fixed + math.max(0, n - 1) * spacing + 2 * pad
  avail = avail or natural
  local left = math.max(0, avail - natural)
  local pos, size = {}, {}
  local start, gap = pad, spacing
  if wsum == 0 then
    local a = o.align or "start"
    if a == "center" then start = pad + math.floor(left / 2)
    elseif a == "end" then start = pad + left
    elseif a == "between" and n > 1 then gap = spacing + left / (n - 1) end
  end
  local x, given = start, 0
  for i = 1, n do
    local s = sizes[i] or 0
    if wsum > 0 and (grows[i] or 0) > 0 then
      -- integer shares; the last grower takes the rounding remainder
      local share = math.floor(left * grows[i] / wsum)
      given = given + share
      local last = true
      for j = i + 1, n do if (grows[j] or 0) > 0 then last = false end end
      if last then share = share + (left - given) end
      s = s + share
    end
    pos[i], size[i] = x, s
    x = x + s + gap
  end
  return pos, size, wsum > 0 and math.max(avail, natural) or natural
end

-- ox.row(ui, items, {x, y, w, h, spacing, padding, align, cross}) -> w, h
-- ox.col(ui, items, ...)   (same, vertical)
-- items: { w = px | nil, h = px | nil, grow = weight, text = s (measured; text opts
--          color/size/font/bold), draw = function(ui, x, y, w, h) end }
--   cross = "stretch" (default) | "start" | "center" | "end"; falsy items skipped.
local function flex(ui, items, o, vertical)
  o = o or {}
  local list = {}
  for _, it in ipairs(items) do if it then list[#list + 1] = it end end
  local main, cross = {}, {}
  local grows = {}
  for i, it in ipairs(list) do
    local w, h = it.w, it.h
    if it.text and (not w or not h) then
      local tw, th = ui:measure(it.text, it)
      w, h = w or tw, h or th
    end
    if vertical then main[i] = h or 0 else main[i] = w or 0 end
    if vertical then cross[i] = w else cross[i] = h end
    grows[i] = it.grow
  end
  local pad = o.padding or 0
  local x0, y0 = o.x or 0, o.y or 0
  local avail_main, avail_cross
  if vertical then avail_main, avail_cross = o.h, o.w else avail_main, avail_cross = o.w, o.h end
  local pos, size, total = ox.layout(main, grows, avail_main, o)
  local cmax = 0
  for i = 1, #list do cmax = math.max(cmax, cross[i] or 0) end
  avail_cross = avail_cross or (cmax + 2 * pad)
  local inner = avail_cross - 2 * pad
  for i, it in ipairs(list) do
    local c = cross[i]
    local cpos = pad
    local mode = it.cross or o.cross or "stretch"
    if mode == "stretch" or not c then c = inner
    elseif mode == "center" then cpos = pad + math.floor((inner - c) / 2)
    elseif mode == "end" then cpos = pad + inner - c end
    local x, y, w, h
    if vertical then x, y, w, h = x0 + cpos, y0 + pos[i], c, size[i]
    else x, y, w, h = x0 + pos[i], y0 + cpos, size[i], c end
    if it.draw then it.draw(ui, x, y, w, h)
    elseif it.text then ox.textc(ui, x, y, h, it.text, it) end
  end
  if vertical then return avail_cross, total end
  return total, avail_cross
end
function ox.row(ui, items, o) return flex(ui, items, o, false) end
function ox.col(ui, items, o) return flex(ui, items, o, true) end

-- ── widgets ─────────────────────────────────────────────────────────────────
-- Default colours; override fields (ox.theme.accent = "#...") or pass per call.
ox.theme = {
  fg = "#d0d0d0", bg = "#202020", hover = "#303030", pressed = "#404040",
  accent = "#3dff7f", track = "#3a3a3a", knob = "#f0f0f0", radius = 4,
}
local function th(o, k) local v = o[k]; if v == nil then v = ox.theme[k] end; return v end

-- ox.button(ui, x, y, w, h, {label, icon, icon_size, bg, hover, pressed, color,
--           radius, size, font, bold, on_click = fn(btn)}) -> hovered
function ox.button(ui, x, y, w, h, o)
  o = o or {}
  local hov = ui:hover(x, y, w, h)
  local bg = (hov and ui.down and th(o, "pressed")) or (hov and th(o, "hover")) or th(o, "bg")
  local r = th(o, "radius")
  if r > 0 then ui:rrect(x, y, w, h, r, bg) else ui:rect(x, y, w, h, bg) end
  local topts = { color = o.color or ox.theme.fg, size = o.size, font = o.font, bold = o.bold, maxw = w - 8 }
  local cw = 0
  local isz = o.icon and (o.icon_size or math.min(h - 6, 16)) or 0
  local tw, tht = 0, 0
  if o.label then tw, tht = ui:measure(o.label, topts) end
  cw = isz + tw + ((o.icon and o.label) and 6 or 0)
  local cx = x + math.floor((w - cw) / 2)
  if o.icon then
    ui:image(cx, y + math.floor((h - isz) / 2), isz, isz, o.icon)
    cx = cx + isz + (o.label and 6 or 0)
  end
  if o.label then ui:text(cx, y + math.floor((h - tht) / 2), o.label, topts) end
  if o.on_click then ui:area(x, y, w, h, { click = o.on_click }) end
  return hov
end

local function clamp01(v) return math.max(0, math.min(1, v)) end

-- ox.slider(ui, x, y, w, h, value, {min=0, max=1, step=(max-min)/20, track, accent,
--           knob, on_change = fn(v)})  drag with the left button, wheel steps
function ox.slider(ui, x, y, w, h, value, o)
  o = o or {}
  local lo, hi = o.min or 0, o.max or 1
  local step = o.step or (hi - lo) / 20
  local t = clamp01((value - lo) / (hi - lo))
  local th_ = math.max(2, math.floor(h / 4))
  local ty = y + math.floor((h - th_) / 2)
  local kr = math.floor(h / 2) - 1
  local tx, tw = x + kr, math.max(1, w - 2 * kr)
  ui:rrect(tx, ty, tw, th_, th_ / 2, th(o, "track"))
  if t > 0 then ui:rrect(tx, ty, tw * t, th_, th_ / 2, th(o, "accent")) end
  ui:circle(tx + tw * t, y + h / 2, kr, th(o, "knob"))
  if o.on_change then
    local function set(v)
      v = math.max(lo, math.min(hi, v))
      if v ~= value then value = v; o.on_change(v) end
    end
    ui:area(x, y, w, h, {
      drag = function(mx) set(lo + clamp01((mx - tx) / tw) * (hi - lo)) end,
      wheel = function(d) set(value + (d == "up" and step or -step)) end,
    })
  end
end

-- ox.toggle(ui, x, y, w, h, on, {accent, track, knob, on_change = fn(new)})
function ox.toggle(ui, x, y, w, h, on, o)
  o = o or {}
  ui:rrect(x, y, w, h, h / 2, on and th(o, "accent") or th(o, "track"))
  local r = h / 2 - 2
  ui:circle(on and (x + w - 2 - r) or (x + 2 + r), y + h / 2, r, th(o, "knob"))
  if o.on_change then ui:area(x, y, w, h, { click = function() o.on_change(not on) end }) end
end

-- ox.progress(ui, x, y, w, h, value 0..1, {accent, track, radius})
function ox.progress(ui, x, y, w, h, value, o)
  o = o or {}
  local r = o.radius or math.min(th(o, "radius"), h / 2)
  ui:rrect(x, y, w, h, r, th(o, "track"))
  local f = clamp01(value or 0)
  if f > 0 then ui:rrect(x, y, math.max(2 * r, w * f), h, r, th(o, "accent")) end
end

-- ox.scroll(ui, x, y, w, h, content_h, state, draw(ui, x, y_shifted), {step=40, bar=true})
-- Clips to the viewport, scrolls with the wheel; `state.offset` persists.
-- Areas outside the viewport are clipped away too. Note: ends with ui:clip()
-- (clips don't nest).
function ox.scroll(ui, x, y, w, h, content_h, state, draw, o)
  o = o or {}
  local maxo = math.max(0, content_h - h)
  state.offset = math.max(0, math.min(maxo, state.offset or 0))
  if maxo > 0 then
    -- registered before the content so wheel handlers inside it win
    local step = o.step or 40
    ui:area(x, y, w, h, { wheel = function(d)
      state.offset = math.max(0, math.min(maxo, state.offset + (d == "down" and step or -step)))
    end })
  end
  ui:clip(x, y, w, h)
  draw(ui, x, y - state.offset)
  ui:clip()
  if maxo > 0 and o.bar ~= false then
    local bh = math.max(12, h * h / content_h)
    local by = y + (h - bh) * state.offset / maxo
    ui:rrect(x + w - 4, by, 3, bh, 1.5, o.bar_color or ox.theme.track)
  end
end

