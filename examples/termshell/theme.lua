-- Palettes, fonts and persisted UI state (shared with the Quickshell version:
-- ~/.local/state/termshell/state.json).
local T = {}

T.palettes = {
  phosphor  = { bg = "#070b08", alt = "#0c140e", fg = "#b6f2c4", dim = "#4a7a57", faint = "#1b3122", accent = "#3dff7f", accent2 = "#a6ff4d", warn = "#ffd75f", urgent = "#ff5f5f" },
  amber     = { bg = "#0b0803", alt = "#140e05", fg = "#ffd9a0", dim = "#8a6a3a", faint = "#33240f", accent = "#ffb000", accent2 = "#ff7b00", warn = "#ffe066", urgent = "#ff4d4d" },
  ice       = { bg = "#060a10", alt = "#0b121c", fg = "#c8e6ff", dim = "#4f6f8f", faint = "#16263a", accent = "#4fd6ff", accent2 = "#9d8cff", warn = "#ffd479", urgent = "#ff6b81" },
  synthwave = { bg = "#0d0716", alt = "#160c24", fg = "#f3d9ff", dim = "#7a5a99", faint = "#2a1840", accent = "#ff4fd8", accent2 = "#4ff0ff", warn = "#ffe14f", urgent = "#ff4f6a" },
  gruvbox   = { bg = "#1d2021", alt = "#282828", fg = "#ebdbb2", dim = "#7c6f64", faint = "#3c3836", accent = "#b8bb26", accent2 = "#fabd2f", warn = "#fe8019", urgent = "#fb4934" },
  mono      = { bg = "#0a0a0a", alt = "#141414", fg = "#d8d8d8", dim = "#6a6a6a", faint = "#262626", accent = "#ffffff", accent2 = "#bdbdbd", warn = "#e0c068", urgent = "#e06060" },
}
T.names = { "phosphor", "amber", "ice", "synthwave", "gruvbox", "mono" }

T.font = "JetBrainsMono Nerd Font"
T.size = 12
T.bar_height = 26
T.bar_hidden = false
T.blink = true
T.preview = nil

T.store = ox.store("~/.local/state/termshell/state.json",
  { palette = "phosphor", barBottom = false, wallpaperOn = true, wallpaper = "" })

ox.font(T.font, T.size)

-- current colours: T.c.bg, T.c.accent, ...
function T.current() return T.palettes[T.store.palette] and T.store.palette or "phosphor" end
T.c = T.palettes[T.current()]
local function refresh()
  T.c = T.palettes[T.preview or T.current()]
  ox.emit("theme")
end

function T.set(name)
  if T.palettes[name] then T.store.palette = name; ox.save(T.store); refresh() end
end
function T.next()
  local cur = T.current()
  for i, n in ipairs(T.names) do
    if n == cur then return T.set(T.names[i % #T.names + 1]) end
  end
end
function T.set_preview(name) T.preview = name; refresh() end
function T.cycle_bar() T.store.barBottom = not T.store.barBottom; ox.save(T.store); ox.emit("bar-layout") end
function T.toggle_bar() T.bar_hidden = not T.bar_hidden; ox.emit("bar-layout") end
function T.toggle_wallpaper() T.store.wallpaperOn = not T.store.wallpaperOn; ox.save(T.store); refresh() end

-- "#rrggbb" + alpha 0..1 -> "#rrggbbaa"
function T.alpha(c, a) return c:sub(1, 7) .. string.format("%02x", math.floor(a * 255 + 0.5)) end

-- the state file may be edited by the CLI (`termshell theme next`)
ox.every(2000, function()
  local raw = ox.read("~/.local/state/termshell/state.json")
  local d = raw and ox.json.decode(raw)
  if type(d) == "table" and (d.palette ~= T.store.palette or d.barBottom ~= T.store.barBottom
      or d.wallpaperOn ~= T.store.wallpaperOn or d.wallpaper ~= T.store.wallpaper) then
    local bar_changed = d.barBottom ~= T.store.barBottom
    for k, v in pairs(d) do T.store[k] = v end
    refresh()
    if bar_changed then ox.emit("bar-layout") end
  end
end)

-- one global cursor blink shared by every ▊ in the shell
ox.every(530, function() T.blink = not T.blink end)

return T
