-- Step 2: workspaces from niri, clickable.
ox.font("monospace", 12)
local niri = require("ox.niri")

local function workspaces(ui)
  local items = {}
  for _, ws in ipairs(niri.on_output(ui.output)) do
    local name = ws.name or tostring(ws.idx)
    items[#items + 1] = { w = 26, draw = function(ui, x, y, w, h)
      ox.button(ui, x, y + 4, w, h - 8, {
        label = name, radius = 4,
        bg = ws.is_active and "#7aa2f7" or "#24283b",
        color = ws.is_active and "#1a1b26" or "#c0caf5",
        on_click = function() niri.focus_workspace(ws.idx) end,
      })
    end }
  end
  return items
end

ox.panel{
  namespace = "tutorial-bar", anchor = "top left right", height = 28, exclusive = true,
  screen = "all",
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#1a1b26")
    local ws = workspaces(ui)
    ox.row(ui, {
      -- a row inside a row: fixed width = 26 per button + 4 px gaps
      { w = math.max(0, #ws * 30 - 4), draw = function(ui, x, y, w, h)
        ox.row(ui, ws, { x = x, y = y, h = h, spacing = 4 })
      end },
      { grow = 1 },
      { text = ox.time("%a %d %b  %H:%M:%S"), color = "#c0caf5" },
    }, { x = 0, y = 0, w = ui.w, h = ui.h, padding = { x = 8 } })
  end,
}
ox.every(1000, function() end)
