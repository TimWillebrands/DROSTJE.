use super::{
    drip::drip,
    edges::Edges,
    field::Touch,
    portrait::{Portrait, Stroke},
    poses::{Poses, Shot},
    rain::{self, Automaton, Fall},
    tuning::Rain,
};
use std::cell::OnceCell;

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
    stroke: u8,
    pub(super) white: u8,
    pub(super) strength: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Figure {
    portrait_mix: u8,
    left: usize,
    top: usize,
    columns: usize,
    rows: usize,
}

impl Figure {
    fn contains(self, column: usize, row: usize) -> bool {
        (self.left..self.left + self.columns).contains(&column)
            && (self.top..self.top + self.rows).contains(&row)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stage {
    pub(super) columns: usize,
    pub(super) rows: usize,
    figure: Option<Figure>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Shade {
    stroke: u8,
    glow: u8,
    cover: u8,
    covered: u8,
    pale: u8,
    edge: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Plate {
    stage: Stage,
    shades: Vec<Shade>,
    edges: OnceCell<Edges>,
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
    fn blend_portrait(self, stroke: Stroke, amount: u8) -> Self {
        let mix = |from: u8, to: u8| {
            ((u32::from(from) * u32::from(255 - amount) + u32::from(to) * u32::from(amount)) / 255)
                as u8
        };
        let cover = if stroke.glow == 0 { 0 } else { 255 };
        Self {
            stroke: stroke.glyph,
            glow: mix(self.glow, stroke.glow),
            cover: mix(self.cover, cover),
            covered: mix(self.covered, cover),
            pale: mix(self.pale, stroke.pale),
            edge: mix(self.edge, stroke.glow),
        }
    }

    fn of(touch: Touch, polarity: Polarity) -> Self {
        Self {
            stroke: 0,
            glow: polarity.glow(touch).min(255) as u8,
            cover: touch.covered.max(touch.rim),
            covered: touch.covered,
            pale: touch.pale,
            edge: edge_signal(touch),
        }
    }
}

fn held(shade: Shade) -> Option<(u8, u8)> {
    (u32::from(shade.glow) >= FAINTEST).then_some((shade.glow, shade.pale))
}

struct Lighting {
    gain: u32,
    ghost: u32,
    sky: u32,
    draining: bool,
}

impl Lighting {
    fn new(gain: u8, tuning: Rain, draining: bool) -> Self {
        Self {
            gain: u32::from(gain),
            ghost: if draining { 255 } else { tuning.ghost() },
            sky: tuning.open_sky(),
            draining,
        }
    }

    fn dry(&self, shade: Shade) -> Option<(u8, u8)> {
        let strength = u32::from(shade.glow) * self.ghost / 255;
        (strength >= FAINTEST).then_some((strength as u8, shade.pale))
    }

    fn wet(&self, shade: Shade, fall: Fall) -> Option<(u8, u8)> {
        let scale = |level| u32::from(level) * self.gain / 255;
        let lingering = scale(fall.lingering);
        let cover = u32::from(shade.cover);
        let sky = scale(fall.open) * self.sky / 255 * (255 - cover) / 255;
        let glow = u32::from(shade.glow);
        let figure = glow * (self.ghost + (255 - self.ghost) * lingering / 255) / 255;
        let tracer = scale(fall.tracer);
        let mut strength = (sky + figure).max(tracer);
        let hot = (lingering * u32::from(shade.covered) / 255).saturating_sub(HOT_ABOVE) * 2;
        let mut white = u32::from(shade.pale).max(hot).max(tracer);
        if self.draining {
            let reflection = (255 - glow) * cover * lingering / (255 * 255);
            strength = strength.max(glow + reflection);
        }
        if fall.head && self.gain > 0 {
            strength = strength.max((160 + cover * 95 / 255) * self.gain / 255);
            white = 255;
        }
        (strength >= FAINTEST).then_some((strength.min(255) as u8, white as u8))
    }
}

impl Ink {
    pub(super) fn stipple(self) -> u8 {
        if self.stroke != 0 {
            return self.stroke;
        }
        match self.strength {
            0..=60 => b'.',
            61..=104 => b':',
            105..=162 => b'+',
            163..=199 => b'*',
            200..=235 => b'x',
            _ => b'#',
        }
    }

    fn at(column: usize, row: usize, tick: u64, (strength, white): (u8, u8), stroke: u8) -> Self {
        Self {
            glyph: rain::glyph(column, row, tick, strength),
            stroke,
            white,
            strength,
        }
    }
}

impl Stage {
    #[cfg(test)]
    pub(super) fn new(
        columns: usize,
        rows: usize,
        cell_aspect: f32,
        upper_share: Option<f32>,
    ) -> Self {
        Self::scaled(columns, rows, cell_aspect, upper_share, 1.)
    }

    pub(super) fn scaled(
        columns: usize,
        rows: usize,
        cell_aspect: f32,
        upper_share: Option<f32>,
        scale: f32,
    ) -> Self {
        Self::layout(
            columns,
            rows,
            cell_aspect,
            upper_share,
            FEWEST_ROWS,
            (FIGURE_SHARE * scale).min(1.),
        )
    }

    #[cfg(test)]
    pub(super) fn landing(
        columns: usize,
        rows: usize,
        cell_aspect: f32,
        perch_rows: usize,
        progress: f32,
    ) -> Self {
        Self::new(columns, rows, cell_aspect, None).land(cell_aspect, perch_rows, progress)
    }

    pub(super) fn land(self, cell_aspect: f32, perch_rows: usize, progress: f32) -> Self {
        let Self { columns, rows, .. } = self;
        let progress = progress.clamp(0., 1.);
        if progress == 0. {
            return self;
        }
        let start = self.figure.unwrap_or(Figure {
            portrait_mix: 0,
            left: columns / 2,
            top: rows / 2,
            columns: 0,
            rows: 0,
        });
        let right = columns.saturating_sub(1);
        let perch = Self::layout(right, rows.min(perch_rows), cell_aspect, None, 1, 1.).figure;
        let (width, height) = perch.map_or((0, 0), |f| (f.columns, f.rows));
        let lerp = |from: usize, to: usize| {
            (from as f32 + (to as f32 - from as f32) * progress).round() as usize
        };
        let left = lerp(start.left, right - width);
        let top = lerp(start.top, rows - height);
        let width = lerp(start.columns, width).min(columns - left);
        let height = lerp(start.rows, height).min(rows - top);
        Self {
            figure: (width > 0 && height > 0).then_some(Figure {
                portrait_mix: ((progress - 0.7) / 0.3 * 255.).round() as u8,
                left,
                top,
                columns: width,
                rows: height,
            }),
            ..self
        }
    }

    fn layout(
        columns: usize,
        rows: usize,
        cell_aspect: f32,
        upper_share: Option<f32>,
        minimum_rows: usize,
        figure_share: f32,
    ) -> Self {
        let region = upper_share.map_or(rows, |share| (rows as f32 * share.clamp(0., 1.)) as usize);
        let tallest = (region as f32 * figure_share) as usize;
        let widest = (columns as f32 * figure_share * cell_aspect) as usize;
        let figure_rows = tallest.min(widest);
        let figure_columns = (figure_rows as f32 / cell_aspect.max(0.1)).round() as usize;
        let fits = cell_aspect > 0.
            && figure_rows >= minimum_rows
            && (1..=columns).contains(&figure_columns);
        Self {
            columns,
            rows,
            figure: fits.then(|| Figure {
                portrait_mix: 0,
                left: (columns - figure_columns) / 2,
                top: (region - figure_rows) / 2,
                columns: figure_columns,
                rows: figure_rows,
            }),
        }
    }

    #[cfg(all(test, feature = "runtime-qa"))]
    pub(super) fn portrait_cells(self) -> Option<(usize, usize, usize, usize)> {
        self.figure.filter(|f| f.portrait_mix == 255)?;
        self.figure_cells()
    }

    #[cfg(test)]
    fn figure_cells(self) -> Option<(usize, usize, usize, usize)> {
        self.figure
            .map(|figure| (figure.left, figure.top, figure.columns, figure.rows))
    }

    pub(super) fn plate(self, poses: &Poses, shot: Shot, polarity: Polarity) -> Plate {
        let mut shades = Vec::new();
        if let Some(f) = self.figure {
            shades.reserve_exact(f.columns * f.rows);
            let portrait = Portrait::fit(f.columns, f.rows).filter(|_| f.portrait_mix > 0);
            for row in 0..f.rows {
                let v = (row as f32 + 0.5) / f.rows as f32;
                for column in 0..f.columns {
                    let u = (column as f32 + 0.5) / f.columns as f32;
                    let weight = if f.portrait_mix == 255 { 0 } else { drip(u, v) };
                    let shade = if weight == 0 {
                        Shade::default()
                    } else {
                        Shade::of(
                            Touch::default().mix(poses.touch(shot, u, v), weight),
                            polarity,
                        )
                    };
                    shades.push(match &portrait {
                        Some(portrait) => {
                            shade.blend_portrait(portrait.at(shot, column, row), f.portrait_mix)
                        }
                        None => shade,
                    });
                }
            }
        }
        Plate {
            stage: self,
            edges: OnceCell::new(),
            shades,
        }
    }
}

impl Plate {
    fn shade(&self, column: usize, row: usize) -> Shade {
        if let Some(f) = self.stage.figure
            && f.contains(column, row)
        {
            return self.shades[(row - f.top) * f.columns + column - f.left];
        }
        Shade::default()
    }

    pub(super) fn edge(&self, column: isize, row: isize) -> bool {
        let Some(f) = self.stage.figure else {
            return false;
        };
        let left = f.left.saturating_sub(1);
        let top = f.top.saturating_sub(1);
        let right = (f.left + f.columns + 1).min(self.stage.columns);
        let bottom = (f.top + f.rows + 1).min(self.stage.rows);
        if !(left as isize..right as isize).contains(&column)
            || !(top as isize..bottom as isize).contains(&row)
        {
            return false;
        }
        self.edges
            .get_or_init(|| {
                Edges::detect(right - left, bottom - top, |x, y| {
                    self.shade(left + x, top + y).edge
                })
            })
            .at(column - left as isize, row - top as isize)
    }

    fn paint_figure(
        &self,
        tick: u64,
        mut light: impl FnMut(usize, usize, Shade) -> Option<(u8, u8)>,
        mut put: impl FnMut(usize, usize, Ink),
    ) {
        let Some(f) = self.stage.figure else { return };
        for (dy, line) in self.shades.chunks_exact(f.columns).enumerate() {
            let row = f.top + dy;
            for (dx, &shade) in line.iter().enumerate() {
                let column = f.left + dx;
                if let Some(light) = light(column, row, shade) {
                    put(column, row, Ink::at(column, row, tick, light, shade.stroke));
                }
            }
        }
    }

    pub(super) fn figure(&self, tick: u64, put: impl FnMut(usize, usize, Ink)) {
        self.paint_figure(tick, |_, _, shade| held(shade), put);
    }

    pub(super) fn paint_weather(
        &self,
        automaton: &Automaton,
        tick: u64,
        gain: u8,
        tuning: Rain,
        draining: bool,
        mut put: impl FnMut(usize, usize, Ink),
    ) {
        let lighting = Lighting::new(gain, tuning, draining);
        self.paint_figure(
            tick,
            |x, y, shade| {
                lighting
                    .dry(shade)
                    .filter(|_| automaton.at(x, y) == Fall::default())
            },
            &mut put,
        );
        for (x, y, fall) in automaton.wet() {
            let shade = self.shade(x, y);
            if let Some(light) = lighting.wet(shade, fall) {
                put(x, y, Ink::at(x, y, tick, light, shade.stroke));
            }
        }
    }
}

fn edge_signal(touch: Touch) -> u8 {
    (u32::from(touch.covered) * (77 + u32::from(touch.lit) * 178 / 255) / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::{
        Edges, FEWEST_ROWS, Ink, Lighting, Polarity, Rain, Shade, Stage, edge_signal, held,
    };
    use crate::ui::conversation::cootje::{
        field::Touch,
        poses::{Pose, Poses, STEPS, Shot},
        rain::{Automaton, Fall},
        tuning::RainKnob,
    };
    use std::{collections::BTreeMap, sync::LazyLock};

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
        tracer: 0,
    };
    const TRAIL: Fall = Fall {
        head: false,
        open: 128,
        lingering: 220,
        ..DRY
    };
    const LINGERING: Fall = Fall {
        head: false,
        open: 0,
        lingering: 120,
        ..DRY
    };
    const HEAD: Fall = Fall {
        head: true,
        open: 255,
        lingering: 255,
        ..DRY
    };

    fn dark(touch: Touch) -> Shade {
        Shade::of(touch, DARK)
    }

    fn lit(shade: Shade, fall: Fall, gain: u8) -> Option<(u8, u8)> {
        Lighting::new(gain, Rain::default(), false).wet(shade, fall)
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
    fn rain_and_runoff_paint_wet_sky_and_the_current_figure_once_per_cell() {
        for progress in [0.5, 0.9, 1.] {
            let stage = Stage::landing(80, 36, ASPECT, 10, progress);
            let plate = stage.plate(&POSES, Shot::Hold(Pose::Scribe), DARK);
            let tuning = Rain::default();
            let mut weather = Automaton::default();
            weather.resize(stage.columns, stage.rows);
            for _ in 0..96 {
                weather.step(true, tuning, |x, y| plate.edge(x, y));
            }
            for draining in [false, true] {
                let mut cells = BTreeMap::new();
                plate.paint_weather(&weather, 96, 255, tuning, draining, |x, y, ink| {
                    assert!(cells.insert((x, y), ink).is_none());
                });
                let lighting = Lighting::new(255, tuning, draining);
                let (mut wet_sky, mut wet_body) = (false, false);
                for y in 0..stage.rows {
                    for x in 0..stage.columns {
                        let shade = plate.shade(x, y);
                        let fall = weather.at(x, y);
                        let expected = if fall == DRY {
                            lighting.dry(shade)
                        } else {
                            let light = lighting.wet(shade, fall);
                            wet_sky |= shade.cover == 0 && light.is_some();
                            wet_body |= shade.cover > 0 && light != lighting.dry(shade);
                            light
                        };
                        assert_eq!(
                            cells.remove(&(x, y)),
                            expected.map(|l| Ink::at(x, y, 96, l, shade.stroke))
                        );
                    }
                }
                assert!(cells.is_empty() && wet_sky && wet_body);
            }
        }
    }

    #[test]
    fn a_dry_landing_leaves_only_the_changing_figure() {
        let stage = Stage::landing(100, 54, ASPECT, 10, 0.75);
        let plate = stage.plate(&POSES, Shot::Hold(Pose::Scribe), DARK);
        let mut weather = Automaton::default();
        weather.resize(stage.columns, stage.rows);
        let mut landing = BTreeMap::new();
        plate.paint_weather(&weather, 19, 255, Rain::default(), true, |x, y, ink| {
            assert!(landing.insert((x, y), ink).is_none());
        });
        assert!(!landing.is_empty());
        plate.figure(19, |x, y, ink| {
            assert_eq!(landing.remove(&(x, y)), Some(ink))
        });
        assert!(landing.is_empty());
        let reflection = Lighting::new(255, Rain::default(), true)
            .wet(dark(BODY), LINGERING)
            .expect("lingering light");
        assert!(reflection.0 > held(dark(BODY)).expect("the resting body").0);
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
    fn the_corner_face_and_all_four_gestures_are_glyphs_on_the_rain_grid() {
        for polarity in [DARK, Polarity::InkOnPaper] {
            for rows in 5..=14 {
                let stage = Stage::landing(100, 54, ASPECT, rows, 1.);
                let (left, top, width, height) = stage.figure_cells().unwrap();
                let mut gestures = Vec::new();
                for pose in Pose::ALL {
                    let plate = stage.plate(&POSES, Shot::Hold(pose), polarity);
                    let mut glyphs = BTreeMap::new();
                    plate.figure(0, |x, y, ink| {
                        assert!((left..left + width).contains(&x));
                        assert!((top..top + height).contains(&y));
                        let glyph = ink.stipple();
                        assert!(glyph.is_ascii_graphic());
                        assert!(glyphs.insert((x, y), glyph).is_none());
                    });
                    for &mark in b"CO_." {
                        assert!(
                            glyphs.values().any(|&g| g == mark),
                            "{pose:?} at {rows} rows lacks {}",
                            mark as char
                        );
                    }
                    assert!(!gestures.contains(&glyphs), "{pose:?} at {rows} rows");
                    gestures.push(glyphs);
                }
            }
        }
    }

    #[test]
    fn the_eyes_stay_in_the_same_cells_through_each_change_of_pose() {
        for rows in 5..=14 {
            let stage = Stage::landing(100, 54, ASPECT, rows, 1.);
            let eyes = |shot| {
                let mut eyes = Vec::new();
                stage.plate(&POSES, shot, DARK).figure(0, |x, y, ink| {
                    if ink.white == 255 {
                        eyes.push((x, y, ink.stipple(), ink.strength));
                    }
                });
                eyes
            };
            let face = eyes(Shot::Hold(Pose::Wave));
            assert!(face.iter().any(|&(_, _, mark, _)| mark == b'C'));
            assert!(face.iter().any(|&(_, _, mark, _)| mark == b'O'));
            for from in Pose::ALL {
                for step in 0..STEPS {
                    assert_eq!(
                        face,
                        eyes(Shot::Morph { from, step }),
                        "{rows} rows, {from:?} at {step}"
                    );
                }
            }
        }
    }

    #[test]
    fn larger_mascots_paint_more_glyphs_on_the_same_grid() {
        for perched in [false, true] {
            let count = |scale| {
                let stage = Stage::scaled(120, 60, ASPECT, None, scale);
                let stage = if perched {
                    stage.land(ASPECT, (10. * scale) as usize, 1.)
                } else {
                    stage
                };
                let mut count = 0;
                stage
                    .plate(&POSES, Shot::Hold(Pose::Scribe), DARK)
                    .figure(0, |_, _, _| count += 1);
                count
            };
            assert!(count(1.) > 0);
            assert!(count(1.5) > count(1.));
        }
    }

    #[test]
    fn landing_interpolates_the_figure_in_cells_without_moving_the_grid() {
        let (columns, rows, perch_rows) = (120, 60, 10);
        let landing = |progress| Stage::landing(columns, rows, ASPECT, perch_rows, progress);
        let start = Stage::new(columns, rows, ASPECT, None);
        assert_eq!(landing(0.), start);
        let (left, top, width, height) = start.figure_cells().expect("a full figure");
        let (end_left, end_top, end_width, end_height) =
            landing(1.).figure_cells().expect("a perched figure");
        assert_eq!(end_height, perch_rows);
        assert_eq!(end_left + end_width, columns - 1);
        assert_eq!(end_top + end_height, rows);
        for progress in [0.25, 0.5, 0.75] {
            let stage = landing(progress);
            assert_eq!((stage.columns, stage.rows), (columns, rows));
            let (x, y, w, h) = stage.figure_cells().expect("a moving figure");
            for (now, from, to) in [
                (x, left, end_left),
                (y, top, end_top),
                (w, width, end_width),
                (h, height, end_height),
            ] {
                assert!(
                    (now as f32 - (from as f32 * (1. - progress) + to as f32 * progress)).abs()
                        <= 0.5
                );
            }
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
    fn the_held_figure_changes_glyphs_inside_its_place() {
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
    fn a_tracer_flashes_white_and_its_fading_trail_remains_visible() {
        let trace = |intensity, gain| {
            lit(
                dark(SKY),
                Fall {
                    tracer: intensity,
                    ..DRY
                },
                gain,
            )
        };
        assert_eq!(trace(255, 255), Some((255, 255)));
        assert_eq!(trace(120, 255), Some((120, 120)));
        assert_eq!(trace(255, 0), None);
        assert_eq!(trace(0, 255), None);
    }

    #[test]
    fn edges_stay_registered_to_the_figure_through_landing() {
        for progress in [0., 0.5, 1.] {
            let stage = Stage::landing(100, 48, ASPECT, 10, progress);
            let plate = stage.plate(&POSES, Shot::Hold(Pose::Scribe), DARK);
            let expected = Edges::detect(stage.columns, stage.rows, |x, y| plate.shade(x, y).edge);
            let mut found = false;
            for y in -1..=stage.rows as isize {
                for x in -1..=stage.columns as isize {
                    let edge = plate.edge(x, y);
                    assert_eq!(edge, expected.at(x, y), "at ({x}, {y})");
                    found |= edge;
                }
            }
            assert!(found, "the current silhouette has a contour");
        }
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
        let sky = |rain| {
            Lighting::new(255, rain, false)
                .wet(dark(SKY), TRAIL)
                .map_or(0, |(s, _)| s)
        };
        assert_eq!(sky(tuned(RainKnob::SkyBrightness, 0.)), 0);
        assert!(sky(tuned(RainKnob::SkyBrightness, 100.)) > sky(Rain::default()));

        let dry = |rain| {
            Lighting::new(255, rain, false)
                .dry(dark(BODY))
                .map_or(0, |(s, _)| s)
        };
        let (still, _) = held(dark(BODY)).expect("the still figure");
        assert_eq!(dry(tuned(RainKnob::MascotBrightness, 100.)), still);
        assert!(dry(tuned(RainKnob::MascotBrightness, 10.)) < dry(Rain::default()));
    }
}
