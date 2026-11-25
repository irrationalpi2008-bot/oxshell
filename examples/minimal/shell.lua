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

-- tray menus (DBusMenu) open as a popup under the icon that was right-clicked
local bar, tmenu
local tm = { svc = nil, path = nil, rect = { x = 0, y = 0, w = 20, h = 30 }, items = {} }
local function tray_click(it, b, x)
  if b == "right" and it.menu and it.menu ~= "" then
    tm.svc, tm.path, tm.items = it.service, it.menu, {}
    tm.rect = { x = math.floor(x) - 10, y = 0, w = 20, h = 30 }
    ox.services.tray_menu(it.key, it.service, it.menu)
  else
    ox.services.tray_activate(it.service, it.path, b == "right" and "ContextMenu" or "Activate")
  end
end
ox.on("tray-menu", function(d)
  if d.menu ~= tm.path then return end
  tm.items = {}
  for _, e in ipairs(d.items or {}) do
    if e.separator then
      if #tm.items > 0 and not tm.items[#tm.items].sep then tm.items[#tm.items + 1] = { sep = true } end
    elseif e.label ~= "" then
      local mark = e.toggle == "checkmark" and (e.checked and "✓ " or "   ")
                or e.toggle == "radio" and (e.checked and "● " or "○ ") or ""
      tm.items[#tm.items + 1] = { label = string.rep("   ", e.depth or 0) .. mark .. e.label:gsub("_", ""),
                                  id = e.id, enabled = e.enabled and not e.submenu }
    end
  end
  if #tm.items > 0 and tm.items[#tm.items].sep then tm.items[#tm.items] = nil end
  local h = 8
  for _, e in ipairs(tm.items) do h = h + (e.sep and 9 or 26) end
  tmenu:set{ rect = tm.rect, height = math.max(34, h) }
  tmenu:show()
end)

-- ── bar ─────────────────────────────────────────────────────────────────────
bar = ox.panel{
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
        right[#right + 1] = { image = it.icon, size = 16, tooltip = it.title ~= "" and it.title or nil, on = {
          click = function(b, x) tray_click(it, b, x) end } }
      end
    end
    if bat.present then
      local col = bat.percent <= 15 and C.bad or bat.percent <= 30 and C.warn or C.fg
      right[#right + 1] = { text = (bat.state == "charging" and "⚡" or "▮") .. " " .. bat.percent .. "%", color = col }
    end
    right[#right + 1] = { text = ox.time("%a %d  %H:%M"), bold = true, tooltip = ox.time("%A %d %B %Y\nweek %V, day %j"),
                          on = { click = function(_, x) cal_open(x) end } }
    right[#right + 1] = { text = "⏻", color = C.dim, hover_color = C.bad, pad = 4,
                          on = { click = function(_, x) power_open(x) end } }
    local _, rw = ox.hbox(ui, right, { x = ui.w - 12, align = "right", h = ui.h, spacing = 12, color = C.fg,
                                       tooltip_parent = bar })

    local maxw = ui.w - 2 * math.max(lw, rw) - 60
    if maxw > 40 then
      local o = { color = C.dim, maxw = maxw }
      local tw = ui:measure(wm.title(), o)
      ox.textc(ui, (ui.w - tw) / 2, 0, ui.h, wm.title(), o)
    end
  end,
}

-- calendar popup under the clock (click the clock)
local cal = {}
local cmenu
function cal_open(x)
  if cmenu.visible then cmenu:hide(); return end
  cal = {}   -- back to the current month
  cmenu:set{ rect = { x = math.floor(x) - 10, y = 0, w = 20, h = 30 } }
  cmenu:show()
end
cmenu = ox.popup{
  parent = bar, rect = { x = 0, y = 0, w = 20, h = 30 }, anchor = "bottom", gravity = "bottom left",
  offset = { 0, 2 }, width = 252, height = 232,
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 6, "#1f2335")
    ui:rrect(0, 0, ui.w, ui.h, 6, "#3b4261", 1)
    ox.calendar(ui, 8, 8, ui.w - 16, ui.h - 16, cal, { accent = C.accent })
  end,
}

-- power menu: logind via ox.session; destructive actions need a second click
local session = require("ox.session")
local power_items = {
  { "Lock", session.lock },
  { "Log out", session.logout, true },
  { "Suspend", session.suspend },
  { "Reboot", session.reboot, true },
  { "Power off", session.poweroff, true },
}
local armed  -- label waiting for its confirming click
local pmenu
function power_open(x)
  armed = nil
  pmenu:set{ rect = { x = math.floor(x) - 10, y = 0, w = 20, h = 30 } }
  pmenu:show()
