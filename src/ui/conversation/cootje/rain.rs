use super::{tracers::Heading, tuning::Rain};
use std::mem;

const RANKED: &[u8] = b".-':;!|+/\\=<>*[]?T7{}YJI1CFV32XZ6945PUSEKH#O&D%0R8QNMBW$";
const GLYPH_SPREAD: u64 = 14;
const GLYPH_TICKS: u64 = 9;
const COLUMNS_PER_DROP: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Fall {
    pub(super) head: bool,
    pub(super) open: u8,
    pub(super) lingering: u8,
    pub(super) tracer: u8,
}

fn mix(value: u64) -> u64 {
    let value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

pub(super) fn noise(a: u64, b: u64, c: u64) -> u64 {
    mix(mix(mix(a.wrapping_add(0x9e37_79b9_7f4a_7c15)) ^ b) ^ c)
}

fn scatter(a: u64, b: u64, c: u64) -> u64 {
    mix(a.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ b.wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ c.wrapping_mul(0x1656_67b1_9e37_79f9))
}

pub(super) fn glyph(column: usize, row: usize, tick: u64, weight: u8) -> u8 {
    let (column, row) = (column as u64, row as u64);
    let turn = tick.saturating_add(scatter(column, row, 0) % GLYPH_TICKS) / GLYPH_TICKS;
    let lightest = u64::from(weight) * (RANKED.len() as u64 - GLYPH_SPREAD) / 255;
    RANKED[(lightest + scatter(column, row, turn + 1) % GLYPH_SPREAD) as usize]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Head {
    heading: Heading,
    length: u16,
}

#[derive(Clone, Copy, Debug, Default)]
struct Glow {
    left: u16,
    span: u16,
}

impl Glow {
    fn full(span: u16) -> Self {
        Self { left: span, span }
    }

    fn light(self) -> u8 {
        if self.left == 0 {
            0
        } else {
            (255 * u32::from(self.left)).div_ceil(u32::from(self.span)) as u8
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Trail {
    open: Glow,
    lingering: Glow,
    tracer: Glow,
}

impl Trail {
    fn dim(&mut self) {
        for glow in [&mut self.open, &mut self.lingering, &mut self.tracer] {
            glow.left = glow.left.saturating_sub(1);
        }
    }

    fn is_lit(self) -> bool {
        self.lingering.left != 0 || self.tracer.left != 0
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    head: Option<Head>,
    trail: Trail,
}

impl Cell {
    fn fall(self) -> Fall {
        match self.head {
            Some(head) => Fall {
                head: true,
                open: 255,
                lingering: 255,
                tracer: if head.heading == Heading::Straight {
                    self.trail.tracer.light()
                } else {
                    255
                },
            },
            None => Fall {
                head: false,
                open: self.trail.open.light(),
                lingering: self.trail.lingering.light(),
                tracer: self.trail.tracer.light(),
            },
        }
    }
}

#[derive(Default)]
struct Grid {
    cells: Vec<Cell>,
    wet: Vec<usize>,
}

impl Grid {
    fn activate(&mut self, ix: usize) -> &mut Cell {
        let cell = &mut self.cells[ix];
        if cell.head.is_none() && !cell.trail.is_lit() {
            self.wet.push(ix);
        }
        cell
    }

    fn arrive(&mut self, ix: usize, head: Head) {
        let cell = self.activate(ix);
        cell.head = cell.head.max(Some(head));
    }
}

#[derive(Default)]
pub(super) struct Automaton {
    columns: usize,
    rows: usize,
    current: Grid,
    next: Grid,
    generation: u64,
    fraction: u64,
}

impl Automaton {
    pub(super) fn resize(&mut self, columns: usize, rows: usize) {
        if (self.columns, self.rows) == (columns, rows) {
            return;
        }
        let size = columns * rows;
        self.next.cells.resize(size, Cell::default());
        for ix in self.current.wet.drain(..) {
            let cell = mem::take(&mut self.current.cells[ix]);
            let (x, y) = (ix % self.columns, ix / self.columns);
            if x < columns && y < rows {
                let ix = y * columns + x;
                self.next.cells[ix] = cell;
                self.next.wet.push(ix);
            }
        }
        self.current.cells.resize(size, Cell::default());
        mem::swap(&mut self.current, &mut self.next);
        self.columns = columns;
        self.rows = rows;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.current.wet.is_empty()
    }

    pub(super) fn wet(&self) -> impl Iterator<Item = (usize, usize, Fall)> + '_ {
        self.current.wet.iter().map(|&ix| {
            (
                ix % self.columns,
                ix / self.columns,
                self.current.cells[ix].fall(),
            )
        })
    }

    pub(super) fn at(&self, x: usize, y: usize) -> Fall {
        if x < self.columns && y < self.rows {
            self.current.cells[y * self.columns + x].fall()
        } else {
            Fall::default()
        }
    }

    pub(super) fn step(&mut self, spawn: bool, tuning: Rain, edge: impl Fn(isize, isize) -> bool) {
        if self.columns == 0 || self.rows == 0 || (!spawn && self.is_empty()) {
            return;
        }
        self.fraction += tuning.speed_percent();
        while self.fraction >= 100 {
            self.fraction -= 100;
            self.advance(spawn, tuning, &edge);
        }
    }

    fn advance(&mut self, spawn: bool, tuning: Rain, edge: &impl Fn(isize, isize) -> bool) {
        let (columns, rows) = (self.columns, self.rows);
        let inside = |x: isize, y: isize| (x as usize) < columns && (y as usize) < rows;
        let marked = |x, y| inside(x, y) && edge(x, y);
        let linger = tuning.linger() as u16;
        let tracer_span = 1 + tuning.trail() as u16;
        for ix in self.current.wet.drain(..) {
            let Cell { head, mut trail } = mem::take(&mut self.current.cells[ix]);
            if let Some(head) = head {
                trail.open = Glow::full(head.length);
                trail.lingering = Glow::full(head.length * linger);
                if head.heading != Heading::Straight {
                    trail.tracer = Glow::full(tracer_span);
                }
                let (x, y, heading) = head.heading.neighbor(ix % columns, ix / columns, marked);
                if inside(x, y) {
                    self.next
                        .arrive(y as usize * columns + x as usize, Head { heading, ..head });
                }
            }
            trail.dim();
            if trail.is_lit() {
                self.next.activate(ix).trail = trail;
            }
        }
        if spawn {
            let chance = tuning.tracer_chance_per_mille();
            for first in (0..columns).step_by(COLUMNS_PER_DROP) {
                let roll = noise(first as u64, self.generation, 1);
                let column = first + roll as usize % COLUMNS_PER_DROP;
                if column < columns {
                    let heading = if (roll >> 32) % 1000 >= chance {
                        Heading::Straight
                    } else if marked(column as isize, 0) {
                        Heading::Following {
                            across: 0,
                            may_turn: true,
                        }
                    } else {
                        Heading::Seeking { across: 0 }
                    };
                    let length = tuning.length(6 + (roll >> 8) % 20) as u16;
                    self.next.arrive(column, Head { heading, length });
                }
            }
        }
        self.generation = self.generation.wrapping_add(1);
        mem::swap(&mut self.current, &mut self.next);
    }
}

#[cfg(test)]
mod tests {
    use super::{Automaton, Fall, GLYPH_SPREAD, Head, Heading, RANKED, Rain, glyph};
    use crate::ui::conversation::cootje::tuning::RainKnob;

    fn grid(columns: usize, rows: usize) -> Automaton {
        let mut grid = Automaton::default();
        grid.resize(columns, rows);
        grid
    }

    fn drop_at(grid: &mut Automaton, x: usize, y: usize, heading: Heading, length: u16) {
        grid.current
            .arrive(y * grid.columns + x, Head { heading, length });
    }

    fn clear_sky(_: isize, _: isize) -> bool {
        false
    }

    #[test]
    fn new_heads_only_enter_at_the_top_and_propagate_one_neighbor_per_generation() {
        let rain = Rain::default();
        let mut grid = grid(256, 200);
        grid.step(true, rain, clear_sky);
        let starts: Vec<_> = grid
            .wet()
            .map(|(x, y, fall)| {
                assert_eq!(y, 0);
                assert!(fall.head);
                x
            })
            .collect();
        assert!(!starts.is_empty());
        for row in 1..5 {
            grid.step(false, rain, clear_sky);
            for &x in &starts {
                assert!(grid.at(x, row).head);
                assert!(!grid.at(x, row - 1).head);
                assert_eq!(grid.at(x, row + 1), Fall::default());
            }
            assert_eq!(grid.wet().count(), starts.len() * (row + 1));
        }
    }

    #[test]
    fn a_lone_tracer_in_a_large_dry_pane_probes_only_its_neighborhood() {
        let mut grid = grid(256, 200);
        drop_at(&mut grid, 120, 45, Heading::Seeking { across: 0 }, 3);
        grid.step(false, Rain::default(), |x, y| {
            assert!(x.abs_diff(120) <= 1 && y.abs_diff(45) <= 1);
            false
        });
        let wet: Vec<_> = grid.wet().map(|(x, y, _)| (x, y)).collect();
        assert_eq!(wet.len(), 2);
        assert!(wet.contains(&(120, 45)) && wet.contains(&(120, 46)));
    }

    #[test]
    fn open_trails_fade_then_the_longer_reflection_goes_dark_without_respawning() {
        let rain = Rain::default().with(RainKnob::Linger, 2.);
        let mut grid = grid(1, 2);
        drop_at(&mut grid, 0, 0, Heading::Straight, 4);
        let mut previous = grid.at(0, 0);
        for age in 1..=8 {
            grid.step(false, rain, clear_sky);
            let now = grid.at(0, 0);
            assert!(!now.head);
            assert_eq!(now.open > 0, age < 4);
            assert_eq!(now.lingering > 0, age < 8);
            assert!(now.open < previous.open || now.open == 0);
            assert!(now.lingering < previous.lingering);
            previous = now;
        }
        for _ in 0..10 {
            grid.step(false, rain, clear_sky);
            assert!(grid.is_empty());
        }
    }

    #[test]
    fn colliding_heads_merge_without_changing_course_with_iteration_order() {
        let edge = |x, y| y == 2 && (1..=4).contains(&x);
        let inputs = [
            (2, 1, Heading::Straight),
            (
                1,
                2,
                Heading::Following {
                    across: 1,
                    may_turn: false,
                },
            ),
        ];
        let simulate = |reverse: bool| {
            let mut grid = grid(5, 5);
            for i in 0..2 {
                let (x, y, heading) = inputs[if reverse { 1 - i } else { i }];
                drop_at(&mut grid, x, y, heading, 4);
            }
            for x in 2..=4 {
                grid.step(false, Rain::default(), edge);
                assert!(grid.at(x, 2).head);
                assert_eq!(grid.at(x, 2).tracer, 255);
                assert_eq!(grid.wet().filter(|(_, _, f)| f.head).count(), 1);
            }
            let mut cells: Vec<_> = grid.wet().collect();
            cells.sort_unstable_by_key(|&(x, y, _)| (x, y));
            cells
        };
        assert_eq!(simulate(false), simulate(true));
    }

    #[test]
    fn a_tracer_follows_a_ledge_and_slope_then_falls_off_without_retracing_the_ledge() {
        let edge = |x, y| (y == 1 && (0..=2).contains(&x)) || (x, y) == (3, 2);
        let rain = Rain::default().with(RainKnob::TracerTrail, 2.);
        let mut grid = grid(5, 5);
        drop_at(&mut grid, 0, 0, Heading::Seeking { across: 0 }, 3);
        for (x, y) in [(0, 1), (1, 1), (2, 1), (3, 2), (3, 3), (3, 4)] {
            grid.step(false, rain, edge);
            assert!(grid.at(x, y).head);
        }
        assert_eq!(grid.at(3, 4).tracer, 255);
        assert!(grid.at(3, 3).tracer > grid.at(3, 2).tracer);
        assert!(grid.at(3, 2).tracer > 0);
        assert_eq!(grid.at(2, 1).tracer, 0);
        grid.step(false, rain, edge);
        assert!(grid.wet().all(|(_, _, f)| !f.head));
    }

    #[test]
    fn a_tracer_keeps_its_direction_when_it_lands_on_another_flat_edge() {
        for (start, next, onward, end) in [(1, 2, 4, 5), (5, 4, 2, 1)] {
            let edge = |x, y| match y {
                1 => (start.min(3)..=start.max(3)).contains(&(x as usize)),
                4 | 7 => (1..=5).contains(&x),
                _ => false,
            };
            let mut grid = grid(7, 9);
            drop_at(&mut grid, start, 0, Heading::Seeking { across: 0 }, 3);
            for (x, y) in [
                (start, 1),
                (next, 1),
                (3, 1),
                (3, 2),
                (3, 3),
                (3, 4),
                (onward, 4),
                (end, 4),
                (end, 5),
                (end, 6),
                (end, 7),
                (end, 8),
            ] {
                grid.step(false, Rain::default(), edge);
                let fall = grid.at(x, y);
                assert!(fall.head, "expected the drop at ({x}, {y})");
                assert_eq!(fall.tracer, 255);
            }
        }
    }

    #[test]
    fn resizing_keeps_the_intersection_without_wrapping_or_recovering_clipped_drops() {
        let mut grid = grid(6, 8);
        for (x, y) in [(1, 1), (5, 0), (0, 6)] {
            drop_at(&mut grid, x, y, Heading::Straight, 3);
        }
        grid.step(false, Rain::default(), clear_sky);
        let kept: Vec<_> = grid.wet().filter(|&(x, y, _)| x < 3 && y < 4).collect();
        grid.resize(3, 4);
        grid.resize(11, 12);
        assert_eq!(grid.wet().count(), kept.len());
        for (x, y, fall) in kept {
            assert_eq!(grid.at(x, y), fall);
        }
        grid.step(false, Rain::default(), clear_sky);
        assert!(grid.at(1, 3).head);
        grid.resize(0, 4);
        grid.resize(4, 4);
        assert!(grid.is_empty());
        assert_eq!(grid.at(1, 3), Fall::default());
    }

    #[test]
    fn speed_scales_complete_local_generations_including_fractional_ticks() {
        let travelled = |speed| {
            let mut grid = grid(1, 32);
            drop_at(&mut grid, 0, 0, Heading::Straight, 3);
            for _ in 0..10 {
                grid.step(
                    false,
                    Rain::default().with(RainKnob::Speed, speed),
                    clear_sky,
                );
            }
            grid.wet().find(|(_, _, fall)| fall.head).unwrap().1
        };
        assert_eq!(
            (travelled(10.), travelled(100.), travelled(250.)),
            (1, 10, 25)
        );
    }

    #[test]
    fn seeded_drops_use_the_tracing_chance_and_drop_length() {
        let rain = Rain::default().with(RainKnob::TracerChance, 0.);
        let mut ordinary = grid(256, 4);
        let mut longer = grid(256, 4);
        let often = rain
            .with(RainKnob::TracerChance, 25.)
            .with(RainKnob::DropLength, 200.);
        let mut traced = false;
        let mut brighter = false;
        for _ in 0..30 {
            ordinary.step(true, rain, clear_sky);
            longer.step(true, often, clear_sky);
            for (x, y, fall) in ordinary.wet() {
                let other = longer.at(x, y);
                assert_eq!(other.head, fall.head);
                assert_eq!(fall.tracer, 0);
                traced |= other.tracer == 255;
                brighter |= other.open > fall.open;
            }
        }
        assert!(traced && brighter);
    }

    #[test]
    fn brighter_cells_get_heavier_glyphs_that_flicker_slowly() {
        let rank = |glyph: u8| {
            RANKED
                .iter()
                .position(|&ranked| ranked == glyph)
                .expect("a rain glyph")
        };
        let mut changes = 0;
        for tick in 0..600 {
            let (faint, bright) = (glyph(5, 9, tick, 0), glyph(5, 9, tick, 255));
            assert!(faint.is_ascii_graphic() && bright.is_ascii_graphic());
            assert!(rank(faint) < GLYPH_SPREAD as usize);
            assert!(rank(bright) >= RANKED.len() - GLYPH_SPREAD as usize);
            assert_eq!(bright, glyph(5, 9, tick, 255));
            changes += usize::from(bright != glyph(5, 9, tick + 1, 255));
        }
        assert!(changes > 0 && changes < 150, "{changes}");
    }
}
