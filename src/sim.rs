//! The snow itself: movement and drawing. No Windows calls here, so it can be unit tested.

use crate::art;
use crate::settings::{Amount, Settings};
use std::f32::consts::{PI, TAU};
use std::ops::Range;

pub const FLAKES: usize = 250;
/// How many of them are to be seen in light snow.
const FEW: usize = 90;
/// Windows that can carry snow at the same time.
const LEDGES: usize = 16;
/// Lumps of loose snow that can fall at the same time.
const LUMPS: usize = 600;
/// Snowballs and snowmen that can exist at the same time.
const BODIES: usize = 16;
/// Visible windows that are looked at, front to back.
pub const SOLIDS: usize = 64;

/// Pixel rectangle, right and bottom exclusive.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Area {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Area {
    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn union(self, o: Area) -> Area {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return self;
        }
        Area { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 as f32 && x < self.x1 as f32 && y >= self.y0 as f32 && y < self.y1 as f32
    }
}

/// 32-bit premultiplied pixels, top row first.
pub struct Surface<'a> {
    pub px: &'a mut [u32],
    pub w: i32,
    pub h: i32,
}

impl Surface<'_> {
    fn clear(&mut self, a: Area) {
        for y in a.y0..a.y1 {
            let row = (y * self.w) as usize;
            self.px[row + a.x0 as usize..row + a.x1 as usize].fill(0);
        }
    }

    /// Anti-aliased icy white disc, bluer towards the edge, so flakes still show on white windows.
    fn disc(&mut self, cx: f32, cy: f32, r: f32, opacity: f32) -> Area {
        let a = Area {
            x0: ((cx - r - 1.0).floor() as i32).clamp(0, self.w),
            y0: ((cy - r - 1.0).floor() as i32).clamp(0, self.h),
            x1: ((cx + r + 1.0).ceil() as i32).clamp(0, self.w),
            y1: ((cy + r + 1.0).ceil() as i32).clamp(0, self.h),
        };
        let (inner, outer) = ((r - 0.5).max(0.0).powi(2), (r + 0.5).powi(2));
        for y in a.y0..a.y1 {
            let dy = y as f32 + 0.5 - cy;
            for x in a.x0..a.x1 {
                let dx = x as f32 + 0.5 - cx;
                let square = dx * dx + dy * dy;
                if square >= outer {
                    continue;
                }
                // The slow square root is only needed at the edge.
                let cover = if square <= inner { 1.0 } else { r + 0.5 - square.sqrt() };
                let alpha = cover * opacity * 255.0;
                let rim = (square / (r * r)).min(1.0);
                let p = &mut self.px[(y * self.w + x) as usize];
                *p = over(*p, alpha, [236.0 - 72.0 * rim, 245.0 - 46.0 * rim, 255.0 - 14.0 * rim]);
            }
        }
        a
    }
}

/// Draws a colour with this alpha (0-255) over a premultiplied pixel.
fn over(dst: u32, alpha: f32, rgb: [f32; 3]) -> u32 {
    let a = alpha as u32;
    let keep = 255 - a;
    let ch = |shift: u32, src: u32| (src + ((dst >> shift) & 255) * keep / 255) << shift;
    let pre = |c: f32| (c as u32) * a / 255;
    ch(24, a) | ch(16, pre(rgb[0])) | ch(8, pre(rgb[1])) | ch(0, pre(rgb[2]))
}

struct Rng(u32);

impl Rng {
    /// Uniform in 0..1 (xorshift).
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
}

/// A visible window of another program, in our pixels.
#[derive(Clone, Copy, Debug)]
pub struct Solid {
    pub id: isize,
    pub area: Area,
    /// An ordinary app window: snow lands on its top edge and balls bounce off it.
    pub ledge: bool,
    /// Stacked in front of the snow itself, such as an open menu.
    pub in_front: bool,
}

impl Solid {
    /// Whether it hides the edges of windows behind it. Menus and the Alt+Tab screen do not count:
    /// they come and go, and Windows draws them over the snow anyway.
    fn hides(&self) -> bool {
        self.ledge || !self.in_front
    }
}

/// Deepest a pile can get, in pixels at 96 DPI.
const MAX_DEPTH: f32 = 40.0;
/// Snow steeper than this (pixels up per pixel across) slides down.
const STEEP: f32 = 0.6;
/// The `id` of the pile on the taskbar, or on the bottom of the screen.
const GROUND: isize = -1;

/// Loose snow lying on a level edge, stored as one height per column of the screen.
struct Pile {
    /// The window it lies on, or `GROUND`. 0 = not in use.
    id: isize,
    /// The edge it lies on: these columns, just above this row.
    x0: i32,
    x1: i32,
    y: i32,
    /// Columns where no other window hides the edge.
    open: Vec<bool>,
    heights: Vec<f32>,
    /// Depth limit per column. It varies, so a full pile looks drifted instead of flat.
    limits: Vec<f32>,
    /// How far from a window's corners the snow gets thinner.
    taper: f32,
    leftwards: bool,
    drawn: Area,
}

impl Pile {
    fn new(width: i32, scale: f32, rng: &mut Rng) -> Self {
        let mut wave = |length: f32| (length * scale, rng.unit() * TAU);
        let waves = [(0.5, wave(210.0)), (0.3, wave(83.0)), (0.2, wave(37.0))];
        let limit = |x: i32| {
            let drift: f32 = waves.iter().map(|(size, (length, phase))| size * (x as f32 / length + phase).sin()).sum();
            MAX_DEPTH * scale * (0.65 + 0.35 * drift)
        };
        Pile {
            id: 0,
            x0: 0,
            x1: width,
            y: 0,
            open: vec![true; width as usize],
            heights: vec![0.0; width as usize],
            limits: (0..width).map(limit).collect(),
            taper: 110.0 * scale,
            leftwards: false,
            drawn: Area::default(),
        }
    }

    fn column(&self, x: f32) -> usize {
        (x as i32).clamp(self.x0, self.x1 - 1) as usize
    }

    fn height(&self, x: f32) -> f32 {
        self.heights[self.column(x)]
    }

    /// Whether the edge is there and in sight at this column.
    fn has(&self, x: f32) -> bool {
        x >= self.x0 as f32 && x < self.x1 as f32 && self.open[x as usize]
    }

    fn limit(&self, i: usize) -> f32 {
        if self.id == GROUND {
            return self.limits[i];
        }
        let end = (i as i32 - self.x0).min(self.x1 - 1 - i as i32);
        let t = ((end + 1) as f32 / self.taper).min(1.0);
        self.limits[i] * t * (2.0 - t)
    }

    /// Spreads a landed flake's or lump's area over the columns around it. Nearly full columns take less.
    fn add(&mut self, x: f32, r: f32) {
        let half = 4.0 * r;
        let peak = PI * r * r / (half * 4.0 / 3.0);
        for i in self.column(x - half)..=self.column(x + half) {
            let d = (i as f32 + 0.5 - x) / half;
            let limit = self.limit(i);
            let room = (limit - self.heights[i]).max(0.0);
            let share = (4.0 * room / limit).min(1.0);
            self.heights[i] += (peak * (1.0 - d * d).max(0.0) * share).min(room);
        }
    }

    /// Steep snow slides, and bumps slowly even out into columns that still have room. Moves snow, never adds or removes it.
    fn settle(&mut self) {
        // Alternate the direction, or snow would run off to one side much faster than the other.
        self.leftwards = !self.leftwards;
        let (first, end) = (self.x0 as usize, self.x1 as usize);
        for k in 1..end - first {
            let i = if self.leftwards { end - k } else { first + k };
            let d = self.heights[i - 1] - self.heights[i];
            if d.abs() < 0.001 {
                continue; // also keeps out the vanishingly small numbers that CPUs handle very slowly
            }
            let lower = if d > 0.0 { i } else { i - 1 };
            let creep = if self.heights[lower] < self.limit(lower) { 0.005 * d } else { 0.0 };
            let moved = creep + 0.4 * (d - d.clamp(-STEEP, STEEP));
            self.heights[i - 1] -= moved;
            self.heights[i] += moved;
        }
    }

