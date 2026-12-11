mod drip;
mod edges;
mod field;
mod poses;
mod rain;
mod scene;
mod tracers;
mod tuning;

pub(in crate::ui) use poses::Pose;
pub(in crate::ui) use tuning::{RAIN_SETTING, Rain, RainKnob};

use crate::ui::theme;
use gpui_kit::{component::ActiveTheme, *};
use poses::{CYCLE_TICKS, Poses, STEPS, Shot};
use scene::{Ink, Plate, Polarity, Stage};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

const FPS: f32 = 12.;
const TEXT_REMS: f32 = 0.75;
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
    body: Hsla,
    pale: Hsla,
    polarity: Polarity,
    upper_share: Option<f32>,
    falling: Option<Entity<FallingRain>>,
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
    std::array::from_fn(|step| blend(look.body, look.pale, step as f32 / WHITE_STEPS as f32))
}

fn tint(palette: &[Hsla; WHITE_STEPS + 1], ink: Ink) -> Hsla {
    palette[(usize::from(ink.white) * WHITE_STEPS + 127) / 255]
        .opacity(f32::from(ink.strength) / 255.)
}

struct GlyphGrid {
    metrics: Rc<Metrics>,
    columns: usize,
    rows: usize,
    left: Pixels,
    size: Pixels,
    palette: [Hsla; WHITE_STEPS + 1],
}

struct RainFrame {
    bounds: Bounds<Pixels>,
    pose: Pose,
    grid: GlyphGrid,
    tick: u64,
    tuning: Rain,
    gain: u8,
}

type FallingRain = RefCell<Option<RainFrame>>;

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
    let rows = (bounds.size.height / metrics.cell.height).ceil() as usize;
    let stage = Stage::new(
        columns,
        rows,
        metrics.cell.width / metrics.cell.height,
        look.upper_share,
    );
    let shot = match moment {
        Moment::Figure { shot, .. } | Moment::Raining { shot, .. } => shot,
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
    let grid = GlyphGrid {
        left: (bounds.size.width - metrics.cell.width * columns as f32) / 2.,
        metrics,
        columns,
        rows,
        size: look.size,
        palette: palette(look),
    };
    grid.paint(bounds, window, |put| match moment {
        Moment::Figure { tick, .. } => plate.figure(tick, put),
        Moment::Raining {
            tick, gain, tuning, ..
        } => plate.rain(tick, gain, tuning, put),
    });
    if let (
        Some(falling),
        Moment::Raining {
            tick, tuning, gain, ..
        },
    ) = (&look.falling, moment)
    {
        falling.read(cx).replace(Some(RainFrame {
            bounds,
            pose: match shot {
                Shot::Hold(pose) | Shot::Appear { pose, .. } | Shot::Morph { from: pose, .. } => {
                    pose
                }
            },
            grid,
            tick,
            tuning,
            gain,
        }));
    }
}

impl GlyphGrid {
    fn paint<R>(
        &self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        draw: impl FnOnce(&mut dyn FnMut(usize, usize, Ink)) -> R,
    ) -> R {
        let metrics = &self.metrics;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            draw(&mut |column, row, ink| {
                let Some(Some((face, glyph))) = metrics.glyphs.get(usize::from(ink.glyph - b' '))
                else {
                    return;
                };
                let _ = window.paint_glyph(
                    bounds.origin
                        + point(
                            self.left + metrics.cell.width * column as f32,
                            metrics.cell.height * row as f32 + metrics.baseline,
                        ),
                    *face,
                    *glyph,
                    self.size,
                    tint(&self.palette, ink),
                );
            })
        })
    }
}

fn backdrop(look: Look, poses: Arc<Poses>, moment: Moment) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| paint(bounds, &look, &poses, moment, window, cx),
    )
    .size_full()
}

#[derive(Clone, Copy)]
struct Descent {
    started: Instant,
    backdrop: Bounds<Pixels>,
    pose: Pose,
}

#[derive(Default)]
pub(super) struct DividerMascot {
    history: Cell<Bounds<Pixels>>,
    descent: Cell<Option<Descent>>,
}

impl DividerMascot {
    pub(super) fn measure_history(&self, bounds: Bounds<Pixels>) {
        self.history.set(bounds);
    }

    pub(super) fn element(self: &Rc<Self>) -> impl IntoElement {
        DividerPerch(self.clone())
    }
}

#[derive(IntoElement)]
struct DividerPerch(Rc<DividerMascot>);

