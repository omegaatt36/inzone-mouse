//! The window's colours: Flexoki by Steph Ango, light and dark.
//!
//! <https://stephango.com/flexoki>, MIT licence, see `licenses/flexoki.txt`.
//!
//! Everything the window draws takes its colour from [`Roles`]; GPUI Kit's
//! own theme is filled from the same roles, so its components match. The LED
//! swatches are the exception, since they show the colours of the mouse.
//!
//! Three states must stay apart: blue is the value in use, yellow an edit
//! that has not been applied, red a warning or an error. Each also comes with
//! words or a mark, so colour is never the only sign.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{rgb, App, Global, Hsla, Window};

/// The Flexoki values used below, by their names there.
mod flexoki {
    pub const PAPER: u32 = 0xfffcf0;
    pub const BASE_50: u32 = 0xf2f0e5;
    pub const BASE_100: u32 = 0xe6e4d9;
    pub const BASE_150: u32 = 0xdad8ce;
    pub const BASE_200: u32 = 0xcecdc3;
    pub const BASE_300: u32 = 0xb7b5ac;
    pub const BASE_500: u32 = 0x878580;
    pub const BASE_600: u32 = 0x6f6e69;
    pub const BASE_700: u32 = 0x575653;
    pub const BASE_800: u32 = 0x403e3c;
    pub const BASE_850: u32 = 0x343331;
    pub const BASE_900: u32 = 0x282726;
    pub const BASE_950: u32 = 0x1c1b1a;
    pub const BLACK: u32 = 0x100f0f;

    pub const RED_50: u32 = 0xffe1d5;
    pub const RED_300: u32 = 0xe8705f;
    pub const RED_600: u32 = 0xaf3029;
    pub const RED_950: u32 = 0x261312;

    pub const YELLOW_100: u32 = 0xf6e2a0;
    pub const YELLOW_200: u32 = 0xeccb60;
    pub const YELLOW_400: u32 = 0xd0a215;
    pub const YELLOW_700: u32 = 0x8e6b01;
    pub const YELLOW_800: u32 = 0x664d01;
    pub const YELLOW_900: u32 = 0x3a2d04;

    pub const GREEN_400: u32 = 0x879a39;
    pub const GREEN_700: u32 = 0x536907;

    pub const BLUE_100: u32 = 0xc6dde8;
    pub const BLUE_200: u32 = 0x92bfdb;
    pub const BLUE_300: u32 = 0x66a0c8;
    pub const BLUE_400: u32 = 0x4385be;
    pub const BLUE_500: u32 = 0x3171b2;
    pub const BLUE_600: u32 = 0x205ea6;
    pub const BLUE_700: u32 = 0x1a4f8c;
    pub const BLUE_800: u32 = 0x163b66;
    pub const BLUE_900: u32 = 0x12253b;
}

/// What each colour is for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Roles {
    pub background: Hsla,
    /// Areas set off from the background, such as the settings column.
    pub panel: Hsla,
    /// Controls, on either of the two above.
    pub raised: Hsla,
    pub raised_hover: Hsla,
    pub raised_active: Hsla,
    /// Hairlines between areas and around controls.
    pub line: Hsla,
    pub text: Hsla,
    /// Labels and small print, on the background or a panel.
    pub muted: Hsla,
    /// The same on `accent_fill` and `pending_fill`.
    pub muted_on_fill: Hsla,

    /// The value in use.
    pub accent: Hsla,
    pub accent_fill: Hsla,
    pub accent_text: Hsla,
    /// The main button.
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub primary_active: Hsla,
    pub on_primary: Hsla,

    /// An edit that has not been applied.
    pub pending: Hsla,
    pub pending_fill: Hsla,
    pub pending_text: Hsla,

    /// Warnings and errors.
    pub warning: Hsla,
    pub warning_fill: Hsla,

    pub success: Hsla,

    /// The outlines of the mouse picture and the lines to its labels.
    pub outline: Hsla,
    pub mouse_body: Hsla,
    pub mouse_button: Hsla,
    pub mouse_button_hover: Hsla,
    pub mouse_wheel: Hsla,
    pub mouse_shadow: Hsla,
    pub mouse_shell_hi: Hsla,
    pub mouse_shell_lo: Hsla,
    pub mouse_button_hi: Hsla,
    pub mouse_button_lo: Hsla,
    pub mouse_well: Hsla,
    pub mouse_tread: Hsla,
    pub fnatic_hi: Hsla,
    pub fnatic_lo: Hsla,
    pub fnatic_button_hi: Hsla,
    pub fnatic_button_lo: Hsla,
    pub badge: Hsla,
    pub on_badge: Hsla,
}

