use super::*;
use crate::app::network::Request;
use crate::network::{DeliveryBatch, NetworkMessage};
use crate::store::Store;
use gpui_kit::{Entity, TestAppContext};
use std::prelude::rust_2024::test;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const HARNESS_EXECUTABLES: [&str; 5] = ["omp", "pi", "claude", "codex", "opencode"];

struct Fixture {
    directory: PathBuf,
    state: Entity<AppState>,
    project: ProjectId,
    work: Option<async_channel::Receiver<Request>>,
    runtimes: std::cell::RefCell<HashMap<ThreadId, Runtime>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

struct Runtime {
    id: ThreadId,
    token: Uuid,
    native: async_channel::Receiver<ConversationCommand>,
}

fn git(root: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=DROSTJE test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(root)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} in the fixture");
}

fn open_store(cx: &mut TestAppContext, directory: &Path, store: Store) -> Entity<AppState> {
    let mut snapshot = smol::block_on(store.snapshot()).unwrap();
    let missing = directory.join("missing");
    snapshot.settings.insert(
        "executables".into(),
        Value::Object(
            HARNESS_EXECUTABLES
                .iter()
                .map(|name| (name.to_string(), json!(missing.join(name))))
                .collect(),
        ),
    );
    let repositories = snapshot
        .projects
        .iter()
        .map(|project| {
            (
                project.id,
                platform::inspect_repository(&project.root).map_err(|error| format!("{error:#}")),
            )
        })
        .collect();
    let diagnostics = HARNESS_EXECUTABLES
        .iter()
        .map(|name| (name.to_string(), format!("Resolved: /fixture/{name}")))
        .collect();
    cx.new(|cx| {
        AppState::new(
            Bootstrap {
                data_dir: directory.join("data"),
                store,
                snapshot,
                diagnostics,
                repositories,
                browser_tools: None,
            },
            cx,
        )
    })
}

fn open(cx: &mut TestAppContext) -> Fixture {
    open_with_network(cx, false)
}

fn open_with_network(cx: &mut TestAppContext, live: bool) -> Fixture {
    cx.dispatcher.allow_parking();
    let directory = std::env::temp_dir().join(format!("drostje-subagents-{}", Uuid::new_v4()));
    let root = directory.join("repo");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(root.join("notes.txt"), "before\n").unwrap();
    git(&root, &["add", "notes.txt"]);
    git(&root, &["commit", "--quiet", "-m", "init"]);
    let store = Store::open(directory.join("data")).unwrap();
    let project = Project {
        id: Uuid::new_v4(),
        name: "Subagents".into(),
        root,
        archived: false,
        defaults: ProjectDefaults::default(),
    };
    let project_id = project.id;
    smol::block_on(store.save_project(project)).unwrap();
    let state = open_store(cx, &directory, store);
    wait(cx, "the network's first snapshot", |cx| {
        (state.read_with(cx, |state, _| state.network.revision) > 0).then_some(())
    });
    let work = state.update(cx, |state, _| {
        state.select_project(project_id);
        (!live).then(|| state.network.capture_requests())
    });
    Fixture {
        directory,
        state,
        project: project_id,
        work,
        runtimes: Default::default(),
    }
}

fn attach(
    state: &mut AppState,
    id: ThreadId,
) -> (Uuid, async_channel::Receiver<ConversationCommand>) {
    let (commands, native) = async_channel::unbounded();
    let mut session = ConversationSession::new(None);
    session.commands = Some(commands);
    session.state = ConversationState::Ready;
    session.persisted = true;
    session.peer_delivery = true;
    let token = session.generation;
    state.conversations.insert(id, session);
    (token, native)
}

fn parent(
    f: &Fixture,
    cx: &mut TestAppContext,
    harness: &str,
    permission: Option<&str>,
) -> Runtime {
    f.state.update(cx, |state, _| {
        state.new_conversation(harness).unwrap();
        let id = state.selected_thread.unwrap();
        let mut thread = state.thread().unwrap().clone();
        thread.title = format!("Parent on {harness}");
        thread.permission_mode = permission.map(str::to_owned);
        state.save_thread(thread);
        let (token, native) = attach(state, id);
        Runtime { id, token, native }
    })
}

fn wait<T>(
    cx: &mut TestAppContext,
    label: &str,
    mut poll: impl FnMut(&mut TestAppContext) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = poll(cx) {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
}

fn begin(
    f: &Fixture,
    cx: &mut TestAppContext,
    caller: ThreadId,
    token: Uuid,
    action: Value,
) -> std::sync::mpsc::Receiver<std::result::Result<Value, String>> {
    begin_with(f, cx, caller, token, action, true)
}

fn begin_with(
    f: &Fixture,
    cx: &mut TestAppContext,
    caller: ThreadId,
    token: Uuid,
    action: Value,
    attach_runtime: bool,
) -> std::sync::mpsc::Receiver<std::result::Result<Value, String>> {
    let action: Action = serde_json::from_value(action).unwrap();
    let (reply, response) = std::sync::mpsc::channel();
    f.state.update(cx, |state, _| {
        let known: HashSet<ThreadId> = state.snapshot.threads.iter().map(|t| t.id).collect();
        state.subagent_tool(caller, token, action, reply);
        if !attach_runtime {
            return;
        }
        let created: Vec<ThreadId> = state
            .snapshot
            .threads
            .iter()
            .filter(|thread| thread.subagent.is_some() && !known.contains(&thread.id))
            .map(|thread| thread.id)
            .collect();
        for child in created {
            let (token, native) = attach(state, child);
            let session = state.conversations.get_mut(&child).unwrap();
            session.state = ConversationState::Starting;
            session.persisted = false;
            session.auto_dispatch = true;
            f.runtimes.borrow_mut().insert(
                child,
                Runtime {
                    id: child,
                    token,
                    native,
                },
            );
        }
    });
    response
}

fn call(
    f: &Fixture,
    cx: &mut TestAppContext,
    caller: ThreadId,
    token: Uuid,
    action: Value,
) -> std::result::Result<Value, String> {
    let response = begin(f, cx, caller, token, action);
    wait(cx, "the subagents tool reply", |_| response.try_recv().ok())
}

fn spawn(
    f: &Fixture,
    cx: &mut TestAppContext,
    parent: &Runtime,
    fields: Value,
) -> std::result::Result<Value, String> {
    let mut action = json!({"action": "spawn"});
    action
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    call(f, cx, parent.id, parent.token, action)
}

fn child_of(result: &std::result::Result<Value, String>) -> ThreadId {
    serde_json::from_value(result.as_ref().unwrap()["child"].clone()).unwrap()
}

fn thread(f: &Fixture, cx: &mut TestAppContext, id: ThreadId) -> Thread {
    f.state.read_with(cx, |state, _| {
        state
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == id)
            .cloned()
            .unwrap()
    })
}

fn thread_count(f: &Fixture, cx: &mut TestAppContext) -> usize {
    f.state
        .read_with(cx, |state, _| state.snapshot.threads.len())
}

