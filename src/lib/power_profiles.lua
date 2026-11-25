-- ox.power_profiles — power-profiles-daemon over the system bus (Quickshell PowerProfiles).
--
--   local pp = require("ox.power_profiles")
--   pp.available, pp.active ("power-saver" | "balanced" | "performance"), pp.profiles {"power-saver", ...},
--   pp.degraded ("" or a reason such as "lap-detected" / "high-operating-temperature"), pp.holds {{profile, reason, app}}
--   pp.set("balanced", fn(err)?)   pp.cycle(fn(err)?)   pp.hold("performance", "gaming", fn(cookie, err))
--   pp.release(cookie)             events: ox.on("power-profiles", fn(P))
-- Talks to org.freedesktop.UPower.PowerProfiles, falling back to the older net.hadess.PowerProfiles name.
-- OXSHELL_PP_BUS=session points it at a fake daemon for tests.
local P = { available = false, active = "", profiles = {}, degraded = "", holds = {} }
local bus = ox.env("OXSHELL_PP_BUS") or "system"
local NAMES = {
  { dest = "org.freedesktop.UPower.PowerProfiles", path = "/org/freedesktop/UPower/PowerProfiles", iface = "org.freedesktop.UPower.PowerProfiles" },
  { dest = "net.hadess.PowerProfiles", path = "/net/hadess/PowerProfiles", iface = "net.hadess.PowerProfiles" },
}
local dev = NAMES[1]

function P._apply(p)
  if type(p) ~= "table" then return end
  if p.ActiveProfile ~= nil then P.active = tostring(p.ActiveProfile) end
  if p.PerformanceDegraded ~= nil then P.degraded = tostring(p.PerformanceDegraded) end
  if type(p.Profiles) == "table" then
    P.profiles = {}
    for _, e in ipairs(p.Profiles) do if type(e) == "table" and e.Profile then P.profiles[#P.profiles + 1] = e.Profile end end
  end
  if type(p.ActiveProfileHolds) == "table" then
    P.holds = {}
    for _, h in ipairs(p.ActiveProfileHolds) do
      if type(h) == "table" then P.holds[#P.holds + 1] = { profile = h.Profile, reason = h.Reason, app = h.ApplicationId } end
    end
  end
  P.available = true
  ox.emit("power-profiles", P)
end

local function call(method, sig, args, cb)
  ox.dbus.call({ bus = bus, dest = dev.dest, path = dev.path, iface = dev.iface, method = method, sig = sig, args = args }, cb)
end

function P.set(profile, cb)
  ox.dbus.call({ bus = bus, dest = dev.dest, path = dev.path, iface = "org.freedesktop.DBus.Properties", method = "Set",
                 sig = "ssv", args = { dev.iface, "ActiveProfile", tostring(profile) } }, function(_, err)
    if not err then P.active = tostring(profile); ox.emit("power-profiles", P) end
    if cb then cb(err) end
  end)
end
-- next profile in the daemon's order (power-saver → balanced → performance → power-saver)
function P.cycle(cb)
  local n = #P.profiles
  if n == 0 then if cb then cb("no profiles") end return end
  local i = 0
  for k, p in ipairs(P.profiles) do if p == P.active then i = k end end
  P.set(P.profiles[i % n + 1], cb)
end
function P.hold(profile, reason, cb)
  call("HoldProfile", "sss", { tostring(profile), tostring(reason or ""), "oxshell" }, function(res, err)
    if cb then cb(type(res) == "table" and res[1] or nil, err) end
  end)
end
function P.release(cookie, cb)
  call("ReleaseProfile", "u", { cookie }, function(_, err) if cb then cb(err) end end)
end

local function start(i)
  dev = NAMES[i]
  ox.dbus.get_all({ bus = bus, dest = dev.dest, path = dev.path, iface = dev.iface }, function(props, err)
    if err or type(props) ~= "table" then
      if NAMES[i + 1] then start(i + 1) else P.available = false; ox.emit("power-profiles", P) end
      return
    end
    P._apply(props)
    pcall(ox.dbus.watch, { bus = bus,
      rule = "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='" .. dev.path .. "'" },
      function(m) if m.args and m.args[1] == dev.iface then P._apply(m.args[2]) end end)
  end)
end
start(1)

return P
