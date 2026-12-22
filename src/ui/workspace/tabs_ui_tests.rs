use super::tabs::{NO_OTHER_TABS, NO_TAB_TO_CLOSE};
use crate::{
    app::{AppState, Bootstrap},
    model::{Project, ProjectDefaults, SubagentLink, ThreadId, ThreadKind},
    store::Store,
    ui::{
        commands::{self, Command},
        workspace::{Region, Workspace, WorkspaceRoot},
    },
};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, MouseButton, TestAppContext,
    component::Root,
    test::{ClickOptions, TestWindowExt},
};
use std::path::PathBuf;
use uuid::Uuid;

struct Fixture {
    directory: PathBuf,
    window: AnyWindowHandle,
    state: Entity<AppState>,
    workspace: Entity<Workspace>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn open(cx: &mut TestAppContext) -> Fixture {
    cx.dispatcher.allow_parking();
    let directory = std::env::temp_dir().join(format!("drostje-tabs-ui-{}", Uuid::new_v4()));
    let store = Store::open(directory.join("ui")).unwrap();
    let project = Project {
        id: Uuid::new_v4(),
        name: "Tabs QA".into(),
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
    state.update(cx, |state, _| state.select_project(project_id));
    let fixture = Fixture {
        directory,
        window: window.into(),
        state,
        workspace: workspace.unwrap(),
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

fn conversation(cx: &mut TestAppContext, f: &Fixture, title: &str) -> ThreadId {
    let id = f.state.update(cx, |state, cx| {
        state.new_thread(ThreadKind::Conversation).unwrap();
        let mut thread = state.thread().unwrap().clone();
        thread.title = title.into();
        let id = thread.id;
        state.save_thread(thread);
        cx.notify();
        id
    });
    frames(cx, f);
    id
}

fn open_tabs(cx: &mut TestAppContext, f: &Fixture) -> Vec<ThreadId> {
    cx.read(|cx| f.state.read(cx).open_threads.clone())
}

fn reason(cx: &mut TestAppContext, f: &Fixture, command: Command) -> Option<String> {
    cx.read(|cx| command.disabled_reason_in_workspace(f.workspace.read(cx), cx))
}

fn tab(id: ThreadId) -> String {
    format!("thread-tab-{id}")
}

#[gpui_kit::test]
fn thread_groups_fold_by_keyboard_and_mouse_and_open_search_results(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = conversation(cx, &f, "Parser");
    let review = ThreadId::new_v4();
    let tests = ThreadId::new_v4();
    f.state.update(cx, |state, cx| {
        for (id, title) in [(review, "Review"), (tests, "Tests")] {
            let mut child = state.thread().unwrap().clone();
            child.id = id;
            child.title = title.into();
            child.subagent = Some(SubagentLink {
                parent,
                request_id: child.title.clone(),
                turn: None,
            });
            state.insert_test_subagent(child);
        }
        state.select_thread(parent);
        cx.notify();
    });
    cx.update_window(f.window, |_, window, _| window.activate_window())
        .unwrap();
    frames(cx, &f);
    let visible = |cx: &mut TestAppContext, id: ThreadId| {
        cx.update_window(f.window, |_, window, _| {
            window.try_find(format!("thread-{id}")).is_some()
        })
        .unwrap()
    };
    cx.simulate_keystrokes(f.window, "secondary-1 h");
    frames(cx, &f);
    assert!(visible(cx, parent));
    assert!(!visible(cx, review));
    assert!(!visible(cx, tests));
    cx.simulate_keystrokes(f.window, "right");
    frames(cx, &f);
    assert!(visible(cx, review));
    assert!(visible(cx, tests));
    cx.update_window(f.window, |_, window, cx| {
        window.click(format!("thread-group-{parent}"), cx)
    })
    .unwrap();
    frames(cx, &f);
    assert!(!visible(cx, review));
    cx.simulate_keystrokes(f.window, "/");
    frames(cx, &f);
    cx.simulate_keystrokes(f.window, "r e v i e w");
    frames(cx, &f);
    assert!(visible(cx, parent));
    assert!(visible(cx, review));
    assert!(!visible(cx, tests));
    cx.simulate_keystrokes(f.window, "enter enter");
    frames(cx, &f);
    assert_eq!(cx.read(|cx| f.state.read(cx).selected_thread), Some(review));
    assert_eq!(open_tabs(cx, &f), [parent, review]);
}

#[gpui_kit::test]
fn every_tab_closes_by_middle_click_and_from_its_context_menu(cx: &mut TestAppContext) {
    let f = open(cx);
    let first = conversation(cx, &f, "Release notes");
    let second = conversation(cx, &f, "Changelog");
    let third = conversation(cx, &f, "Retro");
    assert_eq!(open_tabs(cx, &f), [first, second, third]);

    cx.update_window(f.window, |_, window, cx| {
        window.click_with_options(
            tab(third),
            ClickOptions::new().with_button(MouseButton::Middle),
            cx,
        )
    })
    .unwrap();
    frames(cx, &f);
    assert_eq!(
        open_tabs(cx, &f),
        [first, second],
        "a middle click closes the tab under the pointer"
    );

    cx.update_window(f.window, |_, window, cx| window.right_click(tab(first), cx))
        .unwrap();
    frames(cx, &f);
    assert!(
        cx.update_window(f.window, |_, window, _| window
            .try_find("popup-menu")
            .is_some())
            .unwrap(),
        "a right click opens the tab's context menu"
    );
    cx.simulate_keystrokes(f.window, "up up enter");
    frames(cx, &f);
    assert_eq!(
        open_tabs(cx, &f),
        [first],
        "Close other tabs keeps the right-clicked tab, not the selected one"
    );
    assert_eq!(
        reason(cx, &f, Command::CloseOtherTabs).as_deref(),
        Some(NO_OTHER_TABS)
    );

    conversation(cx, &f, "Planning");
    assert_eq!(reason(cx, &f, Command::CloseOtherTabs), None);
    let workspace = f.workspace.clone();
    cx.update_window(f.window, |_, window, cx| {
        window.activate_window();
        workspace.update(cx, |workspace, cx| {
            workspace.focus_region(Region::Thread, window, cx)
        });
    })
    .unwrap();
    frames(cx, &f);
    cx.simulate_keystrokes(f.window, "secondary-shift-p");
    frames(cx, &f);
    cx.simulate_keystrokes(f.window, "c l o s e space a l l space t a b s");
    frames(cx, &f);
    cx.simulate_keystrokes(f.window, "enter");
    frames(cx, &f);
    assert!(
        open_tabs(cx, &f).is_empty(),
        "Close all tabs from the palette closes every tab in the group"
    );
    assert_eq!(
        reason(cx, &f, Command::CloseAllTabs).as_deref(),
        Some(NO_TAB_TO_CLOSE)
    );
}
