use super::field::{FULL, Field, Touch, keyed_out};
use gpui_kit::RenderImage;
use image::{ImageError, RgbaImage};
use std::sync::Arc;

pub(super) const STEPS: usize = 18;
pub(super) const HOLD_TICKS: u64 = 240;
pub(super) const CYCLE_TICKS: u64 = Pose::ALL.len() as u64 * (HOLD_TICKS + STEPS as u64);
const BANDS: u32 = 24;
const SWEEP: u32 = FULL / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Pose {
    Wave,
    Scribe,
    Cheer,
    Hacker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shot {
    Appear { pose: Pose, step: usize },
    Hold(Pose),
    Morph { from: Pose, step: usize },
}

impl Shot {
    pub(super) fn portrait(self) -> Pose {
        match self {
            Self::Appear { pose, .. } | Self::Hold(pose) => pose,
            Self::Morph { from, step } => from.after(u64::from(step >= STEPS / 2)),
        }
    }
}

struct Artwork {
    field: Field,
    portrait: Arc<RenderImage>,
}

impl Artwork {
    fn new(mut image: RgbaImage) -> Self {
        let field = Field::sample(&image);
        for pixel in image.pixels_mut() {
            if keyed_out(pixel.0) {
                pixel.0 = [0; 4];
            } else {
                let [r, g, b, a] = pixel.0;
                pixel.0 = [b, g.min(r.max(b)), r, a];
            }
        }
        Self {
            field,
            portrait: Arc::new(RenderImage::new([image::Frame::new(image)])),
        }
    }
}

pub(super) struct Poses {
    artwork: Vec<Artwork>,
}

impl Pose {
    pub(super) const ALL: [Self; 4] = [Self::Wave, Self::Scribe, Self::Cheer, Self::Hacker];

    fn bundled(self) -> &'static [u8] {
        match self {
            Self::Wave => include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/cootje/wave.png"
            )),
            Self::Scribe => include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/cootje/scribe.png"
            )),
            Self::Cheer => include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/cootje/cheer.png"
            )),
            Self::Hacker => include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/cootje/hacker.png"
            )),
        }
    }

    pub(super) fn after(self, turns: u64) -> Self {
        Self::ALL[(self as usize + (turns % Self::ALL.len() as u64) as usize) % Self::ALL.len()]
    }
}

pub(super) fn appearing(pose: Pose, progress: f32) -> Shot {
    Shot::Appear {
        pose,
        step: ((progress.clamp(0., 1.) * STEPS as f32) as usize).min(STEPS - 1),
    }
}

pub(super) fn cycling(start: Pose, tick: u64) -> Shot {
    let scene = HOLD_TICKS + STEPS as u64;
    let pose = start.after(tick / scene);
    match (tick % scene).checked_sub(HOLD_TICKS) {
        None => Shot::Hold(pose),
        Some(step) => Shot::Morph {
            from: pose,
            step: step as usize,
        },
    }
}

pub(super) fn sweep(step: usize, v: f32) -> u32 {
    let band = (v.clamp(0., 1.) * (BANDS - 1) as f32) as u32;
    let progress = (step.min(STEPS - 1) as u32 + 1) * FULL / (STEPS as u32 + 1);
    (progress * (FULL + SWEEP) / FULL)
        .saturating_sub(band * SWEEP / (BANDS - 1))
        .min(FULL)
}