fn status_of(f: &Fixture, cx: &mut TestAppContext, parent: ThreadId, child: ThreadId) -> RowStatus {
    f.state.read_with(cx, |state, _| {
        state
            .subagent_rows(parent)
            .into_iter()
            .find(|row| row.thread == child)
            .unwrap()
            .status
    })
}

fn drain(f: &Fixture) -> Vec<Request> {
    let work = f.work.as_ref().unwrap();
    std::iter::from_fn(|| work.try_recv().ok()).collect()
}

fn joined(requests: &[Request]) -> Vec<ThreadId> {
    requests
        .iter()
        .filter_map(|request| match request {
            Request::Membership {
                thread,
                joined: true,
                activation: Some(_),
                ..
            } => Some(*thread),
            _ => None,
        })
        .collect()
}

fn reports(requests: Vec<Request>) -> Vec<(ThreadId, ThreadId, SubagentReport, String)> {
    requests
        .into_iter()
        .filter_map(|request| match request {
            Request::Report {
                child,
                parent,
                report,
                body,
                ..
            } => Some((child, parent, report, body)),
            _ => None,
        })
        .collect()
}

fn spawned(f: &Fixture, cx: &mut TestAppContext, parent: &Runtime, fields: Value) -> Runtime {
    let child = child_of(&spawn(f, cx, parent, fields));
    f.runtimes
        .borrow_mut()
        .remove(&child)
        .expect("a shared spawn gets a test runtime in place of the real one")
}

fn start_turn(f: &Fixture, cx: &mut TestAppContext, child: &Runtime) -> Uuid {
    f.state.update(cx, |state, cx| {
        state.conversations.get_mut(&child.id).unwrap().state = ConversationState::Ready;
        state.receive_conversation(
            child.id,
            ConversationEvent::Ready {
                peer_delivery: true,
                session_ref: format!("session-{}", child.id),
                models: Vec::new(),
            },
            cx,
        );
    });
    wait(cx, "the first prompt submission", |_| {
        match child.native.try_recv() {
            Ok(ConversationCommand::Submit { request_id, .. }) => Some(request_id),
            Ok(_) | Err(_) => None,
        }
    })
}

fn say(f: &Fixture, cx: &mut TestAppContext, child: ThreadId, text: &str) {
    f.state.update(cx, |state, cx| {
        state.receive_conversation(
            child,
            ConversationEvent::MessageUpdated(Message {
                id: format!("assistant:{text}"),
                role: "assistant".into(),
                content: vec![ContentBlock::Text(text.into())],
                raw: None,
                tool_call_id: None,
                error: false,
                exit_code: None,
            }),
            cx,
        )
    });
}

fn settle(
    f: &Fixture,
    cx: &mut TestAppContext,
    child: ThreadId,
    request_id: Uuid,
    outcome: TurnOutcome,
) {
    f.state.update(cx, |state, cx| {
        state.receive_conversation(
            child,
            ConversationEvent::TurnSettled {
                request_id,
                outcome,
            },
            cx,
        )
    });
}

fn interrupted(native: &async_channel::Receiver<ConversationCommand>) -> bool {
    std::iter::from_fn(|| native.try_recv().ok())
        .any(|command| matches!(command, ConversationCommand::Interrupt))
}

#[gpui_kit::test]
fn lockin_can_delegate_without_network_membership(cx: &mut TestAppContext) {
    let f = open(cx);
    let id = parent(&f, cx, "omp", None).id;
    f.state.update(cx, |state, _| {
        assert!(!state.network_joined(id));
        assert_eq!(state.subagent_capabilities(id)["can_spawn"], true);
        let task = "/cootje-mode:swarm check both packages";
        for policy in ["auto", "parallel"] {
            state.set_setting("lockin", json!({"delegation": policy, "worker": "pi"}));
            let prompt = state.lockin_prompt(id, "omp", task).unwrap();
            assert!(prompt.contains("action=capabilities"));
            assert!(prompt.contains("worker=pi"));
            assert!(!prompt.contains("Do not delegate"));
        }
        state.set_setting("lockin", json!({"delegation": "solo"}));
        let solo = state.lockin_prompt(id, "omp", task).unwrap();
        assert!(solo.contains("Solo"));
        assert!(!solo.contains("action=spawn"));
    });
}

#[gpui_kit::test]
fn lockin_keeps_settings_saved_before_the_rename_until_saved_again(cx: &mut TestAppContext) {
    let f = open(cx);
    f.state.update(cx, |state, _| {
        state.set_setting("pstack", json!({"enabled": false}));
        assert!(!state.lockin_enabled());
        state.set_setting("lockin", json!({"enabled": true}));
        assert!(state.lockin_enabled());
    });
}

#[gpui_kit::test]
fn lockin_expands_only_at_dispatch_and_keeps_the_original_for_recovery(cx: &mut TestAppContext) {
    let f = open(cx);
    let runtime = parent(&f, cx, "claude-code", Some("default"));
    let id = runtime.id;
    let text = "/cootje-mode:interrogate review the import diff";
    let message = Uuid::new_v4();
    f.state.update(cx, |state, cx| {
        let mut thread = state.thread().unwrap().clone();
        thread.queued.push(QueuedMessage {
            id: message,
            text: text.into(),
            attachments: Vec::new(),
        });
        state.save_thread(thread);
        state.set_setting("lockin", json!({"enabled":false}));
        state.send_queued_now(id, message, cx);
        assert_eq!(state.thread().unwrap().queued[0].text, text);
        assert!(!state.active_threads.contains(&id));
        state.set_setting(
            "lockin",
            json!({"delegation":"parallel","worker":"pi","reviewer":"codex"}),
        );
        state.send_queued_now(id, message, cx);
    });
    let prompt = wait(cx, "lockin submission", |_| {
        match runtime.native.try_recv() {
            Ok(ConversationCommand::Submit { text, .. }) => Some(text),
            _ => None,
        }
    });
    assert!(prompt.contains("worker=pi, reviewer=codex"));
    assert!(prompt.contains("Review without edits"));
    let (_, displayed) = crate::app::lockin::split_prompt(&prompt).unwrap();
    assert_eq!(displayed, text);
    let saved = thread(&f, cx, id);
    assert_eq!(saved.submission.unwrap()["text"], text);
    assert!(saved.queued.is_empty());
}

#[gpui_kit::test]
fn lockin_child_keeps_its_scoped_draft_without_a_second_delegation(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let draft = "/cootje-mode:formal Check acknowledgement ordering";
    let child = child_of(&spawn(
        &f,
        cx,
        &parent,
        json!({"prompt": draft, "request_id": "ordering"}),
    ));
    let queued = thread(&f, cx, child);
    assert_eq!(queued.queued[0].text, draft);
    f.state.read_with(cx, |state, _| {
        let prompt = state
            .lockin_prompt(child, "omp", &queued.queued[0].text)
            .unwrap();
        let (workflow, original) = crate::app::lockin::split_prompt(&prompt).unwrap();
        assert_eq!(original, draft);
        assert!(workflow.contains("Do not delegate"));
        assert!(!workflow.contains("action=spawn"));
    });
}

