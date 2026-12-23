//! The settings window: a picture of the mouse to pick a button from, the
//! picked button's action under it, and the sensor and LED beside it. Narrow
//! windows stack the same parts and scroll.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _};
use gpui_kit::{
    canvas, div, prelude::*, px, rgb, size, AnyElement, Context, Div, Entity, FocusHandle, Hsla,
    KeyDownEvent, Keystroke, Pixels, Role, SharedString, Size, Subscription, Task,
    TestSupportExt as _, Window,
};
use inzone_core::ids::Link;
use inzone_core::left_click;
use inzone_core::profile::{ButtonChoice, ProfileSettings};
use inzone_core::read::{KeyAction, Led, BUTTONS};
use inzone_core::settings::{Dpi, LiftOff, PollingRate, ProfileSlot, DPI_STEP, MAX_DPI, MIN_DPI};
use inzone_transport::AnyMouse;

use crate::device::{self, DeviceHandle, Outcome};
use crate::keys;
use crate::model::{self, ActionKind, Snapshot, BUTTON_LABELS};
use crate::picture::{self, Look, StageLayout};
use crate::theme::{self, Roles};

const DPI_PRESETS: [u32; 6] = [400, 800, 1600, 3200, 6400, 12_800];
const LIFT_OFFS: [(LiftOff, &str); 3] = [
    (LiftOff::Short, "Short"),
    (LiftOff::Middle, "Middle"),
    (LiftOff::Long, "Long"),
];
const LED_PRESETS: [(u32, &str); 7] = [
    (0xffffff, "White"),
    (0xff0000, "Red"),
    (0xff8000, "Orange"),
    (0x00ff00, "Green"),
    (0x00ffff, "Cyan"),
    (0x0000ff, "Blue"),
    (0x8000ff, "Purple"),
];

/// The smallest window that gets the picture with labels around it.
const WIDE: (f32, f32) = (1120., 640.);
const CONTROL_HEIGHT: f32 = 32.;

/// The colours of one button's entry in the picture or the list.
struct Entry {
    fill: Hsla,
    border: Hsla,
    text: Hsla,
    label: Hsla,
}

/// The user's unapplied changes to one profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Edit {
    /// What the mouse held when the changes were made on top of it.
    base: ProfileSettings,
    edited: ProfileSettings,
}

/// A write that waits for the user to say yes, because it would leave them
/// with a profile that has no left click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Risky {
    Apply,
    Activate(ProfileSlot),
}

pub struct SettingsView {
    device: DeviceHandle,
    source_label: SharedString,
    snapshot: Option<Snapshot>,
    /// Unapplied changes, one entry per profile, so that looking at another
    /// profile does not lose them.
    edits: [Option<Edit>; 4],
    save_after_apply: bool,
    busy: bool,
    error: Option<String>,
    last_outcome: Option<Outcome>,
    /// The button the action panel is about.
    button: usize,
    /// The group of actions on show, which may differ from the button's own
    /// while the user is still choosing.
    kind: ActionKind,
    hovered: Option<usize>,
    /// Listens for a keyboard shortcut while it is there.
    recorder: Option<Subscription>,
    record_error: Option<String>,
    focus: FocusHandle,
    confirm: Option<Risky>,
    /// The harmless answer to `confirm`. It gets the focus, so that the
    /// question can be answered without a mouse and Enter alone sends nothing.
    back_focus: FocusHandle,
    /// Size of the picture's area in the last frame.
    stage: Option<Size<Pixels>>,
    brightness: Entity<SliderState>,
    _brightness_changes: Subscription,
    _job: Option<Task<()>>,
}

