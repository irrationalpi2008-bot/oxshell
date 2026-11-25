//! Output screenshots (wlr-screencopy-v1) for Lua: captured into shm,
//! downscaled, optionally blurred, and stored as an image key for ui:image.

use crate::app::App;
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle, WEnum, protocol::wl_shm};
use smithay_client_toolkit::reexports::protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    self, ZwlrScreencopyFrameV1,
};
use smithay_client_toolkit::reexports::client::protocol::wl_buffer::WlBuffer;
use smithay_client_toolkit::shm::raw::RawPool;
use tiny_skia::Pixmap;

pub struct Capture {
    pub id: u64,
    /// Lua callback id, image key, downscale factor (0..1], blur radius (px after scaling)
    pub cb: u64,
    pub key: String,
    pub scale: f32,
    pub blur: u32,
    pub frame: ZwlrScreencopyFrameV1,
    pub fmt: Option<(wl_shm::Format, u32, u32, u32)>,
    pub y_invert: bool,
    /// wl_output transform: the buffer is in the output's native orientation
    pub transform: smithay_client_toolkit::reexports::client::protocol::wl_output::Transform,
    /// exactly stride × height: niri rejects buffers from larger pools
    pub pool: Option<RawPool>,
    pub buffer: Option<WlBuffer>,
}

pub struct FrameData(pub u64);

impl Dispatch2<ZwlrScreencopyFrameV1, App> for FrameData {
    fn event(&self, app: &mut App, frame: &ZwlrScreencopyFrameV1, ev: zwlr_screencopy_frame_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        use zwlr_screencopy_frame_v1::Event as E;
        match ev {
            E::Buffer { format, width, height, stride } => {
                if std::env::var("OXSHELL_DEBUG_SCREENCOPY").is_ok() {
                    eprintln!("screencopy buffer {format:?} {width}x{height} stride {stride}");
                }
                if let (WEnum::Value(f @ (wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888)), Some(c)) =
                    (format, app.capture(self.0))
                {
                    if c.fmt.is_none() {
                        c.fmt = Some((f, width, height, stride));
                    }
                }
                if smithay_client_toolkit::reexports::client::Proxy::version(frame) < 3 {
                    app.capture_copy(self.0);
                }
            }
            // v3: all buffer types announced; v1/v2 compositors send no
            // buffer_done, so the copy also starts on the first buffer event
            E::BufferDone => app.capture_copy(self.0),
            E::Flags { flags } => {
                if std::env::var("OXSHELL_DEBUG_SCREENCOPY").is_ok() {
                    eprintln!("screencopy flags {flags:?}");
                }
                if let Some(c) = app.capture(self.0) {
                    c.y_invert = flags.into_result().map(|f| f.contains(zwlr_screencopy_frame_v1::Flags::YInvert)).unwrap_or(false);
                }
            }
            E::Ready { .. } => app.capture_done(self.0, true),
            E::Failed => app.capture_done(self.0, false),
            _ => {}
        }
    }
}

/// BGRA/BGRX shm rows → premultiplied RGBA pixmap scaled by `scale`
/// (box-filtered), flipped when `y_invert`.
pub fn to_pixmap(data: &[u8], w: u32, h: u32, stride: u32, opaque: bool, y_invert: bool, scale: f32) -> Option<Pixmap> {
    let scale = scale.clamp(0.01, 1.0);
    // never step past the buffer (small region captures with a small scale)
    let step = ((1.0 / scale).round().max(1.0) as u32).min(w.min(h)).max(1);
    let (ow, oh) = ((w / step).max(1), (h / step).max(1));
    let mut pm = Pixmap::new(ow, oh)?;
    let out = pm.data_mut();
    for oy in 0..oh {
        for ox in 0..ow {
            let mut acc = [0u32; 4];
            for dy in 0..step {
                let sy = (oy * step + dy).min(h - 1);
                let sy = if y_invert { h - 1 - sy } else { sy };
                let row = (sy * stride) as usize;
                for dx in 0..step {
                    let i = row + ((ox * step + dx).min(w - 1) * 4) as usize;
                    let a = if opaque { 255 } else { data[i + 3] as u32 };
                    acc[0] += data[i + 2] as u32;
                    acc[1] += data[i + 1] as u32;
                    acc[2] += data[i] as u32;
                    acc[3] += a;
                }
            }
            let n = step * step;
            let o = ((oy * ow + ox) * 4) as usize;
            // shm ARGB is premultiplied already, like tiny-skia
            out[o] = (acc[0] / n) as u8;
            out[o + 1] = (acc[1] / n) as u8;
            out[o + 2] = (acc[2] / n) as u8;
            out[o + 3] = (acc[3] / n) as u8;
        }
    }
    Some(pm)
}

