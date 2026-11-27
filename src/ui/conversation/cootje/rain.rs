const RANKED: &[u8] = b".-':;!|+/\\=<>*[]?T7{}YJI1CFV32XZ6945PUSEKH#O&D%0R8QNMBW$";
const GLYPH_SPREAD: u64 = 14;
const STREAMS: usize = 2;
const UNIT: u64 = 256;
const SLOWEST: u64 = 100;
const SPEED_SPREAD: u64 = 220;
const SHORTEST: u64 = 6;
const LENGTH_SPREAD: u64 = 20;
const LINGER: u64 = 4;
const GLYPH_TICKS: u64 = 9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Fall {
    pub(super) head: bool,
    pub(super) open: u8,
    pub(super) lingering: u8,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Stream {
    speed: u64,
    length: u64,
    cycle: u64,
    offset: u64,
}

fn mix(value: u64) -> u64 {
    let value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

fn noise(a: u64, b: u64, c: u64) -> u64 {
    mix(mix(mix(a.wrapping_add(0x9e37_79b9_7f4a_7c15)) ^ b) ^ c)
}

pub(super) fn glyph(column: usize, row: usize, tick: u64, weight: u8) -> u8 {
    let (column, row) = (column as u64, row as u64);
    let turn = (tick + noise(column, row, 0) % GLYPH_TICKS) / GLYPH_TICKS;
    let lightest = u64::from(weight) * (RANKED.len() as u64 - GLYPH_SPREAD) / 255;
    RANKED[(lightest + noise(column, row, turn + 1) % GLYPH_SPREAD) as usize]
}

pub(super) fn streams(column: usize, rows: usize) -> [Stream; STREAMS] {
    std::array::from_fn(|stream| {
        let roll = |salt: u64| noise(column as u64, stream as u64, salt);
        let length = SHORTEST + roll(1) % LENGTH_SPREAD;
        let cycle = rows as u64 + length + roll(2) % (rows as u64 + 1);
        Stream {
            speed: SLOWEST + roll(3) % SPEED_SPREAD,
            length,
            cycle,
            offset: roll(4) % cycle,
        }
    })
}

fn fade(depth: u64, length: u64) -> u8 {
    (255 * length.saturating_sub(depth) / length) as u8
}

impl Stream {
    fn fall(self, row: usize, tick: u64) -> Fall {
        let head = (tick * self.speed / UNIT + self.offset) % self.cycle;
        let depth = (head + self.cycle - row as u64 % self.cycle) % self.cycle;
        Fall {
            head: depth == 0,
            open: fade(depth, self.length),
            lingering: fade(depth, (self.length * LINGER).min(self.cycle - 1)),
        }
    }
}

pub(super) fn fall(streams: &[Stream; STREAMS], row: usize, tick: u64) -> Fall {
    streams
        .iter()
        .map(|stream| stream.fall(row, tick))
        .fold(Fall::default(), |wet, fall| Fall {
            head: wet.head || fall.head,
            open: wet.open.max(fall.open),
            lingering: wet.lingering.max(fall.lingering),
        })
}

#[cfg(test)]
mod tests {
    use super::{GLYPH_SPREAD, RANKED, fall, glyph, streams};

    const ROWS: usize = 80;
    const COLUMNS: usize = 160;
    const TICKS: u64 = 600;

    #[test]
    fn every_column_rains_part_of_the_time_and_code_lingers_longer_than_it_falls() {
        let (mut open, mut lingering) = (0, 0);
        for column in 0..COLUMNS {
            let streams = streams(column, ROWS);
            let mut lit = 0;
            for tick in 0..TICKS {
                for row in 0..ROWS {
                    let fall = fall(&streams, row, tick);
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
            let streams = streams(column, ROWS);
            for tick in (0..TICKS).step_by(7) {
                let falls: Vec<_> = (0..ROWS).map(|row| fall(&streams, row, tick)).collect();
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
        let streams = streams(3, ROWS);
        let head = |tick| (0..ROWS).find(|&row| fall(&streams, row, tick).head);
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
}
