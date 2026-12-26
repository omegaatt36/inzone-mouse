//! The settings window: a picture of the mouse to pick a button from, the
//! picked button's action under it, and the sensor and LED beside it. Narrow
//! windows stack the same parts and scroll.

mod actions;
mod layout;
mod led;
mod profile;
mod sensor;
mod stage;
mod status;

use std::rc::Rc;

use gpui_kit::base::{Radio, RadioGroup, Tab, Tabs};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState, NumberInput};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
};
use gpui_kit::{
    canvas, div, prelude::*, px, rgb, size, AnyElement, Axis, Bounds, ClipboardItem, Context,
    Corners, DispatchPhase, Div, Entity, FocusHandle, Focusable as _, Hsla, KeyDownEvent,
    Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection,
    Pixels, Point, Rgba, Role, SharedString, Size, Subscription, Task, TestSupportExt as _, Window,
};
use inzone_backup::{Kept, Store};
use inzone_core::frame::Frame;
use inzone_core::ids::Link;
use inzone_core::left_click;
use inzone_core::profile::{ButtonChoice, ProfileSettings};
use inzone_core::read::{BatteryLevel, KeyAction, Led, Model, Notification, BUTTONS};
use inzone_core::settings::{Dpi, LiftOff, PollingRate, ProfileSlot, DPI_STEP, MAX_DPI, MIN_DPI};
use inzone_core::write::{self, MAX_PROFILE_NAME_CHARS};
use inzone_picture::Camera;
use inzone_transaction::Keep;
use inzone_transport::AnyMouse;

use crate::backups::{BackupsEvent, BackupsPage};
use crate::device::{self, DeviceEvent, DeviceHandle, Outcome, Stored};
use crate::draft::{Control, ProfileDraft, ProfileMeta};
use crate::keys;
use crate::model::{self, ActionKind, Snapshot, BUTTON_LABELS};
use crate::picture::{self, Look, StageLayout};
use crate::portrait::Portrait;
use crate::theme::{self, Roles};

/// Side of the picture in a narrow window, and while the mouse is out of reach.
const NARROW_PICTURE: f32 = 300.;
const SMALL_PICTURE: f32 = 260.;

/// The most frames a preview spells out.
const SHOWN_FRAMES: usize = 8;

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

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyOption {
    usage: u8,
    title: SharedString,
}

impl SelectItem for KeyOption {
    type Value = u8;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &u8 {
        &self.usage
    }
}

/// The smallest window that gets the picture with labels around it.
const WIDE: (f32, f32) = (1120., 640.);
const CONTROL_HEIGHT: f32 = 32.;
const MUTE_MEDIA_USAGE: u16 = 0xe2;

/// The colours of one button's entry in the picture or the list.
struct Entry {
    fill: Hsla,
    border: Hsla,
    text: Hsla,
    label: Hsla,
}

/// A write or close action that waits for the user to confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Risky {
    Apply,
    Activate(ProfileSlot),
    /// What to restore is in `to_restore`.
    Restore,
    CloseWindow,
}

/// The shown profile's unapplied changes as requests to the mouse.
struct Pending {
    slot: ProfileSlot,
    frames: Vec<Frame>,
    /// Turn the profile on or off. Not a frame yet: one byte holds the flags
    /// of all profiles, and only the mouse knows the others for sure.
    enable: Option<bool>,
    /// Whether `frames` change anything that a profile save stores.
    has_settings: bool,
}

/// What the mouse holds once a write of the user's changes has gone through.
struct Applied {
    settings: Option<ProfileSettings>,
    meta: Option<ProfileMeta>,
}

/// The picture being dragged to another angle, or about to be.
struct Turn {
    from: Point<Pixels>,
    camera: Camera,
    /// The button under the pointer, picked if this turns out to be a click.
    button: Option<usize>,
    moved: bool,
}

pub struct SettingsView {
    device: DeviceHandle,
    /// Where the mouse is backed up before every write.
    store: Store,
    source_label: SharedString,
    snapshot: Option<Snapshot>,
    /// Unapplied changes, one entry per profile, so that looking at another
    /// profile does not lose them.
    drafts: [ProfileDraft; 4],
    save_after_apply: bool,
    busy: bool,
    error: Option<String>,
    last_outcome: Option<Outcome>,
    /// The backup made for the write that `last_outcome` is about.
    before_write: Option<Kept>,
    /// The page that takes the place of the settings while it is open.
    backups: Option<(Entity<BackupsPage>, Subscription)>,
    to_restore: Option<Kept>,
    /// The button the action panel is about.
    button: usize,
    /// The group of actions on show, which may differ from the button's own
    /// while the user is still choosing.
    kind: ActionKind,
    hovered: Option<usize>,
    camera: Camera,
    turn: Option<Turn>,
    portrait: Entity<Portrait>,
    /// Where the picture was in the last frame.
    portrait_bounds: Bounds<Pixels>,
    picture_focus: FocusHandle,
    test_mode: bool,
    pressed: [bool; 5],
    /// Listens for a keyboard shortcut while it is there.
    recorder: Option<Subscription>,
    record_error: Option<String>,
    focus: FocusHandle,
    confirm: Option<Risky>,
    allow_close: bool,
    /// The harmless answer to `confirm`. It gets the focus, so that the
    /// question can be answered without a mouse and Enter alone sends nothing.
    back_focus: FocusHandle,
    /// Size of the picture's area in the last frame.
    stage: Option<Size<Pixels>>,
    brightness: Entity<SliderState>,
    dpi_input: Entity<InputState>,
    dpi_slider: Entity<SliderState>,
    profile_name_input: Entity<InputState>,
    led_picker: Entity<ColorPickerState>,
    key_select: Entity<SelectState<SearchableVec<KeyOption>>>,
    manual_shortcut: bool,
    show_right_modifiers: bool,
    /// Modifiers ticked in the picker before a key was chosen. A shortcut
    /// needs its key, so until then they are no change.
    loose_modifiers: u8,
    show_change_details: bool,
    copied_undo: bool,
    copied_preview: bool,
    syncing_controls: bool,
    _subscriptions: Vec<Subscription>,
    _events_task: Option<Task<()>>,
    _job: Option<Task<()>>,
}

