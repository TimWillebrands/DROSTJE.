use super::{SurfaceContent, fields::field_error};
use crate::app::AppState;
use crate::ui::conversation::{CORNER_COOTJE_SETTING, RAIN_SETTING, Rain, RainKnob};
use gpui_kit::{
    component::{
        Disableable, Sizable,
        button::Button,
        setting::{SettingField, SettingGroup, SettingItem},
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
            .description("COOTJE on the welcome screen and in Conversations. Code rain appears before the first message; reduced motion holds COOTJE still without rain.")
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
        cx.notify();
    }
}

#[cfg(all(test, feature = "runtime-qa"))]
#[path = "rain_ui_tests.rs"]
mod ui_tests;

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
