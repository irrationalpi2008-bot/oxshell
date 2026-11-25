-- Popups and windows: a bar with a menu (an xdg_popup under the button,
-- dismissed by clicking anywhere else) and a regular window.
--   oxshell -p examples/windows
ox.font("monospace", 12)
local S = { picked = "nothing yet", vol = 0.5, dark = true, field = { text = "edit me" } }
local C = { bg = "#1e1e2e", panel = "#313244", hover = "#45475a", fg = "#cdd6f4", dim = "#a6adc8", accent = "#89b4fa" }
ox.theme.accent, ox.theme.fg, ox.theme.bg, ox.theme.hover, ox.theme.track = C.accent, C.fg, C.panel, C.hover, C.hover

local menu, settings

local bar = ox.panel{
  namespace = "windows-demo", anchor = "top left right", height = 28, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, C.bg)
    ox.button(ui, 4, 3, 80, 22, { label = "menu ▾", on_click = function() menu:toggle() end })
    ox.button(ui, 90, 3, 100, 22, { label = "settings", on_click = function() settings:toggle() end })
    ox.textc(ui, 200, 0, ui.h, "picked: " .. S.picked, { color = C.dim })
  end,
}

local items = { "Lock", "Suspend", "Reboot", "Shutdown", "Log out", "More ▸" }
local more = { "Hibernate", "Firmware setup" }
local sub
menu = ox.popup{
  parent = bar,
  rect = { x = 4, y = 3, w = 80, h = 22 },  -- the button, in bar coordinates
  anchor = "bottom left", gravity = "bottom right", offset = { 0, 4 },
  width = 160, height = #items * 26 + 8,
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 6, C.panel)
    for i, name in ipairs(items) do
      ox.button(ui, 4, 4 + (i - 1) * 26, ui.w - 8, 24, { label = name, bg = C.panel,
        on_click = function()
          if name == "More ▸" then sub:toggle() else S.picked = name; menu:hide() end
        end })
    end
  end,
  close = function() end, -- dismissed by an outside click
}
-- a popup of a popup: opens to the right of the "More ▸" item
sub = ox.popup{
  parent = menu,
  rect = { x = 4, y = 4 + (#items - 1) * 26, w = 152, h = 24 },
  anchor = "right", gravity = "bottom right",
  width = 150, height = #more * 26 + 8,
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 6, C.hover)
    for i, name in ipairs(more) do
      ox.button(ui, 4, 4 + (i - 1) * 26, ui.w - 8, 24, { label = name, bg = C.hover,
        on_click = function() S.picked = name; menu:hide() end })
    end
  end,
}

settings = ox.window{
  title = "oxshell settings", app_id = "oxshell.settings", width = 360, height = 220,
  min_width = 260, min_height = 160, visible = false,
  key = function(name, text, mods) ox.textedit(S.field, name, text, mods) end,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, C.bg)
    ox.col(ui, {
      { h = 22, text = "Settings", bold = true, color = C.accent },
      { h = 22, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 70, text = "volume", color = C.dim },
          { grow = 1, draw = function(ui, x, y, w, h)
            ox.slider(ui, x, y + 5, w, h - 10, S.vol, { on_change = function(v) S.vol = v end })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 22, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 70, text = "dark", color = C.dim },
          { w = 36, h = 18, cross = "center", draw = function(ui, x, y, w, h)
            ox.toggle(ui, x, y, w, h, S.dark, { on_change = function(v) S.dark = v end })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 28, draw = function(ui, x, y, w, h) ox.textfield(ui, x, y, w, h, S.field, {}) end },
      { grow = 1 },
      { h = 24, draw = function(ui, x, y, w, h)
        ox.row(ui, { { grow = 1 }, { w = 80, draw = function(ui, x, y, w, h)
          ox.button(ui, x, y, w, h, { label = "close", on_click = function() settings:hide() end })
        end } }, { x = x, y = y, w = w, h = h })
      end },
    }, { x = 0, y = 0, w = ui.w, h = ui.h, padding = 12, spacing = 8 })
  end,
}

ox.ipc("demo", {
  state = function() return { picked = S.picked, menu = menu.visible, sub = sub.visible, settings = settings.visible,
                              vol = S.vol, text = S.field.text } end,
})
