//! Clean-room vector illustration of the Sony INZONE Mouse-A (top and left
//! profile views), modeled after its physical 119.8 x 64.2 mm (1.87:1)
//! silhouette, front-slit LED, recessed treaded wheel, U-shaped primary button
//! seam, and left-flank side buttons.
//!
//! No Sony images, logos, or proprietary assets are embedded here.

use gpui_kit::{
    linear_color_stop, linear_gradient, point, px, size, Background, Bounds, Hsla, PathBuilder,
    Pixels, Point, Size, Window,
};
use inzone_core::ids::Link;
use inzone_core::read::Model;

use crate::theme::Roles;

pub const ART: (f32, f32) = (280., 480.);
pub const SIDE_ART: (f32, f32) = (460., 220.);
pub const CALLOUT_HEIGHT: f32 = 56.;

const LEFT: usize = 0;
const RIGHT: usize = 1;
const MIDDLE: usize = 2;
const SIDE1: usize = 3;
const SIDE2: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseAngle {
    #[default]
    Top,
    Side,
}

/// Top-view click hit areas in `BUTTONS` order (x, y, width, height).
pub const HIT_AREAS: [(f32, f32, f32, f32); 5] = [
    (28., 24., 111., 202.),
    (141., 24., 111., 202.),
    (121., 74., 38., 92.),
    (6., 238., 34., 68.),
    (6., 168., 34., 68.),
];

/// Side-view click hit areas in `BUTTONS` order (x, y, width, height).
/// The right button sits on the far side of the shell and has an empty area.
pub const SIDE_HIT_AREAS: [(f32, f32, f32, f32); 5] = [
    (34., 56., 162., 96.),
    (0., 0., 0., 0.),
    (88., 82., 72., 34.),
    (224., 98., 68., 38.),
    (154., 100., 68., 38.),
];

/// Where a leader line ends on the top-view mouse.
const ANCHORS: [(f32, f32); 5] = [
    (84., 122.),
    (196., 122.),
    (140., 86.),
    (22., 272.),
    (22., 202.),
];

/// Where a leader line ends on the side-view mouse.
const SIDE_ANCHORS: [(f32, f32); 5] = [
    (105., 118.),
    (195., 66.),
    (124., 92.),
    (258., 116.),
    (188., 119.),
];

enum Op {
    M(f32, f32),
    L(f32, f32),
    /// Control 1, control 2, end.
    C(f32, f32, f32, f32, f32, f32),
}
use Op::{C, L, M};

/// Top-view body shell: spans x=26..254 (228), y=24..450 (426) -> 1.868:1 ratio.
const BODY: &[Op] = &[
    M(140., 24.),
    C(196., 24., 234., 36., 244., 72.),
    C(252., 102., 249., 160., 246., 204.),
    C(243., 236., 242., 262., 248., 302.),
    C(256., 350., 254., 392., 230., 422.),
    C(208., 446., 178., 450., 140., 450.),
    C(102., 450., 72., 446., 50., 422.),
    C(26., 392., 24., 350., 32., 302.),
    C(38., 262., 37., 236., 34., 204.),
    C(31., 160., 28., 102., 36., 72.),
    C(46., 36., 84., 24., 140., 24.),
];

/// Subtle palm-dome highlight shape for matte polymer depth.
const PALM_HIGHLIGHT: &[Op] = &[
    M(140., 252.),
    C(186., 252., 216., 284., 218., 334.),
    C(220., 380., 190., 416., 140., 416.),
    C(90., 416., 60., 380., 62., 334.),
    C(64., 284., 94., 252., 140., 252.),
];

