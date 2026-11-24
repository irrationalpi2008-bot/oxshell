-- Notification daemon. Popups render as log lines:
--   [14:32:07] discord » new message
local T = require("theme")

local N = { popups = {} }
local timers = {}

local ok, who = pcall(ox.services.notifications)
N.bus = ok and who or nil
if not ok then io.stderr:write("termshell: notifications disabled: " .. tostring(who) .. "\n") end

local panel

local function strip(s)
  s = (s or ""):gsub("<[^>]*>", "")
  return (s:gsub("&lt;", "<"):gsub("&gt;", ">"):gsub("&quot;", '"'):gsub("&apos;", "'"):gsub("&amp;", "&"))
end

local function remove(id, reason)
  for i, n in ipairs(N.popups) do
    if n.id == id then
      table.remove(N.popups, i)
      if timers[id] then ox.cancel(timers[id]); timers[id] = nil end
      if reason then ox.services.notification_closed(id, reason) end
      break
    end
  end
  if #N.popups == 0 then panel:hide() end
end

function N.dismiss(id) remove(id, 2) end

local function arm(n)
  if timers[n.id] then ox.cancel(timers[n.id]) end
  timers[n.id] = nil
  if n.urgency ~= 2 then
    local ms = (n.timeout and n.timeout > 0) and n.timeout or 6000
    timers[n.id] = ox.timer(ms, function() timers[n.id] = nil; remove(n.id, 1) end)
  end
end

ox.on("notification", function(n)
  n.stamp = os.date("%H:%M:%S")
  n.body = strip(n.body)
  n.summary = strip(n.summary)
  local replaced = false
  for i, p in ipairs(N.popups) do
    if p.id == n.id then N.popups[i] = n; replaced = true; break end
  end
  if not replaced then
    table.insert(N.popups, 1, n)
    while #N.popups > 6 do
      local old = table.remove(N.popups)
      if timers[old.id] then ox.cancel(timers[old.id]); timers[old.id] = nil end
    end
  end
  arm(n)
  panel:show()
end)

ox.on("notification-close", function(e) remove(e.id, nil) end)

local W = 400

local function draw(ui)
  local c, fs = T.c, T.size
  local y = 0
  local inner_w = W - 12 - 8
  for _, n in ipairs(N.popups) do
    local critical = n.urgency == 2
    local head = string.format("[%s] %s » %s", n.stamp, (n.app ~= "" and n.app or "notify"):lower(), n.summary)
    local ho = { color = c.fg, maxw = inner_w }
    local _, hh = ui:measure(head, ho)
    local bo = { size = fs - 1, color = c.dim, wrap = inner_w }
    local bh = 0
    local _, line_h = ui:measure("M", { size = fs - 1 })
    if n.body ~= "" then
      local _, h = ui:measure(n.body, bo)
      bh = math.min(h, line_h * 4)
    end
    local ah = (#(n.actions or {}) > 0) and (line_h + 3) or 0
    local ch = 8 + hh + (bh > 0 and (3 + bh) or 0) + (ah > 0 and (3 + ah) or 0) + 8

    ui:rect(0, y, W, ch, critical and c.urgent or c.faint)
    ui:rect(1, y + 1, W - 2, ch - 2, c.bg)
    ui:rect(0, y, 3, ch, critical and c.urgent or c.accent)
    ui:area(0, y, W, ch, { click = function() N.dismiss(n.id) end })

    local ty = y + 8
    ui:text(12, ty, head, ho)
    ty = ty + hh + 3
    if bh > 0 then
      ui:clip(12, ty, inner_w, bh)
      ui:text(12, ty, n.body, bo)
      ui:clip()
      ty = ty + bh + 3
    end
    if ah > 0 then
      local items = {}
      for _, a in ipairs(n.actions) do
        items[#items + 1] = { text = "[" .. a.text .. "]", color = c.accent, size = fs - 1, hover_color = c.accent2,
          on = { click = function()
            ox.services.notification_action(n.id, a.key)
            N.dismiss(n.id)
          end } }
      end
      ox.hbox(ui, items, { x = 12, y = ty, h = line_h, spacing = 10 })
    end
    y = y + ch + 6
  end
  local need = math.max(1, y - 6)
  if need ~= ui.h then panel:set{ height = need } end
end

local function anchor()
  return T.store.barBottom and "bottom right" or "top right"
end

panel = ox.panel{
  namespace = "termshell-notifications", layer = "overlay", anchor = anchor(),
  width = W, height = 1, margin = { top = 8, right = 8, bottom = 8 }, visible = false, draw = draw,
}
ox.on("bar-layout", function() panel:set{ anchor = anchor() } end)

return N
