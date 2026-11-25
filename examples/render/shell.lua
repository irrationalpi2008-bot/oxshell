-- Rendering gallery: gradients, shadows, rounded images, rich text.
--   oxshell -p examples/render
ox.font("sans", 12)
local body = "<b>Build finished</b> in <span color='#9ece6a'>45 s</span>\n" ..
             "<i>oxshell</i> &amp; friends — <a href='x'>open log</a>"
ox.panel{
  namespace = "render-demo", anchor = "top left", width = 520, height = 330, margin = { top = 40, left = 40 },
  reactive = true,
  draw = function(ui)
    ui:gradient(0, 0, ui.w, ui.h, { "#1a1b26", "#24283b", angle = 90 }, 12)
    -- gradient pill + stroked gradient ring
    ui:rrect(20, 20, 200, 36, 18, { "#7aa2f7", "#bb9af7", "#f7768e" })
    ui:text(42, 29, "linear gradient", { color = "#1a1b26", bold = true })
    ui:circle(270, 38, 18, { stops = { { 0, "#9ece6a" }, { 1, "#e0af68" } }, angle = 45 }, 4)
    -- card with a drop shadow
    ox.shadow(ui, 20, 80, 230, 90, 10, { size = 10, alpha = 0.5, dy = 4 })
    ui:rrect(20, 80, 230, 90, 10, "#2f354f")
    ui:image(34, 94, 48, 48, ox.env("RENDER_IMG") or "utilities-terminal", { radius = 24, cover = true })
    ox.markup(ui, 92, 96, body, { color = "#c0caf5", size = 11, link = "#7dcfff" })
    -- spans with mixed sizes / styles
    ox.spans(ui, 20, 196, {
      { "big ", size = 20, bold = true, color = "#e0af68" },
      { "normal ", color = "#c0caf5" },
      { "italic ", italic = true, color = "#bb9af7" },
      { "small", size = 9, color = "#565f89" },
    })
    -- vertical gradient bars
    for i = 0, 5 do
      ui:gradient(300 + i * 34, 80, 26, 120, { "#7aa2f7", ({ "#f7768e", "#9ece6a", "#e0af68", "#bb9af7", "#7dcfff", "#ff9e64" })[i + 1], angle = 90 }, 6)
    end
    ui:gradient(20, 240, ui.w - 40, 16, { stops = { { 0, "#f7768e" }, { 0.5, "#e0af68" }, { 1, "#9ece6a" } } }, 8)
    ui:text(20, 270, "gradients, shadows and rounded images go through the same damage tracking",
      { color = "#565f89", size = 10, italic = true })
  end,
}
