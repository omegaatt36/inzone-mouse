//! The mouse as numbers, in millimetres. x: right, y: up, z: from the nose
//! (0) to the tail (119.8). The curves are our own fit to proportions measured
//! from published photos, scaled to the published 119.8 x 64.2 x 40.8 mm. No
//! Sony images, 3D files or logos are used. Guessed: the curvature between the
//! measured outlines, the materials, and which thumb button is Side 1.

use crate::math::{mix, step, v3, V3};

pub const LENGTH: f32 = 119.8;

/// Half of the outline seen from above, as (z, x). Cubic B-spline.
const PLAN: [(f32, f32); 9] = [
    (0., 0.),
    (0.19, 7.24),
    (1.84, 32.2),
    (32.52, 30.73),
    (57.86, 28.91),
    (84.79, 33.38),
    (112.09, 28.06),
    (120.0, 8.45),
    (119.8, 0.),
];

/// The top edge seen from the side, as (z, y), without the wheel.
const CREST: [(f32, f32); 9] = [
    (0., 11.3),
    (3.29, 15.99),
    (20.93, 24.31),
    (39.61, 35.22),
    (63.59, 42.0),
    (86.86, 38.67),
    (108.29, 27.25),
    (117.52, 14.0),
    (119.8, 6.4),
];

fn spline(c: &[(f32, f32)], t: f32) -> (f32, f32) {
    let spans = c.len() - 3;
    let u = t.clamp(0., 1.) * spans as f32;
    let k = (u as usize).min(spans - 1);
    let knot = |i: isize| (i as f32).clamp(0., spans as f32);
    // de Boor
    let mut d = [c[k], c[k + 1], c[k + 2], c[k + 3]];
    for r in 1..4usize {
        for j in (r..4).rev() {
            let i = k as isize + j as isize - 3;
            let (a, b) = (knot(i), knot(i + 4 - r as isize));
            let w = if b > a { (u - a) / (b - a) } else { 0. };
            d[j] = (mix(d[j - 1].0, d[j].0, w), mix(d[j - 1].1, d[j].1, w));
        }
    }
    d[3]
}

/// A curve sampled once, then read by its first coordinate.
pub struct Table(Vec<(f32, f32)>);

impl Table {
    fn new(c: &[(f32, f32)]) -> Self {
        Table((0..=1200).map(|i| spline(c, i as f32 / 1200.)).collect())
    }
    pub fn at(&self, z: f32) -> f32 {
        let i = self
            .0
            .partition_point(|p| p.0 < z)
            .clamp(1, self.0.len() - 1);
        let (a, b) = (self.0[i - 1], self.0[i]);
        let w = if b.0 > a.0 {
            ((z - a.0) / (b.0 - a.0)).clamp(0., 1.)
        } else {
            0.
        };
        mix(a.1, b.1, w)
    }
}

/// Stations from nose to tail: (z, half width). Denser where it turns.
pub fn stations(n: usize) -> Vec<(f32, f32)> {
    let fine: Vec<_> = (0..=6000)
        .map(|i| spline(&PLAN, i as f32 / 6000.))
        .collect();
    let mut run = vec![0.];
    for p in fine.windows(2) {
        run.push(run.last().unwrap() + (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1));
    }
    let total = *run.last().unwrap();
    (0..=n)
        .map(|i| {
            let want = total * i as f32 / n as f32;
            let k = run.partition_point(|r| *r < want).min(fine.len() - 1);
            (fine[k].0.clamp(0., LENGTH), fine[k].1.max(0.))
        })
        .collect()
}

pub fn crest() -> Table {
    Table::new(&CREST)
}

pub fn plan() -> Table {
    Table::new(&PLAN)
}

/// Height of the widest line around the body.
pub fn waistline(z: f32) -> f32 {
    let mid = mix(10.2, 12.2, step(0., 30., z));
    mix(mid, 6.0, step(60., 119.8, z))
}

/// How boxy a cross-section is: 2 is an ellipse, more has flatter flanks.
pub fn boxiness(z: f32) -> f32 {
    let front = mix(3.4, 3.8, step(0., 25., z));
    mix(front, 2.08, step(36., 80., z))
}

/// Everything above the waistline, `a` from 0 (left) to 1 (right).
pub fn dome(z: f32, half: f32, top: f32, a: f32) -> V3 {
    let (e, p) = (waistline(z).min(top), 2. / boxiness(z));
    let (s, c) = (a * std::f32::consts::PI).sin_cos();
    v3(
        -half * c.signum() * c.abs().powf(p),
        e + (top - e) * s.max(0.).powf(p),
        z,
    )
}

