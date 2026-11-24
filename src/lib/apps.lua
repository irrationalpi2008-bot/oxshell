-- ox.apps — freedesktop desktop entries.
--   A.list() -> { {name, generic, comment, icon, exec, terminal, path, id, keywords, categories}... } sorted by name
--   A.launch(entry, { terminal = {"kitty"} })
local A = {}

local function dirs()
  local home = ox.env("HOME") or ""
  local d = { (ox.env("XDG_DATA_HOME") or (home .. "/.local/share")) .. "/applications" }
  for x in (ox.env("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"):gmatch("[^:]+") do
    d[#d + 1] = x .. "/applications"
  end
  return d
end

local function parse(path)
  local src = ox.read(path)
  if not src then return nil end
  local e, main = {}, false
  for line in src:gmatch("[^\n]+") do
    local sec = line:match("^%[(.+)%]")
    if sec then
      if main then break end
      main = sec == "Desktop Entry"
    elseif main then
      local k, v = line:match("^([%w%-]+)%s*=%s*(.*)$")
      if k and e[k] == nil then e[k] = v end
    end
  end
  if e.Type ~= "Application" or e.NoDisplay == "true" or e.Hidden == "true" or not e.Exec or not e.Name then
    return nil
  end
  return e
end

function A.list()
  local seen, out = {}, {}
  local function scan(dir, prefix)
    for _, f in ipairs(ox.ls(dir)) do
      local p = dir .. "/" .. f
      if f:match("%.desktop$") then
        local id = prefix .. f
        if not seen[id] then
          seen[id] = true
          local e = parse(p)
          if e then
            out[#out + 1] = {
              id = id, name = e.Name, generic = e.GenericName or "", comment = e.Comment or "",
              icon = e.Icon, exec = e.Exec, terminal = e.Terminal == "true", path = e.Path,
              keywords = e.Keywords or "", categories = e.Categories or "",
            }
          end
        end
      elseif not f:find("%.") and #prefix < 40 then
        scan(p, prefix .. f .. "-")
      end
    end
  end
  for _, d in ipairs(dirs()) do scan(d, "") end
  table.sort(out, function(a, b) return a.name:lower() < b.name:lower() end)
  return out
end

function A.launch(e, o)
  o = o or {}
  local cmd = e.exec:gsub("%%[fFuUdDnNickvm]", ""):gsub("%%%%", "%%")
  if e.terminal then
    local t = o.terminal or { "kitty" }
    local argv = {}
    for _, a in ipairs(t) do argv[#argv + 1] = a end
    argv[#argv + 1] = "sh"; argv[#argv + 1] = "-c"; argv[#argv + 1] = cmd
    ox.exec(argv)
  elseif e.path and e.path ~= "" then
    ox.exec({ "sh", "-c", 'cd "$1" && exec ' .. cmd, "sh", e.path })
  else
    ox.exec({ "sh", "-c", "exec " .. cmd })
  end
end

return A
