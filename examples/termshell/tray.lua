-- System tray. Items come from oxshell's StatusNotifier host; right-click
-- menus (DBusMenu) are shown as a TermMenu.
local menu = require("menu")

local M = { list = {} }
pcall(ox.services.tray)
ox.on("tray", function(l) M.list = l or {} end)

function M.items()
  local out = {}
  for _, it in ipairs(M.list) do
    if it.status ~= "Passive" and it.icon ~= "" then out[#out + 1] = it end
  end
  return out
end

local tm
tm = menu.new{
  name = "traymenu", title = "tray", glyph = "", prompt = "menu", sort = false,
  box_w = 460, box_h = 360, label_fraction = 0.8, footer = "⏎ activate · esc quit",
  empty_text = "-- loading menu --",
  on_accept = function(item)
    if item and item.mid and item.enabled then ox.services.tray_menu_click(tm.svc, tm.path, item.mid) end
  end,
}

function M.menu(it)
  if not it.menu or it.menu == "" then
    ox.services.tray_activate(it.service, it.path, "ContextMenu")
    return
  end
  tm.title = (it.title ~= "" and it.title or it.id):lower()
  tm.svc, tm.path = it.service, it.menu
  menu.toggle("traymenu")
  tm:set_items({})
  ox.services.tray_menu(it.key, it.service, it.menu)
end

function M.activate(it)
  if it.item_is_menu then M.menu(it) else ox.services.tray_activate(it.service, it.path) end
end

ox.on("tray-menu", function(d)
  if not tm.is_open or d.menu ~= tm.path then return end
  local items = {}
  for _, e in ipairs(d.items or {}) do
    if e.separator then
      if #items > 0 and not items[#items].header then items[#items + 1] = { header = true, label = "──" } end
    elseif e.label ~= "" then
      local mark = e.toggle == "checkmark" and (e.checked and "[x] " or "[ ] ")
                or e.toggle == "radio" and (e.checked and "(•) " or "( ) ") or ""
      items[#items + 1] = {
        label = string.rep("  ", e.depth) .. mark .. e.label .. (e.submenu and " ›" or ""),
        hint = e.enabled and "" or "disabled", mid = e.id, enabled = e.enabled and not e.submenu,
      }
    end
  end
  if #items > 0 and items[#items].header then items[#items] = nil end
  tm.box_h = math.max(160, math.min(560, 120 + 22 * #items))
  tm:set_items(items)
end)

return M
