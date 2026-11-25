-- ox.wallpaper — wallpapers on the background layer of every screen, with transitions (like swww / hyprpaper).
--
--   local W = require("ox.wallpaper")
--   W.set("~/Pictures/a.jpg", { transition = "fade" | "wipe" | "grow" | "slide" | "none", duration = 700,
--                               fit = "cover" | "contain", bg = "#000000", screen = "all" })
--   W.current, W.busy        W.restore()   (with W.state_file set, the last wallpaper comes back at startup)
--   events: ox.on("wallpaper", fn(path))
-- One lazy background panel per screen: idle wallpapers cost no redraws and keep no back buffer.
local W = { current = nil, busy = false, state_file = nil }
local prev, t, panel, o = nil, 1, nil, {}
local cancel

local function draw_img(ui, src, alpha, x, w, h)
  if not src then return end
  if (o.fit or "cover") == "contain" then
    local iw, ih = ox.image_size(src)
    if iw and ih and iw > 0 and ih > 0 then
      local s = math.min(w / iw, h / ih)
      ui:image(x + (w - iw * s) / 2, (h - ih * s) / 2, iw * s, ih * s, src, { opacity = alpha })
    end
  else
    ui:image(x, 0, w, h, src, { cover = true, cache = true, opacity = alpha })
  end
end

local function draw(ui)
  local w, h = ui.w, ui.h
  ui:rect(0, 0, w, h, o.bg or "#000000")
  local kind = o.transition or "fade"
  if not prev or t >= 1 or kind == "none" then
    draw_img(ui, W.current, 1, 0, w, h)
    return
  end
  if kind == "slide" then
    draw_img(ui, prev, 1, -w * t, w, h)
    draw_img(ui, W.current, 1, w * (1 - t), w, h)
    return
  end
  draw_img(ui, prev, 1, 0, w, h)
  if kind == "wipe" then
    ui:push_clip(0, 0, w * t, h)
    draw_img(ui, W.current, 1, 0, w, h)
    ui:pop_clip()
  elseif kind == "grow" then
    local r = math.max(1, t * math.sqrt(w * w + h * h) / 2)
    ui:push_clip(w / 2 - r, h / 2 - r, 2 * r, 2 * r, r)
    draw_img(ui, W.current, 1, 0, w, h)
    ui:pop_clip()
  else
    draw_img(ui, W.current, t, 0, w, h)
  end
end

local function ensure_panel()
  if panel then return end
  panel = ox.panel{ anchor = "top bottom left right", layer = "background", exclusive = false, keyboard = "none",
                    namespace = "oxshell-wallpaper", screen = o.screen or "all", lazy = true, draw = draw }
end

function W.set(path, opts)
  for k, v in pairs(opts or {}) do o[k] = v end
  path = tostring(path or ""):gsub("^~", ox.env("HOME") or "~")
  ensure_panel()
  if path == W.current then return end
  prev, W.current = W.current, path
  if W.state_file then ox.write((W.state_file:gsub("^~", ox.env("HOME") or "~")), path) end
  ox.emit("wallpaper", path)
  if cancel then cancel() end
  if not prev or (o.transition or "fade") == "none" then
    t, W.busy = 1, false
    panel:redraw()
    return
  end
  t, W.busy = 0, true
  cancel = ox.animate(o.duration or 700, function(k)
    t = k
    panel:redraw()
  end, { ease = ox.ease.in_out_cubic, done = function()
    cancel, prev, W.busy, t = nil, nil, false, 1
    panel:redraw()
  end })
end

function W.restore(opts)
  local f = W.state_file and ox.read((W.state_file:gsub("^~", ox.env("HOME") or "~")))
  if f and f ~= "" then W.set(ox.trim(f), opts) end
  return f ~= nil
end

W._draw = draw
return W
