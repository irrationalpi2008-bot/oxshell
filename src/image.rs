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
    /// cached cover copies (cache = true): the two most recent, so a crossfade between two wallpapers
    /// doesn't decode one of them every frame
    cover: Vec<((String, u32, u32), Rc<Pixmap>, u64)>,
    sizes: HashMap<String, Option<(u32, u32)>>,
    /// decoded animations by (path, px), most recently used first (byte-capped)
    anims: Vec<AnimEntry>,
    /// sources known not to be animations (stills, unreadable): never decoded twice
    not_anim: std::collections::HashSet<(String, u32)>,
    pub theme: String,
}

/// ((path, px), decoded animation, last-use tick)
type AnimEntry = ((String, u32), Rc<Anim>, u64);

/// Frames of an animated image (GIF, animated WebP, APNG) and their delays in ms.
pub struct Anim {
    pub frames: Vec<(Rc<Pixmap>, u32)>,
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
            cover: vec![],
            sizes: HashMap::new(),
            anims: vec![],
            not_anim: Default::default(),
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
        self.cover.retain(|(k, _, _)| k.0 != key);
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
    /// drawn by lazy panels. `cache = true` keeps the two most recent (for panels that
    /// redraw often, e.g. a lock screen with a wallpaper).
    pub fn get_cover(&mut self, src: &str, w: u32, h: u32, cache: bool) -> Option<Rc<Pixmap>> {
        self.tick += 1;
        let tick = self.tick;
        if cache
            && let Some(i) = self.cover.iter().position(|(k, _, _)| k.0 == src && k.1 == w && k.2 == h) {
                let mut e = self.cover.remove(i);
                e.2 = tick;
                let img = e.1.clone();
                self.cover.insert(0, e);
                return Some(img);
            }
        let img = if let Some(r) = self.raw.get(src) {
            // in-memory images (screenshots, ox.argb): scale + crop to cover w x h
            cover_pixmap(r, w, h).map(Rc::new)
        } else {
            let path = crate::lua::expand(src.strip_prefix("file://").unwrap_or(src));
            load_cover(&path, w, h).map(Rc::new)
        };
        if cache && let Some(i) = img.clone() {
            self.cover.insert(0, ((src.to_string(), w, h), i, tick));
            // keep the two most recent, plus any drawn this frame or the last (a transition on several
            // outputs of different sizes draws more than two)
            let prev = self.prev_frame_start;
            let mut n = 0;
            self.cover.retain(|e| {
                n += 1;
                n <= 2 || e.2 > prev
            });
        }
        img
    }

    /// Drop the cached cover image (call when the panel using it goes away).
    pub fn drop_cover(&mut self) {
        self.cover.clear();
    }

