//! Local lighting drafts remain editable without a mouse. Hardware writes always
//! target the previously read endpoint and profile, never a guessed profile.
use super::*;
use gpui_kit::component::slider::Slider;
use std::sync::Arc;

const PRESETS: [(&str, [u8; 3]); 7] = [
    ("Teal", [83, 214, 188]),
    ("Blue", [91, 144, 242]),
    ("Pink", [238, 101, 124]),
    ("Yellow", [246, 210, 90]),
    ("White", [255, 255, 255]),
    ("Apricot", [255, 180, 120]),
    ("Cornflower", [148, 175, 255]),
];

fn color_value([r, g, b]: [u8; 3], brightness: u8) -> u32 {
    let scale = |v: u8| (u32::from(v) * u32::from(brightness.min(100)) + 50) / 100;
    (scale(r) << 16) | (scale(g) << 8) | scale(b)
}

// Cut the rim and wheel out of the original SVG once. GPUI paints the current
// color underneath, avoiding a new decoded image in the cache on every drag.
fn preview_svg() -> String {
    let svg = include_str!("../../Resources/ModelD.svg");
    // The overview can recolor the trim independently. Extract geometry by ID,
    // not by palette, and avoid repeating IDs in the generated mask.
    let mut lights = String::new();
    for line in svg
        .lines()
        .filter(|line| line.contains(r#"id="light-rim""#) || line.contains(r#"id="light-wheel""#))
    {
        if let Some((start, tail)) = line.split_once("stroke=\"")
            && let Some((_, end)) = tail.split_once('"')
        {
            lights.push_str(
                &start
                    .replace(r#"id="light-rim""#, "")
                    .replace(r#"id="light-wheel""#, "")
                    .replace("url(#wheel)", "none"),
            );
            lights.push_str("stroke=\"black\"");
            lights.push_str(end);
        }
    }
    svg.replace(
        "</defs>",
        &format!(
            r##"
        <mask id="lights" maskUnits="userSpaceOnUse" x="0" y="0" width="300" height="320">
          <rect width="300" height="320" fill="white"/>
          <g transform="rotate(24 150 160)">{lights}</g>
        </mask>
      </defs>
      <g mask="url(#lights)">
        <rect width="300" height="320" fill="#{SURFACE:06x}"/>"##
        ),
    )
    .replace("</svg>", "</g></svg>")
}

// Decode once per Studio. The same image can be reused at any brightness.
pub(super) fn light_mask(cx: &App) -> Option<Arc<RenderImage>> {
    Image::from_bytes(ImageFormat::Svg, preview_svg().into_bytes())
        .to_image_data(cx.svg_renderer())
        .ok()
}

#[derive(Clone, Copy)]
enum Channel {
    Brightness,
    Red,
    Green,
    Blue,
}

impl Channel {
    fn label(self) -> &'static str {
        match self {
            Self::Brightness => "Brightness",
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
        }
    }

    fn limit(self) -> u8 {
        if matches!(self, Self::Brightness) {
            100
        } else {
            255
        }
    }

    fn slider(self, studio: &Studio) -> &Entity<SliderState> {
        match self {
            Self::Brightness => &studio.brightness,
            Self::Red => &studio.colors[0],
            Self::Green => &studio.colors[1],
            Self::Blue => &studio.colors[2],
        }
    }

    fn value(self, draft: &LightingConfig) -> u8 {
        match self {
            Self::Brightness => draft.brightness,
            Self::Red => draft.red,
            Self::Green => draft.green,
            Self::Blue => draft.blue,
        }
    }
}

impl Studio {
    pub(super) fn lighting_pending(&self) -> bool {
        self.loaded
            && self.lighting
                != crate::engine::lighting_from_hardware(&self.snapshot.state.settings.hardware)
    }

    fn lighting_locked(&self) -> bool {
        !self.loaded || self.busy || self.service_failed
    }

    fn update_lighting_controls(
        &mut self,
        draft: LightingConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.lighting_locked() {
            return;
        }
        self.lighting = draft;
        for channel in [
            Channel::Brightness,
            Channel::Red,
            Channel::Green,
            Channel::Blue,
        ] {
            let value = f32::from(channel.value(&self.lighting));
            channel
                .slider(self)
                .update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
        cx.notify();
    }

    fn lighting_preview(&self) -> AnyElement {
        let light = &self.lighting;
        let raw = [light.red, light.green, light.blue];
        let (background, label) = if light.mode == RgbMode::Off {
            (solid_background(rgb(0x080b13)), "Lights off".to_owned())
        } else if light.mode.uses_color() {
            (
                solid_background(rgb(color_value(raw, light.brightness))),
                format!("#{:06X}", color_value(raw, 100)),
            )
        } else {
            // The firmware controls color in these modes. Show a static sample.
            (
                linear_gradient(
                    210.,
                    linear_color_stop(rgb(color_value(PRESETS[0].1, light.brightness)), 0.25),
                    linear_color_stop(rgb(color_value(PRESETS[2].1, light.brightness)), 0.80),
                ),
                light.mode.title().to_owned(),
            )
        };
        div()
            .w(px(214.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .py_4()
            .gap_2()
            .bg(rgb(SURFACE))
            .rounded(px(12.))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("Lighting preview"),
            )
            .child(
                div()
                    .w(px(195.))
                    .h(px(208.))
                    .when_some(self.light_mask.clone(), |d, image| {
                        d.bg(background)
                            .child(img(image).size_full().object_fit(ObjectFit::Contain))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(light.mode.uses_color(), |d| {
                        d.child(
                            div()
                                .size(px(14.))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(rgb(LINE))
                                .bg(rgb(color_value(raw, 100))),
                        )
                    })
                    .child(label),
            )
            .into_any_element()
    }

    fn lighting_slider(&self, channel: Channel, cx: &mut Context<Self>) -> AnyElement {
        let label = channel.label();
        let value = channel.value(&self.lighting);
        let stepper = |increase: bool, cx: &mut Context<Self>| {
            let direction = if increase { "plus" } else { "minus" };
            let verb = if increase { "Increase" } else { "Decrease" };
            let id = format!("{}-{direction}", label.to_ascii_lowercase());
            let description = format!("{verb} {} by one", label.to_ascii_lowercase());
            Button::new(SharedString::from(id))
                .compact()
                .ghost()
                .w(px(28.))
                .h(px(28.))
                .icon(if increase {
                    IconName::Plus
                } else {
                    IconName::Minus
                })
                .accessibility_label(format!("{description}, currently {value}"))
                .tooltip(description)
                .disabled(
                    self.lighting_locked()
                        || if increase {
                            value >= channel.limit()
                        } else {
                            value == 0
                        },
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut draft = this.lighting.clone();
                    let current = match channel {
                        Channel::Brightness => &mut draft.brightness,
                        Channel::Red => &mut draft.red,
                        Channel::Green => &mut draft.green,
                        Channel::Blue => &mut draft.blue,
                    };
                    *current = current
                        .saturating_add_signed(if increase { 1 } else { -1 })
                        .min(channel.limit());
                    this.update_lighting_controls(draft, window, cx);
                }))
        };
        div()
            .flex()
            .h(px(42.))
            .items_center()
            .gap_2()
            .child(div().w(px(72.)).child(label))
            .child(stepper(false, cx))
            .child(
                div().flex().flex_1().min_w_0().mx_2().child(
                    Slider::new(channel.slider(self))
                        .w_full()
                        .disabled(self.lighting_locked())
                        .bg(rgb(match channel {
                            Channel::Brightness => WARM,
                            Channel::Red => 0xed7a81,
                            Channel::Green => 0x75cb95,
                            Channel::Blue => 0x80aaf1,
                        })),
                ),
            )
            .child(stepper(true, cx))
            .child(
                div()
                    .w(px(43.))
                    .text_right()
                    .font_weight(FontWeight::MEDIUM)
                    .child(if matches!(channel, Channel::Brightness) {
                        format!("{value}%")
                    } else {
                        value.to_string()
                    }),
            )
            .into_any_element()
    }

    fn color_choices(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut choices = div()
            .flex()
            .items_center()
            .h(px(48.))
            .gap_2()
            .child(div().flex_1().child("Presets"));
        for (i, (name, color)) in PRESETS.into_iter().enumerate() {
            let selected = color == [self.lighting.red, self.lighting.green, self.lighting.blue];
            choices = choices.child(
                Button::new(SharedString::from(format!("swatch-{i}")))
                    .ghost()
                    .p_0()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded_full()
                    .accessibility_label(format!("Set color to {name}"))
                    .tooltip(format!("{name}  #{:06X}", color_value(color, 100)))
                    .toggled(selected)
                    .disabled(self.lighting_locked())
                    .child(
                        div()
                            .size(px(26.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgb(color_value(color, 100)))
                            .when(selected, |d| {
                                d.child(Icon::new(IconName::Check).size_4().text_color(rgb(BASE)))
                            }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let [red, green, blue] = color;
                        this.update_lighting_controls(
                            LightingConfig {
                                red,
                                green,
                                blue,
                                ..this.lighting.clone()
                            },
                            window,
                            cx,
                        );
                    })),
            );
        }
        choices.into_any_element()
    }

    pub(super) fn lighting_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let selected = self.lighting.mode;
        let busy = self.lighting_locked();
        let pending = self.lighting_pending();
        let picker = Button::new("lighting-effect")
            .label(selected.title())
            .dropdown_caret(true)
            .accessibility_label(format!("Lighting effect, {}", selected.title()))
            .w(px(198.))
            .disabled(busy)
            .dropdown_menu(move |mut menu, _, _| {
                for mode in RgbMode::ALL {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(mode.title())
                            .checked(mode == selected)
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    if !this.lighting_locked() {
                                        this.lighting.mode = mode;
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                menu
            });
        let mut controls = div()
            .flex()
            .flex_1()
            .min_w_0()
            .flex_col()
            .child(row("Effect", picker.into_any_element()));
        if selected.uses_speed() {
            controls = controls.child(row(
                "Timing",
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("speed-minus")
                            .icon(IconName::Minus)
                            .accessibility_label("Decrease timing")
                            .tooltip("Decrease timing")
                            .disabled(busy || self.lighting.speed <= 1)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lighting.speed = this.lighting.speed.saturating_sub(1).max(1);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .w(px(40.))
                            .text_center()
                            .child(self.lighting.speed.to_string()),
                    )
                    .child(
                        Button::new("speed-plus")
                            .icon(IconName::Plus)
                            .accessibility_label("Increase timing")
                            .tooltip("Increase timing")
                            .disabled(busy || self.lighting.speed >= 20)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lighting.speed = this.lighting.speed.saturating_add(1).min(20);
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            ));
        }
        if selected != RgbMode::Off {
            controls = controls.child(self.lighting_slider(Channel::Brightness, cx));
        }
        if selected.uses_color() {
            controls = controls.child(self.color_choices(cx));
            for channel in [Channel::Red, Channel::Green, Channel::Blue] {
                controls = controls.child(self.lighting_slider(channel, cx));
            }
        } else {
            controls = controls.child(div().pt_3().text_color(rgb(MUTED)).child(
                if selected == RgbMode::Off {
                    "Applying turns the lights off and keeps the draft color and brightness."
                } else {
                    "The mouse changes colors automatically. The preview shows one frame."
                },
            ));
        }

        let target = self
            .snapshot
            .mouse_target()
            .filter(|_| self.snapshot.mouse_writable());
        let connected = self.snapshot.mouse_connected();
        let message = match target {
            Some((_, profile)) => {
                format!("Glorious Model D- Wireless  ·  Onboard profile {profile}")
            }
            None if connected => {
                "Wake the mouse and read its active profile before applying.".to_owned()
            }
            None => "Connect the mouse to apply lighting.".to_owned(),
        };
        div().flex().flex_col().gap_4()
            .child(title("Mouse lighting", if self.snapshot.preview {
                "Preview an effect here. The physical mouse will not change."
            } else {
                "Save a draft on this Mac or apply the effect to the mouse."
            }))
            .child(div().flex().gap_5().child(self.lighting_preview()).child(controls))
            .child(div().border_t_1().border_color(rgb(LINE)).pt_3().flex().flex_col().gap_2()
                .child(div().flex().items_center().gap_3()
                    .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(message))
                    .when(connected && target.is_none(), |d| d.child(
                        Button::new("lighting-read-mouse").label("Read mouse").icon(IconName::RefreshCw)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.send(Command::ReadMouse, "Reading mouse settings", cx))))))
                .when(target.is_some() && !self.snapshot.preview, |d| d.child(div().text_sm().text_color(rgb(MUTED))
                    .child("Check the mouse after applying. It can’t report its lighting settings.")))
                .child(div().flex().gap_3().items_center()
                    .child(Button::new("discard-lighting").label("Discard changes").disabled(busy || !pending)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.update_lighting_controls(crate::engine::lighting_from_hardware(&this.snapshot.state.settings.hardware), window, cx);
                        })))
                    .child(div().flex_1())
                    .child(Button::new("save-lighting-draft").label(if self.snapshot.preview {"Save in preview"} else {"Save on Mac"}).icon(IconName::Save)
                        .disabled(busy || !pending)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.send(Command::SaveLighting(this.lighting.clone()), "Saving lighting draft", cx)
                        })))
                    .child(Button::new("apply-lighting").primary().label(if self.snapshot.preview {"Try effect"}else{"Apply lighting"}).icon(IconName::Check)
                        .disabled(busy || target.is_none())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.lighting_locked() && target.is_some() && this.snapshot.mouse_writable()
                                && this.snapshot.mouse_target() == target {
                                this.send(Command::Lighting(target, this.lighting.clone()), "Applying mouse lighting", cx);
                            }
                        })))))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{color_value, preview_svg};
    #[test]
    fn preview_tints_only_the_wheel_and_rim() {
        let svg = preview_svg();
        let mask = svg
            .split_once("<mask ")
            .unwrap()
            .1
            .split_once("</mask>")
            .unwrap()
            .0;
        assert_eq!(mask.matches("stroke=\"black\"").count(), 2);
        assert!(!mask.contains("url(#wheel)"));
        assert_eq!(color_value([255, 10, 40], 50), 0x800514);
        assert_eq!(color_value([255, 255, 255], 0), 0);
        assert_eq!(color_value([0, 255, 13], 100), 0x00ff0d);
    }
}
