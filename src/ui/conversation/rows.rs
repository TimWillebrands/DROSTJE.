use super::{
    blocks::{block, guarded_text},
    disclosure::{disclosure, is_expanded, toggle},
    job_cards::{job_card, system_notice},
    markdown::{Markdown, markdown_text},
    tool_runs::{RunCache, tool_run_header},
    tools::{ToolCall, ToolResult, tool_call_row, tool_card},
    {inset, mono},
};
use crate::ui::{theme, workspace::Workspace};
use crate::{
    app::{ConversationSession, harness_note_hidden, is_tool_activity},
    harness::{ContentBlock, Message},
    model::ThreadId,
    transcript::{
        ToolOutcome,
        jobs::{JobNotice, system_notice_body},
    },
};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use serde_json::Value;
use std::sync::Arc;

pub(super) fn prose(content: AnyElement, cx: &App) -> AnyElement {
    let prose = theme::prose(cx);
    div()
        .debug_selector(|| "transcript-prose".into())
        .w_full()
        .min_w_0()
        .when_some(prose.family, |prose, family| prose.font_family(family))
        .when_some(prose.size, |prose, size| prose.text_size(size))
        .when_some(prose.line_height, |prose, height| {
            prose.line_height(relative(height))
        })
        .child(content)
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "a transcript row takes its position as well as the row context"
)]
pub(super) fn message(
    message: Arc<Message>,
    index: usize,
    id: ThreadId,
    session: &ConversationSession,
    active: bool,
    owner: &WeakEntity<Workspace>,
    markdown: Markdown,
    runs: &RunCache,
    history: &ListState,
    cx: &App,
) -> AnyElement {
    if message.role == "toolResult" {
        if message
            .tool_call_id
            .as_deref()
            .is_some_and(|call| session.has_tool_call(call))
        {
            return div().into_any_element();
        }
        return inset(tool_card(
            format!("orphan-result:{id}:{}", message.id),
            ToolCall {
                name: "Tool result",
                intent: None,
                input: &Value::Null,
            },
            ToolResult {
                outcome: ToolOutcome::recorded(message.error, message.exit_code),
                content: &message.content,
                exit_code: message.exit_code,
            },
            owner,
            markdown,
            cx,
        ));
    }
    if harness_note_hidden(&message) {
        return div().into_any_element();
    }
    let user_message = message.role == "user";
    let mut body = v_flex().w_full().min_w_0().gap_2();
    let mut images = h_flex().flex_wrap().gap_2();
    let mut has_images = false;
    let render_item = |part: usize| {
        let item = &message.content[part];
        match item {
            ContentBlock::ToolCall {
                id: call_id,
                name,
                intent,
                input,
            } => tool_call_row(
                id,
                call_id,
                ToolCall {
                    name,
                    intent: intent.as_deref(),
                    input,
                },
                session,
                active,
                owner,
                markdown,
                cx,
            ),
            _ => block(
                item,
                format!("{id}:{}:{part}", message.id),
                owner,
                markdown,
                cx,
            ),
        }
    };
    let mut covered = 0;
    let mut visible = false;
    let mut run_expanded = false;
    let mut head = false;
    for (part, item) in message.content.iter().enumerate() {
        if part < covered {
            continue;
        }
        if message.role == "assistant"
            && is_tool_activity(item)
            && let Some(run) = runs.run(session, index, part)
        {
            covered = run.stop(index, message.content.len());
            let key = format!(
                "toolrun:{id}:{}:{}",
                session.messages[run.head].id, run.first
            );
            let expanded = is_expanded(owner, &key, cx);
            if index == run.head {
                visible = true;
                head = true;
                body = body.child(tool_run_header(
                    id,
                    key,
                    (history.clone(), index),
                    run.tally(session, active),
                    expanded,
                    owner,
                    cx,
                ));
            }
            if expanded {
                let mut details = (part..covered)
                    .filter(|&ix| !blank(&message.content[ix]))
                    .peekable();
                if details.peek().is_some() {
                    visible = true;
                    run_expanded = true;
                    body = body.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .pl_3()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .when(index != run.head, |rows| rows.pt_1())
                            .pb_1()
                            .children(details.map(render_item)),
                    );
                }
            }
            continue;
        }
        if message.role == "assistant" && blank(item) {
            continue;
        }
        visible = true;
        let identity = format!("{id}:{}:{part}", message.id);
        match item {
            ContentBlock::Image(_) if user_message => {
                has_images = true;
                images = images.child(block(item, identity, owner, markdown, cx));
            }
            ContentBlock::Text(text) if user_message => {
                if let Some((workflow, draft)) = crate::app::lockin::split_prompt(text) {
                    let key = format!("lockin:{identity}");
                    let expanded = is_expanded(owner, &key, cx);
                    body = body.child(
                        h_flex()
                            .gap_1()
                            .child(disclosure(
                                key,
                                expanded,
                                owner,
                                Some(id),
                                "Toggle Cootje mode instructions",
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Cootje mode instructions"),
                            ),
                    );
                    if expanded {
                        body = body.child(markdown_text(
                            format!("{identity}:workflow"),
                            workflow,
                            markdown,
                        ));
                    }
                    body = body.child(guarded_text(
                        identity.clone(),
                        draft,
                        owner,
                        Some(id),
                        cx,
                        || {
                            markdown_text(format!("{identity}:draft"), draft, markdown)
                                .into_any_element()
                        },
                    ));
                } else {
                    body = body.child(block(item, identity, owner, markdown, cx));
                }
            }
            ContentBlock::Text(text) if message.role == "custom" => match JobNotice::parse(text) {
                Some(notice) => {
                    for job in &notice.jobs {
                        body = body.child(job_card(
                            format!("job:{id}:{}:{}", message.id, job.id),
                            job,
                            owner,
                            markdown,
                            cx,
                        ));
                    }
                }
                None => {
                    body = body.child(match system_notice_body(text) {
                        Some(text) => system_notice(identity, text, owner, markdown, cx),
                        None => block(item, identity, owner, markdown, cx),
                    });
                }
            },
            ContentBlock::Text(_) if message.role == "assistant" => {
                body = body.child(prose(block(item, identity, owner, markdown, cx), cx));
            }
            _ => body = body.child(render_item(part)),
        }
    }
    if has_images {
        body = body.child(images);
    }
    if !visible && message.role == "assistant" {
        return div().into_any_element();
    }
    let raw_key = format!("raw:{id}:{}", message.id);
    let raw_expanded = message.raw.is_some() && is_expanded(owner, &raw_key, cx);
    let group: SharedString = format!("message-group-{id}-{}", message.id).into();
    let copy_text = message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) if user_message => Some(
                crate::app::lockin::split_prompt(text).map_or(text.as_str(), |(_, draft)| draft),
            ),
            ContentBlock::Text(text) => Some(text.as_str()),
            ContentBlock::PeerMessage(peer) => Some(peer.body.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut actions = h_flex()
        .flex_none()
        .w(MESSAGE_ACTIONS_WIDTH)
        .justify_end()
        .gap_1()
        .invisible()
        .group_hover(group.clone(), |style| style.visible())
        .when(!copy_text.trim().is_empty(), |actions| {
            actions.child(
                Button::new(SharedString::from(format!(
                    "copy-message-{id}-{}",
                    message.id
                )))
                .xsmall()
                .ghost()
                .cursor_default()
                .icon(IconName::Copy)
                .tooltip("Copy message")
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                }),
            )
        });
    if message.raw.is_some() {
        actions = actions.child(
            Button::new(SharedString::from(format!(
                "toggle-raw-{id}-{}",
                message.id
            )))
            .xsmall()
            .ghost()
            .cursor_default()
            .icon(Lucide::Braces)
            .tooltip(if raw_expanded {
                "Hide diagnostic payload"
            } else {
                "Show diagnostic payload"
            })
            .on_click(toggle(owner, Some(id), raw_key)),
        );
    }
    if let Some(raw) = message.raw.as_ref().filter(|_| raw_expanded) {
        body = body.child(mono(cx).child(raw.to_string()));
    }
    let body = if user_message {
        body.px_3()
            .py_2()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .bg(cx.theme().background)
    } else if !matches!(message.role.as_str(), "assistant") {
        body.text_color(cx.theme().muted_foreground)
    } else {
        body
    };
    inset(
        h_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .gap_1()
            .id(SharedString::from(format!("message-{id}-{}", message.id)))
            .group(group)
            .map(|row| match (user_message, run_expanded, head) {
                (true, ..) => row.py_2(),
                (false, true, true) => row.pt_1(),
                (false, true, false) => row,
                (false, false, _) => row.py_1(),
            })
            .child(body.flex_1())
            .child(actions),
    )
}

