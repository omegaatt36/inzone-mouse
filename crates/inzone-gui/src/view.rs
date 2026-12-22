//! The settings window, built from GPUI Kit components.

use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IndexPath, Selectable as _};
use gpui_kit::{
    div, prelude::*, px, rgb, AnyElement, App, Context, Entity, Hsla, SharedString, Task, Window,
};
use inzone_core::ids::Link;
use inzone_core::read::{Led, BUTTONS};
use inzone_core::settings::{Dpi, LiftOff, PollingRate, ProfileSlot, DPI_STEP, MAX_DPI, MIN_DPI};

use crate::device::{self, DeviceHandle, Outcome};
use crate::model::{self, ButtonChoice, ProfileSettings, Snapshot};

const DPI_PRESETS: [u32; 6] = [400, 800, 1600, 3200, 6400, 12_800];
const LIFT_OFFS: [(LiftOff, &str); 3] = [
    (LiftOff::Short, "Short"),
    (LiftOff::Middle, "Middle"),
    (LiftOff::Long, "Long"),
];
const LED_PRESETS: [u32; 7] = [
    0xffffff, 0xff0000, 0xff8000, 0x00ff00, 0x00ffff, 0x0000ff, 0x8000ff,
];

type ChoiceList = Vec<SharedString>;

pub struct SettingsView {
    device: DeviceHandle,
    source_label: SharedString,
    snapshot: Option<Snapshot>,
    /// The user's edits to `snapshot.settings`; equal to it when nothing
    /// changed.
    draft: Option<ProfileSettings>,
    save_after_apply: bool,
    busy: bool,
    error: Option<String>,
    last_outcome: Option<Outcome>,
    brightness: Entity<SliderState>,
    /// One picker per button, in `BUTTONS` order, listing `model::button_choices`.
    pickers: Vec<Entity<SelectState<ChoiceList>>>,
    _subscriptions: Vec<gpui_kit::Subscription>,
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
        let mut subscriptions = vec![cx.subscribe(&brightness, |this, _, event, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            let value = value.start().round().clamp(0., 100.) as u8;
            this.edit(cx, |d| d.function.led.brightness = value);
        })];

        let labels: ChoiceList = model::button_choices()
            .into_iter()
            .map(|c| model::describe(c).into())
            .collect();
        let mut pickers = Vec::with_capacity(BUTTONS.len());
        for i in 0..BUTTONS.len() {
            let picker = cx.new(|cx| SelectState::new(labels.clone(), None, window, cx));
            subscriptions.push(cx.subscribe_in(
                &picker,
                window,
                move |this, _, event: &SelectEvent<ChoiceList>, _, cx| {
                    let SelectEvent::Confirm(Some(label)) = event else {
                        return;
                    };
                    if let Some(choice) = model::button_choices()
                        .into_iter()
                        .find(|c| model::describe(*c) == label.as_ref())
                    {
                        this.edit(cx, |d| d.set_button(i, choice));
                    }
                },
            ));
            pickers.push(picker);
        }

        let mut view = Self {
            device,
            source_label,
            snapshot: None,
            draft: None,
            save_after_apply: true,
            busy: false,
            error: None,
            last_outcome: None,
            brightness,
            pickers,
            _subscriptions: subscriptions,
            _job: None,
        };
        view.load(None, window, cx);
        view
    }

    /// Reads the mouse again. `slot` picks the profile to show; `None` shows
    /// the active one.
    pub fn load(&mut self, slot: Option<ProfileSlot>, window: &mut Window, cx: &mut Context<Self>) {
        let device = self.device.clone();
        let read = cx
            .background_spawn(async move { device.call(move |d| device::read_snapshot(d, slot)) });
        self.busy = true;
        self._job = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match result {
                    Ok(snap) => {
                        view.draft = snap.settings;
                        view.snapshot = Some(snap);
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

    /// Points the stateful components (slider, pickers) at the draft. Plain
    /// buttons read the draft on every render and need no syncing.
    fn sync_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.draft else {
            return;
        };
        let brightness = f32::from(draft.function.led.brightness);
        self.brightness
            .update(cx, |s, cx| s.set_value(brightness, window, cx));
        let choices = model::button_choices();
        for (i, picker) in self.pickers.iter().enumerate() {
            // Keyboard remaps are not in the list; the picker then shows its
            // placeholder, which names the current mapping.
            let index = choices
                .iter()
                .position(|c| *c == draft.button(i))
                .map(IndexPath::new);
            picker.update(cx, |p, cx| p.set_selected_index(index, window, cx));
        }
    }

    pub fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ProfileSettings)) {
        if let Some(draft) = self.draft.as_mut() {
            f(draft);
            self.last_outcome = None;
            cx.notify();
        }
    }

    pub fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = self.snapshot.as_ref().and_then(|s| s.settings);
        self.last_outcome = None;
        self.sync_controls(window, cx);
        cx.notify();
    }

    /// Frames for the pending edits, or why they cannot be built.
    fn pending(&self) -> Result<(ProfileSlot, Vec<inzone_core::frame::Frame>), String> {
        let snap = self.snapshot.as_ref().ok_or("nothing loaded")?;
        let (Some(before), Some(after)) = (snap.settings, self.draft) else {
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

    pub fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (slot, frames) = match self.pending() {
            Ok(p) => p,
            Err(err) => {
                self.error = Some(err);
                cx.notify();
                return;
            }
        };
        let save = self.save_after_apply;
        self.run_write(slot, window, cx, move |d, allowed| {
            device::apply(d, allowed, slot, &frames, save)
        });
    }

    pub fn activate(&mut self, slot: ProfileSlot, window: &mut Window, cx: &mut Context<Self>) {
        self.run_write(slot, window, cx, move |d, allowed| {
            device::activate(d, allowed, slot)
        });
    }

    fn run_write(
        &mut self,
        slot: ProfileSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&dyn device::Device, bool) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        let device = self.device.clone();
        let allowed = device.writes_allowed();
        let write = cx.background_spawn(async move { device.call(move |d| f(d, allowed)) });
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
                            // Show what the mouse now reports, not what we
                            // asked for.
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyElement = match (&self.snapshot, self.draft) {
            (None, _) if self.busy => {
                notice("Reading the mouse…", cx.theme().muted_foreground).into_any_element()
            }
            (None, _) => self.render_unreachable(cx).into_any_element(),
            (Some(snap), None) => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.render_header(snap, cx))
                .child(notice(
                    if snap.wireless_connected == Some(false) {
                        "The dongle cannot see the mouse. Turn the mouse on, then press Reload."
                    } else {
                        "The mouse answered, but not with its settings. Press Reload to try again."
                    },
                    cx.theme().warning,
                ))
                .into_any_element(),
            (Some(snap), Some(draft)) => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.render_header(snap, cx))
                .child(self.render_profiles(snap, cx))
                .child(self.render_sensor(snap, &draft, cx))
                .child(self.render_led(&draft, cx))
                .child(self.render_buttons(&draft))
                .into_any_element(),
        };

        div()
            .id("root")
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.render_write_banner(cx))
            .child(
                div()
                    .id("body")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
                    .child(body),
            )
            .child(self.render_footer(cx))
    }
}

