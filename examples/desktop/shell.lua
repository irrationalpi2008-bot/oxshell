-- desktop — a complete small desktop built from the newer modules and widgets:
--   wallpaper (ox.wallpaper, theme from it), a bar (niri workspaces, title, keyboard layout, CPU ring, clock,
--   notification bell), notification popups + centre (ox.notifcenter), a control-centre drawer (volume dial,
--   power profile, do-not-disturb, sysinfo charts), a fuzzy launcher (ox.fuzzy over desktop entries) and a
--   clipboard-history picker (ox.cliphist).
--   oxshell -p examples/desktop
--   oxshell -p examples/desktop msg desktop launcher | clipboard | center | wallpaper <path>
-- WALLPAPER=/path/to/image.jpg picks the starting wallpaper.
ox.font("sans", 13)
local S = require("ox.sysinfo").start{ interval = 2000, history = 40 }
local N = require("ox.notifcenter").start{ popups = 3 }
local H = require("ox.cliphist").start{ max = 50 }
local W = require("ox.wallpaper")
local PP = require("ox.power_profiles")
local niri = (ox.env("NIRI_SOCKET") or "") ~= "" and require("ox.niri") or nil
local apps = {}
pcall(function() apps = require("ox.apps").list() end)

-- theme: from the wallpaper when there is one
local wall = ox.env("WALLPAPER")
if wall and ox.exists(wall) then
  W.set(wall, { transition = "grow" })
  ox.theme_from_image(wall, { apply = true })
else
  ox.theme_apply("tokyonight")
end
local T = ox.theme

-- ── bar ────────────────────────────────────────────────────────────────────
local bar
local center   -- forward declarations
local launcher, clip
bar = ox.panel{
  anchor = "top left right", height = 32, exclusive = true, layer = "top", screen = "all",
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, ox.alpha(T.bg, 0.94))
    local x = 8
    if niri then
      for _, w in ipairs(niri.on_output(ui.output)) do
        local on = w.is_active
        ui:rrect(x, 7, on and 26 or 18, 18, 9, on and T.accent or ox.alpha(T.fg, w.active_window_id and 0.45 or 0.2))
        -- by id: focus-workspace <idx> would act on the focused output, not this bar's
        ui:area(x, 7, on and 26 or 18, 18, { click = function() niri.request({ Action = { FocusWorkspace = { reference = { Id = w.id } } } }) end })
        x = x + (on and 26 or 18) + 6
      end
      ox.textc(ui, x + 10, 0, ui.h, niri.title(), { color = T.fg, maxw = ui.w / 3 })
    end
    -- right side, from the right edge
    local rx = ui.w - 10
    local function right(w) rx = rx - w; return rx end
    local clock = os.date("%a %d  %H:%M")
    local cw = ui:measure(clock, { bold = true })
    ox.textc(ui, right(cw), 0, ui.h, clock, { color = T.fg, bold = true })
    -- notification bell with the unread count
    local bx = right(36)
    ui:text(bx + 8, 7, N.dnd and "🔕" or "🔔", { size = 13 })
    if N.unread > 0 then
      ui:circle(bx + 26, 9, 7, T.accent)
      local s = tostring(math.min(99, N.unread))
      local tw = ui:measure(s, { size = 9, bold = true })
      ui:text(bx + 26 - tw / 2, 3, s, { size = 9, bold = true, color = T.bg })
    end
    ui:area(bx, 0, 36, ui.h, { click = function() center:toggle() end })
    -- CPU ring
    local ringx = right(30)
    ox.ring(ui, ringx + 13, ui.h / 2, 11, S.cpu / 100, { width = 3, track = ox.alpha(T.fg, 0.15) })
    -- keyboard layout
    if niri and #niri.layouts > 1 then
      local l = niri.layout():sub(1, 2):upper()
      local lw = ui:measure(l) + 16
      ox.textc(ui, right(lw) + 8, 0, ui.h, l, { color = ox.alpha(T.fg, 0.7) })
      ui:area(rx, 0, lw, ui.h, { click = function() niri.switch_layout("next") end })
    end
    -- launcher button
    ui:area(0, 0, 4, ui.h, { click = function() launcher:toggle() end })
  end,
}
ox.every(1000, function() bar:redraw() end)

-- ── notification popups (top right, below the bar) ─────────────────────────
local popups = ox.panel{
  anchor = "top right", width = 360, height = 1, layer = "overlay", margin = { top = 40, right = 10 },
  input = "areas", visible = false,
  draw = function(ui)
    local y = 0
    for _, n in ipairs(N.popups) do
      local h = 70
      ui:rrect(0, y, ui.w, h, 10, ox.alpha(T.bg, 0.97))
      ui:rrect(0, y, ui.w, h, 10, ox.alpha(T.accent, n.urgency == 2 and 0.8 or 0.25), 1)
      if n.image or n.icon ~= "" then ui:image(12, y + 12, 32, 32, n.image or n.icon, { radius = 6 }) end
      ui:text(54, y + 10, n.summary or "", { bold = true, color = T.fg, maxw = ui.w - 66 })
      ox.richtext(ui, 54, y + 30, ui.w - 66, ox.parse_markup(n.body or "")[1] or {}, { color = ox.alpha(T.fg, 0.75), size = 12 })
      ui:area(0, y, ui.w, h, { click = function() N.invoke(n.id, "default") end })
      y = y + h + 8
    end
  end,
}
ox.on("notifcenter", function()
  local n = #N.popups
  if n == 0 then popups:hide() else popups:set{ height = n * 78 }; popups:show(); popups:redraw() end
  bar:redraw()
end)