#[gpui_kit::test]
fn a_shared_spawn_creates_a_linked_child_that_is_saved_before_the_reply(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "claude-code", Some("default"));
    drain(&f);
    let result = spawn(
        &f,
        cx,
        &parent,
        json!({"prompt": "Review the parser", "request_id": "review-1"}),
    );
    let reply = result.clone().unwrap();
    assert_eq!(reply["existing"], false);
    assert_eq!(reply["status"], "starting");
    assert_eq!(reply["harness"], "claude-code");
    assert_eq!(reply["permission"], "default");
    assert_eq!(reply["model"], Value::Null);
    let child = child_of(&result);
    f.state.read_with(cx, |state, _| {
        assert!(state.conversations[&child].auto_dispatch);
    });
    let store = f.state.read_with(cx, |state, _| state.store.clone());
    let saved = smol::block_on(store.snapshot()).unwrap();
    let durable = saved.threads.iter().find(|t| t.id == child).unwrap();
    assert_eq!(
        durable
            .subagent
            .as_ref()
            .map(|link| (link.parent, link.request_id.as_str())),
        Some((parent.id, "review-1")),
        "the idempotency record is durable before the agent hears about it"
    );
    let thread = thread(&f, cx, child);
    assert_eq!(thread.queued.len(), 1);
    assert_eq!(thread.queued[0].text, "Review the parser");
    assert_eq!(thread.model, None);
    assert_eq!(thread.worktree_id, None);
    assert_eq!(thread.project_id, f.project);
    f.state.update(cx, |state, _| {
        assert_eq!(state.thread_space(child), state.thread_space(parent.id));
        assert!(state.thread_listed_in(&thread, state.active_space));
        assert!(!state.network_joined(child));
        assert!(state.network_join_reason(child).is_some());
        assert!(!state.open_threads.contains(&child), "nothing opens a tab");
        assert_eq!(state.selected_thread, Some(parent.id));
        assert!(
            state.network_attended(child),
            "its parent's open tab attends it"
        );
        let rows = state.subagent_rows(parent.id);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].thread, child);
        assert_eq!(rows[0].status, RowStatus::Starting);
        assert!(state.subagent_rows(child).is_empty());
        state.close_thread(parent.id);
        assert!(!state.network_attended(child));
    });
    assert!(joined(&drain(&f)).is_empty());
}

#[gpui_kit::test]
fn a_repeated_request_id_returns_the_same_child_without_side_effects(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let first = spawn(
        &f,
        cx,
        &parent,
        json!({"prompt": "Port it", "request_id": "port-1"}),
    );
    let child = child_of(&first);
    drain(&f);
    let threads = thread_count(&f, cx);
    let again = spawn(
        &f,
        cx,
        &parent,
        json!({"prompt": "Something else", "request_id": "port-1", "harness": "codex"}),
    )
    .unwrap();
    assert_eq!(again["child"], json!(child));
    assert_eq!(again["existing"], true);
    assert_eq!(thread_count(&f, cx), threads);
    assert_eq!(thread(&f, cx, child).queued[0].text, "Port it");
    assert_eq!(thread(&f, cx, child).harness, "omp");
    assert!(joined(&drain(&f)).is_empty());
}

#[gpui_kit::test]
fn spawns_are_refused_for_depth_capacity_setup_and_permission(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "claude-code", Some("plan"));
    let refused = |f: &Fixture, cx: &mut TestAppContext, fields: Value, expected: &str| {
        let threads = thread_count(f, cx);
        let error = spawn(f, cx, &parent, fields.clone()).unwrap_err();
        assert!(error.contains(expected), "{fields}: {error}");
        assert_eq!(thread_count(f, cx), threads, "{fields} created nothing");
    };
    refused(
        &f,
        cx,
        json!({"prompt": " ", "request_id": "a"}),
        "prompt must not be empty",
    );
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "r".repeat(129)}),
        "request_id must contain",
    );
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "a", "harness": "gpt"}),
        "Unknown harness gpt",
    );
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "a", "harness": "codex", "permission": "full-access"}),
        "allows more than the parent's Read only permissions",
    );
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "a", "harness": "omp"}),
        "OMP offers no permission mode within the parent's Read only permissions",
    );
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "a", "harness": "codex", "permission": "bogus"}),
        "Codex does not offer permission mode bogus",
    );
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "a", "title": "t".repeat(201)}),
        "title must be at most 200 characters",
    );
    f.state.update(cx, |state, _| {
        state
            .diagnostics
            .insert("codex".into(), "Unavailable: codex was not found".into());
    });
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "a", "harness": "codex"}),
        "Codex is not set up",
    );
    f.state.update(cx, |state, _| {
        state
            .diagnostics
            .insert("codex".into(), "Resolved: /fixture/codex".into());
        let session = state.conversations.get_mut(&parent.id).unwrap();
        session.models = vec![ModelChoice {
            key: ModelKey {
                provider: "anthropic".into(),
                id: "sonnet".into(),
            },
            name: "Sonnet".into(),
            input: Vec::new(),
            efforts: vec!["low".into(), "high".into()],
        }];
    });
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "a", "model": {"provider": "anthropic", "id": "guess"}}),
        "does not offer model anthropic/guess",
    );
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "a", "model": {"provider": "anthropic", "id": "sonnet"}, "effort": "max"}),
        "does not offer effort max",
    );
    let codex = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Read the code", "request_id": "codex", "harness": "codex"}),
    );
    assert_eq!(
        thread(&f, cx, codex.id).permission_mode.as_deref(),
        Some("read-only"),
        "inherit narrows to the parent"
    );
    let chosen = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Plan it", "request_id": "sonnet", "model": {"provider": "anthropic", "id": "sonnet"}, "effort": "high"}),
    );
    assert_eq!(thread(&f, cx, chosen.id).effort.as_deref(), Some("high"));

    let child = codex.id;
    let nested = call(
        &f,
        cx,
        child,
        codex.token,
        json!({"action": "spawn", "prompt": "x", "request_id": "deeper"}),
    );
    assert!(
        nested
            .unwrap_err()
            .contains("A Subagent cannot start Subagents")
    );
    let stale = call(
        &f,
        cx,
        parent.id,
        Uuid::new_v4(),
        json!({"action": "spawn", "prompt": "x", "request_id": "stale"}),
    );
    assert!(
        stale
            .unwrap_err()
            .contains("no longer belongs to this Conversation runtime")
    );

    f.state.read_with(cx, |state, _| {
        assert_eq!(
            state.subagent_start_reason(child).as_deref(),
            Some(SUBAGENT_CANNOT_START_SUBAGENTS)
        );
        assert_eq!(state.subagent_start_reason(parent.id), None);
    });
    let mut runtimes = Vec::new();
    for n in 2..MAX_RUNNING {
        runtimes.push(spawned(
            &f,
            cx,
            &parent,
            json!({"prompt": "work", "request_id": format!("cap-{n}")}),
        ));
    }
    refused(
        &f,
        cx,
        json!({"prompt": "x", "request_id": "fifth"}),
        "at most 4",
    );
    let capabilities = call(
        &f,
        cx,
        parent.id,
        parent.token,
        json!({"action": "capabilities"}),
    )
    .unwrap();
    assert_eq!(capabilities["running"], MAX_RUNNING);
    assert_eq!(capabilities["max_running"], MAX_RUNNING);
    assert_eq!(capabilities["parent"]["permission_rank"], "Read only");
    let codex_caps = capabilities["harnesses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|harness| harness["harness"] == "codex")
        .unwrap();
    assert_eq!(codex_caps["inherit"]["mode"], "read-only");
    let allowed: Vec<_> = codex_caps["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|mode| mode["allowed"] == true)
        .map(|mode| mode["mode"].as_str().unwrap())
        .collect();
    assert_eq!(allowed, ["read-only"]);
    f.state.update(cx, |state, _| state.stop_subagent(child));
    assert_eq!(
        status_of(&f, cx, parent.id, child),
        RowStatus::Queued,
        "a stopped child no longer counts as running"
    );
    spawn(
        &f,
        cx,
        &parent,
        json!({"prompt": "now it fits", "request_id": "fifth"}),
    )
    .unwrap();

    let listed = call(&f, cx, parent.id, parent.token, json!({"action": "list"})).unwrap();
    assert_eq!(
        listed["subagents"].as_array().unwrap().len(),
        MAX_RUNNING + 1
    );
    assert_eq!(listed["subagents"][0]["child"], json!(child));
    assert_eq!(listed["subagents"][0]["status"], "queued");
}

#[gpui_kit::test]
fn the_first_prompt_dispatches_after_the_runtime_is_saved_and_its_end_is_reported_once(
    cx: &mut TestAppContext,
) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let runtime = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Find the bug", "request_id": "bug-1"}),
    );
    let child = runtime.id;
    let request_id = start_turn(&f, cx, &runtime);
    let running = thread(&f, cx, child);
    assert!(running.queued.is_empty(), "the queued prompt was sent");
    assert_eq!(running.submission.as_ref().unwrap()["text"], "Find the bug");
    let turn = running.subagent.unwrap().turn.unwrap();
    assert_eq!((turn.id, turn.outcome), (request_id, None));
    assert_eq!(status_of(&f, cx, parent.id, child), RowStatus::Running);
    drain(&f);

    say(&f, cx, child, "Found it: an off-by-one in the lexer.");
    settle(&f, cx, child, request_id, TurnOutcome::Completed);
    let settled = thread(&f, cx, child);
    assert!(settled.submission.is_none());
    let turn = settled.subagent.unwrap().turn.unwrap();
    assert_eq!(turn.outcome, Some(SubagentOutcome::Completed));
    assert!(turn.settled_at.is_some());
    let mut sent = reports(drain(&f));
    assert_eq!(sent.len(), 1);
    let (from, to, report, body) = sent.pop().unwrap();
    assert_eq!((from, to), (child, parent.id));
    assert_eq!(
        report,
        SubagentReport {
            turn: request_id,
            outcome: SubagentReportOutcome::Completed,
            truncated: false,
        }
    );
    assert_eq!(body, "Found it: an off-by-one in the lexer.");
    settle(&f, cx, child, request_id, TurnOutcome::Completed);
    assert!(
        reports(drain(&f)).is_empty(),
        "a turn is reported exactly once"
    );
}

