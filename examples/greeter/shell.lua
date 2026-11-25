-- A greetd greeter. Run it inside a compositor that greetd starts, e.g.
-- /etc/greetd/config.toml:
--   [default_session]
--   command = "niri -c /etc/greetd/niri-greeter.kdl"
--   user = "greeter"
-- and in niri-greeter.kdl:
--   spawn-sh-at-startup "oxshell -p /path/to/examples/greeter; niri msg action quit --skip-confirmation"
-- The session to start comes from $OXGREET_CMD (default "niri-session").
ox.font("monospace", 13)
local G = require("ox.greeter")
G.cmd = ox.split(ox.env("OXGREET_CMD") or "niri-session", " ")
G.env = { "XDG_SESSION_TYPE=wayland" }

local C = { bg = "#0b0e14", fg = "#bfbdb6", dim = "#565b66", accent = "#e6b450", err = "#d95757" }
ox.theme.accent, ox.theme.fg, ox.theme.bg, ox.theme.track = C.accent, C.fg, "#131721", C.dim
local user = { text = ox.env("OXGREET_USER") or "" }
local pass = { text = "" }
local focus = user.text == "" and "user" or "pass"

local screen
local pending -- password typed before the prompt arrived
ox.on("greeter", function()
  if G.state == "prompt" and pending then
    local p = pending
    pending = nil
    return G.answer(p)
  end
  if G.state == "prompt" or G.state == "error" then focus = "pass"; pass.text, pass.cursor, pass.sel = "", 0, nil end
  if G.state == "started" then ox.timer(200, ox.quit) end
  screen:redraw()
end)

screen = ox.panel{
  namespace = "oxgreet", anchor = "all", layer = "overlay", keyboard = "exclusive", exclusive = -1,
  reactive = true,
  key = function(name, text, mods)
    if name == "Tab" then focus = focus == "user" and "pass" or "user"; return end
    if name == "Escape" then G.cancel(); focus = "user"; return end
    local f = focus == "user" and user or pass
    ox.textedit(f, name, text, mods, { on_submit = function()
      if focus == "user" then
        if user.text ~= "" then G.login(user.text) end
      elseif G.state == "prompt" then
        G.answer(pass.text)
      elseif user.text ~= "" then
        pending = pass.text
        G.login(user.text)
      end
    end })
  end,
  draw = function(ui)
    ui:rect(0, 0, ui.w, ui.h, C.bg)
    local w, h = 360, 230
    local x, y = math.floor((ui.w - w) / 2), math.floor((ui.h - h) / 2)
    ox.textc(ui, x, y, 30, ox.time("%H:%M"), { size = 28, color = C.accent, bold = true })
    ox.textc(ui, x, y + 34, 20, ox.time("%A, %d %B"), { color = C.dim })
    ui:text(x, y + 70, "user", { color = C.dim })
    ox.textfield(ui, x + 80, y + 64, w - 80, 28, user, { focused = focus == "user",
      on_click = function() focus = "user" end })
    ui:text(x, y + 110, G.prompt and G.prompt:lower():gsub(":%s*$", "") or "password", { color = C.dim })
    local shown = { text = string.rep("•", ox.te.len(pass.text)), cursor = pass.cursor }
    if G.secret == false and G.prompt then shown = pass end
    ox.textfield(ui, x + 80, y + 104, w - 80, 28, shown, { focused = focus == "pass",
      on_click = function() focus = "pass" end })
    local status = ({ busy = "authenticating…", authenticated = "starting session…", starting = "starting session…",
                      started = "welcome" })[G.state]
    local sy = y + 150
    if G.error then ui:text(x, sy, G.error, { color = C.err, wrap = w }); sy = sy + 22 end
    for _, m in ipairs(G.messages) do
      ui:text(x, sy, m.text, { color = m.kind == "error" and C.err or C.dim, wrap = w }); sy = sy + 20
    end
    if status then ui:text(x, sy, status, { color = C.dim }) end
    ox.textc(ui, x, y + h - 20, 20, "tab switch field · enter log in · esc cancel", { color = C.dim, size = 11 })
  end,
}
ox.every(30000, function() screen:redraw() end)
