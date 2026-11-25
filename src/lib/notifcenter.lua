-- ox.notifcenter — a notification centre on top of ox.services.notifications().
--
--   local N = require("ox.notifcenter").start{ max = 100, timeout = 5000, popups = 3 }
--   N.history     newest first: notifications as delivered (see ox.on("notification")) + .read
--   N.popups      the ones to show as popups right now (expire after their timeout; critical ones stay)
--   N.dnd         do not disturb: no popups (critical ones still pop up unless N.dnd == "all")
--   N.unread      count of unread history entries
--   N.dismiss(id)  N.dismiss_popup(id)  N.invoke(id, key)  N.reply(id, text)  N.clear()  N.mark_read()  N.set_dnd(v)
--   N.groups()    {{app, items = {...}}, ...} history grouped by app, most recent group first
--   events: ox.on("notifcenter", fn(N))
-- Replacements (same id, or the same stack_tag for OSD-style notifications) update in place; transient
-- notifications never enter the history; notifications closed by their sender disappear.
local N = { history = {}, popups = {}, dnd = false, unread = 0 }
local o = { max = 100, timeout = 5000, popups = 3 }
local timers = {}

local function changed()
  local n = 0
  for _, it in ipairs(N.history) do if not it.read then n = n + 1 end end
  N.unread = n
  ox.emit("notifcenter", N)
end

local function remove_from(list, pred)
  for i = #list, 1, -1 do if pred(list[i]) then table.remove(list, i) end end
end

local function unpop(id)
  remove_from(N.popups, function(p) return p.id == id end)
  if timers[id] then ox.cancel(timers[id]); timers[id] = nil end
end

local function expire(n)
  if timers[n.id] then ox.cancel(timers[n.id]) end
  timers[n.id] = nil
  if n.urgency == 2 or n.resident then return end   -- critical / resident stay until dismissed
  if n.timeout == 0 then return end                  -- the spec's "never expire"
  local ms = (n.timeout and n.timeout > 0) and n.timeout or o.timeout
  timers[n.id] = ox.timer(ms, function()
    timers[n.id] = nil
    unpop(n.id)
    if n.transient then ox.services.notification_closed(n.id, 1) end
    changed()
  end)
end

function N._on_notification(n)
  if type(n) ~= "table" then return end
  -- replace in place: the same id (n.replaces) or the same stack tag
  local function same(it) return it.id == n.id or (n.replaces and n.replaces ~= 0 and it.id == n.replaces)
    or (n.stack_tag and n.stack_tag ~= "" and it.stack_tag == n.stack_tag and it.app == n.app) end
  for _, it in ipairs(N.popups) do if same(it) and it.id ~= n.id then unpop(it.id); break end end
  remove_from(N.popups, same)
  remove_from(N.history, same)
  if not n.transient then
    table.insert(N.history, 1, n)
    while #N.history > o.max do table.remove(N.history) end
  end
  local critical = n.urgency == 2
  if not N.dnd or (critical and N.dnd ~= "all") then
    table.insert(N.popups, 1, n)
    while #N.popups > o.popups do
      local old = table.remove(N.popups)
      if timers[old.id] then ox.cancel(timers[old.id]); timers[old.id] = nil end
      if old.transient then ox.services.notification_closed(old.id, 1) end   -- not in the history either
    end
    expire(n)
  end
  changed()
end

function N._on_close(e)
  local id = type(e) == "table" and e.id or e
  unpop(id)
  remove_from(N.history, function(it) return it.id == id end)
  changed()
end

function N.dismiss_popup(id) unpop(id); changed() end
function N.dismiss(id)
  unpop(id)
  remove_from(N.history, function(it) return it.id == id end)
  ox.services.notification_closed(id, 2)
  changed()
end
-- answer a notification that has inline_reply = true (chat apps); it is done afterwards
function N.reply(id, text)
  ox.services.notification_reply(id, tostring(text or ""))
  N.dismiss(id)
end
function N.invoke(id, key)
  ox.services.notification_action(id, key or "default")
  -- resident notifications stay after an action (spec); everything else is done
  for _, it in ipairs(N.history) do if it.id == id and it.resident then unpop(id); changed(); return end end
  for _, it in ipairs(N.popups) do if it.id == id and it.resident then unpop(id); changed(); return end end
  N.dismiss(id)
end
function N.clear()
  for _, it in ipairs(N.history) do ox.services.notification_closed(it.id, 2) end
  for id in pairs(timers) do ox.cancel(timers[id]) end
  timers, N.history, N.popups = {}, {}, {}
  changed()
end
function N.mark_read() for _, it in ipairs(N.history) do it.read = true end; changed() end
function N.set_dnd(v)
  N.dnd = v
  if v then
    -- going quiet hides what is showing (critical ones too when "all")
    remove_from(N.popups, function(p)
      local drop = v == "all" or p.urgency ~= 2
      if drop then
        if timers[p.id] then ox.cancel(timers[p.id]); timers[p.id] = nil end
        if p.transient then ox.services.notification_closed(p.id, 1) end
      end
      return drop
    end)
  end
  changed()
end
function N.groups()
  local out, by = {}, {}
  for _, it in ipairs(N.history) do
    local app = it.app ~= "" and it.app or "other"
    local g = by[app]
    if not g then g = { app = app, items = {} }; by[app] = g; out[#out + 1] = g end
    g.items[#g.items + 1] = it
  end
  return out
end

local started = false
function N.start(opts)
  for k, v in pairs(opts or {}) do o[k] = v end
  if not started then
    started = true
    N.bus = ox.services.notifications()
    ox.on("notification", N._on_notification)
    ox.on("notification-close", N._on_close)
  end
  return N
end
return N
