//! Immediate-mode drawing: Lua draw callbacks record ops into a `Frame`
//! (exposed to Lua as `ui`), which is then rasterised into a pixmap.

use crate::text::{Key, Text};
use cosmic_text::Color;
use mlua::{Function, RegistryKey, Table, UserData, UserDataFields, UserDataMethods, Value};
use std::cell::RefCell;
use std::rc::Rc;
use tiny_skia::{Paint, PathBuilder, Pixmap, PixmapMut, Rect, Transform};

pub type Rgba = [u8; 4];

pub fn parse_color(s: &str) -> Rgba {
    let h = s.trim_start_matches('#');
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return [255, 0, 255, 255];
    }
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255);
    match h.len() {
        6 => [p(0), p(2), p(4), 255],
        8 => [p(0), p(2), p(4), p(6)],
        3 => {
            let q = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).unwrap_or(15) * 17;
            [q(0), q(1), q(2), 255]
        }
        _ => [255, 0, 255, 255],
    }
}

fn color_of(v: Value) -> Rgba {
    match v {
        Value::String(s) => parse_color(&s.to_string_lossy()),
        _ => [255, 255, 255, 255],
    }
}

pub enum Op {
    Rect { x: f32, y: f32, w: f32, h: f32, c: Rgba },
    Text { x: f32, y: f32, key: Key, c: Rgba },
    Image { x: f32, y: f32, w: f32, h: f32, img: Rc<Pixmap>, opacity: f32, cover: bool, radius: f32 },
    Clip(Option<[f32; 4]>),
    /// filled (stroke = 0) or stroked rounded rect / circle; `grad` replaces
    /// the colour with a linear gradient
    Shape { path: tiny_skia::Path, c: Rgba, stroke: f32, grad: Option<Rc<Grad>>, style: Option<Rc<Style>> },
    /// text / images under `ui:push_transform`: `ops` (logical px, relative to the layer) are painted into a
    /// w x h device-px pixmap, which is drawn with `t` (layer px -> buffer px, bilinear)
    Layer { ops: Vec<Op>, t: Transform, w: u32, h: u32 },
    /// ops inside `ui:push_clip(x, y, w, h, radius)`: painted into a scratch pixmap covering `rect`
    /// (logical px), masked with an anti-aliased rounded rect, then blended in
    Rounded { ops: Vec<Op>, rect: [f32; 4], radius: f32 },
}

/// Stroke / fill details for `ui:path` and `ui:arc` (None = round caps, miter joins, non-zero fill).
#[derive(PartialEq, Debug, Clone)]
pub struct Style {
    pub cap: tiny_skia::LineCap,
    pub join: tiny_skia::LineJoin,
    /// dash lengths in device px (even count) and the start offset
    pub dash: Option<(Vec<f32>, f32)>,
    pub even_odd: bool,
}

/// Gradient in device pixels: linear from p0 to p1, or radial / sweep around p0.
#[derive(PartialEq, Debug)]
pub struct Grad {
    pub p0: (f32, f32),
    pub p1: (f32, f32),
    pub stops: Vec<(f32, Rgba)>,
    pub kind: GradKind,
    /// applied to the shader (ui:push_transform): mirrors, skews and non-uniform scales stay exact
    pub xf: Transform,
}

#[derive(PartialEq, Debug, Clone, Copy)]
pub enum GradKind {
    Linear,
    /// radius in device px (centre = p0)
    Radial(f32),
    /// conical / sweep: start angle in degrees, 0 = 3 o'clock, clockwise (centre = p0)
    Sweep(f32),
}

impl Grad {
    fn shader(&self) -> Option<tiny_skia::Shader<'static>> {
        let stops = self
            .stops
            .iter()
            .map(|(t, c)| tiny_skia::GradientStop::new(*t, tiny_skia::Color::from_rgba8(c[0], c[1], c[2], c[3])))
            .collect();
        let c = tiny_skia::Point::from_xy(self.p0.0, self.p0.1);
        match self.kind {
            GradKind::Linear => tiny_skia::LinearGradient::new(
                c,
                tiny_skia::Point::from_xy(self.p1.0, self.p1.1),
                stops,
                tiny_skia::SpreadMode::Pad,
                self.xf,
            ),
            GradKind::Radial(r) => tiny_skia::RadialGradient::new(c, 0.0, c, r.max(0.01), stops, tiny_skia::SpreadMode::Pad, self.xf),
            GradKind::Sweep(a) => {
                // tiny-skia sweeps from 0°; rotate the shader so the first stop sits at `a`
                let t = self.xf.pre_concat(Transform::from_rotate_at(a, c.x, c.y));
                tiny_skia::SweepGradient::new(c, 0.0, 360.0, stops, tiny_skia::SpreadMode::Pad, t)
            }
        }
    }
}

/// `{ "#from", "#to", angle = deg }` or `{ stops = {{0, "#a"}, {0.5, "#b"}, ...}, angle = deg }`
/// over the box (x, y, w, h) in device px; angle 0 = left→right, 90 = top→bottom.
fn grad_of(t: &Table, x: f32, y: f32, w: f32, h: f32) -> Option<Rc<Grad>> {
    let mut stops: Vec<(f32, Rgba)> = vec![];
    if let Ok(Some(st)) = t.get::<Option<Table>>("stops") {
        for e in st.sequence_values::<Table>().flatten() {
            let pos = e.get::<f32>(1).unwrap_or(0.0).clamp(0.0, 1.0);
            stops.push((pos, color_of(e.get::<Value>(2).unwrap_or(Value::Nil))));
        }
    } else {
        let cs: Vec<Rgba> = t.sequence_values::<Value>().flatten().map(color_of).collect();
        let n = cs.len();
        for (i, c) in cs.into_iter().enumerate() {
            stops.push((if n > 1 { i as f32 / (n - 1) as f32 } else { 0.0 }, c));
        }
    }
    if stops.is_empty() {
        return None;
    }
    if stops.len() == 1 {
        stops.push((1.0, stops[0].1));
    }
    let kind = t.get::<Option<String>>("type").ok().flatten().unwrap_or_default();
    if kind == "radial" || kind == "conical" || kind == "sweep" {
        // centre as fractions of the box (default the middle); radius as a fraction of half the longer side
        let (fx, fy) = match t.get::<Option<Table>>("center").ok().flatten() {
            Some(c) => (c.get::<f32>(1).unwrap_or(0.5), c.get::<f32>(2).unwrap_or(0.5)),
            None => (0.5, 0.5),
        };
        let c = (x + w * fx, y + h * fy);
        let k = if kind == "radial" {
            GradKind::Radial(t.get::<Option<f32>>("radius").ok().flatten().unwrap_or(1.0).max(0.0) * w.max(h) / 2.0)
        } else {
            GradKind::Sweep(t.get::<Option<f32>>("angle").ok().flatten().unwrap_or(0.0))
        };
        return Some(Rc::new(Grad { p0: c, p1: c, stops, kind: k, xf: Transform::identity() }));
    }
    let a = t.get::<Option<f32>>("angle").ok().flatten().unwrap_or(0.0).to_radians();
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    // half-length of the box projected on the gradient direction
    let (dx, dy) = (a.cos(), a.sin());
    let half = (w * dx.abs() + h * dy.abs()) / 2.0;
    Some(Rc::new(Grad { p0: (cx - dx * half, cy - dy * half), p1: (cx + dx * half, cy + dy * half), stops, kind: GradKind::Linear, xf: Transform::identity() }))
}

impl Op {
    /// Cheap structural equality, used to skip redrawing identical frames.
    pub fn same(&self, other: &Op) -> bool {
        match (self, other) {
            (Op::Rect { x, y, w, h, c }, Op::Rect { x: x2, y: y2, w: w2, h: h2, c: c2 }) => {
                x == x2 && y == y2 && w == w2 && h == h2 && c == c2
            }
            (Op::Text { x, y, key, c }, Op::Text { x: x2, y: y2, key: k2, c: c2 }) => {
                x == x2 && y == y2 && c == c2 && key == k2
            }
            (
                Op::Image { x, y, w, h, img, opacity, cover, radius },
                Op::Image { x: x2, y: y2, w: w2, h: h2, img: i2, opacity: o2, cover: cv2, radius: r2 },
            ) => x == x2 && y == y2 && w == w2 && h == h2 && Rc::ptr_eq(img, i2) && opacity == o2 && cover == cv2 && radius == r2,
            (Op::Clip(a), Op::Clip(b)) => a == b,
            (Op::Rounded { ops, rect, radius }, Op::Rounded { ops: o2, rect: r2, radius: q2 }) => {
                rect == r2 && radius == q2 && same_ops(ops, o2)
            }
            (Op::Layer { ops, t, w, h }, Op::Layer { ops: o2, t: t2, w: w2, h: h2 }) => {
                t == t2 && w == w2 && h == h2 && same_ops(ops, o2)
            }
            (Op::Shape { path, c, stroke, grad, style }, Op::Shape { path: p2, c: c2, stroke: s2, grad: g2, style: st2 }) => {
                c == c2 && stroke == s2 && grad == g2 && style == st2 && path.bounds() == p2.bounds() && path.points() == p2.points() && path.verbs() == p2.verbs()
            }
            _ => false,
        }
    }
}

/// Two op lists draw the same pixels (given the same size and scale).
pub fn same_ops(a: &[Op], b: &[Op]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
}

fn svg_style() -> Style {
    Style { cap: tiny_skia::LineCap::Butt, join: tiny_skia::LineJoin::Miter, dash: None, even_odd: false }
}

/// Fill and / or stroke ops for a path in logical px, from `ui:path` options.
fn push_path(f: &mut Frame, path: tiny_skia::Path, o: &Table) {
    let s = f.scale;
    let k = o.get::<Option<f32>>("scale").ok().flatten().filter(|k| k.is_finite() && *k > 0.0).unwrap_or(1.0);
    let x = o.get::<Option<f32>>("x").ok().flatten().unwrap_or(0.0);
    let y = o.get::<Option<f32>>("y").ok().flatten().unwrap_or(0.0);
    let Some(path) = path.transform(Transform::from_row(s * k, 0.0, 0.0, s * k, x * s, y * s)) else { return };
    let even_odd = o.get::<Option<bool>>("even_odd").ok().flatten().unwrap_or(false);
    let b = path.bounds();
    let grad = |v: &Value| if let Value::Table(t) = v { grad_of(t, b.left(), b.top(), b.width(), b.height()) } else { None };
    if let Ok(fill) = o.get::<Value>("fill")
        && !fill.is_nil() && fill != Value::Boolean(false) {
            let g = grad(&fill);
            let style = even_odd.then(|| Rc::new(Style { even_odd: true, ..svg_style() }));
            f.push_op(Op::Shape { path: path.clone(), c: color_of(fill), stroke: 0.0, grad: g, style });
        }
    if let Ok(stroke) = o.get::<Value>("stroke")
        && !stroke.is_nil() && stroke != Value::Boolean(false) {
            let w = o.get::<Option<f32>>("width").ok().flatten().filter(|w| w.is_finite()).unwrap_or(1.0).max(0.05) * s * k;
            let cap = match o.get::<Option<String>>("cap").ok().flatten().as_deref() {
                Some("round") => tiny_skia::LineCap::Round,
                Some("square") => tiny_skia::LineCap::Square,
                _ => tiny_skia::LineCap::Butt,
            };
            let join = match o.get::<Option<String>>("join").ok().flatten().as_deref() {
                Some("round") => tiny_skia::LineJoin::Round,
                Some("bevel") => tiny_skia::LineJoin::Bevel,
                _ => tiny_skia::LineJoin::Miter,
            };
            let dash = o.get::<Option<Vec<f32>>>("dash").ok().flatten().and_then(|mut d| {
                if d.len() % 2 == 1 {
                    d.extend(d.clone()); // SVG: an odd list repeats
                }
                if d.is_empty() || d.iter().any(|v| !v.is_finite() || *v < 0.0) || d.iter().sum::<f32>() <= 0.0 {
                    return None;
                }
                let off = o.get::<Option<f32>>("dash_offset").ok().flatten().filter(|v| v.is_finite()).unwrap_or(0.0);
                Some((d.iter().map(|v| v * s * k).collect(), off * s * k))
            });
            let g = grad(&stroke);
            f.push_op(Op::Shape { path, c: color_of(stroke), stroke: w, grad: g, style: Some(Rc::new(Style { cap, join, dash, even_odd: false })) });
        }
}

fn rrect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let k = 0.5523 * r;
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub handlers: RegistryKey,
}

