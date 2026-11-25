# Optional GPU backend — design notes (no code)

Status: design only. Recommendation at the end: **don't build it for bars**;
consider it only for large animated surfaces.

## Where the seam is

Lua never touches pixels. `draw(ui)` records a backend-neutral op list
(`frame::Op`: `Rect`, `Text`, `Image`, `Clip`, `Shape`), and everything
after that is two functions:

1. `frame::op_bounds` + `frame::diff` → `Damage` (pure, backend-independent;
   keep as is).
2. `App::draw` buffer handling + `frame::render(frame, bounds, canvas, pw, ph,
   damage)` → pixels in a wl_shm buffer.

A GPU backend replaces only step 2:

```rust
trait Backend {
    /// draw `frame` for this panel, repainting at least `damage`, and attach/commit
    fn present(&mut self, surf: &WlSurface, frame: &Frame, bounds: &[Option<IRect>], damage: &Damage);
    fn resize(&mut self, pw: u32, ph: u32);
}
```

`Panel` would own `Box<dyn Backend>` (`ShmBackend` = today's two-buffer
code moved out of `App::draw`; `GlBackend` = new). Frame skipping, damage
diffing, hit areas, input and Lua stay identical.

## GL backend sketch

- **API:** EGL + OpenGL ES 2/3 through `wayland-egl` (`wl_egl_window`),
  `khronos-egl` (dlopen'd `libEGL`) and `glow`. Not `wgpu`: it pulls in a much
  larger dependency tree and its own allocator layers for what are a few
  textured quads.
- **Rects / clips:** solid quads; clips via `glScissor` (the op list's single
  active clip maps 1:1).
- **Shapes (rounded rects, circles):** one SDF fragment shader for rounded
  rects/circles with stroke — covers every `Shape` oxshell emits today
  (`ui:rrect`, `ui:circle`). Arbitrary paths, if ever added, would fall back
  to tiny-skia into a texture.
- **Text:** glyph atlas texture filled from cosmic-text's `SwashCache`
  (alpha masks; colour emoji as RGBA), one quad per glyph. The shaped-line
  cache in `text.rs` stays; only `Text::draw`'s callback changes from "blend
  into pixmap" to "append quad".
- **Images:** one texture per `Rc<Pixmap>`, keyed by pointer, dropped with
  the pixmap (weak map). Cover/contain math is the same as today.
- **Damage:** `EGL_EXT_buffer_age` gives the age of the back buffer; repaint
  `damage ∪ damage of the last age-1 frames` (the same accumulation the shm
  path does per buffer) with a scissor, and present with
  `eglSwapBuffersWithDamageKHR` using the same rects. Without the extensions:
  full redraw.
- **Fractional scale:** unchanged — render at `round(w * scale)` and keep
  the viewport destination at the logical size.
- **Frame pacing:** keep oxshell's own frame callbacks; `eglSwapInterval(0)`
  so a swap never blocks the event loop.

## RAM cost (the reason this is optional)

Measured experience with GL clients on Mesa (not oxshell numbers):

| item | typical cost |
|---|---|
| `libEGL`/`libGLESv2` + Mesa driver (radeonsi / iris) mapped | 15–40 MB RSS, mostly shared file-backed |
| driver private heap, shader cache, command buffers | 5–20 MB anonymous per process |
| per surface | 2–3 swapchain buffers in GPU memory (not RSS, but VRAM / GTT) |
| glyph atlas + image textures | 1–4 MB |

oxshell's whole termshell port is ~20–28 MB RSS / ~3–5 MB anonymous today,
so a GL context would roughly double it. The shm path's cost per panel is
2 × w × h × 4 bytes of shared memory (a 1920 × 26 bar: ~400 KB).

## Feature flag

- Cargo feature `gpu` (off by default): adds `wayland-egl`, `khronos-egl`
  (with `dynamic` loading, so the binary has no hard libEGL dependency),
  `glow`.
- Runtime opt-in per panel: `ox.panel{ renderer = "gpu", ... }`; default
  `"cpu"`. The EGL display/context is created lazily on the first GPU panel
  and destroyed with the last one, so CPU-only configs pay nothing even in a
  `gpu` build.
- Any EGL/GL failure → log once and fall back to the shm backend for that
  panel.

## When it would pay off

- Full-screen animated content (animated wallpapers, blur, large
  transitions) where CPU rasterising megapixels per frame costs real CPU.
- Not for bars, OSDs, launchers, notifications: after damage tracking a clock
  tick repaints ~1000 pixels on the CPU, cheaper than any GPU submission.

## Steps if it is ever built

1. Move the shm buffer code out of `App::draw` into `ShmBackend` (pure
   refactor; tests and the nested stress run must not change).
2. `GlBackend` with rects + scissor + text atlas; compare screenshots against
   the CPU path in nested niri (anti-aliasing will differ slightly; compare
   with a tolerance).
3. SDF shapes, images, buffer-age damage.
4. Measure RSS with one GPU panel vs none, document the numbers here.
