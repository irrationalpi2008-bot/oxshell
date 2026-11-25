-- A settings window built only from prelude widgets: tab bar, grid of labelled
-- controls, flow of chips, dropdown, text area, confirmation dialog, keyboard
-- focus. Closing the window quits.
--   oxshell -p examples/settings
ox.font("monospace", 12)
local C = { bg = "#1a1b26", fg = "#c0caf5", dim = "#737aa2", accent = "#7aa2f7" }
ox.theme.accent, ox.theme.bg, ox.theme.hover, ox.theme.pressed, ox.theme.fg, ox.theme.track =
  C.accent, "#24283b", "#2f354f", "#3b4261", C.fg, "#3b4261"

local S = {
  tab = 1, volume = 0.6, bright = 80, dark = true, notify = true, lang = { value = "en" },
  user = { text = "arya", cursor = 4 }, bio = { text = "Notes about this machine.\nMulti-line, wrapped, with undo (Ctrl+Z).", cursor = 0 },
  chips = { "wayland", "rust", "lua", "niri", "no qt", "fast", "small" }, on = { rust = true, lua = true },
  confirm = false, cal = {},
}
local F = ox.focus()
local keys = ox.shortcuts{ Escape = function() ox.quit() end, ["ctrl+r"] = function() S.confirm = true end }
local win
local dialog = { title = "Reset settings?", text = "All values return to their defaults.",
  on_cancel = function() S.confirm = false end,
  buttons = { { label = "Cancel", on_click = function() S.confirm = false end },
              { label = "Reset", primary = true, on_click = function()
                S.volume, S.bright, S.dark, S.notify = 0.6, 80, true, true
                S.confirm = false
              end } } }

local function label(t) return { text = t, color = C.dim, h = 24 } end
local function ctl(h, fn) return { h = h, draw = fn } end

local procs = {}
for i = 1, 40 do procs[i] = { name = ({ "niri", "oxshell", "foot", "firefox", "pipewire", "mpv" })[i % 6 + 1] .. i, cpu = (i * 37) % 100 / 10, mem = (i * 53) % 900 + 20 } end
S.table = { st = {}, sort = { col = 1, desc = false }, rows = procs }
local function resort(col)
  local t = S.table
  if t.sort.col == col then t.sort.desc = not t.sort.desc else t.sort.col, t.sort.desc = col, false end
  t.rows = ox.table_sorted(procs, ({ "name", "cpu", "mem" })[col], t.sort.desc)
  ox.select_clear(t.st)   -- the multi-selection is by row index
