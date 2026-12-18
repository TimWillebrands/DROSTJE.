use super::{Pose, Shot, field::FULL, poses::sweep};
use std::ops::Range;

struct Sheet {
    columns: usize,
    eyes: Range<usize>,
    rows: &'static [&'static str],
}

const GAP: usize = 3;
const SHEETS: &[Sheet] = &[
    Sheet {
        columns: 24,
        eyes: 3..8,
        rows: &[
            r"       .:------:.                 .:------:.             *   .:------:.   *             .:------:.",
            r" \   .:' .::::. ':.   +         .:' .::::. ':.             .:' .::::. ':.         </> .:' .::::. ':.",
            r"  ~.:' .::...    ':.          .:' .::...    ':.          .:' .::...    ':.          .:' .::...    ':.",
            r" .-./  +ooo+  +ooo+ :\       /:   +ooo+  +ooo+ :\       /:   +ooo+  +ooo+ :\       /:   +ooo+  +ooo+ :\",
            r"(   ) C      O     O:|       |:  C      O     O:|     ()|:  C      O     O:|()     |:  C      O     O:|",
            r" '-.| C      O     O:|       |:  C      O     O:|     \ |:  C      O     O:| /     |:  C      O     O:|",
            r"  \|  C      O     O:|       |:  C      O     O:|      \|:  C      O     O:|/      |:  C      O     O:|",
            r"  \:.  +ooo+  +ooo+ :/       \:.  +ooo+  +ooo+ :/       \:.  +ooo+  +ooo+ :/       \:.  +ooo+  +ooo+ :/",
            r"   ':.   \____/  .:.'         ':.   \____/  .:.'         ':.   \____/  .:.'         ':.   \____/  .:.'",
            r"     '-:.      .:-'\          .-------..-------.           '-:.      .:-'           .----------------.",
            r"        '-:..:-'  (_)        (| ..... || ..... |)             '-:..:-'             (|       >_       |)",
            r"     .---'    '---.          (| ..    ||  ...  |)          .---'    '---.           |                |",
            r"    (_____)  (_____)          '-------''-------'          (_____)  (_____)        __'----------------'__",
        ],
    },
    Sheet {
        columns: 20,
        eyes: 2..6,
        rows: &[
            r"      .:----:.               .:----:.            *  .:----:.  *            .:----:.",
            r"  ~ .:'.:::..':.  *        .:'.:::..':.           .:'.:::..':.       </> .:'.:::..':.",
            r" .-./+ooo+ +ooo+\         /:+ooo+ +ooo+\       . /:+ooo+ +ooo+\ .       /:+ooo+ +ooo+\",
            r"(  ) C     O   O:|       |: C     O   O:|     ()|: C     O   O:|()     |: C     O   O:|",
            r" \ | C     O   O:|       |: C     O   O:|     \ |: C     O   O:| /     |: C     O   O:|",
            r"  \| +ooo+ +ooo+:|       |: +ooo+ +ooo+:|      \|: +ooo+ +ooo+:|/      |: +ooo+ +ooo+:|",
            r"   \:. \____/ .:/         \:. \____/ .:/         \:. \____/ .:/         \:. \____/ .:/",
            r"    ':.      .:'\         .------..------.        ':.      .:'          .-------------.",
            r"      '-:..:-' (_)       (| .... || .... |)         '-:..:-'           (|     >_      |)",
            r"      .--'  '--.         (| ...  ||  ... |)        .--'  '--.           |             |",
            r"     (____)(____)         '------''------'        (____)(____)         _'-------------'_",
        ],
    },
    Sheet {
        columns: 16,
        eyes: 2..5,
        rows: &[
            r"     .:--:.             .:--:.          *  .:--:.  *          .:--:.",
            r" ~ .:'.::.':. *       .:'.::.':.         .:'.::.':.      <> .:'.::.':.",
            r" ./ +oo+ +oo+:\      /:+oo+ +oo+:\      /:+oo+ +oo+:\      /:+oo+ +oo+:\",
            r"()| C    O  O:|     |: C    O  O:|    o|: C    O  O:|o    |: C    O  O:|",
            r" \| +oo+ +oo+:|     |: +oo+ +oo+:|    \|: +oo+ +oo+:|/    |: +oo+ +oo+:|",
            r"  \.: \__/ :./       \.: \__/ :./       \.: \__/ :./       \.: \__/ :./",
            r"   ':.    .:'        .----..----.        ':.    .:'        .----------.",
            r"    .':--:'.        (| -- || -- |)        .':--:'.        (|    >_    |)",
            r"   (___)(___)        '----''----'        (___)(___)        '----------'",
        ],
    },
    Sheet {
        columns: 12,
        eyes: 2..3,
        rows: &[
            r"   .:--:.         .:--:.         .:--:.         .:--:.",
            r"~.' .:.  '.     .' .:.  '.    *.' .:.  '.*    .' .:.  '.",
            r"o|  C  O  |     |  C  O  |    o|  C  O  |o    |  C  O  |",
            r"\|: \__/ :|     |: \__/ :|    \|: \__/ :|/    |: \__/ :|",
            r" ':.    .:'     .---..---.     ':.    .:'     .--------.",
            r"   '-..-'      (| - || - |)      '-..-'      (|   >_   |)",
            r"  (__) (__)     '---''---'      (__) (__)     '--------'",
        ],
    },
    Sheet {
        columns: 9,
        eyes: 1..2,
        rows: &[
            r"  .---.       .---.       .---.       .---.",
            r"o( C O )     ( C O )    *( C O )*    ( C O )",
            r"\| \_/ |     | \_/ |    \| \_/ |/    | \_/ |",
            r"  '---'      .--..--.     '---'      (| >_ |)",
            r" (_) (_)     (_/||\_)    (_) (_)      '----'",
        ],
    },
];