impl Area {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

pub struct Frame {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub output: String,
    pub mouse: Option<(f32, f32)>,
    /// left button held (pressed on this panel)
    pub down: bool,
    /// current `ui:clip` rect; areas are clipped by it
    pub clip: Option<[f32; 4]>,
    /// saved clips for ui:push_clip / ui:pop_clip
    pub clip_stack: Vec<Option<[f32; 4]>>,
    /// ui:push_transform stack (logical px); empty = identity
    pub xf: Vec<Transform>,
    /// extra input-region rects from ui:input (logical px), for panels with input = "areas"
    pub input: Vec<[f32; 4]>,
    /// a Wayland drag over this panel: x, y, whether the area under it accepts, offered mime types
    pub drag: Option<(f32, f32, bool, Vec<String>)>,
    /// open rounded clips: (ops recorded before it, its rect, radius, clip_stack depth it was pushed at)
    pub groups: Vec<(Vec<Op>, [f32; 4], f32, usize)>,
    /// text cursor rectangle reported by ui:ime_cursor (logical px)
    pub ime_cursor: Option<[f32; 4]>,
    pub ops: Vec<Op>,
    pub areas: Vec<Area>,
    pub text: Rc<RefCell<Text>>,
    pub images: Rc<RefCell<crate::image::Images>>,
}

impl Frame {
    /// end the rounded clip opened at the current clip depth (pop_clip), if any
    fn close_group(&mut self) {
        while self.groups.last().is_some_and(|g| g.3 >= self.clip_stack.len()) {
            let (saved, rect, radius, _) = self.groups.pop().unwrap();
            let inner = std::mem::replace(&mut self.ops, saved);
            if !inner.is_empty() {
                self.ops.push(Op::Rounded { ops: inner, rect, radius });
            }
        }
    }
    /// close rounded clips a draw function left open (called once the frame is recorded)
    pub fn finish(&mut self) {
        while let Some((saved, rect, radius, _)) = self.groups.pop() {
            let inner = std::mem::replace(&mut self.ops, saved);
            if !inner.is_empty() {
                self.ops.push(Op::Rounded { ops: inner, rect, radius });
            }
        }
    }
    /// the current transform, None when there is none (or it is the identity)
    fn cur_xf(&self) -> Option<Transform> {
        self.xf.last().copied().filter(|t| !t.is_identity())
    }
    /// logical transform -> device transform
    fn dev(&self, t: Transform) -> Transform {
        let s = self.scale;
        Transform::from_scale(s, s).pre_concat(t).pre_concat(Transform::from_scale(1.0 / s, 1.0 / s))
    }
    /// a logical rect through the current transform, as its bounding box (areas, hover, clips)
    fn map_rect(&self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let Some(t) = self.cur_xf() else { return (x, y, w, h) };
        let mut pts = [
            tiny_skia::Point::from_xy(x, y),
            tiny_skia::Point::from_xy(x + w, y),
            tiny_skia::Point::from_xy(x, y + h),
            tiny_skia::Point::from_xy(x + w, y + h),
        ];
        t.map_points(&mut pts);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in pts {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        (x0, y0, x1 - x0, y1 - y0)
    }
    /// record a drawing op, applying the current transform: shapes and rects get their geometry
    /// transformed (exact), text and images become a Layer drawn with the transform
    fn push_op(&mut self, op: Op) {
        let Some(t) = self.cur_xf() else {
            self.ops.push(op);
            return;
        };
        let s = self.scale;
        let dt = self.dev(t);
        // stroke widths follow the transform's (area) scale
        let k = (t.sx * t.sy - t.kx * t.ky).abs().sqrt();
        match op {
            Op::Rect { x, y, w, h, c } => {
                if let Some(r) = Rect::from_xywh(x * s, y * s, w * s, h * s)
                    && let Some(path) = PathBuilder::from_rect(r).transform(dt) {
                        self.ops.push(Op::Shape { path, c, stroke: 0.0, grad: None, style: None });
                    }
            }
            Op::Shape { path, c, stroke, grad, style } => {
                let Some(path) = path.transform(dt) else { return };
                // the gradient keeps its geometry; the device transform goes to the shader
                let grad = grad.map(|g| Rc::new(Grad { p0: g.p0, p1: g.p1, stops: g.stops.clone(), kind: g.kind, xf: dt.pre_concat(g.xf) }));
                let style = style.map(|st| {
                    let mut st = (*st).clone();
                    if let Some((d, o)) = &mut st.dash {
                        d.iter_mut().for_each(|v| *v *= k);
                        *o *= k;
                    }
                    Rc::new(st)
                });
                self.ops.push(Op::Shape { path, c, stroke: stroke * k, grad, style });
            }
            Op::Text { x, y, key, c } => {
                let (w, h) = self.measure(&key);
                // italics and accents can reach a little outside the line box
                let pad = 3.0;
                // scaled up: rasterise the glyphs at the final size (the layer is k times larger and
                // drawn shrunk by k) instead of magnifying 1x glyphs
                let up = k.clamp(1.0, 8.0);
                let mut key = key;
                if up > 1.01 {
                    key.size = (key.size as f32 * up).round() as u32;
                    key.wrap = (key.wrap as f32 * up).round() as u32;
                }
                let lw = ((w + 2.0 * pad) * s * up).ceil().max(1.0) as u32;
                let lh = ((h + 2.0 * pad) * s * up).ceil().max(1.0) as u32;
                let lt = dt.pre_concat(Transform::from_translate((x - pad) * s, (y - pad) * s)).pre_concat(Transform::from_scale(1.0 / up, 1.0 / up));
                // inner positions are logical at the frame's scale: pre-multiply by `up` so x * s lands right
                self.ops.push(Op::Layer { ops: vec![Op::Text { x: pad * up, y: pad * up, key, c }], t: lt, w: lw, h: lh });
            }
            Op::Image { x, y, w, h, img, opacity, cover, radius } => {
                let lw = (w * s).ceil().max(1.0) as u32;
                let lh = (h * s).ceil().max(1.0) as u32;
                let lt = dt.pre_concat(Transform::from_translate(x * s, y * s));
                self.ops.push(Op::Layer { ops: vec![Op::Image { x: 0.0, y: 0.0, w, h, img, opacity, cover, radius }], t: lt, w: lw, h: lh });
            }
            other => self.ops.push(other),
        }
    }
    fn key(&self, s: &str, opts: &Option<Table>) -> Key {
        let t = self.text.borrow();
        let family = opts
            .as_ref()
            .and_then(|o| o.get::<Option<String>>("font").ok().flatten())
            .unwrap_or_else(|| t.family.clone());
        let size = opts
            .as_ref()
            .and_then(|o| o.get::<Option<f32>>("size").ok().flatten())
            .unwrap_or(t.size);
        let bold = opts
            .as_ref()
            .and_then(|o| o.get::<Option<bool>>("bold").ok().flatten())
            .unwrap_or(false);
        let italic = opts
            .as_ref()
            .and_then(|o| o.get::<Option<bool>>("italic").ok().flatten())
            .unwrap_or(false);
        let wrap = opts
            .as_ref()
            .and_then(|o| o.get::<Option<f32>>("wrap").ok().flatten())
            .map(|w| (w * self.scale).max(1.0) as u32)
            .unwrap_or(0);
        // cosmic-text asserts on a zero line height: clamp silly sizes from Lua
        let size = if size.is_finite() { size.clamp(1.0, 2000.0) } else { 12.0 };
        let align = match opts.as_ref().and_then(|o| o.get::<Option<String>>("align").ok().flatten()).as_deref() {
            Some("center") => 1,
            Some("right") => 2,
            Some("justify") => 3,
            _ => 0,
        };
        let line_height = opts
            .as_ref()
            .and_then(|o| o.get::<Option<f32>>("line_height").ok().flatten())
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| (v * 100.0).round().clamp(10.0, 1000.0) as u16)
            .unwrap_or(0);
        // letter spacing in logical px -> thousandths of an em
        let spacing = opts
            .as_ref()
            .and_then(|o| o.get::<Option<f32>>("letter_spacing").ok().flatten())
            .filter(|v| v.is_finite())
            .map(|v| (v / size * 1000.0).round().clamp(-500.0, 5000.0) as i16)
            .unwrap_or(0);
        Key { text: s.to_string(), family, size: (size * self.scale * 100.0).round().max(100.0) as u32, bold, italic, wrap, align, line_height, spacing }
    }

    /// Logical (w, h) of a key.
    fn measure(&self, key: &Key) -> (f32, f32) {
        let (w, h) = self.text.borrow_mut().measure(key);
        (w / self.scale, h / self.scale)
    }

    /// Shorten text with an ellipsis until it fits `maxw`.
    fn elide(&self, mut key: Key, maxw: f32) -> Key {
        if self.measure(&key).0 <= maxw {
            return key;
        }
        let chars: Vec<char> = key.text.chars().collect();
        let (mut lo, mut hi) = (0usize, chars.len());
        let full = key.text.clone();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            key.text = chars[..mid].iter().collect::<String>() + "…";
            if self.measure(&key).0 <= maxw { lo = mid } else { hi = mid - 1 }
        }
        let _ = full;
        key.text = if lo == 0 { String::new() } else { chars[..lo].iter().collect::<String>() + "…" };
        key
    }
}

