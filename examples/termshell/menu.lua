-- TermWindow + TermMenu: a full-screen dimmed overlay with a centred
-- "terminal window" holding a prompt and a fuzzy-filtered list.
--
-- menu.new{ name, title, glyph, prompt, items = {...} | function() -> items,
--           sort = true, close_on_accept = true, label_fraction = 0.5,
--           footer, empty_text, box_w = 700, box_h = 460,
--           on_accept = fn(item, query), on_highlight = fn(item), opened = fn(m), closed = fn(m),
--           source = fn() -> items (called on open) }
-- item = { label, hint?, hint_segs? = {{text,color}...}, header?, icon?, ...anything }
local T = require("theme")
local S = require("sys")

local M = {}
M.all = {}

local function score(h, q)
  local i = h:find(q, 1, true)
  if i == 1 then return 1000 - #h end
  if i then return 600 - i - #h * 0.1 end
  local from, s, last = 1, 0, -2
  for _, c in utf8.codes(q) do
    local ch = utf8.char(c)
    local f = h:find(ch, from, true)
    if not f then return -1e9 end
    s = s + (f == last + 1 and 5 or 1)
    last = f; from = f + #ch
  end
  return s
end

local Menu = {}
Menu.__index = Menu

function M.new(def)
  local m = setmetatable({
    query = "", sel = 1, items = {}, filtered = {}, top = 1, is_open = false,
    sort = true, close_on_accept = true, label_fraction = 0.5,
    footer = "↑↓ select · ⏎ accept · esc quit", empty_text = "-- no matches --",
    box_w = 700, box_h = 460, glyph = "", prompt = "run", title = "term",
  }, Menu)
  for k, v in pairs(def) do m[k] = v end
  m.panel = ox.panel{
    namespace = "termshell-panel", layer = "overlay", anchor = "top bottom left right",
    width = 0, height = 0, exclusive = -1, keyboard = "exclusive", visible = false,
    draw = function(ui) m:draw(ui) end,
    key = function(k, text, mods) m:key(k, text, mods or {}) end,
  }
  M.all[m.name] = m
  return m
end

function Menu:set_items(list)
  self.items = list or {}
  self:refilter()
end