impl SettingsView {
    pub fn new(
        device: DeviceHandle,
        source_label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let brightness = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.));
        let changes = cx.subscribe(&brightness, |this, _, event, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            let value = value.start().round().clamp(0., 100.) as u8;
            this.edit(cx, |d| d.function.led.brightness = value);
        });
        let mut view = Self {
            device,
            source_label,
            snapshot: None,
            edits: [None; 4],
            save_after_apply: true,
            busy: false,
            error: None,
            last_outcome: None,
            // Side 2: the main buttons are the ones people rarely remap.
            button: 4,
            kind: ActionKind::Default,
            hovered: None,
            recorder: None,
            record_error: None,
            focus: cx.focus_handle(),
            confirm: None,
            back_focus: cx.focus_handle(),
            stage: None,
            brightness,
            _brightness_changes: changes,
            _job: None,
        };
        view.load(None, window, cx);
        view
    }

    fn settings(&self) -> Option<ProfileSettings> {
        self.snapshot.as_ref()?.settings
    }

    /// What the window shows: the mouse's settings with the user's changes.
    fn draft(&self) -> Option<ProfileSettings> {
        let settings = self.settings()?;
        Some(self.edits[self.edit_index()?].map_or(settings, |e| e.edited))
    }

    fn edit_index(&self) -> Option<usize> {
        Some(usize::from(self.snapshot.as_ref()?.slot.get()) - 1)
    }

    /// Reads the mouse again. `slot` picks the profile to show; `None` shows
    /// the active one. Unapplied changes stay.
    pub fn load(&mut self, slot: Option<ProfileSlot>, window: &mut Window, cx: &mut Context<Self>) {
        let device = self.device.clone();
        let read = cx
            .background_spawn(async move { device.read(move |d| device::read_snapshot(d, slot)) });
        self.busy = true;
        self._job = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match result {
                    Ok(snap) => {
                        view.show(snap);
                        view.error = None;
                        view.sync_controls(window, cx);
                    }
                    Err(err) => view.error = Some(format!("{err:#}")),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn show(&mut self, snap: Snapshot) {
        self.snapshot = Some(snap);
        let (Some(i), Some(fresh)) = (self.edit_index(), self.settings()) else {
            return;
        };
        self.edits[i] = self.edits[i]
            .map(|e| Edit {
                base: fresh,
                edited: e.base.rebase(&e.edited, &fresh),
            })
            .filter(|e| e.edited != e.base);
    }

    fn open_profile(&mut self, slot: ProfileSlot, window: &mut Window, cx: &mut Context<Self>) {
        self.last_outcome = None;
        self.confirm = None;
        self.stop_recording();
        self.load(Some(slot), window, cx);
    }

    /// Points what keeps its own state (the slider, the action panel) at the
    /// draft. Everything else reads the draft on every render.
    fn sync_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.draft() else {
            return;
        };
        let brightness = f32::from(draft.function.led.brightness);
        self.brightness
            .update(cx, |s, cx| s.set_value(brightness, window, cx));
        if self.recorder.is_none() {
            self.kind = ActionKind::of(draft.button(self.button));
        }
    }

    pub fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ProfileSettings)) {
        let (Some(i), Some(base)) = (self.edit_index(), self.settings()) else {
            return;
        };
        let before = self.edits[i].unwrap_or(Edit { base, edited: base });
        let mut after = before;
        f(&mut after.edited);
        if after == before {
            return;
        }
        self.edits[i] = (after.edited != after.base).then_some(after);
        self.last_outcome = None;
        // The question was about the settings as they were.
        self.confirm = None;
        cx.notify();
    }

    pub fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.edit_index() {
            self.edits[i] = None;
        }
        self.last_outcome = None;
        self.confirm = None;
        self.stop_recording();
        self.sync_controls(window, cx);
        cx.notify();
    }

    fn select_button(&mut self, button: usize, cx: &mut Context<Self>) {
        self.button = button;
        self.stop_recording();
        if let Some(draft) = self.draft() {
            self.kind = ActionKind::of(draft.button(button));
        }
        cx.notify();
    }

    fn pick_kind(&mut self, kind: ActionKind, _window: &mut Window, cx: &mut Context<Self>) {
        let button = self.button;
        self.stop_recording();
        self.kind = kind;
        match kind {
            ActionKind::Default => self.edit(cx, |d| d.set_button(button, ButtonChoice::Default)),
            ActionKind::Off => self.edit(cx, |d| d.set_button(button, ButtonChoice::Off)),
            // Wait for the user to click "Record a shortcut" so selecting this
            // tab from the keyboard never traps focus.
            ActionKind::Keyboard | ActionKind::Mouse | ActionKind::Media => {}
        }
        cx.notify();
    }

    /// Takes the next key press, whatever it would otherwise do in the
    /// window, as the selected button's shortcut.
    fn start_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.record_error = None;
        // Away from the button just pressed, or Space's key-up would press
        // it again.
        window.focus(&self.focus, cx);
        let view = cx.weak_entity();
        self.recorder = Some(cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            view.update(cx, |view, cx| view.record(&event.keystroke, cx))
                .ok();
        }));
        cx.notify();
    }

    fn stop_recording(&mut self) {
        self.recorder = None;
        self.record_error = None;
    }

    fn record(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        if self.recorder.is_none() || keys::is_bare_modifier(keystroke) {
            return;
        }
        let m = &keystroke.modifiers;
        if keystroke.key == "escape" && !m.control && !m.shift && !m.alt && !m.platform {
            self.stop_recording();
            cx.notify();
            return;
        }
        match keys::shortcut(keystroke) {
            Some(action) => {
                let button = self.button;
                self.stop_recording();
                self.edit(cx, |d| d.set_button(button, ButtonChoice::Remap(action)));
            }
            None => {
                self.record_error = Some(format!(
                    "\u{201c}{}\u{201d} cannot be recorded. Try another key.",
                    keystroke.key
                ))
            }
        }
        cx.notify();
    }

    /// Frames for the pending edits, or why they cannot be built.
    fn pending(&self) -> Result<(ProfileSlot, Vec<inzone_core::frame::Frame>), String> {
        let snap = self.snapshot.as_ref().ok_or("nothing loaded")?;
        let (Some(before), Some(after)) = (snap.settings, self.draft()) else {
            return Err("nothing loaded".into());
        };
        let frames = before
            .frames_to(&after, snap.slot)
            .map_err(|e| e.to_string())?;
        Ok((snap.slot, frames))
    }

    fn dirty(&self) -> bool {
        matches!(self.pending(), Ok((_, frames)) if !frames.is_empty())
    }

    /// Asks before `write` when `settings`, which it puts in use or into the
    /// mouse, have no left click. Returns whether it asked. A locked window
    /// sends nothing, so there is nothing to ask.
    fn ask_first(
        &mut self,
        write: Risky,
        settings: Option<ProfileSettings>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let safe = settings.is_none_or(|s| s.has_left_click());
        if safe || !self.device.writes_allowed() {
            return false;
        }
        self.confirm = Some(write);
        window.focus(&self.back_focus, cx);
        cx.notify();
        true
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let write = self.confirm.take();
        window.focus(&self.focus, cx);
        match write {
            Some(Risky::Apply) => self.send_changes(window, cx),
            Some(Risky::Activate(slot)) => self.send_activate(slot, window, cx),
            None => {}
        }
    }

    pub fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ask_first(Risky::Apply, self.draft(), window, cx) {
            self.send_changes(window, cx);
        }
    }

    fn send_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (slot, frames) = match self.pending() {
            Ok(p) => p,
            Err(err) => {
                self.error = Some(err);
                cx.notify();
                return;
            }
        };
        let save = self.save_after_apply;
        self.run_write(slot, self.draft(), window, cx, move |d, allowed| {
            device::apply(d, allowed, slot, &frames, save)
        });
    }

    /// Makes the profile on show the one in use. What counts for the left
    /// click is what the mouse holds, not changes that are not applied yet.
    pub fn activate(&mut self, slot: ProfileSlot, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ask_first(Risky::Activate(slot), self.settings(), window, cx) {
            self.send_activate(slot, window, cx);
        }
    }

    fn send_activate(&mut self, slot: ProfileSlot, window: &mut Window, cx: &mut Context<Self>) {
        self.run_write(slot, None, window, cx, move |d, allowed| {
            device::activate(d, allowed, slot)
        });
    }

    /// `applied` is what the mouse holds once the write has gone through, for
    /// a write that sends the user's changes.
    fn run_write(
        &mut self,
        slot: ProfileSlot,
        applied: Option<ProfileSettings>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&AnyMouse, bool) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        let device = self.device.clone();
        let allowed = device.writes_allowed();
        let write = cx.background_spawn(async move { device.write(move |d| f(d, allowed)) });
        self.busy = true;
        self._job = Some(cx.spawn_in(window, async move |this, cx| {
            let result = write.await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match result {
                    Ok(outcome) => {
                        let sent = matches!(outcome, Outcome::Sent { .. });
                        view.last_outcome = Some(outcome);
                        view.error = None;
                        if sent {
                            // What was sent is no longer a change, so the
                            // read below shows what the mouse made of it, not
                            // what we asked for. Edits made since stay.
                            let edit = &mut view.edits[usize::from(slot.get()) - 1];
                            if let (Some(edit), Some(applied)) = (edit.as_mut(), applied) {
                                edit.base = applied;
                            }
                            view.load(Some(slot), window, cx);
                        }
                    }
                    Err(err) => view.error = Some(format!("{err:#}")),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *theme::roles(cx);
        let viewport = window.viewport_size();
        let wide = viewport.width >= px(WIDE.0) && viewport.height >= px(WIDE.1);
        let root = div()
            .id("root")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(c.background)
            .text_color(c.text)
            .text_sm();

        let (Some(snap), draft) = (self.snapshot.clone(), self.draft()) else {
            return if self.busy {
                root.child(message("Reading the mouse…", None, None, &c))
            } else {
                root.child(self.render_unreachable(cx))
            };
        };
        let body: AnyElement = match draft {
            Some(draft) if wide => self
                .render_wide(&snap, &draft, viewport, cx)
                .into_any_element(),
            Some(draft) => self.render_narrow(&snap, &draft, cx).into_any_element(),
            None => {
                let (title, detail) = if snap.wireless_connected == Some(false) {
                    (
                        "The dongle cannot see the mouse",
                        "Turn the mouse on, then press Reload. Changes you have not applied are kept.",
                    )
                } else {
                    (
                        "The mouse answered, but not with its settings",
                        "Press Reload to try again.",
                    )
                };
                message(title, Some(detail.into()), None, &c).into_any_element()
            }
        };
        root.child(self.render_header(&snap, wide, cx))
            .child(body)
            .children(self.render_left_click_warning(wide, cx))
            .child(self.render_footer(wide, cx))
    }
}

impl SettingsView {
    fn render_unreachable(&self, cx: &Context<Self>) -> Div {
        let c = theme::roles(cx);
        let retry = Button::new("retry")
            .primary()
            .label("Try again")
            .on_click(cx.listener(|this, _, window, cx| this.load(None, window, cx)));
        let error = self.error.clone().unwrap_or_default();
        message(
            "Cannot read a mouse",
            Some(format!("{error}\nTo look around without one, start with --fake wired.").into()),
            Some(retry.into_any_element()),
            c,
        )
    }

    fn render_header(&self, snap: &Snapshot, wide: bool, cx: &Context<Self>) -> Div {
        let c = theme::roles(cx);
        let link = match snap.link {
            Some(Link::Wired) => "cable",
            Some(Link::Dongle) => "dongle",
            None => "unknown link",
        };
        let power = snap.power.map(|p| {
            format!(
                "battery about {}%{}",
                p.level.percent_label(),
                if p.charging { ", charging" } else { "" }
            )
        });
        let facts = [
            Some(format!("{} over {link}", self.source_label)),
            (!snap.path.is_empty() && snap.path != "fake").then(|| snap.path.clone()),
            Some(format!("firmware {}", snap.info.firmware)),
            power,
        ];
        let about = div()
            .flex_none()
            .max_w(px(420.))
            .child(heading("header-title", 1, "INZONE Mouse-A"))
            .child(
                hint(
                    facts.into_iter().flatten().collect::<Vec<_>>().join(" · "),
                    c,
                )
                .whitespace_nowrap()
                .text_ellipsis(),
            );
        let reload = Button::new("reload")
            .label("Reload")
            .loading(self.busy)
            .on_click(cx.listener(|this, _, window, cx| {
                let slot = this.snapshot.as_ref().map(|s| s.slot);
                this.load(slot, window, cx)
            }));
        let profiles = self.render_profiles(snap, cx);
        let bar = div().flex_none().border_b_1().border_color(c.line);
        if wide {
            bar.h(px(64.))
                .px_6()
                .flex()
                .items_center()
                .gap_6()
                .child(about)
                .child(profiles.flex_1().justify_center())
                .child(reload)
        } else {
            bar.px_5()
                .py_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(about)
                        .child(reload),
                )
                .child(profiles)
        }
    }

    fn render_profiles(&self, snap: &Snapshot, cx: &Context<Self>) -> Div {
        let c = theme::roles(cx);
        let active = snap.info.current_profile;
        let shown = snap.slot;
        let tabs = snap.profiles.iter().enumerate().map(|(i, p)| {
            let n = p.slot.get();
            let slot = p.slot;
            let mut label = if p.name.is_empty() {
                format!("Profile {n}")
            } else {
                format!("{n}. {}", p.name)
            };
            if !p.enabled {
                label.push_str(" (disabled)");
            }
            let long = label.chars().count() > 14;
            let selected = slot == shown;
            let unsaved = self.edits[i].is_some();
            let mut a11y_label = label.clone();
            if n == active {
                a11y_label.push_str(", active");
            }
            if unsaved {
                a11y_label.push_str(", unsaved changes");
            }
            Button::new(("profile", i))
                .ghost()
                .label(label)
                .accessibility_label(a11y_label)
                .disabled(self.busy || self.confirm.is_some())
                .selected(selected)
                .toggled(selected)
                .h(px(36.))
                // Long names give way first, so short ones stay readable.
                .when(long, |b| b.min_w(px(90.)).max_w(px(280.)).flex_shrink(1.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .when(selected, |b| {
                    b.bg(c.accent_fill)
                        .border_color(c.accent)
                        .text_color(c.accent_text)
                })
                .when(n == active, |b| {
                    b.child(Tag::custom(c.accent_fill, c.accent_text, c.accent).child("In use"))
                })
                .when(unsaved, |b| {
                    b.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(pending_dot(c))
                            .child(div().text_xs().text_color(c.pending_text).child("*")),
                    )
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.open_profile(slot, window, cx)),
                )
        });
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .children(tabs)
            .when(shown.get() != active, |d| {
                d.child(
                    Button::new("activate")
                        .label("Make active")
                        .ml_2()
                        .disabled(self.busy || self.confirm.is_some())
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.activate(shown, window, cx)
                            }),
                        ),
                )
            })
    }

    fn render_wide(
        &self,
        snap: &Snapshot,
        draft: &ProfileSettings,
        viewport: Size<Pixels>,
        cx: &Context<Self>,
    ) -> Div {
        let c = theme::roles(cx);
        let side = if viewport.width < px(1360.) {
            460.
        } else {
            500.
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(self.render_stage(draft, viewport, side, cx))
                    .child(self.render_action(draft, false, cx)),
            )
            .child(
                div()
                    .id("settings")
                    .w(px(side))
                    .flex_none()
                    .overflow_y_scroll()
                    .border_l_1()
                    .border_color(c.line)
                    .bg(c.panel)
                    .child(self.render_sensor(snap, draft, false, cx).p_6().gap_5())
                    .child(
                        self.render_led(draft, false, cx)
                            .p_6()
                            .gap_5()
                            .border_t_1()
                            .border_color(c.line),
                    ),
            )
    }

    fn render_narrow(
        &self,
        snap: &Snapshot,
        draft: &ProfileSettings,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let c = theme::roles(cx);
        const SCALE: f32 = 0.6;
        let rows = (0..BUTTONS.len()).map(|i| {
            let colors = self.button_colors(i, draft, c);
            Button::new(("button", i))
                .h(px(46.))
                .w_full()
                .px_3()
                .accessibility_label(self.button_a11y_label(i, draft))
                .bg(colors.fill)
                .border_color(colors.border)
                .selected(self.button == i)
                .toggled(self.button == i)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(badge(i, c))
                        .child(
                            div()
                                .flex_1()
                                .text_color(colors.label)
                                .child(BUTTON_LABELS[i]),
                        )
                        .child(
                            div()
                                .text_color(colors.text)
                                .child(model::describe(draft.button(i))),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select_button(i, cx)))
        });
        // The numbers that match the picture to the list.
        const BADGES: [(f32, f32); 5] = [
            (84., 120.),
            (196., 120.),
            (140., 95.),
            (0., 316.),
            (0., 252.),
        ];
        let look = self.look(draft, c);
        let picture = div()
            .relative()
            .flex_none()
            .ml_4()
            .w(px(picture::ART.0 * SCALE))
            .h(px(picture::ART.1 * SCALE))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        picture::paint_mouse(bounds.origin, SCALE, &look, window)
                    },
                )
                .size_full(),
            )
            .children(BADGES.into_iter().enumerate().map(|(i, (x, y))| {
                badge(i, c)
                    .absolute()
                    .left(px(x * SCALE - 10.))
                    .top(px(y * SCALE - 10.))
            }))
            .children(self.hit_areas((0., 0.), SCALE, cx));
        div()
            .id("body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_8()
                    .px_5()
                    .py_3()
                    .child(picture)
                    .child(div().flex_1().flex().flex_col().gap_2().children(rows)),
            )
            .child(self.render_action(draft, true, cx))
            .child(
                self.render_sensor(snap, draft, true, cx)
                    .px_5()
                    .py_4()
                    .gap_3()
                    .border_t_1()
                    .border_color(c.line),
            )
            .child(
                self.render_led(draft, true, cx)
                    .px_5()
                    .py_4()
                    .gap_3()
                    .border_t_1()
                    .border_color(c.line),
            )
    }

    /// The colours of a button's entry.
    fn button_colors(&self, i: usize, draft: &ProfileSettings, c: &Roles) -> Entry {
        let selected = self.button == i;
        if self.button_pending(i, draft) {
            let border = if selected {
                c.pending
            } else {
                c.pending.opacity(0.5)
            };
            Entry {
                fill: c.pending_fill,
                border,
                text: c.pending_text,
                label: c.muted_on_fill,
            }
        } else if selected {
            Entry {
                fill: c.accent_fill,
                border: c.accent,
                text: c.accent_text,
                label: c.muted_on_fill,
            }
        } else {
            Entry {
                fill: c.panel,
                border: c.line,
                text: c.text,
                label: c.muted,
            }
        }
    }

    fn button_pending(&self, i: usize, draft: &ProfileSettings) -> bool {
        self.settings()
            .is_some_and(|s| s.button(i) != draft.button(i))
    }

    fn button_a11y_label(&self, i: usize, draft: &ProfileSettings) -> SharedString {
        let name = BUTTON_LABELS[i];
        let action = model::describe(draft.button(i));
        if let Some(base) = self.settings().filter(|s| s.button(i) != draft.button(i)) {
            format!(
                "{name}: {action}, unsaved (was {})",
                model::describe(base.button(i))
            )
            .into()
        } else {
            format!("{name}: {action}").into()
        }
    }

    fn look(&self, draft: &ProfileSettings, c: &Roles) -> Look {
        let led = draft.function.led;
        let color: Hsla = rgb(led_rgb(&led)).into();
        let mut pending = [false; 5];
        for (i, p) in pending.iter_mut().enumerate() {
            *p = self.button_pending(i, draft);
        }
        let led_color = if led.brightness == 0 {
            gpui_kit::transparent_black()
        } else {
            color.opacity(0.20 + 0.80 * f32::from(led.brightness) / 100.)
        };
        Look {
            selected: self.button,
            hovered: self.hovered,
            pending,
            led: led_color,
            colors: *c,
        }
    }

    /// Invisible elements over the picture that select the button they cover.
    fn hit_areas(
        &self,
        origin: (f32, f32),
        scale: f32,
        cx: &Context<Self>,
    ) -> Vec<impl IntoElement> {
        picture::HIT_AREAS
            .into_iter()
            .enumerate()
            .map(|(i, (x, y, w, h))| {
                div()
                    .id(("picture", i))
                    .absolute()
                    .left(px(origin.0 + x * scale))
                    .top(px(origin.1 + y * scale))
                    .w(px(w * scale))
                    .h(px(h * scale))
                    .cursor_pointer()
                    .occlude()
                    .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                        if *on {
                            this.hovered = Some(i);
                        } else if this.hovered == Some(i) {
                            this.hovered = None;
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_button(i, cx)))
                    .test_support()
            })
            .collect()
    }

    /// The picture with a label for each button around it.
    fn render_stage(
        &self,
        draft: &ProfileSettings,
        viewport: Size<Pixels>,
        side: f32,
        cx: &Context<Self>,
    ) -> Div {
        let c = theme::roles(cx);
        // The real size is only known once the frame is laid out; the first
        // frame uses a guess.
        let guess = size(viewport.width - px(side), viewport.height - px(260.));
        let layout = StageLayout::new(self.stage.unwrap_or(guess));
        let look = self.look(draft, c);
        let view = cx.weak_entity();
        let known = self.stage;
        let base = self.settings();
        let labels = (0..BUTTONS.len()).map(|i| {
            let (x, y) = layout.callouts[i];
            let colors = self.button_colors(i, draft, c);
            let was = base
                .filter(|s| s.button(i) != draft.button(i))
                .map(|s| format!("was {}", model::describe(s.button(i))));
            Button::new(("button", i))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(layout.callout_width))
                .h(px(picture::CALLOUT_HEIGHT))
                .px_3()
                .accessibility_label(self.button_a11y_label(i, draft))
                .bg(colors.fill)
                .border_color(colors.border)
                .selected(self.button == i)
                .toggled(self.button == i)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .gap_2()
                                .text_xs()
                                .text_color(colors.label)
                                .child(BUTTON_LABELS[i])
                                .children(was.map(|was| {
                                    div()
                                        .min_w_0()
                                        .text_ellipsis()
                                        .text_color(c.pending_text)
                                        .child(was)
                                })),
                        )
                        .child(
                            div()
                                .text_ellipsis()
                                .text_color(colors.text)
                                .child(model::describe(draft.button(i))),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select_button(i, cx)))
        });
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        if known != Some(bounds.size) {
                            let area = bounds.size;
                            window.defer(cx, move |_, cx| {
                                view.update(cx, |view, cx| {
                                    view.stage = Some(area);
                                    cx.notify();
                                })
                                .ok();
                            });
                        }
                    },
                    move |bounds, _, window, _| layout.paint(bounds.origin, &look, window),
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .children(self.hit_areas(layout.origin, layout.scale, cx))
            .children(labels)
    }

    /// What the selected button does, and the other things it could do.
    fn render_action(&self, draft: &ProfileSettings, narrow: bool, cx: &Context<Self>) -> Div {
        let c = theme::roles(cx);
        let button = self.button;
        let current = draft.button(button);
        let pending = self.button_pending(button, draft);
        let kinds = segmented(
            "kind",
            ActionKind::ALL.map(|k| (k.label().into(), k == self.kind)),
            // Amber only once the choice is made, not while looking around.
            pending && ActionKind::of(current) == self.kind,
            |this, i, window, cx| this.pick_kind(ActionKind::ALL[i], window, cx),
            cx,
        );
        let options: AnyElement = match self.kind {
            ActionKind::Default => {
                hint("Works the way the mouse came from the factory.", c).into_any_element()
            }
            ActionKind::Off => hint("Pressing it does nothing.", c).into_any_element(),
            ActionKind::Mouse | ActionKind::Media => div()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(
                    self.kind
                        .choices()
                        .into_iter()
                        .enumerate()
                        .map(|(i, choice)| {
                            let on = choice == current;
                            Button::new(("choice", i))
                                .label(model::describe(choice))
                                .selected(on)
                                .toggled(on)
                                .when(on, |b| {
                                    let (bg, border, text) = picked(pending, c);
                                    b.bg(bg).border_color(border).text_color(text)
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.edit(cx, |d| d.set_button(button, choice));
                                    cx.notify();
                                }))
                        }),
                )
                .into_any_element(),
            ActionKind::Keyboard => self.render_shortcut(current, cx).into_any_element(),
        };
        div()
            .flex_none()
            .map(|d| if narrow { d.px_5() } else { d.px_6() })
            .py_4()
            .flex()
            .flex_col()
            .gap_3()
            .border_t_1()
            .border_color(c.line)
            .bg(c.panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(div().flex_none().whitespace_nowrap().child(heading(
                        "action-heading",
                        2,
                        format!("{} does", BUTTON_LABELS[button]),
                    )))
                    .child(kinds),
            )
            .child(
                div()
                    .min_h(px(CONTROL_HEIGHT))
                    .flex()
                    .items_center()
                    .child(options),
            )
    }

    fn render_shortcut(&self, current: ButtonChoice, cx: &Context<Self>) -> Div {
        let c = theme::roles(cx);
        let row = div().flex().items_center().flex_wrap().gap_3();
        let bind_esc = Button::new("record-bind-esc")
            .label("Bind Esc")
            .on_click(cx.listener(|this, _, _, cx| {
                let button = this.button;
                this.stop_recording();
                this.edit(cx, |d| {
                    d.set_button(
                        button,
                        ButtonChoice::Remap(KeyAction::Keyboard {
                            modifiers: 0,
                            usage: 0x29,
                        }),
                    )
                });
                cx.notify();
            }));
        if self.recorder.is_some() {
            let (border, content) = match &self.record_error {
                Some(err) => (
                    c.warning,
                    LiveRegion::new("record-error-live", err.clone())
                        .assertive()
                        .text_color(c.warning)
                        .into_any_element(),
                ),
                None => (
                    c.accent,
                    div()
                        .child("Press a key combination, or Esc to cancel")
                        .into_any_element(),
                ),
            };
            return row
                .child(
                    div()
                        .px_3()
                        .h(px(CONTROL_HEIGHT))
                        .flex()
                        .items_center()
                        .rounded_md()
                        .border_1()
                        .border_color(border)
                        .child(content),
                )
                .child(bind_esc)
                .child(
                    Button::new("record-cancel")
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let button = this.button;
                            this.select_button(button, cx)
                        })),
                );
        }
        let keys = match current {
            ButtonChoice::Remap(KeyAction::Keyboard { modifiers, usage }) => {
                keys::parts(modifiers, usage)
            }
            _ => Vec::new(),
        };
        row.child(if keys.is_empty() {
            hint("No shortcut set yet.", c).into_any_element()
        } else {
            div()
                .id("shortcut")
                .flex()
                .gap_1()
                .children(keys.into_iter().map(|k| Kbd::label(k).outline()))
                .into_any_element()
        })
        .child(
            Button::new("record")
                .label("Record a shortcut")
                .on_click(cx.listener(|this, _, window, cx| this.start_recording(window, cx))),
        )
        .child(bind_esc)
    }

    /// Whether the value `get` picks out has an unapplied change.
    fn changed<T: PartialEq>(
        &self,
        draft: &ProfileSettings,
        get: impl Fn(&ProfileSettings) -> T,
    ) -> bool {
        self.settings().is_some_and(|s| get(&s) != get(draft))
    }

    fn render_sensor(
        &self,
        snap: &Snapshot,
        draft: &ProfileSettings,
        narrow: bool,
        cx: &Context<Self>,
    ) -> Div {
        let c = theme::roles(cx);
        let f = draft.function;
        let dpi = u32::from(f.dpi.get());
        let step = u32::from(DPI_STEP);
        let set_dpi = move |value: u32| {
            cx.listener(move |this: &mut Self, _: &gpui_kit::ClickEvent, _, cx| {
                if let Ok(dpi) = Dpi::new(value) {
                    this.edit(cx, |d| d.function.dpi = dpi);
                }
            })
        };
        let dpi_changed = self.changed(draft, |s| s.function.dpi);
        let stepper = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(
                Button::new("dpi-down")
                    .label("−")
                    .accessibility_label("Lower DPI")
                    .disabled(dpi <= u32::from(MIN_DPI))
                    .on_click(set_dpi(dpi.saturating_sub(step).max(u32::from(MIN_DPI)))),
            )
            .child(
                div()
                    .min_w(px(if narrow { 64. } else { 96. }))
                    .text_center()
                    .map(|d| if narrow { d.text_xl() } else { d.text_3xl() })
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .when(dpi_changed, |d| d.text_color(c.pending_text))
                    .child(dpi.to_string()),
            )
            .child(
                Button::new("dpi-up")
                    .label("+")
                    .accessibility_label("Raise DPI")
                    .disabled(dpi >= u32::from(MAX_DPI))
                    .on_click(set_dpi((dpi + step).min(u32::from(MAX_DPI)))),
            );
        let presets = segmented(
            "dpi-preset",
            DPI_PRESETS.map(|v| (v.to_string().into(), dpi == v)),
            dpi_changed,
            |this, i, _, cx| {
                if let Ok(dpi) = Dpi::new(DPI_PRESETS[i]) {
                    this.edit(cx, |d| d.function.dpi = dpi);
                }
            },
            cx,
        );

        let wired = snap.link == Some(Link::Wired);
        let rates = segmented(
            "rate",
            PollingRate::ALL.map(|rate| {
                let star = if wired && rate.hz() > 1000 { "*" } else { "" };
                (
                    format!("{} Hz{star}", rate.hz()).into(),
                    f.polling_rate == rate,
                )
            }),
            self.changed(draft, |s| s.function.polling_rate),
            |this, i, _, cx| {
                this.edit(cx, |d| d.function.polling_rate = PollingRate::ALL[i]);
            },
            cx,
        );
        let rate_note = wired.then(|| hint("* Sony lists 1000 Hz as the maximum on the cable.", c));

        let lift = div()
            .w(px(if narrow { 260. } else { 220. }))
            .child(segmented(
                "lift",
                LIFT_OFFS.map(|(value, label)| (label.into(), f.lift_off == value)),
                self.changed(draft, |s| s.function.lift_off),
                |this, i, _, cx| this.edit(cx, |d| d.function.lift_off = LIFT_OFFS[i].0),
                cx,
            ));
        let motion = Switch::new("motion-sync")
            .accessibility_label("Motion sync")
            .checked(f.motion_sync)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                let on = *on;
                this.edit(cx, |d| d.function.motion_sync = on)
            }));
        let angle = Switch::new("angle-snap")
            .accessibility_label("Angle snap")
            .checked(f.angle_snap)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                let on = *on;
                this.edit(cx, |d| d.function.angle_snap = on)
            }));

        let rate_changed = self.changed(draft, |s| s.function.polling_rate);
        let lift_changed = self.changed(draft, |s| s.function.lift_off);
        let motion_changed = self.changed(draft, |s| s.function.motion_sync);
        let angle_changed = self.changed(draft, |s| s.function.angle_snap);
        let content = div()
            .flex()
            .flex_col()
            .child(heading("sensor-heading", 2, "Sensor"));
        let content = if narrow {
            content
                .child(row(
                    "DPI",
                    dpi_changed,
                    narrow,
                    c,
                    div()
                        .flex_1()
                        .flex()
                        .gap_3()
                        .items_center()
                        .child(stepper)
                        .child(div().flex_1().child(presets)),
                ))
                .child(row(
                    "Polling rate",
                    rate_changed,
                    narrow,
                    c,
                    div().flex_1().child(rates),
                ))
                .children(rate_note)
        } else {
            content
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(row("DPI", dpi_changed, narrow, c, stepper))
                        .child(presets),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(label("Polling rate", rate_changed, c))
                        .child(rates)
                        .children(rate_note),
                )
        };
        content
            .child(row("Lift-off", lift_changed, narrow, c, lift))
            .child(row("Motion sync", motion_changed, narrow, c, motion))
            .child(row("Angle snap", angle_changed, narrow, c, angle))
    }

    fn render_led(&self, draft: &ProfileSettings, narrow: bool, cx: &Context<Self>) -> Div {
        let c = theme::roles(cx);
        let led = draft.function.led;
        let current = led_rgb(&led);
        let swatches = LED_PRESETS
            .into_iter()
            .enumerate()
            .map(|(i, (color, name))| {
                Button::new(("led", i))
                    .accessibility_label(name)
                    // Only the kit's look for "selected": it leaves the
                    // swatch's own colour alone under the pointer.
                    .selected(true)
                    .toggled(current == color)
                    .size(px(26.))
                    .p_0()
                    .rounded(px(6.))
                    .bg(rgb(color))
                    .border_2()
                    .border_color(if current == color { c.accent } else { c.line })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit(cx, |d| {
                            d.function.led = Led {
                                brightness: d.function.led.brightness,
                                red: (color >> 16) as u8,
                                green: (color >> 8) as u8,
                                blue: color as u8,
                            }
                        })
                    }))
            });
        let colour_changed = self.changed(draft, |s| led_rgb(&s.function.led));
        let brightness_changed = self.changed(draft, |s| s.function.led.brightness);
        div()
            .flex()
            .flex_col()
            .child(heading("led-heading", 2, "Status LED"))
            .child(row(
                "Colour",
                colour_changed,
                narrow,
                c,
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(swatches)
                    .child(hint(format!("#{current:06x}"), c)),
            ))
            .child(row(
                "Brightness",
                brightness_changed,
                narrow,
                c,
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(220.))
                            .child(Slider::new(&self.brightness).accessibility_label("Brightness")),
                    )
                    .child(
                        div()
                            .w(px(48.))
                            .whitespace_nowrap()
                            .text_right()
                            .child(format!("{}%", led.brightness)),
                    ),
            ))
    }

    /// One line on where things stand, most pressing first.
    fn render_status(&self, c: &Roles) -> Option<AnyElement> {
        let line = |text: String, color: Hsla, assertive: bool| {
            let live = LiveRegion::new("status-live", text).text_color(color);
            let live = if assertive { live.assertive() } else { live };
            div().id("status").child(live).into_any_element()
        };
        if let Some(err) = &self.error {
            return Some(line(err.clone(), c.warning, true));
        }
        match &self.last_outcome {
            Some(Outcome::Preview { frames, then_save }) => {
                let save = if *then_save {
                    " | then save the profile"
                } else {
                    ""
                };
                return Some(line(
                    format!("Not sent. Would send: {}{save}", frames.join(" | ")),
                    c.text,
                    false,
                ));
            }
            Some(Outcome::Sent { frames, saved }) => {
                let save = if *saved { ", profile saved" } else { "" };
                return Some(line(
                    format!("Sent {frames} frame(s), all acknowledged{save}."),
                    c.success,
                    false,
                ));
            }
            None => {}
        }
        let changes = model::changes(&self.settings()?, &self.draft()?);
        let summary = match changes.as_slice() {
            [] => return None,
            [one] => div()
                .flex()
                .gap_2()
                .child(div().text_color(c.muted).child(one.what))
                .child(one.from.clone())
                .child(div().text_color(c.muted).child("→"))
                .child(div().text_color(c.pending_text).child(one.to.clone())),
            many => div()
                .min_w_0()
                .text_ellipsis()
                .child(many.iter().map(|c| c.what).collect::<Vec<_>>().join(", ")),
        };
        let count = match changes.len() {
            1 => "1 change".to_owned(),
            n => format!("{n} changes"),
        };
        Some(
            div()
                .id("status")
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Tag::custom(c.pending_fill, c.pending_text, c.pending)
                        .child(LiveRegion::new("status-live", count)),
                )
                .child(summary)
                .into_any_element(),
        )
    }

    /// Shown as long as the profile, with its unapplied changes, has no left
    /// click.
    fn render_left_click_warning(
        &self,
        wide: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let c = theme::roles(cx);
        let slot = self.snapshot.as_ref()?.slot;
        if self.confirm.is_none() && self.draft()?.has_left_click() {
            return None;
        }
        let n = slot.get();
        let title = match self.confirm {
            None => format!("No button left-clicks in profile {n}."),
            Some(Risky::Apply) => format!("Send profile {n} without a left click?"),
            Some(Risky::Activate(_)) => {
                format!("Make profile {n} active? None of its buttons left-clicks.")
            }
        };
        let answers = self.confirm.map(|_| {
            div()
                .flex()
                .flex_none()
                .gap_2()
                .child(
                    Button::new("confirm-back")
                        .label("Go back")
                        .track_focus(&self.back_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx))),
                )
                .child(
                    Button::new("confirm-send")
                        .label("Send anyway")
                        .border_color(c.warning)
                        .text_color(c.warning)
                        .on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx))),
                )
        });
        Some(
            div()
                .id("left-click-warning")
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if this.confirm.is_some() && event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.go_back(window, cx);
                    }
                }))
                .flex_none()
                .map(|d| if wide { d.px_6() } else { d.px_5() })
                .py_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_6()
                .border_t_1()
                .border_color(c.warning)
                .bg(c.warning_fill)
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            LiveRegion::new("left-click-live", title)
                                .assertive()
                                .text_color(c.warning),
                        )
                        .child(div().text_xs().child(
                            "To undo it without a mouse, use Tab and Enter in this window, or run:",
                        ))
                        .child(
                            div()
                                .text_xs()
                                .font_family(cx.theme().mono_font_family.clone())
                                .child(left_click::undo_command(slot)),
                        ),
                )
                .children(answers)
                .test_support(),
        )
    }

    fn render_footer(&self, wide: bool, cx: &Context<Self>) -> Div {
        let c = theme::roles(cx);
        let writes = self.device.writes_allowed();
        let mode = if writes {
            hint("Writes are on: Apply sends to the mouse. The bytes have not been checked on a real Mouse-A.", c)
                .text_color(c.pending_text)
        } else {
            hint(
                "Locked: nothing is sent. Start with --allow-write to send.",
                c,
            )
        };
        let save = Switch::new("save-after")
            .checked(self.save_after_apply)
            .label("Also save to onboard memory")
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.save_after_apply = *on;
                cx.notify();
            }));
        let dirty = self.dirty();
        let actions = div()
            .flex()
            .flex_none()
            .gap_2()
            .child(
                Button::new("discard")
                    .label("Discard")
                    .disabled(!dirty)
                    .on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))),
            )
            .child(
                Button::new("apply")
                    .primary()
                    .label(if writes { "Apply" } else { "Preview bytes" })
                    .disabled(!dirty || self.busy || self.confirm.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
            );
        let state = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .children(self.render_status(c))
            .child(mode);
        let bar = div()
            .flex_none()
            .py_3()
            .flex()
            .border_t_1()
            .border_color(c.line);
        if wide {
            bar.min_h(px(72.))
                .px_6()
                .items_center()
                .gap_6()
                .child(state.flex_1())
                .child(div().flex_none().child(save))
                .child(actions)
        } else {
            bar.px_5().flex_col().gap_3().child(state).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(save)
                    .child(actions),
            )
        }
    }
}