impl SettingsView {
    fn render_write_banner(&self, cx: &Context<Self>) -> impl IntoElement {
        let (text, color) = if self.device.writes_allowed() {
            (
                "Writes are ON: Apply sends to the mouse. The byte layouts have not been checked on a real Mouse-A.",
                cx.theme().warning,
            )
        } else {
            (
                "Writes are locked: Apply only shows the bytes it would send. Start with --allow-write to send them.",
                cx.theme().muted_foreground,
            )
        };
        div()
            .px_4()
            .py_2()
            .bg(cx.theme().group_box)
            .text_xs()
            .text_color(color)
            .child(text)
    }

    fn render_unreachable(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(notice(
                self.error
                    .clone()
                    .unwrap_or_else(|| "No mouse yet.".to_owned()),
                cx.theme().danger,
            ))
            .child(
                div().flex().child(
                    Button::new("retry")
                        .label("Try again")
                        .on_click(cx.listener(|this, _, window, cx| this.load(None, window, cx))),
                ),
            )
    }

    fn render_header(&self, snap: &Snapshot, cx: &Context<Self>) -> impl IntoElement {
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
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_lg().child("INZONE Mouse-A"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(facts.into_iter().flatten().collect::<Vec<_>>().join(" · ")),
                    ),
            )
            .child(
                Button::new("reload")
                    .label("Reload")
                    .loading(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let slot = this.snapshot.as_ref().map(|s| s.slot);
                        this.load(slot, window, cx)
                    })),
            )
    }

    fn render_profiles(&self, snap: &Snapshot, cx: &Context<Self>) -> impl IntoElement {
        let active = snap.info.current_profile;
        let tabs = snap.profiles.iter().map(|p| {
            let n = p.slot.get();
            let mut label = if p.name.is_empty() {
                format!("Profile {n}")
            } else {
                format!("{n}. {}", p.name)
            };
            if n == active {
                label.push_str(" ●");
            }
            if !p.enabled {
                label.push_str(" (disabled)");
            }
            Tab::new().label(label)
        });
        let selected = snap
            .profiles
            .iter()
            .position(|p| p.slot == snap.slot)
            .unwrap_or(0);
        let slots: Vec<ProfileSlot> = snap.profiles.iter().map(|p| p.slot).collect();
        let shown = snap.slot;

        let mut content = div().flex().flex_col().gap_3().child(
            TabBar::new("profiles")
                .segmented()
                .selected_index(selected)
                .children(tabs)
                .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                    if let Some(slot) = slots.get(*ix) {
                        this.load(Some(*slot), window, cx);
                    }
                })),
        );
        if shown.get() != active {
            content =
                content.child(
                    div().flex().child(
                        Button::new("activate")
                            .label(format!("Make profile {} active", shown.get()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.activate(shown, window, cx)
                            })),
                    ),
                );
        }
        section(
            "Profile",
            content.child(hint(
                "● is the profile in use. Settings below belong to the selected tab.",
                cx,
            )),
        )
    }

    fn render_sensor(
        &self,
        snap: &Snapshot,
        draft: &ProfileSettings,
        cx: &Context<Self>,
    ) -> impl IntoElement {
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

        let dpi_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("dpi-down")
                    .label("−")
                    .on_click(set_dpi(dpi.saturating_sub(step).max(u32::from(MIN_DPI)))),
            )
            .child(
                div()
                    .w(px(64.))
                    .text_center()
                    .text_lg()
                    .child(dpi.to_string()),
            )
            .child(
                Button::new("dpi-up")
                    .label("+")
                    .on_click(set_dpi((dpi + step).min(u32::from(MAX_DPI)))),
            )
            .child(
                ButtonGroup::new("dpi-presets")
                    .children(DPI_PRESETS.iter().enumerate().map(|(i, &v)| {
                        Button::new(("dpi-preset", i))
                            .label(v.to_string())
                            .selected(dpi == v)
                    }))
                    .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                        if let Some(dpi) = picked
                            .first()
                            .and_then(|i| DPI_PRESETS.get(*i))
                            .and_then(|v| Dpi::new(*v).ok())
                        {
                            this.edit(cx, |d| d.function.dpi = dpi);
                        }
                    })),
            );

        let wired = snap.link == Some(Link::Wired);
        let rates = ButtonGroup::new("rates")
            .children(PollingRate::ALL.into_iter().enumerate().map(|(i, rate)| {
                let label = if wired && rate.hz() > 1000 {
                    format!("{} Hz *", rate.hz())
                } else {
                    format!("{} Hz", rate.hz())
                };
                Button::new(("rate", i))
                    .label(label)
                    .selected(f.polling_rate == rate)
            }))
            .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                if let Some(&rate) = picked.first().and_then(|i| PollingRate::ALL.get(*i)) {
                    this.edit(cx, |d| d.function.polling_rate = rate);
                }
            }));

        let lift = ButtonGroup::new("lift")
            .children(LIFT_OFFS.iter().enumerate().map(|(i, &(value, label))| {
                Button::new(("lift", i))
                    .label(label)
                    .selected(f.lift_off == value)
            }))
            .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                if let Some(&(value, _)) = picked.first().and_then(|i| LIFT_OFFS.get(*i)) {
                    this.edit(cx, |d| d.function.lift_off = value);
                }
            }));

        let mut content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(labelled("DPI", dpi_row, cx))
            .child(labelled("Polling rate", rates, cx));
        if wired {
            content = content.child(hint(
                "* Sony lists 1000 Hz as the maximum on the cable.",
                cx,
            ));
        }
        let content = content
            .child(labelled("Lift-off", lift, cx))
            .child(labelled(
                "Motion sync",
                Switch::new("motion-sync")
                    .checked(f.motion_sync)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.edit(cx, |d| d.function.motion_sync = on)
                    })),
                cx,
            ))
            .child(labelled(
                "Angle snap",
                Switch::new("angle-snap")
                    .checked(f.angle_snap)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.edit(cx, |d| d.function.angle_snap = on)
                    })),
                cx,
            ))
            .child(hint(
                "One DPI per profile: the protocol has no DPI stages.",
                cx,
            ));
        section("Sensor", content)
    }

    fn render_led(&self, draft: &ProfileSettings, cx: &Context<Self>) -> impl IntoElement {
        let led = draft.function.led;
        let current =
            (u32::from(led.red) << 16) | (u32::from(led.green) << 8) | u32::from(led.blue);
        let ring = cx.theme().foreground;
        let swatches = LED_PRESETS.iter().enumerate().map(|(i, &color)| {
            div()
                .id(("led", i))
                .size(px(24.))
                .rounded_md()
                .bg(rgb(color))
                .border_2()
                .border_color(if current == color {
                    ring
                } else {
                    Hsla::transparent_black()
                })
                .cursor_pointer()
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
        let content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(labelled(
                "Colour",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(swatches)
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("#{current:06x}")),
                    ),
                cx,
            ))
            .child(labelled(
                "Brightness",
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(240.)).child(Slider::new(&self.brightness)))
                    .child(format!("{}%", led.brightness)),
                cx,
            ));
        section("Status LED", content)
    }

    fn render_buttons(&self, draft: &ProfileSettings) -> impl IntoElement {
        let rows = BUTTONS.iter().enumerate().map(|(i, name)| {
            let current = draft.button(i);
            let placeholder = match current {
                ButtonChoice::Remap(_) => model::describe(current),
                _ => String::new(),
            };
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().w(px(110.)).child(capitalize(name)))
                .child(
                    div().w(px(260.)).child(
                        Select::new(&self.pickers[i])
                            .id(("button", i))
                            .placeholder(placeholder),
                    ),
                )
        });
        section(
            "Buttons",
            div().flex().flex_col().gap_2().children(rows).child(
                div().text_xs().opacity(0.7).child(
                    "Keyboard shortcuts show here but are set with the CLI for now: inzone set button side1 key:ctrl+c",
                ),
            ),
        )
    }

    fn render_footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let count = self.pending().map(|(_, f)| f.len()).unwrap_or(0);
        let status: Option<(String, Hsla)> = if let Some(err) = &self.error {
            Some((err.clone(), theme.danger))
        } else if let Some(outcome) = &self.last_outcome {
            Some(match outcome {
                Outcome::Preview { frames, then_save } => (
                    format!(
                        "Not sent. Would send: {}{}",
                        frames.join(" | "),
                        if *then_save {
                            " | then save the profile"
                        } else {
                            ""
                        }
                    ),
                    theme.muted_foreground,
                ),
                Outcome::Sent { frames, saved } => (
                    format!(
                        "Sent {frames} frame(s), all acknowledged{}.",
                        if *saved { ", profile saved" } else { "" }
                    ),
                    theme.success,
                ),
            })
        } else if count > 0 {
            Some((
                format!("{count} change(s) not applied"),
                theme.muted_foreground,
            ))
        } else {
            None
        };

        let dirty = self.dirty();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .bg(theme.group_box)
            .when_some(status, |d, (text, color)| {
                d.child(div().id("status").text_xs().text_color(color).child(text))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Switch::new("save-after")
                            .checked(self.save_after_apply)
                            .label("Also save to onboard memory")
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.save_after_apply = *on;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Button::new("discard").label("Discard").on_click(
                                cx.listener(|this, _, window, cx| this.discard(window, cx)),
                            ))
                            .child(
                                Button::new("apply")
                                    .primary()
                                    .label(if self.device.writes_allowed() {
                                        "Apply"
                                    } else {
                                        "Preview bytes"
                                    })
                                    .disabled(!dirty || self.busy)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.apply(window, cx)),
                                    ),
                            ),
                    ),
            )
    }
}