impl RenderOnce for DividerPerch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let rem = window.rem_size();
        let perch = rem * 4.5;
        let mut side = perch;
        let mut left = rem * 0.5;
        let mut bottom = px(0.);
        let mut text_rems = 0.16;
        let mut pose = Pose::Scribe;
        if let Some(descent) = self.0.descent.get() {
            pose = descent.pose;
            let t = (descent.started.elapsed().as_secs_f32() / 0.42).min(1.);
            if t < 1. && !cx.reduce_motion() && window.is_window_active() {
                let remaining = 1. - t * t * (3. - 2. * t);
                let source = descent.backdrop;
                let start_side = source.size.width.min(source.size.height);
                let history = self.0.history.get();
                side += (start_side - side) * remaining;
                left += (source.center().x - history.left() - start_side * 0.5 - left) * remaining;
                bottom += (history.bottom() - source.center().y - start_side * 0.5) * remaining;
                text_rems += (TEXT_REMS.min(start_side / rem / 24.) - text_rems) * remaining;
            }
        }
        div()
            .absolute()
            .left(left)
            .bottom(bottom)
            .size(side)
            .child(Cootje::perched(pose, text_rems))
    }
}

#[derive(IntoElement)]
pub(super) struct ThreadBackdrop {
    pub(super) rain: Option<Rain>,
    pub(super) perch: Rc<DividerMascot>,
}

impl RenderOnce for ThreadBackdrop {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let falling = window.use_keyed_state("conversation-falling-rain", cx, |_, _| {
            FallingRain::default()
        });
        if let Some(tuning) = self.rain {
            self.perch.descent.set(None);
            let mut mascot = Cootje::new(Pose::Scribe, tuning);
            if window.is_window_active() && !cx.reduce_motion() {
                mascot.falling = Some(falling);
            } else {
                falling.read(cx).take();
            }
            return mascot.into_any_element();
        }
        if cx.reduce_motion() || !window.is_window_active() {
            falling.read(cx).take();
        }
        if falling.read(cx).borrow().is_none() {
            return Empty.into_any_element();
        }
        if self.perch.descent.get().is_none()
            && let Some(frame) = falling.read(cx).borrow().as_ref()
        {
            self.perch.descent.set(Some(Descent {
                started: Instant::now(),
                backdrop: frame.bounds,
                pose: frame.pose,
            }));
        }
        div()
            .size_full()
            .debug_selector(|| "cootje-runoff".into())
            .with_animation(
                "cootje-runoff-clock",
                Animation::new(ticks(CYCLE_TICKS))
                    .repeat()
                    .with_max_fps(FPS),
                move |layer, _| {
                    let falling = falling.clone();
                    layer.child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, cx| {
                                let mut frame = falling.read(cx).borrow_mut();
                                let Some(rain) = frame.as_ref() else { return };
                                let visible = rain.grid.paint(bounds, window, |put| {
                                    scene::runoff(
                                        rain.grid.columns,
                                        rain.grid.rows,
                                        rain.tick,
                                        rain_tick(),
                                        rain.tuning,
                                        rain.gain,
                                        put,
                                    )
                                });
                                if !visible {
                                    *frame = None;
                                }
                            },
                        )
                        .size_full(),
                    )
                },
            )
            .into_any_element()
    }
}

#[derive(IntoElement)]
pub(in crate::ui) struct Cootje {
    entrance: Pose,
    upper_share: Option<f32>,
    rain: Option<Rain>,
    falling: Option<Entity<FallingRain>>,
    text_rems: f32,
}

impl Cootje {
    pub(in crate::ui) fn new(entrance: Pose, rain: Rain) -> Self {
        Self {
            entrance,
            upper_share: None,
            rain: Some(rain),
            falling: None,
            text_rems: TEXT_REMS,
        }
    }

    fn perched(pose: Pose, text_rems: f32) -> Self {
        Self {
            entrance: pose,
            upper_share: None,
            rain: None,
            falling: None,
            text_rems,
        }
    }

    pub(in crate::ui) fn in_upper(mut self, share: f32) -> Self {
        self.upper_share = Some(share);
        self
    }
}

impl RenderOnce for Cootje {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let polarity = if cx.theme().is_dark() {
            Polarity::BrightOnDark
        } else {
            Polarity::InkOnPaper
        };
        let mut face = font(cx.theme().mono_font_family.clone());
        face.features = FontFeatures::disable_ligatures();
        let look = Look {
            face,
            size: window.rem_size() * self.text_rems,
            body: theme::signature(cx),
            pale: cx.theme().foreground,
            polarity,
            upper_share: self.upper_share,
            falling: self.falling,
        };
        let entrance = self.entrance;
        let stage = div().debug_selector(|| "cootje".into()).size_full();
        let Some(poses) = poses(cx) else {
            return stage.into_any_element();
        };
        if cx.reduce_motion() || !window.is_window_active() {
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
        let Some(tuning) = self.rain else {
            return stage
                .with_animation(
                    "cootje-perched",
                    Animation::new(ticks(CYCLE_TICKS))
                        .repeat()
                        .with_max_fps(FPS),
                    move |stage, _| {
                        stage.child(backdrop(
                            look.clone(),
                            poses.clone(),
                            Moment::Figure {
                                shot: Shot::Hold(entrance),
                                tick: rain_tick(),
                            },
                        ))
                    },
                )
                .into_any_element();
        };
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

#[cfg(test)]
mod tests {
    use super::{CYCLE_TICKS, PRINTABLE, tick_at};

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
