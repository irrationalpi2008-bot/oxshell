# Real-session checks

Everything in oxshell has been tested in the nested sandbox (`contrib/nested.sh`) and against fake
services. These checks need real hardware or a real session. Run them in order; each one is
independent, so skip any you can't do (no touch screen, no Hyprland install, …).

Build once first:

```bash
cd ~/ME/Programming/projects/shells/oxshell
nice -n 10 cargo build --release --offline -j 2
```

`ox` below means `./target/release/oxshell`. Every test shell runs in the foreground: stop it with
Ctrl+C in its terminal (or `ox -p <same path> msg shell quit`). Nothing here changes your existing
termshell / inir setup.

Write the result in the table at the end. On a failure, keep the terminal output (`2>&1 | tee /tmp/ox.log`)
and a screenshot if it's visual.

---

## 1. Side-by-side install (termshell-ox)

```bash
contrib/install-termshell-ox.sh
oxshell -c termshell
```

- [ ] The bar, backdrop and menus look like your QML termshell.
- [ ] Clock, workspaces, audio, battery, tray and notifications update.
- [ ] Memory: `oxshell -c termshell msg shell stats` reports RSS around 28 MB (inir Quickshell: ~90 MB).

To switch with your switcher instead: `s switch termshell-ox`; switch back the same way.

## 2. Multi-monitor

Needs a second display plugged in.

```bash
./target/release/oxshell -p examples/minimal
```

- [ ] One bar on **each** output, at the right size.
- [ ] Workspaces on each bar belong to that output; clicking one focuses it on that output.
- [ ] Unplug the second display: its bar disappears, no crash. Plug it back: the bar comes back.
- [ ] With different scales per output (e.g. 1 and 1.5), text is sharp on both.

Also: `ox -p examples/desktop`, then `ox -p examples/desktop msg desktop wallpaper <image>`. The
wallpaper transition plays on every output (this exercises today's cover-cache fix).

## 3. Touch screen

```bash
./target/release/oxshell -p examples/widgets
```

- [ ] Tapping a button / toggle / checkbox works like a click.
- [ ] Dragging a slider moves it.
- [ ] Scrolling the list by dragging works.

## 4. Popup keyboard handling (real mouse)

```bash
./target/release/oxshell -p examples/windows
```

Open a menu by clicking it with the mouse, then without clicking again:

- [ ] Up/Down move the highlight, Return activates, Escape closes.
- [ ] Typing a letter jumps to the item starting with it (type-ahead).
- [ ] Right opens the submenu; Left (or Escape) closes it.

Then the mnemonics, which are in the widgets example's menu button (Copy / Paste / Wrap lines / More):

```bash
./target/release/oxshell -p examples/widgets
```

- [ ] Click the "menu ▾" button: C, P, W and M are underlined.
- [ ] Alt+P activates Paste; Alt+M opens the More submenu.

## 5. Drag and drop from a file manager

```bash
GALLERY_TAB=6 ./target/release/oxshell -p examples/gallery
```

- [ ] Drag a file from your file manager over the "drop files here" box: it turns green.
- [ ] Drop: the panel shows the file's path.
- [ ] Drag some selected text from a browser or editor and drop it: the panel shows the text.

## 6. Backlight (laptop)

Start any shell (e.g. `ox -p examples/minimal`) and, in a second terminal:

```bash
./target/release/oxshell -p examples/minimal msg shell eval 'local bl = require("ox.backlight"); return tostring(bl.available) .. " " .. tostring(bl.device) .. " " .. tostring(bl.percent)'
```

```bash
./target/release/oxshell -p examples/minimal msg shell eval 'require("ox.backlight").set(40)'
```

- [ ] The first command reports `true`, a device name and the current percent.
- [ ] The second sets the screen to 40 % without a password prompt (it goes through logind).
- [ ] Your brightness keys still work afterwards.

## 7. Wi-Fi connect

Needs NetworkManager and a network you know the password for. Start a shell as in step 6, then:

```bash
./target/release/oxshell -p examples/minimal msg shell eval 'require("ox.network").connect_wifi("SSID", "PASSWORD", function(ok, out) print("connect_wifi", ok, out) end)'
```

- [ ] The shell's terminal prints `connect_wifi true ...` and you are connected.
- [ ] A wrong password prints `connect_wifi false` with nmcli's message, and the shell keeps running.

(Your shell history will contain the password. Run `history delete` in fish afterwards, or use a
throwaway network.)

## 8. Polkit agent

Your own desktop already runs a polkit agent, and only one can be registered per session, so do this
in a session without one (or stop yours first). Try the dialog without registering first:

```bash
OXSHELL_POLKIT_DRYRUN=1 ./target/release/oxshell -p examples/polkit
```

- [ ] The dialog appears, takes keyboard focus, and Cancel closes it.

Then for real:

```bash
./target/release/oxshell -p examples/polkit
```

```bash
pkexec true
```

- [ ] The oxshell dialog asks for your password; the right password makes `pkexec true` exit 0.
- [ ] Cancel makes `pkexec` fail with "Not authorized" and the dialog goes away.
- [ ] **One** deliberate wrong password shows an error and lets you retry. Don't try more than twice:
      faillock will lock your account for a while.

## 9. Hyprland

Log into a Hyprland session (or start one from a TTY), then:

```bash
./target/release/oxshell -p examples/minimal
```

- [ ] Workspaces show and follow switches; clicking one switches to it.
- [ ] The title shows the focused window.

Keyboard layout (only if you have more than one layout configured), in a second terminal:

```bash
./target/release/oxshell -p examples/minimal msg shell eval 'local h = require("ox.hyprland"); h.switch_layout("next"); return tostring(h.layout)'
```

- [ ] Your layout switches, and running it again prints the new layout name.

## 10. sway

In a sway session, `examples/minimal` uses the generic ext-workspace / foreign-toplevel protocols, not
the `ox.sway` IPC module, so test both:

```bash
./target/release/oxshell -p examples/minimal
```

- [ ] Workspaces show and follow switches. If the bar shows no workspaces, run `swaymsg -v` and note
      the version (older sway lacks ext-workspace; that's not an oxshell bug).

Then the IPC module, in a second terminal:

```bash
./target/release/oxshell -p examples/minimal msg shell eval 'local s = require("ox.sway"); return tostring(s.available) .. " ws=" .. tostring(s.active_ws) .. " title=" .. tostring(s.title())'
```

```bash
./target/release/oxshell -p examples/minimal msg shell eval 'require("ox.sway").focus_workspace(2)'
```

- [ ] The first prints `true`, the current workspace and the focused window's title.
- [ ] The second switches you to workspace 2.

---

## Results

| # | check | result | notes |
|---|---|---|---|
| 1 | termshell-ox install | | |
| 2 | multi-monitor | | |
| 3 | touch | | |
| 4 | popup keyboard | | |
| 5 | DnD from file manager | | |
| 6 | backlight | | |
| 7 | Wi-Fi connect | | |
| 8 | polkit | | |
| 9 | Hyprland | | |
| 10 | sway | | |
