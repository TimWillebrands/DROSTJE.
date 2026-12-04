use super::*;
use gpui_kit::component::form::{field, v_form};

pub(super) struct Editor {
    original: Option<Box<Detail>>,
    kind: Entity<SelectState<Vec<String>>>,
    state: Entity<SelectState<Vec<String>>>,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    criteria: Entity<TextareaState>,
    assignees: Entity<InputState>,
    _subscription: Subscription,
}

impl IssueView {
    pub(super) fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.write_blocked(cx) {
            return;
        }
        let Some(scope) = self.scope.clone() else {
            return;
        };
        if !self.types.is_empty() {
            self.edit(true, window, cx);
            return;
        }
        self.request("Loading issue types…", Some(window), cx, move |context| {
            context.with_client(&scope, |client| Ok(Reply::Types(client.types()?)))
        });
    }

    pub(super) fn edit(&mut self, create: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.write_blocked(cx) {
            return;
        }
        let original = if create {
            None
        } else if let Some(detail) = &self.detail {
            Some(detail.clone())
        } else {
            return;
        };
        let detail = original.as_deref();
        let kinds = self
            .types
            .iter()
            .map(|kind| kind.name.clone())
            .collect::<Vec<_>>();
        let kind = select(kinds.clone(), kinds.first(), window, cx);
        let subscription =
            cx.subscribe(&kind, |_, _, _: &SelectEvent<Vec<String>>, cx| cx.notify());
        let states = detail
            .map(|detail| {
                detail
                    .workflow
                    .states
                    .iter()
                    .map(|state| state.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let title = input(
            detail.map_or("", |detail| &detail.summary.title),
            "Issue title",
            window,
            cx,
        );
        let body = textarea(detail.map_or("", |detail| &detail.body), window, cx);
        let criteria = textarea(
            detail
                .and_then(|detail| detail.acceptance_criteria.as_deref())
                .unwrap_or_default(),
            window,
            cx,
        );
        let assignees = input(
            &detail.map_or_else(String::new, |detail| detail.summary.assignees.join(", ")),
            "Unassigned",
            window,
            cx,
        );
        self.editor = Some(Editor {
            state: select(
                states,
                detail.map(|detail| &detail.summary.state),
                window,
                cx,
            ),
            original,
            title: title.clone(),
            description: body,
            criteria,
            assignees,
            kind,
            _subscription: subscription,
        });
        self.notice = None;
        self.error = None;
        title.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.write_blocked(cx) {
            return;
        }
        let (Some(editor), Some(scope)) = (&self.editor, self.scope.clone()) else {
            return;
        };
        if has_marked_text(&editor.title, window, cx)
            || has_marked_text(&editor.description, window, cx)
            || has_marked_text(&editor.criteria, window, cx)
            || has_marked_text(&editor.assignees, window, cx)
        {
            return;
        }
        let title = editor.title.read(cx).value().trim().to_owned();
        let body = editor.description.read(cx).value().to_string();
        let criteria = editor.criteria.read(cx).value().to_string();
        let mut assignees = Vec::new();
        for login in editor
            .assignees
            .read(cx)
            .value()
            .split(',')
            .map(str::trim)
            .filter(|login| !login.is_empty())
        {
            if !assignees
                .iter()
                .any(|old: &String| old.eq_ignore_ascii_case(login))
            {
                assignees.push(login.to_owned());
            }
        }
        let original = editor.original.clone();
        let state = editor.state.read(cx).selected_value().cloned();
        let Some(kind) = editor.workflow(&self.types, cx).cloned() else {
            self.error = Some("Choose a work-item type.".into());
            cx.notify();
            return;
        };
        let changes = match &original {
            Some(detail) => Changes {
                title: (title != detail.summary.title).then_some(title),
                body: (body != detail.body).then_some(body),
                acceptance_criteria: detail
                    .acceptance_criteria
                    .as_ref()
                    .filter(|old| **old != criteria)
                    .map(|_| criteria),
                assignees: (assignees != detail.summary.assignees).then_some(assignees),
                state: state.filter(|state| *state != detail.summary.state),
            },
            None => Changes {
                title: Some(title),
                body: (!body.is_empty()).then_some(body),
                acceptance_criteria: (kind.acceptance_criteria && !criteria.is_empty())
                    .then_some(criteria),
                assignees: (!assignees.is_empty()).then_some(assignees),
                state: None,
            },
        };
        if changes.title.is_none()
            && changes.body.is_none()
            && changes.acceptance_criteria.is_none()
            && changes.assignees.is_none()
            && changes.state.is_none()
        {
            self.editor = None;
            self.list_focus.focus(window, cx);
            cx.notify();
            return;
        }
        self.request("Saving issue…", Some(window), cx, move |context| {
            context.with_client(&scope, |client| {
                let saved = if let Some(detail) = original.as_deref() {
                    client.update(detail, &changes)?
                } else {
                    client.create(&kind, &changes)?
                };
                let detail = client.detail(saved.summary.number).map(Box::new);
                Ok(Reply::Saved(saved, original.is_none(), detail))
            })
        });
    }

    pub(super) fn render_editor(
        &self,
        editor: &Editor,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled = self.write_blocked(cx);
        let azure = self
            .scope
            .as_ref()
            .is_some_and(|scope| scope.provider() == Provider::AzureDevOps);
        let mut form = v_form();
        if editor.original.is_none() && azure {
            form = form.child(
                field()
                    .label("Work-item type")
                    .child(Select::new(&editor.kind).disabled(disabled)),
            );
        }
        form = form.child(
            field()
                .label("Title")
                .required(true)
                .child(Input::new(&editor.title).disabled(disabled)),
        );
        if let Some(detail) = &editor.original
            && !detail.workflow.states.is_empty()
        {
            form = form.child(
                field()
                    .label("State")
                    .child(Select::new(&editor.state).disabled(disabled)),
            );
        }
        form = form.child(
            field()
                .label(if azure {
                    "Description (plain text)"
                } else {
                    "Description (Markdown)"
                })
                .child(
                    Textarea::new(&editor.description)
                        .h(window.rem_size() * 6.)
                        .disabled(disabled),
                ),
        );
        if editor
            .workflow(&self.types, cx)
            .is_some_and(|kind| kind.acceptance_criteria)
        {
            form = form.child(
                field().label("Acceptance criteria (plain text)").child(
                    Textarea::new(&editor.criteria)
                        .h(window.rem_size() * 4.)
                        .disabled(disabled),
                ),
            );
        }
        form = form.child(
            field()
                .label(if azure {
                    "Assignee (Azure account email)"
                } else {
                    "Assignees (GitHub logins, comma-separated)"
                })
                .child(Input::new(&editor.assignees).disabled(disabled)),
        );
        v_flex()
            .id("issue-editor")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_3()
            .pr_2()
            .child(form)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("save-issue")
                            .label(if editor.original.is_some() {
                                "Save changes"
                            } else {
                                "Create issue"
                            })
                            .primary()
                            .disabled(disabled)
                            .on_click(cx.listener(|view, _, window, cx| view.save(window, cx))),
                    )
                    .child(
                        Button::new("cancel-issue-editor")
                            .label("Cancel")
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.editor = None;
                                view.error = None;
                                view.list_focus.focus(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Editor {
    fn workflow<'a>(&'a self, types: &'a [WorkItemType], cx: &App) -> Option<&'a WorkItemType> {
        if let Some(detail) = &self.original {
            return Some(&detail.workflow);
        }
        let selected = self.kind.read(cx).selected_value()?;
        types.iter().find(|kind| &kind.name == selected)
    }
}

fn select(
    values: Vec<String>,
    initial: Option<&String>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectState<Vec<String>>> {
    cx.new(|cx| {
        let mut state = SelectState::new(values, None, window, cx);
        if let Some(initial) = initial {
            state.set_selected_value(initial, window, cx);
        }
        state
    })
}