impl SettingsView {
    pub fn new(
        device: DeviceHandle,
        store: Store,
        source_label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let brightness = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.));
        let dpi_slider = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.001));
        let dpi_input = cx.new(|cx| {
            InputState::new(window, cx)
                .step(f64::from(DPI_STEP))
                .min(f64::from(MIN_DPI))
                .max(f64::from(MAX_DPI))
                .validate(|s, _| s.is_empty() || s.bytes().all(|b| b.is_ascii_digit()))
        });
        let profile_name_input = cx.new(|cx| {
            InputState::new(window, cx).validate(|s, _| s.chars().count() <= MAX_PROFILE_NAME_CHARS)
        });
        let led_picker = cx.new(|cx| ColorPickerState::new(window, cx));
        let key_items: Vec<KeyOption> = keys::all_key_choices()
            .into_iter()
            .map(|(usage, label)| KeyOption {
                usage,
                title: label.into(),
            })
            .collect();
        let key_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(key_items), None, window, cx).searchable(true)
        });

        let portrait = cx.new(|_| Portrait::default());

        let subscriptions = vec![
            cx.observe(&portrait, |_, _, cx| cx.notify()),
            cx.subscribe(&brightness, |this, _, event, cx| {
                if this.syncing_controls {
                    return;
                }
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let value = value.start().round().clamp(0., 100.) as u8;
                this.edit_from(Some(Control::Brightness), cx, |d| {
                    d.function.led.brightness = value
                });
                if matches!(event, SliderEvent::Release(_)) {
                    this.let_go();
                }
            }),
            cx.subscribe_in(&dpi_slider, window, |this, _, event, window, cx| {
                if this.syncing_controls {
                    return;
                }
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let released = matches!(event, SliderEvent::Release(_));
                let dpi = slider_to_dpi(value.start());
                this.syncing_controls = true;
                this.dpi_input
                    .update(cx, |s, cx| s.set_value(dpi.get().to_string(), window, cx));
                this.syncing_controls = false;
                this.edit_from(Some(Control::Dpi), cx, |d| d.function.dpi = dpi);
                if released {
                    this.let_go();
                }
            }),
            cx.subscribe_in(&dpi_input, window, |this, input, event, window, cx| {
                if this.syncing_controls {
                    return;
                }
                match event {
                    InputEvent::Change => {
                        let text = input.read(cx).value();
                        if let Ok(raw) = text.trim().parse::<u32>() {
                            if let Ok(dpi) = Dpi::new(raw) {
                                this.syncing_controls = true;
                                this.dpi_slider.update(cx, |s, cx| {
                                    s.set_value(dpi_to_slider(dpi.get()), window, cx)
                                });
                                this.syncing_controls = false;
                                this.edit_from(Some(Control::Dpi), cx, |d| d.function.dpi = dpi);
                            }
                        }
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        let text = input.read(cx).value();
                        let current = this.draft().map(|d| d.function.dpi);
                        let dpi = snap_dpi_text(&text).or(current);
                        if let Some(dpi) = dpi {
                            this.syncing_controls = true;
                            this.dpi_input
                                .update(cx, |s, cx| s.set_value(dpi.get().to_string(), window, cx));
                            this.dpi_slider.update(cx, |s, cx| {
                                s.set_value(dpi_to_slider(dpi.get()), window, cx)
                            });
                            this.syncing_controls = false;
                            this.edit_from(Some(Control::Dpi), cx, |d| d.function.dpi = dpi);
                        }
                        this.let_go();
                    }
                    InputEvent::Focus => {}
                }
            }),
            cx.subscribe_in(&led_picker, window, |this, _, event, _, cx| {
                if this.syncing_controls {
                    return;
                }
                let ColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                let rgba: Rgba = (*color).into();
                let ch = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
                // The picker does not say when a drag in it ends, so all that
                // is picked in a row is one step.
                this.edit_from(Some(Control::LedColour), cx, |d| {
                    d.function.led.red = ch(rgba.r);
                    d.function.led.green = ch(rgba.g);
                    d.function.led.blue = ch(rgba.b);
                });
            }),
            cx.subscribe(&key_select, |this, _, event: &SelectEvent<_>, cx| {
                if this.syncing_controls {
                    return;
                }
                if let SelectEvent::Confirm(Some(usage)) = event {
                    let (modifiers, _) = this.manual_pick();
                    this.set_shortcut(modifiers, *usage, cx);
                }
            }),
            cx.subscribe(
                &profile_name_input,
                |this, input, event: &InputEvent, cx| {
                    if this.syncing_controls {
                        return;
                    }
                    match event {
                        InputEvent::Change => {
                            let name = input.read(cx).value().to_string();
                            this.edit_meta(Some(Control::Name), cx, |m| m.name = name);
                        }
                        InputEvent::PressEnter { .. } | InputEvent::Blur => this.let_go(),
                        InputEvent::Focus => {}
                    }
                },
            ),
        ];

        let mut view = Self {
            device,
            store,
            source_label,
            snapshot: None,
            drafts: Default::default(),
            save_after_apply: true,
            busy: false,
            error: None,
            last_outcome: None,
            before_write: None,
            backups: None,
            to_restore: None,
            // Side 2: the main buttons are the ones people rarely remap.
            button: 4,
            kind: ActionKind::Default,
            hovered: None,
            camera: picture::ANGLES[0].1,
            turn: None,
            portrait,
            portrait_bounds: Bounds::default(),
            picture_focus: cx.focus_handle().tab_stop(true),
            test_mode: false,
            pressed: [false; 5],
            recorder: None,
            record_error: None,
            focus: cx.focus_handle(),
            confirm: None,
            allow_close: false,
            back_focus: cx.focus_handle(),
            stage: None,
            brightness,
            dpi_input,
            dpi_slider,
            profile_name_input,
            led_picker,
            key_select,
            manual_shortcut: false,
            show_right_modifiers: false,
            loose_modifiers: 0,
            show_change_details: false,
            copied_undo: false,
            copied_preview: false,
            syncing_controls: false,
            _subscriptions: subscriptions,
            _events_task: None,
            _job: None,
        };
        if let Some(rx) = view.device.take_events() {
            view._events_task = Some(cx.spawn_in(window, async move |this, cx| loop {
                let mut batch = Vec::new();
                while let Ok(ev) = rx.try_recv() {
                    batch.push(ev);
                }
                if !batch.is_empty() {
                    let alive = this
                        .update_in(cx, |view, window, cx| {
                            for ev in batch {
                                view.handle_event(ev, window, cx);
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                if this.upgrade().is_none() {
                    break;
                }
            }));
        }
        let view_weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view_weak
                .update(cx, |view, cx| view.request_close(window, cx))
                .unwrap_or(true)
        });
        window.focus(&view.focus, cx);
        view.load(None, window, cx);
        view
    }

    pub fn handle_event(
        &mut self,
        event: DeviceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DeviceEvent::Notification(notif) => {
                let Some(snap) = self.snapshot.as_mut() else {
                    return;
                };
                match notif {
                    Notification::ActiveProfile(slot) => {
                        if let Some(info) = snap.info.as_mut() {
                            info.current_profile = slot.get();
                        }
                    }
                    // On the cable the radio link does not matter.
                    Notification::WirelessConnected(_) if snap.link != Some(Link::Dongle) => {}
                    Notification::WirelessConnected(false) => {
                        snap.lose_mouse();
                        self.stop_recording();
                        if self.confirm != Some(Risky::CloseWindow) {
                            self.confirm = None;
                        }
                    }
                    Notification::WirelessConnected(true) => {
                        if snap.wireless_connected == Some(false) {
                            let slot = snap.slot;
                            self.load(slot, window, cx);
                        }
                    }
                    Notification::Charging(charging) => {
                        if let Some(power) = snap.power.as_mut() {
                            power.charging = charging;
                        }
                    }
                    Notification::Battery(level) => {
                        if let Some(power) = snap.power.as_mut() {
                            power.level = level;
                        }
                    }
                }
                cx.notify();
            }
            DeviceEvent::Disconnected => {
                self.error = Some("Mouse disconnected. Reconnect and press Reload.".to_owned());
                cx.notify();
            }
        }
    }

    fn settings(&self) -> Option<ProfileSettings> {
        self.snapshot.as_ref()?.settings
    }

    /// What the window shows: the mouse's settings with the user's changes.
    fn draft(&self) -> Option<ProfileSettings> {
        let settings = self.settings()?;
        Some(
            self.drafts[self.edit_index()?]
                .settings()
                .unwrap_or(settings),
        )
    }

    fn base_meta(&self) -> Option<ProfileMeta> {
        let snap = self.snapshot.as_ref()?;
        let i = self.edit_index()?;
        let p = snap.profiles.get(i)?;
        Some(ProfileMeta {
            name: p.name.clone(),
            enabled: p.enabled,
        })
    }

    fn draft_meta(&self) -> Option<ProfileMeta> {
        let base = self.base_meta()?;
        let i = self.edit_index()?;
        Some(self.drafts[i].meta().cloned().unwrap_or(base))
    }

    fn profile_dirty(&self, i: usize) -> bool {
        self.drafts[i].is_dirty()
    }

    fn any_profile_dirty(&self) -> bool {
        (0..4).any(|i| self.profile_dirty(i))
    }

    /// The changes on screen. `None` while the mouse is out of reach, when they
    /// are kept but not shown.
    fn shown_draft(&self) -> Option<&ProfileDraft> {
        self.settings()?;
        Some(&self.drafts[self.edit_index()?])
    }

    fn can_undo(&self) -> bool {
        self.shown_draft().is_some_and(ProfileDraft::can_undo)
    }

    fn can_redo(&self) -> bool {
        self.shown_draft().is_some_and(ProfileDraft::can_redo)
    }

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_undo() && self.edit_index().is_some_and(|i| self.drafts[i].undo()) {
            self.after_history_step(window, cx);
        }
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_redo() && self.edit_index().is_some_and(|i| self.drafts[i].redo()) {
            self.after_history_step(window, cx);
        }
    }

    fn after_history_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.last_outcome = None;
        self.confirm = None;
        self.copied_undo = false;
        self.copied_preview = false;
        self.stop_recording();
        self.sync_controls(window, cx);
        cx.notify();
    }

    pub fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.allow_close || !self.any_profile_dirty() {
            return true;
        }
        self.confirm = Some(Risky::CloseWindow);
        window.focus(&self.back_focus, cx);
        cx.notify();
        false
    }

    fn text_input_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.dpi_input.read(cx).focus_handle(cx).is_focused(window)
            || self
                .profile_name_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn handle_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.recorder.is_some() {
            return;
        }
        if self.confirm.is_some() {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                self.go_back(window, cx);
            }
            return;
        }
        let m = &event.keystroke.modifiers;
        let cmd = if cfg!(target_os = "macos") {
            m.platform && !m.control && !m.alt
        } else {
            m.control && !m.platform && !m.alt
        };
        if !cmd {
            return;
        }
        match event.keystroke.key.as_str() {
            "r" if !m.shift && !self.busy => {
                cx.stop_propagation();
                let slot = self.snapshot.as_ref().and_then(|s| s.slot);
                self.load(slot, window, cx);
            }
            "enter" if !m.shift && self.dirty() && !self.busy => {
                cx.stop_propagation();
                self.apply(window, cx);
            }
            "z" if !m.shift && !self.busy && !self.text_input_focused(window, cx) => {
                cx.stop_propagation();
                self.undo(window, cx);
            }
            "z" if m.shift && !self.busy && !self.text_input_focused(window, cx) => {
                cx.stop_propagation();
                self.redo(window, cx);
            }
            "y" if !m.shift
                && !cfg!(target_os = "macos")
                && !self.busy
                && !self.text_input_focused(window, cx) =>
            {
                cx.stop_propagation();
                self.redo(window, cx);
            }
            _ => {}
        }
    }

    fn edit_meta(
        &mut self,
        control: Option<Control>,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut ProfileMeta),
    ) {
        let (Some(i), Some(base)) = (self.edit_index(), self.base_meta()) else {
            return;
        };
        if !self.drafts[i].edit_meta(base, control, f) {
            return;
        }
        self.last_outcome = None;
        self.copied_undo = false;
        self.copied_preview = false;
        self.confirm = None;
        cx.notify();
    }

    fn edit_index(&self) -> Option<usize> {
        Some(usize::from(self.snapshot.as_ref()?.slot?.get()) - 1)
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
        let meta = self.base_meta();
        self.drafts[i].rebase(&fresh, meta.as_ref());
    }

    fn open_profile(&mut self, slot: ProfileSlot, window: &mut Window, cx: &mut Context<Self>) {
        self.last_outcome = None;
        self.confirm = None;
        self.loose_modifiers = 0;
        self.stop_recording();
        self.load(Some(slot), window, cx);
    }

    /// Points what keeps its own state (the sliders, numeric input, colour
    /// picker, key select, action panel) at the draft.
    fn sync_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.draft() else {
            return;
        };
        self.syncing_controls = true;
        let brightness = f32::from(draft.function.led.brightness);
        self.brightness
            .update(cx, |s, cx| s.set_value(brightness, window, cx));
        let dpi = draft.function.dpi.get();
        self.dpi_input
            .update(cx, |s, cx| s.set_value(dpi.to_string(), window, cx));
        self.dpi_slider
            .update(cx, |s, cx| s.set_value(dpi_to_slider(dpi), window, cx));
        if let Some(meta) = self.draft_meta() {
            self.profile_name_input
                .update(cx, |s, cx| s.set_value(meta.name, window, cx));
        }
        let led_color: Hsla = rgb(led_rgb(&draft.function.led)).into();
        self.led_picker
            .update(cx, |s, cx| s.set_value(led_color, window, cx));
        if self.recorder.is_none() {
            let current = draft.button(self.button);
            self.kind = ActionKind::of(current);
            if let ButtonChoice::Remap(KeyAction::Keyboard { modifiers, usage }) = current {
                if modifiers & 0xf0 != 0 {
                    self.show_right_modifiers = true;
                }
                self.key_select
                    .update(cx, |s, cx| s.set_selected_value(&usage, window, cx));
            } else {
                self.key_select
                    .update(cx, |s, cx| s.set_selected_index(None, window, cx));
            }
        }
        self.syncing_controls = false;
    }

    pub fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ProfileSettings)) {
        self.edit_from(None, cx, f);
    }

    /// Like [`edit`](Self::edit), for a control that passes through many
    /// values: they are one step to undo until [`let_go`](Self::let_go).
    fn edit_from(
        &mut self,
        control: Option<Control>,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut ProfileSettings),
    ) {
        let (Some(i), Some(base)) = (self.edit_index(), self.settings()) else {
            return;
        };
        if !self.drafts[i].edit_settings(base, control, f) {
            return;
        }
        self.last_outcome = None;
        self.copied_undo = false;
        self.copied_preview = false;
        // The question was about the settings as they were.
        self.confirm = None;
        cx.notify();
    }

    fn let_go(&mut self) {
        if let Some(i) = self.edit_index() {
            self.drafts[i].end_run();
        }
    }

    fn set_dpi(&mut self, dpi: Dpi, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |d| d.function.dpi = dpi);
        self.sync_controls(window, cx);
    }

    pub fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.edit_index() {
            self.drafts[i].discard();
        }
        self.last_outcome = None;
        self.confirm = None;
        self.show_change_details = false;
        self.copied_undo = false;
        self.copied_preview = false;
        self.stop_recording();
        self.sync_controls(window, cx);
        cx.notify();
    }

    /// The modifiers and the key that the manual picker shows: the shortcut of
    /// the selected button, or what has been ticked towards one.
    fn manual_pick(&self) -> (u8, Option<u8>) {
        match self.draft().map(|d| d.button(self.button)) {
            Some(ButtonChoice::Remap(KeyAction::Keyboard { modifiers, usage })) => {
                (modifiers, Some(usage))
            }
            _ => (self.loose_modifiers, None),
        }
    }

    fn set_shortcut(&mut self, modifiers: u8, usage: u8, cx: &mut Context<Self>) {
        let button = self.button;
        self.loose_modifiers = 0;
        self.edit(cx, |d| {
            d.set_button(
                button,
                ButtonChoice::Remap(KeyAction::Keyboard { modifiers, usage }),
            )
        });
    }

    fn select_button(&mut self, button: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.button = button;
        self.loose_modifiers = 0;
        self.stop_recording();
        self.sync_controls(window, cx);
        cx.notify();
    }

    fn pick_kind(&mut self, kind: ActionKind, window: &mut Window, cx: &mut Context<Self>) {
        let button = self.button;
        self.stop_recording();
        self.kind = kind;
        match kind {
            ActionKind::Default => {
                self.edit(cx, |d| d.set_button(button, ButtonChoice::Default));
                self.sync_controls(window, cx);
            }
            ActionKind::Off => {
                self.edit(cx, |d| d.set_button(button, ButtonChoice::Off));
                self.sync_controls(window, cx);
            }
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
        self.recorder = Some(cx.intercept_keystrokes(move |event, window, cx| {
            cx.stop_propagation();
            view.update(cx, |view, cx| view.record(&event.keystroke, window, cx))
                .ok();
        }));
        cx.notify();
    }

    fn stop_recording(&mut self) {
        self.recorder = None;
        self.record_error = None;
    }

    fn record(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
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
                self.sync_controls(window, cx);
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

    fn pending_all(&self) -> Result<Pending, String> {
        let snap = self.snapshot.as_ref().ok_or("nothing loaded")?;
        let (Some(before), Some(after), Some(slot)) = (snap.settings, self.draft(), snap.slot)
        else {
            return Err("nothing loaded".into());
        };
        let mut frames = before.frames_to(&after, slot).map_err(|e| e.to_string())?;
        let has_settings = !frames.is_empty();
        let mut enable = None;
        if let (Some(base), Some(draft)) = (self.base_meta(), self.draft_meta()) {
            if base.name != draft.name {
                frames.extend(write::profile_name(slot, &draft.name).map_err(|e| e.to_string())?);
            }
            enable = (base.enabled != draft.enabled).then_some(draft.enabled);
        }
        Ok(Pending {
            slot,
            frames,
            enable,
            has_settings,
        })
    }

    fn pending_changes(&self) -> Vec<model::Change> {
        let mut out = self
            .settings()
            .zip(self.draft())
            .map(|(base, draft)| model::changes(&base, &draft))
            .unwrap_or_default();
        if let (Some(base), Some(draft)) = (self.base_meta(), self.draft_meta()) {
            out.extend(model::meta_changes(
                &base.name,
                base.enabled,
                &draft.name,
                draft.enabled,
            ));
        }
        out
    }

    fn dirty(&self) -> bool {
        self.pending_all()
            .is_ok_and(|p| !p.frames.is_empty() || p.enable.is_some())
    }

    /// Asks before `write` when what it puts in use or into the mouse has no
    /// left click. Returns whether it asked. A locked window sends nothing, so
    /// there is nothing to ask.
    fn ask_first(
        &mut self,
        write: Risky,
        has_left_click: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if has_left_click || !self.device.writes_allowed() {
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
            Some(Risky::Restore) => {
                if let Some(kept) = self.to_restore.take() {
                    self.send_restore(kept, window, cx);
                }
            }
            Some(Risky::CloseWindow) => {
                self.allow_close = true;
                window.remove_window();
            }
            None => {}
        }
    }

    pub fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let safe = self.draft().is_none_or(|d| d.has_left_click());
        if !self.ask_first(Risky::Apply, safe, window, cx) {
            self.send_changes(window, cx);
        }
    }

    fn send_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Pending {
            slot,
            frames,
            enable,
            has_settings,
        } = match self.pending_all() {
            Ok(p) => p,
            Err(err) => {
                self.error = Some(err);
                cx.notify();
                return;
            }
        };
        let save = self.save_after_apply && has_settings;
        let applied = Applied {
            // The mouse goes on reporting what is saved, so a change that is
            // not saved stays one, and a later save takes it along.
            settings: save.then(|| self.draft()).flatten(),
            meta: self.draft_meta(),
        };
        self.run_write(
            slot,
            Some(applied),
            Keep::Restorable,
            window,
            cx,
            move |d, allowed| device::apply(d, allowed, slot, &frames, enable, save),
        );
    }

    /// Makes the profile on show the one in use. What counts for the left
    /// click is what the mouse holds, not changes that are not applied yet.
    pub fn activate(&mut self, slot: ProfileSlot, window: &mut Window, cx: &mut Context<Self>) {
        let safe = self.settings().is_none_or(|s| s.has_left_click());
        if !self.ask_first(Risky::Activate(slot), safe, window, cx) {
            self.send_activate(slot, window, cx);
        }
    }

    fn send_activate(&mut self, slot: ProfileSlot, window: &mut Window, cx: &mut Context<Self>) {
        self.run_write(
            slot,
            None,
            Keep::Restorable,
            window,
            cx,
            move |d, allowed| device::activate(d, allowed, slot),
        );
    }

    /// Puts all four profiles back to how a backup has them. Changes that are
    /// not applied yet stay.
    fn restore(&mut self, kept: Kept, window: &mut Window, cx: &mut Context<Self>) {
        // The page does not know about a write that is still on its way.
        if self.busy {
            return;
        }
        let safe = kept.backup.without_left_click().is_none();
        self.to_restore = Some(kept.clone());
        if !self.ask_first(Risky::Restore, safe, window, cx) {
            self.send_restore(kept, window, cx);
        }
    }

    fn send_restore(&mut self, kept: Kept, window: &mut Window, cx: &mut Context<Self>) {
        self.to_restore = None;
        let Some(slot) = self.snapshot.as_ref().and_then(|s| s.slot) else {
            return;
        };
        self.run_write(slot, None, Keep::AsIs, window, cx, move |d, allowed| {
            device::restore(d, allowed, &kept.backup)
        });
    }

    fn toggle_backups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backups.take().is_none() {
            self.stop_recording();
            let (device, store) = (self.device.clone(), self.store.clone());
            let page = cx.new(|cx| BackupsPage::new(device, store, cx));
            let events = cx.subscribe_in(&page, window, |this, _, event, window, cx| match event {
                BackupsEvent::Restore(kept) => this.restore((**kept).clone(), window, cx),
                BackupsEvent::Close => this.toggle_backups(window, cx),
            });
            self.backups = Some((page, events));
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// `applied` is what the mouse holds once the write has gone through, for
    /// a write that sends the user's changes.
    fn run_write(
        &mut self,
        slot: ProfileSlot,
        applied: Option<Applied>,
        keep: Keep,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&AnyMouse, bool) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        let device = self.device.clone();
        let allowed = device.writes_allowed();
        let store = self.store.clone();
        let write = cx.background_spawn(async move {
            device.write(move |d| device::backed_up(d, allowed, &store, keep, f))
        });
        self.busy = true;
        self._job = Some(cx.spawn_in(window, async move |this, cx| {
            let result = write.await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match result {
                    Ok((outcome, kept)) => {
                        let sent = !matches!(outcome, Outcome::Preview { .. });
                        view.last_outcome = Some(outcome);
                        view.before_write = kept;
                        view.error = None;
                        if sent {
                            // What was sent is no longer a change, so the
                            // read below shows what the mouse made of it, not
                            // what we asked for.
                            if let Some(applied) = applied {
                                view.drafts[usize::from(slot.get()) - 1]
                                    .applied(applied.settings, applied.meta);
                            }
                            view.load(Some(slot), window, cx);
                        }
                    }
                    Err(err) => view.error = Some(format!("{err:#}")),
                }
                if let Some((page, _)) = &view.backups {
                    page.update(cx, |page, cx| page.reload(false, cx));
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_shortcut(event, window, cx)
            }))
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
        let look = match &draft {
            Some(draft) => self.look(&snap, draft, &c),
            None => self.disconnected_look(&snap, &c),
        };
        let side = match &draft {
            Some(_) if wide => self.stage_layout(viewport).side,
            Some(_) => NARROW_PICTURE,
            None => SMALL_PICTURE,
        };
        let turning = self.turn.as_ref().is_some_and(|t| t.moved);
        let camera = self.camera;
        self.portrait.update(cx, |portrait, cx| {
            portrait.order(camera, look.paint(), side, turning, window, cx)
        });
        let page = self.backups.as_ref().map(|(page, _)| page.clone());
        let body: AnyElement = match draft {
            _ if page.is_some() => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .children(page)
                .into_any_element(),
            Some(draft) if wide => self
                .render_wide(&snap, &draft, viewport, cx)
                .into_any_element(),
            Some(draft) => self.render_narrow(&snap, &draft, cx).into_any_element(),
            None => {
                let (title, detail) = if snap.wireless_connected == Some(false) {
                    (
                        "The dongle cannot see the mouse",
                        "To turn it on, hold the button under the mouse for about two seconds. On its USB cable, the mouse answers there and not through the dongle. Changes you have not applied are kept.",
                    )
                } else {
                    (
                        "The mouse answered, but not with its settings",
                        "Press Reload to try again.",
                    )
                };
                if snap.wireless_connected == Some(false) {
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_4()
                        .p_6()
                        .child(
                            // Faded: this is not what the mouse is doing now.
                            div().opacity(0.45).child(self.render_picture(
                                SMALL_PICTURE,
                                false,
                                cx,
                            )),
                        )
                        .child(heading("message-title", 2, title))
                        .child(
                            div()
                                .max_w(px(560.))
                                .text_center()
                                .text_color(c.muted)
                                .child(detail),
                        )
                        .into_any_element()
                } else {
                    message(title, Some(detail.into()), None, &c).into_any_element()
                }
            }
        };
        root.child(self.render_header(&snap, wide, cx))
            .child(body)
            .children(self.render_left_click_warning(wide, cx))
            .child(self.render_footer(wide, cx))
    }
}

