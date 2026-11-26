//! Text shaping + glyph rasterising with a small cache of shaped lines.
//!
//! Every distinct (text, font, size, weight) is shaped once and kept while it
//! keeps getting drawn; entries unused for a few frames are dropped, so a
//! ticking clock never grows the cache.

use cosmic_text::{Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight, Wrap};
use std::collections::HashMap;

#[derive(Hash, PartialEq, Eq, Clone, Debug)]
pub struct Key {
    pub text: String,
    pub family: String,
    /// physical pixel size * 100
    pub size: u32,
    pub bold: bool,
    pub italic: bool,
    /// wrap width in physical px (0 = single line)
    pub wrap: u32,
    /// line alignment inside the wrap width: 0 left, 1 center, 2 right, 3 justify
    pub align: u8,
    /// line height in percent of the font size (0 = the default 130 %)
    pub line_height: u16,
    /// letter spacing in thousandths of an em
    pub spacing: i16,
}

#[cfg(test)]
impl Key {
    pub fn plain(text: &str, family: &str, size: u32) -> Key {
        Key { text: text.into(), family: family.into(), size, bold: false, italic: false, wrap: 0, align: 0, line_height: 0, spacing: 0 }
    }
}

struct Entry {
    buf: Buffer,
    w: f32,
    h: f32,
    used: u64,
    /// ink bounds of the rendered glyphs relative to the origin [x0, y0, x1, y1]
    /// (computed on first request; None inside = no visible pixels)
    ink: Option<Option<[i32; 4]>>,
}

pub struct Text {
    fs: FontSystem,
    swash: SwashCache,
    cache: HashMap<Key, Entry>,
    generation: u64,
    pub family: String,
    pub size: f32,
    /// fontconfig's choice for monospace / sans-serif / serif
    generic: [Option<String>; 3],
    /// fontconfig's colour emoji family (fc-match emoji), used for emoji runs
    emoji: Option<String>,
}

/// Split text into (start, end, is_emoji) byte runs when it contains emoji (None: no emoji, the fast path).
/// Emoji = pictographs (U+1F000..), regional-indicator flags, and anything followed by the U+FE0F emoji
/// selector; joiners, selectors, skin-tone modifiers and keycap marks stay with the emoji before them.
pub fn emoji_runs(s: &str) -> Option<Vec<(usize, usize, bool)>> {
    // pictographs, plus the BMP characters that are emoji by default (Emoji_Presentation=Yes: ✅ ⭐ ⚡ ☕ ❌ …)
    let is_pict = |c: char| {
        ('\u{1F000}'..='\u{1FAFF}').contains(&c)
            || matches!(c as u32,
                0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE | 0x2614..=0x2615
                | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE | 0x26C4..=0x26C5
                | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B
                | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF
                | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55)
    };
    let is_attach = |c: char| matches!(c, '\u{200D}' | '\u{FE0F}' | '\u{20E3}') || ('\u{1F3FB}'..='\u{1F3FF}').contains(&c) || ('\u{E0020}'..='\u{E007F}').contains(&c);
    if !s.chars().any(|c| is_pict(c) || c == '\u{FE0F}') {
        return None;
    }
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut flags = vec![false; chars.len()];
    for (i, &(_, c)) in chars.iter().enumerate() {
        let next_vs = chars.get(i + 1).is_some_and(|&(_, n)| n == '\u{FE0F}');
        // pictographs and selector-marked chars; joiners / selectors / modifiers after an emoji; and the
        // part after a zero-width joiner (👨‍💻)
        let after_emoji = i > 0 && flags[i - 1];
        flags[i] = is_pict(c) || next_vs || (after_emoji && (is_attach(c) || chars[i - 1].1 == '\u{200D}'));
    }
    let mut runs: Vec<(usize, usize, bool)> = vec![];
    for (i, &(b, _)) in chars.iter().enumerate() {
        let end = chars.get(i + 1).map_or(s.len(), |&(n, _)| n);
        match runs.last_mut() {
            Some(r) if r.2 == flags[i] => r.1 = end,
            _ => runs.push((b, end, flags[i])),
        }
    }
    Some(runs)
}

#[cfg(test)]
mod emoji_tests {
    #[test]
    fn runs() {
        assert!(super::emoji_runs("plain text").is_none());
        let s = "Hi 😀 ok";
        let r = super::emoji_runs(s).unwrap();
        let parts: Vec<(&str, bool)> = r.iter().map(|&(a, b, e)| (&s[a..b], e)).collect();
        assert_eq!(parts, vec![("Hi ", false), ("😀", true), (" ok", false)]);
        let s2 = "a❤️b👍🏽👨‍💻🇮🇳";
        let r2: Vec<(&str, bool)> = super::emoji_runs(s2).unwrap().iter().map(|&(a, b, e)| (&s2[a..b], e)).collect();
        assert_eq!(r2, vec![("a", false), ("❤️", true), ("b", false), ("👍🏽👨‍💻🇮🇳", true)]);
        // a plain ❤ without the selector stays text
        assert!(super::emoji_runs("I ❤ it").is_none());
        // default-emoji BMP characters need no selector
        let s3 = "ok ✅ ⭐";
        let r3: Vec<(&str, bool)> = super::emoji_runs(s3).unwrap().iter().map(|&(a, b, e)| (&s3[a..b], e)).collect();
        assert_eq!(r3, vec![("ok ", false), ("✅", true), (" ", false), ("⭐", true)]);
    }
}