end
pmenu = ox.popup{
  parent = bar, rect = { x = 0, y = 0, w = 20, h = 30 }, anchor = "bottom", gravity = "bottom left",
  offset = { 0, 2 }, width = 180, height = #power_items * 28 + 8,
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 6, "#1f2335")
    ui:rrect(0, 0, ui.w, ui.h, 6, "#3b4261", 1)
    for i, it in ipairs(power_items) do
      local label, act, confirm = it[1], it[2], it[3]
      local y = 4 + (i - 1) * 28
      local is_armed = armed == label
      ox.button(ui, 4, y, ui.w - 8, 26, {
        label = is_armed and ("Really " .. label:lower() .. "?") or label,
        bg = is_armed and C.bad or "#1f2335", color = is_armed and C.bg or C.fg,
        on_click = function()
          if confirm and not is_armed then armed = label; return end
          pmenu:hide()
          act(function(err) if err then io.stderr:write("power menu: " .. err .. "\n") end end)
        end,
      })
    end
  end,
}

tmenu = ox.popup{
  parent = bar, rect = tm.rect, anchor = "bottom", gravity = "bottom", offset = { 0, 2 },
  width = 240, height = 100,
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 6, "#1f2335")
    ui:rrect(0, 0, ui.w, ui.h, 6, "#3b4261", 1)
    local y = 4
    for _, e in ipairs(tm.items) do
      if e.sep then
        ui:rect(8, y + 4, ui.w - 16, 1, "#3b4261"); y = y + 9
      else
        local hov = e.enabled and ui:hover(4, y, ui.w - 8, 26)
        if hov then ui:rrect(4, y, ui.w - 8, 26, 4, "#2f354f") end
        ox.textc(ui, 12, y, 26, e.label, { color = e.enabled and C.fg or C.dim, size = 12, maxw = ui.w - 24 })
        if e.enabled then
          ui:area(4, y, ui.w - 8, 26, { click = function()
            ox.services.tray_menu_click(tm.svc, tm.path, e.id)
            tmenu:hide()
          end })
        end
        y = y + 26
      end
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
      local img = (n.image or "") ~= "" and n.image or nil
      local tx = img and 62 or 14
      local tw = ui.w - tx - 16
      local _, bh = ui:measure(n.body, { size = 12, wrap = tw })
      local h = math.max(img and 64 or 0, 44 + math.min(bh, 60)) + (n.value and 12 or 0)
      ui:rrect(0, y, ui.w, h, 10, C.bg)
      if img then ui:image(12, y + 12, 40, 40, img, { cover = true, radius = 8 }) end
      ui:text(tx, y + 10, n.summary, { bold = true, color = C.fg, maxw = tw })
      ui:push_clip(tx, y + 32, tw, h - 40); ui:text(tx, y + 32, n.body, { size = 12, color = C.dim, wrap = tw }); ui:pop_clip()
      if n.value then ox.progress(ui, tx, y + h - 14, tw, 4, n.value / 100, { accent = C.accent, track = "#24283b" }) end
      ui:area(0, y, ui.w, h, { click = function() table.remove(notes, i); ox.services.notification_closed(n.id, 2) end })
      y = y + h + 8
    end
    if #notes == 0 then popup:hide() elseif y - 8 ~= ui.h then popup:set{ height = y - 8 } end
  end,
}
ox.on("notification", function(n)
  n.body = (n.body or ""):gsub("<[^>]*>", "")
  -- a notification replaces an older one with the same id (replaces_id) or the
  -- same stack tag (volume / brightness OSD notifications)
  for i, x in ipairs(notes) do
    if (n.replaces ~= 0 and x.id == n.replaces) or (n.stack_tag ~= "" and x.stack_tag == n.stack_tag) then
      table.remove(notes, i)
      break
    end
  end
  table.insert(notes, 1, n)
  popup:show()
  ox.timer(n.timeout > 0 and n.timeout or 5000, function()
    for i, x in ipairs(notes) do if x == n then table.remove(notes, i) end end
  end)
end)
ox.ipc("notifications", {
  list = function()
    local t = {}
    for _, n in ipairs(notes) do t[#t + 1] = { id = n.id, summary = n.summary, image = n.image, tag = n.stack_tag } end
    return { visible = popup.visible, notes = t }
  end,
})