impl SettingsView {
    /// Whether the value `get` picks out has an unapplied change.
    fn changed<T: PartialEq>(
        &self,
        draft: &ProfileSettings,
        get: impl Fn(&ProfileSettings) -> T,
    ) -> bool {
        self.settings().is_some_and(|s| get(&s) != get(draft))
    }
}

/// Width of the settings beside the stage.
fn settings_width(viewport: Size<Pixels>) -> f32 {
    if viewport.width < px(1360.) {
        460.
    } else {
        500.
    }
}

fn mouse_button_index(button: MouseButton) -> Option<usize> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Right => Some(1),
        MouseButton::Middle => Some(2),
        MouseButton::Navigate(NavigationDirection::Back) => Some(3),
        MouseButton::Navigate(NavigationDirection::Forward) => Some(4),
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

fn dpi_to_slider(dpi: u16) -> f32 {
    let min = f32::from(MIN_DPI).ln();
    let max = f32::from(MAX_DPI).ln();
    ((f32::from(dpi).ln() - min) / (max - min)).clamp(0., 1.)
}

fn slider_to_dpi(t: f32) -> Dpi {
    let min = f32::from(MIN_DPI).ln();
    let max = f32::from(MAX_DPI).ln();
    let raw = (min + t.clamp(0., 1.) * (max - min)).exp();
    let step = f32::from(DPI_STEP);
    let snapped =
        ((raw / step).round() * step).clamp(f32::from(MIN_DPI), f32::from(MAX_DPI)) as u32;
    Dpi::new(snapped).expect("clamped multiple of DPI_STEP")
}