/// Left & Right main buttons terminating in the Mouse-A's wide U-shaped seam.
const SHAPES: [&[Op]; 5] = [
    // Left main button
    &[
        M(135., 25.),
        C(84., 26., 48., 38., 38., 72.),
        C(32., 98., 33., 148., 36., 184.),
        C(42., 214., 72., 225., 116., 226.),
        L(139., 226.),
        L(139., 166.),
        L(123., 166.),
        L(123., 74.),
        L(135., 74.),
    ],
    // Right main button
    &[
        M(145., 25.),
        C(196., 26., 232., 38., 242., 72.),
        C(248., 98., 247., 148., 244., 184.),
        C(238., 214., 208., 225., 164., 226.),
        L(141., 226.),
        L(141., 166.),
        L(157., 166.),
        L(157., 74.),
        L(145., 74.),
    ],
    // Scroll wheel (24 x 76 cylindrical pill inside the recess)
    &[
        M(128., 90.),
        C(128., 82., 152., 82., 152., 90.),
        L(152., 150.),
        C(152., 158., 128., 158., 128., 150.),
    ],
    // Side 1 (rear / Back): y=240..304
    &[
        M(36., 240.),
        L(27., 240.),
        C(22., 240., 20., 244., 20., 250.),
        L(22., 296.),
        C(22., 301., 25., 304., 30., 304.),
        L(35., 304.),
    ],
    // Side 2 (front / Forward): y=170..234, straddling the main button seam
    &[
        M(34., 170.),
        L(25., 170.),
        C(20., 170., 18., 174., 18., 180.),
        L(19., 225.),
        C(19., 231., 22., 234., 27., 234.),
        L(36., 234.),
    ],
];

/// The recessed well housing the scroll wheel.
const WELL: &[Op] = &[
    M(123., 82.),
    C(123., 73., 157., 73., 157., 82.),
    L(157., 158.),
    C(157., 167., 123., 167., 123., 158.),
];

/// Front center bridge seam segment above the LED slit.
const CENTER_BRIDGE: &[Op] = &[M(135., 25.), L(145., 25.), L(145., 74.), L(135., 74.)];

/// Center of the front-slit LED above the scroll wheel.
const LED_CENTER: (f32, f32) = (140., 56.);

/// Left-side profile silhouette (nose on left, tail on right).
const SIDE_BODY: &[Op] = &[
    M(38., 160.),
    C(34., 150., 40., 138., 58., 126.),
    C(92., 104., 144., 74., 202., 58.),
    C(246., 46., 292., 50., 336., 70.),
    C(378., 89., 408., 122., 424., 164.),
    C(428., 174., 422., 184., 410., 184.),
    L(58., 184.),
    C(44., 184., 38., 176., 40., 166.),
    C(41., 162., 42., 160., 38., 160.),
];

const SIDE_SKIRT: &[Op] = &[M(46., 173.), L(418., 173.), L(414., 184.), L(54., 184.)];

const SIDE_LEFT_BTN: &[Op] = &[
    M(38., 152.),
    C(42., 138., 58., 124., 94., 104.),
    C(130., 84., 166., 68., 196., 59.),
    C(196., 84., 172., 106., 122., 128.),
    C(84., 144., 54., 152., 38., 152.),
];

const SIDE_WHEEL: &[Op] = &[
    M(92., 106.),
    C(104., 82., 142., 78., 156., 96.),
    C(136., 104., 112., 112., 92., 106.),
];

const SIDE_BTN_FRONT: &[Op] = &[
    M(156., 126.),
    C(156., 118., 162., 112., 172., 109.),
    L(210., 102.),
    C(216., 101., 219., 105., 219., 111.),
    L(219., 119.),
    C(219., 123., 215., 126., 208., 128.),
    L(164., 135.),
    C(158., 136., 156., 132., 156., 126.),
];

const SIDE_BTN_REAR: &[Op] = &[
    M(226., 110.),
    C(226., 104., 230., 100., 238., 100.),
    L(274., 102.),
    C(283., 103., 288., 108., 288., 116.),
    C(288., 123., 283., 127., 274., 127.),
    L(234., 126.),
    C(228., 126., 226., 122., 226., 116.),
];

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub selected: usize,
    pub hovered: Option<usize>,
    /// Buttons with an edit that is not applied yet.
    pub pending: [bool; 5],
    /// Buttons physically depressed in live test mode.
    pub pressed: [bool; 5],
    pub led: Hsla,
    pub led_on: bool,
    pub led_brightness: u8,
    pub model: Model,
    pub link: Option<Link>,
    pub disconnected: bool,
    pub charging: bool,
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

