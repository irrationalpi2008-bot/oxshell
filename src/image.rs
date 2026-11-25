//! Image loading (PNG / SVG / raw ARGB) and freedesktop icon-theme lookup.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tiny_skia::Pixmap;

struct Theme {
    root: Vec<PathBuf>,
    dirs: Vec<String>,
    inherits: Vec<String>,
}

/// decoded images by (source, px): the image (None = failed to load) and its last-use tick
type ImageCache = HashMap<(String, u32), (Option<Rc<Pixmap>>, u64)>;

pub struct Images {
    /// decoded icons/images by (source, px): image and last-use tick
    cache: ImageCache,
    tick: u64,
    /// tick at the start of the previous frame: entries used since then are
    /// never evicted (a frame drawing more than the budget must not thrash)
    frame_start: u64,
    prev_frame_start: u64,
    raw: HashMap<String, Rc<Pixmap>>,
    themes: HashMap<String, Option<Theme>>,
    icon_paths: HashMap<String, Option<PathBuf>>,
    cover: Option<((String, u32, u32), Rc<Pixmap>)>,
    sizes: HashMap<String, Option<(u32, u32)>>,
    pub theme: String,
}

fn data_dirs() -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(h) = std::env::var("HOME") {
        v.push(PathBuf::from(&h).join(".local/share/icons"));
        v.push(PathBuf::from(&h).join(".icons"));
    }
    let xdg = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    for d in xdg.split(':').filter(|s| !s.is_empty()) {
        v.push(PathBuf::from(d).join("icons"));
    }
    v
}

fn gtk_theme() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    for f in [".config/gtk-4.0/settings.ini", ".config/gtk-3.0/settings.ini"] {
        if let Ok(s) = std::fs::read_to_string(Path::new(&home).join(f)) {
            for l in s.lines() {
                if let Some(v) = l.trim().strip_prefix("gtk-icon-theme-name") {
                    return v.trim_start_matches([' ', '=']).trim().trim_matches('"').to_string();
                }
            }
        }
    }
    "hicolor".into()
}

impl Images {
    pub fn new() -> Self {
        Images {
            cache: HashMap::new(),
            tick: 0,
            frame_start: 0,
            prev_frame_start: 0,
            raw: HashMap::new(),
            themes: HashMap::new(),
            icon_paths: HashMap::new(),
            cover: None,
            sizes: HashMap::new(),
            theme: gtk_theme(),
        }
    }

    fn load_theme(&mut self, name: &str) -> bool {
        if !self.themes.contains_key(name) {
            let roots: Vec<PathBuf> = data_dirs().into_iter().map(|d| d.join(name)).filter(|d| d.is_dir()).collect();
            let mut t = None;
            for r in &roots {
                if let Ok(s) = std::fs::read_to_string(r.join("index.theme")) {
                    let mut dirs = vec![];
                    let mut inherits = vec![];
                    for l in s.lines() {
                        if let Some(v) = l.strip_prefix("Directories=") {
                            dirs.extend(v.split(',').filter(|x| !x.is_empty()).map(String::from));
                        } else if let Some(v) = l.strip_prefix("ScaledDirectories=") {
                            dirs.extend(v.split(',').filter(|x| !x.is_empty()).map(String::from));
                        } else if let Some(v) = l.strip_prefix("Inherits=") {
                            inherits = v.split(',').filter(|x| !x.is_empty()).map(String::from).collect();
                        }
                    }
                    t = Some(Theme { root: roots.clone(), dirs, inherits });
                    break;
                }
            }
            self.themes.insert(name.to_string(), t);
        }
        self.themes.get(name).is_some_and(|t| t.is_some())
    }

    /// Resolve an icon name to a file path (prefers SVG, then larger PNGs).
    pub fn lookup_icon(&mut self, name: &str) -> Option<PathBuf> {
        if let Some(p) = self.icon_paths.get(name) {
            return p.clone();
        }
        let mut order = vec![self.theme.clone()];
        let mut seen = std::collections::HashSet::new();
        let mut found = None;
        let mut i = 0;
        while i < order.len() && found.is_none() {
            let tn = order[i].clone();
            i += 1;
            if !seen.insert(tn.clone()) || !self.load_theme(&tn) {
                continue;
            }
            let t = self.themes[&tn].as_ref().unwrap();
            let mut best: Option<(i32, PathBuf)> = None;
            for root in &t.root {
                for d in &t.dirs {
                    for ext in ["svg", "png"] {
                        let p = root.join(d).join(format!("{name}.{ext}"));
                        if p.is_file() {
                            let score = if ext == "svg" {
                                1000
                            } else {
                                d.split(['/', 'x', '@']).filter_map(|x| x.parse::<i32>().ok()).next().unwrap_or(1)
                            };
                            if best.as_ref().is_none_or(|b| score > b.0) {
                                best = Some((score, p));
                            }
                        }
                    }
                }
            }
            found = best.map(|b| b.1);
            for inh in t.inherits.clone() {
                order.push(inh);
            }
            if i == order.len() && !seen.contains("hicolor") {
                order.push("hicolor".into());
            }
        }
        if found.is_none() {
            for ext in ["svg", "png", "xpm"] {
                let p = PathBuf::from(format!("/usr/share/pixmaps/{name}.{ext}"));
                if p.is_file() && ext != "xpm" {
                    found = Some(p);
                    break;
                }
            }
        }
        self.icon_paths.insert(name.to_string(), found.clone());
        found
    }