#[gpui_kit::test]
fn an_accepted_review_failure_reaches_recovery_and_the_parent_once(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "claude-code", None);
    let child = spawned(
        &f,
        cx,
        &parent,
        json!({
            "prompt":"Check inference", "request_id":"review", "harness":"codex"
        }),
    );
    let request_id = start_turn(&f, cx, &child);
    let reason = "This content was flagged for possible cybersecurity risk.";
    f.state.update(cx, |state, cx| {
        state.receive_conversation(
            child.id,
            ConversationEvent::SubmissionAccepted { request_id },
            cx,
        );
        state.receive_conversation(
            child.id,
            ConversationEvent::Failed {
                request_id: Some(request_id),
                message: reason.into(),
            },
            cx,
        );
    });
    settle(&f, cx, child.id, request_id, TurnOutcome::Failed);
    let submission = thread(&f, cx, child.id).submission.unwrap();
    assert_eq!(submission["state"], "failed");
    assert_eq!(submission["error"], reason);
    assert_eq!(submission["accepted"], true);
    assert_eq!(submission["text"], "Check inference");
    assert!(
        f.state
            .read_with(cx, |state, _| state.conversations[&child.id]
                .error
                .is_none()),
        "a provider refusal is not a model discovery failure"
    );
    let sent = reports(drain(&f));
    assert!(matches!(&sent[..], [(from, to, SubagentReport {
        turn, outcome: SubagentReportOutcome::Failed { reason: reported }, ..
    }, _)] if *from == child.id && *to == parent.id && *turn == request_id && reported == reason));
}

#[gpui_kit::test]
fn private_reports_and_followups_start_native_turns_without_space_consent(cx: &mut TestAppContext) {
    let f = open_with_network(cx, true);
    let parent = parent(&f, cx, "omp", None);
    let child = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt":"Check", "request_id":"private"}),
    );
    let turn = start_turn(&f, cx, &child);
    say(&f, cx, child.id, "Reviewed");
    settle(&f, cx, child.id, turn, TurnOutcome::Completed);
    let receive = |cx: &mut TestAppContext, runtime: &Runtime| {
        let delivery = wait(cx, "private delivery", |_| {
            match runtime.native.try_recv() {
                Ok(ConversationCommand::DeliverPeer(delivery)) => Some(delivery),
                _ => None,
            }
        });
        let attempt = delivery.attempt;
        f.state.update(cx, |state, cx| {
            assert!(state.network.snapshot.members.is_empty());
            assert!(!state.network_delivery_enabled(runtime.id));
            state.receive_conversation(
                runtime.id,
                ConversationEvent::PeerDelivery {
                    attempt,
                    outcome: harness::PeerDeliveryOutcome::Accepted,
                },
                cx,
            );
            state.receive_conversation(
                runtime.id,
                ConversationEvent::PeerTurnStarted {
                    request_id: attempt,
                },
                cx,
            );
            assert!(state.active_threads.contains(&runtime.id));
        });
        assert!(!interrupted(&runtime.native));
        delivery
    };
    let report = receive(cx, &parent);
    assert_eq!(report.messages[0].report.as_ref().unwrap().turn, turn);
    assert_eq!(report.messages[0].body, "Reviewed");
    let (reply, result) = std::sync::mpsc::channel();
    f.state.update(cx, |state, _| {
        state.network_tool(
            parent.id,
            parent.token,
            crate::network::Action::Send {
                recipient: child.id,
                body: "Continue".into(),
                priority: crate::network::Priority::Normal,
            },
            reply,
        )
    });
    wait(cx, "follow-up accepted", |_| result.try_recv().ok()).unwrap();
    let followup = receive(cx, &child);
    assert_eq!(followup.messages[0].body, "Continue");
    assert_eq!(followup.messages[0].sender, parent.id);
}