end
local tabs = { "General", "Display", "Data", "About" }
local pages = {
  function(ui, x, y, w, h)
    ox.grid(ui, {
      label("user"), ctl(26, function(ui, x, y, w, h) ox.textfield(ui, x, y, w, h, S.user, { focus = F, id = "user" }) end),
      label("language"), ctl(26, function(ui, x, y, w, h)
        ox.dropdown(ui, x, y, w, h, S.lang, { parent = win, focus = F, id = "lang",
          items = { { label = "English", value = "en" }, { label = "Deutsch", value = "de" }, { label = "हिन्दी", value = "hi" } } })
      end),
      label("notifications"), ctl(24, function(ui, x, y, w, h)
        ox.checkbox(ui, x, y, w, h, S.notify, { label = "show popups", focus = F, id = "notify", on_change = function(v) S.notify = v end })
      end),
      label("notes"), ctl(80, function(ui, x, y, w, h) ox.textarea(ui, x, y, w, h, S.bio, { focus = F, id = "bio" }) end),
    }, { x = x, y = y, w = w, cols = 2, col_w = { 100 }, spacing = 8 })
  end,
  function(ui, x, y, w, h)
    ox.grid(ui, {
      label("volume"), ctl(24, function(ui, x, y, w, h) ox.slider(ui, x, y + 4, w, h - 8, S.volume, { focus = F, id = "vol", on_change = function(v) S.volume = v end }) end),
      label("brightness"), ctl(24, function(ui, x, y, w, h) ox.spinbox(ui, x, y, 120, h, S.bright, { min = 5, max = 100, step = 5, focus = F, id = "bright", on_change = function(v) S.bright = v end }) end),
      label("dark mode"), ctl(24, function(ui, x, y, w, h) ox.toggle(ui, x, y + 3, 36, 18, S.dark, { focus = F, id = "dark", animate = true, on_change = function(v) S.dark = v end }) end),
    }, { x = x, y = y, w = w, cols = 2, col_w = { 100 }, spacing = 8 })
    ox.calendar(ui, x, y + 110, 250, math.min(210, h - 112), S.cal, { focus = F, id = "cal", week_start = 1 })
  end,
  function(ui, x, y, w, h)
    ox.table(ui, x, y, w, h - 8, S.table.rows, S.table.st, {
      columns = { { title = "process", key = "name", grow = 2 },
                  { title = "cpu %", key = "cpu", w = 70, align = "right", format = function(v) return string.format("%.1f", v) end },
                  { title = "mem MB", key = "mem", w = 80, align = "right" } },
      sort = S.table.sort, on_sort = resort, multi = true, smooth = true, resizable = true, redraw = function() win:redraw() end })
  end,
  function(ui, x, y, w, h)
    ox.markup(ui, x, y, "<b>oxshell</b> — a Rust + Lua shell toolkit\nno Qt, no GPU, ~15 MB", { color = C.fg })
    local items = {}
    for i, c in ipairs(S.chips) do
      local on = S.on[c]
      items[i] = { w = math.ceil(ui:measure(c)) + 20, h = 24, draw = function(ui, cx, cy, cw, ch)
        ox.button(ui, cx, cy, cw, ch, { label = c, bg = on and C.accent or "#2f354f", color = on and C.bg or C.fg, radius = 12,
          on_click = function() S.on[c] = not on or nil end })
      end }
    end
    ox.flow(ui, items, { x = x, y = y + 54, w = w, spacing = 6 })
    ox.spinner(ui, x, y + 110, 24)
    ox.textc(ui, x + 34, y + 110, 24, "busy indicator", { color = C.dim })
    ox.progress(ui, x, y + 148, w, 6, nil)
  end,
}

win = ox.window{
  title = "oxshell settings", app_id = "oxshell.settings", width = 460, height = 420, min_width = 360, min_height = 380,
  key = function(name, text, mods)
    if S.confirm then return ox.dialog_key(dialog, name, mods) end
    if keys(name, text, mods) then return end
    if F:key(name, mods) then return end
    local opts = { on_change = function() win:redraw() end }
    if F:is("user") then ox.textedit(S.user, name, text, mods, opts)
    elseif F:is("bio") then opts.multiline = true; ox.textedit(S.bio, name, text, mods, opts)
    elseif F:is("cal") then ox.calendar_key(S.cal, name, {})
    elseif S.tab == 3 then ox.table_key(S.table.st, S.table.rows, name, { columns = 3, on_sort = resort, multi = true }, mods) end
  end,
  close = function() ox.quit() end,
  draw = function(ui)
    F:begin()
    ui:rect(0, 0, ui.w, ui.h, C.bg)
    ox.col(ui, {
      { h = 30, draw = function(ui, x, y, w, h)
        ox.tabbar(ui, x, y, w, h, tabs, S.tab, { focus = F, id = "tabs", animate = true, on_select = function(i) S.tab = i end })
      end },
      { grow = 1, draw = function(ui, x, y, w, h) pages[S.tab](ui, x, y + 8, w, h - 8) end },
      { h = 30, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { grow = 1 },
          { w = 110, draw = function(ui, x, y, w, h)
            ox.button(ui, x, y, w, h, { label = "reset…", focus = F, id = "reset", on_click = function() S.confirm = true end })
          end },
        }, { x = x, y = y, w = w, h = h })
      end },
    }, { x = 0, y = 0, w = ui.w, h = ui.h, padding = 14, spacing = 8 })
    if S.confirm then ox.dialog(ui, dialog) end
  end,
}
