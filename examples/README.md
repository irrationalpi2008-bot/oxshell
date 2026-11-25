# Examples

Run any of them with `oxshell -p examples/<name>`. To try one without
touching your running desktop, use the nested sandbox:

```bash
contrib/nested.sh start                     # nested niri window
contrib/nested.sh run -p examples/widgets   # prints the PID
contrib/nested.sh pointer click 120 100     # virtual pointer, nested only
contrib/nested.sh shot /tmp/shot.png
contrib/nested.sh stop
```

`contrib/regress.sh` (with the sandbox started) renders `render`, `drawing`,
`widgets`, the `settings` window (General tab) and the `windows` bar with its menu open, and compares them with `tests/golden/`; `--update` accepts changes.

| example | shows |
|---|---|
| [`hello`](hello) | the smallest useful bar |
| [`minimal`](minimal) | compact generic shell: workspaces (niri, Hyprland or ext-workspace), title, battery, tray, clock, launcher, notifications |
| [`termshell`](termshell) | complete port of a real Quickshell shell (bar, backdrop, 7 menus, OSD, notifications, tray, MPRIS, lock) |
| [`tutorial`](tutorial) | the seven steps of [docs/tutorial.md](../docs/tutorial.md) (step 7: a control-centre drawer with charts and the notification history) |
| [`widgets`](widgets) | every widget: buttons, sliders (also vertical), toggles, checkbox, radio, dropdown, spinbox, progress, text field (clipboard, IME), text area, menu button, tooltips, confirmation dialog, scroll list; a `reactive` panel |
| [`settings`](settings) | an `ox.window` settings dialog: tab bar, grid of labelled controls, dropdown, text area with undo, flow of chips, confirmation dialog |
| [`windows`](windows) | `ox.popup` menus (including a submenu) and an `ox.window` settings window |
| [`taskbar`](taskbar) | window list over wlr-foreign-toplevel, idle inhibit toggle, idle indicator |
| [`desktop`](desktop) | a complete small desktop from the newer modules: wallpaper with a theme derived from it, bar (workspaces, layout, CPU ring, bell), notification popups + centre with swipe-to-dismiss, control-centre drawer (dial, power profiles, DND, charts), fuzzy launcher, clipboard-history picker (`msg desktop launcher \| clipboard \| center \| wallpaper <path>`) |
| [`gallery`](gallery) | the newer pieces in five tabs: charts with live `ox.sysinfo`, Markdown and aligned text, grid / tree / swipe views, paths, arcs, transforms, image effects, rounded clipping, colour picker and `ox.palette`, and a "More" tab: fuzzy app search, pie / rings, toasts, a drawer, a drag-and-drop target (`GALLERY_TAB=1..6` opens a tab) |
| [`drawing`](drawing) | static scene for the screenshot regression: SVG paths, arcs / rings, radial + conical gradients, transforms with text, a rounded clip, a donut, aligned text, Markdown with colour emoji |
| [`render`](render) | gradients, shadows, rounded images, markup, mixed-style spans |
| [`lockscreen`](lockscreen) | lock screen over a blurred screenshot of each output |
| [`greeter`](greeter) | a greetd greeter (config for greetd + niri in its header) |
| [`polkit`](polkit) | polkit authentication agent dialog (`OXSHELL_POLKIT_DRYRUN=1` to try it without registering) |
