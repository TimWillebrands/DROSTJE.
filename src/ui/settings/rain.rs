use super::{Field, SurfaceContent, fields::field_error};
use crate::app::AppState;
use crate::ui::conversation::{CORNER_COOTJE_SETTING, RAIN_SETTING, Rain, RainKnob};
use gpui_kit::{
    component::{
        Disableable, Sizable,
        button::Button,
        setting::{SettingField, SettingGroup, SettingItem},
        slider::{SliderEvent, SliderState},
    },
    *,
};

pub(super) fn saved_rain(state: &AppState) -> Rain {
    Rain::from_setting(state.snapshot.settings.get(RAIN_SETTING))
}

pub(super) fn rain_field_description(knob: RainKnob) -> String {
    format!(
        "{} Default {}.",
        knob.description(),
        knob.shown(knob.default_value())
    )
}

pub(super) fn typed_rain(mut typed: impl FnMut(RainKnob) -> String) -> anyhow::Result<Rain> {
    RainKnob::ALL
        .into_iter()
        .try_fold(Rain::default(), |rain, knob| {
            knob.parse(&typed(knob))
                .map(|value| rain.with(knob, value))
                .map_err(|message| field_error(knob.field(), message))
        })
}

impl SurfaceContent {
    pub(super) fn bind_rain_slider(
        field: &Field,
        slider: &Entity<SliderState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        let knob = RainKnob::of_field(field.key).expect("Only rain fields use sliders");
        let input = field.input.clone();
        let from_slider = cx.subscribe_in(
            slider,
            window,
            move |surface, _, event: &SliderEvent, window, cx| {
                if let SliderEvent::Change(value) = event {
                    input.update(cx, |input, cx| {
                        input.set_value(knob.shown(value.start() as f64), window, cx)
                    });
                    surface.clear_field_error(knob.field(), cx);
                }
            },
        );
        let slider = slider.clone();
        let from_input = cx.observe_in(&field.input, window, move |_, input, window, cx| {
            if let Ok(value) = knob.parse(&input.read(cx).value())
                && slider.read(cx).value().start() != value as f32
            {
                slider.update(cx, |slider, cx| slider.set_value(value as f32, window, cx));
            }
        });
        [from_slider, from_input]
    }

    pub(super) fn rain_group(
        &self,
        state: &AppState,
        readonly: bool,
        owner: &WeakEntity<SurfaceContent>,
    ) -> SettingGroup {
        let fields: Vec<_> = std::iter::once(CORNER_COOTJE_SETTING)
            .chain(RainKnob::ALL.map(RainKnob::field))
            .collect();
        let restore = owner.clone();
        self.group("Rain", &fields, readonly, state, owner)
            .description("Full-size COOTJE dims in inactive Conversations. Reduced motion keeps COOTJE still and stops the rain.")
            .item(
                SettingItem::new(
                    "Defaults",
                    SettingField::render(move |options, _, _| {
                        let restore = restore.clone();
                        Button::new("restore-rain-defaults")
                            .small()
                            .label("Fill in defaults")
                            .disabled(options.is_disabled())
                            .on_click(move |_, window, cx| {
                                let _ = restore.update(cx, |surface, cx| {
                                    surface.fill_in_rain_defaults(window, cx)
                                });
                            })
                    }),
                )
                .description("Puts the default values in the fields above. Save keeps them.")
                .keywords(["rain", "cootje", "defaults", "reset"])
                .disabled(readonly),
            )
    }

    fn fill_in_rain_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(select) = self.select(CORNER_COOTJE_SETTING) {
            select.update(cx, |select, cx| {
                select.set_selected_value(&"on".to_owned(), window, cx)
            });
        }
        for knob in RainKnob::ALL {
            if let Some(field) = self.fields.iter().find(|field| field.key == knob.field()) {
                field.input.update(cx, |input, cx| {
                    input.set_value(knob.shown(knob.default_value()), window, cx)
                });
            }
        }
        if self.error_field.and_then(RainKnob::of_field).is_some() {
            self.clear_error(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{rain_field_description, typed_rain};
    use crate::ui::conversation::{Rain, RainKnob};
    use crate::ui::settings::fields::FieldError;

    #[test]
    fn typed_rain_values_become_the_saved_rain() {
        let shown = |knob: RainKnob| knob.shown(knob.default_value());
        assert_eq!(typed_rain(shown).unwrap(), Rain::default());

        let tuned = typed_rain(|knob| match knob {
            RainKnob::TracerChance => "12.5".into(),
            knob => shown(knob),
        })
        .unwrap();
        assert_eq!(tuned.get(RainKnob::TracerChance), 12.5);
    }

    #[test]
    fn an_out_of_range_value_points_at_its_own_field() {
        let error = typed_rain(|knob| match knob {
            RainKnob::Speed => "1000".into(),
            knob => knob.shown(knob.default_value()),
        })
        .unwrap_err();
        let field = error.downcast_ref::<FieldError>().expect("a field error");
        assert_eq!(field.key, "rain_speed");
        assert_eq!(error.to_string(), "Rain speed (%) takes 10 to 400.");
    }

    #[test]
    fn each_field_says_its_default() {
        for knob in RainKnob::ALL {
            let default = knob.shown(knob.default_value());
            assert!(rain_field_description(knob).ends_with(&format!("Default {default}.")));
        }
    }
}