#[gpui_kit::test]
fn a_user_stop_reports_stopped_and_a_parent_stop_reports_nothing(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let user_runtime = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "One", "request_id": "one"}),
    );
    let parent_runtime = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Two", "request_id": "two"}),
    );
    let waiting_runtime = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Three", "request_id": "three"}),
    );
    let (by_user, by_parent, waiting) = (user_runtime.id, parent_runtime.id, waiting_runtime.id);

    let turn = start_turn(&f, cx, &user_runtime);
    f.state.update(cx, |state, _| {
        assert_eq!(state.stop_subagent_reason(by_user), None);
        state.stop_subagent(by_user);
    });
    assert!(interrupted(&user_runtime.native));
    drain(&f);
    settle(&f, cx, by_user, turn, TurnOutcome::Interrupted);
    let sent = reports(drain(&f));
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].2.outcome, SubagentReportOutcome::Stopped);
    let recorded = thread(&f, cx, by_user).subagent.unwrap().turn.unwrap();
    assert_eq!(recorded.outcome, Some(SubagentOutcome::Stopped));

    let turn = start_turn(&f, cx, &parent_runtime);
    let stopped = call(
        &f,
        cx,
        parent.id,
        parent.token,
        json!({"action": "stop", "child": by_parent}),
    )
    .unwrap();
    assert_eq!(stopped["status"], "stopping");
    assert!(interrupted(&parent_runtime.native));
    drain(&f);
    settle(&f, cx, by_parent, turn, TurnOutcome::Interrupted);
    assert!(
        reports(drain(&f)).is_empty(),
        "the parent asked for this stop"
    );
    let recorded = thread(&f, cx, by_parent).subagent.unwrap().turn.unwrap();
    assert_eq!(recorded.outcome, Some(SubagentOutcome::Stopped));

    let again = call(
        &f,
        cx,
        parent.id,
        parent.token,
        json!({"action": "stop", "child": by_parent}),
    );
    assert_eq!(again.unwrap_err(), SUBAGENT_NOT_RUNNING);
    let foreign = call(
        &f,
        cx,
        parent.id,
        parent.token,
        json!({"action": "stop", "child": parent.id}),
    );
    assert!(
        foreign
            .unwrap_err()
            .contains("is not one of your Subagents")
    );
    assert_eq!(
        f.state
            .read_with(cx, |state, _| state.stop_subagent_reason(parent.id)),
        Some(NOT_A_SUBAGENT.into())
    );

    let held = call(
        &f,
        cx,
        parent.id,
        parent.token,
        json!({"action": "stop", "child": waiting}),
    )
    .unwrap();
    assert_eq!(held["status"], "queued");
    let kept = thread(&f, cx, waiting);
    assert_eq!(
        kept.queued[0].text, "Three",
        "the undispatched prompt stays visible"
    );
    f.state.update(cx, |state, cx| {
        assert!(!state.conversations[&waiting].auto_dispatch);
        state.conversations.get_mut(&waiting).unwrap().state = ConversationState::Ready;
        state.receive_conversation(
            waiting,
            ConversationEvent::Ready {
                peer_delivery: true,
                session_ref: "waiting".into(),
                models: Vec::new(),
            },
            cx,
        );
    });
    wait(cx, "the stopped child's runtime to be saved", |cx| {
        f.state
            .read_with(cx, |state, _| state.conversations[&waiting].persisted)
            .then_some(())
    });
    assert!(
        waiting_runtime.native.is_empty(),
        "a stopped first prompt is never sent"
    );
    assert_eq!(status_of(&f, cx, parent.id, waiting), RowStatus::Queued);
}

fn a_parent_stop_before_the_turn_starts(
    cx: &mut TestAppContext,
    deliver: impl FnOnce(&Fixture, &mut TestAppContext, &Runtime, ThreadId) -> Uuid,
) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let runtime = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "One", "request_id": "one"}),
    );
    let child = runtime.id;
    let first = start_turn(&f, cx, &runtime);
    settle(&f, cx, child, first, TurnOutcome::Completed);
    assert_eq!(reports(drain(&f)).len(), 1);

    let attempt = deliver(&f, cx, &runtime, parent.id);
    f.state.update(cx, |state, _| {
        assert!(state.active_threads.contains(&child));
        assert_eq!(state.subagents.live_turn(child), None);
    });
    assert_eq!(status_of(&f, cx, parent.id, child), RowStatus::Running);

    let stopped = call(
        &f,
        cx,
        parent.id,
        parent.token,
        json!({"action": "stop", "child": child}),
    )
    .unwrap();
    assert!(interrupted(&runtime.native));
    drain(&f);
    f.state.update(cx, |state, cx| {
        state.receive_conversation(
            child,
            ConversationEvent::PeerDelivery {
                attempt,
                outcome: harness::PeerDeliveryOutcome::Accepted,
            },
            cx,
        );
        state.receive_conversation(
            child,
            ConversationEvent::PeerTurnStarted {
                request_id: attempt,
            },
            cx,
        );
    });
    settle(&f, cx, child, attempt, TurnOutcome::Interrupted);
    let sent = reports(drain(&f));
    assert!(
        sent.is_empty(),
        "the parent asked for this stop (reply {stopped}), yet it was sent {:?}",
        sent.iter().map(|sent| &sent.2.outcome).collect::<Vec<_>>()
    );
    assert_eq!(
        stopped["status"], "stopping",
        "the runtime was interrupted, so nothing waits in a queue"
    );
    let recorded = thread(&f, cx, child).subagent.unwrap().turn.unwrap();
    assert_eq!(
        (recorded.id, recorded.outcome),
        (attempt, Some(SubagentOutcome::Stopped))
    );
}

#[gpui_kit::test]
fn a_parent_stop_of_a_peer_turn_that_has_not_started_yet_is_stopping_and_reports_nothing(
    cx: &mut TestAppContext,
) {
    a_parent_stop_before_the_turn_starts(cx, |f, cx, runtime, parent| {
        let child = runtime.id;
        let space = f
            .state
            .read_with(cx, |state, _| state.thread_space(child).unwrap());
        let message: NetworkMessage = serde_json::from_value(json!({
            "id": Uuid::new_v4(),
            "space": space,
            "sender": parent,
            "sender_name": "Parent on omp",
            "group": parent,
            "body": "Also check the tests",
            "broadcast": false,
            "created_at": "2026-12-04T10:00:00Z",
            "deliveries": [],
            "priority": "normal",
        }))
        .unwrap();
        let attempt = Uuid::new_v4();
        f.state.update(cx, |state, _| {
            assert!(!state.network_joined(child));
            let generation = state.conversations[&child].generation;
            state.dispatch_network_claim(
                child,
                generation,
                Ok(Some(DeliveryBatch {
                    attempt,
                    recipient: child,
                    messages: vec![message],
                })),
            );
        });
        wait(
            cx,
            "the peer delivery to reach the runtime",
            |_| match runtime.native.try_recv() {
                Ok(ConversationCommand::DeliverPeer(delivery)) => {
                    (delivery.attempt == attempt).then_some(())
                }
                Ok(_) | Err(_) => None,
            },
        );
        attempt
    });
}

