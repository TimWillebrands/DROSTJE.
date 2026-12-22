use super::{
    DEFAULT_EFFORT, DEFAULT_MODEL, EMPTY_CAN_START, Follow, MISSING, Section, SubagentList,
    effort_label, elapsed_label, empty_hint, model_label, status_label, title, token_label,
};
use crate::{
    app::{RowStatus, SpendStatus, SubagentRow},
    harness::TokenSpend,
    model::{ModelKey, ThreadId},
    ui::workspace::projects::unix_seconds,
};

const STARTED: &str = "2026-12-04T10:00:00Z";

fn row(n: u128, status: RowStatus) -> SubagentRow {
    SubagentRow {
        thread: ThreadId::from_u128(n),
        request_id: format!("request-{n}"),
        title: format!("Subagent {n}"),
        status,
        harness: "claude-code".into(),
        model: None,
        effort: None,
        permission: None,
        worktree: None,
        tokens: None,
        started_at: None,
        settled_at: None,
    }
}

fn settled(n: u128, status: RowStatus, at: &str) -> SubagentRow {
    SubagentRow {
        started_at: Some(STARTED.into()),
        settled_at: Some(at.into()),
        ..row(n, status)
    }
}

fn spend(total: u64) -> TokenSpend {
    TokenSpend {
        input: total,
        ..TokenSpend::default()
    }
}

fn ids(rows: &[SubagentRow]) -> Vec<u128> {
    rows.iter().map(|row| row.thread.as_u128()).collect()
}

#[test]
fn rows_split_into_running_and_earlier_with_the_latest_settled_first() {
    let mut list = SubagentList::default();
    list.set_rows(vec![
        settled(1, RowStatus::Completed, "2026-12-04T10:05:00Z"),
        row(2, RowStatus::Running),
        settled(3, RowStatus::Failed, "2026-12-04T10:09:00Z"),
        row(4, RowStatus::Queued),
        row(5, RowStatus::Unknown),
        settled(6, RowStatus::Stopped, "2026-12-04T10:07:00Z"),
        row(7, RowStatus::Starting),
    ]);
    assert_eq!(ids(list.section(Section::Running)), [2, 7]);
    assert_eq!(
        ids(list.section(Section::Earlier)),
        [3, 6, 1, 5, 4],
        "settled newest first; without a settle time after them, newest spawn first; a Queued prompt is not running"
    );
    assert_eq!(list.len(), 7);
    assert_eq!(list.running_count(), 2);
    assert_eq!(Section::Running.label(), "Running");
    assert_eq!(Section::Earlier.label(), "Earlier");
}

#[test]
fn selection_moves_across_sections_and_survives_reordering() {
    let mut list = SubagentList::default();
    assert_eq!(list.selected(), None);
    list.move_selection(1);
    assert_eq!(list.selected(), None, "an empty list has nothing to select");
    list.set_rows(vec![
        row(1, RowStatus::Running),
        settled(2, RowStatus::Completed, "2026-12-04T10:05:00Z"),
        settled(3, RowStatus::Completed, "2026-12-04T10:06:00Z"),
    ]);
    assert_eq!(list.selected_index(), Some((Section::Running, 0)));
    list.move_selection(1);
    assert_eq!(list.selected_index(), Some((Section::Earlier, 0)));
    assert_eq!(list.selected().unwrap().thread, ThreadId::from_u128(3));
    list.move_selection(8);
    assert_eq!(list.selected_index(), Some((Section::Earlier, 1)));
    list.move_selection(-8);
    assert_eq!(list.selected_index(), Some((Section::Running, 0)));
    list.select_edge(true);
    assert_eq!(list.selected().unwrap().thread, ThreadId::from_u128(2));
    list.set_rows(vec![
        settled(1, RowStatus::Completed, "2026-12-04T10:09:00Z"),
        settled(2, RowStatus::Completed, "2026-12-04T10:05:00Z"),
        settled(3, RowStatus::Completed, "2026-12-04T10:06:00Z"),
    ]);
    assert_eq!(
        list.selected().unwrap().thread,
        ThreadId::from_u128(2),
        "the selection follows its Subagent, not its index"
    );
    list.select(Section::Earlier, 0);
    assert_eq!(list.selected().unwrap().thread, ThreadId::from_u128(1));
    list.set_rows(vec![
        settled(2, RowStatus::Completed, "2026-12-04T10:05:00Z"),
        settled(3, RowStatus::Completed, "2026-12-04T10:06:00Z"),
    ]);
    assert_eq!(
        list.selected_index(),
        Some((Section::Earlier, 0)),
        "a vanished selection falls back to the row now in its place"
    );
    list.set_rows(Vec::new());
    assert_eq!(list.selected(), None);
    assert!(list.is_empty());
}

