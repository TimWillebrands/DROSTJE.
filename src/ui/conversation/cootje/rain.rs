use super::tuning::Rain;

const RANKED: &[u8] = b".-':;!|+/\\=<>*[]?T7{}YJI1CFV32XZ6945PUSEKH#O&D%0R8QNMBW$";
const GLYPH_SPREAD: u64 = 14;
const STREAMS: usize = 2;
const UNIT: u64 = 256;
const SLOWEST: u64 = 100;
const SPEED_SPREAD: u64 = 220;
const SHORTEST: u64 = 6;
const LENGTH_SPREAD: u64 = 20;
const GLYPH_TICKS: u64 = 9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Fall {
    pub(super) head: bool,
    pub(super) open: u8,
    pub(super) lingering: u8,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Stream {
    head: u64,
    length: u64,
    linger: u64,
    limit: u64,
    cycle: u64,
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

pub(super) fn streams(column: usize, rows: usize, tick: u64, rain: Rain) -> [Stream; STREAMS] {
    streams_since(column, rows, tick, 0, rain)
}

fn streams_since(
    column: usize,
    rows: usize,
    stopped: u64,
    elapsed: u64,
    rain: Rain,
) -> [Stream; STREAMS] {
    std::array::from_fn(|stream| {
        let roll = |salt: u64| noise(column as u64, stream as u64, salt);
        let length = rain.length(SHORTEST + roll(1) % LENGTH_SPREAD);
        let cycle = rows as u64 + length + roll(2) % (rows as u64 + 1);
        let speed = rain.speed(SLOWEST + roll(3) % SPEED_SPREAD);
        let travel = stopped * speed;
        let head = (travel / UNIT + roll(4) % cycle) % cycle;
        let onward = elapsed.saturating_mul(speed).saturating_add(travel % UNIT) / UNIT;
        Stream {
            head: head + onward,
            length,
            limit: rows as u64 + onward,
            linger: (length * rain.linger()).min(cycle - 1),
            cycle,
        }
    })
}

pub(super) fn runoff(
    column: usize,
    cutoff_rows: usize,
    rows: usize,
    stopped: u64,
    tick: u64,
    rain: Rain,
) -> (std::ops::Range<usize>, [Stream; STREAMS]) {
    let streams = streams_since(column, cutoff_rows, stopped, tick - stopped, rain);
    let (mut first, mut end) = (rows as u64, 0);
    for stream in streams {
        let tail = stream.linger.saturating_sub(1);
        let limit = stream.limit.min(rows as u64);
        for head in [stream.head, stream.head + stream.cycle] {
            let start = head.saturating_sub(tail);
            if start < limit {
                first = first.min(start);
                end = end.max((head + 1).min(limit));
            }
        }
    }
    (first.min(end) as usize..end as usize, streams)
}

fn fade(depth: u64, length: u64) -> u8 {
    (255 * length.saturating_sub(depth) / length) as u8
}

impl Stream {
    fn fall(self, row: usize) -> Fall {
        let row = row as u64;
        if row >= self.limit {
            return Fall::default();
        }
        let depth = if self.head >= row {
            self.head - row
        } else {
            self.head + self.cycle - row
        };
        if depth >= self.linger {
            return Fall::default();
        }
        Fall {
            head: depth == 0,
            open: fade(depth, self.length),
            lingering: fade(depth, self.linger),
        }
    }
}

pub(super) fn fall(streams: &[Stream; STREAMS], row: usize) -> Fall {
    let [first, second] = streams.map(|stream| stream.fall(row));
    Fall {
        head: first.head || second.head,
        open: first.open.max(second.open),
        lingering: first.lingering.max(second.lingering),
    }
}

#[cfg(test)]
mod tests {
    use super::{GLYPH_SPREAD, RANKED, Rain, fall, glyph, streams};
    use crate::ui::conversation::cootje::tuning::RainKnob;

    const ROWS: usize = 80;
    const COLUMNS: usize = 160;
    const TICKS: u64 = 600;

    #[test]
    fn every_column_rains_part_of_the_time_and_code_lingers_longer_than_it_falls() {
        let (mut open, mut lingering) = (0, 0);
        for column in 0..COLUMNS {
            let mut lit = 0;
            for tick in 0..TICKS {
                let streams = streams(column, ROWS, tick, Rain::default());
                for row in 0..ROWS {
                    let fall = fall(&streams, row);
                    assert!(fall.lingering >= fall.open, "column {column}");
                    lit += usize::from(fall.open > 0);
                    lingering += usize::from(fall.lingering > 0);
                }
            }
            assert!(lit > 0, "column {column} never rains");
            assert!(lit < ROWS * TICKS as usize / 2, "column {column} is a wall");
            open += lit;
        }
        let cells = COLUMNS * ROWS * TICKS as usize;
        let (open, lingering) = (open * 100 / cells, lingering * 100 / cells);
        assert!((8..=35).contains(&open), "{open}% of open sky is lit");
        assert!(
            (45..=97).contains(&lingering),
            "{lingering}% of the figure is lit"
        );
    }

    #[test]
    fn a_stream_falls_head_first_and_fades_upwards() {
        for column in 0..COLUMNS {
            for tick in (0..TICKS).step_by(7) {
                let streams = streams(column, ROWS, tick, Rain::default());
                let falls: Vec<_> = (0..ROWS).map(|row| fall(&streams, row)).collect();
                for (row, wet) in falls.iter().enumerate() {
                    if wet.head {
                        assert_eq!((wet.open, wet.lingering), (255, 255));
                    } else if let Some(below) = falls.get(row + 1)
                        && wet.open > 0
                    {
                        assert!(
                            below.open > wet.open || below.head,
                            "column {column} tick {tick} row {row}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn heads_move_down_and_wrap_to_the_top() {
        let head =
            |tick| (0..ROWS).find(|&row| fall(&streams(3, ROWS, tick, Rain::default()), row).head);
        let step = |tick| (head(tick), head(tick + 1));
        let moved = (0..TICKS)
            .filter(|&tick| matches!(step(tick), (Some(now), Some(next)) if next > now))
            .count();
        let rose = (0..TICKS)
            .filter(|&tick| matches!(step(tick), (Some(now), Some(next)) if next + 1 == now))
            .count();
        assert!(moved > 0);
        assert_eq!(rose, 0);
    }

    #[test]
    fn runoff_tracks_each_live_head_and_tail_until_its_first_wrap() {
        let rain = Rain::default().with(RainKnob::Speed, 175.);
        let stopped = 17;
        let mut saw_motion = false;
        for column in 0..8 {
            let mut previous = streams(column, ROWS, stopped, rain);
            let mut wrapped = [false; super::STREAMS];
            for elapsed in 1..300 {
                let live = streams(column, ROWS, stopped + elapsed, rain);
                let runoff = super::streams_since(column, ROWS, stopped, elapsed, rain);
                for i in 0..super::STREAMS {
                    wrapped[i] |= live[i].head < previous[i].head;
                    saw_motion |= !wrapped[i] && live[i].head > previous[i].head;
                    for row in 0..ROWS {
                        let actual = runoff[i].fall(row);
                        let expected = live[i].fall(row);
                        if wrapped[i] {
                            assert!(!actual.head && actual.open == 0);
                        } else {
                            assert_eq!((actual.head, actual.open), (expected.head, expected.open));
                        }
                    }
                }
                previous = live;
            }
            assert!(wrapped.into_iter().all(|wrapped| wrapped));
        }
        assert!(saw_motion);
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
        for tick in 0..TICKS {
            let (faint, bright) = (glyph(5, 9, tick, 0), glyph(5, 9, tick, 255));
            assert!(faint.is_ascii_graphic() && bright.is_ascii_graphic());
            assert!(rank(faint) < GLYPH_SPREAD as usize);
            assert!(rank(bright) >= RANKED.len() - GLYPH_SPREAD as usize);
            assert_eq!(bright, glyph(5, 9, tick, 255));
            changes += usize::from(bright != glyph(5, 9, tick + 1, 255));
        }
        assert!(changes > 0 && changes < TICKS as usize / 4, "{changes}");
    }

    fn lit_cells(rain: Rain) -> (usize, usize) {
        let (mut open, mut lingering) = (0, 0);
        for column in 0..COLUMNS {
            for tick in (0..TICKS).step_by(5) {
                let streams = streams(column, ROWS, tick, rain);
                for row in 0..ROWS {
                    let fall = fall(&streams, row);
                    open += usize::from(fall.open > 0);
                    lingering += usize::from(fall.lingering > 0);
                }
            }
        }
        (open, lingering)
    }

    #[test]
    fn longer_drops_and_lingering_light_more_of_the_pane() {
        let (open, lingering) = lit_cells(Rain::default());
        let long = Rain::default().with(RainKnob::DropLength, 300.);
        assert!(lit_cells(long).0 > open * 2, "longer drops cover more sky");
        let brief = Rain::default().with(RainKnob::Linger, 1.);
        let (brief_open, brief_lingering) = lit_cells(brief);
        assert_eq!(brief_open, open, "lingering leaves falling drops alone");
        assert!(brief_lingering < lingering);
    }

    #[test]
    fn faster_rain_moves_its_heads_further_per_tick() {
        let travelled = |rain: Rain| -> u64 {
            (0..COLUMNS)
                .map(|column| {
                    let head = |tick| streams(column, ROWS, tick, rain)[0].head;
                    let (start, end) = (head(0), head(10));
                    let cycle = streams(column, ROWS, 0, rain)[0].cycle;
                    (end + cycle - start) % cycle
                })
                .sum()
        };
        let slow = travelled(Rain::default().with(RainKnob::Speed, 50.));
        let usual = travelled(Rain::default());
        let fast = travelled(Rain::default().with(RainKnob::Speed, 200.));
        assert!(slow < usual && usual < fast, "{slow} < {usual} < {fast}");
    }
}
