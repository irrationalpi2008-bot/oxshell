-- ox.sway — sway / i3 IPC ($SWAYSOCK or $I3SOCK).
-- State: S.workspaces (sorted by num), S.outputs, S.active_ws (focused workspace name),
-- S.active (focused window: {name, app_id, class}). Fires ox.emit("sway", event, data)
-- with event = "workspace" | "window" | "output" | "mode" | "binding" | "shutdown" | ...
-- S.command("workspace number 2", fn(results)), S.focus_workspace(n), S.on_monitor(output)
local S = { workspaces = {}, outputs = {}, active = nil, active_ws = nil, mode = "default" }

local path = ox.env("SWAYSOCK") or ox.env("I3SOCK")
S.available = path ~= nil

local T = { COMMAND = 0, WORKSPACES = 1, SUBSCRIBE = 2, OUTPUTS = 3, TREE = 4 }
local EVENTS = { [0] = "workspace", "output", "mode", "window", "barconfig_update", "binding", "shutdown", "tick" }

local sock
local queue = {}   -- callbacks of requests awaiting their reply, in order

local function send(ty, payload, fn)
  if not sock then return false end
  queue[#queue + 1] = fn or false
  return ox.send(sock, "i3-ipc" .. string.pack("=I4I4", #payload, ty) .. payload)
end

function S.command(cmd, fn)
  send(T.COMMAND, cmd, function(r) if fn then fn(r) end end)
end
function S.focus_workspace(n) S.command("workspace number " .. tostring(n)) end

function S.on_monitor(name)
  local out = {}
  for _, w in ipairs(S.workspaces) do
    if w.output == name or name == "" then out[#out + 1] = w end
  end
  return out
end
function S.title() return S.active and S.active.name or "" end
function S.class() return S.active and (S.active.app_id or (S.active.window_properties or {}).class) or "" end

-- the focused leaf of GET_TREE
local function focused_leaf(node)
  if node.focused then return node end
  for _, key in ipairs({ "nodes", "floating_nodes" }) do
    for _, c in ipairs(node[key] or {}) do
      local f = focused_leaf(c)
      if f then return f end
    end
  end
end

local function query()
  send(T.WORKSPACES, "", function(ws)
    if type(ws) ~= "table" then return end
    table.sort(ws, function(a, b) return (a.num or 0) < (b.num or 0) end)
    S.workspaces = ws
    for _, w in ipairs(ws) do if w.focused then S.active_ws = w.name end end
  end)
  send(T.OUTPUTS, "", function(o) if type(o) == "table" then S.outputs = o end end)
  send(T.TREE, "", function(t)
    if type(t) ~= "table" then return end
    local f = focused_leaf(t)
    S.active = (f and f.type ~= "workspace" and f.pid) and f or nil
  end)
end
local requery = ox.debounce(30, query)

local function on_frame(l)
  local ty, payload = l:match("^(%d+)\t(.*)$")
  ty = tonumber(ty)
  if not ty then return end
  local data = ox.json.decode(payload)
  if ty >= 0x80000000 then
    local name = EVENTS[ty - 0x80000000] or tostring(ty - 0x80000000)
    if name == "window" and type(data) == "table" and data.container then
      if data.change == "focus" or data.change == "title" then
        if data.change == "focus" or (S.active and S.active.id == data.container.id) then S.active = data.container end
      elseif data.change == "close" and S.active and S.active.id == data.container.id then
        S.active = nil
      end
    elseif name == "mode" and type(data) == "table" then
      S.mode = data.change or "default"
    end
    if name == "workspace" and type(data) == "table" and data.change == "focus" and type(data.current) == "table" then
      S.active_ws = data.current.name
    end
    ox.emit("sway", name, data)
    if name == "workspace" or name == "output" or name == "window" then requery() end
  else
    local fn = table.remove(queue, 1)
    if fn then fn(data) end
  end
end

local function connect()
  if not path then return end
  local ok, id = pcall(ox.socket, path, {
    i3 = true,
    line = on_frame,
    exit = function() sock, queue = nil, {}; ox.timer(2000, connect) end,
  })
  if not ok then ox.timer(2000, connect); return end
  sock = id
  send(T.SUBSCRIBE, '["workspace","window","output","mode","shutdown"]')
  query()
end

if path then connect() end
return S
