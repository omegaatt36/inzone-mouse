//! The picture of the mouse on the stage: which angle, what is marked on it,
//! and where the labels around it go. The mouse itself comes from
//! `inzone-picture`; `portrait` keeps the pixels up to date.

use gpui_kit::{point, px, size, Bounds, Hsla, PathBuilder, Pixels, Point, Rgba, Size, Window};
use inzone_core::ids::Link;
use inzone_core::read::Model;
use inzone_picture::{linear, Camera, View, BLACK, ORANGE, V3};

use crate::theme::Roles;

pub const CALLOUT_HEIGHT: f32 = 56.;

const MIDDLE: usize = 2;
const SIDE1: usize = 3;
const SIDE2: usize = 4;

/// The angles to jump to. Dragging the mouse gives all the others.
pub const ANGLES: [(&str, Camera); 3] = [
    // About how it looks under the hand.
    (
        "Angled",
        Camera {
            yaw: -22.,
            pitch: 64.,
        },
    ),
    (
        "Top",
        Camera {
            yaw: 0.,
            pitch: 90.,
        },
    ),
    (
        "Side",
        Camera {
            yaw: -90.,
            pitch: 8.,
        },
    ),
];

/// Turns the mouse, keeping the eye above the table.
pub fn turned(from: Camera, yaw: f32, pitch: f32) -> Camera {
    Camera {
        yaw: (from.yaw + yaw).rem_euclid(360.),
        pitch: (from.pitch + pitch).clamp(0., 90.),
    }
}

pub fn same_angle(a: Camera, b: Camera) -> bool {
    a.pitch == b.pitch && (a.yaw - b.yaw).rem_euclid(360.) == 0.
}

/// What the picture has to show.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    /// Buttons with an edit that is not applied yet.
    pub pending: [bool; 5],
    /// Buttons held down in the button test.
    pub pressed: [bool; 5],
    pub led: Rgba,
    /// 0 to 100; 0 is off.
    pub led_brightness: u8,
    pub model: Model,
    pub link: Option<Link>,
    pub disconnected: bool,
    pub charging: bool,
    pub colors: Roles,
}

fn light(color: impl Into<Rgba>) -> V3 {
    let c = color.into();
    linear(c.r, c.g, c.b)
}

impl Look {
    /// The same in the painter's terms.
    pub fn paint(&self) -> inzone_picture::Look {
        let c = &self.colors;
        let mark = |i: usize| {
            let color = if self.pending[i] { c.pending } else { c.accent };
            let strength = if self.pressed[i] || self.selected == Some(i) {
                1.
            } else if self.pending[i] {
                0.75
            } else if self.hovered == Some(i) {
                0.5
            } else {
                0.
            };
            (light(color), strength)
        };
        inzone_picture::Look {
            paint: if self.model == Model::Fnatic {
                ORANGE
            } else {
                BLACK
            },
            pressed: self.pressed.map(|down| if down { 1. } else { 0. }),
            glow: std::array::from_fn(mark),
            led: light(self.led),
            led_on: f32::from(self.led_brightness.min(100)) / 100.,
            shadow: 0.55,
            cable: self.link == Some(Link::Wired),
        }
    }

    fn line_color(&self, i: usize) -> Hsla {
        if self.pending[i] {
            self.colors.pending
        } else if self.active(i) {
            self.colors.accent
        } else {
            self.colors.outline.opacity(0.85)
        }
    }

    fn active(&self, i: usize) -> bool {
        self.selected == Some(i) || self.hovered == Some(i) || self.pressed[i]
    }
}

fn dot(center: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    let bounds = Bounds::centered_at(center, size(px(radius * 2.), px(radius * 2.)));
    window.paint_quad(gpui_kit::fill(bounds, color).corner_radii(px(radius)));
}

fn paint_dongle_badge(area_origin: Point<Pixels>, look: &Look, window: &mut Window) {
    let c = &look.colors;
    let dongle = Bounds::from_corners(
        point(area_origin.x + px(24.), area_origin.y + px(14.)),
        point(area_origin.x + px(62.), area_origin.y + px(34.)),
    );
    window.paint_quad(
        gpui_kit::fill(dongle, c.dongle)
            .border_color(c.outline)
            .border_widths(px(1.))
            .corner_radii(px(5.)),
    );
    let usb_tip = Bounds::from_corners(
        point(area_origin.x + px(14.), area_origin.y + px(19.)),
        point(area_origin.x + px(25.), area_origin.y + px(29.)),
    );
    window.paint_quad(gpui_kit::fill(usb_tip, c.outline.opacity(0.55)).corner_radii(px(2.)));
    let indicator = point(area_origin.x + px(50.), area_origin.y + px(24.));
    let led_color = if look.disconnected {
        c.warning
    } else if look.charging {
        c.pending
    } else {
        gpui_kit::white().opacity(0.9)
    };
    dot(indicator, 3., led_color, window);
}