fn snap_dpi_text(text: &str) -> Option<Dpi> {
    let raw = text.trim().parse::<f64>().ok()?;
    let step = f64::from(DPI_STEP);
    let snapped =
        ((raw / step).round() * step).clamp(f64::from(MIN_DPI), f64::from(MAX_DPI)) as u32;
    Dpi::new(snapped).ok()
}

fn swatch_check_color(hex: u32) -> Hsla {
    let channel = |shift: u32| {
        let v = ((hex >> shift) & 0xff) as f32 / 255.;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0);
    if luminance > 0.179 {
        rgb(0x100f0f).into()
    } else {
        rgb(0xfffcf0).into()
    }
}

fn info_tip(id: &'static str, text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    Button::new(id)
        .xsmall()
        .ghost()
        .icon(IconName::Info)
        .w(px(20.))
        .h(px(20.))
        .p_0()
        .accessibility_label(text.clone())
        .tooltip(text)
        .into_any_element()
}

fn revert_btn(
    id: &'static str,
    what: &'static str,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    Button::new(id)
        .xsmall()
        .ghost()
        .icon(IconName::Undo2)
        .w(px(22.))
        .h(px(22.))
        .p_0()
        .accessibility_label(format!("Revert {what}"))
        .tooltip(format!("Revert {what}"))
        .on_click(on_click)
        .into_any_element()
}

