//! Immediate-mode drawing: Lua draw callbacks record ops into a `Frame`
//! (exposed to Lua as `ui`), which is then rasterised into a pixmap.

use crate::text::{Key, Text};
use cosmic_text::Color;
use mlua::{Function, RegistryKey, Table, UserData, UserDataFields, UserDataMethods, Value};
use std::cell::RefCell;
use std::rc::Rc;
use tiny_skia::{Paint, Pixmap, PixmapMut, Rect, Transform};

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
    Image { x: f32, y: f32, w: f32, h: f32, img: Rc<Pixmap>, opacity: f32, cover: bool },
    Clip(Option<[f32; 4]>),
    /// filled (stroke = 0) or stroked rounded rect / circle
    Shape { path: tiny_skia::Path, c: Rgba, stroke: f32 },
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
                Op::Image { x, y, w, h, img, opacity, cover },
                Op::Image { x: x2, y: y2, w: w2, h: h2, img: i2, opacity: o2, cover: cv2 },
            ) => x == x2 && y == y2 && w == w2 && h == h2 && Rc::ptr_eq(img, i2) && opacity == o2 && cover == cv2,
            (Op::Clip(a), Op::Clip(b)) => a == b,
            (Op::Shape { path, c, stroke }, Op::Shape { path: p2, c: c2, stroke: s2 }) => {
                c == c2 && stroke == s2 && path.bounds() == p2.bounds() && path.points() == p2.points() && path.verbs() == p2.verbs()
            }
            _ => false,
        }
    }
}

/// Two op lists draw the same pixels (given the same size and scale).
pub fn same_ops(a: &[Op], b: &[Op]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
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
    pub ops: Vec<Op>,
    pub areas: Vec<Area>,
    pub text: Rc<RefCell<Text>>,
    pub images: Rc<RefCell<crate::image::Images>>,
}

