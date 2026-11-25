-- ox.backlight — screen brightness from sysfs, set through logind (no root,
-- no brightnessctl needed).
--   B.available, B.device ("amdgpu_bl1"…), B.percent (0..100), B.raw, B.max
--   B.set(pct)  B.change(delta_pct)  B.refresh()
-- Fires ox.emit("backlight", B) when the value changes (polled once a second
-- from sysfs — a read, no process; sysfs has no change notification).
local B = { available = false, percent = -1, raw = 0, max = 0 }

local dir
for _, n in ipairs(ox.ls("/sys/class/backlight")) do
  local d = "/sys/class/backlight/" .. n
  if ox.exists(d .. "/max_brightness") then dir, B.device = d, n; break end
end

local function num(p) return tonumber(((ox.read(p) or ""):match("%d+"))) end

function B.refresh()
  if not dir then return end
  local cur, max = num(dir .. "/brightness"), num(dir .. "/max_brightness")
  if not (cur and max and max > 0) then return end
  local pct = math.floor(cur * 100 / max + 0.5)
  B.available, B.max = true, max
  if cur ~= B.raw or pct ~= B.percent then
    B.raw, B.percent = cur, pct
    ox.emit("backlight", B)
  end
end

function B.set(pct)
  if not dir then return end
  pct = math.max(1, math.min(100, pct))      -- never fully off by accident
  local raw = math.floor(pct * B.max / 100 + 0.5)
  ox.dbus.call({ bus = "system", dest = "org.freedesktop.login1", path = "/org/freedesktop/login1/session/auto",
                 iface = "org.freedesktop.login1.Session", method = "SetBrightness", sig = "ssu",
                 args = { "backlight", B.device, raw } },
    function(_, err)
      if err then ox.exec({ "brightnessctl", "-q", "set", pct .. "%" }) end
      ox.timer(50, B.refresh)
    end)
end

function B.change(d) B.set((B.percent >= 0 and B.percent or 50) + d) end

B.refresh()
if dir then ox.every(1000, B.refresh) end
return B