fn label_with(
    text: &'static str,
    changed: bool,
    tip: Option<AnyElement>,
    revert: Option<AnyElement>,
    c: &Roles,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .text_color(c.muted)
        .child(text)
        .children(tip)
        .when(changed, |d| d.child(pending_dot(c)))
        .children(revert)
}

fn row_with(label: Div, narrow: bool, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .map(|d| {
            if narrow {
                d.child(label.w(px(124.)).flex_none())
            } else {
                d.justify_between().child(label)
            }
        })
        .child(control)
}

/// A roving-tabindex radio group styled with the active Flexoki roles.
#[allow(clippy::too_many_arguments)]
fn segmented<const N: usize>(
    group_id: &'static str,
    group_label: &'static str,
    id: &'static str,
    items: [(SharedString, bool); N],
    pending: bool,
    on_pick: impl Fn(&mut SettingsView, usize, &mut Window, &mut Context<SettingsView>) + 'static,
    cx: &mut Context<SettingsView>,
) -> impl IntoElement {
    let c = *theme::roles(cx);
    let on_pick = Rc::new(on_pick);
    let view = cx.weak_entity();
    let (bg, border, text) = picked(pending, &c);
    RadioGroup::new(group_id)
        .axis(Axis::Horizontal)
        .aria_label(group_label)
        .flex()
        .gap_0p5()
        .p_0p5()
        .rounded_lg()
        .bg(c.raised)
        .children(items.into_iter().enumerate().map(|(i, (label, on))| {
            let on_pick = on_pick.clone();
            let view = view.clone();
            let item_id: gpui_kit::ElementId = (id, i).into();
            Radio::new(item_id)
                .checked(on)
                .accessibility_label(label.clone())
                .set_position(i + 1, N)
                .h(px(CONTROL_HEIGHT))
                .px_2()
                .flex()
                .flex_grow(1.)
                .items_center()
                .justify_center()
                .rounded_md()
                .text_sm()
                .whitespace_nowrap()
                .cursor_pointer()
                .border_1()
                .border_color(if on {
                    border
                } else {
                    gpui_kit::transparent_black()
                })
                .when(on, |b| b.bg(bg).text_color(text))
                .when(!on, |b| {
                    b.text_color(c.text).hover(|s| s.bg(c.raised_hover))
                })
                .focus_visible(|s| s.border_2().border_color(c.accent))
                .child(label)
                .on_change(move |checked, _, window, cx| {
                    if checked {
                        view.update(cx, |this, cx| on_pick(this, i, window, cx))
                            .ok();
                    }
                })
        }))
}

pub fn heading(id: &'static str, level: usize, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(level)
        .text_base()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(text.into())
        .test_support()
}

pub fn hint(text: impl Into<SharedString>, c: &Roles) -> Div {
    div().text_xs().text_color(c.muted).child(text.into())
}

