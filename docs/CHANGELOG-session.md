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
