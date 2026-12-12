use super::*;
use crate::app::{Attention, DesktopAlert, alerted_thread};
use gpui_kit::{SystemNotification, SystemNotificationResponse};
use std::time::Instant;

impl Workspace {
    pub(super) fn post_desktop_alerts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let seen = std::mem::replace(&mut self.seen_alert_sequence, state.alert_sequence);
        let window_active = window.is_window_active();
        let now = Instant::now();
        for alert in state.alerts_after(seen) {
            if self.alert_gate.admit(alert, window_active, now) {
                let waiting = matches!(alert, DesktopAlert::Thread { thread, .. }
                    if self.docked_artifact(*thread).is_some());
                cx.show_system_notification(system_notification(state, alert, waiting));
            }
        }
    }

    pub(super) fn attach_desktop_alerts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._subscriptions.push(
            cx.observe_window_activation(window, |workspace, window, _| {
                if window.is_window_active() {
                    workspace.alert_gate.window_activated();
                }
            }),
        );
        let owner = cx.entity().downgrade();
        let handle = window.window_handle();
        cx.on_system_notification_response(move |response, cx| {
            let _ = handle.update(cx, |_, window, cx| {
                cx.activate(true);
                window.activate_window();
                let _ = owner.update(cx, |workspace, cx| {
                    workspace.open_alerted_thread(response, window, cx)
                });
            });
        });
    }

    fn open_alerted_thread(
        &mut self,
        response: SystemNotificationResponse,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = alerted_thread(&response.tag) else {
            return;
        };
        let opened = self.state.update(cx, |state, cx| {
            if !state.thread_in_active_space(thread) {
                return false;
            }
            state.select_thread(thread);
            cx.emit(PresentationChange::Selection);
            true
        });
        if opened {
            self.focus_region(Region::Thread, window, cx);
        }
    }
}

fn system_notification(
    state: &AppState,
    alert: &DesktopAlert,
    waiting: bool,
) -> SystemNotification {
    let (title, body) = match alert {
        DesktopAlert::Thread { thread, attention } => {
            let found = state.snapshot.threads.iter().find(|t| t.id == *thread);
            let title = found
                .map(|thread| thread.title.trim())
                .filter(|title| !title.is_empty())
                .unwrap_or("Conversation")
                .to_owned();
            let harness =
                crate::harness::display_name(found.map_or("", |thread| thread.harness.as_str()));
            let error = state
                .conversations
                .get(thread)
                .and_then(|session| session.error.as_deref());
            (title, attention_body(*attention, harness, error, waiting))
        }
        DesktopAlert::Error(text) => (crate::APP_NAME.to_owned(), text.clone()),
    };
    SystemNotification {
        tag: alert.tag().into(),
        title: title.into(),
        body: body.into(),
        actions: Vec::new(),
    }
}

fn attention_body(
    attention: Attention,
    harness: &str,
    error: Option<&str>,
    waiting: bool,
) -> String {
    match (attention, error) {
        (Attention::Finished, _) if waiting => format!("{harness} is waiting for your answer"),
        (Attention::Question, _) => format!("{harness} is waiting for your answer"),
        (Attention::Finished, _) => format!("{harness} finished"),
        (Attention::Failed, Some(error)) => format!("{harness} failed: {error}"),
        (Attention::Failed, None) => format!("{harness} failed"),
        (Attention::Stopped, _) => format!("{harness} stopped without reporting a result"),
    }
}

#[cfg(test)]
mod tests {
    use super::attention_body;
    use crate::app::Attention;

    #[test]
    fn the_alert_says_what_the_agent_needs_or_did() {
        assert_eq!(
            attention_body(Attention::Question, "Claude Code", None, false),
            "Claude Code is waiting for your answer"
        );
        assert_eq!(
            attention_body(Attention::Finished, "Codex", Some("ignored"), false),
            "Codex finished"
        );
        assert_eq!(
            attention_body(Attention::Finished, "Codex", None, true),
            "Codex is waiting for your answer"
        );
        assert_eq!(
            attention_body(Attention::Failed, "OMP", Some("rate limited"), true),
            "OMP failed: rate limited"
        );
        assert_eq!(
            attention_body(Attention::Failed, "OMP", None, false),
            "OMP failed"
        );
        assert_eq!(
            attention_body(Attention::Stopped, "Pi", None, true),
            "Pi stopped without reporting a result"
        );
    }
}
