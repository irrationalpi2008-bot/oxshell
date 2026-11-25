-- Step 1: a bar with a clock.
ox.font("monospace", 12)

ox.panel{
  namespace = "tutorial-bar", anchor = "top left right", height = 28, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#1a1b26")
    ox.row(ui, {
      { grow = 1 },                                         -- push the clock to the right
      { text = ox.time("%a %d %b  %H:%M:%S"), color = "#c0caf5" },
    }, { x = 0, y = 0, w = ui.w, h = ui.h, padding = { x = 8 } })
  end,
}

-- redraw once a second: any Lua callback triggers a redraw, and identical
-- frames are skipped, so this costs almost nothing
ox.every(1000, function() end)
