-- ox.sysinfo — system monitor data from /proc and /sys (no external tools).
--
--   local S = require("ox.sysinfo")
--   S.start{ interval = 2000, history = 60, disks = { "/", "~" }, net = nil }   -- or S.sample() once
--   ox.on("sysinfo", function(S) ... end)            -- after every sample
--
-- Fields (filled by the first sample; CPU and network rates need two):
--   S.cpu          total CPU busy %, 0..100           S.cores    per-core busy %
--   S.mem          {total, used, available, percent}   (bytes; "used" = total - available)
--   S.swap         {total, used, percent}
--   S.load         {1-, 5-, 15-minute load averages}   S.uptime   seconds
--   S.net          {rx_rate, tx_rate (bytes/s, all interfaces but lo), ifaces = {name = {rx, tx, rx_rate, tx_rate}}}
--   S.disks        {[path] = {total, used, avail, percent}}
--   S.temps        {{name, label, value °C}, ...}      S.cpu_temp best guess for the CPU package (°C) or nil
--   S.history      {cpu = {...}, mem = {...}, rx = {...}, tx = {...}} last `history` samples, oldest first
-- Helpers: S.human(bytes) -> "1.2 GiB", S.rate(bytes_per_s) -> "340 KiB/s",
-- S.parse_stat / parse_meminfo / parse_netdev / parse_loadavg (pure, for tests).
local S = {
  cpu = 0, cores = {}, mem = { total = 0, used = 0, available = 0, percent = 0 },
  swap = { total = 0, used = 0, percent = 0 }, load = { 0, 0, 0 }, uptime = 0,
  net = { rx_rate = 0, tx_rate = 0, ifaces = {} }, disks = {}, temps = {}, cpu_temp = nil,
  history = { cpu = {}, mem = {}, rx = {}, tx = {} },
}

