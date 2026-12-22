use super::{CYCLE_TICKS, FPS, Rain, blend, rain::noise, rain_tick, theme, ticks};
use gpui_kit::{component::ActiveTheme, *};

const LANE_REMS: f32 = 1.65;
const SPACING_REMS: f32 = 0.5;

pub(super) fn render(
    seed: u64,
    tuning: Rain,
    opacity: f32,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let sky = tuning.open_sky() as f32 / 255.;
    if cx.reduce_motion() || sky == 0. {
        return div().size_full().into_any_element();
    }
    let color =
        blend(theme::signature(cx), cx.theme().foreground, 0.5).opacity(opacity * sky.sqrt());
    let stage = div()
        .size_full()
        .debug_selector(|| "conversation-drizzle".into());
    let field = move |tick| {
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let step = window.rem_size() * SPACING_REMS;
                let width = bounds.size.width / (window.rem_size() * LANE_REMS);
                let height = bounds.size.height / step;
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    drops(seed, tuning, tick, width, height, |x, y, light, spark| {
                        let origin = bounds.origin + point(bounds.size.width * x, step * y);
                        let length = step * (0.25 + 0.65 * light);
                        window.paint_quad(fill(
                            Bounds::new(origin, size(px(1.), length)),
                            color.opacity(light),
                        ));
                        if spark {
                            let across = origin + point(-length / 2., length / 2.);
                            window.paint_quad(fill(
                                Bounds::new(across, size(length, px(1.))),
                                color.opacity(light * 0.7),
                            ));
                        }
                    });
                });
            },
        )
        .size_full()
    };
    if !window.is_window_active() {
        return stage.child(field(0)).into_any_element();
    }
    stage
        .with_animation(
            "drizzle",
            Animation::new(ticks(CYCLE_TICKS)).repeat().with_max_fps(6.),
            move |stage, _| stage.child(field(rain_tick())),
        )
        .into_any_element()
}

fn drops(
    seed: u64,
    tuning: Rain,
    tick: u64,
    width: f32,
    height: f32,
    mut put: impl FnMut(f32, f32, f32, bool),
) {
    if height <= 0. || width <= 0. {
        return;
    }
    let seconds = tick as f32 / FPS * tuning.speed_percent() as f32 / 100.;
    for lane in 0..width.ceil() as u64 {
        let hash = noise(seed, lane, 0);
        let unit = |shift: u32| ((hash >> shift) & 255) as f32 / 255.;
        let x = (lane as f32 + 0.15 + 0.7 * unit(0)) / width;
        if x >= 1. {
            continue;
        }
        let depth = unit(8);
        let length = tuning.length(4 + (hash >> 16) % 8);
        let period = height + length as f32;
        let head = (seconds * (2. + depth * 3.) + period * unit(24)) % period;
        let margin = (x * 2. - 1.).abs();
        let peak = (0.65 + depth * 0.35) * (0.4 + 0.6 * margin);
        for tail in 0..length {
            let y = head - tail as f32;
            if (0. ..height).contains(&y) {
                let fade = 1. - tail as f32 / length as f32;
                put(x, y, peak * fade * fade, tail == 0 && depth > 0.65);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Rain, drops};
    use crate::ui::conversation::RainKnob;

    #[test]
    fn drizzle_is_sparse_staggered_and_fainter_in_the_reading_column() {
        let frame = |seed, tick, tuning| {
            let mut marks = Vec::new();
            drops(seed, tuning, tick, 20., 60., |x, y, light, spark| {
                assert!((0. ..1.).contains(&x) && (0. ..60.).contains(&y));
                assert!(light > 0. && light <= 1.);
                if (0.4..0.6).contains(&x) {
                    assert!(light < 0.53);
                }
                marks.push((x, y, light, spark));
            });
            marks
        };
        let rain = Rain::default();
        let marks = frame(7, 24, rain);
        assert!(marks.iter().any(|m| m.3));
        assert!(marks.len() < 20 * 60 / 5);
        assert_ne!(marks, frame(8, 24, rain));
        assert_ne!(marks, frame(7, 12, rain));
        assert_eq!(marks, frame(7, 12, rain.with(RainKnob::Speed, 200.)));
        assert!(marks.len() > frame(7, 24, rain.with(RainKnob::DropLength, 25.)).len());
    }
}