impl Poses {
    pub(super) fn bundled() -> Result<Self, ImageError> {
        Pose::ALL
            .iter()
            .map(|pose| {
                image::load_from_memory(pose.bundled())
                    .map(|image| Artwork::new(image.into_rgba8()))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|artwork| Self { artwork })
    }

    fn field(&self, pose: Pose) -> &Field {
        &self.artwork[pose as usize].field
    }

    pub(super) fn portrait(&self, pose: Pose) -> Arc<RenderImage> {
        self.artwork[pose as usize].portrait.clone()
    }

    pub(super) fn touch(&self, shot: Shot, u: f32, v: f32) -> Touch {
        match shot {
            Shot::Hold(pose) => self.field(pose).at(u, v),
            Shot::Appear { pose, step } => {
                Touch::default().mix(self.field(pose).at(u, v), sweep(step, v))
            }
            Shot::Morph { from, step } => self
                .field(from)
                .at(u, v)
                .mix(self.field(from.after(1)).at(u, v), sweep(step, v)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CYCLE_TICKS, HOLD_TICKS, Pose, Poses, STEPS, Shot, appearing, cycling, sweep};
    use crate::ui::conversation::cootje::field::{FULL, Touch};
    use std::sync::LazyLock;

    static POSES: LazyLock<Poses> =
        LazyLock::new(|| Poses::bundled().expect("the bundled poses decode"));

    #[test]
    fn corner_portraits_keep_the_eyes_and_silhouette_without_the_green_screen() {
        for pose in Pose::ALL {
            let portrait = POSES.portrait(pose);
            let pixels = portrait.as_bytes(0).unwrap().as_chunks::<4>().0;
            assert_eq!(pixels[0], [0; 4]);
            assert!(pixels.iter().all(|&[b, g, r, _]| g <= r.max(b)));
            let eyes = pixels
                .iter()
                .filter(|&&[b, g, r, a]| a == 255 && b.min(g).min(r) > 220)
                .count();
            assert!(eyes > pixels.len() / 25, "{pose:?}");
            assert!(
                pixels
                    .iter()
                    .any(|&[b, _, r, a]| a == 255 && b > 180 && r < 80)
            );
            assert!(portrait.as_bytes(0) != POSES.portrait(pose.after(1)).as_bytes(0));
        }
    }

    #[test]
    fn landing_mid_morph_chooses_the_nearer_complete_pose() {
        for pose in Pose::ALL {
            for step in 0..STEPS {
                let shot = Shot::Morph { from: pose, step };
                assert_eq!(
                    shot.portrait(),
                    if step < STEPS / 2 {
                        pose
                    } else {
                        pose.after(1)
                    }
                );
            }
        }
    }

    fn grid() -> impl Iterator<Item = (f32, f32)> {
        (0..40).flat_map(|y| (0..40).map(move |x| ((x as f32 + 0.5) / 40., (y as f32 + 0.5) / 40.)))
    }

    #[test]
    fn the_bundled_poses_are_four_distinct_figures_with_pale_eyes_on_a_clear_ground() {
        let figures = Pose::ALL.map(|pose| {
            grid()
                .map(|(u, v)| POSES.touch(Shot::Hold(pose), u, v))
                .collect::<Vec<_>>()
        });
        for (ix, touches) in figures.iter().enumerate() {
            let covered = touches.iter().filter(|touch| touch.covered > 200).count();
            let clear = touches.iter().filter(|touch| touch.covered == 0).count();
            assert!(covered > touches.len() / 4, "pose {ix} covers {covered}");
            assert!(clear > touches.len() / 10, "pose {ix} leaves {clear} clear");
            assert!(touches.iter().any(|touch| touch.pale > 200), "pose {ix}");
            assert!(touches.iter().any(|touch| touch.rim > 100), "pose {ix}");
            assert!(
                touches
                    .iter()
                    .any(|touch| touch.covered > 200 && touch.pale == 0 && touch.lit > 60),
                "pose {ix} has a coloured body"
            );
            assert!(
                figures[..ix].iter().all(|other| other != touches),
                "pose {ix}"
            );
        }
    }

    #[test]
    fn the_sweep_runs_down_the_figure_and_never_backwards() {
        for band in 0..=20 {
            let v = band as f32 / 20.;
            for step in 1..STEPS {
                assert!(sweep(step, v) >= sweep(step - 1, v));
                assert!(sweep(step, v) <= FULL);
            }
            if band > 0 {
                assert!((0..STEPS).all(|step| sweep(step, v) <= sweep(step, v - 0.05)));
            }
        }
        assert!(sweep(0, 0.) > 0 && sweep(0, 1.) == 0);
        assert_eq!(sweep(STEPS - 1, 0.), FULL);
        assert!(sweep(STEPS - 1, 1.) > FULL * 4 / 5);
    }

    #[test]
    fn a_morph_leaves_one_pose_from_the_top_and_arrives_at_the_next() {
        for from in Pose::ALL {
            for step in 0..STEPS {
                for (u, v) in grid() {
                    let morphing = POSES.touch(Shot::Morph { from, step }, u, v);
                    match sweep(step, v) {
                        0 => assert_eq!(morphing, POSES.touch(Shot::Hold(from), u, v)),
                        FULL => assert_eq!(morphing, POSES.touch(Shot::Hold(from.after(1)), u, v)),
                        _ => {}
                    }
                }
            }
        }
    }

    #[test]
    fn a_pose_appears_out_of_nothing() {
        let covered = |shot| {
            grid()
                .map(|(u, v)| u32::from(POSES.touch(shot, u, v).covered))
                .sum::<u32>()
        };
        for pose in Pose::ALL {
            let step = |step| covered(Shot::Appear { pose, step });
            assert!(step(0) < step(STEPS / 2) && step(STEPS / 2) < step(STEPS - 1));
            assert!(step(0) < covered(Shot::Hold(pose)) / 4);
            assert_eq!(
                POSES.touch(Shot::Appear { pose, step: 0 }, 0.5, 1.),
                Touch::default()
            );
        }
        assert_eq!(
            appearing(Pose::Cheer, 0.),
            Shot::Appear {
                pose: Pose::Cheer,
                step: 0
            }
        );
        assert_eq!(
            appearing(Pose::Cheer, 1.),
            Shot::Appear {
                pose: Pose::Cheer,
                step: STEPS - 1
            }
        );
    }

    #[test]
    fn the_cycle_holds_each_pose_morphs_on_and_returns_to_the_entrance() {
        let scene = HOLD_TICKS + STEPS as u64;
        for entrance in Pose::ALL {
            assert_eq!(cycling(entrance, 0), Shot::Hold(entrance));
            assert_eq!(cycling(entrance, HOLD_TICKS - 1), Shot::Hold(entrance));
            assert_eq!(
                cycling(entrance, HOLD_TICKS),
                Shot::Morph {
                    from: entrance,
                    step: 0
                }
            );
            assert_eq!(
                cycling(entrance, scene - 1),
                Shot::Morph {
                    from: entrance,
                    step: STEPS - 1
                }
            );
            let visited: Vec<Shot> = (0..Pose::ALL.len() as u64)
                .map(|turn| cycling(entrance, turn * scene))
                .collect();
            for pose in Pose::ALL {
                assert!(visited.contains(&Shot::Hold(pose)), "{entrance:?} {pose:?}");
            }
            assert_eq!(
                cycling(entrance, CYCLE_TICKS - 1),
                Shot::Morph {
                    from: entrance.after(Pose::ALL.len() as u64 - 1),
                    step: STEPS - 1
                }
            );
            assert_eq!(entrance.after(Pose::ALL.len() as u64), entrance);
        }
    }
}
