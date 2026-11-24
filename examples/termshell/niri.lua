-- Live niri state. Listens to `niri msg -j event-stream` and re-queries
-- workspaces / focused window (debounced) whenever anything changes.
local N = { workspaces = {}, focused = nil, overview = false }

function N.title() return N.focused and N.focused.title or "" end
function N.app_id() return N.focused and N.focused.app_id or "" end
function N.action(...) ox.exec({ "niri", "msg", "action", ... }) end
function N.focus_workspace(idx) N.action("focus-workspace", tostring(idx)) end

function N.on_output(name)
  local out = {}
  for _, w in ipairs(N.workspaces) do
    if w.output == name or name == "" then out[#out + 1] = w end
  end
  return out
end

local function query()
  ox.run({ "niri", "msg", "-j", "workspaces" }, function(s)
    local a = ox.json.decode(s)
    if type(a) ~= "table" then return end
    table.sort(a, function(x, y)
      local ox_, oy = x.output or "", y.output or ""
      if ox_ ~= oy then return ox_ < oy end
      return x.idx < y.idx
    end)
    N.workspaces = a
  end)
  ox.run({ "niri", "msg", "-j", "focused-window" }, function(s)
    local w = ox.json.decode(s)
    N.focused = type(w) == "table" and w or nil
  end)
end

local requery = ox.debounce(40, query)

local function listen()
  ox.spawn({ "niri", "msg", "-j", "event-stream" }, {
    line = function(l)
      if l:sub(1, 26) == '{"OverviewOpenedOrClosed"' then
        local e = ox.json.decode(l)
        if e then N.overview = e.OverviewOpenedOrClosed.is_open end
      end
      requery()
    end,
    exit = function() ox.timer(2000, listen) end,
  })
end

query()
listen()
return N
