//! The settings window.

use gpui::{
    div, prelude::*, px, rgb, App, ClickEvent, Context, ElementId, Hsla, SharedString, Stateful,
    Task, Window,
};
use inzone_core::ids::Link;
use inzone_core::read::{Led, BUTTONS};
use inzone_core::settings::{Dpi, LiftOff, PollingRate, ProfileSlot, DPI_STEP, MAX_DPI, MIN_DPI};

use crate::device::{self, DeviceHandle, Outcome};
use crate::model::{self, ProfileSettings, Snapshot};

const DPI_PRESETS: [u32; 6] = [400, 800, 1600, 3200, 6400, 12_800];
const BRIGHTNESS_STEP: u8 = 10;
const LED_PRESETS: [(&str, u32); 7] = [
    ("White", 0xffffff),
    ("Red", 0xff0000),
    ("Orange", 0xff8000),
    ("Green", 0x00ff00),
    ("Cyan", 0x00ffff),
    ("Blue", 0x0000ff),
    ("Purple", 0x8000ff),
];

mod palette {
    pub const BG: u32 = 0x16181d;
    pub const PANEL: u32 = 0x1f2229;
    pub const CHIP: u32 = 0x2b2f38;
    pub const CHIP_HOVER: u32 = 0x363b46;
    pub const ACCENT: u32 = 0x3d7eff;
    pub const TEXT: u32 = 0xe6e8ec;
    pub const MUTED: u32 = 0x8a909c;
    pub const WARN: u32 = 0xe0a33a;
    pub const ERROR: u32 = 0xe5604f;
    pub const OK: u32 = 0x5cc28a;
}

pub struct SettingsView {
    device: DeviceHandle,
    source_label: SharedString,
    snapshot: Option<Snapshot>,
    /// The user's edits to `snapshot.settings`; equal to it when nothing
    /// changed.
    draft: Option<ProfileSettings>,
    open_button: Option<usize>,
    save_after_apply: bool,
    busy: bool,
    error: Option<String>,
    last_outcome: Option<Outcome>,
    _job: Option<Task<()>>,
}

