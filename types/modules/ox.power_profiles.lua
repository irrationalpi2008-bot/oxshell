---@meta ox.power_profiles
---@class ox.power_profiles
---@field available boolean
---@field active string        "power-saver" | "balanced" | "performance"
---@field profiles string[]
---@field degraded string      "" or the reason performance is degraded
---@field holds {profile: string, reason: string, app: string}[]
local P = {}
---@param cb? fun(err: string|nil)
function P.set(profile, cb) end
---@param cb? fun(err: string|nil)
function P.cycle(cb) end
---@param cb? fun(cookie: integer|nil, err: string|nil)
function P.hold(profile, reason, cb) end
function P.release(cookie, cb) end
return P
