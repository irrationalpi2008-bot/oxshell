-- ox.cliphist — clipboard history over wlr-data-control (no cliphist / wl-paste processes).
--
--   local H = require("ox.cliphist").start{ max = 100, file = "~/.local/state/oxshell/cliphist.json",
--                                           primary = false, max_bytes = 65536 }
--   H.items                 {{text, time, pinned}, ...} newest first (pinned entries survive clear / max)
--   H.copy(i)               put item i back on the clipboard (and move it to the top)
--   H.remove(i)  H.pin(i, on)  H.clear()  H.search(query) -> items (case-insensitive substring)
--   H.stop()                events: ox.on("cliphist", fn(H))
-- Text only. Copies marked by password managers (x-kde-passwordManagerHint = secret) are never recorded;
-- `ignore = fn(text, mimes) -> true` skips more. The history is saved atomically on every change.
local H = { items = {} }
local o = { max = 100, max_bytes = 65536 }
local running = false
local function path() return o.file and tostring(o.file):gsub("^~", ox.env("HOME") or "~") end

local function save()
  local p = path()
  if p then ox.write(p, ox.json.encode({ items = H.items })) end
  ox.emit("cliphist", H)
end

local function trim()
  -- drop the oldest unpinned entries beyond max
  local n = 0
  for i = 1, #H.items do if not H.items[i].pinned then n = n + 1 end end
  local i = #H.items
  while n > o.max and i >= 1 do
    if not H.items[i].pinned then table.remove(H.items, i); n = n - 1 end
    i = i - 1
  end
end

function H._add(text, now)
  if type(text) ~= "string" or text == "" or not text:find("%S") then return false end
  if #text > o.max_bytes then return false end
  local pinned = false
  for i = #H.items, 1, -1 do
    if H.items[i].text == text then pinned = H.items[i].pinned or false; table.remove(H.items, i) end
  end
  table.insert(H.items, 1, { text = text, time = now or os.time(), pinned = pinned or nil })
  trim()
  save()
  return true
end

local SENSITIVE = { ["x-kde-passwordManagerHint"] = true }
function H._on_change(e)
  if not running or type(e) ~= "table" then return end
  if e.primary and not o.primary then return end
  local mimes = e.mimes or {}
  for _, m in ipairs(mimes) do if SENSITIVE[m] then return end end
  local text_ok = false
  for _, m in ipairs(mimes) do if m:match("^text/plain") or m == "UTF8_STRING" or m == "STRING" or m == "TEXT" then text_ok = true end end
  if not text_ok then return end
  ox.clipboard.get(function(text)
    if text and not (o.ignore and o.ignore(text, mimes)) then H._add(text) end
  end, { primary = e.primary })
end

function H.copy(i)
  local it = H.items[i]
  if not it then return false end
  ox.clipboard.set(it.text)
  table.remove(H.items, i)
  table.insert(H.items, 1, it)
  save()
  return true
end
function H.remove(i) if H.items[i] then table.remove(H.items, i); save() end end
function H.pin(i, on) if H.items[i] then H.items[i].pinned = on and true or nil; save() end end
function H.clear()
  local keep = {}
  for _, it in ipairs(H.items) do if it.pinned then keep[#keep + 1] = it end end
  H.items = keep
  save()
end
function H.search(q)
  q = tostring(q or ""):lower()
  if q == "" then return H.items end
  local out = {}
  for _, it in ipairs(H.items) do if it.text:lower():find(q, 1, true) then out[#out + 1] = it end end
  return out
end

local subscribed = false
function H.start(opts)
  for k, v in pairs(opts or {}) do o[k] = v end
  local p = path()
  if p then
    local d = ox.json.decode(ox.read(p) or "")
    if type(d) == "table" and type(d.items) == "table" then H.items = d.items end
  end
  running = true
  if not subscribed then
    subscribed = true
    ox.on("clipboard", H._on_change)
  end
  ox.clipboard.watch()
  return H
end
function H.stop() running = false end
return H
