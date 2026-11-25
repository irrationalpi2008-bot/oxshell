-- minimal — a compact, generic oxshell config (niri, Hyprland, or any
-- compositor with ext-workspace + wlr-foreign-toplevel: sway, labwc, …).
-- Bar with workspaces, window title, battery, tray and clock; a launcher;
-- notification popups. Everything in one file; ~150 lines.
--   oxshell -p examples/minimal
--   oxshell -p examples/minimal msg launcher toggle
local C = { bg = "#16161e", fg = "#c0caf5", dim = "#565f89", accent = "#7aa2f7", warn = "#e0af68", bad = "#f7768e" }
ox.font("sans", 13)

-- ── compositor ──────────────────────────────────────────────────────────────
local wm
if (ox.env("NIRI_SOCKET") or "") ~= "" then
  local n = require("ox.niri")
  wm = { ws = function(out)
           local t = {}
           for _, w in ipairs(n.on_output(out)) do
             t[#t + 1] = { label = w.name or tostring(w.idx), active = w.is_active, busy = w.active_window_id ~= nil,
                           go = function() n.focus_workspace(w.idx) end }
           end
           return t
         end,
         title = n.title }
elseif (ox.env("HYPRLAND_INSTANCE_SIGNATURE") or "") ~= "" then
  local h = require("ox.hyprland")
  wm = { ws = function(out)
           local t = {}
           for _, w in ipairs(h.on_monitor(out)) do
             t[#t + 1] = { label = w.name, active = w.id == h.active_ws, busy = (w.windows or 0) > 0,
                           go = function() h.focus_workspace(w.id) end }
           end
           return t
         end,
         title = h.title }
else
  -- generic Wayland protocols
  local spaces, wins = ox.workspaces(), ox.toplevels()
  ox.on("workspaces", function(l) spaces = l end)
  ox.on("toplevels", function(l) wins = l end)
  wm = { ws = function(out)
           local t = {}
           for _, w in ipairs(spaces) do
             local here = #w.outputs == 0
             for _, o in ipairs(w.outputs) do if o == out then here = true end end
             if here and not w.hidden then
               t[#t + 1] = { label = w.name ~= "" and w.name or tostring(#t + 1), active = w.active, busy = false,
                             go = function() ox.workspace(w.id, "activate") end }
             end
           end
           return t
         end,
         title = function()
           for _, w in ipairs(wins) do if w.activated then return w.title end end
           return ""
         end }
end

local bat = require("ox.upower")
pcall(ox.services.tray)
local tray = {}
ox.on("tray", function(l) tray = l end)

