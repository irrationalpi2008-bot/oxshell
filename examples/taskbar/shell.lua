-- A taskbar: one button per window (any wlr-foreign-toplevel compositor),
-- click to focus, middle-click to close, wheel to minimize / restore.
-- A "caffeine" toggle keeps the screen awake (idle inhibitor).
ox.font("sans", 11)
local wins = ox.toplevels()
ox.on("toplevels", function(list) wins = list end)
local awake = false
local idle_since

ox.idle(5 * 60 * 1000, {
  idle = function() idle_since = ox.time("%H:%M") end,
  resume = function() idle_since = nil end,
})

local bar
bar = ox.panel{
  namespace = "taskbar", anchor = "bottom left right", height = 32, exclusive = true,
  screen = "all",
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#16161e")
    local items = {}
    for _, w in ipairs(wins) do
      local on_this = #w.outputs == 0
      for _, o in ipairs(w.outputs) do if o == ui.output then on_this = true end end
      if on_this then
        items[#items + 1] = { w = 180, draw = function(ui, x, y, bw, h)
          local label = (w.minimized and "▁ " or "") .. (w.title ~= "" and w.title or w.app_id)
          ox.button(ui, x, y + 3, bw, h - 6, {
            label = label, icon = w.app_id ~= "" and w.app_id:lower() or nil, size = 11,
            bg = w.activated and "#33467c" or "#1f2335", hover = "#2f3b5c", color = "#c0caf5",
          })
          ui:area(x, y, bw, h, {
            click = function(b)
              if b == "middle" then ox.toplevel(w.id, "close")
              elseif w.activated and not w.minimized then ox.toplevel(w.id, "minimize")
              else ox.toplevel(w.id, "activate") end
            end,
            wheel = function(d) ox.toplevel(w.id, d == "down" and "minimize" or "activate") end,
          })
        end }
      end
    end
    items[#items + 1] = { grow = 1 }
    items[#items + 1] = { w = 110, draw = function(ui, x, y, bw, h)
      ox.button(ui, x, y + 3, bw, h - 6, { label = awake and "☕ awake" or "☾ can sleep", size = 11,
        bg = awake and "#e0af68" or "#1f2335", color = awake and "#16161e" or "#c0caf5",
        on_click = function() awake = not awake; bar:inhibit_idle(awake) end })
    end }
    if idle_since then items[#items + 1] = { text = "idle since " .. idle_since, color = "#565f89" } end
    items[#items + 1] = { text = ox.time("%H:%M"), color = "#c0caf5" }
    ox.row(ui, items, { x = 0, y = 0, w = ui.w, h = ui.h, padding = { x = 6 }, spacing = 6 })
  end,
}
ox.every(10000, function() end)
