//! Immediate-mode drawing: Lua draw callbacks record ops into a `Frame`
//! (exposed to Lua as `ui`), which is then rasterised into a pixmap.

use crate::text::{Key, Text};
use cosmic_text::Color;
use mlua::{Function, RegistryKey, Table, UserData, UserDataFields, UserDataMethods, Value};
use std::cell::RefCell;
use std::rc::Rc;
use tiny_skia::{Paint, Pixmap, Rect, Transform};

pub type Rgba = [u8; 4];

pub fn parse_color(s: &str) -> Rgba {
    let h = s.trim_start_matches('#');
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
    Image { x: f32, y: f32, w: f32, h: f32, img: Rc<Pixmap> },
    Clip(Option<[f32; 4]>),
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
        Key { text: s.to_string(), family, size: (size * self.scale * 100.0).round() as u32, bold }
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
        m.add_method("measure", |_, this, (s, opts): (String, Option<Table>)| {
            let mut key = this.key(&s, &opts);
            if let Some(maxw) = opts.as_ref().and_then(|o| o.get::<Option<f32>>("maxw").ok().flatten()) {
                key = this.elide(key, maxw);
            }
            Ok(this.measure(&key))
        });
        // ui:image(x, y, w, h, path_or_icon_name)
        m.add_method_mut("image", |_, this, (x, y, w, h, src): (f32, f32, f32, f32, String)| {
            let px = ((w.max(h)) * this.scale).round() as u32;
            let img = this.images.borrow_mut().get(&src, px);
            if let Some(img) = img {
                this.ops.push(Op::Image { x, y, w, h, img });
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
            this.ops.push(Op::Clip(r));
            Ok(())
        });
        // ui:area(x, y, w, h, {click=fn(btn), wheel=fn(dir), key=...})
        m.add_method_mut("area", |lua, this, (x, y, w, h, t): (f32, f32, f32, f32, Table)| {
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

/// Rasterise recorded ops into `pix` (sized to physical pixels).
pub fn rasterize(frame: &Frame, pix: &mut Pixmap) {
    let s = frame.scale;
    let (pw, ph) = (pix.width() as i32, pix.height() as i32);
    pix.fill(tiny_skia::Color::TRANSPARENT);
    let mut clip = [0, 0, pw, ph];
    let mut text = frame.text.borrow_mut();
    for op in &frame.ops {
        match op {
            Op::Clip(r) => {
                clip = match r {
                    Some([x, y, w, h]) => [
                        (x * s).floor() as i32,
                        (y * s).floor() as i32,
                        ((x + w) * s).ceil() as i32,
                        ((y + h) * s).ceil() as i32,
                    ],
                    None => [0, 0, pw, ph],
                }
            }
            Op::Rect { x, y, w, h, c } => {
                let x0 = ((x * s).round() as i32).max(clip[0]);
                let y0 = ((y * s).round() as i32).max(clip[1]);
                let x1 = (((x + w) * s).round() as i32).min(clip[2]);
                let y1 = (((y + h) * s).round() as i32).min(clip[3]);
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
                let ox = (x * s).round() as i32;
                let oy = (y * s).round() as i32;
                let data = pix.data_mut();
                text.draw(key, Color::rgba(c[0], c[1], c[2], c[3]), |gx, gy, gw, gh, col| {
                    blend(data, pw, ph, clip, ox + gx, oy + gy, gw, gh, col)
                });
            }
            Op::Image { x, y, w, h, img } => {
                let tw = w * s;
                let th = h * s;
                let sx = tw / img.width() as f32;
                let sy = th / img.height() as f32;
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
                    &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() },
                    Transform::from_scale(sx, sy).post_translate((x * s).round(), (y * s).round()),
                    mask.as_ref(),
                );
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
