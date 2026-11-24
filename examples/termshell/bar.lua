-- tmux-style status line, one per output.
local T = require("theme")
local S = require("sys")
local N = require("niri")
local O = require("osd")
local menu = require("menu")
local ok_media, media = pcall(require, "media")
local ok_tray, tray = pcall(require, "tray")
if not ok_media then media = nil end
if not ok_tray then tray = nil end

local function sep() return { text = "│", color = T.c.faint } end

local function seg(label, value, level, tone, on)
  local g = { { text = label, color = T.c.dim } }
  if level then g[#g + 1] = { text = ox.gauge(level, 4), color = tone } end
  g[#g + 1] = { text = value, color = tone }
  return { group = g, spacing = 5, on = on }
end

local function left_items(ui)
  local c = T.c
  local items = {
    { text = "λ", bold = true, size = T.size + 2, color = c.bg, bg = c.accent, hover_bg = c.accent2, pad = 9,
      on = { click = function() menu.toggle("launcher") end } },
    { group = { { text = S.user, color = c.accent, bold = true }, { text = "@" .. S.host, color = c.dim } } },
    sep(),
  }
  local ws = {}
  for _, w in ipairs(N.on_output(ui.output)) do
    local name = w.name or tostring(w.idx)
    local col
    if w.is_urgent then col = c.urgent
    elseif w.is_active then col = w.is_focused and c.accent or c.accent2
    elseif w.active_window_id ~= nil then col = c.fg
    else col = c.dim end
    ws[#ws + 1] = { text = w.is_active and ("[" .. name .. "]") or (" " .. name .. " "), bold = w.is_active, color = col,
                    on = { click = function() N.focus_workspace(w.idx) end } }
  end
  items[#items + 1] = { group = ws, spacing = 2 }
  return items
end

-- Right side as groups of segments with priorities; when the bar is too
-- narrow the lowest priorities are dropped first (separators follow groups).
local function right_groups()
  local c = T.c
  local groups = {}
  local p = media and media.playing()
  if p then
    local t = {}
    if p.title and p.title ~= "" then t[#t + 1] = p.title end
    if p.artist and p.artist ~= "" then t[#t + 1] = p.artist end
    groups[#groups + 1] = { { prio = 2, item = { text = "♪ " .. table.concat(t, " — "), color = c.accent2, maxw = 240,
                                                 on = { click = function() media.toggle(p) end } } } }
  end
  groups[#groups + 1] = {
    { prio = 9, item = seg("cpu", ox.pad(S.cpu, 2) .. "%", S.cpu, S.cpu > 85 and c.urgent or c.fg) },
    { prio = 8, item = seg("mem", string.format("%.1fG", S.mem_gb), S.mem, S.mem > 85 and c.warn or c.fg) },
  }
  local g = {
    { prio = 7, item = seg("vol", S.muted and "mute" or (S.volume .. "%"), nil, S.muted and c.dim or c.fg, {
      click = function() O.audio("mute") end,
      wheel = function(d) O.audio(d == "up" and "up" or "down") end,
    }) },
  }
  if S.brightness >= 0 then
    g[#g + 1] = { prio = 3, item = seg("bri", S.brightness .. "%", nil, c.fg, {
      wheel = function(d) O.brightness(d == "up" and "up" or "down") end,
    }) }
  end
  if S.battery >= 0 then
    local st = S.bat_status
    local tone = st == "Charging" and c.accent2 or S.battery <= 10 and c.urgent or S.battery <= 20 and c.warn or c.fg
    g[#g + 1] = { prio = 6, item = seg("bat", S.battery .. "%" .. (st == "Charging" and "+" or st == "Full" and "=" or ""), S.battery, tone) }
  end
  local nl = S.net_type == "wifi" and "wlan" or S.net_type == "ethernet" and "eth" or "net"
  g[#g + 1] = { prio = 4, item = seg(nl, S.net ~= "" and S.net or "down", nil, S.net ~= "" and c.fg or c.urgent) }
  groups[#groups + 1] = g
  local titems = tray and tray.items() or {}
  if #titems > 0 then
    local icons = {}
    for _, it in ipairs(titems) do
      icons[#icons + 1] = { image = it.icon, size = 14, on = {
        click = function(b) if b == "right" then tray.menu(it) else tray.activate(it) end end,
      } }
    end
    groups[#groups + 1] = { { prio = 1, item = { group = icons, spacing = 6 } } }
  end
  groups[#groups + 1] = {
    { prio = 5, item = { text = os.date("%a %d %b"), color = c.dim } },
    { prio = 10, item = { text = os.date("%H:%M:%S"), color = c.accent, bold = true } },
  }
  return groups
end

local function flatten(groups, min_prio)
  local out = {}
  for _, g in ipairs(groups) do
    local any = false
    for _, e in ipairs(g) do
      if e.prio >= min_prio then
        if not any and #out > 0 then out[#out + 1] = sep() end
        any = true
        out[#out + 1] = e.item
      end
    end
  end
  return out
end

local function draw(ui)
  local c = T.c
  ui:rect(0, 0, ui.w, ui.h, c.bg)
  ui:rect(0, T.store.barBottom and 0 or ui.h - 1, ui.w, 1, c.faint)

  local L = left_items(ui)
  local groups = right_groups()
  local lo = { x = 0, h = ui.h, spacing = 8, color = c.fg }
  local ro = { x = ui.w - 10, align = "right", h = ui.h, spacing = 9, color = c.fg }
  local lw = ox.hbox_width(ui, L, lo)
  local R
  for min_prio = 0, 11 do
    R = flatten(groups, min_prio)
    if lw + ox.hbox_width(ui, R, ro) + 30 <= ui.w then break end
    if min_prio == 4 and L[2] then table.remove(L, 2); table.remove(L, 2); lw = ox.hbox_width(ui, L, lo) end
  end
  local _
  _, lw = ox.hbox(ui, L, lo)
  local _, rw = ox.hbox(ui, R, ro)

  -- centre: focused window as a prompt line
  local maxw = math.max(0, ui.w - 2 * math.max(lw, rw + 10) - 40)
  local app = N.app_id()
  local pfx = app ~= "" and (app:match("([^.]+)$"):lower() .. " ❯ ") or "~ ❯ "
  local pw = ui:measure(pfx)
  if maxw > pw + 20 then
    local tw = ui:measure(N.title(), { maxw = math.max(0, maxw - pw - 10) })
    local total = math.min(pw + tw + 10, maxw)
    local x = math.floor((ui.w - total) / 2)
    ox.textc(ui, x, 0, ui.h, pfx, { color = c.accent2 })
    local w2 = ox.textc(ui, x + pw, 0, ui.h, N.title(), { color = c.fg, maxw = math.max(0, total - pw - 10) })
    if T.blink then ui:rect(x + pw + w2 + 1, math.floor((ui.h - T.size - 2) / 2), 7, T.size + 2, c.accent) end
    ui:area(x, 0, total, ui.h, { click = function() N.action("toggle-overview") end })
  end
end

local function opts()
  return { anchor = T.store.barBottom and "bottom left right" or "top left right" }
end

local bar = ox.panel{
  namespace = "termshell-bar", screen = "all", layer = "top", height = T.bar_height, width = 0,
  exclusive = true, anchor = opts().anchor, draw = draw,
}

ox.on("bar-layout", function()
  if T.bar_hidden then bar:hide() else bar:set(opts()); bar:show() end
end)

return bar