fn led_rgb(led: &Led) -> u32 {
    (u32::from(led.red) << 16) | (u32::from(led.green) << 8) | u32::from(led.blue)
}

/// Background, border and text of the value in use, or of one that is picked
/// but not applied.
fn picked(pending: bool, c: &Roles) -> (Hsla, Hsla, Hsla) {
    if pending {
        (c.pending_fill, c.pending, c.pending_text)
    } else {
        (c.accent_fill, c.accent, c.accent_text)
    }
}

/// A row of choices of which one is picked. `pending` marks the pick as not
/// applied yet.
fn segmented<const N: usize>(
    id: &'static str,
    items: [(SharedString, bool); N],
    pending: bool,
    on_pick: impl Fn(&mut SettingsView, usize, &mut Window, &mut Context<SettingsView>) + 'static,
    cx: &Context<SettingsView>,
) -> Div {
    let c = theme::roles(cx);
    let on_pick = Rc::new(on_pick);
    let (bg, border, text) = picked(pending, c);
    div()
        .flex()
        .gap_0p5()
        .p_0p5()
        .rounded_lg()
        .bg(c.raised)
        .children(items.into_iter().enumerate().map(|(i, (label, on))| {
            let on_pick = on_pick.clone();
            Button::new((id, i))
                .ghost()
                .label(label)
                .selected(on)
                .toggled(on)
                .h(px(CONTROL_HEIGHT))
                .px_2()
                .flex_grow(1.)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .when(on, |b| b.bg(bg).border_color(border).text_color(text))
                .on_click(cx.listener(move |this, _, window, cx| on_pick(this, i, window, cx)))
        }))
}

