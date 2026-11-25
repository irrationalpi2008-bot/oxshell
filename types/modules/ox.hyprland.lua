---@meta ox.hyprland
---@class ox.hyprland
---@field available boolean
---@field workspaces table[]
---@field monitors table[]
---@field active table|nil
---@field active_ws integer|nil
local M = {}
---@param fn? fun(reply: any) decoded JSON for `j/…` requests
function M.request(cmd, fn) end
function M.dispatch(...) end
function M.focus_workspace(id) end
---@return table[]
function M.on_monitor(name) end
---@return string
function M.title() end
---@return string
function M.class() end
return M
