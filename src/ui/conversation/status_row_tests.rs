use crate::{
    app::{AppState, Bootstrap, SidebarTab},
    harness::{ConversationCommand, ModelChoice},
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
    workspace: Entity<Workspace>,
    thread: ThreadId,
    commands: async_channel::Receiver<ConversationCommand>,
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
    let mut workspace = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Workspace::new(state.clone(), window, cx));
        workspace = Some(view.clone());
        let content = cx.new(|_| WorkspaceRoot::new(view));
        Root::new(content, window, cx)
    });
    let workspace = workspace.expect("the window builds its Workspace");
    let (thread, commands) = state.update(cx, |state, cx| {
        state.select_project(project_id);
        state.new_thread(ThreadKind::Conversation).unwrap();
        let id = state.selected_thread.unwrap();
        let mut thread = state.thread().unwrap().clone();
        thread.title = "Release notes".into();
        thread.harness = "claude-code".into();
        state.save_thread(thread);
        let commands = state.attach_test_runtime(id);
        let session = state.conversations.get_mut(&id).unwrap();
        session.models = ["claude-opus-4-5", "claude-sonnet-4-5"]
            .into_iter()
            .map(|model| choice("anthropic", model, model))
            .collect();
        state.show_thread_sidebar(id, SidebarTab::Agents);
        cx.notify();
        (id, commands)
    });
    let fixture = Fixture {
        directory,
        window: window.into(),
        state,
        workspace,
        thread,
        commands,
    };
    frames(cx, &fixture);
    fixture
}

