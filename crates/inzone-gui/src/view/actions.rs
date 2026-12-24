use super::*;

impl SettingsView {
    /// What the selected button does, and the other things it could do.
    pub(super) fn render_action(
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

    pub(super) fn render_shortcut(&self, current: ButtonChoice, cx: &Context<Self>) -> Div {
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
}
