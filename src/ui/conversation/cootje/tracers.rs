use super::rain::noise;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Heading {
    Straight,
    Seeking { across: i8 },
    Following { across: i8, may_turn: bool },
}

impl Heading {
    pub(super) fn neighbor(
        self,
        column: usize,
        row: usize,
        edge: impl Fn(isize, isize) -> bool,
    ) -> (isize, isize, Self) {
        let x = column as isize;
        let y = row as isize;
        match self {
            Self::Straight => (x, y + 1, self),
            Self::Seeking { across } => {
                if edge(x, y + 1) {
                    (
                        x,
                        y + 1,
                        Self::Following {
                            across,
                            may_turn: across == 0,
                        },
                    )
                } else {
                    (x, y + 1, self)
                }
            }
            Self::Following { across, may_turn } => {
                let side = if across != 0 {
                    across
                } else if noise(column as u64, row as u64, 3).is_multiple_of(2) {
                    1
                } else {
                    -1
                };
                let options = if across == 0 {
                    [(side, 0), (-side, 0), (side, 1), (-side, 1), (0, 1)]
                } else {
                    [(side, 0), (side, 1), (0, 1), (-side, 1), (-side, 0)]
                };
                let count = if across != 0 && !may_turn { 4 } else { 5 };
                for &(dx, dy) in &options[..count] {
                    let next_x = x + isize::from(dx);
                    if edge(next_x, y + dy) {
                        let heading = Self::Following {
                            across: if dx == 0 { across } else { dx },
                            may_turn: dy != 0,
                        };
                        return (next_x, y + dy, heading);
                    }
                }
                (x, y + 1, Self::Seeking { across })
            }
        }
    }
}