/// Three box-blur passes (≈ gaussian) of radius `r`, horizontal + vertical.
pub fn blur(pm: &mut Pixmap, r: u32) {
    if r == 0 {
        return;
    }
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let r = (r as usize).min(w.max(h));
    let mut tmp = vec![0u8; w * h * 4];
    for _ in 0..3 {
        box_pass(pm.data(), &mut tmp, w, h, r, true);
        box_pass(&tmp, pm.data_mut(), w, h, r, false);
    }
}

fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| if horizontal { (line * w + i) * 4 } else { (i * w + line) * 4 };
    let win = (2 * r + 1) as u32;
    for line in 0..lines {
        for c in 0..4 {
            // clamp-to-edge running sum
            let at = |i: isize| src[idx(line, i.clamp(0, len as isize - 1) as usize) + c] as u32;
            let mut sum: u32 = (-(r as isize)..=r as isize).map(at).sum();
            for i in 0..len {
                dst[idx(line, i) + c] = (sum / win) as u8;
                sum += at(i as isize + r as isize + 1);
                sum -= at(i as isize - r as isize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convert_and_blur() {
        // 4x2 BGRX: left half red, right half blue
        let mut d = vec![];
        for _y in 0..2 {
            for x in 0..4 {
                d.extend_from_slice(if x < 2 { &[0, 0, 255, 0] } else { &[255, 0, 0, 0] });
            }
        }
        let pm = to_pixmap(&d, 4, 2, 16, true, false, 1.0).unwrap();
        assert_eq!(&pm.data()[0..4], &[255, 0, 0, 255]);
        assert_eq!(&pm.data()[12..16], &[0, 0, 255, 255]);
        let half = to_pixmap(&d, 4, 2, 16, true, false, 0.5).unwrap();
        assert_eq!((half.width(), half.height()), (2, 1));
        assert_eq!(&half.data()[0..4], &[255, 0, 0, 255]);
        let mut b = to_pixmap(&d, 4, 2, 16, true, false, 1.0).unwrap();
        blur(&mut b, 1);
        // edges mix, alpha stays opaque
        let p = &b.data()[4..8];
        assert!(p[0] > 0 && p[2] > 0 && p[3] == 255, "{p:?}");
        // y-invert flips rows
        let mut d2 = d.clone();
        d2[0..16].copy_from_slice(&[0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0]);
        let f = to_pixmap(&d2, 4, 2, 16, true, true, 1.0).unwrap();
        assert_eq!(&f.data()[16..20], &[0, 255, 0, 255]);
        // output transforms: flipped-180 mirrors rows, 90 swaps the size
        use smithay_client_toolkit::reexports::client::protocol::wl_output::Transform as T;
        let up = to_pixmap(&d2, 4, 2, 16, true, false, 1.0).unwrap(); // green row on top
        let fl = apply_transform(up.clone(), T::Flipped180);
        assert_eq!(&fl.data()[16..20], &[0, 255, 0, 255], "green moved to the bottom row");
        let r = apply_transform(up, T::_90);
        assert_eq!((r.width(), r.height()), (2, 4));
        // a 2x2 region at scale 0.25 (step would be 4): no out-of-bounds read
        let tiny = vec![9u8; 2 * 8];
        for inv in [false, true] {
            let p = to_pixmap(&tiny, 2, 2, 8, true, inv, 0.25).unwrap();
            assert_eq!((p.width(), p.height()), (1, 1));
        }
    }
}

/// Apply a wl_output transform so the image matches what the user sees.
pub fn apply_transform(pm: Pixmap, t: smithay_client_toolkit::reexports::client::protocol::wl_output::Transform) -> Pixmap {
    use smithay_client_toolkit::reexports::client::protocol::wl_output::Transform as T;
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    // matrices map buffer coords -> logical coords
    let (m, ow, oh) = match t {
        T::Normal => return pm,
        T::_90 => (tiny_skia::Transform::from_row(0.0, 1.0, -1.0, 0.0, h, 0.0), h, w),
        T::_180 => (tiny_skia::Transform::from_row(-1.0, 0.0, 0.0, -1.0, w, h), w, h),
        T::_270 => (tiny_skia::Transform::from_row(0.0, -1.0, 1.0, 0.0, 0.0, w), h, w),
        T::Flipped => (tiny_skia::Transform::from_row(-1.0, 0.0, 0.0, 1.0, w, 0.0), w, h),
        T::Flipped90 => (tiny_skia::Transform::from_row(0.0, 1.0, 1.0, 0.0, 0.0, 0.0), h, w),
        T::Flipped180 => (tiny_skia::Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, h), w, h),
        T::Flipped270 => (tiny_skia::Transform::from_row(0.0, -1.0, -1.0, 0.0, h, w), h, w),
        _ => return pm,
    };
    let Some(mut out) = Pixmap::new(ow as u32, oh as u32) else { return pm };
    out.draw_pixmap(0, 0, pm.as_ref(), &tiny_skia::PixmapPaint::default(), m, None);
    out
}
