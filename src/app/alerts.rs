use super::AppState;
use crate::harness::{ConversationState, TurnOutcome};
use crate::model::ThreadId;
use std::collections::HashSet;
use std::time::{Duration, Instant};

const KEPT_ALERTS: usize = 50;
pub const ERROR_ALERT_QUIET: Duration = Duration::from_secs(10);
const THREAD_TAG: &str = "thread:";
const ERROR_TAG: &str = "error";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attention {
    Question,
    Finished,
    Failed,
    Stopped,
}

impl Attention {
    fn after_turn(
        state: Option<&ConversationState>,
        outcome: Option<&TurnOutcome>,
    ) -> Option<Self> {
        if matches!(
            state,
            None | Some(ConversationState::Failed | ConversationState::Disconnected)
        ) {
            return Some(Self::Failed);
        }
        match outcome {
            Some(TurnOutcome::Completed) => Some(Self::Finished),
            Some(TurnOutcome::Failed) => Some(Self::Failed),
            Some(TurnOutcome::Interrupted) => None,
            Some(TurnOutcome::Unknown) | None => Some(Self::Stopped),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopAlert {
    Thread {
        thread: ThreadId,
        attention: Attention,
    },
    Error(String),
}

impl DesktopAlert {
    pub fn tag(&self) -> String {
        match self {
            Self::Thread { thread, .. } => format!("{THREAD_TAG}{thread}"),
            Self::Error(_) => ERROR_TAG.into(),
        }
    }
}

pub fn alerted_thread(tag: &str) -> Option<ThreadId> {
    tag.strip_prefix(THREAD_TAG)?.parse().ok()
}

#[derive(Default)]
pub struct AlertGate {
    alerted_threads: HashSet<ThreadId>,
    alerted_errors: HashSet<String>,
    last_error: Option<Instant>,
}

impl AlertGate {
    pub fn admit(&mut self, alert: &DesktopAlert, window_active: bool, now: Instant) -> bool {
        match alert {
            DesktopAlert::Thread { thread, .. } => {
                !window_active && self.alerted_threads.insert(*thread)
            }
            DesktopAlert::Error(text) => {
                let quiet = self
                    .last_error
                    .is_some_and(|last| now.saturating_duration_since(last) < ERROR_ALERT_QUIET);
                if quiet || !self.alerted_errors.insert(text.clone()) {
                    return false;
                }
                self.last_error = Some(now);
                true
            }
        }
    }

    pub fn window_activated(&mut self) {
        self.alerted_threads.clear();
        self.alerted_errors.clear();
    }
}

impl AppState {
    pub(super) fn alert(&mut self, alert: DesktopAlert) {
        self.alert_sequence = self.alert_sequence.wrapping_add(1);
        if self.alerts.len() == KEPT_ALERTS {
            self.alerts.pop_front();
        }
        self.alerts.push_back(alert);
    }

    pub fn alerts_after(&self, seen: u64) -> impl Iterator<Item = &DesktopAlert> {
        let count = (self.alert_sequence.wrapping_sub(seen) as usize).min(self.alerts.len());
        self.alerts.iter().skip(self.alerts.len() - count)
    }

    pub(super) fn alert_turn_ended(&mut self, thread: ThreadId) {
        let session = self.conversations.get(&thread);
        if let Some(attention) = Attention::after_turn(
            session.map(|session| &session.state),
            session.and_then(|session| session.outcome.as_ref()),
        ) {
            self.alert(DesktopAlert::Thread { thread, attention });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn thread(thread: ThreadId, attention: Attention) -> DesktopAlert {
        DesktopAlert::Thread { thread, attention }
    }

    #[test]
    fn a_thread_alerts_only_while_the_window_is_in_the_background() {
        let mut gate = AlertGate::default();
        let now = Instant::now();
        let id = Uuid::new_v4();
        assert!(!gate.admit(&thread(id, Attention::Finished), true, now));
        assert!(gate.admit(&thread(id, Attention::Finished), false, now));
    }

    #[test]
    fn a_thread_alerts_once_until_the_window_is_activated_again() {
        let mut gate = AlertGate::default();
        let now = Instant::now();
        let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
        assert!(gate.admit(&thread(first, Attention::Question), false, now));
        assert!(!gate.admit(&thread(first, Attention::Finished), false, now));
        assert!(!gate.admit(&thread(first, Attention::Failed), false, now));
        assert!(
            gate.admit(&thread(second, Attention::Finished), false, now),
            "another Thread still gets its own alert"
        );
        gate.window_activated();
        assert!(gate.admit(&thread(first, Attention::Finished), false, now));
    }

    #[test]
    fn errors_alert_in_any_window_state_but_never_repeat_or_burst() {
        let mut gate = AlertGate::default();
        let start = Instant::now();
        let error = |text: &str| DesktopAlert::Error(text.into());
        assert!(gate.admit(&error("Storage failed"), true, start));
        assert!(
            !gate.admit(
                &error("Spaces failed"),
                true,
                start + Duration::from_secs(1)
            ),
            "a burst of errors shows only its first"
        );
        let later = start + ERROR_ALERT_QUIET;
        assert!(
            !gate.admit(&error("Storage failed"), true, later),
            "the same error does not alert twice"
        );
        assert!(gate.admit(&error("Spaces failed"), true, later));
        gate.window_activated();
        assert!(gate.admit(&error("Storage failed"), false, later + ERROR_ALERT_QUIET));
    }

    #[test]
    fn the_turn_outcome_decides_the_alert_and_an_interrupt_has_none() {
        let ready = Some(&ConversationState::Ready);
        let after = Attention::after_turn;
        assert_eq!(
            after(ready, Some(&TurnOutcome::Completed)),
            Some(Attention::Finished)
        );
        assert_eq!(
            after(ready, Some(&TurnOutcome::Failed)),
            Some(Attention::Failed)
        );
        assert_eq!(
            after(ready, Some(&TurnOutcome::Unknown)),
            Some(Attention::Stopped)
        );
        assert_eq!(after(ready, None), Some(Attention::Stopped));
        assert_eq!(after(ready, Some(&TurnOutcome::Interrupted)), None);
        assert_eq!(
            after(
                Some(&ConversationState::Disconnected),
                Some(&TurnOutcome::Completed)
            ),
            Some(Attention::Failed)
        );
        assert_eq!(after(None, None), Some(Attention::Failed));
    }

    #[test]
    fn a_thread_tag_leads_back_to_its_thread() {
        let id = Uuid::new_v4();
        assert_eq!(
            alerted_thread(&thread(id, Attention::Question).tag()),
            Some(id)
        );
        assert_eq!(alerted_thread(&DesktopAlert::Error("x".into()).tag()), None);
        assert_eq!(alerted_thread("thread:not-a-uuid"), None);
    }
}

#[cfg(all(test, feature = "runtime-qa"))]
mod state_tests {
    use super::{Attention, DesktopAlert};
    use crate::app::{AppEvent, AppState, Bootstrap, ConversationSession, NoticeLevel};
    use crate::harness::{
        ConversationEvent, ConversationState, TurnOutcome, UserRequest, UserRequestKind,
    };
    use crate::model::{Project, ProjectDefaults, ThreadId, ThreadKind};
    use crate::store::Store;
    use gpui_kit::{AppContext as _, Context, Entity, TestAppContext};
    use std::path::PathBuf;
    use uuid::Uuid;

    struct Directory(PathBuf);
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn open(cx: &mut TestAppContext) -> (Directory, Entity<AppState>, ThreadId, Uuid) {
        cx.dispatcher.allow_parking();
        let directory =
            Directory(std::env::temp_dir().join(format!("drostje-alerts-{}", Uuid::new_v4())));
        let store = Store::open(directory.0.join("data")).unwrap();
        let project = Project {
            id: Uuid::new_v4(),
            name: "Alerts".into(),
            root: directory.0.join("repo"),
            archived: false,
            defaults: ProjectDefaults::default(),
        };
        let project_id = project.id;
        smol::block_on(store.save_project(project)).unwrap();
        let snapshot = smol::block_on(store.snapshot()).unwrap();
        let state = cx.new(|cx| {
            AppState::new(
                Bootstrap {
                    data_dir: directory.0.join("data"),
                    store,
                    snapshot,
                    diagnostics: Default::default(),
                    repositories: Default::default(),
                    browser_tools: None,
                },
                cx,
            )
        });
        let (thread, generation) = state.update(cx, |state, _| {
            state.select_project(project_id);
            state.new_thread(ThreadKind::Conversation).unwrap();
            let thread = state.selected_thread.unwrap();
            let mut session = ConversationSession::new(None);
            session.state = ConversationState::Ready;
            session.persisted = true;
            let generation = session.generation;
            state.conversations.insert(thread, session);
            (thread, generation)
        });
        (directory, state, thread, generation)
    }

    fn alerts(state: &AppState) -> Vec<DesktopAlert> {
        state.alerts_after(0).cloned().collect()
    }

    fn turn(
        state: &mut AppState,
        thread: ThreadId,
        generation: Uuid,
        outcome: TurnOutcome,
        cx: &mut Context<AppState>,
    ) {
        let request_id = Uuid::new_v4();
        for event in [
            ConversationEvent::StateChanged(ConversationState::Running),
            ConversationEvent::TurnSettled {
                request_id,
                outcome,
            },
            ConversationEvent::StateChanged(ConversationState::Ready),
        ] {
            state.receive(AppEvent::Harness(thread, generation, event), cx);
        }
    }

    fn question(id: &str) -> ConversationEvent {
        ConversationEvent::UserRequest(UserRequest {
            id: id.into(),
            kind: UserRequestKind::Permission,
            title: "Run cargo check?".into(),
            options: Vec::new(),
            text: String::new(),
            placeholder: None,
            deadline: None,
        })
    }

    #[gpui_kit::test]
    fn only_agent_attention_and_app_errors_become_desktop_alerts(cx: &mut TestAppContext) {
        let (_directory, state, thread, generation) = open(cx);
        state.update(cx, |state, cx| {
            let start = state.alert_sequence;
            for (level, text) in [
                (
                    "warning",
                    "Declined a Claude Code request: permission check",
                ),
                ("info", "Permission check passed"),
                ("error", "Extension permission-check: failed"),
            ] {
                state.receive(
                    AppEvent::Harness(
                        thread,
                        generation,
                        ConversationEvent::Notice {
                            level: level.into(),
                            text: text.into(),
                        },
                    ),
                    cx,
                );
            }
            state.notice(
                NoticeLevel::Warning,
                "Model changes are disabled during a turn",
            );
            assert_eq!(
                state.alert_sequence, start,
                "harness notices and warnings stay in the log"
            );
            assert_eq!(state.notices.len(), 4);

            state.notice(NoticeLevel::Error, "Could not save spaces: disk full");
            assert_eq!(
                alerts(state),
                [DesktopAlert::Error(
                    "Could not save spaces: disk full".into()
                )]
            );

            turn(state, thread, generation, TurnOutcome::Interrupted, cx);
            assert_eq!(
                alerts(state).len(),
                1,
                "an interrupt the user asked for is not news"
            );

            state.receive(AppEvent::Harness(thread, generation, question("q1")), cx);
            state.receive(AppEvent::Harness(thread, generation, question("q1")), cx);
            turn(state, thread, generation, TurnOutcome::Completed, cx);
            turn(state, thread, generation, TurnOutcome::Failed, cx);
            assert_eq!(
                alerts(state)[1..],
                [
                    DesktopAlert::Thread {
                        thread,
                        attention: Attention::Question
                    },
                    DesktopAlert::Thread {
                        thread,
                        attention: Attention::Finished
                    },
                    DesktopAlert::Thread {
                        thread,
                        attention: Attention::Failed
                    },
                ]
            );
        });
    }
}
