use super::*;

impl SettingsView {
    pub(super) fn render_unreachable(&self, cx: &Context<Self>) -> Div {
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

    pub(super) fn render_header(&self, snap: &Snapshot, wide: bool, cx: &mut Context<Self>) -> Div {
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
        let info = snap.info.as_ref();
        let dongle_fw = info.filter(|_| snap.link == Some(Link::Dongle)).map(|i| {
            format!(
                "dongle fw {} / {}",
                i.usb_dongle_firmware, i.rf_dongle_firmware
            )
        });
        let summary = [Some(format!("{} over {link}", self.source_label)), power];
        let details = [
            (!snap.path.is_empty() && snap.path != "fake").then(|| snap.path.clone()),
            info.map(|i| format!("firmware {}", i.firmware)),
            dongle_fw,
        ];
        let line = |facts: &[Option<String>]| {
            let facts: Vec<_> = facts.iter().flatten().map(String::as_str).collect();
            facts.join(" · ")
        };
        let details = line(&details);
        let fnatic = snap.model() == Model::Fnatic;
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
                    .when(!details.is_empty(), |d| {
                        d.child(info_tip("tip-device", details))
                    })
                    .when(fnatic, |d| {
                        d.child(
                            Tag::custom(c.pending_fill, c.pending_text, c.pending)
                                .child("Fnatic Edition"),
                        )
                    }),
            )
            .child(
                hint(line(&summary), &c)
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
                let slot = this.snapshot.as_ref().and_then(|s| s.slot);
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

    pub(super) fn render_profiles(&self, snap: &Snapshot, cx: &mut Context<Self>) -> Div {
        let c = *theme::roles(cx);
        let active = snap.active_profile();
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
            let selected = Some(slot) == shown;
            let unsaved = self.profile_dirty(i);
            let mut a11y_label = label.clone();
            if Some(n) == active {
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
                .when(Some(n) == active, |b| {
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
            .when_some(shown.filter(|s| Some(s.get()) != active), |d, shown| {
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

    pub(super) fn render_profile_meta(
        &self,
        snap: &Snapshot,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = *theme::roles(cx);
        let (Some(base), Some(meta), Some(slot)) = (self.base_meta(), self.draft_meta(), snap.slot)
        else {
            return div();
        };
        let is_active = snap.active_profile() == Some(slot.get());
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
                format!("Profile {}", slot.get()),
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
}
