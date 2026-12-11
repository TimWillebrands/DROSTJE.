use super::{
    drip::drip,
    edges::Edges,
    field::Touch,
    poses::{Poses, Shot},
    rain::{self, Fall},
    tracers,
    tuning::Rain,
};
use std::ops::Range;

const LIFT: u32 = 190;
const HOT_ABOVE: u32 = 170;
const RIM: u32 = 150;
const FAINTEST: u32 = 10;
const FIGURE_SHARE: f32 = 0.86;
const FEWEST_ROWS: usize = 18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Polarity {
    BrightOnDark,
    InkOnPaper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ink {
    pub(super) glyph: u8,
    pub(super) white: u8,
    pub(super) strength: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Figure {
    left: usize,
    top: usize,
    columns: usize,
    rows: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stage {
    pub(super) columns: usize,
    pub(super) rows: usize,
    figure: Option<Figure>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Shade {
    glow: u8,
    cover: u8,
    covered: u8,
    pale: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Plate {
    stage: Stage,
    shades: Vec<Shade>,
    edges: Edges,
}

impl Polarity {
    fn floor(self) -> u32 {
        match self {
            Self::BrightOnDark => 46,
            Self::InkOnPaper => 16,
        }
    }

    fn glow(self, touch: Touch) -> u32 {
        let (covered, lit) = (u32::from(touch.covered), u32::from(touch.lit));
        let level = match self {
            Self::BrightOnDark => lit,
            Self::InkOnPaper => covered.saturating_sub(lit),
        };
        let surface = (self.floor() * covered + (255 - self.floor()) * level) / 255;
        let lifted = surface + surface * (255 - surface) / 255 * LIFT / 255;
        lifted.max(u32::from(touch.rim) * RIM / 255)
    }
}

impl Shade {
    pub(super) fn of(touch: Touch, polarity: Polarity) -> Self {
        Self {
            glow: polarity.glow(touch).min(255) as u8,
            cover: touch.covered.max(touch.rim),
            covered: touch.covered,
            pale: touch.pale,
        }
    }
}

pub(super) fn held(shade: Shade) -> Option<(u8, u8)> {
    (u32::from(shade.glow) >= FAINTEST).then_some((shade.glow, shade.pale))
}

pub(super) fn lit(shade: Shade, fall: Fall, gain: u8, tuning: Rain) -> Option<(u8, u8)> {
    let ghost = tuning.ghost();
    let gain = u32::from(gain);
    let (open, lingering) = (
        u32::from(fall.open) * gain / 255,
        u32::from(fall.lingering) * gain / 255,
    );
    let cover = u32::from(shade.cover);
    let sky = open * tuning.open_sky() / 255 * (255 - cover) / 255;
    let figure = u32::from(shade.glow) * (ghost + (255 - ghost) * lingering / 255) / 255;
    if fall.head && gain > 0 {
        let flash = (160 + cover * 95 / 255) * gain / 255;
        return Some((flash.max(sky + figure).min(255) as u8, 255));
    }
    let strength = (sky + figure).min(255);
    let hot = (lingering * u32::from(shade.covered) / 255).saturating_sub(HOT_ABOVE) * 2;
    (strength >= FAINTEST).then_some((
        strength as u8,
        hot.max(u32::from(shade.pale)).min(255) as u8,
    ))
}

pub(super) fn runoff(
    columns: usize,
    rows: usize,
    stopped: u64,
    tick: u64,
    tuning: Rain,
    gain: u8,
    mut put: impl FnMut(usize, usize, Ink),
) -> bool {
    let mut visible = false;
    for column in 0..columns {
        for (row, fall) in rain::runoff(column, rows, stopped, tick, tuning) {
            if let Some((strength, white)) = lit(Shade::default(), fall, gain, tuning) {
                put(
                    column,
                    row,
                    Ink {
                        glyph: rain::glyph(column, row, tick, strength),
                        white,
                        strength,
                    },
                );
                visible = true;
            }
        }
    }
    visible
}

impl Stage {
    pub(super) fn new(
        columns: usize,
        rows: usize,
        cell_aspect: f32,
        upper_share: Option<f32>,
    ) -> Self {
        let region = upper_share.map_or(rows, |share| (rows as f32 * share.clamp(0., 1.)) as usize);
        let tallest = (region as f32 * FIGURE_SHARE) as usize;
        let widest = (columns as f32 * FIGURE_SHARE * cell_aspect) as usize;
        let figure_rows = tallest.min(widest);
        let figure_columns = (figure_rows as f32 / cell_aspect.max(0.1)).round() as usize;
        let fits = cell_aspect > 0. && figure_rows >= FEWEST_ROWS && figure_columns <= columns;
        Self {
            columns,
            rows,
            figure: fits.then(|| Figure {
                left: (columns - figure_columns) / 2,
                top: (region - figure_rows) / 2,
                columns: figure_columns,
                rows: figure_rows,
            }),
        }
    }

    #[cfg(test)]
    fn figure_cells(self) -> Option<(usize, usize, usize, usize)> {
        self.figure
            .map(|figure| (figure.left, figure.top, figure.columns, figure.rows))
    }

    fn relief(self, poses: &Poses, shot: Shot) -> Vec<Touch> {
        let mut relief = vec![Touch::default(); self.columns * self.rows];
        let Some(figure) = self.figure else {
            return relief;
        };
        for row in figure.top..(figure.top + figure.rows).min(self.rows) {
            let v = (row - figure.top) as f32 / figure.rows as f32 + 0.5 / figure.rows as f32;
            for column in figure.left..(figure.left + figure.columns).min(self.columns) {
                let u = (column - figure.left) as f32 / figure.columns as f32
                    + 0.5 / figure.columns as f32;
                let weight = drip(u, v);
                if weight > 0 {
                    relief[row * self.columns + column] =
                        Touch::default().mix(poses.touch(shot, u, v), weight);
                }
            }
        }
        relief
    }

    fn span(self) -> Range<usize> {
        self.figure.map_or(0..0, |figure| {
            figure.left..(figure.left + figure.columns).min(self.columns)
        })
    }

    pub(super) fn plate(self, poses: &Poses, shot: Shot, polarity: Polarity) -> Plate {
        let relief = self.relief(poses, shot);
        let signal: Vec<u8> = relief.iter().map(|&touch| edge_signal(touch)).collect();
        Plate {
            stage: self,
            edges: Edges::detect(&signal, self.columns, self.rows),
            shades: relief
                .into_iter()
                .map(|touch| Shade::of(touch, polarity))
                .collect(),
        }
    }
}

impl Plate {
    fn sparks(&self, tick: u64, tuning: Rain) -> Vec<(usize, (u8, u8))> {
        let stage = self.stage;
        let trail = tuning.trail();
        let mut sparks: Vec<(usize, (u8, u8))> =
            tracers::trails(&self.edges, stage.span(), stage.rows, tick, tuning)
                .into_iter()
                .flat_map(|cells| {
                    cells
                        .into_iter()
                        .rev()
                        .enumerate()
                        .map(move |(age, (column, row))| {
                            (column * stage.rows + row, spark_at(age, trail))
                        })
                })
                .collect();
        sparks.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        sparks.dedup_by_key(|spark| spark.0);
        sparks
    }

    pub(super) fn figure(&self, tick: u64, mut put: impl FnMut(usize, usize, Ink)) {
        let columns = self.stage.columns;
        for (ix, &shade) in self.shades.iter().enumerate() {
            let (column, row) = (ix % columns, ix / columns);
            if let Some((strength, white)) = held(shade) {
                let glyph = rain::glyph(column, row, tick, strength);
                put(
                    column,
                    row,
                    Ink {
                        glyph,
                        white,
                        strength,
                    },
                );
            }
        }
    }

    pub(super) fn rain(
        &self,
        tick: u64,
        gain: u8,
        tuning: Rain,
        mut put: impl FnMut(usize, usize, Ink),
    ) {
        let Stage { columns, rows, .. } = self.stage;
        let sparks = self.sparks(tick, tuning);
        let mut next_spark = sparks.iter().peekable();
        for column in 0..columns {
            let streams = rain::streams(column, rows, tick, tuning);
            for row in 0..rows {
                let spark = next_spark
                    .next_if(|&&(ix, _)| ix == column * rows + row)
                    .map_or((0, 0), |&(_, spark)| spark);
                let fall = rain::fall(&streams, row);
                let drop = lit(self.shades[row * columns + column], fall, gain, tuning);
                if let Some((strength, white)) = sparkle(drop, spark, gain) {
                    let glyph = rain::glyph(column, row, tick, strength);
                    put(
                        column,
                        row,
                        Ink {
                            glyph,
                            white,
                            strength,
                        },
                    );
                }
            }
        }
    }
}

fn edge_signal(touch: Touch) -> u8 {
    (u32::from(touch.covered) * (77 + u32::from(touch.lit) * 178 / 255) / 255) as u8
}

fn spark_at(age: usize, trail: usize) -> (u8, u8) {
    if age == 0 {
        return (255, 255);
    }
    let trail = trail.max(1) as u32;
    let left = trail.saturating_sub(age as u32);
    ((40 + 200 * left / trail) as u8, (220 * left / trail) as u8)
}

fn sparkle(drop: Option<(u8, u8)>, (spark, hot): (u8, u8), gain: u8) -> Option<(u8, u8)> {
    let scale = |value: u8| (u32::from(value) * u32::from(gain) / 255) as u8;
    let (spark, hot) = (scale(spark), scale(hot));
    match drop {
        Some((strength, white)) => Some((strength.max(spark), white.max(hot))),
        None => (u32::from(spark) >= FAINTEST).then_some((spark, hot)),
    }
}

#[cfg(test)]
mod tests {
    use super::{FAINTEST, FEWEST_ROWS, Polarity, Rain, Shade, Stage, edge_signal, held, sparkle};
    use crate::ui::conversation::cootje::{
        field::Touch,
        poses::{Pose, Poses, Shot},
        rain::Fall,
        tuning::RainKnob,
    };
    use std::sync::LazyLock;

    static POSES: LazyLock<Poses> =
        LazyLock::new(|| Poses::bundled().expect("the bundled poses decode"));

    const ASPECT: f32 = 0.55;
    const DARK: Polarity = Polarity::BrightOnDark;
    const SKY: Touch = Touch {
        covered: 0,
        lit: 0,
        pale: 0,
        rim: 0,
    };
    const BODY: Touch = Touch {
        covered: 255,
        lit: 120,
        pale: 0,
        rim: 0,
    };
    const EYE: Touch = Touch {
        covered: 255,
        lit: 255,
        pale: 255,
        rim: 0,
    };
    const DRY: Fall = Fall {
        head: false,
        open: 0,
        lingering: 0,
    };
    const TRAIL: Fall = Fall {
        head: false,
        open: 128,
        lingering: 220,
    };
    const LINGERING: Fall = Fall {
        head: false,
        open: 0,
        lingering: 120,
    };
    const HEAD: Fall = Fall {
        head: true,
        open: 255,
        lingering: 255,
    };

    const SPARK_TRAIL: usize = 12;

    fn dark(touch: Touch) -> Shade {
        Shade::of(touch, DARK)
    }

    fn lit(shade: Shade, fall: Fall, gain: u8) -> Option<(u8, u8)> {
        super::lit(shade, fall, gain, Rain::default())
    }

    fn spark_at(age: usize) -> (u8, u8) {
        super::spark_at(age, SPARK_TRAIL)
    }

    #[test]
    fn open_sky_shows_dim_rain_only_where_it_falls() {
        assert_eq!(lit(dark(SKY), DRY, 255), None);
        assert_eq!(
            lit(dark(SKY), LINGERING, 255),
            None,
            "code only lingers on the figure"
        );
        let (strength, white) = lit(dark(SKY), TRAIL, 255).expect("a lit cell");
        assert_eq!(
            (u32::from(strength), white),
            (128 * Rain::default().open_sky() / 255, 0)
        );
        let (flash, white) = lit(dark(SKY), HEAD, 255).expect("a head");
        assert!(flash > strength && white == 255);
        assert_eq!(lit(dark(SKY), HEAD, 0), None, "rain fades in from nothing");
    }

    #[test]
    fn runoff_starts_as_live_open_sky_and_finishes_after_the_last_tail() {
        let (columns, rows) = (32, 16);
        let stage = Stage::new(columns, rows, ASPECT, None);
        let plate = stage.plate(&POSES, Shot::Hold(Pose::Wave), DARK);
        let tuning = Rain::default()
            .with(RainKnob::Speed, 10.)
            .with(RainKnob::DropLength, 400.);
        let stopped = 97;
        let mut live = Vec::new();
        plate.rain(stopped, 255, tuning, |x, y, ink| live.push((x, y, ink)));
        assert!(!live.is_empty());
        let mut onset = Vec::new();
        let visible = super::runoff(columns, rows, stopped, stopped, tuning, 255, |x, y, ink| {
            onset.push((x, y, ink));
        });
        assert!(visible);
        assert_eq!(onset, live);
        for tick in [stopped + 4_000, u64::MAX] {
            let visible = super::runoff(columns, rows, stopped, tick, tuning, 255, |_, _, _| {
                panic!("finished runoff must stay dry")
            });
            assert!(!visible);
        }
    }

    #[test]
    fn the_figure_is_made_of_the_same_rain_lingering_on_it() {
        let (ghost, _) = lit(dark(BODY), DRY, 255).expect("the figure never goes dark");
        let (lingering, _) = lit(dark(BODY), LINGERING, 255).expect("lingering code");
        let (fresh, _) = lit(dark(BODY), TRAIL, 255).expect("fresh code");
        let (still, _) = held(dark(BODY)).expect("the still figure");
        assert_eq!(
            u32::from(ghost),
            u32::from(still) * Rain::default().ghost() / 255
        );
        assert!(ghost < lingering && lingering < fresh && fresh <= still);
        assert!(
            ghost > lit(dark(SKY), TRAIL, 255).expect("open rain").0,
            "the figure outshines open sky"
        );
        assert_eq!(lit(dark(BODY), TRAIL, 0), lit(dark(BODY), DRY, 255));
    }

    #[test]
    fn white_parts_stay_white_and_fresh_code_flashes_white() {
        let (eye, white) = lit(dark(EYE), LINGERING, 255).expect("an eye");
        assert_eq!(white, 255);
        assert!(eye > lit(dark(BODY), LINGERING, 255).expect("body").0);
        assert_eq!(lit(dark(BODY), LINGERING, 255).expect("body").1, 0);
        assert!(lit(dark(BODY), TRAIL, 255).expect("fresh code").1 > 0);
        assert_eq!(lit(dark(BODY), HEAD, 255), Some((255, 255)));
    }

    #[test]
    fn paper_themes_ink_the_dark_parts_and_the_rim_outlines_the_figure() {
        let ink = |touch| held(Shade::of(touch, Polarity::InkOnPaper)).map_or(0, |(s, _)| s);
        let shadow = Touch { lit: 10, ..BODY };
        assert!(ink(shadow) > ink(BODY) && ink(BODY) > ink(EYE));
        assert!(
            held(dark(shadow)).expect("dark parts stay visible").0
                < held(dark(BODY)).expect("body").0
        );
        let edge = Touch {
            covered: 40,
            rim: 255,
            ..SKY
        };
        for polarity in [DARK, Polarity::InkOnPaper] {
            assert!(held(Shade::of(edge, polarity)).expect("a rim").0 > 100);
            assert_eq!(held(Shade::of(SKY, polarity)), None);
        }
    }

    #[test]
    fn the_figure_grows_with_the_pane_and_is_left_out_when_it_cannot_fit() {
        let small = Stage::new(100, 40, ASPECT, None)
            .figure_cells()
            .expect("fits");
        let large = Stage::new(200, 90, ASPECT, None)
            .figure_cells()
            .expect("fits");
        for (stage, (left, top, columns, rows)) in [((100, 40), small), ((200, 90), large)] {
            assert!(left + columns <= stage.0 && top + rows <= stage.1);
            assert_eq!(left, (stage.0 - columns) / 2, "centred");
            assert_eq!(top, (stage.1 - rows) / 2, "centred");
            let shape = columns as f32 * ASPECT / rows as f32;
            assert!((0.95..=1.05).contains(&shape), "square on screen: {shape}");
        }
        assert!(large.3 > small.3 * 2);

        let narrow = Stage::new(40, 90, ASPECT, None)
            .figure_cells()
            .expect("fits");
        assert!(
            narrow.2 <= 40 && narrow.3 < 30,
            "the width limits it: {narrow:?}"
        );
        assert_eq!(
            Stage::new(200, FEWEST_ROWS, ASPECT, None).figure_cells(),
            None
        );
        assert_eq!(Stage::new(20, 90, ASPECT, None).figure_cells(), None);
        assert_eq!(Stage::new(200, 90, 0., None).figure_cells(), None);

        let lifted = Stage::new(200, 90, ASPECT, Some(0.5))
            .figure_cells()
            .expect("fits");
        assert!(
            lifted.1 + lifted.3 <= 45,
            "it stays in the upper half: {lifted:?}"
        );
    }

    #[test]
    fn rain_fills_the_whole_pane_and_the_held_figure_stays_inside_its_place() {
        let stage = Stage::new(120, 50, ASPECT, None);
        let plate = stage.plate(&POSES, Shot::Hold(Pose::Wave), DARK);
        let (left, top, columns, rows) = stage.figure_cells().expect("fits");
        let mut held_cells = 0;
        plate.figure(0, |column, row, ink| {
            assert!((left..left + columns).contains(&column) && (top..top + rows).contains(&row));
            assert!(ink.strength > 0 && ink.glyph.is_ascii_graphic());
            held_cells += 1;
        });
        assert!(held_cells > columns * rows / 3);
        let frame = |tick| {
            let mut glyphs = Vec::new();
            plate.figure(tick, |column, row, ink| {
                assert!(
                    (left..left + columns).contains(&column) && (top..top + rows).contains(&row)
                );
                glyphs.push(ink.glyph);
            });
            glyphs
        };
        assert_ne!(frame(0), frame(60));

        let (mut lowest, mut widest, mut inside, mut outside) = (0, 0, 0u64, 0u64);
        for tick in 0..120 {
            plate.rain(tick, 255, Rain::default(), |column, row, ink| {
                assert!(column < stage.columns && row < stage.rows);
                assert!(ink.glyph.is_ascii_graphic());
                lowest = lowest.max(row);
                widest = widest.max(column);
                if (left..left + columns).contains(&column) && (top..top + rows).contains(&row) {
                    inside += u64::from(ink.strength);
                } else {
                    outside += u64::from(ink.strength);
                }
            });
        }
        assert_eq!((widest, lowest), (stage.columns - 1, stage.rows - 1));
        let (figure_cells, sky_cells) = (
            (columns * rows) as u64,
            (stage.columns * stage.rows - columns * rows) as u64,
        );
        assert!(
            inside / figure_cells > 3 * outside / sky_cells,
            "the figure reads against the rain: {inside} vs {outside}"
        );
    }

    #[test]
    fn rain_visits_cells_column_by_column_once_each() {
        let plate = Stage::new(60, 30, ASPECT, None).plate(&POSES, Shot::Hold(Pose::Cheer), DARK);
        for tick in [0, 17, 400] {
            let mut cells = Vec::new();
            plate.rain(tick, 255, Rain::default(), |column, row, _| {
                cells.push((column, row))
            });
            assert!(
                cells.windows(2).all(|pair| pair[0] < pair[1]),
                "tick {tick}"
            );
        }
    }

    #[test]
    fn the_figure_dissolves_before_the_bottom_of_its_picture() {
        let stage = Stage::new(120, 50, ASPECT, None);
        let (_, top, _, rows) = stage.figure_cells().expect("fits");
        let mut lowest = 0;
        stage
            .plate(&POSES, Shot::Hold(Pose::Cheer), DARK)
            .figure(0, |_, row, _| lowest = lowest.max(row));
        assert!(lowest < top + rows - 1, "the cut never shows: {lowest}");
    }

    #[test]
    fn edges_follow_the_silhouette_and_the_inner_contrast() {
        assert_eq!(edge_signal(SKY), 0);
        assert!(
            edge_signal(Touch { lit: 0, ..BODY }) > 60,
            "dark parts stand off the sky"
        );
        assert!(edge_signal(BODY) > edge_signal(Touch { lit: 0, ..BODY }) + 40);
        assert!(edge_signal(EYE) > edge_signal(BODY) + 40);
    }

    #[test]
    fn a_tracer_shines_white_and_fades_along_its_trail() {
        assert_eq!(spark_at(0), (255, 255));
        for age in 1..=SPARK_TRAIL {
            assert!(spark_at(age).0 < spark_at(age - 1).0);
            assert!(spark_at(age).1 <= spark_at(age - 1).1);
        }
        assert_eq!(sparkle(None, (0, 0), 255), None);
        assert_eq!(sparkle(None, spark_at(0), 255), Some((255, 255)));
        assert_eq!(
            sparkle(None, spark_at(0), 0),
            None,
            "it fades in with the rain"
        );
        assert_eq!(sparkle(Some((90, 10)), (0, 0), 255), Some((90, 10)));
        assert_eq!(sparkle(Some((90, 10)), (60, 200), 255), Some((90, 200)));
        assert!(u32::from(spark_at(SPARK_TRAIL).0) >= FAINTEST);
    }

    #[test]
    fn a_few_drops_trace_the_figure_sideways_over_time() {
        let stage = Stage::new(150, 70, ASPECT, None);
        let plate = stage.plate(&POSES, Shot::Hold(Pose::Scribe), DARK);
        let (mut busiest, mut sideways) = (0, 0);
        for tick in 0..600 {
            let sparks = plate.sparks(tick, Rain::default());
            let heads = sparks
                .iter()
                .filter(|(_, spark)| *spark == spark_at(0))
                .count();
            busiest = busiest.max(heads);
            let lit: Vec<(usize, usize)> = sparks
                .iter()
                .map(|&(ix, _)| (ix / stage.rows, ix % stage.rows))
                .collect();
            sideways += lit
                .iter()
                .filter(|&&(column, row)| {
                    lit.contains(&(column + 1, row))
                        && lit.contains(&(column + 2, row))
                        && plate.shades[row * stage.columns + column].covered > 0
                })
                .count()
                .min(1);
        }
        assert!((1..=3).contains(&busiest), "{busiest} tracers at once");
        assert!(sideways > 30, "tracers run along the figure: {sideways}");
    }

    #[test]
    fn a_plate_is_the_same_for_the_same_shot_and_differs_between_poses() {
        let stage = Stage::new(120, 50, ASPECT, None);
        let wave = stage.plate(&POSES, Shot::Hold(Pose::Wave), DARK);
        assert_eq!(wave, stage.plate(&POSES, Shot::Hold(Pose::Wave), DARK));
        assert_ne!(wave, stage.plate(&POSES, Shot::Hold(Pose::Cheer), DARK));
        assert_ne!(
            wave,
            stage.plate(&POSES, Shot::Hold(Pose::Wave), Polarity::InkOnPaper)
        );
    }

    #[test]
    fn brightness_settings_dim_the_sky_and_the_dry_figure() {
        let tuned = |knob, value| Rain::default().with(knob, value);
        let sky = |rain| super::lit(dark(SKY), TRAIL, 255, rain).map_or(0, |(s, _)| s);
        assert_eq!(sky(tuned(RainKnob::SkyBrightness, 0.)), 0);
        assert!(sky(tuned(RainKnob::SkyBrightness, 100.)) > sky(Rain::default()));

        let dry = |rain| super::lit(dark(BODY), DRY, 255, rain).map_or(0, |(s, _)| s);
        let (still, _) = held(dark(BODY)).expect("the still figure");
        assert_eq!(dry(tuned(RainKnob::MascotBrightness, 100.)), still);
        assert!(dry(tuned(RainKnob::MascotBrightness, 10.)) < dry(Rain::default()));
    }

    #[test]
    fn a_longer_tracer_trail_fades_more_slowly() {
        for age in 1..6 {
            assert!(super::spark_at(age, 30).0 > super::spark_at(age, 6).0);
        }
        assert_eq!(super::spark_at(0, 1), (255, 255));
        assert_eq!(super::spark_at(1, 1), (40, 0));
    }
}
