---@meta ox.network
---@class ox.network
---@field available boolean
local M = {}
function M.refresh() end
---@param cb? fun(ok: boolean, err?: string)
function M.set_wifi(on, cb) end
function M.scan(cb) end
---@param cb fun(aps: table[])
function M.access_points(cb) end
function M.connect_wifi(ssid, password, cb) end
function M.disconnect(cb) end
return M
