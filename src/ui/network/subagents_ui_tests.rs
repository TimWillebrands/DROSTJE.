use super::{NetworkPanel, View, subagents::Section};
use crate::{
    app::{
        AppState, Bootstrap, PARENT_ARCHIVED, PresentationChange, SUBAGENT_NOT_RUNNING, SidebarTab,
    },
    harness::ConversationCommand,
    model::{
        Project, ProjectDefaults, SubagentLink, SubagentOutcome, SubagentTurn, ThreadId, ThreadKind,
    },
    store::Store,
    ui::{
        commands::{self, Command},
        workspace::{Region, Workspace, WorkspaceRoot},
    },
};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, TestAppContext,
    component::{Root, Theme, ThemeMode},
    point, px,
    test::TestWindowExt,
};
use std::{path::PathBuf, time::Duration};
use uuid::Uuid;

struct Fixture {
    directory: PathBuf,
    window: AnyWindowHandle,
    state: Entity<AppState>,
    workspace: Entity<Workspace>,
    parent: ThreadId,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[derive(Clone, Copy)]
enum Child {
    Running,
    Queued,
    Settled(SubagentOutcome),
    Unsettled,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    cx.dispatcher.allow_parking();
    let directory = std::env::temp_dir().join(format!("drostje-subagents-ui-{}", Uuid::new_v4()));
    let store = Store::open(directory.join("ui")).unwrap();
    let project = Project {
        id: Uuid::new_v4(),
        name: "Subagents QA".into(),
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
    let parent = state.update(cx, |state, cx| {
        state.select_project(project_id);
        state.new_thread(ThreadKind::Conversation).unwrap();
        let id = state.selected_thread.unwrap();
        let mut thread = state.thread().unwrap().clone();
        thread.title = "Release notes".into();
        state.save_thread(thread);
        cx.notify();
        id
    });
    let fixture = Fixture {
        directory,
        window: window.into(),
        state,
        workspace: workspace.unwrap(),
        parent,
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

fn spawn(cx: &mut TestAppContext, f: &Fixture, title: &str, child: Child) -> ThreadId {
    let parent = f.parent;
    let id = f.state.update(cx, |state, cx| {
        let id = ThreadId::new_v4();
        let mut thread = state
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == parent)
            .unwrap()
            .clone();
        thread.id = id;
        thread.created_at = crate::platform::now();
        thread.updated_at = thread.created_at.clone();
        thread.title = title.into();
        thread.harness = "claude-code".into();
        thread.effort = Some("high".into());
        let started = crate::platform::timestamp_before(Duration::from_secs(75));
        let turn = |outcome: Option<SubagentOutcome>| SubagentTurn {
            id: Uuid::new_v4(),
            started_at: started.clone(),
            settled_at: outcome.map(|_| crate::platform::timestamp_before(Duration::from_secs(5))),
            outcome,
        };
        thread.subagent = Some(SubagentLink {
            parent,
            request_id: title.into(),
            turn: match child {
                Child::Running => Some(turn(None)),
                Child::Queued => None,
                Child::Settled(outcome) => Some(turn(Some(outcome))),
                Child::Unsettled => Some(turn(None)),
            },
        });
        if let Child::Queued = child {
            thread.queued.push(crate::model::QueuedMessage {
                id: Uuid::new_v4(),
                text: "Waiting for a slot".into(),
                attachments: Vec::new(),
            });
        }
        state.insert_test_subagent(thread);
        if let Child::Running = child {
            state.active_threads.insert(id);
        }
        cx.emit(PresentationChange::Thread(id));
        cx.notify();
        id
    });
    frames(cx, f);
    id
}

fn network(cx: &mut TestAppContext, f: &Fixture) -> Entity<NetworkPanel> {
    let parent = f.parent;
    cx.read(|cx| f.workspace.read(cx).network_sidebar(parent, cx).unwrap())
}

fn focus_thread(cx: &mut TestAppContext, f: &Fixture) {
    let workspace = f.workspace.clone();
    cx.update_window(f.window, |_, window, cx| {
        window.activate_window();
        workspace.update(cx, |workspace, cx| {
            workspace.focus_region(Region::Thread, window, cx)
        });
    })
    .unwrap();
    frames(cx, f);
}

fn palette(cx: &mut TestAppContext, f: &Fixture, keys: &str) {
    cx.simulate_keystrokes(f.window, "secondary-shift-p");
    frames(cx, f);
    assert!(
        cx.read(|cx| f.workspace.read(cx).palette.is_some()),
        "the palette opened"
    );
    let typed = keys.trim_end_matches(" enter");
    cx.simulate_keystrokes(f.window, typed);
    frames(cx, f);
    let query = cx.read(|cx| {
        f.workspace
            .read(cx)
            .palette
            .as_ref()
            .map(|palette| palette.read(cx).command.read(cx).query(cx).to_string())
    });
    assert_eq!(
        query.as_deref(),
        Some(typed.replace(' ', "").replace("space", " ").as_str())
    );
    cx.simulate_keystrokes(f.window, "enter");
    frames(cx, f);
    assert!(
        cx.read(|cx| f.workspace.read(cx).palette.is_none()),
        "the palette ran {keys:?}"
    );
}

fn keys(cx: &mut TestAppContext, f: &Fixture, keys: &str) {
    cx.simulate_keystrokes(f.window, keys);
    frames(cx, f);
}

fn selected_row(cx: &mut TestAppContext, f: &Fixture) -> Option<ThreadId> {
    let network = network(cx, f);
    cx.read(|cx| network.read(cx).selected_subagent(cx))
}

fn reason(cx: &mut TestAppContext, f: &Fixture, command: Command) -> Option<String> {
    cx.read(|cx| command.disabled_reason_in_workspace(f.workspace.read(cx), cx))
}

fn show_subagents(cx: &mut TestAppContext, f: &Fixture) {
    focus_thread(cx, f);
    palette(cx, f, "s h o w space s u b a g e n t s enter");
    let parent = f.parent;
    cx.read(|cx| {
        let state = f.state.read(cx);
        assert!(state.thread_sidebar_open(parent));
        assert_eq!(state.thread_sidebar_tab(parent), SidebarTab::Agents);
    });
    let network = network(cx, f);
    assert!(cx.read(|cx| network.read(cx).shows_subagents()));
}

#[gpui_kit::test]
fn subagents_render_every_state_and_enter_opens_the_selected_child(cx: &mut TestAppContext) {
    let f = open(cx);
    show_subagents(cx, &f);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update_window(f.window, |_, window, cx| {
            Theme::change(mode, Some(window), cx);
            window.render_frame(cx);
            assert!(window.find("subagents-empty").visible());
            assert!(window.try_find("subagents-running").is_none());
        })
        .unwrap();
    }
    let panel = network(cx, &f);
    let (shown, expected) = cx.read(|cx| {
        (
            panel
                .read(cx)
                .subagents
                .read(cx)
                .delegate()
                .start_reason
                .clone(),
            f.state.read(cx).subagent_start_reason(f.parent),
        )
    });
    assert_eq!(shown, expected);
    assert_eq!(
        reason(cx, &f, Command::OpenSubagent).as_deref(),
        Some(commands::SELECT_SUBAGENT_FIRST)
    );
    let running = spawn(cx, &f, "Map the release scripts", Child::Running);
    let queued = spawn(cx, &f, "Check the changelog", Child::Queued);
    let completed = spawn(
        cx,
        &f,
        "Draft notes",
        Child::Settled(SubagentOutcome::Completed),
    );
    let failed = spawn(
        cx,
        &f,
        "Run the tests",
        Child::Settled(SubagentOutcome::Failed),
    );
    let stopped = spawn(
        cx,
        &f,
        "Bump versions",
        Child::Settled(SubagentOutcome::Stopped),
    );
    let unknown = spawn(cx, &f, "Tag the release", Child::Unsettled);
    let network = network(cx, &f);
    cx.read(|cx| {
        let list = &network.read(cx).subagents.read(cx).delegate().list;
        let ids = |section| {
            list.section(section)
                .iter()
                .map(|row| row.thread)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(Section::Running), [running]);
        assert_eq!(ids(Section::Earlier).len(), 5);
        for id in [queued, completed, failed, stopped, unknown] {
            assert!(ids(Section::Earlier).contains(&id));
        }
        assert_eq!(list.running_count(), 1);
    });
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update_window(f.window, |_, window, cx| {
            Theme::change(mode, Some(window), cx);
            window.render_frame(cx);
            assert!(window.try_find("subagents-empty").is_none());
            assert!(window.find("subagents-running").visible());
            assert!(window.find("subagents-tokens").visible());
            for id in [running, queued, completed, failed, stopped, unknown] {
                assert!(
                    window.find(format!("subagent-row-{id}")).visible(),
                    "row for {id}"
                );
            }
            assert!(window.find(format!("stop-subagent-{running}")).visible());
            let elapsed_right = |id: ThreadId| window.find(format!("subagent-elapsed-{id}")).bounds().right();
            let column = elapsed_right(running);
            for id in [queued, completed, failed, stopped, unknown] {
                assert_eq!(
                    elapsed_right(id),
                    column,
                    "elapsed for {id} lines up with the running row's elapsed"
                );
            }
            let stop = window.find(format!("stop-subagent-{running}")).bounds();
            let row = window.find(format!("subagent-row-{running}")).bounds();
            assert!(
                stop.left() >= column && stop.right() <= row.right(),
                "the Stop button sits between the elapsed column and the row's edge: {stop:?}, column ends at {column:?}, row {row:?}"
            );
            assert!(window.try_find(format!("stop-subagent-{queued}")).is_none());
            assert!(
                window
                    .try_find(format!("stop-subagent-{completed}"))
                    .is_none()
            );
        })
        .unwrap();
    }
    assert!(
        cx.read(|cx| network.read(cx).tick.is_some()),
        "a visible running row keeps its elapsed time ticking"
    );
    cx.executor().advance_clock(Duration::from_secs(1));
    frames(cx, &f);
    assert!(cx.read(|cx| network.read(cx).tick.is_some()));
    keys(cx, &f, "g g");
    assert_eq!(selected_row(cx, &f), Some(running));
    keys(cx, &f, "j");
    let first_earlier = selected_row(cx, &f).unwrap();
    assert!([queued, completed, failed, stopped, unknown].contains(&first_earlier));
    keys(cx, &f, "shift-g");
    let last = selected_row(cx, &f).unwrap();
    assert!([queued, completed, failed, stopped, unknown].contains(&last));
    keys(cx, &f, "k");
    assert_ne!(selected_row(cx, &f), Some(last));
    keys(cx, &f, "g g j k");
    assert_eq!(selected_row(cx, &f), Some(running));
    assert_eq!(reason(cx, &f, Command::OpenSubagent), None);
    keys(cx, &f, "enter");
    cx.read(|cx| {
        let state = f.state.read(cx);
        assert_eq!(state.selected_thread, Some(running));
        assert!(state.open_threads.contains(&running));
    });
    cx.update_window(f.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find(format!("thread-tab-parent-{running}"))
                .visible()
        );
    })
    .unwrap();
    assert_eq!(reason(cx, &f, Command::OpenParent), None);
}

