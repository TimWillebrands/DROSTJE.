use super::{disclosure::toggle, spinner::Spinner};
use crate::{
    app::{ConversationSession, is_tool_activity},
    harness::ContentBlock,
    model::ThreadId,
    transcript::{RunPart, RunTally},
    ui::workspace::Workspace,
};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        tag::Tag,
    },
    prelude::FluentBuilder,
    *,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use uuid::Uuid;

fn blocks(session: &ConversationSession, index: usize) -> Option<&[ContentBlock]> {
    let message = session.messages.get(index)?;
    if message.role == "assistant" {
        Some(&message.content)
    } else {
        (session.run_part(index) == RunPart::Transparent).then_some(&[])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    pub head: usize,
    pub first: usize,
    pub end: usize,
    stop: usize,
    calls: usize,
}

impl Run {
    pub fn stop(self, index: usize, len: usize) -> usize {
        if index + 1 == self.end {
            self.stop
        } else {
            len
        }
    }

    pub fn tally(self, session: &ConversationSession, active: bool) -> RunTally {
        (self.head..self.end)
            .flat_map(|index| {
                let content = blocks(session, index).unwrap_or_default();
                let start = if index == self.head { self.first } else { 0 };
                &content[start..self.stop(index, content.len())]
            })
            .filter_map(|block| match block {
                ContentBlock::ToolCall { id, .. } => Some(session.call_outcome(id, active)),
                _ => None,
            })
            .collect()
    }
}

#[derive(Clone, Default)]
pub(super) struct RunCache(Rc<RefCell<RunCacheState>>);

#[derive(Default)]
struct RunCacheState {
    revision: Option<(Uuid, u64)>,
    runs: HashMap<(usize, usize), Option<Run>>,
}

impl RunCache {
    pub(super) fn trailing(&self, session: &ConversationSession, index: usize) -> Option<Run> {
        let last = blocks(session, index)?.len().saturating_sub(1);
        self.run(session, index, last)
    }

    pub(super) fn run(
        &self,
        session: &ConversationSession,
        index: usize,
        part: usize,
    ) -> Option<Run> {
        let revision = (session.generation, session.transcript_revision);
        let mut cache = self.0.borrow_mut();
        if cache.revision != Some(revision) {
            cache.revision = Some(revision);
            cache.runs.clear();
        }
        let row = blocks(session, index)?;
        if let Some(run) = cache.runs.get(&(index, part)) {
            return *run;
        }
        if row.get(part).is_some_and(|item| !is_tool_activity(item)) {
            return None;
        }
        let mut head = index;
        let mut first = part;
        for ix in (0..=index).rev() {
            let Some(row) = blocks(session, ix) else {
                break;
            };
            let end = if ix == index { part } else { row.len() };
            let start = row[..end]
                .iter()
                .rposition(|item| !is_tool_activity(item))
                .map_or(0, |i| i + 1);
            if ix == index || start < end || row.is_empty() {
                head = ix;
                first = start;
            }
            if start != 0 {
                break;
            }
        }

        let mut keys = Vec::new();
        let mut run = Run {
            head,
            first,
            end: head,
            stop: 0,
            calls: 0,
        };
        for ix in head..session.messages.len() {
            let Some(row) = blocks(session, ix) else {
                break;
            };
            let start = if ix == head { first } else { 0 };
            let mut stop = start;
            for item in row[start..]
                .iter()
                .take_while(|item| is_tool_activity(item))
            {
                if run.end == head {
                    run.head = ix;
                    run.first = start;
                }
                run.end = ix + 1;
                keys.push((ix, stop));
                run.calls += usize::from(matches!(item, ContentBlock::ToolCall { .. }));
                stop += 1;
                run.stop = stop;
            }
            if row.is_empty() {
                keys.push((ix, 0));
            }
            if stop < row.len() {
                break;
            }
        }
        let run = (run.calls > 0).then_some(run);
        cache.runs.extend(keys.into_iter().map(|key| (key, run)));
        run
    }
}

pub(super) fn tool_run_header(
    thread: ThreadId,
    key: String,
    (history, index): (ListState, usize),
    tally: RunTally,
    expanded: bool,
    owner: &WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let toggle = toggle(owner, Some(thread), key.clone());
    let tooltip = if expanded {
        "Hide tool calls"
    } else {
        "Show tool calls"
    };
    let title = tally.title();
    let mut label = title.clone();
    if tally.running > 0 {
        label.push_str(&format!(", {} running", tally.running));
    }
    for status in [tally.failures(), tally.without_result()]
        .into_iter()
        .flatten()
    {
        label.push_str(", ");
        label.push_str(&status);
    }
    h_flex()
        .id(SharedString::from(format!("{key}:header")))
        .debug_selector(|| "conversation-tool-run".into())
        .test_support()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap_1()
        .child(
            Button::new(SharedString::from(key))
                .ghost()
                .xsmall()
                .cursor_default()
                .text_color(cx.theme().muted_foreground)
                .icon(if expanded {
                    Lucide::ChevronDown
                } else {
                    Lucide::ChevronRight
                })
                .label(title)
                .accessibility_label(label)
                .toggled(expanded)
                .tooltip(tooltip)
                .on_click(move |event, window, cx| {
                    if !expanded && history.logical_scroll_top().item_ix > index {
                        history.scroll_to(ListOffset {
                            item_ix: index,
                            offset_in_item: px(0.),
                        });
                    }
                    toggle(event, window, cx);
                }),
        )
        .when(tally.running > 0, |row| row.child(Spinner::new().xsmall()))
        .when_some(tally.failures(), |row, label| {
            row.child(Tag::danger().outline().xsmall().child(label))
        })
        .when_some(tally.without_result(), |row, label| {
            row.child(Tag::secondary().outline().xsmall().child(label))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::RunCache;
    use crate::{
        app::ConversationSession,
        harness::{ContentBlock, Message},
    };

    fn assistant(content: Vec<Vec<ContentBlock>>) -> ConversationSession {
        let mut session = ConversationSession::new(None);
        session.messages = content
            .into_iter()
            .enumerate()
            .map(|(index, content)| {
                std::sync::Arc::new(Message {
                    id: index.to_string(),
                    role: "assistant".into(),
                    content,
                    raw: None,
                    tool_call_id: None,
                    error: false,
                    exit_code: None,
                })
            })
            .collect();
        session
    }

    fn call(name: &str) -> ContentBlock {
        ContentBlock::ToolCall {
            id: name.into(),
            name: name.into(),
            input: serde_json::Value::Null,
            intent: None,
        }
    }

    #[test]
    fn one_run_crosses_empty_reasoning_and_stops_at_the_next_reply() {
        let session = assistant(vec![
            vec![ContentBlock::Text("Checking".into()), call("read")],
            vec![ContentBlock::Thinking(String::new())],
            vec![call("grep"), call("bash")],
            vec![ContentBlock::Thinking("Checking the result".into())],
            vec![call("edit")],
            vec![ContentBlock::Text("Done".into())],
        ]);
        let cache = RunCache::default();
        let run = cache.run(&session, 2, 0).unwrap();
        assert_eq!((run.head, run.end, run.calls), (0, 5, 4));
        for ix in 0..5 {
            assert_eq!(cache.trailing(&session, ix), Some(run));
        }
        assert_eq!(cache.run(&session, 5, 0), None);
        let empty = assistant(vec![vec![], vec![ContentBlock::Thinking(String::new())]]);
        assert_eq!(cache.run(&empty, 1, 0), None);
    }

    #[test]
    fn runs_can_end_and_restart_inside_a_message() {
        let mut session = assistant(vec![
            vec![call("read")],
            vec![
                call("grep"),
                call("show_artifact"),
                call("write"),
                ContentBlock::Text("Done".into()),
                call("edit"),
            ],
            vec![call("bash")],
        ]);
        let cache = RunCache::default();
        let first = cache.run(&session, 1, 0).unwrap();
        assert_eq!(first.tally(&session, false).calls, 2);
        assert_eq!(cache.run(&session, 0, 0), Some(first));
        assert_eq!(cache.run(&session, 1, 1), None);
        let middle = cache.run(&session, 1, 2).unwrap();
        assert_eq!(middle.tally(&session, false).calls, 1);
        assert_eq!(cache.run(&session, 1, 3), None);
        let last = cache.run(&session, 2, 0).unwrap();
        assert_eq!(last.tally(&session, true).running, 2);
        assert_eq!(cache.run(&session, 1, 4), Some(last));
        session.messages.pop();
        session.transcript_revision += 1;
        assert_eq!(cache.run(&session, 1, 4).unwrap().calls, 1);
    }
}
