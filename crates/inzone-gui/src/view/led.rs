use super::*;

impl SettingsView {
    pub(super) fn render_led(
        &self,
        draft: &ProfileSettings,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Div {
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
}
