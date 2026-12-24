//! The settings window: a picture of the mouse to pick a button from, the
//! picked button's action under it, and the sensor and LED beside it. Narrow
//! windows stack the same parts and scroll.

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
use inzone_transport::AnyMouse;

use crate::backups::{BackupsEvent, BackupsPage};
use crate::device::{self, DeviceEvent, DeviceHandle, Outcome};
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
                        snap.info.current_profile = slot.get();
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
                            self.load(Some(slot), window, cx);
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
                let slot = self.snapshot.as_ref().map(|s| s.slot);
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
        let (Some(before), Some(after)) = (snap.settings, self.draft()) else {
            return Err("nothing loaded".into());
        };
        let mut frames = before
            .frames_to(&after, snap.slot)
            .map_err(|e| e.to_string())?;
        let has_settings = !frames.is_empty();
        let mut enable = None;
        if let (Some(base), Some(draft)) = (self.base_meta(), self.draft_meta()) {
            if base.name != draft.name {
                frames.extend(
                    write::profile_name(snap.slot, &draft.name).map_err(|e| e.to_string())?,
                );
            }
            enable = (base.enabled != draft.enabled).then_some(draft.enabled);
        }
        Ok(Pending {
            slot: snap.slot,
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
            settings: has_settings.then(|| self.draft()).flatten(),
            meta: self.draft_meta(),
        };
        self.run_write(slot, Some(applied), window, cx, move |d, allowed| {
            device::apply(d, allowed, slot, &frames, enable, save)
        });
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
        self.run_write(slot, None, window, cx, move |d, allowed| {
            device::activate(d, allowed, slot)
        });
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
        let Some(slot) = self.snapshot.as_ref().map(|s| s.slot) else {
            return;
        };
        self.run_write(slot, None, window, cx, move |d, allowed| {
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
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&AnyMouse, bool) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        let device = self.device.clone();
        let allowed = device.writes_allowed();
        let store = self.store.clone();
        let write = cx.background_spawn(async move {
            device.write(move |d| device::backed_up(d, allowed, &store, f))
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
                        "Turn the mouse on, then press Reload. Changes you have not applied are kept.",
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

    fn render_header(&self, snap: &Snapshot, wide: bool, cx: &mut Context<Self>) -> Div {
        let c = *theme::roles(cx);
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
        let dongle_fw = (snap.link == Some(Link::Dongle)).then(|| {
            format!(
                "dongle fw {} / {}",
                snap.info.usb_dongle_firmware, snap.info.rf_dongle_firmware
            )
        });
        let facts = [
            Some(format!("{} over {link}", self.source_label)),
            (!snap.path.is_empty() && snap.path != "fake").then(|| snap.path.clone()),
            Some(format!("firmware {}", snap.info.firmware)),
            dongle_fw,
            power,
        ];
        let fnatic = snap.info.model == Model::Fnatic;
        let about = div()
            .min_w_0()
            // On its own line in a narrow window, where the facts give way.
            .map(|d| {
                if wide {
                    d.flex_none().max_w(px(320.))
                } else {
                    d.flex_1()
                }
            })
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(heading("header-title", 1, "INZONE Mouse-A"))
                    .when(fnatic, |d| {
                        d.child(
                            Tag::custom(c.pending_fill, c.pending_text, c.pending)
                                .child("Fnatic Edition"),
                        )
                    }),
            )
            .child(
                hint(
                    facts.into_iter().flatten().collect::<Vec<_>>().join(" · "),
                    &c,
                )
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis(),
            );
        let choice = theme::current_choice(cx);
        let theme_icon = match choice {
            theme::Choice::System => IconName::Palette,
            theme::Choice::Light => IconName::Sun,
            theme::Choice::Dark => IconName::Moon,
        };
        let theme_label = format!("Theme: {}", choice.label());
        let theme_btn = Button::new("theme-toggle")
            .ghost()
            .icon(theme_icon)
            .accessibility_label(theme_label.clone())
            .tooltip(theme_label)
            .on_click(cx.listener(|_, _, window, cx| {
                let next = theme::current_choice(cx).next();
                theme::set_choice(next, window, cx);
                cx.notify();
            }));
        let reload = Button::new("reload")
            .label("Reload")
            .loading(self.busy)
            .on_click(cx.listener(|this, _, window, cx| {
                let slot = this.snapshot.as_ref().map(|s| s.slot);
                this.load(slot, window, cx)
            }));
        let controls = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .child(theme_btn)
            .child(
                Button::new("backups-toggle")
                    .ghost()
                    .label("Backups")
                    .selected(self.backups.is_some())
                    .toggled(self.backups.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_backups(window, cx))),
            )
            .child(reload);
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
                .child(controls)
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
                        .gap_3()
                        .child(about)
                        .child(controls),
                )
                .child(profiles)
        }
    }

    fn render_profiles(&self, snap: &Snapshot, cx: &mut Context<Self>) -> Div {
        let c = *theme::roles(cx);
        let active = snap.info.current_profile;
        let shown = snap.slot;
        let total = snap.profiles.len();
        let locked = self.busy || self.confirm.is_some();
        let tabs = snap.profiles.iter().enumerate().map(|(i, p)| {
            let n = p.slot.get();
            let slot = p.slot;
            let meta = self.drafts[i].meta();
            let shown_name = meta.map_or(p.name.as_str(), |m| m.name.as_str());
            let shown_enabled = meta.map_or(p.enabled, |m| m.enabled);
            let mut label = if shown_name.is_empty() {
                format!("Profile {n}")
            } else {
                format!("{n}. {shown_name}")
            };
            if !shown_enabled {
                label.push_str(" (disabled)");
            }
            let long = label.chars().count() > 14;
            let selected = slot == shown;
            let unsaved = self.profile_dirty(i);
            let mut a11y_label = label.clone();
            if n == active {
                a11y_label.push_str(", active");
            }
            if unsaved {
                a11y_label.push_str(", unsaved changes");
            }
            let id: gpui_kit::ElementId = ("profile", i).into();
            Tab::new(id)
                .selected(selected)
                .disabled(locked)
                .set_position(i + 1, total)
                .accessibility_label(a11y_label)
                .h(px(36.))
                .px_3()
                .gap_2()
                .min_w_0()
                .overflow_hidden()
                .rounded_md()
                .text_sm()
                .cursor_pointer()
                .whitespace_nowrap()
                .when(long, |b| b.min_w(px(72.)).max_w(px(180.)).flex_shrink(1.))
                .border_1()
                .border_color(if selected {
                    c.accent
                } else {
                    gpui_kit::transparent_black()
                })
                .when(selected, |b| b.bg(c.accent_fill).text_color(c.accent_text))
                .when(!selected && !locked, |b| b.hover(|s| s.bg(c.raised_hover)))
                .when(locked, |b| b.opacity(0.6).cursor_default())
                .focus_visible(|s| s.border_2().border_color(c.accent))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(label),
                )
                .when(n == active, |b| {
                    b.child(Tag::custom(c.accent_fill, c.accent_text, c.accent).child("In use"))
                })
                .when(unsaved, |b| {
                    b.child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap_1()
                            .child(pending_dot(&c))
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
            .child(
                Tabs::new("profiles")
                    .axis(Axis::Horizontal)
                    .aria_label("Profiles")
                    .min_w_0()
                    .flex_shrink(1.)
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(tabs),
            )
            .when(shown.get() != active, |d| {
                d.child(
                    Button::new("activate")
                        .flex_none()
                        .label("Make active")
                        .ml_2()
                        .disabled(locked)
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
        cx: &mut Context<Self>,
    ) -> Div {
        let c = *theme::roles(cx);
        let side = settings_width(viewport);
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
                    .child(self.render_stage(snap, draft, viewport, cx))
                    .child(self.render_action(snap, draft, false, cx)),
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
                    .child(
                        self.render_profile_meta(snap, false, cx)
                            .p_6()
                            .gap_4()
                            .border_b_1()
                            .border_color(c.line),
                    )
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
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let c = *theme::roles(cx);
        let rows = (0..BUTTONS.len()).map(|i| {
            let colors = self.button_colors(i, draft, &c);
            Button::new(("button", i))
                .h(px(46.))
                .w_full()
                .px_3()
                .accessibility_label(self.button_a11y_label(i, draft))
                .bg(colors.fill)
                .border_color(colors.border)
                .selected(self.button == i)
                .toggled(self.button == i)
                .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                    this.set_hovered(i, *on, cx);
                }))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(badge(i, &c))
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
                .on_click(cx.listener(move |this, _, window, cx| this.select_button(i, window, cx)))
        });
        // The numbers that match the picture to the list.
        let facing = picture::facing(self.camera);
        let badges = picture::buttons_on(NARROW_PICTURE, self.camera)
            .into_iter()
            .enumerate()
            .filter(|&(i, _)| facing[i])
            .map(|(i, (x, y))| badge(i, &c).absolute().left(px(x - 10.)).top(px(y - 10.)));
        let picture = div()
            .relative()
            .flex_none()
            .child(self.render_picture(NARROW_PICTURE, true, cx))
            .children(badges);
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
            .child(self.render_action(snap, draft, true, cx))
            .child(
                self.render_profile_meta(snap, true, cx)
                    .px_5()
                    .py_4()
                    .gap_3()
                    .border_t_1()
                    .border_color(c.line),
            )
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
        let hovered = self.hovered == Some(i);
        if self.button_pending(i, draft) {
            let border = if selected || hovered {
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
        } else if hovered {
            Entry {
                fill: c.raised_hover,
                border: c.accent,
                text: c.text,
                label: c.muted,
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

    fn set_hovered(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        if on {
            if self.hovered != Some(i) {
                self.hovered = Some(i);
                cx.notify();
            }
        } else if self.hovered == Some(i) {
            self.hovered = None;
            cx.notify();
        }
    }

    fn set_pressed(&mut self, button: MouseButton, down: bool, cx: &mut Context<Self>) {
        if let Some(i) = mouse_button_index(button) {
            if self.pressed[i] != down {
                self.pressed[i] = down;
                cx.notify();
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

    fn look(&self, snap: &Snapshot, draft: &ProfileSettings, c: &Roles) -> Look {
        let led = draft.function.led;
        let mut pending = [false; 5];
        for (i, p) in pending.iter_mut().enumerate() {
            *p = self.button_pending(i, draft);
        }
        Look {
            selected: Some(self.button),
            hovered: self.hovered,
            pending,
            pressed: self.pressed,
            led: rgb(led_rgb(&led)),
            led_brightness: led.brightness,
            model: snap.info.model,
            link: snap.link,
            disconnected: snap.wireless_connected == Some(false),
            charging: snap.power.is_some_and(|p| p.charging),
            colors: *c,
        }
    }

    fn disconnected_look(&self, snap: &Snapshot, c: &Roles) -> Look {
        Look {
            selected: None,
            hovered: None,
            pending: [false; 5],
            pressed: [false; 5],
            led: rgb(0),
            led_brightness: 0,
            model: snap.info.model,
            link: snap.link,
            disconnected: true,
            charging: false,
            colors: *c,
        }
    }

    fn stage_layout(&self, viewport: Size<Pixels>) -> StageLayout {
        // The real size is only known once the frame is laid out; the first
        // frame uses a guess.
        let guess = size(
            viewport.width - px(settings_width(viewport)),
            viewport.height - px(304.),
        );
        StageLayout::new(self.stage.unwrap_or(guess), self.camera)
    }

    fn picture_button(&self, at: Point<Pixels>, cx: &Context<Self>) -> Option<usize> {
        let b = self.portrait_bounds;
        self.portrait.read(cx).button_at(
            (at.x - b.origin.x) / b.size.width.max(px(1.)),
            (at.y - b.origin.y) / b.size.height.max(px(1.)),
        )
    }

    fn turn_by(&mut self, yaw: f32, pitch: f32, cx: &mut Context<Self>) {
        self.camera = picture::turned(self.camera, yaw, pitch);
        cx.notify();
    }

    fn drag_picture(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        const DEGREES_PER_POINT: f32 = 0.5;
        /// Less than this is a click by an unsteady hand.
        const SLACK: f32 = 4.;
        let Some(turn) = self.turn.as_mut() else {
            return;
        };
        let (dx, dy) = (f32::from(at.x - turn.from.x), f32::from(at.y - turn.from.y));
        if !turn.moved && dx.hypot(dy) < SLACK {
            return;
        }
        turn.moved = true;
        self.camera = picture::turned(turn.camera, -dx * DEGREES_PER_POINT, dy * DEGREES_PER_POINT);
        self.hovered = None;
        cx.notify();
    }

    fn let_picture_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        if let Some(button) = turn.button.filter(|_| !turn.moved) {
            self.select_button(button, window, cx);
        }
        cx.notify();
    }

    /// The mouse, `side` points wide and high. Clicking a button on it selects
    /// that button; dragging it or the arrow keys turn it.
    fn render_picture(
        &self,
        side: f32,
        live: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let c = *theme::roles(cx);
        let image = self.portrait.read(cx).image();
        let view = cx.weak_entity();
        let turning = self.turn.is_some();
        let over_button = self.hovered.is_some();
        div()
            .id("picture")
            .w(px(side))
            .h(px(side))
            .flex_none()
            .rounded_lg()
            .child(
                canvas(
                    {
                        let view = view.clone();
                        move |bounds, _, cx| {
                            view.update(cx, |view, _| view.portrait_bounds = bounds)
                                .ok();
                        }
                    },
                    move |bounds, _, window, _| {
                        if let Some(image) = image {
                            let _ = window.paint_image(
                                bounds,
                                bounds,
                                Corners::default(),
                                image,
                                0,
                                false,
                            );
                        }
                        // On the window, so that a drag may leave the picture.
                        let moved = view.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            moved
                                .update(cx, |view, cx| {
                                    if view.turn.is_none() {
                                        return;
                                    }
                                    if event.pressed_button == Some(MouseButton::Left) {
                                        view.drag_picture(event.position, cx);
                                    } else {
                                        // Let go outside the window.
                                        view.let_picture_go(window, cx);
                                    }
                                })
                                .ok();
                        });
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left
                            {
                                view.update(cx, |view, cx| {
                                    view.drag_picture(event.position, cx);
                                    view.let_picture_go(window, cx);
                                })
                                .ok();
                            }
                        });
                    },
                )
                .size_full(),
            )
            .when(live, |d| {
                d.role(Role::Image)
                    .aria_label("Picture of the mouse. The arrow keys turn it.")
                    .track_focus(&self.picture_focus)
                    .focus_visible(|s| s.bg(c.raised))
                    .map(|d| match (turning, over_button) {
                        (true, _) => d.cursor_grabbing(),
                        (false, true) => d.cursor_pointer(),
                        (false, false) => d.cursor_grab(),
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.turn = Some(Turn {
                                from: event.position,
                                camera: this.camera,
                                button: this.picture_button(event.position, cx),
                                moved: false,
                            });
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if this.turn.is_none() {
                            let over = this.picture_button(event.position, cx);
                            if this.hovered != over {
                                this.hovered = over;
                                cx.notify();
                            }
                        }
                    }))
                    .on_hover(cx.listener(|this, on: &bool, _, cx| {
                        if !on && this.hovered.take().is_some() {
                            cx.notify();
                        }
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        let (yaw, pitch) = match event.keystroke.key.as_str() {
                            "left" => (15., 0.),
                            "right" => (-15., 0.),
                            "up" => (0., -10.),
                            "down" => (0., 10.),
                            _ => return,
                        };
                        if !event.keystroke.modifiers.modified() {
                            this.turn_by(yaw, pitch, cx);
                            cx.stop_propagation();
                        }
                    }))
            })
            .test_support()
    }

    /// The picture with a label for each button around it and view/test controls.
    fn render_stage(
        &self,
        snap: &Snapshot,
        draft: &ProfileSettings,
        viewport: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = *theme::roles(cx);
        let camera = self.camera;
        let angle_switch = segmented(
            "view-angle-group",
            "Mouse view angle",
            "view-angle",
            // None is on once the mouse was dragged to another angle.
            picture::ANGLES.map(|(name, at)| (name.into(), picture::same_angle(at, camera))),
            false,
            |this, i, _, cx| {
                this.camera = picture::ANGLES[i].1;
                cx.notify();
            },
            cx,
        );
        let test_btn = Button::new("test-mode-toggle")
            .label(if self.test_mode {
                "Stop testing"
            } else {
                "Test buttons"
            })
            .selected(self.test_mode)
            .toggled(self.test_mode)
            .on_click(cx.listener(|this, _, _, cx| {
                this.test_mode = !this.test_mode;
                this.pressed = [false; 5];
                cx.notify();
            }));
        let pressed_names: Vec<&str> = self
            .pressed
            .iter()
            .enumerate()
            .filter(|(_, &p)| p)
            .map(|(i, _)| BUTTON_LABELS[i])
            .collect();
        let test_hint = self.test_mode.then(|| {
            let text = if pressed_names.is_empty() {
                "Press any mouse button on the stage to test".to_owned()
            } else {
                format!("Pressed: {}", pressed_names.join(", "))
            };
            Tag::custom(c.accent_fill, c.accent_text, c.accent).child(text)
        });
        let toolbar = div()
            .flex_none()
            .px_6()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().w(px(220.)).child(angle_switch))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(test_hint)
                    .child(test_btn),
            );

        let layout = self.stage_layout(viewport);
        let look = self.look(snap, draft, &c);
        let view = cx.weak_entity();
        let known = self.stage;
        let base = self.settings();
        let labels = (0..BUTTONS.len()).map(|i| {
            let (x, y) = layout.callouts[i];
            let colors = self.button_colors(i, draft, &c);
            let was = base
                .filter(|s| s.button(i) != draft.button(i))
                .map(|s| format!("was {}", model::describe(s.button(i))));
            let suffix = (!layout.facing[i]).then_some(" (far side)");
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
                .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                    this.set_hovered(i, *on, cx);
                }))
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
                                .child(format!("{}{}", BUTTON_LABELS[i], suffix.unwrap_or("")))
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
                .on_click(cx.listener(move |this, _, window, cx| this.select_button(i, window, cx)))
        });
        let stage_area = div()
            .id("stage-pad")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(self.test_mode, |d| {
                d.capture_any_mouse_down(cx.listener(
                    |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                        this.set_pressed(event.button, true, cx);
                        cx.stop_propagation();
                    },
                ))
                .capture_any_mouse_up(cx.listener(
                    |this, event: &gpui_kit::MouseUpEvent, _, cx| {
                        this.set_pressed(event.button, false, cx);
                        cx.stop_propagation();
                    },
                ))
            })
            .child(
                div()
                    .absolute()
                    .left(px(layout.origin.0))
                    .top(px(layout.origin.1))
                    .child(self.render_picture(layout.side, true, cx)),
            )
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
            .children(labels);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(stage_area)
    }

    /// What the selected button does, and the other things it could do.
    fn render_action(
        &self,
        snap: &Snapshot,
        draft: &ProfileSettings,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = *theme::roles(cx);
        let button = self.button;
        let current = draft.button(button);
        let pending = self.button_pending(button, draft);
        let kinds = segmented(
            "kind-group",
            "Button action type",
            "kind",
            ActionKind::ALL.map(|k| (k.label().into(), k == self.kind)),
            // Amber only once the choice is made, not while looking around.
            pending && ActionKind::of(current) == self.kind,
            |this, i, window, cx| this.pick_kind(ActionKind::ALL[i], window, cx),
            cx,
        );
        let fnatic = snap.info.model == Model::Fnatic;
        let options: AnyElement = match self.kind {
            ActionKind::Default => {
                hint("Works the way the mouse came from the factory.", &c).into_any_element()
            }
            ActionKind::Off => hint("Pressing it does nothing.", &c).into_any_element(),
            ActionKind::Mouse | ActionKind::Media => div()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(
                    self.kind
                        .choices()
                        .into_iter()
                        .filter(|&choice| {
                            !(fnatic
                                && choice
                                    == ButtonChoice::Remap(KeyAction::Media(MUTE_MEDIA_USAGE))
                                && current != choice)
                        })
                        .enumerate()
                        .map(|(i, choice)| {
                            let on = choice == current;
                            Button::new(("choice", i))
                                .label(model::describe(choice))
                                .selected(on)
                                .toggled(on)
                                .when(on, |b| {
                                    let (bg, border, text) = picked(pending, &c);
                                    b.bg(bg).border_color(border).text_color(text)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit(cx, |d| d.set_button(button, choice));
                                    this.sync_controls(window, cx);
                                    cx.notify();
                                }))
                        }),
                )
                .into_any_element(),
            ActionKind::Keyboard => self.render_shortcut(current, cx).into_any_element(),
        };
        let revert_button = pending.then(|| {
            let name = BUTTON_LABELS[button];
            Button::new("revert-button")
                .xsmall()
                .ghost()
                .icon(IconName::Undo2)
                .label(format!("Revert {name}"))
                .accessibility_label(format!("Revert {name}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(base) = this.settings() {
                        let original = base.button(button);
                        this.edit(cx, |d| d.set_button(button, original));
                        this.sync_controls(window, cx);
                    }
                }))
        });
        let any_non_default = (0..BUTTONS.len()).any(|i| draft.button(i) != ButtonChoice::Default);
        let reset_all_buttons = any_non_default.then(|| {
            Button::new("reset-all-buttons")
                .xsmall()
                .ghost()
                .label("Reset buttons to default")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.edit(cx, |d| {
                        for i in 0..BUTTONS.len() {
                            d.set_button(i, ButtonChoice::Default);
                        }
                    });
                    this.sync_controls(window, cx);
                }))
        });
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
                    .flex_wrap()
                    .gap_4()
                    .child(div().flex_none().whitespace_nowrap().child(heading(
                        "action-heading",
                        2,
                        format!("{} does", BUTTON_LABELS[button]),
                    )))
                    .child(kinds)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .ml_auto()
                            .children(revert_button)
                            .children(reset_all_buttons),
                    ),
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
        let outer = div().w_full().flex().flex_col().gap_2();
        let row = div().flex().items_center().flex_wrap().gap_3();
        let bind_esc = Button::new("record-bind-esc")
            .label("Bind Esc")
            .on_click(cx.listener(|this, _, window, cx| {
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
                this.sync_controls(window, cx);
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
            return outer.child(
                row.child(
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
                        .on_click(cx.listener(|this, _, window, cx| {
                            let button = this.button;
                            this.select_button(button, window, cx)
                        })),
                ),
            );
        }
        let keys = match current {
            ButtonChoice::Remap(KeyAction::Keyboard { modifiers, usage }) => {
                keys::parts(modifiers, usage)
            }
            _ => Vec::new(),
        };
        let manual_toggle = Button::new("shortcut-manual-toggle")
            .label(if self.manual_shortcut {
                "Hide picker"
            } else {
                "Pick manually"
            })
            .selected(self.manual_shortcut)
            .toggled(self.manual_shortcut)
            .on_click(cx.listener(|this, _, _, cx| {
                this.manual_shortcut = !this.manual_shortcut;
                cx.notify();
            }));
        let manual_panel = self.manual_shortcut.then(|| {
            let mods = keys::modifier_choices();
            let (picked, _) = self.manual_pick();
            let make_mod = |id: (&'static str, usize), bit: u8, name: String| {
                let checked = picked & bit != 0;
                Checkbox::new(id)
                    .label(name)
                    .checked(checked)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        let (modifiers, usage) = this.manual_pick();
                        let modifiers = if *on {
                            modifiers | bit
                        } else {
                            modifiers & !bit
                        };
                        match usage {
                            Some(usage) => this.set_shortcut(modifiers, usage, cx),
                            None => this.loose_modifiers = modifiers,
                        }
                        cx.notify();
                    }))
            };
            let left_mods = mods[..4]
                .iter()
                .enumerate()
                .map(|(i, (bit, name))| make_mod(("mod", i), *bit, name.clone()));
            let right_mods = self.show_right_modifiers.then(|| {
                div().flex().flex_wrap().gap_3().children(
                    mods[4..]
                        .iter()
                        .enumerate()
                        .map(|(i, (bit, name))| make_mod(("rmod", i), *bit, name.clone())),
                )
            });
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(c.line)
                .bg(c.background)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap_3()
                        .children(left_mods)
                        .child(
                            Button::new("right-mods-toggle")
                                .xsmall()
                                .ghost()
                                .label(if self.show_right_modifiers {
                                    "Hide right modifiers"
                                } else {
                                    "Right-side modifiers"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_right_modifiers = !this.show_right_modifiers;
                                    cx.notify();
                                })),
                        ),
                )
                .children(right_mods)
                .child(
                    div().w(px(220.)).child(
                        Select::new(&self.key_select)
                            .placeholder("Choose a key")
                            .accessibility_label("Keyboard key"),
                    ),
                )
        });
        outer
            .child(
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
                    Button::new("record").label("Record a shortcut").on_click(
                        cx.listener(|this, _, window, cx| this.start_recording(window, cx)),
                    ),
                )
                .child(manual_toggle)
                .child(bind_esc),
            )
            .children(manual_panel)
    }

    /// Whether the value `get` picks out has an unapplied change.
    fn changed<T: PartialEq>(
        &self,
        draft: &ProfileSettings,
        get: impl Fn(&ProfileSettings) -> T,
    ) -> bool {
        self.settings().is_some_and(|s| get(&s) != get(draft))
    }

    fn render_profile_meta(&self, snap: &Snapshot, narrow: bool, cx: &mut Context<Self>) -> Div {
        let c = *theme::roles(cx);
        let (Some(base), Some(meta)) = (self.base_meta(), self.draft_meta()) else {
            return div();
        };
        let is_active = snap.info.current_profile == snap.slot.get();
        let enabled_count = snap
            .profiles
            .iter()
            .enumerate()
            .filter(|(i, p)| self.drafts[*i].meta().map_or(p.enabled, |m| m.enabled))
            .count();
        let lock_disable = meta.enabled && (is_active || enabled_count <= 1);
        let name_changed = base.name != meta.name;
        let enabled_changed = base.enabled != meta.enabled;
        let name_revert = name_changed.then(|| {
            revert_btn(
                "revert-profile-name",
                "profile name",
                cx.listener(|this, _, window, cx| {
                    if let Some(base) = this.base_meta() {
                        this.edit_meta(None, cx, |m| m.name = base.name);
                        this.sync_controls(window, cx);
                    }
                }),
            )
        });
        let enabled_tip = lock_disable.then(|| {
            info_tip(
                "tip-profile-enabled",
                "Cannot disable the active or last enabled profile",
            )
        });
        let enabled_switch = Switch::new("profile-enabled")
            .checked(meta.enabled)
            .disabled(lock_disable)
            .accessibility_label("Profile enabled")
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                let on = *on;
                this.edit_meta(None, cx, |m| m.enabled = on);
            }));
        div()
            .flex()
            .flex_col()
            .child(heading(
                "profile-meta-heading",
                2,
                format!("Profile {}", snap.slot.get()),
            ))
            .child(row_with(
                label_with("Name", name_changed, None, name_revert, &c),
                narrow,
                div().w(px(220.)).child(
                    Input::new(&self.profile_name_input)
                        .aria_label("Profile name")
                        .accessibility_id("profile-name-input"),
                ),
            ))
            .child(row_with(
                label_with("Enabled", enabled_changed, enabled_tip, None, &c),
                narrow,
                enabled_switch,
            ))
    }

    fn render_sensor(
        &self,
        snap: &Snapshot,
        draft: &ProfileSettings,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = *theme::roles(cx);
        let f = draft.function;
        let dpi = u32::from(f.dpi.get());
        let dpi_changed = self.changed(draft, |s| s.function.dpi);
        let dpi_control = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .child(
                div().w(px(140.)).child(
                    NumberInput::new(&self.dpi_input)
                        .accessibility_label("DPI")
                        .accessibility_id("dpi-input"),
                ),
            )
            .child(
                div()
                    .w(px(if narrow { 120. } else { 150. }))
                    .child(Slider::new(&self.dpi_slider).accessibility_label("DPI slider")),
            );
        let presets = segmented(
            "dpi-preset-group",
            "DPI presets",
            "dpi-preset",
            DPI_PRESETS.map(|v| (v.to_string().into(), dpi == v)),
            dpi_changed,
            |this, i, window, cx| {
                if let Ok(dpi) = Dpi::new(DPI_PRESETS[i]) {
                    this.set_dpi(dpi, window, cx);
                }
            },
            cx,
        );

        let wired = snap.link == Some(Link::Wired);
        let rate_changed = self.changed(draft, |s| s.function.polling_rate);
        let rates = segmented(
            "rate-group",
            "Polling rate",
            "rate",
            PollingRate::ALL.map(|rate| {
                let star = if wired && rate.hz() > 1000 { "*" } else { "" };
                (
                    format!("{} Hz{star}", rate.hz()).into(),
                    f.polling_rate == rate,
                )
            }),
            rate_changed,
            |this, i, _, cx| {
                this.edit(cx, |d| d.function.polling_rate = PollingRate::ALL[i]);
            },
            cx,
        );
        let rate_note =
            wired.then(|| hint("* Sony lists 1000 Hz as the maximum on the cable.", &c));

        let lift_changed = self.changed(draft, |s| s.function.lift_off);
        let lift = div()
            .w(px(if narrow { 260. } else { 220. }))
            .child(segmented(
                "lift-group",
                "Lift-off distance",
                "lift",
                LIFT_OFFS.map(|(value, label)| (label.into(), f.lift_off == value)),
                lift_changed,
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

        let motion_changed = self.changed(draft, |s| s.function.motion_sync);
        let angle_changed = self.changed(draft, |s| s.function.angle_snap);
        let dpi_revert = dpi_changed.then(|| {
            revert_btn(
                "revert-dpi",
                "DPI",
                cx.listener(|this, _, window, cx| {
                    if let Some(base) = this.settings() {
                        this.set_dpi(base.function.dpi, window, cx);
                    }
                }),
            )
        });
        let rate_revert = rate_changed.then(|| {
            revert_btn(
                "revert-rate",
                "polling rate",
                cx.listener(|this, _, _, cx| {
                    if let Some(base) = this.settings() {
                        this.edit(cx, |d| d.function.polling_rate = base.function.polling_rate);
                    }
                }),
            )
        });
        let lift_revert = lift_changed.then(|| {
            revert_btn(
                "revert-lift",
                "lift-off distance",
                cx.listener(|this, _, _, cx| {
                    if let Some(base) = this.settings() {
                        this.edit(cx, |d| d.function.lift_off = base.function.lift_off);
                    }
                }),
            )
        });
        let motion_revert = motion_changed.then(|| {
            revert_btn(
                "revert-motion",
                "motion sync",
                cx.listener(|this, _, _, cx| {
                    if let Some(base) = this.settings() {
                        this.edit(cx, |d| d.function.motion_sync = base.function.motion_sync);
                    }
                }),
            )
        });
        let angle_revert = angle_changed.then(|| {
            revert_btn(
                "revert-angle",
                "angle snap",
                cx.listener(|this, _, _, cx| {
                    if let Some(base) = this.settings() {
                        this.edit(cx, |d| d.function.angle_snap = base.function.angle_snap);
                    }
                }),
            )
        });

        let lift_tip = info_tip(
            "tip-lift",
            "Height at which the sensor stops tracking when lifted",
        );
        let motion_tip = info_tip(
            "tip-motion",
            "Synchronises sensor reports with USB polling for smoother tracking",
        );
        let angle_tip = info_tip(
            "tip-angle",
            "Straightens small cursor jitter into horizontal or vertical lines",
        );

        let content = div()
            .flex()
            .flex_col()
            .child(heading("sensor-heading", 2, "Sensor"));
        let content = if narrow {
            content
                .child(row_with(
                    label_with("DPI", dpi_changed, None, dpi_revert, &c),
                    narrow,
                    div()
                        .flex_1()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .items_center()
                        .child(dpi_control)
                        .child(div().flex_1().child(presets)),
                ))
                .child(row_with(
                    label_with("Polling rate", rate_changed, None, rate_revert, &c),
                    narrow,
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
                        .child(row_with(
                            label_with("DPI", dpi_changed, None, dpi_revert, &c),
                            narrow,
                            dpi_control,
                        ))
                        .child(presets),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(label_with(
                            "Polling rate",
                            rate_changed,
                            None,
                            rate_revert,
                            &c,
                        ))
                        .child(rates)
                        .children(rate_note),
                )
        };
        content
            .child(row_with(
                label_with("Lift-off", lift_changed, Some(lift_tip), lift_revert, &c),
                narrow,
                lift,
            ))
            .child(row_with(
                label_with(
                    "Motion sync",
                    motion_changed,
                    Some(motion_tip),
                    motion_revert,
                    &c,
                ),
                narrow,
                motion,
            ))
            .child(row_with(
                label_with(
                    "Angle snap",
                    angle_changed,
                    Some(angle_tip),
                    angle_revert,
                    &c,
                ),
                narrow,
                angle,
            ))
    }

    fn render_led(&self, draft: &ProfileSettings, narrow: bool, cx: &mut Context<Self>) -> Div {
        let c = *theme::roles(cx);
        let led = draft.function.led;
        let current = led_rgb(&led);
        let view = cx.weak_entity();
        let swatches: Vec<_> = LED_PRESETS
            .into_iter()
            .enumerate()
            .map(|(i, (color, name))| {
                let selected = current == color;
                let id: gpui_kit::ElementId = ("led", i).into();
                let view = view.clone();
                Radio::new(id)
                    .checked(selected)
                    .accessibility_label(name)
                    .set_position(i + 1, LED_PRESETS.len())
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(rgb(color))
                    .cursor_pointer()
                    .border_2()
                    .border_color(if selected { c.text } else { c.line })
                    .focus_visible(|s| s.border_2().border_color(c.accent))
                    .when(selected, |d| {
                        d.child(
                            Icon::new(IconName::Check)
                                .xsmall()
                                .text_color(swatch_check_color(color)),
                        )
                    })
                    .on_change(move |on, _, window, cx| {
                        if !on {
                            return;
                        }
                        view.update(cx, |this, cx| {
                            this.edit(cx, |d| {
                                d.function.led = Led {
                                    brightness: d.function.led.brightness,
                                    red: (color >> 16) as u8,
                                    green: (color >> 8) as u8,
                                    blue: color as u8,
                                }
                            });
                            this.sync_controls(window, cx);
                        })
                        .ok();
                    })
            })
            .collect();
        let colour_changed = self.changed(draft, |s| led_rgb(&s.function.led));
        let brightness_changed = self.changed(draft, |s| s.function.led.brightness);
        let colour_revert = colour_changed.then(|| {
            revert_btn(
                "revert-led-color",
                "LED colour",
                cx.listener(|this, _, window, cx| {
                    if let Some(base) = this.settings() {
                        this.edit(cx, |d| {
                            d.function.led.red = base.function.led.red;
                            d.function.led.green = base.function.led.green;
                            d.function.led.blue = base.function.led.blue;
                        });
                        this.sync_controls(window, cx);
                    }
                }),
            )
        });
        let brightness_revert = brightness_changed.then(|| {
            revert_btn(
                "revert-led-brightness",
                "LED brightness",
                cx.listener(|this, _, window, cx| {
                    if let Some(base) = this.settings() {
                        this.edit(cx, |d| {
                            d.function.led.brightness = base.function.led.brightness
                        });
                        this.sync_controls(window, cx);
                    }
                }),
            )
        });
        let featured: Vec<Hsla> = LED_PRESETS
            .into_iter()
            .map(|(hex, _)| rgb(hex).into())
            .collect();
        div()
            .flex()
            .flex_col()
            .child(heading("led-heading", 2, "Status LED"))
            .child(row_with(
                label_with("Colour", colour_changed, None, colour_revert, &c),
                narrow,
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        RadioGroup::new("led-preset-group")
                            .axis(Axis::Horizontal)
                            .aria_label("LED colour presets")
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .children(swatches),
                    )
                    .child(
                        ColorPicker::new(&self.led_picker)
                            .small()
                            .featured_colors(featured)
                            .accessibility_label("Custom LED colour"),
                    )
                    .child(hint(format!("#{current:06x}"), &c)),
            ))
            .child(row_with(
                label_with(
                    "Brightness",
                    brightness_changed,
                    None,
                    brightness_revert,
                    &c,
                ),
                narrow,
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

    fn battery_low(&self) -> bool {
        self.snapshot
            .as_ref()
            .and_then(|s| s.power)
            .is_some_and(|p| p.level == BatteryLevel::Low && !p.charging)
    }

    /// One line on where things stand, most pressing first.
    fn render_status(&self, c: &Roles, cx: &Context<Self>) -> Option<AnyElement> {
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
                let joined = frames.join(" | ");
                // A restore can take dozens; they would fill the window.
                let text = if frames.len() > SHOWN_FRAMES {
                    format!("Not sent. Would send {} frames{save}", frames.len())
                } else {
                    format!("Not sent. Would send: {joined}{save}")
                };
                let copy_text = joined.clone();
                return Some(
                    div()
                        .id("status")
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(LiveRegion::new("status-live", text).text_color(c.text))
                        .child(
                            Button::new("copy-preview")
                                .xsmall()
                                .ghost()
                                .icon(IconName::Copy)
                                .label(if self.copied_preview {
                                    "Copied"
                                } else {
                                    "Copy frames"
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_text.clone(),
                                    ));
                                    this.copied_preview = true;
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }
            Some(Outcome::Sent { frames, saved }) => {
                let save = if *saved { ", profile saved" } else { "" };
                let text = format!("Sent {frames} frame(s), all acknowledged{save}.");
                return Some(self.with_way_back(line(text, c.success, false), cx));
            }
            Some(Outcome::Restored { left: 0 }) => {
                let text = "Restored. The mouse now reports what the backup holds.";
                return Some(self.with_way_back(line(text.to_owned(), c.success, false), cx));
            }
            Some(Outcome::Restored { left }) => {
                let text =
                    format!("The mouse took every frame, but {left} still differ from the backup.");
                return Some(self.with_way_back(line(text, c.warning, true), cx));
            }
            None => {}
        }
        let changes = self.pending_changes();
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
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .child(many.iter().map(|c| c.what).collect::<Vec<_>>().join(", ")),
                )
                .child(
                    Button::new("details-toggle")
                        .xsmall()
                        .ghost()
                        .label(if self.show_change_details {
                            "Hide details"
                        } else {
                            "Details"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_change_details = !this.show_change_details;
                            cx.notify();
                        })),
                ),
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

    /// What a write did, next to a button that takes it back.
    fn with_way_back(&self, status: AnyElement, cx: &Context<Self>) -> AnyElement {
        let Some(kept) = self.before_write.clone() else {
            return status;
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(status)
            .child(
                Button::new("put-back")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Undo2)
                    .label("Put back")
                    .tooltip("Restores the backup made just before this")
                    .disabled(self.busy || self.confirm.is_some())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.restore(kept.clone(), window, cx)
                    })),
            )
            .into_any_element()
    }

    /// Shown when closing with unsaved edits, or as long as the profile, with
    /// its unapplied changes, has no left click.
    fn render_left_click_warning(
        &self,
        wide: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let c = theme::roles(cx);
        if self.confirm == Some(Risky::CloseWindow) {
            let dirty_count = (0..4).filter(|&i| self.profile_dirty(i)).count().max(1);
            let title = if dirty_count == 1 {
                "Discard unsaved edits in 1 profile and close?".to_owned()
            } else {
                format!("Discard unsaved edits in {dirty_count} profiles and close?")
            };
            let answers = div()
                .flex()
                .flex_none()
                .gap_2()
                .child(
                    Button::new("confirm-back")
                        .label("Keep editing")
                        .track_focus(&self.back_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx))),
                )
                .child(
                    Button::new("confirm-send")
                        .label("Close without saving")
                        .border_color(c.warning)
                        .text_color(c.warning)
                        .on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx))),
                );
            return Some(
                div()
                    .id("close-confirm")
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
                                LiveRegion::new("close-confirm-live", title)
                                    .assertive()
                                    .text_color(c.warning),
                            )
                            .child(div().text_xs().child(
                                "Press Enter or Esc to keep editing, or Tab then Enter to close.",
                            )),
                    )
                    .child(answers)
                    .test_support(),
            );
        }
        let restoring = self
            .to_restore
            .as_ref()
            .filter(|_| self.confirm == Some(Risky::Restore))
            .and_then(|kept| kept.backup.without_left_click());
        let slot = restoring.unwrap_or(self.snapshot.as_ref()?.slot);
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
            Some(Risky::Restore) => {
                format!("Restore this backup? No button left-clicks in its profile {n}.")
            }
            Some(Risky::CloseWindow) => unreachable!(),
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
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .child(left_click::undo_command(slot)),
                                )
                                .child(
                                    Button::new("copy-undo")
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::Copy)
                                        .label(if self.copied_undo {
                                            "Copied"
                                        } else {
                                            "Copy command"
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                left_click::undo_command(slot),
                                            ));
                                            this.copied_undo = true;
                                            cx.notify();
                                        })),
                                ),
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
        let other_dirty: Vec<String> = (0..4)
            .filter(|&i| self.profile_dirty(i) && Some(i) != self.edit_index())
            .map(|i| (i + 1).to_string())
            .collect();
        let other_hint = (!other_dirty.is_empty()).then(|| {
            hint(
                format!(
                    "Unsaved edits in other profiles: {}",
                    other_dirty.join(", ")
                ),
                c,
            )
            .text_color(c.pending_text)
        });
        // A line of its own: it stays for as long as the battery is low, which
        // would hide whatever Apply has to say.
        let low_battery = self.battery_low().then(|| {
            div()
                .id("battery-low")
                .child(
                    LiveRegion::new("battery-live", "Battery is low (about 20%).")
                        .text_color(c.pending_text),
                )
                .test_support()
        });
        let diff_drawer = self.show_change_details.then(|| {
            let changes = self.pending_changes();
            (changes.len() > 1).then(|| {
                div()
                    .id("change-details")
                    .map(|d| if wide { d.px_6() } else { d.px_5() })
                    .py_2()
                    .flex()
                    .flex_wrap()
                    .gap_x_6()
                    .gap_y_1()
                    .border_b_1()
                    .border_color(c.line)
                    .bg(c.panel)
                    .children(changes.into_iter().map(|ch| {
                        div()
                            .flex()
                            .gap_1p5()
                            .text_xs()
                            .child(div().text_color(c.muted).child(format!("{}:", ch.what)))
                            .child(ch.from)
                            .child(div().text_color(c.muted).child("→"))
                            .child(div().text_color(c.pending_text).child(ch.to))
                    }))
            })
        });
        let save = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Switch::new("save-after")
                    .checked(self.save_after_apply)
                    .label("Also save to onboard memory")
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.save_after_apply = *on;
                        cx.notify();
                    })),
            )
            .child(info_tip(
                "tip-save-after",
                "Writes changes into flash memory so they persist after power-off",
            ));
        let dirty = self.dirty();
        let mod_key = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };
        let actions = div()
            .flex()
            .flex_none()
            .gap_2()
            .child(
                Button::new("undo")
                    .ghost()
                    .icon(IconName::Undo2)
                    .accessibility_label("Undo")
                    .tooltip(format!("Undo ({mod_key}Z)"))
                    .disabled(!self.can_undo() || self.busy || self.confirm.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx))),
            )
            .child(
                Button::new("redo")
                    .ghost()
                    .icon(IconName::Redo2)
                    .accessibility_label("Redo")
                    .tooltip(format!("Redo ({mod_key}Shift+Z)"))
                    .disabled(!self.can_redo() || self.busy || self.confirm.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.redo(window, cx))),
            )
            .child(
                Button::new("discard")
                    .label("Discard")
                    .disabled(!dirty || self.confirm.is_some())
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
            .children(self.render_status(c, cx))
            .children(low_battery)
            .children(other_hint)
            .child(mode);
        let bar = div()
            .flex_none()
            .py_3()
            .flex()
            .border_t_1()
            .border_color(c.line);
        let bar = if wide {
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
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .children(diff_drawer.flatten())
            .child(bar)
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

fn info_tip(id: &'static str, text: &'static str) -> AnyElement {
    Button::new(id)
        .xsmall()
        .ghost()
        .icon(IconName::Info)
        .w(px(20.))
        .h(px(20.))
        .p_0()
        .accessibility_label(text)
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
            assert_eq!(v.snapshot.as_ref().expect("loaded").slot.get(), 1);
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
                    saved: true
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
            assert_eq!(v.snapshot.as_ref().unwrap().info.current_profile, 1);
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
            assert_eq!(frames[0], "20 07 10 02 1f 00");
            assert_eq!(frames.len(), 4);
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
                assert_eq!(snap.info.current_profile, 3);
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
            assert_eq!(v.snapshot.as_ref().unwrap().slot.get(), 2);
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
                v.snapshot.as_mut().unwrap().info.model = Model::Fnatic;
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