#[gpui_kit::test]
fn opening_a_failed_review_shows_the_turn_reason_and_keeps_recovery_available(
    cx: &mut TestAppContext,
) {
    let f = open(cx);
    let child = spawn(
        cx,
        &f,
        "Review inference",
        Child::Settled(SubagentOutcome::Failed),
    );
    f.state.update(cx, |state, cx| {
        let mut thread = state
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == child)
            .unwrap()
            .clone();
        thread.harness = "codex".into();
        thread.submission = Some(serde_json::json!({
            "text":"Review inference", "state":"failed", "accepted":true,
            "error":"This content was flagged for possible cybersecurity risk."
        }));
        state.save_thread(thread);
        state.attach_test_runtime(child);
        cx.notify();
    });
    show_subagents(cx, &f);
    keys(cx, &f, "g g enter");
    assert_eq!(cx.read(|cx| f.state.read(cx).selected_thread), Some(child));
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update_window(f.window, |_, window, cx| {
            Theme::change(mode, Some(window), cx);
            window.render_frame(cx);
            let recovery = window.find("submission-recovery");
            assert!(recovery.visible());
            let text = recovery.label().unwrap();
            assert!(
                text.contains("Turn failed.") && text.contains("possible cybersecurity risk."),
                "{text}"
            );
            assert!(window.find("restore-submitted").visible());
            assert!(window.find("dismiss-submitted").visible());
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn a_subagent_shows_only_its_private_exchange_and_can_open_the_parent(cx: &mut TestAppContext) {
    let f = open(cx);
    let child = spawn(cx, &f, "Inspect notes", Child::Running);
    let sibling = spawn(cx, &f, "Review notes", Child::Running);
    f.state.update(cx, |state, cx| {
        state.select_thread(child);
        cx.emit(PresentationChange::Selection);
        cx.notify();
    });
    frames(cx, &f);
    focus_thread(cx, &f);
    palette(
        cx,
        &f,
        "s h o w space g r o u p space m e s s a g e s enter",
    );
    let panel = cx.read(|cx| f.workspace.read(cx).network_sidebar(child, cx).unwrap());
    cx.update_window(f.window, |_, window, cx| {
        let state = f.state.read(cx);
        assert!(!state.network_joined(child));
        assert!(!state.network_joined(f.parent));
        let space = state.active_space;
        let message = |recipient, group| crate::network::NetworkMessage {
            id: Uuid::new_v4(),
            space,
            group,
            sender: f.parent,
            sender_name: "Release notes".into(),
            body: "Inspect this change".into(),
            broadcast: false,
            created_at: crate::platform::now(),
            deliveries: vec![crate::network::Delivery {
                recipient,
                recipient_name: recipient.to_string(),
                state: crate::network::DeliveryState::Queued,
                attempt: None,
            }],
            priority: crate::network::Priority::Normal,
            reply_to: None,
            exchange: None,
            expect_reply: false,
            report: None,
        };
        let direct = message(child, Some(f.parent));
        let direct_id = direct.id;
        f.state.update(cx, |state, _| {
            state.network.snapshot = std::sync::Arc::new(crate::network::NetworkSnapshot {
                messages: vec![
                    direct,
                    message(sibling, Some(f.parent)),
                    message(Uuid::new_v4(), None),
                ],
                ..Default::default()
            });
            state.network.revision += 1;
        });
        for view in [
            View::Subagents,
            View::Members,
            View::Messages,
            View::GroupMessages,
        ] {
            panel.update(cx, |panel, cx| panel.show_view(view, window, cx));
            window.render_frame(cx);
            assert!(window.find("open-group-parent").visible());
            assert!(window.try_find("toggle-space-network").is_none());
            let rows = &panel.read(cx).list.read(cx).delegate().rows;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].id(), direct_id);
        }
        window.press("enter", cx);
        assert!(panel.read(cx).inspection_focus.is_focused(window));
        window.press("escape", cx);
    })
    .unwrap();
    palette(cx, &f, "o p e n space p a r e n t enter");
    assert_eq!(
        cx.read(|cx| f.state.read(cx).selected_thread),
        Some(f.parent)
    );
}

