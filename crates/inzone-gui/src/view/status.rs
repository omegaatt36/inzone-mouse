use super::*;

impl SettingsView {
    pub(super) fn battery_low(&self) -> bool {
        self.snapshot
            .as_ref()
            .and_then(|s| s.power)
            .is_some_and(|p| p.level == BatteryLevel::Low && !p.charging)
    }

    /// One line on where things stand, most pressing first.
    pub(super) fn render_status(&self, c: &Roles, cx: &Context<Self>) -> Option<AnyElement> {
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
            Some(Outcome::Sent { frames, stored }) => {
                let sent = format!("Sent {frames} frame(s), all acknowledged");
                let text = match stored {
                    Stored::Saved => format!("{sent}, profile saved."),
                    Stored::LiveOnly => {
                        format!("{sent}. Not saved, so the changes stay marked.")
                    }
                    Stored::NotPartOfIt => format!("{sent}."),
                };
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
    pub(super) fn with_way_back(&self, status: AnyElement, cx: &Context<Self>) -> AnyElement {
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
    pub(super) fn render_left_click_warning(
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
        let slot = restoring.or(self.snapshot.as_ref()?.slot)?;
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

    pub(super) fn render_footer(&self, wide: bool, cx: &Context<Self>) -> Div {
        let c = theme::roles(cx);
        let writes = self.device.writes_allowed();
        let mode = if writes {
            hint("Writes are on: Apply makes a backup and sends to the mouse. Checked on firmware 1.1.1.0 only.", c)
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
                "Without it the mouse forgets the changes when it is switched off, does not report them, and leaves the LED as it is",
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
