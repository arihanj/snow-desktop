//! Snowballs and snowmen, drawn in code. No Windows calls here.
//! The pixel maths has no casts to integers and hardly any branches, so the compiler can do four pixels at once.

use crate::sim::{Area, Surface};

type Rgb = [f32; 3];

const COAL: Rgb = [44.0, 47.0, 58.0];
const CARROT: Rgb = [243.0, 134.0, 42.0];
const STICK: Rgb = [134.0, 92.0, 62.0];
const WOOL: Rgb = [218.0, 42.0, 52.0];

/// Two bent twigs with fingers: from, to, and the thickness at both ends, for a ball of radius 1.
const ARMS: [[f32; 6]; 8] = [
    [0.80, -0.26, 1.34, -0.55, 0.062, 0.050],
    [1.34, -0.55, 1.80, -1.26, 0.050, 0.024],
    [1.65, -1.02, 1.59, -1.32, 0.034, 0.024],
    [1.55, -0.88, 1.86, -0.95, 0.034, 0.024],
    [-0.80, -0.20, -1.36, -0.40, 0.062, 0.050],
    [-1.36, -0.40, -2.06, -0.26, 0.050, 0.024],
    [-1.78, -0.31, -1.98, -0.05, 0.034, 0.024],
    [-1.64, -0.34, -1.84, -0.56, 0.034, 0.024],
];

/// Dents in a ball of radius 1: distance from the centre, direction, size.
const DENTS: [[f32; 3]; 4] = [[0.62, 0.3, 0.24], [0.38, 1.9, 0.28], [0.72, 3.0, 0.18], [0.60, 4.5, 0.25]];

/// Adding this rounds a small number to a whole one, which is then in the lowest bits.
const ROUND: f32 = 12_582_912.0;

/// Like `over`, but several times faster in a loop.
#[inline(always)]
fn blend(old: u32, cover: f32, rgb: Rgb) -> u32 {
    let a = cover.clamp(0.0, 1.0);
    let ch = |shift: u32, c: f32| {
        let under = (old >> shift & 255) as i32 as f32;
        ((under * (1.0 - a) + c.min(255.0) * a + ROUND).to_bits() & 255) << shift
    };
    ch(24, 255.0) | ch(16, rgb[0]) | ch(8, rgb[1]) | ch(0, rgb[2])
}

/// Snow at (dx, dy) on a ball of radius 1. `above` is the height and radius of the ball resting on it, which shades it.
/// `extra` is added to the shade, which goes from 0 (lit) to 1 (blue).
#[inline(always)]
fn snow(dx: f32, dy: f32, above: (f32, f32), extra: f32) -> Rgb {
    let round = (0.25 * dx + 0.34 * dy + 0.55 * (dx * dx + dy * dy) - 0.12).max(0.0);
    let mut t = round + extra;
    // Rows below the shadow skip its square root.
    if dy < above.0 + above.1 + 0.4 {
        let gap = (dx * dx + (dy - above.0).powi(2)).sqrt() - above.1;
        t += 0.6 * (1.0 - 2.5 * gap).max(0.0).powi(2);
    }
    let t = t.clamp(0.0, 1.0);
    [250.0 - 82.0 * t, 252.0 - 55.0 * t, 255.0 - 17.0 * t]
}

/// Brightness of rows of small V stitches. `x` and `y` are in stitches.
#[inline(always)]
fn knit(x: f32, y: f32) -> f32 {
    let off = |v: f32| (v - (v + ROUND - ROUND)).abs(); // distance to the nearest whole number
    let side = off(x);
    1.12 - 1.36 * off(y + side * 1.3).powi(2) - 0.16 * (1.0 - 4.0 * side).max(0.0)
}

struct Pen<'a, 'b> {
    s: &'a mut Surface<'b>,
    touched: Area,
}

impl Pen<'_, '_> {
    /// Repaints the pixels from (x0, y0) up to (x1, y1). `ink` turns a pixel's centre and old colour into the new one.
    #[inline(always)]
    fn paint(&mut self, [x0, y0, x1, y1]: [f32; 4], ink: impl Fn(f32, f32, u32) -> u32) {
        let (col, line) = (|x: f32| (x as i32).clamp(0, self.s.w), |y: f32| (y as i32).clamp(0, self.s.h));
        let a = Area { x0: col(x0), y0: line(y0), x1: col(x1), y1: line(y1) };
        if a.is_empty() {
            return;
        }
        for y in a.y0..a.y1 {
            let row = (y * self.s.w) as usize;
            for (p, x) in self.s.px[row + a.x0 as usize..row + a.x1 as usize].iter_mut().zip(a.x0..) {
                *p = ink(x as f32 + 0.5, y as f32 + 0.5, *p);
            }
        }
        self.touched = self.touched.union(a);
    }

