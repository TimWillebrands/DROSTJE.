mod view;
use super::*;
use crate::tracker::issues::ReadItem;
use gpui_kit::component::{alert::Alert, list::ListItem, spinner::Spinner, tag::Tag};

#[derive(Clone, PartialEq, Eq)]
struct Target {
    scope: Option<String>,
    number: u64,
    title: String,
}

impl Target {
    fn resolve(&self, context: &IssueContext) -> Result<Scope, TrackerError> {
        if let Some(url) = &self.scope {
            return Scope::from_url(url).ok_or_else(|| {
                TrackerError::Failed(
                    "Invalid tracker address. Check the original issue link.".into(),
                )
            });
        }
        context.scope()?.filter(|scope| scope.provider() == Provider::AzureDevOps)
            .ok_or_else(|| TrackerError::Failed("Choose an Azure Boards tracker in Project Issues to read this Factory work item.".into()))
    }
}

struct Entry {
    target: Target,
    relation: String,
}

struct Article {
    scope: Scope,
    summary: Summary,
    sections: Vec<(SharedString, SharedString)>,
    comments: Vec<(SharedString, SharedString)>,
    next: Option<String>,
    comment_error: Option<String>,
    related: Vec<Entry>,
}

impl Article {
    fn new(scope: Scope, item: ReadItem) -> Self {
        let mut sections = vec![(
            "Description".into(),
            if item.body.is_empty() {
                "No description".into()
            } else {
                item.body.into()
            },
        )];
        if let Some(criteria) = item.acceptance_criteria.filter(|text| !text.is_empty()) {
            sections.push(("Acceptance criteria".into(), criteria.into()));
        }
        sections.extend(
            item.notes
                .into_iter()
                .map(|(key, value)| (key.into(), value.into())),
        );
        let mut article = Self {
            scope,
            summary: item.summary,
            sections,
            comments: Vec::new(),
            next: None,
            comment_error: None,
            related: item
                .related
                .into_iter()
                .map(|link| Entry {
                    target: Target {
                        scope: Some(link.scope.web_url()),
                        number: link.number,
                        title: link.title.unwrap_or_default(),
                    },
                    relation: link.relation,
                })
                .collect(),
        };
        article.append(item.comments);
        article
    }

    fn append(&mut self, result: Result<Page<Comment>, TrackerError>) {
        match result {
            Ok(page) => {
                self.comment_error = None;
                self.next = page.next;
                self.comments.extend(page.items.into_iter().map(|comment| {
                    (
                        format!("{} · {}", comment.author, comment.created).into(),
                        comment.body.into(),
                    )
                }));
            }
            Err(error) => self.comment_error = Some(error.to_string()),
        }
    }
}

pub(in crate::ui::workspace) struct IssueReader {
    app: Entity<AppState>,
    project: ProjectId,
    roots: Vec<Target>,
    current: Target,
    history: Vec<Target>,
    article: Option<Result<Article, TrackerError>>,
    loading_comments: bool,
    revision: u64,
    focus: FocusHandle,
    scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    cursor: Option<usize>,
}

impl Workspace {
    #[cfg(all(test, feature = "runtime-qa"))]
    pub(in crate::ui) fn present_test_issue(
        &self,
        id: ThreadId,
        scope: Scope,
        item: ReadItem,
        cx: &mut App,
    ) {
        self.issue_readers[&id].update(cx, |reader, cx| {
            assert_eq!(reader.current.number, item.summary.number);
            reader.revision += 1;
            reader.article = Some(Ok(Article::new(scope, item)));
            cx.notify();
        });
    }
    pub(in crate::ui::workspace) fn sync_issue_readers(
        &mut self,
        visible: &[ThreadId],
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        self.issue_readers
            .retain(|id, _| state.open_threads.contains(id) && state.has_thread_issues(*id));
        for &id in visible {
            let state = self.state.read(cx);
            if state.thread_sidebar_open(id) && state.thread_sidebar_tab(id) == SidebarTab::Issues {
                self.ensure_issue_reader(id, cx);
            }
        }
    }

