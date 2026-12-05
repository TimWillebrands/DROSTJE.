use drostje_model::ModelKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::MAX_BODY_BYTES;

pub const MAX_RUNNING: usize = 4;
pub const MAX_REQUEST_ID_BYTES: usize = 128;
pub const EMPTY_REPORT_BODY: &str = "The Subagent ended its turn without a final message.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Capabilities {},
    List {},
    Spawn(Spawn),
    Stop { child: Uuid },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spawn {
    pub prompt: String,
    pub request_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub model: Option<ModelKey>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub permission: Option<String>,
    #[serde(default)]
    pub isolation: Isolation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Isolation {
    #[default]
    Shared,
    Worktree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildRun<'a> {
    pub thread: Uuid,
    pub request_id: &'a str,
    pub running: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Existing(Uuid),
    New,
}

#[derive(thiserror::Error, Clone, Debug, PartialEq, Eq)]
pub enum SpawnRefusal {
    #[error("A Subagent cannot start Subagents; do the work yourself")]
    Nested,
    #[error("{0} Subagents are already running (at most {MAX_RUNNING}); stop one first")]
    Capacity(usize),
    #[error("request_id must contain 1 to {MAX_REQUEST_ID_BYTES} bytes")]
    InvalidRequestId,
    #[error("prompt must not be empty")]
    EmptyPrompt,
}

pub fn admit(
    caller_is_child: bool,
    children: &[ChildRun],
    spawn: &Spawn,
) -> Result<Admission, SpawnRefusal> {
    if caller_is_child {
        return Err(SpawnRefusal::Nested);
    }
    let request_id = spawn.request_id.as_str();
    if request_id.trim().is_empty() || request_id.len() > MAX_REQUEST_ID_BYTES {
        return Err(SpawnRefusal::InvalidRequestId);
    }
    if spawn.prompt.trim().is_empty() {
        return Err(SpawnRefusal::EmptyPrompt);
    }
    if let Some(existing) = children.iter().find(|child| child.request_id == request_id) {
        return Ok(Admission::Existing(existing.thread));
    }
    let running = children.iter().filter(|child| child.running).count();
    if running >= MAX_RUNNING {
        return Err(SpawnRefusal::Capacity(running));
    }
    Ok(Admission::New)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub turn: Uuid,
    pub outcome: ReportOutcome,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReportOutcome {
    Completed,
    Stopped,
    Failed { reason: String },
    Unknown { reason: String },
}

impl ReportOutcome {
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Completed | Self::Stopped => None,
            Self::Failed { reason } | Self::Unknown { reason } => Some(reason),
        }
    }

    pub(crate) fn with_reason_within(self, limit: usize) -> Self {
        match self {
            Self::Failed { reason } => Self::Failed {
                reason: cut(&reason, limit).into(),
            },
            Self::Unknown { reason } => Self::Unknown {
                reason: cut(&reason, limit).into(),
            },
            settled => settled,
        }
    }
}

fn cut(text: &str, limit: usize) -> &str {
    let end = (0..=limit.min(text.len()))
        .rev()
        .find(|index| text.is_char_boundary(*index))
        .unwrap_or(0);
    &text[..end]
}