fn trace_open(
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
    path.build().ok()
}

fn fill_bg(ops: &[Op], origin: Point<Pixels>, scale: f32, bg: Background, window: &mut Window) {
    if let Some(path) = trace(PathBuilder::fill(), ops, origin, scale) {
        window.paint_path(path, bg);
    }
}

fn stroke_path(
    ops: &[Op],
    origin: Point<Pixels>,
    scale: f32,
    stroke: Hsla,
    width: f32,
    closed: bool,
    window: &mut Window,
) {
    let built = if closed {
        trace(PathBuilder::stroke(px(width)), ops, origin, scale)
    } else {
        trace_open(PathBuilder::stroke(px(width)), ops, origin, scale)
    };
    if let Some(path) = built {
        window.paint_path(path, stroke);
    }
}

fn shell_palette(look: &Look) -> (Hsla, Hsla, Hsla, Hsla) {
    let c = &look.colors;
    let alpha = if look.disconnected { 0.45 } else { 1. };
    if look.model == Model::Fnatic {
        (
            c.fnatic_hi.opacity(alpha),
            c.fnatic_lo.opacity(alpha),
            c.fnatic_button_hi.opacity(alpha),
            c.fnatic_button_lo.opacity(alpha),
        )
    } else {
        (
            c.mouse_shell_hi.opacity(alpha),
            c.mouse_shell_lo.opacity(alpha),
            c.mouse_button_hi.opacity(alpha),
            c.mouse_button_lo.opacity(alpha),
        )
    }
}

fn button_paint(i: usize, look: &Look, btn_hi: Hsla, btn_lo: Hsla) -> (Background, Hsla, f32) {
    let c = &look.colors;
    let alpha = if look.disconnected { 0.45 } else { 1. };
    let selected = look.selected == i;
    let hovered = look.hovered == Some(i);
    let pending = look.pending[i];
    let pressed = look.pressed[i];
    if pressed {
        return (c.accent.opacity(0.85 * alpha).into(), c.accent_text, 2.4);
    }
    if selected {
        if pending {
            return (
                linear_gradient(
                    180.,
                    linear_color_stop(c.pending_fill.opacity(alpha), 0.),
                    linear_color_stop(c.pending.opacity(0.55 * alpha), 1.),
                ),
                c.pending,
                2.2,
            );
        }
        return (
            linear_gradient(
                180.,
                linear_color_stop(c.accent_fill.opacity(alpha), 0.),
                linear_color_stop(c.accent.opacity(0.55 * alpha), 1.),
            ),
            c.accent,
            2.2,
        );
    }
    let bg = if hovered {
        linear_gradient(
            180.,
            linear_color_stop(btn_hi.opacity(0.95), 0.),
            linear_color_stop(c.accent.opacity(0.32 * alpha), 1.),
        )
    } else {
        linear_gradient(
            180.,
            linear_color_stop(btn_hi, 0.),
            linear_color_stop(btn_lo, 1.),
        )
    };
    let stroke = if pending {
        c.pending
    } else if hovered {
        c.accent
    } else {
        c.mouse_well.opacity(alpha)
    };
    let width = if pending || hovered { 1.8 } else { 1.3 };
    (bg, stroke, width)
}

fn dot(center: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    let bounds = Bounds::centered_at(center, size(px(radius * 2.), px(radius * 2.)));
    window.paint_quad(gpui_kit::fill(bounds, color).corner_radii(px(radius)));
}

