---@meta ox.notifcenter
---@class ox.notifcenter
---@field history table[]   notifications as delivered by ox.on("notification") (+ .read)
---@field popups table[]
---@field dnd boolean|"all"
---@field unread integer
local N = {}
---@param o? {max?: integer, timeout?: integer, popups?: integer}
---@return ox.notifcenter
function N.start(o) end
function N.dismiss(id) end
function N.dismiss_popup(id) end
function N.invoke(id, key) end
--- Answer a notification with inline_reply = true.
function N.reply(id, text) end
function N.clear() end
function N.mark_read() end
---@param v boolean|"all"
function N.set_dnd(v) end
---@return {app: string, items: table[]}[]
function N.groups() end
return N
