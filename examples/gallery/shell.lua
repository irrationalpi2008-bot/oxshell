-- Gallery of the newer building blocks, one tab each:
--   Charts  — ox.chart (area + line, stacked bars, hover readout), ox.sparkline, live ox.sysinfo
--   Text    — ox.markdown, wrapped / aligned text, letter spacing
--   Views   — ox.gridview (apps), ox.tree (this folder, lazy), ox.swipeview
--   Drawing — ui:path, ui:arc rings, ui:push_transform, image effects, rounded clipping
--   Colours — ox.colorpicker, ox.palette of an image, readable text on each swatch
--   More    — ox.fuzzy app search, ox.pie / ox.ring, toasts, a drawer, a drag-and-drop target
-- Keys: Tab / Shift+Tab switch tabs, arrows drive the focused view, Escape quits. GALLERY_TAB=n opens tab n.
--   oxshell -p examples/gallery
ox.theme_apply("tokyonight")
local T = ox.theme
local S = require("ox.sysinfo").start{ interval = 1000, history = 60 }
local tabs = { "Charts", "Text", "Views", "Drawing", "Colours", "More" }
local st = { tab = tonumber(ox.env("GALLERY_TAB") or "") or 1, grid = {}, tree = { sel = "1" }, swipe = {}, color = { color = "#7aa2f7" }, md = { offset = 0 },
            search = { text = "", cursor = 0 }, results = { sel = 1 }, dropped = nil }
local win
ox.on("sysinfo", function() if win and st.tab == 1 then win:redraw() end end)

local apps = {}
pcall(function() apps = require("ox.apps").list() end)