impl UserData for Frame {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("w", |_, this| Ok(this.w));
        f.add_field_method_get("h", |_, this| Ok(this.h));
        f.add_field_method_get("scale", |_, this| Ok(this.scale));
        f.add_field_method_get("output", |_, this| Ok(this.output.clone()));
        f.add_field_method_get("mx", |_, this| Ok(this.mouse.map(|m| m.0)));
        f.add_field_method_get("my", |_, this| Ok(this.mouse.map(|m| m.1)));
        f.add_field_method_get("down", |_, this| Ok(this.down));
    }

    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method_mut("rect", |_, this, (x, y, w, h, c): (f32, f32, f32, f32, Value)| {
            this.push_op(Op::Rect { x, y, w, h, c: color_of(c) });
            Ok(())
        });
        // ui:text(x, y, s, {color, font, size, bold, maxw}) -> width
        // any bytes: invalid UTF-8 (a Latin-1 file name, text cut mid-character) shows U+FFFD, never a draw error
        m.add_method_mut("text", |_, this, (x, y, s, opts): (f32, f32, mlua::LuaString, Option<Table>)| {
            let s = s.to_string_lossy();
            let mut key = this.key(&s, &opts);
            if let Some(maxw) = opts.as_ref().and_then(|o| o.get::<Option<f32>>("maxw").ok().flatten()) {
                key = this.elide(key, maxw);
            }
            let c = opts.as_ref().map(|o| color_of(o.get("color").unwrap_or(Value::Nil))).unwrap_or([255; 4]);
            let (w, _) = this.measure(&key);
            this.push_op(Op::Text { x, y, key, c });
            Ok(w)
        });
        // ui:rrect(x, y, w, h, radius, color | gradient, stroke_width?)
        m.add_method_mut("rrect", |_, this, (x, y, w, h, r, c, sw): (f32, f32, f32, f32, f32, Value, Option<f32>)| {
            let s = this.scale;
            let sw = sw.unwrap_or(0.0);
            let inset = sw * s / 2.0;
            let grad = if let Value::Table(t) = &c { grad_of(t, x * s, y * s, w * s, h * s) } else { None };
            if let Some(path) = rrect_path(x * s + inset, y * s + inset, w * s - 2.0 * inset, h * s - 2.0 * inset, r * s) {
                this.push_op(Op::Shape { path, c: color_of(c), stroke: sw * s, grad, style: None });
            }
            Ok(())
        });
        // ui:gradient(x, y, w, h, {"#from", "#to", angle = 90} | {stops = {{0, c}, ...}}, radius?)
        m.add_method_mut("gradient", |_, this, (x, y, w, h, g, r): (f32, f32, f32, f32, Table, Option<f32>)| {
            let s = this.scale;
            let grad = grad_of(&g, x * s, y * s, w * s, h * s);
            if let Some(path) = rrect_path(x * s, y * s, w * s, h * s, r.unwrap_or(0.0) * s) {
                this.push_op(Op::Shape { path, c: [0; 4], stroke: 0.0, grad, style: None });
            }
            Ok(())
        });
        // ui:circle(cx, cy, r, color, stroke_width?)
        m.add_method_mut("circle", |_, this, (cx, cy, r, c, sw): (f32, f32, f32, Value, Option<f32>)| {
            let s = this.scale;
            if let Some(path) = tiny_skia::PathBuilder::from_circle(cx * s, cy * s, r * s) {
                let grad = if let Value::Table(t) = &c { grad_of(t, (cx - r) * s, (cy - r) * s, 2.0 * r * s, 2.0 * r * s) } else { None };
                this.push_op(Op::Shape { path, c: color_of(c), stroke: sw.unwrap_or(0.0) * s, grad, style: None });
            }
            Ok(())
        });
        // ui:polyline({x1, y1, x2, y2, ...}, color, width = 1): stroked open path
        // (round caps), e.g. a checkmark
        m.add_method_mut("polyline", |_, this, (pts, c, w): (Vec<f32>, Value, Option<f32>)| {
            let s = this.scale;
            if pts.len() < 4 {
                return Ok(());
            }
            let mut pb = tiny_skia::PathBuilder::new();
            pb.move_to(pts[0] * s, pts[1] * s);
            for p in pts[2..].as_chunks::<2>().0 {
                pb.line_to(p[0] * s, p[1] * s);
            }
            if let Some(path) = pb.finish() {
                this.push_op(Op::Shape { path, c: color_of(c), stroke: w.unwrap_or(1.0).max(0.1) * s, grad: None, style: None });
            }
            Ok(())
        });
        // ui:path(d, {fill, stroke, width = 1, cap = "butt", join = "miter", dash = {on, off, ...}, dash_offset,
        //            even_odd, x, y, scale}) — SVG path data (string, or a table of commands and numbers)
        m.add_method_mut("path", |_, this, (d, o): (Value, Option<Table>)| {
            let d = match d {
                Value::String(s) => s.to_string_lossy(),
                Value::Table(t) => {
                    let mut out = String::new();
                    for v in t.sequence_values::<Value>().flatten() {
                        match v {
                            Value::String(s) => out.push_str(&s.to_string_lossy()),
                            Value::Integer(i) => out.push_str(&i.to_string()),
                            Value::Number(n) => out.push_str(&n.to_string()),
                            _ => {}
                        }
                        out.push(' ');
                    }
                    out
                }
                _ => return Ok(()),
            };
            let Some(path) = crate::path::parse(&d) else { return Ok(()) };
            let Some(o) = o else {
                // no options: a 1 px white outline, like an SVG with stroke but no fill
                let s = this.scale;
                let Some(path) = path.transform(Transform::from_scale(s, s)) else { return Ok(()) };
                this.push_op(Op::Shape { path, c: [255; 4], stroke: s, grad: None, style: Some(Rc::new(svg_style())) });
                return Ok(());
            };
            push_path(this, path, &o);
            Ok(())
        });
        // ui:arc(cx, cy, r, from_deg, to_deg, color, width?, {cap = "round", dash}) — 0° = 3 o'clock, clockwise;
        // with a width: a stroked arc (progress rings), without: a filled pie wedge
        m.add_method_mut("arc", |lua, this, (cx, cy, r, a0, a1, c, w, o): (f32, f32, f32, f32, f32, Value, Option<f32>, Option<Table>)| {
            let stroked = w.is_some_and(|w| w > 0.0);
            let Some(path) = crate::path::arc(cx, cy, r, a0, a1, !stroked) else { return Ok(()) };
            // a private copy: the caller's options table is never modified
            let copy = lua.create_table()?;
            if let Some(o) = o {
                for (k, v) in o.pairs::<Value, Value>().flatten() {
                    copy.set(k, v)?;
                }
            }
            let o = copy;
            if stroked {
                o.set("stroke", c)?;
                o.set("width", w)?;
                if o.get::<Option<String>>("cap")?.is_none() {
                    o.set("cap", "round")?;
                }
            } else {
                o.set("fill", c)?;
            }
            push_path(this, path, &o);
            Ok(())
        });
        m.add_method("measure", |_, this, (s, opts): (mlua::LuaString, Option<Table>)| {
            let s = s.to_string_lossy();
            let mut key = this.key(&s, &opts);
            if let Some(maxw) = opts.as_ref().and_then(|o| o.get::<Option<f32>>("maxw").ok().flatten()) {
                key = this.elide(key, maxw);
            }
            Ok(this.measure(&key))
        });
        // ui:image(x, y, w, h, path_or_icon_name)
        // ui:image(x, y, w, h, src, {cover=bool, opacity=0..1})
        m.add_method_mut("image", |_, this, (x, y, w, h, src, o): (f32, f32, f32, f32, String, Option<Table>)| {
            let cover = o.as_ref().and_then(|o| o.get::<Option<bool>>("cover").ok().flatten()).unwrap_or(false);
            let opacity = o.as_ref().and_then(|o| o.get::<Option<f32>>("opacity").ok().flatten()).unwrap_or(1.0);
            let cache = o.as_ref().and_then(|o| o.get::<Option<bool>>("cache").ok().flatten()).unwrap_or(false);
            let radius = o.as_ref().and_then(|o| o.get::<Option<f32>>("radius").ok().flatten()).unwrap_or(0.0).max(0.0);
            // frame = n: that frame of an animated image (1-based, wraps); see ox.animated
            let frame = o.as_ref().and_then(|o| o.get::<Option<i64>>("frame").ok().flatten());
            let anim_frame = frame.and_then(|n| {
                let px = ((w.max(h)) * this.scale).round() as u32;
                let a = this.images.borrow_mut().animation(&src, px)?;
                let k = a.frames.len() as i64;
                Some(a.frames[((n - 1).rem_euclid(k)) as usize].0.clone())
            });
            let img = if let Some(f) = anim_frame {
                Some(f)
            } else if cover {
                let (pw, ph) = ((w * this.scale).round() as u32, (h * this.scale).round() as u32);
                this.images.borrow_mut().get_cover(&src, pw, ph, cache)
            } else {
                let px = ((w.max(h)) * this.scale).round() as u32;
                this.images.borrow_mut().get(&src, px)
            };
            // effects (QML ColorOverlay / MultiEffect): tint = colour (keeps the alpha: symbolic icons),
            // grayscale = true | 0..1, brightness = -1..1
            let fx = Effect {
                tint: o.as_ref().and_then(|o| o.get::<Option<String>>("tint").ok().flatten()).map(|c| parse_color(&c)),
                gray: o.as_ref().and_then(|o| o.get::<Value>("grayscale").ok()).map(|v| match v {
                    Value::Boolean(true) => 255,
                    Value::Number(n) => (n.clamp(0.0, 1.0) * 255.0).round() as u8,
                    Value::Integer(n) => (n.clamp(0, 1) * 255) as u8,
                    _ => 0,
                }).unwrap_or(0),
                bright: o.as_ref().and_then(|o| o.get::<Option<f32>>("brightness").ok().flatten())
                    .filter(|b| b.is_finite()).map(|b| (b.clamp(-1.0, 1.0) * 255.0).round() as i16).unwrap_or(0),
            };
            let img = img.map(|i| if fx.is_none() { i } else { effect(&i, fx) });
            if let Some(img) = img {
                this.push_op(Op::Image { x, y, w, h, img, opacity, cover, radius });
                Ok(true)
            } else {
                Ok(false)
            }
        });
        // ui:push_clip(x, y, w, h): clip to the intersection with the current clip
        // ui:push_clip(x, y, w, h, radius?): with a radius, everything until the matching pop_clip is
        // clipped to a rounded rect (Quickshell ClippingRectangle)
        m.add_method_mut("push_clip", |_, this, (x, y, w, h, radius): (f32, f32, f32, f32, Option<f32>)| {
            let (x, y, w, h) = this.map_rect(x, y, w, h);
            if let Some(rad) = radius.filter(|r| r.is_finite() && *r > 0.0) {
                let saved = std::mem::take(&mut this.ops);
                this.groups.push((saved, [x, y, w.max(0.0), h.max(0.0)], rad, this.clip_stack.len()));
            }
            let r = match this.clip {
                None => [x, y, w.max(0.0), h.max(0.0)],
                Some([cx, cy, cw, ch]) => {
                    let (x0, y0) = (x.max(cx), y.max(cy));
                    let (x1, y1) = ((x + w).min(cx + cw), (y + h).min(cy + ch));
                    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
                }
            };
            this.clip_stack.push(this.clip);
            this.clip = Some(r);
            this.ops.push(Op::Clip(Some(r)));
            Ok(())
        });
        // ui:pop_clip(): back to the clip before the matching push_clip
        m.add_method_mut("pop_clip", |_, this, ()| {
            this.clip = this.clip_stack.pop().flatten();
            this.close_group();
            this.ops.push(Op::Clip(this.clip));
            Ok(())
        });
        m.add_method_mut("clip", |_, this, (x, y, w, h): (Option<f32>, Option<f32>, Option<f32>, Option<f32>)| {
            let r = match (x, y, w, h) {
                (Some(x), Some(y), Some(w), Some(h)) => Some([x, y, w, h]),
                _ => None,
            };
            this.clip = r;
            this.ops.push(Op::Clip(r));
            Ok(())
        });
        // ui:push_transform{translate = {dx, dy}, rotate = deg, scale = s | {sx, sy}, origin = {ox, oy}} /
        // ui:pop_transform(): affine transforms for everything drawn in between (QML `rotation`, `scale`,
        // `transform`). Rotation and scale happen around `origin` (default 0, 0). Shapes stay vector-exact;
        // text and images are drawn through a small layer. Input areas, hover tests and clips use the
        // transformed rect's bounding box.
        m.add_method_mut("push_transform", |_, this, o: Table| {
            let num = |k: &str| o.get::<Option<f32>>(k).ok().flatten().filter(|v| v.is_finite());
            let pair = |k: &str| -> Option<(f32, f32)> {
                let t = o.get::<Option<Table>>(k).ok().flatten()?;
                let a = t.get::<Option<f32>>(1).ok().flatten().or(t.get::<Option<f32>>("x").ok().flatten())?;
                let b = t.get::<Option<f32>>(2).ok().flatten().or(t.get::<Option<f32>>("y").ok().flatten())?;
                (a.is_finite() && b.is_finite()).then_some((a, b))
            };
            let (tx, ty) = pair("translate").unwrap_or((0.0, 0.0));
            let (ox, oy) = pair("origin").unwrap_or((0.0, 0.0));
            let (sx, sy) = pair("scale").or_else(|| num("scale").map(|v| (v, v))).unwrap_or((1.0, 1.0));
            let rot = num("rotate").unwrap_or(0.0);
            let local = Transform::from_translate(tx + ox, ty + oy)
                .pre_concat(Transform::from_rotate(rot))
                .pre_concat(Transform::from_scale(sx, sy))
                .pre_concat(Transform::from_translate(-ox, -oy));
            let cur = this.xf.last().copied().unwrap_or_default();
            this.xf.push(cur.pre_concat(local));
            Ok(())
        });
        m.add_method_mut("pop_transform", |_, this, ()| {
            this.xf.pop();
            Ok(())
        });
        // ui:area(x, y, w, h, {click=fn(btn), wheel=fn(dir), key=...})
        m.add_method_mut("area", |lua, this, (x, y, w, h, t): (f32, f32, f32, f32, Table)| {
            // under a transform: its bounding box (exact for translate / scale)
            let (x, y, w, h) = this.map_rect(x, y, w, h);
            // hidden parts of an area (outside ui:clip) don't take input
            let (mut x, mut y, mut w, mut h) = (x, y, w, h);
            if let Some([cx, cy, cw, ch]) = this.clip {
                let (x1, y1) = ((x + w).min(cx + cw), (y + h).min(cy + ch));
                x = x.max(cx);
                y = y.max(cy);
                w = x1 - x;
                h = y1 - y;
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
            }
            let handlers = lua.create_registry_value(t)?;
            this.areas.push(Area { x, y, w, h, handlers });
            Ok(())
        });
        // ui:ime_cursor(x, y, w, h): where the text cursor is (IME candidate window placement)
        m.add_method_mut("ime_cursor", |_, this, (x, y, w, h): (f32, f32, f32, f32)| {
            this.ime_cursor = Some([x, y, w, h]);
            Ok(())
        });
        // ui:input(x, y, w, h): this rect takes pointer input even without an area (input = "areas" panels)
        m.add_method_mut("input", |_, this, (x, y, w, h): (f32, f32, f32, f32)| {
            let (x, y, w, h) = this.map_rect(x, y, w, h);
            this.input.push([x, y, w.max(0.0), h.max(0.0)]);
            Ok(())
        });
        // ui:drag() -> x, y, accepted, {mime, ...} while something is dragged over this panel (nil otherwise):
        // highlight drop zones (QML DropArea.containsDrag)
        m.add_method("drag", |lua, this, ()| match &this.drag {
            Some((x, y, ok, mimes)) => Ok((Some(*x), Some(*y), Some(*ok), Some(lua.create_sequence_from(mimes.clone())?))),
            None => Ok((None, None, None, None)),
        });
        // ui:pointer() -> x, y (panel coordinates) or nil when the pointer is elsewhere
        m.add_method("pointer", |_, this, ()| Ok((this.mouse.map(|m| m.0), this.mouse.map(|m| m.1))));
        m.add_method("hover", |_, this, (x, y, w, h): (f32, f32, f32, f32)| {
            let (x, y, w, h) = this.map_rect(x, y, w, h);
            Ok(this.mouse.is_some_and(|(mx, my)| mx >= x && my >= y && mx < x + w && my < y + h))
        });
    }
}

// A hot-path glyph blitter: the nine scalars are the whole job; a params struct would only add copies.
#[allow(clippy::too_many_arguments)]
fn blend(data: &mut [u8], pw: i32, ph: i32, clip: [i32; 4], x: i32, y: i32, w: u32, h: u32, c: Color) {
    let a = c.a() as u32;
    if a == 0 {
        return;
    }
    let (r, g, b) = (c.r() as u32 * a / 255, c.g() as u32 * a / 255, c.b() as u32 * a / 255);
    let inv = 255 - a;
    let x0 = x.max(0).max(clip[0]);
    let y0 = y.max(0).max(clip[1]);
    let x1 = (x + w as i32).min(pw).min(clip[2]);
    let y1 = (y + h as i32).min(ph).min(clip[3]);
    for yy in y0..y1 {
        for xx in x0..x1 {
            let i = ((yy * pw + xx) * 4) as usize;
            let d = &mut data[i..i + 4];
            d[0] = (r + d[0] as u32 * inv / 255) as u8;
            d[1] = (g + d[1] as u32 * inv / 255) as u8;
            d[2] = (b + d[2] as u32 * inv / 255) as u8;
            d[3] = (a + d[3] as u32 * inv / 255) as u8;
        }
    }
}

