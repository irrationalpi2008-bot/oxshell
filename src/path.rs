//! SVG path data ("M 0 0 L 10 10 A 5 5 0 0 1 20 10 Z") -> tiny-skia paths, plus
//! circular arcs for `ui:arc`. All coordinates are in the caller's units; the
//! caller scales the finished path.

use tiny_skia::{Path, PathBuilder};

struct Cursor<'a> {
    s: &'a [u8],
    i: usize,
}

impl Cursor<'_> {
    fn skip_sep(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    fn at_number(&mut self) -> bool {
        self.skip_sep();
        self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'-' | b'+' | b'.')
    }
    fn number(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.i;
        let s = self.s;
        if self.i < s.len() && (s[self.i] == b'-' || s[self.i] == b'+') {
            self.i += 1;
        }
        let mut dot = false;
        let mut digits = false;
        while self.i < s.len() {
            match s[self.i] {
                b'0'..=b'9' => digits = true,
                b'.' if !dot => dot = true,
                _ => break,
            }
            self.i += 1;
        }
        if digits && self.i < s.len() && (s[self.i] == b'e' || s[self.i] == b'E') {
            let save = self.i;
            self.i += 1;
            if self.i < s.len() && (s[self.i] == b'-' || s[self.i] == b'+') {
                self.i += 1;
            }
            let exp_start = self.i;
            while self.i < s.len() && s[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i == exp_start {
                self.i = save; // "1e" is not an exponent
            }
        }
        if !digits {
            self.i = start;
            return None;
        }
        std::str::from_utf8(&s[start..self.i]).ok()?.parse::<f32>().ok().filter(|v| v.is_finite())
    }
    /// arc flags may be written without separators ("a1 1 0 00 1 1")
    fn flag(&mut self) -> Option<bool> {
        self.skip_sep();
        let c = *self.s.get(self.i)?;
        if c == b'0' || c == b'1' {
            self.i += 1;
            Some(c == b'1')
        } else {
            None
        }
    }
}