local here = ox.config_dir
local function dir(path)
  local out = {}
  for _, n in ipairs(ox.ls(path)) do
    local p = path .. "/" .. n
    local s = ox.stat(p)
    if s and s.dir then out[#out + 1] = { label = n .. "/", icon = "folder", children = function() return dir(p) end }
    else out[#out + 1] = { label = n, icon = "text-x-generic" } end
  end
  return out
end
local roots = { { label = (here:match("[^/]+$") or here) .. "/", open = true, children = function() return dir(here) end } }

local MD = [[
# oxshell gallery
A **Rust + Lua** shell toolkit: *no Qt*, no GPU. This text is `ox.markdown`.

- [x] wrapped rich text with **bold**, *italic*, `code` and [links](https://example.org)
- [x] charts, grid / tree / swipe views, paths, transforms, rounded clips
- [ ] drag and drop onto panels

> Everything here is drawn on the CPU with tiny-skia and cosmic-text.

```lua
ox.markdown(ui, x, y, w, text)
```
]]
local PARA = "Wrapped text can be centred, right-aligned or justified, with its own line height and letter spacing."

local pages = {}

pages[1] = function(ui, x, y, w, h)
  ox.chart(ui, x, y, w, 170, { { values = S.history.cpu, label = "cpu %", kind = "area" }, { values = S.history.mem, label = "memory %" } },
    { title = string.format("CPU %.0f %%   memory %.0f %%", S.cpu, S.mem.percent), min = 0, max = 100,
      format = function(v) return string.format("%.0f%%", v) end })
  ox.chart(ui, x, y + 185, w, 150, { { values = { 3, 5, 2, 8, 6, 1, 4 }, label = "in", kind = "bar" },
                                       { values = { 2, 1, 4, 3, 5, 2, 2 }, label = "out", kind = "bar" } },
    { labels = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }, stacked = true })
  ox.sparkline(ui, x, y + h - 34, 160, 30, S.history.rx, { fill = true, min = 0 })
  ox.textc(ui, x + 170, y + h - 34, 30, "↓ " .. S.rate(S.net.rx_rate) .. "   ↑ " .. S.rate(S.net.tx_rate), { color = T.fg })
end

pages[2] = function(ui, x, y, w, h)
  local half = math.floor(w * 0.58)
  ui:push_clip(x, y, half, h)
  ox.markdown(ui, x, y, half - 10, MD, { size = 12 })
  ui:pop_clip()
  local cx, cw, cy = x + half + 10, w - half - 10, y
  for _, a in ipairs({ "left", "center", "right", "justify" }) do
    local _, th = ui:measure(PARA, { wrap = cw, align = a, size = 11 })
    ui:rect(cx, cy, cw, 1, T.hover)
    ui:text(cx, cy + 3, PARA, { wrap = cw, align = a, size = 11, color = T.fg })
    cy = cy + th + 10
  end
  ui:text(cx, cy + 4, "TRACKING", { letter_spacing = 5, bold = true, size = 15, color = "#e0af68" })
end

pages[3] = function(ui, x, y, w, h)
  local gw = math.floor(w * 0.55)
  ox.gridview(ui, x, y, gw, h - 130, apps, st.grid, { cell_w = 88, cell_h = 84, empty = "no desktop entries",
    on_activate = function(a) ox.notify("Would launch", a.name or a.label or "?") end })
  ox.tree(ui, x + gw + 10, y, w - gw - 10, h - 130, roots, st.tree, {})
  local cols = { "#7aa2f7", "#9ece6a", "#bb9af7" }
  local sp = {}
  for i = 1, 3 do
    sp[i] = function(ui, px, py, pw, ph)
      ui:rrect(px + 4, py + 4, pw - 8, ph - 8, 10, cols[i])
      ui:text(px + 20, py + 18, "swipe page " .. i .. " — drag sideways", { color = "#1a1b26", bold = true })
    end
  end
  ox.swipeview(ui, x, y + h - 120, w, 120, st.swipe, sp, { redraw = function() win:redraw() end })
end

pages[4] = function(ui, x, y, w, h)
  -- vector paths
  ui:path("M40 10 L58 70 L0 32 L80 32 L22 70 Z", { x = x, y = y, fill = "#7aa2f7", even_odd = true,
    stroke = "#e0af68", width = 2, dash = { 6, 3 }, join = "round" })
  ui:path("M0 20 A15 15 0 0 1 30 20 A15 15 0 0 1 60 20 Q60 45 30 65 Q0 45 0 20 Z",
    { x = x + 100, y = y + 5, fill = { "#f7768e", "#bb9af7", angle = 90 } })
  -- progress rings
  local f = (S.cpu or 0) / 100
  ui:arc(x + 225, y + 40, 30, 0, 360, T.hover, 7)
  ui:arc(x + 225, y + 40, 30, -90, -90 + 360 * math.max(0.01, f), "#9ece6a", 7)
  ox.textc(ui, x + 205, y + 25, 30, string.format("%2.0f%%", S.cpu), { color = T.fg })
  ui:arc(x + 305, y + 40, 30, -90, -90 + 360 * (S.mem.percent / 100), "#7dcfff")
  -- transforms
  for i = 0, 4 do
    ui:push_transform{ rotate = -24 + i * 12, origin = { x + 120, y + 260 } }
    ui:rrect(x + 70, y + 110, 100, 46, 8, ox.mix("#7aa2f7", "#f7768e", i / 4))
    ui:text(x + 84, y + 124, "card " .. i, { color = "#1a1b26", bold = true })
    ui:pop_transform()
  end
  ui:push_transform{ translate = { x + 10, y + 270 }, rotate = -90 }
  ui:text(0, 0, "rotated label", { color = T.fg })
  ui:pop_transform()
  -- image effects
  local icon = "/usr/share/pixmaps/archlinux-logo.png"
  local fx = { {}, { tint = T.fg }, { tint = "#f7768e" }, { grayscale = true }, { brightness = -0.5 } }
  for i, o in ipairs(fx) do ui:image(x + 230 + ((i - 1) % 3) * 44, y + 100 + math.floor((i - 1) / 3) * 44, 38, 38, icon, o) end
  -- rounded clipping of arbitrary content
  ui:push_clip(x + 230, y + 200, 130, 90, 20)
  ui:gradient(x + 230, y + 200, 130, 90, { "#bb9af7", "#7dcfff", angle = 45 })
  for i = 0, 6 do ui:circle(x + 230 + i * 24, y + 290, 22, "#1a1b2655") end
  ui:text(x + 245, y + 215, "ClippingRectangle", { color = "#1a1b26", bold = true })
  ui:pop_clip()
end

pages[5] = function(ui, x, y, w, h)
  local hex = ox.colorpicker(ui, x, y, 250, 260, st.color, { alpha = true,
    swatches = { "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff" } })
  ui:rrect(x + 270, y, w - 270, 60, 8, hex)
  ox.textc(ui, x + 282, y, 60, "text on " .. hex, { color = ox.contrast_color(hex:sub(1, 7)), bold = true })
  local src = "/usr/share/pixmaps/archlinux-logo.png"
  local cols, weights = ox.palette(src, { count = 5 })
  ui:image(x + 270, y + 80, 64, 64, src)
  for i, c in ipairs(cols) do
    local sx = x + 345 + (i - 1) * 40
    if sx + 36 > x + w then break end
    ui:rrect(sx, y + 80, 36, 64, 6, c)
    ui:text(sx + 4, y + 124, string.format("%.0f%%", weights[i] * 100), { size = 10, color = ox.contrast_color(c) })
  end
  ox.textc(ui, x + 270, y + 150, 20, "ox.palette: dominant colours", { color = ox.alpha(T.fg, 0.6) })
end

local drawer = ox.drawer{ edge = "right", size = 260, draw = function(ui, x, y, w, h, d)
  ui:text(x + 18, y + 18, "Drawer", { bold = true, size = 16, color = T.fg })
  ox.ring(ui, x + w / 2, y + 120, 50, (S.cpu or 0) / 100, { label = true, width = 10 })
  ui:text(x + 18, y + 190, "Escape or click outside", { color = ox.alpha(T.fg, 0.6) })
end }

pages[6] = function(ui, x, y, w, h)
  local lw = math.floor(w * 0.5)
  ox.textfield(ui, x, y, lw, 30, st.search, { placeholder = "type to search apps…" })
  local results = ox.fuzzy(st.search.text, apps, { key = function(a) return a.name or a.label or "" end, limit = 60 })
  st.found = results
  ox.list(ui, x, y + 38, lw, h - 38, results, st.results, { row_h = 26,
    on_activate = function(r) ox.toast("Would launch " .. r.text) end,
    draw_row = function(ui, r, rx, ry, rw, rh, selected, hovered)
      if selected or hovered then ui:rect(rx, ry, rw, rh, selected and T.pressed or T.hover) end
      if r.item.icon then ui:image(rx + 6, ry + 4, 18, 18, r.item.icon) end
      ox.spans(ui, rx + 30, ry + 5, ox.fuzzy_spans(r.text, r.positions, { color = T.fg }), { maxw = rw - 36 })
    end })
  local rx = x + lw + 14
  local rw = w - lw - 14
  ox.pie(ui, rx, y, rw, 120, { { value = S.mem.used or 1, label = "used" }, { value = S.mem.available or 1, label = "free" } },
    { donut = 0.6, center = string.format("%.0f%%", S.mem.percent or 0), format = function(v, sh) return S.human(v) .. string.format(" (%.0f%%)", sh * 100) end })
  ox.ring(ui, rx + 40, y + 170, 34, (S.cpu or 0) / 100, { label = true })
  ox.ring(ui, rx + 120, y + 170, 34, nil, {})
  ox.button(ui, rx, y + 220, rw, 28, { label = "show a toast", on_click = function()
    ox.toast("Saved at " .. os.date("%H:%M:%S"), { action = { "Undo", function() ox.toast("Undone") end } })
  end })
  ox.button(ui, rx, y + 254, rw, 28, { label = "open the drawer", on_click = function() drawer:open() end })
  local dx, dy, ok = ui:drag()
  ui:rrect(rx, y + 290, rw, h - 290, 8, dx and (ok and "#2d4f2d" or "#4f2d2d") or T.hover)
  ui:rrect(rx, y + 290, rw, h - 290, 8, ox.alpha(T.fg, 0.3), 1)
  ui:text(rx + 10, y + 300, st.dropped or "drop files here", { wrap = rw - 20, color = ox.alpha(T.fg, 0.8), size = 11 })
  ui:area(rx, y + 290, rw, h - 290, { drop = function(data)
    local paths = ox.uri_list_paths(data)
    st.dropped = #paths > 0 and table.concat(paths, "\n") or data
  end })
  ox.toasts(ui, x, y + h, lw, {})
end

win = ox.window{
  title = "oxshell gallery", app_id = "oxshell.gallery", width = 640, height = 470, min_width = 560, min_height = 440,
  close = function() ox.quit() end,
  key = function(name, text, mods)
    if name == "Escape" then ox.quit() return end
    if name == "Tab" or name == "ISO_Left_Tab" then
      local d = (mods and mods.shift or name == "ISO_Left_Tab") and -1 or 1
      st.tab = (st.tab - 1 + d) % #tabs + 1
      return
    end
    if st.tab == 6 then
      if ox.list_key(st.results, st.found or {}, name, { on_activate = function(r) ox.toast("Would launch " .. r.text) end }) then return end
      ox.textedit(st.search, name, text, mods or {}, { on_change = function() st.results.sel = 1 end })
      return
    end
    if st.tab == 3 then
      if not ox.gridview_key(st.grid, apps, name) then ox.swipeview_key(st.swipe, name, 3) end
    end
  end,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, T.bg)
    ox.tabbar(ui, 10, 8, ui.w - 20, 30, tabs, st.tab, { animate = true, id = "gallery-tabs", on_select = function(i) st.tab = i end })
    pages[st.tab](ui, 16, 50, ui.w - 32, ui.h - 62)
  end,
}