/// Integer device-pixel rectangle `[x0, y0, x1, y1)`.
pub type IRect = [i32; 4];

fn isect(a: IRect, b: IRect) -> Option<IRect> {
    let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (r[2] > r[0] && r[3] > r[1]).then_some(r)
}

fn union(a: IRect, b: IRect) -> IRect {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn area(r: IRect) -> i64 {
    (r[2] - r[0]).max(0) as i64 * (r[3] - r[1]).max(0) as i64
}

/// Device-pixel clip rect of a `Clip` op.
fn clip_rect(r: &Option<[f32; 4]>, s: f32, pw: i32, ph: i32) -> IRect {
    match r {
        Some([x, y, w, h]) => [
            (x * s).floor() as i32,
            (y * s).floor() as i32,
            ((x + w) * s).ceil() as i32,
            ((y + h) * s).ceil() as i32,
        ],
        None => [0, 0, pw, ph],
    }
}

/// Bounds of every op in device pixels, clipped by the active `Clip` and the
/// panel. `None` for ops that draw nothing (clips, fully clipped ops).
pub fn op_bounds(ops: &[Op], s: f32, text: &mut Text, pw: i32, ph: i32) -> Vec<Option<IRect>> {
    let full = [0, 0, pw, ph];
    let mut clip = full;
    ops.iter()
        .map(|op| {
            let r = match op {
                Op::Clip(r) => {
                    clip = isect(clip_rect(r, s, pw, ph), full).unwrap_or([0, 0, 0, 0]);
                    return None;
                }
                Op::Rect { x, y, w, h, .. } => [
                    (x * s).round() as i32,
                    (y * s).round() as i32,
                    ((x + w) * s).round() as i32,
                    ((y + h) * s).round() as i32,
                ],
                Op::Text { x, y, key, .. } => {
                    let (ox, oy) = ((x * s).round() as i32, (y * s).round() as i32);
                    // exact glyph coverage (+1 px slack), not a padded line box
                    let i = text.ink(key)?;
                    [ox + i[0] - 1, oy + i[1] - 1, ox + i[2] + 1, oy + i[3] + 1]
                }
                Op::Image { x, y, w, h, .. } => [
                    (x * s).floor() as i32 - 2,
                    (y * s).floor() as i32 - 2,
                    ((x + w) * s).ceil() as i32 + 2,
                    ((y + h) * s).ceil() as i32 + 2,
                ],
                Op::Layer { t, w, h, .. } => layer_box(t, *w, *h),
                Op::Rounded { rect, .. } => rounded_box(rect, s),
                Op::Shape { path, stroke, .. } => {
                    let b = path.bounds();
                    let e = stroke * 2.0 + 1.0; // miter tips reach up to 2x the width (limit 4);
                    [
                        (b.left() - e).floor() as i32,
                        (b.top() - e).floor() as i32,
                        (b.right() + e).ceil() as i32,
                        (b.bottom() + e).ceil() as i32,
                    ]
                }
            };
            isect(r, clip)
        })
        .collect()
}

/// What to repaint.
#[derive(Clone, Debug, PartialEq)]
pub enum Damage {
    Full,
    /// at most `MAX_RECTS` disjoint-ish rects; empty = nothing
    Rects(Vec<IRect>),
}

pub const MAX_RECTS: usize = 4;

impl Damage {
    pub fn none() -> Damage {
        Damage::Rects(vec![])
    }

    /// Rects to repaint for a `pw`×`ph` buffer.
    pub fn rects(&self, pw: i32, ph: i32) -> Vec<IRect> {
        match self {
            Damage::Full => vec![[0, 0, pw, ph]],
            Damage::Rects(r) => r.clone(),
        }
    }

    pub fn add(&mut self, other: &Damage, pw: i32, ph: i32) {
        *self = match (&*self, other) {
            (Damage::Full, _) | (_, Damage::Full) => Damage::Full,
            (Damage::Rects(a), Damage::Rects(b)) => merge(a.iter().chain(b).copied().collect(), pw, ph),
        };
    }

    pub fn bytes(&self, pw: i32, ph: i32) -> u64 {
        self.rects(pw, ph).iter().map(|r| area(*r) as u64 * 4).sum()
    }
}

/// Merge overlapping / nearby rects; more than `MAX_RECTS` collapse into one
/// bounding rect; more than half the buffer becomes `Full`.
pub fn merge(rects: Vec<IRect>, pw: i32, ph: i32) -> Damage {
    const NEAR: i32 = 8;
    let full = [0, 0, pw, ph];
    let mut r: Vec<IRect> = rects.into_iter().filter_map(|r| isect(r, full)).collect();
    if r.len() > 64 {
        let u = r.iter().copied().reduce(union).unwrap();
        r = vec![u];
    }
    'again: loop {
        for i in 0..r.len() {
            for j in i + 1..r.len() {
                let (a, b) = (r[i], r[j]);
                let grown = [a[0] - NEAR, a[1] - NEAR, a[2] + NEAR, a[3] + NEAR];
                if isect(grown, b).is_some() {
                    r[i] = union(a, b);
                    r.swap_remove(j);
                    continue 'again;
                }
            }
        }
        break;
    }
    if r.len() > MAX_RECTS {
        let u = r.iter().copied().reduce(union).unwrap();
        r = vec![u];
    }
    let total: i64 = r.iter().map(|x| area(*x)).sum();
    if total * 2 > area(full) { Damage::Full } else { Damage::Rects(r) }
}

/// Damage between two frames drawn at the same geometry. Ops are compared
/// index-wise: a pixel outside every damaged rect is touched by the same ops,
/// in the same order, with the same parameters in both frames, so it is
/// unchanged (this holds for lists of different lengths too).
pub fn diff(old: &[Op], ob: &[Option<IRect>], new: &[Op], nb: &[Option<IRect>], pw: i32, ph: i32) -> Damage {
    let mut rects = vec![];
    for i in 0..old.len().max(new.len()) {
        let (o, n) = (old.get(i), new.get(i));
        let (bo, bn) = (ob.get(i).copied().flatten(), nb.get(i).copied().flatten());
        let changed = match (o, n) {
            (Some(o), Some(n)) => bo != bn || !o.same(n),
            _ => true,
        };
        if changed {
            rects.extend(bo);
            rects.extend(bn);
        }
    }
    merge(rects, pw, ph)
}

/// Draw `ops` into `pix`, whose top-left is at device pixel `off`. With
/// Device box of a rounded clip (whole pixels around its logical rect).
fn rounded_box(r: &[f32; 4], s: f32) -> IRect {
    [(r[0] * s).floor() as i32, (r[1] * s).floor() as i32, ((r[0] + r[2]) * s).ceil() as i32, ((r[1] + r[3]) * s).ceil() as i32]
}

/// Device bounding box of a layer drawn with `t` (+1 px for bilinear edges).
fn layer_box(t: &Transform, w: u32, h: u32) -> IRect {
    let mut pts = [
        tiny_skia::Point::from_xy(0.0, 0.0),
        tiny_skia::Point::from_xy(w as f32, 0.0),
        tiny_skia::Point::from_xy(0.0, h as f32),
        tiny_skia::Point::from_xy(w as f32, h as f32),
    ];
    t.map_points(&mut pts);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    [x0.floor() as i32 - 1, y0.floor() as i32 - 1, x1.ceil() as i32 + 1, y1.ceil() as i32 + 1]
}

