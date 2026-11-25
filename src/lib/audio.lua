-- ox.audio — PipeWire / PulseAudio state and control through `pactl`
-- (event-driven: one long-running `pactl subscribe`, debounced re-reads).
--   A.available        pactl reachable
--   A.sink, A.source   default output / input: { index, name, description, volume (0..1.5), muted }
--   A.sinks, A.sources lists of the same
--   A.streams          playback streams: { index, app, name, icon, volume, muted, sink }
--   A.set_volume(v [, "sink"|"source"|name])   A.change_volume(delta [, ...])
--   A.set_muted(bool [, ...])   A.toggle_muted([...])
--   A.set_default(name)          -- sink or source name
--   A.set_stream_volume(index, v)  A.set_stream_muted(index, bool)  A.move_stream(index, sink_name)
--   A.refresh()
--   A.watch_streams = true   -- keep A.streams live (stream events are frequent
--                            -- during playback; off by default: streams are then
--                            -- only re-read with device/server changes)
-- Fires ox.emit("audio", A) after every change.
local A = { available = false, sink = nil, source = nil, sinks = {}, sources = {}, streams = {}, watch_streams = false }

local function vol(v)
  local sum, n = 0, 0
  for _, ch in pairs(v or {}) do
    local p = tonumber(tostring(ch.value_percent or ""):match("[%d%.]+"))
    if p then sum, n = sum + p, n + 1 end
  end
  return n > 0 and sum / n / 100 or 0
end

local function dev(d)
  return { index = d.index, name = d.name, description = d.description or d.name,
           volume = vol(d.volume), muted = d.mute == true }
end

-- exposed for tests: turn pactl JSON into the module's tables
function A._parse(info, sinks, sources, inputs)
  A.sinks, A.sources, A.streams = {}, {}, {}
  A.sink, A.source = nil, nil
  for _, s in ipairs(sinks or {}) do
    local d = dev(s)
    A.sinks[#A.sinks + 1] = d
    if info and s.name == info.default_sink_name then A.sink = d end
  end
  for _, s in ipairs(sources or {}) do
    -- monitors of sinks are not microphones
    if not (s.monitor_of_sink and s.monitor_of_sink ~= "n/a") and not tostring(s.name):match("%.monitor$") then
      local d = dev(s)
      A.sources[#A.sources + 1] = d
      if info and s.name == info.default_source_name then A.source = d end
    end
  end
  for _, s in ipairs(inputs or {}) do
    local p = s.properties or {}
    A.streams[#A.streams + 1] = { index = s.index, app = p["application.name"] or p["application.process.binary"] or "?",
      name = p["media.name"], icon = p["application.icon_name"], volume = vol(s.volume), muted = s.mute == true,
      sink = s.sink }
  end
  A.available = info ~= nil
end

local pending = 0
local got = {}
local function read(what, key)
  ox.run({ "pactl", "-f", "json", table.unpack(what) }, function(out, code)
    got[key] = code == 0 and ox.json.decode(out or "") or nil
    pending = pending - 1
    if pending == 0 then
      A._parse(got.info, got.sinks, got.sources, got.inputs)
      ox.emit("audio", A)
    end
  end)
end

function A.refresh()
  if pending > 0 then return end
  pending, got = 4, {}
  read({ "info" }, "info")
  read({ "list", "sinks" }, "sinks")
  read({ "list", "sources" }, "sources")
  read({ "list", "sink-inputs" }, "inputs")
end

local function target(t, kind)
  if t == nil or t == "sink" then return "@DEFAULT_SINK@", "sink" end
  if t == "source" then return "@DEFAULT_SOURCE@", "source" end
  for _, s in ipairs(A.sources) do if s.name == t then return t, "source" end end
  return t, "sink"
end
local function pct(v) return string.format("%d%%", math.floor(math.max(0, math.min(1.5, v)) * 100 + 0.5)) end
local function after() ox.timer(80, A.refresh) end

function A.set_volume(v, t)
  local name, kind = target(t)
  ox.run({ "pactl", "set-" .. kind .. "-volume", name, pct(v) }, after)
end
function A.change_volume(d, t)
  local _, kind = target(t)
  local cur = (kind == "source" and A.source or A.sink)
  A.set_volume((cur and cur.volume or 0) + d, t)
end
function A.set_muted(m, t)
  local name, kind = target(t)
  ox.run({ "pactl", "set-" .. kind .. "-mute", name, m and "1" or "0" }, after)
end
function A.toggle_muted(t)
  local name, kind = target(t)
  ox.run({ "pactl", "set-" .. kind .. "-mute", name, "toggle" }, after)
end
function A.set_default(name)
  local _, kind = target(name)
  ox.run({ "pactl", "set-default-" .. kind, name }, after)
end
function A.set_stream_volume(i, v) ox.run({ "pactl", "set-sink-input-volume", tostring(i), pct(v) }, after) end
function A.set_stream_muted(i, m) ox.run({ "pactl", "set-sink-input-mute", tostring(i), m and "1" or "0" }, after) end
function A.move_stream(i, sink) ox.run({ "pactl", "move-sink-input", tostring(i), sink }, after) end

-- `pactl subscribe` prints one line per server event; restart it if it dies.
-- Stream events (frequent while playing) only re-read the stream list.
local full_later = ox.debounce(150, A.refresh)
local streams_later = ox.debounce(250, function()
  if pending > 0 then return end
  ox.run({ "pactl", "-f", "json", "list", "sink-inputs" }, function(out, code)
    if code ~= 0 then return end
    local raw = { info = got.info, sinks = got.sinks, sources = got.sources }
    A._parse(raw.info, raw.sinks, raw.sources, ox.json.decode(out or ""))
    ox.emit("audio", A)
  end)
end)
local function subscribe()
  ox.spawn({ "pactl", "subscribe" }, {
    line = function(l)
      if l:find("sink%-input") then
        if A.watch_streams then streams_later() end
      elseif l:find("sink") or l:find("source") or l:find("server") or l:find("card") then full_later() end
    end,
    exit = function() A.available = false; ox.emit("audio", A); ox.timer(5000, subscribe) end,
  })
end
if ox.spawn then
  A.refresh()
  subscribe()
end

return A