#[gpui_kit::test]
fn a_parent_stop_of_an_artifact_turn_that_has_not_started_yet_is_stopping_and_reports_nothing(
    cx: &mut TestAppContext,
) {
    a_parent_stop_before_the_turn_starts(cx, |f, cx, runtime, _| {
        let answer = crate::browser::ChannelEvent::parse(
            r#"__DROSTJE_CHANNEL__{"v":1,"id":"e1","type":"answer","data":{"scope":"crate"}}"#,
        )
        .unwrap()
        .unwrap();
        f.state.update(cx, |state, _| {
            state.artifact_events(runtime.id, Uuid::new_v4(), "Scope".into(), vec![answer]);
        });
        match runtime.native.try_recv() {
            Ok(ConversationCommand::DeliverPeer(delivery)) => delivery.attempt,
            other => panic!("expected an artifact delivery, got {other:?}"),
        }
    });
}

#[gpui_kit::test]
fn stopping_a_parent_stops_its_subagents_and_archiving_waits_for_them(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let working_runtime = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "One", "request_id": "one"}),
    );
    let starting = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Two", "request_id": "two"}),
    )
    .id;
    let working = working_runtime.id;
    let turn = start_turn(&f, cx, &working_runtime);
    f.state.update(cx, |state, _| {
        state.active_threads.insert(parent.id);
        assert_eq!(state.running_subagents(parent.id), vec![working, starting]);
        state.active_threads.remove(&parent.id);
        assert_eq!(
            state.archive_thread_reason_for(parent.id),
            Some(STOP_RUNNING_SUBAGENTS_FIRST.into())
        );
        assert!(state.archive_thread(parent.id).is_err());
        state.active_threads.insert(parent.id);
        state.interrupt(parent.id);
        assert!(!state.conversations[&starting].auto_dispatch);
    });
    assert!(interrupted(&parent.native));
    assert!(interrupted(&working_runtime.native));
    drain(&f);
    settle(&f, cx, working, turn, TurnOutcome::Interrupted);
    let sent = reports(drain(&f));
    assert_eq!(
        sent.len(),
        1,
        "the user stopped the parent, so the child reports"
    );
    assert_eq!(sent[0].2.outcome, SubagentReportOutcome::Stopped);
    f.state.update(cx, |state, _| {
        state.active_threads.remove(&parent.id);
        assert!(state.running_subagents(parent.id).is_empty());
        assert_eq!(state.archive_thread_reason_for(parent.id), None);
        assert_eq!(state.open_parent_reason(working), None);
        state.archive_thread(parent.id).unwrap();
        assert_eq!(
            state.open_parent_reason(working),
            Some(PARENT_ARCHIVED.into())
        );
        assert!(
            !state
                .snapshot
                .threads
                .iter()
                .find(|t| t.id == working)
                .unwrap()
                .archived,
            "archiving does not cascade"
        );
    });
}

#[gpui_kit::test]
fn a_runtime_that_stops_mid_turn_reports_unknown(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let runtime = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "One", "request_id": "one"}),
    );
    let child = runtime.id;
    let turn = start_turn(&f, cx, &runtime);
    drain(&f);
    f.state.update(cx, |state, cx| {
        state.receive_conversation(
            child,
            ConversationEvent::StateChanged(ConversationState::Disconnected),
            cx,
        )
    });
    let sent = reports(drain(&f));
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].2,
        SubagentReport {
            turn,
            outcome: SubagentReportOutcome::Unknown {
                reason: "Runtime stopped before the turn reported an end".into()
            },
            truncated: false,
        }
    );
    assert_eq!(sent[0].3, network_subagents::EMPTY_REPORT_BODY);
    settle(&f, cx, child, turn, TurnOutcome::Failed);
    assert!(reports(drain(&f)).is_empty());
    let recorded = thread(&f, cx, child).subagent.unwrap().turn.unwrap();
    assert_eq!(recorded.outcome, Some(SubagentOutcome::Unknown));
}

#[gpui_kit::test]
fn a_reopened_app_dispatches_and_reports_nothing_left_from_before(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let runtime = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "One", "request_id": "one"}),
    );
    let started = runtime.id;
    let queued = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Two", "request_id": "two"}),
    )
    .id;
    let turn = start_turn(&f, cx, &runtime);
    let store = f.state.read_with(cx, |state, _| state.store.clone());
    wait(cx, "the started turn to be saved", |_| {
        let saved = smol::block_on(store.snapshot()).unwrap();
        saved
            .threads
            .iter()
            .find(|t| t.id == started)
            .and_then(|t| t.subagent.as_ref()?.turn.as_ref())
            .map(|_| ())
    });

    let reopened = open_store(cx, &f.directory, store);
    let work = reopened.update(cx, |state, _| state.network.capture_requests());
    let natives = reopened.update(cx, |state, cx| {
        [started, queued].map(|child| {
            let (_, native) = attach(state, child);
            state.conversations.get_mut(&child).unwrap().persisted = false;
            state.receive_conversation(
                child,
                ConversationEvent::Ready {
                    peer_delivery: true,
                    session_ref: format!("reopened-{child}"),
                    models: Vec::new(),
                },
                cx,
            );
            native
        })
    });
    wait(cx, "the reopened runtimes to be saved", |cx| {
        reopened
            .read_with(cx, |state, _| {
                state.conversations[&started].persisted && state.conversations[&queued].persisted
            })
            .then_some(())
    });
    assert!(
        natives.iter().all(|native| native.is_empty()),
        "nothing auto-submits after a restart"
    );
    reopened.update(cx, |state, cx| {
        let status = |child| {
            state
                .subagent_rows(parent.id)
                .into_iter()
                .find(|row| row.thread == child)
                .unwrap()
                .status
        };
        assert_eq!(
            status(started),
            RowStatus::Unknown,
            "an unreported turn stays Unknown"
        );
        assert_eq!(status(queued), RowStatus::Queued);
        assert_eq!(
            state
                .snapshot
                .threads
                .iter()
                .find(|t| t.id == queued)
                .unwrap()
                .queued[0]
                .text,
            "Two"
        );
        state.receive_conversation(
            started,
            ConversationEvent::StateChanged(ConversationState::Disconnected),
            cx,
        );
        state.receive_conversation(
            started,
            ConversationEvent::TurnSettled {
                request_id: turn,
                outcome: TurnOutcome::Completed,
            },
            cx,
        );
    });
    let requests: Vec<_> = std::iter::from_fn(|| work.try_recv().ok()).collect();
    assert!(
        reports(requests).is_empty(),
        "no report without a turn seen in this run"
    );
}