    /// Takes away the snow that a ball touches while it moves from one place to another, and returns how much.
    fn scoop(&mut self, from: f32, to: f32, y: f32, r: f32) -> f32 {
        let (left, right) = (from.min(to), from.max(to));
        let mut taken = 0.0;
        for i in self.column(left - r)..=self.column(right + r) {
            let x = i as f32 + 0.5;
            let d = (left - x).max(x - right).max(0.0);
            let under = (self.y as f32 - y - (r * r - d * d).max(0.0).sqrt()).max(0.0);
            if d < r && self.open[i] && self.heights[i] > under {
                taken += self.heights[i] - under;
                self.heights[i] = under;
            }
        }
        taken
    }

    fn draw(&mut self, s: &mut Surface, shades: &[u32]) {
        let columns = self.x0 as usize..self.x1 as usize;
        let tallest = self.heights[columns.clone()].iter().fold(0.0f32, |a, h| a.max(*h));
        let a = Area {
            x0: self.x0,
            y0: (self.y - tallest.ceil() as i32).clamp(0, s.h),
            x1: self.x1,
            y1: self.y.clamp(0, s.h),
        };
        // Column by column, because every column has the same colours from its top down.
        for i in columns.filter(|i| self.open[*i] && self.heights[*i] > 0.0) {
            let rows = self.heights[i].ceil();
            let top = self.y - rows as i32;
            for y in top.max(a.y0)..a.y1 {
                let p = &mut s.px[(y * s.w) as usize + i];
                let shade = shades[((y - top) as usize).min(shades.len() - 1)];
                *p = if y > top {
                    shade
                } else {
                    let cover = self.heights[i] - rows + 1.0;
                    over(*p, cover * 255.0, [16, 8, 0].map(|k| (shade >> k & 255) as f32))
                };
            }
        }
        self.drawn = a;
    }
}

/// The pile on the first edge below something whose underside is at this height.
fn below(piles: &[Pile], x: f32, underside: f32) -> usize {
    let mut best = 0;
    for (k, p) in piles.iter().enumerate().skip(1) {
        if p.id != 0 && underside <= p.y as f32 + 1.0 && p.y < piles[best].y && p.has(x) {
            best = k;
        }
    }
    best
}

#[derive(Clone, Copy, Default)]
struct Flake {
    x: f32,
    y: f32,
    /// 0 = far away (small, slow, faint), 1 = close.
    near: f32,
    phase: f32,
    sway: f32,
    /// 0 to 1, for flakes that fade in partway down the screen and for those light snow leaves out.
    shown: f32,
    drawn: Area,
}

/// A lump of snow that came loose and falls. Radius 0 = not in use.
#[derive(Clone, Copy, Default)]
struct Lump {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    r: f32,
    drawn: Area,
}

/// The size that lets this much snow come loose with half of the free lumps, so the next window has some too.
fn lump_area(total: f32, lumps: &[Lump], scale: f32) -> f32 {
    let free = lumps.iter().filter(|l| l.r == 0.0).count();
    // With too few left, some snow vanishes. That looks better than giant lumps.
    (2.0 * total / free.max(1) as f32).clamp(PI * (3.5 * scale).powi(2), PI * (9.0 * scale).powi(2))
}

fn drop_lump(lumps: &mut [Lump], x: f32, y: f32, area: f32, scale: f32, rng: &mut Rng) {
    if let Some(l) = lumps.iter_mut().find(|l| l.r == 0.0) {
        let (vx, vy) = ((rng.unit() - 0.5) * 120.0 * scale, rng.unit() * 60.0 * scale);
        *l = Lump { x, y, vx, vy, r: (area / PI).sqrt(), drawn: l.drawn };
    }
}

/// Shakes the visible snow off these columns. Snow behind another window is gone without a show.
fn shed(p: &mut Pile, from: i32, to: i32, lumps: &mut [Lump], scale: f32, rng: &mut Rng) {
    let columns = from.max(p.x0) as usize..to.min(p.x1).max(0) as usize;
    let total = columns.clone().filter(|i| p.open[*i]).map(|i| p.heights[i]).sum();
    let size = lump_area(total, lumps, scale);
    let mut area = 0.0;
    for i in columns {
        if p.open[i] {
            area += p.heights[i];
        }
        if area >= size {
            drop_lump(lumps, i as f32, p.y as f32 - p.heights[i] * rng.unit(), area, scale, rng);
            area = 0.0;
        }
        p.heights[i] = 0.0;
    }
}

/// Ball radii in pixels at 96 DPI.
const MIN_BALL: f32 = 7.0;
const MAX_BALL: f32 = 45.0;
/// Pixels at 96 DPI per second, twice.
const GRAVITY: f32 = 1300.0;
const TOP_SPEED: f32 = 1700.0;
const BOUNCE: f32 = 0.3;
/// A resting ball sits this far down in the snow under it.
const SINK: f32 = 0.35;
/// Rolling presses loose snow together to this share of its size.
const PACKED: f32 = 0.5;

/// A snowball (`n` = 1) or a snowman (2 or 3 balls, bottom first). `n` = 0 means not in use.
#[derive(Clone, Copy, Default, Debug)]
struct Body {
    /// Centre of the bottom ball.
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radii: [f32; 3],
    n: usize,
    angle: f32,
    drawn: Area,
}

impl Body {
    /// Centre height and radius of each ball.
    fn balls(&self) -> impl Iterator<Item = (f32, f32)> {
        let (y, radii) = (self.y, self.radii);
        art::lifts(&radii[..self.n]).into_iter().take(self.n).enumerate().map(move |(k, lift)| (y - lift, radii[k]))
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        self.balls().any(|(cy, r)| (x - self.x).powi(2) + (y - cy).powi(2) < r * r)
    }

    fn mass(&self) -> f32 {
        self.radii[..self.n].iter().map(|r| r * r).sum()
    }

    /// The deepest overlap with another body: direction from it to us, depth, our ball, its ball.
    fn touches(&self, o: &Body) -> Option<(f32, f32, f32, usize, usize)> {
        let mut deepest = None;
        let mut depth = 0.0;
        for (i, (y, r)) in self.balls().enumerate() {
            for (j, (oy, or)) in o.balls().enumerate() {
                // Never exactly above each other, so that they always roll apart.
                let (dx, dy) = (if self.x == o.x { 0.1 } else { self.x - o.x }, y - oy);
                let d = (dx * dx + dy * dy).sqrt();
                if r + or - d > depth {
                    depth = r + or - d;
                    deepest = Some((dx / d, dy / d, depth, i, j));
                }
            }
        }
        deepest
    }
}

pub struct Snow {
    /// The first is the ground, the others lie on windows.
    piles: Vec<Pile>,
    solids: Vec<Solid>,
    flakes: [Flake; FLAKES],
    lumps: [Lump; LUMPS],
    bodies: [Body; BODIES],
    pub options: Settings,
    /// Wind and heavy snow come and go gradually: 0 = none, 1 = full.
    gust: f32,
    storm: f32,
    /// The body in the user's hand, and where its centre is relative to the mouse.
    held: Option<(usize, f32, f32)>,
    /// The mouse, in our pixels.
    pub hand: (f32, f32),
    /// Pile colour by depth below the snow's surface.
    shades: Vec<u32>,
    w: f32,
    h: f32,
    scale: f32,
    time: f32,
    rng: Rng,
}