    /// The frames of an animated image file, scaled to fit `px` (None when it isn't animated or can't be
    /// read). Up to 16 animations / 128 MB stay decoded; one drawn this frame or the last is never
    /// evicted (no re-decoding every frame when many play at once).
    pub fn animation(&mut self, src: &str, px: u32) -> Option<Rc<Anim>> {
        let px = px.clamp(1, 1024);
        let key = (src.to_string(), px);
        self.tick += 1;
        let tick = self.tick;
        if let Some(i) = self.anims.iter().position(|e| e.0 == key) {
            let mut e = self.anims.remove(i);
            e.2 = tick;
            let r = e.1.clone();
            self.anims.insert(0, e);
            return Some(r);
        }
        if self.not_anim.contains(&key) {
            return None;
        }
        let path = crate::lua::expand(src.strip_prefix("file://").unwrap_or(src));
        let Some(a) = load_anim(&path, px).map(Rc::new) else {
            if self.not_anim.len() > 256 {
                self.not_anim.clear();
            }
            self.not_anim.insert(key);
            return None;
        };
        self.anims.insert(0, (key, a.clone(), tick));
        let mut bytes = 0usize;
        let prev = self.prev_frame_start;
        let keep = self
            .anims
            .iter()
            .position(|e| {
                bytes += e.1.frames.iter().map(|f| f.0.data().len()).sum::<usize>();
                (bytes > 128 << 20) && e.2 <= prev
            })
            .unwrap_or(self.anims.len())
            .clamp(1, 16);
        self.anims.truncate(keep);
        Some(a)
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

/// Decode every frame of a GIF / animated WebP / APNG (≤ 500 frames, ≤ 64 MB decoded), scaled to fit px.
fn load_anim(p: &Path, px: u32) -> Option<Anim> {
    use image::AnimationDecoder;
    use std::io::BufReader;
    let data = std::fs::read(p).ok()?;
    let frames: image::Frames = match image::guess_format(&data).ok()? {
        image::ImageFormat::Gif => image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&data[..])).ok()?.into_frames(),
        image::ImageFormat::WebP => {
            let d = image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(&data[..])).ok()?;
            if !d.has_animation() {
                return None;
            }
            d.into_frames()
        }
        image::ImageFormat::Png => {
            let d = image::codecs::png::PngDecoder::new(BufReader::new(std::io::Cursor::new(&data[..]))).ok()?;
            if !d.is_apng().ok()? {
                return None;
            }
            d.apng().ok()?.into_frames()
        }
        _ => return None,
    };
    let mut out = vec![];
    let mut bytes = 0usize;
    for f in frames.take(500) {
        let Ok(f) = f else { break };
        let (num, den) = f.delay().numer_denom_ms();
        // browsers treat delays under 20 ms as 100 ms (many GIFs say 0)
        let ms = num.checked_div(den).map_or(100, |v| v.max(1));
        let ms = if ms < 20 { 100 } else { ms };
        let img = image::DynamicImage::ImageRgba8(f.into_buffer());
        let img = if img.width().max(img.height()) > px { img.thumbnail(px, px) } else { img };
        let pm = to_pixmap(img)?;
        bytes += pm.data().len();
        if bytes > 64 << 20 {
            break;
        }
        out.push((Rc::new(pm), ms));
    }
    (out.len() > 1).then_some(Anim { frames: out })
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

