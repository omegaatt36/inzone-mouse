use super::*;

impl SettingsView {
    pub(super) fn render_sensor(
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
}
