-- The menu-style panels: launcher, clipboard, session, switcher, themes, cheatsheet.
local T = require("theme")
local menu = require("menu")
local home = ox.env("HOME")

-- ── launcher (desktop entries come from the built-in ox.apps module) ───────
local apps = require("ox.apps")

local function desktop_apps()
  local out = {}
  for _, e in ipairs(apps.list()) do
    out[#out + 1] = { label = e.name, hint = e.generic ~= "" and e.generic or e.comment, entry = e, icon = e.icon }
  end
  return out
end

menu.new{
  name = "launcher", title = "run", glyph = "", prompt = "run", label_fraction = 0.4,
  footer = "⏎ launch · !cmd shell · >cmd in kitty · esc quit",
  source = desktop_apps,
  on_accept = function(item, q)
    q = ox.trim(q)
    if q:sub(1, 1) == "!" then ox.exec(q:sub(2))
    elseif q:sub(1, 1) == ">" then ox.exec({ "kitty", "--hold", "sh", "-c", q:sub(2) })
    elseif item and item.entry then apps.launch(item.entry)
    elseif q ~= "" then ox.exec(q) end
  end,
}

-- ── clipboard (cliphist) ────────────────────────────────────────────────────
menu.new{
  name = "clipboard", title = "clipboard", glyph = "", prompt = "clip", sort = false,
  label_fraction = 0.85, footer = "⏎ copy · esc quit", empty_text = "-- clipboard is empty --",
  opened = function(m)
    m:set_items({})
    ox.run({ "cliphist", "list" }, function(out)
      local items = {}
      for _, l in ipairs(ox.lines(out)) do
        if #items >= 300 then break end
        local id, rest = l:match("^(%d+)\t(.*)$")
        if id then items[#items + 1] = { label = rest:gsub("%s+", " "), hint = "#" .. id, raw = l } end
      end
      m:set_items(items)
    end)
  end,
  on_accept = function(item)
    if item then ox.exec({ "sh", "-c", 'printf "%s" "$1" | cliphist decode | wl-copy', "sh", item.raw }) end
  end,
}

-- ── session ─────────────────────────────────────────────────────────────────
menu.new{
  name = "session", title = "session", glyph = "⏻", prompt = "session", sort = false,
  box_w = 520, box_h = 300, label_fraction = 0.35,
  source = function()
    return {
      { label = "lock", hint = "ext-session-lock", lock = true },
      { label = "suspend", hint = "systemctl suspend", cmd = { "systemctl", "suspend" } },
      { label = "logout", hint = "niri msg action quit", cmd = { "niri", "msg", "action", "quit", "--skip-confirmation" } },
      { label = "reboot", hint = "systemctl reboot", cmd = { "systemctl", "reboot" } },
      { label = "poweroff", hint = "systemctl poweroff", cmd = { "systemctl", "poweroff" } },
      { label = "switch shell", hint = "shell-switcher", panel = "switcher" },
    }
  end,
  on_accept = function(item)
    if not item then return end
    if item.lock then ox.timer(150, function() require("lock").lock() end)
    elseif item.panel then ox.timer(1, function() menu.toggle(item.panel) end)
    else ox.exec(item.cmd) end
  end,
}

-- ── shell switcher ──────────────────────────────────────────────────────────
menu.new{
  name = "switcher", title = "shell-switcher", glyph = "", prompt = "switch", sort = false,
  box_w = 760, box_h = 300, label_fraction = 0.3, footer = "⏎ switch shell · esc quit",
  opened = function(m)
    m:set_items({})
    ox.run({ "bash", "-c", [[
      cur=$(basename "$(readlink -f "$HOME/.config/niri/shells/current")")
      for f in "$HOME"/shell-switcher/shells/*.sh; do
        ( source "$f" >/dev/null 2>&1; printf '%s\t%s\t%s\t%s\n' "$SHELL_ID" "$SHELL_NAME" "$SHELL_DESC" "$([ "$SHELL_ID" = "$cur" ] && echo 1)" )
      done]] }, function(out)
      local items = {}
      for _, l in ipairs(ox.lines(out)) do
        local f = ox.split(l, "\t")
        local active = (f[4] or "") ~= ""
        items[#items + 1] = { id = f[1], label = (active and "● " or "○ ") .. (f[2] or ""), hint = f[3] or "", active = active }
      end
      m:set_items(items)
    end)
  end,
  on_accept = function(item)
    if not item or item.active then return end
    ox.exec({ "setsid", "-f", "bash", "-c",
      'exec "$HOME/.local/bin/shell-switcher" switch "$1" >>"$HOME/shell-switcher/logs/switch.log" 2>&1', "bash", item.id })
  end,
}

-- ── themes ──────────────────────────────────────────────────────────────────
local function swatch(p)
  local segs = {}
  for _, k in ipairs({ "bg", "fg", "accent", "accent2", "warn", "urgent" }) do
    segs[#segs + 1] = { text = "██", color = p[k] }
  end
  return segs
end

local themes
themes = menu.new{
  name = "themes", title = "themes", glyph = "", prompt = "theme", sort = false, close_on_accept = false,
  box_w = 560, box_h = 380, label_fraction = 0.45, footer = "↑↓ preview · ⏎ apply · esc done",
  source = function()
    local items = { { header = true, label = "── palettes ──" } }
    for _, n in ipairs(T.names) do
      items[#items + 1] = { label = (n == T.current() and "● " or "○ ") .. n, hint_segs = swatch(T.palettes[n]), palette = n }
    end
    items[#items + 1] = { header = true, label = "── layout ──" }
    items[#items + 1] = { label = "wallpaper", hint = T.store.wallpaperOn and "on" or "off", toggle = "wallpaper" }
    items[#items + 1] = { label = "bar position", hint = T.store.barBottom and "bottom" or "top", toggle = "bar" }
    return items
  end,
  on_highlight = function(item) T.set_preview(item and item.palette or nil) end,
  closed = function() T.set_preview(nil) end,
  on_accept = function(item)
    if not item then return end
    if item.palette then T.set(item.palette)
    elseif item.toggle == "wallpaper" then T.toggle_wallpaper()
    elseif item.toggle == "bar" then T.cycle_bar() end
    -- refresh labels (● marker / on-off) but keep the selection
    local sel, q = themes.sel, themes.query
    themes:set_items(themes.source())
    themes.query = q
    themes.sel = sel
  end,
}

-- ── cheatsheet: `man niri-binds`, parsed from binds.kdl ─────────────────────
local binds_path = home .. "/.config/niri/shells/termshell/binds.kdl"

local function parse_binds(src)
  local out, last_comment, prev_deco = {}, "", false
  for raw in (src .. "\n"):gmatch("([^\n]*)\n") do
    local l = ox.trim(raw)
    if l:match("^//%s*[═─][═─][═─]") then
      prev_deco = true; last_comment = ""
    elseif l:sub(1, 2) == "//" then
      local c = l:gsub("^//%s*", "")
      if prev_deco and c ~= "" then out[#out + 1] = { header = true, label = "── " .. c:lower() .. " ──" }
      elseif c ~= "" and not c:match("^%u[%w]*%+%S") then last_comment = c end
      prev_deco = false
    else
      prev_deco = false
      local key, attrs, body = l:match("^([%w_+]+)(.-)%s*{%s*(.-)%s*}%s*$")
      if key and (attrs == "" or attrs:match("^%s+[%l%-]+=")) then
        local act = body:gsub(";%s*$", "")
        out[#out + 1] = { label = key:gsub("%+", " + "), hint = last_comment ~= "" and last_comment or act }
        last_comment = ""
      elseif l == "" then
        last_comment = ""
      end
    end
  end
  local res = {}
  for i, it in ipairs(out) do
    if not it.header or (out[i + 1] and not out[i + 1].header) then res[#res + 1] = it end
  end
  return res
end

menu.new{
  name = "cheatsheet", title = "man niri-binds", glyph = "", prompt = "/", sort = false,
  box_w = 860, box_h = 600, label_fraction = 0.32, footer = "type to search · esc quit",
  source = function() return parse_binds(ox.read(binds_path) or "") end,
}

return menu
