---@meta ox.cliphist
---@class ox.cliphist
---@field items {text: string, time: integer, pinned?: boolean}[]
local H = {}
---@param o? {max?: integer, file?: string, primary?: boolean, max_bytes?: integer, ignore?: fun(text: string, mimes: string[]): boolean}
---@return ox.cliphist
function H.start(o) end
function H.stop() end
---@return boolean
function H.copy(i) end
function H.remove(i) end
function H.pin(i, on) end
function H.clear() end
---@return {text: string, time: integer, pinned?: boolean}[]
function H.search(q) end
return H
