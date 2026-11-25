---@meta ox.sway
---@class ox.sway
---@field available boolean $SWAYSOCK / $I3SOCK is set
---@field workspaces {num: integer, name: string, output: string, focused: boolean, visible: boolean, urgent?: boolean}[]
---@field outputs {name: string, active: boolean}[]
---@field active_ws string|nil focused workspace name
---@field active table|nil focused window node ({name, app_id, pid, ...})
---@field mode string binding mode
local M = {}
---@param fn? fun(results: table)
function M.command(cmd, fn) end
function M.focus_workspace(n) end
---@return table[]
function M.on_monitor(output) end
---@return string
function M.title() end
---@return string
function M.class() end
return M
