//! Text shaping + glyph rasterising with a small cache of shaped lines.
//!
//! Every distinct (text, font, size, weight) is shaped once and kept while it
//! keeps getting drawn; entries unused for a few frames are dropped, so a
//! ticking clock never grows the cache.

use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap};
use std::collections::HashMap;

#[derive(Hash, PartialEq, Eq, Clone, Debug)]
pub struct Key {
    pub text: String,
    pub family: String,
    /// physical pixel size * 100
    pub size: u32,
    pub bold: bool,
    /// wrap width in physical px (0 = single line)
    pub wrap: u32,
}

struct Entry {
    buf: Buffer,
    w: f32,
    h: f32,
    used: u64,
}

pub struct Text {
    fs: FontSystem,
    swash: SwashCache,
    cache: HashMap<Key, Entry>,
    generation: u64,
    pub family: String,
    pub size: f32,
}

impl Text {
    pub fn new() -> Self {
        Text {
            fs: FontSystem::new(),
            swash: SwashCache::new(),
            cache: HashMap::new(),
            generation: 0,
            family: "monospace".into(),
            size: 13.0,
        }
    }

    fn ensure(&mut self, key: &Key) -> &mut Entry {
        if !self.cache.contains_key(key) {
            let px = (key.size as f32 / 100.0).max(1.0);
            let metrics = Metrics::new(px, (px * 1.3).ceil());
            let mut buf = Buffer::new(&mut self.fs, metrics);
            if key.wrap > 0 {
                buf.set_size(Some(key.wrap as f32), None);
                buf.set_wrap(Wrap::WordOrGlyph);
            } else {
                buf.set_size(None, None);
                buf.set_wrap(Wrap::None);
            }
            let family = match key.family.as_str() {
                "monospace" | "mono" => Family::Monospace,
                "sans" | "sans-serif" => Family::SansSerif,
                "serif" => Family::Serif,
                f => Family::Name(f),
            };
            let attrs = Attrs::new()
                .family(family)
                .weight(if key.bold { Weight::BOLD } else { Weight::NORMAL });
            buf.set_text(&key.text, &attrs, Shaping::Advanced, None);
            buf.shape_until_scroll(&mut self.fs, false);
            let (mut w, mut h) = (0f32, 0f32);
            for run in buf.layout_runs() {
                w = w.max(run.line_w);
                h = h.max(run.line_top + run.line_height);
            }
            if h == 0.0 {
                h = metrics.line_height;
            }
            self.cache.insert(key.clone(), Entry { buf, w, h, used: self.generation });
        }
        let generation = self.generation;
        let e = self.cache.get_mut(key).unwrap();
        e.used = generation;
        e
    }

    /// Physical size of a shaped line.
    pub fn measure(&mut self, key: &Key) -> (f32, f32) {
        let e = self.ensure(key);
        (e.w, e.h)
    }

    /// Rasterise a line; `f(x, y, w, h, color)` receives coverage-weighted colours.
    pub fn draw(&mut self, key: &Key, color: Color, f: impl FnMut(i32, i32, u32, u32, Color)) {
        self.ensure(key);
        let Text { fs, swash, cache, .. } = self;
        cache.get_mut(key).unwrap().buf.draw(fs, swash, color, f);
    }

    /// Drop lines that have not been used for a while.
    pub fn end_frame(&mut self) {
        let g = self.generation;
        self.cache.retain(|_, e| g - e.used < 8);
        self.generation += 1;
    }
}