fn paint_led_slit(origin: Point<Pixels>, scale: f32, look: &Look, window: &mut Window) {
    let center = point(
        origin.x + px(LED_CENTER.0 * scale),
        origin.y + px(LED_CENTER.1 * scale),
    );
    let c = &look.colors;
    // Recessed dark lens bezel
    let bezel = Bounds::centered_at(center, size(px(20. * scale), px(8.5 * scale)));
    window.paint_quad(gpui_kit::fill(bezel, c.mouse_well).corner_radii(px(4. * scale)));
    let slit_w = 15. * scale;
    let slit_h = 4.2 * scale;
    if look.led_on && !look.disconnected {
        let strength = (f32::from(look.led_brightness) / 100.).clamp(0.08, 1.);
        // Concentric soft bloom layers
        for (grow, alpha) in [(16., 0.14), (10., 0.24), (5., 0.42)] {
            let bloom = Bounds::centered_at(
                center,
                size(px(slit_w + grow * scale), px(slit_h + grow * scale)),
            );
            window.paint_quad(
                gpui_kit::fill(bloom, look.led.opacity(alpha * strength))
                    .corner_radii(px((slit_h + grow * scale) / 2.)),
            );
        }
        let core = Bounds::centered_at(center, size(px(slit_w), px(slit_h)));
        window.paint_quad(
            gpui_kit::fill(core, look.led.opacity(0.65 + 0.35 * strength))
                .corner_radii(px(slit_h / 2.)),
        );
        if look.led_brightness >= 40 {
            let hot = Bounds::centered_at(center, size(px(slit_w * 0.68), px(slit_h * 0.45)));
            window.paint_quad(
                gpui_kit::fill(hot, gpui_kit::white().opacity(0.45 * strength))
                    .corner_radii(px(slit_h / 4.)),
            );
        }
    } else {
        // Unlit dark glass lens
        let unlit = Bounds::centered_at(center, size(px(slit_w), px(slit_h)));
        window.paint_quad(
            gpui_kit::fill(unlit, c.outline.opacity(0.28)).corner_radii(px(slit_h / 2.)),
        );
    }
}

fn paint_cable_top(origin: Point<Pixels>, scale: f32, look: &Look, window: &mut Window) {
    let c = &look.colors;
    let alpha = if look.disconnected { 0.45 } else { 1. };
    let collar = Bounds::from_corners(
        point(origin.x + px(131. * scale), origin.y + px(8. * scale)),
        point(origin.x + px(149. * scale), origin.y + px(27. * scale)),
    );
    window.paint_quad(
        gpui_kit::fill(collar, c.mouse_shell_lo.opacity(alpha))
            .border_color(c.outline.opacity(0.45))
            .border_widths(px(1.))
            .corner_radii(px(3. * scale)),
    );
    let wire = [
        M(140., 8.),
        C(140., -14., 154., -22., 178., -26.),
        C(204., -30., 224., -32., 240., -36.),
    ];
    stroke_path(
        &wire,
        origin,
        scale,
        c.mouse_shell_lo.opacity(alpha),
        (5.5 * scale).max(2.5),
        false,
        window,
    );
    stroke_path(
        &wire,
        origin,
        scale,
        c.outline.opacity(0.35 * alpha),
        1.,
        false,
        window,
    );
}

fn paint_dongle_badge(area_origin: Point<Pixels>, look: &Look, window: &mut Window) {
    let c = &look.colors;
    let dongle = Bounds::from_corners(
        point(area_origin.x + px(24.), area_origin.y + px(54.)),
        point(area_origin.x + px(62.), area_origin.y + px(74.)),
    );
    window.paint_quad(
        gpui_kit::fill(dongle, c.mouse_shell_lo)
            .border_color(c.outline)
            .border_widths(px(1.))
            .corner_radii(px(5.)),
    );
    let usb_tip = Bounds::from_corners(
        point(area_origin.x + px(14.), area_origin.y + px(59.)),
        point(area_origin.x + px(25.), area_origin.y + px(69.)),
    );
    window.paint_quad(gpui_kit::fill(usb_tip, c.outline.opacity(0.55)).corner_radii(px(2.)));
    let indicator = point(area_origin.x + px(50.), area_origin.y + px(64.));
    let led_color = if look.disconnected {
        c.warning
    } else if look.charging {
        c.pending
    } else {
        gpui_kit::white().opacity(0.9)
    };
    dot(indicator, 3., led_color, window);
}

