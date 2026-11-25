-- Step 5: click the clock for a calendar popup.
ox.font("sans", 12)

local cal_month = 0   -- months from now, changed with the wheel
local bar, cal

-- days of the month shown `offset` months from today, as a 7-column grid
local function month(offset)
  local t = os.date("*t")
  t.month, t.day = t.month + offset, 1
  local first = os.time(t)
  local f = os.date("*t", first)
  local days = os.date("*t", os.time({ year = f.year, month = f.month + 1, day = 0 })).day
  local grid, lead = {}, (f.wday + 5) % 7     -- Monday first
  for _ = 1, lead do grid[#grid + 1] = "" end
  for d = 1, days do grid[#grid + 1] = tostring(d) end
  return os.date("%B %Y", first), grid, offset == 0 and os.date("*t").day or nil
end

local clock_x = 0

-- attach the popup under the clock (its position depends on the bar width)
function toggle_calendar()
  if not cal.visible then
    cal_month = 0
    cal:set{ rect = { x = clock_x - 6, y = 3, w = 100, h = 22 } }
  end
  cal:toggle()
end

bar = ox.panel{
  namespace = "tutorial-bar", anchor = "top left right", height = 28, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#1a1b26")
    local text = ox.time("%a %d %b  %H:%M")
    local w = ui:measure(text, {})
    clock_x = ui.w - w - 16
    ox.button(ui, clock_x - 6, 3, w + 12, 22, { label = text, bg = "#1a1b26", color = "#c0caf5",
      on_click = function() toggle_calendar() end })
  end,
}

cal = ox.popup{
  parent = bar,
  -- re-anchored to the clock button every time it opens (see below)
  rect = { x = 0, y = 3, w = 100, h = 22 }, anchor = "bottom right", gravity = "bottom left",
  offset = { 0, 6 }, width = 7 * 32 + 24, height = 7 * 28 + 52, visible = false,
  draw = function(ui)
    local title, grid, today = month(cal_month)
    ui:rrect(0, 0, ui.w, ui.h, 10, "#1f2335")
    ox.textc(ui, 12, 8, 24, title, { bold = true, color = "#c0caf5" })
    for i, d in ipairs({ "Mo", "Tu", "We", "Th", "Fr", "Sa", "Su" }) do
      ox.textc(ui, 12 + (i - 1) * 32 + 6, 38, 20, d, { color = "#565f89", size = 11 })
    end
    for i, d in ipairs(grid) do
      local x, y = 12 + (i - 1) % 7 * 32, 60 + (i - 1) // 7 * 28
      if d == tostring(today) then ui:circle(x + 14, y + 12, 12, "#7aa2f7") end
      ox.textc(ui, x + 14 - ui:measure(d, {}) / 2, y, 24, d, { color = d == tostring(today) and "#1a1b26" or "#c0caf5" })
    end
    -- scroll to change the month
    ui:area(0, 0, ui.w, ui.h, { wheel = function(dir) cal_month = cal_month + (dir == "down" and 1 or -1) end })
  end,
}
ox.every(30000, function() end)