    fn ensure_issue_reader(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if let Some(reader) = self.issue_readers.get(&id)
            && reader
                .read(cx)
                .roots
                .iter()
                .map(|target| {
                    (
                        target.scope.as_deref(),
                        target.number,
                        target.title.as_str(),
                    )
                })
                .eq(state.thread_issues(id))
        {
            return;
        }
        let Some(thread) = state.snapshot.threads.iter().find(|thread| thread.id == id) else {
            return;
        };
        let project = thread.project_id;
        let roots: Vec<_> = state
            .thread_issues(id)
            .map(|(scope, number, title)| Target {
                scope: scope.map(str::to_owned),
                number,
                title: title.to_owned(),
            })
            .collect();
        let Some(current) = roots.first().cloned() else {
            return;
        };
        if let Some(reader) = self.issue_readers.get(&id) {
            reader.update(cx, |reader, cx| {
                reader.roots = roots;
                reader.history.clear();
                reader.open(current, cx);
            });
            return;
        }
        let reader = cx.new(|cx| {
            let mut reader = IssueReader {
                app: self.state.clone(),
                project,
                roots,
                current,
                history: Vec::new(),
                article: None,
                loading_comments: false,
                revision: 0,
                focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                list_scroll: ScrollHandle::new(),
                cursor: None,
            };
            reader.load(cx);
            reader
        });
        self.issue_readers.insert(id, reader);
        cx.notify();
    }

    pub(in crate::ui::workspace) fn issue_reader(
        &self,
        id: ThreadId,
        _: &App,
    ) -> Option<Entity<IssueReader>> {
        self.issue_readers.get(&id).cloned()
    }

    pub(in crate::ui::workspace) fn issue_reader_focus(
        &self,
        id: ThreadId,
        cx: &App,
    ) -> Option<FocusHandle> {
        Some(self.issue_readers.get(&id)?.read(cx).focus.clone())
    }
}

impl IssueReader {
    fn open(&mut self, target: Target, cx: &mut Context<Self>) {
        self.current = target;
        self.scroll.set_offset(Point::default());
        self.load(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.revision += 1;
        let revision = self.revision;
        self.cursor = None;
        self.article = None;
        self.loading_comments = false;
        cx.notify();
        let Some(context) = self.app.read(cx).project_issue_context(self.project) else {
            return;
        };
        let target = self.current.clone();
        cx.spawn(async move |this, cx| {
            let result = smol::unblock(move || {
                let scope = target.resolve(&context)?;
                let item = context.with_client(&scope, |client| client.read_item(target.number))?;
                Ok(Article::new(scope, item))
            })
            .await;
            let _ = this.update(cx, |view, cx| {
                if view.revision == revision {
                    view.article = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn more(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(article)) = &self.article else {
            return;
        };
        if self.loading_comments || (article.next.is_none() && article.comment_error.is_none()) {
            return;
        }
        let Some(context) = self.app.read(cx).project_issue_context(self.project) else {
            return;
        };
        let revision = self.revision;
        let scope = article.scope.clone();
        let number = article.summary.number;
        let next = article.next.clone();
        self.loading_comments = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = smol::unblock(move || {
                context.with_client(&scope, |client| client.comments(number, next.as_deref()))
            })
            .await;
            let _ = this.update(cx, |view, cx| {
                if view.revision == revision
                    && let Some(Ok(article)) = &mut view.article
                {
                    article.append(result);
                    view.loading_comments = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn related(&self) -> &[Entry] {
        match &self.article {
            Some(Ok(article)) => &article.related,
            _ => &[],
        }
    }

    fn items(&mut self, cx: &mut Context<Self>) {
        self.cursor = Some(0);
        self.list_scroll.set_offset(Point::default());
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if self.cursor.take().is_some() {
            cx.notify();
        } else if let Some(target) = self.history.pop() {
            self.open(target, cx);
        }
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(target) = self
            .roots
            .iter()
            .chain(self.related().iter().map(|entry| &entry.target))
            .nth(index)
            .cloned()
        else {
            return;
        };
        if target.scope == self.current.scope && target.number == self.current.number {
            self.cursor = None;
            cx.notify();
            return;
        }
        self.history.push(self.current.clone());
        self.open(target, cx);
    }

    fn navigate(&mut self, motion: Motion, window: &Window, cx: &mut Context<Self>) {
        if let Some(cursor) = self.cursor {
            let last = self.roots.len() + self.related().len() - 1;
            let index = match motion {
                Motion::First => 0,
                Motion::Last => last,
                Motion::Line(delta) => cursor.saturating_add_signed(delta).min(last),
                Motion::Page(delta) => cursor.saturating_add_signed(delta * 6).min(last),
            };
            self.cursor = Some(index);
            self.list_scroll.scroll_to_item(index);
        } else {
            let scroll = &self.scroll;
            let shift = |distance| {
                scroll.set_offset(point(
                    Pixels::ZERO,
                    (scroll.offset().y - distance).min(Pixels::ZERO),
                ))
            };
            match motion {
                Motion::First => scroll.set_offset(Point::default()),
                Motion::Last => scroll.scroll_to_bottom(),
                Motion::Line(delta) => shift(window.rem_size() * (delta as f32 * 2.25)),
                Motion::Page(delta) => {
                    shift(scroll.bounds().size.height * (delta as f32 * PAGE_SHARE))
                }
            }
        }
        cx.notify();
    }
}