/// Draws the top-view Mouse-A with its top-left corner at `origin`.
pub fn paint_mouse(origin: Point<Pixels>, scale: f32, look: &Look, window: &mut Window) {
    let c = &look.colors;
    let (shell_hi, shell_lo, btn_hi, btn_lo) = shell_palette(look);
    let alpha = if look.disconnected { 0.45 } else { 1. };

    if look.link == Some(Link::Wired) {
        paint_cable_top(origin, scale, look, window);
    }

    // Grounded contact drop shadow (three soft offset layers)
    for (dy, spread, a) in [(16., 1.03, 0.35), (9., 1.015, 0.50), (4., 1.005, 0.65)] {
        let shadow_origin = point(
            origin.x - px(ART.0 * (spread - 1.) * 0.5 * scale),
            origin.y + px(dy * scale),
        );
        fill_bg(
            BODY,
            shadow_origin,
            scale * spread,
            c.mouse_shadow.opacity(a * alpha).into(),
            window,
        );
    }

    // Outer matte shell
    fill_bg(
        BODY,
        origin,
        scale,
        linear_gradient(
            165.,
            linear_color_stop(shell_hi, 0.12),
            linear_color_stop(shell_lo, 0.94),
        ),
        window,
    );
    // Soft palm dome sheen
    fill_bg(
        PALM_HIGHLIGHT,
        origin,
        scale,
        linear_gradient(
            180.,
            linear_color_stop(gpui_kit::white().opacity(0.08 * alpha), 0.),
            linear_color_stop(gpui_kit::transparent_black(), 1.),
        ),
        window,
    );
    stroke_path(
        BODY,
        origin,
        scale,
        c.outline.opacity(0.75 * alpha),
        1.4,
        true,
        window,
    );

    // Center front bridge housing the LED slit
    fill_bg(
        CENTER_BRIDGE,
        origin,
        scale,
        linear_gradient(
            180.,
            linear_color_stop(shell_hi, 0.),
            linear_color_stop(c.mouse_well.opacity(alpha), 1.),
        ),
        window,
    );

    // Side buttons first so they tuck cleanly under the left shell flank
    for i in [SIDE1, SIDE2] {
        let press_offset = if look.pressed[i] { 2. * scale } else { 0. };
        let o = point(origin.x + px(press_offset), origin.y);
        let (bg, stroke, width) = button_paint(i, look, btn_hi, btn_lo);
        fill_bg(SHAPES[i], o, scale, bg, window);
        stroke_path(SHAPES[i], o, scale, stroke, width, true, window);
    }

    // Primary Left & Right buttons
    for i in [LEFT, RIGHT] {
        let press_dy = if look.pressed[i] { 1.8 * scale } else { 0. };
        let o = point(origin.x, origin.y + px(press_dy));
        let (bg, stroke, width) = button_paint(i, look, btn_hi, btn_lo);
        fill_bg(SHAPES[i], o, scale, bg, window);
        stroke_path(SHAPES[i], o, scale, stroke, width, true, window);
    }

    // Recessed scroll wheel well
    fill_bg(
        WELL,
        origin,
        scale,
        c.mouse_well.opacity(alpha).into(),
        window,
    );
    stroke_path(
        WELL,
        origin,
        scale,
        c.outline.opacity(0.45 * alpha),
        1.,
        true,
        window,
    );

    // Scroll wheel with cylindrical shading and 11 rubber treads
    let wheel_dy = if look.pressed[MIDDLE] {
        1.6 * scale
    } else {
        0.
    };
    let wo = point(origin.x, origin.y + px(wheel_dy));
    let (wheel_bg, wheel_stroke, wheel_width) = button_paint(
        MIDDLE,
        look,
        c.mouse_shell_hi.opacity(alpha),
        c.mouse_well.opacity(alpha),
    );
    let wheel_fill = if look.selected == MIDDLE || look.pending[MIDDLE] || look.pressed[MIDDLE] {
        wheel_bg
    } else {
        linear_gradient(
            180.,
            linear_color_stop(c.mouse_well.opacity(alpha), 0.),
            linear_color_stop(c.mouse_shell_hi.opacity(alpha), 0.5),
        )
    };
    fill_bg(SHAPES[MIDDLE], wo, scale, wheel_fill, window);
    for tread in 0..11 {
        let y = 89. + tread as f32 * 6.2;
        let line = [M(130., y), L(150., y)];
        stroke_path(
            &line,
            wo,
            scale,
            c.mouse_tread.opacity(0.85 * alpha),
            (1.6 * scale).max(1.),
            false,
            window,
        );
    }
    stroke_path(
        SHAPES[MIDDLE],
        wo,
        scale,
        wheel_stroke,
        wheel_width,
        true,
        window,
    );

    // Front-slit status LED
    paint_led_slit(origin, scale, look, window);
}