impl SettingsView {
    pub fn new(device: DeviceHandle, source_label: SharedString, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            device,
            source_label,
            snapshot: None,
            draft: None,
            open_button: None,
            save_after_apply: true,
            busy: false,
            error: None,
            last_outcome: None,
            _job: None,
        };
        view.load(None, cx);
        view
    }

    /// Reads the mouse again. `slot` picks the profile to show; `None` shows
    /// the active one.
    pub fn load(&mut self, slot: Option<ProfileSlot>, cx: &mut Context<Self>) {
        let device = self.device.clone();
        let read = cx
            .background_spawn(async move { device.call(move |d| device::read_snapshot(d, slot)) });
        self.busy = true;
        self._job = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(snap) => {
                        view.draft = snap.settings;
                        view.snapshot = Some(snap);
                        view.error = None;
                    }
                    Err(err) => view.error = Some(format!("{err:#}")),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ProfileSettings)) {
        if let Some(draft) = self.draft.as_mut() {
            f(draft);
            self.last_outcome = None;
            cx.notify();
        }
    }

    pub fn discard(&mut self, cx: &mut Context<Self>) {
        self.draft = self.snapshot.as_ref().and_then(|s| s.settings);
        self.last_outcome = None;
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

    pub fn apply(&mut self, cx: &mut Context<Self>) {
        let (slot, frames) = match self.pending() {
            Ok(p) => p,
            Err(err) => {
                self.error = Some(err);
                cx.notify();
                return;
            }
        };
        let save = self.save_after_apply;
        self.run_write(slot, cx, move |d, allowed| {
            device::apply(d, allowed, slot, &frames, save)
        });
    }

    pub fn activate(&mut self, slot: ProfileSlot, cx: &mut Context<Self>) {
        self.run_write(slot, cx, move |d, allowed| {
            device::activate(d, allowed, slot)
        });
    }

    fn run_write(
        &mut self,
        slot: ProfileSlot,
        cx: &mut Context<Self>,
        f: impl FnOnce(&dyn device::Device, bool) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        let device = self.device.clone();
        let allowed = device.writes_allowed();
        let write = cx.background_spawn(async move { device.call(move |d| f(d, allowed)) });
        self.busy = true;
        self._job = Some(cx.spawn(async move |this, cx| {
            let result = write.await;
            this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(outcome) => {
                        let sent = matches!(outcome, Outcome::Sent { .. });
                        view.last_outcome = Some(outcome);
                        view.error = None;
                        if sent {
                            // Show what the mouse now reports, not what we
                            // asked for.
                            view.load(Some(slot), cx);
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

    fn dirty(&self) -> bool {
        matches!(self.pending(), Ok((_, frames)) if !frames.is_empty())
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (&self.snapshot, self.draft) {
            (None, _) if self.busy => {
                notice("Reading the mouse…", palette::MUTED).into_any_element()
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
                    palette::WARN,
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
                .child(self.render_buttons(&draft, cx))
                .into_any_element(),
        };

        div()
            .id("root")
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette::BG))
            .text_color(rgb(palette::TEXT))
            .text_sm()
            .child(self.render_write_banner())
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
    fn render_write_banner(&self) -> impl IntoElement {
        let (text, color) = if self.device.writes_allowed() {
            (
                "Writes are ON: Apply sends to the mouse. The byte layouts have not been checked on a real Mouse-A.",
                palette::WARN,
            )
        } else {
            (
                "Writes are locked: Apply only shows the bytes it would send. Start with --allow-write to send them.",
                palette::MUTED,
            )
        };
        div()
            .px_4()
            .py_2()
            .bg(rgb(palette::PANEL))
            .text_xs()
            .text_color(rgb(color))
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
                palette::ERROR,
            ))
            .child(div().flex().child(button(
                "retry",
                "Try again",
                cx.listener(|this, _, _, cx| this.load(None, cx)),
            )))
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
                            .text_color(rgb(palette::MUTED))
                            .child(facts.into_iter().flatten().collect::<Vec<_>>().join(" · ")),
                    ),
            )
            .child(button(
                "reload",
                if self.busy { "Reading…" } else { "Reload" },
                cx.listener(|this, _, _, cx| {
                    let slot = this.snapshot.as_ref().map(|s| s.slot);
                    this.load(slot, cx)
                }),
            ))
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
            let slot = p.slot;
            chip(
                ("profile", usize::from(n)),
                label,
                snap.slot == slot,
                cx.listener(move |this, _, _, cx| this.load(Some(slot), cx)),
            )
        });
        let shown = snap.slot;
        let mut row = section("Profile").child(div().flex().flex_wrap().gap_2().children(tabs));
        if shown.get() != active {
            row = row.child(div().flex().child(button(
                "activate",
                format!("Make profile {} active", shown.get()),
                cx.listener(move |this, _, _, cx| this.activate(shown, cx)),
            )));
        }
        row.child(hint(
            "● is the profile in use. Settings below belong to the selected tab.",
        ))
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
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                if let Ok(dpi) = Dpi::new(value) {
                    this.edit(cx, |d| d.function.dpi = dpi);
                }
            })
        };

        let dpi_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(button(
                "dpi-down",
                "−",
                set_dpi(dpi.saturating_sub(step).max(u32::from(MIN_DPI))),
            ))
            .child(
                div()
                    .w(px(64.))
                    .text_center()
                    .text_lg()
                    .child(dpi.to_string()),
            )
            .child(
                button("dpi-up", "+", set_dpi((dpi + step).min(u32::from(MAX_DPI))))
                    .debug_selector(|| "dpi-up".into()),
            )
            .children(
                DPI_PRESETS
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| chip(("dpi-preset", i), v.to_string(), dpi == v, set_dpi(v))),
            );

        let wired = snap.link == Some(Link::Wired);
        let rates = PollingRate::ALL.into_iter().enumerate().map(|(i, rate)| {
            let label = if wired && rate.hz() > 1000 {
                format!("{} Hz *", rate.hz())
            } else {
                format!("{} Hz", rate.hz())
            };
            chip(
                ("rate", i),
                label,
                f.polling_rate == rate,
                cx.listener(move |this, _, _, cx| {
                    this.edit(cx, |d| d.function.polling_rate = rate)
                }),
            )
        });

        let lift = [
            (LiftOff::Short, "Short"),
            (LiftOff::Middle, "Middle"),
            (LiftOff::Long, "Long"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (value, label))| {
            chip(
                ("lift", i),
                label,
                f.lift_off == value,
                cx.listener(move |this, _, _, cx| this.edit(cx, |d| d.function.lift_off = value)),
            )
        });

        let mut sec = section("Sensor")
            .child(labelled("DPI", dpi_row))
            .child(labelled(
                "Polling rate",
                div().flex().flex_wrap().gap_2().children(rates),
            ));
        if wired {
            sec = sec.child(hint("* Sony lists 1000 Hz as the maximum on the cable."));
        }
        sec.child(labelled("Lift-off", div().flex().gap_2().children(lift)))
            .child(labelled(
                "Motion sync",
                toggle(
                    "motion-sync",
                    f.motion_sync,
                    cx.listener(|this, _, _, cx| {
                        this.edit(cx, |d| d.function.motion_sync = !d.function.motion_sync)
                    }),
                ),
            ))
            .child(labelled(
                "Angle snap",
                toggle(
                    "angle-snap",
                    f.angle_snap,
                    cx.listener(|this, _, _, cx| {
                        this.edit(cx, |d| d.function.angle_snap = !d.function.angle_snap)
                    }),
                ),
            ))
            .child(hint("One DPI per profile: the protocol has no DPI stages."))
    }

    fn render_led(&self, draft: &ProfileSettings, cx: &Context<Self>) -> impl IntoElement {
        let led = draft.function.led;
        let current =
            (u32::from(led.red) << 16) | (u32::from(led.green) << 8) | u32::from(led.blue);
        let swatches = LED_PRESETS.iter().enumerate().map(|(i, &(name, color))| {
            let selected = current == color;
            div()
                .id(("led", i))
                .size(px(24.))
                .rounded_md()
                .bg(rgb(color))
                .border_2()
                .border_color(rgb(if selected {
                    palette::TEXT
                } else {
                    palette::PANEL
                }))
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
                .child(div().invisible().child(name))
        });
        let set_brightness = move |value: u8| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.edit(cx, |d| d.function.led.brightness = value)
            })
        };
        let b = led.brightness;
        section("Status LED")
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
                            .text_color(rgb(palette::MUTED))
                            .child(format!("#{current:06x}")),
                    ),
            ))
            .child(labelled(
                "Brightness",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(button(
                        "led-down",
                        "−",
                        set_brightness(b.saturating_sub(BRIGHTNESS_STEP)),
                    ))
                    .child(div().w(px(48.)).text_center().child(format!("{b}%")))
                    .child(button(
                        "led-up",
                        "+",
                        set_brightness(b.saturating_add(BRIGHTNESS_STEP).min(100)),
                    )),
            ))
    }

    fn render_buttons(&self, draft: &ProfileSettings, cx: &Context<Self>) -> impl IntoElement {
        let rows = BUTTONS.iter().enumerate().map(|(i, name)| {
            let current = draft.button(i);
            let open = self.open_button == Some(i);
            let mut row = div().flex().flex_col().gap_2().child(
                div()
                    .id(("button-row", i))
                    .flex()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(rgb(palette::CHIP))
                    .hover(|s| s.bg(rgb(palette::CHIP_HOVER)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_button = if this.open_button == Some(i) {
                            None
                        } else {
                            Some(i)
                        };
                        cx.notify();
                    }))
                    .child(capitalize(name))
                    .child(
                        div()
                            .text_color(rgb(palette::MUTED))
                            .child(model::describe(current)),
                    ),
            );
            if open {
                let choices =
                    model::button_choices()
                        .into_iter()
                        .enumerate()
                        .map(move |(j, choice)| {
                            chip(
                                ("button-choice", i * 100 + j),
                                model::describe(choice),
                                current == choice,
                                cx.listener(move |this, _, _, cx| {
                                    this.edit(cx, |d| d.set_button(i, choice));
                                    this.open_button = None;
                                }),
                            )
                        });
                row = row.child(div().flex().flex_wrap().gap_2().pl_3().children(choices));
            }
            row
        });
        section("Buttons")
            .children(rows)
            .child(hint("Keyboard shortcuts show here but are set with the CLI for now: inzone set button side1 key:ctrl+c"))
    }

    fn render_footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let pending = self.pending();
        let count = pending.as_ref().map(|(_, f)| f.len()).unwrap_or(0);
        let status: Option<(String, u32)> = if let Some(err) = &self.error {
            Some((err.clone(), palette::ERROR))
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
                    palette::MUTED,
                ),
                Outcome::Sent { frames, saved } => (
                    format!(
                        "Sent {frames} frame(s), all acknowledged{}.",
                        if *saved { ", profile saved" } else { "" }
                    ),
                    palette::OK,
                ),
            })
        } else if count > 0 {
            Some((format!("{count} change(s) not applied"), palette::MUTED))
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
            .bg(rgb(palette::PANEL))
            .when_some(status, |d, (text, color)| {
                d.child(div().text_xs().text_color(rgb(color)).child(text))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(toggle(
                                "save-after",
                                self.save_after_apply,
                                cx.listener(|this, _, _, cx| {
                                    this.save_after_apply = !this.save_after_apply;
                                    cx.notify();
                                }),
                            ))
                            .child("Also save to onboard memory"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(button(
                                "discard",
                                "Discard",
                                cx.listener(|this, _, _, cx| this.discard(cx)),
                            ))
                            .child(
                                button(
                                    "apply",
                                    if self.device.writes_allowed() {
                                        "Apply"
                                    } else {
                                        "Preview bytes"
                                    },
                                    cx.listener(move |this, _, _, cx| {
                                        if dirty && !this.busy {
                                            this.apply(cx)
                                        }
                                    }),
                                )
                                .when(dirty, |b| b.bg(rgb(palette::ACCENT)))
                                .when(!dirty, |b| b.opacity(0.5))
                                .debug_selector(|| "apply".into()),
                            ),
                    ),
            )
    }
}

