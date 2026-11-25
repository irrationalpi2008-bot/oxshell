---@meta ox.bluetooth
---@class ox.bluetooth
---@field available boolean
---@field powered boolean
---@field adapter table|nil {path, name, address, powered, discovering}
---@field devices table[]
local M = {}
function M.refresh() end
---@return table[]
function M.connected() end
function M.set_powered(on, cb) end
function M.scan(on, cb) end
function M.connect(device, cb) end
function M.disconnect(device, cb) end
function M.pair(device, cb) end
function M.trust(device, on, cb) end
function M.forget(device, cb) end
return M
