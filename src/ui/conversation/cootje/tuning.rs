use serde_json::{Map, Value};
use std::ops::RangeInclusive;

pub(in crate::ui) const RAIN_SETTING: &str = "cootje_rain";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum RainKnob {
    TracerChance,
    TracerTrail,
    Speed,
    DropLength,
    Linger,
    SkyBrightness,
    MascotBrightness,
}

impl RainKnob {
    pub(in crate::ui) const ALL: [Self; 7] = [
        Self::TracerChance,
        Self::TracerTrail,
        Self::Speed,
        Self::DropLength,
        Self::Linger,
        Self::SkyBrightness,
        Self::MascotBrightness,
    ];

    fn ix(self) -> usize {
        match self {
            Self::TracerChance => 0,
            Self::TracerTrail => 1,
            Self::Speed => 2,
            Self::DropLength => 3,
            Self::Linger => 4,
            Self::SkyBrightness => 5,
            Self::MascotBrightness => 6,
        }
    }

    fn stored_as(self) -> &'static str {
        match self {
            Self::TracerChance => "tracer_chance",
            Self::TracerTrail => "tracer_trail",
            Self::Speed => "speed",
            Self::DropLength => "drop_length",
            Self::Linger => "linger",
            Self::SkyBrightness => "sky_brightness",
            Self::MascotBrightness => "mascot_brightness",
        }
    }

    pub(in crate::ui) fn field(self) -> &'static str {
        match self {
            Self::TracerChance => "rain_tracer_chance",
            Self::TracerTrail => "rain_tracer_trail",
            Self::Speed => "rain_speed",
            Self::DropLength => "rain_drop_length",
            Self::Linger => "rain_linger",
            Self::SkyBrightness => "rain_sky_brightness",
            Self::MascotBrightness => "rain_mascot_brightness",
        }
    }

    pub(in crate::ui) fn of_field(field: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|knob| knob.field() == field)
    }

    pub(in crate::ui) fn label(self) -> &'static str {
        match self {
            Self::TracerChance => "Outline tracing chance (%)",
            Self::TracerTrail => "Tracer trail (cells)",
            Self::Speed => "Rain speed (%)",
            Self::DropLength => "Drop length (%)",
            Self::Linger => "Linger on COOTJE (× drop length)",
            Self::SkyBrightness => "Open-sky brightness (%)",
            Self::MascotBrightness => "COOTJE between drops (%)",
        }
    }

    pub(in crate::ui) fn description(self) -> &'static str {
        match self {
            Self::TracerChance => {
                "Share of COOTJE's columns whose drop runs along an outline instead of falling straight. 0 turns tracing off."
            }
            Self::TracerTrail => "How many cells the glowing trail behind a tracing drop covers.",
            Self::Speed => "How fast drops fall, relative to the default.",
            Self::DropLength => "How long each falling drop is, relative to the default.",
            Self::Linger => "How long code stays lit on COOTJE after a drop has passed.",
            Self::SkyBrightness => "How bright rain shows away from COOTJE.",
            Self::MascotBrightness => "How bright COOTJE stays where no code lingers.",
        }
    }

    pub(in crate::ui) fn range(self) -> RangeInclusive<f64> {
        match self {
            Self::TracerChance => 0. ..=25.,
            Self::TracerTrail => 1. ..=40.,
            Self::Speed => 10. ..=400.,
            Self::DropLength => 25. ..=400.,
            Self::Linger => 1. ..=10.,
            Self::SkyBrightness | Self::MascotBrightness => 0. ..=100.,
        }
    }

    pub(in crate::ui) fn step(self) -> f64 {
        match self {
            Self::TracerChance => 0.1,
            Self::TracerTrail | Self::Linger => 1.,
            Self::Speed | Self::DropLength | Self::SkyBrightness | Self::MascotBrightness => 5.,
        }
    }

    pub(in crate::ui) fn whole(self) -> bool {
        match self {
            Self::TracerChance => false,
            Self::TracerTrail
            | Self::Speed
            | Self::DropLength
            | Self::Linger
            | Self::SkyBrightness
            | Self::MascotBrightness => true,
        }
    }

    pub(in crate::ui) fn default_value(self) -> f64 {
        match self {
            Self::TracerChance => 2.8,
            Self::TracerTrail => 12.,
            Self::Speed | Self::DropLength => 100.,
            Self::Linger => 4.,
            Self::SkyBrightness => 39.,
            Self::MascotBrightness => 63.,
        }
    }

    pub(in crate::ui) fn shown(self, value: f64) -> String {
        if self.whole() {
            format!("{value:.0}")
        } else {
            format!("{value:.1}")
        }
    }

    pub(in crate::ui) fn parse(self, text: &str) -> Result<f64, String> {
        let range = self.range();
        let limits = format!(
            "{} takes {} to {}",
            self.label(),
            self.shown(*range.start()),
            self.shown(*range.end())
        );
        let value: f64 = text
            .trim()
            .parse()
            .ok()
            .filter(|value: &f64| value.is_finite())
            .ok_or_else(|| format!("Enter a number. {limits}."))?;
        if !range.contains(&value) {
            return Err(format!("{limits}."));
        }
        if self.whole() && value.fract() != 0. {
            return Err(format!("Enter a whole number. {limits}."));
        }
        Ok(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct Rain {
    values: [f64; RainKnob::ALL.len()],
}

impl Default for Rain {
    fn default() -> Self {
        Self {
            values: RainKnob::ALL.map(RainKnob::default_value),
        }
    }
}

impl Rain {
    pub(in crate::ui) fn from_setting(value: Option<&Value>) -> Self {
        let mut rain = Self::default();
        for knob in RainKnob::ALL {
            if let Some(value) = value
                .and_then(|value| value.get(knob.stored_as()))
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite())
            {
                let range = knob.range();
                let value = value.clamp(*range.start(), *range.end());
                rain.values[knob.ix()] = if knob.whole() { value.round() } else { value };
            }
        }
        rain
    }

    pub(in crate::ui) fn to_setting(self) -> Value {
        Value::Object(
            RainKnob::ALL
                .into_iter()
                .map(|knob| (knob.stored_as().to_owned(), Value::from(self.get(knob))))
                .collect::<Map<_, _>>(),
        )
    }

    pub(in crate::ui) fn get(self, knob: RainKnob) -> f64 {
        self.values[knob.ix()]
    }

    pub(in crate::ui) fn with(mut self, knob: RainKnob, value: f64) -> Self {
        self.values[knob.ix()] = value;
        self
    }

    fn whole(self, knob: RainKnob) -> u64 {
        self.get(knob).round().max(0.) as u64
    }

    pub(super) fn tracers(self, width: usize) -> usize {
        let chance = self.get(RainKnob::TracerChance);
        if chance <= 0. {
            return 0;
        }
        ((width as f64 * chance / 100.).floor() as usize).max(1)
    }

    pub(super) fn trail(self) -> usize {
        self.whole(RainKnob::TracerTrail).max(1) as usize
    }

    pub(super) fn speed(self, base: u64) -> u64 {
        base * self.whole(RainKnob::Speed) / 100
    }

    pub(super) fn length(self, base: u64) -> u64 {
        (base * self.whole(RainKnob::DropLength) / 100).max(1)
    }

    pub(super) fn linger(self) -> u64 {
        self.whole(RainKnob::Linger).max(1)
    }

    pub(super) fn open_sky(self) -> u32 {
        self.whole(RainKnob::SkyBrightness).min(100) as u32 * 255 / 100
    }

    pub(super) fn ghost(self) -> u32 {
        self.whole(RainKnob::MascotBrightness).min(100) as u32 * 255 / 100
    }
}

#[cfg(test)]
mod tests {
    use super::{Rain, RainKnob};
    use serde_json::json;

    #[test]
    fn defaults_keep_the_rain_as_it_was_tuned() {
        let rain = Rain::default();
        assert_eq!(rain.trail(), 12);
        assert_eq!(rain.speed(256), 256);
        assert_eq!(rain.length(6), 6);
        assert_eq!(rain.linger(), 4);
        assert_eq!((rain.open_sky(), rain.ghost()), (99, 160));
        for (width, tracers) in [(20, 1), (72, 2), (120, 3), (150, 4)] {
            assert_eq!(rain.tracers(width), tracers, "{width} columns");
        }
        for knob in RainKnob::ALL {
            assert!(knob.range().contains(&knob.default_value()), "{knob:?}");
            assert_eq!(
                knob.parse(&knob.shown(knob.default_value())),
                Ok(knob.default_value())
            );
            assert_eq!(RainKnob::of_field(knob.field()), Some(knob));
        }
    }

    #[test]
    fn a_saved_setting_round_trips_and_bad_values_fall_back() {
        let tuned = Rain::default()
            .with(RainKnob::TracerChance, 12.5)
            .with(RainKnob::Speed, 250.);
        assert_eq!(Rain::from_setting(Some(&tuned.to_setting())), tuned);
        assert_eq!(Rain::from_setting(None), Rain::default());

        let odd = Rain::from_setting(Some(&json!({
            "tracer_chance": 900,
            "tracer_trail": 6.6,
            "speed": "fast",
            "linger": -3,
        })));
        assert_eq!(odd.get(RainKnob::TracerChance), 25.);
        assert_eq!(odd.trail(), 7);
        assert_eq!(odd.get(RainKnob::Speed), 100.);
        assert_eq!(odd.linger(), 1);
    }

    #[test]
    fn zero_chance_turns_tracing_off_and_more_chance_means_more_tracers() {
        let chance = |value| Rain::default().with(RainKnob::TracerChance, value);
        assert_eq!(chance(0.).tracers(200), 0);
        assert_eq!(chance(0.1).tracers(20), 1, "any chance shows one tracer");
        assert!(chance(10.).tracers(200) > Rain::default().tracers(200));
    }

    #[test]
    fn typed_values_are_checked_against_each_knobs_range() {
        assert_eq!(RainKnob::TracerChance.parse(" 4.5 "), Ok(4.5));
        assert_eq!(
            RainKnob::TracerChance.parse("30"),
            Err("Outline tracing chance (%) takes 0.0 to 25.0.".to_owned())
        );
        assert_eq!(
            RainKnob::Speed.parse("fast"),
            Err("Enter a number. Rain speed (%) takes 10 to 400.".to_owned())
        );
        assert_eq!(
            RainKnob::TracerTrail.parse("2.5"),
            Err("Enter a whole number. Tracer trail (cells) takes 1 to 40.".to_owned())
        );
        assert!(RainKnob::Linger.parse("NaN").is_err());
    }
}
