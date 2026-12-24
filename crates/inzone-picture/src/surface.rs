//! What a point on the mouse looks like before light: colour, fine relief and
//! which button it belongs to.

use crate::math::{step, v3, V3};
use crate::mesh::Part;
use crate::shape;

// The five buttons, in the order the mouse numbers them.
pub const LEFT: u8 = 0;
pub const RIGHT: u8 = 1;
pub const MIDDLE: u8 = 2;
/// Drawn as the rear thumb button. Which one the mouse calls Side 1 has not
/// been checked on a real one.
pub const SIDE1: u8 = 3;
pub const SIDE2: u8 = 4;
/// Any part of the mouse that is not a button.
pub const BODY: u8 = 5;

/// Colours of the plastic, in linear light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paint {
    pub shell: V3,
    /// Thumb buttons, base and port.
    pub dark: V3,
}

/// The standard model. Our own colours, matched by eye.
pub const BLACK: Paint = Paint {
    shell: v3(0.0165, 0.0165, 0.0175),
    dark: v3(0.0115, 0.0115, 0.012),
};
/// The Fnatic edition.
pub const ORANGE: Paint = Paint {
    shell: v3(0.60, 0.078, 0.0012),
    dark: v3(0.0115, 0.0115, 0.012),
};

pub struct Surface {
    pub color: V3,
    pub normal: V3,
    pub gloss: f32,
    /// 0 in a groove, 1 on the open surface.
    pub open: f32,
    pub region: u8,
    /// Distance to the edge of the region in mm, for a highlight line.
    pub edge: f32,
    /// 1 on the LED.
    pub lit: f32,
}

/// Distance in mm along the surface to where `f` is zero, and the way there.
fn along(f: impl Fn(V3) -> f32, p: V3, n: V3) -> (f32, V3) {
    const H: f32 = 0.05;
    const FAR: f32 = 2.2;
    let at = f(p);
    // Too far away to matter; skip the costly part.
    if at.abs() > FAR {
        return (at, V3::default());
    }
    let g = v3(
        f(p + v3(H, 0., 0.)) - at,
        f(p + v3(0., H, 0.)) - at,
        f(p + v3(0., 0., H)) - at,
    ) * (1. / H);
    let t = g - n * g.dot(n);
    let l = t.len().max(0.15);
    (at / l, t * (1. / l))
}

struct Relief {
    normal: V3,
    open: f32,
}

impl Relief {
    /// Cuts a groove at distance `d`, `half` wide, with rounded lips.
    fn cut(&mut self, d: f32, way: V3, half: f32, lip: f32, blur: f32) {
        let a = d.abs();
        let inside = 1. - step(half - blur, half + blur, a);
        self.open = self.open.min(1. - 0.94 * inside);
        if a < half + lip {
            let k = (1. - (a - half).max(0.) / lip).powi(2);
            self.normal = self.normal - way * (d.signum() * 0.85 * k * (1. - inside));
        }
    }
}

pub fn shell(p: V3, n: V3, paint: &Paint, blur: f32) -> Surface {
    let mut r = Relief {
        normal: n,
        open: 1.,
    };
    let (mut region, mut edge, mut lit) = (BODY, 99f32, 0f32);
    let mut color = paint.shell;
    let mut gloss = 1.;

    // Main buttons and the strip between them.
    if p.y > 9. && p.z < 62. {
        let (d, way) = along(shape::plate, p, n);
        let nose = 1. - step(1.5, 9., p.z);
        r.cut(d, way, 0.24 + 0.5 * nose, 0.75, blur);
        if d < 0. {
            let (s, sway) = along(shape::split, p, n);
            let (hole, hway) = along(shape::slot, p, n);
            let on_bridge = p.z <= shape::SLOT.2 - 1. && p.x.abs() < shape::BRIDGE_HALF;
            if hole > 0.35 {
                r.cut(s, sway, 0.2, 0.55, blur);
            }
            r.cut(hole, hway, 0.05, 0.9, blur);
            if !on_bridge {
                region = if p.x < 0. { LEFT } else { RIGHT };
                edge = (-d).min(s).min(hole.max(0.));
            } else if p.z < shape::SLOT.1 {
                let (l, lway) = along(shape::led, p, n);
                if l < 1.2 {
                    lit = 1. - step(-blur, blur, l);
                    if lit < 0.5 {
                        r.cut(l, lway, 0.05, 0.4, blur);
                    }
                }
            }
        }
    }

    // Thumb buttons on the left flank.
    if p.x < -20. && p.y > 12. && p.y < 32. && p.z > 34. && p.z < 81. {
        let (df, wf) = along(|q| shape::thumb(q).0, p, n);
        let (db, wb) = along(|q| shape::thumb(q).1, p, n);
        let (d, way, id) = if df < db {
            (df, wf, SIDE2)
        } else {
            (db, wb, SIDE1)
        };
        r.cut(d, way, 0.26, 0.6, blur);
        if d < 0. {
            region = id;
            edge = -d;
            color = paint.dark;
            gloss = 1.25;
        }
    }

    // Base and the charging port.
    if p.y < 12. {
        let (d, way) = along(shape::base_line, p, n);
        r.cut(d, way, 0.12, 0.35, blur);
        if d < 0. {
            color = paint.dark;
        }
        if p.z < 12. && p.x.abs() < 9. {
            let (house, hw) = along(|q| shape::port(q).0, p, n);
            let (hole, pw) = along(|q| shape::port(q).1, p, n);
            if house < 1. {
                r.cut(house, hw, 0.12, 0.6, blur);
                if house < 0. {
                    color = paint.dark * 0.55;
                    r.open = r.open.min(0.75);
                }
                r.cut(hole, pw, 0.16, 0.3, blur);
                if hole < -0.1 {
                    r.open = r.open.min(0.12);
                } else if hole < 0.45 && house < 0. {
                    color = v3(0.16, 0.16, 0.17);
                }
            }
        }
    }

    Surface {
        color,
        normal: r.normal.unit(),
        gloss,
        open: r.open,
        region,
        edge,
        lit,
    }
}

pub fn part(part: Part, p: V3, n: V3, paint: &Paint, blur: f32) -> Surface {
    match part {
        Part::Shell => shell(p, n, paint, blur),
        Part::Wheel => {
            let out = (p - shape::WHEEL_CENTER)
                .y
                .hypot(p.z - shape::WHEEL_CENTER.z);
            let groove = step(shape::WHEEL_RADIUS - 0.62, shape::WHEEL_RADIUS - 0.2, out);
            Surface {
                color: v3(0.018, 0.018, 0.019),
                normal: n,
                gloss: 0.9,
                open: 0.35 + 0.65 * groove,
                region: MIDDLE,
                edge: 99.,
                lit: 0.,
            }
        }
        Part::Cable => Surface {
            color: v3(0.014, 0.014, 0.015),
            normal: n,
            gloss: 0.7,
            open: 0.9,
            region: BODY,
            edge: 99.,
            lit: 0.,
        },
        Part::Under => Surface {
            color: paint.dark,
            normal: n,
            gloss: 0.4,
            open: 0.6,
            region: BODY,
            edge: 99.,
            lit: 0.,
        },
    }
}
