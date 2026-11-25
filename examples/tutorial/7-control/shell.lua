-- Step 7: a control centre — a drawer that slides in from the right with live system charts, a gauge and the
-- notification history. Open it with the bar button or `oxshell -p examples/tutorial/7-control msg cc toggle`.
ox.font("sans", 12)
ox.theme_apply("tokyonight")
local T = ox.theme

local S = require("ox.sysinfo").start{ interval = 1000, history = 60 }   -- CPU, memory, network…
local N = require("ox.notifcenter").start{}                              -- notification history + popups

local cc = ox.drawer{ edge = "right", size = 320, draw = function(ui, x, y, w, h)
  ui:text(x + 16, y + 16, "Control centre", { bold = true, size = 16, color = T.fg })
  -- a gauge and a chart, both fed by ox.sysinfo
  ox.ring(ui, x + 60, y + 90, 40, S.mem.percent / 100, { label = true })
  ui:text(x + 30, y + 140, "memory", { color = ox.alpha(T.fg, 0.6) })
  ox.chart(ui, x + 120, y + 50, w - 136, 110, { { values = S.history.cpu, kind = "area" } },
    { min = 0, max = 100, title = string.format("CPU %.0f%%", S.cpu), format = function(v) return string.format("%.0f%%", v) end })
  -- the notification history: newest first, swipe left to dismiss
  local ny = y + 190
  ui:text(x + 16, ny, "Notifications", { bold = true, color = T.fg })
  for i, n in ipairs(N.history) do
    local ry = ny + 24 + (i - 1) * 48
    if ry + 44 > y + h then break end
    n._row = n._row or {}
    ox.swipe_row(ui, x + 16, ry, w - 32, 44, n._row, {
      actions = { { label = "Dismiss", on_click = function() N.dismiss(n.id) end } },
      draw = function(ui, rx, ry2, rw, rh)
        ui:rrect(rx, ry2, rw, rh, 8, T.hover)
        ui:text(rx + 10, ry2 + 6, n.summary or "", { bold = true, color = T.fg, maxw = rw - 20 })
        ui:text(rx + 10, ry2 + 24, ox.ago(n.time or os.time()), { size = 10, color = ox.alpha(T.fg, 0.6) })
      end })
  end
end }

-- a bar with a button that opens it, and the unread count
local bar = ox.panel{ anchor = "top left right", height = 30, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, T.bg)
    ox.textc(ui, 10, 0, ui.h, os.date("%H:%M"), { color = T.fg })
    local label = N.unread > 0 and ("●  " .. N.unread) or "≡"
    ox.button(ui, ui.w - 70, 3, 60, 24, { label = label, on_click = function() cc:toggle() end })
  end }
ox.on("notifcenter", function() bar:redraw() end)
ox.every(1000, function() bar:redraw() end)
ox.ipc("cc", { toggle = function() cc:toggle() end })