#[gpui_kit::test]
fn the_breadcrumb_opens_the_parent_until_it_is_archived(cx: &mut TestAppContext) {
    let f = open(cx);
    let child = spawn(
        cx,
        &f,
        "Draft notes",
        Child::Settled(SubagentOutcome::Completed),
    );
    let parent = f.parent;
    f.state.update(cx, |state, cx| {
        state.select_thread(child);
        cx.emit(PresentationChange::Selection);
        cx.notify();
    });
    frames(cx, &f);
    let crumb = format!("thread-tab-parent-{child}");
    cx.update_window(f.window, |_, window, cx| {
        let bounds = window.find(crumb.clone()).bounds();
        window.click_at(crumb.clone(), point(px(4.), bounds.size.height / 2.), cx);
    })
    .unwrap();
    frames(cx, &f);
    assert_eq!(
        cx.read(|cx| f.state.read(cx).selected_thread),
        Some(parent),
        "clicking the parent crumb opens the parent"
    );
    focus_thread(cx, &f);
    f.state.update(cx, |state, cx| {
        state.select_thread(child);
        cx.emit(PresentationChange::Selection);
        cx.notify();
    });
    frames(cx, &f);
    focus_thread(cx, &f);
    palette(cx, &f, "o p e n space p a r e n t enter");
    assert_eq!(
        cx.read(|cx| f.state.read(cx).selected_thread),
        Some(parent),
        "Open parent Conversation runs from the palette"
    );
    f.state.update(cx, |state, cx| {
        let mut thread = state
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == parent)
            .unwrap()
            .clone();
        thread.archived = true;
        state.save_thread(thread);
        state.select_thread(child);
        cx.emit(PresentationChange::Selection);
        cx.notify();
    });
    frames(cx, &f);
    assert_eq!(
        reason(cx, &f, Command::OpenParent).as_deref(),
        Some(PARENT_ARCHIVED)
    );
    cx.update_window(f.window, |_, window, cx| {
        let bounds = window.find(crumb.clone()).bounds();
        window.click_at(crumb.clone(), point(px(4.), bounds.size.height / 2.), cx);
    })
    .unwrap();
    frames(cx, &f);
    assert_eq!(
        cx.read(|cx| f.state.read(cx).selected_thread),
        Some(child),
        "an archived parent cannot be opened"
    );
}

