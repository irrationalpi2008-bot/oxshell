-- ox.bluetooth — read-only BlueZ state over the system bus.
--   B.available   bluetoothd reachable and an adapter exists
--   B.powered     first adapter powered
--   B.adapter     { path, name, address, powered, discovering } or nil
--   B.devices     list of { path, name, address, icon, paired, connected, trusted,
--                           battery (0-100 or nil) }, sorted: connected first, then name
--   B.connected() list of connected devices
--   B.refresh()   re-read everything
-- Control (callbacks optional, fn(err)):
--   B.set_powered(on)  B.scan(on)  B.connect(dev)  B.disconnect(dev)
--   B.pair(dev)  B.trust(dev, on)  B.forget(dev)      dev = a B.devices entry or its path
-- Fires ox.emit("bluetooth", B) after every (debounced) change.
local B = { available = false, powered = false, adapter = nil, devices = {} }
-- OXSHELL_BLUEZ_BUS=session points the module at a fake BlueZ (tests)
local BUS = ox.env("OXSHELL_BLUEZ_BUS") or "system"

local function sort(a, b)
  if a.connected ~= b.connected then return a.connected end
  return (a.name or ""):lower() < (b.name or ""):lower()
end

local function apply(objs)
  B.adapter, B.devices = nil, {}
  if type(objs) ~= "table" then
    B.available, B.powered = false, false
    ox.emit("bluetooth", B)
    return
  end
  local batteries = {}
  for path, ifaces in pairs(objs) do
    local a = ifaces["org.bluez.Adapter1"]
    if a and (not B.adapter or path < B.adapter.path) then
      B.adapter = { path = path, name = a.Alias or a.Name, address = a.Address,
                    powered = a.Powered == true, discovering = a.Discovering == true }
    end
    local bat = ifaces["org.bluez.Battery1"]
    if bat then batteries[path] = bat.Percentage end
    local d = ifaces["org.bluez.Device1"]
    if d then
      B.devices[#B.devices + 1] = { path = path, name = d.Alias or d.Name or d.Address, address = d.Address,
        icon = d.Icon, paired = d.Paired == true, connected = d.Connected == true, trusted = d.Trusted == true }
    end
  end
  for _, d in ipairs(B.devices) do d.battery = batteries[d.path] end
  table.sort(B.devices, sort)
  B.available = B.adapter ~= nil
  B.powered = B.adapter ~= nil and B.adapter.powered
  ox.emit("bluetooth", B)
end

function B.refresh()
  ox.dbus.call({ bus = BUS, dest = "org.bluez", path = "/",
                 iface = "org.freedesktop.DBus.ObjectManager", method = "GetManagedObjects" },
    function(r) apply(r and r[1]) end)
end

function B.connected()
  local t = {}
  for _, d in ipairs(B.devices) do if d.connected then t[#t + 1] = d end end
  return t
end

local function path_of(d) return type(d) == "table" and d.path or d end
local function done(cb) return function(_, err) if cb then cb(err) end; ox.timer(100, B.refresh) end end
local function call(path, iface, method, sig, args, cb)
  ox.dbus.call({ bus = BUS, dest = "org.bluez", path = path, iface = iface, method = method, sig = sig, args = args }, done(cb))
end
local function set_prop(path, iface, prop, value, cb)
  call(path, "org.freedesktop.DBus.Properties", "Set", "ssv", { iface, prop, value }, cb)
end

function B.set_powered(on, cb)
  if B.adapter then set_prop(B.adapter.path, "org.bluez.Adapter1", "Powered", on and true or false, cb) end
end
function B.scan(on, cb)
  if B.adapter then call(B.adapter.path, "org.bluez.Adapter1", on and "StartDiscovery" or "StopDiscovery", "", {}, cb) end
end
function B.connect(d, cb) call(path_of(d), "org.bluez.Device1", "Connect", "", {}, cb) end
function B.disconnect(d, cb) call(path_of(d), "org.bluez.Device1", "Disconnect", "", {}, cb) end
function B.pair(d, cb) call(path_of(d), "org.bluez.Device1", "Pair", "", {}, cb) end
function B.trust(d, on, cb) set_prop(path_of(d), "org.bluez.Device1", "Trusted", on ~= false, cb) end
function B.forget(d, cb)
  if B.adapter then call(B.adapter.path, "org.bluez.Adapter1", "RemoveDevice", "o", { path_of(d) }, cb) end
end

B.refresh()
-- any BlueZ signal (PropertiesChanged, InterfacesAdded/Removed): re-read once things settle
local later = ox.debounce(250, B.refresh)
pcall(ox.dbus.watch, { bus = BUS, rule = "type='signal',sender='org.bluez'" }, function() later() end)

return B
