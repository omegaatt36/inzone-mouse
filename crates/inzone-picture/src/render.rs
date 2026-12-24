//! Draws the mesh into a plain RGBA buffer on the CPU. No window, no GPU.

use crate::math::{mix, step, v3, V3};
use crate::mesh::{Mesh, Part};
use crate::shape;
use crate::surface::{self, Paint, BODY, LEFT, MIDDLE, RIGHT, SIDE1, SIDE2};

/// Region of a pixel that shows no part of the mouse.
const NONE: u8 = 255;

/// How much work to put into a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// One sample a pixel on a coarser mesh, for a mouse that is being turned.
    Moving,
    /// Four samples a pixel on the full mesh.
    Still,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Degrees. yaw 0 and pitch 90 looks straight down with the nose up.
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub paint: Paint,
    /// 0 to 1 for each button: how far it is pushed in.
    pub pressed: [f32; 5],
    /// Highlight colour (linear) and strength, 0 to 1, for each button.
    pub glow: [(V3, f32); 5],
    /// Colour of the LED (linear).
    pub led: V3,
    /// Its brightness, 0 (off) to 1.
    pub led_on: f32,
    /// How dark the shadow on the table is, 0 to 1.
    pub shadow: f32,
    /// Whether the mouse is on the cable.
    pub cable: bool,
}

pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// RGBA, not premultiplied.
    pub pixels: Vec<u8>,
    regions: Vec<u8>,
}

impl Frame {
    /// The button shown at a pixel, numbered the way the mouse does.
    pub fn button_at(&self, x: usize, y: usize) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let region = self.regions[y * self.width + x];
        (region < BODY).then_some(usize::from(region))
    }

    /// The same pixels with red and blue swapped, as most window systems and
    /// GPUI want them.
    pub fn into_bgra(mut self) -> (Vec<u8>, Self) {
        let mut pixels = std::mem::take(&mut self.pixels);
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        (pixels, self)
    }
}

/// Both meshes, ready to draw from any angle. Building it takes some 20 ms, so
/// keep one around.
pub struct Painter {
    still: Scene,
    moving: Scene,
}

impl Default for Painter {
    fn default() -> Self {
        Self::new()
    }
}

impl Painter {
    pub fn new() -> Self {
        Painter {
            still: Scene::new(false),
            moving: Scene::new(true),
        }
    }

    /// Draws a `w` x `h` picture on `threads` threads.
    pub fn paint(
        &self,
        w: usize,
        h: usize,
        camera: &Camera,
        look: &Look,
        quality: Quality,
        threads: usize,
    ) -> Frame {
        let (scene, fine) = match quality {
            Quality::Moving => (&self.moving, false),
            Quality::Still => (&self.still, true),
        };
        scene.render(w.max(1), h.max(1), camera, look, fine, threads.max(1))
    }
}

struct Scene {
    mesh: Mesh,
    /// Per vertex: which button moves it, and by how much.
    moves: Vec<(u8, V3)>,
    shadow: Vec<f32>,
    tone: Tone,
}

const SH_W: usize = 96;
const SH_H: usize = 160;
/// Distance of the eye in mm; far enough to keep the perspective gentle.
const FOCAL: f32 = 620.;
/// How many mm fit in the shorter side of the picture.
const SPAN: f32 = 134.;
const PIVOT: V3 = v3(0., 15., 59.9);

/// Where things end up on the picture for one camera.
#[derive(Clone, Copy)]
pub struct View {
    right: V3,
    up: V3,
    back: V3,
    scale: f32,
    cx: f32,
    cy: f32,
}

impl View {
    pub fn new(cam: &Camera, w: usize, h: usize) -> Self {
        let (sy, cy) = cam.yaw.to_radians().sin_cos();
        let (sp, cp) = cam.pitch.to_radians().sin_cos();
        // `back` points from the mouse to the eye.
        let back = v3(sy * cp, sp, cy * cp);
        let right = v3(cy, 0., -sy);
        let up = back.cross(right);
        // The same for every angle, so that turning does not change the size.
        let scale = w.min(h) as f32 / SPAN;
        View {
            right,
            up,
            back,
            scale,
            cx: w as f32 / 2.,
            cy: h as f32 / 2.,
        }
    }

    /// Screen x, y and depth (larger is nearer).
    pub fn project(&self, p: V3) -> (f32, f32, f32) {
        let q = p - PIVOT;
        let depth = q.dot(self.back);
        let k = FOCAL / (FOCAL - depth) * self.scale;
        (
            self.cx + q.dot(self.right) * k,
            self.cy - q.dot(self.up) * k,
            depth,
        )
    }
    /// Whether a button is turned towards the viewer, so that a line can point
    /// at it.
    pub fn shows(&self, button: usize) -> bool {
        shape::ANCHORS[button].1.unit().dot(self.back) > 0.06
    }

