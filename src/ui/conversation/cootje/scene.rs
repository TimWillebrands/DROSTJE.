use super::{
    field::Touch,
    poses::{Poses, Shot},
    rain::{self, Fall},
};

const GHOST: u32 = 160;
const OPEN_SKY: u32 = 100;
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

pub(super) fn held(touch: Touch, polarity: Polarity) -> Option<(u8, u8)> {
    let strength = polarity.glow(touch);
    (strength >= FAINTEST).then_some((strength as u8, touch.pale))
}

pub(super) fn lit(touch: Touch, fall: Fall, polarity: Polarity, gain: u8) -> Option<(u8, u8)> {
    let gain = u32::from(gain);
    let (open, lingering) = (
        u32::from(fall.open) * gain / 255,
        u32::from(fall.lingering) * gain / 255,
    );
    let covered = u32::from(touch.covered.max(touch.rim));
    let sky = open * OPEN_SKY / 255 * (255 - covered) / 255;
    let figure = polarity.glow(touch) * (GHOST + (255 - GHOST) * lingering / 255) / 255;
    if fall.head && gain > 0 {
        let flash = (160 + covered * 95 / 255) * gain / 255;
        return Some((flash.max(sky + figure).min(255) as u8, 255));
    }
    let strength = (sky + figure).min(255);
    let hot = (lingering * covered / 255).saturating_sub(HOT_ABOVE) * 2;
    (strength >= FAINTEST).then_some((
        strength as u8,
        hot.max(u32::from(touch.pale)).min(255) as u8,
    ))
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

    fn touch(self, poses: &Poses, shot: Shot, column: usize, row: usize) -> Touch {
        self.figure
            .and_then(|figure| {
                let column = column
                    .checked_sub(figure.left)
                    .filter(|&c| c < figure.columns)?;
                let row = row.checked_sub(figure.top).filter(|&r| r < figure.rows)?;
                Some(poses.touch(
                    shot,
                    (column as f32 + 0.5) / figure.columns as f32,
                    (row as f32 + 0.5) / figure.rows as f32,
                ))
            })
            .unwrap_or_default()
    }

    pub(super) fn hold(
        self,
        poses: &Poses,
        shot: Shot,
        polarity: Polarity,
        mut put: impl FnMut(usize, usize, Ink),
    ) {
        let Some(figure) = self.figure else {
            return;
        };
        for row in figure.top..figure.top + figure.rows {
            for column in figure.left..figure.left + figure.columns {
                if let Some((strength, white)) =
                    held(self.touch(poses, shot, column, row), polarity)
                {
                    let glyph = rain::glyph(column, row, 0, strength);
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

    pub(super) fn rain(
        self,
        poses: &Poses,
        shot: Shot,
        polarity: Polarity,
        tick: u64,
        gain: u8,
        mut put: impl FnMut(usize, usize, Ink),
    ) {
        for column in 0..self.columns {
            let streams = rain::streams(column, self.rows);
            for row in 0..self.rows {
                let touch = self.touch(poses, shot, column, row);
                let fall = rain::fall(&streams, row, tick);
                if let Some((strength, white)) = lit(touch, fall, polarity, gain) {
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

#[cfg(test)]
mod tests {
    use super::{FEWEST_ROWS, GHOST, OPEN_SKY, Polarity, Stage, held, lit};
    use crate::ui::conversation::cootje::{
        field::Touch,
        poses::{Pose, Poses, Shot},
        rain::Fall,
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

    #[test]
    fn open_sky_shows_dim_rain_only_where_it_falls() {
        assert_eq!(lit(SKY, DRY, DARK, 255), None);
        assert_eq!(
            lit(SKY, LINGERING, DARK, 255),
            None,
            "code only lingers on the figure"
        );
        let (strength, white) = lit(SKY, TRAIL, DARK, 255).expect("a lit cell");
        assert_eq!((u32::from(strength), white), (128 * OPEN_SKY / 255, 0));
        let (flash, white) = lit(SKY, HEAD, DARK, 255).expect("a head");
        assert!(flash > strength && white == 255);
        assert_eq!(lit(SKY, HEAD, DARK, 0), None, "rain fades in from nothing");
    }

    #[test]
    fn the_figure_is_made_of_the_same_rain_lingering_on_it() {
        let (ghost, _) = lit(BODY, DRY, DARK, 255).expect("the figure never goes dark");
        let (lingering, _) = lit(BODY, LINGERING, DARK, 255).expect("lingering code");
        let (fresh, _) = lit(BODY, TRAIL, DARK, 255).expect("fresh code");
        let (still, _) = held(BODY, DARK).expect("the still figure");
        assert_eq!(u32::from(ghost), u32::from(still) * GHOST / 255);
        assert!(ghost < lingering && lingering < fresh && fresh <= still);
        assert!(
            ghost > lit(SKY, TRAIL, DARK, 255).expect("open rain").0,
            "the figure outshines open sky"
        );
        assert_eq!(lit(BODY, TRAIL, DARK, 0), lit(BODY, DRY, DARK, 255));
    }

    #[test]
    fn white_parts_stay_white_and_fresh_code_flashes_white() {
        let (eye, white) = lit(EYE, LINGERING, DARK, 255).expect("an eye");
        assert_eq!(white, 255);
        assert!(eye > lit(BODY, LINGERING, DARK, 255).expect("body").0);
        assert_eq!(lit(BODY, LINGERING, DARK, 255).expect("body").1, 0);
        assert!(lit(BODY, TRAIL, DARK, 255).expect("fresh code").1 > 0);
        assert_eq!(lit(BODY, HEAD, DARK, 255), Some((255, 255)));
    }

    #[test]
    fn paper_themes_ink_the_dark_parts_and_the_rim_outlines_the_figure() {
        let ink = |touch| held(touch, Polarity::InkOnPaper).map_or(0, |(strength, _)| strength);
        let shadow = Touch { lit: 10, ..BODY };
        assert!(ink(shadow) > ink(BODY) && ink(BODY) > ink(EYE));
        assert!(
            held(shadow, DARK).expect("dark parts stay visible").0
                < held(BODY, DARK).expect("body").0
        );
        let edge = Touch {
            covered: 40,
            rim: 255,
            ..SKY
        };
        for polarity in [DARK, Polarity::InkOnPaper] {
            assert!(held(edge, polarity).expect("a rim").0 > 100);
            assert_eq!(held(SKY, polarity), None);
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
        let (left, top, columns, rows) = stage.figure_cells().expect("fits");
        let mut held_cells = 0;
        stage.hold(&POSES, Shot::Hold(Pose::Wave), DARK, |column, row, ink| {
            assert!((left..left + columns).contains(&column) && (top..top + rows).contains(&row));
            assert!(ink.strength > 0 && ink.glyph.is_ascii_graphic());
            held_cells += 1;
        });
        assert!(held_cells > columns * rows / 3);

        let (mut lowest, mut widest, mut inside, mut outside) = (0, 0, 0u64, 0u64);
        for tick in 0..120 {
            stage.rain(
                &POSES,
                Shot::Hold(Pose::Wave),
                DARK,
                tick,
                255,
                |column, row, ink| {
                    assert!(column < stage.columns && row < stage.rows);
                    assert!(ink.glyph.is_ascii_graphic());
                    lowest = lowest.max(row);
                    widest = widest.max(column);
                    if (left..left + columns).contains(&column) && (top..top + rows).contains(&row)
                    {
                        inside += u64::from(ink.strength);
                    } else {
                        outside += u64::from(ink.strength);
                    }
                },
            );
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
}