    /// Round stroke from radius `ra` to `rb`, lit from the upper left. Used for twigs, eyes and the nose.
    fn limb(&mut self, [ax, ay, bx, by, ra, rb]: [f32; 6], rgb: Rgb) {
        let (lx, ly, r) = (bx - ax, by - ay, ra.max(rb) + 1.0);
        let (per_length, inv) = (1.0 / (lx * lx + ly * ly).max(0.001), 1.0 / r);
        self.paint([ax.min(bx) - r, ay.min(by) - r, ax.max(bx) + r + 1.0, ay.max(by) + r + 1.0], |x, y, old| {
            let t = (((x - ax) * lx + (y - ay) * ly) * per_length).clamp(0.0, 1.0);
            let (dx, dy) = (x - ax - t * lx, y - ay - t * ly);
            let light = 1.0 - (0.2 * dx + 0.27 * dy) * inv;
            blend(old, ra + (rb - ra) * t + 0.5 - (dx * dx + dy * dy).sqrt(), rgb.map(|c| c * light))
        });
    }

    fn ball(&mut self, x: f32, y: f32, r: f32, angle: f32, scale: f32, above: (f32, f32), dents: &[[f32; 3]]) {
        let (sin, cos) = angle.sin_cos();
        let (inv, rim_width) = (1.0 / r, 2.0 * scale);
        // Most of a ball is inside this radius, where there is no rim or outline to work out.
        let inner = (0.967 * r - rim_width).max(0.1);
        for row in (y - r - 1.0) as i32..(y + r + 2.0) as i32 {
            let (top, dy) = (row as f32, row as f32 + 0.5 - y);
            let half = |r: f32| (r * r - dy * dy).max(0.0).sqrt();
            let (left, right, end) = (x - half(inner), x + half(inner), half(r + 1.0));
            self.paint([left, top, right, top + 1.0], |px, py, _| {
                blend(0, 1.0, snow((px - x) * inv, (py - y) * inv, above, 0.0))
            });
            for (from, to) in [(x - end, left), (right, x + end + 1.0)] {
                self.paint([from, top, to, top + 1.0], |px, py, old| {
                    let (dx, dy) = ((px - x) * inv, (py - y) * inv);
                    // Slightly lumpy outline that turns with the ball.
                    let (u, v) = (cos * dx + sin * dy, cos * dy - sin * dx);
                    let lump = 0.012 * u * (u * u - 3.0 * v * v) + 0.01 * u * v;
                    let depth = r * (0.985 + lump - (dx * dx + dy * dy).sqrt());
                    let rim = (1.0 - depth / rim_width).clamp(0.0, 1.0);
                    blend(old, depth + 0.5, snow(dx, dy, above, rim * rim * rim))
                });
            }
        }
        for [far, turn, size] in dents {
            let (sin, cos) = (angle + turn).sin_cos();
            let (cx, cy, q) = (x + far * inner * cos, y + far * inner * sin, size * inner);
            self.paint([cx - q, cy - q, cx + q, cy + q], |px, py, _| {
                let (dx, dy) = ((px - cx) / q, (py - cy) / q);
                let soft = (1.0 - dx * dx - dy * dy).max(0.0);
                // The wall nearest the light is in shadow, the opposite wall catches it.
                let wall = 0.8 * soft * soft * (0.15 - 0.6 * dx - 0.8 * dy);
                blend(0, 1.0, snow((px - x) * inv, (py - y) * inv, above, wall))
            });
        }
    }

    fn face(&mut self, x: f32, y: f32, r: f32, scale: f32) {
        let at = |v: [f32; 6]| [x + v[0] * r, y + v[1] * r, x + v[2] * r, y + v[3] * r, v[4] * r, v[5] * r];
        let eye = (0.115 * r).max(1.1 * scale) / r;
        for side in [-0.30, 0.36] {
            self.limb(at([side, -0.27, side, -0.19, eye, eye]), COAL);
            // The glint fades out on a small head, where it would hide the eye.
            let glint = 0.055 - 0.85 / r;
            self.limb(at([side - 0.04, -0.29, side - 0.04, -0.29, glint, glint]), [235.0, 242.0, 255.0]);
        }
        let (cx, cy, bend, w) = (x + 0.05 * r, y + 0.08 * r, 0.34 * r, (0.045 * r).max(0.6 * scale));
        self.paint([cx - bend - 1.0, cy, cx + bend + 2.0, cy + bend + w + 2.0], |px, py, old| {
            let (dx, dy) = ((px - cx).abs(), py - cy);
            // Within 55 degrees of straight down the distance is to the arc, beyond that to its end.
            let arc = ((dx * dx + dy * dy).sqrt() - bend).abs();
            let end = ((dx - 0.819 * bend).powi(2) + (dy - 0.574 * bend).powi(2)).sqrt();
            blend(old, w + 0.5 - if dx * 0.574 < dy * 0.819 { arc } else { end }, COAL)
        });
        self.limb(at([0.06, 0.0, 0.66, 0.12, 0.125, 0.03]), CARROT);
    }

