use super::*;

impl SettingsView {
    pub(super) fn render_wide(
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

    pub(super) fn render_narrow(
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
}
