//! The window's colours, put on top of GPUI Kit's dark theme.
//!
//! Blue marks the value in use, amber an edit that has not been applied. The
//! two also differ in lightness, so they stay apart without colour vision. Red
//! is for warnings and errors, which always come with words.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{rgb, App, Hsla};

pub fn panel() -> Hsla {
    rgb(0x171b1f).into()
}
pub fn raised() -> Hsla {
    rgb(0x20262b).into()
}
pub fn line() -> Hsla {
    rgb(0x2c343b).into()
}
pub fn text() -> Hsla {
    rgb(0xe8ecef).into()
}
pub fn muted() -> Hsla {
    rgb(0x9ba6af).into()
}
pub fn accent() -> Hsla {
    rgb(0x7cc4ff).into()
}
pub fn accent_bg() -> Hsla {
    rgb(0x1b3547).into()
}
pub fn accent_text() -> Hsla {
    rgb(0xc6e6ff).into()
}
pub fn pending() -> Hsla {
    rgb(0xf5b648).into()
}
pub fn pending_bg() -> Hsla {
    rgb(0x33270f).into()
}
pub fn pending_text() -> Hsla {
    rgb(0xffd58a).into()
}

pub fn warning() -> Hsla {
    rgb(0xff8f82).into()
}
pub fn warning_bg() -> Hsla {
    rgb(0x3a1a17).into()
}

pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let ink: Hsla = rgb(0x07202f).into();
    Theme::update(cx, |theme| {
        let c = &mut theme.colors;
        c.background = rgb(0x0f1215).into();
        c.foreground = text();
        c.muted_foreground = muted();
        c.border = line();
        c.ring = accent();
        c.button = raised();
        c.button_foreground = text();
        c.button_hover = rgb(0x2a3239).into();
        c.button_active = rgb(0x323b43).into();
        c.primary = accent();
        c.primary_foreground = ink;
        c.button_primary = accent();
        c.button_primary_foreground = ink;
        c.button_primary_hover = rgb(0x9bd2ff).into();
        c.button_primary_active = rgb(0x63b3f3).into();
        c.warning = pending();
        c.slider_bar = accent();
        c.slider_thumb = text();
    });
}
