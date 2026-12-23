//! The picture of the mouse: a plain outline of our own, seen from above, and
//! where its labels go.
//!
//! The outline is drawn in a 280 x 480 space and scaled to fit. Which side
//! button is in front and where the LED sits are guesses until someone
//! compares them with a real Mouse-A.

use gpui_kit::{point, px, size, Bounds, Hsla, PathBuilder, Pixels, Point, Size, Window};

use crate::theme::Roles;

pub const ART: (f32, f32) = (280., 480.);
pub const CALLOUT_HEIGHT: f32 = 56.;

const LEFT: usize = 0;
const RIGHT: usize = 1;
const MIDDLE: usize = 2;
const SIDE1: usize = 3;
const SIDE2: usize = 4;

/// Where each button can be clicked, as x, y, width, height, in `BUTTONS`
/// order. The wheel comes after the two main buttons, so it lies on top of
/// them; the side buttons reach out to the left because they are narrow.
pub const HIT_AREAS: [(f32, f32, f32, f32); 5] = [
    (34., 14., 100., 200.),
    (146., 14., 100., 200.),
    (118., 48., 44., 94.),
    (6., 286., 40., 60.),
    (6., 220., 40., 62.),
];

/// Where a label's line ends on the mouse.
const ANCHORS: [(f32, f32); 5] = [
    (84., 80.),
    (196., 80.),
    (140., 66.),
    (27., 315.),
    (26., 252.),
];

enum Op {
    M(f32, f32),
    L(f32, f32),
    /// Control 1, control 2, end.
    C(f32, f32, f32, f32, f32, f32),
}
use Op::{C, L, M};

const BODY: &[Op] = &[
    M(140., 12.),
    C(205., 12., 246., 48., 250., 120.),
    C(253., 180., 240., 215., 242., 265.),
    C(246., 330., 258., 360., 240., 410.),
    C(224., 452., 186., 468., 140., 468.),
    C(94., 468., 56., 452., 40., 410.),
    C(22., 360., 34., 330., 38., 265.),
    C(40., 215., 27., 180., 30., 120.),
    C(34., 48., 75., 12., 140., 12.),
];

const SHAPES: [&[Op]; 5] = [
    &[
        M(134., 14.),
        C(75., 16., 38., 50., 34., 120.),
        C(32., 165., 36., 195., 40., 214.),
        C(75., 204., 110., 200., 134., 200.),
    ],
    &[
        M(146., 14.),
        C(205., 16., 242., 50., 246., 120.),
        C(248., 165., 244., 195., 240., 214.),
        C(205., 204., 170., 200., 146., 200.),
    ],
    // The wheel, a 22 x 66 pill.
    &[
        M(129., 73.),
        C(129., 58.4, 151., 58.4, 151., 73.),
        L(151., 117.),
        C(151., 131.6, 129., 131.6, 129., 117.),
    ],
    &[
        M(41., 288.),
        L(33., 288.),
        C(29., 288., 26., 291., 26., 295.),
        L(25., 336.),
        C(25., 340., 28., 343., 32., 343.),
        L(38., 343.),
    ],
    &[
        M(42., 224.),
        L(31., 224.),
        C(27., 224., 25., 227., 25., 231.),
        L(26., 272.),
        C(26., 277., 29., 280., 33., 280.),
        L(42., 280.),
    ],
];

/// The gap around the wheel.
const WELL: &[Op] = &[
    M(121., 71.),
    C(121., 45.6, 159., 45.6, 159., 71.),
    L(159., 119.),
    C(159., 144.4, 121., 144.4, 121., 119.),
];

const LED: (f32, f32) = (140., 168.);

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub selected: usize,
    pub hovered: Option<usize>,
    /// Buttons with an edit that is not applied yet.
    pub pending: [bool; 5],
    pub led: Hsla,
    pub colors: Roles,
}

fn trace(
    mut path: PathBuilder,
    ops: &[Op],
    origin: Point<Pixels>,
    scale: f32,
) -> Option<gpui_kit::Path> {
    let at = |x: f32, y: f32| point(origin.x + px(x * scale), origin.y + px(y * scale));
    for op in ops {
        match *op {
            M(x, y) => path.move_to(at(x, y)),
            L(x, y) => path.line_to(at(x, y)),
            C(ax, ay, bx, by, x, y) => path.cubic_bezier_to(at(x, y), at(ax, ay), at(bx, by)),
        }
    }
    path.close();
    path.build().ok()
}

fn shape(
    ops: &[Op],
    origin: Point<Pixels>,
    scale: f32,
    fill: Hsla,
    stroke: Hsla,
    width: f32,
    window: &mut Window,
) {
    if let Some(path) = trace(PathBuilder::fill(), ops, origin, scale) {
        window.paint_path(path, fill);
    }
    if let Some(path) = trace(PathBuilder::stroke(px(width)), ops, origin, scale) {
        window.paint_path(path, stroke);
    }
}

/// Draws the mouse with its top left corner at `origin`.
pub fn paint_mouse(origin: Point<Pixels>, scale: f32, look: &Look, window: &mut Window) {
    let c = &look.colors;
    let (edge, body) = (c.outline, c.mouse_body);
    shape(BODY, origin, scale, body, edge, 1.4, window);
    // The wheel goes last, over the main buttons.
    for i in [LEFT, RIGHT, SIDE1, SIDE2, MIDDLE] {
        if i == MIDDLE {
            shape(WELL, origin, scale, body, body, 1., window);
        }
        let idle = if i == MIDDLE {
            c.mouse_wheel
        } else {
            c.mouse_button
        };
        let (fill, stroke, width) = if look.selected == i {
            if look.pending[i] {
                (c.pending_fill, c.pending, 2.)
            } else {
                (c.accent_fill, c.accent, 2.)
            }
        } else {
            let fill = if look.hovered == Some(i) {
                c.mouse_button_hover
            } else {
                idle
            };
            if look.pending[i] {
                (fill, c.pending, 1.4)
            } else {
                (fill, edge, 1.4)
            }
        };
        shape(SHAPES[i], origin, scale, fill, stroke, width, window);
    }
    let center = point(origin.x + px(LED.0 * scale), origin.y + px(LED.1 * scale));
    // The ring keeps a white LED visible on a light mouse.
    dot(center, 5. * scale + 1., edge, window);
    dot(center, 5. * scale, body, window);
    dot(center, 5. * scale, look.led, window);
}

