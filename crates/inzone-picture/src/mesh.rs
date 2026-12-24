//! The mouse as triangles, built once from the curves in [`crate::shape`].

use crate::math::{step, v3, V3};
use crate::shape::{self, stations};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    Shell,
    Wheel,
    Under,
    Cable,
}

#[derive(Clone, Copy)]
pub struct Vertex {
    /// Where it is at rest; details are drawn from this.
    pub rest: V3,
    pub normal: V3,
}

#[derive(Clone, Copy)]
pub struct Tri {
    pub v: [u32; 3],
    pub part: Part,
    /// May touch the wheel slot, so samples have to be tested.
    pub holed: bool,
}

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub tris: Vec<Tri>,
}

/// How far the thumb buttons stand out of the flank.
const PROUD: f32 = 1.15;

fn grid(mesh: &mut Mesh, rows: &[Vec<V3>], part: Part, flip: bool) {
    let start = mesh.vertices.len() as u32;
    let (n, m) = (rows.len(), rows[0].len());
    let at = |i: usize, j: usize| rows[i][j];
    for i in 0..n {
        for j in 0..m {
            let du = at((i + 1).min(n - 1), j) - at(i.saturating_sub(1), j);
            let dv = at(i, (j + 1).min(m - 1)) - at(i, j.saturating_sub(1));
            let mut normal = du.cross(dv).unit();
            if flip {
                normal = -normal;
            }
            mesh.vertices.push(Vertex {
                rest: at(i, j),
                normal,
            });
        }
    }
    let id = |i: usize, j: usize| start + (i * m + j) as u32;
    for i in 0..n - 1 {
        for j in 0..m - 1 {
            for v in [
                [id(i, j), id(i + 1, j), id(i + 1, j + 1)],
                [id(i, j), id(i + 1, j + 1), id(i, j + 1)],
            ] {
                let p = v.map(|k| mesh.vertices[k as usize].rest);
                let near = p.map(|p| if p.y > 12. { shape::slot(p) } else { 9. });
                if part == Part::Shell && near.iter().all(|d| *d < -1.6) {
                    continue;
                }
                let holed = part == Part::Shell && near.iter().any(|d| *d < 1.6);
                mesh.tris.push(Tri { v, part, holed });
            }
        }
    }
}

impl Mesh {
    /// `coarse` halves the cells each way, for a picture in motion.
    pub fn mouse(coarse: bool) -> Self {
        let mut mesh = Mesh {
            vertices: Vec::new(),
            tris: Vec::new(),
        };
        let crest = shape::crest();
        let k = if coarse { 2 } else { 1 };
        let line = stations(300 / k);
        let (arc, drop) = (150 / k, 14 / k);
        // One sheet per cross-section: up the left side, over, down the right.
        let sheet: Vec<Vec<V3>> = line
            .iter()
            .map(|&(z, half)| {
                let top = crest.at(z);
                let left =
                    (0..drop).map(|k| shape::skirt(z, half, top, -1., 1. - k as f32 / drop as f32));
                let dome = (0..=arc).map(|k| shape::dome(z, half, top, k as f32 / arc as f32));
                let right =
                    (1..=drop).map(|k| shape::skirt(z, half, top, 1., k as f32 / drop as f32));
                left.chain(dome).chain(right).collect()
            })
            .collect();
        let raised = sheet
            .iter()
            .map(|row| {
                row.iter()
                    .map(|&p| {
                        if p.x > -20. || p.y < 12. {
                            return p;
                        }
                        let (a, b) = shape::thumb(p);
                        let lift = step(-0.3, 1.7, -a.min(b)) * PROUD;
                        v3(p.x - lift, p.y, p.z)
                    })
                    .collect()
            })
            .collect::<Vec<_>>();
        grid(&mut mesh, &raised, Part::Shell, false);
        mesh.add_wheel(if coarse { 144 } else { 288 });
        mesh.add_underside(&line);
        mesh.add_cable();
        mesh
    }

    /// The plug and the start of the cable. The renderer fades it out towards
    /// the edge of the picture.
    fn add_cable(&mut self) {
        const RING: usize = 18;
        const STEPS: usize = 90;
        let rows: Vec<Vec<V3>> = (0..=STEPS)
            .map(|i| {
                let s = i as f32 / STEPS as f32 * 110.;
                let center = v3(
                    0.0035 * (s - 14.).max(0.).powi(2),
                    5.1 - 2.6 * step(8., 40., s),
                    1.5 - s,
                );
                let boot = 1. - step(9., 15., s);
                let (rx, ry) = (2.1 + 2.7 * boot, 2.1 + 0.9 * boot);
                (0..=RING)
                    .map(|k| {
                        let a = k as f32 / RING as f32 * std::f32::consts::TAU;
                        center + v3(a.cos() * rx, a.sin() * ry, 0.)
                    })
                    .collect()
            })
            .collect();
        grid(self, &rows, Part::Cable, false);
    }

    fn add_wheel(&mut self, turn: usize) {
        const RIBS: f32 = 36.;
        let profile = [
            (-1., 0.0),
            (-1., 0.82),
            (-0.93, 0.95),
            (-0.8, 0.985),
            (0.8, 0.985),
            (0.93, 0.95),
            (1., 0.82),
            (1., 0.0),
        ];
        let rows: Vec<Vec<V3>> = (0..=turn)
            .map(|i| {
                let a = i as f32 / turn as f32 * std::f32::consts::TAU;
                let rib = step(-0.5, 0.7, (a * RIBS).cos()) * 0.55;
                profile
                    .iter()
                    .map(|&(x, r)| {
                        let r = r * shape::WHEEL_RADIUS - if r > 0.5 { rib } else { 0. };
                        shape::WHEEL_CENTER + v3(x * shape::WHEEL_HALF, a.cos() * r, a.sin() * r)
                    })
                    .collect()
            })
            .collect();
        grid(self, &rows, Part::Wheel, false);
    }

    fn add_underside(&mut self, line: &[(f32, f32)]) {
        let crest = shape::crest();
        let rows: Vec<Vec<V3>> = line
            .iter()
            .map(|&(z, half)| {
                [-1., 1.]
                    .map(|s| shape::skirt(z, half, crest.at(z), s, 1.))
                    .to_vec()
            })
            .collect();
        grid(self, &rows, Part::Under, true);
    }
}
