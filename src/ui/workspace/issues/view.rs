use super::*;
use gpui_kit::component::{
    alert::Alert,
    form::{field, v_form},
    list::ListItem,
    spinner::Spinner,
    tag::Tag,
};

impl Render for IssueView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height =
            (window.viewport_size().height - window.rem_size() * 10.).min(window.rem_size() * 38.);
        let busy = self.busy.is_some();
        let blocked = self.app.read(cx).issue_change_reason(self.context.project);
        let scope = self.scope.as_ref();
        let scope_line = scope.map_or_else(
            || "No tracker detected".into(),
            |scope| format!("{} · {}", scope.provider().name(), scope.web_url()),
        );
        let mut root =
            v_flex()
                .id("issue-view")
                .debug_selector(|| "issue-view".into())
                .gap_3()
                .h(height)
                .min_w_0()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(scope_line),
                        )
                        .when(self.binding.is_none(), |row| {
                            row.child(
                                Button::new("change-tracker")
                                    .label("Change tracker…")
                                    .debug_selector(|| "change-tracker".into())
                                    .small()
                                    .disabled(busy || blocked.is_some() || self.editor.is_some())
                                    .tooltip(blocked.clone().unwrap_or_else(|| {
                                        "Choose where this Project tracks issues".into()
                                    }))
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.change_scope(window, cx)
                                    })),
                            )
                        }),
                );
        if let Some(status) = self.busy {
            root = root.child(
                h_flex()
                    .gap_2()
                    .child(Spinner::new().xsmall())
                    .child(status),
            );
        }
        if let Some(error) = &self.error {
            root = root.child(
                div()
                    .id("issue-error-message")
                    .debug_selector(|| "issue-error-message".into())
                    .child(Alert::error("issue-error", error.clone())),
            );
        }
        if let Some(notice) = &self.notice {
            root = root.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(notice.clone()),
            );
        }
        if let Some(binding) = &self.binding {
            return root.child(v_form().child(field().label("Tracker URL").description("Enter https://github.com/owner/repository or https://dev.azure.com/organization/project. Leave blank to use the Git origin.").child(Input::new(&binding.address).disabled(busy)))
                    .child(field().label("Azure Boards team (optional)").description("Controls which sprints are shown for Azure Boards. Leave blank to use the project’s default team.").child(Input::new(&binding.team).disabled(busy))))
                .child(h_flex().gap_2().child(Button::new("save-tracker").primary().label("Save tracker").disabled(busy).on_click(cx.listener(|view, _, window, cx| view.save_scope(window, cx))))
                    .child(Button::new("cancel-tracker").label("Cancel").disabled(busy).on_click(cx.listener(|view, _, window, cx| { view.binding = None; view.error = None; view.search.update(cx, |input, cx| input.focus(window, cx)); cx.notify(); }))));
        }
        if scope.is_none() {
            if !busy {
                root = root.child(div().child("Choose a GitHub repository or an Azure DevOps project to manage its issues here."));
            }
            return root;
        }
        if let Some(editor) = &self.editor {
            return root.child(self.render_editor(editor, window, cx));
        }
        let provider = scope.map(Scope::provider);
        root.child(
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.search).disabled(busy)),
                )
                .child(
                    div()
                        .w(window.rem_size() * 8.)
                        .child(Input::new(&self.state_filter).disabled(busy)),
                )
                .child(
                    div()
                        .w(window.rem_size() * 10.)
                        .child(Input::new(&self.assignee).disabled(busy)),
                )
                .child(
                    Button::new("search-issues")
                        .label("Search")
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, window, cx| view.search(window, cx))),
                )
                .child(
                    Button::new("new-issue")
                        .label(if provider == Some(Provider::AzureDevOps) {
                            "New work item…"
                        } else {
                            "New issue…"
                        })
                        .primary()
                        .disabled(busy || blocked.is_some())
                        .tooltip(
                            blocked
                                .clone()
                                .unwrap_or_else(|| "Create an issue in this tracker".into()),
                        )
                        .on_click(cx.listener(|view, _, window, cx| view.create(window, cx))),
                ),
        )
        .when(provider == Some(Provider::AzureDevOps), |root| {
            root.child(self.render_sprints(busy, window, cx))
        })
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .items_stretch()
                .gap_3()
                .child(self.render_list(busy, window, cx))
                .child(self.render_detail(busy, blocked, window, cx)),
        )
    }
}