fn pending_dot(c: &Roles) -> Div {
    div().size(px(8.)).flex_none().rounded_full().bg(c.pending)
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
    use inzone_transport::fake::{FakeMouse, FakeState, Fault};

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
        let dir = tempfile::tempdir().expect("make a folder");
        let store = Store::new(dir.path());
        // Goes away with the app.
        cx.update(|cx| cx.set_global(Folder(dir)));
        open_with_store(cx, allow_writes, (width, height), store)
    }

    struct Folder(#[allow(dead_code)] tempfile::TempDir);

    impl gpui_kit::Global for Folder {}

    fn open_with_store(
        cx: &mut TestAppContext,
        allow_writes: bool,
        (width, height): (f32, f32),
        store: Store,
    ) -> (WindowHandle<Root>, Entity<SettingsView>) {
        cx.update(gpui_kit::init);
        let device = DeviceHandle::spawn(Source::Fake(Link::Dongle), allow_writes);
        open_with_device(cx, device, (width, height), store)
    }

    fn open_with_device(
        cx: &mut TestAppContext,
        device: DeviceHandle,
        (width, height): (f32, f32),
        store: Store,
    ) -> (WindowHandle<Root>, Entity<SettingsView>) {
        let mut content = None;
        let window = cx.open_window(gpui_kit::size(px(width), px(height)), |window, cx| {
            theme::init(theme::Choice::System, window, cx);
            let view =
                cx.new(|cx| SettingsView::new(device, store, "Fake mouse".into(), window, cx));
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

    /// Clicks a button on the picture itself, not its label.
    fn click_on_picture(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        view: &Entity<SettingsView>,
        button: usize,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let (side, at) = view.read_with(cx, |v, _| {
                let side = f32::from(v.portrait_bounds.size.width);
                (side, picture::buttons_on(side, v.camera)[button])
            });
            assert!(side > 0., "no picture in the window");
            window.click_at("picture", gpui_kit::point(px(at.0), px(at.1)), cx);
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
            assert_eq!(v.snapshot.as_ref().expect("loaded").slot.unwrap().get(), 1);
            assert_eq!(v.draft().unwrap().function.dpi.get(), 800);
        });
    }

    #[gpui_kit::test]
    fn clicking_plus_then_apply_previews_the_new_dpi(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, "increment");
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
    fn dpi_input_accepts_typing_and_snaps_to_step(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        cx.update_window(window.into(), |_, window, cx| {
            let input = view.read(cx).dpi_input.clone();
            input.update(cx, |s, cx| {
                s.set_value("2400", window, cx);
                cx.emit(InputEvent::Change);
            });
        })
        .unwrap();
        cx.run_until_parked();
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 2400);
        });
        cx.update_window(window.into(), |_, window, cx| {
            let input = view.read(cx).dpi_input.clone();
            input.update(cx, |s, cx| {
                s.set_value("1234", window, cx);
                cx.emit(InputEvent::Blur);
            });
        })
        .unwrap();
        cx.run_until_parked();
        view.read_with(cx, |v, cx| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 1250);
            assert_eq!(v.dpi_input.read(cx).value(), "1250");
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
                    stored: Stored::Saved
                })
            );
            let read_back = v.snapshot.as_ref().unwrap().settings.unwrap();
            assert_eq!(read_back.function.polling_rate, PollingRate::Hz4000);
            assert_eq!(read_back.button(4), ButtonChoice::Off);
            assert!(!v.dirty());
        });
    }

    fn row_changes(cx: &mut TestAppContext, view: &Entity<SettingsView>) -> Vec<Option<usize>> {
        view.read_with(cx, |v, cx| {
            let (page, _) = v.backups.as_ref().expect("the page is open");
            page.read(cx).changes_per_row()
        })
    }

    #[gpui_kit::test]
    fn a_change_sent_without_saving_stays_until_it_is_saved(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        click(cx, window, "save-after");
        click(cx, window, "increment");
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert_eq!(
                v.last_outcome,
                Some(Outcome::Sent {
                    frames: 1,
                    stored: Stored::LiveOnly
                })
            );
            assert_eq!(v.settings().unwrap().function.dpi.get(), 800);
            assert_eq!(v.draft().unwrap().function.dpi.get(), 850);
            assert!(v.dirty());
        });

        // Saved along with another change.
        click(cx, window, "save-after");
        cx.update_window(window.into(), |_, _, cx| {
            view.update(cx, |v, cx| {
                v.edit(cx, |d| d.set_button(4, ButtonChoice::Off))
            })
        })
        .unwrap();
        click(cx, window, "apply");
        read(cx, &view, |v| {
            let saved = v.settings().unwrap();
            assert_eq!(saved.function.dpi.get(), 850);
            assert_eq!(saved.button(4), ButtonChoice::Off);
            assert!(!v.dirty());
        });
    }

    #[gpui_kit::test]
    fn an_applied_change_can_be_put_back_with_one_click(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        click(cx, window, "increment");
        click(cx, window, "apply");
        let dpi = |v: &SettingsView| v.settings().unwrap().function.dpi.get();
        read(cx, &view, |v| assert_eq!(dpi(v), 850));
        click(cx, window, "put-back");
        read(cx, &view, |v| {
            assert!(v.error.is_none(), "{:?}", v.error);
            assert_eq!(v.last_outcome, Some(Outcome::Restored { left: 0 }));
            assert_eq!(dpi(v), 800);
            assert!(!v.dirty());
        });
        // That was a write as well.
        click(cx, window, "put-back");
        read(cx, &view, |v| assert_eq!(dpi(v), 850));
    }

    #[gpui_kit::test]
    fn the_backups_page_lists_and_restores(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        click(cx, window, "backups-toggle");
        assert_eq!(row_changes(cx, &view), []);
        click(cx, window, "back-up-now");
        assert_eq!(row_changes(cx, &view), [Some(0)]);
        click(cx, window, "backups-close");
        read(cx, &view, |v| assert!(v.backups.is_none()));

        click(cx, window, "increment");
        click(cx, window, "apply");
        click(cx, window, ("profile", 1usize));
        click(cx, window, "activate");
        click(cx, window, "backups-toggle");
        // Before the switch, and before the DPI too.
        assert_eq!(row_changes(cx, &view), [Some(1), Some(2)]);
        click(cx, window, ("restore", 1usize));
        assert_eq!(row_changes(cx, &view), [Some(2), Some(1), Some(0)]);
        click(cx, window, "backups-toggle");
        click(cx, window, ("profile", 0usize));
        read(cx, &view, |v| {
            assert_eq!(v.snapshot.as_ref().unwrap().active_profile(), Some(1));
            assert_eq!(v.settings().unwrap().function.dpi.get(), 800);
        });
    }

    #[gpui_kit::test]
    fn restoring_a_backup_without_left_click_asks_first(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        turn_left_off(cx, window);
        click(cx, window, "apply");
        click(cx, window, "confirm-send");
        // Puts the left click back, then takes that back.
        click(cx, window, "put-back");
        read(cx, &view, |v| {
            assert_eq!(left_on_mouse(v), ButtonChoice::Default)
        });
        click(cx, window, "put-back");
        read(cx, &view, |v| {
            assert_eq!(v.confirm, Some(Risky::Restore));
            assert_eq!(left_on_mouse(v), ButtonChoice::Default);
        });
        click(cx, window, "confirm-send");
        read(cx, &view, |v| {
            assert_eq!(left_on_mouse(v), ButtonChoice::Off)
        });
    }

    #[gpui_kit::test]
    fn nothing_is_applied_without_a_backup(cx: &mut TestAppContext) {
        let file = tempfile::NamedTempFile::new().unwrap();
        let store = Store::new(file.path().join("sub"));
        let (window, view) = open_with_store(cx, true, (1200., 820.), store);
        click(cx, window, "increment");
        click(cx, window, "apply");
        read(cx, &view, |v| {
            let err = v.error.as_ref().expect("an error");
            assert!(err.contains("nothing was sent"), "{err}");
            assert_eq!(v.settings().unwrap().function.dpi.get(), 800);
            assert!(v.dirty());
        });
    }

    #[gpui_kit::test]
    fn a_locked_window_only_previews_a_restore(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let mut other = inzone_transport::fake::FakeState::new(Link::Dongle);
        other.profiles[0].function[3] = 31;
        let other = inzone_transport::fake::FakeMouse::mouse_with(other);
        store.keep(&other.back_up().unwrap()).unwrap();

        let (window, view) = open_with_store(cx, false, (1200., 820.), store);
        click(cx, window, "backups-toggle");
        assert_eq!(row_changes(cx, &view), [Some(1)]);
        click(cx, window, ("restore", 0usize));
        read(cx, &view, |v| {
            let Some(Outcome::Preview { frames, .. }) = &v.last_outcome else {
                panic!("{:?}", v.last_outcome);
            };
            // Every setting, and a save of the one profile that differs.
            assert_eq!(frames.len(), 47);
            assert_eq!(frames[33], "20 07 10 02 1f 00");
        });
        assert_eq!(row_changes(cx, &view), [Some(1)]);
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
            assert_eq!(v.snapshot.as_ref().unwrap().slot.unwrap().get(), 3);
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
            click_on_picture(cx, window, &view, 3);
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
    fn dragging_the_picture_turns_it_without_selecting_a_button(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        let before = read(cx, &view, |v| (v.camera, v.button));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let b = window.find("picture").bounds();
            // Onto the settings: a drag may leave the picture.
            let to = b.center() + gpui_kit::point(px(400.), px(-30.));
            window.drag(b.center(), to, cx);
        })
        .unwrap();
        cx.run_until_parked();
        read(cx, &view, |v| {
            assert!(!picture::same_angle(v.camera, before.0));
            assert_eq!(v.button, before.1);
            assert!(
                v.turn.is_none(),
                "still turning after the button was let go"
            );
            assert!(!v.dirty());
        });
        // Every angle from the switch is still one click away.
        click(cx, window, ("view-angle", 1usize));
        read(cx, &view, |v| {
            assert!(picture::same_angle(v.camera, picture::ANGLES[1].1))
        });
    }

    #[gpui_kit::test]
    fn the_arrow_keys_turn_the_focused_picture(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        let start = read(cx, &view, |v| v.camera);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let focus = view.read(cx).picture_focus.clone();
            window.focus(&focus, cx);
        })
        .unwrap();
        press(cx, window, "left");
        press(cx, window, "down");
        read(cx, &view, |v| {
            assert!(picture::same_angle(
                v.camera,
                picture::turned(start, 15., 10.)
            ))
        });
    }

    #[gpui_kit::test]
    fn pointing_at_a_button_on_the_picture_marks_it(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            // The middle of the picture is the palm, which is no button.
            window.hover("picture", cx);
        })
        .unwrap();
        view.read_with(cx, |v, cx| {
            assert!(v.portrait.read(cx).image().is_some(), "nothing was drawn");
            assert_eq!(v.hovered, None);
        });
        click_on_picture(cx, window, &view, 0);
        read(cx, &view, |v| {
            assert_eq!(v.hovered, Some(0));
            assert_eq!(v.button, 0);
        });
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
            assert_eq!(v.snapshot.as_ref().unwrap().slot.unwrap().get(), 1);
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
                let snap = v.snapshot.as_ref().unwrap();
                let draft = v.draft().unwrap();
                let look = v.look(snap, &draft, theme::roles(cx));
                assert_eq!(look.paint().led_on, 0.);
            });
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn side_view_switches_and_test_mode_tracks_pressed_buttons(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, ("view-angle", 2usize));
        read(cx, &view, |v| {
            assert!(picture::same_angle(v.camera, picture::ANGLES[2].1));
            // Right button is on the far side in side view.
            assert_eq!(picture::facing(v.camera), [true, false, true, true, true]);
        });
        // Bidirectional hover updates hovered state
        cx.update_window(window.into(), |_, window, cx| {
            window.hover(("button", 3usize), cx);
        })
        .unwrap();
        read(cx, &view, |v| assert_eq!(v.hovered, Some(3)));
        // Live button tester tracks physical mouse buttons
        click(cx, window, "test-mode-toggle");
        cx.update_window(window.into(), |_, _, cx| {
            view.update(cx, |v, cx| {
                v.set_pressed(
                    MouseButton::Navigate(NavigationDirection::Forward),
                    true,
                    cx,
                );
                assert!(v.pressed[4]);
                v.set_pressed(
                    MouseButton::Navigate(NavigationDirection::Forward),
                    false,
                    cx,
                );
                assert!(!v.pressed[4]);
            });
        })
        .unwrap();
        click(cx, window, "test-mode-toggle");
        read(cx, &view, |v| assert!(!v.test_mode));
    }

    #[gpui_kit::test]
    fn profile_name_and_enable_edits_preview_apply_and_persist_across_tabs(
        cx: &mut TestAppContext,
    ) {
        let (window, view) = open(cx, true);
        click(cx, window, ("profile", 1usize));
        cx.update_window(window.into(), |_, window, cx| {
            let input = view.read(cx).profile_name_input.clone();
            input.update(cx, |s, cx| {
                s.set_value("Arena", window, cx);
                cx.emit(InputEvent::Change);
            });
        })
        .unwrap();
        cx.run_until_parked();
        click(cx, window, "profile-enabled");
        read(cx, &view, |v| {
            let meta = v.draft_meta().unwrap();
            assert_eq!(meta.name, "Arena");
            assert!(!meta.enabled);
            assert!(v.dirty());
        });
        // Switching away and back preserves the metadata draft.
        click(cx, window, ("profile", 0usize));
        read(cx, &view, |v| assert!(v.profile_dirty(1)));
        click(cx, window, ("profile", 1usize));
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert!(v.error.is_none(), "{:?}", v.error);
            let p = &v.snapshot.as_ref().unwrap().profiles[1];
            assert_eq!(p.name, "Arena");
            assert!(!p.enabled);
            assert!(!v.dirty());
        });
    }

    fn enabled_on_mouse(v: &SettingsView) -> Vec<bool> {
        let snap = v.snapshot.as_ref().unwrap();
        snap.profiles.iter().map(|p| p.enabled).collect()
    }

    #[gpui_kit::test]
    fn applying_one_profile_leaves_the_enabled_draft_of_another(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        click(cx, window, ("profile", 1usize));
        click(cx, window, "profile-enabled");
        click(cx, window, ("profile", 2usize));
        click(cx, window, "profile-enabled");
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert!(v.error.is_none(), "{:?}", v.error);
            assert_eq!(enabled_on_mouse(v), [true, true, false, true]);
            assert!(v.profile_dirty(1));
            assert!(!v.profile_dirty(2));
        });
    }

    #[gpui_kit::test]
    fn a_profile_made_active_is_not_disabled_by_an_older_draft(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        click(cx, window, ("profile", 1usize));
        click(cx, window, "profile-enabled");
        click(cx, window, "activate");
        click(cx, window, "apply");
        read(cx, &view, |v| {
            assert!(v.error.as_deref().unwrap().contains("active profile 2"));
            assert_eq!(enabled_on_mouse(v), [true; 4]);
        });
    }

    #[gpui_kit::test]
    fn live_notifications_update_status_without_losing_edits(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, "increment");
        cx.update_window(window.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                v.handle_event(
                    DeviceEvent::Notification(Notification::Battery(BatteryLevel::Low)),
                    window,
                    cx,
                );
                v.handle_event(
                    DeviceEvent::Notification(Notification::Charging(true)),
                    window,
                    cx,
                );
                v.handle_event(
                    DeviceEvent::Notification(Notification::ActiveProfile(
                        ProfileSlot::new(3).unwrap(),
                    )),
                    window,
                    cx,
                );
                let snap = v.snapshot.as_ref().unwrap();
                assert_eq!(snap.power.unwrap().level, BatteryLevel::Low);
                assert!(snap.power.unwrap().charging);
                assert_eq!(snap.active_profile(), Some(3));
                assert_eq!(v.draft().unwrap().function.dpi.get(), 850);
                assert!(v.dirty());

                v.handle_event(DeviceEvent::Disconnected, window, cx);
                assert!(v.error.as_deref().unwrap().contains("disconnected"));
                assert_eq!(v.draft().unwrap().function.dpi.get(), 850);
            });
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn a_mouse_that_is_off_at_the_start_shows_up_once_it_is_on(cx: &mut TestAppContext) {
        let mut off = FakeState::new(Link::Dongle);
        off.wireless_connected = false;
        // Answers once, then makes way for the mouse that is on.
        off.faults = [None, Some(Fault::Unplugged)].into();
        let mut on = FakeState::new(Link::Dongle);
        on.active_profile = 3;
        let mut states = [off, on].into_iter();
        let device = DeviceHandle::spawn_with(
            Box::new(move || Ok(FakeMouse::mouse_with(states.next().unwrap()).boxed())),
            false,
        );
        cx.update(gpui_kit::init);
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let (window, view) = open_with_device(cx, device, (1200., 820.), store);
        read(cx, &view, |v| {
            assert_eq!(v.error, None);
            assert_eq!(v.snapshot.as_ref().unwrap().wireless_connected, Some(false));
        });
        assert!(!shows(cx, window, "profile-enabled"));

        cx.update_window(window.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                let event = DeviceEvent::Notification(Notification::WirelessConnected(true));
                v.handle_event(event, window, cx)
            })
        })
        .unwrap();
        cx.run_until_parked();
        assert!(shows(cx, window, "profile-enabled"));
        // The profile in use, not just the first.
        read(cx, &view, |v| {
            assert_eq!(v.snapshot.as_ref().unwrap().slot.unwrap().get(), 3);
        });
    }

    #[gpui_kit::test]
    fn losing_the_mouse_says_so_and_getting_it_back_reads_it_again(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, "increment");
        let connected = |cx: &mut TestAppContext, on| {
            cx.update_window(window.into(), |_, window, cx| {
                view.update(cx, |v, cx| {
                    let event = DeviceEvent::Notification(Notification::WirelessConnected(on));
                    v.handle_event(event, window, cx)
                })
            })
            .unwrap();
            cx.run_until_parked();
        };

        connected(cx, false);
        assert!(!shows(cx, window, "profile-enabled"));
        read(cx, &view, |v| {
            assert!(!v.dirty());
            assert!(!v.can_undo());
            assert!(v.profile_dirty(0));
        });

        connected(cx, true);
        assert!(shows(cx, window, "profile-enabled"));
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 850);
        });

        // Plugged in, the mouse may well report that its radio link is gone.
        view.update(cx, |v, _| {
            v.snapshot.as_mut().unwrap().link = Some(Link::Wired);
        });
        connected(cx, false);
        assert!(shows(cx, window, "profile-enabled"));
    }

    #[gpui_kit::test]
    fn a_low_battery_does_not_hide_what_apply_did(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        let notify = |cx: &mut TestAppContext, notification| {
            cx.update_window(window.into(), |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.handle_event(DeviceEvent::Notification(notification), window, cx)
                })
            })
            .unwrap();
        };
        notify(cx, Notification::Battery(BatteryLevel::Low));
        click(cx, window, "increment");
        click(cx, window, "apply");
        assert!(shows(cx, window, "battery-low"));
        // The button that comes with the previewed frames.
        assert!(shows(cx, window, "copy-preview"));

        notify(cx, Notification::Charging(true));
        assert!(!shows(cx, window, "battery-low"));
    }

    #[gpui_kit::test]
    fn changes_survive_a_look_at_another_profile_and_a_reload(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, "increment");
        click(cx, window, ("profile", 1usize));
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 1600);
            assert!(!v.dirty());
            assert!(v.profile_dirty(0));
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
        click(cx, window, "increment");
        click(cx, window, "activate");
        read(cx, &view, |v| {
            assert!(v.error.is_none(), "{:?}", v.error);
            assert_eq!(v.snapshot.as_ref().unwrap().active_profile(), Some(2));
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
                for id in [
                    "increment",
                    "motion-sync",
                    "angle-snap",
                    "save-after",
                    "apply",
                ] {
                    window.find(id);
                }
                for i in 0..5usize {
                    window.find(("button", i));
                    window.find(("button", i));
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
            assert_eq!(v.snapshot.as_ref().unwrap().active_profile(), Some(2));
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
            assert_eq!(v.snapshot.as_ref().unwrap().active_profile(), Some(1));
        });
        click(cx, window, "confirm-send");
        read(cx, &view, |v| {
            assert_eq!(v.snapshot.as_ref().unwrap().active_profile(), Some(2))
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

    #[gpui_kit::test]
    fn radio_groups_and_tabs_support_arrow_keys(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, ("rate", 2usize));
        read(cx, &view, |v| {
            assert_eq!(
                v.draft().unwrap().function.polling_rate,
                PollingRate::Hz2000
            );
        });
        type_key(cx, window, "right");
        read(cx, &view, |v| {
            assert_eq!(
                v.draft().unwrap().function.polling_rate,
                PollingRate::Hz4000
            );
        });
        click(cx, window, ("profile", 0usize));
        type_key(cx, window, "right");
        type_key(cx, window, "enter");
        read(cx, &view, |v| {
            assert_eq!(v.snapshot.as_ref().unwrap().slot.unwrap().get(), 2);
        });
    }

    #[gpui_kit::test]
    fn header_controls_do_not_overlap_at_wide_min_width(cx: &mut TestAppContext) {
        for size in [(1120., 640.), (1200., 820.)] {
            let (window, _) = open_sized(cx, false, size);
            click(cx, window, ("profile", 1usize));
            click(cx, window, "increment");
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                let items = [
                    window.find(("profile", 0usize)).bounds(),
                    window.find(("profile", 1usize)).bounds(),
                    window.find(("profile", 2usize)).bounds(),
                    window.find(("profile", 3usize)).bounds(),
                    window.find("activate").bounds(),
                    window.find("theme-toggle").bounds(),
                    window.find("reload").bounds(),
                ];
                for pair in items.windows(2) {
                    assert!(
                        pair[0].right() <= pair[1].left(),
                        "overlap in {size:?}: {:?} vs {:?}",
                        pair[0],
                        pair[1]
                    );
                }
            })
            .unwrap();
        }
    }

    /// The line under the title is short, so what does not fit is behind the
    /// button next to it.
    #[gpui_kit::test]
    fn the_header_has_the_firmware_behind_a_button(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt as _;
        let (window, _) = open(cx, false);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.find_by_label("firmware 1.2.3.4 · dongle fw 0.1.0.0 / 0.1.0.0");
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn custom_color_picker_manual_shortcut_copy_revert_and_theme_toggle(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        // Custom non-preset LED color via ColorPickerEvent
        cx.update_window(window.into(), |_, _, cx| {
            let picker = view.read(cx).led_picker.clone();
            picker.update(cx, |_, cx| {
                cx.emit(ColorPickerEvent::Change(Some(rgb(0xff44aa).into())));
            });
        })
        .unwrap();
        cx.run_until_parked();
        read(cx, &view, |v| {
            let led = v.draft().unwrap().function.led;
            assert_eq!((led.red, led.green, led.blue), (0xff, 0x44, 0xaa));
        });
        // Manual shortcut picker sets Alt+Tab (0x04, 0x2b)
        click(cx, window, ("button", 4usize));
        click(cx, window, ("kind", 4usize));
        click(cx, window, "shortcut-manual-toggle");
        click(cx, window, ("mod", 2usize));
        cx.update_window(window.into(), |_, _, cx| {
            let select = view.read(cx).key_select.clone();
            select.update(cx, |_, cx| {
                cx.emit(SelectEvent::Confirm(Some(0x2b)));
            });
        })
        .unwrap();
        cx.run_until_parked();
        read(cx, &view, |v| {
            assert_eq!(
                v.draft().unwrap().button(4),
                ButtonChoice::Remap(KeyAction::Keyboard {
                    modifiers: keys::ALT,
                    usage: 0x2b,
                })
            );
        });
        // Per-field revert resets only DPI, leaving button remap intact
        click(cx, window, "increment");
        click(cx, window, "revert-dpi");
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 800);
            assert!(v.button_pending(4, &v.draft().unwrap()));
        });
        // Copy undo command writes exact command to clipboard
        turn_left_off(cx, window);
        click(cx, window, "copy-undo");
        let copied = cx.read_from_clipboard().and_then(|c| c.text());
        assert_eq!(
            copied.as_deref(),
            Some("inzone set --profile 1 --allow-write --save button left default")
        );
        // Theme toggle cycles System -> Light -> Dark
        cx.update_window(window.into(), |_, window, cx| {
            theme::set_choice(theme::Choice::System, window, cx);
        })
        .unwrap();
        click(cx, window, "theme-toggle");
        cx.update_window(window.into(), |_, _, cx| {
            assert_eq!(theme::current_choice(cx), theme::Choice::Light);
        })
        .unwrap();
        click(cx, window, "theme-toggle");
        cx.update_window(window.into(), |_, _, cx| {
            assert_eq!(theme::current_choice(cx), theme::Choice::Dark);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn the_manual_picker_starts_empty_on_another_button(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        let shortcut =
            |modifiers, usage| ButtonChoice::Remap(KeyAction::Keyboard { modifiers, usage });
        let on_button =
            |cx: &mut TestAppContext, i: usize| read(cx, &view, |v| v.draft().unwrap().button(i));
        click(cx, window, ("button", 4usize));
        click(cx, window, ("kind", 4usize));
        click(cx, window, "shortcut-manual-toggle");

        // A modifier without a key is no shortcut yet.
        click(cx, window, ("mod", 0usize));
        assert_eq!(on_button(cx, 4), ButtonChoice::Default);

        // The picker goes on from a recorded shortcut.
        click(cx, window, "record");
        press(cx, window, "shift-c");
        click(cx, window, ("mod", 2usize));
        assert_eq!(on_button(cx, 4), shortcut(keys::SHIFT | keys::ALT, 0x06));

        // None of it follows to a button without a shortcut.
        click(cx, window, ("button", 3usize));
        click(cx, window, ("kind", 4usize));
        click(cx, window, ("mod", 0usize));
        assert_eq!(on_button(cx, 3), ButtonChoice::Default);
        read(cx, &view, |v| {
            assert_eq!(v.manual_pick(), (keys::CTRL, None))
        });
        view.read_with(cx, |v, cx| {
            assert_eq!(v.key_select.read(cx).selected_value(), None)
        });
    }

    #[gpui_kit::test]
    fn fnatic_model_hides_mute_media_choice(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        cx.update_window(window.into(), |_, _, cx| {
            view.update(cx, |v, cx| {
                let snap = v.snapshot.as_mut().unwrap();
                snap.info.as_mut().unwrap().model = Model::Fnatic;
                cx.notify();
            });
        })
        .unwrap();
        click(cx, window, ("button", 4usize));
        click(cx, window, ("kind", 3usize));
        cx.update_window(window.into(), |_, window, cx| {
            use gpui_kit::test::TestQueryExt as _;
            window.render_frame(cx);
            assert!(window.try_find_by_label("Mute").is_none());
            assert!(window.try_find_by_label("Play/pause").is_some());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn undo_redo_buttons_and_keyboard_shortcuts(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        let mod_prefix = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        click(cx, window, ("dpi-preset", 2usize)); // 1600
        click(cx, window, ("rate", 2usize)); // 2000 Hz
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 1600);
            assert_eq!(
                v.draft().unwrap().function.polling_rate,
                PollingRate::Hz2000
            );
            assert!(v.can_undo());
            assert!(!v.can_redo());
        });

        // Undo via button
        click(cx, window, "undo");
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 1600);
            assert_eq!(
                v.draft().unwrap().function.polling_rate,
                PollingRate::Hz1000
            );
            assert!(v.can_redo());
        });

        // Redo via button
        click(cx, window, "redo");
        read(cx, &view, |v| {
            assert_eq!(
                v.draft().unwrap().function.polling_rate,
                PollingRate::Hz2000
            );
            assert!(!v.can_redo());
        });

        // Undo then make a new edit: redo stack clears
        click(cx, window, "undo");
        click(cx, window, ("dpi-preset", 3usize)); // 3200
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 3200);
            assert!(!v.can_redo());
        });

        // Keyboard shortcuts: undo, redo, apply (preview), reload
        let undo_key = if mod_prefix == "cmd" {
            "cmd-z"
        } else {
            "ctrl-z"
        };
        let redo_key = if mod_prefix == "cmd" {
            "cmd-shift-z"
        } else {
            "ctrl-shift-z"
        };
        let apply_key = if mod_prefix == "cmd" {
            "cmd-enter"
        } else {
            "ctrl-enter"
        };
        let reload_key = if mod_prefix == "cmd" {
            "cmd-r"
        } else {
            "ctrl-r"
        };

        // Focus root before dispatching global shortcuts
        cx.update_window(window.into(), |_, window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        })
        .unwrap();
        type_key(cx, window, undo_key);
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 1600);
        });
        type_key(cx, window, redo_key);
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 3200);
        });
        type_key(cx, window, apply_key);
        read(cx, &view, |v| {
            assert!(matches!(v.last_outcome, Some(Outcome::Preview { .. })));
        });
        type_key(cx, window, reload_key);
        read(cx, &view, |v| {
            assert_eq!(v.error, None);
            assert_eq!(v.draft().unwrap().function.dpi.get(), 3200);
        });
    }

    #[gpui_kit::test]
    fn making_a_profile_active_keeps_the_way_back(cx: &mut TestAppContext) {
        let (window, view) = open(cx, true);
        click(cx, window, ("profile", 1usize));
        click(cx, window, ("dpi-preset", 3usize)); // 3200
        click(cx, window, "activate");
        click(cx, window, "undo");
        read(cx, &view, |v| {
            assert_eq!(v.draft().unwrap().function.dpi.get(), 1600);
            assert!(!v.dirty());
        });
    }

    #[gpui_kit::test]
    fn unsaved_edits_block_window_close_until_confirmed(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        // Clean window allows close immediately
        let clean_close = cx
            .update_window(window.into(), |_, window, cx| {
                view.update(cx, |v, cx| v.request_close(window, cx))
            })
            .unwrap();
        assert!(clean_close);

        // Dirty window blocks close and shows confirmation banner
        click(cx, window, ("dpi-preset", 2usize));
        let blocked = cx
            .update_window(window.into(), |_, window, cx| {
                view.update(cx, |v, cx| v.request_close(window, cx))
            })
            .unwrap();
        assert!(!blocked);
        assert!(shows(cx, window, "close-confirm"));

        // Pressing Escape keeps the window open and clears confirmation
        type_key(cx, window, "escape");
        assert!(!shows(cx, window, "close-confirm"));
        read(cx, &view, |v| assert_eq!(v.confirm, None));

        // Requesting close again and clicking Close without saving removes the window
        let blocked_again = cx
            .update_window(window.into(), |_, window, cx| {
                view.update(cx, |v, cx| v.request_close(window, cx))
            })
            .unwrap();
        assert!(!blocked_again);
        click(cx, window, "confirm-send");
        assert!(cx.windows().is_empty());
    }
}