#[test]
fn missing_values_read_as_a_dash_and_null_settings_as_their_defaults() {
    let mut blank = row(1, RowStatus::Starting);
    blank.title = "  ".into();
    assert_eq!(title(&blank), MISSING);
    assert_eq!(title(&row(2, RowStatus::Running)), "Subagent 2");
    assert_eq!(model_label(None), DEFAULT_MODEL);
    let model = ModelKey {
        provider: "anthropic".into(),
        id: "claude-sonnet-5".into(),
    };
    assert_eq!(model_label(Some(&model)), "claude-sonnet-5");
    assert_eq!(effort_label(None), DEFAULT_EFFORT);
    assert_eq!(effort_label(Some("high")), "high");
    assert_eq!(token_label(None), MISSING);
    assert_eq!(token_label(Some(SpendStatus::NoneYet)), "– tok");
    assert_eq!(
        token_label(Some(SpendStatus::Complete(spend(112_000)))),
        "112k tok"
    );
    assert_eq!(
        token_label(Some(SpendStatus::Partial(spend(112_000)))),
        "112k+ tok"
    );
    assert_eq!(token_label(Some(SpendStatus::Unavailable)), "tok n/a");
    assert_eq!(
        [
            RowStatus::Starting,
            RowStatus::Running,
            RowStatus::Queued,
            RowStatus::Completed,
            RowStatus::Stopped,
            RowStatus::Failed,
            RowStatus::Unknown,
        ]
        .map(status_label),
        [
            "Starting",
            "Running",
            "Queued",
            "Completed",
            "Stopped",
            "Failed",
            "Unknown"
        ]
    );
}

#[test]
fn the_empty_list_says_why_no_subagent_can_start_or_that_the_agent_can_start_them() {
    assert_eq!(
        empty_hint(Some("Archived history is read-only")),
        "Archived history is read-only"
    );
    assert_eq!(empty_hint(None), EMPTY_CAN_START);
}

#[test]
fn elapsed_ticks_while_running_and_freezes_once_settled() {
    let start = unix_seconds(STARTED).unwrap();
    let running = SubagentRow {
        started_at: Some(STARTED.into()),
        ..row(1, RowStatus::Running)
    };
    assert_eq!(elapsed_label(&running, start + 42), "42s");
    assert_eq!(elapsed_label(&running, start + 3 * 60 + 7), "3m 07s");
    assert_eq!(
        elapsed_label(&running, start + 2 * 3_600 + 5 * 60),
        "2h 05m"
    );
    assert_eq!(elapsed_label(&running, start - 5), "0s", "clock skew");
    let done = settled(2, RowStatus::Completed, "2026-12-04T10:01:30Z");
    assert_eq!(elapsed_label(&done, start + 9_999), "1m 30s");
    assert_eq!(
        elapsed_label(&row(3, RowStatus::Starting), start),
        MISSING,
        "no turn has started"
    );
    assert_eq!(
        elapsed_label(
            &SubagentRow {
                started_at: Some(STARTED.into()),
                ..row(4, RowStatus::Unknown)
            },
            start + 60
        ),
        MISSING,
        "an unsettled turn that is not running has no known end"
    );
    let mut list = SubagentList::default();
    list.set_rows(vec![done, row(3, RowStatus::Starting)]);
    assert!(!list.has_ticking_rows());
    list.set_rows(vec![running]);
    assert!(list.has_ticking_rows());
}

#[test]
fn total_spend_says_at_least_when_any_subagent_is_partial_or_unreported() {
    let with = |n, tokens| SubagentRow {
        tokens,
        ..row(n, RowStatus::Running)
    };
    let total = |rows: Vec<SubagentRow>| {
        let mut list = SubagentList::default();
        list.set_rows(rows);
        list.total_spend_label()
    };
    assert_eq!(total(Vec::new()), None);
    assert_eq!(
        total(vec![
            with(1, Some(SpendStatus::Complete(spend(100_000)))),
            with(2, Some(SpendStatus::Complete(spend(12_000)))),
            with(3, Some(SpendStatus::NoneYet)),
        ]),
        Some("112k tok".into())
    );
    assert_eq!(
        total(vec![
            with(1, Some(SpendStatus::Complete(spend(100_000)))),
            with(2, Some(SpendStatus::Partial(spend(12_000)))),
        ]),
        Some("112k+ tok".into())
    );
    assert_eq!(
        total(vec![
            with(1, Some(SpendStatus::Complete(spend(100_000)))),
            with(2, Some(SpendStatus::Unavailable)),
            with(3, None),
        ]),
        Some("100k+ tok".into())
    );
    assert_eq!(
        total(vec![with(1, Some(SpendStatus::NoneYet))]),
        Some("– tok".into())
    );
    assert_eq!(
        total(vec![
            with(1, Some(SpendStatus::NoneYet)),
            with(2, Some(SpendStatus::Unavailable)),
        ]),
        Some("tok n/a".into())
    );
    assert_eq!(
        total(vec![with(1, Some(SpendStatus::NoneYet)), with(2, None)]),
        Some(MISSING.into()),
        "a Subagent without a runtime yet is unknown, not unreported"
    );
}

#[test]
fn the_tab_opens_on_the_first_new_subagent_of_each_turn() {
    let mut follow = Follow::new(2);
    assert!(!follow.observe(2, true), "Subagents already present");
    assert!(!follow.observe(5, false), "Subagents loaded outside a turn");
    assert!(
        follow.observe(6, true),
        "the first spawn of a turn opens the tab"
    );
    assert!(
        !follow.observe(7, true),
        "later spawns leave the user's choice"
    );
    assert!(!follow.observe(7, false), "the turn ends");
    assert!(!follow.observe(7, true), "a new turn without spawns");
    assert!(
        follow.observe(8, true),
        "the next turn's first spawn opens it again"
    );
}
