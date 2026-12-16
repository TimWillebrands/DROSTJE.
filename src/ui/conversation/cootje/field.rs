use image::RgbaImage;

pub(super) const WIDTH: usize = 128;
pub(super) const HEIGHT: usize = 72;
pub(super) const FULL: u32 = 256;
const KEY_MARGIN: i32 = 60;
const PALE_SPREAD: i32 = 48;
const PALE_ABOVE: i32 = 176;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Touch {
    pub(super) covered: u8,
    pub(super) lit: u8,
    pub(super) pale: u8,
    pub(super) rim: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Field {
    samples: Box<[[u8; 3]]>,
}

pub(super) fn keyed_out(pixel: [u8; 4]) -> bool {
    let [red, green, blue, alpha] = pixel.map(i32::from);
    alpha < 128 || (green > red + KEY_MARGIN && green > blue + KEY_MARGIN)
}

fn luma(pixel: [u8; 4]) -> i32 {
    let [red, green, blue, _] = pixel.map(i32::from);
    (54 * red + 183 * green + 19 * blue) >> 8
}

fn pale(pixel: [u8; 4]) -> bool {
    let [red, green, blue, _] = pixel.map(i32::from);
    let spread = red.max(green).max(blue) - red.min(green).min(blue);
    spread < PALE_SPREAD && luma(pixel) > PALE_ABOVE
}

fn brightness_range(image: &RgbaImage) -> (i32, i32) {
    let mut histogram = [0usize; 256];
    for pixel in image.pixels().filter(|pixel| !keyed_out(pixel.0)) {
        histogram[luma(pixel.0) as usize] += 1;
    }
    let total: usize = histogram.iter().sum();
    let percentile = |share: usize| {
        let mut seen = 0;
        histogram
            .iter()
            .position(|count| {
                seen += count;
                seen * 100 >= total * share
            })
            .unwrap_or(255) as i32
    };
    let low = percentile(2);
    (low, percentile(98).max(low + 1))
}

fn mix(from: u8, to: u8, weight: u32) -> u8 {
    ((u32::from(from) * (FULL - weight) + u32::from(to) * weight) / FULL) as u8
}

impl Touch {
    pub(super) fn mix(self, to: Self, weight: u32) -> Self {
        let weight = weight.min(FULL);
        Self {
            covered: mix(self.covered, to.covered, weight),
            lit: mix(self.lit, to.lit, weight),
            pale: mix(self.pale, to.pale, weight),
            rim: mix(self.rim, to.rim, weight),
        }
    }
}

impl Field {
    pub(super) fn sample(image: &RgbaImage) -> Self {
        let (low, high) = brightness_range(image);
        let (width, height) = (image.width() as usize, image.height() as usize);
        let mut sums = vec![[0u64; 4]; WIDTH * HEIGHT];
        for (x, y, pixel) in image.enumerate_pixels() {
            let sum =
                &mut sums[(y as usize * HEIGHT / height) * WIDTH + x as usize * WIDTH / width];
            sum[0] += 1;
            if keyed_out(pixel.0) {
                continue;
            }
            sum[1] += 1;
            sum[2] += ((luma(pixel.0) - low) * 255 / (high - low)).clamp(0, 255) as u64;
            sum[3] += u64::from(pale(pixel.0));
        }
        Self {
            samples: sums
                .into_iter()
                .map(|[pixels, covered, lit, pale]| {
                    let pixels = pixels.max(1);
                    [
                        (covered * 255 / pixels) as u8,
                        (lit / pixels) as u8,
                        (pale * 255 / pixels) as u8,
                    ]
                })
                .collect(),
        }
    }

    fn tap(&self, x: isize, y: isize) -> [f32; 3] {
        let x = x.clamp(0, WIDTH as isize - 1) as usize;
        let y = y.clamp(0, HEIGHT as isize - 1) as usize;
        self.samples[y * WIDTH + x].map(f32::from)
    }

    pub(super) fn at(&self, u: f32, v: f32) -> Touch {
        let (x, y) = (u * WIDTH as f32 - 0.5, v * HEIGHT as f32 - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (across, down) = (x - left, y - top);
        let (left, top) = (left as isize, top as isize);
        let taps = [
            (self.tap(left, top), (1. - across) * (1. - down)),
            (self.tap(left + 1, top), across * (1. - down)),
            (self.tap(left, top + 1), (1. - across) * down),
            (self.tap(left + 1, top + 1), across * down),
        ];
        let blend = |channel: usize| {
            taps.iter()
                .map(|(tap, weight)| tap[channel] * weight)
                .sum::<f32>()
                .round() as u8
        };
        let covered = taps.map(|(tap, _)| tap[0]);
        Touch {
            covered: blend(0),
            lit: blend(1),
            pale: blend(2),
            rim: (covered.iter().copied().fold(0., f32::max)
                - covered.iter().copied().fold(255., f32::min)) as u8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FULL, Field, HEIGHT, Touch, WIDTH};
    use image::{Rgba, RgbaImage};

    const KEY: Rgba<u8> = Rgba([0, 255, 0, 255]);
    const PAPER: Rgba<u8> = Rgba([250, 250, 245, 255]);
    const BLUE: Rgba<u8> = Rgba([30, 140, 220, 255]);
    const NAVY: Rgba<u8> = Rgba([30, 30, 70, 255]);

    fn picture(paint: impl Fn(u32, u32) -> Rgba<u8>) -> RgbaImage {
        RgbaImage::from_fn((WIDTH * 2) as u32, (HEIGHT * 2) as u32, paint)
    }

    fn halves() -> Field {
        Field::sample(&picture(|x, _| if x < WIDTH as u32 { KEY } else { PAPER }))
    }

    #[test]
    fn the_key_colour_is_left_out_and_the_subject_is_sampled() {
        let field = halves();
        for v in [0.05, 0.5, 0.95] {
            assert_eq!(field.at(0.2, v), Touch::default());
            let subject = field.at(0.8, v);
            assert_eq!((subject.covered, subject.pale, subject.rim), (255, 255, 0));
        }
    }

    #[test]
    fn the_silhouette_has_a_rim_and_a_soft_edge() {
        let field = halves();
        let edge = field.at(0.5, 0.5);
        assert!(edge.rim > 200, "{edge:?}");
        assert!((100..=155).contains(&edge.covered), "{edge:?}");
        assert_eq!(field.at(0.0, 0.0), Touch::default(), "the border clamps");
        assert_eq!(field.at(1.0, 1.0).covered, 255);
    }

    #[test]
    fn brightness_is_stretched_over_the_subject_and_only_whites_are_pale() {
        let field = Field::sample(&picture(|x, _| match x * 3 / (WIDTH * 2) as u32 {
            0 => NAVY,
            1 => BLUE,
            _ => PAPER,
        }));
        let [navy, blue, paper] = [1. / 6., 0.5, 5. / 6.].map(|u| field.at(u, 0.5));
        assert_eq!((navy.lit, paper.lit), (0, 255));
        assert!(navy.lit < blue.lit && blue.lit < paper.lit, "{blue:?}");
        assert_eq!((navy.pale, blue.pale, paper.pale), (0, 0, 255));
        assert_eq!((navy.covered, blue.covered), (255, 255));
    }

    #[test]
    fn a_mix_runs_from_one_touch_to_the_other() {
        let (nothing, drawn) = (Touch::default(), halves().at(0.8, 0.5));
        assert_eq!(nothing.mix(drawn, 0), nothing);
        assert_eq!(nothing.mix(drawn, FULL), drawn);
        assert_eq!(nothing.mix(drawn, FULL * 4), drawn);
        assert!((126..=128).contains(&nothing.mix(drawn, FULL / 2).covered));
    }
}
