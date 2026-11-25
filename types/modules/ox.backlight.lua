---@meta ox.backlight
---@class ox.backlight
---@field available boolean
---@field device string|nil
---@field percent number -1 when unavailable
---@field raw integer
---@field max integer
local M = {}
function M.set(pct) end
function M.change(delta_pct) end
function M.refresh() end
return M