    pub fn prune_raw(&mut self, prefix: &str, keep: &[String]) {
        self.raw.retain(|k, _| !k.starts_with(prefix) || keep.iter().any(|x| x == k));
    }

    /// Register raw ARGB32 (network byte order, as in StatusNotifierItem) pixels under a key.
    /// Store a ready pixmap under a raw key (e.g. a screenshot).
    pub fn insert_pixmap(&mut self, key: &str, pm: Pixmap) {
        self.raw.insert(key.to_string(), Rc::new(pm));
        self.cache.retain(|k, _| k.0 != key);
        self.drop_cover_of(key);
    }

    /// Un-premultiplied RGBA of one pixel of an in-memory image.
    pub fn raw_pixel(&self, key: &str, x: u32, y: u32) -> Option<[u8; 4]> {
        let pm = self.raw.get(key)?;
        // Pixmap::pixel only checks the linear index (x = width wraps to the next row)
        if x >= pm.width() || y >= pm.height() {
            return None;
        }
        let p = pm.pixel(x, y)?.demultiply();
        Some([p.red(), p.green(), p.blue(), p.alpha()])
    }

    pub fn remove_raw(&mut self, key: &str) {
        self.raw.remove(key);
        self.cache.retain(|k, _| k.0 != key);
        self.drop_cover_of(key);
    }

    /// The cached cover copy is derived from `key`: forget it with the source.
    fn drop_cover_of(&mut self, key: &str) {
        if self.cover.as_ref().is_some_and(|(k, _)| k.0 == key) {
            self.cover = None;
        }
    }

    pub fn insert_argb(&mut self, key: &str, w: u32, h: u32, argb: &[u8]) {
        if let Some(mut pm) = Pixmap::new(w, h) {
            let d = pm.data_mut();
            for (i, px) in argb.as_chunks::<4>().0.iter().enumerate().take((w * h) as usize) {
                let a = px[0] as u32;
                d[i * 4] = (px[1] as u32 * a / 255) as u8;
                d[i * 4 + 1] = (px[2] as u32 * a / 255) as u8;
                d[i * 4 + 2] = (px[3] as u32 * a / 255) as u8;
                d[i * 4 + 3] = a as u8;
            }
            self.raw.insert(key.to_string(), Rc::new(pm));
            self.cache.retain(|k, _| k.0 != key);
            self.drop_cover_of(key);
        }
    }

    /// Large images (wallpapers) scaled to cover w x h. Only the scaled copy is kept.
    /// Not cached by default: a full-screen image is several MB and is normally
    /// drawn by lazy panels. `cache = true` keeps exactly one (for panels that
    /// redraw often, e.g. a lock screen with a wallpaper).
    pub fn get_cover(&mut self, src: &str, w: u32, h: u32, cache: bool) -> Option<Rc<Pixmap>> {
        if cache
            && let Some((k, img)) = &self.cover
                && k.0 == src && k.1 == w && k.2 == h {
                    return Some(img.clone());
                }
        let img = if let Some(r) = self.raw.get(src) {
            // in-memory images (screenshots, ox.argb): scale + crop to cover w x h
            cover_pixmap(r, w, h).map(Rc::new)
        } else {
            let path = crate::lua::expand(src.strip_prefix("file://").unwrap_or(src));
            load_cover(&path, w, h).map(Rc::new)
        };
        if cache {
            self.cover = img.clone().map(|i| ((src.to_string(), w, h), i));
        }
        img
    }

    /// Drop the cached cover image (call when the panel using it goes away).
    pub fn drop_cover(&mut self) {
        self.cover = None;
    }

