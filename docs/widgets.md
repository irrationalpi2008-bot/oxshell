# Widget reference (one page)

Every widget is a plain Lua function called from `draw`: `ox.name(ui, x, y, w, h, …)`.
Widgets own no state — you keep the value and pass it in each frame; the
callback (`on_change`, `on_select`, …) tells you what the user did. Common options:
`focus = F, id = "name"` (register with an [`ox.focus`](api.md) helper), `disabled = true`
(button, toggle, slider, rangeslider, checkbox, radio, dropdown, spinbox, textfield),
`tooltip = "text", parent = panel` (buttons, checkbox, radio). Opt-ins: `animate = true` on
`ox.toggle` / `ox.tabbar` (needs an `id` unique across panels; `scope = "…"` separates equal ids),
`resizable = true` on `ox.table`, `smooth = true` on `ox.scroll` / `ox.list` / `ox.table`,
and `{ header = "…" }` / `{ disabled = true }` items in `ox.list` (not in `ox.table`).
Smaller options: `ox.slider{snap}`, `ox.checkbox` with `checked = "partial"`, `ox.progress{label}`;
text editors take `readonly`, `maxlength`, `filter` (see `ox.textedit` in api.md). Colours default to `ox.theme`
(`ox.theme_apply("nord")` swaps presets). Details and options: [api.md](api.md).