    /// Screen x and y of the middle of a button.
    pub fn button(&self, button: usize) -> (f32, f32) {
        let (x, y, _) = self.project(shape::ANCHORS[button].0);
        (x, y)
    }

    fn eye(&self) -> V3 {
        PIVOT + self.back * FOCAL
    }
    fn ray(&self, x: f32, y: f32) -> V3 {
        let (a, b) = ((x - self.cx) / self.scale, (self.cy - y) / self.scale);
        (self.right * a + self.up * b - self.back * FOCAL).unit()
    }
}

fn mover(p: V3, part: Part) -> (u8, V3) {
    if part == Part::Wheel {
        return (MIDDLE, v3(0., -0.9, 0.));
    }
    if part != Part::Shell {
        return (BODY, V3::default());
    }
    if p.x < -20. && p.y > 12. && p.z > 34. && p.z < 81. {
        let (front, rear) = shape::thumb(p);
        for (d, id) in [(front, SIDE2), (rear, SIDE1)] {
            if d < 0. {
                return (id, v3(1.1 * step(0., 1., -d), 0., 0.));
            }
        }
    }
    if p.z < shape::PLATE_END && p.y > 9. && shape::plate(p) < 0. {
        // Eased over a millimetre at the edges, wider than a mesh cell.
        let gap = if p.z < shape::SLOT.2 {
            p.x.abs() - shape::BRIDGE_HALF
        } else {
            p.x.abs()
        };
        let free = step(0., 1.1, gap) * step(0., 1.1, -shape::plate(p));
        let id = if p.x < 0. { LEFT } else { RIGHT };
        return (id, v3(0., -1.7 * (1. - p.z / shape::PLATE_END) * free, 0.));
    }
    (BODY, V3::default())
}

/// Broad soft lights; colours are linear.
struct Light {
    dir: V3,
    color: V3,
    wrap: f32,
}

fn lights(view: &View) -> [Light; 4] {
    // Fixed to the camera, so the mouse turns inside the light like on a
    // turntable and never shows its unlit side.
    let at = |x: f32, y: f32, z: f32| (view.right * x + view.up * y + view.back * z).unit();
    [
        Light {
            dir: at(-0.55, 0.75, 0.55),
            color: v3(1.0, 0.985, 0.96) * 1.3,
            wrap: 0.35,
        },
        Light {
            dir: at(0.85, 0.35, 0.35),
            color: v3(0.86, 0.92, 1.0) * 0.55,
            wrap: 0.4,
        },
        Light {
            dir: at(-0.9, 0.2, -0.42),
            color: v3(0.9, 0.95, 1.0) * 1.1,
            wrap: 0.1,
        },
        Light {
            dir: at(0.75, 0.45, -0.6),
            color: v3(1., 1., 1.) * 1.0,
            wrap: 0.1,
        },
    ]
}

/// `tone` as a table over the square root, which spreads the dark end.
struct Tone(Vec<u8>);

impl Tone {
    fn new() -> Self {
        Tone(
            (0..=4096)
                .map(|i| (tone((i as f32 / 4096. * 2.5).powi(2)) * 255. + 0.5) as u8)
                .collect(),
        )
    }
    fn at(&self, c: f32) -> f32 {
        self.0[((c.max(0.).sqrt() / 2.5 * 4096.) as usize).min(4096)] as f32
    }
}

fn tone(c: f32) -> f32 {
    // Filmic shoulder, then sRGB.
    let c = (c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.min(1.).powf(1. / 2.4) - 0.055
    }
}

#[derive(Clone, Copy)]
struct Sample {
    depth: f32,
    tri: u32,
    b1: f32,
    b2: f32,
}

const EMPTY: Sample = Sample {
    depth: f32::MIN,
    tri: u32::MAX,
    b1: 0.,
    b2: 0.,
};

/// Offsets of the samples in a pixel (rotated grid).
const GRID: [(f32, f32); 4] = [
    (0.375, 0.125),
    (0.875, 0.375),
    (0.125, 0.625),
    (0.625, 0.875),
];

