//! Draws the INZONE Mouse-A in 3D into a plain pixel buffer.
//!
//! It takes an angle and the state to show, and returns pixels plus the button
//! under each of them. It knows nothing about windows, GPUs or the real mouse,
//! so it can be tested without any of them.

mod math;
mod mesh;
mod render;
mod shape;
mod surface;

pub use math::{v3, V3};
pub use render::{Camera, Frame, Look, Painter, Quality, View};
pub use surface::{Paint, BLACK, ORANGE};

/// An sRGB colour, 0 to 1, in the linear light the painter works in.
pub fn linear(r: f32, g: f32, b: f32) -> V3 {
    let f = |c: f32| {
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    v3(f(r), f(g), f(b))
}
