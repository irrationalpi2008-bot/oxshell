---@meta ox.wallpaper
---@class ox.wallpaper
---@field current string|nil
---@field busy boolean
---@field state_file string|nil   remember the last wallpaper here (W.restore() brings it back)
local W = {}
---@param o? {transition?: "fade"|"wipe"|"grow"|"slide"|"none", duration?: integer, fit?: "cover"|"contain", bg?: string, screen?: string}
function W.set(path, o) end
---@return boolean
function W.restore(o) end
return W