fn dot(center: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    let bounds = Bounds::centered_at(center, size(px(radius * 2.), px(radius * 2.)));
    window.paint_quad(gpui_kit::fill(bounds, color).corner_radii(px(radius)));
}

/// Where the picture and its five labels go in the area given to them. All
/// positions are relative to that area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageLayout {
    pub scale: f32,
    pub origin: (f32, f32),
    pub callout_width: f32,
    /// Top left corners, in `BUTTONS` order.
    pub callouts: [(f32, f32); 5],
}

impl StageLayout {
    pub fn new(area: Size<Pixels>) -> Self {
        const MARGIN: f32 = 24.;
        const LINE: f32 = 40.;
        const GAP: f32 = 10.;
        let (w, h) = (f32::from(area.width), f32::from(area.height));
        let callout_width = if w < 900. { 160. } else { 200. };
        // The middle button's line leaves over the top of the mouse, so
        // there is room above it for half a label.
        let top = CALLOUT_HEIGHT / 2. + 20.;
        let scale = ((h - top - MARGIN) / ART.1)
            .min((w - 2. * (MARGIN + callout_width + LINE)) / ART.0)
            .clamp(0.4, 1.15);
        let x = (w - ART.0 * scale) / 2.;
        let y = top + ((h - top - MARGIN - ART.1 * scale) / 2.).max(0.);

        let near = (x - LINE * 2. - callout_width).max(MARGIN);
        let far = (x + ART.0 * scale + LINE * 2.).min(w - MARGIN - callout_width);
        let level = |i: usize| y + ANCHORS[i].1 * scale;
        let step = CALLOUT_HEIGHT + GAP;
        let middle = y - 6.;
        let right = level(RIGHT).max(middle + step);
        let left = level(LEFT);
        let side2 = level(SIDE2).max(left + step);
        let side1 = level(SIDE1).max(side2 + step);
        let half = CALLOUT_HEIGHT / 2.;
        Self {
            scale,
            origin: (x, y),
            callout_width,
            callouts: [
                (near, left - half),
                (far, right - half),
                (far, middle - half),
                (near, side1 - half),
                (near, side2 - half),
            ],
        }
    }

    /// The bends of label `i`'s line, from the label to the mouse.
    fn line(&self, i: usize) -> [(f32, f32); 3] {
        let (x, y) = self.callouts[i];
        let y = y + CALLOUT_HEIGHT / 2.;
        let end = (
            self.origin.0 + ANCHORS[i].0 * self.scale,
            self.origin.1 + ANCHORS[i].1 * self.scale,
        );
        match i {
            MIDDLE => [(x, y), (end.0, y), end],
            RIGHT => [(x, y), (x - 20., y), end],
            _ => [
                (x + self.callout_width, y),
                (x + self.callout_width + 20., y),
                end,
            ],
        }
    }

    pub fn paint(&self, area: Point<Pixels>, look: &Look, window: &mut Window) {
        let at = |(x, y): (f32, f32)| point(area.x + px(x), area.y + px(y));
        paint_mouse(at(self.origin), self.scale, look, window);
        for i in 0..self.callouts.len() {
            let color = if look.pending[i] {
                look.colors.pending
            } else if look.selected == i {
                look.colors.accent
            } else {
                look.colors.outline
            };
            let bends = self.line(i);
            let mut path = PathBuilder::stroke(px(1.4));
            path.move_to(at(bends[0]));
            path.line_to(at(bends[1]));
            path.line_to(at(bends[2]));
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
            dot(at(bends[2]), 3.5, color, window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(w: f32, h: f32) -> StageLayout {
        StageLayout::new(size(px(w), px(h)))
    }

    #[test]
    fn labels_stay_inside_and_apart_at_every_wide_size() {
        for w in [660., 760., 1010., 1600.] {
            for h in [380., 480., 640., 1100.] {
                let s = stage(w, h);
                for (i, &(x, y)) in s.callouts.iter().enumerate() {
                    let fits =
                        x >= 0. && y >= 0. && x + s.callout_width <= w && y + CALLOUT_HEIGHT <= h;
                    assert!(fits, "label {i} at {x},{y} in {w}x{h}");
                    for (j, &(ox, oy)) in s.callouts.iter().enumerate().skip(i + 1) {
                        assert!(
                            ox != x || (oy - y).abs() >= CALLOUT_HEIGHT,
                            "labels {i} and {j} overlap in {w}x{h}"
                        );
                    }
                    let mouse = s.origin.0..s.origin.0 + ART.0 * s.scale;
                    assert!(
                        x + s.callout_width < mouse.start || x > mouse.end,
                        "label {i} covers the mouse in {w}x{h}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_line_ends_inside_the_area_that_selects_its_button() {
        for (i, (x, y)) in ANCHORS.into_iter().enumerate() {
            let (left, top, w, h) = HIT_AREAS[i];
            assert!((left..left + w).contains(&x) && (top..top + h).contains(&y));
        }
    }
}