| widget | you keep | callback | notes |
|---|---|---|---|
| `ox.button(ui,x,y,w,h,{label,icon,bg,…})` | – | `on_click(btn)` | returns hovered |
| `ox.toggle(ui,x,y,w,h,on)` | `on` boolean | `on_change(new)` | switch |
| `ox.checkbox(ui,x,y,w,h,checked,{label})` | `checked` | `on_change(new)` | whole box clickable |
| `ox.radio(ui,x,y,w,h,selected,{label})` | which one is selected | `on_select()` | one call per option |
| `ox.slider(ui,x,y,w,h,value,{min,max,step,vertical})` | `value` | `on_change(v)` | drag, wheel, arrows |
| `ox.rangeslider(ui,x,y,w,h,st,{…})` | `st = {lo, hi}` | `on_change(lo, hi)` | `minimum_gap`, snaps to `step` |
| `ox.spinbox(ui,x,y,w,h,value,{min,max,step})` | `value` | `on_change(v)` | − value +, wheel |
| `ox.progress(ui,x,y,w,h,value01 \| nil)` | – | – | `nil` = indeterminate |
| `ox.spinner(ui,x,y,size)` | – | – | busy indicator, redraws itself |
| `ox.dropdown(ui,x,y,w,h,st,{parent,items})` | `st = {value}` | `on_change(value, i)` | needs `parent` panel for the menu |
| `ox.tabbar(ui,x,y,w,h,tabs,active)` | `active` index | `on_select(i, tab)` | returns tab x-ranges |
| `ox.textfield(ui,x,y,w,h,st,{secret})` | `st = {text, cursor, sel}` | keys → `ox.textedit` | IME via `ox.textedit_ime` |
| `ox.textarea(ui,x,y,w,h,st)` | `st = {text, cursor, sel, offset}` | keys → `ox.textedit(…,{multiline=true})` | wraps, scrolls, undo |
| `ox.list(ui,x,y,w,h,items,st,{row_h,draw_row})` | `st = {sel, offset}` | `on_activate(item, i)`, `on_reorder(from, to)` | keys → `ox.list_key` |
| `ox.gridview(ui,x,y,w,h,items,st,{cell_w,cell_h})` | `st = {sel, offset}` | `on_activate(item, i)` | keys → `ox.gridview_key`; default cell: image / icon + label |
| `ox.tree(ui,x,y,w,h,roots,st)` | `st = {sel = key, open = {[key] = bool}}` | `on_activate`, `on_toggle`, `on_select` | keys → `ox.tree_key`; lazy `children = fn(node)` |
| `ox.table(ui,x,y,w,h,rows,st,{columns})` | `st = {sel, offset}`, `sort`, `rows` | `on_sort(col)`, `on_activate` | `ox.table_sorted` |
| `ox.imageview(ui,x,y,w,h,src,st)` | `st = {zoom, px, py}` | – | wheel zoom, drag pan, double-click fit/1:1; keys → `ox.imageview_key` |
| `ox.chart(ui,x,y,w,h,data,{kind,labels,stacked})` | – | – | line / area / bar, axes, legend, hover readout; returns plot rect + hovered index |
| `ox.sparkline(ui,x,y,w,h,values,{fill})` | – | – | axis-less history line for bars |
| `ox.richtext(ui,x,y,w,spans,{align})` / `ox.markdown(ui,x,y,w,text)` | – | `on_link(url)` | wrapped rich text, Markdown; return the height |
| `ox.filepicker(ui,x,y,w,h,st,{filter})` | `st = {dir, sel}` | `on_pick(path)` | keys → `ox.filepicker_key`; prefer `ox.portal.open_file` on a desktop |
| `ox.colorpicker(ui,x,y,w,h,st,{alpha,swatches})` | `st = {h, s, v, a}` (or `st.color = "#hex"` to load) | `on_change(hex, st)` | SV square, hue / alpha bars; returns the hex |
| `ox.stackview{initial}` | the object (`S:push/pop/replace`) | – | `S:draw(ui,x,y,w,h,pages)`; slide / fade transitions |
| `ox.swipeview(ui,x,y,w,h,st,pages)` | `st = {index}` | `on_change(i)` | drag / flick pages, dots; keys → `ox.swipeview_key` |
| `ox.flick(ui,x,y,w,h,cw,ch,st,draw)` | `st = {x, y}` | – | 2D / horizontal scrolling: wheel, Shift+wheel, drag with kinetic fling, two bars |
| `ox.pie(ui,x,y,w,h,data,{donut})` | – | – | returns the hovered slice; legend + tooltip |
| `ox.ring(ui,cx,cy,r,value,{label})` | – | – | gauge / progress ring; nil spins |
| `ox.toast(text,{action})` + `ox.toasts(ui,x,y,w)` | the toast queue | action fn | expiring snackbars drawn in any panel |
| `ox.dial(ui,cx,cy,r,value,{min,max,step,on_change})` | the value | `on_change(v)` | rotary knob (Dial); keys → `ox.dial_key` |
| `ox.tumbler(ui,x,y,w,h,items,st,{visible,wrap})` | `st = {index}` | `on_change(i, item)` | spinning picker (Tumbler); keys → `ox.tumbler_key` |
| `ox.delaybutton(ui,x,y,w,h,st,{label,delay})` | `st = {}` | `on_activate()` | hold to fire (DelayButton) |
| `ox.groupbox(ui,x,y,w,h,title)` | – | – | framed group; returns the inner rect |
| `ox.menubar(ui,x,y,w,h,st,menus,{parent})` | `st = {}` (`st.open`) | menu items' `on_click` | MenuBar; keys → `ox.menubar_key` (Alt+mnemonic, F10) |
| `ox.swipe_row(ui,x,y,w,h,st,{draw,actions})` | `st = {}` (`st.open`) | action `on_click`, `on_click` | SwipeDelegate: swipe left to reveal actions |
| `ox.pressable(ui,x,y,w,h,st,{on_click,on_hold})` | `st = {}` | click / hold | press and hold |
| `ox.scroll(ui,x,y,w,h,content_h,st,draw)` | `st = {offset}` | – | wheel, bar drag, `smooth` |
| `ox.calendar(ui,x,y,w,h,st)` | `st = {year, month, sel}` | `on_select(y, m, d)` | keys → `ox.calendar_key` |
| `ox.menu{parent,items}` | the menu object | item `on_click` | `m:open(rect)`, submenus, type-ahead, `&File` mnemonics, `checked` / `radio` / `icon` items |
| `ox.tooltip(ui,x,y,w,h,text,{parent})` | – | – | hover delay |
| `ox.dialog(ui,{title,text,buttons})` | `{sel}` inside the dialog table | button `on_click`, `on_cancel` | draw last; keys → `ox.dialog_key` |

Layout: `ox.row`, `ox.col` (flex), `ox.grid` (columns), `ox.flow` (wrapping), `ox.splitter` (draggable divider).
Helpers: `ox.shortcuts` (key bindings), `ox.smooth` (eased values), `ox.animate`, `ox.focus`.

Keyboard pattern for a window / panel with controls:

```lua
key = function(name, text, mods)
  if dialog_open then return ox.dialog_key(dialog, name, mods) end
  if keys(name, text, mods) then return end          -- ox.shortcuts
  if F:key(name, mods) then return end               -- Tab / Shift+Tab / Return / arrows
  if F:is("name") then ox.textedit(form.name, name, text, mods) end
end
```