fn heading(id: &'static str, level: usize, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(level)
        .text_base()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(text.into())
        .test_support()
}

fn hint(text: impl Into<SharedString>, c: &Roles) -> Div {
    div().text_xs().text_color(c.muted).child(text.into())
}

fn pending_dot(c: &Roles) -> Div {
    div().size(px(8.)).flex_none().rounded_full().bg(c.pending)
}

fn label(text: &'static str, changed: bool, c: &Roles) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_color(c.muted)
        .child(text)
        .when(changed, |d| d.child(pending_dot(c)))
}

/// A setting's name and its control: side by side in a narrow window, at the
/// two ends of the column otherwise.
fn row(
    text: &'static str,
    changed: bool,
    narrow: bool,
    c: &Roles,
    control: impl IntoElement,
) -> Div {
    let label = label(text, changed, c);
    div()
        .flex()
        .items_center()
        .gap_3()
        .map(|d| {
            if narrow {
                d.child(label.w(px(104.)).flex_none())
            } else {
                d.justify_between().child(label)
            }
        })
        .child(control)
}

/// The number that ties a button on the picture to its row in the list.
fn badge(i: usize, c: &Roles) -> Div {
    div()
        .size(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(c.badge)
        .text_color(c.on_badge)
        .text_xs()
        .child((i + 1).to_string())
}

/// A message in place of the settings.
fn message(
    title: &'static str,
    detail: Option<SharedString>,
    action: Option<AnyElement>,
    c: &Roles,
) -> Div {
    div()
        .flex_1()
        .p_6()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_4()
        .child(heading("message-title", 2, title))
        .children(detail.map(|d| {
            div()
                .max_w(px(560.))
                .text_center()
                .text_color(c.muted)
                .child(d)
        }))
        .children(action)
}

#[cfg(test)]
mod tests {
    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{TestAppContext, WindowHandle};
    use inzone_core::ids::Link;

    use super::*;
    use crate::device::Source;

    fn open(
        cx: &mut TestAppContext,
        allow_writes: bool,
    ) -> (WindowHandle<Root>, Entity<SettingsView>) {
        open_sized(cx, allow_writes, (1200., 820.))
    }

    fn open_sized(
        cx: &mut TestAppContext,
        allow_writes: bool,
        (width, height): (f32, f32),
    ) -> (WindowHandle<Root>, Entity<SettingsView>) {
        cx.update(gpui_kit::init);
        let device = DeviceHandle::spawn(Source::Fake(Link::Dongle), allow_writes);
        let mut content = None;
        let window = cx.open_window(gpui_kit::size(px(width), px(height)), |window, cx| {
            theme::init(theme::Choice::System, window, cx);
            let view = cx.new(|cx| SettingsView::new(device, "Fake mouse".into(), window, cx));
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        (window, content.expect("window built its view"))
    }

    fn click(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        id: impl Into<gpui_kit::ElementId>,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn read<R>(
        cx: &mut TestAppContext,
        view: &Entity<SettingsView>,
        f: impl FnOnce(&SettingsView) -> R,
    ) -> R {
        view.read_with(cx, |v, _| f(v))
    }

    #[gpui_kit::test]
    fn loads_the_active_profile(cx: &mut TestAppContext) {
        let (_, view) = open(cx, false);
        read(cx, &view, |v| {
            assert!(v.error.is_none(), "{:?}", v.error);
            assert_eq!(v.snapshot.as_ref().expect("loaded").slot.get(), 1);
            assert_eq!(v.draft().unwrap().function.dpi.get(), 800);
        });
    }

    #[gpui_kit::test]
    fn clicking_plus_then_apply_previews_the_new_dpi(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, "dpi-up");
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 850)
        });
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert_eq!(
                v.last_outcome,
                Some(Outcome::Preview {
                    frames: vec!["20 07 10 02 10 00".to_owned()],
                    then_save: true,
                })
            );
            // Still the edit, still not what the mouse holds.
            assert_eq!(
                v.snapshot
                    .as_ref()
                    .unwrap()
                    .settings
                    .unwrap()
                    .function
                    .dpi
                    .get(),
                800
            );
        });
    }

    #[gpui_kit::test]
    fn unlocked_apply_sends_then_rereads(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        cx.update_window(window.into(), |_, _, cx| {
            view.update(cx, |v, cx| {
                v.edit(cx, |d| {
                    d.function.polling_rate = PollingRate::Hz4000;
                    d.set_button(4, ButtonChoice::Off);
                })
            })
        })
        .unwrap();
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert!(v.error.is_none(), "{:?}", v.error);
            assert_eq!(
                v.last_outcome,
                Some(Outcome::Sent {
                    frames: 5,
                    saved: true
                })
            );
            let read_back = v.snapshot.as_ref().unwrap().settings.unwrap();
            assert_eq!(read_back.function.polling_rate, PollingRate::Hz4000);
            assert_eq!(read_back.button(4), ButtonChoice::Off);
            assert!(!v.dirty());
        });
    }

    #[gpui_kit::test]
    fn picking_another_profile_reads_it(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        cx.update_window(window.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                v.load(Some(ProfileSlot::new(3).unwrap()), window, cx)
            })
        })
        .unwrap();
        cx.run_until_parked();
        read(cx, &view, |v| {
            assert_eq!(v.snapshot.as_ref().unwrap().slot.get(), 3);
            assert_eq!(v.draft().unwrap().function.dpi.get(), 3200);
        });
    }

    #[gpui_kit::test]
    fn discard_puts_the_slider_back(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        cx.update_window(window.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                v.edit(cx, |d| d.function.led.brightness = 30);
                v.discard(window, cx);
            })
        })
        .unwrap();
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.led.brightness, 100);
        });
        let slider = read(cx, &view, |v| v.brightness.clone());
        slider.read_with(cx, |s, _| assert_eq!(s.value().start(), 100.));
    }

    fn press(cx: &mut TestAppContext, window: WindowHandle<Root>, key: &'static str) {
        let keystroke = Keystroke::parse(key).unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_keystroke(keystroke, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn clicking_the_picture_then_a_media_key_remaps_that_button(cx: &mut TestAppContext) {
        for size in [(1200., 820.), (760., 880.)] {
            let (window, view) = open_sized(cx, false, size);
            click(cx, window, ("picture", 3usize));
            click(cx, window, ("kind", 3usize));
            read(cx, &view, |v| {
                assert_eq!(v.button, 3);
                // Looking at the media keys is not a change yet.
                assert!(!v.dirty());
            });
            click(cx, window, ("choice", 0usize));
            read(cx, &view, |v| {
                assert_eq!(
                    v.draft().unwrap().button(3),
                    ButtonChoice::Remap(KeyAction::Media(0xcd))
                );
            });
        }
    }

    #[gpui_kit::test]
    fn a_shortcut_is_recorded_onto_the_selected_button(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, ("button", 4usize));
        click(cx, window, ("kind", 4usize));
        read(cx, &view, |v| assert!(v.recorder.is_none()));
        click(cx, window, "record");
        read(cx, &view, |v| assert!(v.recorder.is_some()));
        press(cx, window, "f25");
        read(cx, &view, |v| {
            assert!(v.record_error.is_some());
            assert!(v.recorder.is_some());
        });
        press(cx, window, "ctrl-shift-z");
        read(cx, &view, |v| {
            assert!(v.recorder.is_none());
            assert_eq!(
                v.draft().unwrap().button(4),
                ButtonChoice::Remap(KeyAction::Keyboard {
                    modifiers: 0b11,
                    usage: 0x1d
                })
            );
        });
        // Recording is over, so keys do nothing to the button any more.
        press(cx, window, "a");
        read(cx, &view, |v| {
            assert_eq!(
                model::describe(v.draft().unwrap().button(4)),
                "Ctrl+Shift+Z"
            );
        });
    }

    #[gpui_kit::test]
    fn recording_can_be_cancelled_with_escape_and_escape_can_be_bound_explicitly(
        cx: &mut TestAppContext,
    ) {
        let (window, view) = open(cx, false);
        click(cx, window, ("button", 4usize));
        click(cx, window, ("kind", 4usize));
        read(cx, &view, |v| {
            assert!(v.recorder.is_none());
            assert!(!v.dirty());
        });
        click(cx, window, "record");
        read(cx, &view, |v| assert!(v.recorder.is_some()));
        press(cx, window, "escape");
        read(cx, &view, |v| {
            assert!(v.recorder.is_none());
            assert!(!v.dirty());
            assert_eq!(v.draft().unwrap().button(4), ButtonChoice::Default);
        });
        click(cx, window, "record-bind-esc");
        read(cx, &view, |v| {
            assert_eq!(
                v.draft().unwrap().button(4),
                ButtonChoice::Remap(KeyAction::Keyboard {
                    modifiers: 0,
                    usage: 0x29
                })
            );
        });
    }

    #[gpui_kit::test]
    fn button_selectors_and_profiles_expose_accessible_labels(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt as _;
        let (window, view) = open(cx, false);
        click(cx, window, ("button", 4usize));
        click(cx, window, ("kind", 1usize));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.find_by_label("Left: Default");
            window.find_by_label("Right: Default");
            window.find_by_label("Middle: Default");
            window.find_by_label("Side 1: Default");
            window.find_by_label("Side 2: Off, unsaved (was Default)");
            window.find_by_label("1. Fake 800, active, unsaved changes");
            let headings = window.find_all_by_role(Role::Heading);
            assert!(headings.len() >= 4, "got {} headings", headings.len());
        })
        .unwrap();
        // Confirm state locks profile switching and activation.
        click(cx, window, ("button", 0usize));
        click(cx, window, ("kind", 1usize));
        let (window_w, view_w) = open(cx, true);
        turn_left_off(cx, window_w);
        click(cx, window_w, "apply");
        read(cx, &view_w, |v| assert_eq!(v.confirm, Some(Risky::Apply)));
        click(cx, window_w, ("profile", 1usize));
        read(cx, &view_w, |v| {
            assert_eq!(v.snapshot.as_ref().unwrap().slot.get(), 1);
            assert_eq!(v.confirm, Some(Risky::Apply));
        });
        drop(view);
    }

    #[gpui_kit::test]
    fn led_brightness_zero_renders_unlit(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        cx.update_window(window.into(), |_, _, cx| {
            view.update(cx, |v, cx| {
                v.edit(cx, |d| d.function.led.brightness = 0);
                let draft = v.draft().unwrap();
                let look = v.look(&draft, theme::roles(cx));
                assert_eq!(look.led.a, 0.0);
            });
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn changes_survive_a_look_at_another_profile_and_a_reload(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, "dpi-up");
        click(cx, window, ("profile", 1usize));
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 1600);
            assert!(!v.dirty());
            assert!(v.edits[0].is_some());
        });
        click(cx, window, ("profile", 0usize));
        click(cx, window, "reload");
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 850);
            assert!(v.dirty());
        });
    }

    #[gpui_kit::test]
    fn making_another_profile_active_keeps_its_changes(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        click(cx, window, ("profile", 1usize));
        click(cx, window, "dpi-up");
        click(cx, window, "activate");
        read(cx, &view, |v| {
            assert!(v.error.is_none(), "{:?}", v.error);
            assert_eq!(v.snapshot.as_ref().unwrap().info.current_profile, 2);
            assert_eq!(v.draft().unwrap().function.dpi.get(), 1650);
            assert!(v.dirty());
        });
    }

    #[gpui_kit::test]
    fn the_wide_and_the_narrow_window_show_the_same_controls(cx: &mut TestAppContext) {
        for size in [(1510., 917.), (1120., 640.), (760., 1400.)] {
            let (window, _) = open_sized(cx, false, size);
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                for id in ["dpi-up", "motion-sync", "angle-snap", "save-after", "apply"] {
                    window.find(id);
                }
                for i in 0..5usize {
                    window.find(("button", i));
                    window.find(("picture", i));
                    window.find(("rate", i));
                }
            })
            .unwrap();
        }
    }

    fn turn_left_off(cx: &mut TestAppContext, window: WindowHandle<Root>) {
        click(cx, window, ("button", 0usize));
        click(cx, window, ("kind", 1usize));
    }

    fn shows(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> bool {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn left_on_mouse(v: &SettingsView) -> ButtonChoice {
        v.snapshot.as_ref().unwrap().settings.unwrap().button(0)
    }

    #[gpui_kit::test]
    fn sending_a_profile_without_left_click_asks_first(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        turn_left_off(cx, window);
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert_eq!(v.confirm, Some(Risky::Apply));
            assert_eq!(v.last_outcome, None);
        });
        click(cx, window, "confirm-back");
        read(cx, &view, |v| {
            assert_eq!(v.confirm, None);
            assert!(v.dirty());
            assert_eq!(left_on_mouse(v), ButtonChoice::Default);
        });
        click(cx, window, "apply");
        click(cx, window, "confirm-send");
        read(cx, &view, |v| {
            assert_eq!(left_on_mouse(v), ButtonChoice::Off);
            assert!(!v.dirty());
        });
        // Undoing it takes no question.
        click(cx, window, ("kind", 0usize));
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert_eq!(v.confirm, None);
            assert_eq!(left_on_mouse(v), ButtonChoice::Default);
        });
    }

    #[gpui_kit::test]
    fn the_question_can_be_answered_from_the_keyboard(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        turn_left_off(cx, window);
        for back in ["escape", "enter"] {
            click(cx, window, "apply");
            type_key(cx, window, back);
            read(cx, &view, |v| {
                assert_eq!(v.confirm, None, "{back}");
                assert_eq!(left_on_mouse(v), ButtonChoice::Default, "{back}");
            });
        }
        click(cx, window, "apply");
        type_key(cx, window, "tab");
        type_key(cx, window, "enter");
        read(cx, &view, |v| {
            assert_eq!(left_on_mouse(v), ButtonChoice::Off)
        });
    }

    /// A whole key press, up included, sent to whatever has the focus.
    fn type_key(cx: &mut TestAppContext, window: WindowHandle<Root>, key: &'static str) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn activating_goes_by_what_the_mouse_holds(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        click(cx, window, ("profile", 1usize));
        turn_left_off(cx, window);
        // Not applied, so the profile on the mouse still clicks.
        click(cx, window, "activate");
        read(cx, &view, |v| {
            assert_eq!(v.confirm, None);
            assert_eq!(v.snapshot.as_ref().unwrap().info.current_profile, 2);
        });
        click(cx, window, "apply");
        click(cx, window, "confirm-send");

        click(cx, window, ("profile", 0usize));
        click(cx, window, "activate");
        click(cx, window, ("profile", 1usize));
        click(cx, window, "activate");
        read(cx, &view, |v| {
            assert_eq!(
                v.confirm,
                Some(Risky::Activate(ProfileSlot::new(2).unwrap()))
            );
            assert_eq!(v.snapshot.as_ref().unwrap().info.current_profile, 1);
        });
        click(cx, window, "confirm-send");
        read(cx, &view, |v| {
            assert_eq!(v.snapshot.as_ref().unwrap().info.current_profile, 2)
        });
    }

    #[gpui_kit::test]
    fn a_locked_window_warns_but_does_not_ask(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        assert!(!shows(cx, window, "left-click-warning"));
        turn_left_off(cx, window);
        assert!(shows(cx, window, "left-click-warning"));
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert_eq!(v.confirm, None);
            assert!(matches!(v.last_outcome, Some(Outcome::Preview { .. })));
        });
        // Another button taking over the left click settles it.
        click(cx, window, ("button", 4usize));
        click(cx, window, ("kind", 2usize));
        click(cx, window, ("choice", 0usize));
        assert!(!shows(cx, window, "left-click-warning"));
    }

    #[gpui_kit::test]
    fn an_open_window_takes_a_change_of_theme(cx: &mut TestAppContext) {
        let (window, _) = open(cx, false);
        let mut seen = Vec::new();
        for choice in [theme::Choice::Light, theme::Choice::Dark] {
            cx.update_window(window.into(), |_, window, cx| {
                theme::init(choice, window, cx);
                window.render_frame(cx);
                let background = theme::roles(cx).background;
                // The kit's own components switch along.
                assert_eq!(cx.theme().background, background);
                seen.push(background);
            })
            .unwrap();
        }
        assert!(seen[0].l > 0.9 && seen[1].l < 0.1, "{seen:?}");
    }
}
