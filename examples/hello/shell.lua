local clicks = 0
ox.font("JetBrainsMono Nerd Font", 12)
ox.panel{
  namespace = "oxshell-hello", screen = "all", height = 26, exclusive = true,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, "#101418")
    ox.hbox(ui, {
      { text = " λ ", bold = true, color = "#101418", bg = "#3dff7f", hover_bg = "#a6ff4d",
        on = { click = function(b) clicks = clicks + 1 end } },
      "hello from oxshell on " .. ui.output,
      { text = "clicks: " .. clicks, color = "#888888" },
    }, { x = 0, h = ui.h, spacing = 8, color = "#d0f0d8" })
    ox.hbox(ui, { ox.time("%a %d %b"), { text = ox.time("%H:%M:%S"), bold = true, color = "#3dff7f" } },
      { x = ui.w - 10, align = "right", h = ui.h, spacing = 8, color = "#d0f0d8" })
  end,
}
ox.every(1000, function() end)
ox.ipc("hello", { clicks = function() return clicks end, add = function(n) clicks = clicks + tonumber(n) end })
