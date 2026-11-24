-- termshell — a terminal-flavoured desktop shell for niri, on oxshell.
-- Start:   oxshell -c termshell
-- Control: oxshell -c termshell msg <target> <fn> [args]   e.g.  msg panel toggle launcher
local T = require("theme")
local menu = require("panels")
local O = require("osd")
require("backdrop")
require("bar")
pcall(require, "notifs")
local lock = require("lock")
ox.ipc("lock", { now = function() lock.lock() end })

ox.ipc("panel", {
  toggle = function(name) return menu.toggle(name) end,
  close = function() menu.close_all() end,
})
ox.ipc("theme", {
  set = function(name) T.set(name) end,
  next = function() T.next() end,
  wallpaper = function() T.toggle_wallpaper() end,
})
ox.ipc("bar", {
  cycle = function() T.cycle_bar() end,
  toggle = function() T.toggle_bar() end,
})
ox.ipc("osd", {
  popup = function(kind, value, muted)
    local S = require("sys")
    local v = tonumber(value) or 0
    if kind == "volume" then S.volume = v; S.muted = muted == "true" end
    if kind == "brightness" then S.brightness = v end
    O.show(kind, v, muted == "true")
  end,
  text = function(...) O.text(table.concat({ ... }, " ")) end,
})
ox.ipc("crosshair", { toggle = function() O.crosshair:toggle() end })
-- actions that the Quickshell version delegated to the `termshell` CLI
ox.ipc("audio", { up = function() O.audio("up") end, down = function() O.audio("down") end,
                  mute = function() O.audio("mute") end, micmute = function() O.audio("micmute") end })
ox.ipc("brightness", { up = function() O.brightness("up") end, down = function() O.brightness("down") end })
ox.ipc("media", { ["play-pause"] = function() O.media("play-pause") end,
                  next = function() O.media("next") end, previous = function() O.media("previous") end })
