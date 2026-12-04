use crate::{
    app::{AppState, Bootstrap, SidebarTab},
    harness::ModelChoice,
    model::{ModelKey, Project, ProjectDefaults, ThreadId, ThreadKind},
    store::Store,
    ui::{
        commands,
        workspace::{Workspace, WorkspaceRoot},
    },
};
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Pixels, TestAppContext,
    component::{Root, Theme, ThemeMode},
    px, size,
    test::TestWindowExt,
};
use std::path::PathBuf;
use uuid::Uuid;

struct Fixture {
    directory: PathBuf,
    window: AnyWindowHandle,
    state: Entity<AppState>,
    thread: ThreadId,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn open(cx: &mut TestAppContext) -> Fixture {
    cx.dispatcher.allow_parking();
    let directory = std::env::temp_dir().join(format!("drostje-status-row-{}", Uuid::new_v4()));
    let store = Store::open(directory.join("ui")).unwrap();
    let project = Project {
        id: Uuid::new_v4(),
        name: "Status row QA".into(),
        root: directory.join("repo"),
        archived: false,
        defaults: ProjectDefaults::default(),
    };
    let project_id = project.id;
    smol::block_on(store.save_project(project)).unwrap();
    let snapshot = smol::block_on(store.snapshot()).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::theme::initialize(None, Some(&directory), cx);
        commands::bind_keys(cx);
    });
    let state = cx.new(|cx| {
        AppState::new(
            Bootstrap {
                data_dir: directory.clone(),
                store,
                snapshot,
                diagnostics: Default::default(),
                repositories: Default::default(),
                browser_tools: None,
            },
            cx,
        )
    });
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Workspace::new(state.clone(), window, cx));
        let content = cx.new(|_| WorkspaceRoot::new(view));
        Root::new(content, window, cx)
    });
    let thread = state.update(cx, |state, cx| {
        state.select_project(project_id);
        state.new_thread(ThreadKind::Conversation).unwrap();
        let id = state.selected_thread.unwrap();
        let mut thread = state.thread().unwrap().clone();
        thread.title = "Release notes".into();
        thread.harness = "claude-code".into();
        state.save_thread(thread);
        let _runtime = state.attach_test_runtime(id);
        let session = state.conversations.get_mut(&id).unwrap();
        session.models = ["claude-opus-4-5", "claude-sonnet-4-5"]
            .into_iter()
            .map(|model| ModelChoice {
                key: ModelKey {
                    provider: "anthropic".into(),
                    id: model.into(),
                },
                name: model.into(),
                input: Vec::new(),
                efforts: vec!["low".into(), "medium".into(), "high".into()],
            })
            .collect();
        state.show_thread_sidebar(id, SidebarTab::Agents);
        cx.notify();
        id
    });
    let fixture = Fixture {
        directory,
        window: window.into(),
        state,
        thread,
    };
    frames(cx, &fixture);
    fixture
}

fn frames(cx: &mut TestAppContext, f: &Fixture) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(f.window, |_, window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx)
        })
        .unwrap();
    }
}

fn run_turn(cx: &mut TestAppContext, f: &Fixture, running: bool) {
    let id = f.thread;
    f.state.update(cx, |state, cx| {
        if running {
            state.active_threads.insert(id);
        } else {
            state.active_threads.remove(&id);
        }
        cx.emit(crate::app::PresentationChange::Thread(id));
        cx.notify();
    });
    frames(cx, f);
}

fn separate(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.right() <= b.left() || b.right() <= a.left() || a.bottom() <= b.top() || b.bottom() <= a.top()
}

#[gpui_kit::test]
fn the_composer_status_row_never_overlaps_while_a_turn_runs(cx: &mut TestAppContext) {
    let f = open(cx);
    for running in [false, true] {
        run_turn(cx, &f, running);
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for (width, height) in [(760., 560.), (1100., 720.), (1440., 900.), (2560., 1440.)] {
                cx.simulate_window_resize(f.window, size(px(width), px(height)));
                frames(cx, &f);
                cx.update_window(f.window, |_, window, cx| {
                    Theme::change(mode, Some(window), cx);
                    window.render_frame(cx);
                    let content = window.find("composer-content").bounds();
                    let mut ids = vec![
                        "attach-images",
                        "composer-actions",
                        "switch-harness",
                        "token-spend",
                        "conversation-model",
                        "conversation-effort",
                        "conversation-permissions",
                    ];
                    if running {
                        ids.extend(["queue-prompt", "interrupt-prompt"]);
                    } else {
                        ids.push("send-prompt");
                    }
                    let controls: Vec<_> = ids
                        .iter()
                        .map(|id| {
                            let element = window.find(*id);
                            assert!(
                                element.visible(),
                                "{id} is hidden at {width}x{height} (running {running}): {element:?}"
                            );
                            (*id, element.bounds())
                        })
                        .collect();
                    if width >= 1440. {
                        let harness = controls[2].1;
                        let last = controls.last().unwrap().1;
                        assert_eq!(
                            harness.center().y,
                            last.center().y,
                            "the status row stays on one line at {width}x{height} (running {running})"
                        );
                    }
                    for (ix, (id, bounds)) in controls.iter().enumerate() {
                        assert!(
                            bounds.left() >= content.left() && bounds.right() <= content.right(),
                            "{id} escapes the composer at {width}x{height} (running {running}): {bounds:?} in {content:?}"
                        );
                        for (other, other_bounds) in &controls[ix + 1..] {
                            assert!(
                                separate(*bounds, *other_bounds),
                                "{id} overlaps {other} at {width}x{height} (running {running}): {bounds:?} and {other_bounds:?}"
                            );
                        }
                    }
                })
                .unwrap();
            }
        }
    }
}
