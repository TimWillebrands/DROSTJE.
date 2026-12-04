use super::{edges::Edges, rain::noise, tuning::Rain};
use std::{collections::VecDeque, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heading {
    Falling,
    Tracing { across: isize, may_turn: bool },
}

type Cell = (usize, usize);

fn step(
    edges: &Edges,
    rows: usize,
    (column, row): Cell,
    heading: Heading,
) -> Option<(Cell, Heading)> {
    let (column, row) = (column as isize, row as isize);
    let edge = |dx: isize, dy: isize| edges.at(column + dx, row + dy);
    let moved = |dx: isize, dy: isize, heading: Heading| {
        let (column, row) = (column + dx, row + dy);
        (column >= 0 && (row as usize) < rows).then_some(((column as usize, row as usize), heading))
    };
    let tracing = |across: isize, may_turn: bool| Heading::Tracing { across, may_turn };
    match heading {
        Heading::Falling => moved(
            0,
            1,
            if edge(0, 1) {
                tracing(0, true)
            } else {
                Heading::Falling
            },
        ),
        Heading::Tracing { across: 0, .. } => {
            let side = if noise(column as u64, row as u64, 3).is_multiple_of(2) {
                1
            } else {
                -1
            };
            [(side, 0), (-side, 0), (side, 1), (-side, 1), (0, 1)]
                .into_iter()
                .find(|&(dx, dy)| edge(dx, dy))
                .map_or_else(
                    || moved(0, 1, Heading::Falling),
                    |(dx, dy)| moved(dx, dy, tracing(dx, dy > 0)),
                )
        }
        Heading::Tracing { across, may_turn } => {
            let options = [
                (across, 0, tracing(across, false)),
                (across, 1, tracing(across, true)),
                (0, 1, tracing(across, true)),
                (-across, 1, tracing(-across, true)),
            ];
            options
                .into_iter()
                .chain(may_turn.then_some((-across, 0, tracing(-across, false))))
                .find(|&(dx, dy, _)| edge(dx, dy))
                .map_or_else(
                    || moved(0, 1, Heading::Falling),
                    |(dx, dy, heading)| moved(dx, dy, heading),
                )
        }
    }
}

pub(super) fn path(
    edges: &Edges,
    rows: usize,
    start: usize,
    steps: usize,
    length: usize,
) -> Vec<Cell> {
    let mut trail: VecDeque<Option<Cell>> = VecDeque::with_capacity(length + 2);
    let mut now = Some(((start, 0), Heading::Falling));
    trail.push_back(Some((start, 0)));
    for _ in 0..steps {
        now = now.and_then(|(cell, heading)| step(edges, rows, cell, heading));
        trail.push_back(now.map(|(cell, _)| cell));
        if trail.len() > length + 1 {
            trail.pop_front();
        }
    }
    trail.into_iter().flatten().collect()
}

pub(super) fn trails(
    edges: &Edges,
    span: Range<usize>,
    rows: usize,
    tick: u64,
    rain: Rain,
) -> Vec<Vec<Cell>> {
    let width = span.len();
    if width == 0 || rows == 0 {
        return Vec::new();
    }
    let lifetime = (rows * 2 + width) as u64;
    (0..rain.tracers(width) as u64)
        .filter_map(|tracer| {
            let period = lifetime + noise(tracer, 1, 0) % lifetime;
            let shifted = tick + noise(tracer, 2, 0) % period;
            let age = shifted % period;
            (age < lifetime).then(|| {
                let start =
                    span.start + (noise(tracer, shifted / period, 4) % width as u64) as usize;
                path(edges, rows, start, age as usize, rain.trail())
            })
        })
        .filter(|trail| !trail.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Edges, Rain, path, trails};
    use crate::ui::conversation::cootje::{rain::noise, tuning::RainKnob};

    const COLUMNS: usize = 40;
    const ROWS: usize = 30;
    const TRAIL: usize = 12;

    fn edges(marked: impl Fn(usize, usize) -> bool) -> Edges {
        let marks: Vec<bool> = (0..ROWS)
            .flat_map(|row| (0..COLUMNS).map(move |column| (column, row)))
            .map(|(column, row)| marked(column, row))
            .collect();
        Edges::from_marks(&marks, COLUMNS, ROWS)
    }

    fn whole(edges: &Edges, start: usize) -> Vec<(usize, usize)> {
        let mut cells = Vec::new();
        for steps in 0..ROWS * COLUMNS {
            let trail = path(edges, ROWS, start, steps, TRAIL);
            match trail.last() {
                Some(&head) if trail.len() == steps.min(TRAIL) + 1 => cells.push(head),
                _ => break,
            }
        }
        cells
    }

    #[test]
    fn without_edges_a_drop_falls_straight_through_and_leaves() {
        let run = whole(&edges(|_, _| false), 7);
        assert_eq!(run, (0..ROWS).map(|row| (7, row)).collect::<Vec<_>>());
        assert!(path(&edges(|_, _| false), ROWS, 7, ROWS + TRAIL + 3, TRAIL).is_empty());
    }

    #[test]
    fn a_drop_runs_along_a_ledge_and_drops_off_its_end() {
        let ledge = edges(|column, row| row == 10 && (5..20).contains(&column));
        let run = whole(&ledge, 12);
        let on_ledge: Vec<_> = run.iter().copied().filter(|&(_, row)| row == 10).collect();
        assert!(on_ledge.len() > 5, "{run:?}");
        let (end, _) = *on_ledge.last().expect("it reached the ledge");
        assert!(end == 5 || end == 19, "it ran to an end: {run:?}");
        assert_eq!(run.last(), Some(&(end, ROWS - 1)), "then it fell: {run:?}");
    }

    #[test]
    fn a_drop_follows_an_edge_down_but_never_up() {
        let slope = edges(|column, row| row >= 10 && column == 10 + (row - 10));
        let run = whole(&slope, 10);
        assert!(
            run.contains(&(15, 15)) && run.contains(&(19, 19)),
            "{run:?}"
        );

        let rising = edges(|column, row| row <= 20 && column + row == 30);
        let run = whole(&rising, 10);
        assert!(run.contains(&(10, 20)));
        assert!(
            run.iter().all(|&(column, _)| column <= 10),
            "it never climbs: {run:?}"
        );
        assert_eq!(run.last(), Some(&(10, ROWS - 1)));
    }

    #[test]
    fn on_any_edges_a_drop_only_moves_sideways_or_down_and_never_revisits() {
        for seed in 0..60 {
            let random =
                edges(|column, row| noise(column as u64, row as u64, seed).is_multiple_of(3));
            let run = whole(&random, (seed as usize * 7) % COLUMNS);
            assert_eq!(
                run.last().map(|&(_, row)| row),
                Some(ROWS - 1),
                "seed {seed}"
            );
            for pair in run.windows(2) {
                let ((c0, r0), (c1, r1)) = (pair[0], pair[1]);
                assert!(r1 == r0 || r1 == r0 + 1, "seed {seed}: {pair:?}");
                assert!(
                    c0.abs_diff(c1) <= 1 && pair[0] != pair[1],
                    "seed {seed}: {pair:?}"
                );
            }
            let mut seen = run.clone();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), run.len(), "seed {seed}");
        }
    }

    #[test]
    fn only_a_few_tracers_run_at_once_and_each_keeps_a_short_trail() {
        let outline = edges(|column, row| row == 12 || column == 20);
        let mut busiest = 0;
        let mut seen = 0;
        for tick in 0..2000 {
            let now = trails(&outline, 0..COLUMNS * 3, ROWS, tick, Rain::default());
            assert_eq!(
                now,
                trails(&outline, 0..COLUMNS * 3, ROWS, tick, Rain::default())
            );
            busiest = busiest.max(now.len());
            seen += now.len();
            for trail in now {
                assert!(trail.len() <= TRAIL + 1);
            }
        }
        assert!(
            busiest <= 3 && seen > 0,
            "{busiest} at once, {seen} in total"
        );
        assert!(trails(&outline, 0..0, ROWS, 5, Rain::default()).is_empty());
    }

    #[test]
    fn the_tracing_chance_and_trail_length_come_from_the_rain_settings() {
        let outline = edges(|column, row| row == 12 || column == 20);
        let busiest = |rain: Rain| {
            (0..600)
                .map(|tick| trails(&outline, 0..COLUMNS * 3, ROWS, tick, rain).len())
                .max()
                .unwrap_or(0)
        };
        let off = Rain::default().with(RainKnob::TracerChance, 0.);
        assert_eq!(busiest(off), 0, "a zero chance leaves every drop falling");
        let often = Rain::default().with(RainKnob::TracerChance, 20.);
        assert!(busiest(often) > busiest(Rain::default()));

        let short = Rain::default().with(RainKnob::TracerTrail, 3.);
        for tick in 0..600 {
            for trail in trails(&outline, 0..COLUMNS * 3, ROWS, tick, short) {
                assert!(trail.len() <= 4, "tick {tick}: {trail:?}");
            }
        }
    }
}