#[derive(Clone, Copy, Default)]
pub(super) struct Stroke {
    pub(super) glyph: u8,
    pub(super) glow: u8,
    pub(super) pale: u8,
}

pub(super) struct Portrait {
    sheet: &'static Sheet,
    left: usize,
    top: usize,
}

impl Portrait {
    pub(super) fn fit(columns: usize, rows: usize) -> Option<Self> {
        let sheet = SHEETS
            .iter()
            .find(|s| s.rows.len() <= rows && s.columns <= columns)?;
        Some(Self {
            sheet,
            left: (columns - sheet.columns) / 2,
            top: rows - sheet.rows.len(),
        })
    }

    pub(super) fn at(&self, shot: Shot, column: usize, row: usize) -> Stroke {
        let sheet = self.sheet;
        if row < self.top || !(self.left..self.left + sheet.columns).contains(&column) {
            return Stroke::default();
        }
        let x = column - self.left;
        let y = row - self.top;
        let glyph = |pose: Pose| {
            let index = pose as usize * (sheet.columns + GAP) + x;
            sheet.rows[y].as_bytes().get(index).copied().unwrap_or(b' ')
        };
        let (mark, weight) = match shot {
            Shot::Hold(pose) | Shot::Appear { pose, .. } => (glyph(pose), FULL),
            Shot::Morph { from, step } => {
                let before = glyph(from);
                let after = glyph(from.after(1));
                let progress = sweep(step, y as f32 / sheet.rows.len() as f32);
                if before == after {
                    (before, FULL)
                } else if after == b' ' || (before != b' ' && progress < FULL / 2) {
                    (before, FULL - progress)
                } else {
                    (after, progress)
                }
            }
        };
        if mark == b' ' {
            return Stroke::default();
        }
        let center = (sheet.columns / 5..sheet.columns - sheet.columns / 5).contains(&x);
        let (glow, pale) =
            if center && sheet.eyes.contains(&y) && matches!(mark, b'o' | b'O' | b'C') {
                (255, 255)
            } else if center && y == sheet.eyes.end {
                (235, 190)
            } else {
                match mark {
                    b':' | b'~' => (115, 20),
                    b'*' | b'+' | b'>' => (208, 155),
                    _ => (192, 75),
                }
            };
        Stroke {
            glyph: mark,
            glow: (glow * weight / FULL) as u8,
            pale,
        }
    }
}