    /// Natural size in pixels of a raw image, file or icon, without decoding the whole picture (headers only).
    pub fn size(&mut self, src: &str) -> Option<(u32, u32)> {
        if let Some(r) = self.raw.get(src) {
            return Some((r.width(), r.height()));
        }
        if let Some(v) = self.sizes.get(src) {
            return *v;
        }
        let path = if src.starts_with('/') || src.starts_with('~') || src.starts_with("file://") {
            Some(crate::lua::expand(src.strip_prefix("file://").unwrap_or(src)))
        } else {
            self.lookup_icon(src)
        };
        let dims = path.and_then(|p| {
            let svg = p.extension().is_some_and(|e| e == "svg" || e == "svgz");
            if svg {
                let data = std::fs::read(&p).ok()?;
                let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
                Some((tree.size().width().ceil() as u32, tree.size().height().ceil() as u32))
            } else {
                image::image_dimensions(&p).ok()
            }
        });
        if self.sizes.len() >= 256 {
            self.sizes.clear();
        }
        self.sizes.insert(src.to_string(), dims);
        dims
    }

    /// Get an image by path, `raw:` key, or icon name, rendered at `px` pixels.
    pub fn get(&mut self, src: &str, px: u32) -> Option<Rc<Pixmap>> {
        let px = px.clamp(1, 1024);
        if let Some(r) = self.raw.get(src) {
            return Some(r.clone());
        }
        let k = (src.to_string(), px);
        self.tick += 1;
        let tick = self.tick;
        if let Some(v) = self.cache.get_mut(&k) {
            v.1 = tick;
            return v.0.clone();
        }
        let path = if src.starts_with('/') || src.starts_with('~') {
            let s = if let Some(rest) = src.strip_prefix("~/") {
                format!("{}/{}", std::env::var("HOME").unwrap_or_default(), rest)
            } else {
                src.strip_prefix("file://").unwrap_or(src).to_string()
            };
            Some(PathBuf::from(s))
        } else if let Some(p) = src.strip_prefix("file://") {
            Some(PathBuf::from(p))
        } else {
            self.lookup_icon(src)
        };
        let img = path.and_then(|p| load(&p, px)).map(Rc::new);
        self.cache.insert(k, (img.clone(), tick));
        self.trim_cache();
        img
    }

    /// Call once per redraw round.
    pub fn next_frame(&mut self) {
        self.prev_frame_start = self.frame_start;
        self.frame_start = self.tick;
    }

    /// Keep decoded images within a byte budget (and a count limit for misses),
    /// dropping the least recently used first. Images still drawn stay alive
    /// through their Rc anyway; this only bounds what the cache itself holds.
    fn trim_cache(&mut self) {
        const BUDGET: usize = 16 << 20;
        const MAX_ENTRIES: usize = 1024;
        let bytes = |c: &ImageCache| -> usize {
            c.values().map(|(p, _)| p.as_ref().map_or(0, |p| p.data().len())).sum()
        };
        let mut total = bytes(&self.cache);
        if total <= BUDGET && self.cache.len() <= MAX_ENTRIES {
            return;
        }
        let mut order: Vec<((String, u32), u64, usize)> = self
            .cache
            .iter()
            .map(|(k, (p, t))| (k.clone(), *t, p.as_ref().map_or(0, |p| p.data().len())))
            .collect();
        order.sort_by_key(|e| e.1);
        let mut n = self.cache.len();
        for (k, t, b) in order {
            if total <= BUDGET && n <= MAX_ENTRIES {
                break;
            }
            if t > self.prev_frame_start {
                break; // in use this frame or the last one: over budget, but no thrash
            }
            self.cache.remove(&k);
            total -= b;
            n -= 1;
        }
    }
}

fn load(p: &Path, px: u32) -> Option<Pixmap> {
    let data = std::fs::read(p).ok()?;
    let is_svg = p.extension().is_some_and(|e| e == "svg" || e == "svgz") || data.starts_with(b"<");
    if is_svg {
        let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
        let size = tree.size();
        let s = px as f32 / size.width().max(size.height());
        let w = (size.width() * s).ceil().max(1.0) as u32;
        let h = (size.height() * s).ceil().max(1.0) as u32;
        let mut pm = Pixmap::new(w, h)?;
        resvg::render(&tree, tiny_skia::Transform::from_scale(s, s), &mut pm.as_mut());
        Some(pm)
    } else {
        let img = image::load_from_memory(&data).ok()?;
        let img = if img.width().max(img.height()) > px * 2 {
            img.thumbnail(px, px)
        } else {
            img
        };
        to_pixmap(img)
    }
}