impl Global for Roles {}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl Roles {
    fn light() -> Self {
        use flexoki::*;
        Self {
            background: color(PAPER),
            panel: color(BASE_50),
            raised: color(BASE_100),
            raised_hover: color(BASE_150),
            raised_active: color(BASE_200),
            line: color(BASE_200),
            text: color(BLACK),
            // Flexoki's own muted text, 600, is a little too light for small
            // print on a panel.
            muted: color(BASE_700),
            muted_on_fill: color(BASE_700),
            accent: color(BLUE_600),
            accent_fill: color(BLUE_100),
            accent_text: color(BLUE_800),
            primary: color(BLUE_600),
            primary_hover: color(BLUE_500),
            primary_active: color(BLUE_700),
            on_primary: color(PAPER),
            pending: color(YELLOW_700),
            pending_fill: color(YELLOW_100),
            pending_text: color(YELLOW_800),
            warning: color(RED_600),
            warning_fill: color(RED_50),
            success: color(GREEN_700),
            outline: color(BASE_500),
            mouse_body: color(BASE_100),
            mouse_button: color(BASE_50),
            mouse_button_hover: color(BASE_150),
            mouse_wheel: color(BASE_200),
            mouse_shadow: color(BLACK).opacity(0.14),
            mouse_shell_hi: color(0x3a3937),
            mouse_shell_lo: color(0x1f1e1d),
            mouse_button_hi: color(0x454340),
            mouse_button_lo: color(0x282726),
            mouse_well: color(0x121110),
            mouse_tread: color(0x575653),
            fnatic_hi: color(0xf58220),
            fnatic_lo: color(0xc95a0b),
            fnatic_button_hi: color(0xff9636),
            fnatic_button_lo: color(0xd86711),
            badge: color(BASE_700),
            on_badge: color(PAPER),
        }
    }

    fn dark() -> Self {
        use flexoki::*;
        Self {
            background: color(BLACK),
            panel: color(BASE_950),
            raised: color(BASE_900),
            raised_hover: color(BASE_850),
            raised_active: color(BASE_800),
            line: color(BASE_800),
            text: color(BASE_200),
            muted: color(BASE_500),
            muted_on_fill: color(BASE_300),
            accent: color(BLUE_400),
            accent_fill: color(BLUE_900),
            accent_text: color(BLUE_200),
            primary: color(BLUE_400),
            primary_hover: color(BLUE_300),
            primary_active: color(BLUE_400),
            on_primary: color(BLACK),
            pending: color(YELLOW_400),
            pending_fill: color(YELLOW_900),
            pending_text: color(YELLOW_200),
            warning: color(RED_300),
            warning_fill: color(RED_950),
            success: color(GREEN_400),
            outline: color(BASE_600),
            mouse_body: color(BASE_950),
            mouse_button: color(BASE_900),
            mouse_button_hover: color(BASE_850),
            mouse_wheel: color(BASE_800),
            mouse_shadow: color(0x000000).opacity(0.55),
            mouse_shell_hi: color(0x403e3c),
            mouse_shell_lo: color(0x21201f),
            mouse_button_hi: color(0x4c4a47),
            mouse_button_lo: color(0x2b2a28),
            mouse_well: color(0x100f0f),
            mouse_tread: color(0x6f6e69),
            fnatic_hi: color(0xf58220),
            fnatic_lo: color(0xb84e07),
            fnatic_button_hi: color(0xff993a),
            fnatic_button_lo: color(0xcf600f),
            badge: color(BASE_300),
            on_badge: color(BLACK),
        }
    }
}

