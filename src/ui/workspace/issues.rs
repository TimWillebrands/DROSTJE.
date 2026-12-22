mod form;
mod reader;
pub(super) use reader::IssueReader;
mod sprints;
mod view;

use super::*;
use crate::{
    app::IssueContext,
    model::IssueLink,
    tracker::{
        TrackerError,
        issues::{
            Changes, Comment, Detail, Page, Provider, Query, Scope, SprintFilter, Summary,
            WorkItemType,
        },
    },
};
use anyhow::Context as _;
use gpui_kit::component::{
    Disableable, StyledExt,
    input::{Input, Textarea, TextareaState},
    searchable_list::SearchableListItem,
    select::{Select, SelectEvent, SelectState},
};

impl Workspace {
    pub(super) fn open_issues(
        &mut self,
        linked: Option<IssueLink>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss(window, cx);
        if self.navigation_blocked(window, cx) {
            return;
        }
        let Some(context) = self.state.read(cx).issue_context() else {
            return;
        };
        let title = format!("Issues — {}", context.name);
        let owner = cx.entity().downgrade();
        let app = self.state.clone();
        let content = cx.new(|cx| IssueView::new(owner, app, context, linked, window, cx));
        window.open_dialog(cx, move |dialog, window, _| {
            let width = (window.rem_size() * 65.)
                .min(window.viewport_size().width - window.rem_size() * 2.);
            let cancel = content.clone();
            let confirm = content.clone();
            dialog
                .title(title.clone())
                .width(width)
                .overlay_closable(false)
                .child(content.clone())
                .on_cancel(move |_, _, cx| cancel.read(cx).busy.is_none())
                .on_ok(move |_, window, cx| {
                    confirm.update(cx, |view, cx| {
                        if view.busy.is_some() {
                            return;
                        }
                        if view.binding.is_some() {
                            view.save_scope(window, cx);
                        } else if view.editor.is_some() {
                            view.save(window, cx);
                        }
                    });
                    false
                })
        });
    }
}

enum Reply {
    Loaded(Option<Scope>, Result<Page<Summary>, TrackerError>),
    List {
        page: Page<Summary>,
        append: bool,
        sprints: SprintFilter,
        sprint_note: Option<String>,
    },
    Detail(Box<Detail>),
    Types(Vec<WorkItemType>),
    Comments(Page<Comment>, bool),
    Saved(
        crate::tracker::issues::SavedIssue,
        bool,
        Result<Box<Detail>, TrackerError>,
    ),
    Commented(Result<Page<Comment>, TrackerError>),
}

#[derive(Clone)]
struct ThreadChoice {
    id: ThreadId,
    title: SharedString,
}

struct TrackerFields {
    address: Entity<InputState>,
    team: Entity<InputState>,
}

impl SearchableListItem for ThreadChoice {
    type Value = ThreadId;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &Self::Value {
        &self.id
    }
}

struct IssueView {
    owner: WeakEntity<Workspace>,
    app: Entity<AppState>,
    context: IssueContext,
    scope: Option<Scope>,
    search: Entity<InputState>,
    state_filter: Entity<InputState>,
    assignee: Entity<InputState>,
    query: Query,
    rows: Vec<Summary>,
    next: Option<String>,
    cursor: usize,
    selected: Option<u64>,
    detail: Option<Box<Detail>>,
    list_focus: FocusHandle,
    list_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
    busy: Option<&'static str>,
    error: Option<String>,
    notice: Option<String>,
    binding: Option<TrackerFields>,
    sprints: sprints::SprintPicker,
    comment: Entity<TextareaState>,
    editor: Option<form::Editor>,
    picker: Option<Entity<SelectState<Vec<ThreadChoice>>>>,
    types: Vec<WorkItemType>,
    _subscriptions: Vec<Subscription>,
}

