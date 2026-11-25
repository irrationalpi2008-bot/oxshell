-- ox.network — read-only NetworkManager state over the system bus.
--   N.available     NetworkManager reachable
--   N.state         "connected" | "connecting" | "disconnecting" | "disconnected" | "asleep" | "unknown"
--   N.connectivity  "full" | "limited" | "portal" | "none" | "unknown"
--   N.wifi_enabled  radio switch
--   N.primary       { id, type ("wifi" | "ethernet" | "vpn" | raw NM type), device } or nil
--   N.wifi          { ssid, strength (0-100), frequency (MHz) } when the primary
--                   connection is wireless, else nil
--   N.refresh()     re-read everything
-- Control (callbacks optional):
--   N.set_wifi(on, fn(err))                 radio on/off
--   N.access_points(fn(list))               {ssid, strength, secure, frequency, active, path}, strongest first
--   N.scan(fn(err))                         ask the Wi-Fi device to rescan
--   N.connect_wifi(ssid, password|nil, fn(ok, output))   via nmcli; the password goes over stdin
--   N.disconnect(fn(err))                   disconnect the primary device
-- Fires ox.emit("network", N) after every (debounced) change.
local N = { available = false, state = "unknown", connectivity = "unknown", wifi_enabled = false }

local NM = "org.freedesktop.NetworkManager"
local states = { [10] = "asleep", [20] = "disconnected", [30] = "disconnecting", [40] = "connecting",
                 [50] = "connected", [60] = "connected", [70] = "connected" }
local conn = { [1] = "none", [2] = "portal", [3] = "limited", [4] = "full" }
local types = { ["802-11-wireless"] = "wifi", ["802-3-ethernet"] = "ethernet", vpn = "vpn", wireguard = "vpn" }

-- OXSHELL_NM_BUS=session points the module at a fake NetworkManager (tests)
local BUS = ox.env("OXSHELL_NM_BUS") or "system"
local function q(path, iface) return { bus = BUS, dest = NM, path = path, iface = iface } end
local function valid(p) return type(p) == "string" and p ~= "/" and p ~= "" end

local gen = 0  -- drop answers from an older refresh
local function done(g) if g == gen then ox.emit("network", N) end end

function N.refresh()
  gen = gen + 1
  local g = gen
  ox.dbus.get_all(q("/org/freedesktop/NetworkManager", NM), function(p)
    if g ~= gen then return end
    if type(p) ~= "table" then
      N.available, N.state, N.connectivity, N.primary, N.wifi = false, "unknown", "unknown", nil, nil
      return done(g)
    end
    N.available = true
    N.state = states[p.State] or "unknown"
    N.connectivity = conn[p.Connectivity] or "unknown"
    N.wifi_enabled = p.WirelessEnabled == true
    if not valid(p.PrimaryConnection) then
      N.primary, N.wifi = nil, nil
      return done(g)
    end
    ox.dbus.get_all(q(p.PrimaryConnection, NM .. ".Connection.Active"), function(a)
      if g ~= gen then return end
      if type(a) ~= "table" then N.primary, N.wifi = nil, nil; return done(g) end
      local dev = type(a.Devices) == "table" and a.Devices[1] or nil
      N.primary = { id = a.Id, type = types[a.Type] or a.Type, device = dev }
      if N.primary.type ~= "wifi" or not valid(dev) then N.wifi = nil; return done(g) end
      local w = q(dev, NM .. ".Device.Wireless"); w.prop = "ActiveAccessPoint"
      ox.dbus.get(w, function(ap)
        if g ~= gen then return end
        if not valid(ap) then N.wifi = nil; return done(g) end
        ox.dbus.get_all(q(ap, NM .. ".AccessPoint"), function(x)
          if g ~= gen then return end
          if type(x) ~= "table" then N.wifi = nil; return done(g) end
          local ssid = x.Ssid
          if type(ssid) == "table" then
            local ok, s = pcall(string.char, table.unpack(ssid))
            ssid = ok and s or ""
          end
          N.wifi = { ssid = ssid or "", strength = x.Strength or 0, frequency = x.Frequency }
          done(g)
        end)
      end)
    end)
  end)