-- "cpu  1 2 3 4 5 6 7 8 ..." -> { total = {busy, all}, cores = {{busy, all}, ...} }
function S.parse_stat(text)
  local out = { cores = {} }
  for line in (text or ""):gmatch("[^\n]+") do
    local name, rest = line:match("^(cpu%d*)%s+(.*)$")
    if name then
      local v = {}
      for n in rest:gmatch("%d+") do v[#v + 1] = tonumber(n) end
      -- user nice system idle iowait irq softirq steal (guest is already in user)
      local idle = (v[4] or 0) + (v[5] or 0)
      local all = 0
      for i = 1, math.min(8, #v) do all = all + v[i] end
      local e = { busy = all - idle, all = all }
      if name == "cpu" then out.total = e else out.cores[tonumber(name:sub(4)) + 1] = e end
    end
  end
  return out
end

function S.parse_meminfo(text)
  local kv = {}
  for k, v in (text or ""):gmatch("([%w_()]+):%s+(%d+)") do kv[k] = tonumber(v) * 1024 end
  local total = kv.MemTotal or 0
  local avail = kv.MemAvailable or ((kv.MemFree or 0) + (kv.Buffers or 0) + (kv.Cached or 0))
  local st, sf = kv.SwapTotal or 0, kv.SwapFree or 0
  return {
    mem = { total = total, available = avail, used = math.max(0, total - avail),
            percent = total > 0 and (total - avail) / total * 100 or 0 },
    swap = { total = st, used = math.max(0, st - sf), percent = st > 0 and (st - sf) / st * 100 or 0 },
  }
end

-- /proc/net/dev -> { name = {rx = bytes, tx = bytes} }
function S.parse_netdev(text)
  local out = {}
  for line in (text or ""):gmatch("[^\n]+") do
    local name, rest = line:match("^%s*([^:%s]+):%s*(.*)$")
    if name then
      local v = {}
      for n in rest:gmatch("%d+") do v[#v + 1] = tonumber(n) end
      if #v >= 9 then out[name] = { rx = v[1], tx = v[9] } end
    end
  end
  return out
end

function S.parse_loadavg(text)
  local a, b, c = (text or ""):match("^(%S+)%s+(%S+)%s+(%S+)")
  return { tonumber(a) or 0, tonumber(b) or 0, tonumber(c) or 0 }
end

local UNITS = { "B", "KiB", "MiB", "GiB", "TiB", "PiB" }
function S.human(n)
  n = tonumber(n) or 0
  local i = 1
  while math.abs(n) >= 1024 and i < #UNITS do n = n / 1024; i = i + 1 end
  if i == 1 then return string.format("%d B", math.floor(n + 0.5)) end
  return string.format(n >= 100 and "%.0f %s" or n >= 10 and "%.1f %s" or "%.2f %s", n, UNITS[i])
end
function S.rate(n) return S.human(n) .. "/s" end

local opts = { history = 60, disks = { "/" } }
local prev_stat, prev_net, prev_t
local sensors   -- {{file, name, label}}, scanned once

local function scan_sensors()
  sensors = {}
  local base = "/sys/class/hwmon/"
  for _, h in ipairs(ox.ls(base)) do
    local dir = base .. h .. "/"
    local name = ox.trim(ox.read(dir .. "name") or h)
    for _, f in ipairs(ox.ls(dir)) do
      local idx = f:match("^temp(%d+)_input$")
      if idx then
        local label = ox.read(dir .. "temp" .. idx .. "_label")
        sensors[#sensors + 1] = { file = dir .. f, name = name, label = label and ox.trim(label) or name }
      end
    end
  end
end

-- the CPU package sensor, by driver: k10temp (AMD) Tctl/Tdie, coretemp (Intel) Package, else zenpower / cpu_thermal / acpitz
local CPU_RANK = { k10temp = 1, zenpower = 1, coretemp = 1, cpu_thermal = 2, ["cpu-thermal"] = 2, acpitz = 3 }
local function cpu_temp(temps)
  local best, rank
  for _, t in ipairs(temps) do
    local r = CPU_RANK[t.name]
    if r then
      local l = t.label:lower()
      if l:find("tctl") or l:find("tdie") or l:find("package") then r = r - 0.5 end
      if not rank or r < rank then best, rank = t.value, r end
    end
  end
  return best
end

local function push(h, v)
  h[#h + 1] = v
  while #h > opts.history do table.remove(h, 1) end
end

function S.sample()
  local now = ox.now()
  -- CPU
  local st = S.parse_stat(ox.read("/proc/stat"))
  if prev_stat and st.total and prev_stat.total then
    local function pct(a, b)
      local da = a.all - b.all
      return da > 0 and math.max(0, math.min(100, (a.busy - b.busy) / da * 100)) or 0
    end
    S.cpu = pct(st.total, prev_stat.total)
    for i, c in ipairs(st.cores) do
      local p = prev_stat.cores[i]
      S.cores[i] = p and pct(c, p) or 0
    end
    for i = #st.cores + 1, #S.cores do S.cores[i] = nil end
  end
  prev_stat = st
  -- memory
  local m = S.parse_meminfo(ox.read("/proc/meminfo"))
  S.mem, S.swap = m.mem, m.swap
  S.load = S.parse_loadavg(ox.read("/proc/loadavg"))
  S.uptime = tonumber((ox.read("/proc/uptime") or ""):match("^(%S+)")) or 0
  -- network
  local nd = S.parse_netdev(ox.read("/proc/net/dev"))
  local dt = prev_t and (now - prev_t) or 0
  local rx, tx = 0, 0
  local ifaces = {}
  for name, v in pairs(nd) do
    if name ~= "lo" and (not opts.net or opts.net[name]) then
      local p = prev_net and prev_net[name]
      local e = { rx = v.rx, tx = v.tx, rx_rate = 0, tx_rate = 0 }
      if p and dt > 0 then
        -- counters can reset (interface re-created): never report a negative rate
        e.rx_rate = math.max(0, v.rx - p.rx) / dt
        e.tx_rate = math.max(0, v.tx - p.tx) / dt
      end
      rx, tx = rx + e.rx_rate, tx + e.tx_rate
      ifaces[name] = e
    end
  end
  S.net = { rx_rate = rx, tx_rate = tx, ifaces = ifaces }
  prev_net, prev_t = nd, now
  -- disks
  S.disks = {}
  for _, path in ipairs(opts.disks or {}) do
    local v = ox.statvfs(path)
    if v and v.total > 0 then
      local used = v.total - v.free
      S.disks[path] = { total = v.total, used = used, avail = v.avail, percent = used / (used + v.avail) * 100 }
    end
  end
  -- temperatures
  if not sensors then scan_sensors() end
  S.temps = {}
  for _, s in ipairs(sensors) do
    local v = tonumber(ox.read(s.file) or "")
    if v then S.temps[#S.temps + 1] = { name = s.name, label = s.label, value = v / 1000 } end
  end
  S.cpu_temp = cpu_temp(S.temps)
  push(S.history.cpu, S.cpu)
  push(S.history.mem, S.mem.percent)
  push(S.history.rx, S.net.rx_rate)
  push(S.history.tx, S.net.tx_rate)
  ox.emit("sysinfo", S)
  return S
end

local timer
-- S.start{interval = 2000 ms, history = 60, disks = {"/"}, net = {"wlan0", ...} (default: all but lo)}
function S.start(o)
  o = o or {}
  opts.history = o.history or opts.history
  opts.disks = o.disks or opts.disks
  if o.net then
    opts.net = {}
    for _, n in ipairs(o.net) do opts.net[n] = true end
  end
  if timer then ox.cancel(timer) end
  S.sample()
  timer = ox.every(o.interval or 2000, S.sample)
  return S
end
function S.stop()
  if timer then ox.cancel(timer); timer = nil end
end
S._cpu_temp = cpu_temp
return S