pub fn report_body(last_assistant: &str) -> (String, bool) {
    let text = last_assistant.trim();
    if text.is_empty() {
        return (EMPTY_REPORT_BODY.into(), false);
    }
    if text.len() <= MAX_BODY_BYTES {
        return (text.into(), false);
    }
    (cut(text, MAX_BODY_BYTES).trim_end().into(), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spawn(request_id: &str, prompt: &str) -> Spawn {
        Spawn {
            prompt: prompt.into(),
            request_id: request_id.into(),
            title: None,
            harness: None,
            model: None,
            effort: None,
            permission: None,
            isolation: Isolation::Shared,
        }
    }

    fn records(ids: &[(&'static str, bool)]) -> Vec<(Uuid, &'static str, bool)> {
        ids.iter()
            .map(|(id, running)| (Uuid::new_v4(), *id, *running))
            .collect()
    }

    fn child_runs<'a>(runs: &'a [(Uuid, &'a str, bool)]) -> Vec<ChildRun<'a>> {
        runs.iter()
            .map(|(thread, request_id, running)| ChildRun {
                thread: *thread,
                request_id,
                running: *running,
            })
            .collect()
    }

    #[test]
    fn a_subagent_cannot_spawn_even_with_a_known_request_id() {
        let runs = records(&[("a", true)]);
        let children = child_runs(&runs);
        assert_eq!(
            admit(true, &children, &spawn("a", "work")),
            Err(SpawnRefusal::Nested)
        );
        assert_eq!(
            admit(true, &[], &spawn("b", "work")),
            Err(SpawnRefusal::Nested)
        );
    }

    #[test]
    fn capacity_counts_only_running_children() {
        let runs = records(&[("a", true), ("b", true), ("c", true), ("d", false)]);
        let children = child_runs(&runs);
        assert_eq!(
            admit(false, &children, &spawn("e", "work")),
            Ok(Admission::New)
        );
        let runs = runs_with_running(MAX_RUNNING);
        let children = child_runs(&runs);
        assert_eq!(
            admit(false, &children, &spawn("new", "work")),
            Err(SpawnRefusal::Capacity(MAX_RUNNING))
        );
        assert!(
            SpawnRefusal::Capacity(MAX_RUNNING)
                .to_string()
                .contains("at most 4")
        );
    }

    fn runs_with_running(count: usize) -> Vec<(Uuid, &'static str, bool)> {
        ["r0", "r1", "r2", "r3", "r4", "r5"][..count]
            .iter()
            .map(|id| (Uuid::new_v4(), *id, true))
            .collect()
    }

    #[test]
    fn a_repeated_request_id_returns_the_existing_child_even_at_capacity() {
        let runs = runs_with_running(MAX_RUNNING);
        let children = child_runs(&runs);
        assert_eq!(
            admit(false, &children, &spawn("r2", "work")),
            Ok(Admission::Existing(runs[2].0))
        );
        let settled = records(&[("done", false)]);
        let children = child_runs(&settled);
        assert_eq!(
            admit(false, &children, &spawn("done", "work")),
            Ok(Admission::Existing(settled[0].0))
        );
    }

    #[test]
    fn request_id_must_hold_one_to_128_bytes() {
        for request_id in ["", "  ", &"x".repeat(MAX_REQUEST_ID_BYTES + 1)] {
            assert_eq!(
                admit(false, &[], &spawn(request_id, "work")),
                Err(SpawnRefusal::InvalidRequestId)
            );
        }
        for request_id in ["x", &"é".repeat(MAX_REQUEST_ID_BYTES / 2)] {
            assert_eq!(
                admit(false, &[], &spawn(request_id, "work")),
                Ok(Admission::New)
            );
        }
    }

    #[test]
    fn an_empty_prompt_is_refused() {
        for prompt in ["", " \n\t "] {
            assert_eq!(
                admit(false, &[], &spawn("a", prompt)),
                Err(SpawnRefusal::EmptyPrompt)
            );
        }
    }

    #[test]
    fn actions_parse_with_defaults_and_reject_unknown_fields() {
        let parsed: Action = serde_json::from_value(json!({
            "action": "spawn",
            "prompt": "Review the diff",
            "request_id": "review-1",
        }))
        .unwrap();
        assert_eq!(parsed, Action::Spawn(spawn("review-1", "Review the diff")));
        let parsed: Action = serde_json::from_value(json!({
            "action": "spawn",
            "prompt": "Port it",
            "request_id": "port-1",
            "title": "Port",
            "harness": "codex",
            "model": {"provider": "openai", "id": "gpt-5"},
            "effort": "high",
            "permission": "read-only",
            "isolation": "worktree",
        }))
        .unwrap();
        let Action::Spawn(full) = parsed else {
            panic!("spawn did not parse as Spawn");
        };
        assert_eq!(
            full.model,
            Some(ModelKey {
                provider: "openai".into(),
                id: "gpt-5".into(),
            })
        );
        assert_eq!(full.isolation, Isolation::Worktree);
        let child = Uuid::new_v4();
        assert_eq!(
            serde_json::from_value::<Action>(json!({"action": "stop", "child": child})).unwrap(),
            Action::Stop { child }
        );
        for (action, expected) in [
            ("capabilities", Action::Capabilities {}),
            ("list", Action::List {}),
        ] {
            assert_eq!(
                serde_json::from_value::<Action>(json!({"action": action})).unwrap(),
                expected
            );
        }
        for invalid in [
            json!({"action": "spawn", "prompt": "x", "request_id": "a", "yolo": true}),
            json!({"action": "spawn", "prompt": "x", "request_id": "a", "report": {}}),
            json!({"action": "stop", "child": child, "force": true}),
            json!({"action": "list", "all": true}),
            json!({"action": "capabilities", "harness": "omp"}),
            json!({"action": "report", "child": child}),
            json!({"action": "spawn", "prompt": "x", "request_id": "a", "isolation": "copy"}),
            json!({"action": "spawn", "prompt": "x"}),
        ] {
            assert!(
                serde_json::from_value::<Action>(invalid.clone()).is_err(),
                "{invalid} must be rejected"
            );
        }
    }

    #[test]
    fn report_body_keeps_short_text_and_names_a_missing_message() {
        assert_eq!(report_body("  Done.\n"), ("Done.".into(), false));
        assert_eq!(report_body(" \n "), (EMPTY_REPORT_BODY.into(), false));
        let exact = "a".repeat(MAX_BODY_BYTES);
        assert_eq!(report_body(&exact), (exact.clone(), false));
    }

    #[test]
    fn report_body_truncates_on_a_char_boundary_within_the_body_limit() {
        for filler in ["é", "€", "🦀"] {
            for offset in 0..4 {
                let text = format!(
                    "{}{}",
                    "a".repeat(offset),
                    filler.repeat(MAX_BODY_BYTES / filler.len() + 1)
                );
                let (body, truncated) = report_body(&text);
                assert!(truncated);
                assert!(body.len() <= MAX_BODY_BYTES);
                assert!(body.len() > MAX_BODY_BYTES - filler.len());
                assert!(text.starts_with(&body));
            }
        }
    }

    #[test]
    fn report_outcomes_serialize_with_a_status_tag() {
        let report = Report {
            turn: Uuid::nil(),
            outcome: ReportOutcome::Failed {
                reason: "Exit 1".into(),
            },
            truncated: false,
        };
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            json!({
                "turn": Uuid::nil(),
                "outcome": {"status": "failed", "reason": "Exit 1"},
                "truncated": false,
            })
        );
        for (outcome, status) in [
            (ReportOutcome::Completed, "completed"),
            (ReportOutcome::Stopped, "stopped"),
        ] {
            assert_eq!(
                serde_json::to_value(&outcome).unwrap(),
                json!({"status": status})
            );
        }
        assert!(serde_json::from_value::<ReportOutcome>(json!({"status": "interrupted"})).is_err());
        assert!(
            serde_json::from_value::<Report>(json!({
                "turn": Uuid::nil(),
                "outcome": {"status": "completed"},
                "truncated": false,
                "extra": 1,
            }))
            .is_err()
        );
    }
}
