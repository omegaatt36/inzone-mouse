//! Times the painter: `cargo run --release -p inzone-picture --example speed`.
//! Give a file name to keep the last picture, as a PPM on white.

use std::time::Instant;

use inzone_picture::{linear, v3, Camera, Look, Painter, Quality, BLACK};

fn main() {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let start = Instant::now();
    let painter = Painter::new();
    println!(
        "{threads} threads; building the mouse took {:.1?}",
        start.elapsed()
    );
    let look = Look {
        paint: BLACK,
        pressed: [0.; 5],
        glow: [(v3(0., 0., 0.), 0.); 5],
        led: linear(1., 1., 1.),
        led_on: 1.,
        shadow: 0.55,
        cable: true,
    };
    const TURNS: u32 = 20;
    let mut last = None;
    for size in [500, 1000] {
        for (what, quality) in [("moving", Quality::Moving), ("still", Quality::Still)] {
            let start = Instant::now();
            for i in 0..TURNS {
                let camera = Camera {
                    yaw: 338. + i as f32,
                    pitch: 64.,
                };
                last = Some(painter.paint(size, size, &camera, &look, quality, threads));
            }
            println!(
                "{size} x {size}, {what}: {:.1?} each",
                start.elapsed() / TURNS
            );
        }
    }
    if let (Some(path), Some(f)) = (std::env::args().nth(1), last) {
        let mut out = format!("P6 {} {} 255\n", f.width, f.height).into_bytes();
        for p in f.pixels.chunks(4) {
            let a = u32::from(p[3]);
            out.extend(
                p[..3]
                    .iter()
                    .map(|c| ((u32::from(*c) * a + 255 * (255 - a)) / 255) as u8),
            );
        }
        std::fs::write(path, out).expect("write the picture");
    }
}