/// Dominant colours by median cut (Quickshell's ColorQuantizer): up to `n` colours with their share of
/// the (mostly opaque) pixels, most common first. Large images are subsampled to ~16k pixels.
pub fn palette(pm: &Pixmap, n: usize) -> Vec<([u8; 3], f32)> {
    let n = n.clamp(1, 64);
    let px = pm.pixels();
    let stride = (px.len() / 16384).max(1);
    let mut cols: Vec<[u8; 3]> = Vec::with_capacity(px.len() / stride + 1);
    for p in px.iter().step_by(stride) {
        let a = p.alpha();
        if a < 128 {
            continue; // transparent edges of icons don't count
        }
        let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
        cols.push([un(p.red()), un(p.green()), un(p.blue())]);
    }
    if cols.is_empty() {
        return vec![];
    }
    let total = cols.len() as f32;
    // boxes are index ranges into `cols`, which gets partially sorted as boxes split
    let mut boxes: Vec<(usize, usize)> = vec![(0, cols.len())];
    let range = |c: &[[u8; 3]]| -> (usize, u8) {
        let mut lo = [255u8; 3];
        let mut hi = [0u8; 3];
        for p in c {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let r = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        let k = if r[0] >= r[1] && r[0] >= r[2] { 0 } else if r[1] >= r[2] { 1 } else { 2 };
        (k, r[k])
    };
    while boxes.len() < n {
        // split the box with the widest channel range (weighted by size so big flat areas still split)
        let mut best: Option<(usize, usize, f32)> = None;
        for (i, &(a, b)) in boxes.iter().enumerate() {
            if b - a < 2 {
                continue;
            }
            let (k, r) = range(&cols[a..b]);
            if r == 0 {
                continue;
            }
            let score = r as f32 * ((b - a) as f32).sqrt();
            if best.is_none_or(|(_, _, s)| score > s) {
                best = Some((i, k, score));
            }
        }
        let Some((i, k, _)) = best else { break };
        let (a, b) = boxes[i];
        // sort along the channel and cut at the value boundary nearest the median, so pixels of one
        // colour never end up in two boxes (which would report that colour twice)
        cols[a..b].sort_unstable_by_key(|p| p[k]);
        let mid = a + (b - a) / 2;
        let cut = (mid..b).find(|&j| cols[j][k] != cols[j - 1][k]).into_iter()
            .chain((a + 1..=mid).rev().find(|&j| cols[j][k] != cols[j - 1][k]))
            .min_by_key(|&j| j.abs_diff(mid));
        let Some(cut) = cut else { break };
        boxes[i] = (a, cut);
        boxes.push((cut, b));
    }
    let mut out: Vec<([u8; 3], f32)> = boxes
        .iter()
        .filter(|(a, b)| b > a)
        .map(|&(a, b)| {
            let mut sum = [0u64; 3];
            for p in &cols[a..b] {
                for k in 0..3 {
                    sum[k] += p[k] as u64;
                }
            }
            let c = (b - a) as u64;
            ([(sum[0] / c) as u8, (sum[1] / c) as u8, (sum[2] / c) as u8], (b - a) as f32 / total)
        })
        .collect();
    out.sort_by(|x, y| y.1.total_cmp(&x.1));
    out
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
    use std::rc::Rc;
    #[test]
    fn animated_gif_frames() {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame, Rgba, RgbaImage};
        let dir = std::env::temp_dir().join(format!("oxshell-anim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.gif");
        {
            let f = std::fs::File::create(&path).unwrap();
            let mut enc = GifEncoder::new(f);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for (i, ms) in [(0u8, 120u32), (1, 0), (2, 40)] {
                let img = RgbaImage::from_pixel(400, 200, Rgba([i * 100, 50, 200 - i * 60, 255]));
                enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms, 1))).unwrap();
            }
        }
        let a = super::load_anim(&path, 100).expect("animated");
        assert_eq!(a.frames.len(), 3);
        let delays: Vec<u32> = a.frames.iter().map(|f| f.1).collect();
        assert_eq!(delays, vec![120, 100, 40], "a 0 ms delay plays as 100 ms like browsers");
        assert_eq!((a.frames[0].0.width(), a.frames[0].0.height()), (100, 50), "scaled to fit px");
        // a still image is not an animation; the cache returns the same frames
        let still = dir.join("s.png");
        RgbaImage::from_pixel(4, 4, Rgba([1, 2, 3, 255])).save(&still).unwrap();
        assert!(super::load_anim(&still, 64).is_none());
        let mut imgs = super::Images::new();
        let x = imgs.animation(path.to_str().unwrap(), 100).unwrap();
        let y = imgs.animation(path.to_str().unwrap(), 100).unwrap();
        assert!(Rc::ptr_eq(&x, &y));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn palette_median_cut() {
        use tiny_skia::{Color, Pixmap};
        // 3/4 red, 1/4 blue, plus a transparent corner that must not count
        let mut pm = Pixmap::new(40, 40).unwrap();
        pm.fill(Color::from_rgba8(220, 20, 30, 255));
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(10, 40, 230, 255);
        pm.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, 40.0, 10.0).unwrap(), &paint, tiny_skia::Transform::identity(), None);
        paint.set_color_rgba8(0, 0, 0, 0);
        paint.blend_mode = tiny_skia::BlendMode::Source;
        pm.fill_rect(tiny_skia::Rect::from_xywh(30.0, 30.0, 10.0, 10.0).unwrap(), &paint, tiny_skia::Transform::identity(), None);
        let p = super::palette(&pm, 4);
        assert_eq!(p[0].0, [220, 20, 30], "{p:?}");
        assert!((p[0].1 - 1100.0 / 1500.0).abs() < 0.01, "{p:?}");
        assert_eq!(p.len(), 2, "two colours, never the same one twice: {p:?}");
        assert!(p.iter().any(|c| c.0 == [10, 40, 230]), "{p:?}");
        assert!(p.len() <= 4 && (p.iter().map(|c| c.1).sum::<f32>() - 1.0).abs() < 1e-4);
        // a flat image gives one colour however many are asked for; a transparent one none
        let flat = Pixmap::new(8, 8).map(|mut m| { m.fill(Color::from_rgba8(1, 2, 3, 255)); m }).unwrap();
        assert_eq!(super::palette(&flat, 8), vec![([1, 2, 3], 1.0)]);
        assert!(super::palette(&Pixmap::new(4, 4).unwrap(), 8).is_empty());
    }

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