#[gpui_kit::test]
fn stop_runs_from_the_palette_only_for_a_running_subagent(cx: &mut TestAppContext) {
    let f = open(cx);
    let running = spawn(cx, &f, "Map the release scripts", Child::Running);
    let runtime = f
        .state
        .update(cx, |state, _| state.attach_test_runtime(running));
    spawn(
        cx,
        &f,
        "Draft notes",
        Child::Settled(SubagentOutcome::Completed),
    );
    show_subagents(cx, &f);
    keys(cx, &f, "shift-g");
    assert_eq!(
        reason(cx, &f, Command::StopSubagent).as_deref(),
        Some(SUBAGENT_NOT_RUNNING)
    );
    cx.simulate_keystrokes(f.window, "secondary-shift-p");
    frames(cx, &f);
    cx.simulate_keystrokes(f.window, "s t o p space s u b a g e n t enter");
    frames(cx, &f);
    assert!(
        cx.read(|cx| f.workspace.read(cx).palette.is_some()),
        "a disabled command keeps the palette open"
    );
    cx.simulate_keystrokes(f.window, "escape");
    frames(cx, &f);
    assert!(runtime.try_recv().is_err(), "nothing was stopped");
    focus_thread(cx, &f);
    show_subagents(cx, &f);
    keys(cx, &f, "g g");
    assert_eq!(selected_row(cx, &f), Some(running));
    assert_eq!(reason(cx, &f, Command::StopSubagent), None);
    palette(cx, &f, "s t o p space s u b a g e n t enter");
    assert!(
        matches!(runtime.try_recv(), Ok(ConversationCommand::Interrupt)),
        "Stop Subagent interrupts the child's turn"
    );
    keys(cx, &f, "shift-g");
    cx.update_window(f.window, |_, window, cx| {
        window.click(format!("stop-subagent-{running}"), cx)
    })
    .unwrap();
    frames(cx, &f);
    assert_eq!(selected_row(cx, &f), Some(running));
    assert!(
        matches!(runtime.try_recv(), Ok(ConversationCommand::Interrupt)),
        "the row's Stop button runs Stop Subagent for its own row"
    );
}