impl Snow {
    pub fn new(seed: u32) -> Self {
        Snow {
            piles: Vec::new(),
            solids: Vec::with_capacity(SOLIDS),
            flakes: [Flake::default(); FLAKES],
            lumps: [Lump::default(); LUMPS],
            bodies: [Body::default(); BODIES],
            options: Settings::parse(""),
            gust: 0.0,
            storm: 0.0,
            held: None,
            hand: (0.0, 0.0),
            shades: Vec::new(),
            w: 0.0,
            h: 0.0,
            scale: 1.0,
            time: 0.0,
            rng: Rng(seed | 1),
        }
    }

    /// Starts a fresh snowfall above a screen of this size. `scale` is 1.0 at 96 DPI. Snowballs and snowmen stay.
    pub fn resize(&mut self, w: i32, h: i32, scale: f32) {
        self.held = None;
        for b in self.bodies.iter_mut().filter(|b| b.n > 0) {
            (b.x, b.y) = (b.x / self.w * w as f32, b.y / self.h * h as f32);
            b.radii = b.radii.map(|r| r / self.scale * scale);
        }
        (self.w, self.h, self.scale) = (w as f32, h as f32, scale);
        self.piles = (0..=LEDGES).map(|_| Pile::new(w, scale, &mut self.rng)).collect();
        (self.piles[0].id, self.piles[0].y) = (GROUND, h);
        let shade = |depth: i32| {
            let d = depth as f32 / scale;
            let (rim, deep) = ((-d / 1.3).exp(), (d / MAX_DEPTH).min(1.0));
            over(0, 255.0, [250.0 - 55.0 * rim - 34.0 * deep, 252.0 - 34.0 * rim - 20.0 * deep, 255.0 - 9.0 * rim - 5.0 * deep])
        };
        self.shades = (0..=(MAX_DEPTH * scale) as i32 + 1).map(shade).collect();
        self.lumps.fill(Lump::default());
        for f in &mut self.flakes {
            let n = self.rng.unit();
            *f = Flake {
                x: self.rng.unit() * self.w,
                y: -self.rng.unit() * self.h,
                near: n * n,
                phase: self.rng.unit() * TAU,
                sway: 0.8 + self.rng.unit() * 1.6,
                shown: 0.0,
                drawn: Area::default(),
            };
        }
    }

    /// Call after the pixel buffer was replaced by an empty one.
    pub fn forget_drawn(&mut self) {
        self.drawn().for_each(|a| *a = Area::default());
    }

    /// Everything on the screen now.
    fn drawn(&mut self) -> impl Iterator<Item = &mut Area> {
        let piles = self.piles.iter_mut().map(|p| &mut p.drawn);
        let bodies = self.bodies.iter_mut().map(|b| &mut b.drawn);
        let lumps = self.lumps.iter_mut().map(|l| &mut l.drawn);
        piles.chain(bodies).chain(lumps).chain(self.flakes.iter_mut().map(|f| &mut f.drawn))
    }

    /// Moves the edge at the bottom: the taskbar's, or the screen's. Its snow rides along.
    pub fn set_ground(&mut self, y: i32, x0: i32, x1: i32) {
        let p = &mut self.piles[0];
        (p.x0, p.x1, p.y) = (x0, x1, y);
    }

    /// Tells the snow where all visible windows are, front to back.
    pub fn set_windows(&mut self, solids: &[Solid]) {
        let w = self.w as i32;
        let held = self.held.map(|h| h.0);
        let mut moved = false;
        for s in solids.iter().take(SOLIDS).filter(|s| s.ledge && s.area.y0 > 0) {
            let Some(old) = self.solids.iter().find(|o| o.id == s.id && o.area != s.area).map(|o| o.area) else { continue };
            moved = true;
            // It may have gone right past the middle of a ball since the last frame. Take that ball along.
            for (_, b) in self.bodies.iter_mut().enumerate().filter(|(i, b)| b.n > 0 && Some(*i) != held) {
                if !s.area.contains(b.x, b.y) || old.contains(b.x, b.y) {
                    continue;
                }
                if b.y < old.y0 as f32 {
                    b.y = s.area.y0 as f32 - b.radii[0];
                } else if b.x < old.x0 as f32 {
                    b.x = s.area.x0 as f32 - b.radii[0];
                } else if b.x >= old.x1 as f32 {
                    b.x = s.area.x1 as f32 + b.radii[0];
                }
            }
        }
        self.solids.clear();
        self.solids.extend(solids.iter().take(SOLIDS).map(|s| {
            let width = s.area.x1.min(w) - s.area.x0.max(0);
            Solid { ledge: s.ledge && s.area.y0 > 0 && width as f32 > 30.0 * self.scale, ..*s }
        }));
        let edge = |s: &Solid| (s.area.x0.max(0), s.area.x1.min(w), s.area.y0);
        for p in self.piles[1..].iter_mut().filter(|p| p.id != 0) {
            let now = self.solids.iter().find(|s| s.id == p.id && s.ledge).map(edge);
            // Resizing one side keeps the snow. Any other move shakes it off.
            let (from, to) = match now {
                Some((x0, x1, y)) if y == p.y && (x0 == p.x0 || x1 == p.x1) => (x0, x1),
                _ => (p.x1, p.x1),
            };
            shed(p, p.x0, from, &mut self.lumps, self.scale, &mut self.rng);
            shed(p, to, p.x1, &mut self.lumps, self.scale, &mut self.rng);
            match now {
                Some(edge) => (p.x0, p.x1, p.y) = edge,
                None => p.id = 0,
            }
        }
        for s in self.solids.iter().filter(|s| s.ledge) {
            if !self.piles.iter().any(|p| p.id == s.id)
                && let Some(p) = self.piles.iter_mut().find(|p| p.id == 0)
            {
                p.id = s.id;
                (p.x0, p.x1, p.y) = edge(s);
            }
        }
        if moved {
            for i in 0..BODIES {
                let mut b = self.bodies[i];
                if b.n > 0 && Some(i) != held {
                    self.hit_windows(&mut b, f32::INFINITY); // all the way out at once
                    self.bodies[i] = b;
                }
            }
        }
        let depth = (MAX_DEPTH * self.scale) as i32;
        for p in self.piles[1..].iter_mut().filter(|p| p.id != 0) {
            p.open[p.x0 as usize..p.x1 as usize].fill(true);
            for s in self.solids.iter().take_while(|s| s.id != p.id).filter(|s| s.hides()) {
                if s.area.y0 < p.y && s.area.y1 > p.y - depth {
                    let (x0, x1) = (s.area.x0.clamp(p.x0, p.x1), s.area.x1.clamp(p.x0, p.x1));
                    p.open[x0 as usize..x1.max(x0) as usize].fill(false);
                }
            }
        }
    }

    fn body_at(&self, x: f32, y: f32) -> Option<usize> {
        self.bodies.iter().rposition(|b| b.contains(x, y))
    }

    fn pile_at(&self, x: f32, y: f32) -> Option<usize> {
        let hit = |p: &Pile| p.id != 0 && p.has(x) && y < p.y as f32 && y >= p.y as f32 - p.height(x);
        // The ground's snow lies in front of windows that reach down there, but their clicks are theirs.
        // The lowest rows stay free too, because the mouse calls up a hidden taskbar there.
        let ground = y < self.h - 3.0 * self.scale && !self.solids.iter().any(|s| s.area.contains(x, y));
        (0..self.piles.len()).rev().find(|k| (*k > 0 || ground) && hit(&self.piles[*k]))
    }

    /// Whether there is snow to grab here that nothing covers.
    pub fn can_grab(&self, x: f32, y: f32) -> bool {
        self.options.snowmen
            && !self.solids.iter().any(|s| s.in_front && s.area.contains(x, y))
            && (self.body_at(x, y).is_some() || self.pile_at(x, y).is_some() && self.bodies.iter().any(|b| b.n == 0))
    }

