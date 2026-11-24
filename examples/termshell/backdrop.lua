-- Wallpaper layer: dimmed wallpaper + CRT scanlines + a fetch-style info block.
-- `lazy`: only redrawn when the minute, theme or info changes.
local T = require("theme")
local S = require("sys")

local panel = ox.panel{
  namespace = "termshell-backdrop", layer = "background", screen = "all",
  anchor = "top bottom left right", width = 0, height = 0, exclusive = -1, lazy = true,
  draw = function(ui)
    local c = T.c
    ui:rect(0, 0, ui.w, ui.h, c.bg)
    local wp = T.store.wallpaper or ""
    if T.store.wallpaperOn and wp ~= "" then
      ui:image(0, 0, ui.w, ui.h, wp, { cover = true, opacity = 0.3 })
    end
    ui:rect(0, 0, ui.w, ui.h, T.alpha(c.bg, 0.35))
    for y = 0, ui.h - 1, 3 do ui:rect(0, y, ui.w, 1, "#00000047") end

    -- fetch block, bottom-left
    local f = { size = 14, color = c.fg }
    local _, lh = ui:measure("M", f)
    local lines = {
      { { text = S.user .. "@" .. S.host .. " ", color = c.accent2 }, "~ $ fetch" },
      { { text = string.rep("─", 28), color = c.faint } },
    }
    local function kv(k, v)
      lines[#lines + 1] = { { text = k .. string.rep(" ", 9 - #k), color = c.accent, bold = true }, v or "" }
    end
    kv("os", S.os); kv("kernel", S.kernel); kv("wm", "niri"); kv("shell", "termshell (oxshell)")
    kv("uptime", S.uptime()); kv("pkgs", S.pkgs); kv("theme", T.current())

    local x = 56
    local bottom = ui.h - 56 - (T.store.barBottom and T.bar_height or 0)
    local y = bottom - 12 - 6           -- palette strip
    local swy = y + 6
    for i, k in ipairs({ "bg", "faint", "dim", "fg", "accent", "accent2", "warn", "urgent" }) do
      ui:rect(x + (i - 1) * 24, swy, 24, 12, c[k])
    end
    for i = #lines, 1, -1 do
      y = y - lh - 2
      ox.hbox(ui, lines[i], { x = x, y = y, h = lh, size = 14, color = c.fg })
    end
    local _, dh = ui:measure("x", { size = 16 })
    y = y - 18 - dh
    ui:text(x, y, os.date("%A, %d %B %Y"):lower(), { size = 16, color = c.dim })
    local _, ch = ui:measure("00:00", { size = 96, bold = true })
    y = y - ch
    ui:text(x, y, os.date("%H:%M"), { size = 96, bold = true, color = c.accent })
  end,
}

local last_min = os.date("%H:%M")
ox.every(5000, function()
  local m = os.date("%H:%M")
  if m ~= last_min then last_min = m; panel:redraw() end
end)
ox.on("theme", function() panel:redraw() end)
ox.on("sys-info", function() panel:redraw() end)
ox.on("bar-layout", function() panel:redraw() end)

return panel