/// Draw something anti-aliased (a shape or a transformed layer) whose bounds in this pixmap are `sb`,
/// honouring the clip: straight into the pixmap when it lies inside the clip (or there is none),
/// otherwise rasterised into a scratch pixmap the size of its visible part and blended in. The
/// choice depends only on the bounds against the clip cut to the panel, so partial and full redraws
/// rasterise it identically. `draw` gets the pixmap and the device -> pixmap translation.
fn clipped(pix: &mut PixmapMut, sb: IRect, uclip: Option<IRect>, panel: IRect, f: (f32, f32), draw: &mut dyn FnMut(&mut PixmapMut, Transform)) {
    match uclip {
        None => draw(pix, Transform::from_translate(-f.0, -f.1)),
        Some(u) if isect(sb, panel).is_none_or(|v| isect(v, u) == Some(v)) => draw(pix, Transform::from_translate(-f.0, -f.1)),
        Some(u) => {
            let Some(r) = isect(sb, u) else { return };
            let Some(mut tmp) = Pixmap::new((r[2] - r[0]) as u32, (r[3] - r[1]) as u32) else { return };
            draw(&mut tmp.as_mut(), Transform::from_translate(-f.0 - r[0] as f32, -f.1 - r[1] as f32));
            pix.draw_pixmap(r[0], r[1], tmp.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
        }
    }
}

fn shape_into(pix: &mut PixmapMut, path: &tiny_skia::Path, p: &Paint, stroke: f32, style: Option<&Style>, t: Transform) {
    if stroke > 0.0 {
        let mut st = tiny_skia::Stroke { width: stroke, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
        if let Some(sty) = style {
            st.line_cap = sty.cap;
            st.line_join = sty.join;
            st.dash = sty.dash.as_ref().and_then(|(d, o)| tiny_skia::StrokeDash::new(d.clone(), *o));
        }
        pix.stroke_path(path, p, &st, t, None);
    } else {
        let rule = if style.is_some_and(|s| s.even_odd) { tiny_skia::FillRule::EvenOdd } else { tiny_skia::FillRule::Winding };
        pix.fill_path(path, p, rule, t, None);
    }
}

/// `only = Some((rect, bounds))`, ops whose bounds miss `rect` are skipped.
/// `panel` is the whole buffer in device px (a partial redraw paints a smaller pixmap at `off`).
#[allow(clippy::too_many_arguments)]
fn paint(ops: &[Op], s: f32, text: &mut Text, pix: &mut PixmapMut, off: (i32, i32), panel: IRect, only: Option<(IRect, &[Option<IRect>])>) {
    let (pw, ph) = (pix.width() as i32, pix.height() as i32);
    let (fx, fy) = (off.0 as f32, off.1 as f32);
    let shift = |r: IRect| [r[0] - off.0, r[1] - off.1, r[2] - off.0, r[3] - off.1];
    let mut clip = [0, 0, pw, ph];
    // the clip cut to the panel (not to this pixmap) in this pixmap's coordinates, None = no clip.
    // Shapes decide on it: whether a shape goes through the clipped path depends only on its
    // bounds, so a partial redraw rasterises it exactly like a full one.
    let panel_abs = panel;
    let panel = shift(panel);
    let mut uclip: Option<IRect> = None;
    for (i, op) in ops.iter().enumerate() {
        if let Op::Clip(r) = op {
            clip = match r {
                Some(_) => isect(shift(clip_rect(r, s, i32::MAX, i32::MAX)), [0, 0, pw, ph]).unwrap_or([0, 0, 0, 0]),
                None => [0, 0, pw, ph],
            };
            uclip = r.as_ref().map(|_| isect(shift(clip_rect(r, s, i32::MAX, i32::MAX)), panel).unwrap_or([0, 0, 0, 0]));
            continue;
        }
        if let Some((rect, b)) = only
            && !b.get(i).copied().flatten().is_some_and(|b| isect(b, rect).is_some()) {
                continue;
            }
        if clip[2] <= clip[0] || clip[3] <= clip[1] {
            continue;
        }
        match op {
            Op::Clip(_) => {}
            Op::Shape { path, c, stroke, grad, style } => {
                let mut p = Paint::default();
                match grad.as_ref().and_then(|g| g.shader()) {
                    Some(sh) => p.shader = sh,
                    None => p.set_color_rgba8(c[0], c[1], c[2], c[3]),
                }
                p.anti_alias = true;
                let b = path.bounds();
                let e = stroke * 2.0 + 1.0;
                let sb = [
                    (b.left() - e).floor() as i32 - off.0,
                    (b.top() - e).floor() as i32 - off.1,
                    (b.right() + e).ceil() as i32 - off.0,
                    (b.bottom() + e).ceil() as i32 - off.1,
                ];
                clipped(pix, sb, uclip, panel, (fx, fy), &mut |px, t| shape_into(px, path, &p, *stroke, style.as_deref(), t));
            }
            Op::Rounded { ops: inner, rect, radius } => {
                // the group's box cut to the outer clip and the panel (absolute device px): never a scratch
                // buffer for parts nobody can see. Both are the same in full and partial redraws.
                let outer = uclip.map(|u| [u[0] + off.0, u[1] + off.1, u[2] + off.0, u[3] + off.1]).unwrap_or(panel_abs);
                let Some(b) = isect(rounded_box(rect, s), outer) else { continue };
                let (bw, bh) = ((b[2] - b[0]).max(0) as u32, (b[3] - b[1]).max(0) as u32);
                let Some(mut tmp) = Pixmap::new(bw, bh) else { continue };
                paint(inner, s, text, &mut tmp.as_mut(), (b[0], b[1]), panel_abs, None);
                let Some(mut mask) = tiny_skia::Mask::new(bw, bh) else { continue };
                if let Some(path) = rrect_path(rect[0] * s - b[0] as f32, rect[1] * s - b[1] as f32, rect[2] * s, rect[3] * s, radius * s) {
                    mask.fill_path(&path, tiny_skia::FillRule::Winding, true, Transform::identity());
                }
                tmp.apply_mask(&mask);
                let sb = [b[0] - off.0, b[1] - off.1, b[2] - off.0, b[3] - off.1];
                let (ox0, oy0) = (b[0] as f32, b[1] as f32);
                clipped(pix, sb, uclip, panel, (fx, fy), &mut |px, t| {
                    px.draw_pixmap(0, 0, tmp.as_ref(), &tiny_skia::PixmapPaint::default(), t.pre_concat(Transform::from_translate(ox0, oy0)), None)
                });
            }
            Op::Layer { ops: inner, t: lt, w, h } => {
                let Some(mut lp) = Pixmap::new(*w, *h) else { continue };
                paint(inner, s, text, &mut lp.as_mut(), (0, 0), [0, 0, *w as i32, *h as i32], None);
                let bx = layer_box(lt, *w, *h);
                let sb = [bx[0] - off.0, bx[1] - off.1, bx[2] - off.0, bx[3] - off.1];
                let paint_px = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
                clipped(pix, sb, uclip, panel, (fx, fy), &mut |px, t| {
                    px.draw_pixmap(0, 0, lp.as_ref(), &paint_px, t.pre_concat(*lt), None)
                });
            }
            Op::Rect { x, y, w, h, c } => {
                let x0 = ((x * s).round() as i32 - off.0).max(clip[0]);
                let y0 = ((y * s).round() as i32 - off.1).max(clip[1]);
                let x1 = (((x + w) * s).round() as i32 - off.0).min(clip[2]);
                let y1 = (((y + h) * s).round() as i32 - off.1).min(clip[3]);
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                let mut p = Paint::default();
                p.set_color_rgba8(c[0], c[1], c[2], c[3]);
                p.anti_alias = false;
                if let Some(r) = Rect::from_xywh(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32) {
                    pix.fill_rect(r, &p, Transform::identity(), None);
                }
            }
            Op::Text { x, y, key, c } => {
                let ox = (x * s).round() as i32 - off.0;
                let oy = (y * s).round() as i32 - off.1;
                let data = pix.data_mut();
                text.draw(key, Color::rgba(c[0], c[1], c[2], c[3]), |gx, gy, gw, gh, col| {
                    blend(data, pw, ph, clip, ox + gx, oy + gy, gw, gh, col)
                });
            }
            Op::Image { x, y, w, h, img, opacity, cover, radius } => {
                let tw = w * s;
                let th = h * s;
                let (sx, sy) = if *cover {
                    (1.0, 1.0)
                } else {
                    // contain: keep aspect ratio, centre in box
                    let k = (tw / img.width() as f32).min(th / img.height() as f32);
                    (k, k)
                };
                let dx = (tw - img.width() as f32 * sx) / 2.0;
                let dy = (th - img.height() as f32 * sy) / 2.0;
                let mask = if clip == [0, 0, pw, ph] {
                    None
                } else {
                    let mut m = tiny_skia::Mask::new(pw as u32, ph as u32).unwrap();
                    if let Some(r) = Rect::from_ltrb(clip[0] as f32, clip[1] as f32, clip[2] as f32, clip[3] as f32) {
                        m.fill_path(
                            &tiny_skia::PathBuilder::from_rect(r),
                            tiny_skia::FillRule::Winding,
                            false,
                            Transform::identity(),
                        );
                    }
                    Some(m)
                };
                // Scale at the origin first, then blit at an integer offset:
                // bilinear sampling with a scale is not exactly translation-
                // invariant, and partial redraws use a different pixmap origin.
                let (ix, iy) = ((x * s + dx).round() - fx, (y * s + dy).round() - fy);
                let is_scaled = (sx - 1.0).abs() >= 1e-6 || (sy - 1.0).abs() >= 1e-6;
                // Scale at the image's own origin (cached across frames), then
                // blit at an integer offset: bilinear sampling with a scale is
                // not exactly translation-invariant, and partial redraws use
                // other pixmap origins. Images too big to cache are drawn
                // through a transform (bounded memory, possibly ±1 at seams).
                let cached = if is_scaled { scaled_copy(img, sx, sy) } else { Some(img.clone()) };
                let Some(src) = cached else {
                    pix.draw_pixmap(
                        0,
                        0,
                        img.as_ref().as_ref(),
                        &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, opacity: *opacity, ..Default::default() },
                        Transform::from_scale(sx, sy).post_translate(ix, iy),
                        mask.as_ref(),
                    );
                    continue;
                };
                if *radius > 0.0 {
                    // rounded corners: fill the image's rounded rect with the image as a pattern
                    let (iw, ih) = (src.width() as f32, src.height() as f32);
                    if let Some(path) = rrect_path(ix, iy, iw, ih, radius * s) {
                        let p = Paint {
                            anti_alias: true,
                            shader: tiny_skia::Pattern::new(
                                src.as_ref().as_ref(),
                                tiny_skia::SpreadMode::Pad,
                                tiny_skia::FilterQuality::Nearest,
                                *opacity,
                                Transform::from_translate(ix, iy),
                            ),
                            ..Default::default()
                        };
                        pix.fill_path(&path, &p, tiny_skia::FillRule::Winding, Transform::identity(), mask.as_ref());
                    }
                } else {
                    pix.draw_pixmap(
                        ix as i32,
                        iy as i32,
                        src.as_ref().as_ref(),
                        &tiny_skia::PixmapPaint { opacity: *opacity, ..Default::default() },
                        Transform::identity(),
                        mask.as_ref(),
                    );
                }
            }
        }
    }
}

/// (source, target w, target h, scaled copy) of the last scaled images drawn
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Effect {
    tint: Option<Rgba>,
    gray: u8,
    bright: i16,
}
impl Effect {
    fn is_none(&self) -> bool {
        self.tint.is_none() && self.gray == 0 && self.bright == 0
    }
}
type EffectEntry = (std::rc::Weak<Pixmap>, Effect, Rc<Pixmap>);
thread_local! {
    /// recoloured copies of images, most recent first (the same icon tinted every frame is one entry)
    static EFFECTS: RefCell<Vec<EffectEntry>> = const { RefCell::new(Vec::new()) };
}
/// `img` with an effect applied (premultiplied RGBA), cached while the source lives (≤ 32 entries).
fn effect(img: &Rc<Pixmap>, fx: Effect) -> Rc<Pixmap> {
    if let Some(hit) = EFFECTS.with(|c| {
        let mut c = c.borrow_mut();
        c.retain(|e| e.0.strong_count() > 0);
        let i = c.iter().position(|e| e.1 == fx && e.0.upgrade().is_some_and(|s| Rc::ptr_eq(&s, img)))?;
        let e = c.remove(i);
        let r = e.2.clone();
        c.insert(0, e);
        Some(r)
    }) {
        return hit;
    }
    let mut out = (**img).clone();
    for px in out.data_mut().as_chunks_mut::<4>().0 {
        let a = px[3] as i32;
        if a == 0 {
            continue;
        }
        let (mut r, mut g, mut b) = (px[0] as i32, px[1] as i32, px[2] as i32);
        if fx.gray > 0 {
            let y = (r * 54 + g * 183 + b * 19) >> 8; // Rec. 709 luma, premultiplied stays premultiplied
            let k = fx.gray as i32;
            r += (y - r) * k / 255;
            g += (y - g) * k / 255;
            b += (y - b) * k / 255;
        }
        if fx.bright != 0 {
            let d = fx.bright as i32 * a / 255;
            r = (r + d).clamp(0, a);
            g = (g + d).clamp(0, a);
            b = (b + d).clamp(0, a);
        }
        let mut na = a;
        if let Some(t) = fx.tint {
            // the shape (alpha) of the image in the tint colour; the tint's own alpha scales it
            na = a * t[3] as i32 / 255;
            r = t[0] as i32 * na / 255;
            g = t[1] as i32 * na / 255;
            b = t[2] as i32 * na / 255;
        }
        *px = [r as u8, g as u8, b as u8, na as u8];
    }
    let out = Rc::new(out);
    EFFECTS.with(|c| {
        let mut c = c.borrow_mut();
        c.insert(0, (Rc::downgrade(img), fx, out.clone()));
        // at most 256 copies and 24 MB (most recent first); a launcher grid of tinted icons fits
        let mut bytes = 0usize;
        let keep = c
            .iter()
            .position(|e| {
                bytes += e.2.data().len();
                bytes > 24 << 20
            })
            .unwrap_or(c.len())
            .clamp(1, 256);
        c.truncate(keep);
    });
    out
}

type ScaledEntry = (std::rc::Weak<Pixmap>, u32, u32, Rc<Pixmap>);
thread_local! {
    /// scaled copies of images: (source, sx bits, sy bits, copy), most recent first
    static SCALED: RefCell<Vec<ScaledEntry>> = const { RefCell::new(Vec::new()) };
}

/// `img` scaled by (sx, sy), cached while the source lives (≤ 16 entries,
/// ≤ 16 MB in total). None for copies over 16 MB.
fn scaled_copy(img: &Rc<Pixmap>, sx: f32, sy: f32) -> Option<Rc<Pixmap>> {
    const BUDGET: usize = 16 << 20;
    let (w2, h2) = ((img.width() as f32 * sx).ceil().max(1.0) as u32, (img.height() as f32 * sy).ceil().max(1.0) as u32);
    if w2 as usize * h2 as usize * 4 > BUDGET {
        return None;
    }
    SCALED.with(|c| {
        let mut c = c.borrow_mut();
        let hit = c.iter().position(|(src, bx, by, _)| {
            *bx == sx.to_bits() && *by == sy.to_bits() && src.upgrade().is_some_and(|s| Rc::ptr_eq(&s, img))
        });
        if let Some(i) = hit {
            let e = c.remove(i);
            let out = e.3.clone();
            c.insert(0, e);
            return Some(out);
        }
        let mut p2 = Pixmap::new(w2, h2)?;
        p2.draw_pixmap(
            0,
            0,
            img.as_ref().as_ref(),
            &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() },
            Transform::from_scale(sx, sy),
            None,
        );
        let out = Rc::new(p2);
        c.insert(0, (Rc::downgrade(img), sx.to_bits(), sy.to_bits(), out.clone()));
        // drop copies of images that are gone, then keep within the budget
        c.retain(|(src, ..)| src.strong_count() > 0);
        let mut total = 0;
        let mut keep = 0;
        for (i, e) in c.iter().enumerate() {
            total += e.3.data().len();
            if i >= 16 || (total > BUDGET && i > 0) {
                break;
            }
            keep = i + 1;
        }
        c.truncate(keep);
        Some(out)
    })
}

/// Rasterise recorded ops into `pix` (sized to physical pixels), RGBA.
pub fn rasterize(frame: &Frame, pix: &mut PixmapMut) {
    pix.fill(tiny_skia::Color::TRANSPARENT);
    let mut text = frame.text.borrow_mut();
    let full = [0, 0, pix.width() as i32, pix.height() as i32];
    paint(&frame.ops, frame.scale, &mut text, pix, (0, 0), full, None);
    text.end_frame();
}

/// Render `frame` into a `pw`×`ph` BGRA (wl_shm Argb8888) buffer that holds an
/// older frame, repainting only `damage`. `bounds` = `op_bounds` of the frame.
#[cfg(test)]
pub fn render(frame: &Frame, bounds: &[Option<IRect>], canvas: &mut [u8], pw: i32, ph: i32, damage: &Damage) {
    render_with_opacity(frame, bounds, canvas, pw, ph, damage, 255)
}

/// premultiplied channel × panel opacity (0..=255); 255 = unchanged
#[inline]
fn fade(v: u8, a: u32) -> u8 {
    if a == 255 { v } else { ((v as u32 * a + 127) / 255) as u8 }
}

