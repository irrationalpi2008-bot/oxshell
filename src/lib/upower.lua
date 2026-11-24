-- ox.upower — battery state from UPower's DisplayDevice over the system bus.
-- U.percent, U.state ("charging", "discharging", "full", ...), U.time_to_empty,
-- U.time_to_full, U.present. Fires ox.emit("upower", U).
local U = { percent = -1, state = "unknown", time_to_empty = 0, time_to_full = 0, present = false }

local states = { [0] = "unknown", "charging", "discharging", "empty", "full", "pending-charge", "pending-discharge" }
local dev = { bus = "system", dest = "org.freedesktop.UPower",
              path = "/org/freedesktop/UPower/devices/DisplayDevice",
              iface = "org.freedesktop.UPower.Device" }

local function apply(p)
  if type(p) ~= "table" then return end
  if p.Percentage then U.percent = math.floor(p.Percentage + 0.5) end
  if p.State then U.state = states[p.State] or "unknown" end
  if p.TimeToEmpty then U.time_to_empty = p.TimeToEmpty end
  if p.TimeToFull then U.time_to_full = p.TimeToFull end
  if p.IsPresent ~= nil then U.present = p.IsPresent end
  ox.emit("upower", U)
end

ox.dbus.get_all(dev, apply)
pcall(ox.dbus.watch, { bus = "system",
  rule = "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='" .. dev.path .. "'" },
  function(m) apply(m.args and m.args[2]) end)

return U
