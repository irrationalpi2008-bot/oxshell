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
