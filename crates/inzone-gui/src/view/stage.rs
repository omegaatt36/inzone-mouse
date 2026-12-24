use super::*;

impl SettingsView {
    /// The colours of a button's entry.
    pub(super) fn button_colors(&self, i: usize, draft: &ProfileSettings, c: &Roles) -> Entry {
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

    pub(super) fn set_hovered(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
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

    pub(super) fn set_pressed(&mut self, button: MouseButton, down: bool, cx: &mut Context<Self>) {
        if let Some(i) = mouse_button_index(button) {
            if self.pressed[i] != down {
                self.pressed[i] = down;
                cx.notify();
            }
        }
    }

    pub(super) fn button_pending(&self, i: usize, draft: &ProfileSettings) -> bool {
        self.settings()
            .is_some_and(|s| s.button(i) != draft.button(i))
    }

    pub(super) fn button_a11y_label(&self, i: usize, draft: &ProfileSettings) -> SharedString {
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

    pub(super) fn look(&self, snap: &Snapshot, draft: &ProfileSettings, c: &Roles) -> Look {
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

    pub(super) fn disconnected_look(&self, snap: &Snapshot, c: &Roles) -> Look {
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

    pub(super) fn stage_layout(&self, viewport: Size<Pixels>) -> StageLayout {
        // The real size is only known once the frame is laid out; the first
        // frame uses a guess.
        let guess = size(
            viewport.width - px(settings_width(viewport)),
            viewport.height - px(304.),
        );
        StageLayout::new(self.stage.unwrap_or(guess), self.camera)
    }

    pub(super) fn picture_button(&self, at: Point<Pixels>, cx: &Context<Self>) -> Option<usize> {
        let b = self.portrait_bounds;
        self.portrait.read(cx).button_at(
            (at.x - b.origin.x) / b.size.width.max(px(1.)),
            (at.y - b.origin.y) / b.size.height.max(px(1.)),
        )
    }

    pub(super) fn turn_by(&mut self, yaw: f32, pitch: f32, cx: &mut Context<Self>) {
        self.camera = picture::turned(self.camera, yaw, pitch);
        cx.notify();
    }

    pub(super) fn drag_picture(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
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

    pub(super) fn let_picture_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn render_picture(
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
    pub(super) fn render_stage(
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
}
