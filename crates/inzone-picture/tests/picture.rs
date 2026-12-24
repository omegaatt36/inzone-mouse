use inzone_picture::{linear, v3, Camera, Frame, Look, Painter, Quality, View, BLACK, ORANGE};

const TOP: Camera = Camera {
    yaw: 0.,
    pitch: 90.,
};
const LEFT_SIDE: Camera = Camera {
    yaw: 270.,
    pitch: 8.,
};
const W: usize = 300;
const H: usize = 300;

fn plain() -> Look {
    Look {
        paint: BLACK,
        pressed: [0.; 5],
        glow: [(v3(0., 0., 0.), 0.); 5],
        led: linear(1., 1., 1.),
        led_on: 0.,
        shadow: 0.,
        cable: false,
    }
}

fn paint(camera: &Camera, look: &Look, quality: Quality) -> Frame {
    Painter::new().paint(W, H, camera, look, quality, 2)
}

/// First and last column and row with something in them.
fn extent(f: &Frame) -> (usize, usize, usize, usize) {
    let (mut l, mut r, mut t, mut b) = (W, 0, H, 0);
    for (i, p) in f.pixels.chunks(4).enumerate() {
        if p[3] > 127 {
            let (x, y) = (i % W, i / W);
            (l, r, t, b) = (l.min(x), r.max(x), t.min(y), b.max(y));
        }
    }
    (l, r, t, b)
}

fn pixel(f: &Frame, (x, y): (f32, f32)) -> [u8; 4] {
    let i = (y as usize * W + x as usize) * 4;
    f.pixels[i..i + 4].try_into().unwrap()
}

#[test]
fn the_outline_has_the_published_proportions() {
    // 119.8 x 64.2 x 40.8 mm. Perspective and the thumb buttons add a little.
    let (l, r, t, b) = extent(&paint(&TOP, &plain(), Quality::Still));
    let ratio = (b - t) as f32 / (r - l) as f32;
    assert!((1.78..1.92).contains(&ratio), "from above {ratio}");
    let level = Camera {
        pitch: 0.,
        ..LEFT_SIDE
    };
    let (l, r, t, b) = extent(&paint(&level, &plain(), Quality::Still));
    let ratio = (r - l) as f32 / (b - t) as f32;
    assert!((2.80..3.05).contains(&ratio), "from the side {ratio}");
}

#[test]
fn each_button_is_where_its_line_points() {
    let painter = Painter::new();
    let mut seen = [0; 5];
    for yaw in (0..360).step_by(30) {
        for pitch in [10, 35, 60, 90] {
            let camera = Camera {
                yaw: yaw as f32,
                pitch: pitch as f32,
            };
            let f = painter.paint(W, H, &camera, &plain(), Quality::Moving, 2);
            let view = View::new(&camera, W, H);
            for (i, seen) in seen.iter_mut().enumerate() {
                if view.shows(i) {
                    let (x, y) = view.button(i);
                    let near = (-4..=4).any(|dx| {
                        (-4..=4).any(|dy| {
                            f.button_at((x as i32 + dx) as usize, (y as i32 + dy) as usize)
                                == Some(i)
                        })
                    });
                    // The wheel or the hump may stand in front at a low angle.
                    assert!(near || pitch < 35, "button {i} at yaw {yaw}, pitch {pitch}");
                    *seen += usize::from(near);
                }
            }
        }
    }
    assert!(seen.iter().all(|n| *n > 10), "{seen:?}");
}

#[test]
fn the_side_view_shows_the_thumb_buttons_and_hides_the_right_one() {
    let view = View::new(&LEFT_SIDE, W, H);
    assert!(!view.shows(1));
    assert!(view.shows(3) && view.shows(4));
    // The nose is on the left, and Side 2 is drawn nearer to it.
    assert!(view.button(4).0 < view.button(3).0);
}

#[test]
fn a_pressed_button_moves_and_a_highlight_colours_it() {
    let calm = paint(&TOP, &plain(), Quality::Moving);
    let mut look = plain();
    look.pressed[0] = 1.;
    let down = paint(&TOP, &look, Quality::Moving);
    assert_ne!(calm.pixels, down.pixels);

    look.glow[0] = (linear(0.1, 0.4, 0.9), 1.);
    let marked = paint(&TOP, &look, Quality::Moving);
    let view = View::new(&TOP, W, H);
    let [r, _, b, _] = pixel(&marked, view.button(0));
    assert!(b > r + 30, "left is not blue: {r} {b}");
    let [r, _, b, _] = pixel(&marked, view.button(1));
    assert!(b < r + 15, "right is blue too: {r} {b}");
}

#[test]
fn the_led_shows_its_colour_and_goes_dark() {
    let mut look = plain();
    let lens = View::new(&TOP, W, H).project(v3(0., 20.2, 11.6));
    look.led = linear(1., 0., 0.);
    look.led_on = 1.;
    let [r, g, _, _] = pixel(&paint(&TOP, &look, Quality::Still), (lens.0, lens.1));
    assert!(r > 200 && r > g.saturating_add(40), "{r} {g}");
    look.led_on = 0.;
    let [r, g, _, _] = pixel(&paint(&TOP, &look, Quality::Still), (lens.0, lens.1));
    assert!(r < 130 && r.abs_diff(g) < 10, "{r} {g}");
}

#[test]
fn the_fnatic_shell_is_orange_and_the_cable_only_shows_when_plugged_in() {
    let mut look = plain();
    look.paint = ORANGE;
    let palm = View::new(&TOP, W, H).project(v3(0., 38., 80.));
    let [r, _, b, _] = pixel(&paint(&TOP, &look, Quality::Moving), (palm.0, palm.1));
    assert!(r > b + 80, "{r} {b}");

    let free = extent(&paint(&TOP, &look, Quality::Still));
    look.cable = true;
    let wired = extent(&paint(&TOP, &look, Quality::Still));
    assert!(wired.2 < free.2, "no cable ahead of the nose");
}

#[test]
fn threads_and_quality_do_not_change_what_is_where() {
    let camera = Camera {
        yaw: 338.,
        pitch: 64.,
    };
    let painter = Painter::new();
    let one = painter.paint(W, H, &camera, &plain(), Quality::Still, 1);
    let four = painter.paint(W, H, &camera, &plain(), Quality::Still, 4);
    assert_eq!(one.pixels, four.pixels);
    let quick = painter.paint(W, H, &camera, &plain(), Quality::Moving, 1);
    let differ = (0..W * H)
        .filter(|i| one.button_at(i % W, i / W) != quick.button_at(i % W, i / W))
        .count();
    assert!(differ < W * H / 100, "{differ} pixels differ");
}

#[test]
fn odd_sizes_and_angles_do_not_panic() {
    let painter = Painter::new();
    for (w, h) in [(0, 0), (1, 1), (7, 300), (300, 7)] {
        for pitch in [0., 90.] {
            let camera = Camera { yaw: -725., pitch };
            let f = painter.paint(w, h, &camera, &plain(), Quality::Still, 3);
            assert_eq!(f.pixels.len(), f.width * f.height * 4);
            assert_eq!(f.button_at(f.width, 0), None);
        }
    }
}
