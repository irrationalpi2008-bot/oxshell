-- Volume / brightness / media OSD:  vol [██████████░░░░░░░░░░] 52%
-- plus the click-through crosshair and the audio/brightness/media actions.
local T = require("theme")
local S = require("sys")

local O = { kind = "", value = 0, muted = false, message = "" }
local hide_id

local panel = ox.panel{
  namespace = "termshell-osd", layer = "overlay", anchor = "bottom", width = 440, height = 42,
  margin = { bottom = 90 }, exclusive = -1, passthrough = true, visible = false,
  draw = function(ui)
    local c = T.c
    local label
    if O.message ~= "" then
      label = O.message
    else
      local name = ({ volume = "vol", mic = "mic", brightness = "bri" })[O.kind] or O.kind
      label = string.format("%s [%s] %s", name, ox.gauge(O.value, 24), O.muted and "muted" or (O.value .. "%"))
    end
    local o = { size = T.size + 1, color = O.muted and c.dim or c.fg }
    local tw, th = ui:measure(label, o)
    local need = math.max(440, math.ceil(tw) + 40)
    if need ~= ui.w then O.panel:set{ width = need } end
    ui:rect(0, 0, ui.w, ui.h, c.accent)
    ui:rect(1, 1, ui.w - 2, ui.h - 2, c.bg)
    ui:text(math.floor((ui.w - tw) / 2), math.floor((ui.h - th) / 2), label, o)
  end,
}
O.panel = panel

local function arm()
  panel:show()
  if hide_id then ox.cancel(hide_id) end
  hide_id = ox.timer(1500, function() hide_id = nil; panel:hide() end)
end

function O.show(kind, value, muted)
  O.kind, O.value, O.muted, O.message = kind, tonumber(value) or 0, muted == true or muted == "true", ""
  arm()
end
function O.text(msg) O.message = msg or ""; arm() end

-- ── actions ─────────────────────────────────────────────────────────────────
local function vol_osd(target, kind)
  ox.run({ "wpctl", "get-volume", target }, function(out)
    local v = out:match("Volume:%s*([%d.]+)")
    if not v then return end
    local pct = math.floor(tonumber(v) * 100 + 0.5)
    local m = out:find("MUTED") ~= nil
    if kind == "volume" then S.volume, S.muted = pct, m end
    O.show(kind, pct, m)
  end)
end

function O.audio(what)
  local sink, src = "@DEFAULT_AUDIO_SINK@", "@DEFAULT_AUDIO_SOURCE@"
  local cmd = ({
    up = { "wpctl", "set-volume", "-l", "1.0", sink, "5%+" },
    down = { "wpctl", "set-volume", sink, "5%-" },
    mute = { "wpctl", "set-mute", sink, "toggle" },
    micmute = { "wpctl", "set-mute", src, "toggle" },
  })[what]
  if not cmd then return "usage: audio up|down|mute|micmute" end
  ox.run(cmd, function()
    if what == "micmute" then vol_osd(src, "mic") else vol_osd(sink, "volume") end
  end)
end

function O.brightness(what)
  local arg = ({ up = "5%+", down = "5%-" })[what]
  if not arg then return "usage: brightness up|down" end
  ox.run({ "brightnessctl", "-m", "set", arg }, function(out)
    local b = tonumber(out:match("^[^,]*,[^,]*,[^,]*,(%d+)%%") or "")
    if b then S.brightness = b; O.show("brightness", b, false) end
  end)
end

function O.media(what)
  if not ({ ["play-pause"] = 1, next = 1, previous = 1 })[what] then return "usage: media play-pause|next|previous" end
  ox.run({ "playerctl", what }, function()
    ox.timer(250, function()
      ox.run({ "sh", "-c", "playerctl status; playerctl metadata --format '{{title}} — {{artist}}'" }, function(out)
        local l = ox.lines(out)
        if not l[1] then return end
        O.text((l[1] == "Playing" and "▶ " or "⏸ ") .. (l[2] or ""))
      end)
    end)
  end)
end

-- ── crosshair (Super+G): small centred click-through surface ────────────────
O.crosshair = ox.panel{
  namespace = "termshell-crosshair", layer = "overlay", anchor = "", width = 40, height = 40,
  exclusive = -1, passthrough = true, visible = false, lazy = true,
  draw = function(ui)
    local a = T.c.accent
    ui:rect(19, 9, 2, 22, a)
    ui:rect(9, 19, 22, 2, a)
    ui:circle(20, 20, 17, T.alpha(a, 0.6), 1)
  end,
}
ox.on("theme", function() O.crosshair:redraw() end)

return O