fn choice(provider: &str, id: &str, name: &str) -> ModelChoice {
    ModelChoice {
        key: ModelKey {
            provider: provider.into(),
            id: id.into(),
        },
        name: name.into(),
        input: Vec::new(),
        efforts: vec!["low".into(), "medium".into(), "high".into()],
    }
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

#[gpui_kit::test]
fn a_long_model_list_is_searched_from_the_keyboard_in_a_menu_wider_than_its_trigger(
    cx: &mut TestAppContext,
) {
    let f = open(cx);
    f.state.update(cx, |state, cx| {
        let session = state.conversations.get_mut(&f.thread).unwrap();
        session.models = (0..40)
            .map(|ix| {
                choice(
                    "openrouter",
                    &format!("vendor-{ix}/model-with-a-long-identifier-{ix}"),
                    &format!("Default / OpenRouter model number {ix}"),
                )
            })
            .chain([choice(
                "anthropic",
                "claude-sonnet-4-5",
                "Claude Sonnet 4.5",
            )])
            .collect();
        cx.emit(crate::app::PresentationChange::Thread(f.thread));
        cx.notify();
    });
    cx.simulate_window_resize(f.window, size(px(760.), px(560.)));
    frames(cx, &f);
    cx.update_window(f.window, |_, window, cx| {
        let picker = f.workspace.read(cx).model_picker.as_ref().unwrap();
        assert_eq!(
            picker.options.len(),
            41,
            "every discovered model is offered"
        );
        let select = picker.select.clone();
        select.update(cx, |select, cx| select.focus(window, cx));
    })
    .unwrap();
    frames(cx, &f);
    cx.simulate_keystrokes(f.window, "down");
    frames(cx, &f);
    let first = "model-option-openrouter/vendor-0/model-with-a-long-identifier-0";
    let sonnet = "model-option-anthropic/claude-sonnet-4-5";
    cx.update_window(f.window, |_, window, _| {
        let trigger = window.find("conversation-model").bounds();
        let row = window.find(first);
        assert!(row.visible(), "down opens the model menu");
        assert!(
            row.bounds().left() >= px(0.) && row.bounds().right() <= px(760.),
            "the menu stays inside a narrow window: {:?}",
            row.bounds()
        );
        assert!(
            row.bounds().size.width > trigger.size.width * 1.5,
            "the menu is wider than its trigger: {:?} vs {trigger:?}",
            row.bounds()
        );
    })
    .unwrap();
    cx.simulate_input(f.window, "sonnet");
    frames(cx, &f);
    cx.update_window(f.window, |_, window, _| {
        assert!(
            window.try_find(first).is_none_or(|row| !row.visible()),
            "the query hides models that do not match"
        );
        assert!(window.find(sonnet).visible(), "the query keeps the match");
    })
    .unwrap();
    cx.simulate_keystrokes(f.window, "enter");
    frames(cx, &f);
    let selected =
        std::iter::from_fn(|| f.commands.try_recv().ok()).find_map(|command| match command {
            ConversationCommand::SelectModel(key) => Some(key),
            _ => None,
        });
    assert_eq!(
        selected,
        Some(ModelKey {
            provider: "anthropic".into(),
            id: "claude-sonnet-4-5".into(),
        })
    );
}

#[gpui_kit::test]
fn the_corner_portrait_scales_inside_history_and_leaves_the_keyboard_free(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    use serde_json::json;

    let f = open(cx);
    cx.update_window(f.window, |_, window, _| window.activate_window())
        .unwrap();
    cx.simulate_keystrokes(f.window, "secondary-2");
    cx.update(|cx| cx.set_reduce_motion(true));
    let portrait = |cx: &mut TestAppContext| {
        frames(cx, &f);
        let mut visual = VisualTestContext::from_window(f.window, cx);
        let grid = visual.debug_bounds("cootje")?;
        assert_eq!(Some(grid), visual.debug_bounds("conversation-history"));
        let face = cx.update(|cx| super::portrait_bounds(grid, cx))?;
        assert!(
            grid.contains(&face.origin) && grid.contains(&face.bottom_right()),
            "{face:?} inside {grid:?}"
        );
        Some(face)
    };
    assert!(portrait(cx).is_none());
    f.state.update(cx, |state, cx| {
        let mut thread = state.thread().unwrap().clone();
        thread.execution_started = true;
        state.save_thread(thread);
        let session = state.conversations.get_mut(&f.thread).unwrap();
        session
            .messages
            .push(std::sync::Arc::new(crate::harness::Message {
                id: "reply".into(),
                role: "assistant".into(),
                content: vec![crate::harness::ContentBlock::Text(
                    "The build passed.".into(),
                )],
                raw: None,
                tool_call_id: None,
                error: false,
                exit_code: None,
            }));
        session.transcript_revision += 1;
        cx.notify();
    });
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update_window(f.window, |_, window, cx| {
            Theme::change(mode, Some(window), cx)
        })
        .unwrap();
        cx.simulate_window_resize(f.window, size(px(1100.), px(720.)));
        let mut previous = px(0.);
        for scale in [60, 100, 150] {
            f.state.update(cx, |state, cx| {
                state.set_setting(super::RAIN_SETTING, json!({"size": scale}));
                cx.notify();
            });
            let face = portrait(cx).expect("a started Conversation shows the ASCII portrait");
            assert!(face.size.width > previous);
            previous = face.size.width;
        }
        let prose = VisualTestContext::from_window(f.window, cx)
            .debug_bounds("transcript-prose")
            .unwrap();
        cx.update_window(f.window, |_, window, cx| {
            let prose = prose.scale(window.scale_factor());
            let background = Theme::global(cx).background.opacity(0.92).into();
            assert!(
                window.painted_quads().iter().any(|quad| {
                    quad.background == background
                        && prose.contains(&quad.bounds.center())
                        && quad.bounds.size.width < prose.size.width
                }),
                "only the text line should mask the portrait"
            );
        })
        .unwrap();
    }
    let before = portrait(cx).unwrap();
    cx.simulate_keystrokes(f.window, "secondary-1");
    assert!(
        portrait(cx).is_none(),
        "Projects has focus, even though the Conversation is still selected"
    );
    cx.update(|cx| cx.set_reduce_motion(false));
    frames(cx, &f);
    let mut visual = VisualTestContext::from_window(f.window, cx);
    assert!(visual.debug_bounds("cootje").is_none());
    assert_eq!(
        visual.debug_bounds("conversation-drizzle").unwrap(),
        visual.debug_bounds("conversation-history").unwrap()
    );
    cx.simulate_keystrokes(f.window, "secondary-2");
    assert_eq!(portrait(cx).unwrap(), before);
    let width = VisualTestContext::from_window(f.window, cx)
        .debug_bounds("conversation-history")
        .unwrap()
        .size
        .width;
    cx.simulate_keystrokes(f.window, "secondary-b");
    let after = portrait(cx).unwrap();
    assert_eq!(before.size, after.size);
    let history = VisualTestContext::from_window(f.window, cx)
        .debug_bounds("conversation-history")
        .unwrap();
    assert_ne!(width, history.size.width, "the keyboard toggled Projects");
    cx.simulate_window_resize(f.window, size(px(760.), px(480.)));
    portrait(cx).expect("the largest portrait fits a short history pane");
    f.state.update(cx, |state, cx| {
        state.set_setting(super::RAIN_SETTING, json!({"opacity": 0}));
        cx.notify();
    });
    assert!(portrait(cx).is_none());
}

