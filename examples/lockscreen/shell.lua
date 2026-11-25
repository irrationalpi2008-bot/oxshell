-- Lock screen over a blurred screenshot of each output.
--   oxshell -p examples/lockscreen            then: oxshell -p examples/lockscreen msg lock now
-- (bind the msg command to a key, call it from your idle handler, or run
--  `loginctl lock-session`)
ox.font("sans", 14)
local C = { fg = "#e6e6e6", dim = "#9aa0a6", err = "#ff6b6b", accent = "#8ab4f8" }
ox.theme.accent, ox.theme.fg, ox.theme.bg, ox.theme.track = C.accent, C.fg, "#00000066", "#ffffff33"

local field = { text = "" }
local status, busy

local function lock_now()
  -- capture every output first (small + blurred: ~0.5 MB per 1080p output)
  local outs, pending = ox.outputs(), 0
  local function go()
    pending = pending - 1
    if pending > 0 then return end
    field.text, field.cursor, status, busy = "", 0, nil, false
    ox.lock{
      key = function(name, text, mods)
        if busy then return end
        ox.textedit(field, name, text, mods, { on_submit = function()
          busy, status = true, "checking…"
          ox.authenticate(field.text, function(ok, err)
            busy = false
            if ok then ox.unlock() else status = err or "wrong password"; field.text, field.cursor = "", 0 end
          end)
        end, on_cancel = function() field.text, field.cursor = "", 0 end })
      end,
      draw = function(ui)
        if not ui:image(0, 0, ui.w, ui.h, "lockbg:" .. ui.output, { cover = true, cache = true }) then
          ui:rect(0, 0, ui.w, ui.h, "#101010")
        end
        ui:rect(0, 0, ui.w, ui.h, "#00000055")
        local cx, cy = ui.w / 2, ui.h / 2
        local tw = ui:measure(ox.time("%H:%M"), { size = 64, bold = true })
        ui:text(cx - tw / 2, cy - 140, ox.time("%H:%M"), { size = 64, bold = true, color = C.fg })
        local d = ox.time("%A, %d %B")
        ui:text(cx - ui:measure(d, { size = 16 }) / 2, cy - 50, d, { size = 16, color = C.dim })
        local masked = { text = string.rep("•", ox.te.len(field.text)), cursor = field.cursor }
        ox.textfield(ui, cx - 140, cy, 280, 36, masked, { placeholder = "password", bg = "#00000066", color = C.fg })
        if status then
          ui:text(cx - ui:measure(status, { size = 12 }) / 2, cy + 48, status, { size = 12, color = busy and C.dim or C.err })
        end
      end,
    }
  end
  if #outs == 0 then pending = 1; return go() end
  for _, o in ipairs(outs) do
    pending = pending + 1
    ox.screenshot(o, { scale = 0.25, blur = 10, key = "lockbg:" .. o }, function() go() end)
  end
end

ox.on("unlocked", function()
  for _, o in ipairs(ox.outputs()) do ox.forget_image("lockbg:" .. o) end
end)
ox.every(1000, function() end) -- clock
ox.ipc("lock", { now = lock_now })
-- `loginctl lock-session`, lock-before-sleep and friends go through logind
local session = require("ox.session")
ox.on("session-lock", function() lock_now() end)
