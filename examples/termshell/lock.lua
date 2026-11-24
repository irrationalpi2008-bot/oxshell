-- Lock screen (ext-session-lock + PAM), styled as a tty login prompt.
local T = require("theme")
local S = require("sys")

local L = { pw = "", status = "", busy = false, locked = false, fails = 0 }

local function draw(ui)
  local c = T.c
  ui:rect(0, 0, ui.w, ui.h, c.bg)
  for y = 0, ui.h - 1, 3 do ui:rect(0, y, ui.w, 1, "#00000047") end

  local x = math.floor(ui.w / 2 - 260)
  local y = math.floor(ui.h / 2 - 140)
  local _, ch = ui:measure("00:00", { size = 96, bold = true })
  ui:text(x, y, os.date("%H:%M"), { size = 96, bold = true, color = c.accent })
  y = y + ch
  ui:text(x, y, os.date("%A, %d %B %Y"):lower(), { size = 16, color = c.dim })
  y = y + 48

  local f = { size = 15, color = c.fg }
  local _, lh = ui:measure("M", f)
  ui:text(x, y, string.format("%s %s (tty1)", S.os:lower(), S.host), { size = 15, color = c.dim })
  y = y + lh + 10
  local w = ui:text(x, y, S.host .. " login: ", { size = 15, color = c.accent2 })
  ui:text(x + w, y, S.user, f)
  y = y + lh + 4
  w = ui:text(x, y, "password: ", { size = 15, color = c.accent2 })
  local stars = string.rep("•", utf8.len(L.pw) or 0)
  local sw = ui:text(x + w, y, stars, { size = 15, color = c.fg })
  if T.blink and not L.busy then ui:rect(x + w + sw + 1, y + 2, 9, lh - 4, c.accent) end
  y = y + lh + 14
  if L.busy then
    ui:text(x, y, "authenticating…", { size = 14, color = c.dim })
  elseif L.status ~= "" then
    ui:text(x, y, L.status, { size = 14, color = c.urgent })
  end
end

local function submit()
  if L.busy then return end
  L.busy = true
  local pw = L.pw
  L.pw = ""
  ox.authenticate(pw, function(ok, err)
    L.busy = false
    if ok then
      L.status, L.fails = "", 0
      ox.unlock()
    else
      L.fails = L.fails + 1
      L.status = "Login incorrect" .. (err and err ~= "" and (" (" .. err .. ")") or "")
    end
  end)
end

local function key(k, text, mods)
  if k == "Return" or k == "KP_Enter" then submit()
  elseif k == "Escape" or (mods.ctrl and k == "u") then L.pw = ""
  elseif k == "BackSpace" then
    if #L.pw > 0 then L.pw = L.pw:sub(1, (utf8.offset(L.pw, -1) or 1) - 1) end
  elseif text and text ~= "" and not mods.ctrl and not mods.alt then
    L.pw = L.pw .. text
  end
end

function L.lock()
  if L.locked then return end
  L.pw, L.status, L.busy = "", "", false
  ox.lock{ draw = draw, key = key }
end

ox.on("locked", function() L.locked = true end)
ox.on("unlocked", function() L.locked = false; L.pw = "" end)
ox.on("lock-failed", function(e) L.locked = false; io.stderr:write("termshell: lock failed\n") end)

return L
