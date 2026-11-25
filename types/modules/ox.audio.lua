---@meta ox.audio
---@class ox.AudioDevice
---@field index integer
---@field name string
---@field description string
---@field volume number 0..1.5
---@field muted boolean
---@class ox.AudioStream
---@field index integer @field app string @field name string @field icon string @field volume number @field muted boolean @field sink integer
---@class ox.audio
---@field available boolean
---@field sink ox.AudioDevice|nil
---@field source ox.AudioDevice|nil
---@field sinks ox.AudioDevice[]
---@field sources ox.AudioDevice[]
---@field streams ox.AudioStream[]
---@field watch_streams boolean
local M = {}
---@param target? "sink"|"source"|string
function M.set_volume(v, target) end
function M.change_volume(delta, target) end
function M.set_muted(m, target) end
function M.toggle_muted(target) end
function M.set_default(name) end
function M.set_stream_volume(index, v) end
function M.set_stream_muted(index, m) end
function M.move_stream(index, sink_name) end
function M.refresh() end
return M
