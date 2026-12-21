mod drip;
mod drizzle;
mod edges;
mod field;
mod portrait;
mod poses;
mod rain;
mod scene;
mod tracers;
mod tuning;

pub(in crate::ui) use poses::Pose;
pub(in crate::ui) use tuning::{RAIN_SETTING, Rain, RainKnob};

use crate::{model::ThreadId, ui::theme};
use gpui_kit::{component::ActiveTheme, *};
use poses::{CYCLE_TICKS, Poses, STEPS, Shot};
use scene::{Ink, Plate, Polarity, Stage};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

const FPS: f32 = 12.;
const TEXT_REMS: f32 = 0.75;
const PORTRAIT_REMS: f32 = 7.5;
const LINE_HEIGHT: f32 = 1.1;
const CACHED_PLATES: usize = 4;
const WHITE_STEPS: usize = 16;
const PRINTABLE: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";

static RAIN_STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);

#[derive(Default)]
enum Build {
    #[default]
    Unbuilt,
    Building,
    Ready(Arc<Poses>),
    Unavailable,
}

impl Global for Build {}

fn poses(cx: &mut App) -> Option<Arc<Poses>> {
    match cx.default_global::<Build>() {
        Build::Ready(poses) => return Some(poses.clone()),
        Build::Building | Build::Unavailable => return None,
        Build::Unbuilt => {}
    }
    cx.set_global(Build::Building);
    cx.spawn(async move |cx| {
        let built = cx.background_spawn(async { Poses::bundled() }).await;
        cx.update(|cx| {
            cx.set_global(match built {
                Ok(poses) => Build::Ready(Arc::new(poses)),
                Err(error) => {
                    eprintln!("Could not draw the COOTJE mascot: {error:#}");
                    Build::Unavailable
                }
            });
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

fn ticks(count: u64) -> Duration {
    Duration::from_secs_f32(count as f32 / FPS)
}

fn tick_at(progress: f32) -> u64 {
    ((progress.clamp(0., 1.) * CYCLE_TICKS as f32) as u64).min(CYCLE_TICKS - 1)
}

fn rain_tick() -> u64 {
    (RAIN_STARTED.elapsed().as_secs_f32() * FPS) as u64
}

#[derive(Clone)]
struct Look {
    face: Font,
    size: Pixels,
    figure_scale: f32,
    perch_height: Pixels,
    opacity: f32,
    placement: Placement,
    body: Hsla,
    pale: Hsla,
    polarity: Polarity,
    upper_share: Option<f32>,
    weather: Entity<RefCell<Weather>>,
}

#[derive(Clone, Copy)]
enum Moment {
    Figure {
        shot: Shot,
        tick: u64,
    },
    Raining {
        shot: Shot,
        tick: u64,
        gain: u8,
        tuning: Rain,
    },
    Landing {
        tick: u64,
        progress: f32,
        shot: Shot,
        runoff: Option<LastRain>,
    },
}

struct Metrics {
    cell: Size<Pixels>,
    baseline: Pixels,
    glyphs: Vec<Option<(FontId, GlyphId)>>,
}

impl Metrics {
    fn measure(look: &Look, window: &Window) -> Option<Self> {
        let run = TextRun {
            len: 1,
            font: look.face.clone(),
            color: look.body,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shape = |ix: usize| {
            window.text_system().shape_line(
                SharedString::new_static(&PRINTABLE[ix..ix + 1]),
                look.size,
                std::slice::from_ref(&run),
                None,
            )
        };
        let em = shape(PRINTABLE.find('M')?);
        let height = look.size * LINE_HEIGHT;
        (em.width > px(0.)).then(|| Self {
            cell: size(em.width, height),
            baseline: (height - em.ascent - em.descent) / 2. + em.ascent,
            glyphs: (0..PRINTABLE.len())
                .map(|ix| {
                    let line = shape(ix);
                    let run = line.runs.first()?;
                    Some((run.font_id, run.glyphs.first()?.id))
                })
                .collect(),
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
struct PlateKey {
    stage: Stage,
    shot: Shot,
    polarity: Polarity,
}

#[derive(Default)]
struct Prepared {
    plates: Vec<(PlateKey, Rc<Plate>)>,
    metrics: Option<(Font, Pixels, Rc<Metrics>)>,
}

impl Global for Prepared {}

fn metrics(look: &Look, window: &Window, cx: &mut App) -> Option<Rc<Metrics>> {
    let prepared = cx.default_global::<Prepared>();
    if let Some((face, size, metrics)) = &prepared.metrics
        && *face == look.face
        && *size == look.size
    {
        return Some(metrics.clone());
    }
    let metrics = Rc::new(Metrics::measure(look, window)?);
    prepared.metrics = Some((look.face.clone(), look.size, metrics.clone()));
    Some(metrics)
}

fn plate(key: PlateKey, poses: &Poses, cx: &mut App) -> Rc<Plate> {
    let plates = &mut cx.default_global::<Prepared>().plates;
    if let Some(ix) = plates.iter().position(|(cached, _)| *cached == key) {
        let hit = plates.remove(ix);
        plates.insert(0, hit);
    } else {
        let plate = Rc::new(key.stage.plate(poses, key.shot, key.polarity));
        plates.insert(0, (key, plate));
        plates.truncate(CACHED_PLATES);
    }
    plates[0].1.clone()
}

fn blend(body: Hsla, pale: Hsla, white: f32) -> Hsla {
    let (body, pale) = (body.to_rgb(), pale.to_rgb());
    let channel = |body: f32, pale: f32| body + (pale - body) * white;
    Hsla::from(Rgba {
        r: channel(body.r, pale.r),
        g: channel(body.g, pale.g),
        b: channel(body.b, pale.b),
        a: channel(body.a, pale.a),
    })
}

fn palette(look: &Look) -> [Hsla; WHITE_STEPS + 1] {
    std::array::from_fn(|step| {
        blend(look.body, look.pale, step as f32 / WHITE_STEPS as f32).opacity(look.opacity)
    })
}

fn tint(palette: &[Hsla; WHITE_STEPS + 1], ink: Ink) -> Hsla {
    palette[(usize::from(ink.white) * WHITE_STEPS + 127) / 255]
        .opacity(f32::from(ink.strength) / 255.)
}

#[derive(Clone, Copy)]
struct LastRain {
    shot: Shot,
    tick: u64,
    tuning: Rain,
    gain: u8,
}

#[derive(Default)]
struct Weather {
    cells: rain::Automaton,
    stepped_at: Option<u64>,
    last_rain: Option<LastRain>,
    perched_at: Option<u64>,
}

impl Weather {
    fn advance(
        &mut self,
        size: (usize, usize),
        tick: u64,
        spawn: bool,
        tuning: Rain,
        plate: &Plate,
    ) {
        self.cells.resize(size.0, size.1);
        let steps = self
            .stepped_at
            .replace(tick)
            .map_or(1, |previous| tick.saturating_sub(previous).min(4));
        for _ in 0..steps {
            if !spawn && self.cells.is_empty() {
                break;
            }
            self.cells.step(spawn, tuning, |x, y| plate.edge(x, y));
        }
    }
}

fn paint(
    bounds: Bounds<Pixels>,
    look: &Look,
    poses: &Poses,
    moment: Moment,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(metrics) = metrics(look, window, cx) else {
        return;
    };
    let columns = (bounds.size.width / metrics.cell.width) as usize;
    let rows = (bounds.size.height / metrics.cell.height) as usize;
    let aspect = metrics.cell.width / metrics.cell.height;
    let stage = Stage::scaled(columns, rows, aspect, look.upper_share, look.figure_scale);
    let (stage, shot) = match moment {
        Moment::Landing { progress, shot, .. } => (
            stage.land(
                aspect,
                (look.perch_height / metrics.cell.height).round() as usize,
                progress,
            ),
            shot,
        ),
        Moment::Figure { shot, .. } | Moment::Raining { shot, .. } => (stage, shot),
    };
    let plate = plate(
        PlateKey {
            stage,
            shot,
            polarity: look.polarity,
        },
        poses,
        cx,
    );
    let left = (bounds.size.width - metrics.cell.width * columns as f32) / 2.;
    let colors = palette(look);
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mut put = |column: usize, row: usize, ink: Ink| {
            let mark = match look.placement {
                Placement::Welcome => ink.glyph,
                Placement::Center { .. } | Placement::Corner | Placement::Drizzle(_) => {
                    ink.stipple()
                }
            };
            let Some(Some((face, glyph))) = metrics.glyphs.get(usize::from(mark - b' ')) else {
                return;
            };
            let _ = window.paint_glyph(
                bounds.origin
                    + point(
                        left + metrics.cell.width * column as f32,
                        metrics.cell.height * row as f32 + metrics.baseline,
                    ),
                *face,
                *glyph,
                look.size,
                tint(&colors, ink),
            );
        };
        match moment {
            Moment::Figure { tick, .. }
            | Moment::Landing {
                tick, runoff: None, ..
            } => plate.figure(tick, &mut put),
            Moment::Raining {
                tick, gain, tuning, ..
            } => {
                let mut weather = look.weather.read(cx).borrow_mut();
                weather.advance((columns, rows), tick, true, tuning, &plate);
                weather.perched_at = None;
                weather.last_rain = Some(LastRain {
                    shot,
                    tick,
                    tuning,
                    gain,
                });
                plate.paint_weather(&weather.cells, tick, gain, tuning, false, put);
            }
            Moment::Landing {
                tick,
                runoff: Some(last),
                ..
            } => {
                let mut weather = look.weather.read(cx).borrow_mut();
                weather.advance((columns, rows), tick, false, last.tuning, &plate);
                plate.paint_weather(&weather.cells, tick, last.gain, last.tuning, true, put);
            }
        }
    });
}

fn backdrop(look: Look, poses: Arc<Poses>, moment: Moment) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| paint(bounds, &look, &poses, moment, window, cx),
    )
    .size_full()
}

fn perch(
    stage: Div,
    look: Look,
    poses: Arc<Poses>,
    entrance: Pose,
    animate: bool,
    cx: &App,
) -> AnyElement {
    let tick = rain_tick();
    let (last, dry, elapsed) = {
        let mut weather = look.weather.read(cx).borrow_mut();
        let elapsed = tick - *weather.perched_at.get_or_insert(tick);
        (weather.last_rain, weather.cells.is_empty(), elapsed)
    };
    let pose = last.map_or(entrance, |rain| rain.shot.nearest_pose());
    let progress = last.filter(|_| animate).map_or(1., |rain| {
        ((tick - rain.tick) as f32 / (0.65 * FPS)).min(1.)
    });
    let moment = Moment::Landing {
        shot: if animate {
            poses::cycling(pose, elapsed)
        } else {
            Shot::Hold(pose)
        },
        tick,
        progress: 1. - (1. - progress).powi(2),
        runoff: last.filter(|_| animate && !dry),
    };
    let stage = stage.child(backdrop(look, poses, moment));
    if !animate {
        return stage.into_any_element();
    }
    let wait = if progress >= 1. && dry {
        poses::ticks_until_change(elapsed)
    } else {
        1
    };
    stage
        .with_animation(
            "cootje-perched",
            Animation::new(ticks(CYCLE_TICKS))
                .repeat()
                .with_max_fps(FPS / wait as f32),
            |stage, _| stage,
        )
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq)]
enum Placement {
    Welcome,
    Center { focused: bool },
    Corner,
    Drizzle(u64),
}

impl Placement {
    fn opacity(self) -> f32 {
        match self {
            Self::Welcome => 1.,
            Self::Center { focused: true } => 0.18,
            Self::Center { focused: false } => 0.135,
            Self::Corner => 0.16,
            Self::Drizzle(_) => 0.115,
        }
    }
}

#[derive(IntoElement)]
pub(in crate::ui) struct Cootje {
    entrance: Pose,
    upper_share: Option<f32>,
    tuning: Rain,
    placement: Placement,
}

impl Cootje {
    pub(in crate::ui) fn new(entrance: Pose, rain: Rain) -> Self {
        Self {
            entrance,
            upper_share: None,
            tuning: rain,
            placement: Placement::Welcome,
        }
    }

    pub(super) fn thread(tuning: Rain, started: bool, focused: bool, id: ThreadId) -> Self {
        Self {
            entrance: if started { Pose::Wave } else { Pose::Scribe },
            upper_share: None,
            tuning,
            placement: match (started, focused) {
                (false, _) => Placement::Center { focused },
                (true, true) => Placement::Corner,
                (true, false) => Placement::Drizzle(id.as_u64_pair().0),
            },
        }
    }

    fn opacity(&self) -> f32 {
        let knob = match self.placement {
            Placement::Welcome | Placement::Center { .. } => RainKnob::Opacity,
            Placement::Corner | Placement::Drizzle(_) => RainKnob::CornerOpacity,
        };
        self.placement.opacity() * self.tuning.get(knob) as f32 / 100.
    }

    pub(super) fn text_background(&self, cx: &App) -> Option<Hsla> {
        (self.opacity() > 0.).then(|| cx.theme().background.opacity(0.92))
    }

    pub(in crate::ui) fn in_upper(mut self, share: f32) -> Self {
        self.upper_share = Some(share);
        self
    }
}

impl RenderOnce for Cootje {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let opacity = self.opacity();
        if opacity == 0. {
            return div().size_full().into_any_element();
        }
        if let Placement::Drizzle(seed) = self.placement {
            return drizzle::render(seed, self.tuning, opacity, window, cx);
        }
        let stage = div().debug_selector(|| "cootje".into()).size_full();
        let scale = self.tuning.get(RainKnob::Size) as f32 / 100.;
        let weather =
            window.use_keyed_state(
                "mascot-weather",
                cx,
                |_, _| RefCell::new(Weather::default()),
            );
        let polarity = if cx.theme().is_dark() {
            Polarity::BrightOnDark
        } else {
            Polarity::InkOnPaper
        };
        let mut face = font(cx.theme().mono_font_family.clone());
        face.features = FontFeatures::disable_ligatures();
        let body = theme::signature(cx);
        let look = Look {
            face,
            size: window.rem_size() * TEXT_REMS,
            figure_scale: scale,
            perch_height: window.rem_size() * (PORTRAIT_REMS * scale),
            opacity,
            placement: self.placement,
            body,
            pale: if self.placement == Placement::Welcome {
                cx.theme().foreground
            } else {
                blend(body, cx.theme().foreground, 0.55)
            },
            polarity,
            upper_share: self.upper_share,
            weather,
        };
        let entrance = self.entrance;
        let animate = !cx.reduce_motion() && window.is_window_active();
        if !animate {
            look.weather.read(cx).borrow_mut().stepped_at = None;
        }
        let Some(poses) = poses(cx) else {
            return stage.into_any_element();
        };
        if self.placement == Placement::Corner {
            return perch(stage, look, poses, entrance, animate, cx);
        }
        if !animate {
            return stage
                .child(backdrop(
                    look,
                    poses,
                    Moment::Figure {
                        shot: Shot::Hold(entrance),
                        tick: 0,
                    },
                ))
                .into_any_element();
        }
        let tuning = self.tuning;
        stage
            .with_animations(
                "cootje-reel",
                vec![
                    Animation::new(ticks(STEPS as u64)).with_max_fps(FPS),
                    Animation::new(ticks(CYCLE_TICKS))
                        .repeat()
                        .with_max_fps(FPS),
                ],
                move |stage, act, progress| {
                    let (shot, gain) = if act == 0 {
                        (
                            poses::appearing(entrance, progress),
                            (progress.clamp(0., 1.) * 255.) as u8,
                        )
                    } else {
                        (poses::cycling(entrance, tick_at(progress)), 255)
                    };
                    stage.child(backdrop(
                        look.clone(),
                        poses.clone(),
                        Moment::Raining {
                            shot,
                            tick: rain_tick(),
                            gain,
                            tuning,
                        },
                    ))
                },
            )
            .into_any_element()
    }
}

#[cfg(all(test, feature = "runtime-qa"))]
pub(in crate::ui) fn portrait_bounds(grid: Bounds<Pixels>, cx: &mut App) -> Option<Bounds<Pixels>> {
    let prepared = cx.default_global::<Prepared>();
    let (key, _) = prepared.plates.first()?;
    let (_, _, metrics) = prepared.metrics.as_ref()?;
    let cell = metrics.cell;
    let (x, y, columns, rows) = key.stage.portrait_cells()?;
    let left = (grid.size.width - cell.width * key.stage.columns as f32) / 2.;
    Some(Bounds::new(
        grid.origin + point(left + cell.width * x as f32, cell.height * y as f32),
        size(cell.width * columns as f32, cell.height * rows as f32),
    ))
}

#[cfg(test)]
mod tests {
    use super::{CYCLE_TICKS, Cootje, PRINTABLE, Placement, Rain, ThreadId, tick_at};

    #[test]
    fn changing_focus_dims_the_center_and_replaces_only_the_corner_with_rain() {
        let id = ThreadId::new_v4();
        let placement =
            |started, focused| Cootje::thread(Rain::default(), started, focused, id).placement;
        let center = placement(false, true);
        let dim = placement(false, false);
        assert!(matches!(center, Placement::Center { focused: true }));
        assert!(matches!(dim, Placement::Center { focused: false }));
        assert!(dim.opacity() > center.opacity() * 0.5 && dim.opacity() < center.opacity());
        assert!(matches!(placement(true, true), Placement::Corner));
        assert!(matches!(placement(true, false), Placement::Drizzle(_)));
    }

    #[test]
    fn hiding_one_mascot_leaves_the_other_visible() {
        use super::RainKnob;
        let id = ThreadId::new_v4();
        for (knob, started) in [(RainKnob::Opacity, false), (RainKnob::CornerOpacity, true)] {
            let rain = Rain::default().with(knob, 0.);
            for focused in [false, true] {
                assert_eq!(Cootje::thread(rain, started, focused, id).opacity(), 0.);
                assert!(Cootje::thread(rain, !started, focused, id).opacity() > 0.);
            }
        }
    }

    #[test]
    fn every_printable_glyph_can_be_painted() {
        assert_eq!(PRINTABLE.as_bytes(), (b' '..=b'~').collect::<Vec<_>>());
    }

    #[test]
    fn progress_maps_onto_the_whole_cycle() {
        assert_eq!(tick_at(0.), 0);
        assert_eq!(tick_at(0.5), CYCLE_TICKS / 2);
        assert_eq!(tick_at(1.), CYCLE_TICKS - 1);
    }

    #[test]
    fn extra_paints_do_not_accelerate_falling_cells() {
        use super::{Polarity, Pose, Poses, Rain, Shot, Stage, Weather};
        let plate = Stage::new(72, 32, 0.55, None).plate(
            &Poses::bundled().unwrap(),
            Shot::Hold(Pose::Scribe),
            Polarity::BrightOnDark,
        );
        let mut weather = Weather::default();
        let size = (72, 32);
        for tick in 0..64 {
            weather.advance(size, tick, true, Rain::default(), &plate);
        }
        let snapshot = |weather: &Weather| weather.cells.wet().collect::<Vec<_>>();
        let before = snapshot(&weather);
        assert!(before.iter().any(|(_, _, fall)| fall.head));
        weather.advance(size, 63, false, Rain::default(), &plate);
        assert_eq!(snapshot(&weather), before);
        for tick in 64..128 {
            weather.advance(size, tick, false, Rain::default(), &plate);
        }
        assert_ne!(snapshot(&weather), before);
    }
}

#[cfg(all(test, feature = "runtime-qa"))]
mod window_tests {
    use super::{Build, Cootje, FPS, Pose, Rain};
    use gpui_kit::{
        AppContext, Context, IntoElement, ParentElement, Render, Styled, TestAppContext,
        VisualTestContext, Window, WindowHandle, component::Root, div, px,
    };
    use std::{cell::Cell, rc::Rc, time::Duration};

    struct Host(Rc<Cell<usize>>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            div()
                .w(px(900.))
                .h(px(700.))
                .child(Cootje::new(Pose::Wave, Rain::default()))
        }
    }

    fn open(cx: &mut TestAppContext, reduce_motion: bool) -> (WindowHandle<Root>, Rc<Cell<usize>>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(reduce_motion);
        });
        let renders = Rc::new(Cell::new(0));
        let window = cx.add_window({
            let renders = renders.clone();
            |window, cx| Root::new(cx.new(|_| Host(renders)), window, cx)
        });
        cx.update_window(window.into(), |_, window, _| window.activate_window())
            .unwrap();
        (window, renders)
    }

    fn draw(cx: &mut TestAppContext, window: WindowHandle<Root>) {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    fn built(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| matches!(cx.default_global::<Build>(), Build::Ready(_)))
    }

    fn a_frame_later(cx: &mut TestAppContext, window: WindowHandle<Root>) {
        cx.executor()
            .advance_clock(Duration::from_secs_f32(1. / FPS) + Duration::from_millis(1));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn the_backdrop_fills_its_pane_while_the_poses_are_drawn_in_the_background(
        cx: &mut TestAppContext,
    ) {
        let (window, _) = open(cx, true);
        draw(cx, window);
        assert!(!built(cx), "nothing is decoded on the GPUI thread");
        let waiting = VisualTestContext::from_window(window.into(), cx)
            .debug_bounds("cootje")
            .expect("the backdrop takes its place");
        assert_eq!(
            (waiting.size.width, waiting.size.height),
            (px(900.), px(700.))
        );

        cx.run_until_parked();
        draw(cx, window);
        assert!(built(cx));
        let drawn = VisualTestContext::from_window(window.into(), cx)
            .debug_bounds("cootje")
            .expect("the backdrop renders");
        assert_eq!(drawn, waiting);
    }

    #[gpui_kit::test]
    fn the_rain_repaints_on_a_capped_timer_instead_of_every_frame(cx: &mut TestAppContext) {
        let (window, renders) = open(cx, false);
        cx.run_until_parked();
        draw(cx, window);
        cx.run_until_parked();
        let first = renders.get();

        let callbacks = cx
            .update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx)
            })
            .unwrap();
        assert_eq!(callbacks, 0, "the rain must not request every frame");
        cx.run_until_parked();
        assert_eq!(renders.get(), first);

        a_frame_later(cx, window);
        assert!(renders.get() > first, "the rain keeps falling");
    }

    #[gpui_kit::test]
    fn reduced_motion_holds_the_entrance_pose_without_rain(cx: &mut TestAppContext) {
        let (window, renders) = open(cx, true);
        cx.run_until_parked();
        draw(cx, window);
        cx.run_until_parked();
        let first = renders.get();
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert_eq!(renders.get(), first, "a held pose schedules no repaint");
    }

    #[gpui_kit::test]
    fn a_window_in_the_background_stops_the_rain(cx: &mut TestAppContext) {
        let (window, renders) = open(cx, false);
        cx.run_until_parked();
        draw(cx, window);
        VisualTestContext::from_window(window.into(), cx).deactivate_window();
        cx.run_until_parked();
        a_frame_later(cx, window);
        a_frame_later(cx, window);
        let settled = renders.get();
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert_eq!(
            renders.get(),
            settled,
            "no repaint is scheduled while inactive"
        );
    }
}
