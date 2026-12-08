use super::*;
use std::prelude::rust_2024::test;

fn parent() -> Thread {
    Thread {
        id: Uuid::from_u128(1),
        project_id: Uuid::from_u128(2),
        kind: ThreadKind::Conversation,
        factory: None,
        title: "Parent".into(),
        harness: "claude-code".into(),
        session_ref: Some("parent-session".into()),
        model: Some(ModelKey {
            provider: "anthropic".into(),
            id: "opus".into(),
        }),
        effort: Some("high".into()),
        permission_mode: Some("default".into()),
        worktree_id: Some(Uuid::from_u128(3)),
        remote: None,
        execution_started: true,
        pull_request: None,
        issues: Vec::new(),
        subagent: None,
        draft: "parent draft".into(),
        attachments: Vec::new(),
        submission: None,
        queued: Vec::new(),
        archived: false,
        created_at: "2026-12-01T00:00:00Z".into(),
        updated_at: "2026-12-01T00:00:00Z".into(),
    }
}

fn plan() -> ChildPlan {
    ChildPlan {
        child: Uuid::from_u128(10),
        request_id: "review-1".into(),
        title: None,
        harness: "codex".into(),
        model: None,
        effort: None,
        requested: RequestedPermission::Mode("ask".into()),
        permission: Some("ask".into()),
        prompt: "Review the parser".into(),
    }
}

fn child() -> Thread {
    build_subagent(&parent(), &plan(), Some(Uuid::from_u128(3)), "now".into())
}

fn turn(outcome: Option<SubagentOutcome>) -> SubagentTurn {
    SubagentTurn {
        id: Uuid::from_u128(20),
        started_at: "2026-12-04T10:00:00Z".into(),
        settled_at: outcome.map(|_| "2026-12-04T10:05:00Z".into()),
        outcome,
    }
}

fn message(id: &str, role: &str, content: Vec<ContentBlock>) -> Arc<Message> {
    Arc::new(Message {
        id: id.into(),
        role: role.into(),
        content,
        raw: None,
        tool_call_id: None,
        error: false,
        exit_code: None,
    })
}

#[test]
fn a_subagent_starts_from_its_plan_with_the_prompt_queued_and_a_null_model() {
    let child = child();
    assert_eq!(child.id, Uuid::from_u128(10));
    assert_eq!(child.project_id, parent().project_id);
    assert_eq!(
        child.subagent,
        Some(SubagentLink {
            parent: parent().id,
            request_id: "review-1".into(),
            turn: None,
        })
    );
    assert_eq!(child.queued.len(), 1);
    assert_eq!(child.queued[0].text, "Review the parser");
    assert!(child.queued[0].attachments.is_empty());
    assert_eq!(child.harness, "codex");
    assert_eq!(
        child.model, None,
        "an omitted model stays the harness default"
    );
    assert_eq!(child.effort, None);
    assert_eq!(child.permission_mode.as_deref(), Some("ask"));
    assert_eq!(child.worktree_id, Some(Uuid::from_u128(3)));
    assert_eq!(child.title, crate::titles::DEFAULT_CONVERSATION_TITLE);
    assert!(child.session_ref.is_none() && child.draft.is_empty());
    assert!(child.submission.is_none() && !child.execution_started);
    let mut titled = plan();
    titled.title = Some("Review".into());
    assert_eq!(
        build_subagent(&parent(), &titled, None, "now".into()).title,
        "Review"
    );
}

#[test]
fn row_status_follows_activity_dispatch_and_the_recorded_outcome() {
    let mut thread = child();
    assert_eq!(row(&thread, None, false, None).status, RowStatus::Queued);
    let mut session = ConversationSession::new(None);
    session.auto_dispatch = true;
    assert_eq!(
        row(&thread, Some(&session), false, None).status,
        RowStatus::Starting
    );
    assert_eq!(
        row(&thread, Some(&session), true, None).status,
        RowStatus::Running
    );
    session.state = ConversationState::Failed;
    assert_eq!(
        row(&thread, Some(&session), false, None).status,
        RowStatus::Queued,
        "a runtime that failed to open dispatches nothing"
    );
    let mut preparing = ConversationSession::new(None);
    preparing.preparing = true;
    assert_eq!(
        row(&thread, Some(&preparing), false, None).status,
        RowStatus::Running
    );
    thread.queued.clear();
    for (outcome, status) in [
        (SubagentOutcome::Completed, RowStatus::Completed),
        (SubagentOutcome::Stopped, RowStatus::Stopped),
        (SubagentOutcome::Failed, RowStatus::Failed),
        (SubagentOutcome::Unknown, RowStatus::Unknown),
    ] {
        thread.subagent.as_mut().unwrap().turn = Some(turn(Some(outcome)));
        let row = row(&thread, None, false, None);
        assert_eq!(row.status, status);
        assert!(!row.status.running());
        assert_eq!(row.started_at.as_deref(), Some("2026-12-04T10:00:00Z"));
        assert_eq!(row.settled_at.as_deref(), Some("2026-12-04T10:05:00Z"));
    }
    assert!(RowStatus::Starting.running() && RowStatus::Running.running());
}