impl Scene {
    fn new(coarse: bool) -> Self {
        let mesh = Mesh::mouse(coarse);
        let mut part = vec![Part::Shell; mesh.vertices.len()];
        for t in &mesh.tris {
            for v in t.v {
                part[v as usize] = t.part;
            }
        }
        let moves = mesh
            .vertices
            .iter()
            .zip(&part)
            .map(|(v, p)| mover(v.rest, *p))
            .collect();
        Scene {
            mesh,
            moves,
            shadow: soft_shadow(),
            tone: Tone::new(),
        }
    }

    fn render(
        &self,
        w: usize,
        h: usize,
        cam: &Camera,
        look: &Look,
        fine: bool,
        threads: usize,
    ) -> Frame {
        let view = View::new(cam, w, h);
        let placed: Vec<(f32, f32, f32)> = self
            .mesh
            .vertices
            .iter()
            .zip(&self.moves)
            .map(|(v, (id, by))| {
                let k = if *id < 5 {
                    look.pressed[*id as usize]
                } else {
                    0.
                };
                view.project(v.rest + *by * k)
            })
            .collect();
        let mut pixels = vec![0u8; w * h * 4];
        let mut regions = vec![NONE; w * h];
        // Thin bands with their own triangles, handed out one by one.
        let rows = if threads > 1 { 24 } else { h };
        let mut bins = vec![Vec::new(); h.div_ceil(rows)];
        for (i, t) in self.mesh.tris.iter().enumerate() {
            let [a, b, c] = t.v.map(|v| placed[v as usize].1);
            let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
            if hi < 0. || lo >= h as f32 {
                continue;
            }
            for bin in &mut bins[lo.max(0.) as usize / rows..=(hi as usize).min(h - 1) / rows] {
                bin.push(i as u32);
            }
        }
        let mut jobs: Vec<_> = pixels
            .chunks_mut(rows * w * 4)
            .zip(regions.chunks_mut(rows * w))
            .zip(&bins)
            .enumerate()
            .map(|(i, ((px, rg), bin))| (i * rows, px, rg, bin))
            .collect();
        if threads <= 1 {
            for (top, px, rg, bin) in jobs {
                self.band(top, w, &view, &placed, bin, look, fine, px, rg);
            }
        } else {
            jobs.reverse();
            let queue = std::sync::Mutex::new(jobs);
            std::thread::scope(|s| {
                for _ in 0..threads {
                    s.spawn(|| loop {
                        let job = queue.lock().unwrap().pop();
                        let Some((top, px, rg, bin)) = job else { break };
                        self.band(top, w, &view, &placed, bin, look, fine, px, rg);
                    });
                }
            });
        }
        Frame {
            width: w,
            height: h,
            pixels,
            regions,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn band(
        &self,
        top: usize,
        w: usize,
        view: &View,
        placed: &[(f32, f32, f32)],
        bin: &[u32],
        look: &Look,
        fine: bool,
        px: &mut [u8],
        rg: &mut [u8],
    ) {
        let h = rg.len() / w;
        let n = if fine { 4 } else { 1 };
        let mut samples = vec![EMPTY; w * h * n];
        for &ti in bin {
            let tri = &self.mesh.tris[ti as usize];
            if tri.part == Part::Cable && !look.cable {
                continue;
            }
            let [a, b, c] = tri.v.map(|i| placed[i as usize]);
            let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            if area.abs() < 1e-6 {
                continue;
            }
            let (x0, x1) = (a.0.min(b.0).min(c.0), a.0.max(b.0).max(c.0));
            let (y0, y1) = (
                a.1.min(b.1).min(c.1) - top as f32,
                a.1.max(b.1).max(c.1) - top as f32,
            );
            if y1 < 0. || y0 >= h as f32 || x1 < 0. || x0 >= w as f32 {
                continue;
            }
            let (xa, xb) = (x0.max(0.) as usize, (x1 as usize).min(w - 1));
            let (ya, yb) = (y0.max(0.) as usize, (y1 as usize).min(h - 1));
            let inv = 1. / area;
            for y in ya..=yb {
                for x in xa..=xb {
                    for k in 0..n {
                        let (ox, oy) = if fine { GRID[k] } else { (0.5, 0.5) };
                        let (sx, sy) = (x as f32 + ox, (y + top) as f32 + oy);
                        let b1 = ((sx - a.0) * (c.1 - a.1) - (sy - a.1) * (c.0 - a.0)) * inv;
                        let b2 = ((b.0 - a.0) * (sy - a.1) - (b.1 - a.1) * (sx - a.0)) * inv;
                        if b1 < 0. || b2 < 0. || b1 + b2 > 1. {
                            continue;
                        }
                        let depth = a.2 + (b.2 - a.2) * b1 + (c.2 - a.2) * b2;
                        let s = &mut samples[(y * w + x) * n + k];
                        if depth <= s.depth {
                            continue;
                        }
                        if tri.holed && shape::slot(self.rest(ti, b1, b2).0) < 0. {
                            continue;
                        }
                        *s = Sample {
                            depth,
                            tri: ti,
                            b1,
                            b2,
                        };
                    }
                }
            }
        }

        let rig = lights(view);
        let blur = (0.5 / view.scale).clamp(0.02, 0.5);
        let eye = view.eye();
        for y in 0..h {
            for x in 0..w {
                let own = &samples[(y * w + x) * n..(y * w + x + 1) * n];
                let (mut sum, mut cover) = (V3::default(), 0f32);
                let mut region = NONE;
                let first = own[0];
                let same = first.tri != u32::MAX
                    && own.iter().all(|s| {
                        s.tri != u32::MAX
                            && (s.depth - first.depth).abs() < 1.2
                            && self.mesh.tris[s.tri as usize].part
                                == self.mesh.tris[first.tri as usize].part
                    });
                let shade = if same { &own[..1] } else { own };
                // The cable and the shadow go on past the picture.
                let fade = || {
                    let (px, py) = (x as f32, (y + top) as f32);
                    let rim = px.min(py).min(w as f32 - px).min(view.cy * 2. - py);
                    step(1., 0.09 * w as f32, rim)
                };
                for s in shade {
                    if s.tri == u32::MAX {
                        continue;
                    }
                    let (c, r) = self.shade(s, eye, &rig, look, blur);
                    let mut a = 1.;
                    if self.mesh.tris[s.tri as usize].part == Part::Cable {
                        a = fade();
                    } else {
                        region = r;
                    }
                    sum = sum + c * a;
                    cover += a;
                }
                let alpha = cover / shade.len() as f32;
                let i = y * w + x;
                rg[i] = region;
                let mut back = 0.;
                if alpha < 1. && look.shadow > 0. {
                    let d = view.ray(x as f32 + 0.5, (y + top) as f32 + 0.5);
                    if d.y < -0.02 {
                        let t = -eye.y / d.y;
                        let dark = self.shade_of(eye + d * t) * look.shadow;
                        back = dark * step(0.02, 0.2, -d.y) * fade();
                    }
                }
                let total = alpha + back * (1. - alpha);
                if total > 0. {
                    let c = if cover > 0. {
                        sum * (1. / cover)
                    } else {
                        V3::default()
                    };
                    let k = alpha / total;
                    let out = &mut px[i * 4..i * 4 + 4];
                    out[0] = (self.tone.at(c.x) * k + 0.5) as u8;
                    out[1] = (self.tone.at(c.y) * k + 0.5) as u8;
                    out[2] = (self.tone.at(c.z) * k + 0.5) as u8;
                    out[3] = (total * 255. + 0.5) as u8;
                }
            }
        }
    }

    fn rest(&self, tri: u32, b1: f32, b2: f32) -> (V3, V3) {
        let [a, b, c] = self.mesh.tris[tri as usize]
            .v
            .map(|i| self.mesh.vertices[i as usize]);
        let b0 = 1. - b1 - b2;
        (
            a.rest * b0 + b.rest * b1 + c.rest * b2,
            a.normal * b0 + b.normal * b1 + c.normal * b2,
        )
    }

    fn shade(&self, s: &Sample, eye: V3, rig: &[Light; 4], look: &Look, blur: f32) -> (V3, u8) {
        let part = self.mesh.tris[s.tri as usize].part;
        let (p, n) = self.rest(s.tri, s.b1, s.b2);
        let n = n.unit();
        let to_eye = (eye - p).unit();
        if part == Part::Shell && n.dot(to_eye) < -0.05 {
            // The inside of the shell, seen through the wheel slot.
            return (v3(0.004, 0.004, 0.005), BODY);
        }
        let u = surface::part(part, p, n, &look.paint, blur);
        let n = u.normal;
        let nv = n.dot(to_eye).max(0.02);
        // Darker towards the table, and inside grooves.
        let low = mix(0.45, 1., step(-2., 16., p.y));
        let sky = mix(0.22, 0.62, n.y * 0.5 + 0.5) * low * u.open;
        let mut diffuse = v3(1., 1., 1.) * sky;
        let mut shine = V3::default();
        for l in rig {
            let nl = n.dot(l.dir);
            let lit = ((nl + l.wrap) / (1. + l.wrap)).max(0.);
            diffuse = diffuse + l.color * (lit * lit * 0.95 * u.open * low);
            if nl > 0. {
                // Two lobes: a wide sheen for matte plastic and a tighter one.
                let half = (l.dir + to_eye).unit();
                let nh = n.dot(half).max(0.);
                let f = 0.04 + 0.96 * (1. - half.dot(to_eye).max(0.)).powi(5);
                let lobe = |r: f32| {
                    let a = r * r;
                    let d = nh * nh * (a * a - 1.) + 1.;
                    a * a
                        / (std::f32::consts::PI * d * d)
                        / (4. * nl.max(0.1) * nv.max(0.1)).max(0.35)
                };
                shine = shine
                    + l.color
                        * ((lobe(0.62) * 0.75 + lobe(0.42) * 0.25)
                            * f
                            * nl
                            * 2.6
                            * u.gloss
                            * u.open
                            * low);
            }
        }
        // Skylight on the rim.
        let rim = (1. - nv).powi(4) * 0.09 * u.open * low;
        let mut c = u.color.tint(diffuse) + shine + v3(rim, rim, rim * 1.05);

        if u.region < 5 {
            let (tint, k) = look.glow[u.region as usize];
            if k > 0. {
                let line = 1. - step(0.35, 0.75 + blur, u.edge);
                let body = tint * (0.10 + 0.42 * sky + 0.35 * shine.x.min(1.));
                c = c.mix(body + shine * 0.6, 0.88 * k);
                c = c.mix(tint * 1.1, 0.9 * k * line * u.open);
            }
        }
        if look.led_on > 0. {
            let r = (p - shape::LED).len();
            let spill = (0.55 * (-r / 1.7).exp() + 0.09 * (-r / 6.).exp()) * look.led_on;
            let near = if part == Part::Shell && p.y > 15. {
                u.open
            } else {
                0.35
            };
            c = c + look.led * (spill * near);
        }
        if u.lit > 0. {
            let off = v3(0.10, 0.10, 0.11);
            let on = look.led.mix(v3(1., 1., 1.), 0.05) * (0.5 + 1.2 * look.led_on);
            let k = if look.led_on > 0. { 1. } else { 0. };
            c = c.mix(off.mix(on, k), u.lit);
        }
        (c, u.region)
    }

    fn shade_of(&self, p: V3) -> f32 {
        let (u, v) = (
            (p.x + 56.) / 112. * SH_W as f32 - 0.5,
            (p.z + 33.) / 186. * SH_H as f32 - 0.5,
        );
        if u < 0. || v < 0. || u >= (SH_W - 1) as f32 || v >= (SH_H - 1) as f32 {
            return 0.;
        }
        let (i, j) = (u as usize, v as usize);
        let (fu, fv) = (u - i as f32, v - j as f32);
        let at = |i: usize, j: usize| self.shadow[j * SH_W + i];
        mix(
            mix(at(i, j), at(i + 1, j), fu),
            mix(at(i, j + 1), at(i + 1, j + 1), fu),
            fv,
        )
    }
}

/// The outline on the table, blurred twice: a contact line and a wide pool.
fn soft_shadow() -> Vec<f32> {
    let plan = shape::plan();
    let hard: Vec<f32> = (0..SH_W * SH_H)
        .map(|k| {
            let x = (k % SH_W) as f32 / SH_W as f32 * 112. - 56. + 0.58;
            let z = (k / SH_W) as f32 / SH_H as f32 * 186. - 33. + 0.58;
            let inside = z > 3. && z < 117.5 && x.abs() < plan.at(z) * 0.96;
            if inside {
                1.
            } else {
                0.
            }
        })
        .collect();
    let blur = |src: &[f32], r: isize| {
        let pass = |src: &[f32], dx: isize, dy: isize| -> Vec<f32> {
            (0..src.len())
                .map(|k| {
                    let (x, y) = ((k % SH_W) as isize, (k / SH_W) as isize);
                    let mut sum = 0.;
                    for o in -r..=r {
                        let (a, b) = (x + o * dx, y + o * dy);
                        if a >= 0 && b >= 0 && a < SH_W as isize && b < SH_H as isize {
                            sum += src[b as usize * SH_W + a as usize];
                        }
                    }
                    sum / (2 * r + 1) as f32
                })
                .collect()
        };
        let mut out = src.to_vec();
        for _ in 0..3 {
            out = pass(&pass(&out, 1, 0), 0, 1);
        }
        out
    };
    let (tight, wide) = (blur(&hard, 1), blur(&hard, 6));
    tight
        .iter()
        .zip(&wide)
        .map(|(a, b)| (0.45 * a + 0.62 * b).min(1.))
        .collect()
}
