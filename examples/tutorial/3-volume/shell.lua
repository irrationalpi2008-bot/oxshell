-- Step 3: a volume slider (PipeWire via wpctl).
ox.font("monospace", 12)
local niri = require("ox.niri")

local vol = { level = 0, muted = false }
local function read_volume()
  ox.run({ "wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@" }, function(out)
    local v = out:match("([%d%.]+)")
    if v then vol.level = tonumber(v) end
    vol.muted = out:find("MUTED") ~= nil
  end)
end
-- don't spawn one wpctl per pixel while dragging: send the last value at most every 50 ms
local set_volume = ox.debounce(50, function(v)
  ox.exec({ "wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", string.format("%.2f", v) })
end)
read_volume()
ox.every(5000, read_volume)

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

local function volume_items()
  return {
    { text = vol.muted and "mute" or string.format("vol %3d%%", math.floor(vol.level * 100 + 0.5)),
      color = vol.muted and "#565f89" or "#c0caf5" },
    { w = 100, draw = function(ui, x, y, w, h)
      ox.slider(ui, x, y + 9, w, h - 18, vol.level, { max = 1, accent = "#7aa2f7", track = "#3b4261",
        knob = "#c0caf5", on_change = function(v) vol.level = v; set_volume(v) end })
    end },
  }
end

ox.panel{
  namespace = "tutorial-bar", anchor = "top left right", height = 28, exclusive = true,
  screen = "all",
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#1a1b26")
    local ws = workspaces(ui)
    local items = {
      { w = math.max(0, #ws * 30 - 4), draw = function(ui, x, y, w, h)
        ox.row(ui, ws, { x = x, y = y, h = h, spacing = 4 })
      end },
      { grow = 1 },
    }
    for _, it in ipairs(volume_items()) do items[#items + 1] = it end
    items[#items + 1] = { w = 16 }
    items[#items + 1] = { text = ox.time("%a %d %b  %H:%M:%S"), color = "#c0caf5" }
    ox.row(ui, items, { x = 0, y = 0, w = ui.w, h = ui.h, padding = { x = 8 }, spacing = 8 })
  end,
}
ox.every(1000, function() end)