    /// `x`, `y` and `r` are those of the head.
    fn scarf(&mut self, x: f32, y: f32, r: f32, scale: f32) {
        let (inv, stitch) = (1.0 / r, r / (0.17 * r).max(2.4 * scale));
        for k in 0..4 {
            let left = x + (-0.66 + 0.105 * k as f32) * r;
            self.limb([left, y + 1.62 * r, left - 0.03 * r, y + 1.84 * r, 0.045 * r, 0.04 * r], WOOL);
        }
        // The end hangs from the band, so the band is drawn over it.
        self.paint([x - 0.74 * r, y + 0.8 * r, x - 0.14 * r + 1.0, y + 1.68 * r + 2.0], |px, py, old| {
            let v = (py - y) * inv;
            let u = (px - x) * inv + 0.36 + 0.16 * (v - 0.8);
            let light = knit(u * stitch, v * stitch) - 0.5 * u.max(0.0);
            blend(old, 0.5 + r * (0.2 - u.abs()).min(1.68 - v), WOOL.map(|c| c * light))
        });
        self.paint([x - r, y + 0.4 * r, x + r, y + 1.01 * r + 2.0], |px, py, old| {
            let u = (px - x) * inv;
            let v = (py - y) * inv - 0.80 + 0.26 * u * u;
            let light = knit(v * stitch, u * stitch) - 0.7 * v.max(0.0) - 0.2 * u.max(0.0);
            let off = (v * v + (u.abs() - 0.7).max(0.0).powi(2)).sqrt();
            blend(old, 0.5 + r * (0.21 - off), WOOL.map(|c| c * light))
        });
    }
}

/// How far each ball's centre is above the bottom ball's centre. Unused entries are 0.
pub fn lifts(radii: &[f32]) -> [f32; 3] {
    let mut up = [0.0; 3];
    for k in 1..radii.len() {
        up[k] = up[k - 1] + 0.82 * (radii[k - 1] + radii[k]);
    }
    up
}

/// Draws one ball, or a snowman of two or three (bottom first), with the bottom ball's centre at (x, y).
/// `angle` is how far a ball has rolled to the right, in radians. Returns the rectangle that was touched.
pub fn body(s: &mut Surface, x: f32, y: f32, radii: &[f32], angle: f32, scale: f32) -> Area {
    let mut pen = Pen { s, touched: Area::default() };
    let (up, top) = (lifts(radii), radii.len() - 1);
    for (k, r) in radii.iter().map(|r| r.max(1.0)).enumerate() {
        let cy = y - up[k];
        if k + 1 == top {
            for a in ARMS {
                let thick = |t: f32| (t * r).max(0.8 * scale);
                pen.limb([x + a[0] * r, cy + a[1] * r, x + a[2] * r, cy + a[3] * r, thick(a[4]), thick(a[5])], STICK);
            }
        }
        let above = if k < top { ((up[k] - up[k + 1]) / r, radii[k + 1] / r) } else { (0.0, f32::NEG_INFINITY) };
        // Dents would look like blemishes on a face.
        let dents = if k > 0 && k == top { &[][..] } else { &DENTS };
        pen.ball(x, cy, r, angle + 2.1 * k as f32, scale, above, dents);
    }
    if top > 0 {
        let (cy, r) = (y - up[top], radii[top].max(1.0));
        pen.face(x, cy, r, scale);
        if top == 2 {
            pen.scarf(x, cy, r, scale);
        }
    }
    pen.touched
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_the_returned_area_and_premultiplied() {
        let (w, h, before) = (300, 260, 0x8040_2010u32);
        for radii in [&[40.0f32][..], &[40.0, 28.0], &[40.0, 28.0, 20.0], &[0.0, 0.0, 0.0]] {
            for (x, y) in [(150.0, 200.0), (0.0, 130.0), (300.0, 130.0), (150.0, 0.0), (150.0, 260.0), (-900.0, 9e9)] {
                let mut px = vec![before; (w * h) as usize];
                let a = body(&mut Surface { px: &mut px, w, h }, x, y, radii, 1.0, 2.0);
                assert!(a.x0 >= 0 && a.y0 >= 0 && a.x1 <= w && a.y1 <= h, "{a:?}");
                let mut changed = 0;
                for (i, p) in px.iter().enumerate().filter(|(_, p)| **p != before) {
                    let (px, py) = (i as i32 % w, i as i32 / w);
                    assert!(px >= a.x0 && px < a.x1 && py >= a.y0 && py < a.y1, "pixel outside {a:?}");
                    let alpha = p >> 24;
                    assert!((p >> 16 & 255) <= alpha && (p >> 8 & 255) <= alpha && (p & 255) <= alpha, "{p:08x}");
                    changed += 1;
                }
                assert_eq!(changed > 0, x >= 0.0, "{radii:?} at {x}, {y}");
            }
        }
    }
}
