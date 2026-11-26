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

-- ── anchors ─────────────────────────────────────────────────────────────────
-- ox.place(parent, {left, right, top, bottom, hcenter, vcenter, center, fill, w, h, margin, margins = {l, t, r, b}})
--   -> x, y, w, h    (QML anchors). parent is {x, y, w, h} (or x, y, w, h numbers via ox.place(x, y, w, h, o)).
-- left / right / top / bottom are distances from that parent edge; giving both of a pair stretches; hcenter /
-- vcenter (true or an offset) centre on that axis; center = true does both; fill = true is all four at `margin`.
-- ox.inset({x, y, w, h}, l, t?, r?, b?) -> rect;  ox.split_rect(rect, "h" | "v", at) -> a, b (at: px or 0..1 fraction)
function ox.place(px, py, pw, ph, o)
  if type(px) == "table" then o, px, py, pw, ph = py, px.x or px[1], px.y or px[2], px.w or px[3], px.h or px[4] end
  o = o or {}
  local m = o.margin or 0
  local ml, mt, mr, mb = m, m, m, m
  if o.margins then ml, mt, mr, mb = o.margins[1] or m, o.margins[2] or m, o.margins[3] or m, o.margins[4] or m end
  local L, R, T, B = o.left, o.right, o.top, o.bottom
  if o.fill then L, R, T, B = L or 0, R or 0, T or 0, B or 0 end
  local w, h = o.w, o.h
  local x, y
  -- horizontal
  if L and R then x, w = px + L + ml, pw - L - R - ml - mr
  elseif L then x = px + L + ml; w = w or 0
  elseif R then w = w or 0; x = px + pw - R - mr - w
  else
    w = w or 0
    local hc = o.hcenter or o.center
    x = px + (pw - w) / 2 + (type(hc) == "number" and hc or 0)
  end
  -- vertical
  if T and B then y, h = py + T + mt, ph - T - B - mt - mb
  elseif T then y = py + T + mt; h = h or 0
  elseif B then h = h or 0; y = py + ph - B - mb - h
  else
    h = h or 0
    local vc = o.vcenter or o.center
    y = py + (ph - h) / 2 + (type(vc) == "number" and vc or 0)
  end
  return x, y, math.max(0, w), math.max(0, h)
end
function ox.inset(r, l, t, rr, b)
  t, rr, b = t or l, rr or l, b or t or l
  return { x = r.x + l, y = r.y + t, w = math.max(0, r.w - l - rr), h = math.max(0, r.h - t - b) }
end
function ox.split_rect(r, dir, at)
  local total = dir == "v" and r.h or r.w
  local a = (at > 0 and at < 1) and math.floor(total * at + 0.5) or math.max(0, math.min(total, at))
  if dir == "v" then return { x = r.x, y = r.y, w = r.w, h = a }, { x = r.x, y = r.y + a, w = r.w, h = r.h - a } end
  return { x = r.x, y = r.y, w = a, h = r.h }, { x = r.x + a, y = r.y, w = r.w - a, h = r.h }
end

-- ── layout ──────────────────────────────────────────────────────────────────
-- Items for ox.hbox:
--   "text"
--   { text=, color=, bold=, size=, font=, maxw=, bg=, hover_bg=, hover_color=, pad=, on={click=,wheel=} }
--   { gap = px }
--   { image = path|icon, size = px, on = ... }
--   { group = {items...}, spacing=, pad=, bg=, on=... }
--   { draw = function(ui, x, y, h) ... end, w = px }
--   any item: tooltip = "text" (shown after a hover delay; pass
--   tooltip_parent = panel to ox.hbox so it can extend outside the panel)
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
  if it.tooltip then ox.tooltip(ui, x, y, w, h, it.tooltip, { parent = d.tip_parent }) end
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
  local d = { color = o.color, size = o.size, font = o.font, tip_parent = o.tooltip_parent }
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
-- ox.watch(path, fn(contents), ms=1000): call fn now and whenever the file
-- changes. Uses inotify (instant, no polling); /proc, /sys and anything
-- inotify can't watch fall back to polling every `ms`.
local inotify_ids = {}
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
  local p = tostring(path)
  if ox._inotify and not p:match("^/proc/") and not p:match("^/sys/") then
    -- compare whole contents: edits within one second can keep mtime and size
    local last_data = ox.read(path)
    local poll_id
    local function changed(why)
      if why == "lost" then
        -- the watched directory went away: keep going by polling
        poll_id = ox.every(ms or 1000, check)
        return
      end
      local data = ox.read(path)
      if data ~= last_data then
        last_data = data
        local st = ox.stat(path)
        last = st and (st.mtime .. ":" .. st.size) or "missing"
        fn(data)
      end
    end
    local id = ox._inotify(path, changed)
    if id then
      inotify_ids[id] = function() if poll_id then ox.cancel(poll_id) end end
      return id
    end
  end
  return ox.every(ms or 1000, check)
end
local native_cancel = ox.cancel
function ox.cancel(id)
  local extra = inotify_ids[id]
  if extra then
    inotify_ids[id] = nil
    extra()
    return ox._inotify_cancel(id)
  end
  return native_cancel(id)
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

-- ox.smooth(st, key, target, ms = 150, {ease, redraw}) -> current  (QML `Behavior on x`)
-- Call it from draw with the value you want; it returns where the value is
-- right now, easing toward `target` over `ms` whenever the target changes.
-- Drives its own redraws (a 16 ms timer while moving); reactive panels pass
-- `redraw = fn`. The first call returns `target` (no animation on appear).
--   local x = ox.smooth(st, "x", open and 200 or 0)
--   ui:mix colour: ox.mix(a, b, ox.smooth(st, "hover", hovered and 1 or 0, 120))
function ox.smooth(st, key, target, ms, o)
  o = o or {}
  local m = st._smooth
  if not m then m = {}; st._smooth = m end
  local e = m[key]
  if not e then e = { v = target, to = target }; m[key] = e; return target end
  if e.to ~= target and e.t0 and (ox.now() - e.t0) * 1000 < 20 and e.last_to == target then
    -- the target flips back and forth every frame (two widgets sharing a key): stop animating, just follow
    e.v, e.to, e.t0 = target, target, nil
  elseif e.to ~= target then
    e.last_to = e.to
    e.from, e.to, e.t0, e.ms = e.v, target, ox.now(), ms or 150
    if not e.timer then
      e.timer = ox.every(16, function()
        if o.redraw then o.redraw() end
        if (ox.now() - e.t0) * 1000 >= e.ms then ox.cancel(e.timer); e.timer = nil end
      end)
    end
  end
  if e.t0 then
    local t = math.min(1, (ox.now() - e.t0) * 1000 / e.ms)
    e.v = e.from + (e.to - e.from) * (o.ease or ox.ease.out_cubic)(t)
    if t >= 1 then e.v = e.to end
  end
  return e.v
end

-- ox.spring(st, key, target, {stiffness = 170, damping = 26, mass = 1, redraw}) -> current  (QML SpringAnimation)
-- Like ox.smooth, but physical: the value accelerates toward `target` and can overshoot / settle, and a new
-- target mid-flight keeps the current velocity (no jump). Drives its own redraws while moving. The first call
-- returns `target`. ox.spring_velocity(st, key) -> units / s.
function ox.spring(st, key, target, o)
  o = o or {}
  local m = st._spring
  if not m then m = {}; st._spring = m end
  local e = m[key]
  if not e then e = { v = target, vel = 0, to = target }; m[key] = e; return target end
  e.to = target
  local k, c, mass = o.stiffness or 170, o.damping or 26, math.max(1e-3, o.mass or 1)
  local now = ox.now()
  if e.t then
    -- semi-implicit Euler in ≤ 4 ms steps (stable for stiff springs and long frame gaps)
    local dt = math.min(0.1, math.max(0, now - e.t))
    while dt > 1e-6 do
      local h = math.min(dt, 0.004)
      local acc = (-k * (e.v - e.to) - c * e.vel) / mass
      e.vel = e.vel + acc * h
      e.v = e.v + e.vel * h
      dt = dt - h
    end
  end
  local scale = math.max(1e-3, math.abs(e.to) * 1e-4, o.epsilon or 0)
  if math.abs(e.v - e.to) < math.max(scale, 1e-3) and math.abs(e.vel) < 1e-2 then
    e.v, e.vel, e.t = e.to, 0, nil
    if e.timer then ox.cancel(e.timer); e.timer = nil end
    return e.v
  end
  e.t = now
  if not e.timer then
    e.timer = ox.every(16, function()
      -- nobody has asked for the value lately (the panel closed, the state was dropped): stop
      if not e.t or ox.now() - e.t > 0.25 then ox.cancel(e.timer); e.timer = nil; return end
      if o.redraw then o.redraw() end
    end)
  end
  return e.v
end
function ox.spring_velocity(st, key)
  local e = st._spring and st._spring[key]
  return e and e.vel or 0
end

-- ox.ease.bezier(x1, y1, x2, y2) -> fn(t): a CSS-style cubic-bezier easing curve (QML Easing.BezierSpline)
function ox.ease.bezier(x1, y1, x2, y2)
  local function bx(t) return 3 * (1 - t) ^ 2 * t * x1 + 3 * (1 - t) * t ^ 2 * x2 + t ^ 3 end
  local function by(t) return 3 * (1 - t) ^ 2 * t * y1 + 3 * (1 - t) * t ^ 2 * y2 + t ^ 3 end
  local function dbx(t) return 3 * (1 - t) ^ 2 * x1 + 6 * (1 - t) * t * (x2 - x1) + 3 * t ^ 2 * (1 - x2) end
  return function(x)
    if x <= 0 then return 0 elseif x >= 1 then return 1 end
    -- solve bx(t) = x: Newton, falling back to bisection
    local t = x
    for _ = 1, 8 do
      local d = dbx(t)
      if math.abs(d) < 1e-6 then break end
      local nt = t - (bx(t) - x) / d
      if nt < 0 or nt > 1 then break end
      t = nt
    end
    if math.abs(bx(t) - x) > 1e-5 then
      local lo, hi = 0, 1
      for _ = 1, 40 do
        t = (lo + hi) / 2
        if bx(t) < x then lo = t else hi = t end
      end
    end
    return by(t)
  end
end
ox.ease.in_out = ox.ease.bezier(0.42, 0, 0.58, 1)
ox.ease.standard = ox.ease.bezier(0.2, 0, 0, 1)        -- Material "emphasized"-ish
ox.ease.out_quint = function(t) return 1 - (1 - t) ^ 5 end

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

