-- ox.network — read-only NetworkManager state over the system bus.
--   N.available     NetworkManager reachable
--   N.state         "connected" | "connecting" | "disconnecting" | "disconnected" | "asleep" | "unknown"
--   N.connectivity  "full" | "limited" | "portal" | "none" | "unknown"
--   N.wifi_enabled  radio switch
--   N.primary       { id, type ("wifi" | "ethernet" | "vpn" | raw NM type), device } or nil
--   N.wifi          { ssid, strength (0-100), frequency (MHz) } when the primary
--                   connection is wireless, else nil
--   N.refresh()     re-read everything
-- Fires ox.emit("network", N) after every (debounced) change.
local N = { available = false, state = "unknown", connectivity = "unknown", wifi_enabled = false }

local NM = "org.freedesktop.NetworkManager"
local states = { [10] = "asleep", [20] = "disconnected", [30] = "disconnecting", [40] = "connecting",
                 [50] = "connected", [60] = "connected", [70] = "connected" }
local conn = { [1] = "none", [2] = "portal", [3] = "limited", [4] = "full" }
local types = { ["802-11-wireless"] = "wifi", ["802-3-ethernet"] = "ethernet", vpn = "vpn", wireguard = "vpn" }

local function q(path, iface) return { bus = "system", dest = NM, path = path, iface = iface } end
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

N.refresh()
local later = ox.debounce(300, N.refresh)
pcall(ox.dbus.watch, { bus = "system", rule = "type='signal',sender='" .. NM .. "'" }, function() later() end)

return N
