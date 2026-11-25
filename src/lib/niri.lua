-- ox.niri — live niri state straight from the IPC socket ($NIRI_SOCKET): one
-- persistent connection, state kept current from the event stream. Fires ox.emit("niri").
local N = { workspaces = {}, windows = {}, focused = nil, overview = false }

function N.title() return N.focused and N.focused.title or "" end
function N.app_id() return N.focused and N.focused.app_id or "" end
function N.action(...) ox.exec({ "niri", "msg", "action", ... }) end
-- raw request over the socket: N.request({ Action = { ... } }, fn(reply))
function N.request(req, fn)
  ox.request(ox.env("NIRI_SOCKET"), ox.json.encode(req) .. "\n", function(r) if fn then fn(r and ox.json.decode(r)) end end)
end
function N.focus_workspace(idx) N.action("focus-workspace", tostring(idx)) end

function N.on_output(name)
  local out = {}
  for _, w in ipairs(N.workspaces) do
    if w.output == name or name == "" then out[#out + 1] = w end
  end
  return out
end

local function sort_ws()
  table.sort(N.workspaces, function(x, y)
    local a, b = x.output or "", y.output or ""
    if a ~= b then return a < b end
    return x.idx < y.idx
  end)
end

local function ws_by_id(id)
  for _, w in ipairs(N.workspaces) do if w.id == id then return w end end
end

local function refocus()
  N.focused = nil
  for _, w in pairs(N.windows) do if w.is_focused then N.focused = w end end
end

local handlers = {
  WorkspacesChanged = function(e) N.workspaces = e.workspaces; sort_ws() end,
  WorkspaceActivated = function(e)
    local ws = ws_by_id(e.id)
    if not ws then return end
    for _, w in ipairs(N.workspaces) do
      if w.output == ws.output then w.is_active = false end
      if e.focused then w.is_focused = false end
    end
    ws.is_active = true
    if e.focused then ws.is_focused = true end
  end,
  WorkspaceActiveWindowChanged = function(e)
    local ws = ws_by_id(e.workspace_id)
    if ws then ws.active_window_id = e.active_window_id end
  end,
  WorkspaceUrgencyChanged = function(e)
    local ws = ws_by_id(e.id)
    if ws then ws.is_urgent = e.urgent end
  end,
  WindowsChanged = function(e)
    N.windows = {}
    for _, w in ipairs(e.windows) do N.windows[w.id] = w end
    refocus()
  end,
  WindowOpenedOrChanged = function(e)
    local w = e.window
    if w.is_focused then for _, o in pairs(N.windows) do o.is_focused = false end end
    N.windows[w.id] = w
    refocus()
  end,
  WindowClosed = function(e) N.windows[e.id] = nil; refocus() end,
  WindowFocusChanged = function(e)
    for id, w in pairs(N.windows) do w.is_focused = (id == e.id) end
    refocus()
  end,
  OverviewOpenedOrClosed = function(e) N.overview = e.is_open end,
  -- keyboard layouts: N.layouts {names}, N.layout_idx (0-based like niri), N.layout() -> current name
  KeyboardLayoutsChanged = function(e)
    local k = e.keyboard_layouts or {}
    N.layouts, N.layout_idx = k.names or {}, k.current_idx or 0
  end,
  KeyboardLayoutSwitched = function(e) N.layout_idx = e.idx or N.layout_idx end,
}
N.layouts, N.layout_idx = {}, 0
function N.layout() return N.layouts[(N.layout_idx or 0) + 1] or "" end
-- N.switch_layout("next" | "prev" | index): niri msg action switch-layout
function N.switch_layout(what) N.action("switch-layout", tostring(what or "next")) end

local function connect()
  local path = ox.env("NIRI_SOCKET")
  if not path then return end
  local ok, sock = pcall(ox.socket, path, {
    line = function(l)
      local e = ox.json.decode(l)
      if type(e) ~= "table" then return end
      for k, v in pairs(e) do
        local h = handlers[k]
        if h then h(v) end
        ox.emit("niri", k, v)
      end
    end,
    exit = function() ox.timer(2000, connect) end,
  })
  if ok then ox.send(sock, '"EventStream"\n') else ox.timer(2000, connect) end
end

connect()
return N