    /// Takes the ball or snowman here in hand, or starts a new small ball from the pile.
    pub fn press(&mut self, x: f32, y: f32) {
        self.hand = (x, y);
        if let Some(i) = self.body_at(x, y) {
            let b = &mut self.bodies[i];
            (b.vx, b.vy) = (0.0, 0.0);
            self.held = Some((i, b.x - x, b.y - y));
        } else if let Some(k) = self.pile_at(x, y)
            && let Some(i) = self.bodies.iter().position(|b| b.n == 0)
        {
            let r = MIN_BALL * self.scale;
            let (y, drawn) = (y.min(self.piles[k].y as f32 - r), self.bodies[i].drawn);
            self.bodies[i] = Body { x, y, radii: [r, 0.0, 0.0], n: 1, drawn, ..Default::default() };
            self.held = Some((i, 0.0, 0.0));
        }
    }

    pub fn release(&mut self) {
        if let Some((i, ..)) = self.held.take() {
            let b = &mut self.bodies[i];
            if b.n == 1 && b.radii[0] <= MIN_BALL * self.scale {
                b.n = 0; // only a click on the pile, nothing was rolled
            }
        }
    }

    /// Double-click: a ball or snowman falls apart into loose snow.
    pub fn smash(&mut self, x: f32, y: f32) {
        let Some(i) = self.body_at(x, y) else { return self.press(x, y) };
        self.held = None;
        self.crumble(i..i + 1);
    }

    /// Everything the user built falls apart.
    pub fn crumble_all(&mut self) {
        self.held = None;
        self.crumble(0..BODIES);
    }

    /// Only the falling flakes stay.
    pub fn clear(&mut self) {
        self.held = None;
        self.piles.iter_mut().for_each(|p| p.heights.fill(0.0));
        self.lumps.iter_mut().for_each(|l| l.r = 0.0);
        self.bodies.iter_mut().for_each(|b| b.n = 0);
    }

    fn crumble(&mut self, which: Range<usize>) {
        // One size for all of them. Otherwise the first would use up the lumps and the last would just vanish.
        let mass: f32 = self.bodies[which.clone()].iter().map(Body::mass).sum();
        let size = lump_area(mass * PI / PACKED, &self.lumps, self.scale);
        for i in which {
            let b = self.bodies[i];
            self.bodies[i].n = 0;
            for (cy, r) in b.balls() {
                let area = PI * r * r / PACKED;
                let count = (area / size).max(1.0) as i32;
                for _ in 0..count {
                    let (sin, cos) = (self.rng.unit() * TAU).sin_cos();
                    let d = r * 0.8 * self.rng.unit().sqrt();
                    drop_lump(&mut self.lumps, b.x + d * cos, cy + d * sin, area / count as f32, self.scale, &mut self.rng);
                }
            }
        }
    }

    fn radius(&self, f: &Flake) -> f32 {
        (1.3 + 2.7 * f.near) * (1.0 + 0.3 * self.storm) * self.scale
    }

    pub fn step(&mut self, dt: f32) {
        self.step_flakes(dt);
        for p in self.piles.iter_mut().filter(|p| p.id != 0) {
            for _ in 0..4 {
                p.settle();
            }
            if p.id != GROUND {
                // What slides to the very end of a window drops off.
                for i in [p.x0 as usize, p.x1 as usize - 1] {
                    p.heights[i] = p.heights[i].min(p.limit(i));
                }
            }
        }
        for l in self.lumps.iter_mut().filter(|l| l.r > 0.0) {
            let underside = l.y + l.r;
            l.vy = (l.vy + GRAVITY * self.scale * dt).min(TOP_SPEED * self.scale);
            l.x += l.vx * dt;
            l.y += l.vy * dt;
            let k = below(&self.piles, l.x, underside);
            let p = &mut self.piles[k];
            if l.y + l.r >= p.y as f32 - p.height(l.x) {
                p.add(l.x, l.r);
                l.r = 0.0;
            }
        }
        self.move_held(dt);
        // Small steps, so that even a hard throw cannot jump through a window.
        let steps = (dt / 0.004).ceil().max(1.0);
        for _ in 0..steps as i32 {
            for i in 0..BODIES {
                self.step_body(i, dt / steps);
            }
        }
    }

    fn step_flakes(&mut self, dt: f32) {
        // Wrap at a whole number of both wind periods, so the wind never jumps.
        self.time = (self.time + dt) % (37.0 * 91.0);
        let turn = self.time * TAU;
        let wind = 14.0 * (turn / 37.0).sin() + 18.0 * (turn / 91.0).sin();
        self.gust += (f32::from(self.options.wind) - self.gust) * dt;
        self.storm += (f32::from(self.options.amount == Amount::Heavy) - self.storm) * dt;
        for v in [&mut self.gust, &mut self.storm] {
            if *v < 1e-6 {
                *v = 0.0; // would creep towards 0 forever, and such tiny numbers are slow to calculate with
            }
        }
        let count = if self.options.amount == Amount::Light { FEW } else { FLAKES };
        for i in 0..FLAKES {
            let mut f = self.flakes[i];
            let r = self.radius(&f);
            let underside = f.y + r;
            f.phase = (f.phase + f.sway * dt) % TAU;
            f.x += (wind * self.gust * (0.5 + f.near) + 10.0 * f.phase.sin()) * self.scale * dt;
            f.y += (32.0 + 60.0 * f.near) * (1.0 + 0.6 * self.storm) * self.scale * dt;
            f.shown = (f.shown + if i < count { dt } else { -dt }).clamp(0.0, 1.0);
            let k = below(&self.piles, f.x, underside);
            let p = &mut self.piles[k];
            if f.y + r >= p.y as f32 - p.height(f.x) {
                if i < count {
                    p.add(f.x, r);
                }
                f.x = self.rng.unit() * self.w;
                // One in five appears somewhere in the upper part of the screen.
                let midair = self.rng.unit() < 0.2;
                f.y = if midair { self.rng.unit() * self.h * 0.6 } else { -r - 1.0 };
                f.shown = if midair || i >= count { 0.0 } else { 1.0 };
            }
            if f.x < -r {
                f.x = self.w + r;
            } else if f.x > self.w + r {
                f.x = -r;
            }
            self.flakes[i] = f;
        }
    }

    /// The held body follows the mouse, but not through the ground or down through a window's top edge.
    /// A single ball picks up the snow it is dragged through.
    fn move_held(&mut self, dt: f32) {
        let Some((i, dx, dy)) = self.held else { return };
        let mut b = self.bodies[i];
        let (x, y, r) = (b.x, b.y, b.radii[0]);
        b.x = (self.hand.0 + dx).min(self.w - r).max(r);
        let k = below(&self.piles, b.x, y + r);
        let p = &mut self.piles[k];
        b.y = (self.hand.1 + dy).min(p.y as f32 - r);
        let way = (b.x - x).abs() + (b.y - y).abs();
        if b.n == 1 && r <= MIN_BALL * self.scale && way < 4.0 * self.scale {
            return; // perhaps only a click
        }
        if b.n == 1 {
            let max = MAX_BALL * self.scale;
            if way > 0.5 {
                b.radii[0] = (r * r + PACKED * p.scoop(x, b.x, b.y, r) / PI).sqrt().min(max);
                b.y = b.y.min(p.y as f32 - b.radii[0]);
            }
            if b.y + b.radii[0] > p.y as f32 - p.height(b.x) - 1.0 {
                b.angle = (b.angle + (b.x - x) / b.radii[0]) % TAU;
            }
        }
        // Averaged over a few frames, so a throw follows the whole swing.
        let top = TOP_SPEED * self.scale;
        b.vx += 0.5 * (((b.x - x) / dt.max(0.001)).clamp(-top, top) - b.vx);
        b.vy += 0.5 * (((b.y - y) / dt.max(0.001)).clamp(-top, top) - b.vy);
        self.bodies[i] = b;
    }