#[gpui_kit::test]
fn the_agents_tab_opens_on_the_first_spawn_of_each_turn(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = f.parent;
    let turn = |cx: &mut TestAppContext, running: bool| {
        f.state.update(cx, |state, cx| {
            if running {
                state.active_threads.insert(parent);
            } else {
                state.active_threads.remove(&parent);
            }
            cx.emit(PresentationChange::Thread(parent));
            cx.notify();
        });
        frames(cx, &f);
    };
    let agents_open = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            let state = f.state.read(cx);
            state.thread_sidebar_open(parent)
                && state.thread_sidebar_tab(parent) == SidebarTab::Agents
        })
    };
    assert!(!agents_open(cx));
    turn(cx, true);
    spawn(cx, &f, "First", Child::Running);
    assert!(
        agents_open(cx),
        "the first spawn of a turn shows the Agents tab"
    );
    let network = network(cx, &f);
    assert!(cx.read(|cx| network.read(cx).shows_subagents()));
    let workspace = f.workspace.clone();
    cx.update_window(f.window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.execute(Command::ShowNetworkMembers, window, cx)
        });
    })
    .unwrap();
    frames(cx, &f);
    spawn(cx, &f, "Second", Child::Running);
    assert!(
        cx.read(|cx| network.read(cx).view == View::Members),
        "later spawns in the same turn leave the user's choice"
    );
    turn(cx, false);
    turn(cx, true);
    spawn(cx, &f, "Third", Child::Running);
    assert!(agents_open(cx));
    assert!(
        cx.read(|cx| network.read(cx).shows_subagents()),
        "the next turn's first spawn shows the Subagents again"
    );
}

#[gpui_kit::test]
fn a_child_thread_change_refreshes_the_subagents_without_a_state_notify(cx: &mut TestAppContext) {
    let f = open(cx);
    show_subagents(cx, &f);
    let child = spawn(cx, &f, "Map the release scripts", Child::Running);
    let network = network(cx, &f);
    let section = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            network
                .read(cx)
                .subagents
                .read(cx)
                .delegate()
                .list
                .position(child)
                .map(|(section, _)| section)
        })
    };
    assert_eq!(section(cx), Some(Section::Running));
    f.state.update(cx, |state, _| {
        state.active_threads.remove(&child);
        let mut thread = state
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == child)
            .unwrap()
            .clone();
        let turn = thread
            .subagent
            .as_mut()
            .and_then(|link| link.turn.as_mut())
            .unwrap();
        turn.settled_at = Some(crate::platform::now());
        turn.outcome = Some(SubagentOutcome::Completed);
        state.save_thread(thread);
    });
    frames(cx, &f);
    assert_eq!(
        section(cx),
        Some(Section::Running),
        "nothing else refreshes the panel in this test"
    );
    f.state
        .update(cx, |_, cx| cx.emit(PresentationChange::Thread(child)));
    frames(cx, &f);
    assert_eq!(
        section(cx),
        Some(Section::Earlier),
        "the child's Thread change alone moves its row to Earlier"
    );
}
