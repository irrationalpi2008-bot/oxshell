---@meta ox.sysinfo
---@class ox.sysinfo.Usage
---@field total number bytes
---@field used number
---@field available? number
---@field avail? number
---@field percent number 0..100
---@class ox.sysinfo.Temp
---@field name string   hwmon driver (k10temp, coretemp, nvme, ...)
---@field label string
---@field value number  °C
---@class ox.sysinfo
---@field cpu number 0..100
---@field cores number[]
---@field mem ox.sysinfo.Usage
---@field swap ox.sysinfo.Usage
---@field load number[] 1, 5, 15 minutes
---@field uptime number seconds
---@field net {rx_rate: number, tx_rate: number, ifaces: table<string, {rx: number, tx: number, rx_rate: number, tx_rate: number}>}
---@field disks table<string, ox.sysinfo.Usage>
---@field temps ox.sysinfo.Temp[]
---@field cpu_temp number|nil
---@field history {cpu: number[], mem: number[], rx: number[], tx: number[]}
local S = {}
---@param o? {interval?: integer, history?: integer, disks?: string[], net?: string[]} @return ox.sysinfo
function S.start(o) end
function S.stop() end
---@return ox.sysinfo
function S.sample() end
---@return string
function S.human(bytes) end
---@return string
function S.rate(bytes_per_second) end
return S