impl IssueView {
    fn render_list(&self, busy: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.list_focus.is_focused(window);
        v_flex()
            .w_1_3()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .pr_2()
            .child(
                v_flex()
                    .id("issue-list")
                    .debug_selector(|| "issue-list".into())
                    .key_context("List IssueList")
                    .track_focus(&self.list_focus)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .on_action(cx.listener(|view, _: &SelectNext, _, cx| {
                        view.move_cursor(Motion::Line(1), cx)
                    }))
                    .on_action(cx.listener(|view, _: &SelectPrevious, _, cx| {
                        view.move_cursor(Motion::Line(-1), cx)
                    }))
                    .on_action(cx.listener(|view, _: &SelectFirst, _, cx| {
                        view.move_cursor(Motion::First, cx)
                    }))
                    .on_action(
                        cx.listener(|view, _: &SelectLast, _, cx| {
                            view.move_cursor(Motion::Last, cx)
                        }),
                    )
                    .on_action(cx.listener(|view, _: &SelectPageUp, _, cx| {
                        view.move_cursor(Motion::Page(-1), cx)
                    }))
                    .on_action(cx.listener(|view, _: &SelectPageDown, _, cx| {
                        view.move_cursor(Motion::Page(1), cx)
                    }))
                    .on_action(cx.listener(|view, _: &Confirm, window, cx| {
                        if let Some(row) = view.rows.get(view.cursor) {
                            view.open(row.number, window, cx);
                        }
                    }))
                    .when(self.rows.is_empty() && !busy, |list| {
                        list.child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(if self.error.is_some() {
                                    "No results loaded"
                                } else {
                                    "No matching issues"
                                }),
                        )
                    })
                    .children(self.rows.iter().enumerate().map(|(index, summary)| {
                        let number = summary.number;
                        let cursor = focused && self.cursor == index;
                        let iteration = summary
                            .iteration
                            .as_deref()
                            .and_then(|path| path.rsplit_once('\\').map(|(_, sprint)| sprint));
                        ListItem::new(SharedString::from(format!("issue-{number}")))
                            .accessibility_label(format!(
                                "#{number} {} — {}{}",
                                summary.title,
                                summary.state,
                                iteration.map_or_else(String::new, |sprint| format!(", {sprint}"))
                            ))
                            .selected(self.selected == Some(number))
                            .disabled(busy)
                            .border_l_2()
                            .border_color(if cursor {
                                cx.theme().muted_foreground
                            } else {
                                cx.theme().border
                            })
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(format!("#{number} · {}", summary.state)),
                                    )
                                    .child(div().text_sm().truncate().child(summary.title.clone()))
                                    .children(iteration.map(|sprint| {
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(sprint.to_owned())
                                    })),
                            )
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.list_focus.focus(window, cx);
                                view.open(number, window, cx);
                            }))
                    })),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        Button::new("refresh-issues")
                            .label("Refresh")
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| view.load_more(false, cx))),
                    )
                    .when(self.next.is_some(), |row| {
                        row.child(
                            Button::new("more-issues")
                                .label("Load more")
                                .small()
                                .disabled(busy)
                                .on_click(cx.listener(|view, _, _, cx| view.load_more(true, cx))),
                        )
                    }),
            )
    }

    fn render_detail(
        &self,
        busy: bool,
        blocked: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = v_flex()
            .id("issue-details")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .gap_3()
            .pr_2();
        let (Some(scope), Some(detail)) = (&self.scope, &self.detail) else {
            if let Some(number) = self.selected {
                return content
                    .child(
                        Button::new("retry-issue-detail")
                            .label(format!("Reload issue #{number}"))
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.open(number, window, cx)
                            })),
                    )
                    .into_any_element();
            }
            return content
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Select an issue to see its details."),
                )
                .into_any_element();
        };
        let item = &detail.summary;
        let number = item.number;
        let url = scope.item_url(number);
        let label = format!("Open on {}", scope.provider().name());
        let readonly = busy || blocked.is_some();
        let reason = blocked
            .as_deref()
            .unwrap_or("Wait for the current request to finish.");
        let mut content = content
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(format!("#{} · {}", number, item.kind))
                    .child(Tag::new().child(item.state.clone())),
            )
            .child(div().text_lg().font_semibold().child(item.title.clone()))
            .children(item.iteration.as_ref().map(|path| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Iteration: {path}"))
            }))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("open-provider-issue")
                            .label(label)
                            .small()
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .child(
                        Button::new("reload-issue")
                            .label("Reload issue")
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.open(number, window, cx)
                            })),
                    )
                    .child(
                        Button::new("edit-issue")
                            .label("Edit issue…")
                            .small()
                            .disabled(readonly)
                            .tooltip(
                                if readonly {
                                    reason
                                } else {
                                    "Edit the title, description, state or assignees"
                                }
                                .to_owned(),
                            )
                            .on_click(
                                cx.listener(|view, _, window, cx| view.edit(false, window, cx)),
                            ),
                    ),
            );
        if let Some(reason) = blocked.as_deref() {
            content = content.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(reason.to_owned()),
            );
        }
        content = content
            .child(div().text_sm().child(format!(
                "Assignees: {}",
                if item.assignees.is_empty() {
                    "Unassigned".into()
                } else {
                    item.assignees.join(", ")
                }
            )))
            .when(!item.labels.is_empty(), |body| {
                body.child(
                    h_flex().gap_1().flex_wrap().children(
                        item.labels
                            .iter()
                            .map(|label| Tag::new().child(label.clone())),
                    ),
                )
            })
            .child(section(
                "Description",
                if detail.body.is_empty() {
                    "No description"
                } else {
                    &detail.body
                },
                cx,
            ));
        if let Some(criteria) = &detail.acceptance_criteria {
            content = content.child(section(
                "Acceptance criteria",
                if criteria.is_empty() {
                    "No acceptance criteria"
                } else {
                    criteria
                },
                cx,
            ));
        }
        content = content
            .child(self.render_links(readonly, reason, cx))
            .child(div().font_semibold().child("Comments"));
        match &detail.comments {
            Ok(page) => {
                if page.items.is_empty() {
                    content = content.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("No comments yet"),
                    );
                }
                for comment in &page.items {
                    let header = format!("{} · {}", comment.author, comment.created);
                    content = content.child(section(&header, &comment.body, cx));
                }
                if page.next.is_some() {
                    content = content.child(
                        Button::new("more-issue-comments")
                            .label("Load more comments")
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| view.comments(true, cx))),
                    );
                }
            }
            Err(error) => {
                content = content
                    .child(Alert::error("comments-error", error.to_string()))
                    .child(
                        Button::new("retry-comments")
                            .label("Retry comments")
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| view.comments(false, cx))),
                    );
            }
        }
        content
            .child(
                v_form().child(
                    field().label("Write a comment").child(
                        Textarea::new(&self.comment)
                            .h(window.rem_size() * 5.)
                            .disabled(readonly),
                    ),
                ),
            )
            .child(
                Button::new("post-issue-comment")
                    .label("Post comment")
                    .small()
                    .disabled(readonly)
                    .tooltip(
                        if readonly {
                            reason
                        } else {
                            "Post this comment to the tracker"
                        }
                        .to_owned(),
                    )
                    .on_click(cx.listener(|view, _, window, cx| view.post_comment(window, cx))),
            )
            .into_any_element()
    }

    fn render_links(&self, readonly: bool, reason: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(link) = self.issue_link() else {
            return div().into_any_element();
        };
        let app = self.app.read(cx);
        let mut group = v_flex()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_2()
            .child(div().font_semibold().child("Linked Threads"));
        let linked = app.snapshot.threads.iter().filter(|thread| {
            thread.project_id == self.context.project
                && app.thread_in_active_space(thread.id)
                && thread.issues.iter().any(|old| same_issue(old, &link))
        });
        for thread in linked {
            let id = thread.id;
            group = group.child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new(SharedString::from(format!("open-linked-thread-{id}")))
                            .label(thread.title.clone())
                            .small()
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.go_to_thread(id, window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("unlink-issue-{id}")))
                            .label("Unlink")
                            .small()
                            .disabled(readonly || thread.archived)
                            .tooltip(
                                if thread.archived {
                                    "Archived Threads are read-only."
                                } else if readonly {
                                    reason
                                } else {
                                    "Remove this Thread link"
                                }
                                .to_owned(),
                            )
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.link_thread(id, false, cx)),
                            ),
                    ),
            );
        }
        group = group.child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("issue-new-conversation")
                        .label("New Conversation from Issue")
                        .small()
                        .disabled(readonly)
                        .tooltip(
                            if readonly {
                                reason
                            } else {
                                "Open a linked Conversation with an unsent Draft"
                            }
                            .to_owned(),
                        )
                        .on_click(
                            cx.listener(|view, _, window, cx| view.start_conversation(window, cx)),
                        ),
                )
                .when(self.picker.is_none(), |row| {
                    row.child(
                        Button::new("issue-pick-thread")
                            .label("Link to Thread…")
                            .small()
                            .disabled(readonly)
                            .tooltip(
                                if readonly {
                                    reason
                                } else {
                                    "Choose an existing Thread in this Space"
                                }
                                .to_owned(),
                            )
                            .on_click(
                                cx.listener(|view, _, window, cx| view.pick_thread(window, cx)),
                            ),
                    )
                }),
        );
        if let Some(picker) = &self.picker {
            group = group.child(
                h_flex()
                    .gap_2()
                    .child(
                        Select::new(picker)
                            .placeholder("Choose a Thread")
                            .disabled(readonly),
                    )
                    .child(
                        Button::new("link-issue")
                            .label("Link")
                            .small()
                            .disabled(readonly)
                            .on_click(cx.listener(|view, _, _, cx| {
                                let id = view
                                    .picker
                                    .as_ref()
                                    .and_then(|picker| picker.read(cx).selected_value().copied());
                                if let Some(id) = id {
                                    view.link_thread(id, true, cx);
                                } else {
                                    view.error = Some("Choose a Thread first.".into());
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("cancel-issue-picker")
                            .label("Cancel")
                            .small()
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.picker = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        group.into_any_element()
    }
}

fn section(title: &str, body: &str, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .min_w_0()
        .border_t_1()
        .border_color(cx.theme().border)
        .pt_2()
        .child(div().text_sm().font_semibold().child(title.to_owned()))
        .child(div().text_sm().child(body.to_owned()))
}