/// Parse SVG path data. Unknown commands or malformed numbers end the path
/// at that point (like browsers do); None when nothing drawable was parsed.
pub fn parse(d: &str) -> Option<Path> {
    let mut c = Cursor { s: d.as_bytes(), i: 0 };
    let mut pb = PathBuilder::new();
    let (mut x, mut y) = (0.0f32, 0.0f32); // current point
    let (mut sx, mut sy) = (0.0f32, 0.0f32); // subpath start
    let mut last_ctrl: Option<(char, f32, f32)> = None; // for S / T reflection
    let mut cmd: Option<u8> = None;
    let mut started = false;
    'outer: loop {
        c.skip_sep();
        if c.i >= c.s.len() {
            break;
        }
        let ch = c.s[c.i];
        if ch.is_ascii_alphabetic() {
            cmd = Some(ch);
            c.i += 1;
        } else if cmd.is_none() || !c.at_number() {
            break;
        }
        let k = cmd.unwrap_or(b'M');
        let rel = k.is_ascii_lowercase();
        let (bx, by) = if rel { (x, y) } else { (0.0, 0.0) };
        match k.to_ascii_uppercase() {
            b'M' => {
                let (Some(nx), Some(ny)) = (c.number(), c.number()) else { break };
                x = bx + nx;
                y = by + ny;
                pb.move_to(x, y);
                started = true;
                sx = x;
                sy = y;
                // further pairs are implicit line-tos
                cmd = Some(if rel { b'l' } else { b'L' });
                last_ctrl = None;
            }
            b'L' => {
                let (Some(nx), Some(ny)) = (c.number(), c.number()) else { break };
                if !started {
                    pb.move_to(x, y);
                    started = true;
                }
                x = bx + nx;
                y = by + ny;
                pb.line_to(x, y);
                last_ctrl = None;
            }
            b'H' => {
                let Some(nx) = c.number() else { break };
                if !started {
                    pb.move_to(x, y);
                    started = true;
                }
                x = bx + nx;
                pb.line_to(x, y);
                last_ctrl = None;
            }
            b'V' => {
                let Some(ny) = c.number() else { break };
                if !started {
                    pb.move_to(x, y);
                    started = true;
                }
                y = by + ny;
                pb.line_to(x, y);
                last_ctrl = None;
            }
            b'C' | b'S' => {
                let smooth = k.eq_ignore_ascii_case(&b'S');
                let (x1, y1) = if smooth {
                    match last_ctrl {
                        Some(('c', cx, cy)) => (2.0 * x - cx, 2.0 * y - cy),
                        _ => (x, y),
                    }
                } else {
                    let (Some(a), Some(b)) = (c.number(), c.number()) else { break };
                    (bx + a, by + b)
                };
                let mut v = [0.0f32; 4];
                for n in v.iter_mut() {
                    let Some(t) = c.number() else { break 'outer };
                    *n = t;
                }
                if !started {
                    pb.move_to(x, y);
                    started = true;
                }
                let (x2, y2, ex, ey) = (bx + v[0], by + v[1], bx + v[2], by + v[3]);
                pb.cubic_to(x1, y1, x2, y2, ex, ey);
                last_ctrl = Some(('c', x2, y2));
                x = ex;
                y = ey;
            }
            b'Q' | b'T' => {
                let smooth = k.eq_ignore_ascii_case(&b'T');
                let (x1, y1) = if smooth {
                    match last_ctrl {
                        Some(('q', cx, cy)) => (2.0 * x - cx, 2.0 * y - cy),
                        _ => (x, y),
                    }
                } else {
                    let (Some(a), Some(b)) = (c.number(), c.number()) else { break };
                    (bx + a, by + b)
                };
                let (Some(ex), Some(ey)) = (c.number(), c.number()) else { break };
                if !started {
                    pb.move_to(x, y);
                    started = true;
                }
                let (ex, ey) = (bx + ex, by + ey);
                pb.quad_to(x1, y1, ex, ey);
                last_ctrl = Some(('q', x1, y1));
                x = ex;
                y = ey;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot)) = (c.number(), c.number(), c.number()) else { break };
                let (Some(large), Some(sweep)) = (c.flag(), c.flag()) else { break };
                let (Some(ex), Some(ey)) = (c.number(), c.number()) else { break };
                if !started {
                    pb.move_to(x, y);
                    started = true;
                }
                let (ex, ey) = (bx + ex, by + ey);
                svg_arc(&mut pb, x, y, rx, ry, rot, large, sweep, ex, ey);
                x = ex;
                y = ey;
                last_ctrl = None;
            }
            b'Z' => {
                if started {
                    pb.close();
                }
                x = sx;
                y = sy;
                last_ctrl = None;
                started = false;
                // a number after Z starts nothing: SVG requires a command
                cmd = None;
            }
            _ => break,
        }
    }
    pb.finish()
}

