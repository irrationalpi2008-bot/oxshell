-- ox.session — power and session actions through logind (no sudo/systemctl).
--   S.suspend()  S.hibernate()  S.hybrid_sleep()  S.reboot()  S.poweroff()
--   S.logout()   (terminates this login session)
--   S.lock()     asks logind to lock the session (your ox.lock handler runs on "session-lock")
--   S.can(fn(caps))   caps = {suspend=, hibernate=, reboot=, poweroff=} each "yes"|"no"|"challenge"|"na"
-- Events (from logind signals):
--   ox.on("session-lock", fn())       loginctl lock-session / lock-before-sleep etc. → lock now
--   ox.on("session-unlock", fn())
--   ox.on("prepare-sleep", fn(going_to_sleep))   true just before suspend, false after resume
-- Actions take an optional fn(err) callback.
local S = {}
local BUS = ox.env("OXSHELL_LOGIN1_BUS") or "system"   -- "session": a fake logind for tests
local DEST, MGR = "org.freedesktop.login1", "/org/freedesktop/login1"
local SESSION = "/org/freedesktop/login1/session/auto"

local function call(path, iface, method, sig, args, cb)
  ox.dbus.call({ bus = BUS, dest = DEST, path = path, iface = iface, method = method, sig = sig, args = args },
    function(_, err) if cb then cb(err) end end)
end
local function mgr(method) return function(cb) call(MGR, DEST .. ".Manager", method, "b", { true }, cb) end end

S.suspend = mgr("Suspend")
S.hibernate = mgr("Hibernate")
S.hybrid_sleep = mgr("HybridSleep")
S.reboot = mgr("Reboot")
S.poweroff = mgr("PowerOff")
function S.lock(cb) call(SESSION, DEST .. ".Session", "Lock", "", {}, cb) end
function S.logout(cb) call(SESSION, DEST .. ".Session", "Terminate", "", {}, cb) end

function S.can(cb)
  local caps, pending = {}, 4
  for key, method in pairs({ suspend = "CanSuspend", hibernate = "CanHibernate", reboot = "CanReboot", poweroff = "CanPowerOff" }) do
    ox.dbus.call({ bus = BUS, dest = DEST, path = MGR, iface = DEST .. ".Manager", method = method },
      function(r) caps[key] = (r and r[1]) or "na"; pending = pending - 1; if pending == 0 then cb(caps) end end)
  end
end

-- logind asks the session's locker to lock/unlock (only *our* session: the
-- signal comes from its real object path, e.g. /org/freedesktop/login1/session/_32)
ox.dbus.call({ bus = BUS, dest = DEST, path = MGR, iface = DEST .. ".Manager", method = "GetSessionByPID",
               sig = "u", args = { ox.pid } }, function(r)
  local path = r and r[1]
  if type(path) ~= "string" then return end
  S.path = path
  pcall(ox.dbus.watch, { bus = BUS, rule = "type='signal',sender='" .. DEST .. "',interface='" .. DEST
                                             .. ".Session',path='" .. path .. "'" },
    function(m)
      if m.member == "Lock" then ox.emit("session-lock") elseif m.member == "Unlock" then ox.emit("session-unlock") end
    end)
end)
-- PrepareForSleep brackets suspend
pcall(ox.dbus.watch, { bus = BUS, rule = "type='signal',sender='" .. DEST .. "',interface='" .. DEST .. ".Manager',member='PrepareForSleep'" },
  function(m) ox.emit("prepare-sleep", m.args and m.args[1]) end)

return S
