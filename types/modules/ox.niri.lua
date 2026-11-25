---@meta ox.niri
---@class ox.niri
---@field layouts string[]   keyboard layout names
---@field layout_idx integer  0-based, like niri
---@field workspaces table[]
---@field windows table[]
---@field focused table|nil
---@field overview boolean
local M = {}
---@return string
function M.title() end
---@return string
function M.app_id() end
function M.action(...) end
---@param req table|string @param fn? fun(reply: any)
function M.request(req, fn) end
function M.focus_workspace(idx) end
---@return table[]
function M.on_output(name) end
---@return string current keyboard layout name
function M.layout() end
---@param what? "next"|"prev"|integer
function M.switch_layout(what) end
return M