#[gpui_kit::test]
fn worktree_spawns_wait_for_their_own_checkout_one_at_a_time_per_project(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let spawn_in_worktree = |request_id: &str| json!({"action": "spawn", "prompt": "Isolated", "request_id": request_id, "isolation": "worktree"});
    let first = begin(&f, cx, parent.id, parent.token, spawn_in_worktree("tree-1"));
    let second = begin(&f, cx, parent.id, parent.token, spawn_in_worktree("tree-2"));
    let retry = begin(&f, cx, parent.id, parent.token, spawn_in_worktree("tree-1"));
    f.state.read_with(cx, |state, _| {
        let queue = &state.subagents.worktree_spawns[&f.project];
        assert_eq!(queue.len(), 2, "the second waits for the first checkout");
        assert_eq!(
            queue[0].waiters.len(),
            2,
            "a retry waits for the same child"
        );
        assert!(
            state.subagent_rows(parent.id).is_empty(),
            "no Thread before its worktree"
        );
    });
    let capabilities = call(
        &f,
        cx,
        parent.id,
        parent.token,
        json!({"action": "capabilities"}),
    )
    .unwrap();
    assert_eq!(
        capabilities["running"], 2,
        "pending checkouts count toward the cap"
    );
    let replies = [first, second, retry]
        .map(|response| wait(cx, "a worktree spawn reply", |_| response.try_recv().ok()).unwrap());
    assert_eq!(replies[0]["child"], replies[2]["child"]);
    assert_ne!(replies[0]["child"], replies[1]["child"]);
    f.state.read_with(cx, |state, _| {
        assert!(state.subagents.worktree_spawns.is_empty());
        let mut branches = Vec::new();
        for reply in &replies[..2] {
            let child: ThreadId = serde_json::from_value(reply["child"].clone()).unwrap();
            let thread = state
                .snapshot
                .threads
                .iter()
                .find(|t| t.id == child)
                .unwrap();
            let worktree = state.thread_worktree(thread).unwrap();
            assert_eq!(worktree.created_by, child);
            assert_eq!(worktree.base, "main", "it starts from the parent's branch");
            assert!(worktree.path.join("notes.txt").exists());
            assert_eq!(reply["worktree"], json!(worktree.branch));
            branches.push(worktree.branch.clone());
        }
        assert_ne!(branches[0], branches[1]);
        let rows = state.subagent_rows(parent.id);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.worktree.is_some()));
    });

    f.state.update(cx, |state, _| {
        let repository = state
            .repositories
            .get_mut(&f.project)
            .unwrap()
            .as_mut()
            .unwrap();
        repository.branch = None;
    });
    let detached = call(
        &f,
        cx,
        parent.id,
        parent.token,
        spawn_in_worktree("detached"),
    );
    assert!(detached.unwrap_err().contains("detached HEAD"));
    f.state.update(cx, |state, _| {
        let repository = state
            .repositories
            .get_mut(&f.project)
            .unwrap()
            .as_mut()
            .unwrap();
        repository.branch = Some("no-such-branch".into());
    });
    let threads = thread_count(&f, cx);
    let failed = call(&f, cx, parent.id, parent.token, spawn_in_worktree("broken"));
    assert!(
        failed
            .unwrap_err()
            .contains("worktree could not be created")
    );
    assert_eq!(
        thread_count(&f, cx),
        threads,
        "a failed checkout creates no Thread"
    );
    let retried = call(&f, cx, parent.id, parent.token, spawn_in_worktree("broken"));
    assert!(
        retried.is_err(),
        "the failed request id holds no child to return"
    );
}

#[gpui_kit::test]
fn a_subagent_whose_runtime_cannot_start_reports_failed_once(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    drain(&f);
    let response = begin_with(
        &f,
        cx,
        parent.id,
        parent.token,
        json!({"action": "spawn", "prompt": "Never sent", "request_id": "broken"}),
        false,
    );
    let child = child_of(&wait(cx, "the spawn reply", |_| response.try_recv().ok()));
    let mut sent = wait(cx, "the failed start to be reported", |_| {
        let sent = reports(drain(&f));
        (!sent.is_empty()).then_some(sent)
    });
    assert_eq!(sent.len(), 1);
    let (from, to, report, body) = sent.pop().unwrap();
    assert_eq!((from, to), (child, parent.id));
    let SubagentReportOutcome::Failed { reason } = &report.outcome else {
        panic!(
            "a child that cannot start is failed, got {:?}",
            report.outcome
        );
    };
    assert!(
        reason.starts_with("The Subagent's runtime could not start: "),
        "{reason}"
    );
    assert!(
        reason.contains("executable is missing or not executable"),
        "{reason}"
    );
    assert!(!report.truncated);
    assert_eq!(body, network_subagents::EMPTY_REPORT_BODY);
    let recorded = thread(&f, cx, child).subagent.unwrap().turn.unwrap();
    assert_eq!(recorded.id, report.turn);
    assert_eq!(recorded.outcome, Some(SubagentOutcome::Failed));
    assert!(recorded.settled_at.is_some());
    assert_eq!(status_of(&f, cx, parent.id, child), RowStatus::Failed);
    assert_eq!(
        thread(&f, cx, child).queued[0].text,
        "Never sent",
        "the prompt stays queued and is never resent"
    );
    f.state.update(cx, |state, cx| {
        assert!(!state.conversations[&child].auto_dispatch);
        state.receive_conversation(
            child,
            ConversationEvent::StateChanged(ConversationState::Failed),
            cx,
        );
        assert!(state.stop_subagent_reason(child).is_some());
    });
    std::thread::sleep(Duration::from_millis(50));
    cx.run_until_parked();
    assert!(reports(drain(&f)).is_empty(), "exactly one report");

    let starting = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Two", "request_id": "two"}),
    );
    drain(&f);
    f.state.update(cx, |state, cx| {
        state.receive_conversation(
            starting.id,
            ConversationEvent::StateChanged(ConversationState::Disconnected),
            cx,
        )
    });
    let sent = reports(drain(&f));
    assert_eq!(
        sent.len(),
        1,
        "a runtime that dies before its first prompt fails too"
    );
    assert!(matches!(
        &sent[0].2.outcome,
        SubagentReportOutcome::Failed { reason } if reason.starts_with("The Subagent's runtime could not start")
    ));
    assert_eq!(status_of(&f, cx, parent.id, starting.id), RowStatus::Failed);

    let store = f.state.read_with(cx, |state, _| state.store.clone());
    wait(cx, "the failed start to be saved", |_| {
        let saved = smol::block_on(store.snapshot()).unwrap();
        saved
            .threads
            .iter()
            .find(|t| t.id == starting.id)
            .and_then(|t| t.subagent.as_ref()?.turn.as_ref()?.outcome)
            .map(|_| ())
    });
    let reopened = open_store(cx, &f.directory, store);
    let work = reopened.update(cx, |state, _| {
        let work = state.network.capture_requests();
        state.ensure_conversation(child);
        work
    });
    wait(cx, "the reopened runtime to fail to open", |cx| {
        reopened
            .read_with(cx, |state, _| {
                state.conversations[&child].state == ConversationState::Failed
            })
            .then_some(())
    });
    std::thread::sleep(Duration::from_millis(50));
    cx.run_until_parked();
    let requests: Vec<_> = std::iter::from_fn(|| work.try_recv().ok()).collect();
    assert!(
        reports(requests).is_empty(),
        "nothing is reported after a restart"
    );
}