    fn step_body(&mut self, i: usize, dt: f32) {
        let held = self.held.map(|(i, ..)| i);
        let mut b = self.bodies[i];
        if b.n == 0 || held == Some(i) {
            return;
        }
        let r = b.radii[0];
        let underside = b.y + r;
        b.vy = (b.vy + GRAVITY * self.scale * dt).min(TOP_SPEED * self.scale);
        b.x += b.vx * dt;
        b.y += b.vy * dt;
        if b.x < r || b.x > self.w - r {
            b.x = b.x.min(self.w - r).max(r);
            b.vx *= -BOUNCE;
        }
        let fall = b.vy;
        self.hit_windows(&mut b, dt);

        let p = &self.piles[below(&self.piles, b.x, underside)];
        let edge = p.y as f32 - r;
        let rest = edge - SINK * p.height(b.x);
        if b.y >= rest && fall >= 0.0 {
            b.vy = if fall > 150.0 * self.scale { -BOUNCE * fall } else { 0.0 };
            b.y = (b.y - 30.0 * self.scale * dt).max(rest); // rises slowly as snow gathers under it
            b.vx -= b.vx * if b.n == 1 { 1.5 } else { 8.0 } * dt;
            if b.vx.abs() < 4.0 * self.scale {
                b.vx = 0.0;
            }
        }
        b.y = b.y.min(edge);
        if b.n == 1 {
            b.angle = (b.angle + b.vx * dt / r) % TAU;
        }

        for j in 0..BODIES {
            let o = &mut self.bodies[j];
            if j == i || o.n == 0 || held == Some(j) {
                continue;
            }
            let Some((nx, ny, depth, mine, theirs)) = b.touches(o) else { continue };
            let from_above = mine == 0 && theirs == o.n - 1 && ny < -0.5 && b.vy >= o.vy;
            if from_above && b.n + o.n <= 3 && b.radii[0] <= o.radii[theirs] {
                o.radii[o.n..o.n + b.n].copy_from_slice(&b.radii[..b.n]);
                o.n += b.n;
                b.n = 0;
                break;
            }
            // Bodies that were let go inside each other move apart smoothly.
            let depth = depth.min(2.0 * self.scale);
            let share = o.mass() / (b.mass() + o.mass());
            b.x += nx * depth * share;
            o.x -= nx * depth * (1.0 - share);
            // Only ever push up. Pushing the lower one down could press it through a window's edge.
            b.y += (ny * depth * share).min(0.0);
            o.y -= (ny * depth * (1.0 - share)).max(0.0);
            let speed = (b.vx - o.vx) * nx + (b.vy - o.vy) * ny;
            if speed < 0.0 {
                let push = -(1.0 + BOUNCE) * speed;
                (b.vx, b.vy) = (b.vx + push * share * nx, b.vy + push * share * ny);
                (o.vx, o.vy) = (o.vx - push * (1.0 - share) * nx, o.vy - push * (1.0 - share) * ny);
            }
        }
        self.bodies[i] = b;
    }

    /// Bounces the bottom ball off the visible sides and corners of app windows.
    fn hit_windows(&self, b: &mut Body, dt: f32) {
        let r = b.radii[0];
        for (k, s) in self.solids.iter().enumerate().filter(|(_, s)| s.ledge) {
            let x = b.x.max(s.area.x0 as f32).min(s.area.x1 as f32);
            let y = b.y.max(s.area.y0 as f32).min(s.area.y1 as f32);
            let d = ((b.x - x).powi(2) + (b.y - y).powi(2)).sqrt();
            // A ball whose centre is inside is in front of the window.
            if d >= r || d < 0.01 || self.solids[..k].iter().any(|s| s.hides() && s.area.contains(x, y)) {
                continue;
            }
            let (nx, ny) = ((b.x - x) / d, (b.y - y) / d);
            let speed = b.vx * nx + b.vy * ny;
            // Undo this step's move into the window. Any other overlap goes away smoothly.
            let out = (r - d).min((300.0 * self.scale - speed.min(0.0)) * dt);
            (b.x, b.y) = (b.x + nx * out, b.y + ny * out);
            if speed < 0.0 {
                b.vx -= (1.0 + BOUNCE) * speed * nx;
                b.vy -= (1.0 + BOUNCE) * speed * ny;
            }
        }
    }

    /// Erases the previous frame, draws this one and returns everything that changed.
    pub fn draw(&mut self, s: &mut Surface) -> Area {
        let mut dirty = Area::default();
        for a in self.drawn() {
            s.clear(*a);
            dirty = dirty.union(*a);
            *a = Area::default();
        }
        for p in self.piles.iter_mut().filter(|p| p.id != 0) {
            p.draw(s, &self.shades);
        }
        for b in self.bodies.iter_mut().filter(|b| b.n > 0) {
            b.drawn = art::body(s, b.x, b.y, &b.radii[..b.n], b.angle, self.scale);
        }
        for l in self.lumps.iter_mut().filter(|l| l.r > 0.0) {
            l.drawn = s.disc(l.x, l.y, l.r, 1.0);
        }
        for i in 0..FLAKES {
            let f = self.flakes[i];
            if f.shown == 0.0 {
                continue;
            }
            self.flakes[i].drawn = s.disc(f.x, f.y, self.radius(&f), (0.55 + 0.4 * f.near) * f.shown);
        }
        self.drawn().fold(dirty, |d, a| d.union(*a))
    }
}