-- ── bar ─────────────────────────────────────────────────────────────────────
ox.panel{
  namespace = "minimal-bar", screen = "all", anchor = "top left right", height = 30, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, C.bg)
    local ws = {}
    for _, w in ipairs(wm.ws(ui.output)) do
      ws[#ws + 1] = { text = w.label, pad = 8, bold = w.active,
                      color = w.active and C.bg or (w.busy and C.fg or C.dim),
                      bg = w.active and C.accent or nil, hover_bg = not w.active and "#24283b" or nil,
                      on = { click = w.go } }
    end
    local _, lw = ox.hbox(ui, ws, { x = 6, h = ui.h, spacing = 2 })

    local right = {}
    for _, it in ipairs(tray) do
      if it.status ~= "Passive" then
        right[#right + 1] = { image = it.icon, size = 16, on = {
          click = function(b) ox.services.tray_activate(it.service, it.path, b == "right" and "ContextMenu" or "Activate") end } }
      end
    end
    if bat.present then
      local col = bat.percent <= 15 and C.bad or bat.percent <= 30 and C.warn or C.fg
      right[#right + 1] = { text = (bat.state == "charging" and "⚡" or "▮") .. " " .. bat.percent .. "%", color = col }
    end
    right[#right + 1] = { text = ox.time("%a %d  %H:%M"), bold = true }
    local _, rw = ox.hbox(ui, right, { x = ui.w - 12, align = "right", h = ui.h, spacing = 12, color = C.fg })

    local maxw = ui.w - 2 * math.max(lw, rw) - 60
    if maxw > 40 then
      local o = { color = C.dim, maxw = maxw }
      local tw = ui:measure(wm.title(), o)
      ox.textc(ui, (ui.w - tw) / 2, 0, ui.h, wm.title(), o)
    end
  end,
}
ox.every(1000, function() end) -- tick the clock

-- ── launcher ────────────────────────────────────────────────────────────────
local apps = require("ox.apps")
local L = { q = "", list = {}, hits = {}, sel = 1 }
local function filter()
  L.hits = {}
  local q = L.q:lower()
  for _, a in ipairs(L.list) do
    if q == "" or a.name:lower():find(q, 1, true) then L.hits[#L.hits + 1] = a end
  end
  L.sel = 1
end
local launcher
launcher = ox.panel{
  namespace = "minimal-launcher", layer = "overlay", anchor = "", width = 520, height = 380,
  keyboard = "exclusive", visible = false,
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 12, C.bg)
    ui:rrect(0.5, 0.5, ui.w - 1, ui.h - 1, 12, C.accent, 1)
    ui:text(18, 14, "› " .. L.q, { size = 16, color = C.fg })
    for i = 1, math.min(#L.hits, 10) do
      local a, y = L.hits[i], 50 + (i - 1) * 32
      if i == L.sel then ui:rrect(8, y, ui.w - 16, 30, 6, "#24283b") end
      ui:image(18, y + 6, 18, 18, a.icon or "application-x-executable")
      ox.textc(ui, 46, y, 30, a.name, { color = i == L.sel and C.accent or C.fg, maxw = ui.w - 70 })
      ui:area(8, y, ui.w - 16, 30, { click = function() launcher:hide(); apps.launch(a) end })
    end
  end,
  key = function(k, text, mods)
    if k == "Escape" then launcher:hide()
    elseif k == "Return" then local a = L.hits[L.sel]; launcher:hide(); if a then apps.launch(a) end
    elseif k == "Down" or k == "Tab" then L.sel = math.min(#L.hits, L.sel + 1)
    elseif k == "Up" then L.sel = math.max(1, L.sel - 1)
    elseif k == "BackSpace" then L.q = L.q:sub(1, (utf8.offset(L.q, -1) or 1) - 1); filter()
    elseif text and not mods.ctrl then L.q = L.q .. text; filter() end
  end,
}
ox.ipc("launcher", { toggle = function()
  if not launcher.visible then L.q = ""; L.list = apps.list(); filter() end
  launcher:toggle()
end })

-- ── notifications ───────────────────────────────────────────────────────────
pcall(ox.services.notifications)
local notes = {}
local popup
popup = ox.panel{
  namespace = "minimal-notify", layer = "overlay", anchor = "top right", width = 360, height = 1,
  margin = { top = 10, right = 10 }, visible = false,
  draw = function(ui)
    local y = 0
    for i, n in ipairs(notes) do
      local _, bh = ui:measure(n.body, { size = 12, wrap = 330 })
      local h = 44 + math.min(bh, 60)
      ui:rrect(0, y, ui.w, h, 10, C.bg)
      ui:text(14, y + 10, n.summary, { bold = true, color = C.fg, maxw = 330 })
      ui:clip(14, y + 32, 330, h - 40); ui:text(14, y + 32, n.body, { size = 12, color = C.dim, wrap = 330 }); ui:clip()
      ui:area(0, y, ui.w, h, { click = function() table.remove(notes, i); ox.services.notification_closed(n.id, 2) end })
      y = y + h + 8
    end
    if #notes == 0 then popup:hide() elseif y - 8 ~= ui.h then popup:set{ height = y - 8 } end
  end,
}
ox.on("notification", function(n)
  n.body = (n.body or ""):gsub("<[^>]*>", "")
  table.insert(notes, 1, n)
  popup:show()
  ox.timer(n.timeout > 0 and n.timeout or 5000, function()
    for i, x in ipairs(notes) do if x == n then table.remove(notes, i) end end
  end)
end)