end

local function call(path, iface, method, sig, args, cb)
  local t = q(path, iface)
  t.method, t.sig, t.args = method, sig, args
  ox.dbus.call(t, function(r, err) if cb then cb(err, r) end end)
end

function N.set_wifi(on, cb)
  call("/org/freedesktop/NetworkManager", "org.freedesktop.DBus.Properties", "Set", "ssv",
    { NM, "WirelessEnabled", on and true or false }, function(err) if cb then cb(err) end; ox.timer(100, N.refresh) end)
end

-- the first Wi-Fi device (DeviceType 2)
local function wifi_device(cb)
  call("/org/freedesktop/NetworkManager", NM, "GetDevices", "", {}, function(err, r)
    local devs = (not err and r and r[1]) or {}
    local i = 0
    local function next_dev()
      i = i + 1
      local d = devs[i]
      if not d then return cb(nil) end
      local t = q(d, NM .. ".Device")
      t.prop = "DeviceType"
      ox.dbus.get(t, function(v)
        if v == 2 then cb(d) else next_dev() end
      end)
    end
    next_dev()
  end)
end

function N.scan(cb)
  wifi_device(function(d)
    if not d then return cb and cb("no wifi device") end
    call(d, NM .. ".Device.Wireless", "RequestScan", "a{sv}", { {} }, function(err) if cb then cb(err) end end)
  end)
end

function N.access_points(cb)
  wifi_device(function(d)
    if not d then return cb({}) end
    call(d, NM .. ".Device.Wireless", "GetAllAccessPoints", "", {}, function(err, r)
      local aps = (not err and r and r[1]) or {}
      local out, pending, active = {}, #aps, N.wifi and N.wifi.ssid
      if pending == 0 then return cb(out) end
      for _, ap in ipairs(aps) do
        ox.dbus.get_all(q(ap, NM .. ".AccessPoint"), function(x)
          if type(x) == "table" then
            local ssid = x.Ssid
            if type(ssid) == "table" then
              local ok, s = pcall(string.char, table.unpack(ssid)); ssid = ok and s or ""
            end
            if ssid and ssid ~= "" then
              out[#out + 1] = { ssid = ssid, strength = x.Strength or 0, frequency = x.Frequency, path = ap,
                                secure = (x.Flags or 0) ~= 0 or (x.WpaFlags or 0) ~= 0 or (x.RsnFlags or 0) ~= 0,
                                active = ssid == active }
            end
          end
          pending = pending - 1
          if pending == 0 then
            -- strongest entry per SSID
            local best = {}
            for _, a in ipairs(out) do if not best[a.ssid] or best[a.ssid].strength < a.strength then best[a.ssid] = a end end
            local list = {}
            for _, a in pairs(best) do list[#list + 1] = a end
            table.sort(list, function(a, b) return a.strength > b.strength end)
            cb(list)
          end
        end)
      end
    end)
  end)
end

function N.connect_wifi(ssid, password, cb)
  local argv = { "nmcli", "--wait", "20", "device", "wifi", "connect", ssid }
  if password then table.insert(argv, 2, "--ask") end
  local out = {}
  local id = ox.spawn(argv, { stdin = password ~= nil,
    line = function(l) out[#out + 1] = l end,
    exit = function(code) if cb then cb(code == 0, table.concat(out, "\n")) end; N.refresh() end })
  if password then ox.send(id, password .. "\n"); ox.close_stdin(id) end
end

function N.disconnect(cb)
  local dev = N.primary and N.primary.device
  if not dev then return cb and cb("not connected") end
  call(dev, NM .. ".Device", "Disconnect", "", {}, function(err) if cb then cb(err) end; ox.timer(100, N.refresh) end)
end

N.refresh()
local later = ox.debounce(300, N.refresh)
pcall(ox.dbus.watch, { bus = BUS, rule = "type='signal',sender='" .. NM .. "'" }, function() later() end)

return N
