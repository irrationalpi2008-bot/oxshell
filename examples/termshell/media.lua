-- MPRIS players (native D-Bus watcher in oxshell).
local M = { players = {} }

pcall(ox.services.mpris)
ox.on("mpris", function(list) M.players = list or {} end)

function M.playing()
  for _, p in ipairs(M.players) do if p.playing then return p end end
end
function M.toggle(p) ox.services.mpris_call(p.bus, "PlayPause") end
function M.next(p) ox.services.mpris_call(p.bus, "Next") end
function M.previous(p) ox.services.mpris_call(p.bus, "Previous") end

return M
