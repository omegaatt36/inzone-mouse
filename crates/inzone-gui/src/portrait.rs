//! Draws the mouse off the UI thread and keeps the last picture to show until
//! the next one is ready.

use std::sync::{Arc, OnceLock};

use gpui_kit::{AppContext as _, Context, RenderImage, Task, Window};
use image::{Frame as ImageFrame, RgbaImage};
use inzone_picture::{Camera, Frame, Look, Painter, Quality};

/// A larger window stretches the picture instead of taking ever longer.
const MAX_SIDE: usize = 1400;

/// Everything a picture depends on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Order {
    camera: Camera,
    look: Look,
    side: usize,
    quality: Quality,
}

struct Shown {
    order: Order,
    image: Arc<RenderImage>,
    frame: Frame,
}

#[derive(Default)]
pub struct Portrait {
    shown: Option<Shown>,
    /// Pictures that were replaced and still take up video memory.
    old: Vec<Arc<RenderImage>>,
    job: Option<Task<()>>,
}

/// One for the program: it never changes and takes a moment to build.
fn painter() -> &'static Painter {
    static PAINTER: OnceLock<Painter> = OnceLock::new();
    PAINTER.get_or_init(Painter::new)
}

fn draw(order: Order) -> Shown {
    // Leave a core for the window itself.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = (threads - 1).clamp(1, 8);
    let Order {
        camera,
        look,
        side,
        quality,
    } = order;
    let (pixels, frame) = painter()
        .paint(side, side, &camera, &look, quality, threads)
        .into_bgra();
    let buffer = RgbaImage::from_raw(frame.width as u32, frame.height as u32, pixels)
        .expect("four bytes a pixel");
    Shown {
        order,
        image: Arc::new(RenderImage::new(vec![ImageFrame::new(buffer)])),
        frame,
    }
}

impl Portrait {
    /// Asks for a picture `side` wide. While the mouse is being `turning`, it
    /// is drawn quickly and at one pixel per point, then once more in full.
    ///
    /// Call it on every render. It notifies when a picture is ready, and a
    /// request that came meanwhile is picked up by the render that follows.
    pub fn order(
        &mut self,
        camera: Camera,
        look: Look,
        side: f32,
        turning: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for image in self.old.drain(..) {
            let _ = window.drop_image(image);
        }
        let (scale, quality) = if turning {
            (1., Quality::Moving)
        } else {
            (window.scale_factor(), Quality::Still)
        };
        let order = Order {
            camera,
            look,
            side: ((side * scale).round().max(1.) as usize).min(MAX_SIDE),
            quality,
        };
        if self.job.is_some() || self.shown.as_ref().is_some_and(|s| s.order == order) {
            return;
        }
        self.job = Some(cx.spawn(async move |portrait, cx| {
            let drawn = cx.background_spawn(async move { draw(order) }).await;
            let _ = portrait.update(cx, |portrait, cx| {
                portrait.job = None;
                if let Some(last) = portrait.shown.replace(drawn) {
                    portrait.old.push(last.image);
                }
                cx.notify();
            });
        }));
    }

    pub fn image(&self) -> Option<Arc<RenderImage>> {
        self.shown.as_ref().map(|s| s.image.clone())
    }

    /// The button at a point of the picture, 0 to 1 each way.
    ///
    /// From above the thumb buttons are only a few points wide, so they also
    /// answer to a pointer just beside them.
    pub fn button_at(&self, x: f32, y: f32) -> Option<usize> {
        const THUMBS: [usize; 2] = [3, 4];
        const REACH: f32 = 0.018;
        let frame = &self.shown.as_ref()?.frame;
        let at = |x: f32, y: f32| {
            if !(0. ..1.).contains(&x) || !(0. ..1.).contains(&y) {
                return None;
            }
            frame.button_at(
                (x * frame.width as f32) as usize,
                (y * frame.height as f32) as usize,
            )
        };
        at(x, y).or_else(|| {
            [0.5, 1.].into_iter().find_map(|k| {
                let r = REACH * k;
                [(-r, 0.), (r, 0.), (0., -r), (0., r)]
                    .into_iter()
                    .filter_map(|(dx, dy)| at(x + dx, y + dy))
                    .find(|i| THUMBS.contains(i))
            })
        })
    }
}