-- ox.row(ui, items, {x, y, w, h, spacing, padding = n | {x=, y=}, align, cross}) -> w, h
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
  -- padding = n (all sides) or { x = n, y = n }
  local px, py = o.padding or 0, o.padding or 0
  if type(o.padding) == "table" then px, py = o.padding.x or 0, o.padding.y or 0 end
  local pad = vertical and px or py   -- cross-axis padding
  local x0, y0 = o.x or 0, o.y or 0
  local avail_main, avail_cross
  if vertical then avail_main, avail_cross = o.h, o.w else avail_main, avail_cross = o.w, o.h end
  local pos, size, total = ox.layout(main, grows, avail_main,
    { spacing = o.spacing, align = o.align, n = #list, padding = vertical and py or px })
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

-- ox.grid(ui, items, {x, y, w, cols = 2, col_w = {px | nil, ...}, row_h, spacing = 0,
--         hspacing, vspacing, padding}) -> w, h   (QML GridLayout)
-- items fill row by row, like ox.row items ({h, text, draw, cross}); a column
-- is `col_w[i]` px wide or shares the remaining width equally. A row is as
-- tall as its tallest item (or `row_h`).
function ox.grid(ui, items, o)
  o = o or {}
  local list = {}
  for i = 1, (items.n or #items) do list[i] = items[i] or {} end   -- false / nil keep an empty cell (give `n` for trailing nils)
  local cols = math.max(1, math.floor(o.cols or 2))
  local hs, vs = o.hspacing or o.spacing or 0, o.vspacing or o.spacing or 0
  local pad = o.padding or 0
  local widths = {}
  for c = 1, cols do widths[c] = o.col_w and o.col_w[c] end
  local x0, y0 = (o.x or 0) + pad, (o.y or 0) + pad
  local total_w = (o.w or 0) - 2 * pad
  local fixed, free = 0, 0
  for c = 1, cols do if widths[c] then fixed = fixed + widths[c] else free = free + 1 end end
  local share = free > 0 and math.max(0, math.floor((total_w - fixed - hs * (cols - 1)) / free)) or 0
  for c = 1, cols do widths[c] = widths[c] or share end
  local y = y0
  for r = 1, math.ceil(#list / cols) do
    local rh = o.row_h or 0
    if not o.row_h then
      for c = 1, cols do
        local it = list[(r - 1) * cols + c]
        if it then
          local h = it.h
          if not h and it.text then h = select(2, ui:measure(it.text, it)) end
          rh = math.max(rh, h or 0)
        end
      end
    end
    local x = x0
    for c = 1, cols do
      local it = list[(r - 1) * cols + c]
      if it then
        if it.draw then it.draw(ui, x, y, widths[c], rh)
        elseif it.text then ox.textc(ui, x, y, rh, it.text, it) end
      end
      x = x + widths[c] + hs
    end
    y = y + rh + vs
  end
  local rows = math.ceil(#list / cols)
  return (o.w or (x0 - pad + fixed + share * free + hs * (cols - 1))), (rows > 0 and (y - vs - y0) or 0) + 2 * pad
end

-- ox.flow(ui, items, {x, y, w, spacing = 4, row_spacing}) -> w, h   (QML Flow)
-- Items have a width (`w`, or measured from `text`) and height; they run left
-- to right and wrap to a new line when the next one would overflow `w`.
function ox.flow(ui, items, o)
  o = o or {}
  local sp = o.spacing or 4
  local rsp = o.row_spacing or sp
  local x0, y0, maxw = o.x or 0, o.y or 0, o.w or math.huge
  local x, y, rh = 0, 0, 0
  for _, it in ipairs(items) do
    if it then
      local w, h = it.w, it.h
      if it.text and (not w or not h) then
        local tw, th = ui:measure(it.text, it)
        w, h = w or tw, h or th
      end
      w, h = w or 0, h or 0
      if x > 0 and x + w > maxw then x, y, rh = 0, y + rh + rsp, 0 end
      if it.draw then it.draw(ui, x0 + x, y0 + y, w, h)
      elseif it.text then ox.textc(ui, x0 + x, y0 + y, h, it.text, it) end
      x = x + w + sp
      rh = math.max(rh, h)
    end
  end
  return math.min(maxw, o.w or math.max(0, x - sp)), y + rh
end

-- ── widgets ─────────────────────────────────────────────────────────────────
-- Default colours; override fields (ox.theme.accent = "#...") or pass per call.
ox.theme = {
  fg = "#d0d0d0", bg = "#202020", hover = "#303030", pressed = "#404040",
  accent = "#3dff7f", track = "#3a3a3a", knob = "#f0f0f0", radius = 4,
}
-- ox.themes: presets for ox.theme. ox.theme_apply("tokyonight") copies one into
-- ox.theme (and returns it); ox.themes.mine = { ... } adds your own.
ox.themes = {
  default = { fg = "#d0d0d0", bg = "#202020", hover = "#303030", pressed = "#404040", accent = "#3dff7f", track = "#3a3a3a", knob = "#f0f0f0", radius = 4 },
  tokyonight = { fg = "#c0caf5", bg = "#24283b", hover = "#2f354f", pressed = "#3b4261", accent = "#7aa2f7", track = "#3b4261", knob = "#f0f0f0", radius = 4 },
  gruvbox = { fg = "#ebdbb2", bg = "#282828", hover = "#3c3836", pressed = "#504945", accent = "#fabd2f", track = "#504945", knob = "#fbf1c7", radius = 4 },
  nord = { fg = "#d8dee9", bg = "#2e3440", hover = "#3b4252", pressed = "#434c5e", accent = "#88c0d0", track = "#434c5e", knob = "#eceff4", radius = 4 },
  catppuccin = { fg = "#cdd6f4", bg = "#1e1e2e", hover = "#313244", pressed = "#45475a", accent = "#cba6f7", track = "#45475a", knob = "#f5e0dc", radius = 6 },
  light = { fg = "#2e3440", bg = "#eceff4", hover = "#e0e4ec", pressed = "#d0d6e2", accent = "#5e81ac", track = "#c8cfdc", knob = "#ffffff", radius = 4 },
}
function ox.theme_apply(name)
  local t = ox.themes[name]
  if not t then error("unknown theme '" .. tostring(name) .. "'", 2) end
  for k, v in pairs(t) do ox.theme[k] = v end
  return ox.theme
end

local function th(o, k) local v = o[k]; if v == nil then v = ox.theme[k] end; return v end
-- `disabled = true` on a widget: drawn dimmed, no input, not focusable (QML `enabled: false`)
-- animation state of widgets that glide (opt-in `animate = true`), keyed by id or position
local glide_state = {}
-- `animate = true` needs an `id` unique across all panels (add `scope = "panel-name"` to
-- separate equal ids); without one the widget is drawn without animation, so two
-- widgets can never fight over one animation entry.
local function glide(o, key, target)
  if not o.id then return target end
  return ox.smooth(glide_state, (o.scope or "") .. "|" .. o.id .. key, target, o.animate_ms or 140, { redraw = o.redraw })
end
local function unfocus(o, id)   -- a disabled widget must not keep keyboard focus
  if o.focus and o.focus:is(id) then o.focus.current = nil end
end
local function dim(c)
  local ok, r = pcall(ox.mix, c, ox.theme.bg, 0.55)
  return ok and r or c
end

-- ── keyboard focus ──────────────────────────────────────────────────────────
-- local F = ox.focus()                       -- one per panel
-- draw:  F:begin()  then widgets with { focus = F, id = "..." } register
--        themselves in drawing order (custom ones: F:item(id, activate, adjust))
-- key:   if F:key(name, mods) then return end
-- Tab / Shift+Tab cycle, Return / space activate, arrows adjust (sliders).
-- F.current is the focused id (nil = none); F:is(id) for your own drawing.
function ox.focus()
  local F = { order = {}, acts = {}, adjusts = {}, current = nil }
  function F:begin() self.order, self.acts, self.adjusts = {}, {}, {} end
  function F:item(id, activate, adjust)
    self.order[#self.order + 1] = id
    self.acts[id], self.adjusts[id] = activate, adjust
  end
  function F:is(id) return self.current ~= nil and self.current == id end
  function F:set(id) self.current = id end
  local function move(self, d)
    local n = #self.order
    if n == 0 then return end
    local at
    for i, id in ipairs(self.order) do if id == self.current then at = i end end
    at = at and ((at - 1 + d) % n + 1) or (d > 0 and 1 or n)
    self.current = self.order[at]
  end
  function F:key(name, mods)
    mods = mods or {}
    if name == "Tab" or name == "ISO_Left_Tab" then
      move(self, (mods.shift or name == "ISO_Left_Tab") and -1 or 1)
      return true
    end
    local id = self.current
    if id == nil then return false end
    if (name == "Return" or name == "KP_Enter" or name == "space") and self.acts[id] then
      self.acts[id]()
      return true
    end
    local adj = self.adjusts[id]
    if adj then
      if name == "Left" or name == "Down" then adj(-1, name); return true end
      if name == "Right" or name == "Up" then adj(1, name); return true end
    end
    return false
  end
  -- focus ring around a widget's box
  function F:ring(ui, id, x, y, w, h, r)
    if self:is(id) then ui:rrect(x - 2, y - 2, w + 4, h + 4, (r or ox.theme.radius) + 2, ox.theme.accent, 1.5) end
  end
  return F
end

-- ── shortcuts ───────────────────────────────────────────────────────────────
-- local keys = ox.shortcuts{ ["ctrl+q"] = ox.quit, ["ctrl+shift+s"] = save, F5 = reload }
-- key = function(name, text, mods) if keys(name, text, mods) then return end ... end
-- Modifiers: ctrl shift alt super (any order, case-insensitive); the key is the
-- key name from the `key` handler ("a", "Left", "F5", "Escape"; names match in any
-- case; "shift+Tab" works; shifted symbols arrive as their own key names, e.g. "exclam"). A handler runs only when exactly those modifiers are held;
-- returning false from it lets the key through. QML `Shortcut { sequence }`.
local function parse_shortcut(spec)
  local want = { ctrl = false, shift = false, alt = false, super = false }
  local key
  if #spec > 1 and spec:sub(-1) == "+" then key, spec = "+", spec:sub(1, -2) end   -- "ctrl++"
  for part in spec:gmatch("[^+]+") do
    local lp = part:lower()
    if want[lp] ~= nil then want[lp] = true
    elseif lp == "meta" or lp == "win" then want.super = true
    elseif lp == "control" then want.ctrl = true
    else key = part end
  end
  return want, key
end
function ox.shortcuts(map)
  local list, seen = {}, {}
  local specs = {}
  for spec in pairs(map) do specs[#specs + 1] = spec end
  table.sort(specs)   -- deterministic when two specs normalise to the same shortcut: the first wins
  for _, spec in ipairs(specs) do
    local want, key = parse_shortcut(spec)
    if key then
      local norm = (want.ctrl and "c" or "-") .. (want.shift and "s" or "-") .. (want.alt and "a" or "-")
        .. (want.super and "m" or "-") .. key:lower()
      if not seen[norm] then
        seen[norm] = true
        list[#list + 1] = { want = want, lkey = key:lower(), fn = map[spec] }
      end
    end
  end
  return function(name, _, mods)
    mods = mods or {}
    local lname = name:lower()
    local shift = mods.shift or false
    if name == "ISO_Left_Tab" then lname, shift = "tab", true end   -- Shift+Tab arrives as ISO_Left_Tab
    for _, sc in ipairs(list) do
      if sc.want.ctrl == (mods.ctrl or false) and sc.want.shift == shift
         and sc.want.alt == (mods.alt or false) and sc.want.super == (mods.super or false)
         and lname == sc.lkey then
        if sc.fn() ~= false then return true end
      end
    end
    return false
  end
end
-- "ctrl+q" -> "Ctrl+Q" (for the `shortcut` field of ox.menu items)
function ox.shortcut_label(spec)
  local out = {}
  for part in spec:gmatch("[^+]+") do
    local lp = part:lower()
    out[#out + 1] = (lp == "ctrl" or lp == "control") and "Ctrl" or lp == "shift" and "Shift" or lp == "alt" and "Alt"
      or (lp == "super" or lp == "meta" or lp == "win") and "Super" or (#part == 1 and part:upper() or part)
  end
  return table.concat(out, "+")
end

-- ox.button(ui, x, y, w, h, {label, icon, icon_size, bg, hover, pressed, color,
--           radius, size, font, bold, on_click = fn(btn), disabled, tooltip = "text",
--           parent = panel (tooltip popup, see ox.tooltip)}) -> hovered
function ox.button(ui, x, y, w, h, o)
  o = o or {}
  local off = o.disabled
  if off then unfocus(o, o.id or o.label or o.icon) end
  local hov = not off and ui:hover(x, y, w, h)
  -- a custom bg without custom hover/pressed colours gets lightened variants,
  -- so state colours (e.g. "active") stay recognisable under the pointer
  local hover, pressed = o.hover, o.pressed
  if o.bg and type(o.bg) == "string" and #o.bg == 7 then
    hover = hover or ox.mix(o.bg, "#ffffff", 0.12)
    pressed = pressed or ox.mix(o.bg, "#ffffff", 0.22)
  end
  local bg = (hov and ui.down and (pressed or ox.theme.pressed)) or (hov and (hover or ox.theme.hover)) or th(o, "bg")
  if off and o.bg then bg = dim(o.bg) end   -- a coloured (e.g. accent) button dims too
  local r = th(o, "radius")
  if r > 0 then ui:rrect(x, y, w, h, r, bg) else ui:rect(x, y, w, h, bg) end
  local topts = { color = off and dim(o.color or ox.theme.fg) or (o.color or ox.theme.fg), size = o.size, font = o.font, bold = o.bold, maxw = w - 8 }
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
  if o.tooltip then ox.tooltip(ui, x, y, w, h, o.tooltip, { parent = o.parent, delay = o.tooltip_delay }) end
  if o.on_click and not off then ui:area(x, y, w, h, { click = o.on_click }) end
  if o.focus and not off then
    local id = o.id or o.label or o.icon
    o.focus:item(id, o.on_click and function() o.on_click("left") end)
    o.focus:ring(ui, id, x, y, w, h, r)
  end
  return hov
end

local function clamp01(v) return math.max(0, math.min(1, v)) end

-- ox.slider(ui, x, y, w, h, value, {min=0, max=1, step=(max-min)/20, track, accent,
--           knob, vertical = false (min at the bottom), snap = false (drag snaps to `step`), on_change = fn(v)})  drag with the left button, wheel steps
function ox.slider(ui, x, y, w, h, value, o)
  o = o or {}
  local lo, hi = o.min or 0, o.max or 1
  local step = o.step or (hi - lo) / 20
  local t = clamp01((value - lo) / (hi - lo))
  local vert = o.vertical
  local off = o.disabled
  if off then unfocus(o, o.id or "slider") end
  local th = off and function(oo, k) return dim(oo[k] or ox.theme[k]) end or th
  -- thickness / knob radius across the short axis, track along the long one
  local short = vert and w or h
  local th_ = math.max(2, math.floor(short / 4))
  local kr = math.floor(short / 2) - 1
  local tx, ty, tw, tl
  if vert then
    tx, ty = x + math.floor((w - th_) / 2), y + kr
    tl = math.max(1, h - 2 * kr)
    ui:rrect(tx, ty, th_, tl, th_ / 2, th(o, "track"))
    if t > 0 then ui:rrect(tx, ty + tl * (1 - t), th_, tl * t, th_ / 2, th(o, "accent")) end
    ui:circle(x + w / 2, ty + tl * (1 - t), kr, th(o, "knob"))
  else
    tx, ty = x + kr, y + math.floor((h - th_) / 2)
    tl = math.max(1, w - 2 * kr)
    ui:rrect(tx, ty, tl, th_, th_ / 2, th(o, "track"))
    if t > 0 then ui:rrect(tx, ty, tl * t, th_, th_ / 2, th(o, "accent")) end
    ui:circle(tx + tl * t, y + h / 2, kr, th(o, "knob"))
  end
  if o.on_change and not off then
    local function set(v)
      v = math.max(lo, math.min(hi, v))
      if v ~= value then value = v; o.on_change(v) end
    end
    ui:area(x, y, w, h, {
      drag = function(mx, my)
        local v
        if vert then v = lo + (1 - clamp01((my - ty) / tl)) * (hi - lo)
        else v = lo + clamp01((mx - tx) / tl) * (hi - lo) end
        if o.snap and step > 0 then
          local near = math.min(hi, lo + math.floor((v - lo) / step + 0.5) * step)
          v = (hi - v < v - near) and hi or near   -- the end stays reachable when step doesn't divide the range
        end
        set(v)
      end,
      wheel = function(d) set(value + (d == "up" and step or -step)) end,
    })
    if o.focus then
      local id = o.id or "slider"
      o.focus:item(id, nil, function(dir) set(value + dir * step) end)
      o.focus:ring(ui, id, x, y, w, h, short / 2)
    end
  end
end

-- ox.rangeslider(ui, x, y, w, h, st, {min = 0, max = 1, step = (max-min)/20, minimum_gap = 0,
--                accent, track, knob, on_change = fn(lo, hi), disabled})   (QML RangeSlider)
-- st = { lo = .., hi = .. }; a press grabs the nearer handle (the lower one on a tie
-- at the same spot unless the pointer is right of it); dragging moves only that handle.
function ox.rangeslider(ui, x, y, w, h, st, o)
  o = o or {}
  local lo_b, hi_b = o.min or 0, o.max or 1
  local step = o.step or (hi_b - lo_b) / 20
  local gap = o.minimum_gap or 0
  st.lo = math.max(lo_b, math.min(hi_b, st.lo or lo_b))
  st.hi = math.max(st.lo, math.min(hi_b, st.hi or hi_b))
  local off = o.disabled
  if off then unfocus(o, o.id or "rangeslider") end
  local tc = function(k) return off and dim(th(o, k)) or th(o, k) end
  local th_ = math.max(2, math.floor(h / 4))
  local ty = y + math.floor((h - th_) / 2)
  local kr = math.floor(h / 2) - 1
  local tx, tw = x + kr, math.max(1, w - 2 * kr)
  local function pos(v) return tx + tw * clamp01((v - lo_b) / (hi_b - lo_b)) end
  ui:rrect(tx, ty, tw, th_, th_ / 2, tc("track"))
  ui:rect(pos(st.lo), ty, math.max(0, pos(st.hi) - pos(st.lo)), th_, tc("accent"))
  ui:circle(pos(st.lo), y + h / 2, kr, tc("knob"))
  ui:circle(pos(st.hi), y + h / 2, kr, tc("knob"))
  if off then return end
  local function snap(v)
    if v >= hi_b - 1e-9 then return hi_b end
    return math.min(hi_b, lo_b + math.floor((v - lo_b) / step + 0.5) * step)
  end
  local function set(which, v)
    v = math.max(lo_b, math.min(hi_b, v))
    if which == "lo" then v = math.min(v, st.hi - gap) else v = math.max(v, st.lo + gap) end
    if v ~= st[which] then st[which] = v; if o.on_change then o.on_change(st.lo, st.hi) end end
  end
  ui:area(x, y, w, h, {
    drag = function(mx)
      local v = lo_b + clamp01((mx - tx) / tw) * (hi_b - lo_b)
      if not st._grab then
        -- nearer handle; with both on one spot the first movement decides which one it is
        local dl, dh = math.abs(v - st.lo), math.abs(v - st.hi)
        if st.lo == st.hi then
          if v > st.lo then st._grab = "hi" elseif v < st.lo then st._grab = "lo" else return end
        else
          st._grab = dl <= dh and "lo" or "hi"
        end
      end
      set(st._grab, snap(v))
    end,
    release = function() st._grab = nil end,
    wheel = function(d) set(st._grab or "hi", st[st._grab or "hi"] + (d == "up" and step or -step)) end,
  })
  if o.focus then
    local id = o.id or "rangeslider"
    o.focus:item(id, function() st._which = st._which == "hi" and "lo" or "hi" end,
      function(dir) local k = st._which or "hi"; set(k, st[k] + dir * step) end)
    o.focus:ring(ui, id, x, y, w, h, h / 2)
  end
end

-- ox.toggle(ui, x, y, w, h, on, {accent, track, knob, on_change = fn(new), animate = false, id})
function ox.toggle(ui, x, y, w, h, on, o)
  o = o or {}
  local off = o.disabled
  if off then unfocus(o, o.id or "toggle") end
  local c = function(k) return off and dim(th(o, k)) or th(o, k) end
  local r = h / 2 - 2
  if o.animate then
    local t = glide(o, ":toggle", on and 1 or 0)   -- 0 = off, 1 = on: knob slides, colour fades
    local ok, mixed = pcall(ox.mix, c("track"), c("accent"), t)   -- ox.mix only knows #rrggbb
    ui:rrect(x, y, w, h, h / 2, ok and mixed or (t >= 0.5 and c("accent") or c("track")))
    ui:circle(x + 2 + r + (w - 4 - 2 * r) * t, y + h / 2, r, c("knob"))
  else
    ui:rrect(x, y, w, h, h / 2, on and c("accent") or c("track"))
    ui:circle(on and (x + w - 2 - r) or (x + 2 + r), y + h / 2, r, c("knob"))
  end
  if o.on_change and not off then ui:area(x, y, w, h, { click = function() o.on_change(not on) end }) end
  if o.focus and o.on_change and not off then
    local id = o.id or "toggle"
    o.focus:item(id, function() o.on_change(not on) end)
    o.focus:ring(ui, id, x, y, w, h, h / 2)
  end
end

-- ox.checkbox(ui, x, y, w, h, checked, {label, size = 16, color, accent, on_change = fn(new),
--             focus, id})   -- the whole w x h box is clickable (label included)
-- ox.radio(ui, x, y, w, h, selected, {label, on_select = fn(), ...}) -- round, selects only
local function check_like(ui, x, y, w, h, on, o, round, act)
  local off = o.disabled
  if off then act = nil; unfocus(o, o.id or o.label or (round and "radio" or "checkbox")) end
  local th = off and function(oo, k) return dim(oo[k] or ox.theme[k]) end or th
  local sz = math.min(o.size or 16, h)
  local by = y + math.floor((h - sz) / 2)
  local hov = not off and ui:hover(x, y, w, h)
  local accent = th(o, "accent")
  if round then
    ui:circle(x + sz / 2, by + sz / 2, sz / 2, hov and th(o, "hover") or th(o, "track"))
    if on then ui:circle(x + sz / 2, by + sz / 2, sz / 4 + 1, accent)
    else ui:circle(x + sz / 2, by + sz / 2, sz / 2 - 1.5, th(o, "bg")) end
  else
    local r = math.min(th(o, "radius"), sz / 4)
    ui:rrect(x, by, sz, sz, r, on and accent or th(o, "track"))
    if not on then ui:rrect(x + 1.5, by + 1.5, sz - 3, sz - 3, math.max(0, r - 1), hov and th(o, "hover") or th(o, "bg")) end
    if on == "partial" then
      ui:rect(x + sz * 0.25, by + sz / 2 - 1, sz * 0.5, 2, th(o, "bg"))   -- the dash of a tristate box
    elseif on then
      local p = sz / 16
      ui:polyline({ x + 3.5 * p, by + 8.5 * p, x + 6.5 * p, by + 11.5 * p, x + 12.5 * p, by + 4.5 * p }, th(o, "bg"), 2)
    end
  end
  if o.label then
    local _, lh = ui:measure(o.label, { size = o.size_text })
    ui:text(x + sz + 8, y + math.floor((h - lh) / 2), o.label,
      { color = off and dim(o.color or ox.theme.fg) or (o.color or ox.theme.fg), size = o.size_text, maxw = w - sz - 8 })
  end
  if o.tooltip then ox.tooltip(ui, x, y, w, h, o.tooltip, { parent = o.parent, delay = o.tooltip_delay }) end
  if act then
    ui:area(x, y, w, h, { click = function() act() end })
    if o.focus then
      local id = o.id or o.label or (round and "radio" or "checkbox")
      o.focus:item(id, act)
      o.focus:ring(ui, id, x, by, sz, sz, round and sz / 2 or 3)
    end
  end
end
-- checked = true | false | "partial" (tristate: shows a dash; a click turns it fully on)
function ox.checkbox(ui, x, y, w, h, checked, o)
  o = o or {}
  check_like(ui, x, y, w, h, checked, o, false,
    o.on_change and function() o.on_change(checked == "partial" and true or not checked) end)
end
function ox.radio(ui, x, y, w, h, selected, o)
  o = o or {}
  check_like(ui, x, y, w, h, selected, o, true, o.on_select and function() if not selected then o.on_select() end end)
end

-- ox.dropdown(ui, x, y, w, h, st, {parent = panel, items = {"a", "b"} or {{label, value}, ...},
--             on_change = fn(value, i), placeholder, focus, id, <ox.menu colours>})
-- st = {value = ...} persists the selection (compared with == against item values,
-- a plain string item is its own value). Opens an ox.menu under the button with
-- a checkmark on the current item; Return/space toggle it, Up/Down change it
-- while the dropdown is focused but closed.
function ox.dropdown(ui, x, y, w, h, st, o)
  local function norm(it)
    if type(it) == "table" then
      local v = it.value
      if v == nil then v = it.label end
      return it.label or tostring(it.value), v
    end
    return tostring(it), it
  end
  local items = o.items
  if type(items) == "function" then items = items() end
  local cur_i
  for i, it in ipairs(items) do
    local _, v = norm(it)
    if v == st.value then cur_i = i end
  end
  local function step(from, dir)   -- next enabled item in `dir` (stays put at the ends)
    local i = from
    while true do
      i = i + dir
      if i < 1 or i > #items then return from end
      local it = items[i]
      if not (type(it) == "table" and it.disabled) then return i end
    end
  end
  local function choose(i)
    if i < 1 or i > #items or (type(items[i]) == "table" and items[i].disabled) then return end
    local _, v = norm(items[i])
    if v ~= st.value then
      st.value = v
      if o.on_change then o.on_change(v, i) end
    end
  end
  if st._menu and st._w ~= w then st._menu.o.width, st._menu.w = w, w end   -- width changed: update, don't rebuild
  st._w = w
  if not st._menu then
    st._menu = ox.menu{
      parent = o.parent, width = w, row_h = o.row_h, bg = o.bg, fg = o.fg, hover = o.hover, accent = o.accent,
      anchor = "bottom left", gravity = "bottom right", offset = { 0, 2 },
      on_close = function() st._open = false end,
      items = function()
        local out = {}
        for i, it in ipairs(st._items) do
          local lab, v = norm(it)
          out[i] = { label = lab, checked = (v == st.value), disabled = type(it) == "table" and it.disabled or nil,
                     on_click = function() st._choose(i) end }
        end
        return out
      end,
    }
  end
  st._items, st._choose = items, choose
  local off = o.disabled
  if off then unfocus(o, o.id or "dropdown") end
  if off and st._menu.visible then st._menu:close() end
  local hov = not off and ui:hover(x, y, w, h)
  local open = st._menu.visible
  local r = th(o, "radius")
  ui:rrect(x, y, w, h, r, (open or hov) and th(o, "hover") or th(o, "track"))
  local label = cur_i and (norm(items[cur_i])) or o.placeholder or ""
  local color = cur_i and (o.color or ox.theme.fg) or "#808080"
  if off then color = dim(color) end
  ox.textc(ui, x + 8, y, h, label, { color = color, maxw = w - 28 })
  ox.textc(ui, x + w - 18, y, h, open and "▴" or "▾", { color = o.color or ox.theme.fg })
  if not off then ui:area(x, y, w, h, {
    click = function() st._menu:toggle({ x = x, y = y, w = w, h = h }) end,
    wheel = function(d) if cur_i then choose(step(cur_i, d == "up" and -1 or 1)) end end,
  }) end
  if o.focus and not off then
    local id = o.id or "dropdown"
    o.focus:item(id, function() st._menu:toggle({ x = x, y = y, w = w, h = h }) end,
      function(dir, key)
        if st._menu.visible or #items == 0 then return end
        if key == "Up" or key == "Down" then dir = -dir end   -- Up = the item above
        choose(step(cur_i or (dir > 0 and 0 or #items + 1), dir))
      end)
    o.focus:ring(ui, id, x, y, w, h, r)
  end
end

local busy_tick
local function keep_frames(o)   -- one pending 33 ms tick keeps animated widgets redrawing
  if busy_tick then return end
  busy_tick = ox.timer(33, function() busy_tick = nil; if o and o.redraw then o.redraw() end end)
end
-- ox.progress(ui, x, y, w, h, value 0..1 | nil, {accent, track, radius, speed, label = true | text | fn(v), label_color})  (nil = indeterminate)
function ox.progress(ui, x, y, w, h, value, o)
  o = o or {}
  local r = o.radius or math.min(th(o, "radius"), h / 2)
  ui:rrect(x, y, w, h, r, th(o, "track"))
  if value == nil then
    -- indeterminate (QML ProgressBar.indeterminate): a segment sweeps back and forth
    local seg = math.max(2 * r, w * 0.3)
    local t = (ox.now() * (o.speed or 0.8)) % 2
    local f = t < 1 and t or 2 - t
    f = f * f * (3 - 2 * f)
    ui:push_clip(x, y, w, h)
    ui:rrect(x + (w - seg) * f, y, seg, h, r, th(o, "accent"))
    ui:pop_clip()
    keep_frames(o)   -- keep frames coming while it is on screen (o.redraw for reactive panels)
    return
  end
  local f = clamp01(value or 0)
  if f > 0 then ui:rrect(x, y, math.max(2 * r, w * f), h, r, th(o, "accent")) end
  if o.label then   -- true = "NN%", or any string / fn(value) -> string, centred on the bar
    local text
    if o.label == true then text = string.format("%d%%", math.floor(f * 100 + 0.5))
    elseif type(o.label) == "function" then text = o.label(f)
    else text = o.label end
    if text ~= nil and text ~= false then
      text = tostring(text)
      local tw, thh = ui:measure(text, { size = o.size })
      ui:text(x + math.floor((w - tw) / 2), y + math.floor((h - thh) / 2), text, { color = o.label_color or ox.theme.fg, size = o.size })
    end
  end
end

-- ox.spinner(ui, x, y, size, {color, width = size / 8, speed = 1})   (QML BusyIndicator)
-- A rotating arc; redraws itself while visible (call it only while busy).
function ox.spinner(ui, x, y, size, o)
  o = o or {}
  local cx, cy = x + size / 2, y + size / 2
  local wdt = o.width or math.max(2, size / 8)
  local r = size / 2 - wdt / 2
  ui:circle(cx, cy, r, o.track or th(o, "track"), wdt)
  local a0 = (ox.now() * (o.speed or 1) * 2 * math.pi) % (2 * math.pi)
  local pts, n = {}, 14
  for i = 0, n do
    local a = a0 + (math.pi * 1.2) * i / n
    pts[#pts + 1], pts[#pts + 2] = cx + r * math.cos(a), cy + r * math.sin(a)
  end
  ui:polyline(pts, o.color or th(o, "accent"), wdt)
  keep_frames(o)
end

-- ox.scroll(ui, x, y, w, h, content_h, state, draw(ui, x, y_shifted), {step=40, bar=true,
--           smooth = false | true | ms (glide between wheel notches), redraw = fn (reactive panels)})
-- Clips to the viewport, scrolls with the wheel; `state.offset` persists.
-- Areas outside the viewport are clipped away too; nests inside other clips.
local function scroll_stop(state)   -- end a smooth glide (something else is moving the view)
  if state._cancel then state._cancel(); state._cancel = nil end
  state._target = nil
end
function ox.scroll(ui, x, y, w, h, content_h, state, draw, o)
  o = o or {}
  local maxo = math.max(0, content_h - h)
  state.offset = math.max(0, math.min(maxo, state.offset or 0))
  if maxo > 0 then
    -- registered before the content so wheel handlers inside it win
    local step = o.step or 40
    -- pixel-exact for touchpads, `step` per notch for wheels
    ui:area(x, y, w, h, { scroll = function(_, dy, notched)
      if notched and o.smooth then
        -- glide to the new target instead of jumping (repeated notches accumulate)
        local target = math.max(0, math.min(maxo, (state._target or state.offset) + dy * step))
        state._target = target
        if state._cancel then state._cancel() end
        local from = state.offset
        state._cancel = ox.animate(o.smooth == true and 150 or o.smooth, function(t)
          state.offset = from + (target - from) * t
          if o.redraw then o.redraw() end
        end, { done = function() state._target, state._cancel = nil, nil end })
        return
      end
      state._target = nil
      if state._cancel then state._cancel(); state._cancel = nil end
      state.offset = math.max(0, math.min(maxo, state.offset + (notched and dy * step or dy)))
    end })
  end
  ui:push_clip(x, y, w, h)
  draw(ui, x, y - state.offset)
  ui:pop_clip()
  if maxo > 0 and o.bar ~= false then
    local bh = math.max(12, h * h / content_h)
    local by = y + (h - bh) * state.offset / maxo
    local hot = state._bar_drag or ui:hover(x + w - 10, y, 10, h)
    ui:rrect(x + w - (hot and 5 or 4), by, hot and 4 or 3, bh, 2, hot and (o.bar_hot_color or ox.theme.pressed) or (o.bar_color or ox.theme.track))
    -- drag the thumb (or click the track): registered last, so it wins over the content
    ui:area(x + w - 10, y, 10, h, {
      click = function() end,   -- the press must not also click the content under the bar
      drag = function(_, my)
        scroll_stop(state)
        state._bar_drag = true
        local t = (my - y - bh / 2) / math.max(1, h - bh)
        state.offset = math.max(0, math.min(maxo, t * maxo))
      end,
      release = function() state._bar_drag = nil end,
    })
  end
end

-- ── flickable (2D scrolling) ────────────────────────────────────────────────
-- ox.flick(ui, x, y, w, h, content_w, content_h, st, draw(ui, cx, cy), {step = 40, drag = true, kinetic = true,
--          bars = true, redraw, bar_color, bar_hot_color}) -> st
-- QML Flickable: content larger than the view in both directions. st = {x = 0, y = 0} is the scroll position.
-- The wheel scrolls vertically (Shift+wheel, or a horizontal wheel / touchpad, horizontally); dragging the
-- background pans (kinetic: a fast release keeps gliding); both scroll bars can be dragged. draw gets the
-- content origin. Areas the content registers win over the background drag.
-- ox.flick_to(st, x, y) scrolls (clamped on the next draw); ox.flick_stop(st) ends a glide.
function ox.flick_stop(st) if st._glide then st._glide(); st._glide = nil end end
function ox.flick_to(st, x, y) ox.flick_stop(st); st.x, st.y = x or st.x, y or st.y end
function ox.flick(ui, x, y, w, h, cw, ch, st, draw, o)
  o = o or {}
  local bar = o.bars ~= false and 8 or 0
  local needx, needy = cw > w, ch > h
  -- a bar takes room from the other axis
  local vw, vh = w - (needy and bar or 0), h - (needx and bar or 0)
  needx, needy = cw > vw, ch > vh
  -- one bar can make the other necessary: settle the viewport once more
  vw, vh = w - (needy and bar or 0), h - (needx and bar or 0)
  needx, needy = cw > vw, ch > vh
  local mx, my = math.max(0, cw - vw), math.max(0, ch - vh)
  st.x = math.max(0, math.min(mx, st.x or 0))
  st.y = math.max(0, math.min(my, st.y or 0))
  local step = o.step or 40
  local function clamp() st.x = math.max(0, math.min(mx, st.x)); st.y = math.max(0, math.min(my, st.y)) end
  -- background: wheel + drag (registered first, so content areas win)
  local bg = { scroll = function(dx, dy, notched, _, _, mods)
    ox.flick_stop(st)
    local sx, sy = notched and dx * step or dx, notched and dy * step or dy
    if mods and mods.shift and sx == 0 then sx, sy = sy, 0 end
    if not needy and sx == 0 then sx, sy = sy, 0 end   -- only horizontal overflow: the wheel scrolls sideways
    st.x, st.y = st.x + sx, st.y + sy
    clamp()
  end }
  if o.drag ~= false then
    bg.click = function() end
    bg.cursor = (needx or needy) and "grab" or nil
    bg.drag = function(px, py)
      local d = st._pan
      local t = ox.now()
      if not d then ox.flick_stop(st); d = { px = px, py = py, x = st.x, y = st.y, samples = {} }; st._pan = d end
      st.x, st.y = d.x - (px - d.px), d.y - (py - d.py)
      clamp()
      local sm = d.samples
      sm[#sm + 1] = { t = t, x = px, y = py }
      if #sm > 6 then table.remove(sm, 1) end
    end
    bg.release = function()
      local d = st._pan
      st._pan = nil
      if not d or o.kinetic == false then return end
      local sm = d.samples
      if #sm < 2 then return end
      local a, b = sm[1], sm[#sm]
      local dt = b.t - a.t
      if dt <= 0 or ox.now() - b.t > 0.08 then return end   -- held still before letting go: no fling
      local vx, vy = -(b.x - a.x) / dt, -(b.y - a.y) / dt    -- px / s, in scroll direction
      if math.abs(vx) + math.abs(vy) < 200 then return end
      local tau = 0.325
      local x0, y0 = st.x, st.y
      local k = 1 - math.exp(-3)
      st._glide = ox.animate(tau * 3 * 1000, function(p)
        local f = (1 - math.exp(-3 * p)) / k
        st.x, st.y = x0 + vx * tau * f, y0 + vy * tau * f
        clamp()
        if o.redraw then o.redraw() end
      end, { ease = function(p) return p end, done = function() st._glide = nil end })
    end
  end
  ui:area(x, y, vw, vh, bg)
  ui:push_clip(x, y, vw, vh)
  draw(ui, x - st.x, y - st.y)
  ui:pop_clip()
  -- scroll bars (drawn and registered last: they win)
  local fg = o.bar_color or ox.theme.track
  if needy then
    local th = math.max(16, vh * vh / ch)
    local ty = y + (vh - th) * (my > 0 and st.y / my or 0)
    local hot = st._vbar or ui:hover(x + w - bar, y, bar, vh)
    ui:rrect(x + w - (hot and 6 or 5), ty, hot and 4 or 3, th, 2, hot and (o.bar_hot_color or ox.theme.pressed) or fg)
    ui:area(x + w - bar, y, bar, vh, { click = function() end,
      drag = function(_, py) ox.flick_stop(st); st._vbar = true; st.y = (py - y - th / 2) / math.max(1, vh - th) * my; clamp() end,
      release = function() st._vbar = nil end })
  end
  if needx then
    local tw = math.max(16, vw * vw / cw)
    local tx = x + (vw - tw) * (mx > 0 and st.x / mx or 0)
    local hot = st._hbar or ui:hover(x, y + h - bar, vw, bar)
    ui:rrect(tx, y + h - (hot and 6 or 5), tw, hot and 4 or 3, 2, hot and (o.bar_hot_color or ox.theme.pressed) or fg)
    ui:area(x, y + h - bar, vw, bar, { click = function() end,
      drag = function(px) ox.flick_stop(st); st._hbar = true; st.x = (px - x - tw / 2) / math.max(1, vw - tw) * mx; clamp() end,
      release = function() st._hbar = nil end })
  end
  return st
end

-- ── text editing ────────────────────────────────────────────────────────────
-- state = { text = "", cursor = 0, sel = nil }: cursor and sel (selection
-- anchor) are codepoint indices 0..utf8.len(text). Pure functions, testable.
local te = {}
ox.te = te
function te.len(s) return utf8.len(s) or #s end
-- byte offset of codepoint index i (0-based) -> 1-based byte position
local function bpos(s, i)
  if i <= 0 then return 1 end
  return utf8.offset(s, i + 1) or (#s + 1)
end
function te.sub(s, i, j) -- codepoints [i, j)
  return s:sub(bpos(s, i), bpos(s, j) - 1)
end
local function is_word(c) return c:match("^[%w_]$") ~= nil or #c > 1 end
local function chars(s)
  local t = {}
  for _, c in utf8.codes(s) do t[#t + 1] = utf8.char(c) end
  return t
end
function te.word_left(s, i)
  local c = chars(s)
  while i > 0 and not is_word(c[i]) do i = i - 1 end
  while i > 0 and is_word(c[i]) do i = i - 1 end
  return i
end
function te.word_right(s, i)
  local c = chars(s)
  local n = #c
  while i < n and not is_word(c[i + 1]) do i = i + 1 end
  while i < n and is_word(c[i + 1]) do i = i + 1 end
  return i
end
function te.range(st)
  if st.sel == nil or st.sel == st.cursor then return nil end
  return math.min(st.sel, st.cursor), math.max(st.sel, st.cursor)
end
function te.selected(st)
  local a, b = te.range(st)
  return a and te.sub(st.text, a, b) or ""
end
function te.insert(st, s)
  local a, b = te.range(st)
  a, b = a or st.cursor, b or st.cursor
  st.text = te.sub(st.text, 0, a) .. s .. te.sub(st.text, b, te.len(st.text))
  st.cursor = a + te.len(s)
  st.sel = nil
end
-- insert user-supplied text honouring the editor options: `filter` (a Lua character-class
-- pattern such as "%d", or a function(text) -> text) and `maxlength` (codepoints). Returns
-- true when something was inserted.
function te.insert_limited(st, s, o, with_undo)
  o = o or {}
  if o.readonly then return false end
  if o.filter then
    if type(o.filter) == "function" then s = o.filter(s) or ""
    else
      -- string filters are Lua character-class patterns tested per character; they see
      -- single-byte (ASCII) characters only, multibyte ones are rejected (use a function for those)
      if not pcall(string.match, "", "^" .. o.filter .. "$") then
        error(("ox.textedit: invalid filter pattern %q (use a character class such as \"%%d\" or \"[a-z]\")"):format(o.filter), 0)
      end
      local kept = {}
      for _, c in utf8.codes(s) do
        local ch = utf8.char(c)
        if (o.multiline and ch == "\n") or (#ch == 1 and ch:match("^" .. o.filter .. "$")) then kept[#kept + 1] = ch end
      end
      s = table.concat(kept)
    end
  end
  if o.maxlength then
    local a, b = te.range(st)
    local n = te.len(st.text)
    if b then b = math.min(b, n) end
    local room = o.maxlength - n + ((a and b) and (b - a) or 0)
    if room <= 0 then return false end
    if te.len(s) > room then s = te.sub(s, 0, room) end
  end
  if s == "" then return false end
  if with_undo then te.push_undo(st); st._ukind = nil end   -- only now: refused input leaves the history alone
  te.insert(st, s)
  return true
end
local function delete_to(st, j)
  local a, b = te.range(st)
  if not a then a, b = math.min(st.cursor, j), math.max(st.cursor, j) end
  st.text = te.sub(st.text, 0, a) .. te.sub(st.text, b, te.len(st.text))
  st.cursor, st.sel = a, nil
end
local function move(st, to, shift)
  if shift then st.sel = st.sel or st.cursor else st.sel = nil end
  st.cursor = to
  if st.sel == st.cursor then st.sel = nil end
end

-- ox.textedit(state, keyname, text, mods, {clipboard = {copy = fn(s), paste = fn(cb)},
--             on_submit = fn(text), on_cancel = fn(), multiline = false, tab = nil | true | "    ",
--             readonly = false, maxlength = nil, filter = nil | "%d" | fn(text) -> text, secret = false}) -> "edit" | "move" | "submit" | "cancel" | nil
-- Feed it the panel's key(name, text, mods) arguments. Clipboard defaults to
-- wl-copy / wl-paste (paste is asynchronous).
-- native clipboard (wlr-data-control) first, wl-copy / wl-paste as fallback
local default_clip = {
  copy = function(s)
    if ox.clipboard then ox.clipboard.set(s) else ox.exec({ "wl-copy", "--", s }) end
  end,
  paste = function(cb)
    local function fallback()
      ox.run({ "wl-paste", "-n" }, function(out, code) if code == 0 then cb(out) end end)
    end
    if not ox.clipboard then return fallback() end
    ox.clipboard.get(function(text, err)
      if text then cb(text) elseif err ~= "clipboard is empty" then fallback() end
    end)
  end,
}
local undo_sync, undo_mark   -- defined below (the paste callback needs them)
local function textedit_impl(st, name, text, mods, o)
  o = o or {}
  mods = mods or {}
  st.text = st.text or ""
  local n = te.len(st.text)
  st.cursor = math.max(0, math.min(n, st.cursor or n))
  if st.sel then st.sel = math.max(0, math.min(n, st.sel)) end
  local ctrl, shift = mods.ctrl, mods.shift
  if o.secret then
    -- password fields: nothing may leave through the clipboard, and word jumps would leak the hidden text's shape
    if ctrl and (name == "c" or name == "C" or name == "x" or name == "X") then return "move" end
    if ctrl and (name == "Left" or name == "Right" or name == "BackSpace" or name == "Delete") then ctrl = false end
  end
  local clip = o.clipboard or default_clip
  if name == "Left" then
    local a = te.range(st)
    if a and not shift and not ctrl then move(st, a, false)
    else move(st, ctrl and te.word_left(st.text, st.cursor) or math.max(0, st.cursor - 1), shift) end
    return "move"
  elseif name == "Right" then
    local _, b = te.range(st)
    if b and not shift and not ctrl then move(st, b, false)
    else move(st, ctrl and te.word_right(st.text, st.cursor) or math.min(n, st.cursor + 1), shift) end
    return "move"
  elseif o.multiline and (name == "Up" or name == "Down" or name == "Prior" or name == "Next"
      or name == "Page_Up" or name == "Page_Down" or name == "KP_Up" or name == "KP_Down"
      or name == "KP_Prior" or name == "KP_Next") then
    -- needs the wrapped layout: ox.textarea resolves it on its next draw
    st._v = { name = (name:gsub("^KP_", "")), shift = shift }
    return "move"
  elseif o.multiline and not ctrl and (name == "Home" or name == "KP_Home" or name == "End" or name == "KP_End") then
    st._v = { name = (name:gsub("^KP_", "")), shift = shift }
    return "move"
  elseif name == "Home" or name == "KP_Home" then move(st, 0, shift); return "move"
  elseif name == "End" or name == "KP_End" then move(st, n, shift); return "move"
  elseif name == "BackSpace" then
    if te.range(st) then delete_to(st, st.cursor)
    elseif st.cursor > 0 then delete_to(st, ctrl and te.word_left(st.text, st.cursor) or st.cursor - 1) end
    return "edit"
  elseif name == "Delete" or name == "KP_Delete" then
    if te.range(st) then delete_to(st, st.cursor)
    elseif st.cursor < n then delete_to(st, ctrl and te.word_right(st.text, st.cursor) or st.cursor + 1) end
    return "edit"
  elseif o.multiline and o.tab and name == "Tab" and not ctrl then
    local lo = { maxlength = o.maxlength, readonly = o.readonly }   -- the tab string bypasses `filter`
    if not te.insert_limited(st, o.tab == true and "  " or o.tab, lo) then return "move" end   -- (the caller must not feed Tab to ox.focus)
    return "edit"
  elseif o.multiline and (name == "Return" or name == "KP_Enter") and not ctrl then
    if not te.insert_limited(st, "\n", { maxlength = o.maxlength, readonly = o.readonly }) then return "move" end
    return "edit"
  elseif name == "Return" or name == "KP_Enter" then
    if o.on_submit then o.on_submit(st.text) end
    return "submit"
  elseif name == "Escape" then
    if o.on_cancel then o.on_cancel() end
    return "cancel"
  elseif ctrl and (name == "a" or name == "A") then
    st.sel, st.cursor = 0, n
    if n == 0 then st.sel = nil end
    return "move"
  elseif ctrl and (name == "c" or name == "C" or name == "x" or name == "X") then
    local s = te.selected(st)
    if s ~= "" then
      clip.copy(s)
      if name == "x" or name == "X" then delete_to(st, st.cursor); return "edit" end
    end
    return "move"
  elseif ctrl and (name == "v" or name == "V") then
    if o.readonly then return "move" end
    clip.paste(function(s)
      if st._ro then return end   -- readonly was switched on while the clipboard was answering
      if o.multiline then s = s:gsub("\r\n?", "\n") else s = s:gsub("[\r\n]+", " ") end
      undo_sync(st)
      if te.insert_limited(st, s, o, true) then
        undo_mark(st)
        if o.on_change then o.on_change(st.text) end
      end
    end)
    return "edit"
  elseif text and text ~= "" and not ctrl and not mods.alt and not mods.super then
    if not o.multiline then text = text:gsub("[\r\n]", "") end   -- single-line fields never hold newlines
    if text == "" then return nil end
    if not te.insert_limited(st, text, o) then return "move" end
    return "edit"
  end
  return nil
end

-- undo / redo: Ctrl+Z, Ctrl+Shift+Z / Ctrl+Y. Typing runs coalesce into one step;
-- state._undo / state._redo hold {text, cursor, sel} snapshots (at most 100).
local function snap(st) return { text = st.text or "", cursor = st.cursor or 0, sel = st.sel } end
function te.push_undo(st)
  st._undo = st._undo or {}
  st._undo[#st._undo + 1] = snap(st)
  if #st._undo > 100 then table.remove(st._undo, 1) end
  st._redo = nil
  st._upushed = true
end
local function restore(st, sn) st.text, st.cursor, st.sel = sn.text, sn.cursor, sn.sel end
function te.undo(st)
  local u = st._undo
  if not u or #u == 0 then return false end
  st._redo = st._redo or {}
  st._redo[#st._redo + 1] = snap(st)
  restore(st, table.remove(u))
  st._ukind = nil
  return true
end
function te.redo(st)
  local r = st._redo
  if not r or #r == 0 then return false end
  st._undo = st._undo or {}
  st._undo[#st._undo + 1] = snap(st)
  restore(st, table.remove(r))
  st._ukind = nil
  return true
end
function undo_sync(st)
  -- text replaced behind our back (st.text = ""): the old history no longer applies
  if st._ulast ~= nil and st.text ~= st._ulast then st._undo, st._redo, st._ukind = nil, nil, nil end
  -- the caret jumped (mouse, IME, caller): a new typing run
  if st._ucur ~= nil and st.cursor ~= st._ucur then st._ukind = nil end
end
function undo_mark(st) st._ulast, st._ucur = st.text, st.cursor end
function ox.textedit(st, name, text, mods, o)
  mods = mods or {}
  st.text = st.text or ""
  undo_sync(st)
  st._upushed = nil
  st._ro = o and o.readonly or nil
  if mods.ctrl and (name == "z" or name == "Z" or name == "y" or name == "Y") then
    if o and o.readonly then return "move" end
    local redo = name == "y" or name == "Y" or mods.shift
    if (redo and te.redo(st)) or (not redo and te.undo(st)) then
      undo_mark(st)
      if o and o.on_change then o.on_change(st.text) end
      return "edit"
    end
    return "move"
  end
  st.text = st.text or ""
  local before = snap(st)
  local r = textedit_impl(st, name, text, mods, o)
  if o and o.readonly and st.text ~= before.text then   -- Backspace / Delete / cut: nothing may change
    restore(st, before)
    r = "move"
  end
  if r == "edit" and st.text ~= before.text then
    local kind = (text and text ~= "" and not mods.ctrl) and "type" or "other"
    if not st._upushed and not (kind == "type" and st._ukind == "type") then
      st._undo = st._undo or {}
      st._undo[#st._undo + 1] = before
      if #st._undo > 100 then table.remove(st._undo, 1) end
    end
    st._redo = nil
    st._ukind = kind
  elseif r == "move" or r == "cancel" or r == "submit" then
    st._ukind = nil
  end
  undo_mark(st)
  return r
end

-- ox.textedit_ime(state, ev, {multiline = false}): apply a panel `ime` event (text-input-v3) to a
-- text field state: deletes around the cursor, commits text, keeps the
-- preedit (shown underlined by ox.textfield). Returns true if text changed.
function ox.textedit_ime(st, ev, o)
  st.text = st.text or ""
  local n = te.len(st.text)
  st.cursor = math.max(0, math.min(n, st.cursor or n))
  if st.sel then st.sel = math.max(0, math.min(n, st.sel)) end
  local ro = o and o.readonly
  st._ro = ro or nil
  local changed = false
  local pushed = false
  if not ro and ((ev.delete_before or 0) > 0 or (ev.delete_after or 0) > 0) then
    undo_sync(st)
    te.push_undo(st); st._ukind = nil   -- surrounding-text deletes + commit are one undo step
    pushed = true
    -- lengths are in bytes: walk codepoints until that many bytes are covered
    local a, b, bytes = st.cursor, st.cursor, 0
    while a > 0 and bytes < (ev.delete_before or 0) do
      bytes = bytes + #te.sub(st.text, a - 1, a); a = a - 1
    end
    bytes = 0
    while b < n and bytes < (ev.delete_after or 0) do
      bytes = bytes + #te.sub(st.text, b, b + 1); b = b + 1
    end
    st.text = te.sub(st.text, 0, a) .. te.sub(st.text, b, n)
    st.cursor, st.sel, changed = a, nil, true
  end
  if not ro and ev.commit and ev.commit ~= "" then
    local c = ev.commit
    if not (o and o.multiline) then c = c:gsub("[\r\n]", "") end
    if c ~= "" then
      if not pushed then undo_sync(st) end
      if te.insert_limited(st, c, o, not pushed) then changed = true end
    end
  end
  st.preedit = (not ro and ev.preedit ~= "" and ev.preedit) or nil   -- nothing to compose into when readonly
  if changed then undo_mark(st) end
  return changed
end

-- Index of the codepoint boundary nearest to pixel offset px in s.
local function hit(ui, s, px, topts)
  local n = te.len(s)
  local lo, hi = 0, n
  while lo < hi do -- first boundary whose x >= px
    local mid = (lo + hi) // 2
    if ui:measure(te.sub(s, 0, mid), topts) < px then lo = mid + 1 else hi = mid end
  end
  if lo > 0 then
    local a = ui:measure(te.sub(s, 0, lo - 1), topts)
    local b = ui:measure(te.sub(s, 0, lo), topts)
    if px - a < b - px then lo = lo - 1 end
  end
  return lo
end

-- ox.textfield(ui, x, y, w, h, state, {focused=true, placeholder, color, bg, border,
--              accent, sel_color, size, font, pad=6, on_click=fn(), secret=false, mask="•"})
-- Draws the field; click / drag place the cursor and select. Keys go through
-- ox.textedit from the panel's `key` handler. state.scroll keeps the
-- horizontal offset when the text is wider than the field.
function ox.textfield(ui, x, y, w, h, st, o)
  o = o or {}
  st.text = st.text or ""
  if o.secret then
    -- passwords: draw (and hit-test) a row of bullets of the same length;
    -- cursor / selection are codepoint indices, so they carry over as is
    local real = st.text
    st.text = string.rep(o.mask or "•", te.len(real))
    local ok, err = pcall(ox.textfield, ui, x, y, w, h, st, setmetatable({ secret = false }, { __index = o }))
    st.text = real
    if not ok then error(err, 0) end
    return
  end
  local n = te.len(st.text)
  st.cursor = math.max(0, math.min(n, st.cursor or n))
  local focused = o.focused ~= false
  local fid = o.id or "text"
  local off = o.disabled
  if off then unfocus(o, fid) end
  if o.focus and not off then
    o.focus:item(fid)
    if o.focused == nil then focused = o.focus:is(fid) end
  end
  if off then focused = false end
  local pad = o.pad or 6
  local topts = { color = off and dim(o.color or ox.theme.fg) or (o.color or ox.theme.fg), size = o.size, font = o.font }
  local inner = math.max(1, w - 2 * pad)
  -- pointer input from the last event, resolved here where text can be measured
  if st._px then
    local i = hit(ui, st.text, st._px - (x + pad) + (st.scroll or 0), topts)
    if st._press then st.sel, st._anchor = nil, i
    elseif st._anchor and i ~= st._anchor then st.sel = st._anchor end
    st.cursor = i
    if st.sel == st.cursor then st.sel = nil end
    st._px, st._press = nil, nil
  end
  local bg = o.bg or ox.theme.bg
  ui:rrect(x, y, w, h, ox.theme.radius, bg)
  ui:rrect(x, y, w, h, ox.theme.radius, focused and (o.accent or ox.theme.accent) or (o.border or ox.theme.track), 1)
  local cx = ui:measure(te.sub(st.text, 0, st.cursor), topts)
  local scroll = st.scroll or 0
  if cx - scroll > inner - 1 then scroll = cx - inner + 1 end
  if cx < scroll then scroll = cx end
  local full = ui:measure(st.text, topts)
  scroll = math.max(0, math.min(scroll, math.max(0, full - inner + 1)))
  st.scroll = scroll
  local _, lh = ui:measure("Ag", topts)
  local ty = y + math.floor((h - lh) / 2)
  local tx = x + pad - scroll
  ui:push_clip(x + 1, y + 1, w - 2, h - 2)
  local a, b = te.range(st)
  if a and focused then
    local sx = ui:measure(te.sub(st.text, 0, a), topts)
    local ex = ui:measure(te.sub(st.text, 0, b), topts)
    ui:rect(tx + sx, ty, ex - sx, lh, o.sel_color or ox.theme.pressed)
  end
  local pre = focused and st.preedit or nil
  if st.text == "" and o.placeholder and not pre then
    ui:text(x + pad, ty, o.placeholder, { color = o.placeholder_color or ox.theme.track, size = o.size, font = o.font })
  elseif pre then
    -- IME preedit: drawn underlined at the cursor, the rest shifted after it
    local before, after = te.sub(st.text, 0, st.cursor), te.sub(st.text, st.cursor, n)
    local pw = ui:measure(pre, topts)
    ui:text(tx, ty, before, topts)
    ui:text(tx + cx, ty, pre, topts)
    ui:rect(tx + cx, ty + lh - 1, pw, 1, topts.color)
    ui:text(tx + cx + pw, ty, after, topts)
    cx = cx + pw
  else
    ui:text(tx, ty, st.text, topts)
  end
  if focused then
    ui:rect(tx + cx, ty, 1, lh, o.accent or ox.theme.accent)
    if ui.ime_cursor then ui:ime_cursor(tx + cx, ty, 1, lh) end
  end
  ui:pop_clip()
  if off then return end
  ui:area(x, y, w, h, {
    cursor = "text",
    click = function()
      if o.focus then o.focus:set(fid) end
      if o.on_click then o.on_click() end
    end,
    drag = function(mx) st._px = mx; if not st._dragging then st._dragging = true; st._press = true end end,
    release = function() st._dragging = nil; st._anchor = nil end,
  })
end

-- ── spinbox / tabs / dialog ─────────────────────────────────────────────────
-- ox.spinbox(ui, x, y, w, h, value, {min = 0, max = 100, step = 1, format = fn(v) -> string,
--            on_change = fn(v), focus, id, color, bg})   [-] value [+]; wheel and Up/Down step
function ox.spinbox(ui, x, y, w, h, value, o)
  o = o or {}
  local lo, hi, step = o.min or 0, o.max or 100, o.step or 1
  local off = o.disabled
  if off then unfocus(o, o.id or "spinbox") end
  local function set(v)
    v = math.max(lo, math.min(hi, v))
    if v ~= value and o.on_change and not off then o.on_change(v) end
  end
  local bw = math.min(h, 28)
  ui:rrect(x, y, w, h, th(o, "radius"), o.bg or th(o, "track"))
  local fmt = o.format or function(v) return tostring(v) end
  local label = fmt(value)
  local tw = ui:measure(label)
  ox.textc(ui, x + bw + math.floor((w - 2 * bw - tw) / 2), y, h, label, { color = off and dim(o.color or ox.theme.fg) or (o.color or ox.theme.fg) })
  local function btn(bx, sign, txt)
    local enabled = not off and ((sign < 0 and value > lo) or (sign > 0 and value < hi))
    local hov = enabled and ui:hover(bx, y, bw, h)
    if hov then ui:rrect(bx, y, bw, h, th(o, "radius"), ui.down and ox.theme.pressed or ox.theme.hover) end
    local sw = ui:measure(txt)
    ox.textc(ui, bx + math.floor((bw - sw) / 2), y, h, txt, { color = enabled and (o.color or ox.theme.fg) or "#606060" })
    if not off then ui:area(bx, y, bw, h, { click = function() set(value + sign * step) end }) end
  end
  btn(x, -1, "−")
  btn(x + w - bw, 1, "+")
  if not off then ui:area(x + bw, y, w - 2 * bw, h, { wheel = function(d) set(value + (d == "up" and step or -step)) end }) end
  if o.focus and not off then
    local id = o.id or "spinbox"
    o.focus:item(id, nil, function(dir) set(value + dir * step) end)
    o.focus:ring(ui, id, x, y, w, h, th(o, "radius"))
  end
end

-- ox.tabbar(ui, x, y, w, h, tabs, active, {on_select = fn(i, tab), pad = 14, accent, color,
--           on_reorder = fn(from, to) (drag tabs; needs `id`),
--           closable = false | true (or {label, closable = true} per tab), on_close = fn(i, tab) (× button, middle click),
--           focus, id})   tabs: strings or {label}; the active one is underlined
-- returns the x ranges {{x0, x1}, ...} so a caller can place content under them
-- ox.tabbar_key(tabs, active, name, mods, {on_reorder = fn(from, to), on_select = fn(i, tab), on_close = fn(i, tab)}) -> handled
-- Keyboard for a focused tab bar: Ctrl+Left / Ctrl+Right move the active tab (on_reorder), Ctrl+W closes it,
-- Ctrl+Page_Up / Ctrl+Page_Down select the previous / next tab. Plain Left / Right already work through ox.focus.
function ox.tabbar_key(tabs, active, name, mods, o)
  o = o or {}
  mods = mods or {}
  if not mods.ctrl or not active or not tabs[active] then return false end
  if (name == "Left" or name == "Right") and o.on_reorder then
    local to = active + (name == "Right" and 1 or -1)
    if to >= 1 and to <= #tabs then o.on_reorder(active, to) end
    return true
  elseif (name == "w" or name == "W") and o.on_close then
    o.on_close(active, tabs[active])
    return true
  elseif (name == "Prior" or name == "Page_Up" or name == "Next" or name == "Page_Down") and o.on_select then
    local to = active + ((name == "Prior" or name == "Page_Up") and -1 or 1)
    if to >= 1 and to <= #tabs then o.on_select(to, tabs[to]) end
    return true
  end
  return false
end
local tab_drag = {}   -- drag state of tab bars with on_reorder, by id
function ox.tabbar(ui, x, y, w, h, tabs, active, o)
  o = o or {}
  if active and active > #tabs then active = #tabs end   -- e.g. the last tab was just closed
  local pad = o.pad or 14
  local cx, ranges = x, {}
  local active_range
  ui:rect(x, y + h - 1, w, 1, th(o, "track"))
  local function pick(i) if o.on_select and i ~= active and tabs[i] then o.on_select(i, tabs[i]) end end
  for i, t in ipairs(tabs) do
    local label = type(t) == "table" and (t.label or "") or tostring(t)
    local tw = ui:measure(label, { bold = i == active })
    local closable = o.closable
    if type(t) == "table" and t.closable ~= nil then closable = t.closable end   -- a per-tab flag overrides
    local close_w = closable and 18 or 0
    local bw = math.ceil(tw) + 2 * pad + close_w
    if cx + bw > x + w then break end
    local hov = ui:hover(cx, y, bw, h)
    if hov and i ~= active then ui:rect(cx, y, bw, h - 1, ox.theme.hover) end
    ox.textc(ui, cx + pad, y, h - 2, label,
      { color = i == active and (o.color or ox.theme.fg) or "#808080", bold = i == active })
    if i == active and not o.animate then ui:rect(cx, y + h - 2, bw, 2, th(o, "accent")) end
    if i == active then active_range = { cx, bw } end
    local handlers = { click = function(button)
      if button == "middle" and closable and o.on_close then o.on_close(i, t) else pick(i) end   -- middle click closes
    end }
    if o.on_reorder and o.id then
      -- drag a tab over its neighbours: on_reorder(from, to) once per tab crossed (the caller moves it in `tabs`)
      handlers.drag = function(mx)
        local g = tab_drag[o.id]
        if not g then g = { at = i }; tab_drag[o.id] = g end
        local target = g.at
        for k, r in pairs(ranges) do if mx >= r[1] and mx < r[2] then target = k end end
        while g.at ~= target do
          local nx = g.at + (target > g.at and 1 or -1)
          o.on_reorder(g.at, nx)
          g.at = nx
        end
      end
      handlers.release = function() tab_drag[o.id] = nil end
    end
    ui:area(cx, y, bw, h, handlers)
    if closable then
      -- the little × at the right edge of the tab (registered after the tab area, so it wins)
      local bx, by2, bs = cx + bw - pad + 2 - close_w + 4, y + math.floor((h - 14) / 2), 14
      local over = ui:hover(bx, by2, bs, bs)
      if over then ui:rrect(bx, by2, bs, bs, 3, ox.theme.pressed) end
      ox.textc(ui, bx + 3, by2, bs, "×", { color = over and ox.theme.fg or "#808080" })
      ui:area(bx, by2, bs, bs, { click = function() if o.on_close then o.on_close(i, t) end end })
    end
    ranges[i] = { cx, cx + bw }
    cx = cx + bw
  end
  if o.animate and active_range then
    -- the underline glides from the previous tab to the new one
    local ux = glide(o, ":ux", active_range[1])
    local uw = glide(o, ":uw", active_range[2])
    ui:rect(ux, y + h - 2, uw, 2, th(o, "accent"))
  end
  if o.focus then
    local id = o.id or "tabs"
    o.focus:item(id, nil, function(dir) pick(math.max(1, math.min(math.max(1, #ranges), (active or 0) + dir))) end)
    o.focus:ring(ui, id, x, y, w, h - 1, 2)
  end
  return ranges
end

-- ox.dialog(ui, {title, text, buttons = {{label, on_click, primary}, ...}, width = 320,
--            field = {text = "", cursor = 0} (a prompt: text field under the message; read d.field.text in
--            the buttons' on_click; forward key text: ox.dialog_key(d, name, mods, text)), placeholder, secret,
--            on_cancel = fn(), bg, border, dim = "#00000099"})
-- Modal box centred on the panel: dims everything, swallows clicks outside the
-- buttons. Draw it LAST (areas drawn later win). Forward keys with
-- ox.dialog_key(spec, name): Return activates the primary (else first) button,
-- Escape calls on_cancel, Tab / Left / Right move between buttons.
local function dialog_default(d)
  for i, b in ipairs(d.buttons or {}) do if b.primary then return i end end
  return 1
end
function ox.dialog(ui, d)
  d.sel = d.sel or dialog_default(d)
  local w = math.min(d.width or 320, ui.w - 20)
  local lines = {}
  for line in ((d.text or "") .. "\n"):gmatch("(.-)\n") do lines[#lines + 1] = line end
  local _, lh = ui:measure("Ag")
  lh = math.ceil(lh)
  local th_h = d.title and (lh + 12) or 0
  local field_h = d.field and 36 or 0   -- room for the text field of a prompt
  local h = 16 + th_h + #lines * lh + 16 + field_h + 28 + 14
  local x, y = math.floor((ui.w - w) / 2), math.floor((ui.h - h) / 2)
  ui:rect(0, 0, ui.w, ui.h, d.dim or "#00000099")
  ui:area(0, 0, ui.w, ui.h, { click = function() end, drag = function() end, scroll = function() end })
  ox.shadow(ui, x, y, w, h, 8, { size = 10, alpha = 0.5 })
  ui:rrect(x, y, w, h, 8, d.bg or ox.theme.bg)
  ui:rrect(x, y, w, h, 8, d.border or ox.theme.pressed, 1)
  local ty = y + 16
  if d.title then ui:text(x + 16, ty, d.title, { bold = true, color = ox.theme.fg, maxw = w - 32 }); ty = ty + th_h end
  for _, line in ipairs(lines) do ui:text(x + 16, ty, line, { color = "#a0a0a0", maxw = w - 32 }); ty = ty + lh end
  if d.field then
    ox.textfield(ui, x + 16, ty + 10, w - 32, 28, d.field, { focused = true, placeholder = d.placeholder, secret = d.secret,
      bg = d.field_bg, color = d.field_color })
  end
  -- buttons right-aligned, last one rightmost
  local bx = x + w - 16
  for i = #(d.buttons or {}), 1, -1 do
    local b = d.buttons[i]
    local bw = math.max(72, math.ceil(ui:measure(b.label)) + 24)
    bx = bx - bw
    local on = d.sel == i
    ox.button(ui, bx, y + h - 14 - 28, bw, 28, { label = b.label,
      bg = b.primary and ox.theme.accent or nil, color = b.primary and ox.theme.bg or nil,
      on_click = function() d.sel = nil; if b.on_click then b.on_click(b) end end })
    if on then ui:rrect(bx - 2, y + h - 14 - 30, bw + 4, 32, ox.theme.radius + 2, ox.theme.accent, 1.5) end
    bx = bx - 8
  end
end
function ox.dialog_key(d, name, mods, text)
  local n = #(d.buttons or {})
  d.sel = d.sel or dialog_default(d)
  -- a prompt (d.field = {text, cursor}): everything but Return / Escape / Tab edits the field
  if d.field and name ~= "Return" and name ~= "KP_Enter" and name ~= "Escape" and name ~= "Tab" and name ~= "ISO_Left_Tab" then
    ox.textedit(d.field, name, text, mods, { secret = d.secret, on_change = d.on_change })   -- on_change: redraw for lazy / reactive panels
    return true
  end
  if name == "Escape" then
    d.sel = nil   -- the next opening starts on the primary button again
    if d.on_cancel then d.on_cancel() end
    return true
  elseif name == "Return" or name == "KP_Enter" or name == "space" then
    local b = d.buttons and d.buttons[d.sel]
    d.sel = nil
    if b and b.on_click then b.on_click(b) end
    return true
  elseif name == "Right" or (name == "Tab" and not (mods and mods.shift)) then
    if n > 0 then d.sel = d.sel % n + 1 end; return true
  elseif name == "Left" or name == "ISO_Left_Tab" or name == "Tab" then
    if n > 0 then d.sel = (d.sel - 2) % n + 1 end; return true
  end
  return true   -- modal: swallow everything else
end

-- ── calendar ────────────────────────────────────────────────────────────────
-- ox.calendar_weeks(year, month, week_start = 1) -> 6 rows of 7 {y, m, d, inmonth}
-- (week_start: 1 = Monday ... 7 = Sunday). Pure; uses os.time for the weekday.
function ox.calendar_weeks(year, month, week_start)
  week_start = week_start or 1
  local first = os.time({ year = year, month = month, day = 1, hour = 12 })
  local wd = tonumber(os.date("%w", first))          -- 0 = Sunday
  local iso = wd == 0 and 7 or wd                    -- 1 = Monday ... 7 = Sunday
  local lead = (iso - week_start) % 7
  local rows = {}
  local t = first - lead * 86400
  for r = 1, 6 do
    rows[r] = {}
    for c = 1, 7 do
      local d = os.date("*t", t + ((r - 1) * 7 + (c - 1)) * 86400 + 0)
      rows[r][c] = { y = d.year, m = d.month, d = d.day, inmonth = d.month == month and d.year == year }
    end
  end
  return rows
end
local MONTHS = { "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December" }
local DAYS = { "Mo", "Tu", "We", "Th", "Fr", "Sa", "Su" }
-- ox.calendar(ui, x, y, w, h, st, {week_start = 1, on_select = fn(y, m, d), focus, id, color, accent, today})
-- st = { year, month, sel = {y, m, d} } (year / month default to the current ones).
-- Header arrows (and PageUp / PageDown via ox.calendar_key) change the month,
-- clicking a day selects it, today is outlined. QML has no stock widget for
-- this, but every clock popup wants one.
function ox.calendar(ui, x, y, w, h, st, o)
  o = o or {}
  local now = os.date("*t")
  st.year, st.month = st.year or now.year, st.month or now.month
  if st.month < 1 or st.month > 12 then   -- normalise e.g. month 13
    st.year, st.month = st.year + math.floor((st.month - 1) / 12), (st.month - 1) % 12 + 1
  end
  local ws = o.week_start or 1
  local head = 28
  local cw, ch = w / 7, (h - head - 20) / 6
  local color = o.color or ox.theme.fg
  local function shift(d)
    local m = st.month + d
    st.year, st.month = st.year + math.floor((m - 1) / 12), (m - 1) % 12 + 1
  end
  ox.button(ui, x, y, 28, head - 4, { label = "‹", on_click = function() shift(-1) end, bg = ox.theme.bg })
  ox.button(ui, x + w - 28, y, 28, head - 4, { label = "›", on_click = function() shift(1) end, bg = ox.theme.bg })
  local title = MONTHS[st.month] .. " " .. st.year
  ox.textc(ui, x + math.floor((w - ui:measure(title, { bold = true })) / 2), y, head - 4, title, { color = color, bold = true })
  for c = 1, 7 do
    local name = DAYS[(ws - 1 + c - 1) % 7 + 1]
    ox.textc(ui, x + (c - 1) * cw + math.floor((cw - ui:measure(name, { size = o.size })) / 2), y + head - 2, 18, name, { color = "#808080", size = o.size })
  end
  local today = o.today or { y = now.year, m = now.month, d = now.day }
  local top = y + head + 18
  for r, row in ipairs(ox.calendar_weeks(st.year, st.month, ws)) do
    for c, day in ipairs(row) do
      local dx, dy = x + (c - 1) * cw, top + (r - 1) * ch
      local sel = st.sel and st.sel.y == day.y and st.sel.m == day.m and st.sel.d == day.d
      local hov = ui:hover(dx, dy, cw, ch)
      if sel then ui:rrect(dx + 1, dy + 1, cw - 2, ch - 2, ox.theme.radius, o.accent or ox.theme.accent)
      elseif hov then ui:rrect(dx + 1, dy + 1, cw - 2, ch - 2, ox.theme.radius, ox.theme.hover) end
      if day.y == today.y and day.m == today.m and day.d == today.d and not sel then
        ui:rrect(dx + 1, dy + 1, cw - 2, ch - 2, ox.theme.radius, o.accent or ox.theme.accent, 1)
      end
      local label = tostring(day.d)
      ox.textc(ui, dx + math.floor((cw - ui:measure(label)) / 2), dy, ch, label,
        { color = sel and ox.theme.bg or (day.inmonth and color or "#606060"), size = o.size })
      ui:area(dx, dy, cw, ch, { click = function()
        st.sel = { y = day.y, m = day.m, d = day.d }
        if not day.inmonth then st.year, st.month = day.y, day.m end
        if o.on_select then o.on_select(day.y, day.m, day.d) end
      end })
    end
  end
  if o.focus then
    local id = o.id or "calendar"
    o.focus:item(id)   -- keys: forward to ox.calendar_key when F:is(id)
    o.focus:ring(ui, id, x, y, w, h, ox.theme.radius)
  end
end

-- ox.calendar_key(st, name, {on_select = fn(y, m, d)}) -> handled
-- Keyboard for a focused ox.calendar: Left / Right = previous / next day, Up / Down =
-- a week, Page_Up / Page_Down (Prior / Next) = a month, Home = today, Return = select
-- the highlighted day (the selection starts at today). The shown month follows.
function ox.calendar_key(st, name, o)
  o = o or {}
  local now = os.date("*t")
  local function days_in(y, m) return os.date("*t", os.time({ year = y, month = m + 1, day = 0, hour = 12 })).day end
  local cur = st.sel
  if not cur or (st.year and (cur.y ~= st.year or cur.m ~= st.month)) then
    -- no selection, or the view was paged away from it: start in the month being shown
    local vy, vm = st.year or now.year, st.month or now.month
    local d = (cur and cur.d) or ((vy == now.year and vm == now.month) and now.day or 1)
    cur = { y = vy, m = vm, d = math.min(d, days_in(vy, vm)) }
  end
  local function day_shift(n)
    local t = os.time({ year = cur.y, month = cur.m, day = cur.d + n, hour = 12 })
    local d = os.date("*t", t)
    return { y = d.year, m = d.month, d = d.day }
  end
  local to
  if name == "Left" then to = day_shift(-1)
  elseif name == "Right" then to = day_shift(1)
  elseif name == "Up" then to = day_shift(-7)
  elseif name == "Down" then to = day_shift(7)
  elseif name == "Prior" or name == "Page_Up" or name == "Next" or name == "Page_Down" then
    local m = cur.m + ((name == "Prior" or name == "Page_Up") and -1 or 1)
    local y = cur.y + math.floor((m - 1) / 12)
    m = (m - 1) % 12 + 1
    local dim_ = os.date("*t", os.time({ year = y, month = m + 1, day = 0, hour = 12 })).day   -- days in that month
    to = { y = y, m = m, d = math.min(cur.d, dim_) }
  elseif name == "Home" then to = { y = now.year, m = now.month, d = now.day }
  elseif name == "Return" or name == "KP_Enter" then
    st.sel, st.year, st.month = cur, cur.y, cur.m
    if o.on_select then o.on_select(cur.y, cur.m, cur.d) end
    return true
  else
    return false
  end
  st.sel, st.year, st.month = to, to.y, to.m
  if o.on_select and o.select_on_move then o.on_select(to.y, to.m, to.d) end
  return true
end

-- ── splitter ────────────────────────────────────────────────────────────────
-- ox.splitter(ui, x, y, w, h, st, {vertical = false, min = 40, handle = 6, color}) -> a, b
-- A draggable divider between two panes (QML SplitView). st = { pos = px of the first pane (default
-- half the space) }. Horizontal (default): panes side by side, the handle is a vertical bar; vertical =
-- true stacks them. Returns the two pane rects {x, y, w, h} to draw into.
function ox.splitter(ui, x, y, w, h, st, o)
  o = o or {}
  local hs, minp = o.handle or 6, o.min or 40
  local total = (o.vertical and h or w) - hs
  st.pos = math.max(minp, math.min(math.max(minp, total - minp), st.pos or math.floor(total / 2)))
  local a, b, bar
  if o.vertical then
    a = { x = x, y = y, w = w, h = st.pos }
    bar = { x = x, y = y + st.pos, w = w, h = hs }
    b = { x = x, y = y + st.pos + hs, w = w, h = h - st.pos - hs }
  else
    a = { x = x, y = y, w = st.pos, h = h }
    bar = { x = x + st.pos, y = y, w = hs, h = h }
    b = { x = x + st.pos + hs, y = y, w = w - st.pos - hs, h = h }
  end
  local hot = st._drag or ui:hover(bar.x, bar.y, bar.w, bar.h)
  ui:rect(bar.x, bar.y, bar.w, bar.h, hot and (o.hot_color or ox.theme.accent) or (o.color or ox.theme.track))
  ui:area(bar.x - 2, bar.y - 2, bar.w + 4, bar.h + 4, {
    cursor = o.vertical and "ns-resize" or "ew-resize",
    click = function() end,
    drag = function(mx, my)
      st._drag = true
      local v = o.vertical and (my - y - hs / 2) or (mx - x - hs / 2)
      st.pos = math.max(minp, math.min(math.max(minp, total - minp), math.floor(v)))
    end,
    release = function() st._drag = nil end,
  })
  return a, b
end

-- ── image viewer ────────────────────────────────────────────────────────────
-- ox.imageview(ui, x, y, w, h, src, st, {max_zoom = 16, no_upscale = false, empty = "No image", bg, radius, opacity}) -> scale, iw, ih
-- Fit / zoom / pan for a picture (QML Flickable + Image). st = { zoom = 1 } where 1 is "fit the view" and
-- higher magnifies, st.px / st.py the pan in pixels. The wheel (or touchpad) zooms around the pointer, dragging
-- pans, double-click toggles fit <-> actual size. Returns the on-screen scale (1 = one image pixel per
-- logical pixel), or nil when the image can't be read. Sources are decoded at most ~1024 px on the long side,
-- so deep zooms of big photos get soft rather than sharp.
-- ox.imageview_key(st, name, mods) -> handled: + / - zoom, 0 fits, 1 actual size, arrows pan when zoomed.
local function iv_clamp(st)
  local w, h, iw, ih, fit = st._w, st._h, st._iw, st._ih, st._fit
  if not (w and iw and fit) then return end
  st.zoom = math.max(1, math.min(st._max or 16, st.zoom or 1))
  local s = fit * st.zoom
  local mx, my = math.max(0, (iw * s - w) / 2), math.max(0, (ih * s - h) / 2)
  st.px = math.max(-mx, math.min(mx, st.px or 0))
  st.py = math.max(-my, math.min(my, st.py or 0))
end
local function iv_zoom(st, factor, cx, cy)   -- cx, cy: the point to keep still, relative to the view centre
  if not st._fit then return end
  local z0, p0x, p0y = st.zoom or 1, st.px or 0, st.py or 0
  st.zoom = z0 * factor
  iv_clamp(st)
  local k = st.zoom / z0
  st.px = cx - (cx - p0x) * k
  st.py = cy - (cy - p0y) * k
  iv_clamp(st)
end
function ox.imageview(ui, x, y, w, h, src, st, o)
  o = o or {}
  st.zoom, st.px, st.py = st.zoom or 1, st.px or 0, st.py or 0
  local iw, ih = ox.image_size(src)
  if o.bg then ui:rect(x, y, w, h, o.bg) end
  if not iw or iw < 1 or ih < 1 or w < 1 or h < 1 then
    st._fit = nil
    if o.empty then ox.textc(ui, x + 8, y, math.min(h, 24), tostring(o.empty), { color = "#808080", maxw = w - 16 }) end
    return nil
  end
  local fit = math.min(w / iw, h / ih)
  if o.no_upscale then fit = math.min(1, fit) end
  st._w, st._h, st._iw, st._ih, st._fit, st._max = w, h, iw, ih, fit, o.max_zoom or 16
  if o.no_upscale and fit >= 1 then st._max = math.max(st._max, 1) end
  iv_clamp(st)
  local sc = fit * st.zoom
  local dw, dh = iw * sc, ih * sc
  local ix, iy = x + (w - dw) / 2 + st.px, y + (h - dh) / 2 + st.py
  ui:push_clip(x, y, w, h)
  ui:image(ix, iy, dw, dh, src, { radius = o.radius, opacity = o.opacity })
  ui:pop_clip()
  ui:area(x, y, w, h, {
    cursor = st.zoom > 1 and "grab" or "default",
    scroll = function(_, dy, notched, mx, my)
      if dy == 0 then return end
      local steps = notched and -dy or -dy / 40
      iv_zoom(st, 1.2 ^ steps, (mx or x + w / 2) - (x + w / 2), (my or y + h / 2) - (y + h / 2))
    end,
    click = function(_, _, _, count)
      if (count or 1) >= 2 then
        if st.zoom > 1.0001 then st.zoom, st.px, st.py = 1, 0, 0
        else st.zoom = math.min(st._max, math.max(1, 1 / st._fit)); iv_clamp(st) end
      end
    end,
    drag = function(mx, my)
      local d = st._drag
      if not d then d = { mx = mx, my = my, px = st.px, py = st.py }; st._drag = d end
      st.px, st.py = d.px + (mx - d.mx), d.py + (my - d.my)
      iv_clamp(st)
    end,
    release = function() st._drag = nil end,
  })
  return sc, iw, ih
end
function ox.imageview_key(st, name, mods)
  if mods and (mods.ctrl or mods.alt or mods.super) then return false end
  if not st._fit then return false end
  if name == "plus" or name == "equal" or name == "+" or name == "=" or name == "KP_Add" then iv_zoom(st, 1.25, 0, 0)
  elseif name == "minus" or name == "-" or name == "KP_Subtract" then iv_zoom(st, 1 / 1.25, 0, 0)
  elseif name == "0" or name == "KP_0" then st.zoom, st.px, st.py = 1, 0, 0
  elseif name == "1" or name == "KP_1" then st.zoom, st.px, st.py = math.min(st._max, math.max(1, 1 / st._fit)), 0, 0; iv_clamp(st)
  elseif name == "Left" or name == "Right" or name == "Up" or name == "Down" then
    if st.zoom <= 1 then return false end
    local d = 40
    if name == "Left" then st.px = (st.px or 0) + d elseif name == "Right" then st.px = (st.px or 0) - d
    elseif name == "Up" then st.py = (st.py or 0) + d else st.py = (st.py or 0) - d end
    iv_clamp(st)
  else return false end
  return true
end

-- ── desktop notifications (sending) ─────────────────────────────────────────
-- ox.notify(summary, body, {app = "oxshell", icon, urgency = "low" | "normal" | "critical", timeout = ms (-1 = server
--           default, 0 = never), replaces = id, actions = {{"id", "Label"}, ...}, on_action = fn(id), on_close = fn(reason),
--           category, transient, resident, image = path, sound, hints = {extra a{sv}}}, fn(id, err)?)
-- Sends org.freedesktop.Notifications.Notify (like notify-send). on_action / on_close are delivered through one
-- shared signal watch; reasons: 1 expired, 2 dismissed, 3 closed by call, 4 undefined.
-- ox.notify_close(id) closes it.
local note_cbs, note_watch = {}, nil
local NOTE = { bus = "session", dest = "org.freedesktop.Notifications", path = "/org/freedesktop/Notifications",
               iface = "org.freedesktop.Notifications" }
local function note_signals()
  if note_watch then return end
  note_watch = ox.dbus.watch({ bus = "session",
    rule = "type='signal',interface='org.freedesktop.Notifications',path='/org/freedesktop/Notifications'" }, function(m)
    local a = m.args or {}
    local cb = note_cbs[a[1]]
    if not cb then return end
    if m.member == "ActionInvoked" and cb.on_action then cb.on_action(a[2])
    elseif m.member == "NotificationClosed" then
      note_cbs[a[1]] = nil
      if cb.on_close then cb.on_close(a[2]) end
    end
  end)
end
ox._note_cbs = note_cbs
function ox.notify(summary, body, o, cb)
  if type(o) == "function" then o, cb = nil, o end
  o = o or {}
  local actions = {}
  for _, a in ipairs(o.actions or {}) do
    actions[#actions + 1] = tostring(a[1] or a.id); actions[#actions + 1] = tostring(a[2] or a.label or a[1] or a.id)
  end
  local hints = {}
  for k, v in pairs(o.hints or {}) do hints[k] = v end
  local U = { low = 0, normal = 1, critical = 2 }
  if o.urgency then hints.urgency = ox.dbus.typed("y", U[o.urgency] or tonumber(o.urgency) or 1) end
  if o.category then hints.category = tostring(o.category) end
  if o.transient ~= nil then hints.transient = o.transient and true or false end
  if o.resident ~= nil then hints.resident = o.resident and true or false end
  if o.image then hints["image-path"] = tostring(o.image) end
  if o.sound then hints["sound-name"] = tostring(o.sound) end
  if o.on_action or o.on_close then note_signals() end
  local call = { bus = NOTE.bus, dest = NOTE.dest, path = NOTE.path, iface = NOTE.iface, method = "Notify",
    sig = "susssasa{sv}i",
    args = { o.app or "oxshell", math.max(0, math.floor(o.replaces or 0)), o.icon or "", tostring(summary or ""),
             tostring(body or ""), actions, hints, math.floor(o.timeout or -1) } }
  ox.dbus.call(call, function(res, err)
    local id = type(res) == "table" and res[1] or nil
    if id and (o.on_action or o.on_close) then note_cbs[id] = { on_action = o.on_action, on_close = o.on_close } end
    if cb then cb(id, err) end
  end)
end
function ox.notify_close(id)
  ox.dbus.call({ bus = NOTE.bus, dest = NOTE.dest, path = NOTE.path, iface = NOTE.iface, method = "CloseNotification",
                 sig = "u", args = { id } }, function() end)
end

-- ── xdg-desktop-portal ──────────────────────────────────────────────────────
-- ox.portal.open_file({title, multiple, directory, filters = {{"Images", {"*.png", "*.jpg"}}, ...}, accept_label,
--                      modal = true}, fn(paths | nil, err))
-- ox.portal.save_file({title, name = "suggested.txt", folder = "~/Documents", filters, accept_label}, fn(path | nil, err))
-- The desktop's own file dialog through org.freedesktop.portal.FileChooser (what Qt's FileDialog uses on
-- Wayland). paths are local paths decoded from the returned file:// URIs; nil + "cancelled" when the user
-- cancels, nil + an error when there is no portal. ox.portal.uri_to_path(uri) decodes one URI.
ox.portal = {}
local PORTAL = { bus = "session", dest = "org.freedesktop.portal.Desktop", path = "/org/freedesktop/portal/desktop",
                 iface = "org.freedesktop.portal.FileChooser" }
function ox.portal.uri_to_path(u)
  u = tostring(u or "")
  local p = u:match("^file://[^/]*(/.*)$")
  if not p then return nil end
  return (p:gsub("%%(%x%x)", function(h) return string.char(tonumber(h, 16)) end))
end
-- ox.uri_list_paths(text) -> {path, ...}: local paths from a dropped "text/uri-list" (comments skipped)
function ox.uri_list_paths(text)
  local out = {}
  for line in tostring(text or ""):gmatch("[^\r\n]+") do
    if not line:match("^#") then
      local p = ox.portal.uri_to_path(line)
      if p then out[#out + 1] = p end
    end
  end
  return out
end
local portal_pending, portal_watch, portal_seq = {}, nil, 0
local function portal_signals()
  if portal_watch then return end
  portal_watch = ox.dbus.watch({ bus = "session",
    rule = "type='signal',interface='org.freedesktop.portal.Request',member='Response'" }, function(m)
    local cb = portal_pending[m.path]
    if not cb then return end
    portal_pending[m.path] = nil
    local a = m.args or {}
    cb(a[1], a[2] or {})
  end)
end
ox._portal_pending = portal_pending
local function bytes_z(s)   -- a path as the portal's NUL-terminated byte array
  local t = {}
  for i = 1, #s do t[i] = s:byte(i) end
  t[#t + 1] = 0
  return t
end
local function portal_call(method, title, opts, done)
  portal_signals()
  portal_seq = portal_seq + 1
  opts.handle_token = "ox" .. ox.pid .. "_" .. portal_seq
  ox.dbus.call({ bus = PORTAL.bus, dest = PORTAL.dest, path = PORTAL.path, iface = PORTAL.iface, method = method,
                 sig = "ssa{sv}", args = { "", title or "", opts } }, function(res, err)
    local handle = type(res) == "table" and res[1]
    if not handle then done(nil, err or "no portal"); return end
    portal_pending[handle] = function(code, results)
      if code ~= 0 then done(nil, code == 1 and "cancelled" or "failed"); return end
      local paths = {}
      for _, u in ipairs(results.uris or {}) do paths[#paths + 1] = ox.portal.uri_to_path(u) or u end
      done(paths, nil, results)
    end
  end)
end
local function portal_filters(o, opts)
  if not o.filters then return end
  local f = {}
  for _, flt in ipairs(o.filters) do
    local pats = {}
    for _, p in ipairs(flt[2] or flt.patterns or {}) do
      if tostring(p):find("/") then pats[#pats + 1] = { 1, tostring(p) } else pats[#pats + 1] = { 0, tostring(p) } end   -- mime or glob
    end
    f[#f + 1] = { tostring(flt[1] or flt.name or ""), pats }
  end
  opts.filters = ox.dbus.typed("a(sa(us))", f)
  if f[1] then opts.current_filter = ox.dbus.typed("(sa(us))", f[1]) end
end
function ox.portal.open_file(o, cb)
  o = o or {}
  local opts = { modal = o.modal ~= false, multiple = o.multiple and true or false, directory = o.directory and true or false }
  if o.accept_label then opts.accept_label = tostring(o.accept_label) end
  if o.folder then opts.current_folder = ox.dbus.typed("ay", bytes_z((tostring(o.folder):gsub("^~", ox.env("HOME") or "~")))) end
  portal_filters(o, opts)
  portal_call("OpenFile", o.title or "Open", opts, function(paths, err) cb(paths, err) end)
end
function ox.portal.save_file(o, cb)
  o = o or {}
  local opts = { modal = o.modal ~= false }
  if o.accept_label then opts.accept_label = tostring(o.accept_label) end
  if o.name then opts.current_name = tostring(o.name) end
  if o.folder then opts.current_folder = ox.dbus.typed("ay", bytes_z((tostring(o.folder):gsub("^~", ox.env("HOME") or "~")))) end
  portal_filters(o, opts)
  portal_call("SaveFile", o.title or "Save", opts, function(paths, err) cb(paths and paths[1], err) end)
end

-- ── file picker widget ──────────────────────────────────────────────────────
-- ox.filepicker(ui, x, y, w, h, st, {filter = {"*.png", "*.jpg"} | fn(name, is_dir), dirs_only, hidden = false,
--               on_pick = fn(path), on_select = fn(path), row_h = 24})
-- An in-shell file browser for when there is no portal (greeters, lock screens) — QML FolderListModel + a view.
-- st = {dir = "~", sel, offset}. Folders first, then files matching `filter`; double-click / Return enters a
-- folder or picks a file (a folder with dirs_only: Return picks the current folder). The path bar's ↑ goes up.
-- ox.filepicker_key(st, name, mods, o) -> handled: list keys, Return, BackSpace (up), Ctrl+H (hidden files).
-- ox.glob_match("*.png", name) is the matcher behind `filter` (* ? and [abc]).
function ox.glob_match(glob, name)
  local pat = "^" .. tostring(glob):gsub("[%^%$%(%)%%%.%+%-]", "%%%0"):gsub("%*", ".*"):gsub("%?", ".") .. "$"
  return name:lower():match(pat:lower()) ~= nil
end
local function fp_home(p) return (tostring(p or "~"):gsub("^~", ox.env("HOME") or "~")) end
local function fp_entries(st, o)
  local dir = fp_home(st.dir)
  local key = dir .. "\0" .. tostring(st.hidden)
  if st._key == key and st._entries then return st._entries end
  local dirs, files = {}, {}
  for _, n in ipairs(ox.ls(dir)) do
    if st.hidden or n:sub(1, 1) ~= "." then
      local path = (dir == "/" and "" or dir) .. "/" .. n
      local info = ox.stat(path)
      local is_dir = info and info.dir or false
      local ok = true
      if type(o.filter) == "function" then ok = o.filter(n, is_dir)
      elseif type(o.filter) == "table" and not is_dir then
        ok = false
        for _, g in ipairs(o.filter) do if ox.glob_match(g, n) then ok = true; break end end
      end
      if o.dirs_only and not is_dir then ok = false end
      if ok then
        local e = { name = n, path = path, dir = is_dir, size = info and info.size }
        if is_dir then dirs[#dirs + 1] = e else files[#files + 1] = e end
      end
    end
  end
  local by = function(a, b) return a.name:lower() < b.name:lower() end
  table.sort(dirs, by); table.sort(files, by)
  for _, f in ipairs(files) do dirs[#dirs + 1] = f end
  st._key, st._entries = key, dirs
  return dirs
end
local function fp_up(st)
  local dir = fp_home(st.dir)
  local parent = dir:match("^(.*)/[^/]+/?$")
  if parent then
    st._came_from = dir:match("([^/]+)/?$")
    st.dir = parent == "" and "/" or parent
    st.sel, st.offset = 1, 0
  end
end
local function fp_open(st, e, o)
  if not e then return end
  if e.dir then
    st.dir, st.sel, st.offset, st._came_from = e.path, 1, 0, nil
  elseif o.on_pick then
    o.on_pick(e.path)
  end
end
function ox.filepicker(ui, x, y, w, h, st, o)
  o = o or {}
  st.dir = st.dir or "~"
  if st.hidden == nil then st.hidden = o.hidden or false end
  local items = fp_entries(st, o)
  if st._came_from then   -- after going up, select the folder we came from
    for i, e in ipairs(items) do if e.name == st._came_from then st.sel, st._follow = i, true end end
    st._came_from = nil
  end
  local bar = 28
  local fg = o.color or ox.theme.fg
  ui:rrect(x, y, w, bar - 4, 4, ox.theme.hover)
  ox.button(ui, x + 2, y + 2, 28, bar - 8, { label = "↑", bg = ox.theme.hover, on_click = function() fp_up(st) end })
  local shown = fp_home(st.dir)
  local home = ox.env("HOME")
  if home and shown:sub(1, #home) == home then shown = "~" .. shown:sub(#home + 1) end
  -- too long: drop leading path parts so the current folder stays visible
  while ui:measure(shown) > w - 44 and shown:find("/[^/]*/") do shown = "…" .. shown:gsub("^…?[^/]*/[^/]*", "", 1) end
  ox.textc(ui, x + 36, y, bar - 4, shown, { color = fg, maxw = w - 44 })
  ox.list(ui, x, y + bar, w, h - bar, items, st, {
    row_h = o.row_h or 24, sections = false, double_click = true, empty = "Empty folder",
    on_activate = function(e) fp_open(st, e, o) end,
    draw_row = function(ui, e, rx, ry, rw, rh, selected, hovered)
      if selected or hovered then ui:rect(rx, ry, rw, rh, selected and ox.theme.pressed or ox.theme.hover) end
      local drawn = ui:image(rx + 6, ry + (rh - 16) / 2, 16, 16, e.dir and "folder" or "text-x-generic")
      if not drawn then ox.textc(ui, rx + 6, ry, rh, e.dir and "▸" or "·", { color = ox.alpha(fg, 0.6) }) end
      ox.textc(ui, rx + 28, ry, rh, e.name .. (e.dir and "/" or ""), { color = fg, maxw = rw - 110 })
      if not e.dir and e.size then
        local sz = e.size < 1024 and (e.size .. " B") or e.size < 1048576 and string.format("%.1f KiB", e.size / 1024)
                   or string.format("%.1f MiB", e.size / 1048576)
        local sw = ui:measure(sz)
        ox.textc(ui, rx + rw - sw - 8, ry, rh, sz, { color = ox.alpha(fg, 0.5) })
      end
    end,
  })
  if o.on_select and items[st.sel] and st._last_sel ~= items[st.sel].path then
    st._last_sel = items[st.sel].path
    o.on_select(items[st.sel].path)
  end
  return items[st.sel] and items[st.sel].path
end
function ox.filepicker_key(st, name, mods, o)
  o = o or {}
  mods = mods or {}
  if mods.ctrl and (name == "h" or name == "H") then st.hidden = not st.hidden; st.sel = 1; return true end
  if name == "Left" and mods.alt and not mods.ctrl then fp_up(st); return true end
  if mods.ctrl or mods.alt or mods.super then return false end
  local items = fp_entries(st, o)
  if name == "BackSpace" then fp_up(st); return true end
  if name == "Return" or name == "KP_Enter" then
    local e = items[st.sel or 1]
    if o.dirs_only and (not e or name == "Return" and mods.shift) then
      if o.on_pick then o.on_pick(fp_home(st.dir)) end
    else
      fp_open(st, e, o)
    end
    return true
  end
  return ox.list_key(st, items, name, { sections = false })
end
function ox.filepicker_refresh(st) st._key = nil end

-- ── sounds ──────────────────────────────────────────────────────────────────
-- ox.sound(name_or_path, {theme = "freedesktop", volume = 0..1, player}) -> found
-- Plays a file, or an event sound from the freedesktop sound theme ("message-new-instant", "bell",
-- "complete", "dialog-warning", "audio-volume-change", ...) through pw-play / paplay / aplay
-- (QtMultimedia SoundEffect). Returns false when neither the sound nor a player is found.
-- ox.sound_file(name, theme) -> path | nil looks a sound up without playing it.
local sound_cache, player_cache = {}, nil
local function which(cmd)
  for dir in (ox.env("PATH") or "/usr/bin:/bin"):gmatch("[^:]+") do
    if ox.exists(dir .. "/" .. cmd) then return dir .. "/" .. cmd end
  end
end
function ox.sound_file(name, theme)
  name = tostring(name or "")
  if name:find("/") then
    local p = name:gsub("^~", ox.env("HOME") or "~")
    return ox.exists(p) and p or nil
  end
  theme = theme or "freedesktop"
  local key = theme .. "\0" .. name
  if sound_cache[key] ~= nil then return sound_cache[key] or nil end
  local dirs = { (ox.env("XDG_DATA_HOME") or ((ox.env("HOME") or "") .. "/.local/share")) .. "/sounds" }
  for d in (ox.env("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"):gmatch("[^:]+") do dirs[#dirs + 1] = d .. "/sounds" end
  local themes = { theme }
  if theme ~= "freedesktop" then themes[2] = "freedesktop" end
  -- names fall back by dropping the last dash part: "message-new-instant" -> "message-new" -> "message"
  local names = { name }
  local n = name
  while n:find("%-[^%-]*$") do n = n:gsub("%-[^%-]*$", ""); names[#names + 1] = n end
  for _, nm in ipairs(names) do
    for _, th in ipairs(themes) do
      for _, d in ipairs(dirs) do
        for _, sub in ipairs({ "stereo", "mono", "" }) do
          for _, ext in ipairs({ ".oga", ".ogg", ".wav" }) do
            local p = d .. "/" .. th .. "/" .. (sub ~= "" and sub .. "/" or "") .. nm .. ext
            if ox.exists(p) then sound_cache[key] = p; return p end
          end
        end
      end
    end
  end
  sound_cache[key] = false
  return nil
end
function ox.sound(name, o)
  o = o or {}
  local f = ox.sound_file(name, o.theme)
  if not f then return false end
  local vol = o.volume and math.max(0, math.min(1.5, o.volume))
  local player = o.player
  if not player then
    if player_cache == nil then
      player_cache = (which("pw-play") and "pw-play") or (which("paplay") and "paplay") or (which("aplay") and "aplay") or false
    end
    player = player_cache
  end
  if not player then return false end
  if player == "aplay" and not f:match("%.wav$") then return false end   -- aplay can't decode Ogg
  local argv = { player }
  if vol and player == "pw-play" then argv[#argv + 1] = "--volume=" .. string.format("%.2f", vol)
  elseif vol and player == "paplay" then argv[#argv + 1] = "--volume=" .. math.floor(vol * 65536) end
  if player == "aplay" then argv[#argv + 1] = "-q" end
  argv[#argv + 1] = f
  ox.exec(argv)
  return true
end

-- ── animated images ─────────────────────────────────────────────────────────
-- ox.animated(ui, x, y, w, h, src, st, {playing = true, speed = 1, loop = true, redraw, cover, radius, tint, ...})
--   -> frame, count   (QML AnimatedImage)
-- Plays an animated GIF / WebP / APNG: picks the frame for the time since it started and schedules the next
-- redraw itself (reactive panels pass `redraw`). st = {} keeps the clock: st.frame / st.playing can be set;
-- ox.animated_reset(st) restarts. A still image (or an unreadable one) is drawn as a plain ui:image.
function ox.animated_reset(st) st.t0, st.paused_at = nil, nil end
function ox.animated(ui, x, y, w, h, src, st, o)
  o = o or {}
  local px = math.floor(math.max(w, h) * (ui.scale or 1) + 0.5)
  if st._src ~= src or st._px ~= px then
    st._src, st._px, st._delays = src, px, ox.image_frames(src, px)
    st.t0 = nil
  end
  local opts = {}
  for k, v in pairs(o) do opts[k] = v end
  local d = st._delays
  if not d or #d < 2 then
    opts.frame = nil
    ui:image(x, y, w, h, src, opts)
    return 1, 1
  end
  local total = 0
  for _, ms in ipairs(d) do total = total + ms end
  local now = ox.now() * 1000
  local playing = o.playing ~= false and st.playing ~= false
  st.t0 = st.t0 or now
  if not playing then
    st.paused_at = st.paused_at or now
  elseif st.paused_at then   -- resume where it stopped
    st.t0 = st.t0 + (now - st.paused_at); st.paused_at = nil
  end
  local t = ((st.paused_at or now) - st.t0) * (o.speed or 1)
  local frame, into = #d, 0
  if o.loop == false and t >= total then
    frame = #d
  else
    t = t % total
    local acc = 0
    for i, ms in ipairs(d) do
      if t < acc + ms then frame, into = i, t - acc; break end
      acc = acc + ms
    end
  end
  st.frame = frame
  opts.frame = frame
  ui:image(x, y, w, h, src, opts)
  -- one timer at a time, for the moment the next frame is due
  if playing and not st._timer and not (o.loop == false and frame == #d and t >= total) then
    local wait = math.max(10, math.floor((d[frame] - into) / (o.speed or 1)))
    st._timer = ox.timer(wait, function()
      st._timer = nil
      if o.redraw then o.redraw() end
    end)
  end
  return frame, #d
end

-- ── charts ──────────────────────────────────────────────────────────────────
local function fin(v) return type(v) == "number" and v == v and v ~= math.huge and v ~= -math.huge end   -- finite number
-- ox.alpha("#rrggbb", 0.25) -> "#rrggbb40"
function ox.alpha(c, a)
  c = tostring(c or "#ffffff")
  if #c == 4 then c = "#" .. c:sub(2, 2):rep(2) .. c:sub(3, 3):rep(2) .. c:sub(4, 4):rep(2) end
  return c:sub(1, 7) .. string.format("%02x", math.floor(math.max(0, math.min(1, a or 1)) * 255 + 0.5))
end
-- ox.nice_ticks(lo, hi, n = 4) -> ticks, lo', hi': "nice" axis steps (1, 2, 2.5, 5 x 10^k) covering lo..hi
function ox.nice_ticks(lo, hi, n)
  n = math.max(1, n or 4)
  if not fin(lo) or not fin(hi) then lo, hi = 0, 1 end
  if hi < lo then lo, hi = hi, lo end
  if hi - lo < 1e-12 then
    local d = math.abs(hi) > 0 and math.abs(hi) * 0.1 or 1
    lo, hi = lo - d, hi + d
  end
  local raw = (hi - lo) / n
  local mag = 10 ^ math.floor(math.log(raw, 10))
  local step = mag * 10
  for _, m in ipairs({ 1, 2, 2.5, 5, 10 }) do
    if raw <= m * mag * (1 + 1e-9) then step = m * mag; break end
  end
  local a, b = math.floor(lo / step + 1e-9) * step, math.ceil(hi / step - 1e-9) * step
  local ticks = {}
  for i = 0, math.floor((b - a) / step + 0.5) do
    local v = a + i * step
    if math.abs(v) < step * 1e-9 then v = 0 end
    ticks[#ticks + 1] = math.tointeger(v) or v   -- 25, not 25.0, for custom formatters
  end
  return ticks, math.tointeger(a) or a, math.tointeger(b) or b
end
local function fmt_num(v)
  if v == math.floor(v) and math.abs(v) < 1e15 then return string.format("%d", v) end
  local s = string.format("%.2f", v):gsub("0+$", ""):gsub("%.$", "")
  return s
end
local chart_palette = { "#7aa2f7", "#9ece6a", "#e0af68", "#f7768e", "#bb9af7", "#7dcfff", "#ff9e64", "#c0caf5" }
local function series_of(data)
  if type(data) ~= "table" then return {} end
  if data.values then return { data } end          -- one series table
  if type(data[1]) == "table" then return data end -- a list of series
  return { { values = data, n = data.n } }         -- plain numbers (gaps allowed with .n)
end
local function series_n(s) return s.n or #s.values end
-- line through the values, broken at nil / NaN gaps; returns path tokens (or nil)
local function line_tokens(s, n, xat, yat)
  local t, pen = {}, false
  for i = 1, n do
    local v = s.values[i]
    if fin(v) then
      t[#t + 1] = pen and "L" or "M"
      t[#t + 1] = xat(i); t[#t + 1] = yat(v)
      pen = true
    else
      pen = false
    end
  end
  return #t > 0 and t or nil
end
-- ox.sparkline(ui, x, y, w, h, values, {color, width = 1.5, fill = true | color, min, max, dot = true})
-- A tiny line chart without axes (CPU / network history in a bar). `fill` shades the area below.
function ox.sparkline(ui, x, y, w, h, values, o)
  o = o or {}
  local n = (type(values) == "table" and (values.n or #values)) or 0
  if n < 1 or w <= 0 or h <= 0 then return end
  local lo, hi = o.min, o.max
  if not lo or not hi then
    local a, b = math.huge, -math.huge
    for i = 1, n do local v = values[i]; if fin(v) then a = math.min(a, v); b = math.max(b, v) end end
    if a == math.huge then return end
    lo, hi = lo or a, hi or b
  end
  if hi - lo < 1e-12 then hi = lo + 1 end
  local col = o.color or ox.theme.accent
  local lw = o.width or 1.5
  local pad = lw / 2
  local function xat(i) return n == 1 and x + w / 2 or x + (i - 1) / (n - 1) * w end
  local function yat(v) return y + pad + (1 - (math.max(lo, math.min(hi, v)) - lo) / (hi - lo)) * (h - 2 * pad) end
  local s = { values = values }
  local t = line_tokens(s, n, xat, yat)
  if not t then return end
  if o.fill then
    -- area: each run of values down to the baseline
    local area, run = {}, nil
    local function close() if run then area[#area + 1] = "L"; area[#area + 1] = run.x1; area[#area + 1] = y + h
      area[#area + 1] = "L"; area[#area + 1] = run.x0; area[#area + 1] = y + h; area[#area + 1] = "Z"; run = nil end end
    for i = 1, n do
      local v = values[i]
      if fin(v) then
        area[#area + 1] = run and "L" or "M"; area[#area + 1] = xat(i); area[#area + 1] = yat(v)
        run = run or { x0 = xat(i) }; run.x1 = xat(i)
      else close() end
    end
    close()
    ui:path(area, { fill = o.fill == true and ox.alpha(col, 0.25) or o.fill })
  end
  ui:path(t, { stroke = col, width = lw, join = "round", cap = "round" })
  if o.dot ~= false and n > 1 then
    local v = values[n]
    if fin(v) then ui:circle(xat(n), yat(v), lw + 1, col) end
  end
end
-- ox.chart(ui, x, y, w, h, data, {kind = "line" | "area" | "bar", min, max, zero = true, ticks = 4, grid = true,
--          labels = {x labels}, label_every, format = fn(v) -> string, legend = true, hover = true, stacked = false,
--          title, color = text colour, grid_color, bar_gap = 0.2, width = 2, points = false})
-- data: a list of numbers (one series) or a list of series {values = {...}, label, color, kind}.
-- Line / area / bar series can be mixed; bars of several series are grouped (or stacked). nil / NaN values
-- leave gaps. With `hover`, the pointer shows a guide line and the values at that index (QtCharts-lite).
-- Returns the plot rect {x, y, w, h} and the index under the pointer (or nil).
function ox.chart(ui, x, y, w, h, data, o)
  o = o or {}
  local series = series_of(data)
  local fg = o.color or ox.theme.fg
  local dim = ox.alpha(fg, 0.55)
  local gridc = o.grid_color or ox.alpha(fg, 0.12)
  local n = 0
  for _, s in ipairs(series) do n = math.max(n, series_n(s)) end
  local function kind(s) return s.kind or o.kind or "line" end
  local bars = {}
  for _, s in ipairs(series) do if kind(s) == "bar" then bars[#bars + 1] = s end end
  -- value range
  local lo, hi = math.huge, -math.huge
  if o.stacked and #bars > 0 then
    for i = 1, n do
      local pos, neg = 0, 0
      for _, s in ipairs(bars) do
        local v = s.values[i]
        if fin(v) then if v >= 0 then pos = pos + v else neg = neg + v end end
      end
      lo = math.min(lo, neg); hi = math.max(hi, pos)
    end
  end
  for _, s in ipairs(series) do
    if not (o.stacked and kind(s) == "bar") then
      for i = 1, series_n(s) do
        local v = s.values[i]
        if fin(v) then lo = math.min(lo, v); hi = math.max(hi, v) end
      end
    end
  end
  if lo == math.huge then lo, hi = 0, 1 end
  if o.zero ~= false or #bars > 0 or kind(series[1] or {}) == "area" then lo = math.min(lo, 0); hi = math.max(hi, 0) end
  local ticks
  if o.min and o.max then
    lo, hi = o.min, o.max
    if hi <= lo then hi = lo + 1 end
    ticks = ox.nice_ticks(lo, hi, o.ticks or 4)
    local keep = {}
    for _, t in ipairs(ticks) do if t >= lo - 1e-9 and t <= hi + 1e-9 then keep[#keep + 1] = t end end
    ticks = keep
  else
    ticks, lo, hi = ox.nice_ticks(o.min or lo, o.max or hi, o.ticks or 4)
  end
  local fmt = o.format or fmt_num
  -- layout: title, y labels on the left, x labels below, legend at the bottom
  local lh = 14
  local top = y + (o.title and lh + 12 or 8)   -- room for the top y label (drawn centred on its line)
  local yw = 0
  if o.axis ~= false then
    for _, t in ipairs(ticks) do yw = math.max(yw, ui:measure(fmt(t), { size = 11 })) end
    yw = yw + 6
  end
  local show_legend = o.legend ~= false and #series > 1
  local bottom = y + h - (o.labels and lh + 4 or 2) - (show_legend and lh + 6 or 0)
  local px, pw = x + yw, w - yw - 4
  local py, ph = top, bottom - top
  if pw < 4 or ph < 4 then return { x = px, y = py, w = math.max(0, pw), h = math.max(0, ph) }, nil end
  if o.title then ox.textc(ui, x, y, lh + 2, tostring(o.title), { color = fg, bold = true, maxw = w }) end
  local function yat(v) return py + (1 - (v - lo) / (hi - lo)) * ph end
  local slot = pw / math.max(1, n)
  local has_bars = #bars > 0
  local function xat(i) -- centre of index i
    if has_bars or n == 1 then return px + (i - 0.5) * slot end
    return px + (i - 1) / (n - 1) * pw
  end
  -- grid + y labels
  for _, t in ipairs(ticks) do
    local ty = math.floor(yat(t)) + 0.5
    if o.grid ~= false then ui:rect(px, math.floor(ty), pw, 1, t == 0 and ox.alpha(fg, 0.3) or gridc) end
    if o.axis ~= false then
      local s = fmt(t)
      ui:text(px - 6 - ui:measure(s, { size = 11 }), ty - 7, s, { size = 11, color = dim })
    end
  end
  -- x labels (thinned so they don't collide)
  if o.labels and n > 0 then
    local every = o.label_every
    if not every then
      local widest = 0
      for i = 1, n do widest = math.max(widest, ui:measure(tostring(o.labels[i] or ""), { size = 11 })) end
      every = math.max(1, math.ceil((widest + 8) / math.max(1, has_bars and slot or pw / math.max(1, n - 1))))
    end
    for i = 1, n, every do
      local l = o.labels[i]
      if l ~= nil then
        local s = tostring(l)
        local tw = ui:measure(s, { size = 11 })
        local lx = math.max(x, math.min(x + w - tw, xat(i) - tw / 2))
        ui:text(lx, bottom + 3, s, { size = 11, color = dim })
      end
    end
  end
  ui:push_clip(px, py - 2, pw, ph + 4)
  -- bars
  if has_bars then
    local gap = slot * (o.bar_gap or 0.2)
    local groups = o.stacked and 1 or #bars
    local bw = math.max(1, (slot - gap) / groups)
    local base = yat(math.max(lo, math.min(hi, 0)))
    for i = 1, n do
      local pos, neg = 0, 0
      for bi, s in ipairs(bars) do
        local v = s.values[i]
        if fin(v) then
          local col = s.color or chart_palette[(bi - 1) % #chart_palette + 1]
          local bx = px + (i - 1) * slot + gap / 2 + (o.stacked and 0 or (bi - 1) * bw)
          local y0, y1
          if o.stacked then
            if v >= 0 then y0, y1 = yat(pos), yat(pos + v); pos = pos + v
            else y0, y1 = yat(neg), yat(neg + v); neg = neg + v end
          else
            y0, y1 = base, yat(v)
          end
          local ty, bh = math.min(y0, y1), math.abs(y1 - y0)
          if bh > 0 then ui:rrect(bx, ty, math.max(1, bw - (groups > 1 and 1 or 0)), bh, math.min(3, bw / 3, bh / 2), col) end
        end
      end
    end
  end
  -- lines / areas
  for si, s in ipairs(series) do
    local k = kind(s)
    if k ~= "bar" then
      local col = s.color or chart_palette[(si - 1) % #chart_palette + 1]
      local sn = series_n(s)
      local t = line_tokens(s, sn, xat, yat)
      if t and k == "area" then
        local base = yat(math.max(lo, math.min(hi, 0)))
        local area, run = {}, nil
        local function close() if run then for _, v in ipairs({ "L", run.x1, base, "L", run.x0, base, "Z" }) do area[#area + 1] = v end; run = nil end end
        for i = 1, sn do
          local v = s.values[i]
          if fin(v) then
            area[#area + 1] = run and "L" or "M"; area[#area + 1] = xat(i); area[#area + 1] = yat(v)
            run = run or { x0 = xat(i) }; run.x1 = xat(i)
          else close() end
        end
        close()
        ui:path(area, { fill = { ox.alpha(col, 0.35), ox.alpha(col, 0.02), angle = 90 } })
      end
      if t then ui:path(t, { stroke = col, width = s.width or o.width or 2, join = "round", cap = "round" }) end
      if o.points or s.points then
        for i = 1, sn do
          local v = s.values[i]
          if fin(v) then ui:circle(xat(i), yat(v), 2.5, col) end
        end
      end
    end
  end
  ui:pop_clip()
  -- legend
  if show_legend then
    local lx, ly = px, y + h - lh - 2
    for si, s in ipairs(series) do
      local col = s.color or chart_palette[(si - 1) % #chart_palette + 1]
      local label = tostring(s.label or ("series " .. si))
      ui:rrect(lx, ly + 3, 10, 10, 2, col)
      local tw = ui:text(lx + 14, ly, label, { size = 11, color = dim })
      lx = lx + 14 + (tw or ui:measure(label, { size = 11 })) + 14
    end
  end
  -- hover readout
  local hit = nil
  if o.hover ~= false and n > 0 then
    local mx, my = ui:pointer()
    if mx and mx >= px and mx < px + pw and my >= py and my < py + ph then
      if has_bars or n == 1 then hit = math.max(1, math.min(n, math.floor((mx - px) / slot) + 1))
      else hit = math.max(1, math.min(n, math.floor((mx - px) / pw * (n - 1) + 1.5))) end
      local gx = xat(hit)
      ui:rect(math.floor(gx), py, 1, ph, ox.alpha(fg, 0.35))
      local lines = {}
      if o.labels and o.labels[hit] ~= nil then lines[#lines + 1] = { text = tostring(o.labels[hit]), bold = true } end
      for si, s in ipairs(series) do
        local v = s.values[hit]
        if fin(v) then
          local col = s.color or chart_palette[(si - 1) % #chart_palette + 1]
          if kind(s) ~= "bar" then ui:circle(gx, yat(math.max(lo, math.min(hi, v))), 3.5, col) end
          lines[#lines + 1] = { text = (s.label and (tostring(s.label) .. ": ") or "") .. fmt(v), color = col }
        end
      end
      if #lines > 0 then
        local bw2 = 0
        for _, l in ipairs(lines) do bw2 = math.max(bw2, ui:measure(l.text, { size = 11, bold = l.bold })) end
        local bw, bh = bw2 + 16 + 10, #lines * lh + 8
        local bx = gx + 10
        if bx + bw > x + w then bx = gx - 10 - bw end
        local by = math.max(y, math.min(y + h - bh, my - bh / 2))
        ui:rrect(bx, by, bw, bh, 4, ox.alpha(ox.theme.bg, 0.92))
        ui:rrect(bx, by, bw, bh, 4, ox.alpha(fg, 0.2), 1)
        for li, l in ipairs(lines) do
          local ly = by + 4 + (li - 1) * lh
          if l.color then ui:rrect(bx + 6, ly + 3, 8, 8, 2, l.color) end
          ui:text(bx + (l.color and 18 or 8), ly, l.text, { size = 11, bold = l.bold, color = fg })
        end
      end
    end
  end
  return { x = px, y = py, w = pw, h = ph }, hit
end

-- ── text area ───────────────────────────────────────────────────────────────
-- ox.textarea(ui, x, y, w, h, state, {line_numbers = false, gutter_color, focused, placeholder, color, bg, border, accent,
--             sel_color, size, font, pad = 6, focus, id, on_click})
-- Multi-line, word-wrapped editor. state = { text, cursor, sel } as for
-- ox.textfield; state.offset is the vertical scroll in pixels. Feed keys with
--   ox.textedit(st, name, text, mods, { multiline = true, on_change = ... })
-- (Return inserts a newline, Ctrl+Return submits; Up / Down / Page keys move by
-- wrapped line and Home / End go to the line start / end - resolved on the next
-- draw, where the layout is known). Click / drag / double-click select; the
-- wheel scrolls; the view follows the cursor while you type.
-- ox.textarea_layout(measure, text, width) -> lines {a, e, next}: codepoint
-- indices; the caret may sit at a..e on a line; `next` is where the following
-- line starts. Pure (tested without a UI).
function ox.textarea_layout(measure, text, width, cache)
  width = math.max(width or 0, 0)
  local function wrap_line(l)   -- visual lines of one logical line, offsets relative to its start
    local out = {}
    local len = te.len(l)
    local s = 0
    while true do
      if measure(te.sub(l, s, len)) <= width then
        out[#out + 1] = { a = s, e = len, next = len + 1 }
        break
      end
      -- largest k whose first k chars fit (at least one char per line)
      local lo, hi = 1, len - s
      while lo < hi do
        local mid = (lo + hi + 1) // 2
        if measure(te.sub(l, s, s + mid)) <= width then lo = mid else hi = mid - 1 end
      end
      local cut, forced = lo, false
      if te.sub(l, s + lo, s + lo + 1) == " " then
        cut = lo + 1                       -- the fitting part ends right before a space: break there
      else
        -- prefer breaking after the last space inside the fitting part
        local seg = te.sub(l, s, s + lo)
        local sp = seg:match("^.*() ")
        local k = sp and (utf8.len(seg, 1, sp) or sp) or 0
        if k > 0 then cut = k else forced = true end
      end
      -- a space break hides the space (caret stops before it); a forced
      -- mid-word break keeps every character visible on this line
      out[#out + 1] = { a = s, e = forced and (s + cut) or (s + cut - 1), next = s + cut }
      if cut < 1 then cut = 1 end
      s = s + cut
      if s >= len then
        -- nothing left: a trailing space break still leaves an (empty) last row for the caret
        if forced then out[#out].next = len + 1 else out[#out + 1] = { a = len, e = len, next = len + 1 } end
        break
      end
    end
    return out
  end
  local lines, pos = {}, 0
  local logical = {}
  for l in (text .. "\n"):gmatch("(.-)\n") do logical[#logical + 1] = l end
  for li, l in ipairs(logical) do
    -- `cache` (kept by the caller while width / font stay the same) remembers the
    -- wrapping of every logical line, so an edit only re-wraps the line it touched
    local store = cache and (cache.l or (function() cache.l = {}; return cache.l end)())
    local rel = store and store[l]
    if not rel then
      rel = wrap_line(l)
      if cache then
        cache.n = (cache.n or 0) + 1
        if cache.n > 4000 then cache.l = {}; store = cache.l; cache.n = 1 end
        store[l] = rel
      end
    end
    for k, r in ipairs(rel) do
      lines[#lines + 1] = { a = pos + r.a, e = pos + r.e, next = pos + r.next, hard = li < #logical and k == #rel }
    end
    pos = pos + te.len(l) + 1
  end
  return lines
end
local function area_line(lay, pos)
  for i, L in ipairs(lay) do if pos <= L.e then return i end end
  return #lay
end
function ox.textarea(ui, x, y, w, h, st, o)
  o = o or {}
  st.text = st.text or ""
  local n = te.len(st.text)
  st.cursor = math.max(0, math.min(n, st.cursor or n))
  if st.sel then st.sel = math.max(0, math.min(n, st.sel)) end
  local focused = o.focused ~= false
  local fid = o.id or "textarea"
  if o.focus then
    o.focus:item(fid)
    if o.focused == nil then focused = o.focus:is(fid) end
  end
  local pad = o.pad or 6
  local topts = { color = o.color or ox.theme.fg, size = o.size, font = o.font }
  local _, lh = ui:measure("Ag", topts)
  lh = math.ceil(lh)
  local cx, cy, cw, ch = x + 1, y + 1, w - 2, h - 2
  -- optional line-number gutter (logical lines, shown on the first row of each)
  local gut = 0
  if o.line_numbers then
    local _, nl = st.text:gsub("\n", "")
    gut = math.ceil(ui:measure(tostring(nl + 1), topts)) + 12
  end
  local inner = math.max(10, cw - 2 * pad - 6 - gut)   -- room for the scroll bar and the gutter
  local function measure(str) return (ui:measure(str, topts)) end
  -- layout, cached while text / width / font stay the same
  local key = inner .. "|" .. tostring(o.size) .. "|" .. tostring(o.font)
  if st._lay_text ~= st.text or st._lay_key ~= key then
    if st._lay_key ~= key then st._lay_cache = {} end   -- width / font changed: forget the wrapping
    st._lay, st._lay_text, st._lay_key = ox.textarea_layout(measure, st.text, inner, st._lay_cache), st.text, key
  end
  local lay = st._lay
  local function pos_at(i, px)   -- caret index on line i nearest to pixel offset px
    local L = lay[i]
    return L.a + math.min(hit(ui, te.sub(st.text, L.a, L.e), px, topts), L.e - L.a)
  end
  local function x_of(pos)
    local L = lay[area_line(lay, pos)]
    return measure(te.sub(st.text, L.a, pos))
  end
  local function set_cursor(to, shift)
    if shift then st.sel = st.sel or st.cursor else st.sel = nil end
    st.cursor = to
    if st.sel == st.cursor then st.sel = nil end
  end
  -- deferred keyboard moves (need the layout)
  local rows = math.max(1, math.floor(ch / lh))
  if st._v then
    local v = st._v; st._v = nil
    local i = area_line(lay, st.cursor)
    if st._want == nil or st._wantcur ~= st.cursor then st._want = x_of(st.cursor) end
    local want = st._want
    local to
    if v.name == "Home" then to = lay[i].a; want = nil
    elseif v.name == "End" then to = lay[i].e; want = nil
    else
      local d = (v.name == "Up" or v.name == "Prior" or v.name == "Page_Up") and -1 or 1
      local step = (v.name == "Up" or v.name == "Down") and 1 or math.max(1, rows - 1)
      local j = i + d * step
      if j < 1 then to = 0; want = nil
      elseif j > #lay then to = n; want = nil
      else to = pos_at(j, want) end
    end
    set_cursor(to, v.shift)
    st._want, st._wantcur = want, want and st.cursor or nil
    st._follow = true
  end
  -- pointer input from the last event, resolved here where the layout is known
  if st._py then
    local i = math.max(1, math.min(#lay, math.floor(st._py / lh) + 1))
    local to = pos_at(i, st._px)
    if st._press then st.sel, st._anchor = nil, to
    elseif st._anchor and to ~= st._anchor then st.sel = st._anchor end
    st.cursor = to
    if st.sel == st.cursor then st.sel = nil end
    st._px, st._py, st._press = nil, nil, nil
    st._want = nil
  end
  if st._dbl then
    local cnt = st._dbl; st._dbl = nil
    if cnt == 2 then
      local b = te.word_right(st.text, st.cursor)
      local a = te.word_left(st.text, b)
      if a < b then st.sel, st.cursor = a, b end
    elseif cnt >= 3 then
      -- the whole logical line (between newlines), not just the wrapped row
      local a, b = st.cursor, st.cursor
      while a > 0 and te.sub(st.text, a - 1, a) ~= "\n" do a = a - 1 end
      while b < n and te.sub(st.text, b, b + 1) ~= "\n" do b = b + 1 end
      if a < b then st.sel, st.cursor = a, b end
    end
  end
  local ci = area_line(lay, st.cursor)
  -- keep the cursor in view when it (or the text) changed
  local content_h = #lay * lh + 2 * pad
  if st._follow or st._seen_cursor ~= st.cursor or st._seen_text ~= st.text then
    local top, bottom = pad + (ci - 1) * lh, pad + ci * lh
    scroll_stop(st)
    st.offset = st.offset or 0
    if top - pad < st.offset then st.offset = top - pad end
    if bottom + pad > st.offset + ch then st.offset = bottom + pad - ch end
    st._follow = nil
  end
  st._seen_cursor, st._seen_text = st.cursor, st.text
  if not o.plain then   -- plain = no background or frame (ox.selectable)
    ui:rrect(x, y, w, h, ox.theme.radius, o.bg or ox.theme.bg)
    ui:rrect(x, y, w, h, ox.theme.radius, focused and (o.accent or ox.theme.accent) or (o.border or ox.theme.track), 1)
  end
  local first_draw = true
  ox.scroll(ui, cx, cy, cw, ch, content_h, st, function(ui, _, sy)
    local tx = x + pad + gut
    local nums
    if gut > 0 then   -- logical line number of each row that starts a line
      nums = {}
      local n = 0
      for i2, L2 in ipairs(lay) do
        if i2 == 1 or lay[i2 - 1].hard then n = n + 1; nums[i2] = n end
      end
    end
    local ty0 = sy + pad
    local a, b = te.range(st)
    local pre = focused and st.preedit or nil
    local show_ph = st.text == "" and o.placeholder and not pre
    local first = math.max(1, math.floor((cy - ty0) / lh) + 1)
    local last = math.min(#lay, math.ceil((cy + ch - ty0) / lh))
    for i = first, last do
      local L = lay[i]
      local ly = ty0 + (i - 1) * lh
      local line = te.sub(st.text, L.a, L.e)
      if nums and nums[i] then
        local label = tostring(nums[i])
        ui:text(x + pad + gut - 8 - ui:measure(label, topts), ly, label, { color = o.gutter_color or "#606060", size = o.size, font = o.font })
      end
      if a and focused and b > L.a and a <= L.e + (L.hard and 0 or 1) then
        local s0, e0 = math.max(a, L.a), math.min(b, L.e)
        local sx = measure(te.sub(st.text, L.a, s0))
        local ex = measure(te.sub(st.text, L.a, e0))
        if b > L.e then   -- the break (newline / wrapped space) is selected too
          ex = L.hard and ex + 4 or measure(te.sub(st.text, L.a, math.min(b, L.next)))
        end
        if ex > sx then ui:rect(tx + sx, ly, ex - sx, lh, o.sel_color or ox.theme.pressed) end
      end
      if show_ph and i == 1 then
        ui:text(tx, ly, o.placeholder, { color = o.placeholder_color or ox.theme.track, size = o.size, font = o.font })
      elseif line ~= "" then
        ui:text(tx, ly, line, topts)
      end
    end
    if focused and not o.readonly and ci >= first and ci <= last then   -- no caret in read-only text
      local L = lay[ci]
      local ly = ty0 + (ci - 1) * lh
      local cxp = tx + measure(te.sub(st.text, L.a, st.cursor))
      if pre then
        local pw = measure(pre)
        ui:rect(cxp, ly, pw, lh, o.bg or ox.theme.bg)
        ui:text(cxp, ly, pre, topts)
        ui:rect(cxp, ly + lh - 1, pw, 1, topts.color)
        cxp = cxp + pw
      end
      ui:rect(cxp, ly, 1, lh, o.accent or ox.theme.accent)
      if ui.ime_cursor then ui:ime_cursor(cxp, ly, 1, lh) end
    end
    ui:area(cx, sy, cw - 6, math.max(content_h, ch), {
      cursor = "text",
      click = function(_, _, _, count)
        if o.focus then o.focus:set(fid) end
        if count and count >= 2 then st._dbl = count end
        if o.on_click then o.on_click() end
      end,
      drag = function(mx, my)
        st._px, st._py = mx - (x + pad + gut), my - (sy + pad)
        if not st._dragging then st._dragging = true; st._press = true end
      end,
      release = function() st._dragging = nil; st._anchor = nil end,
    })
  end, o)
end

-- ── reactive state ──────────────────────────────────────────────────────────
-- local S = ox.state{ cpu = 0 }      -- a table that remembers who reads it
-- ox.panel{ reactive = true, draw = function(ui) ... S.cpu ... end }
-- A reactive panel is not redrawn after every Lua callback; it is redrawn
-- when a key it read during its last draw is assigned a different value
-- (plus input, configure, scale and panel:redraw()). Only top-level keys are
-- tracked: assign a new table (S.list = new) rather than mutating S.list[i].
local drawing = nil -- reactive panel whose draw is running
local raw_of = setmetatable({}, { __mode = "k" })
function ox.state(init)
  local data, watch = {}, {}
  for k, v in pairs(init or {}) do data[k] = v end
  local proxy = setmetatable({}, {
    __index = function(_, k)
      if drawing then
        local w = watch[k]
        if not w then w = {}; watch[k] = w end
        w[drawing] = true
      end
      return data[k]
    end,
    __newindex = function(_, k, v)
      local old = data[k]
      data[k] = v
      if old == v and type(v) ~= "table" then return end
      local w = watch[k]
      if w then
        watch[k] = nil
        for p in pairs(w) do p:redraw() end
      end
    end,
    __pairs = function() return next, data, nil end,
    __len = function() return #data end,
  })
  raw_of[proxy] = data
  return proxy
end
-- underlying plain table (no tracking), e.g. for ox.json.encode
function ox.raw(s) return raw_of[s] or s end

local native_panel = ox.panel
function ox.panel(spec)
  if not spec.reactive or type(spec.draw) ~= "function" then return native_panel(spec) end
  local draw, p = spec.draw, nil
  spec.draw = function(ui)
    local prev = drawing
    drawing = p
    local ok, err = pcall(draw, ui)
    drawing = prev
    if not ok then error(err, 0) end
  end
  p = native_panel(spec)
  return p
end

-- ── drawer ──────────────────────────────────────────────────────────────────
-- local d = ox.drawer{edge = "right" | "left" | "top" | "bottom", size = 360, draw = fn(ui, x, y, w, h, d),
--                     modal = true, dim = 0.35, duration = 220, screen, namespace, keyboard = "ondemand",
--                     key = fn(name, text, mods), on_open, on_close}
-- d:open()  d:close()  d:toggle()  d.is_open  d.t (0..1 slide progress)
-- QML Drawer for layer-shell: a side panel that slides in from a screen edge. modal = true covers the
-- screen with a dimmed backdrop (click it, or press Escape, to close); modal = false is only as large as
-- the drawer. The panel exists only while open or animating.
function ox.drawer(o)
  local D = { is_open = false, t = 0 }
  local edge = o.edge or "right"
  local size = o.size or 360
  local horiz = edge == "left" or edge == "right"
  local anchor = o.modal == false and ({ left = "top bottom left", right = "top bottom right",
    top = "top left right", bottom = "bottom left right" })[edge] or "top bottom left right"
  local cancel
  local p
  local function animate(to, done)
    if cancel then cancel() end
    local from = D.t
    cancel = ox.animate(o.duration or 220, function(k)
      D.t = from + (to - from) * k
      if p then p:redraw() end
    end, { ease = ox.ease.out_cubic, done = function() cancel = nil; if done then done() end end })
  end
  p = ox.panel{
    anchor = anchor, layer = o.layer or "overlay", screen = o.screen, namespace = o.namespace or "oxshell-drawer",
    width = (o.modal == false and horiz) and size or nil, height = (o.modal == false and not horiz) and size or nil,
    exclusive = false, keyboard = o.keyboard or "ondemand", visible = false,
    key = function(name, text, mods)
      if name == "Escape" then D:close(); return end
      if o.key then o.key(name, text, mods) end
    end,
    draw = function(ui)
      local W, H = ui.w, ui.h
      local t = D.t
      if o.modal ~= false then
        ui:rect(0, 0, W, H, ox.alpha("#000000", (o.dim or 0.35) * t))
        ui:area(0, 0, W, H, { click = function() D:close() end, wheel = function() end })
      end
      local dw, dh = horiz and math.min(size, W) or W, horiz and H or math.min(size, H)
      local dx, dy = 0, 0
      if edge == "right" then dx = W - dw elseif edge == "bottom" then dy = H - dh end
      -- slide: offset toward the edge by (1 - t) of the drawer's size
      local off = (1 - t) * (horiz and dw or dh)
      if edge == "right" then dx = dx + off elseif edge == "left" then dx = dx - off
      elseif edge == "bottom" then dy = dy + off else dy = dy - off end
      ui:push_clip(dx, dy, dw, dh)
      ui:rect(dx, dy, dw, dh, o.bg or ox.theme.bg)
      ui:area(dx, dy, dw, dh, { click = function() end, wheel = function() end })   -- the drawer itself takes clicks
      if o.draw then o.draw(ui, dx, dy, dw, dh, D) end
      ui:pop_clip()
    end,
  }
  D.panel = p
  function D:open()
    if self.is_open then return end
    self.is_open = true
    p:show()
    if o.on_open then o.on_open() end
    animate(1)
  end
  function D:close()
    if not self.is_open then return end
    self.is_open = false
    if o.on_close then o.on_close() end
    animate(0, function() if not self.is_open then p:hide() end end)
  end
  function D:toggle() if self.is_open then self:close() else self:open() end; return self.is_open end
  return D
end

-- ── rich text ───────────────────────────────────────────────────────────────
-- ox.spans(ui, x, y, spans, opts) -> width, height
-- spans: { "plain", { "bold", bold = true }, { " red", color = "#f00", italic = true, size = 14 } }
-- Each span inherits opts (color, size, font, bold, italic). Drawn on one line,
-- baselines aligned for mixed sizes. opts.maxw clips the line.
function ox.spans(ui, x, y, spans, o)
  o = o or {}
  local items, h, asc = {}, 0, 0
  for _, sp in ipairs(spans) do
    if type(sp) == "string" then sp = { sp } end
    local t = { color = sp.color or o.color, size = sp.size or o.size, font = sp.font or o.font,
                bold = sp.bold == nil and o.bold or sp.bold, italic = sp.italic == nil and o.italic or sp.italic }
    local s = sp[1] or sp.text or ""
    local w, sh = ui:measure(s, t)
    items[#items + 1] = { s = s, t = t, w = w, h = sh }
    if sh > h then h = sh end
  end
  if o.maxw then ui:push_clip(x, y, o.maxw, h) end
  local cx = x
  for _, it in ipairs(items) do
    -- line boxes scale with font size: align bottoms ≈ baselines
    ui:text(cx, y + (h - it.h), it.s, it.t)
    cx = cx + it.w
  end
  if o.maxw then ui:pop_clip() end
  return cx - x, h
end

-- Minimal Pango-style markup (notification bodies): <b> <i> <u> (ignored),
-- <span color|foreground="#rrggbb" size=... weight="bold" style="italic">,
-- <a href=...> (accent coloured), &lt; &gt; &amp; &quot; &apos;. Newlines
-- split lines. Returns a list of lines, each a list of spans for ox.spans.
function ox.parse_markup(s, o)
  o = o or {}
  local function unesc(t)
    return (t:gsub("&lt;", "<"):gsub("&gt;", ">"):gsub("&quot;", '"'):gsub("&apos;", "'"):gsub("&#(%d+);", function(n)
      return utf8.char(tonumber(n))
    end):gsub("&amp;", "&"))
  end
  local lines, line = {}, {}
  local stack = { {} }
  local function cur()
    local st = {}
    for _, f in ipairs(stack) do for k, v in pairs(f) do st[k] = v end end
    return st
  end
  local function emit(text)
    local parts = ox.split(text, "\n")
    for i, p in ipairs(parts) do
      if i > 1 then lines[#lines + 1] = line; line = {} end
      if p ~= "" then
        local sp = cur()
        sp[1] = unesc(p)
        line[#line + 1] = sp
      end
    end
  end
  local i = 1
  while i <= #s do
    local a, b, close, tag, attrs = s:find("<(/?)(%a+)([^>]*)>", i)
    if not a then emit(s:sub(i)); break end
    if a > i then emit(s:sub(i, a - 1)) end
    tag = tag:lower()
    if close == "/" then
      if #stack > 1 then table.remove(stack) end
    elseif tag == "br" then
      lines[#lines + 1] = line; line = {}
    else
      local f = {}
      if tag == "b" or tag == "strong" then f.bold = true
      elseif tag == "i" or tag == "em" then f.italic = true
      elseif tag == "a" then f.color = o.link or "#7aa2f7"
      elseif tag == "span" then
        local c = attrs:match("color%s*=%s*[\"']([^\"']+)") or attrs:match("foreground%s*=%s*[\"']([^\"']+)")
        if c then f.color = c end
        if attrs:match("weight%s*=%s*[\"']bold") then f.bold = true end
        if attrs:match("style%s*=%s*[\"']italic") then f.italic = true end
        local sz = attrs:match("size%s*=%s*[\"'](%d+)")
        if sz then f.size = tonumber(sz) / 1024 end   -- pango units
      end
      if not attrs:match("/%s*$") then stack[#stack + 1] = f end
    end
    i = b + 1
  end
  lines[#lines + 1] = line
  return lines
end

-- ── pie / donut, ring gauge ─────────────────────────────────────────────────
-- ox.pie(ui, x, y, w, h, data, {donut = 0 (inner radius ratio, e.g. 0.6), gap = 1.5 (deg), start = -90,
--        legend = true, hover = true, format = fn(v, share), center = "text" | fn(hovered_slice) -> text})
--   -> hovered index | nil       (QtCharts PieSeries)
-- data: numbers or {value, label, color}. Slices go clockwise from `start`; the hovered one moves out a
-- little and a tooltip shows "label: value (share %)".
function ox.pie(ui, x, y, w, h, data, o)
  o = o or {}
  local items, total = {}, 0
  for i, d in ipairs(data or {}) do
    local v = type(d) == "table" and (d.value or d[1]) or d
    v = fin(v) and math.max(0, v) or 0
    items[i] = { v = v, label = type(d) == "table" and (d.label or d[2]) or nil,
                 color = type(d) == "table" and d.color or chart_palette[(i - 1) % #chart_palette + 1] }
    total = total + v
  end
  local fg = o.color or ox.theme.fg
  local legend = o.legend ~= false and #items > 0
  local lw = 0
  if legend then
    for _, it in ipairs(items) do if it.label then lw = math.max(lw, ui:measure(tostring(it.label), { size = 11 })) end end
    lw = lw > 0 and lw + 26 or 0
  end
  local pw = w - lw
  local r = math.max(0, math.min(pw, h) / 2 - 6)
  local cx, cy = x + pw / 2, y + h / 2
  if total <= 0 or r <= 0 then
    if r > 0 then ui:arc(cx, cy, r * (1 - (o.donut or 0) / 2), 0, 360, ox.alpha(fg, 0.12), math.max(1, r * ((o.donut or 0) > 0 and (1 - o.donut) or 1))) end
    return nil
  end
  local inner = math.max(0, math.min(0.95, o.donut or 0))
  local gap = #items > 1 and (o.gap or 1.5) or 0
  local start = o.start or -90
  -- hit test: angle and distance of the pointer
  local hit
  local mx, my = ui:pointer()
  if o.hover ~= false and mx then
    local dx, dy = mx - cx, my - cy
    local dist = math.sqrt(dx * dx + dy * dy)
    if dist <= r + 4 and dist >= r * inner then
      local ang = (math.deg(math.atan(dy, dx)) - start) % 360
      local acc = 0
      for i, it in ipairs(items) do
        local sweep = it.v / total * 360
        if ang >= acc and ang < acc + sweep then hit = i; break end
        acc = acc + sweep
      end
    end
  end
  local acc = start
  for i, it in ipairs(items) do
    local sweep = it.v / total * 360
    if sweep > 0 then
      local a0, a1 = acc + gap / 2, acc + sweep - gap / 2
      if a1 <= a0 then a0, a1 = acc, acc + sweep end
      local ox_, oy_ = 0, 0
      if hit == i then
        local mid = math.rad((a0 + a1) / 2)
        ox_, oy_ = math.cos(mid) * 4, math.sin(mid) * 4
      end
      if inner > 0 then
        local rm, wd = r * (1 + inner) / 2, r * (1 - inner)
        ui:arc(cx + ox_, cy + oy_, rm, a0, a1, it.color, wd, { cap = "butt" })
      else
        ui:arc(cx + ox_, cy + oy_, r, a0, a1, it.color)
      end
    end
    acc = acc + sweep
  end
  local fmt = o.format or function(v, share) return string.format("%s (%.0f%%)", fmt_num(v), share * 100) end
  if inner > 0 and o.center then
    local t = type(o.center) == "function" and o.center(hit and items[hit] or nil) or tostring(o.center)
    if t and t ~= "" then
      local tw, th = ui:measure(t, { bold = true })
      ui:text(cx - tw / 2, cy - th / 2, t, { bold = true, color = fg })
    end
  end
  if legend and lw > 0 then
    local ly = cy - #items * 16 / 2
    for i, it in ipairs(items) do
      if it.label then
        ui:rrect(x + pw + 6, ly + 3, 10, 10, 2, it.color)
        ui:text(x + pw + 20, ly, tostring(it.label), { size = 11, color = hit == i and fg or ox.alpha(fg, 0.7) })
        ly = ly + 16
      end
    end
  end
  if hit then
    local it = items[hit]
    local t = (it.label and (tostring(it.label) .. ": ") or "") .. fmt(it.v, it.v / total)
    local tw = ui:measure(t, { size = 11 })
    local bx = math.max(x, math.min(x + w - tw - 16, mx + 12))
    local by = math.max(y, math.min(y + h - 22, my - 28))
    ui:rrect(bx, by, tw + 16, 22, 4, ox.alpha(ox.theme.bg, 0.92))
    ui:rrect(bx, by, tw + 16, 22, 4, ox.alpha(fg, 0.2), 1)
    ui:text(bx + 8, by + 4, t, { size = 11, color = fg })
  end
  return hit
end

-- ox.ring(ui, cx, cy, r, value 0..1 | nil, {width = r / 5, color = accent, track, start = -225, sweep = 270,
--         label = "text" | true (percentage), size})   (QtQuick.Extras CircularGauge / a progress ring)
-- nil value: an indeterminate spinning arc (schedules its own redraws).
function ox.ring(ui, cx, cy, r, value, o)
  o = o or {}
  local wd = o.width or math.max(2, r / 5)
  local start, sweep = o.start or -225, o.sweep or 270
  local rr = r - wd / 2
  if rr <= 0 then return end
  ui:arc(cx, cy, rr, start, start + sweep, o.track or ox.theme.track, wd)
  if value == nil then
    local t = (ox.now() * 360) % 360
    ui:arc(cx, cy, rr, start + t, start + t + 70, o.color or ox.theme.accent, wd)
    ox.timer(33, function() if o.redraw then o.redraw() end end)   -- the next spin step
    return
  end
  local v = math.max(0, math.min(1, fin(value) and value or 0))
  if v > 0 then ui:arc(cx, cy, rr, start, start + sweep * v, o.color or ox.theme.accent, wd) end
  local label = o.label == true and string.format("%.0f%%", v * 100) or o.label
  if label then
    local tw, th = ui:measure(tostring(label), { size = o.size, bold = true })
    ui:text(cx - tw / 2, cy - th / 2, tostring(label), { size = o.size, bold = true, color = o.text_color or ox.theme.fg })
  end
end

-- ── toasts ──────────────────────────────────────────────────────────────────
-- ox.toast(text, {timeout = 3000, action = {label, fn}, color, icon}) -> id    (Material Snackbar)
-- ox.toasts(ui, x, y, w, {gap = 6, align = "bottom" | "top", redraw}) draws the live toasts in any panel,
-- newest nearest the anchor, fading out at the end. ox.toast_dismiss(id). Each toast schedules the redraw
-- for its fade and removal itself.
local toast_list, toast_seq = {}, 0
ox._toasts = toast_list
function ox.toast(text, o)
  o = o or {}
  toast_seq = toast_seq + 1
  local t = { id = toast_seq, text = tostring(text or ""), t0 = ox.now(), ms = o.timeout or 3000, action = o.action,
              color = o.color, icon = o.icon }
  table.insert(toast_list, 1, t)
  while #toast_list > 5 do table.remove(toast_list) end
  local function tick()
    if not t.gone and (ox.now() - t.t0) * 1000 < t.ms then
      ox.timer(math.max(16, math.min(250, t.ms - (ox.now() - t.t0) * 1000 - 200)), tick)
    else
      for i, x in ipairs(toast_list) do if x == t then table.remove(toast_list, i) end end
    end
  end
  ox.timer(16, tick)
  return t.id
end
function ox.toast_dismiss(id)
  for i, t in ipairs(toast_list) do if t.id == id then t.gone = true; table.remove(toast_list, i); return true end end
  return false
end
function ox.toasts(ui, x, y, w, o)
  o = o or {}
  local gap, top = o.gap or 6, o.align == "top"
  local cy = y
  local now = ox.now()
  for _, t in ipairs(toast_list) do
    local left = t.ms - (now - t.t0) * 1000
    local a = math.max(0, math.min(1, left / 200, (now - t.t0) * 1000 / 150))
    local aw = t.action and (ui:measure(t.action[1] or t.action.label or "") + 20) or 0
    local _, th = ui:measure(t.text, { wrap = w - 24 - aw })
    local h = math.max(36, th + 16)
    local by = top and cy or cy - h
    ui:rrect(x, by, w, h, 8, ox.alpha(t.color or "#323232", 0.95 * a))
    ui:text(x + 12, by + (h - th) / 2, t.text, { wrap = w - 24 - aw, color = ox.alpha("#ffffff", a) })
    if t.action then
      local label = t.action[1] or t.action.label or ""
      local fn = t.action[2] or t.action.fn
      ui:text(x + w - aw + 4, by + (h - 14) / 2, label, { bold = true, color = ox.alpha(ox.theme.accent, a) })
      ui:area(x + w - aw, by, aw, h, { click = function() if fn then fn() end; ox.toast_dismiss(t.id) end })
    end
    cy = top and (cy + h + gap) or (cy - h - gap)
  end
  if #toast_list > 0 and o.redraw then ox.timer(50, o.redraw) end
end

-- ── more controls: dial, tumbler, delay button, group box ───────────────────
-- ox.dial(ui, cx, cy, r, value, {min = 0, max = 1, step, start = -135, sweep = 270, on_change = fn(v), color,
--         track, label = true | "text", disabled})                     (QML Dial)
-- A rotary knob: drag around it (or up / down), wheel to step. ox.dial_key(value, name, o) -> new value | nil.
local function snap(v, lo, hi, step)
  v = math.max(lo, math.min(hi, v))
  if step and step > 0 then v = lo + math.floor((v - lo) / step + 0.5) * step end
  return math.max(lo, math.min(hi, v))
end
function ox.dial(ui, cx, cy, r, value, o)
  o = o or {}
  local lo, hi = o.min or 0, o.max or 1
  if hi <= lo then hi = lo + 1 end
  local start, sweep = o.start or -135, o.sweep or 270
  local v = math.max(lo, math.min(hi, tonumber(value) or lo))
  local t = (v - lo) / (hi - lo)
  local acc = o.disabled and ox.alpha(o.color or ox.theme.accent, 0.4) or (o.color or ox.theme.accent)
  ui:circle(cx, cy, r, o.bg or ox.theme.hover)
  ui:arc(cx, cy, r - 3, start - 90, start - 90 + sweep, o.track or ox.theme.track, 3)
  if t > 0 then ui:arc(cx, cy, r - 3, start - 90, start - 90 + sweep * t, acc, 3) end
  local a = math.rad(start - 90 + sweep * t)
  ui:polyline({ cx + math.cos(a) * r * 0.25, cy + math.sin(a) * r * 0.25, cx + math.cos(a) * (r - 9), cy + math.sin(a) * (r - 9) }, acc, 3)
  if o.label then
    local s = o.label == true and (o.format and o.format(v) or string.format(hi - lo <= 1 and "%.0f%%" or "%g", hi - lo <= 1 and t * 100 or v)) or tostring(o.label)
    local tw, th = ui:measure(s, { size = 11 })
    ui:text(cx - tw / 2, cy + r * 0.45, s, { size = 11, color = o.text_color or ox.theme.fg })
  end
  if o.disabled or not o.on_change then return end
  local function set(nv) nv = snap(nv, lo, hi, o.step); if nv ~= v then v = nv; o.on_change(nv) end end
  ui:area(cx - r, cy - r, 2 * r, 2 * r, { cursor = "pointer",
    drag = function(mx, my)
      local dx, dy = mx - cx, my - cy
      if dx * dx + dy * dy < 16 then return end   -- too close to the centre to tell a direction
      -- angle from 12 o'clock, clockwise, in degrees
      local ang = (math.deg(math.atan(dx, -dy)) - start) % 360
      if ang > sweep then ang = (ang - sweep < (360 - sweep) / 2) and sweep or 0 end
      set(lo + (hi - lo) * ang / sweep)
    end,
    wheel = function(dir) set(v + ((dir == "up" or dir == "right") and 1 or -1) * (o.step or (hi - lo) / 20)) end })
end
function ox.dial_key(value, name, o)
  o = o or {}
  local lo, hi = o.min or 0, o.max or 1
  value = tonumber(value) or lo
  local step = o.step or (hi - lo) / 20
  if name == "Up" or name == "Right" then return snap(value + step, lo, hi, o.step) end
  if name == "Down" or name == "Left" then return snap(value - step, lo, hi, o.step) end
  if name == "Home" then return lo end
  if name == "End" then return hi end
  if name == "Prior" or name == "Page_Up" then return snap(value + step * 5, lo, hi, o.step) end
  if name == "Next" or name == "Page_Down" then return snap(value - step * 5, lo, hi, o.step) end
  return nil
end

-- ox.tumbler(ui, x, y, w, h, items, st, {visible = 5, wrap = false, on_change = fn(i, item), format = fn(item),
--            color, size})   (QML Tumbler: time / date pickers)
-- A spinning column: drag or wheel it, it settles on the nearest item; the middle row is the selection.
-- st = {index = 1}. ox.tumbler_key(st, items, name, o) moves with Up / Down.
function ox.tumbler(ui, x, y, w, h, items, st, o)
  o = o or {}
  local n = #items
  st.index = math.max(1, math.min(math.max(1, n), st.index or 1))
  if n == 0 then return end
  local vis = math.max(1, o.visible or 5)
  local rh = h / vis
  local pos = st._pos or st.index          -- fractional while dragging / settling
  local mid = y + h / 2
  local fg = o.color or ox.theme.fg
  ui:rect(x, mid - rh / 2, w, rh, ox.alpha(ox.theme.accent, 0.15))
  ui:push_clip(x, y, w, h)
  local half = math.ceil(vis / 2) + 1
  for k = math.floor(pos) - half, math.ceil(pos) + half do
    local i = k
    if o.wrap then i = (k - 1) % n + 1 elseif k < 1 or k > n then i = nil end
    if i then
      local cy = mid + (k - pos) * rh
      local d = math.abs(k - pos)
      local label = o.format and o.format(items[i]) or tostring(items[i])
      local tw, th = ui:measure(label, { size = o.size, bold = d < 0.5 })
      ui:text(x + (w - tw) / 2, cy - th / 2, label, { size = o.size, bold = d < 0.5, color = ox.alpha(fg, math.max(0.15, 1 - d * 0.35)) })
    end
  end
  ui:pop_clip()
  local function settle()
    local target = math.floor((st._pos or st.index) + 0.5)
    if o.wrap then target = (target - 1) % n + 1 else target = math.max(1, math.min(n, target)) end
    local from = st._pos or st.index
    -- glide the short way round on a wrapping tumbler
    if o.wrap then from = target + ((from - target + n / 2) % n) - n / 2 end
    if st._anim then st._anim() end
    st._anim = ox.animate(120, function(t) st._pos = from + (target - from) * t; if o.redraw then o.redraw() end end,
      { done = function() st._pos, st._anim = nil, nil end })
    if target ~= st.index then st.index = target; if o.on_change then o.on_change(target, items[target]) end end
  end
  ui:area(x, y, w, h, {
    drag = function(_, my)
      if st._anim then st._anim(); st._anim = nil end
      local d = st._d
      if not d then d = { y = my, pos = pos }; st._d = d end
      local p = d.pos - (my - d.y) / rh
      if not o.wrap then p = math.max(0.6, math.min(n + 0.4, p)) end
      st._pos = p
    end,
    release = function() st._d = nil; settle() end,
    wheel = function(dir)
      local d = (dir == "down") and 1 or -1
      st._pos = (st._pos or st.index) + d
      settle()
    end,
  })
end
function ox.tumbler_key(st, items, name, o)
  o = o or {}
  local n = #items
  if n == 0 then return false end
  local d = (name == "Down" and 1) or (name == "Up" and -1) or nil
  if not d then return false end
  local i = (st.index or 1) + d
  if o.wrap then i = (i - 1) % n + 1 else i = math.max(1, math.min(n, i)) end
  if i ~= st.index then st.index = i; st._pos = nil; if o.on_change then o.on_change(i, items[i]) end end
  return true
end

-- ox.delaybutton(ui, x, y, w, h, st, {label, delay = 1000, on_activate = fn(), color, accent})   (QML DelayButton)
-- Has to be held for `delay` ms before it fires (dangerous actions: power off); the fill shows the progress and
-- drains when released early. st = {}.
function ox.delaybutton(ui, x, y, w, h, st, o)
  o = o or {}
  local delay = o.delay or 1000
  local now = ox.now()
  local p = 0
  if st.t0 then p = math.min(1, (now - st.t0) * 1000 / delay)
  elseif st.drain then p = math.max(0, st.drain.p - (now - st.drain.t) * 1000 / 300); if p == 0 then st.drain = nil end end
  local r = o.radius or ox.theme.radius or 4
  ui:rrect(x, y, w, h, r, o.color or ox.theme.hover)
  if p > 0 then
    ui:push_clip(x, y, w * p, h)
    ui:rrect(x, y, w, h, r, o.accent or ox.theme.accent)
    ui:pop_clip()
  end
  local label = tostring(o.label or "")
  local tw, th = ui:measure(label)
  ui:text(x + (w - tw) / 2, y + (h - th) / 2, label, { color = p >= 1 and (o.done_color or ox.theme.bg) or ox.theme.fg })
  if st.t0 or st.drain then ox.timer(16, function() if o.redraw then o.redraw() end end) end
  if st.t0 and p >= 1 and not st.fired then
    st.fired = true
    if o.on_activate then o.on_activate() end
  end
  if o.disabled then return end
  ui:area(x, y, w, h, {
    drag = function() if not st.t0 then st.t0, st.fired, st.drain = ox.now(), false, nil end end,
    release = function()
      if st.t0 and not st.fired then st.drain = { p = math.min(1, (ox.now() - st.t0) * 1000 / delay), t = ox.now() } end
      st.t0 = nil
    end,
  })
end

-- ox.groupbox(ui, x, y, w, h, title, {color, border}) -> inner x, y, w, h   (QML GroupBox / Frame)
function ox.groupbox(ui, x, y, w, h, title, o)
  o = o or {}
  local fg = o.color or ox.theme.fg
  local top = title and 9 or 0
  ui:rrect(x, y + top, w, h - top, 6, o.border or ox.alpha(fg, 0.25), 1)
  if title then
    local tw = ui:measure(tostring(title), { size = 11, bold = true })
    ui:rect(x + 8, y + top - 1, tw + 8, 2, o.bg or ox.theme.bg)
    ui:text(x + 12, y, tostring(title), { size = 11, bold = true, color = ox.alpha(fg, 0.8) })
  end
  return x + 10, y + top + 10, w - 20, h - top - 18
end

-- ── menu bar, swipe delegate ────────────────────────────────────────────────
-- ox.menubar(ui, x, y, w, h, st, menus, {parent = panel, color, bg}) where menus = {{title = "&File", items = {...}}, ...}
-- QML MenuBar: titles in a row, each opening an ox.menu under it; while one is open, hovering another title
-- switches to it. ox.menubar_key(st, name, mods) -> handled: Alt+mnemonic opens that menu, F10 the first.
-- st = {} keeps the menus (st.open = index of the open one).
function ox.menubar(ui, x, y, w, h, st, menus, o)
  o = o or {}
  st.menus = st.menus or {}
  st.rects = {}
  st._menus = menus
  st._o = o
  local fg = o.color or ox.theme.fg
  if o.bg then ui:rect(x, y, w, h, o.bg) end
  local cx = x + 4
  for i, m in ipairs(menus) do
    local shown, _, pre, mch = ox.parse_mnemonic(m.title)
    local tw = ui:measure(shown)
    local rw = tw + 20
    st.rects[i] = { x = cx, y = y, w = rw, h = h }
    local open = st.open == i
    local hov = ui:hover(cx, y, rw, h)
    if open or hov then ui:rrect(cx, y + 2, rw, h - 4, 4, open and ox.theme.pressed or ox.theme.hover) end
    ox.textc(ui, cx + 10, y, h, shown, { color = fg })
    if mch then ui:rect(cx + 10 + ui:measure(pre), y + h - 6, math.max(1, ui:measure(mch)), 1, fg) end
    -- hovering another title while a menu is open moves to it
    if hov and st.open and st.open ~= i then ox.menubar_open(st, i) end
    ui:area(cx, y, rw, h, { click = function()
      if st.open == i then ox.menubar_close(st) else ox.menubar_open(st, i) end
    end })
    cx = cx + rw + 2
  end
end
function ox.menubar_close(st)
  local i = st.open
  st.open = nil
  if i and st.menus[i] and st.menus[i].visible then st.menus[i]:close() end
end
function ox.menubar_open(st, i)
  local menus, o = st._menus or {}, st._o or {}
  if not menus[i] or not st.rects or not st.rects[i] then return false end
  if st.open and st.open ~= i and st.menus[st.open] and st.menus[st.open].visible then
    local prev = st.open
    st.open = nil
    st.menus[prev]:close()
  end
  local m = st.menus[i]
  if not m then
    m = ox.menu{ parent = o.parent, items = menus[i].items, width = menus[i].width,
                 on_close = function() if st.open == i then st.open = nil end end }
    st.menus[i] = m
  else
    m.o.items = menus[i].items
  end
  st.open = i
  local r = st.rects[i]
  m:open({ x = r.x, y = r.y, w = r.w, h = r.h })
  return true
end
function ox.menubar_key(st, name, mods)
  mods = mods or {}
  if name == "F10" and not mods.alt then
    if st.open then ox.menubar_close(st) else ox.menubar_open(st, 1) end
    return true
  end
  if mods.alt and not mods.ctrl and #name == 1 then
    local c = name:lower()
    for i, m in ipairs(st._menus or {}) do
      local _, mn = ox.parse_mnemonic(m.title)
      if mn == c then ox.menubar_open(st, i); return true end
    end
  end
  return false
end

-- ox.swipe_row(ui, x, y, w, h, st, {draw = fn(ui, x, y, w, h), actions = {{label = "Delete", color, on_click}},
--              action_w = 72, on_click = fn()})   (QML SwipeDelegate)
-- A row that slides left under the pointer to reveal action buttons behind it (notifications, list items).
-- Release past half the actions' width keeps it open; a click on the open row (or on an action) closes it.
-- st = {} per row (st.open, st.off).
function ox.swipe_row(ui, x, y, w, h, st, o)
  o = o or {}
  local acts = o.actions or {}
  local aw = o.action_w or 72
  local reveal = #acts * aw
  local off = st._drag_off or st.off or 0
  -- actions behind the row
  for i, a in ipairs(acts) do
    local ax = x + w - reveal + (i - 1) * aw
    ui:rect(ax, y, aw, h, a.color or "#f7768e")
    local lw, lh = ui:measure(tostring(a.label or ""))
    ui:text(ax + (aw - lw) / 2, y + (h - lh) / 2, tostring(a.label or ""), { color = "#1a1b26", bold = true })
    if off <= -reveal / 2 then
      ui:area(ax, y, aw, h, { click = function()
        st.off, st.open = 0, false
        if a.on_click then a.on_click() end
      end })
    end
  end
  -- the row itself, shifted by the swipe
  ui:push_clip(x, y, w, h)
  ui:rect(x + off, y, w, h, o.bg or ox.theme.bg)
  if o.draw then o.draw(ui, x + off, y, w, h) end
  ui:pop_clip()
  local function settle(open)
    local from, to = st._drag_off or st.off or 0, open and -reveal or 0
    st._drag_off = nil
    st.open = open
    if st._anim then st._anim() end
    st._anim = ox.animate(150, function(t) st.off = from + (to - from) * t; if o.redraw then o.redraw() end end,
      { done = function() st._anim = nil end })
  end
  ui:area(x, y, w + math.min(0, off), h, {   -- the visible part of the row
    drag = function(mx)
      local d = st._d
      if not d then d = { x = mx, off = st.off or 0, moved = false }; st._d = d end
      if math.abs(mx - d.x) > 4 then d.moved = true end
      if d.moved then st._drag_off = math.max(-reveal - 24, math.min(0, d.off + (mx - d.x))) end
    end,
    release = function()
      local d = st._d
      st._d = nil
      if not d then return end
      if d.moved then settle(reveal > 0 and (st._drag_off or 0) < -reveal / 2)
      elseif st.open then settle(false)
      elseif o.on_click then o.on_click() end
    end,
  })
end

-- ── autocomplete (editable combo box) ───────────────────────────────────────
-- ox.autocomplete(ui, x, y, w, h, st, {parent = panel, items = {...} | fn(query) -> {...}, key = "name" | fn,
--                 max = 8, row_h = 26, placeholder, on_select = fn(item, text), on_change = fn(text)})
-- QML ComboBox { editable: true }: a text field whose suggestions (fuzzy-ranked, matches highlighted) drop down
-- in a non-grabbing popup while you type. Feed keys with ox.autocomplete_key(st, name, text, mods, o): Up / Down
-- move through the suggestions, Return / Tab accept, Escape closes; everything else edits the text.
-- st = {text = "", cursor = 0} (st.ac_sel / st.matches are the popup state; st.sel stays the text selection).
local function ac_matches(st, o)
  local items = type(o.items) == "function" and o.items(st.text or "") or o.items or {}
  local res = ox.fuzzy(st.text or "", items, { key = o.key, limit = o.max or 8 })
  if (st.text or "") == "" and not o.show_empty then res = {} end
  return res
end
local function ac_accept(st, o, r)
  if not r then return end
  st.text = r.text
  st.cursor = utf8.len(r.text) or #r.text
  st.ac_sel_anchor = nil
  st.open = false
  if st._pop then st._pop:hide() end
  if o.on_select then o.on_select(r.item, r.text) end
end
function ox.autocomplete(ui, x, y, w, h, st, o)
  o = o or {}
  st.text, st.cursor = st.text or "", st.cursor or 0
  ox.textfield(ui, x, y, w, h, st, { placeholder = o.placeholder, focused = o.focused ~= false })
  st._o = o
  if not o.parent then return end
  local rh = o.row_h or 26
  local m = st.matches or {}
  if not st._pop then
    st._pop = ox.popup{ parent = o.parent, grab = false, visible = false, width = math.floor(w), height = rh,
      anchor = "bottom left", gravity = "bottom right", offset = { 0, 2 },
      draw = function(pui)
        local o = st._o or o   -- the options of the latest frame (callers may pass a fresh table)
        local mm = st.matches or {}
        pui:rrect(0, 0, pui.w, pui.h, 6, o.bg or ox.theme.bg)
        pui:rrect(0, 0, pui.w, pui.h, 6, ox.alpha(o.color or ox.theme.fg, 0.2), 1)
        for i, r in ipairs(mm) do
          local ry = 3 + (i - 1) * rh
          local hov = pui:hover(0, ry, pui.w, rh)
          if i == st.ac_sel or hov then pui:rrect(3, ry, pui.w - 6, rh, 4, i == st.ac_sel and ox.theme.pressed or ox.theme.hover) end
          ox.spans(pui, 10, ry + (rh - 14) / 2, ox.fuzzy_spans(r.text, r.positions, { color = o.color or ox.theme.fg }), { maxw = pui.w - 20 })
          pui:area(0, ry, pui.w, rh, { click = function() ac_accept(st, o, r) end })
        end
      end }
  end
  local want = st.open and #m > 0
  if want then
    st._pop:set{ rect = { x = math.floor(x), y = math.floor(y), w = math.floor(w), h = math.floor(h) },
                 width = math.floor(w), height = #m * rh + 6 }
    if not st._pop.visible then st._pop:show() end
    st._pop:redraw()
  elseif st._pop.visible then
    st._pop:hide()
  end
end
function ox.autocomplete_key(st, name, text, mods, o)
  o = o or st._o or {}
  mods = mods or {}
  local m = st.matches or {}
  if st.open and #m > 0 then
    if name == "Down" then st.ac_sel = (st.ac_sel or 0) % #m + 1; return true end
    if name == "Up" then st.ac_sel = ((st.ac_sel or 1) - 2) % #m + 1; return true end
    if name == "Return" or name == "KP_Enter" or (name == "Tab" and not mods.shift) then
      ac_accept(st, o, m[st.ac_sel or 1]); return true
    end
    if name == "Escape" then st.open = false; if st._pop then st._pop:hide() end; return true end
  elseif name == "Down" and not st.open then
    st.matches = ac_matches(st, o); st.ac_sel, st.open = 1, #st.matches > 0
    return true
  end
  local before = st.text
  local handled = ox.textedit(st, name, text, mods, { on_change = o.on_change })
  if st.text ~= before then
    st.matches = ac_matches(st, o)
    st.ac_sel, st.open = 1, #st.matches > 0
  end
  return handled ~= nil and handled ~= false
end

-- ── selectable text ─────────────────────────────────────────────────────────
-- ox.selectable(ui, x, y, w, h, st, {size, color, font, sel_color}) -> height of the wrapped text
-- Read-only text you can select with the mouse (drag, double / triple click) and copy (QML TextEdit { readOnly:
-- true; selectByMouse: true }): notification bodies, IP addresses, error messages. st = {text = "..."}; forward
-- keys with ox.selectable_key(st, name, text, mods) for Ctrl+C / Ctrl+A / Shift+arrows. No caret, no frame.
function ox.selectable(ui, x, y, w, h, st, o)
  o = o or {}
  st.text = tostring(st.text or "")
  ox.textarea(ui, x, y, w, h, st, { plain = true, readonly = true, pad = 0, size = o.size, font = o.font,
    color = o.color, sel_color = o.sel_color, focused = true, focus = o.focus, id = o.id })
end
function ox.selectable_key(st, name, text, mods)
  return ox.textedit(st, name, text, mods or {}, { multiline = true, readonly = true })
end

-- ── press and hold ──────────────────────────────────────────────────────────
-- ox.pressable(ui, x, y, w, h, st, {on_click = fn(x, y), on_hold = fn(x, y), hold_ms = 500, slop = 8,
--              cursor = "pointer"}) -> pressed, held
-- QML MouseArea with onClicked + onPressAndHold: a quick press-release clicks (on release, like Qt), a press
-- kept still for hold_ms fires on_hold (and no click), moving further than `slop` px cancels both (a scroll
-- or drag started). st = {} keeps the state; returns whether it is pressed / has fired a hold now (for visuals).
function ox.pressable(ui, x, y, w, h, st, o)
  o = o or {}
  ui:area(x, y, w, h, {
    cursor = o.cursor or "pointer",
    drag = function(mx, my)
      if not st.down then
        st.down, st.held, st.moved, st.x0, st.y0 = true, false, false, mx, my
        if st.timer then ox.cancel(st.timer) end
        st.timer = ox.timer(o.hold_ms or 500, function()
          st.timer = nil
          if st.down and not st.moved then
            st.held = true
            if o.on_hold then o.on_hold(st.x0, st.y0) end
          end
        end)
      elseif not st.moved and ((mx - st.x0) ^ 2 + (my - st.y0) ^ 2) > (o.slop or 8) ^ 2 then
        st.moved = true
        if st.timer then ox.cancel(st.timer); st.timer = nil end
      end
    end,
    release = function(mx, my)
      local was = st.down
      st.down = false
      if st.timer then ox.cancel(st.timer); st.timer = nil end
      if was and not st.held and not st.moved and o.on_click then
        -- released outside the area (Qt: no click) when the pointer position is known
        if not mx or (mx >= x and my >= y and mx < x + w and my < y + h) then o.on_click(st.x0, st.y0) end
      end
      st.held = false
    end,
  })
  return st.down or false, st.held or false
end

-- ── fuzzy matching ──────────────────────────────────────────────────────────
-- ox.fuzzy_score(query, text) -> score | nil, positions   (nil: not every query character appears in order)
-- ox.fuzzy(query, items, {key = fn(item) -> text | "field", limit}) -> {{item, score, positions, text}, ...}
--   best first (fzf-like: consecutive runs, word starts and camelCase humps score higher, earlier is better,
--   case-insensitive unless the query has capitals). An empty query keeps every item in its order.
-- ox.fuzzy_spans(text, positions, {color, match_color, bold = true}) -> spans for ox.richtext / ox.spans.
local function utf8_chars(s)
  -- tolerant of invalid UTF-8 (Latin-1 file names, odd window titles): stray bytes become single "chars"
  local t = {}
  for c in s:gmatch("[%z\1-\127\194-\244][\128-\191]*") do t[#t + 1] = c end
  if table.concat(t) ~= s then t = {}; for i = 1, #s do t[i] = s:sub(i, i) end end
  return t
end
function ox.fuzzy_score(query, text)
  query, text = tostring(query or ""), tostring(text or "")
  if query == "" then return 0, {} end
  local smart = query:find("%u") ~= nil      -- smart case: capitals in the query make it exact-case
  local q = utf8_chars(smart and query or query:lower())
  local tc = utf8_chars(text)
  local tl = {}
  for i, c in ipairs(tc) do tl[i] = smart and c or c:lower() end
  local n, m = #tl, #q
  if m > n then return nil end
  -- quick reject: subsequence?
  local j = 1
  for i = 1, n do if tl[i] == q[j] then j = j + 1; if j > m then break end end end
  if j <= m then return nil end
  local function bonus(i)
    if i == 1 then return 8 end
    local prev, c = tc[i - 1], tc[i]
    if prev:match("[%s%-_/%.:]") then return 7 end                     -- word start
    if prev:match("%l") and c:match("%u") then return 6 end           -- camelCase hump
    return 0
  end
  -- dynamic programming over (query pos, text pos): best score ending with q[k] at t[i]
  local NEG = -1e9
  local best, from, run = {}, {}, {}
  for k = 1, m do best[k], from[k], run[k] = {}, {}, {} end
  for k = 1, m do
    local bk, fk, rk = best[k], from[k], run[k]
    local prevbest = best[k - 1]
    local acc, acci = NEG, nil   -- best of best[k-1][<i] minus a gap penalty
    for i = 1, n do
      if k > 1 and i > 1 then
        local cand = prevbest[i - 1] or NEG
        if cand > NEG then
          if acc <= NEG or cand >= acc then acc, acci = cand, i - 1 end
        end
        if acc > NEG then acc = acc - 1 end   -- gap: one point per skipped character
      end
      if tl[i] == q[k] then
        local s, f, r
        if k == 1 then
          s, f, r = 16 + bonus(i) * 2 - math.min(i - 1, 10) * 0.5, nil, 1
        else
          -- consecutive with the previous match, or after a gap
          local cons = (prevbest[i - 1] or NEG)
          local sc_cons = cons > NEG and cons + 16 + math.max(bonus(i), 4) + (run[k - 1][i - 1] or 0) * 2 or NEG
          local sc_gap = acc > NEG and acc + 16 + bonus(i) * 2 - 3 or NEG
          if sc_cons >= sc_gap and sc_cons > NEG then s, f, r = sc_cons, i - 1, (run[k - 1][i - 1] or 0) + 1
          elseif sc_gap > NEG then s, f, r = sc_gap, acci, 1 end
        end
        if s then bk[i], fk[i], rk[i] = s, f, r end
      end
    end
  end
  local score, last = NEG, nil
  for i = 1, n do if (best[m][i] or NEG) > score then score, last = best[m][i], i end end
  if not last then return nil end
  local pos = {}
  local i = last
  for k = m, 1, -1 do
    pos[k] = i
    i = from[k][i]
  end
  -- shorter texts win ties
  return score - n * 0.05, pos
end
function ox.fuzzy(query, items, o)
  o = o or {}
  local key = o.key
  local get = type(key) == "function" and key or function(it)
    if type(it) == "table" then return tostring(it[key or "name"] or it.label or it.text or "") end
    return tostring(it)
  end
  local out = {}
  for idx, it in ipairs(items or {}) do
    local text = get(it)
    local sc, pos = ox.fuzzy_score(query, text)
    if sc then out[#out + 1] = { item = it, score = sc, positions = pos, text = text, index = idx } end
  end
  if query and query ~= "" then
    table.sort(out, function(a, b) if a.score ~= b.score then return a.score > b.score end return a.index < b.index end)
  end
  if o.limit then for k = #out, o.limit + 1, -1 do out[k] = nil end end
  return out
end
function ox.fuzzy_spans(text, positions, o)
  o = o or {}
  local hit = {}
  for _, p in ipairs(positions or {}) do hit[p] = true end
  local spans, buf, cur = {}, "", nil
  local function flush()
    if buf ~= "" then
      spans[#spans + 1] = cur and { buf, color = o.match_color or ox.theme.accent, bold = o.bold ~= false } or { buf, color = o.color }
    end
    buf = ""
  end
  for i, c in ipairs(utf8_chars(tostring(text or ""))) do
    local h = hit[i] or false
    if h ~= cur then flush(); cur = h end
    buf = buf .. c
  end
  flush()
  return spans
end

-- ── time and translation helpers ────────────────────────────────────────────
-- ox.ago(t, now = os.time()) -> "just now" | "5 min ago" | "3 h ago" | "yesterday" | "4 days ago" | "Mar 3"
function ox.ago(t, now)
  now = now or os.time()
  local d = now - (t or now)
  if d < 45 then return "just now" end
  if d < 3600 then return math.max(1, math.floor(d / 60 + 0.5)) .. " min ago" end
  local today = os.date("*t", now)
  local midnight = os.time({ year = today.year, month = today.month, day = today.day, hour = 0 })
  if t >= midnight then return math.floor(d / 3600 + 0.5) .. " h ago" end
  if t >= midnight - 86400 then return "yesterday" end
  if d < 7 * 86400 then return math.ceil((midnight - t) / 86400) .. " days ago" end
  return os.date("%b %d", t)
end

-- ox.tr("Battery %d%%", 40) -> translated + formatted (QML qsTr). Translations live in
-- <config dir>/i18n/<lang>.lua returning {["Battery %d%%"] = "Akku %d %%", ...}; the language comes from
-- $LC_ALL / $LC_MESSAGES / $LANG ("de_DE.UTF-8" tries de_DE then de), or ox.set_language("fr").
-- Missing strings fall back to the source text.
local tr_lang, tr_table
function ox.set_language(lang) tr_lang, tr_table = lang, nil end
function ox.tr(s, ...)
  if tr_table == nil then
    tr_table = false
    local env = tr_lang or ox.env("LC_ALL") or ox.env("LC_MESSAGES") or ox.env("LANG") or ""
    local full = env:match("^([%a_]+)") or ""
    for _, l in ipairs({ full, full:match("^(%a+)_") }) do
      if l and l ~= "" and l ~= "C" and l ~= "POSIX" then
        local src = ox.read((ox.config_dir or ".") .. "/i18n/" .. l .. ".lua")
        if src then
          local f = load(src, "=i18n/" .. l, "t", {})
          local ok, t = pcall(f or function() end)
          if ok and type(t) == "table" then tr_table = t; break end
        end
      end
    end
  end
  local out = tr_table and tr_table[s] or s
  if select("#", ...) > 0 then
    local ok, r = pcall(string.format, out, ...)
    if ok then return r end
    return string.format(s, ...)
  end
  return out
end

-- ── wrapped rich text ───────────────────────────────────────────────────────
-- ox.richtext(ui, x, y, w, spans, {color, size, font, line_gap = 2, align = "left" | "center" | "right",
--             link_color, code_bg, mono = "monospace", on_link = fn(url)}) -> height, width_used
-- Word-wrapped spans (QML Text { wrapMode: Text.Wrap; textFormat: RichText }). A span is a string or
-- {text | [1], bold, italic, color, size, font, code = true (monospace on a tinted box), link = url,
-- underline, strike}. "\n" in a span breaks the line. Words longer than the width break between
-- characters. Links are clickable (default: xdg-open) and show the hand cursor.
local function rt_pieces(s)
  -- words with their trailing spaces; newlines become their own piece
  local out = {}
  for chunk, nl in (s .. "\0"):gmatch("([^\n%z]*)([\n%z])") do
    local lead = chunk:match("^%s+")
    if lead then out[#out + 1] = lead; chunk = chunk:sub(#lead + 1) end
    for word in chunk:gmatch("%S+%s*") do out[#out + 1] = word end
    if nl == "\n" then out[#out + 1] = "\n" end
  end
  return out
end
local function rt_split_long(ui, word, t, maxw)   -- break a word wider than the line between characters
  local parts, cur = {}, ""
  for _, c in utf8.codes(word) do
    local ch = utf8.char(c)
    if cur ~= "" and ui:measure(cur .. ch, t) > maxw then parts[#parts + 1] = cur; cur = ch else cur = cur .. ch end
  end
  if cur ~= "" then parts[#parts + 1] = cur end
  return parts
end
function ox.richtext(ui, x, y, w, spans, o)
  o = o or {}
  local lines, line, lw = {}, { items = {}, w = 0, h = 0 }, 0
  local function newline()
    -- trailing spaces don't count for alignment
    local last = line.items[#line.items]
    if last and not last.code then
      local trimmed = last.s:gsub("%s+$", "")
      if trimmed ~= last.s then last.s = trimmed; local nw = ui:measure(trimmed, last.t); line.w = line.w - last.w + nw; last.w = nw end
    end
    if line.h == 0 then local _, hh = ui:measure("Ag", { size = o.size, font = o.font }); line.h = hh end
    lines[#lines + 1] = line
    line = { items = {}, w = 0, h = 0 }
  end
  for _, sp in ipairs(spans or {}) do
    if type(sp) == "string" then sp = { sp } end
    local text = tostring(sp[1] or sp.text or "")
    local t = { color = sp.color or (sp.link and (o.link_color or ox.theme.accent)) or o.color, size = sp.size or o.size,
                font = sp.code and (o.mono or "monospace") or sp.font or o.font, bold = sp.bold or nil, italic = sp.italic or nil }
    for _, piece in ipairs(rt_pieces(text)) do
      if piece == "\n" then newline()
      else
        local pw, ph = ui:measure(piece, t)
        local bare = piece:gsub("%s+$", "")
        local bw = bare == piece and pw or ui:measure(bare, t)
        if line.w > 0 and line.w + bw > w then newline(); piece = piece:gsub("^%s+", ""); pw, ph = ui:measure(piece, t) end
        local chunks = { piece }
        if line.w == 0 and bw > w and w > 0 then chunks = rt_split_long(ui, piece, t, w) end
        for ci, c in ipairs(chunks) do
          if ci > 1 then newline() end
          local cw, ch = ui:measure(c, t)
          if c ~= "" then
            line.items[#line.items + 1] = { s = c, t = t, w = cw, h = ch, code = sp.code, link = sp.link,
                                             underline = sp.underline or (sp.link ~= nil), strike = sp.strike }
            line.w = line.w + cw
            if ch > line.h then line.h = ch end
          end
        end
      end
    end
  end
  if #line.items > 0 or #lines == 0 then newline() end
  local gap = o.line_gap or 2
  local cy = y
  local codebg = o.code_bg or ox.alpha(o.color or ox.theme.fg, 0.12)
  for _, ln in ipairs(lines) do
    lw = math.max(lw, ln.w)
    local cx = x
    if o.align == "center" then cx = x + math.floor((w - ln.w) / 2) elseif o.align == "right" then cx = x + w - ln.w end
    for _, it in ipairs(ln.items) do
      local ty = cy + (ln.h - it.h)
      if it.code then
        local bare = it.s:gsub("%s+$", "")
        ui:rrect(cx - 1, ty, ui:measure(bare, it.t) + 2, it.h, 3, codebg)
      end
      ui:text(cx, ty, it.s, it.t)
      local dw = (it.underline or it.strike) and ui:measure((it.s:gsub("%s+$", "")), it.t) or 0
      local col = it.t.color or ox.theme.fg
      if it.underline then ui:rect(cx, ty + it.h - 2, dw, 1, col) end
      if it.strike then ui:rect(cx, ty + math.floor(it.h * 0.55), dw, 1, col) end
      if it.link then
        local url = it.link
        ui:area(cx, ty, it.w, it.h, { cursor = "pointer", click = function()
          if o.on_link then o.on_link(url) else ox.exec({ "xdg-open", url }) end
        end })
      end
      cx = cx + it.w
    end
    cy = cy + ln.h + gap
  end
  return cy - y - gap, lw
end

-- ── markdown ────────────────────────────────────────────────────────────────
-- ox.parse_markdown(text) -> blocks: {kind = "h", level, spans} | {kind = "p", spans} | {kind = "li", ordered,
--   n, depth, spans, checked = nil | true | false} | {kind = "code", text, lang} | {kind = "quote", spans} | {kind = "hr"}
-- ox.parse_inline(text) -> spans: **bold** __bold__ *italic* _italic_ `code` ~~strike~~ [text](url) <url> \escapes
-- ox.markdown(ui, x, y, w, text, {color, size, font, mono, link_color, code_bg, on_link, gap = 6}) -> height
-- (Text.MarkdownText). The parse is cached per text, so calling it every frame is cheap.
function ox.parse_inline(s)
  local spans, buf = {}, ""
  local st = { bold = false, italic = false, strike = false }
  local function flush()
    if buf ~= "" then
      spans[#spans + 1] = { buf, bold = st.bold or nil, italic = st.italic or nil, strike = st.strike or nil }
      buf = ""
    end
  end
  local i, n = 1, #s
  while i <= n do
    local c = s:sub(i, i)
    local two = s:sub(i, i + 1)
    if c == "\\" and i < n and s:sub(i + 1, i + 1):match("[%p]") then
      buf = buf .. s:sub(i + 1, i + 1); i = i + 2
    elseif c == "`" then
      local ticks = s:match("^`+", i)
      local close = s:find(ticks, i + #ticks, true)
      if close then
        flush()
        local code = s:sub(i + #ticks, close - 1):gsub("^ (.-) $", "%1")
        spans[#spans + 1] = { code, code = true }
        i = close + #ticks
      else buf = buf .. ticks; i = i + #ticks end
    elseif two == "**" or two == "__" then
      flush(); st.bold = not st.bold; i = i + 2
    elseif two == "~~" then
      flush(); st.strike = not st.strike; i = i + 2
    elseif (c == "*" or c == "_") and (st.italic or (s:sub(i + 1, i + 1):match("%S") and s:find(c, i + 1, true))) then
      -- `_` inside a word (snake_case) is a literal
      local prev = i > 1 and s:sub(i - 1, i - 1) or " "
      local nxt = s:sub(i + 1, i + 1)
      -- `_` with word characters on both sides (snake_case) is a literal, opening or closing;
      -- an opening `_` also needs a non-word character before it
      if c == "_" and ((prev:match("%w") and nxt:match("%w")) or (not st.italic and prev:match("%w"))) then buf = buf .. c
      else flush(); st.italic = not st.italic end
      i = i + 1
    elseif c == "[" then
      local text, url, e = s:match("^%[([^%]]*)%]%(([^%)%s]*)[^%)]*%)()", i)
      if text then
        flush()
        for _, sp in ipairs(ox.parse_inline(text)) do sp.link = url; spans[#spans + 1] = sp end
        i = e
      else buf = buf .. c; i = i + 1 end
    elseif c == "<" and s:match("^<(%a[%w+.-]*:[^>%s]+)>", i) then
      local url = s:match("^<([^>]+)>", i)
      flush()
      spans[#spans + 1] = { url, link = url }
      i = i + #url + 2
    else
      buf = buf .. c; i = i + 1
    end
  end
  flush()
  return spans
end
function ox.parse_markdown(text)
  local blocks, para = {}, nil
  local function end_para()
    if para then blocks[#blocks + 1] = { kind = para.kind, spans = ox.parse_inline(table.concat(para.lines, " ")) }; para = nil end
  end
  local lines = ox.split((text or ""):gsub("\r\n", "\n"):gsub("\t", "    "), "\n")
  local i = 1
  while i <= #lines do
    local l = lines[i]
    local fence, lang = l:match("^%s*(```+)%s*(%S*)")
    if not fence then fence, lang = l:match("^%s*(~~~+)%s*(%S*)") end
    if fence then
      end_para()
      local body = {}
      i = i + 1
      while i <= #lines and not lines[i]:match("^%s*" .. fence:gsub("%p", "%%%0")) do body[#body + 1] = lines[i]; i = i + 1 end
      blocks[#blocks + 1] = { kind = "code", text = table.concat(body, "\n"), lang = lang ~= "" and lang or nil }
    elseif l:match("^%s*$") then
      end_para()
    elseif l:match("^%s*([-*_])%s*%1%s*%1[%s%-%*_]*$") and not l:match("[^%s%-%*_]") then
      end_para(); blocks[#blocks + 1] = { kind = "hr" }
    elseif l:match("^%s*#+%s") or l:match("^%s*#+$") then
      end_para()
      local hashes, rest = l:match("^%s*(#+)%s*(.-)%s*$")
      rest = rest:gsub("%s+#+$", ""):gsub("^#+$", "")   -- closing hashes only after a space ("C#" stays)
      blocks[#blocks + 1] = { kind = "h", level = math.min(6, #hashes), spans = ox.parse_inline(rest) }
    elseif l:match("^%s*>") then
      if not para or para.kind ~= "quote" then end_para(); para = { kind = "quote", lines = {} } end
      para.lines[#para.lines + 1] = l:gsub("^%s*>%s?", "")
    else
      local ind, bullet, rest = l:match("^(%s*)([-*+])%s+(.*)$")
      local num
      if not bullet then ind, num, rest = l:match("^(%s*)(%d+)[.)]%s+(.*)$") end
      if bullet or num then
        end_para()
        local item = { kind = "li", ordered = num ~= nil, n = num and tonumber(num) or nil, depth = math.floor(#ind / 2) }
        local box, after = rest:match("^%[([ xX])%]%s+(.*)$")
        if box then item.checked = box ~= " "; rest = after end
        -- lazy continuation lines (indented, not a new item / block)
        local body = { rest }
        while i + 1 <= #lines and lines[i + 1]:match("^%s+%S") and not lines[i + 1]:match("^%s*[-*+]%s") and
              not lines[i + 1]:match("^%s*%d+[.)]%s") do
          i = i + 1; body[#body + 1] = lines[i]:gsub("^%s+", "")
        end
        item.spans = ox.parse_inline(table.concat(body, " "))
        blocks[#blocks + 1] = item
      else
        local nxt = lines[i + 1]
        local setext = nxt and (nxt:match("^%s*==+%s*$") and "=" or nxt:match("^%s*%-%-+%s*$") and "-")
        if setext and not para then
          blocks[#blocks + 1] = { kind = "h", level = setext == "=" and 1 or 2, spans = ox.parse_inline((l:gsub("^%s+", ""))) }
          i = i + 1
        else
          if not para or para.kind ~= "p" then end_para(); para = { kind = "p", lines = {} } end
          para.lines[#para.lines + 1] = l:gsub("^%s+", "")
        end
      end
    end
    i = i + 1
  end
  end_para()
  return blocks
end
local md_cache_n, md_cache_s = 0, {}
local function md_parsed(text)
  local b = md_cache_s[text]
  if b then return b end
  if md_cache_n > 64 then md_cache_s, md_cache_n = {}, 0 end
  b = ox.parse_markdown(text)
  md_cache_s[text] = b; md_cache_n = md_cache_n + 1
  return b
end
function ox.markdown(ui, x, y, w, text, o)
  o = o or {}
  local size = o.size or 13
  local fg = o.color or ox.theme.fg
  local dim = ox.alpha(fg, 0.6)
  local gap = o.gap or 6
  local base = { color = fg, size = size, font = o.font, mono = o.mono, link_color = o.link_color, code_bg = o.code_bg,
                 on_link = o.on_link, line_gap = o.line_gap }
  local function with(over) local t = {}; for k, v in pairs(base) do t[k] = v end; for k, v in pairs(over) do t[k] = v end; return t end
  local cy = y
  local counters = {}
  for bi, b in ipairs(md_parsed(text)) do
    if bi > 1 then cy = cy + gap end
    if b.kind ~= "li" then counters = {} end
    if b.kind == "h" then
      local scale = ({ 1.6, 1.35, 1.18, 1.05, 1, 0.95 })[b.level] or 1
      local spans = {}
      for _, sp in ipairs(b.spans) do local c = {}; for k, v in pairs(sp) do c[k] = v end; c.bold = true; spans[#spans + 1] = c end
      cy = cy + ox.richtext(ui, x, cy, w, spans, with({ size = math.floor(size * scale + 0.5) }))
      if b.level <= 2 then cy = cy + 3; ui:rect(x, cy, w, 1, ox.alpha(fg, 0.15)); cy = cy + 1 end
    elseif b.kind == "p" then
      cy = cy + ox.richtext(ui, x, cy, w, b.spans, base)
    elseif b.kind == "quote" then
      local h = ox.richtext(ui, x + 12, cy, w - 12, b.spans, with({ color = dim }))
      ui:rect(x + 2, cy, 3, h, ox.alpha(fg, 0.3))
      cy = cy + h
    elseif b.kind == "li" then
      local ind = 6 + b.depth * 16
      local marker
      if b.checked ~= nil then marker = b.checked and "☑" or "☐"
      elseif b.ordered then
        counters[b.depth] = (counters[b.depth] or (b.n or 1) - 1) + 1
        for d in pairs(counters) do if d > b.depth then counters[d] = nil end end
        marker = counters[b.depth] .. "."
      else marker = ({ "•", "◦", "▪" })[b.depth % 3 + 1] end
      if not b.ordered then for d in pairs(counters) do if d >= b.depth then counters[d] = nil end end end
      local mw = math.max(ui:measure(marker, { size = size }), 10) + 6
      ui:text(x + ind, cy, marker, { size = size, color = dim, font = o.font })
      cy = cy + ox.richtext(ui, x + ind + mw, cy, w - ind - mw, b.spans, base)
    elseif b.kind == "code" then
      local pad = 6
      local lines = ox.split(b.text, "\n")
      local _, lh = ui:measure("Ag", { font = o.mono or "monospace", size = size - 1 })
      local h = #lines * (lh + 1) + 2 * pad - 1
      ui:rrect(x, cy, w, h, 4, o.code_bg or ox.alpha(fg, 0.08))
      ui:push_clip(x, cy, w, h)
      for li, l in ipairs(lines) do
        ui:text(x + pad, cy + pad + (li - 1) * (lh + 1), l, { font = o.mono or "monospace", size = size - 1, color = fg })
      end
      ui:pop_clip()
      cy = cy + h
    elseif b.kind == "hr" then
      ui:rect(x, cy + 4, w, 1, ox.alpha(fg, 0.25))
      cy = cy + 9
    end
  end
  return cy - y
end

-- ox.markup(ui, x, y, s, opts) -> width, height   (opts.line_gap = 2)
function ox.markup(ui, x, y, s, o)
  o = o or {}
  local W, cy = 0, y
  for _, l in ipairs(ox.parse_markup(s, o)) do
    local w, h = ox.spans(ui, x, cy, l, o)
    if #l == 0 then local _, lh = ui:measure("Ag", o); h = lh end
    W = math.max(W, w)
    cy = cy + h + (o.line_gap or 2)
  end
  return W, cy - y - (o.line_gap or 2)
end

-- ── shadows ─────────────────────────────────────────────────────────────────
-- ox.shadow(ui, x, y, w, h, radius, {size = 8, color = "#000000", alpha = 0.35, dx = 0, dy = 2})
-- Soft drop shadow drawn as `size` stacked rounded rects; draw it before the box.
function ox.shadow(ui, x, y, w, h, r, o)
  o = o or {}
  local n = math.max(1, math.floor(o.size or 8))
  local col = (o.color or "#000000"):sub(1, 7)
  local a = (o.alpha or 0.35) / n * 2.2
  local dx, dy = o.dx or 0, o.dy or 2
  for i = n, 1, -1 do
    local al = math.floor(math.min(1, a * (1 - (i - 1) / n)) * 255 + 0.5)
    if al > 0 then
      ui:rrect(x + dx - i, y + dy - i, w + 2 * i, h + 2 * i, (r or 0) + i, string.format("%s%02x", col, al))
    end
  end
end

-- ── live output view ────────────────────────────────────────────────────────
-- local m = ox.mirror(output|nil, {fps = 2, scale = 0.2, blur = 0, key = "mirror:<out>"})
-- ui:image(x, y, w, h, m.key, {cover = true})  ...  m.stop()
-- Re-captures the output fps times a second (never two captures at once);
-- each capture triggers a redraw. A 1080p capture is an 8 MB shm copy for a
-- moment: keep fps low.
function ox.mirror(output, o)
  o = o or {}
  local m = { key = o.key or ("mirror:" .. (output or "")), frames = 0 }
  local busy, id, stopped = false, nil, false
  local function grab()
    if busy or stopped then return end
    busy = true
    ox.screenshot(output, { scale = o.scale or 0.2, blur = o.blur or 0, key = m.key }, function(k, err)
      busy = false
      -- a capture that finishes after stop() must not leave its image behind
      if stopped then if k then ox.forget_image(k) end return end
      if k then m.frames = m.frames + 1 else m.error = err end
    end)
  end
  grab()
  id = ox.every(math.max(50, math.floor(1000 / (o.fps or 2))), grab)
  function m.stop()
    stopped = true
    if id then ox.cancel(id); id = nil end
    ox.forget_image(m.key)
  end
  return m
end

-- ── HTTP ────────────────────────────────────────────────────────────────────
-- ox.fetch(url, {method = "GET", headers = {["X-A"] = "b"}, body = "...", timeout = 15,
--                json = false}, function(res, err) end)
-- res = {status, body, json (when opts.json or the body parses as JSON)}.
-- Runs curl in the background (the body goes over stdin, never on the
-- command line); err is set for network errors, not for HTTP 4xx/5xx.
-- Response bodies are read as UTF-8 text lines (binary data and \r are not
-- preserved; download files with ox.run({"curl", "-o", path, url}) instead).
function ox.fetch(url, o, cb)
  if type(o) == "function" then cb, o = o, {} end
  o = o or {}
  local argv = { "curl", "-sS", "-L", "--max-time", tostring(o.timeout or 15),
                 "-X", o.method or (o.body and "POST" or "GET"), "-w", "\n%{http_code}" }
  for k, v in pairs(o.headers or {}) do argv[#argv + 1] = "-H"; argv[#argv + 1] = k .. ": " .. v end
  if o.body then argv[#argv + 1] = "--data-binary"; argv[#argv + 1] = "@-" end
  argv[#argv + 1] = "--"
  argv[#argv + 1] = url
  local lines = {}
  local id = ox.spawn(argv, { stdin = o.body ~= nil,
    line = function(l) lines[#lines + 1] = l end,
    exit = function(code)
      local status = tonumber(table.remove(lines) or "")
      if code ~= 0 or not status or status == 0 then
        return cb(nil, "curl failed (exit " .. tostring(code) .. ")")
      end
      local res = { status = status, body = table.concat(lines, "\n") }
      if o.json ~= false then res.json = ox.json.decode(res.body) end
      cb(res)
    end })
  if o.body then
    -- stdin is non-blocking: a body bigger than the pipe goes out in pieces
    local rest, tries = o.body, 0
    local function pump()
      local ok, n = ox.send(id, rest)
      if ok then return ox.close_stdin(id) end
      rest = rest:sub((n or 0) + 1)
      tries = (n or 0) > 0 and 0 or tries + 1
      if tries > 500 then return ox.close_stdin(id) end   -- curl stopped reading (~5 s)
      ox.timer(10, pump)
    end
    pump()
  end
  return id
end

-- ── safety ──────────────────────────────────────────────────────────────────
-- os.exit would end the process even while the session is locked, leaving
-- the compositor locked with nothing to unlock it. Route it through ox.quit,
-- which refuses while locked.
if ox.quit then
  os.exit = function()
    io.stderr:write("oxshell: os.exit() -> ox.quit()\n")
    ox.quit()
  end
end

-- ox.pick_color(output|nil, x, y, function(hex|nil, err)): colour of one
-- on-screen pixel (logical output coordinates) — e.g. for a colour picker.
local picks = 0
function ox.pick_color(output, x, y, cb)
  picks = picks + 1
  local key = "pick:" .. picks
  ox.screenshot(output, { region = { x = math.floor(x), y = math.floor(y), w = 1, h = 1 }, scale = 1, key = key },
    function(k, err)
      if not k then return cb(nil, err) end
      local hex = ox.image_pixel(k, 0, 0)
      ox.forget_image(k)
      cb(hex)
    end)
end
-- os.execute / io.popen block the whole shell until the command finishes
-- (no redraws, no input). Keep them working, but say so once.
do
  local warned = {}
  local function warn(name, alt)
    if warned[name] then return end
    warned[name] = true
    io.stderr:write("oxshell: " .. name .. " blocks the shell until the command exits; use " .. alt .. " instead\n")
  end
  local execute, popen = os.execute, io.popen
  if ox.run then
    os.execute = function(...) warn("os.execute", "ox.exec / ox.run"); return execute(...) end
    io.popen = function(...) warn("io.popen", "ox.run / ox.spawn"); return popen(...) end
  end
end

-- ox.download(url, path, function(ok, err) end, {timeout = 60, headers = {}})
-- Binary-safe download via curl into path (written to path.part, renamed
-- when complete; HTTP errors count as failures).
function ox.download(url, path, cb, o)
  o = o or {}
  local dest = tostring(path):gsub("^~", ox.env("HOME") or "~")
  local part = dest .. ".part"
  local argv = { "curl", "-sS", "-L", "--fail", "--create-dirs", "--max-time", tostring(o.timeout or 60), "-o", part }
  for k, v in pairs(o.headers or {}) do argv[#argv + 1] = "-H"; argv[#argv + 1] = k .. ": " .. v end
  argv[#argv + 1] = "--"
  argv[#argv + 1] = url
  return ox.run(argv, function(_, code)
    if code == 0 and os.rename(part, dest) then
      if cb then cb(true) end
    else
      os.remove(part)
      if cb then cb(false, "download failed (curl exit " .. tostring(code) .. ")") end
    end
  end)
end

-- ── list ────────────────────────────────────────────────────────────────────
-- ox.list(ui, x, y, w, h, items, st, {row_h = 24, draw_row = fn(ui, item, x, y, w, h, selected, hovered),
--         on_activate = fn(item, i), label = fn(item) -> string})
-- st = {sel = 1, offset = 0} persists. Clicking a row selects + activates it;
-- the wheel / touchpad scrolls. Only visible rows are drawn.
-- ox.list_key(st, items, name, {on_activate, page = rows}) -> handled
--   Up / Down / Page_Up (Prior) / Page_Down (Next) / Home / End / Return.
-- section headers ({ header = "Title" }) and { disabled = true } items can't be selected
local function skippable(it, o)
  if o and o.sections == false then return false end   -- ox.table rows are plain data
  return type(it) == "table" and (it.header ~= nil or it.disabled == true)
end
local function settle(items, s, dir, o)   -- nearest selectable index from s, looking in `dir` first
  local n = #items
  if n == 0 then return 0 end
  s = math.max(1, math.min(n, s))
  for _, d in ipairs({ dir, -dir }) do
    local i = s
    while i >= 1 and i <= n do
      if not skippable(items[i], o) then return i end
      i = i + d
    end
  end
  return s   -- nothing selectable
end
-- multi-select (o.multi = true on ox.list / ox.table): st.selected = { [index] = true }, st.anchor = index.
-- Click selects one, Ctrl+click toggles, Shift+click selects the range from the anchor; Shift+Up/Down extend it,
-- Ctrl+A selects all, Ctrl+Space toggles the cursor row (ox.list_key / ox.table_key). The set is by index:
-- call ox.select_clear(st) after re-sorting or replacing the rows.
local function select_range(st, a, b, items, o)
  local set = {}
  for k = math.min(a, b), math.max(a, b) do
    if not skippable(items[k], o) then set[k] = true end
  end
  st.selected = set
end
local function multi_click(st, i, mods, items, o)
  mods = mods or {}
  if mods.shift then
    select_range(st, st.anchor or i, i, items, o)
  elseif mods.ctrl then
    st.selected = st.selected or {}
    st.selected[i] = (not st.selected[i]) or nil
    st.anchor = i
  else
    st.selected = { [i] = true }
    st.anchor = i
  end
  return mods.shift or mods.ctrl
end
function ox.select_clear(st) st.selected, st.anchor = nil, nil end
function ox.select_all(st, items, o)
  select_range(st, 1, #items, items, o or {})
  st.anchor = 1
end
-- ox.list_selected(st, items) -> rows, indices (ascending) of the multi-selection
function ox.list_selected(st, items)
  local rows, idx = {}, {}
  for i = 1, #items do
    if st.selected and st.selected[i] then rows[#rows + 1] = items[i]; idx[#idx + 1] = i end
  end
  return rows, idx
end
local function list_clamp(st, n, rows, rh, items, o)
  st.sel = math.max(n > 0 and 1 or 0, math.min(n, st.sel or 1))
  if o and o.multi and st.selected then
    for k in pairs(st.selected) do if type(k) ~= "number" or k > n or k < 1 then st.selected[k] = nil end end
  end
  if items and n > 0 and skippable(items[st.sel], o) then st.sel = settle(items, st.sel, 1, o) end
  st.offset = st.offset or 0
  if st._follow and st.sel > 0 then
    scroll_stop(st)
    local top, bottom = (st.sel - 1) * rh, st.sel * rh
    if top < st.offset then st.offset = top end
    if bottom > st.offset + rows * rh then st.offset = bottom - rows * rh end
    st._follow = nil
  end
end
function ox.list(ui, x, y, w, h, items, st, o)
  o = o or {}
  local rh = o.row_h or 24
  st._rh, st._rows = rh, math.max(1, math.floor(h / rh))
  list_clamp(st, #items, h / rh, rh, items, o)
  local label = o.label or function(it) return type(it) == "table" and (it.label or it.name or "") or tostring(it) end
  local draw_row = o.draw_row or function(ui, it, rx, ry, rw, rhh, selected, hovered)
    if o.sections ~= false and type(it) == "table" and it.header ~= nil then   -- section header: dim, bold, not interactive
      local title = it.header == true and label(it) or tostring(it.header)
      ox.textc(ui, rx + 8, ry, rhh, title, { color = o.header_color or "#808080", bold = true, maxw = rw - 16 })
      return
    end
    local off = o.sections ~= false and type(it) == "table" and it.disabled == true
    if (selected or hovered) and not off then ui:rect(rx, ry, rw, rhh, selected and (o.sel_color or ox.theme.pressed) or ox.theme.hover) end
    ox.textc(ui, rx + 8, ry, rhh, label(it), { color = off and "#606060" or (o.color or ox.theme.fg), maxw = rw - 16 })
  end
  if #items == 0 and o.empty then   -- placeholder text (QML ListView `Text { visible: count == 0 }`)
    ox.textc(ui, x + 8, y, rh, tostring(o.empty), { color = o.empty_color or "#808080", maxw = w - 16 })
  end
  ox.scroll(ui, x, y, w, h, #items * rh, st, function(ui, cx, cy)
    local first = math.max(1, math.floor(st.offset / rh) + 1)
    local last = math.min(#items, math.ceil((st.offset + h) / rh))
    for i = first, last do
      local ry = cy + (i - 1) * rh
      local on = i == st.sel
      if o.multi and not o.on_reorder then on = st.selected ~= nil and st.selected[i] == true end
      draw_row(ui, items[i], cx, ry, w - 6, rh, on, ui:hover(cx, ry, w - 6, rh), i, i == st.sel)
      local handlers = { click = function(_, _, _, count, mods)
        if skippable(items[i], o) then return end   -- headers / disabled rows ignore clicks
        st.sel = i
        if o.multi and not o.on_reorder and multi_click(st, i, mods, items, o) then return end   -- Ctrl / Shift click only selects
        if o.on_reorder then st._pending = { i = i, count = count or 1 }; return end   -- decided on release
        if o.on_activate and (not o.double_click or count >= 2) then o.on_activate(items[i], i) end
      end }
      if o.on_reorder and not skippable(items[i], o) then
        -- drag a row over others: on_reorder(from, to) once per row crossed
        handlers.drag = function(_, my)
          local from = st._drag or i
          st._drag = from
          local to = math.max(1, math.min(#items, math.floor((my - y + st.offset) / rh) + 1))
          while from ~= to do
            local nx = from + (to > from and 1 or -1)
            o.on_reorder(from, nx)
            from = nx
            st._moved = true
          end
          if st._moved then st._drag, st.sel, st._pending = from, from, nil end
        end
        handlers.release = function()
          local pend = st._pending
          st._pending, st._drag = nil, nil
          local moved = st._moved
          st._moved = nil
          -- a press without movement is a plain click: activate now
          if pend and not moved and o.on_activate and (not o.double_click or pend.count >= 2) then
            o.on_activate(items[pend.i], pend.i)
          end
        end
      end
      ui:area(cx, ry, w - 6, rh, handlers)
    end
  end, o)
end
function ox.list_key(st, items, name, o, mods)
  o = o or {}
  local n = #items
  -- Alt+Up / Alt+Down move the selected row when the list is reorderable (pass `mods`, and the same `on_reorder` as to ox.list)
  if mods and mods.alt and o.on_reorder and (name == "Up" or name == "Down") and (st.sel or 0) >= 1 then
    local from = st.sel
    local to = from + (name == "Down" and 1 or -1)
    if to >= 1 and to <= n and not skippable(items[to], o) and not skippable(items[from], o) then
      o.on_reorder(from, to)
      st.sel, st._follow = to, true
    end
    return true
  end
  if o.multi and mods and mods.ctrl and not mods.alt then
    if name == "a" or name == "A" then ox.select_all(st, items, o); return true end
    if name == "space" and n > 0 and (st.sel or 0) >= 1 and not skippable(items[st.sel], o) then
      st.selected = st.selected or {}
      st.selected[st.sel] = (not st.selected[st.sel]) or nil
      st.anchor = st.sel
      return true
    end
  end
  local page = o.page or st._rows or 10
  local s = st.sel or 1
  local s_old = s
  local dir = 1
  if name == "Down" then s = s + 1
  elseif name == "Up" then s = s - 1; dir = -1
  elseif name == "Next" or name == "Page_Down" then s = s + page
  elseif name == "Prior" or name == "Page_Up" then s = s - page; dir = -1
  elseif name == "Home" then s = 1
  elseif name == "End" then s = n; dir = -1
  elseif (name == "Return" or name == "KP_Enter") and n > 0 then
    if o.on_activate and not skippable(items[s], o) then o.on_activate(items[s], s) end
    return true
  else
    return false
  end
  st.sel = math.max(n > 0 and 1 or 0, math.min(n, s))
  if n > 0 and skippable(items[st.sel], o) then
    local t = settle(items, st.sel, dir, o)
    if not skippable(items[t], o) then st.sel = t else st.sel = s_old or st.sel end
  end
  st._follow = true   -- next draw scrolls the selection into view
  if o.multi and n > 0 then
    if mods and mods.shift then select_range(st, st.anchor or s_old, st.sel, items, o)   -- extend from the anchor
    else st.selected = { [st.sel] = true }; st.anchor = st.sel end
  end
  return true
end

-- ── colours ─────────────────────────────────────────────────────────────────
-- ox.hsv_to_hex(h 0..360, s 0..1, v 0..1, a = 1?) -> "#rrggbb" (or "#rrggbbaa" when a < 1)
-- ox.hex_to_hsv("#rgb" | "#rrggbb" | "#rrggbbaa") -> h, s, v, a   (nil for garbage)
function ox.hsv_to_hex(h, s, v, a)
  h = ((h or 0) % 360 + 360) % 360
  s = math.max(0, math.min(1, s or 0)); v = math.max(0, math.min(1, v or 0))
  local c = v * s
  local x = c * (1 - math.abs((h / 60) % 2 - 1))
  local m = v - c
  local r, g, b
  if h < 60 then r, g, b = c, x, 0 elseif h < 120 then r, g, b = x, c, 0 elseif h < 180 then r, g, b = 0, c, x
  elseif h < 240 then r, g, b = 0, x, c elseif h < 300 then r, g, b = x, 0, c else r, g, b = c, 0, x end
  local function byte(f) return math.floor((f + m) * 255 + 0.5) end
  local out = string.format("#%02x%02x%02x", byte(r), byte(g), byte(b))
  if a and a < 1 then out = out .. string.format("%02x", math.floor(math.max(0, a) * 255 + 0.5)) end
  return out
end
function ox.hex_to_hsv(hex)
  hex = tostring(hex or ""):gsub("^#", "")
  if not hex:match("^%x+$") then return nil end
  if #hex == 3 then hex = hex:sub(1, 1):rep(2) .. hex:sub(2, 2):rep(2) .. hex:sub(3, 3):rep(2) end
  if #hex ~= 6 and #hex ~= 8 then return nil end
  local r, g, b = tonumber(hex:sub(1, 2), 16) / 255, tonumber(hex:sub(3, 4), 16) / 255, tonumber(hex:sub(5, 6), 16) / 255
  local a = #hex == 8 and tonumber(hex:sub(7, 8), 16) / 255 or 1
  local mx, mn = math.max(r, g, b), math.min(r, g, b)
  local d = mx - mn
  local h = 0
  if d > 0 then
    if mx == r then h = 60 * (((g - b) / d) % 6) elseif mx == g then h = 60 * ((b - r) / d + 2) else h = 60 * ((r - g) / d + 4) end
  end
  return h, mx > 0 and d / mx or 0, mx, a
end

-- ox.luminance("#rrggbb") -> 0..1 (WCAG relative luminance); ox.contrast_color(bg, light = "#ffffff",
-- dark = "#000000") -> whichever reads better on bg (text on a palette / wallpaper colour)
function ox.luminance(hex)
  hex = tostring(hex or ""):gsub("^#", "")
  if #hex == 3 then hex = hex:sub(1, 1):rep(2) .. hex:sub(2, 2):rep(2) .. hex:sub(3, 3):rep(2) end
  if not hex:match("^%x%x%x%x%x%x") then return 0 end
  local function ch(i)
    local c = tonumber(hex:sub(i, i + 1), 16) / 255
    return c <= 0.03928 and c / 12.92 or ((c + 0.055) / 1.055) ^ 2.4
  end
  return 0.2126 * ch(1) + 0.7152 * ch(3) + 0.0722 * ch(5)
end
function ox.contrast_color(bg, light, dark)
  light, dark = light or "#ffffff", dark or "#000000"
  local l = ox.luminance(bg)
  local function ratio(a, b) return (math.max(a, b) + 0.05) / (math.min(a, b) + 0.05) end
  return ratio(l, ox.luminance(light)) >= ratio(l, ox.luminance(dark)) and light or dark
end

-- ox.theme_from_image(src, {dark = true, apply = false}) -> theme table (bg, fg, accent, hover, pressed, track,
-- knob, radius) from the image's palette: the most vivid colour becomes the accent, the dominant one tints the
-- background (Material-You-style wallpaper theming). `apply = true` also copies it into ox.theme.
function ox.theme_from_image(src, o)
  o = o or {}
  local dark = o.dark ~= false
  local cols, weights = ox.palette(src, { count = 8 })
  if #cols == 0 then return nil end
  local best, bscore = cols[1], -1
  for i, c in ipairs(cols) do
    local _, s, v = ox.hex_to_hsv(c)
    -- vivid and not too dark / light, with a little weight for how common it is
    local score = s * (1 - math.abs(v - 0.75)) + (weights[i] or 0) * 0.3
    if score > bscore then best, bscore = c, score end
  end
  local h, s = ox.hex_to_hsv(best)
  local accent = ox.hsv_to_hex(h, math.max(0.45, math.min(0.8, s)), dark and 0.92 or 0.6)
  local base_h, base_s = ox.hex_to_hsv(cols[1])
  local function tone(v, sat) return ox.hsv_to_hex(base_h, math.min(base_s, sat), v) end
  local t
  if dark then
    t = { bg = tone(0.13, 0.35), fg = ox.hsv_to_hex(h, 0.08, 0.93), hover = tone(0.2, 0.3), pressed = tone(0.27, 0.3),
          track = tone(0.3, 0.25), knob = "#f0f0f0", accent = accent, radius = 6 }
  else
    t = { bg = tone(0.97, 0.06), fg = ox.hsv_to_hex(h, 0.3, 0.18), hover = tone(0.9, 0.1), pressed = tone(0.84, 0.12),
          track = tone(0.78, 0.12), knob = "#ffffff", accent = accent, radius = 6 }
  end
  if o.apply then for k, v in pairs(t) do ox.theme[k] = v end end
  return t
end

-- ox.colorpicker(ui, x, y, w, h, st, {alpha = false, swatches = {"#hex", ...}, on_change = fn(hex, st), bar = 18})
--   -> hex   (QML ColorDialog, inline)
-- st = {h, s, v, a} (HSV, 0..360 / 0..1); set st.color = "#hex" to load a colour (read once, then cleared).
-- A saturation / value square, a hue bar, an alpha bar with `alpha`, a preview with the hex value and an
-- optional row of swatches. Drag anywhere in the square or bars.
function ox.colorpicker(ui, x, y, w, h, st, o)
  o = o or {}
  if st.color then
    local hh, ss, vv, aa = ox.hex_to_hsv(st.color)
    if hh then st.h, st.s, st.v, st.a = hh, ss, vv, aa end
    st.color = nil
  end
  st.h, st.s, st.v, st.a = st.h or 0, st.s or 1, st.v or 1, st.a or 1
  local bar, gap = o.bar or 18, 8
  local foot = 28 + (o.swatches and 26 or 0)
  local bars = 1 + (o.alpha and 1 or 0)
  local sq_w = math.max(10, w - bars * (bar + gap))
  local sq_h = math.max(10, h - foot - gap)
  local function hex() return ox.hsv_to_hex(st.h, st.s, st.v, o.alpha and st.a or nil) end
  local function changed() if o.on_change then o.on_change(hex(), st) end end
  -- saturation / value square: hue, white → transparent across, transparent → black down
  ui:rrect(x, y, sq_w, sq_h, 4, ox.hsv_to_hex(st.h, 1, 1))
  ui:gradient(x, y, sq_w, sq_h, { "#ffffffff", "#ffffff00", angle = 0 }, 4)
  ui:gradient(x, y, sq_w, sq_h, { "#00000000", "#000000ff", angle = 90 }, 4)
  local px, py = x + st.s * sq_w, y + (1 - st.v) * sq_h
  ui:circle(px, py, 6, "#000000", 3)
  ui:circle(px, py, 6, "#ffffff", 1.5)
  local function sv(mx, my)
    st.s = math.max(0, math.min(1, (mx - x) / sq_w))
    st.v = math.max(0, math.min(1, 1 - (my - y) / sq_h))
    changed()
  end
  ui:area(x, y, sq_w, sq_h, { cursor = "crosshair", click = function(_, mx, my) sv(mx, my) end, drag = sv })
  -- hue bar
  local hx = x + sq_w + gap
  local stops = {}
  for i = 0, 6 do stops[#stops + 1] = { i / 6, ox.hsv_to_hex(i * 60, 1, 1) } end
  ui:gradient(hx, y, bar, sq_h, { stops = stops, angle = 90 }, 4)
  local hy = y + st.h / 360 * sq_h
  ui:rrect(hx - 2, hy - 3, bar + 4, 6, 3, "#ffffff", 2)
  local function hue(_, my) st.h = math.max(0, math.min(359.999, (my - y) / sq_h * 360)); changed() end
  ui:area(hx - 2, y, bar + 4, sq_h, { click = function(_, mx, my) hue(mx, my) end, drag = hue })
  -- alpha bar: checkerboard under a transparent → opaque gradient
  if o.alpha then
    local ax = hx + bar + gap
    ui:push_clip(ax, y, bar, sq_h)
    local cs = math.max(4, math.floor(bar / 3))
    for cy = 0, math.ceil(sq_h / cs) do
      for cx = 0, math.ceil(bar / cs) do
        ui:rect(ax + cx * cs, y + cy * cs, cs, cs, (cx + cy) % 2 == 0 and "#cccccc" or "#ffffff")
      end
    end
    ui:pop_clip()
    local base = ox.hsv_to_hex(st.h, st.s, st.v)
    ui:gradient(ax, y, bar, sq_h, { base .. "ff", base .. "00", angle = 90 }, 0)
    local ay = y + (1 - st.a) * sq_h
    ui:rrect(ax - 2, ay - 3, bar + 4, 6, 3, "#ffffff", 2)
    local function alpha(_, my) st.a = math.max(0, math.min(1, 1 - (my - y) / sq_h)); changed() end
    ui:area(ax - 2, y, bar + 4, sq_h, { click = function(_, mx, my) alpha(mx, my) end, drag = alpha })
  end
  -- preview + hex
  local fy = y + sq_h + gap
  local cur = hex()
  ui:rrect(x, fy, 40, 24, 4, cur)
  ui:rrect(x, fy, 40, 24, 4, ox.alpha(ox.theme.fg, 0.3), 1)
  ox.textc(ui, x + 50, fy, 24, cur, { color = o.color or ox.theme.fg })
  if o.swatches then
    local sy = fy + 30
    for i, c in ipairs(o.swatches) do
      local sx = x + (i - 1) * 24
      if sx + 20 > x + w then break end
      ui:rrect(sx, sy, 20, 20, 4, c)
      ui:area(sx, sy, 20, 20, { click = function()
        local hh, ss, vv, aa = ox.hex_to_hsv(c)
        if hh then st.h, st.s, st.v = hh, ss, vv; if o.alpha then st.a = aa end; changed() end
      end })
    end
  end
  return cur
end

-- ── stack view / swipe view ─────────────────────────────────────────────────
-- local S = ox.stackview{initial = "home", data = nil, duration = 220, transition = "slide" | "fade" | "none", redraw}
-- S:push(name, data)  S:pop()  S:replace(name, data)  S:clear(name, data)  S:current() -> name, data  S.depth
-- S:draw(ui, x, y, w, h, pages)   pages[name] = fn(ui, x, y, w, h, data, S)
-- QML StackView: settings sub-pages, wizards, launcher categories. During a transition both pages are drawn
-- (clipped to the view): push slides the new page in from the right, pop slides it back out. Input goes
-- only to the page being shown; S.busy is true while animating.
function ox.stackview(o)
  o = o or {}
  local S = { stack = {}, busy = false }
  if o.initial then S.stack[1] = { name = o.initial, data = o.data } end
  S.depth = #S.stack
  local cancel
  local function animate(from, dir)
    if cancel then cancel() end
    S.from, S.dir, S.t = from, dir, 0
    if o.transition == "none" or not from then S.from, S.busy = nil, false; return end
    S.busy = true
    cancel = ox.animate(o.duration or 220, function(t)
      S.t = t
      if o.redraw then o.redraw() end
    end, { done = function() S.from, S.busy, cancel = nil, false, nil end })
  end
  function S:push(name, data)
    local from = self.stack[#self.stack]
    self.stack[#self.stack + 1] = { name = name, data = data }
    self.depth = #self.stack
    animate(from, 1)
  end
  function S:pop()
    if #self.stack <= 1 then return false end
    local from = table.remove(self.stack)
    self.depth = #self.stack
    animate(from, -1)
    return true
  end
  function S:replace(name, data)
    local from = self.stack[#self.stack]
    self.stack[math.max(1, #self.stack)] = { name = name, data = data }
    self.depth = #self.stack
    animate(from, 1)
  end
  function S:clear(name, data)
    local from = self.stack[#self.stack]
    self.stack = { { name = name, data = data } }
    self.depth = 1
    animate(from, -1)
  end
  function S:current()
    local top = self.stack[#self.stack]
    if top then return top.name, top.data end
  end
  function S:draw(ui, x, y, w, h, pages)
    local top = self.stack[#self.stack]
    if not top then return end
    local function page(e, px, alpha_input)
      local f = pages[e.name]
      if not f then return end
      ui:push_clip(x, y, w, h)
      f(ui, px, y, w, h, e.data, self)
      ui:pop_clip()
    end
    if self.from and self.busy then
      local t = self.t or 0
      if o.transition == "fade" then
        -- crossfade: old page under a curtain that thickens, then the new one
        if t < 0.5 then page(self.from, x); ui:rect(x, y, w, h, ox.alpha(o.bg or ox.theme.bg, t * 2))
        else page(top, x); ui:rect(x, y, w, h, ox.alpha(o.bg or ox.theme.bg, (1 - t) * 2)) end
      elseif self.dir > 0 then
        page(self.from, x - math.floor(w * 0.3 * t))           -- the old page drifts left (parallax)
        ui:rect(x, y, w, h, ox.alpha("#000000", 0.25 * t))
        page(top, x + math.floor(w * (1 - t)))                   -- the new one slides in over it
      else
        page(top, x - math.floor(w * 0.3 * (1 - t)))
        ui:rect(x, y, w, h, ox.alpha("#000000", 0.25 * (1 - t)))
        page(self.from, x + math.floor(w * t))                   -- the popped page slides out to the right
      end
      -- swallow clicks while animating so a page doesn't get input at a moving position
      ui:area(x, y, w, h, { click = function() end, wheel = function() end })
    else
      page(top, x)
    end
  end
  return S
end

-- ox.swipeview(ui, x, y, w, h, st, pages, {indicator = true, duration = 220, threshold = 0.25, redraw,
--              on_change = fn(index)})   pages = { fn(ui, x, y, w, h, i), ... }
-- QML SwipeView + PageIndicator: horizontally paged content; drag (or touchpad / Shift+wheel) to swipe,
-- releasing past `threshold` of the width or with a quick flick changes page, otherwise it snaps back.
-- st = {index = 1}. ox.swipeview_go(st, i) animates to page i; ox.swipeview_key(st, name, n) handles Left/Right.
function ox.swipeview_go(st, i, n)
  n = n or st._n or i
  i = math.max(1, math.min(n, i))
  if i ~= st.index and st._on_change then st._on_change(i) end
  local from = st._pos or (st.index or 1)
  st.index = i
  if st._anim then st._anim() end
  st._anim = ox.animate(st._dur or 220, function(t)
    st._pos = from + (i - from) * t
    if st._redraw then st._redraw() end
  end, { done = function() st._pos, st._anim = nil, nil end })
end
function ox.swipeview_key(st, name, n)
  if name == "Left" or name == "Prior" then ox.swipeview_go(st, (st.index or 1) - 1, n); return true end
  if name == "Right" or name == "Next" then ox.swipeview_go(st, (st.index or 1) + 1, n); return true end
  return false
end
function ox.swipeview(ui, x, y, w, h, st, pages, o)
  o = o or {}
  local n = #pages
  st.index = math.max(1, math.min(math.max(1, n), st.index or 1))
  st._n, st._dur, st._redraw, st._on_change = n, o.duration, o.redraw, o.on_change
  local ind = (o.indicator ~= false and n > 1) and 18 or 0
  local ph = h - ind
  local pos = st._drag_pos or st._pos or st.index   -- fractional page position
  -- the swipe area goes in first: areas the pages register win (buttons stay clickable), drags that start
  -- on empty space swipe
  ui:area(x, y, w, ph, {
    click = function() end,
    drag = function(mx)
      local d = st._sw
      if not d then
        if st._anim then st._anim(); st._anim = nil end
        d = { mx = mx, pos = pos, t = ox.now(), last = mx, lt = ox.now() }
        st._sw = d
      end
      d.v = (mx - d.last) / math.max(1e-3, ox.now() - d.lt)
      d.last, d.lt = mx, ox.now()
      local p = d.pos - (mx - d.mx) / w
      if p < 1 then p = 1 - (1 - p) * 0.3 elseif p > n then p = n + (p - n) * 0.3 end   -- rubber band at the ends
      st._drag_pos = p
    end,
    release = function()
      local d = st._sw
      st._sw = nil
      if not d or not st._drag_pos then return end
      local p = st._drag_pos
      st._drag_pos = nil
      st._pos = p
      local target = st.index
      local moved = p - st.index
      local fast = math.abs(d.v or 0) > 600 and ox.now() - d.lt < 0.08
      if moved > (o.threshold or 0.25) or (fast and (d.v or 0) < 0) then target = st.index + 1
      elseif moved < -(o.threshold or 0.25) or (fast and (d.v or 0) > 0) then target = st.index - 1 end
      ox.swipeview_go(st, target, n)
    end,
    scroll = function(dx, dy, notched, _, _, mods)
      local sx = dx ~= 0 and dx or ((mods and mods.shift) and dy or 0)
      if sx == 0 then return end
      if notched then ox.swipeview_go(st, st.index + (sx > 0 and 1 or -1), n)
      else
        -- touchpad: accumulate, change page after a third of the width
        st._acc = (st._acc or 0) + sx
        if math.abs(st._acc) > w / 3 then ox.swipeview_go(st, st.index + (st._acc > 0 and 1 or -1), n); st._acc = 0 end
      end
    end,
  })
  ui:push_clip(x, y, w, ph)
  for i = math.max(1, math.floor(pos)), math.min(n, math.ceil(pos)) do
    pages[i](ui, x + (i - pos) * w, y, w, ph, i)
  end
  ui:pop_clip()
  if ind > 0 then
    local dw = 14
    local sx = x + (w - n * dw) / 2
    for i = 1, n do
      local on = i == st.index
      ui:circle(sx + (i - 0.5) * dw, y + ph + ind / 2, on and 4 or 3, on and ox.theme.accent or ox.alpha(o.color or ox.theme.fg, 0.35))
      ui:area(sx + (i - 1) * dw, y + ph, dw, ind, { click = function() ox.swipeview_go(st, i, n) end })
    end
  end
  return st.index
end

-- ── grid view ───────────────────────────────────────────────────────────────
-- ox.gridview(ui, x, y, w, h, items, st, {cell_w = 96, cell_h = 96, cols = auto, spacing = 6, fill = true,
--             draw_cell = fn(ui, item, x, y, w, h, selected, hovered, i), on_activate = fn(item, i),
--             double_click, empty, label = fn(item), icon = fn(item), image = fn(item), smooth, redraw})
-- A virtualised grid of cells (QML GridView: app grids, wallpaper / emoji pickers). st = {sel, offset}.
-- Columns fit the width (`cols` forces a count; `fill` stretches cells to use the spare width). The default
-- cell draws item.image (cover) or item.icon above item.label / item.name. Only visible rows are drawn.
-- ox.gridview_key(st, items, name, {on_activate}) -> handled: arrows, Page_Up/Down, Home/End, Return.
function ox.gridview(ui, x, y, w, h, items, st, o)
  o = o or {}
  local sp = o.spacing or 6
  local avail = math.max(1, w - 8)   -- room for the scroll bar
  local cw0, ch = o.cell_w or 96, o.cell_h or o.cell_w or 96
  local cols = o.cols or math.max(1, math.floor((avail + sp) / (cw0 + sp)))
  local cw = (o.fill ~= false or o.cols) and math.max(1, math.floor((avail - (cols - 1) * sp) / cols)) or cw0
  local n = #items
  local rows = math.ceil(n / cols)
  local rh = ch + sp
  st._cols, st._rows = cols, math.max(1, math.floor(h / rh))
  st.sel = math.max(n > 0 and 1 or 0, math.min(n, st.sel or 1))
  st.offset = st.offset or 0
  if st._follow and st.sel > 0 then
    scroll_stop(st)
    local r = math.floor((st.sel - 1) / cols)
    local top, bottom = r * rh, r * rh + ch
    if top < st.offset then st.offset = top end
    if bottom > st.offset + h then st.offset = bottom - h end
    st._follow = nil
  end
  local label = o.label or function(it) return type(it) == "table" and (it.label or it.name) or (type(it) ~= "table" and tostring(it)) or nil end
  local icon = o.icon or function(it) return type(it) == "table" and it.icon or nil end
  local image = o.image or function(it) return type(it) == "table" and it.image or nil end
  local draw_cell = o.draw_cell or function(ui, it, cx, cy, cw2, ch2, selected, hovered)
    if selected or hovered then ui:rrect(cx, cy, cw2, ch2, 6, selected and (o.sel_color or ox.theme.pressed) or ox.theme.hover) end
    local l = label(it)
    local lh = l and 18 or 0
    local img, ic = image(it), icon(it)
    local pad = 6
    local bw, bh = cw2 - 2 * pad, ch2 - 2 * pad - lh
    if img and bw > 0 and bh > 0 then
      ui:image(cx + pad, cy + pad, bw, bh, img, { cover = true, radius = 4 })
    elseif ic and bw > 0 and bh > 0 then
      local s = math.min(bw, bh, o.icon_size or 48)
      ui:image(cx + (cw2 - s) / 2, cy + pad + (bh - s) / 2, s, s, ic)
    end
    if l then
      local tw = ui:measure(l, { size = o.size, maxw = cw2 - 8 })
      ox.textc(ui, cx + math.max(4, (cw2 - tw) / 2), cy + ch2 - lh - 4, lh, l, { size = o.size, maxw = cw2 - 8, color = o.color or ox.theme.fg })
    end
  end
  if n == 0 and o.empty then
    ox.textc(ui, x + 8, y, 24, tostring(o.empty), { color = o.empty_color or "#808080", maxw = w - 16 })
  end
  ox.scroll(ui, x, y, w, h, math.max(0, rows * rh - sp), st, function(ui, ox0, oy0)
    local r0 = math.max(0, math.floor(st.offset / rh))
    local r1 = math.min(rows - 1, math.floor((st.offset + h) / rh))
    for r = r0, r1 do
      for c = 0, cols - 1 do
        local i = r * cols + c + 1
        if i > n then break end
        local cx, cy = ox0 + c * (cw + sp), oy0 + r * rh
        draw_cell(ui, items[i], cx, cy, cw, ch, i == st.sel, ui:hover(cx, cy, cw, ch), i)
        ui:area(cx, cy, cw, ch, { click = function(_, _, _, count)
          st.sel = i
          if o.on_activate and (not o.double_click or (count or 1) >= 2) then o.on_activate(items[i], i) end
        end })
      end
    end
  end, o)
  return cols
end
function ox.gridview_key(st, items, name, o)
  o = o or {}
  local n = #items
  if n == 0 then return false end
  local cols = st._cols or 1
  local page = (st._rows or 3) * cols
  local s = st.sel or 1
  if name == "Right" then s = s + 1
  elseif name == "Left" then s = s - 1
  elseif name == "Down" then s = s + cols <= n and s + cols or s
  elseif name == "Up" then s = s - cols >= 1 and s - cols or s
  elseif name == "Next" or name == "Page_Down" then s = s + page
  elseif name == "Prior" or name == "Page_Up" then s = s - page
  elseif name == "Home" then s = 1
  elseif name == "End" then s = n
  elseif name == "Return" or name == "KP_Enter" then
    if o.on_activate and items[s] ~= nil then o.on_activate(items[s], s) end
    return true
  else return false end
  st.sel = math.max(1, math.min(n, s))
  st._follow = true
  return true
end

-- ── tree view ───────────────────────────────────────────────────────────────
-- ox.tree(ui, x, y, w, h, roots, st, {row_h = 24, indent = 16, key = fn(node, path) -> key, label = fn(node),
--         icon = fn(node), on_activate = fn(node, key), on_toggle = fn(node, open), on_select = fn(node, key),
--         double_click, color, sel_color})
-- QML TreeView. A node is {label | name, icon, children = {...} | fn(node) -> {...} (asked once, when first
-- opened), open = true (initially expanded)}. st = {sel = key, open = {[key] = bool}, offset}; keys default to
-- node.id or the index path ("1/3/2"). Click the ▸ to expand, click a row to select (+ activate), double-click
-- a parent toggles it. ox.tree_key(st, name, o) -> handled: Up/Down, Right = expand / first child,
-- Left = collapse / parent, Return activates, space toggles, Home / End / Page keys.
-- ox.tree_rows(roots, st, o) -> the visible rows {node, key, depth, parent, kids} (for custom drawing).
local function tree_kids(node, key, st)
  local c = type(node) == "table" and node.children
  if type(c) == "function" then
    st._kids = st._kids or {}
    if st._kids[key] == nil then st._kids[key] = c(node) or {} end
    return st._kids[key]
  end
  return c
end
function ox.tree_rows(roots, st, o)
  o = o or {}
  st.open = st.open or {}
  local rows = {}
  local function walk(list, depth, parent, prefix)
    for i, node in ipairs(list or {}) do
      local path = prefix and (prefix .. "/" .. i) or tostring(i)
      local key = (o.key and o.key(node, path)) or (type(node) == "table" and node.id) or path
      if st.open[key] == nil and type(node) == "table" and node.open then st.open[key] = true end
      local has = type(node) == "table" and node.children ~= nil
      local row = { node = node, key = key, depth = depth, parent = parent, has = has, open = has and st.open[key] == true }
      rows[#rows + 1] = row
      if row.open then
        local kids = tree_kids(node, key, st)
        row.kids = kids
        if kids and #kids == 0 then row.empty = true end
        walk(kids, depth + 1, row, path)
      end
    end
  end
  walk(roots, 0, nil, nil)
  return rows
end
local function tree_toggle(st, row, o, open)
  if not row or not row.has then return end
  if open == nil then open = not row.open end
  st.open[row.key] = open or nil
  if not open then st.open[row.key] = false end
  if o.on_toggle then o.on_toggle(row.node, open) end
end
function ox.tree(ui, x, y, w, h, roots, st, o)
  o = o or {}
  local rows = ox.tree_rows(roots, st, o)
  st._rows_cache, st._o, st._roots_last = rows, o, roots
  st._ls = st._ls or {}
  local ls = st._ls
  ls.offset = st.offset or ls.offset
  -- the list's selection follows the key (rows move as nodes open and close)
  ls.sel = 1
  for i, r in ipairs(rows) do if r.key == st.sel then ls.sel = i; break end end
  if st._follow then ls._follow = true; st._follow = nil end
  local rh, ind = o.row_h or 24, o.indent or 16
  local label = o.label or function(nd) return type(nd) == "table" and tostring(nd.label or nd.name or "") or tostring(nd) end
  local icon = o.icon or function(nd) return type(nd) == "table" and nd.icon or nil end
  ox.list(ui, x, y, w, h, rows, ls, {
    row_h = rh, sections = false, smooth = o.smooth, redraw = o.redraw,
    draw_row = function(ui, row, rx, ry, rw, rhh, selected, hovered, i)
      if selected or hovered then ui:rect(rx, ry, rw, rhh, selected and (o.sel_color or ox.theme.pressed) or ox.theme.hover) end
      local cx = rx + 4 + row.depth * ind
      local fg = o.color or ox.theme.fg
      if row.has then ox.textc(ui, cx, ry, rhh, row.open and "▾" or "▸", { color = ox.alpha(fg, 0.7) }) end
      cx = cx + 16
      local ic = icon(row.node)
      if ic then ui:image(cx, ry + (rhh - 16) / 2, 16, 16, ic); cx = cx + 20 end
      ox.textc(ui, cx, ry, rhh, label(row.node), { color = fg, maxw = rx + rw - cx - 4 })
    end,
  })
  -- clicks: registered after the list so they win over its own row areas (later areas win)
  local first = math.max(1, math.floor((ls.offset or 0) / rh) + 1)
  local last = math.min(#rows, math.ceil(((ls.offset or 0) + h) / rh))
  ui:push_clip(x, y, w, h)
  for i = first, last do
    local row = rows[i]
    local ry = y + (i - 1) * rh - (ls.offset or 0)
    local ax = x + 4 + row.depth * ind + (row.has and 14 or 0)
    if row.has then
      ui:area(ax - 16, ry, 16, rh, { click = function() st.sel = row.key; tree_toggle(st, row, o) end })
    end
    ui:area(ax, ry, math.max(0, x + w - 10 - ax), rh, { click = function(_, _, _, count)   -- stops before the scroll bar
      st.sel = row.key
      if o.on_select then o.on_select(row.node, row.key) end
      if (count or 1) >= 2 and row.has and not o.on_activate then tree_toggle(st, row, o)
      elseif o.on_activate and (not o.double_click or (count or 1) >= 2) then o.on_activate(row.node, row.key) end
    end })
  end
  ui:pop_clip()
  st.offset = ls.offset
  return rows
end
function ox.tree_key(st, name, o)
  o = o or st._o or {}
  local rows = st._rows_cache
  if not rows or #rows == 0 then return false end
  local i = 1
  for k, r in ipairs(rows) do if r.key == st.sel then i = k; break end end
  local row = rows[i]
  local function go(k)
    k = math.max(1, math.min(#rows, k))
    st.sel = rows[k].key
    st._follow = true
    if o.on_select then o.on_select(rows[k].node, rows[k].key) end
  end
  local page = (st._ls and st._ls._rows) or 10
  if name == "Down" then go(i + 1)
  elseif name == "Up" then go(i - 1)
  elseif name == "Home" then go(1)
  elseif name == "End" then go(#rows)
  elseif name == "Next" or name == "Page_Down" then go(i + page)
  elseif name == "Prior" or name == "Page_Up" then go(i - page)
  elseif name == "Right" then
    if row.has and not row.open then tree_toggle(st, row, o, true)
    elseif row.has and rows[i + 1] and rows[i + 1].parent == row then go(i + 1) end
  elseif name == "Left" then
    if row.has and row.open then tree_toggle(st, row, o, false)
    elseif row.parent then
      for k, r in ipairs(rows) do if r == row.parent then go(k); break end end
    end
  elseif name == "space" then tree_toggle(st, row, o)
  elseif name == "Return" or name == "KP_Enter" then
    if o.on_activate then o.on_activate(row.node, row.key) else tree_toggle(st, row, o) end
  else return false end
  -- keep the cached rows usable for the next key before a redraw
  st._rows_cache = ox.tree_rows(st._roots_last or {}, st, o)
  if #st._rows_cache == 0 then st._rows_cache = rows end
  return true
end

-- ── table ───────────────────────────────────────────────────────────────────
-- ox.table(ui, x, y, w, h, rows, st, {columns = {{title, key | get = fn(row), w = px | grow = n,
--          align = "left" | "right" | "center", format = fn(value, row)}, ...}, row_h = 24,
--          header_h = 26, sort = {col = 1, desc = false}, on_sort = fn(col_index), on_activate = fn(row, i),
--          resizable = false (drag the gap right of a header; widths kept in st.colw), min_col_w = 30,
--          multi = false (Ctrl / Shift click + keys select several: st.selected, see ox.list_selected),
--          color, header_color})                                          (QML TableView)
-- A header with click-to-sort (the callback decides what to do; the current `sort`
-- is shown as an arrow), then a virtualised ox.list of rows (st = {sel, offset}).
-- ox.table_sorted(rows, key_or_fn, desc) -> new sorted array (stable, numbers or strings).
function ox.table(ui, x, y, w, h, rows, st, o)
  local cols = o.columns or {}
  local header_h, rh = o.header_h or 26, o.row_h or 24
  local sizes, grows = {}, {}
  local colw = o.resizable and (st.colw or {}) or {}
  if o.resizable then st.colw = colw end
  for i, c in ipairs(cols) do
    local fixed = colw[i] or c.w            -- a dragged column keeps the width it was given
    sizes[i] = fixed or 0
    grows[i] = fixed and 0 or (c.grow or 1)
  end
  local bar_w = w - 6                                  -- the list keeps room for its scroll bar
  local pos, size = ox.layout(sizes, grows, bar_w, { spacing = 8, padding = 8, n = #cols })
  local function value(c, row)
    local v
    if c.get then v = c.get(row) elseif c.key ~= nil then v = row[c.key] end
    if c.format then v = c.format(v, row) end
    if v == nil then return "" end
    return tostring(v)
  end
  local function text_x(ui, c, i, s, cx, bold)
    local tw = ui:measure(s, { maxw = size[i], bold = bold })   -- the width actually drawn (elided)
    if c.align == "right" then return math.max(cx, cx + size[i] - tw) end
    if c.align == "center" then return math.max(cx, cx + math.floor((size[i] - tw) / 2)) end
    return cx
  end
  -- header (clipped to the table, so an over-wide column can't draw outside it)
  ui:rect(x, y, w, header_h, ox.theme.hover)
  ui:push_clip(x, y, w, header_h)
  for i, c in ipairs(cols) do
    local title = c.title or ""
    if o.sort and o.sort.col == i then title = title .. (o.sort.desc and " ▼" or " ▲") end
    ox.textc(ui, text_x(ui, c, i, title, x + pos[i], true), y, header_h, title,
      { color = o.header_color or ox.theme.fg, bold = true, maxw = size[i] })
    if o.on_sort then
      ui:area(x + pos[i] - 4, y, size[i] + 8, header_h, { click = function() o.on_sort(i) end })
    end
  end
  if o.resizable then
    -- handles go in after every sort area (later areas win clicks), each grabbing the gap right of its column
    local minw = o.min_col_w or 30
    for i = 1, #cols - 1 do
      local left, edge = x + pos[i], x + pos[i] + size[i]
      ui:area(edge - 3, y, 10, header_h, { cursor = "ew-resize", click = function() end,
        drag = function(mx)
          local g = st._rz
          if not g or g.i ~= i then g = { i = i, dx = mx - edge, x0 = mx }; st._rz = g end   -- grab offset: a press alone moves nothing
          if not g.moved and math.abs(mx - g.x0) < 2 then return end
          g.moved = true
          -- never wider than what leaves the other columns their minimum
          local room = bar_w - 16 - (left - x - 8) - (#cols - i) * (minw + 8)
          colw[i] = math.max(minw, math.min(math.floor(mx - g.dx - left), room))
        end,
        release = function() st._rz = nil end })
    end
  end
  ui:pop_clip()
  ox.list(ui, x, y + header_h, w, h - header_h, rows, st, {
    row_h = rh, on_activate = o.on_activate, double_click = o.double_click, smooth = o.smooth, redraw = o.redraw, sections = false,
    step = o.step, multi = o.multi,
    draw_row = function(ui, row, rx, ry, rw, rhh, selected, hovered, _, cursor)
      if selected or hovered then ui:rect(rx, ry, rw, rhh, selected and ox.theme.pressed or ox.theme.hover) end
      if o.multi and cursor and not selected then ui:rrect(rx, ry, rw, rhh, 2, ox.theme.accent, 1) end   -- keyboard cursor outside the selection
      for i, c in ipairs(cols) do
        local s = value(c, row)
        ox.textc(ui, text_x(ui, c, i, s, x + pos[i]), ry, rhh, s, { color = o.color or ox.theme.fg, maxw = size[i] })
      end
    end,
  })
end
-- ox.table_key(st, rows, name, {columns = n | cols, on_sort = fn(col), on_activate, page}) -> handled
-- Keyboard for a focused table: Up / Down / Page / Home / End / Return as in ox.list_key; Left / Right pick a
-- header column (st.col, shown by the caller if it wants), Space (or "s") sorts by it through on_sort(col).
function ox.table_key(st, rows, name, o, mods)
  o = o or {}
  if o.multi and mods and mods.ctrl and not mods.alt and not mods.super then   -- Ctrl+A / Ctrl+Space only
    return ox.list_key(st, rows, name, { multi = true, sections = false, page = o.page }, mods)
  end
  if mods and (mods.ctrl or mods.alt or mods.super) then return false end   -- leave shortcuts alone
  local ncols = type(o.columns) == "table" and #o.columns or (o.columns or 1)
  if st.col then st.col = math.max(1, math.min(math.max(ncols, 1), st.col)) end
  if name == "Left" or name == "Right" then
    if ncols < 1 then return false end
    st.col = math.max(1, math.min(ncols, (st.col or 1) + (name == "Right" and 1 or -1)))
    return true
  elseif (name == "space" or name == "s") and o.on_sort then
    if ncols < 1 then return false end
    o.on_sort(st.col or 1)
    return true
  end
  return ox.list_key(st, rows, name, { on_activate = o.on_activate, page = o.page, sections = false, multi = o.multi }, mods)
end

function ox.table_sorted(rows, key, desc)
  local get = type(key) == "function" and key or function(r) return r[key] end
  local RANK = { number = 1, string = 2, boolean = 3 }
  local idx = {}
  for i, r in ipairs(rows) do
    local k = get(r)
    local nan = k ~= k
    idx[i] = { r = r, i = i, k = k, rank = nan and 9 or RANK[type(k)] or 4 }   -- NaN and other types last
  end
  table.sort(idx, function(a, b)
    if a.rank ~= b.rank then return a.rank < b.rank end   -- different types never interleave (desc keeps this order)
    local ka, kb = a.k, b.k
    if a.rank == 3 then ka, kb = ka and 1 or 0, kb and 1 or 0
    elseif a.rank >= 4 then ka, kb = tostring(ka), tostring(kb) end
    if ka == kb then return a.i < b.i end                 -- stable
    if desc then return ka > kb end
    return ka < kb
  end)
  local out = {}
  for i, e in ipairs(idx) do out[i] = e.r end
  return out
end

-- ── tooltip ─────────────────────────────────────────────────────────────────
-- ox.tooltip(ui, x, y, w, h, text, {parent = panel, delay = 500, size, color, bg, border})
-- Shows `text` after the pointer rests on the box for `delay` ms. With
-- `parent` (the panel being drawn) it is a non-grabbing popup under the box,
-- so a bar's tooltip can extend below the bar; without it the tooltip is
-- drawn inside the panel near the pointer (call it after drawing the rest).
local tip = { key = nil, since = 0, text = nil, popups = {} }
local function tip_size(ui, text, size)
  local w, h = 0, 0
  for line in (text .. "\n"):gmatch("(.-)\n") do
    local lw, lh = ui:measure(line, { size = size })
    w, h = math.max(w, lw), h + lh
  end
  return math.ceil(w) + 16, math.ceil(h) + 10
end
local function tip_draw(ui, text, o, x, y, w, h)
  ui:rrect(x, y, w, h, 4, o.bg or ox.theme.bg)
  ui:rrect(x, y, w, h, 4, o.border or ox.theme.pressed, 1)
  local ly = y + 5
  for line in (text .. "\n"):gmatch("(.-)\n") do
    ui:text(x + 8, ly, line, { size = o.size, color = o.color or ox.theme.fg })
    local _, lh = ui:measure(line, { size = o.size })
    ly = ly + lh
  end
end
function ox.tooltip(ui, x, y, w, h, text, o)
  o = o or {}
  local delay = o.delay or 500
  local key = tostring(o.parent or "") .. "|" .. x .. "," .. y .. "," .. w .. "," .. h .. "|" .. text
  local hovered = ui:hover(x, y, w, h)
  local pop = o.parent and tip.popups[o.parent]
  if not hovered then
    if tip.key == key then
      tip.key = nil
      if pop and pop.visible then pop:hide() end
    end
    return false
  end
  if tip.key ~= key then
    tip.key, tip.since = key, ox.now()
    if pop and pop.visible then pop:hide() end
    ox.timer(delay + 10, function() end)   -- redraw once the delay is over
    return false
  end
  if (ox.now() - tip.since) * 1000 < delay then return false end
  local tw, th = tip_size(ui, text, o.size)
  if o.parent then
    tip.text, tip.o = text, o
    if not pop then
      pop = ox.popup{ parent = o.parent, grab = false, visible = false, width = tw, height = th,
        rect = { x = x, y = y, w = w, h = h }, anchor = "bottom", gravity = "bottom", offset = { 0, 4 },
        draw = function(pui)
          if tip.text then tip_draw(pui, tip.text, tip.o, 0, 0, pui.w, pui.h) end
        end }
      tip.popups[o.parent] = pop
    end
    if not pop.visible then
      pop:set{ rect = { x = x, y = y, w = w, h = h }, width = tw, height = th }
      pop:show()
    end
  else
    local px, py = ui:pointer()
    px, py = px or x, (py or y) + 18
    px = math.max(0, math.min(px, ui.w - tw))
    if py + th > ui.h then py = math.max(0, (py - 18) - th - 4) end
    tip_draw(ui, text, o, px, py, tw, th)
  end
  return true
end

-- ── menu ────────────────────────────────────────────────────────────────────
-- local m = ox.menu{ parent = panel, items = {...} or fn() -> {...},
--   anchor = "bottom left", gravity = "bottom right", offset = {0, 4},
--   width = 160 (minimum; grows to fit), row_h = 26, bg, fg, dim, hover, accent, on_close }
-- items: "-" (separator) | { label, on_click = fn(), checked = bool, radio = true (dot instead of a tick), icon = "name-or-path", disabled = bool,
--                            shortcut = "Ctrl+Q", items = submenu (table or fn) }
-- m:open({x, y, w, h})   -- rect in parent coordinates (e.g. the button)
-- m:toggle(rect), m:close(), m.visible
-- Keyboard: Up/Down, Return/space, Right opens a submenu, Left/Escape closes;
-- typing a letter jumps to the next item starting with it.
-- Submenus open on hover and close after the pointer rests on another item.
local menu_pad, menu_sep = 4, 9
-- "&File" -> display "File", mnemonic "f", text before it "", the char "F"; "&&" is a literal ampersand
local function parse_mnemonic(label)
  label = label or ""
  local buf, mn, pre, ch, i, n = "", nil, nil, nil, 1, #label
  while i <= n do
    local c = label:sub(i, i)
    if c == "&" and label:sub(i + 1, i + 1) == "&" then buf = buf .. "&"; i = i + 2
    elseif c == "&" and i < n and not mn then
      ch = label:match("^[%z\1-\127\194-\253][\128-\191]*", i + 1) or label:sub(i + 1, i + 1)
      pre = buf
      buf = buf .. ch
      mn = ch:lower()
      i = i + 1 + #ch
    elseif c == "&" then i = i + 1   -- a stray or second & is dropped
    else buf = buf .. c; i = i + 1 end
  end
  return buf, mn, pre, ch
end
ox.parse_mnemonic = parse_mnemonic

function ox.menu(o)
  local M = { o = o, sel = nil, subs = {}, items = {}, w = o.width or 160 }
  M.root = o._root or M
  local rh = o.row_h or 26
  local function col(k, d) return o[k] or (M.root.o[k]) or d end
  local function height(items)
    local h = 2 * menu_pad
    for _, it in ipairs(items) do h = h + (it == "-" and menu_sep or rh) end
    return h
  end
  local function usable(it) return it ~= "-" and type(it) == "table" and not it.disabled end
  local function row_y(i)
    local y = menu_pad
    for j = 1, i - 1 do y = y + (M.items[j] == "-" and menu_sep or rh) end
    return y
  end
  local function close_subs(except)
    for i, s in pairs(M.subs) do if i ~= except and s.visible then s:close() end end
  end
  local function open_sub(i)
    local it = M.items[i]
    close_subs(i)
    local s = M.subs[i]
    if not s then
      s = ox.menu{ parent = M.p, items = it.items, anchor = "right", gravity = "bottom right",
                   offset = { 0, -menu_pad }, width = o.width, row_h = o.row_h, _root = M.root }
      M.subs[i] = s
    else
      s.o.items = it.items
    end
    if not s.visible then s:open({ x = menu_pad, y = row_y(i), w = M.w - 2 * menu_pad, h = rh }) end
    M.open_sub_i = i
    return s
  end
  local function activate(i)
    local it = M.items[i]
    if not usable(it) then return end
    if it.items then open_sub(i); return end
    M.root:close()
    if it.on_click then it.on_click(it) end
  end
  local function enter()   -- Return / space on the selected item (opens a submenu with its first item selected)
    if not M.sel then return end
    activate(M.sel)
    local s = M.subs[M.sel]
    if s and s.visible and not s.sel then s.sel = nil; s:_move(1) end
  end
  -- Alt+letter, or a plain letter that is some item's mnemonic: one match activates, several cycle the selection
  local function mnemonic(c)
    local hits = {}
    for i, it in ipairs(M.items) do
      if usable(it) then
        local _, mn = parse_mnemonic(it.label)
        if mn == c then hits[#hits + 1] = i end
      end
    end
    if #hits == 0 then return false end
    if #hits == 1 then M.sel = hits[1]; enter(); return true end
    local nxt = hits[1]
    for _, i in ipairs(hits) do if i > (M.sel or 0) then nxt = i; break end end
    M.sel = nxt
    return true
  end
  local function move(d)
    local n = #M.items
    if n == 0 then return end
    local i = M.sel or (d > 0 and 0 or n + 1)
    for _ = 1, n do
      i = i + d
      if i < 1 then i = n elseif i > n then i = 1 end
      if usable(M.items[i]) then M.sel = i; return end
    end
  end
  M.p = ox.popup{
    parent = o.parent, visible = false, width = M.w, height = height({}),
    rect = { x = 0, y = 0, w = 1, h = 1 },
    anchor = o.anchor or "bottom left", gravity = o.gravity or "bottom right", offset = o.offset or { 0, 4 },
    close = function()
      close_subs()
      M.sel, M.open_sub_i = nil, nil
      if M.root == M and o.on_close then o.on_close() end
    end,
    key = function(name, text, mods)
      mods = mods or {}
      local letter = (#name == 1 and name or (text and text ~= "" and #text <= 4 and text)) or nil
      if letter and mods.alt and not mods.ctrl and not mods.super and mnemonic(letter:lower()) then return end
      if letter and not (mods.alt or mods.ctrl or mods.super) and text and text:match("^%S+$") and mnemonic(letter:lower()) then return end
      if text and text ~= "" and #text <= 4 and not (mods and (mods.ctrl or mods.alt or mods.super)) and text:match("^%S+$") and not name:match("^[A-Z][a-z]") and name ~= "Return" and name ~= "Escape" then
        -- type-ahead: jump to the next usable item whose label starts with the letter
        local n, c = #M.items, text:lower()
        for k = 1, n do
          local i = ((M.sel or 0) + k - 1) % n + 1
          local it = M.items[i]
          if usable(it) and (parse_mnemonic(it.label)):lower():sub(1, #c) == c then M.sel = i; break end
        end
        return
      end
      if name == "Down" then move(1)
      elseif name == "Up" then move(-1)
      elseif name == "Home" then M.sel = nil; move(1)
      elseif name == "End" then M.sel = nil; move(-1)
      elseif name == "Return" or name == "KP_Enter" or name == "space" then
        enter()
      elseif name == "Right" then
        if M.sel and usable(M.items[M.sel]) and M.items[M.sel].items then
          local s = open_sub(M.sel); s.sel = nil; s:_move(1)
        end
      elseif name == "Left" then
        if M.root ~= M then M:close() end
      elseif name == "Escape" then
        M:close()
      end
    end,
    draw = function(ui)
      local items = M.items
      local check = false
      for _, it in ipairs(items) do if type(it) == "table" and (it.checked ~= nil or it.icon) then check = true end end
      local gutter = check and 20 or 0
      -- grow to fit the widest row
      local need = M.w
      for _, it in ipairs(items) do
        if it ~= "-" then
          local w = 2 * menu_pad + 16 + gutter + ui:measure((parse_mnemonic(it.label)))
          if it.shortcut then w = w + 24 + ui:measure(it.shortcut) end
          if it.items then w = w + 18 end
          need = math.max(need, math.ceil(w))
        end
      end
      if need > M.w then M.w = need; M.p:set{ width = need } end
      ui:rrect(0, 0, ui.w, ui.h, 6, col("bg", ox.theme.bg))
      ui:rrect(0, 0, ui.w, ui.h, 6, col("hover", ox.theme.hover), 1)
      local y, hovered = menu_pad, nil
      local px, py = ui:pointer()
      local moved = px ~= M.px or py ~= M.py
      M.px, M.py = px, py
      for i, it in ipairs(items) do
        if it == "-" then
          ui:rect(menu_pad + 6, y + 4, ui.w - 2 * menu_pad - 12, 1, col("hover", ox.theme.hover))
          y = y + menu_sep
        else
          local x, w = menu_pad, ui.w - 2 * menu_pad
          if ui:hover(x, y, w, rh) then
            hovered = i
            -- follow the pointer only when it moved (keyboard selection wins otherwise)
            if usable(it) and moved then M.sel = i end
          end
          local on = (M.sel == i or M.open_sub_i == i) and usable(it)
          if on then ui:rrect(x, y, w, rh, 4, col("hover", ox.theme.hover)) end
          local fg = it.disabled and col("dim", "#808080") or col("fg", ox.theme.fg)
          local drew_icon = it.icon and ui.image and ui:image(x + 4, y + math.floor((rh - 16) / 2), 16, 16, it.icon)
          if it.checked then
            -- the check takes the gutter unless an icon is there; then it goes to the right edge
            local cx = drew_icon and (x + w - 14 - (it.items and 18 or 0)) or (x + 6)
            ox.textc(ui, cx, y, rh, it.radio and "●" or "✓", { color = col("accent", ox.theme.accent) })   -- radio items: a dot
          end
          local shown, _, pre, mch = parse_mnemonic(it.label)
          ox.textc(ui, x + 8 + gutter, y, rh, shown, { color = fg })
          if mch and not it.disabled then   -- the mnemonic letter is underlined
            local ux = x + 8 + gutter + ui:measure(pre)
            ui:rect(ux, y + rh - 6, math.max(1, math.floor(ui:measure(mch))), 1, fg)
          end
          if it.shortcut then
            local sw = ui:measure(it.shortcut)
            ox.textc(ui, x + w - 8 - sw - (it.items and 18 or 0), y, rh, it.shortcut, { color = col("dim", "#808080") })
          end
          if it.items then ox.textc(ui, x + w - 16, y, rh, "▸", { color = fg }) end
          ui:area(x, y, w, rh, { click = function() activate(i) end })
          y = y + rh
        end
      end
      -- submenus: open on hover; close after resting on another item for 250 ms
      if hovered and usable(items[hovered]) and items[hovered].items and M.open_sub_i ~= hovered then
        open_sub(hovered)
        M.leave_t = nil
      elseif M.open_sub_i and hovered and hovered ~= M.open_sub_i then
        if not M.leave_t then
          M.leave_t = ox.now()
          ox.timer(260, function() end)
        elseif ox.now() - M.leave_t >= 0.25 then
          local s = M.subs[M.open_sub_i]
          if s then s:close() end
          M.open_sub_i, M.leave_t = nil, nil
        end
      else
        M.leave_t = nil
      end
    end,
  }
  function M:_move(d) move(d) end
  function M:open(rect)
    local items = o.items
    if type(items) == "function" then items = items() end
    M.items = items or {}
    M.sel, M.open_sub_i, M.leave_t = nil, nil, nil
    M.p:set{ rect = rect or { x = 0, y = 0, w = 1, h = 1 }, width = M.w, height = height(M.items) }
    M.p:show()
  end
  function M:close()
    close_subs()
    if M.p.visible then M.p:hide() end
    M.sel, M.open_sub_i = nil, nil
    if M.root == M and o.on_close then o.on_close() end
  end
  function M:toggle(rect) if M.p.visible then M:close() else M:open(rect) end end
  return setmetatable(M, { __index = function(t, k) if k == "visible" then return t.p.visible end end })
end