/// `render` with the whole panel faded by `alpha` (0..=255). Applied to every
/// written pixel after rasterising, the same way in full and partial redraws.
pub fn render_with_opacity(frame: &Frame, bounds: &[Option<IRect>], canvas: &mut [u8], pw: i32, ph: i32, damage: &Damage, alpha: u32) {
    if *damage == Damage::Full {
        if let Some(mut pm) = PixmapMut::from_bytes(canvas, pw as u32, ph as u32) {
            rasterize(frame, &mut pm);
        }
        for px in canvas.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            if alpha != 255 {
                for c in px.iter_mut() {
                    *c = fade(*c, alpha);
                }
            }
        }
        return;
    }
    let mut text = frame.text.borrow_mut();
    // Paint each rect into a pixmap a few pixels larger than the rect and copy
    // back only the rect: tiny-skia's anti-aliasing differs in the pixels
    // right at a pixmap edge that cuts through a shape, so keep that edge
    // outside the damaged area (the real buffer edge is the same in both).
    const MARGIN: i32 = 4;
    for r in damage.rects(pw, ph) {
        let Some(r) = isect(r, [0, 0, pw, ph]) else { continue };
        let Some(t) = isect([r[0] - MARGIN, r[1] - MARGIN, r[2] + MARGIN, r[3] + MARGIN], [0, 0, pw, ph]) else { continue };
        // tiny-skia's anti-aliased path filling is not exactly translation-
        // invariant: when a shape touches this rect, paint in a pixmap whose
        // origin is the buffer's (sized up to the rect's far corner) so the
        // shape is rasterised exactly as in a full redraw. Text, rects and
        // images are integer blits and can use a rect-sized pixmap.
        // (Pixmap edges that cut through a shape change its anti-aliasing
        // too, so the pixmap also covers every such shape completely.)
        let mut far: Option<[i32; 2]> = None;
        for (o, b) in frame.ops.iter().zip(bounds) {
            let aa_path = matches!(o, Op::Shape { .. } | Op::Layer { .. } | Op::Rounded { .. }) || matches!(o, Op::Image { radius, .. } if *radius > 0.0);
            if let (true, Some(b)) = (aa_path, b)
                && isect(*b, t).is_some() {
                    let f = far.unwrap_or([t[2], t[3]]);
                    far = Some([f[0].max(b[2]), f[1].max(b[3])]);
                }
        }
        let t0 = match far {
            Some([fx, fy]) => [0, 0, fx.min(pw), fy.min(ph)],
            None => t,
        };
        let (tw, th) = ((t0[2] - t0[0]) as u32, (t0[3] - t0[1]) as u32);
        let Some(mut tmp) = Pixmap::new(tw, th) else { continue };
        paint(&frame.ops, frame.scale, &mut text, &mut tmp.as_mut(), (t0[0], t0[1]), [0, 0, pw, ph], Some((t, bounds)));
        let t = t0;
        // copy back, swizzling RGBA -> BGRA, touching only the damaged rows/cols
        let src = tmp.data();
        let (w, h) = ((r[2] - r[0]) as usize, (r[3] - r[1]) as usize);
        let (sx, sy) = ((r[0] - t[0]) as usize, (r[1] - t[1]) as usize);
        let srow = tw as usize * 4;
        for y in 0..h {
            let d0 = ((r[1] as usize + y) * pw as usize + r[0] as usize) * 4;
            let s0 = (sy + y) * srow + sx * 4;
            let dst = &mut canvas[d0..d0 + w * 4];
            for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src[s0..s0 + w * 4].as_chunks::<4>().0) {
                d[0] = fade(s[2], alpha);
                d[1] = fade(s[1], alpha);
                d[2] = fade(s[0], alpha);
                d[3] = fade(s[3], alpha);
            }
        }
    }
    text.end_frame();
}