/// Where the middle of each button is on a square picture of side `side`.
pub fn buttons_on(side: f32, camera: Camera) -> [(f32, f32); 5] {
    // The painter counts in whole pixels, so ask for a large picture.
    const FINE: usize = 1000;
    let view = View::new(&camera, FINE, FINE);
    std::array::from_fn(|i| {
        let (x, y) = view.button(i);
        (x / FINE as f32 * side, y / FINE as f32 * side)
    })
}

/// Which buttons face the viewer.
pub fn facing(camera: Camera) -> [bool; 5] {
    let view = View::new(&camera, 1, 1);
    std::array::from_fn(|i| view.shows(i))
}

/// Where the picture and its five labels go in the area given to them. All
/// positions are relative to that area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageLayout {
    /// The picture is a square, so that turning the mouse needs no new layout.
    pub side: f32,
    pub origin: (f32, f32),
    pub callout_width: f32,
    /// Top left corners, in `BUTTONS` order.
    pub callouts: [(f32, f32); 5],
    /// Ends of the lines on the picture.
    ends: [(f32, f32); 5],
    pub facing: [bool; 5],
}

impl StageLayout {
    pub fn new(area: Size<Pixels>, camera: Camera) -> Self {
        const MARGIN: f32 = 24.;
        const LINE: f32 = 12.;
        const GAP: f32 = 10.;
        let (w, h) = (f32::from(area.width), f32::from(area.height));
        let callout_width = if w < 900. { 160. } else { 200. };
        let side = (h - 8.)
            .min(w - 2. * (MARGIN + callout_width + LINE))
            .clamp(200., 760.);
        let origin = ((w - side) / 2., (h - side) / 2.);
        let near = (origin.0 - LINE - callout_width).max(MARGIN);
        let far = (origin.0 + side + LINE).min(w - MARGIN - callout_width);
        let ends = buttons_on(side, camera).map(|(x, y)| (origin.0 + x, origin.1 + y));

        // The labels stand on the side their button is on, in the same order
        // from top to bottom, so that the lines do not cross.
        let mut order = [0, 1, 2, 3, 4];
        order.sort_by(|&a, &b| ends[a].0.total_cmp(&ends[b].0));
        let thumbs = (ends[SIDE1].0 + ends[SIDE2].0) / 2.;
        let split = if thumbs <= w / 2. { 3 } else { 2 };
        let mut callouts = [(0., 0.); 5];
        stack(&mut order[..split], &ends, h, near, GAP, &mut callouts);
        stack(&mut order[split..], &ends, h, far, GAP, &mut callouts);
        Self {
            side,
            origin,
            callout_width,
            callouts,
            ends,
            facing: facing(camera),
        }
    }

    fn line(&self, i: usize) -> [(f32, f32); 3] {
        let (x, y) = self.callouts[i];
        let y = y + CALLOUT_HEIGHT / 2.;
        let end = self.ends[i];
        if x < self.origin.0 + self.side / 2. {
            let from = x + self.callout_width;
            [(from, y), (from + 20., y), end]
        } else {
            [(x, y), (x - 20., y), end]
        }
    }

    /// The lines from the labels, drawn over the picture.
    pub fn paint(&self, area: Point<Pixels>, look: &Look, window: &mut Window) {
        let at = |(x, y): (f32, f32)| point(area.x + px(x), area.y + px(y));
        if look.link == Some(Link::Dongle) {
            paint_dongle_badge(area, look, window);
        }
        for i in 0..self.callouts.len() {
            let active = look.active(i);
            // A line to the far side of the mouse stays, but fainter.
            let color = if self.facing[i] {
                look.line_color(i)
            } else {
                look.line_color(i).opacity(0.35)
            };
            let width = if active || look.pending[i] { 2.2 } else { 1.2 };
            let bends = self.line(i);
            let mut path = PathBuilder::stroke(px(width));
            path.move_to(at(bends[0]));
            path.line_to(at(bends[1]));
            path.line_to(at(bends[2]));
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
            if active {
                dot(at(bends[2]), 5.5, color.opacity(0.28), window);
            }
            dot(at(bends[2]), if active { 4. } else { 3.2 }, color, window);
        }
    }
}