/// The colours in use. [`init`] has to have run.
pub fn roles(cx: &App) -> &Roles {
    cx.global::<Roles>()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Choice {
    /// Follow the system's light or dark setting.
    System,
    Light,
    Dark,
}

impl Choice {
    pub fn next(self) -> Self {
        match self {
            Choice::System => Choice::Light,
            Choice::Light => Choice::Dark,
            Choice::Dark => Choice::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Choice::System => "System",
            Choice::Light => "Light",
            Choice::Dark => "Dark",
        }
    }
}

#[derive(Clone, Copy)]
struct ThemeChoice(Choice);

impl Global for ThemeChoice {}

pub fn current_choice(cx: &App) -> Choice {
    cx.try_global::<ThemeChoice>()
        .map_or(Choice::System, |c| c.0)
}

/// Switches the active theme choice at runtime.
pub fn set_choice(choice: Choice, window: &mut Window, cx: &mut App) {
    cx.set_global(ThemeChoice(choice));
    let mode = match choice {
        Choice::Light => ThemeMode::Light,
        Choice::Dark => ThemeMode::Dark,
        Choice::System => window.appearance().into(),
    };
    apply(mode, cx);
}

/// Sets the colours and follows system appearance changes whenever the active
/// choice is [`Choice::System`].
pub fn init(choice: Choice, window: &mut Window, cx: &mut App) {
    let first_init = cx.try_global::<ThemeChoice>().is_none();
    set_choice(choice, window, cx);
    if first_init {
        window
            .observe_window_appearance(|window, cx| {
                if current_choice(cx) == Choice::System {
                    apply(window.appearance().into(), cx);
                }
            })
            .detach();
    }
}

fn apply(mode: ThemeMode, cx: &mut App) {
    let r = if mode.is_dark() {
        Roles::dark()
    } else {
        Roles::light()
    };
    cx.set_global(r);
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        let c = &mut theme.colors;
        c.background = r.background;
        c.foreground = r.text;
        c.muted = r.raised;
        c.muted_foreground = r.muted;
        c.border = r.line;
        c.input = r.line;
        c.ring = r.accent;
        c.caret = r.text;
        c.selection = r.accent_fill;
        c.accent = r.raised_hover;
        c.accent_foreground = r.text;
        c.popover = r.panel;
        c.popover_foreground = r.text;
        c.group_box = r.panel;
        c.title_bar = r.panel;
        c.title_bar_border = r.line;

        c.button = r.raised;
        c.button_foreground = r.text;
        c.button_hover = r.raised_hover;
        c.button_active = r.raised_active;
        c.secondary = r.raised;
        c.secondary_foreground = r.text;
        c.secondary_hover = r.raised_hover;
        c.secondary_active = r.raised_active;
        c.primary = r.primary;
        c.primary_foreground = r.on_primary;
        c.primary_hover = r.primary_hover;
        c.primary_active = r.primary_active;
        c.button_primary = r.primary;
        c.button_primary_foreground = r.on_primary;
        c.button_primary_hover = r.primary_hover;
        c.button_primary_active = r.primary_active;

        c.switch = r.outline;
        c.switch_thumb = r.background;
        c.slider_bar = r.accent;
        c.slider_thumb = r.text;
        c.scrollbar_thumb = r.outline;
        c.scrollbar_thumb_hover = r.muted;

        c.danger = r.warning;
        c.warning = r.pending;
        c.success = r.success;
    });
}

#[cfg(test)]
mod tests {
    use gpui_kit::Rgba;

    use super::*;

    /// WCAG contrast ratio of two opaque colours.
    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let luminance = |c: Hsla| {
            let c: Rgba = c.into();
            let linear = |v: f32| {
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_both_themes() {
        for (theme, r) in [("light", Roles::light()), ("dark", Roles::dark())] {
            let pairs = [
                ("text on background", r.text, r.background),
                ("text on panel", r.text, r.panel),
                ("text on control", r.text, r.raised),
                ("text on hovered control", r.text, r.raised_hover),
                ("text on warning", r.text, r.warning_fill),
                ("muted on background", r.muted, r.background),
                ("muted on panel", r.muted, r.panel),
                ("muted on accent", r.muted_on_fill, r.accent_fill),
                ("muted on pending", r.muted_on_fill, r.pending_fill),
                ("accent", r.accent_text, r.accent_fill),
                ("pending", r.pending_text, r.pending_fill),
                ("pending on background", r.pending_text, r.background),
                ("pending on panel", r.pending_text, r.panel),
                ("warning", r.warning, r.warning_fill),
                ("warning on background", r.warning, r.background),
                ("warning on control", r.warning, r.raised),
                ("success", r.success, r.background),
                ("primary", r.on_primary, r.primary),
                ("primary, hovered", r.on_primary, r.primary_hover),
                ("badge", r.on_badge, r.badge),
            ];
            for (what, text, on) in pairs {
                let ratio = contrast(text, on);
                assert!(ratio >= 4.5, "{theme}, {what}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn outlines_that_carry_a_state_stand_out() {
        for (theme, r) in [("light", Roles::light()), ("dark", Roles::dark())] {
            for (what, mark) in [
                ("accent", r.accent),
                ("pending", r.pending),
                ("warning", r.warning),
            ] {
                for on in [r.background, r.panel, r.raised] {
                    let ratio = contrast(mark, on);
                    assert!(ratio >= 3., "{theme}, {what}: {ratio:.2}");
                }
            }
        }
    }
}
