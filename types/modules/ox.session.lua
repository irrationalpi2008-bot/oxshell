---@meta ox.session
---@class ox.session
local M = {}
---@param cb? fun(ok: boolean, err?: string)
function M.lock(cb) end
function M.logout(cb) end
function M.suspend(cb) end
function M.hibernate(cb) end
function M.hybrid_sleep(cb) end
function M.reboot(cb) end
function M.poweroff(cb) end
---@param cb fun(can: table<string, string>)
function M.can(cb) end
return M