#[test]
fn a_turn_left_open_by_a_restart_reads_as_unknown() {
    let mut thread = child();
    thread.subagent.as_mut().unwrap().turn = Some(turn(None));
    thread.submission = Some(json!({"state": "accepted"}));
    let reopened = ConversationSession::new(None);
    let restored = row(&thread, Some(&reopened), false, None);
    assert_eq!(restored.status, RowStatus::Unknown);
    assert_eq!(restored.settled_at, None);
    assert_eq!(row(&thread, None, false, None).status, RowStatus::Unknown);
}

#[test]
fn row_tokens_come_from_the_session_and_are_absent_without_one() {
    let mut thread = child();
    assert_eq!(row(&thread, None, false, None).tokens, None);
    let mut session = ConversationSession::new(None);
    assert_eq!(
        row(&thread, Some(&session), false, None).tokens,
        Some(SpendStatus::NoneYet)
    );
    let tokens = harness::TokenSpend {
        input: 120,
        output: 30,
        ..Default::default()
    };
    session.spend = Some(harness::ConversationSpend {
        tokens,
        coverage: harness::SpendCoverage::Complete,
    });
    assert_eq!(
        row(&thread, Some(&session), false, None).tokens,
        Some(SpendStatus::Complete(tokens))
    );
    thread.harness = "opencode".into();
    assert_eq!(
        row(&thread, Some(&session), false, None).tokens,
        Some(SpendStatus::Unavailable),
        "a harness that never reports spend shows no number"
    );
}

#[test]
fn a_row_names_the_worktree_it_was_given() {
    let thread = child();
    let worktree = Worktree {
        id: Uuid::from_u128(3),
        project_id: thread.project_id,
        path: "/fixture/worktree".into(),
        codename: "quiet-forest".into(),
        branch: "drostje/quiet-forest".into(),
        base: "main".into(),
        named: false,
        created_by: thread.id,
        created_at: "now".into(),
        removed_at: None,
        adopted: false,
    };
    assert_eq!(
        row(&thread, None, false, Some(&worktree))
            .worktree
            .as_deref(),
        Some("drostje/quiet-forest")
    );
    assert_eq!(row(&thread, None, false, None).worktree, None);
    assert_eq!(row(&thread, None, false, None).request_id, "review-1");
}

#[test]
fn every_turn_outcome_maps_to_its_own_subagent_outcome_and_report() {
    assert_eq!(
        turn_outcome(&TurnOutcome::Completed, Some("ignored")),
        (SubagentOutcome::Completed, SubagentReportOutcome::Completed)
    );
    assert_eq!(
        turn_outcome(&TurnOutcome::Interrupted, None),
        (SubagentOutcome::Stopped, SubagentReportOutcome::Stopped)
    );
    assert_eq!(
        turn_outcome(&TurnOutcome::Failed, Some("Exit 1")),
        (
            SubagentOutcome::Failed,
            SubagentReportOutcome::Failed {
                reason: "Exit 1".into()
            }
        )
    );
    assert!(matches!(
        turn_outcome(&TurnOutcome::Failed, None),
        (SubagentOutcome::Failed, SubagentReportOutcome::Failed { reason }) if !reason.is_empty()
    ));
    assert!(matches!(
        turn_outcome(&TurnOutcome::Unknown, Some("ignored")),
        (SubagentOutcome::Unknown, SubagentReportOutcome::Unknown { reason }) if !reason.is_empty()
    ));
    assert_eq!(
        runtime_stopped(),
        (
            SubagentOutcome::Unknown,
            SubagentReportOutcome::Unknown {
                reason: "Runtime stopped before the turn reported an end".into()
            }
        )
    );
}

#[test]
fn a_failed_start_is_a_settled_failed_turn_with_a_bounded_reason() {
    let (turn, record) = failed_start();
    assert_eq!(record.id, turn);
    assert_eq!(record.outcome, Some(SubagentOutcome::Failed));
    assert_eq!(
        record.settled_at.as_deref(),
        Some(record.started_at.as_str())
    );
    let mut thread = child();
    thread.subagent.as_mut().unwrap().turn = Some(record);
    assert_eq!(
        row(&thread, None, false, None).status,
        RowStatus::Failed,
        "the queued prompt does not hide the failure"
    );
    assert_eq!(
        start_failure_reason(" omp was not found \n"),
        "The Subagent's runtime could not start: omp was not found"
    );
    let long = start_failure_reason(&"é".repeat(10_000));
    assert!(
        long.len() < 8192,
        "the reason fits the network's context bound"
    );
}

