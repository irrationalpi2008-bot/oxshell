# What changed on 2026-11-25 (short version)

76 commits since `43f6ff8`, nothing pushed. The full log with numbers and
test notes is [CHANGELOG-session.md](CHANGELOG-session.md); the working
backlog is [../MARATHON.md](../MARATHON.md).

## Try it (without touching your desktop)

```bash
cargo build --release
contrib/nested.sh start                     # nested niri window, isolated
contrib/nested.sh run -p examples/widgets   # or minimal, windows, taskbar, render, lockscreen …
contrib/nested.sh pointer click 120 100     # virtual pointer, nested only
contrib/regress.sh                          # screenshot regression
contrib/nested.sh stop
```

## New for configs

- **Surfaces:** `ox.window{}` (normal windows), `ox.popup{parent=…}` (real
  popups, nested, repositioned in place), panel `opacity`, compositor `blur`,
  `reactive = true` panels with `ox.state{}`.
- **Drawing:** gradients, shadows, rounded images, italics, markup / spans,
  nested clips (`push_clip` / `pop_clip`).
- **Widgets:** row/col layout, button, slider, toggle, progress, scroll, text
  field (selection, clipboard, input methods), keyboard focus (`ox.focus`).
- **Input:** drag/release handlers, double clicks, horizontal wheel,
  `key_up`, cursor shapes, touch (untested).
- **Desktop:** window list (`ox.toplevels`), workspaces on any compositor
  (`ox.workspaces`), idle detection / inhibit, clipboard (`ox.clipboard`),
  screenshots / live mirror / colour picker, output info.
- **Services & modules:** audio (pactl), Bluetooth + Wi-Fi actions, backlight,
  power menu (`ox.session`), greetd greeter, polkit agent, notification
  images / progress / stack tags, MPRIS position + seek, `ox.fetch`,
  inotify `ox.watch`, process stdin / cwd / env.
- **Safety:** broken edits don't kill the running shell (error panel
  instead), draw errors keep the last good frame, `os.exit` can't leave a
  locked session behind, atomic state writes, a crash from malformed
  notification images fixed.
- **Tooling:** `oxshell check`, `oxshell list`, `msg shell stats`,
  lua-language-server types (`types/ox.lua`), porting guide from Quickshell
  (`docs/porting.md`), tutorial step 5 (popups).

## Numbers (nested niri, 945×1026)

- termshell idle: 0.48 % → 0.20 % CPU, no periodic process spawns, damaged
  bytes per 10 s 4.2 MB → ~25 KB.
- Configs using generic font names: ~30 MB → ~14 MB RSS.
- Every example: 12–24 MB RSS.
- Tests: 8 → 30 (incl. a randomized pixel-exact damage test).

## Needs you

- Try termshell-ox / `cargo install` on the real session (I never touched it).
- polkit agent for real: `oxshell -p examples/polkit`, then `pkexec true`.
- Real Hyprland, multi-monitor, touch screen, `backlight.set`,
  `network.connect_wifi` — only tested against fakes or not at all.