/// Endpoint-parameterised elliptical arc (SVG `A`) as cubic Béziers.
#[allow(clippy::too_many_arguments)]
fn svg_arc(pb: &mut PathBuilder, x1: f32, y1: f32, rx: f32, ry: f32, rot_deg: f32, large: bool, sweep: bool, x2: f32, y2: f32) {
    if (x1 - x2).abs() < 1e-6 && (y1 - y2).abs() < 1e-6 {
        return;
    }
    let (mut rx, mut ry) = (rx.abs() as f64, ry.abs() as f64);
    if rx < 1e-9 || ry < 1e-9 {
        pb.line_to(x2, y2);
        return;
    }
    let phi = (rot_deg as f64).to_radians();
    let (cp, sp) = (phi.cos(), phi.sin());
    let (x1d, y1d, x2d, y2d) = (x1 as f64, y1 as f64, x2 as f64, y2 as f64);
    let dx = (x1d - x2d) / 2.0;
    let dy = (y1d - y2d) / 2.0;
    let x1p = cp * dx + sp * dy;
    let y1p = -sp * dx + cp * dy;
    // scale radii up when they can't reach
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let k = lam.sqrt();
        rx *= k;
        ry *= k;
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut co = if den > 0.0 { (num / den).max(0.0).sqrt() } else { 0.0 };
    if large == sweep {
        co = -co;
    }
    let cxp = co * rx * y1p / ry;
    let cyp = -co * ry * x1p / rx;
    let cx = cp * cxp - sp * cyp + (x1d + x2d) / 2.0;
    let cy = sp * cxp + cp * cyp + (y1d + y2d) / 2.0;
    let ang = |ux: f64, uy: f64, vx: f64, vy: f64| -> f64 {
        (ux * vy - uy * vx).atan2(ux * vx + uy * vy)
    };
    let t1 = ang(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dt = ang((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    let tau = std::f64::consts::TAU;
    if !sweep && dt > 0.0 {
        dt -= tau;
    } else if sweep && dt < 0.0 {
        dt += tau;
    }
    ellipse_arc(pb, cx, cy, rx, ry, phi, t1, dt);
}

/// Arc of an ellipse (centre, radii, rotation phi) from angle t1 over dt
/// radians, appended as ≤ 90° cubic segments. Assumes the current point is
/// already at the start.
#[allow(clippy::too_many_arguments)]
fn ellipse_arc(pb: &mut PathBuilder, cx: f64, cy: f64, rx: f64, ry: f64, phi: f64, t1: f64, dt: f64) {
    let n = ((dt.abs() / std::f64::consts::FRAC_PI_2).ceil() as usize).clamp(1, 64);
    let seg = dt / n as f64;
    let k = 4.0 / 3.0 * (seg / 4.0).tan();
    let (cp, sp) = (phi.cos(), phi.sin());
    let pt = |t: f64| -> (f64, f64) {
        let (x, y) = (rx * t.cos(), ry * t.sin());
        (cx + cp * x - sp * y, cy + sp * x + cp * y)
    };
    let der = |t: f64| -> (f64, f64) {
        let (x, y) = (-rx * t.sin(), ry * t.cos());
        (cp * x - sp * y, sp * x + cp * y)
    };
    let mut t = t1;
    for _ in 0..n {
        let t2 = t + seg;
        let (p0, d0) = (pt(t), der(t));
        let (p3, d3) = (pt(t2), der(t2));
        pb.cubic_to(
            (p0.0 + k * d0.0) as f32,
            (p0.1 + k * d0.1) as f32,
            (p3.0 - k * d3.0) as f32,
            (p3.1 - k * d3.1) as f32,
            p3.0 as f32,
            p3.1 as f32,
        );
        t = t2;
    }
}

/// Circular arc centred at (cx, cy), angles in degrees: 0 = 3 o'clock, positive
/// = clockwise (screen y grows down), so -90 is 12 o'clock. `pie` closes it
/// through the centre (a wedge to fill). Sweeps beyond 360° are clamped.
pub fn arc(cx: f32, cy: f32, r: f32, from_deg: f32, to_deg: f32, pie: bool) -> Option<Path> {
    if r.is_nan() || r <= 0.0 || !from_deg.is_finite() || !to_deg.is_finite() {
        return None;
    }
    let a0 = (from_deg as f64).to_radians();
    let da = ((to_deg - from_deg) as f64).to_radians().clamp(-std::f64::consts::TAU, std::f64::consts::TAU);
    if da.abs() < 1e-9 {
        return None;
    }
    let (cx, cy, r) = (cx as f64, cy as f64, r as f64);
    let mut pb = PathBuilder::new();
    if pie {
        pb.move_to(cx as f32, cy as f32);
        pb.line_to((cx + r * a0.cos()) as f32, (cy + r * a0.sin()) as f32);
    } else {
        pb.move_to((cx + r * a0.cos()) as f32, (cy + r * a0.sin()) as f32);
    }
    ellipse_arc(&mut pb, cx, cy, r, r, 0.0, a0, da);
    if pie || da.abs() >= std::f64::consts::TAU - 1e-9 {
        pb.close();
    }
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(p: &Path) -> [f32; 4] {
        let r = p.bounds();
        [r.left(), r.top(), r.right(), r.bottom()]
    }
    fn near(a: [f32; 4], e: [f32; 4]) -> bool {
        a.iter().zip(e).all(|(x, y)| (x - y).abs() < 0.05)
    }

    #[test]
    fn commands_absolute_and_relative() {
        assert!(near(b(&parse("M0 0 L10 0 L10 10 Z").unwrap()), [0.0, 0.0, 10.0, 10.0]));
        assert!(near(b(&parse("m5,5 l10,0 0,10 h-10 z").unwrap()), [5.0, 5.0, 15.0, 15.0]));
        assert!(near(b(&parse("M0 0H20V-4").unwrap()), [0.0, -4.0, 20.0, 0.0]));
        // implicit line-tos after M, compact numbers and exponents
        assert!(near(b(&parse("M0-1 2.5.5 1e1,0").unwrap()), [0.0, -1.0, 10.0, 0.5]));
        // quadratic + smooth (tiny-skia bounds include control points: the reflected one is at 30,-10)
        let q = parse("M0 0 Q10 10 20 0 T40 0").unwrap();
        assert!(near(b(&q), [0.0, -10.0, 40.0, 10.0]), "{:?}", b(&q));
        let c = parse("M0 0 C0 10 10 10 10 0 S20 -10 20 0").unwrap();
        assert!(near(b(&c), [0.0, -10.0, 20.0, 10.0]), "{:?}", b(&c));
        // S after a non-curve uses the current point as its first control point
        let s2 = parse("M0 0 L5 0 S10 5 15 0").unwrap();
        assert!(near(b(&s2), [0.0, 0.0, 15.0, 5.0]), "{:?}", b(&s2));
    }

    #[test]
    fn arcs() {
        // half circle of radius 10 from (0,0) to (20,0), sweep=1 goes below (y down)
        let a = parse("M0 0 A10 10 0 0 1 20 0").unwrap();
        assert!(near(b(&a), [0.0, -10.0, 20.0, 0.0]) || near(b(&a), [0.0, 0.0, 20.0, 10.0]), "{:?}", b(&a));
        let a2 = parse("M0 0 A10 10 0 0 0 20 0").unwrap();
        assert!(b(&a)[1] != b(&a2)[1], "sweep flag flips the side");
        // compact flags, too-small radii are scaled up to reach
        let c = parse("M0 0a1 1 0 00 20 0").unwrap();
        assert!((b(&c)[2] - 20.0).abs() < 0.05 && (b(&c)[3] - b(&c)[1] - 10.0).abs() < 0.1, "{:?}", b(&c));
        // zero radius = straight line
        assert!(near(b(&parse("M0 0 A0 5 0 0 1 10 10").unwrap()), [0.0, 0.0, 10.0, 10.0]));
        // ui:arc: a quarter from 3 o'clock clockwise to 6 o'clock
        let q = arc(0.0, 0.0, 10.0, 0.0, 90.0, false).unwrap();
        assert!(near(b(&q), [0.0, 0.0, 10.0, 10.0]), "{:?}", b(&q));
        let full = arc(0.0, 0.0, 10.0, -90.0, 270.0, false).unwrap();
        assert!(near(b(&full), [-10.0, -10.0, 10.0, 10.0]));
        let pie = arc(0.0, 0.0, 10.0, 180.0, 270.0, true).unwrap();
        assert!(near(b(&pie), [-10.0, -10.0, 0.0, 0.0]), "{:?}", b(&pie));
        assert!(arc(0.0, 0.0, 10.0, 5.0, 5.0, false).is_none());
        assert!(arc(0.0, 0.0, 0.0, 0.0, 90.0, false).is_none());
        assert!(arc(0.0, 0.0, 10.0, 0.0, f32::NAN, false).is_none());
        assert!(arc(0.0, 0.0, 10.0, 0.0, 1e9, false).is_some(), "huge sweeps are clamped");
    }

    #[test]
    fn garbage_never_panics() {
        for d in ["", "Z", "M", "M 1", "L 5 5", "X 1 2", "M0 0 A", "M0 0 A 1 1 0 2 1 3 3", "M0 0 L1 1 e", "M--1 2", "M 1e 2 3 4", "M0 0 C1 2", "M nan 1", "M0 0 z 5 5", "\u{0} M 0 0"] {
            let _ = parse(d);
        }
        assert!(parse("L 5 5").is_some(), "a line from the origin");
        assert!(parse("M0 0 L1 1 X 9 9").is_some(), "stops at the bad command");
        assert!(parse("M 1").is_none());
    }
}