/// Draws the left-side profile view of the Mouse-A inside a 460 x 220 space.
pub fn paint_mouse_side(origin: Point<Pixels>, scale: f32, look: &Look, window: &mut Window) {
    let c = &look.colors;
    let (shell_hi, shell_lo, btn_hi, btn_lo) = shell_palette(look);
    let alpha = if look.disconnected { 0.45 } else { 1. };

    // Ground contact shadow ellipse
    let shadow_bounds = Bounds::from_corners(
        point(origin.x + px(48. * scale), origin.y + px(181. * scale)),
        point(origin.x + px(418. * scale), origin.y + px(198. * scale)),
    );
    window.paint_quad(
        gpui_kit::fill(shadow_bounds, c.mouse_shadow.opacity(0.75 * alpha))
            .corner_radii(px(10. * scale)),
    );

    if look.link == Some(Link::Wired) {
        let wire = [M(40., 162.), C(16., 162., 6., 158., -16., 146.)];
        stroke_path(
            &wire,
            origin,
            scale,
            c.mouse_shell_lo.opacity(alpha),
            (5. * scale).max(2.5),
            false,
            window,
        );
    }

    // Protruding notched scroll wheel peeking over the nose slope
    let wheel_dy = if look.pressed[MIDDLE] {
        1.5 * scale
    } else {
        0.
    };
    let wo = point(origin.x, origin.y + px(wheel_dy));
    let (wheel_bg, wheel_stroke, wheel_width) = button_paint(MIDDLE, look, btn_hi, btn_lo);
    fill_bg(SIDE_WHEEL, wo, scale, wheel_bg, window);
    for t in 0..8 {
        let x = 100. + t as f32 * 6.8;
        let y = 89. + (t as f32 - 3.5).abs() * 1.1;
        stroke_path(
            &[M(x, y), L(x + 1.5, y + 6.)],
            wo,
            scale,
            c.mouse_tread.opacity(0.9 * alpha),
            (1.4 * scale).max(1.),
            false,
            window,
        );
    }
    stroke_path(
        SIDE_WHEEL,
        wo,
        scale,
        wheel_stroke,
        wheel_width,
        true,
        window,
    );

    // Main profile shell
    fill_bg(
        SIDE_BODY,
        origin,
        scale,
        linear_gradient(
            175.,
            linear_color_stop(shell_hi, 0.1),
            linear_color_stop(shell_lo, 0.92),
        ),
        window,
    );
    fill_bg(
        SIDE_SKIRT,
        origin,
        scale,
        c.mouse_well.opacity(0.65 * alpha).into(),
        window,
    );
    stroke_path(
        SIDE_BODY,
        origin,
        scale,
        c.outline.opacity(0.75 * alpha),
        1.4,
        true,
        window,
    );

    // Front-left primary button seam
    let left_dy = if look.pressed[LEFT] { 1.6 * scale } else { 0. };
    let lo = point(origin.x, origin.y + px(left_dy));
    let (lbg, lstroke, lwidth) = button_paint(LEFT, look, btn_hi, btn_lo);
    fill_bg(SIDE_LEFT_BTN, lo, scale, lbg, window);
    stroke_path(SIDE_LEFT_BTN, lo, scale, lstroke, lwidth, true, window);

    // Side buttons (front = SIDE2, rear = SIDE1)
    for (i, ops) in [(SIDE2, SIDE_BTN_FRONT), (SIDE1, SIDE_BTN_REAR)] {
        let press_dy = if look.pressed[i] { 1.4 * scale } else { 0. };
        let so = point(origin.x, origin.y + px(press_dy));
        let (bg, stroke, width) = button_paint(i, look, btn_hi, btn_lo);
        fill_bg(ops, so, scale, bg, window);
        stroke_path(ops, so, scale, stroke, width, true, window);
    }

    // Subtle LED hint along front slope
    if look.led_on && !look.disconnected {
        let led_pt = point(origin.x + px(70. * scale), origin.y + px(117. * scale));
        let strength = (f32::from(look.led_brightness) / 100.).clamp(0.1, 1.);
        dot(
            led_pt,
            5. * scale,
            look.led.opacity(0.35 * strength),
            window,
        );
        dot(led_pt, 2.2 * scale, look.led.opacity(strength), window);
    }
}