/// The undercut side below the waistline, `b` from 0 (waistline) to 1 (base).
pub fn skirt(z: f32, half: f32, top: f32, side: f32, b: f32) -> V3 {
    let e = waistline(z).min(top);
    let base = v3(side * half * 0.955, 0.6, mix(4.8, 116.4, z / LENGTH));
    let start = v3(side * half, e, z);
    let bend = b * b * (1.6 - 0.6 * b);
    v3(
        mix(start.x, base.x, bend),
        mix(start.y, base.y, b),
        mix(start.z, base.z, bend),
    )
}

pub const WHEEL_CENTER: V3 = v3(0., 18.9, 23.2);
pub const WHEEL_RADIUS: f32 = 10.6;
pub const WHEEL_HALF: f32 = 3.3;
/// Hole in the plate for the wheel: half width, front, back.
pub const SLOT: (f32, f32, f32) = (4.2, 13.2, 33.2);
/// The strip between the two buttons, ahead of the wheel.
pub const BRIDGE_HALF: f32 = 3.7;
pub const PLATE_END: f32 = 56.6;
pub const LED: V3 = v3(0., 20.2, 11.6);
pub const LED_SIZE: (f32, f32) = (2.25, 0.62);

/// The middle of each button, in the mouse's own order, and which way it faces.
pub const ANCHORS: [(V3, V3); 5] = [
    (v3(-15., 24.6, 24.), v3(-0.3, 0.88, -0.35)),
    (v3(15., 24.6, 24.), v3(0.3, 0.88, -0.35)),
    (v3(0., 29.4, 23.2), v3(0., 1., 0.)),
    (v3(-30.9, 23., 66.), v3(-0.95, 0.3, 0.)),
    (v3(-30.6, 21.6, 49.), v3(-0.95, 0.3, 0.)),
];

// Signed functions below: negative inside, positive outside. The renderer
// turns them into millimetres along the surface by dividing by their slope.

/// Outline of the plate that holds both main buttons.
pub fn plate(p: V3) -> f32 {
    let seam = {
        let t = p.z;
        // Height of the seam along the flank, ahead of z = 50.
        10.7 + 0.37 * t + 0.0017 * t * t
    };
    let flank = seam - p.y;
    let (u, w) = ((p.z - 30.).max(0.) / (PLATE_END - 30.), p.x.abs() / 29.);
    let rear = ((u.powf(2.7) + w.powf(2.7)).powf(1. / 2.7) - 1.) * 27.;
    mix(flank, rear, step(38., 54., p.z))
}

/// The line that splits the plate in two, and the strip ahead of the wheel.
pub fn split(p: V3) -> f32 {
    let x = p.x.abs();
    let rear = x.hypot((SLOT.2 - p.z).max(0.));
    let front = (x - BRIDGE_HALF).hypot((p.z - SLOT.2 + 1.).max(0.));
    rear.min(front)
}

pub fn slot(p: V3) -> f32 {
    let (hw, a, b) = SLOT;
    let r = 1.6;
    let (dx, dz) = (
        p.x.abs() - hw + r,
        (p.z - (a + b) / 2.).abs() - (b - a) / 2. + r,
    );
    dx.max(0.).hypot(dz.max(0.)) + dx.max(dz).min(0.) - r
}

pub fn led(p: V3) -> f32 {
    let dx = (p.x.abs() - LED_SIZE.0 + LED_SIZE.1).max(0.);
    dx.hypot(p.z - LED.z) - LED_SIZE.1
}

/// The two thumb buttons together, seen from the left: a bent capsule.
/// Returns (front, rear).
pub fn thumb(p: V3) -> (f32, f32) {
    let arc = |z: f32| 23.6 - 0.0085 * (z - 64.) * (z - 64.);
    let slope = 0.017 * (p.z - 64.);
    let across = (p.y - arc(p.z)) / (1. + slope * slope).sqrt();
    let along = (40.9 - p.z).max(p.z - 73.9).max(0.);
    let whole = along.hypot(across) - 3.1;
    // The cut between them leans with the photo.
    let cut = p.z - 57.1 - 0.2 * (p.y - 23.);
    let gap = 0.75;
    let blend = |a: f32, b: f32| {
        // Rounded corner where the cut meets the outline.
        let r = 1.2;
        let (a, b) = (a + r, b + r);
        a.max(0.).hypot(b.max(0.)) + a.max(b).min(0.) - r
    };
    (blend(whole, cut + gap), blend(whole, gap - cut))
}

/// Line between the shell and the darker base.
pub fn base_line(p: V3) -> f32 {
    p.y - (2.6 + 3.6 * (p.z / LENGTH).clamp(0., 1.).powi(4))
}

pub fn port(p: V3) -> (f32, f32) {
    let (x, y) = (p.x.abs(), p.y - 5.1);
    let (dx, dy) = (x - 7.0 + 1.6, y.abs() - 3.9 + 1.6);
    let house = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - 1.6;
    let hole = (x - 3.0).max(0.).hypot(y) - 1.6;
    (house, hole)
}
