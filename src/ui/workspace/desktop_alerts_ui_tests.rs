use crate::{
    app::{AppEvent, AppState, Bootstrap, ConversationSession, NoticeLevel},
    harness::{ConversationEvent, ConversationState, TurnOutcome, UserRequest, UserRequestKind},
    model::{Project, ProjectDefaults, ThreadId, ThreadKind},
    store::Store,
    ui::{
        commands,
        workspace::{Workspace, WorkspaceRoot},
    },
};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, SystemNotificationResponse, TestAppContext,
    VisualTestContext, component::Root,
};
use uuid::Uuid;

struct Fixture {
    window: AnyWindowHandle,
    state: Entity<AppState>,
    background: (ThreadId, Uuid),
    selected: ThreadId,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    cx.dispatcher.allow_parking();
    let directory = std::env::temp_dir().join(format!("drostje-alerts-ui-{}", Uuid::new_v4()));
    let store = Store::open(directory.join("ui")).unwrap();
    let project = Project {
        id: Uuid::new_v4(),
        name: "Alerts".into(),
        root: directory.join("repo"),
        archived: false,
        defaults: ProjectDefaults::default(),
    };
    let project_id = project.id;
    smol::block_on(store.save_project(project)).unwrap();
    let snapshot = smol::block_on(store.snapshot()).unwrap();
    cx.update(|cx| {
        cx.set_app_identity(crate::APP_IDENTIFIER, crate::APP_NAME);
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
    let (background, selected) = state.update(cx, |state, _| {
        state.select_project(project_id);
        let mut threads = Vec::new();
        for _ in 0..2 {
            state.new_thread(ThreadKind::Conversation).unwrap();
            let thread = state.selected_thread.unwrap();
            let mut session = ConversationSession::new(None);
            session.state = ConversationState::Ready;
            session.persisted = true;
            threads.push((thread, session.generation));
            state.conversations.insert(thread, session);
        }
        (threads[0], threads[1].0)
    });
    let window = cx.add_window(|window, cx| {
        let workspace = cx.new(|cx| Workspace::new(state.clone(), window, cx));
        let content = cx.new(|_| WorkspaceRoot::new(workspace));
        Root::new(content, window, cx)
    });
    cx.run_until_parked();
    Fixture {
        window: window.into(),
        state,
        background,
        selected,
    }
}

fn harness(f: &Fixture, cx: &mut TestAppContext, events: Vec<ConversationEvent>) {
    let (thread, generation) = f.background;
    let sender = f.state.read_with(cx, |state, _| state.events.clone());
    for event in events {
        sender
            .try_send(AppEvent::Harness(thread, generation, event))
            .unwrap();
    }
    cx.run_until_parked();
}

fn turn(outcome: TurnOutcome) -> Vec<ConversationEvent> {
    vec![
        ConversationEvent::StateChanged(ConversationState::Running),
        ConversationEvent::TurnSettled {
            request_id: Uuid::new_v4(),
            outcome,
        },
        ConversationEvent::StateChanged(ConversationState::Ready),
    ]
}

fn question() -> Vec<ConversationEvent> {
    vec![
        ConversationEvent::StateChanged(ConversationState::Running),
        ConversationEvent::UserRequest(UserRequest {
            id: Uuid::new_v4().to_string(),
            kind: UserRequestKind::Permission,
            title: "Run cargo check?".into(),
            options: Vec::new(),
            text: String::new(),
            placeholder: None,
            deadline: None,
        }),
    ]
}

fn shown(cx: &TestAppContext) -> Vec<(String, String, String)> {
    cx.shown_system_notifications()
        .into_iter()
        .map(|n| (n.tag.to_string(), n.title.to_string(), n.body.to_string()))
        .collect()
}

fn window_active(f: &Fixture, cx: &mut TestAppContext) -> bool {
    cx.update_window(f.window, |_, window, _| window.is_window_active())
        .unwrap()
}

#[gpui_kit::test]
fn agent_attention_reaches_the_desktop_once_while_away_and_opens_its_thread(
    cx: &mut TestAppContext,
) {
    let f = open(cx);
    let (thread, _) = f.background;
    let tag = format!("thread:{thread}");
    cx.update_window(f.window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert!(window_active(&f, cx));

    harness(&f, cx, turn(TurnOutcome::Completed));
    assert!(
        shown(cx).is_empty(),
        "nothing is posted while DROSTJE. is in front"
    );

    VisualTestContext::from_window(f.window, cx).deactivate_window();
    assert!(!window_active(&f, cx));
    harness(&f, cx, question());
    let first = shown(cx);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].0, tag);
    assert!(!first[0].1.is_empty(), "the Thread title heads the alert");
    assert!(
        first[0].2.ends_with("is waiting for your answer"),
        "{:?}",
        first[0].2
    );

    harness(
        &f,
        cx,
        vec![ConversationEvent::Notice {
            level: "warning".into(),
            text: "Declined a Claude Code request: permission check".into(),
        }],
    );
    harness(&f, cx, turn(TurnOutcome::Completed));
    assert_eq!(shown(cx).len(), 1, "one alert per Thread while away");

    f.state.update(cx, |state, cx| {
        state.notice(NoticeLevel::Error, "Could not save spaces: disk full");
        state.notice(NoticeLevel::Error, "Could not save spaces: disk full");
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(
        shown(cx)[1..],
        [(
            "error".to_owned(),
            "DROSTJE.".to_owned(),
            "Could not save spaces: disk full".to_owned()
        )]
    );

    assert_eq!(
        f.state.read_with(cx, |state, _| state.selected_thread),
        Some(f.selected)
    );
    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: tag.clone().into(),
        action_id: None,
    });
    cx.run_until_parked();
    assert!(
        window_active(&f, cx),
        "clicking the alert brings DROSTJE. forward"
    );
    assert_eq!(
        f.state.read_with(cx, |state, _| state.selected_thread),
        Some(thread),
        "and opens the Thread that asked"
    );

    VisualTestContext::from_window(f.window, cx).deactivate_window();
    harness(&f, cx, turn(TurnOutcome::Failed));
    let last = shown(cx).pop().unwrap();
    assert_eq!(
        shown(cx).len(),
        3,
        "coming back resets the once-per-Thread rule"
    );
    assert_eq!(last.0, tag);
    assert!(last.2.ends_with("failed"), "{:?}", last.2);
}