/// Where the picture and its five labels go in the area given to them. All
/// positions are relative to that area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageLayout {
    pub angle: MouseAngle,
    pub scale: f32,
    pub origin: (f32, f32),
    pub callout_width: f32,
    /// Top left corners, in `BUTTONS` order.
    pub callouts: [(f32, f32); 5],
}

impl StageLayout {
    pub fn new_for(area: Size<Pixels>, angle: MouseAngle) -> Self {
        match angle {
            MouseAngle::Top => Self::top(area),
            MouseAngle::Side => Self::side(area),
        }
    }

    fn top(area: Size<Pixels>) -> Self {
        const MARGIN: f32 = 24.;
        const LINE: f32 = 40.;
        const GAP: f32 = 10.;
        let (w, h) = (f32::from(area.width), f32::from(area.height));
        let callout_width = if w < 900. { 160. } else { 200. };
        let top = CALLOUT_HEIGHT / 2. + 24.;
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
            angle: MouseAngle::Top,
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

    fn side(area: Size<Pixels>) -> Self {
        const MARGIN: f32 = 24.;
        const GAP: f32 = 12.;
        let (w, h) = (f32::from(area.width), f32::from(area.height));
        let callout_width = if w < 900. { 120. } else { 150. };
        let top_row = MARGIN + 8.;
        let bottom_row = (h - MARGIN - CALLOUT_HEIGHT).max(top_row + CALLOUT_HEIGHT + 120.);
        let mid_h = (bottom_row - top_row - CALLOUT_HEIGHT - 24.).max(80.);
        let scale = ((w - 2. * MARGIN) / SIDE_ART.0)
            .min(mid_h / SIDE_ART.1)
            .clamp(0.45, 1.15);
        let x = (w - SIDE_ART.0 * scale) / 2.;
        let y = top_row + CALLOUT_HEIGHT + 12. + ((mid_h - SIDE_ART.1 * scale) / 2.).max(0.);
        // Three callouts across top (Left, Middle, Right), two across bottom (Side 2, Side 1).
        let top_span = callout_width * 3. + GAP * 2.;
        let top_x = (w - top_span) / 2.;
        let bot_span = callout_width * 2. + GAP;
        let bot_x = (w - bot_span) / 2.;
        Self {
            angle: MouseAngle::Side,
            scale,
            origin: (x, y),
            callout_width,
            callouts: [
                (top_x, top_row),
                (top_x + (callout_width + GAP) * 2., top_row),
                (top_x + callout_width + GAP, top_row),
                (bot_x + callout_width + GAP, bottom_row),
                (bot_x, bottom_row),
            ],
        }
    }

    fn line(&self, i: usize) -> [(f32, f32); 3] {
        let (x, y) = self.callouts[i];
        match self.angle {
            MouseAngle::Top => {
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
            MouseAngle::Side => {
                let end = (
                    self.origin.0 + SIDE_ANCHORS[i].0 * self.scale,
                    self.origin.1 + SIDE_ANCHORS[i].1 * self.scale,
                );
                let cx = x + self.callout_width / 2.;
                let start_y = if i == SIDE1 || i == SIDE2 {
                    y
                } else {
                    y + CALLOUT_HEIGHT
                };
                [(cx, start_y), (cx, (start_y + end.1) / 2.), end]
            }
        }
    }

    pub fn hit_areas(&self) -> [(f32, f32, f32, f32); 5] {
        match self.angle {
            MouseAngle::Top => HIT_AREAS,
            MouseAngle::Side => SIDE_HIT_AREAS,
        }
    }

    pub fn paint(&self, area: Point<Pixels>, look: &Look, window: &mut Window) {
        let at = |(x, y): (f32, f32)| point(area.x + px(x), area.y + px(y));
        if look.link == Some(Link::Dongle) {
            paint_dongle_badge(area, look, window);
        }
        match self.angle {
            MouseAngle::Top => paint_mouse(at(self.origin), self.scale, look, window),
            MouseAngle::Side => paint_mouse_side(at(self.origin), self.scale, look, window),
        }
        for i in 0..self.callouts.len() {
            let active = look.selected == i || look.hovered == Some(i) || look.pressed[i];
            let color = if look.pending[i] {
                look.colors.pending
            } else if active {
                look.colors.accent
            } else {
                look.colors.outline.opacity(0.85)
            };
            let stroke_w = if active || look.pending[i] { 2.2 } else { 1.2 };
            let bends = self.line(i);
            let mut path = PathBuilder::stroke(px(stroke_w));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(w: f32, h: f32, angle: MouseAngle) -> StageLayout {
        StageLayout::new_for(size(px(w), px(h)), angle)
    }

    #[test]
    fn labels_stay_inside_and_apart_at_every_wide_size() {
        for w in [660., 760., 1010., 1600.] {
            for h in [380., 480., 640., 1100.] {
                let s = stage(w, h, MouseAngle::Top);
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
    fn side_view_labels_stay_inside_and_do_not_overlap() {
        for w in [660., 760., 1010., 1600.] {
            for h in [380., 480., 640., 1100.] {
                let s = stage(w, h, MouseAngle::Side);
                for (i, &(x, y)) in s.callouts.iter().enumerate() {
                    let fits =
                        x >= 0. && y >= 0. && x + s.callout_width <= w && y + CALLOUT_HEIGHT <= h;
                    assert!(fits, "side label {i} at {x},{y} in {w}x{h}");
                    for (j, &(ox, oy)) in s.callouts.iter().enumerate().skip(i + 1) {
                        let horiz = x + s.callout_width <= ox || ox + s.callout_width <= x;
                        let vert = y + CALLOUT_HEIGHT <= oy || oy + CALLOUT_HEIGHT <= y;
                        assert!(horiz || vert, "side labels {i} and {j} overlap in {w}x{h}");
                    }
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
        for (i, (x, y)) in SIDE_ANCHORS.into_iter().enumerate() {
            if i == RIGHT {
                // Far side of the mouse in side view.
                continue;
            }
            let (left, top, w, h) = SIDE_HIT_AREAS[i];
            assert!(
                (left..left + w).contains(&x) && (top..top + h).contains(&y),
                "side anchor {i} at {x},{y} outside {:?}",
                SIDE_HIT_AREAS[i]
            );
        }
    }
}
