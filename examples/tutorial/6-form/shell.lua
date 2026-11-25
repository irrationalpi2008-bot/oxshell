-- Step 6: a form in a window — text fields, a dropdown, checkbox, radio buttons,
-- keyboard focus, a disabled button and a confirmation dialog.
ox.font("sans", 12)
ox.theme_apply("tokyonight")

local form = {
  name = { text = "", cursor = 0 },
  role = { value = "user" },
  notify = true,
  size = "m",
  notes = { text = "", cursor = 0 },
  saved = nil,
}
local F = ox.focus()
local win
local dialog = {
  title = "Discard changes?", text = "Everything you typed will be lost.",
  buttons = {
    { label = "Keep editing", on_click = function() form.confirm = false end },
    { label = "Discard", primary = true, on_click = function() ox.quit() end },
  },
  on_cancel = function() form.confirm = false end,
}
local keys = ox.shortcuts{
  Escape = function() form.confirm = true end,
  ["ctrl+s"] = function() if form.name.text ~= "" then form.saved = form.name.text end end,
}

local function row(label, h, fn)   -- a label column and a control column
  return {
    h = h,
    draw = function(ui, x, y, w, h)
      ox.row(ui, {
        { w = 90, text = label, color = "#737aa2", cross = "center" },
        { grow = 1, draw = fn },
      }, { x = x, y = y, w = w, h = h, spacing = 8 })
    end,
  }
end

win = ox.window{
  title = "tutorial: form", app_id = "oxshell.tutorial", width = 420, height = 360,
  key = function(name, text, mods)
    if form.confirm then return ox.dialog_key(dialog, name, mods) end
    if keys(name, text, mods) then return end
    if F:key(name, mods) then return end
    local opts = { on_change = function() win:redraw() end }
    if F:is("name") then ox.textedit(form.name, name, text, mods, opts)
    elseif F:is("notes") then opts.multiline = true; ox.textedit(form.notes, name, text, mods, opts) end
  end,
  draw = function(ui)
    F:begin()                                   -- widgets register themselves in drawing order
    ui:rect(0, 0, ui.w, ui.h, ox.theme.bg)
    ox.col(ui, {
      { h = 24, text = "New account", bold = true, color = ox.theme.accent },
      row("name", 28, function(ui, x, y, w, h)
        ox.textfield(ui, x, y, w, h, form.name, { focus = F, id = "name", placeholder = "required" })
      end),
      row("role", 28, function(ui, x, y, w, h)
        ox.dropdown(ui, x, y, w, h, form.role, { parent = win, focus = F, id = "role",
          items = { { label = "User", value = "user" }, { label = "Admin", value = "admin" }, { label = "Guest", value = "guest" } } })
      end),
      row("alerts", 24, function(ui, x, y, w, h)
        ox.checkbox(ui, x, y, w, h, form.notify, { label = "send me email", focus = F, id = "notify",
          on_change = function(v) form.notify = v end })
      end),
      row("size", 24, function(ui, x, y, w, h)
        local opts = { s = "small", m = "medium", l = "large" }
        local cells = {}
        for _, k in ipairs({ "s", "m", "l" }) do
          cells[#cells + 1] = { w = 90, draw = function(ui, x, y, w, h)
            ox.radio(ui, x, y, w, h, form.size == k, { label = opts[k], focus = F, id = "size" .. k,
              on_select = function() form.size = k end })
          end }
        end
        ox.row(ui, cells, { x = x, y = y, w = w, h = h })
      end),
      row("notes", 80, function(ui, x, y, w, h)
        ox.textarea(ui, x, y, w, h, form.notes, { focus = F, id = "notes", placeholder = "optional" })
      end),
      { grow = 1, draw = function(ui, x, y, w, h)
        if form.saved then ox.textc(ui, x, y, 24, "saved " .. form.saved .. " (Ctrl+S)", { color = "#9ece6a" }) end
      end },
      { h = 30, draw = function(ui, x, y, w, h)
        ox.row(ui, {
          { grow = 1 },
          { w = 90, draw = function(ui, x, y, w, h)
            ox.button(ui, x, y, w, h, { label = "Cancel", focus = F, id = "cancel", on_click = function() form.confirm = true end })
          end },
          { w = 90, draw = function(ui, x, y, w, h)
            -- disabled until the name is filled in: dimmed, no clicks, skipped by Tab
            ox.button(ui, x, y, w, h, { label = "Save", focus = F, id = "save", disabled = form.name.text == "",
              bg = ox.theme.accent, color = ox.theme.bg, tooltip = "Ctrl+S", parent = win,
              on_click = function() form.saved = form.name.text end })
          end },
        }, { x = x, y = y, w = w, h = h, spacing = 8 })
      end },
    }, { x = 0, y = 0, w = ui.w, h = ui.h, padding = 14, spacing = 10 })
    if form.confirm then ox.dialog(ui, dialog) end
  end,
  close = function() form.confirm = true; win:redraw() end,
}
F:set("name")