fn section(title: &str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .bg(rgb(palette::PANEL))
        .child(div().text_base().child(title.to_owned()))
}

fn labelled(label: &str, content: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(110.))
                .text_color(rgb(palette::MUTED))
                .child(label.to_owned()),
        )
        .child(content)
}

fn hint(text: &str) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(rgb(palette::MUTED))
        .child(text.to_owned())
}

fn notice(text: impl Into<SharedString>, color: u32) -> impl IntoElement {
    div()
        .p_4()
        .rounded_lg()
        .bg(rgb(palette::PANEL))
        .text_color(rgb(color))
        .child(text.into())
}

fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    let (bg, hover): (Hsla, Hsla) = if selected {
        (rgb(palette::ACCENT).into(), rgb(palette::ACCENT).into())
    } else {
        (rgb(palette::CHIP).into(), rgb(palette::CHIP_HOVER).into())
    };
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(bg)
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .on_click(on_click)
        .child(label.into())
}

fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    chip(id, label, false, on_click)
}

fn toggle(
    id: impl Into<ElementId>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    chip(id, if on { "On" } else { "Off" }, on, on_click)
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
    use gpui::{TestAppContext, VisualTestContext};
    use inzone_core::ids::Link;

    use super::*;
    use crate::device::Source;

    async fn open(
        cx: &mut TestAppContext,
        allow_writes: bool,
    ) -> (gpui::Entity<SettingsView>, VisualTestContext) {
        let device = DeviceHandle::spawn(Source::Fake(Link::Dongle), allow_writes);
        let window = cx
            .update(|cx| {
                cx.open_window(Default::default(), move |_, cx| {
                    cx.new(|cx| SettingsView::new(device, "Fake mouse".into(), cx))
                })
            })
            .await
            .unwrap();
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        let view = window.root(&mut vcx).unwrap();
        vcx.run_until_parked();
        (view, vcx)
    }

    #[gpui::test]
    async fn loads_the_active_profile_and_draws(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, false).await;
        cx.run_until_parked();
        view.read_with(&cx, |v, _| {
            assert!(v.error.is_none(), "{:?}", v.error);
            let snap = v.snapshot.as_ref().expect("loaded");
            assert_eq!(snap.slot.get(), 1);
            assert_eq!(v.draft.unwrap().function.dpi.get(), 800);
        });
    }

    #[gpui::test]
    async fn clicking_plus_then_apply_previews_the_new_dpi(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, false).await;
        click(&mut cx, "dpi-up");
        view.read_with(&cx, |v, _| {
            assert_eq!(v.draft.unwrap().function.dpi.get(), 850)
        });
        click(&mut cx, "apply");
        view.read_with(&cx, |v, _| {
            let Some(Outcome::Preview { frames, then_save }) = &v.last_outcome else {
                panic!(
                    "expected a preview, got {:?} / {:?}",
                    v.last_outcome, v.error
                );
            };
            assert_eq!(frames, &vec!["20 07 10 02 10 00".to_owned()]);
            assert!(*then_save);
        });
    }

    /// Clicks the middle of the element drawn with `selector`, which proves it
    /// was laid out and painted.
    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} was not drawn"));
        cx.simulate_click(bounds.center(), Default::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn locked_apply_shows_bytes_and_leaves_the_mouse_alone(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, false).await;
        view.update(&mut cx, |v, cx| {
            v.edit(cx, |d| d.function.dpi = Dpi::new(1200).unwrap());
            v.save_after_apply = false;
            v.apply(cx);
        });
        cx.run_until_parked();
        view.read_with(&cx, |v, _| {
            assert_eq!(
                v.last_outcome,
                Some(Outcome::Preview {
                    frames: vec!["20 07 10 02 17 00".to_owned()],
                    then_save: false,
                })
            );
            // Still the edit, still not what the mouse holds.
            assert_eq!(v.draft.unwrap().function.dpi.get(), 1200);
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

    #[gpui::test]
    async fn unlocked_apply_sends_then_rereads(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, true).await;
        view.update(&mut cx, |v, cx| {
            v.edit(cx, |d| {
                d.function.polling_rate = PollingRate::Hz4000;
                d.set_button(4, model::ButtonChoice::Off);
            });
            v.apply(cx);
        });
        cx.run_until_parked();
        view.read_with(&cx, |v, _| {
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
            assert_eq!(read_back.button(4), model::ButtonChoice::Off);
            assert!(!v.dirty());
        });
    }

    #[gpui::test]
    async fn picking_another_tab_reads_that_profile(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, false).await;
        view.update(&mut cx, |v, cx| {
            v.load(Some(ProfileSlot::new(3).unwrap()), cx)
        });
        cx.run_until_parked();
        view.read_with(&cx, |v, _| {
            assert_eq!(v.snapshot.as_ref().unwrap().slot.get(), 3);
            assert_eq!(v.draft.unwrap().function.dpi.get(), 3200);
        });
    }
}
