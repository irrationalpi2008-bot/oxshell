# Testing oxshell

Everything runs offline; nothing touches your real desktop.

| layer | command | what it covers |
|---|---|---|
| Unit + property tests | `nice -n 10 cargo test --offline -j 2` | Rust (damage tracking fuzz, i3 framing, notifications, D-Bus parsing) and the Lua prelude: every widget runs against a stubbed `ui` in `src/lua.rs` (`mod tests`), including fixed-seed fuzz tests (text editing, wrapping, layout, calendar, keyboard interplay) and a degenerate-size sweep |
| Nested compositor | `contrib/nested.sh start`, then `run -p examples/NAME`, `pointer …`, `shot FILE.png`, `msg …`, `stop` | the real binary against a nested niri with a private D-Bus and scratch HOME (virtual pointer, fake input method) |
| Screenshot regression | `contrib/regress.sh` (`--update` accepts changes) | `render`, `widgets`, `settings`, `windows` + open menu against `tests/golden/*.png` (≤ 0.2 % of pixels may differ) |
| API drift | `contrib/check-api.sh` | runtime `ox.*` functions vs `types/ox.lua` |
| Fake services | `contrib/fake-hyprland.py`, `contrib/fake-sway.py` | compositor IPC modules without a real compositor |
| Timing | `oxshell msg shell stats` | `draw_avg_us`, `draw_max_us`, `first_frame_ms`, RSS, Lua heap |

## Writing a widget test

```lua
local ui = { w = 100, h = 100 }
function ui:measure(s) return #s * 7, 14 end          -- every character 7 px wide
function ui:text() end   function ui:rect() end   function ui:rrect() end
function ui:hover() return false end
local areas = {}
function ui:area(x, y, w, h, t) areas[#areas + 1] = t end   -- capture click / drag handlers

ox.checkbox(ui, 0, 0, 100, 18, false, { on_change = function(v) got = v end })
areas[1].click()                                       -- simulate the press
assert(got == true)
```

Timers are stubbed (`ox.timer` records, `flush()` runs them; override `ox.now` to move time).
Pointer dispatch order in the real app: on a press the topmost area with a `drag`
handler gets `drag(x, y)` first, then the topmost area with a `click` handler gets
`click`; `release` runs when the button goes up.

## Review habit that paid off

Each batch of widgets got an independent read-only review (a fresh agent with the diff and no
knowledge of the author's intent). Six passes found ~45 real bugs that the author's own tests
had missed — wrap-cache key collisions, undo bookkeeping, press/click ordering, shared animation
keys. Every finding became a regression test (`review_round*_fixes`).

## Mutation check

When a fuzz test is meant to guard a fix, revert the fix once and confirm the test fails (the
polyline damage fuzz was verified this way).
