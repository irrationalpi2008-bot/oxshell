# Session changelog — 2026-11-25 (autonomous session)

All measurements: `oxshell -p examples/termshell` in a nested niri window
(winit output 945×1026 @ scale 1; started with `contrib/nested.sh`), so the
absolute RSS is lower than on a real 1080p+ output. Compare rows, not with
older numbers. CPU over 60 s with `contrib/bench.sh`, clock ticking, no input.

## Phase 0 — baseline

- `contrib/bench.sh PID [secs]`: CPU % from /proc/PID/stat, Rss/Pss/Anonymous
  from smaps_rollup.
- `OXSHELL_STATS=1`: prints `frames= bytes_damaged= draws=` every 10 s.
- `contrib/nested.sh`: nested niri sandbox (own XDG_RUNTIME_DIR for IPC
  sockets, private D-Bus session, scratch HOME, NIRI_SOCKET → nested niri).
  Validates the scratch niri config first because niri falls back to its
  default config (which spawns programs) on a parse error.

Baseline (termshell, nested):

| metric | value |
|---|---|
| CPU idle | 0.48 % |
| RSS / PSS / Anon | 20.8 / 13.5 / 2.9 MB |
| commits per 10 s | ~43 (bar redraws on every Lua callback: sys poller, clock) |
| bytes damaged per 10 s | ~4.2 MB (whole bar, 945×26×4, every commit) |

## Phase 1 — skip identical frames

- `Op::same` / `frame::same_ops`: cheap structural comparison (Rect/Clip field
  equality, Text key+pos+colour, Image `Rc::ptr_eq`+geometry, Shape
  bounds/points/verbs+colour/stroke).
- `Panel.prev_ops` + `prev_geom (pw, ph, scale)`: if `draw()` produced the same
  ops at the same geometry, no rasterize / attach / commit / frame callback;
  hit areas are still replaced (handlers are new closures each draw).
- Ops are not kept when they would be the only owner of an image (uncached
  wallpaper cover) — that panel simply doesn't get frame skipping, instead of
  holding an extra full-screen pixmap.

| metric | before | after |
|---|---|---|
| draw() calls / 10 s | ~43 | ~43 |
| commits / 10 s | ~43 | ~12 (clock + sys poller changes) |
| bytes damaged / 10 s | ~4.2 MB | ~1.2 MB |
| CPU idle | 0.48 % | 0.40 % |
| RSS / PSS / Anon | 20.8 / 13.5 / 2.9 MB | 21.0 / 13.7 / 3.0 MB |