fn blank(item: &ContentBlock) -> bool {
    matches!(item, ContentBlock::Thinking(text) | ContentBlock::Text(text) if text.trim().is_empty())
}

const MESSAGE_ACTIONS_WIDTH: Rems = Rems(3.25);

#[cfg(test)]
mod tests {
    #[cfg(feature = "runtime-qa")]
    #[gpui_kit::test]
    fn agent_prose_fills_its_column_in_every_theme(cx: &mut gpui_kit::TestAppContext) {
        use super::prose;
        use gpui_kit::{
            AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render, Styled,
            VisualTestContext, Window, component::Root, div, px,
        };
        use serde_json::json;
        use std::collections::BTreeMap;

        struct Reply;
        impl Render for Reply {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .debug_selector(|| "reply-pane".into())
                    .size_full()
                    .child(prose(div().w_full().h(px(10.)).into_any_element(), cx))
            }
        }

        let theme = |cx: &mut gpui_kit::TestAppContext, light: &str| {
            let settings = BTreeMap::from([
                ("theme_mode".to_owned(), json!("light")),
                ("theme_light".to_owned(), json!(light)),
            ]);
            cx.update(|cx| crate::ui::theme::initialize(Some(&settings), None, cx));
        };
        cx.update(gpui_kit::init);
        theme(cx, "Ink Light");
        let window = cx.add_window(|window, cx| Root::new(cx.new(|_| Reply), window, cx));
        let width = |cx: &mut gpui_kit::TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
            let mut visual = VisualTestContext::from_window(window.into(), cx);
            let prose = visual
                .debug_bounds("transcript-prose")
                .expect("prose renders");
            let pane = visual.debug_bounds("reply-pane").unwrap().size.width;
            (prose.size.width, pane)
        };

        let (ink, pane) = width(cx);
        assert_eq!(ink, pane, "Ink prose fills its column");

        theme(cx, "Delft Light");
        let (delft, pane) = width(cx);
        assert_eq!(delft, pane, "Delft prose fills its column");
    }
}