impl IssueView {
    fn new(
        owner: WeakEntity<Workspace>,
        app: Entity<AppState>,
        context: IssueContext,
        linked: Option<IssueLink>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = input("", "Search issues…", window, cx);
        let state_filter = input("", "Filter by state", window, cx);
        let assignee = input("", "Any assignee (or @me)", window, cx);
        let mut subscriptions: Vec<_> = [&search, &state_filter, &assignee]
            .into_iter()
            .map(|field| {
                cx.subscribe_in(field, window, |view, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        view.search(window, cx);
                    }
                })
            })
            .collect();
        subscriptions.push(cx.observe(&app, |_, _, cx| cx.notify()));
        let mut view = Self {
            owner,
            app,
            context,
            scope: None,
            search,
            state_filter,
            assignee,
            query: Query::default(),
            rows: Vec::new(),
            next: None,
            cursor: 0,
            selected: None,
            detail: None,
            list_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            list_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            busy: None,
            error: None,
            notice: None,
            binding: None,
            sprints: sprints::SprintPicker::new(window, cx),
            comment: textarea("", window, cx),
            editor: None,
            picker: None,
            types: Vec::new(),
            _subscriptions: subscriptions,
        };
        if let Some((scope, number)) =
            linked.and_then(|link| Scope::from_url(&link.scope).map(|scope| (scope, link.number)))
        {
            view.scope = Some(scope);
            view.load_sprint_choices(window, cx);
            view.open(number, window, cx);
        } else {
            view.discover(window, cx);
        }
        view
    }

    fn request(
        &mut self,
        status: &'static str,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
        work: impl FnOnce(IssueContext) -> Result<Reply, TrackerError> + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(status);
        self.error = None;
        let context = self.context.clone();
        let task = smol::unblock(move || work(context));
        if let Some(window) = window {
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                let _ =
                    this.update_in(cx, |view, window, cx| view.finish(result, Some(window), cx));
            })
            .detach();
        } else {
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |view, cx| view.finish(result, None, cx));
            })
            .detach();
        }
        cx.notify();
    }

    fn finish(
        &mut self,
        result: Result<Reply, TrackerError>,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        match result {
            Ok(Reply::Loaded(scope, page)) => {
                self.scope = scope;
                match page {
                    Ok(page) => self.set_page(page, false),
                    Err(error) => self.error = Some(error.to_string()),
                }
                if let Some(window) = window.as_deref_mut() {
                    self.load_sprint_choices(window, cx);
                }
            }
            Ok(Reply::List {
                page,
                append,
                sprints,
                sprint_note,
            }) => {
                if !append {
                    self.sprints.note = sprint_note;
                    self.query.sprints = sprints;
                }
                self.set_page(page, append);
            }
            Ok(Reply::Detail(issue)) => self.detail = Some(issue),
            Ok(Reply::Types(types)) => {
                self.types = types;
                if self.types.is_empty() {
                    self.error = Some("No work-item types are available in this Project.".into());
                } else if let Some(window) = window.as_deref_mut() {
                    self.edit(true, window, cx);
                }
            }
            Ok(Reply::Comments(page, append)) => self.set_comments(Ok(page), append),
            Ok(Reply::Saved(saved, created, detail)) => {
                let summary = saved.summary;
                let number = summary.number;
                if let Some(row) = self.rows.iter_mut().find(|row| row.number == number) {
                    *row = summary;
                } else if self.query.text.is_empty()
                    && self.query.state.is_empty()
                    && self.query.assignee.is_empty()
                    && self.sprints.mode.is_all()
                {
                    self.rows.insert(0, summary);
                    self.cursor = 0;
                }
                self.selected = Some(number);
                self.editor = None;
                self.notice = Some(format!(
                    "{} #{}",
                    if created { "Created" } else { "Saved" },
                    number
                ));
                match detail {
                    Ok(detail) => self.detail = Some(detail),
                    Err(error) => {
                        self.detail = None;
                        self.error = Some(format!("Could not reload #{number}: {error}"));
                    }
                }
                if let Some(warning) = saved.warning {
                    self.notice = Some(warning);
                }
                if let Some(window) = window.as_deref_mut() {
                    self.list_focus.focus(window, cx);
                }
            }
            Ok(Reply::Commented(comments)) => {
                self.set_comments(comments, false);
                if let Some(window) = window {
                    self.comment
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                self.notice = Some("Comment posted".into());
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }

    fn set_page(&mut self, page: Page<Summary>, append: bool) {
        if append {
            for row in page.items {
                if !self
                    .rows
                    .iter()
                    .any(|existing| existing.number == row.number)
                {
                    self.rows.push(row);
                }
            }
        } else {
            self.rows = page.items;
            self.cursor = self
                .selected
                .and_then(|selected| self.rows.iter().position(|row| row.number == selected))
                .unwrap_or_default();
            self.list_scroll
                .set_offset(point(Pixels::ZERO, Pixels::ZERO));
        }
        self.next = page.next;
    }

    fn set_comments(&mut self, page: Result<Page<Comment>, TrackerError>, append: bool) {
        if let Some(detail) = &mut self.detail {
            if append && let (Ok(current), Ok(page)) = (&mut detail.comments, &page) {
                current.items.extend(page.items.iter().cloned());
                current.next.clone_from(&page.next);
            } else {
                detail.comments = page;
            }
        }
    }

    fn discover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query.clone();
        self.request(
            "Finding the Project tracker…",
            Some(window),
            cx,
            move |context| {
                let scope = context.scope()?;
                let page = scope.as_ref().map_or_else(
                    || {
                        Ok(Page {
                            items: Vec::new(),
                            next: None,
                        })
                    },
                    |scope| context.with_client(scope, |client| client.list(&query, None)),
                );
                Ok(Reply::Loaded(scope, page))
            },
        );
    }

    fn change_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.comment.read(cx).value().trim().is_empty() {
            self.error = Some("Post or clear your comment before changing trackers.".into());
            cx.notify();
            return;
        }
        let field = input(
            self.context.binding.as_deref().unwrap_or_default(),
            "Use the Git origin",
            window,
            cx,
        );
        field.update(cx, |input, cx| input.focus(window, cx));
        self.binding = Some(TrackerFields {
            address: field,
            team: input(
                self.context
                    .azure_sprint_team
                    .as_deref()
                    .unwrap_or_default(),
                "Use the project’s default team",
                window,
                cx,
            ),
        });
        self.error = None;
        cx.notify();
    }

    fn save_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = &self.binding else {
            return;
        };
        if has_marked_text(&field.address, window, cx) || has_marked_text(&field.team, window, cx) {
            return;
        }
        let value = field.address.read(cx).value();
        let team = field.team.read(cx).value();
        let result = self.app.update(cx, |app, cx| {
            app.set_issue_scope(self.context.project, value.trim(), &team)?;
            cx.notify();
            app.issue_context().context("Select a Project")
        });
        match result {
            Ok(context) => {
                self.context = context;
                self.binding = None;
                self.scope = None;
                self.rows.clear();
                self.types.clear();
                self.next = None;
                self.detail = None;
                self.selected = None;
                self.query = Query::default();
                self.sprints.reset(window, cx);
                for field in [&self.search, &self.state_filter, &self.assignee] {
                    field.update(cx, |input, cx| input.set_value("", window, cx));
                }
                self.search.update(cx, |input, cx| input.focus(window, cx));
                self.discover(window, cx);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.editor.is_some() || self.binding.is_some() {
            return;
        }
        let get = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let mut state = get(&self.state_filter);
        if self
            .scope
            .as_ref()
            .is_some_and(|scope| scope.provider() == Provider::GitHub)
        {
            state.make_ascii_lowercase();
        }
        self.query.text = get(&self.search);
        self.query.state = state;
        self.query.assignee = get(&self.assignee);
        self.next = None;
        self.load_more(false, cx);
        self.list_focus.focus(window, cx);
    }

    fn load_more(&mut self, append: bool, cx: &mut Context<Self>) {
        let Some(scope) = self.scope.clone() else {
            return;
        };
        let cursor = if append {
            let Some(cursor) = self.next.clone() else {
                return;
            };
            Some(cursor)
        } else {
            None
        };
        let mut query = self.query.clone();
        let sprint = self.sprints.mode.clone();
        self.request("Loading issues…", None, cx, move |context| {
            context.with_client(&scope, |client| {
                let mut sprint_note = None;
                if !append {
                    (query.sprints, sprint_note) =
                        sprint.resolve(&client, context.azure_sprint_team.as_deref())?;
                }
                Ok(Reply::List {
                    page: client.list(&query, cursor.as_deref())?,
                    append,
                    sprints: query.sprints,
                    sprint_note,
                })
            })
        });
    }

    fn open(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.editor.is_some() {
            return;
        }
        let Some(scope) = self.scope.clone() else {
            return;
        };
        if let Some(index) = self.rows.iter().position(|row| row.number == number) {
            self.cursor = index;
        }
        if self.selected != Some(number) {
            if !self.comment.read(cx).value().trim().is_empty() {
                self.error =
                    Some("Post or clear your comment before opening another issue.".into());
                cx.notify();
                return;
            }
            self.detail = None;
            self.picker = None;
            self.notice = None;
            self.detail_scroll
                .set_offset(point(Pixels::ZERO, Pixels::ZERO));
        }
        self.selected = Some(number);
        self.request("Loading issue…", Some(window), cx, move |context| {
            context.with_client(&scope, |client| {
                Ok(Reply::Detail(Box::new(client.detail(number)?)))
            })
        });
    }

    fn comments(&mut self, append: bool, cx: &mut Context<Self>) {
        let (Some(scope), Some(detail)) = (self.scope.clone(), &self.detail) else {
            return;
        };
        let number = detail.summary.number;
        let cursor = detail
            .comments
            .as_ref()
            .ok()
            .and_then(|page| page.next.clone())
            .filter(|_| append);
        self.request("Loading comments…", None, cx, move |context| {
            context.with_client(&scope, |client| {
                Ok(Reply::Comments(
                    client.comments(number, cursor.as_deref())?,
                    append,
                ))
            })
        });
    }

    fn post_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.write_blocked(cx) || has_marked_text(&self.comment, window, cx) {
            return;
        }
        let (Some(scope), Some(detail)) = (self.scope.clone(), &self.detail) else {
            return;
        };
        let number = detail.summary.number;
        let body = self.comment.read(cx).value().to_string();
        self.request("Posting comment…", Some(window), cx, move |context| {
            context.with_client(&scope, |client| {
                client.comment(number, &body)?;
                Ok(Reply::Commented(client.comments(number, None)))
            })
        });
    }

    fn write_blocked(&self, cx: &App) -> bool {
        self.busy.is_some()
            || self
                .app
                .read(cx)
                .issue_change_reason(self.context.project)
                .is_some()
    }

    fn move_cursor(&mut self, motion: Motion, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        self.cursor = match motion {
            Motion::First => 0,
            Motion::Last => last,
            Motion::Line(delta) => self.cursor.saturating_add_signed(delta).min(last),
            Motion::Page(delta) => self.cursor.saturating_add_signed(delta * 6).min(last),
        };
        self.list_scroll.scroll_to_item(self.cursor);
        cx.notify();
    }

    fn issue_link(&self) -> Option<IssueLink> {
        let summary = &self.detail.as_ref()?.summary;
        Some(IssueLink {
            scope: self.scope.as_ref()?.web_url(),
            number: summary.number,
            title: summary.title.clone(),
        })
    }

    fn pick_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.issue_link() else {
            return;
        };
        let app = self.app.read(cx);
        let choices = app
            .snapshot
            .threads
            .iter()
            .filter(|thread| {
                thread.project_id == self.context.project
                    && !thread.archived
                    && app.thread_in_active_space(thread.id)
                    && !thread.issues.iter().any(|old| same_issue(old, &link))
            })
            .map(|thread| ThreadChoice {
                id: thread.id,
                title: thread.title.clone().into(),
            })
            .collect::<Vec<_>>();
        if choices.is_empty() {
            self.error = Some("No unlinked Threads in this Project and Space.".into());
            cx.notify();
            return;
        }
        self.picker = Some(cx.new(|cx| SelectState::new(choices, None, window, cx)));
        cx.notify();
    }

    fn link_thread(&mut self, id: ThreadId, linked: bool, cx: &mut Context<Self>) {
        let Some(link) = self.issue_link() else {
            return;
        };
        match self.app.update(cx, |app, cx| {
            app.set_thread_issue(self.context.project, id, link, linked)?;
            cx.notify();
            Ok::<_, anyhow::Error>(())
        }) {
            Ok(()) => {
                self.picker = None;
                self.error = None;
                self.notice = Some(
                    if linked {
                        "Issue linked"
                    } else {
                        "Issue unlinked"
                    }
                    .into(),
                );
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }

    fn go_to_thread(&mut self, id: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = self.owner.update(cx, |workspace, cx| {
            if workspace.navigation_blocked_except_dialog(window, cx) {
                return;
            }
            window.close_dialog(cx);
            workspace.state.update(cx, |app, cx| {
                app.select_thread(id);
                cx.notify();
            });
            workspace.focus_region(Region::Thread, window, cx);
        }) {
            self.error = Some(error.to_string());
            cx.notify();
        }
    }

    fn start_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(scope), Some(detail)) = (&self.scope, &self.detail) else {
            return;
        };
        let project = self.context.project;
        let result = self.owner.update(cx, |workspace, cx| {
            if workspace.navigation_blocked_except_dialog(window, cx) {
                return Ok(());
            }
            workspace.state.update(cx, |app, cx| {
                app.new_conversation_from_issue(project, scope, detail)?;
                cx.notify();
                Ok::<_, anyhow::Error>(())
            })?;
            window.close_dialog(cx);
            workspace.focus_region(Region::Thread, window, cx);
            Ok(())
        });
        if let Err(error) = result.and_then(|result| result) {
            self.error = Some(error.to_string());
            cx.notify();
        }
    }
}

fn same_issue(a: &IssueLink, b: &IssueLink) -> bool {
    a.number == b.number && a.scope.eq_ignore_ascii_case(&b.scope)
}

fn input(
    value: &str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(placeholder);
        input.set_value(value.to_owned(), window, cx);
        input
    })
}

fn textarea(value: &str, window: &mut Window, cx: &mut App) -> Entity<TextareaState> {
    cx.new(|cx| {
        let mut input = TextareaState::new(window, cx);
        input.set_value(value.to_owned(), window, cx);
        input
    })
}

fn has_marked_text<T: EntityInputHandler>(
    input: &Entity<T>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    input.update(cx, |input, cx| {
        input.marked_text_range(window, cx).is_some()
    })
}