/// Tray icon: a white snowflake on a blue disc.
pub fn draw_icon(px: &mut [u32], size: i32) {
    let c = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let d = (dx * dx + dy * dy).sqrt();
            let p = &mut px[(y * size + x) as usize];
            let disc = over(0, 255.0, [47.0, 125.0, 209.0]);
            let mut line = f32::MAX;
            for k in 0..3 {
                let (sin, cos) = (k as f32 * std::f32::consts::FRAC_PI_3).sin_cos();
                let along = (dx * sin + dy * cos).abs();
                let side = (dx * cos - dy * sin).abs();
                line = line.min(side.max(along - c * 0.72));
                // Two short branches near each tip.
                let branch = ((along - c * 0.42) - side).abs() * 0.707;
                if side < c * 0.24 {
                    line = line.min(branch);
                }
            }
            let ink = (c * 0.075 + 0.5 - line).clamp(0.0, 1.0);
            let edge = ((c - d).clamp(0.0, 1.0) * 255.0) as u32;
            // Icons use straight alpha, unlike the snow window.
            *p = (over(disc, ink * 255.0, [255.0; 3]) & 0xFF_FFFF) | edge << 24;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 31.0;

    fn window(id: isize, x0: i32, y0: i32, x1: i32, y1: i32) -> Solid {
        Solid { id, area: Area { x0, y0, x1, y1 }, ledge: true, in_front: false }
    }

    fn total(p: &Pile) -> f32 {
        p.heights.iter().sum()
    }

    fn all_snow(s: &Snow) -> f32 {
        let lumps: f32 = s.lumps.iter().map(|l| PI * l.r * l.r).sum();
        lumps + s.piles.iter().map(total).sum::<f32>() + s.bodies.iter().map(|b| PI * b.mass() / PACKED).sum::<f32>()
    }

    /// A screen without falling flakes and with 30 px of snow on the ground.
    fn quiet(scale: f32) -> Snow {
        let mut s = Snow::new(11);
        s.resize(1600, 900, scale);
        s.set_ground(860, 0, 1600);
        s.piles[0].heights.fill(30.0);
        s.flakes.fill(Flake { y: -1e9, ..Default::default() });
        s
    }

    fn run(s: &mut Snow, seconds: f32) {
        for _ in 0..(seconds / DT) as i32 {
            s.step(DT);
        }
    }

    fn drag(s: &mut Snow, to: (f32, f32), frames: i32) {
        let from = s.hand;
        for k in 1..=frames {
            let t = k as f32 / frames as f32;
            s.hand = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            s.step(DT);
        }
    }

    fn put(s: &mut Snow, i: usize, x: f32, y: f32, radii: &[f32]) {
        s.bodies[i] = Body { x, y, n: radii.len(), drawn: s.bodies[i].drawn, ..Default::default() };
        s.bodies[i].radii[..radii.len()].copy_from_slice(radii);
    }

    #[test]
    fn everything_stays_in_bounds_and_erases_cleanly() {
        let (w, h) = (1200, 800);
        let mut px = vec![0u32; (w * h) as usize];
        let mut snow = Snow::new(7);
        snow.resize(w, h, 1.0);
        snow.time = 37.0 * 91.0 - 300.0; // so the run includes the point where the wind repeats
        let mut seen = 0;
        for frame in 0..18_000 {
            snow.step(1.0 / 30.0);
            if frame % 301 != 0 {
                continue;
            }
            // The taskbar slides up and down under the snow, windows come and go, and balls fly around.
            snow.set_ground(if frame % 2 == 0 { h - 48 } else { h }, 0, w);
            let left = frame % 900 - 200;
            snow.set_windows(&[window(5, left, 300, left + 500, 600), window(6, 700, 5, 1300, 900)][..(frame % 3) as usize]);
            put(&mut snow, (frame % 7) as usize, 30.0, 40.0, &[40.0, 25.0, 15.0][..1 + (frame % 3) as usize]);
            snow.bodies[(frame % 7) as usize].vx = 1500.0;
            let old = snow.drawn().fold(Area::default(), |a, b| a.union(*b));
            let d = snow.draw(&mut Surface { px: &mut px, w, h });
            assert!(old.is_empty() || d.union(old) == d, "erased snow missing from the dirty area");
            assert!(d.is_empty() || (d.x0 >= 0 && d.y0 >= 0 && d.x1 <= w && d.y1 <= h), "{d:?}");
            for (i, p) in px.iter().enumerate().filter(|(_, p)| **p != 0) {
                let (x, y) = (i as i32 % w, i as i32 / w);
                assert!(x >= d.x0 && x < d.x1 && y >= d.y0 && y < d.y1, "pixel outside dirty area");
                let a = p >> 24;
                assert!((p >> 16 & 255) <= a && (p >> 8 & 255) <= a && (p & 255) <= a, "not premultiplied");
                seen += 1;
            }
        }
        assert!(seen > 0);
        let mut s = Surface { px: &mut px, w, h };
        snow.drawn().for_each(|a| s.clear(*a));
        assert!(px.iter().all(|p| *p == 0), "something left pixels behind");
    }

    #[test]
    fn snow_piles_up_slides_and_never_covers_the_taskbar() {
        let (w, h, bar) = (1200, 800, 752);
        let mut px = vec![0u32; (w * h) as usize];
        let mut snow = Snow::new(3);
        snow.resize(w, h, 2.0);
        snow.set_ground(bar, 0, w);
        let mut after_a_minute = 0.0;
        for frame in 0..30 * 600 {
            snow.step(1.0 / 30.0);
            if frame == 30 * 60 {
                after_a_minute = total(&snow.piles[0]) / w as f32;
            }
            if frame % 301 == 0 {
                snow.draw(&mut Surface { px: &mut px, w, h });
                assert!(px[(bar * w) as usize..].iter().all(|p| *p == 0), "snow drawn over the taskbar");
            }
        }
        let average = total(&snow.piles[0]) / w as f32;
        assert!(after_a_minute > 2.0 && average > after_a_minute, "{after_a_minute} then {average}");
        assert!(snow.piles[0].heights.iter().all(|h| (0.0..=MAX_DEPTH * 2.0).contains(h)));

        // A taskbar on the left edge stays clear too.
        px.fill(0);
        snow.set_ground(h, 100, w);
        snow.piles[0].draw(&mut Surface { px: &mut px, w, h }, &snow.shades);
        assert!(px.iter().any(|p| *p != 0) && px.chunks(w as usize).all(|row| row[..100].iter().all(|p| *p == 0)));

        // A full pile keeps its drifted shape. Without the limit check it would level out.
        let mut full = Pile::new(240, 2.0, &mut Rng(5));
        full.id = GROUND;
        full.heights.copy_from_slice(&full.limits);
        for _ in 0..200_000 {
            full.settle();
        }
        assert!(full.heights.iter().zip(&full.limits).all(|(h, l)| (h - l).abs() < 0.5), "drifts went flat");

        // A sudden cliff slides down without losing snow.
        snow.set_ground(bar, 0, w);
        let p = &mut snow.piles[0];
        p.heights.fill(0.0);
        p.heights[500..560].fill(70.0);
        let before = total(p);
        for _ in 0..4 * 30 * 5 {
            p.settle(); // five seconds
        }
        let (left, right) = p.heights.split_at(530);
        let lean = left.iter().sum::<f32>() / right.iter().sum::<f32>();
        assert!((0.95..1.05).contains(&lean), "slid to one side: {lean}");
        assert!((total(p) - before).abs() < before * 0.001, "snow appeared or vanished");
        assert!(p.heights.windows(2).all(|p| (p[0] - p[1]).abs() < STEEP * 2.0), "still too steep");
    }

    #[test]
    fn windows_catch_snow_only_where_their_edge_is_in_sight() {
        let mut s = Snow::new(5);
        s.resize(1600, 900, 1.0);
        // From the front: a small window, a wide one behind it, and one that is maximised.
        let front = window(1, 300, 100, 600, 500);
        let wide = window(2, 200, 300, 1200, 700);
        let max = Solid { ledge: false, ..window(3, 0, 0, 1600, 900) };
        let hidden = window(4, 1300, 200, 1500, 400);
        s.set_windows(&[front, wide, max, hidden]);
        run(&mut s, 120.0);
        let on = |id: isize| s.piles.iter().find(|p| p.id == id);
        let (a, b) = (on(1).unwrap(), on(2).unwrap());
        assert!(a.heights[350..550].iter().all(|h| *h > 0.5), "no snow on the front window");
        assert!(b.heights[350..550].iter().all(|h| *h == 0.0), "snow under another window");
        assert!(b.heights[700..1100].iter().all(|h| *h > 0.5), "no snow on the wide window");
        assert!(on(3).is_none() && total(on(4).unwrap()) == 0.0, "snow on a maximised or hidden window");
        assert!(total(&s.piles[0]) > 0.0, "nothing reached the ground");
        assert!(a.heights[300] <= a.limit(300) && a.heights[599] <= a.limit(599), "snow hangs over the corner");

        // The maximised window comes to the front: snow stays, but hidden. Then back again.
        s.set_windows(&[max, front, wide]);
        assert!(!s.can_grab(450.0, 99.0) && !s.can_grab(450.0, 899.0));
        s.set_windows(&[front, wide, max]);
        assert!(s.can_grab(450.0, 99.6) && s.piles.iter().any(|p| p.id == 1 && total(p) > 100.0));
        // A menu or the Alt+Tab screen gets the clicks, but nothing falls off the window behind it.
        put(&mut s, 0, 450.0, 80.0, &[14.0, 8.0]);
        run(&mut s, 1.0);
        let snow = total(s.piles.iter().find(|p| p.id == 1).unwrap());
        for cover in [window(9, 400, 50, 500, 450), window(9, 0, 0, 1600, 900)] {
            s.set_windows(&[Solid { ledge: false, in_front: true, ..cover }, front, wide]);
            assert!(!s.can_grab(450.0, 99.6) && !s.can_grab(450.0, 85.0));
            run(&mut s, 1.0);
            let p = s.piles.iter().find(|p| p.id == 1).unwrap();
            assert!(s.bodies[0].y < 100.0 && total(p) >= snow && p.has(450.0), "the cover removed snow or a snowman");
        }
    }

    #[test]
    fn snow_falls_off_moved_and_closed_windows() {
        let mut s = quiet(1.0);
        s.piles[0].heights.fill(0.0);
        let (a, b) = (window(1, 300, 200, 900, 600), window(2, 1000, 300, 1400, 600));
        s.set_windows(&[a, b]);
        let snowy = |s: &mut Snow| s.piles.iter_mut().filter(|p| p.id > 0).for_each(|p| p.heights[p.x0 as usize + 60..p.x1 as usize - 60].fill(20.0));
        snowy(&mut s);
        let before = all_snow(&s);
        // Dragging the right side in: only the snow there falls.
        s.set_windows(&[window(1, 300, 200, 700, 600), b]);
        let left = s.piles.iter().find(|p| p.id == 1).unwrap();
        assert!(left.heights[400] == 20.0 && left.heights[750] == 0.0);
        assert!(s.lumps.iter().any(|l| l.r > 0.0));
        // Moving one window and closing the other: everything falls and ends up below.
        s.set_windows(&[window(1, 340, 240, 740, 640)]);
        assert!(s.piles[1..].iter().all(|p| total(p) == 0.0));
        run(&mut s, 3.0);
        assert!(s.lumps.iter().all(|l| l.r == 0.0), "still falling after 3 seconds");
        assert!(total(&s.piles[0]) > before * 0.35 && (all_snow(&s) - before).abs() < before * 0.15, "{} of {before}", all_snow(&s));
        assert_eq!(s.piles.iter().filter(|p| p.id > 0).count(), 1);
        // Three full windows closed at the same moment: all their snow falls, in lumps of a normal size.
        let mut s = quiet(1.0);
        s.set_windows(&[window(1, 0, 500, 500, 600), window(2, 550, 400, 1050, 600), window(3, 1100, 300, 1600, 600)]);
        snowy(&mut s);
        let before = all_snow(&s);
        s.set_windows(&[]);
        assert!(all_snow(&s) > before * 0.97 && s.lumps.iter().all(|l| l.r < 10.0), "{} of {before}", all_snow(&s));
    }

    #[test]
    fn a_ball_rolled_along_a_pile_grows_and_clears_it() {
        for scale in [1.0, 2.0] {
            let mut s = quiet(scale);
            s.press(400.0, 840.0);
            let before = all_snow(&s);
            assert!(s.held.is_some());
            drag(&mut s, (520.0, 840.0), 20);
            let b = s.bodies[0];
            assert!(b.radii[0] > MIN_BALL * scale * 1.5 && b.angle != 0.0, "did not grow or turn: {b:?}");
            assert!(b.y + b.radii[0] <= 860.5, "ball sank into the taskbar");
            assert!(s.piles[0].heights[480] < 12.0, "path not cleared: {}", s.piles[0].heights[480]);
            assert!((all_snow(&s) - before).abs() < before * 0.02, "snow appeared or vanished");
            // Far enough to reach the largest size, clearing all the way, then up into the air.
            s.piles[0].heights[600..].fill(80.0);
            drag(&mut s, (1500.0, 840.0), 60);
            assert!(s.bodies[0].radii[0] == MAX_BALL * scale && s.piles[0].heights[1450] < 12.0, "stopped clearing");
            drag(&mut s, (1500.0, 200.0), 20);
            assert!(s.bodies[0].radii[0] <= MAX_BALL * scale && (s.bodies[0].y - 200.0).abs() < 1.0);
        }
        // A click alone leaves nothing behind.
        let mut s = quiet(1.0);
        s.press(400.0, 840.0);
        drag(&mut s, (402.0, 841.0), 3); // hands are never quite still
        s.release();
        assert!(s.bodies.iter().all(|b| b.n == 0) && s.held.is_none());
    }

    #[test]
    fn smaller_balls_stick_on_top_and_a_double_click_collapses_the_snowman() {
        let mut s = quiet(1.0);
        put(&mut s, 0, 800.0, 800.0, &[40.0]);
        put(&mut s, 1, 300.0, 800.0, &[28.0]);
        put(&mut s, 2, 1200.0, 800.0, &[18.0]);
        put(&mut s, 3, 1400.0, 800.0, &[44.0]);
        run(&mut s, 2.0);
        for (x, n) in [(300.0, 2), (1200.0, 3)] {
            let y = s.bodies.iter().find(|b| b.x == x).unwrap().y;
            s.press(x, y);
            drag(&mut s, (x, 500.0), 10);
            drag(&mut s, (808.0, 500.0), 10); // not quite centred
            drag(&mut s, (808.0, 600.0), 20);
            s.release();
            run(&mut s, 1.5);
            assert_eq!(s.body_at(800.0, s.bodies[0].y).map(|i| s.bodies[i].n), Some(n));
        }
        assert_eq!(s.bodies[0].radii, [40.0, 28.0, 18.0]);
        // A fourth ball, or one that is bigger, does not stick.
        s.press(1400.0, s.bodies[3].y);
        drag(&mut s, (1400.0, 300.0), 10);
        drag(&mut s, (805.0, 500.0), 20);
        s.release();
        run(&mut s, 4.0);
        assert!(s.bodies[0].n == 3 && s.bodies[3].n == 1);
        let (x, head) = (s.bodies[0].x, s.bodies[0].balls().last().unwrap().0);
        put(&mut s, 4, x, head - 40.0, &[10.0]);
        run(&mut s, 3.0);
        assert!(s.bodies[0].n == 3 && s.bodies[4].n == 1, "more than three balls");

        let before = all_snow(&s);
        s.smash(s.bodies[0].x, s.bodies[0].y);
        assert!(s.bodies[0].n == 0 && s.lumps.iter().filter(|l| l.r > 0.0).count() > 20);
        run(&mut s, 3.0);
        let after = all_snow(&s);
        assert!(after <= before * 1.01 && after > before * 0.7, "{after} of {before}"); // full piles take less
    }

    #[test]
    fn thrown_balls_hit_windows_each_other_and_the_edges() {
        for speed in [300.0, 900.0, TOP_SPEED] {
            for r in [MIN_BALL, 20.0, MAX_BALL] {
                let mut s = quiet(1.0);
                s.set_windows(&[window(1, 700, 400, 1100, 700)]);
                put(&mut s, 0, 400.0, 550.0, &[r]);
                (s.bodies[0].vx, s.bodies[0].vy) = (speed, -200.0);
                for _ in 0..200 {
                    s.step(DT);
                    let b = s.bodies[0];
                    let inside = b.x > 700.0 && b.x < 1100.0 && b.y > 400.0 && b.y < 700.0;
                    assert!(!inside, "flew into the window at {speed} with radius {r}");
                    assert!(b.x >= r && b.x <= 1600.0 - r && b.y + r <= 860.5, "left the screen: {b:?}");
                }
                assert!(s.bodies[0].vx.abs() < 100.0, "never comes to rest");
            }
        }
        // Dropped on a window, a ball stays there. When the window closes it falls to the ground.
        let mut s = quiet(1.0);
        s.set_windows(&[window(1, 700, 400, 1100, 700)]);
        put(&mut s, 0, 900.0, 100.0, &[20.0]);
        run(&mut s, 3.0);
        assert!((s.bodies[0].y - 380.0).abs() < 2.0, "{:?}", s.bodies[0]);
        // Rolling there, it comes to rest like on the ground.
        s.bodies[0].vx = 60.0;
        run(&mut s, 4.0);
        assert!(s.bodies[0].vx == 0.0 && s.bodies[0].y < 400.0, "slides along the window: {:?}", s.bodies[0]);
        s.set_windows(&[]);
        run(&mut s, 3.0);
        assert!(s.bodies[0].y > 800.0);
        // A window that is dragged takes along what stands on it or in its way, however fast.
        for (radii, speed) in [(&[8.0f32][..], 300.0f32), (&[8.0], 2500.0), (&[40.0], 900.0), (&[40.0, 28.0, 18.0], 2500.0)] {
            let mut s = quiet(1.0);
            let at = |top: f32| [window(1, 300, top as i32, 1100, top as i32 + 250)];
            s.set_windows(&at(600.0));
            put(&mut s, 0, 700.0, 600.0 - radii[0], radii);
            let mut top = 600.0;
            while top > 200.0 {
                top -= speed * DT;
                s.set_windows(&at(top));
                s.step(DT);
                assert!(s.bodies[0].y + radii[0] < top + 3.0, "{radii:?} at {speed} sank into the window");
            }
            run(&mut s, 1.0);
            assert!((s.bodies[0].y + radii[0] - top.floor()).abs() < 2.0, "{radii:?} at {speed} fell off: {:?}", s.bodies[0]);
            let mut s = quiet(1.0);
            put(&mut s, 0, 700.0, 860.0 - radii[0], radii);
            let mut side = 500.0;
            while side < 1200.0 {
                s.set_windows(&[window(1, side as i32 - 400, 500, side as i32, 855)]);
                s.step(DT);
                side += speed * DT;
            }
            assert!(s.bodies[0].x > 1100.0, "{radii:?} at {speed} not pushed: {:?}", s.bodies[0]);
        }
        // Let go exactly in line with a snowman, a ball does not get stuck in it.
        for y in [700, 730, 760, 790, 820] {
            let mut s = quiet(1.0);
            put(&mut s, 0, 800.0, 815.0, &[45.0, 32.0, 22.0]);
            put(&mut s, 1, 800.0, y as f32, &[40.0]);
            run(&mut s, 3.0);
            assert!(s.bodies[1].touches(&s.bodies[0]).map_or(0.0, |t| t.2) < 3.0, "stuck, let go at {y}");
        }
        // Let go halfway inside a window's side or another ball, it moves out without a jump.
        s.set_windows(&[window(1, 700, 400, 1100, 700)]);
        put(&mut s, 0, 699.0, 550.0, &[40.0]);
        put(&mut s, 1, 300.0, 820.0, &[40.0]);
        put(&mut s, 2, 310.0, 815.0, &[30.0]);
        for _ in 0..60 {
            let before = s.bodies;
            s.step(DT);
            for (a, b) in before.iter().zip(&s.bodies).take(3) {
                assert!((a.x - b.x).abs() < 25.0, "jumped from {a:?} to {b:?}");
            }
        }
        assert!(s.bodies[0].x < 665.0 && s.bodies[1].touches(&s.bodies[2]).map_or(0.0, |t| t.2) < 3.0);
        // A heap of balls ends up without overlaps, inside the screen.
        let mut s = quiet(1.0);
        for i in 0..BODIES {
            put(&mut s, i, 760.0 + 7.0 * i as f32, 700.0 - 60.0 * i as f32, &[20.0 + i as f32]); // bigger ones on top, so none stick
        }
        run(&mut s, 12.0);
        for i in 0..BODIES {
            for j in 0..i {
                let deep = s.bodies[i].touches(&s.bodies[j]).map_or(0.0, |t| t.2);
                assert!(deep < 6.0, "balls {i} and {j} overlap by {deep}");
            }
            assert!(s.bodies[i].y + s.bodies[i].radii[0] <= 860.5 && s.bodies[i].n == 1);
        }
    }

    #[test]
    fn the_menu_choices_change_the_snow() {
        let caught = |amount| {
            let mut s = Snow::new(5);
            s.resize(1600, 900, 1.0);
            s.options.amount = amount;
            run(&mut s, 60.0);
            (total(&s.piles[0]), s.flakes.iter().filter(|f| f.shown > 0.0).count())
        };
        let (light, medium, heavy) = (caught(Amount::Light), caught(Amount::Medium), caught(Amount::Heavy));
        assert!(light.0 * 2.0 < medium.0 && medium.0 * 1.5 < heavy.0, "{light:?} {medium:?} {heavy:?}");
        assert!(light.1 <= FEW && heavy.1 > FLAKES / 2);

        // Without wind, flakes only sway around the same place.
        let mut s = Snow::new(5);
        s.resize(1600, 900, 1.0);
        s.options.wind = false;
        let before = s.flakes;
        run(&mut s, 8.0);
        let far = |a: &Flake, b: &Flake| b.y > a.y && (b.x - a.x).abs() > 30.0;
        assert!(!before.iter().zip(&s.flakes).any(|(a, b)| far(a, b)), "wind while it is off");

        // Snowmen off: they fall apart, and nothing takes the mouse any more.
        let mut s = quiet(1.0);
        s.piles[0].heights.fill(5.0);
        put(&mut s, 0, 400.0, 790.0, &[30.0, 20.0]);
        s.press(400.0, 790.0);
        let before = all_snow(&s);
        s.options.snowmen = false;
        s.crumble_all();
        assert!((all_snow(&s) - before).abs() < before * 0.05, "{} of {before}", all_snow(&s));
        run(&mut s, 3.0);
        assert!(s.bodies.iter().all(|b| b.n == 0) && s.held.is_none() && !s.can_grab(400.0, 850.0));

        // Many at once: the last ones must not just vanish.
        let mut s = quiet(1.0);
        for i in 0..BODIES {
            put(&mut s, i, 90.0 + 95.0 * i as f32, 500.0, &[30.0, 20.0, 14.0]);
        }
        let before = all_snow(&s);
        s.crumble_all();
        assert!((all_snow(&s) - before).abs() < before * 0.05, "{} of {before}", all_snow(&s));

        // Clear: nothing left on the screen, not even in the middle of falling.
        let (w, h) = (1600, 900);
        let mut px = vec![0; w * h];
        put(&mut s, 0, 400.0, 790.0, &[30.0, 20.0]);
        put(&mut s, 1, 900.0, 200.0, &[30.0]);
        s.crumble(1..2);
        s.draw(&mut Surface { px: &mut px, w: w as i32, h: h as i32 });
        assert!(px.iter().any(|p| *p != 0));
        s.clear();
        s.draw(&mut Surface { px: &mut px, w: w as i32, h: h as i32 });
        assert!(all_snow(&s) == 0.0 && px.iter().all(|p| *p == 0), "something is left after clearing");
    }

    #[test]
    fn a_held_ball_rolls_along_a_window_and_stays_after_a_screen_change() {
        let mut s = quiet(1.0);
        s.set_windows(&[window(1, 700, 400, 1100, 700)]);
        s.piles[1].heights[760..1040].fill(20.0);
        s.press(780.0, 390.0);
        drag(&mut s, (1000.0, 440.0), 20); // the mouse dips below the edge, the ball does not
        let b = s.bodies[0];
        assert!((b.y + b.radii[0] - 400.0).abs() < 1.0 && b.radii[0] > 20.0, "{b:?}");
        s.release();
        s.resize(3200, 1800, 2.0);
        run(&mut s, 3.0);
        let (old, b) = (b.radii[0], s.bodies[0]);
        assert!(b.n == 1 && (b.radii[0] - 2.0 * old).abs() < 0.01 && b.y + b.radii[0] <= 1800.5, "{b:?}");
    }
}