impl Frame {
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
        let wrap = opts
            .as_ref()
            .and_then(|o| o.get::<Option<f32>>("wrap").ok().flatten())
            .map(|w| (w * self.scale).max(1.0) as u32)
            .unwrap_or(0);
        // cosmic-text asserts on a zero line height: clamp silly sizes from Lua
        let size = if size.is_finite() { size.clamp(1.0, 2000.0) } else { 12.0 };
        Key { text: s.to_string(), family, size: (size * self.scale * 100.0).round().max(100.0) as u32, bold, wrap }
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
            let mid = (lo + hi + 1) / 2;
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
            this.ops.push(Op::Rect { x, y, w, h, c: color_of(c) });
            Ok(())
        });
        // ui:text(x, y, s, {color, font, size, bold, maxw}) -> width
        m.add_method_mut("text", |_, this, (x, y, s, opts): (f32, f32, String, Option<Table>)| {
            let mut key = this.key(&s, &opts);
            if let Some(maxw) = opts.as_ref().and_then(|o| o.get::<Option<f32>>("maxw").ok().flatten()) {
                key = this.elide(key, maxw);
            }
            let c = opts.as_ref().map(|o| color_of(o.get("color").unwrap_or(Value::Nil))).unwrap_or([255; 4]);
            let (w, _) = this.measure(&key);
            this.ops.push(Op::Text { x, y, key, c });
            Ok(w)
        });
        // ui:rrect(x, y, w, h, radius, color, stroke_width?)
        m.add_method_mut("rrect", |_, this, (x, y, w, h, r, c, sw): (f32, f32, f32, f32, f32, Value, Option<f32>)| {
            let s = this.scale;
            let sw = sw.unwrap_or(0.0);
            let inset = sw * s / 2.0;
            if let Some(path) = rrect_path(x * s + inset, y * s + inset, w * s - 2.0 * inset, h * s - 2.0 * inset, r * s) {
                this.ops.push(Op::Shape { path, c: color_of(c), stroke: sw * s });
            }
            Ok(())
        });
        // ui:circle(cx, cy, r, color, stroke_width?)
        m.add_method_mut("circle", |_, this, (cx, cy, r, c, sw): (f32, f32, f32, Value, Option<f32>)| {
            let s = this.scale;
            if let Some(path) = tiny_skia::PathBuilder::from_circle(cx * s, cy * s, r * s) {
                this.ops.push(Op::Shape { path, c: color_of(c), stroke: sw.unwrap_or(0.0) * s });
            }
            Ok(())
        });
        m.add_method("measure", |_, this, (s, opts): (String, Option<Table>)| {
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
            let img = if cover {
                let (pw, ph) = ((w * this.scale).round() as u32, (h * this.scale).round() as u32);
                this.images.borrow_mut().get_cover(&src, pw, ph, cache)
            } else {
                let px = ((w.max(h)) * this.scale).round() as u32;
                this.images.borrow_mut().get(&src, px)
            };
            if let Some(img) = img {
                this.ops.push(Op::Image { x, y, w, h, img, opacity, cover });
                Ok(true)
            } else {
                Ok(false)
            }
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
        // ui:area(x, y, w, h, {click=fn(btn), wheel=fn(dir), key=...})
        m.add_method_mut("area", |lua, this, (x, y, w, h, t): (f32, f32, f32, f32, Table)| {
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
        m.add_method("hover", |_, this, (x, y, w, h): (f32, f32, f32, f32)| {
            Ok(this.mouse.is_some_and(|(mx, my)| mx >= x && my >= y && mx < x + w && my < y + h))
        });
    }
}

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

/// Glyphs can overhang the shaped line box (bearings, nerd-font icons,
/// accents): pad text bounds generously.
fn text_pad(key: &Key) -> i32 {
    (key.size as f32 / 100.0 / 3.0).ceil() as i32 + 1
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
                    let (w, h) = text.measure(key);
                    let (ox, oy) = ((x * s).round() as i32, (y * s).round() as i32);
                    let pad = text_pad(key);
                    [ox - pad, oy - pad, ox + w.ceil() as i32 + pad, oy + h.ceil() as i32 + pad]
                }
                Op::Image { x, y, w, h, .. } => [
                    (x * s).floor() as i32 - 2,
                    (y * s).floor() as i32 - 2,
                    ((x + w) * s).ceil() as i32 + 2,
                    ((y + h) * s).ceil() as i32 + 2,
                ],
                Op::Shape { path, stroke, .. } => {
                    let b = path.bounds();
                    let e = stroke / 2.0 + 1.0;
                    [
                        (b.left() - e).floor() as i32,
                        (b.top() - e).floor() as i32,
                        (b.right() + e).ceil() as i32,
                        (b.bottom() + e).ceil() as i32,
                    ]
                }
            };
            match op {
                // shapes are drawn without the clip (see `paint`)
                Op::Shape { .. } => isect(r, full),
                _ => isect(r, clip),
            }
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
/// `only = Some((rect, bounds))`, ops whose bounds miss `rect` are skipped.
fn paint(ops: &[Op], s: f32, text: &mut Text, pix: &mut PixmapMut, off: (i32, i32), only: Option<(IRect, &[Option<IRect>])>) {
    let (pw, ph) = (pix.width() as i32, pix.height() as i32);
    let (fx, fy) = (off.0 as f32, off.1 as f32);
    let shift = |r: IRect| [r[0] - off.0, r[1] - off.1, r[2] - off.0, r[3] - off.1];
    let mut clip = [0, 0, pw, ph];
    for (i, op) in ops.iter().enumerate() {
        if let Op::Clip(r) = op {
            clip = match r {
                Some(_) => isect(shift(clip_rect(r, s, i32::MAX, i32::MAX)), [0, 0, pw, ph]).unwrap_or([0, 0, 0, 0]),
                None => [0, 0, pw, ph],
            };
            continue;
        }
        if let Some((rect, b)) = only {
            if !b.get(i).copied().flatten().is_some_and(|b| isect(b, rect).is_some()) {
                continue;
            }
        }
        if clip[2] <= clip[0] || clip[3] <= clip[1] {
            continue;
        }
        match op {
            Op::Clip(_) => {}
            Op::Shape { path, c, stroke } => {
                let mut p = Paint::default();
                p.set_color_rgba8(c[0], c[1], c[2], c[3]);
                p.anti_alias = true;
                let t = Transform::from_translate(-fx, -fy);
                // shapes ignored Clip before damage tracking existed; keep that
                if *stroke > 0.0 {
                    let st = tiny_skia::Stroke { width: *stroke, ..Default::default() };
                    pix.stroke_path(path, &p, &st, t, None);
                } else {
                    pix.fill_path(path, &p, tiny_skia::FillRule::Winding, t, None);
                }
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
            Op::Image { x, y, w, h, img, opacity, cover } => {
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
                pix.draw_pixmap(
                    0,
                    0,
                    img.as_ref().as_ref(),
                    &tiny_skia::PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bilinear,
                        opacity: *opacity,
                        ..Default::default()
                    },
                    Transform::from_scale(sx, sy)
                        .post_translate((x * s + dx).round() - fx, (y * s + dy).round() - fy),
                    mask.as_ref(),
                );
            }
        }
    }
}

/// Rasterise recorded ops into `pix` (sized to physical pixels), RGBA.
pub fn rasterize(frame: &Frame, pix: &mut PixmapMut) {
    pix.fill(tiny_skia::Color::TRANSPARENT);
    let mut text = frame.text.borrow_mut();
    paint(&frame.ops, frame.scale, &mut text, pix, (0, 0), None);
    text.end_frame();
}

/// Render `frame` into a `pw`×`ph` BGRA (wl_shm Argb8888) buffer that holds an
/// older frame, repainting only `damage`. `bounds` = `op_bounds` of the frame.
pub fn render(frame: &Frame, bounds: &[Option<IRect>], canvas: &mut [u8], pw: i32, ph: i32, damage: &Damage) {
    if *damage == Damage::Full {
        if let Some(mut pm) = PixmapMut::from_bytes(canvas, pw as u32, ph as u32) {
            rasterize(frame, &mut pm);
        }
        for px in canvas.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        return;
    }
    let mut text = frame.text.borrow_mut();
    for r in damage.rects(pw, ph) {
        let Some(r) = isect(r, [0, 0, pw, ph]) else { continue };
        let (w, h) = ((r[2] - r[0]) as u32, (r[3] - r[1]) as u32);
        let Some(mut tmp) = Pixmap::new(w, h) else { continue };
        paint(&frame.ops, frame.scale, &mut text, &mut tmp.as_mut(), (r[0], r[1]), Some((r, bounds)));
        // copy back, swizzling RGBA -> BGRA, touching only the damaged rows/cols
        let src = tmp.data();
        let row = w as usize * 4;
        for y in 0..h as usize {
            let d0 = ((r[1] as usize + y) * pw as usize + r[0] as usize) * 4;
            let dst = &mut canvas[d0..d0 + row];
            for (d, s) in dst.chunks_exact_mut(4).zip(src[y * row..(y + 1) * row].chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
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
        Key { text: t.into(), family: "monospace".into(), size: 1300, bold: false, wrap: 0 }
    }

    fn sample(c: Rgba) -> Vec<Op> {
        vec![
            Op::Rect { x: 0.0, y: 0.0, w: 100.0, h: 26.0, c: [0, 0, 0, 255] },
            Op::Clip(Some([0.0, 0.0, 50.0, 26.0])),
            Op::Text { x: 4.0, y: 5.0, key: key("12:00"), c },
            Op::Shape { path: rrect_path(1.0, 1.0, 20.0, 10.0, 3.0).unwrap(), c, stroke: 0.0 },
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
        b[3] = Op::Shape { path: rrect_path(1.0, 1.0, 21.0, 10.0, 3.0).unwrap(), c: [1, 2, 3, 255], stroke: 0.0 };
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
            ops,
            areas: vec![],
            text: TEXT.with(|t| t.clone()),
            images: Rc::new(RefCell::new(crate::image::Images::new())),
        }
    }

    fn txt(x: f32, y: f32, s: &str, scale: f32, c: Rgba) -> Op {
        Op::Text { x, y, key: Key { text: s.into(), family: "monospace".into(), size: (13.0 * scale * 100.0) as u32, bold: false, wrap: 0 }, c }
    }

    fn shape(x: f32, y: f32, w: f32, h: f32, r: f32, scale: f32, c: Rgba, stroke: f32) -> Op {
        let s = scale;
        Op::Shape { path: rrect_path(x * s, y * s, w * s, h * s, r * s).unwrap(), c, stroke: stroke * s }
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
            Op::Image { x: 200.0, y: 5.0, w: 16.0, h: 16.0, img: img(), opacity: 0.8, cover: false },
            Op::Clip(None),
        ];
        if hover {
            v.push(Op::Rect { x: 240.0, y: 0.0, w: 60.0, h: 26.0, c: [60, 60, 80, 255] });
        }
        v.push(txt(250.0, 5.0, "cpu 12%", scale, fg));
        v.push(txt(330.0, 5.0, clock, scale, accent));
        v.push(Op::Shape { path: tiny_skia::PathBuilder::from_circle(390.0 * scale, 13.0 * scale, 4.0 * scale).unwrap(), c: fg, stroke: 0.0 });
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
        assert!(bad.is_none(), "pixel mismatch at byte {:?} (px {:?}) with damage {d:?}", bad, bad.map(|i| ((i / 4) as i32 % pw, (i / 4) as i32 / pw)));
        d
    }

    fn bar_clone(ops: &[Op]) -> Vec<Op> {
        ops.iter()
            .map(|o| match o {
                Op::Rect { x, y, w, h, c } => Op::Rect { x: *x, y: *y, w: *w, h: *h, c: *c },
                Op::Text { x, y, key, c } => Op::Text { x: *x, y: *y, key: key.clone(), c: *c },
                Op::Image { x, y, w, h, img, opacity, cover } => {
                    Op::Image { x: *x, y: *y, w: *w, h: *h, img: img.clone(), opacity: *opacity, cover: *cover }
                }
                Op::Clip(r) => Op::Clip(*r),
                Op::Shape { path, c, stroke } => Op::Shape { path: path.clone(), c: *c, stroke: *stroke },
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