impl Text {
    pub fn new() -> Self {
        let fs = FontSystem::new();
        // Generic families ("monospace", "sans") make cosmic-text consider
        // every matching face on the system (here ~100 font files, ~15 MB
        // mapped). Resolve them to one family through fontconfig, once.
        let fc = |generic: &str| -> Option<String> {
            let o = std::process::Command::new("fc-match").args(["-f", "%{family[0]}", generic]).output().ok()?;
            let name = String::from_utf8_lossy(&o.stdout).trim().to_string();
            (o.status.success() && !name.is_empty()).then_some(name)
        };
        let generic = [fc("monospace"), fc("sans-serif"), fc("serif")];
        let emoji = fc("emoji");
        Text {
            fs,
            generic,
            emoji,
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
            let lh = if key.line_height > 0 { key.line_height as f32 / 100.0 } else { 1.3 };
            let metrics = Metrics::new(px, (px * lh).ceil().max(1.0));
            let mut buf = Buffer::new(&mut self.fs, metrics);
            if key.wrap > 0 {
                buf.set_size(Some(key.wrap as f32), None);
                buf.set_wrap(Wrap::WordOrGlyph);
            } else {
                buf.set_size(None, None);
                buf.set_wrap(Wrap::None);
            }
            let g = |i: usize, fallback: Family<'static>| -> Family<'_> {
                self.generic[i].as_deref().map(Family::Name).unwrap_or(fallback)
            };
            let family = match key.family.as_str() {
                "monospace" | "mono" => g(0, Family::Monospace),
                "sans" | "sans-serif" => g(1, Family::SansSerif),
                "serif" => g(2, Family::Serif),
                f => Family::Name(f),
            };
            let mut attrs = Attrs::new()
                .family(family)
                .weight(if key.bold { Weight::BOLD } else { Weight::NORMAL })
                .style(if key.italic { Style::Italic } else { Style::Normal });
            if key.spacing != 0 {
                attrs = attrs.letter_spacing(key.spacing as f32 / 1000.0);
            }
            match self.emoji.as_deref().map(|e| emoji_runs(&key.text).map(|r| (e, r))) {
                // emoji runs in the colour emoji font: plain fallback may pick a monochrome text font that
                // happens to cover them (DejaVu has 😀) and ignores the U+FE0F emoji selector
                Some(Some((fam, runs))) => {
                    let emoji_attrs = attrs.clone().family(Family::Name(fam));
                    let spans = runs.iter().map(|&(a, b, e)| (&key.text[a..b], if e { emoji_attrs.clone() } else { attrs.clone() }));
                    buf.set_rich_text(spans, &attrs, Shaping::Advanced, None);
                }
                _ => buf.set_text(&key.text, &attrs, Shaping::Advanced, None),
            }
            let align = match key.align {
                1 => Some(Align::Center),
                2 => Some(Align::Right),
                3 => Some(Align::Justified),
                _ => None,
            };
            if align.is_some() && key.wrap > 0 {
                for line in buf.lines.iter_mut() {
                    line.set_align(align);
                }
            }
            buf.shape_until_scroll(&mut self.fs, false);
            let (mut w, mut h) = (0f32, 0f32);
            for run in buf.layout_runs() {
                w = w.max(run.line_w);
                h = h.max(run.line_top + run.line_height);
            }
            if h == 0.0 {
                h = metrics.line_height;
            }
            // aligned text spans the whole wrap width
            if key.align != 0 && key.wrap > 0 {
                w = w.max(key.wrap as f32);
            }
            self.cache.insert(key.clone(), Entry { buf, w, h, used: self.generation, ink: None });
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

    /// Pixel bounds of everything `draw` would paint for `key`, relative to the
    /// draw origin. Rasterises the glyphs once (they land in the swash cache,
    /// which drawing reuses).
    pub fn ink(&mut self, key: &Key) -> Option<[i32; 4]> {
        self.ensure(key);
        let Text { fs, swash, cache, .. } = self;
        let e = cache.get_mut(key).unwrap();
        if let Some(ink) = e.ink {
            return ink;
        }
        let mut b: Option<[i32; 4]> = None;
        e.buf.draw(fs, swash, Color::rgb(255, 255, 255), |x, y, w, h, c| {
            if c.a() == 0 || w == 0 || h == 0 {
                return;
            }
            let r = [x, y, x + w as i32, y + h as i32];
            b = Some(match b {
                None => r,
                Some(o) => [o[0].min(r[0]), o[1].min(r[1]), o[2].max(r[2]), o[3].max(r[3])],
            });
        });
        e.ink = Some(b);
        b
    }

    /// Drop lines that have not been used for a while.
    pub fn end_frame(&mut self) {
        let g = self.generation;
        self.cache.retain(|_, e| g - e.used < 8);
        self.generation += 1;
    }
}