fn section(title: &str, content: impl IntoElement) -> impl IntoElement {
    GroupBox::new()
        .fill()
        .title(title.to_owned())
        .child(content)
}

fn labelled(label: &str, content: impl IntoElement, cx: &App) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child(label.to_owned()),
        )
        .child(content)
}

fn hint(text: &str, cx: &App) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

fn notice(text: impl Into<SharedString>, color: Hsla) -> impl IntoElement {
    div().p_4().text_color(color).child(text.into())
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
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
        cx.update(gpui_kit::init);
        let device = DeviceHandle::spawn(Source::Fake(Link::Dongle), allow_writes);
        let mut content = None;
        let window = cx.open_window(gpui_kit::size(px(760.), px(1400.)), |window, cx| {
            let view = cx.new(|cx| SettingsView::new(device, "Fake mouse".into(), window, cx));
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        (window, content.expect("window built its view"))
    }

    fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) {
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
            assert_eq!(v.draft.unwrap().function.dpi.get(), 800);
        });
    }

    #[gpui_kit::test]
    fn clicking_plus_then_apply_previews_the_new_dpi(cx: &mut TestAppContext) {
        let (window, view) = open(cx, false);
        click(cx, window, "dpi-up");
        read(cx, &view, |v| {
            assert_eq!(v.draft.unwrap().function.dpi.get(), 850)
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
            assert_eq!(v.draft.unwrap().function.dpi.get(), 3200);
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
            assert_eq!(v.draft.unwrap().function.led.brightness, 100);
        });
        let slider = read(cx, &view, |v| v.brightness.clone());
        slider.read_with(cx, |s, _| assert_eq!(s.value().start(), 100.));
    }
}