/// Puts a column of labels next to their buttons, apart and inside `height`.
fn stack(
    column: &mut [usize],
    ends: &[(f32, f32); 5],
    height: f32,
    x: f32,
    gap: f32,
    callouts: &mut [(f32, f32); 5],
) {
    const EDGE: f32 = 8.;
    let step = CALLOUT_HEIGHT + gap;
    // The wheel sits between the main buttons. Its label goes above theirs,
    // which keeps its line off them.
    let level = |i: usize| ends[i].1 - if i == MIDDLE { 48. } else { 0. };
    column.sort_by(|&a, &b| level(a).total_cmp(&level(b)));
    let last = height - EDGE - CALLOUT_HEIGHT;
    let mut y = EDGE;
    for (n, &i) in column.iter().enumerate() {
        let below = (column.len() - 1 - n) as f32 * step;
        let top = (level(i) - CALLOUT_HEIGHT / 2.).max(y).min(last - below);
        callouts[i] = (x, top);
        y = top + step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_stay_inside_apart_and_off_the_picture_at_every_angle() {
        for w in [660., 760., 1010., 1600.] {
            for h in [380., 480., 640., 1100.] {
                for yaw in (0..360).step_by(15) {
                    for pitch in [0., 8., 45., 64., 90.] {
                        let camera = Camera {
                            yaw: yaw as f32,
                            pitch,
                        };
                        let s = StageLayout::new(size(px(w), px(h)), camera);
                        let what = format!("{w}x{h}, yaw {yaw}, pitch {pitch}");
                        for (i, &(x, y)) in s.callouts.iter().enumerate() {
                            assert!(
                                x >= 0.
                                    && y >= 0.
                                    && x + s.callout_width <= w
                                    && y + CALLOUT_HEIGHT <= h,
                                "label {i} at {x},{y} in {what}"
                            );
                            assert!(
                                x + s.callout_width <= s.origin.0 || x >= s.origin.0 + s.side,
                                "label {i} covers the picture in {what}"
                            );
                            for (j, &(ox, oy)) in s.callouts.iter().enumerate().skip(i + 1) {
                                assert!(
                                    ox != x || (oy - y).abs() >= CALLOUT_HEIGHT,
                                    "labels {i} and {j} overlap in {what}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn labels_stand_on_the_side_of_their_button() {
        let area = size(px(1010.), px(640.));
        let [angled, top, side] = ANGLES.map(|(_, camera)| StageLayout::new(area, camera));
        for s in [angled, top] {
            let left = |i: usize| s.callouts[i].0 < 400.;
            assert_eq!([0, 1, 2, 3, 4].map(left), [true, false, false, true, true]);
            // The front thumb button above the rear one.
            assert!(s.callouts[SIDE2].1 < s.callouts[SIDE1].1);
        }
        assert_eq!(side.facing, [true, false, true, true, true]);
    }

    #[test]
    fn turning_wraps_around_and_stays_above_the_table() {
        let [(_, angled), (_, top), _] = ANGLES;
        assert!(same_angle(turned(angled, 360., 0.), angled));
        assert!(!same_angle(angled, top));
        assert_eq!(turned(top, 0., 40.).pitch, 90.);
        assert_eq!(turned(top, 0., -400.).pitch, 0.);
    }

    #[test]
    fn an_unsaved_edit_outranks_the_accent_and_an_idle_button_is_plain() {
        let mut look = Look {
            selected: Some(4),
            hovered: Some(1),
            pending: [false; 5],
            pressed: [false; 5],
            led: gpui_kit::rgb(0xff0000),
            led_brightness: 50,
            model: Model::Standard,
            link: Some(Link::Dongle),
            disconnected: false,
            charging: false,
            colors: Roles::light(),
        };
        let accent = light(look.colors.accent);
        let p = look.paint();
        assert_eq!(p.glow[4], (accent, 1.));
        assert_eq!(p.glow[1].0, accent);
        assert_eq!(p.glow[0].1, 0.);
        assert_eq!(p.led_on, 0.5);
        assert!(!p.cable);
        look.pending[4] = true;
        look.link = Some(Link::Wired);
        let p = look.paint();
        assert_eq!(p.glow[4], (light(look.colors.pending), 1.));
        assert!(p.cable);
    }
}