#[test]
fn a_live_turn_reports_once_and_a_parent_stop_reports_nothing() {
    let mut ledger = Subagents::default();
    let child = Uuid::from_u128(10);
    let (first, second, third) = (
        Uuid::from_u128(21),
        Uuid::from_u128(22),
        Uuid::from_u128(23),
    );
    assert_eq!(ledger.settle(child, first), Settlement::NotLive);
    ledger.turn_started(child, first);
    assert_eq!(ledger.settle(child, second), Settlement::NotLive);
    assert_eq!(ledger.settle(child, first), Settlement::Report);
    assert_eq!(
        ledger.settle(child, first),
        Settlement::NotLive,
        "exactly once"
    );
    ledger.parent_stop(child, []);
    ledger.turn_started(child, second);
    assert_eq!(
        ledger.settle(child, second),
        Settlement::Report,
        "a stop while nothing ran or started marks no later turn"
    );
    ledger.turn_started(child, second);
    ledger.parent_stop(child, []);
    assert_eq!(ledger.settle(child, second), Settlement::ParentStopped);
    ledger.turn_started(child, third);
    assert_eq!(ledger.settle(child, third), Settlement::Report);
    assert_eq!(
        Subagents::default().settle(child, third),
        Settlement::NotLive,
        "a reopened app never reports a turn it did not see start"
    );
}

#[test]
fn a_parent_stop_marks_the_turn_that_had_not_started_yet_and_no_other() {
    let mut ledger = Subagents::default();
    let child = Uuid::from_u128(10);
    let (starting, abandoned, later) = (
        Uuid::from_u128(31),
        Uuid::from_u128(32),
        Uuid::from_u128(33),
    );
    ledger.parent_stop(child, [starting]);
    ledger.turn_started(child, starting);
    assert_eq!(ledger.settle(child, starting), Settlement::ParentStopped);
    ledger.parent_stop(child, [abandoned]);
    ledger.turn_started(child, later);
    ledger.turn_started(child, abandoned);
    assert_eq!(
        ledger.settle(child, abandoned),
        Settlement::Report,
        "a turn started in between forgets the stopped attempt"
    );
    ledger.parent_stop(child, [abandoned]);
    ledger.turn_started(child, later);
    assert_eq!(
        ledger.settle(child, later),
        Settlement::Report,
        "an attempt that never became a turn stops nothing else"
    );
}

#[test]
fn only_the_open_matching_turn_records_its_outcome() {
    let mut thread = child();
    let started = Uuid::from_u128(20);
    assert!(!record_settled_turn(
        &mut thread,
        started,
        SubagentOutcome::Completed
    ));
    thread.subagent.as_mut().unwrap().turn = Some(turn(None));
    assert!(!record_settled_turn(
        &mut thread,
        Uuid::from_u128(99),
        SubagentOutcome::Completed
    ));
    assert!(record_settled_turn(
        &mut thread,
        started,
        SubagentOutcome::Stopped
    ));
    let recorded = thread.subagent.as_ref().unwrap().turn.clone().unwrap();
    assert_eq!(recorded.outcome, Some(SubagentOutcome::Stopped));
    assert!(recorded.settled_at.is_some());
    assert!(
        !record_settled_turn(&mut thread, started, SubagentOutcome::Unknown),
        "a settled turn keeps its first outcome"
    );
    assert!(!record_settled_turn(
        &mut parent(),
        started,
        SubagentOutcome::Completed
    ));
}

#[test]
fn the_report_body_is_the_last_assistant_text_of_the_current_turn() {
    let text = |value: &str| ContentBlock::Text(value.into());
    let call = ContentBlock::ToolCall {
        id: "call".into(),
        name: "bash".into(),
        intent: None,
        input: Value::Null,
    };
    let messages = vec![
        message("a0", "assistant", vec![text("Earlier turn")]),
        message("u1", "user", vec![text("Review the parser")]),
        message("a1", "assistant", vec![text("Looking."), call.clone()]),
        message(
            "a2",
            "assistant",
            vec![text("Found two bugs."), text(" "), text("Both fixed.")],
        ),
        message("a3", "assistant", vec![call.clone()]),
        message("t1", "toolResult", vec![text("ok")]),
    ];
    assert_eq!(
        last_assistant_text(&messages),
        "Found two bugs.\n\nBoth fixed."
    );
    let silent = vec![
        message("a0", "assistant", vec![text("Earlier turn")]),
        message("p1", "peer", vec![text("peer message")]),
        message("a1", "assistant", vec![call]),
    ];
    assert_eq!(
        last_assistant_text(&silent),
        "",
        "a turn without text never borrows the previous turn's answer"
    );
}
