-- Drawing gallery (static, used by contrib/regress.sh): SVG paths with dashes and even-odd fill, arcs and
-- rings, radial / conical gradients, transforms with text, rounded clipping, a pie, wrapped aligned text,
-- Markdown and colour emoji.
--   oxshell -p examples/drawing
ox.font("sans", 12)
ox.theme_apply("tokyonight")
ox.panel{
  namespace = "drawing-demo", anchor = "top left", width = 520, height = 330, margin = { top = 40, left = 40 },
  reactive = true,
  draw = function(ui)
    ui:rrect(0, 0, ui.w, ui.h, 12, "#1a1b26")
    -- paths: an even-odd star with a dashed outline, a gradient heart
    ui:path("M40 10 L58 70 L0 32 L80 32 L22 70 Z", { x = 20, y = 14, fill = "#7aa2f7", even_odd = true,
      stroke = "#e0af68", width = 2, dash = { 6, 3 }, join = "round" })
    ui:path("M0 20 A15 15 0 0 1 30 20 A15 15 0 0 1 60 20 Q60 45 30 65 Q0 45 0 20 Z",
      { x = 120, y = 18, fill = { "#f7768e", "#bb9af7", angle = 90 } })
    -- arcs: a progress ring and a pie wedge
    ui:arc(240, 50, 30, 0, 360, "#2f354f", 7)
    ui:arc(240, 50, 30, -90, 150, "#9ece6a", 7)
    ui:arc(320, 50, 30, -90, 30, "#7dcfff")
    -- gradients: radial and conical
    ui:gradient(380, 18, 64, 64, { "#ffffff", "#7aa2f7", "#1a1b26", type = "radial" }, 10)
    ui:circle(486, 50, 30, { stops = { { 0, "#f7768e" }, { 0.5, "#9ece6a" }, { 1, "#f7768e" } }, type = "conical", angle = -90 })
    -- transforms: rotated cards with text, a vertical label
    for i = 0, 3 do
      ui:push_transform{ rotate = -18 + i * 12, origin = { 120, 230 } }
      ui:rrect(70, 110, 100, 40, 8, ox.mix("#7aa2f7", "#f7768e", i / 3))
      ui:text(82, 122, "card " .. i, { color = "#1a1b26", bold = true })
      ui:pop_transform()
    end
    ui:push_transform{ translate = { 20, 300 }, rotate = -90 }
    ui:text(0, 0, "rotated label", { color = "#c0caf5" })
    ui:pop_transform()
    -- rounded clip of arbitrary content
    ui:push_clip(220, 110, 130, 80, 18)
    ui:gradient(220, 110, 130, 80, { "#bb9af7", "#7dcfff", angle = 45 })
    for i = 0, 6 do ui:circle(220 + i * 22, 190, 20, "#1a1b2655") end
    ui:text(236, 124, "rounded clip", { color = "#1a1b26", bold = true })
    ui:pop_clip()
    -- pie
    ox.pie(ui, 370, 100, 140, 100, { 5, 3, 2 }, { donut = 0.55, legend = false, hover = false, center = "50%" })
    -- wrapped, centred text and Markdown with emoji
    ui:text(220, 210, "Centred wrapped text with a little letter spacing.", { wrap = 290, align = "center", letter_spacing = 0.5, color = "#c0caf5" })
    ox.markdown(ui, 220, 250, 290, "**Build** finished ✅ in *3 s* — `ok` 🚀", { size = 12 })
  end,
}