-- ── control centre ─────────────────────────────────────────────────────────
local cc = { vol = 0.5 }
local audio_ok, audio = pcall(require, "ox.audio")
if audio_ok then ox.on("audio", function(A) if A.sink then cc.vol = A.sink.volume end end) end
center = ox.drawer{ edge = "right", size = 340, draw = function(ui, x, y, w, h, d)
  local gx, gy, gw = x + 16, y + 16, w - 32
  ui:text(gx, gy, "Control centre", { bold = true, size = 17, color = T.fg })
  gy = gy + 34
  -- volume dial + power profile + do not disturb
  ox.dial(ui, gx + 45, gy + 45, 42, cc.vol, { label = true, on_change = function(v)
    cc.vol = v
    if audio_ok and audio.set_volume then audio.set_volume(v) end
  end })
  local bx = gx + 110
  for i, p in ipairs(PP.profiles or {}) do
    ox.button(ui, bx, gy + (i - 1) * 30, gw - 110, 26, { label = p, bg = p == PP.active and T.accent or T.hover,
      color = p == PP.active and T.bg or T.fg, on_click = function() PP.set(p) end })
  end
  gy = gy + 100
  ox.toggle(ui, gx, gy + 4, 40, 20, N.dnd and true or false, { on_change = function(v) N.set_dnd(v) end })
  ox.textc(ui, gx + 50, gy, 28, "Do not disturb", { color = T.fg })
  gy = gy + 40
  ox.chart(ui, gx, gy, gw, 120, { { values = S.history.cpu, label = "cpu", kind = "area" }, { values = S.history.mem, label = "mem" } },
    { min = 0, max = 100, legend = true, format = function(v) return string.format("%.0f%%", v) end })
  gy = gy + 130
  -- notification history, grouped by app, swipe to dismiss
  ui:text(gx, gy, string.format("Notifications (%d)", #N.history), { bold = true, color = T.fg })
  if #N.history > 0 then
    ox.button(ui, gx + gw - 60, gy - 4, 60, 22, { label = "clear", on_click = function() N.clear() end })
  end
  gy = gy + 26
  d.rows = d.rows or {}
  for _, n in ipairs(N.history) do
    if gy + 50 > y + h - 10 then break end
    d.rows[n.id] = d.rows[n.id] or {}
    ox.swipe_row(ui, gx, gy, gw, 46, d.rows[n.id], {
      actions = { { label = "Dismiss", color = "#f7768e", on_click = function() N.dismiss(n.id) end } },
      draw = function(ui, rx, ry, rw, rh)
        ui:rrect(rx, ry, rw, rh, 8, T.hover)
        ui:text(rx + 10, ry + 6, (n.app ~= "" and n.app or "") .. " · " .. ox.ago(n.time or os.time()), { size = 10, color = ox.alpha(T.fg, 0.6) })
        ui:text(rx + 10, ry + 22, n.summary or "", { color = T.fg, maxw = rw - 20 })
      end })
    gy = gy + 52
  end
end, on_open = function() N.mark_read() end }

-- ── launcher ───────────────────────────────────────────────────────────────
local L = { q = { text = "", cursor = 0 }, list = { sel = 1 } }
local function results() return ox.fuzzy(L.q.text, apps, { key = function(a) return a.name or "" end, limit = 50 }) end
local function launch(r)
  if r then pcall(function() require("ox.apps").launch(r.item) end) end
  launcher:toggle()
end
launcher = ox.drawer{ edge = "left", size = 380, keyboard = "exclusive", key = function(name, text, mods)
  local rs = results()
  if ox.list_key(L.list, rs, name, { on_activate = launch }) then return end
  ox.textedit(L.q, name, text, mods or {}, { on_change = function() L.list.sel = 1 end })
end, on_open = function() L.q.text, L.q.cursor, L.list.sel = "", 0, 1 end,
draw = function(ui, x, y, w, h)
  ox.textfield(ui, x + 14, y + 14, w - 28, 34, L.q, { placeholder = "Search apps…" })
  local rs = results()
  ox.list(ui, x + 14, y + 58, w - 28, h - 72, rs, L.list, { row_h = 34, empty = "No matches", on_activate = launch,
    draw_row = function(ui, r, rx, ry, rw, rh, sel, hov)
      if sel or hov then ui:rrect(rx, ry, rw, rh, 6, sel and T.pressed or T.hover) end
      if r.item.icon then ui:image(rx + 8, ry + 6, 22, 22, r.item.icon) end
      ox.spans(ui, rx + 40, ry + 9, ox.fuzzy_spans(r.text, r.positions, { color = T.fg }), { maxw = rw - 48 })
    end })
end }

-- ── clipboard history picker ───────────────────────────────────────────────
local CL = { list = { sel = 1 } }
clip = ox.drawer{ edge = "bottom", size = 260, keyboard = "exclusive", key = function(name)
  ox.list_key(CL.list, H.items, name, { on_activate = function(_, i) H.copy(i); clip:close() end })
end, draw = function(ui, x, y, w, h)
  ui:text(x + 16, y + 12, "Clipboard history", { bold = true, color = T.fg })
  ox.list(ui, x + 16, y + 40, w - 32, h - 52, H.items, CL.list, { row_h = 28, empty = "Nothing copied yet",
    on_activate = function(_, i) H.copy(i); clip:close() end,
    label = function(it)
      local t = it.text:gsub("%s+", " ")
      return (it.pinned and "📌 " or "") .. t:sub(1, (utf8.offset(t, 201) or #t + 1) - 1)   -- cut between characters
    end })
end }

ox.ipc("desktop", {
  launcher = function() launcher:toggle() end,
  clipboard = function() clip:toggle() end,
  center = function() center:toggle() end,
  wallpaper = function(path)
    W.set(path, { transition = "grow" })
    ox.theme_from_image(path, { apply = true })
    bar:redraw()
  end,
})
