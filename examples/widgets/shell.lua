-- Widget gallery: every prelude widget on one keyboard-enabled panel.
--   oxshell -p examples/widgets
ox.font("monospace", 12)
ox.theme.accent = "#7aa2f7"
ox.theme.bg = "#24283b"
ox.theme.hover = "#2f354f"
ox.theme.pressed = "#3b4261"
ox.theme.fg = "#c0caf5"
ox.theme.track = "#3b4261"

local st = {
  volume = 0.4, bright = 70, wifi = true, dnd = false, clicks = 0,
  scroll = { offset = 0 },
  field = { text = "hello, wörld", cursor = 12 },
  area = { text = "A multi-line text area: it wraps long lines at word boundaries,\nkeeps the column on Up / Down and scrolls.", cursor = 0 },
  drop = { value = "tokyo" }, theme_menu = nil,
  count = 3, confirm = false, check_a = true, check_b = false, radio = "b", vol = 0.6,
}
local W, H = 460, 640

st.dialog = { title = "Quit the gallery?", text = "Every control here is plain Lua.\nNothing is saved.",
  on_cancel = function() st.confirm = false end,
  buttons = { { label = "Stay", on_click = function() st.confirm = false end },
              { label = "Quit", primary = true, on_click = function() ox.quit() end } } }
