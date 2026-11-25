-- Step 4: an app launcher (toggle: bar button, or `oxshell -p <dir> msg launcher toggle`).
ox.font("monospace", 12)
local niri = require("ox.niri")
local apps = require("ox.apps")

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

-- ── launcher ────────────────────────────────────────────────────────────────
local L = { field = { text = "" }, sel = 1, list = { offset = 0 }, all = nil, shown = {} }
local ROW = 24

local function refilter()
  local q = L.field.text:lower()
  L.shown = {}
  for _, e in ipairs(L.all or {}) do
    if q == "" or e.name:lower():find(q, 1, true) then L.shown[#L.shown + 1] = e end
  end
  L.sel = math.max(1, math.min(L.sel, #L.shown))
end

local launcher
local function close() launcher:hide() end
local function accept()
  local e = L.shown[L.sel]
  if e then apps.launch(e, { terminal = { "kitty" } }) end
  close()
end

launcher = ox.panel{
  namespace = "tutorial-launcher", anchor = "", width = 480, height = 360, layer = "overlay",
  keyboard = "exclusive", visible = false,
  key = function(name, text, mods)
    if name == "Down" or name == "Up" then
      L.sel = math.max(1, math.min(#L.shown, L.sel + (name == "Down" and 1 or -1)))
      -- keep the selection inside the scroll viewport (list area is 360 - 64 px high)
      local view = 360 - 64
      local top, bottom = (L.sel - 1) * ROW, L.sel * ROW
      if top < L.list.offset then L.list.offset = top end
      if bottom > L.list.offset + view then L.list.offset = bottom - view end
      return
    end
    local r = ox.textedit(L.field, name, text, mods, { on_submit = accept, on_cancel = close,
                                                     on_change = refilter })
    if r == "edit" then L.sel = 1; L.list.offset = 0; refilter() end
  end,
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 8, "#1a1b26")
    ui:rrect(0, 0, ui.w, ui.h, 8, "#7aa2f7", 1)
    ox.textfield(ui, 12, 12, ui.w - 24, 30, L.field, { placeholder = "search apps", accent = "#7aa2f7",
      bg = "#24283b", color = "#c0caf5" })
    local lx, ly, lw, lh = 12, 52, ui.w - 24, ui.h - 64
    ox.scroll(ui, lx, ly, lw, lh, #L.shown * ROW, L.list, function(ui, x, y)
      for i, e in ipairs(L.shown) do
        local ry = y + (i - 1) * ROW
        if ry + ROW >= ly and ry <= ly + lh then  -- only draw visible rows
          local hov = ui:hover(x, ry, lw, ROW)
          if i == L.sel or hov then ui:rect(x, ry, lw - 6, ROW, i == L.sel and "#3b4261" or "#24283b") end
          if e.icon then ui:image(x + 4, ry + 4, 16, 16, e.icon) end
          ox.textc(ui, x + 26, ry, ROW, e.name, { color = "#c0caf5", maxw = lw - 40 })
          ui:area(x, ry, lw, ROW, { click = function() L.sel = i; accept() end })
        end
      end
    end)
  end,
}

local function toggle_launcher()
  if not launcher.visible then
    L.all = L.all or apps.list()
    L.field.text, L.field.cursor, L.field.sel, L.sel, L.list.offset = "", 0, nil, 1, 0
    refilter()
  end
  launcher:toggle()
end
ox.ipc("launcher", { toggle = toggle_launcher })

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
      { w = 26, draw = function(ui, x, y, w, h)
        ox.button(ui, x, y + 4, w, h - 8, { label = "λ", bold = true, bg = "#7aa2f7", hover = "#89b4fa",
          color = "#1a1b26", on_click = toggle_launcher })
      end },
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
