-- ox.hyprland — Hyprland IPC: requests on .socket.sock, events on .socket2.sock.
-- State: H.workspaces, H.monitors, H.active (window), H.active_ws. Fires ox.emit("hyprland", event, data).
local H = { workspaces = {}, monitors = {}, active = nil, active_ws = nil }

local sig = ox.env("HYPRLAND_INSTANCE_SIGNATURE")
local base
if sig then
  local rt = ox.env("XDG_RUNTIME_DIR") or "/tmp"
  base = ox.exists(rt .. "/hypr/" .. sig) and (rt .. "/hypr/" .. sig) or ("/tmp/hypr/" .. sig)
end
H.available = base ~= nil

-- H.request("j/workspaces", fn(decoded_or_raw))
function H.request(cmd, fn)
  if not base then return end
  ox.request(base .. "/.socket.sock", cmd, function(reply)
    if not fn then return end
    local j = reply and ox.json.decode(reply)
    fn(j ~= nil and j or reply)
  end)
end
function H.dispatch(...) H.request("dispatch " .. table.concat({ ... }, " ")) end
function H.focus_workspace(id) H.dispatch("workspace", tostring(id)) end

function H.on_monitor(name)
  local out = {}
  for _, w in ipairs(H.workspaces) do
    if w.monitor == name or name == "" then out[#out + 1] = w end
  end
  return out
end

local function query()
  H.request("j/workspaces", function(ws)
    if type(ws) ~= "table" then return end
    table.sort(ws, function(a, b) return a.id < b.id end)
    H.workspaces = ws
  end)
  if H.layout == "" then
    -- the current layout before any activelayout event: the main keyboard's active keymap
    H.request("j/devices", function(d)
      if type(d) ~= "table" or type(d.keyboards) ~= "table" then return end
      for _, k in ipairs(d.keyboards) do
        if k.main or #d.keyboards == 1 then H.layout, H.layout_keyboard = k.active_keymap or H.layout, k.name end
      end
    end)
  end
  H.request("j/monitors", function(m)
    if type(m) ~= "table" then return end
    H.monitors = m
    for _, mon in ipairs(m) do
      if mon.focused then H.active_ws = mon.activeWorkspace and mon.activeWorkspace.id end
    end
  end)
  H.request("j/activewindow", function(w) H.active = type(w) == "table" and w.address and w or nil end)
end
local requery = ox.debounce(30, query)

H.layout = ""
-- H.switch_layout("next" | "prev" | index, keyboard = "all"): hyprctl switchxkblayout
function H.switch_layout(what, kb) H.request("switchxkblayout " .. (kb or "all") .. " " .. tostring(what or "next")) end
function H.title() return H.active and H.active.title or "" end
function H.class() return H.active and H.active.class or "" end

local function listen()
  if not base then return end
  local ok = pcall(ox.socket, base .. "/.socket2.sock", {
    line = function(l)
      local ev, data = l:match("^(.-)>>(.*)$")
      if ev then
        if ev == "activewindow" then
          local class, title = data:match("^(.-),(.*)$")
          if H.active then H.active.class, H.active.title = class, title end
        elseif ev == "activelayout" then
          -- "keyboard name,layout name": H.layout is the layout of the last keyboard that switched
          local kb, name = data:match("^(.*),(.-)$")   -- layout names have no commas, keyboard names might
          H.layout, H.layout_keyboard = name or data, kb
        end
        ox.emit("hyprland", ev, data)
        requery()
      end
    end,
    exit = function() ox.timer(2000, listen) end,
  })
  if not ok then ox.timer(2000, listen) end
end

if base then query(); listen() end
return H