/// Look up `name` in an area's handler table.
pub fn handler(lua: &mlua::Lua, area: &Area, name: &str) -> Option<Function> {
    let t: Table = lua.registry_value(&area.handlers).ok()?;
    t.get::<Option<Function>>(name).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(t: &str) -> Key {
        Key::plain(t, "monospace", 1300)
    }

    fn sample(c: Rgba) -> Vec<Op> {
        vec![
            Op::Rect { x: 0.0, y: 0.0, w: 100.0, h: 26.0, c: [0, 0, 0, 255] },
            Op::Clip(Some([0.0, 0.0, 50.0, 26.0])),
            Op::Text { x: 4.0, y: 5.0, key: key("12:00"), c },
            Op::Shape { path: rrect_path(1.0, 1.0, 20.0, 10.0, 3.0).unwrap(), c, stroke: 0.0, grad: None, style: None },
            Op::Clip(None),
        ]
    }

    #[test]
    fn same_frames() {
        assert!(same_ops(&sample([1, 2, 3, 255]), &sample([1, 2, 3, 255])));
        assert!(!same_ops(&sample([1, 2, 3, 255]), &sample([1, 2, 4, 255])));
        let mut b = sample([1, 2, 3, 255]);
        b.pop();
        assert!(!same_ops(&sample([1, 2, 3, 255]), &b));
        let mut b = sample([1, 2, 3, 255]);
        b[2] = Op::Text { x: 4.0, y: 5.0, key: key("12:01"), c: [1, 2, 3, 255] };
        assert!(!same_ops(&sample([1, 2, 3, 255]), &b));
        let mut b = sample([1, 2, 3, 255]);
        b[3] = Op::Shape { path: rrect_path(1.0, 1.0, 21.0, 10.0, 3.0).unwrap(), c: [1, 2, 3, 255], stroke: 0.0, grad: None, style: None };
        assert!(!same_ops(&sample([1, 2, 3, 255]), &b));
    }

    // ── damage tracking ──────────────────────────────────────────────────
    thread_local! {
        static TEXT: Rc<RefCell<Text>> = Rc::new(RefCell::new(Text::new()));
    }

    fn frame(ops: Vec<Op>, scale: f32) -> Frame {
        Frame {
            w: 0.0,
            h: 0.0,
            scale,
            output: String::new(),
            mouse: None,
            down: false,
            clip: None,
            clip_stack: vec![],
            xf: vec![],
            groups: vec![],
            drag: None,
            input: vec![],
            ime_cursor: None,
            ops,
            areas: vec![],
            text: TEXT.with(|t| t.clone()),
            images: Rc::new(RefCell::new(crate::image::Images::new())),
        }
    }

    fn txt(x: f32, y: f32, s: &str, scale: f32, c: Rgba) -> Op {
        Op::Text { x, y, key: Key::plain(s, "monospace", (13.0 * scale * 100.0) as u32), c }
    }

    fn shape(x: f32, y: f32, w: f32, h: f32, r: f32, scale: f32, c: Rgba, stroke: f32) -> Op {
        let s = scale;
        Op::Shape { path: rrect_path(x * s, y * s, w * s, h * s, r * s).unwrap(), c, stroke: stroke * s, grad: None, style: None }
    }

    fn img() -> Rc<Pixmap> {
        thread_local! {
            static IMG: Rc<Pixmap> = {
                let mut p = Pixmap::new(16, 16).unwrap();
                for (i, px) in p.pixels_mut().iter_mut().enumerate() {
                    let v = (i * 7 % 255) as u8;
                    *px = tiny_skia::PremultipliedColorU8::from_rgba(v, 255 - v, v / 2, 255).unwrap();
                }
                Rc::new(p)
            };
        }
        IMG.with(|i| i.clone())
    }

    /// A bar-like frame: background, a few labels, a pill, an icon, a clock.
    fn bar(scale: f32, clock: &str, hover: bool, accent: Rgba) -> Vec<Op> {
        let fg = [200, 220, 200, 255];
        let mut v = vec![
            Op::Rect { x: 0.0, y: 0.0, w: 400.0, h: 26.0, c: [16, 20, 24, 255] },
            Op::Rect { x: 0.0, y: 0.0, w: 26.0, h: 26.0, c: accent },
            txt(8.0, 5.0, "λ", scale, [0, 0, 0, 255]),
            txt(34.0, 5.0, "user@host", scale, fg),
            shape(120.0, 4.0, 40.0, 18.0, 6.0, scale, accent, if hover { 0.0 } else { 1.5 }),
            Op::Clip(Some([170.0, 0.0, 60.0, 26.0])),
            txt(172.0, 5.0, "a long clipped title that overflows", scale, fg),
            Op::Image { x: 200.0, y: 5.0, w: 16.0, h: 16.0, img: img(), opacity: 0.8, cover: false, radius: 0.0 },
            Op::Clip(None),
        ];
        if hover {
            v.push(Op::Rect { x: 240.0, y: 0.0, w: 60.0, h: 26.0, c: [60, 60, 80, 255] });
        }
        v.push(txt(250.0, 5.0, "cpu 12%", scale, fg));
        v.push(txt(330.0, 5.0, clock, scale, accent));
        v.push(Op::Shape { path: tiny_skia::PathBuilder::from_circle(390.0 * scale, 13.0 * scale, 4.0 * scale).unwrap(), c: fg, stroke: 0.0, grad: None, style: None });
        v
    }

    fn geom(scale: f32) -> (i32, i32) {
        ((400.0 * scale).round() as i32, (26.0 * scale).round() as i32)
    }

    fn full(ops: Vec<Op>, scale: f32) -> Vec<u8> {
        let (pw, ph) = geom(scale);
        let f = frame(ops, scale);
        let b = op_bounds(&f.ops, scale, &mut f.text.borrow_mut(), pw, ph);
        let mut c = vec![0u8; (pw * ph * 4) as usize];
        render(&f, &b, &mut c, pw, ph, &Damage::Full);
        c
    }

    /// render `old` fully, then `new` with damage on top; must equal a full render of `new`
    fn check(old: Vec<Op>, new: Vec<Op>, scale: f32) -> Damage {
        let (pw, ph) = geom(scale);
        let want = full(bar_clone(&new), scale);
        let fo = frame(old, scale);
        let fnew = frame(new, scale);
        let ob = op_bounds(&fo.ops, scale, &mut fo.text.borrow_mut(), pw, ph);
        let nb = op_bounds(&fnew.ops, scale, &mut fnew.text.borrow_mut(), pw, ph);
        let mut c = vec![0u8; (pw * ph * 4) as usize];
        render(&fo, &ob, &mut c, pw, ph, &Damage::Full);
        let d = diff(&fo.ops, &ob, &fnew.ops, &nb, pw, ph);
        render(&fnew, &nb, &mut c, pw, ph, &d);
        let bad = c.iter().zip(&want).position(|(a, b)| a != b);
        if let Some(i) = bad {
            let j = i / 4 * 4;
            eprintln!("got {:?} want {:?}", &c[j..j + 4], &want[j..j + 4]);
        }
        assert!(bad.is_none(), "pixel mismatch at byte {:?} (px {:?}) with damage {d:?}", bad, bad.map(|i| ((i / 4) as i32 % pw, (i / 4) as i32 / pw)));
        d
    }

    fn bar_clone(ops: &[Op]) -> Vec<Op> {
        ops.iter()
            .map(|o| match o {
                Op::Rect { x, y, w, h, c } => Op::Rect { x: *x, y: *y, w: *w, h: *h, c: *c },
                Op::Text { x, y, key, c } => Op::Text { x: *x, y: *y, key: key.clone(), c: *c },
                Op::Image { x, y, w, h, img, opacity, cover, radius } => {
                    Op::Image { x: *x, y: *y, w: *w, h: *h, img: img.clone(), opacity: *opacity, cover: *cover, radius: *radius }
                }
                Op::Clip(r) => Op::Clip(*r),
                Op::Shape { path, c, stroke, grad, style } => Op::Shape { path: path.clone(), c: *c, stroke: *stroke, grad: grad.clone(), style: style.clone() },
                Op::Layer { ops, t, w, h } => Op::Layer { ops: bar_clone(ops), t: *t, w: *w, h: *h },
                Op::Rounded { ops, rect, radius } => Op::Rounded { ops: bar_clone(ops), rect: *rect, radius: *radius },
            })
            .collect()
    }

    #[test]
    fn damage_matches_full_redraw() {
        let a = [61, 255, 127, 255];
        let b = [255, 128, 0, 255];
        for scale in [1.0, 1.25, 2.0] {
            // clock tick: small rect around the clock only
            let d = check(bar(scale, "12:00:01", false, a), bar(scale, "12:00:02", false, a), scale);
            let Damage::Rects(r) = &d else { panic!("clock tick gave {d:?}") };
            assert_eq!(r.len(), 1, "{d:?}");
            assert!(r[0][0] >= (300.0 * scale) as i32, "{d:?}");
            // hover: op inserted in the middle shifts the tail
            check(bar(scale, "12:00:02", false, a), bar(scale, "12:00:02", true, a), scale);
            check(bar(scale, "12:00:02", true, a), bar(scale, "12:00:03", false, a), scale);
            // accent change touches several separated ops
            check(bar(scale, "12:00:03", false, a), bar(scale, "12:00:03", false, b), scale);
            // op inserted at the start
            let mut v = bar(scale, "12:00:03", false, a);
            v.insert(0, Op::Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0, c: b });
            check(bar(scale, "12:00:03", false, a), v, scale);
            // empty -> bar and back
            check(vec![], bar(scale, "1", false, a), scale);
            assert_eq!(check(bar(scale, "1", false, a), vec![], scale), Damage::Full);
            // clip moved: same ops after it render differently
            let mut v = bar(scale, "12:00:03", false, a);
            v[5] = Op::Clip(Some([175.0, 0.0, 40.0, 26.0]));
            check(bar(scale, "12:00:03", false, a), v, scale);
        }
    }

    /// Random frames and random edits: damaged redraw must equal a full redraw.
    #[test]
    fn damage_fuzz() {
        let mut seed: u64 = 0x5eed;
        let mut rnd = move |n: u32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) % n as u64) as u32
        };
        let words = ["12:00", "cpu 3%", "λ", "→ wifi", "Ag", "", "mmmmm", "W"];
        for iter in 0..1000 {
            let scale = [1.0, 1.25, 1.5, 2.0][iter % 4];
            let mk = |rnd: &mut dyn FnMut(u32) -> u32| -> Op {
                let (x, y) = (rnd(380) as f32, rnd(20) as f32);
                let c = [rnd(256) as u8, rnd(256) as u8, rnd(256) as u8, [255, 128, 40][rnd(3) as usize]];
                match rnd(10) {
                    // ui:push_clip(..., radius): a group of ops masked by a rounded rect
                    9 => {
                        let inner = vec![
                            Op::Rect { x: x - 5.0, y: 0.0, w: 40.0, h: 26.0, c },
                            txt(x, y - 2.0, words[rnd(words.len() as u32) as usize], scale, [255 - c[0], c[1], c[2], 255]),
                        ];
                        Op::Rounded { ops: inner, rect: [x, (rnd(8)) as f32 + 0.5, 30.0 + rnd(20) as f32, 14.0], radius: [3.0, 7.0, 20.0][rnd(3) as usize] }
                    }
                    // ui:push_transform: rotated / scaled text or image layers
                    8 => {
                        let inner = if rnd(2) == 0 {
                            txt(3.0, 3.0, words[rnd(words.len() as u32) as usize], scale, c)
                        } else {
                            Op::Image { x: 0.0, y: 0.0, w: 12.0, h: 12.0, img: img(), opacity: 1.0, cover: false, radius: 0.0 }
                        };
                        let (lw, lh) = ((60.0 * scale).ceil() as u32, (20.0 * scale).ceil() as u32);
                        let t = Transform::from_translate(x * scale, y * scale)
                            .pre_concat(Transform::from_rotate([0.0, 90.0, -30.0, 12.5][rnd(4) as usize]))
                            .pre_concat(Transform::from_scale([1.0, 1.5, 0.75][rnd(3) as usize], 1.0));
                        Op::Layer { ops: vec![inner], t, w: lw, h: lh }
                    }
                    0 => Op::Rect { x, y, w: rnd(60) as f32 + 0.5, h: rnd(20) as f32, c },
                    1 => {
                        let mut t = txt(x, y - 4.0, words[rnd(words.len() as u32) as usize], scale, c);
                        // sometimes wrapped multi-line text (overflows the bar vertically)
                        if rnd(3) == 0 {
                            if let Op::Text { key, .. } = &mut t {
                                key.text = "wrapped text that goes on and on".into();
                                key.wrap = ((20 + rnd(80)) as f32 * scale) as u32;
                            }
                        }
                        t
                    }
                    2 => shape(x, y, rnd(40) as f32 + 2.0, rnd(16) as f32 + 2.0, rnd(8) as f32, scale, c, [0.0, 1.0, 2.5][rnd(3) as usize]),
                    3 => Op::Clip(match rnd(3) {
                        0 => None,
                        // what push_clip produces: intersections, possibly empty, fractional
                        1 => Some([x + 0.5, y / 2.0, rnd(60) as f32 + 0.25, (rnd(20) + 1) as f32]),
                        _ => Some([x, 0.0, rnd(100) as f32, 26.0]),
                    }),
                    4 => Op::Image { x, y, w: 12.0, h: 12.0, img: img(), opacity: 0.7, cover: rnd(2) == 0,
                                     radius: [0.0, 0.0, 3.0][rnd(3) as usize] },
                    5 => Op::Shape {
                        path: tiny_skia::PathBuilder::from_circle(x * scale, y * scale + 3.0, (rnd(6) + 1) as f32 * scale).unwrap(),
                        c,
                        stroke: 0.0,
                        grad: None,
                        style: None,
                    },
                    7 => {
                        // ui:polyline: open stroked path, often with sharp corners (miter tips)
                        let mut pb = tiny_skia::PathBuilder::new();
                        pb.move_to(x * scale, y * scale);
                        pb.line_to((x + rnd(30) as f32) * scale, (y + rnd(12) as f32) * scale);
                        pb.line_to((x + rnd(30) as f32) * scale, (y + rnd(12) as f32) * scale);
                        match pb.finish() {
                            Some(path) => {
                                // ui:path styles too: dashes, butt / square caps, bevel / round joins
                                let style = match rnd(3) {
                                    0 => None,
                                    1 => Some(Rc::new(Style { cap: tiny_skia::LineCap::Butt, join: tiny_skia::LineJoin::Bevel,
                                                              dash: Some((vec![3.0 * scale, 2.0 * scale], rnd(4) as f32)), even_odd: false })),
                                    _ => Some(Rc::new(Style { cap: tiny_skia::LineCap::Square, join: tiny_skia::LineJoin::Round, dash: None, even_odd: true })),
                                };
                                Op::Shape { path, c, stroke: [1.0, 2.0, 4.0][rnd(3) as usize] * scale, grad: None, style }
                            }
                            None => Op::Rect { x, y, w: 1.0, h: 1.0, c },
                        }
                    }
                    _ => {
                        let (w, h) = ((rnd(60) + 2) as f32 * scale, (rnd(20) + 2) as f32 * scale);
                        Op::Shape {
                            path: rrect_path(x * scale, y * scale, w, h, rnd(6) as f32).unwrap(),
                            c,
                            stroke: 0.0,
                            grad: Some(Rc::new(Grad {
                                p0: (x * scale, y * scale),
                                p1: (x * scale + w, y * scale + h * (rnd(2) as f32)),
                                stops: vec![(0.0, c), (1.0, [255 - c[0], c[1], 255 - c[2], 255])],
                                kind: [GradKind::Linear, GradKind::Radial(20.0 * scale), GradKind::Sweep(30.0)][rnd(3) as usize],
                                xf: Transform::identity(),
                            })),
                            style: None,
                        }
                    }
                }
            };
            let n = 3 + rnd(12) as usize;
            let mut old = vec![Op::Rect { x: 0.0, y: 0.0, w: 400.0, h: 26.0, c: [10, 10, 20, 255] }];
            for _ in 0..n {
                old.push(mk(&mut rnd));
            }
            let mut new = bar_clone(&old);
            for _ in 0..1 + rnd(3) {
                let i = 1 + rnd(new.len() as u32) as usize;
                match rnd(3) {
                    0 if i < new.len() => new[i] = mk(&mut rnd),
                    1 => new.insert(i.min(new.len()), mk(&mut rnd)),
                    _ if i < new.len() => {
                        new.remove(i);
                    }
                    _ => {}
                }
            }
            let d = |v: &[Op]| -> Vec<String> { v.iter().map(desc).collect() };
            eprintln!("iter {iter} scale {scale}\nold {:#?}\nnew {:#?}", d(&old), d(&new)); // shown on failure
            check(old, new, scale);
        }
    }

    fn desc(o: &Op) -> String {
        match o {
            Op::Rect { x, y, w, h, c } => format!("rect {x} {y} {w} {h} {c:?}"),
            Op::Text { x, y, key, c } => format!("text {x} {y} {:?} {c:?}", key.text),
            Op::Image { x, y, cover, radius, .. } => format!("img {x} {y} cover={cover} r={radius}"),
            Op::Clip(c) => format!("clip {c:?}"),
            Op::Shape { path, c, stroke, grad, style } => format!("shape {:?} {c:?} stroke {stroke} grad {} style {:?}", path.bounds(), grad.is_some(), style),
            Op::Layer { ops, t, w, h } => format!("layer {w}x{h} {t:?} [{}]", ops.iter().map(desc).collect::<Vec<_>>().join("; ")),
            Op::Rounded { ops, rect, radius } => format!("rounded {rect:?} r={radius} [{}]", ops.iter().map(desc).collect::<Vec<_>>().join("; ")),
        }
    }

    #[test]
    fn faded_partial_matches_faded_full() {
        let a = [61, 255, 127, 255];
        for scale in [1.0, 1.25] {
            let (pw, ph) = geom(scale);
            let (fo, fnew) = (frame(bar(scale, "12:00:01", false, a), scale), frame(bar(scale, "12:00:02", true, a), scale));
            let ob = op_bounds(&fo.ops, scale, &mut fo.text.borrow_mut(), pw, ph);
            let nb = op_bounds(&fnew.ops, scale, &mut fnew.text.borrow_mut(), pw, ph);
            let mut c = vec![0u8; (pw * ph * 4) as usize];
            render_with_opacity(&fo, &ob, &mut c, pw, ph, &Damage::Full, 128);
            let d = diff(&fo.ops, &ob, &fnew.ops, &nb, pw, ph);
            render_with_opacity(&fnew, &nb, &mut c, pw, ph, &d, 128);
            let mut want = vec![0u8; (pw * ph * 4) as usize];
            render_with_opacity(&fnew, &nb, &mut want, pw, ph, &Damage::Full, 128);
            assert!(c == want, "scale {scale}");
            // and fading really scales premultiplied channels
            let mut full = vec![0u8; (pw * ph * 4) as usize];
            render_with_opacity(&fnew, &nb, &mut full, pw, ph, &Damage::Full, 255);
            let i = full.iter().position(|v| *v > 200).unwrap();
            assert_eq!(want[i] as u32, (full[i] as u32 * 128 + 127) / 255);
        }
    }

    #[test]
    fn buffer_age_accumulates() {
        // a buffer last drawn two frames ago is repaired with both damages
        let a = [61, 255, 127, 255];
        let s = 1.25;
        let (pw, ph) = geom(s);
        let f1 = frame(bar(s, "12:00:01", false, a), s);
        let f2 = frame(bar(s, "12:00:02", true, a), s);
        let f3 = frame(bar(s, "12:00:03", false, a), s);
        let mut t = f1.text.borrow_mut();
        let (b1, b2, b3) =
            (op_bounds(&f1.ops, s, &mut t, pw, ph), op_bounds(&f2.ops, s, &mut t, pw, ph), op_bounds(&f3.ops, s, &mut t, pw, ph));
        drop(t);
        let mut c = vec![0u8; (pw * ph * 4) as usize];
        render(&f1, &b1, &mut c, pw, ph, &Damage::Full);
        let mut d = diff(&f1.ops, &b1, &f2.ops, &b2, pw, ph);
        d.add(&diff(&f2.ops, &b2, &f3.ops, &b3, pw, ph), pw, ph);
        render(&f3, &b3, &mut c, pw, ph, &d);
        assert_eq!(c, full(bar(s, "12:00:03", false, a), s));
    }

    #[test]
    fn clip_stack_and_area_clipping() {
        let lua = mlua::Lua::new();
        let ud = lua.create_userdata(frame(vec![], 1.0)).unwrap();
        lua.globals().set("ui", ud.clone()).unwrap();
        lua.load(
            r#"
            ui:push_clip(10, 10, 100, 50)
            ui:push_clip(50, 0, 100, 30)      -- intersects to 50,10 60x20
            ui:area(0, 0, 200, 200, {})       -- clipped to the inner clip
            ui:pop_clip()
            ui:area(0, 0, 200, 200, {})       -- outer clip
            ui:pop_clip()
            ui:area(0, 0, 5, 5, {})           -- unclipped
            ui:pop_clip()                     -- extra pop: harmless, no clip
            ui:push_clip(500, 500, 10, 10)    -- disjoint from nothing: fine
            ui:push_clip(0, 0, 10, 10)        -- disjoint -> empty
            ui:area(0, 0, 10, 10, {})         -- dropped
            "#,
        )
        .exec()
        .unwrap();
        let f = ud.take::<Frame>().unwrap();
        let clips: Vec<Option<[f32; 4]>> =
            f.ops.iter().filter_map(|o| if let Op::Clip(c) = o { Some(*c) } else { None }).collect();
        assert_eq!(clips[0], Some([10.0, 10.0, 100.0, 50.0]));
        assert_eq!(clips[1], Some([50.0, 10.0, 60.0, 20.0]));
        assert_eq!(clips[2], Some([10.0, 10.0, 100.0, 50.0]));
        assert_eq!(clips[3], None);
        assert_eq!(clips[6].unwrap()[2], 0.0);
        let a: Vec<[f32; 4]> = f.areas.iter().map(|a| [a.x, a.y, a.w, a.h]).collect();
        assert_eq!(a, vec![[50.0, 10.0, 60.0, 20.0], [10.0, 10.0, 100.0, 50.0], [0.0, 0.0, 5.0, 5.0]]);
    }

    #[test]
    fn transforms() {
        let lua = mlua::Lua::new();
        let ud = lua.create_userdata(frame(vec![], 2.0)).unwrap();
        lua.globals().set("ui", ud.clone()).unwrap();
        lua.load(
            r##"
            ui:rect(0, 0, 10, 10, "#ff0000")                           -- 1: untransformed: stays a Rect
            ui:push_transform{ translate = {100, 0} }
            ui:rect(0, 0, 10, 10, "#ff0000")                           -- 2: a Shape at x 100..110 (200..220 device)
            ui:push_transform{ rotate = 90, origin = {5, 5} }
            ui:rrect(0, 0, 10, 4, 1, "#00ff00")                        -- 3: rotated 90° about (5, 5): x 6..10, y 0..10
            ui:area(0, 0, 10, 4, {})                                   -- area: bounding box, translated
            ui:text(0, 0, "hi", {})                                    -- 4: a Layer
            ui:pop_transform()
            ui:push_transform{ scale = 2 }
            ui:circle(5, 5, 5, "#0000ff", 1)                           -- 5: stroke width doubles too
            ui:pop_transform()
            ui:pop_transform()
            ui:pop_transform()                                         -- extra pop: harmless
            ui:rect(0, 0, 1, 1, "#ffffff")                             -- 6: plain again
            ui:push_transform{ scale = {1, -1}, translate = {0, 50} }   -- flip
            ui:image(0, 0, 8, 8, "nope")                               -- no image: nothing
            ui:pop_transform()
            "##,
        )
        .exec()
        .unwrap();
        let f = ud.take::<Frame>().unwrap();
        assert_eq!(f.ops.len(), 6, "{:?}", f.ops.iter().map(tests::desc).collect::<Vec<_>>());
        assert!(matches!(f.ops[0], Op::Rect { .. }));
        let Op::Shape { path, .. } = &f.ops[1] else { panic!("shape") };
        let b = path.bounds();
        assert!((b.left() - 200.0).abs() < 1e-3 && (b.right() - 220.0).abs() < 1e-3, "{b:?}");
        let Op::Shape { path, .. } = &f.ops[2] else { panic!("shape") };
        let b = path.bounds();
        // device px (scale 2): x 100 + 6..10 -> 212..220, y 0..10 -> 0..20
        assert!((b.left() - 212.0).abs() < 0.01 && (b.right() - 220.0).abs() < 0.01 && b.top().abs() < 0.01 && (b.bottom() - 20.0).abs() < 0.01, "{b:?}");
        assert!(matches!(&f.ops[3], Op::Layer { ops, .. } if ops.len() == 1 && matches!(ops[0], Op::Text { .. })));
        let Op::Shape { stroke, .. } = &f.ops[4] else { panic!("circle") };
        assert!((stroke - 4.0).abs() < 1e-4, "1 px * scale 2 * device 2 = {stroke}");
        assert!(matches!(f.ops[5], Op::Rect { .. }));
        let a = &f.areas[0];
        assert!((a.x - 106.0).abs() < 1e-3 && (a.w - 4.0).abs() < 1e-3 && a.y.abs() < 1e-3 && (a.h - 10.0).abs() < 1e-3, "{} {} {} {}", a.x, a.y, a.w, a.h);
        // a frame with a rotated text layer renders, and its damage matches a full redraw (check() asserts)
        let t = Transform::from_translate(40.0, 2.0).pre_concat(Transform::from_rotate(30.0));
        let layer = Op::Layer { ops: vec![txt(3.0, 3.0, "rotated", 1.0, [255, 255, 255, 255])], t, w: 70, h: 20 };
        let base = vec![Op::Rect { x: 0.0, y: 0.0, w: 400.0, h: 26.0, c: [10, 10, 20, 255] }];
        let mut new = bar_clone(&base);
        new.push(layer);
        check(base, new, 1.0);
    }

    #[test]
    fn text_layout_options() {
        let text = TEXT.with(|t| t.clone());
        let mut e = text.borrow_mut();
        let base = Key::plain("hello world wraps here", "monospace", 1300);
        let (w0, _) = e.measure(&base);
        // letter spacing widens the line
        let spaced = Key { spacing: 200, ..base.clone() };
        assert!(e.measure(&spaced).0 > w0 + 10.0, "{} vs {}", e.measure(&spaced).0, w0);
        // line height: two wrapped lines at 200 % are taller than at the default 130 %
        let wrapped = Key { wrap: 80, ..base.clone() };
        let (_, h1) = e.measure(&wrapped);
        let tall = Key { line_height: 200, ..wrapped.clone() };
        let (_, h2) = e.measure(&tall);
        assert!(h2 > h1 * 1.3, "{h2} vs {h1}");
        // alignment: right-aligned glyphs end near the wrap edge, centred ones are shifted right of left-aligned
        let ink_l = e.ink(&wrapped).unwrap();
        let ink_r = e.ink(&Key { align: 2, ..wrapped.clone() }).unwrap();
        let ink_c = e.ink(&Key { align: 1, ..wrapped.clone() }).unwrap();
        assert!(ink_r[2] >= 74 && ink_r[2] <= 81, "right edge {:?}", ink_r);
        assert!(ink_c[0] > ink_l[0] || ink_c[2] > ink_l[2], "{ink_c:?} vs {ink_l:?}");
        assert_eq!(e.measure(&Key { align: 1, ..wrapped.clone() }).0, 80.0, "aligned text spans the wrap width");
        // alignment without a wrap width changes nothing
        assert_eq!(e.measure(&Key { align: 2, ..base.clone() }).0, w0);
    }

    #[test]
    fn arc_leaves_options_alone() {
        let lua = mlua::Lua::new();
        let ud = lua.create_userdata(frame(vec![], 1.0)).unwrap();
        lua.globals().set("ui", ud.clone()).unwrap();
        let ok: bool = lua
            .load(
                r##"
                local o = { dash = { 4, 2 } }
                ui:arc(50, 50, 20, 0, 90, "#ff0000", 3, o)
                ui:arc(50, 50, 20, 0, 90, "#00ff00", nil, o)
                return o.stroke == nil and o.fill == nil and o.width == nil and o.cap == nil and o.dash[1] == 4
                "##,
            )
            .eval()
            .unwrap();
        assert!(ok, "ui:arc must not write into the caller's table");
        let f = ud.take::<Frame>().unwrap();
        assert_eq!(f.ops.len(), 2);
        assert!(matches!(f.ops[1], Op::Shape { stroke, .. } if stroke == 0.0), "the second arc is a filled wedge only");
    }

    #[test]
    fn image_effects() {
        let mut pm = Pixmap::new(2, 1).unwrap();
        // one opaque orange pixel, one half-transparent (premultiplied) blue pixel
        pm.data_mut().copy_from_slice(&[255, 128, 0, 255, 0, 0, 100, 128]);
        let src = Rc::new(pm);
        let fx = |tint: Option<Rgba>, gray: u8, bright: i16| Effect { tint, gray, bright };
        let t = effect(&src, fx(Some([255, 255, 255, 255]), 0, 0));
        assert_eq!(t.data(), &[255, 255, 255, 255, 128, 128, 128, 128], "white tint keeps the alpha shape");
        let t2 = effect(&src, fx(Some([255, 0, 0, 128]), 0, 0));
        assert_eq!(&t2.data()[..4], &[128, 0, 0, 128], "a translucent tint");
        let g = effect(&src, fx(None, 255, 0));
        assert!(g.data()[0] == g.data()[1] && g.data()[1] == g.data()[2] && g.data()[3] == 255, "{:?}", g.data());
        assert!(g.data()[4] <= 128 && g.data()[4] == g.data()[6], "gray stays premultiplied");
        let b = effect(&src, fx(None, 0, 255));
        assert_eq!(&b.data()[..4], &[255, 255, 255, 255]);
        assert_eq!(&b.data()[4..], &[128, 128, 128, 128], "brightening never exceeds the alpha");
        let d = effect(&src, fx(None, 0, -255));
        assert_eq!(&d.data()[..4], &[0, 0, 0, 255]);
        // cached: the same source + effect is the same copy
        assert!(Rc::ptr_eq(&t, &effect(&src, fx(Some([255, 255, 255, 255]), 0, 0))));
        assert_eq!(src.data(), &[255, 128, 0, 255, 0, 0, 100, 128], "the source is untouched");
        // the cache is bounded in bytes: 40 big copies don't stay alive
        let big = Rc::new(Pixmap::new(512, 512).unwrap());   // 1 MB each
        for i in 0..40 {
            let _ = effect(&big, fx(Some([i as u8, 0, 0, 255]), 0, 0));
        }
        let held: usize = EFFECTS.with(|c| c.borrow().iter().map(|e| e.2.data().len()).sum());
        assert!(held <= 25 << 20, "{held} bytes cached");
    }

    #[test]
    fn rounded_clip_groups() {
        let lua = mlua::Lua::new();
        let ud = lua.create_userdata(frame(vec![], 1.0)).unwrap();
        lua.globals().set("ui", ud.clone()).unwrap();
        lua.load(
            r##"
            ui:rect(0, 0, 100, 30, "#101010")                 -- outside
            ui:push_clip(10, 2, 60, 20, 8)                    -- rounded group
            ui:rect(0, 0, 100, 30, "#ff0000")
            ui:push_clip(20, 0, 10, 30)                       -- a plain clip nested inside
            ui:text(20, 4, "x", {})
            ui:pop_clip()
            ui:area(0, 0, 100, 30, {})                        -- areas: the clip's rect
            ui:pop_clip()
            ui:rect(0, 0, 5, 5, "#ffffff")                    -- after the group
            ui:push_clip(0, 0, 50, 10, 4)                     -- left open: closed by finish()
            ui:rect(0, 0, 50, 10, "#00ff00")
            ui:push_clip(0, 0, 5, 5, 0)                       -- radius 0: a plain clip
            ui:pop_clip()
            "##,
        )
        .exec()
        .unwrap();
        let mut f = ud.take::<Frame>().unwrap();
        f.finish();
        let kinds: Vec<String> = f.ops.iter().map(|o| desc(o).split(' ').next().unwrap().to_string()).collect();
        assert_eq!(kinds, vec!["rect", "rounded", "clip", "rect", "rounded"], "{:?}", f.ops.iter().map(desc).collect::<Vec<_>>());
        let Op::Rounded { ops, rect, radius } = &f.ops[1] else { panic!() };
        assert_eq!((*rect, *radius), ([10.0, 2.0, 60.0, 20.0], 8.0));
        assert!(matches!(ops[0], Op::Clip(Some(_))) && ops.len() == 5, "clip, rect, clip, text, clip back: {}", ops.len());
        assert_eq!([f.areas[0].x, f.areas[0].y, f.areas[0].w, f.areas[0].h], [10.0, 2.0, 60.0, 20.0]);
        // a huge rounded clip only rasterises what the panel shows (no 40 GB buffer)
        let mut g = frame(vec![], 1.0);
        g.ops = vec![Op::Rounded { ops: vec![Op::Rect { x: 0.0, y: 0.0, w: 1e5, h: 1e5, c: [9, 9, 9, 255] }], rect: [0.0, -5e4, 1e5, 1e5], radius: 8.0 }];
        let mut c2 = vec![0u8; 40 * 20 * 4];
        let mut pm2 = PixmapMut::from_bytes(&mut c2, 40, 20).unwrap();
        rasterize(&g, &mut pm2);
        assert_eq!(&c2[..4], &[9, 9, 9, 255], "far from the rounded corners: filled");
        // the corners are cut: a pixel in the corner keeps the background, the centre is red
        let (pw, ph) = (100, 30);
        let mut c = vec![0u8; pw * ph * 4];
        let mut pm = PixmapMut::from_bytes(&mut c, pw as u32, ph as u32).unwrap();
        rasterize(&f, &mut pm);
        let px = |x: usize, y: usize| { let i = (y * pw + x) * 4; [c[i], c[i + 1], c[i + 2], c[i + 3]] };
        assert_eq!(px(69, 21), [16, 16, 16, 255], "the bottom-right corner shows what was under it");
        assert_eq!(px(40, 12), [255, 0, 0, 255], "inside is drawn");
        assert_eq!(px(5, 12), [16, 16, 16, 255], "outside the rect untouched");
        // damage: changing only the group's contents repaints within its box, and matches a full redraw
        let base = vec![Op::Rect { x: 0.0, y: 0.0, w: 400.0, h: 26.0, c: [10, 10, 20, 255] }];
        let mut a = bar_clone(&base);
        a.push(Op::Rounded { ops: vec![Op::Rect { x: 0.0, y: 0.0, w: 400.0, h: 26.0, c: [200, 0, 0, 255] }], rect: [50.0, 3.0, 80.0, 20.0], radius: 9.0 });
        let mut b = bar_clone(&base);
        b.push(Op::Rounded { ops: vec![Op::Rect { x: 0.0, y: 0.0, w: 400.0, h: 26.0, c: [0, 200, 0, 255] }], rect: [50.0, 3.0, 80.0, 20.0], radius: 9.0 });
        let d = check(a, b, 1.25);
        for r in d.rects(500, 33) {
            assert!(r[0] >= 61 && r[2] <= 164, "damage stays inside the group: {r:?}");
        }
    }

    #[test]
    fn merge_rules() {
        let (pw, ph) = (1000, 30);
        // overlapping / near rects merge
        assert_eq!(merge(vec![[0, 0, 10, 10], [12, 0, 20, 10]], pw, ph), Damage::Rects(vec![[0, 0, 20, 10]]));
        // far apart stay separate
        assert_eq!(merge(vec![[0, 0, 10, 10], [500, 0, 510, 10]], pw, ph).rects(pw, ph).len(), 2);
        // more than four collapse into one bounding rect
        let many: Vec<IRect> = (0..6).map(|i| [i * 100, 0, i * 100 + 5, 5]).collect();
        assert_eq!(merge(many, pw, ph), Damage::Rects(vec![[0, 0, 505, 5]]));
        // over half the buffer -> full
        assert_eq!(merge(vec![[0, 0, 600, 30]], pw, ph), Damage::Full);
        // zero-size and off-buffer rects vanish
        assert_eq!(merge(vec![[5, 5, 5, 9], [-20, -20, -1, -1], [2000, 0, 2100, 10]], pw, ph), Damage::none());
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#ff8000"), [255, 128, 0, 255]);
        assert_eq!(parse_color("#ff800080"), [255, 128, 0, 128]);
        assert_eq!(parse_color("#fff"), [255, 255, 255, 255]);
        assert_eq!(parse_color("nonsense"), [255, 0, 255, 255]);
    }
}
