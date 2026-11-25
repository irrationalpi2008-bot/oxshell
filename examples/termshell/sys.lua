-- System stats. /proc and /sys are read directly from Lua (no process per
-- tick). Volume and network come from events (ox.audio: pactl subscribe;
-- ox.network: NetworkManager signals); wpctl / nmcli polling is only the
-- fallback when those services aren't there.
local S = {
  cpu = 0, mem = 0, mem_gb = 0,
  battery = -1, bat_status = "",
  volume = 0, muted = false, brightness = -1,
  net = "", net_type = "",
  uptime_sec = 0,
  user = ox.env("USER") or "user", host = "localhost",
  os = "linux", kernel = "", pkgs = "",
}

local prev_tot, prev_idle

local function first_line(p)
  local s = ox.read(p)
  return s and s:match("[^\n]*")
end

local bl_dir
for _, n in ipairs(ox.ls("/sys/class/backlight")) do
  local d = "/sys/class/backlight/" .. n
  if ox.exists(d .. "/max_brightness") then bl_dir = d; break end
end

local audio_ok, A = pcall(require, "ox.audio")
local net_ok, NM = pcall(require, "ox.network")
if audio_ok then
  ox.on("audio", function(a)
    if a.available and a.sink then
      S.volume = math.floor(a.sink.volume * 100 + 0.5)
      S.muted = a.sink.muted
    end
  end)
end
if net_ok then
  ox.on("network", function(n)
    if not n.available then return end
    local p = n.primary
    if p and n.state == "connected" then
      S.net_type = p.type
      S.net = p.id or ""   -- connection name, like nmcli's CONNECTION column
    else
      S.net, S.net_type = "", ""
    end
  end)
end

local bat_dir
for _, n in ipairs(ox.ls("/sys/class/power_supply")) do
  if n:match("^BAT") and ox.exists("/sys/class/power_supply/" .. n .. "/capacity") then
    bat_dir = "/sys/class/power_supply/" .. n; break
  end
end

function S.uptime()
  local h, m = S.uptime_sec // 3600, S.uptime_sec % 3600 // 60
  return h > 0 and string.format("%dh %dm", h, m) or string.format("%dm", m)
end

local function poll()
  local stat = first_line("/proc/stat")
  if stat then
    local v = {}
    for n in stat:gmatch("%d+") do v[#v + 1] = tonumber(n) end
    local tot = 0
    for i = 1, 8 do tot = tot + (v[i] or 0) end
    local idle = (v[4] or 0) + (v[5] or 0)
    if prev_tot and tot > prev_tot then
      S.cpu = math.floor(100 * (1 - (idle - prev_idle) / (tot - prev_tot)) + 0.5)
    end
    prev_tot, prev_idle = tot, idle
  end
  local mi = ox.read("/proc/meminfo") or ""
  local total = tonumber(mi:match("MemTotal:%s+(%d+)")) or 0
  local avail = tonumber(mi:match("MemAvailable:%s+(%d+)")) or 0
  if total > 0 then
    S.mem = math.floor(100 * (total - avail) / total + 0.5)
    S.mem_gb = (total - avail) / 1048576
  end
  if bat_dir then
    S.battery = tonumber(first_line(bat_dir .. "/capacity")) or -1
    S.bat_status = first_line(bat_dir .. "/status") or ""
  end
  S.uptime_sec = math.floor(tonumber((first_line("/proc/uptime") or "0"):match("^[%d.]+")) or 0)

  if not (audio_ok and A.available) then
    ox.run({ "wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@" }, function(out)
      local v = out:match("Volume:%s*([%d.]+)")
      if v then
        S.volume = math.floor(tonumber(v) * 100 + 0.5)
        S.muted = out:find("MUTED") ~= nil
      end
    end)
  end
  if bl_dir then
    local cur, max = tonumber(first_line(bl_dir .. "/brightness")), tonumber(first_line(bl_dir .. "/max_brightness"))
    if cur and max and max > 0 then S.brightness = math.floor(cur * 100 / max + 0.5) end
  else
    ox.run({ "brightnessctl", "-m" }, function(out)
      local b = out:match("^[^,]*,[^,]*,[^,]*,(%d+)%%")
      if b then S.brightness = tonumber(b) end
    end)
  end
end

local function net()
  if net_ok and NM.available then return end
  ox.run({ "nmcli", "-t", "-f", "TYPE,STATE,CONNECTION", "device" }, function(out)
    S.net, S.net_type = "", ""
    for _, l in ipairs(ox.lines(out)) do
      local ty, st, con = l:match("^([^:]*):([^:]*):(.*)$")
      if st == "connected" then S.net_type, S.net = ty, con; break end
    end
  end)
end

local osr = ox.read("/etc/os-release") or ""
S.os = osr:match('\nNAME="?([^"\n]+)') or osr:match('^NAME="?([^"\n]+)') or "linux"
S.host = ox.trim(ox.read("/proc/sys/kernel/hostname") or "localhost")
S.kernel = ox.trim(ox.read("/proc/sys/kernel/osrelease") or "")
ox.run("pacman -Qq 2>/dev/null | wc -l", function(out) S.pkgs = ox.trim(out); ox.emit("sys-info") end)

ox.every(2000, poll, true)
ox.every(10000, net, true)

return S