fn hold_worktree_creation(f: &Fixture, cx: &mut TestAppContext) -> smol::lock::MutexGuardArc<()> {
    let gate = f.state.update(cx, |state, _| {
        state.worktree_gates.entry(f.project).or_default().clone()
    });
    gate.lock_arc_blocking()
}

fn set_permission(f: &Fixture, cx: &mut TestAppContext, id: ThreadId, mode: Option<&str>) {
    f.state.update(cx, |state, _| {
        let mut thread = state
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == id)
            .cloned()
            .unwrap();
        thread.permission_mode = mode.map(str::to_owned);
        state.save_thread(thread);
    });
}

#[gpui_kit::test]
fn a_worktree_spawn_takes_the_parent_permission_it_has_when_its_checkout_is_ready(
    cx: &mut TestAppContext,
) {
    let f = open(cx);
    let parent = parent(&f, cx, "claude-code", Some("acceptEdits"));
    let spawn_in_worktree = |request_id: &str, permission: &str| {
        json!({"action": "spawn", "prompt": "Isolated", "request_id": request_id,
            "isolation": "worktree", "permission": permission})
    };
    let creating = hold_worktree_creation(&f, cx);
    let explicit = begin(
        &f,
        cx,
        parent.id,
        parent.token,
        spawn_in_worktree("explicit", "acceptEdits"),
    );
    let inherited = begin(
        &f,
        cx,
        parent.id,
        parent.token,
        spawn_in_worktree("inherited", "inherit"),
    );
    set_permission(&f, cx, parent.id, Some("plan"));
    let threads = thread_count(&f, cx);
    drop(creating);

    let explicit = wait(cx, "the explicit spawn reply", |_| explicit.try_recv().ok());
    assert!(
        explicit
            .as_ref()
            .unwrap_err()
            .contains("allows more than the parent's Read only permissions"),
        "{explicit:?}"
    );
    let inherited = wait(cx, "the inherited spawn reply", |_| {
        inherited.try_recv().ok()
    });
    assert_eq!(inherited.as_ref().unwrap()["permission"], json!("plan"));
    let child = thread(&f, cx, child_of(&inherited));
    assert_eq!(child.permission_mode.as_deref(), Some("plan"));
    assert_eq!(
        thread_count(&f, cx),
        threads + 1,
        "only the spawn still within the parent's permission became a Thread"
    );
}

#[gpui_kit::test]
fn interrupting_a_parent_cancels_the_worktree_spawns_still_waiting_for_a_checkout(
    cx: &mut TestAppContext,
) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let spawn_in_worktree = |request_id: &str| json!({"action": "spawn", "prompt": "Isolated", "request_id": request_id, "isolation": "worktree"});
    let creating = hold_worktree_creation(&f, cx);
    let first = begin(&f, cx, parent.id, parent.token, spawn_in_worktree("one"));
    let second = begin(&f, cx, parent.id, parent.token, spawn_in_worktree("two"));
    let threads = thread_count(&f, cx);
    f.state.update(cx, |state, _| {
        state.active_threads.insert(parent.id);
        state.interrupt(parent.id);
        state.active_threads.remove(&parent.id);
        assert!(
            state.subagents.pending(parent.id).next().is_none(),
            "nothing waits for a checkout after the parent was interrupted"
        );
    });
    for response in [first, second] {
        let reply = wait(cx, "a cancelled spawn reply", |_| response.try_recv().ok());
        assert!(
            reply
                .as_ref()
                .unwrap_err()
                .contains("parent was interrupted"),
            "{reply:?}"
        );
    }
    drop(creating);
    let after = begin(&f, cx, parent.id, parent.token, spawn_in_worktree("after"));
    let after = wait(cx, "a later spawn reply", |_| after.try_recv().ok());
    assert!(after.is_ok(), "the project's queue still moves: {after:?}");
    assert_eq!(thread_count(&f, cx), threads + 1);
    let worktrees = f.state.read_with(cx, |state, _| {
        state
            .snapshot
            .worktrees
            .iter()
            .filter(|worktree| worktree.is_live())
            .count()
    });
    assert_eq!(
        worktrees, 1,
        "a checkout made for a cancelled spawn is discarded"
    );
}

#[gpui_kit::test]
fn a_spawn_whose_child_cannot_join_a_space_leaves_nothing_a_retry_could_find(
    cx: &mut TestAppContext,
) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let threads = thread_count(&f, cx);
    let writer = f.state.update(cx, |state, _| {
        let (closed, _) = async_channel::bounded(1);
        std::mem::replace(&mut state.writes, closed)
    });
    let refused = spawn(
        &f,
        cx,
        &parent,
        json!({"prompt": "Retry me", "request_id": "retry"}),
    );
    let error = refused.unwrap_err();
    assert!(error.to_lowercase().contains("storage"), "{error}");
    assert_eq!(thread_count(&f, cx), threads, "no half-created child");
    f.state.update(cx, |state, _| {
        state.writes = writer;
        state.storage_error = None;
    });
    let retried = spawn(
        &f,
        cx,
        &parent,
        json!({"prompt": "Retry me", "request_id": "retry"}),
    )
    .unwrap();
    assert_eq!(retried["existing"], json!(false));
    assert_eq!(retried["status"], json!("starting"));
}

#[gpui_kit::test]
fn a_parent_moved_to_another_space_takes_its_subagents_along(cx: &mut TestAppContext) {
    let f = open(cx);
    let parent = parent(&f, cx, "omp", None);
    let child = spawned(
        &f,
        cx,
        &parent,
        json!({"prompt": "Come along", "request_id": "along"}),
    )
    .id;
    f.state.update(cx, |state, _| {
        let elsewhere = state.create_space("Elsewhere").unwrap();
        let alone = state.move_thread_to_space(child, elsewhere).unwrap_err();
        assert!(
            alone.to_string().contains("moves with its parent"),
            "{alone:#}"
        );
        assert_ne!(state.thread_space(child), Some(elsewhere));

        state.move_thread_to_space(parent.id, elsewhere).unwrap();
        assert_eq!(state.thread_space(parent.id), Some(elsewhere));
        assert_eq!(state.thread_space(child), Some(elsewhere));
        assert_eq!(
            state.open_parent_reason(child),
            Some(PARENT_IN_ANOTHER_SPACE.into()),
            "seen from the Space they left"
        );

        state.switch_space(elsewhere).unwrap();
        assert_eq!(state.open_parent_reason(child), None);
    });
}