#[gpui_kit::test]
fn tool_activity_folds_across_updates_and_opens_from_the_keyboard(cx: &mut TestAppContext) {
    use crate::{
        app::AppEvent,
        harness::{ContentBlock, ConversationEvent, Message},
    };
    use gpui_kit::VisualTestContext;

    let f = open(cx);
    let id = f.thread;
    let key = format!("toolrun:{id}:first:0");
    let send = |cx: &mut TestAppContext, messages| {
        cx.read(|cx| {
            let state = f.state.read(cx);
            state
                .events
                .try_send(AppEvent::Harness(
                    id,
                    state.conversations[&id].generation,
                    ConversationEvent::History {
                        messages,
                        next_cursor: None,
                    },
                ))
                .unwrap();
        });
        frames(cx, &f);
    };
    let assistant = |id: &str, content| Message {
        id: id.into(),
        role: "assistant".into(),
        content,
        raw: None,
        tool_call_id: None,
        error: false,
        exit_code: None,
    };
    let call = |id: &str| ContentBlock::ToolCall {
        id: id.into(),
        name: "bash".into(),
        intent: None,
        input: serde_json::json!({"command": "cargo test"}),
    };
    let result = |id: &str, code| Message {
        role: "toolResult".into(),
        tool_call_id: Some(id.into()),
        exit_code: Some(code),
        ..assistant(&format!("{id}-result"), vec![])
    };
    let visible = |cx: &mut TestAppContext, selector| {
        VisualTestContext::from_window(f.window, cx)
            .debug_bounds(selector)
            .is_some()
    };
    assert!(!visible(cx, "conversation-tool-run"));
    run_turn(cx, &f, true);
    send(cx, vec![assistant("first", vec![call("one")])]);
    assert!(!visible(cx, "conversation-tool-card"));
    cx.update_window(f.window, |_, window, _| {
        assert_eq!(
            window.find(key.clone()).label(),
            Some("1 tool call, 1 running")
        );
    })
    .unwrap();
    send(
        cx,
        vec![
            result("one", 0),
            assistant("thought", vec![ContentBlock::Thinking(String::new())]),
            assistant("second", (2..=18).map(|i| call(&i.to_string())).collect()),
            result("2", 1),
            assistant("reply", vec![ContentBlock::Text("Finished".into())]),
        ],
    );
    run_turn(cx, &f, false);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.simulate_window_resize(f.window, size(px(760.), px(560.)));
        cx.update_window(f.window, |_, window, cx| {
            Theme::change(mode, Some(window), cx)
        })
        .unwrap();
        frames(cx, &f);
        assert!(visible(cx, "transcript-prose"));
        assert!(!visible(cx, "conversation-tool-summary-line"));
        cx.update_window(f.window, |_, window, cx| {
            assert_eq!(
                window.find(key.clone()).label(),
                Some("18 tool calls, 1 failed, 16 without result")
            );
            for _ in 0..96 {
                if window.find(key.clone()).focused() == Some(true) {
                    break;
                }
                window.press("tab", cx);
            }
            assert_eq!(window.find(key.clone()).focused(), Some(true));
            window.press("enter", cx);
        })
        .unwrap();
        frames(cx, &f);
        assert!(visible(cx, "conversation-tool-summary-line"));
        assert!(visible(cx, "conversation-tool-full-result"));
        assert!(
            visible(cx, "conversation-tool-run"),
            "the button stays on screen after expansion"
        );
        cx.update_window(f.window, |_, window, cx| {
            assert!(
                window.try_find(key.clone()).is_some(),
                "summary still in view"
            );
            assert_eq!(
                window.find(key.clone()).focused(),
                Some(true),
                "summary keeps keyboard focus"
            );
            assert_eq!(
                window.find(key.clone()).description(),
                Some("Hide tool calls")
            );
            window.press("space", cx);
        })
        .unwrap();
        frames(cx, &f);
        assert!(!visible(cx, "conversation-tool-card"));
    }
}
