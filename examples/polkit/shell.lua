-- polkit authentication agent with a dialog ("Authentication required").
--   oxshell -p examples/polkit
-- Becomes the session's polkit agent; pkexec, systemctl, GNOME Disks etc.
-- then ask for passwords here. Only one agent per session can be registered.
ox.font("sans", 12)
local C = { bg = "#1a1b26", fg = "#c0caf5", dim = "#565f89", accent = "#7aa2f7", err = "#f7768e" }
ox.theme.accent, ox.theme.fg, ox.theme.bg, ox.theme.track, ox.theme.hover = C.accent, C.fg, "#24283b", "#3b4261", "#2f354f"

-- OXSHELL_POLKIT_DRYRUN=1: don't register (for theming the dialog; feed it
-- fake requests with `oxshell -p ... msg shell eval 'ox.emit("polkit", {...})'`)
if not ox.env("OXSHELL_POLKIT_DRYRUN") then
  local ok, err = pcall(ox.services.polkit)
  if not ok then io.stderr:write("polkit agent: " .. tostring(err) .. "\n") end
end

local queue = {}       -- pending requests (polkit can send several)
local req              -- the one being shown
local field = { text = "" }
local status, busy
local me = ox.env("USER")

local dialog
local function show_next()
  req = table.remove(queue, 1)
  field.text, field.cursor, field.sel, status, busy = "", 0, nil, nil, false
  if req then
    -- authenticate as yourself if allowed, else the first listed admin
    req.user = req.users[1]
    for _, u in ipairs(req.users) do if u == me then req.user = u end end
    dialog:show()
  else
    dialog:hide()
  end
end

ox.on("polkit", function(r)
  queue[#queue + 1] = r
  if not req then show_next() end
end)
ox.on("polkit-cancel", function(e)
  if req and req.id == e.id then show_next() end
  for i, r in ipairs(queue) do if r.id == e.id then table.remove(queue, i) break end end
end)
ox.on("polkit-message", function(m) if req and req.id == m.id then status = m.text end end)
ox.on("polkit-done", function(d)
  if not req or req.id ~= d.id then return end
  busy = false
  if d.ok then show_next() else status = "Authentication failed, try again"; field.text, field.cursor = "", 0 end
end)

local function submit()
  if req and not busy and req.user then
    busy, status = true, "Authenticating…"
    ox.services.polkit_respond(req.id, req.user, field.text)
  end
end
local function cancel()
  if req then ox.services.polkit_cancel(req.id) end
  show_next()
end

dialog = ox.panel{
  namespace = "oxshell-polkit", anchor = "", width = 420, height = 210, layer = "overlay",
  keyboard = "exclusive", visible = false,
  key = function(name, text, mods)
    ox.textedit(field, name, text, mods, { on_submit = submit, on_cancel = cancel })
  end,
  draw = function(ui)
    if not req then return end
    ui:rrect(0, 0, ui.w, ui.h, 10, C.bg)
    ui:rrect(0, 0, ui.w, ui.h, 10, C.accent, 1)
    ui:image(18, 18, 32, 32, req.icon ~= "" and req.icon or "dialog-password")
    ui:text(62, 16, "Authentication required", { bold = true, size = 14, color = C.fg })
    ui:text(62, 40, req.message, { color = C.dim, wrap = ui.w - 80, size = 11 })
    ui:text(18, 96, "Password for " .. (req.user or "?"), { color = C.dim, size = 11 })
    local masked = { text = string.rep("•", ox.te.len(field.text)), cursor = field.cursor }
    ox.textfield(ui, 18, 114, ui.w - 36, 30, masked, { placeholder = "password" })
    if status then ui:text(18, 150, status, { color = busy and C.dim or C.err, size = 11 }) end
    ox.button(ui, ui.w - 196, ui.h - 40, 84, 26, { label = "Cancel", on_click = cancel })
    ox.button(ui, ui.w - 102, ui.h - 40, 84, 26, { label = "OK", bg = C.accent, color = C.bg, hover = "#89b4fa",
      on_click = submit })
  end,
}