local F = ox.focus()
F:set("field")   -- typing goes to the text field until Tab moves on
local panel
panel = ox.panel{
  namespace = "oxshell-widgets", anchor = "top left", width = W, height = H,
  margin = { top = 40, left = 40 }, keyboard = "exclusive", layer = "overlay",  -- Esc quits
  -- no timers here: only input changes anything, so skip the redraw after
  -- every Lua callback (input still redraws the panel it hits)
  reactive = true,
  -- input methods (fcitx5 / ibus via text-input-v3): commit / preedit text
  ime = function(ev)
    if F:is("field") then ox.textedit_ime(st.field, ev)
    elseif F:is("area") then ox.textedit_ime(st.area, ev, { multiline = true }) end
  end,
  key = function(name, text, mods)
    if st.confirm then return ox.dialog_key(st.dialog, name, mods) end
    if name == "Escape" then return ox.quit() end
    -- paste arrives asynchronously, outside input handling: redraw then
    -- Tab / Shift+Tab move the focus ring; Return/space activate; arrows adjust sliders
    if F:key(name, mods) then return end
    if F:is("field") then ox.textedit(st.field, name, text, mods, { on_change = function() panel:redraw() end }) end
    if F:is("area") then ox.textedit(st.area, name, text, mods, { multiline = true, on_change = function() panel:redraw() end }) end
  end,
  draw = function(ui)
    F:begin()
    ui:rrect(0, 0, ui.w, ui.h, 8, "#1a1b26")
    ox.col(ui, {
      { h = 22, text = "oxshell widgets", bold = true, color = "#7aa2f7" },
      { h = 28, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 110, draw = function(ui, x, y, w, h)
            ox.button(ui, x, y, w, h, { label = "click me", focus = F, on_click = function() st.clicks = st.clicks + 1 end })
          end },
          { w = 110, draw = function(ui, x, y, w, h)
            ox.button(ui, x, y, w, h, { label = "reset", icon = "view-refresh", focus = F,
              on_click = function() st.clicks = 0; st.volume = 0.4; st.bright = 70 end })
          end },
          { grow = 1, text = "clicks: " .. st.clicks, color = "#9aa5ce" },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 24, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 70, text = "volume", color = "#9aa5ce" },
          { grow = 1, draw = function(ui, x, y, w, h)
            ox.slider(ui, x, y + 4, w, h - 8, st.volume, { focus = F, id = "volume", on_change = function(v) st.volume = v end })
          end },
          { w = 44, text = string.format("%3d%%", math.floor(st.volume * 100 + 0.5)) },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 24, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 70, text = "bright", color = "#9aa5ce" },
          { grow = 1, draw = function(ui, x, y, w, h)
            ox.slider(ui, x, y + 4, w, h - 8, st.bright, { focus = F, id = "bright", min = 0, max = 100, step = 5, accent = "#e0af68",
              on_change = function(v) st.bright = math.floor(v + 0.5) end })
          end },
          { w = 44, text = string.format("%3d%%", st.bright) },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 22, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 70, text = "wifi", color = "#9aa5ce" },
          { w = 36, h = 18, cross = "center", draw = function(ui, x, y, w, h)
            ox.toggle(ui, x, y, w, h, st.wifi, { focus = F, id = "wifi", on_change = function(v) st.wifi = v end })
          end },
          { w = 40 },
          { w = 70, text = "dnd", color = "#9aa5ce" },
          { w = 36, h = 18, cross = "center", draw = function(ui, x, y, w, h)
            ox.toggle(ui, x, y, w, h, st.dnd, { focus = F, id = "dnd", on_change = function(v) st.dnd = v end })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 26, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 70, text = "theme", color = "#9aa5ce" },
          { w = 150, draw = function(ui, x, y, w, h)
            ox.dropdown(ui, x, y, w, h, st.drop, { parent = panel, focus = F, id = "drop",
              items = { { label = "Tokyo Night", value = "tokyo" }, { label = "Gruvbox", value = "gruvbox" },
                        { label = "Nord", value = "nord" }, { label = "Solarized", value = "solar" } } })
          end },
          { w = 10 },
          { w = 70, draw = function(ui, x, y, w, h)
            ox.button(ui, x, y, w, h, { label = "menu ▾", focus = F, id = "menu", on_click = function()
              st.menu = st.menu or ox.menu{ parent = panel, width = 140, items = {
                { label = "&Copy", shortcut = "Ctrl+C" }, { label = "&Paste", shortcut = "Ctrl+V" }, "-",
                { label = "&Wrap lines", checked = true },
                { label = "&More", items = { { label = "Sub one" }, { label = "Sub two" } } },
                { label = "Disabled", disabled = true } } }
              st.menu:toggle({ x = x, y = y, w = w, h = h })
            end })
            ox.tooltip(ui, x, y, w, h, "ox.menu: separators, checks, submenus, &mnemonics", { parent = panel })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 22, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 150, draw = function(ui, x, y, w, h)
            ox.checkbox(ui, x, y, w, h, st.check_a, { label = "checkbox A", focus = F, id = "ca",
              on_change = function(v) st.check_a = v end })
          end },
          { w = 150, draw = function(ui, x, y, w, h)
            ox.checkbox(ui, x, y, w, h, st.check_b, { label = "checkbox B", focus = F, id = "cb",
              on_change = function(v) st.check_b = v end })
          end },
          { w = 110, draw = function(ui, x, y, w, h)
            ox.checkbox(ui, x, y, w, h, true, { label = "disabled", disabled = true, on_change = function() end })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 22, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 100, draw = function(ui, x, y, w, h)
            ox.radio(ui, x, y, w, h, st.radio == "a", { label = "radio a", focus = F, id = "ra", on_select = function() st.radio = "a" end })
          end },
          { w = 100, draw = function(ui, x, y, w, h)
            ox.radio(ui, x, y, w, h, st.radio == "b", { label = "radio b", focus = F, id = "rb", on_select = function() st.radio = "b" end })
          end },
          { w = 100, draw = function(ui, x, y, w, h)
            ox.radio(ui, x, y, w, h, st.radio == "c", { label = "radio c", focus = F, id = "rc", on_select = function() st.radio = "c" end })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 26, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { w = 70, text = "count", color = "#9aa5ce" },
          { w = 110, draw = function(ui, x, y, w, h)
            ox.spinbox(ui, x, y, w, h, st.count, { min = 0, max = 10, focus = F, id = "spin", on_change = function(v) st.count = v end })
          end },
          { w = 10 },
          { w = 110, draw = function(ui, x, y, w, h)
            ox.button(ui, x, y, w, h, { label = "quit…", focus = F, id = "quit", on_click = function() st.confirm = true end })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { h = 10, draw = function(ui, x, y, w, h) ox.progress(ui, x, y + 3, w, 4, st.volume) end },
      { h = 28, draw = function(ui, x, y, w, h)
        ox.textfield(ui, x, y, w, h, st.field, { focus = F, id = "field", placeholder = "type here" })
      end },
      { h = 90, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { grow = 1, draw = function(ui, x, y, w, h)
            ox.textarea(ui, x, y, w, h, st.area, { focus = F, id = "area", placeholder = "multi-line text" })
          end },
          { w = 20, draw = function(ui, x, y, w, h)
            ox.slider(ui, x, y, w, h, st.vol, { vertical = true, focus = F, id = "vslider", on_change = function(v) st.vol = v end })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
      { grow = 1, draw = function(ui, x, y, w, h)
        ui:rrect(x, y, w, h, 4, "#16161e")
        local rows = 30
        ox.scroll(ui, x, y, w, h, rows * 20 + 8, st.scroll, function(ui, x, y)
          for i = 1, rows do
            local ry = y + 4 + (i - 1) * 20
            local hov = ui:hover(x, ry, w, 20)
            if hov then ui:rect(x, ry, w - 6, 20, "#2f354f") end
            ox.textc(ui, x + 8, ry, 20, string.format("row %02d  %s", i, string.rep("·", i % 12)),
              { color = hov and "#c0caf5" or "#737aa2" })
          end
        end)
      end },
    }, { x = 0, y = 0, w = ui.w, h = ui.h, padding = 14, spacing = 10 })
    if st.confirm then ox.dialog(ui, st.dialog) end
  end,
}
ox.ipc("widgets", {
  state = function() return { volume = st.volume, bright = st.bright, wifi = st.wifi, text = st.field.text,
                              offset = st.scroll.offset } end,
  scroll = function(n) st.scroll.offset = tonumber(n) or 0; panel:redraw() end,
})
