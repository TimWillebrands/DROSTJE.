use super::*;

impl Render for IssueReader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.contains_focused(window, cx);
        let listing = self.cursor.is_some();
        let mut toolbar = h_flex()
            .flex_wrap()
            .gap_1()
            .p_1()
            .border_b_1()
            .border_color(cx.theme().border);
        if listing || !self.history.is_empty() {
            toolbar = toolbar.child(
                Button::new("issue-reader-back")
                    .small()
                    .ghost()
                    .label("Back")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.focus.focus(window, cx);
                        view.back(cx);
                    })),
            );
        }
        if !listing {
            let count = self.roots.len() + self.related().len();
            toolbar = toolbar.child(
                Button::new("issue-reader-items")
                    .small()
                    .ghost()
                    .label(format!("Items ({count})"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.focus.focus(window, cx);
                        view.items(cx);
                    })),
            );
            if self.article.is_some() {
                toolbar = toolbar.child(
                    Button::new("issue-reader-refresh")
                        .small()
                        .ghost()
                        .label("Refresh")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.focus.focus(window, cx);
                            view.load(cx);
                        })),
                );
            }
        }
        v_flex()
            .id("issue-reader")
            .debug_selector(|| "issue-reader".into())
            .key_context("List IssueReader")
            .track_focus(&self.focus)
            .size_full()
            .min_w_0()
            .min_h_0()
            .border_l_2()
            .border_color(if focused {
                cx.theme().muted_foreground
            } else {
                cx.theme().border
            })
            .on_action(
                cx.listener(|view, _: &SelectNext, w, cx| view.navigate(Motion::Line(1), w, cx)),
            )
            .on_action(
                cx.listener(|view, _: &SelectPrevious, w, cx| {
                    view.navigate(Motion::Line(-1), w, cx)
                }),
            )
            .on_action(
                cx.listener(|view, _: &SelectFirst, w, cx| view.navigate(Motion::First, w, cx)),
            )
            .on_action(
                cx.listener(|view, _: &SelectLast, w, cx| view.navigate(Motion::Last, w, cx)),
            )
            .on_action(
                cx.listener(|view, _: &SelectPageUp, w, cx| view.navigate(Motion::Page(-1), w, cx)),
            )
            .on_action(
                cx.listener(|view, _: &SelectPageDown, w, cx| {
                    view.navigate(Motion::Page(1), w, cx)
                }),
            )
            .on_action(cx.listener(|view, _: &CollapseProject, _, cx| view.back(cx)))
            .on_action(cx.listener(|view, _: &ExpandProject, _, cx| {
                if let Some(index) = view.cursor {
                    view.choose(index, cx)
                } else {
                    view.items(cx)
                }
            }))
            .on_action(cx.listener(|view, _: &Confirm, _, cx| {
                if let Some(index) = view.cursor {
                    view.choose(index, cx)
                } else {
                    view.more(cx)
                }
            }))
            .on_action(cx.listener(|view, _: &RefreshThreadIssue, _, cx| {
                if view.article.is_some() {
                    view.load(cx)
                }
            }))
            .child(toolbar)
            .child(if let Some(cursor) = self.cursor {
                self.list(cursor, focused, cx)
            } else {
                self.content(cx)
            })
    }
}

impl IssueReader {
    fn list(&self, cursor: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.roots.iter().map(|target| (target, "Thread")).chain(
            self.related()
                .iter()
                .map(|entry| (&entry.target, entry.relation.as_str())),
        );
        v_flex()
            .id("reader-items")
            .debug_selector(|| "reader-items".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .children(rows.enumerate().map(|(index, (target, relation))| {
                let scope = target.scope.as_deref().unwrap_or("Azure Boards");
                let number = target.number;
                let title = format!("#{number} {}", target.title);
                ListItem::new(SharedString::from(format!(
                    "reader-{relation}-{scope}-{number}"
                )))
                .accessibility_label(format!("{relation} {title} {scope}"))
                .selected(cursor == index)
                .border_l_2()
                .border_color(if cursor == index && focused {
                    cx.theme().muted_foreground
                } else {
                    cx.theme().border
                })
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .child(format!("{relation} · {scope}")),
                        )
                        .child(div().text_sm().child(title)),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.focus.focus(window, cx);
                    view.choose(index, cx);
                }))
            }))
            .into_any_element()
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut body = v_flex()
            .id("reader-content")
            .min_h_0()
            .min_w_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .gap_3()
            .p_3()
            .text_sm();
        let article = match &self.article {
            Some(Ok(article)) => article,
            other => {
                body = body.child(
                    div()
                        .font_semibold()
                        .child(format!("#{} {}", self.current.number, self.current.title))
                        .debug_selector({
                            let number = self.current.number;
                            move || format!("reader-item-{number}")
                        }),
                );
                return match other {
                    Some(Err(error)) => body.child(
                        div()
                            .debug_selector(|| "reader-error".into())
                            .child(Alert::error("reader-load-error", error.to_string())),
                    ),
                    _ => body.child(
                        h_flex()
                            .gap_2()
                            .child(Spinner::new().small())
                            .child("Loading issue…"),
                    ),
                }
                .into_any_element();
            }
        };
        let summary = &article.summary;
        let section = |(title, text): &(SharedString, SharedString)| {
            v_flex()
                .gap_1()
                .min_w_0()
                .border_t_1()
                .border_color(cx.theme().border)
                .pt_2()
                .child(div().font_semibold().child(title.clone()))
                .child(div().child(text.clone()))
        };
        body = body
            .debug_selector(|| "reader-article".into())
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(article.scope.web_url()),
            )
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .child(format!("#{} {}", summary.number, summary.title)),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(Tag::new().child(summary.state.clone()))
                    .child(summary.kind.clone()),
            )
            .when(!summary.assignees.is_empty(), |body| {
                body.child(format!("Assigned to {}", summary.assignees.join(", ")))
            })
            .when_some(summary.iteration.as_ref(), |body, path| {
                body.child(path.clone())
            })
            .when(!summary.labels.is_empty(), |body| {
                body.child(
                    h_flex().flex_wrap().gap_1().children(
                        summary
                            .labels
                            .iter()
                            .map(|label| Tag::new().child(label.clone())),
                    ),
                )
            })
            .children(article.sections.iter().map(section))
            .child(div().font_semibold().child("Comments"))
            .children(article.comments.iter().map(section));
        if let Some(error) = &article.comment_error {
            body = body.child(Alert::error("reader-comment-error", error.clone()));
        } else if article.comments.is_empty() && article.next.is_none() {
            body = body.child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("No comments yet"),
            );
        }
        if self.loading_comments {
            body = body.child(Spinner::new().small());
        } else if article.next.is_some() || article.comment_error.is_some() {
            body = body.child(
                Button::new("reader-more")
                    .small()
                    .label(if article.comment_error.is_some() {
                        "Retry comments"
                    } else {
                        "Load more comments"
                    })
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.focus.focus(window, cx);
                        view.more(cx)
                    })),
            );
        }
        body.into_any_element()
    }
}