fn to_pixmap(img: image::DynamicImage) -> Option<Pixmap> {
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    let mut pm = Pixmap::new(w, h)?;
    for (d, s) in pm.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_raw().as_chunks::<4>().0) {
        let a = s[3] as u32;
        d[0] = (s[0] as u32 * a / 255) as u8;
        d[1] = (s[1] as u32 * a / 255) as u8;
        d[2] = (s[2] as u32 * a / 255) as u8;
        d[3] = s[3];
    }
    Some(pm)
}

/// Decode `p` and scale/crop it to exactly w x h (CSS `object-fit: cover`).
fn load_cover(p: &Path, w: u32, h: u32) -> Option<Pixmap> {
    let img = image::open(p).ok()?;
    let img = img.resize_to_fill(w.max(1), h.max(1), image::imageops::FilterType::Triangle);
    to_pixmap(img)
}

/// Scale `src` to cover a `w`×`h` box (centre crop).
fn cover_pixmap(src: &Pixmap, w: u32, h: u32) -> Option<Pixmap> {
    let (w, h) = (w.max(1), h.max(1));
    let k = (w as f32 / src.width() as f32).max(h as f32 / src.height() as f32);
    let (dx, dy) = ((w as f32 - src.width() as f32 * k) / 2.0, (h as f32 - src.height() as f32 * k) / 2.0);
    let mut out = Pixmap::new(w, h)?;
    out.draw_pixmap(
        0,
        0,
        src.as_ref(),
        &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() },
        tiny_skia::Transform::from_scale(k, k).post_translate(dx, dy),
        None,
    );
    Some(out)
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn cache_stays_within_budget_lru() {
        let dir = std::env::temp_dir().join(format!("oximg-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut im = Images::new();
        let mut paths = vec![];
        for i in 0..10 {
            let p = dir.join(format!("{i}.png"));
            let mut pm = Pixmap::new(1024, 1024).unwrap();
            pm.fill(tiny_skia::Color::from_rgba8(i * 20, 0, 0, 255));
            pm.save_png(&p).unwrap();
            paths.push(p.to_str().unwrap().to_string());
        }
        // 1024 px each = 4 MB decoded: a 16 MB budget keeps 4 (one image per frame)
        for p in &paths {
            im.next_frame();
            assert!(im.get(p, 1024).is_some());
        }
        let total: usize = im.cache.values().map(|(p, _)| p.as_ref().map_or(0, |p| p.data().len())).sum();
        assert!(total <= 16 << 20, "cache holds {total} bytes");
        assert_eq!(im.cache.len(), 4);
        // the most recent ones survive; touching an old survivor keeps it
        assert!(im.cache.contains_key(&(paths[9].clone(), 1024)));
        im.next_frame();
        let _ = im.get(&paths[6], 1024);
        im.next_frame();
        im.next_frame();
        let _ = im.get(&paths[0], 1024); // reload evicts the LRU (7), not 6
        assert!(im.cache.contains_key(&(paths[6].clone(), 1024)));
        assert!(!im.cache.contains_key(&(paths[7].clone(), 1024)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_does_not_thrash_within_a_frame() {
        let dir = std::env::temp_dir().join(format!("oximg2-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut im = Images::new();
        let mut paths = vec![];
        for i in 0..6 {
            let p = dir.join(format!("{i}.png"));
            Pixmap::new(1024, 1024).unwrap().save_png(&p).unwrap();
            paths.push(p.to_str().unwrap().to_string());
        }
        // a frame that draws 6 × 4 MB = 24 MB (over the 16 MB budget), twice:
        // the second frame must hit the cache for every image
        for _ in 0..2 {
            im.next_frame();
            for p in &paths {
                let _ = im.get(p, 1024);
            }
        }
        let rcs: Vec<_> = paths.iter().map(|p| im.get(p, 1024).unwrap()).collect();
        im.next_frame();
        for (p, rc) in paths.iter().zip(&rcs) {
            assert!(Rc::ptr_eq(rc, &im.get(p, 1024).unwrap()), "re-decoded {p}");
        }
        // once they stop being drawn they are trimmed back under budget
        im.next_frame();
        im.next_frame();
        let _ = im.get(&paths[0], 512);
        let total: usize = im.cache.values().map(|(p, _)| p.as_ref().map_or(0, |p| p.data().len())).sum();
        assert!(total <= 16 << 20, "{total}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn raw_pixel_bounds() {
        let mut im = Images::new();
        let mut pm = Pixmap::new(2, 2).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 128));
        im.insert_pixmap("k", pm);
        assert_eq!(im.raw_pixel("k", 1, 1), Some([255, 0, 0, 128]));
        assert_eq!(im.raw_pixel("k", 2, 0), None);
        assert_eq!(im.raw_pixel("k", 0, 2), None);
        assert_eq!(im.raw_pixel("nope", 0, 0), None);
    }
}