function Menu:refilter()
  local q = ox.trim(self.query):lower()
  if q == "" then
    self.filtered = self.items
  else
    local out = {}
    for _, it in ipairs(self.items) do
      if not it.header then
        local s = math.max(score(tostring(it.label or ""):lower(), q),
                           score(tostring(it.hint or ""):lower(), q) - 300)
        if s > -1e8 then out[#out + 1] = { it = it, s = s } end
      end
    end
    if self.sort then table.sort(out, function(a, b) return a.s > b.s end) end
    for i, o in ipairs(out) do out[i] = o.it end
    self.filtered = out
  end
  self:select(self:selectable(1, 1))
end

function Menu:selectable(i, dir)
  local n = #self.filtered
  for k = 0, n - 1 do
    local j = ((i - 1 + dir * k) % n + n) % n + 1
    if not self.filtered[j].header then return j end
  end
  return 1
end

function Menu:select(i)
  local changed = i ~= self.sel
  self.sel = i
  if self.on_highlight and changed then self.on_highlight(self.filtered[i]) end
end

function Menu:move(d)
  local n = #self.filtered
  if n == 0 then return end
  local j
  if math.abs(d) == 1 then j = ((self.sel - 1 + d) % n + n) % n + 1
  else j = math.max(1, math.min(n, self.sel + d)) end
  self:select(self:selectable(j, d > 0 and 1 or -1))
end

function Menu:current() return self.filtered[self.sel] end

function Menu:accept()
  local item, q = self:current(), self.query
  if self.close_on_accept then self:close() end
  if self.on_accept then self.on_accept(item, q) end
end

function Menu:open()
  for _, o in pairs(M.all) do if o ~= self and o.is_open then o:close() end end
  self.query, self.sel, self.top = "", 1, 1
  self.is_open = true
  if type(self.source) == "function" then self:set_items(self.source()) else self:refilter() end
  if self.opened then self.opened(self) end
  self.panel:show()
end

function Menu:close()
  if not self.is_open then return end
  self.is_open = false
  self.panel:hide()
  if self.closed then self.closed(self) end
end

function Menu:toggle() if self.is_open then self:close() else self:open() end end

function Menu:key(k, text, mods)
  local ctrl = mods.ctrl
  if k == "Escape" then self:close()
  elseif k == "Down" or k == "Tab" or (ctrl and (k == "j" or k == "n")) then self:move(1)
  elseif k == "Up" or k == "ISO_Left_Tab" or (ctrl and (k == "k" or k == "p")) then self:move(-1)
  elseif k == "Next" or k == "Page_Down" then self:move(10)
  elseif k == "Prior" or k == "Page_Up" then self:move(-10)
  elseif k == "Return" or k == "KP_Enter" then self:accept()
  elseif k == "BackSpace" then
    if ctrl then self.query = self.query:gsub("%S*%s*$", "")
    elseif #self.query > 0 then self.query = self.query:sub(1, (utf8.offset(self.query, -1) or 1) - 1) end
    self:refilter()
  elseif ctrl and k == "u" then self.query = ""; self:refilter()
  elseif text and text ~= "" and not ctrl and not mods.alt then
    self.query = self.query .. text
    self:refilter()
  end
end

-- ── drawing ─────────────────────────────────────────────────────────────────
local function row_h(it) return it.header and 26 or 22 end

function Menu:draw(ui)
  local c, fs = T.c, T.size
  ui:rect(0, 0, ui.w, ui.h, "#00000080")
  ui:area(0, 0, ui.w, ui.h, { click = function() self:close() end })

  local bw, bh = math.min(self.box_w, ui.w - 40), math.min(self.box_h, ui.h - 40)
  local bx, by = math.floor((ui.w - bw) / 2), math.floor((ui.h - bh) / 2)
  ui:rect(bx, by, bw, bh, c.accent)
  ui:rect(bx + 1, by + 1, bw - 2, bh - 2, c.bg)
  ui:area(bx, by, bw, bh, { click = function() end }) -- swallow

  -- title bar
  ui:rect(bx + 1, by + 1, bw - 2, 24, c.faint)
  ox.textc(ui, bx + 11, by + 1, 24, string.format("%s  %s@%s: %s", self.glyph, S.user, S.host, self.title),
    { color = c.accent, bold = true, maxw = bw - 120 })
  local cw = ui:measure("[esc] ✕")
  local cx = bx + bw - 11 - cw
  local hov = ui:hover(cx, by + 1, cw, 24)
  ox.textc(ui, cx, by + 1, 24, "[esc] ✕", { color = hov and c.urgent or c.dim })
  ui:area(cx, by + 1, cw, 24, { click = function() self:close() end })

  -- body
  local x, y, w = bx + 13, by + 25 + 12, bw - 26
  local bottom = by + bh - 12
  local big = { size = fs + 2, bold = true, color = c.accent }
  local pw = ui:text(x, y, self.prompt .. " ❯ ", big)
  local qw = ui:text(x + pw, y, self.query, { size = fs + 2, color = c.fg, maxw = w - pw - 10 })
  local _, ph = ui:measure("M", { size = fs + 2 })
  if T.blink then ui:rect(x + pw + qw, y + 1, 8, ph - 2, c.accent) end
  y = y + ph + 8
  ui:rect(x, y, w, 1, c.faint)
  y = y + 7

  -- footer
  local _, fh = ui:measure("M", { size = fs - 1 })
  local fy = bottom - fh
  local n_sel, n_all = 0, 0
  for _, it in ipairs(self.filtered) do if not it.header then n_sel = n_sel + 1 end end
  for _, it in ipairs(self.items) do if not it.header then n_all = n_all + 1 end end
  ui:text(x, fy, string.format("-- %d/%d -- %s", n_sel, n_all, self.footer), { size = fs - 1, color = c.dim, maxw = w })

  -- list with scrolling that keeps the selection visible
  local ly, lh = y, fy - 6 - y
  local n = #self.filtered
  if n == 0 then
    local ew, eh = ui:measure(self.empty_text)
    ui:text(x + (w - ew) / 2, ly + (lh - eh) / 2, self.empty_text, { color = c.dim })
    return
  end
  if self.sel < self.top then self.top = self.sel end
  local function fits(from, to)
    local hsum = 0
    for i = from, to do hsum = hsum + row_h(self.filtered[i]) end
    return hsum <= lh
  end
  while self.top < self.sel and not fits(self.top, self.sel) do self.top = self.top + 1 end

  ui:clip(x, ly, w, lh)
  local ry = ly
  for i = self.top, n do
    local it = self.filtered[i]
    local h = row_h(it)
    if ry + h > ly + lh then break end
    local sel = i == self.sel
    if sel then ui:rect(x, ry, w, h, c.accent) end
    local lx = x + 6
    local label_w = (it.hint or it.hint_segs) and math.floor(w * self.label_fraction) or (w - 12)
    if it.icon then
      ui:image(lx + 14, ry + (h - 16) / 2, 16, 16, it.icon)
    end
    local prefix = it.header and "" or (sel and "❯ " or "  ")
    local text_x = lx + (it.icon and 20 or 0)
    ox.textc(ui, text_x, ry, h, prefix .. tostring(it.label or ""), {
      color = sel and c.bg or (it.header and c.accent2 or c.fg),
      bold = it.header or sel, maxw = label_w - (it.icon and 20 or 0),
    })
    local hx, hw = lx + label_w + 8, w - label_w - 20
    if it.hint_segs then
      ox.hbox(ui, it.hint_segs, { x = x + w - 6, align = "right", y = ry, h = h })
    elseif it.hint and it.hint ~= "" then
      local o = { color = sel and c.bg or c.dim, maxw = hw }
      local tw, th = ui:measure(it.hint, o)
      ui:text(x + w - 6 - tw, ry + math.floor((h - th) / 2), it.hint, o)
    end
    if not it.header then
      ui:area(x, ry, w, h, {
        click = function() self:select(i); self:accept() end,
        wheel = function(dir) self:move(dir == "down" and 1 or -1) end,
      })
    end
    ry = ry + h
  end
  ui:clip()
  ui:area(x, ly, w, lh, { wheel = function(dir) self:move(dir == "down" and 1 or -1) end })
end

function M.toggle(name)
  local m = M.all[name]
  if not m then return "no such panel: " .. tostring(name) end
  local was = m.is_open
  for _, o in pairs(M.all) do o:close() end
  if not was then m:open() end
end
function M.close_all() for _, o in pairs(M.all) do o:close() end end

return M
