use super::{field::FULL, rain::noise};

const STRANDS: f32 = 56.;
const FROM: f32 = 0.7;
const SPREAD: f32 = 0.18;
const LENGTH: f32 = 0.1;

fn unit(value: u64) -> f32 {
    (value % 10_000) as f32 / 10_000.
}

pub(super) fn drip(u: f32, v: f32) -> u32 {
    let strand = (u.clamp(0., 1.) * STRANDS) as u64;
    let start = FROM + SPREAD * unit(noise(strand, 7, 0));
    ((1. - ((v - start) / LENGTH).clamp(0., 1.)) * FULL as f32) as u32
}

#[cfg(test)]
mod tests {
    use super::{FROM, STRANDS, drip};
    use crate::ui::conversation::cootje::field::FULL;

    #[test]
    fn the_bottom_drips_away_in_ragged_strands() {
        let strands = STRANDS as usize;
        let ends: Vec<f32> = (0..strands)
            .map(|strand| {
                let u = (strand as f32 + 0.5) / STRANDS;
                assert_eq!(drip(u, 0.2), FULL, "the head is whole");
                assert_eq!(drip(u, 1.), 0, "nothing reaches the image's cut");
                (0..=100)
                    .map(|step| step as f32 / 100.)
                    .find(|&v| drip(u, v) == 0)
                    .expect("it ends")
            })
            .collect();
        let (first, last) = ends.iter().fold((1f32, 0f32), |(low, high), &end| {
            (low.min(end), high.max(end))
        });
        assert!(first >= FROM && last - first > 0.08, "{first}..{last}");
    }
}
