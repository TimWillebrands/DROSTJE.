pub(super) mod review;

use super::{
    commands::{
        self, Command, DecreaseDiffContext, IncreaseDiffContext, OpenChangeInNeovim,
        ToggleChangeReviewed, ToggleChangesLayout, button,
    },
    settings::{self, DialogKind},
    theme,
    workspace::{Motion, PAGE_SHARE, Workspace},
};
use crate::{
    app::{AppState, ChangesLayout},
    diff::{FileChange, FileHeader, Location, LocationError, Patch, Row, RowKind, SplitRow},
    file_refs::FileReference,
    model::ThreadId,
};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Sizable,
        alert::Alert,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        scroll::ScrollableElement,
        tag::Tag,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use std::{
    cell::{Cell, Ref, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

pub(super) type ChangesLists = Rc<RefCell<HashMap<ThreadId, ChangesList>>>;

pub(super) struct ChangesList {
    focus: FocusHandle,
    rows: RowList,
}

const ROW_ESTIMATE: f32 = 1.5;

pub(super) struct RowList {
    list: ListState,
    rows: Arc<Patch>,
    layout: ChangesLayout,
    selected: Option<usize>,
    visible: Rc<VisibleRows>,
    estimated_width: Rc<Cell<Option<Pixels>>>,
}

fn display_count(rows: &Patch, layout: ChangesLayout) -> usize {
    match layout {
        ChangesLayout::Inline => rows.rows.len(),
        ChangesLayout::SideBySide => rows.split.len(),
    }
}

fn convert(rows: &Patch, ix: usize, from: ChangesLayout, to: ChangesLayout) -> usize {
    match (from, to) {
        (ChangesLayout::Inline, ChangesLayout::SideBySide) => rows
            .split
            .iter()
            .position(|row| row.contains(ix))
            .unwrap_or(0),
        (ChangesLayout::SideBySide, ChangesLayout::Inline) => {
            rows.split.get(ix).map_or(0, |row| row.first())
        }
        _ => ix,
    }
}

#[derive(Default)]
struct VisibleRows {
    files: Vec<FileSection>,
    count: usize,
    reviewed: usize,
}

struct FileSection {
    header_ix: usize,
    source_ix: usize,
    visible_ix: usize,
    folded: bool,
}

impl VisibleRows {
    fn project(
        rows: &Patch,
        count: usize,
        headers: impl Iterator<Item = (usize, usize)>,
        folded: &impl Fn(usize) -> bool,
    ) -> Self {
        let mut projection = Self::default();
        let mut reviewed_paths = HashSet::new();
        let mut hidden = 0;
        let mut headers = headers.peekable();
        while let Some((source_ix, header_ix)) = headers.next() {
            let folded = folded(header_ix);
            projection.files.push(FileSection {
                header_ix,
                source_ix,
                visible_ix: source_ix - hidden,
                folded,
            });
            if folded {
                let end = headers.peek().map_or(count, |&(source, _)| source);
                hidden += end - source_ix - 1;
                reviewed_paths.insert(rows.rows[header_ix].text.as_ref());
            }
        }
        projection.count = count - hidden;
        projection.reviewed = reviewed_paths.len();
        projection
    }

    fn file_at(&self, visible_ix: usize) -> Option<&FileSection> {
        let end = self
            .files
            .partition_point(|file| file.visible_ix <= visible_ix);
        self.files[..end].last()
    }

    fn source(&self, visible_ix: usize) -> usize {
        if self.reviewed == 0 {
            return visible_ix;
        }
        self.file_at(visible_ix).map_or(visible_ix, |file| {
            file.source_ix + (visible_ix - file.visible_ix)
        })
    }

    fn visible(&self, source_ix: usize) -> usize {
        if self.reviewed == 0 {
            return source_ix;
        }
        let end = self
            .files
            .partition_point(|file| file.source_ix <= source_ix);
        self.files[..end].last().map_or(source_ix, |file| {
            file.visible_ix
                + if file.folded {
                    0
                } else {
                    source_ix - file.source_ix
                }
        })
    }
}

impl RowList {
    fn new() -> Self {
        Self {
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            rows: Arc::default(),
            layout: ChangesLayout::Inline,
            selected: None,
            visible: Rc::default(),
            estimated_width: Rc::default(),
        }
    }

    fn sync(
        &mut self,
        rows: &Arc<Patch>,
        layout: ChangesLayout,
        reviewed: impl Fn(&str, &str) -> bool,
    ) {
        let folded = |ix: usize| {
            let row = &rows.rows[ix];
            let RowKind::File(file) = &row.kind else {
                return false;
            };
            file.fingerprint
                .as_deref()
                .is_some_and(|fingerprint| reviewed(&row.text, fingerprint))
        };
        let count = display_count(rows, layout);
        let visible = if Arc::ptr_eq(&self.rows, rows) && self.layout == layout {
            if self
                .visible
                .files
                .iter()
                .all(|file| file.folded == folded(file.header_ix))
            {
                return;
            }
            VisibleRows::project(
                rows,
                count,
                self.visible
                    .files
                    .iter()
                    .map(|file| (file.source_ix, file.header_ix)),
                &folded,
            )
        } else {
            let headers = (0..count).filter_map(|ix| {
                let header_ix = convert(rows, ix, layout, ChangesLayout::Inline);
                matches!(rows.rows.get(header_ix)?.kind, RowKind::File(_))
                    .then_some((ix, header_ix))
            });
            VisibleRows::project(rows, count, headers, &folded)
        };
        let top = self.list.logical_scroll_top();
        let (top_ix, same_row) = self.remap(top.item_ix, rows, layout, &visible);
        self.selected = (visible.count != 0).then(|| match self.selected {
            Some(ix) => self.remap(ix, rows, layout, &visible).0,
            None => visible.files.first().map_or(0, |file| file.visible_ix),
        });
        self.list.reset(visible.count);
        self.list.scroll_to(ListOffset {
            item_ix: top_ix,
            offset_in_item: if same_row { top.offset_in_item } else { px(0.) },
        });
        self.estimated_width.set(None);
        self.rows = rows.clone();
        self.layout = layout;
        self.visible = Rc::new(visible);
    }

    fn remap(
        &self,
        ix: usize,
        rows: &Arc<Patch>,
        layout: ChangesLayout,
        next: &VisibleRows,
    ) -> (usize, bool) {
        let fallback = (ix.min(next.count.saturating_sub(1)), false);
        if ix >= self.visible.count || next.count == 0 {
            return fallback;
        }
        let source = self.visible.source(ix);
        let (source, exact) = if Arc::ptr_eq(&self.rows, rows) {
            (convert(rows, source, self.layout, layout), true)
        } else if let Some(old) = self.visible.file_at(ix) {
            let path = &self.rows.rows[old.header_ix].text;
            let occurrence = self
                .visible
                .files
                .iter()
                .take_while(|file| file.visible_ix < old.visible_ix)
                .filter(|file| self.rows.rows[file.header_ix].text == *path)
                .count();
            let Some((file_ix, file)) = next
                .files
                .iter()
                .enumerate()
                .filter(|(_, file)| rows.rows[file.header_ix].text == *path)
                .nth(occurrence)
            else {
                return fallback;
            };
            let end = next
                .files
                .get(file_ix + 1)
                .map_or(rows.rows.len(), |file| file.header_ix);
            let old_inline = convert(&self.rows, source, self.layout, ChangesLayout::Inline);
            let inline = file.header_ix + old_inline.saturating_sub(old.header_ix);
            (
                convert(
                    rows,
                    inline.min(end.saturating_sub(1)),
                    ChangesLayout::Inline,
                    layout,
                ),
                inline < end,
            )
        } else {
            return fallback;
        };
        let ix = next.visible(source);
        (
            ix,
            exact && layout == self.layout && next.source(ix) == source,
        )
    }

    fn select(&mut self, motion: Motion, page: usize) {
        let Some(ix) = self.selected else {
            return;
        };
        let last = self.visible.count - 1;
        let step = |delta: isize| ix.saturating_add_signed(delta).min(last);
        let next = match motion {
            Motion::First => 0,
            Motion::Last => last,
            Motion::Line(delta) => step(delta),
            Motion::Page(delta) => step(delta * page.max(1) as isize),
        };
        self.selected = Some(next);
        self.list.scroll_to_reveal_item(next);
    }

    fn location(&self) -> Option<Result<Location, LocationError>> {
        let ix = self.visible.source(self.selected?);
        let row = match self.layout {
            ChangesLayout::Inline => ix,
            ChangesLayout::SideBySide => match *self.rows.split.get(ix)? {
                SplitRow::Full(row) => row,
                SplitRow::Pair { old, new } => new.or(old)?,
            },
        };
        Some(self.rows.location(row))
    }

    fn page(&self, line: Pixels) -> usize {
        (f32::from(self.list.viewport_bounds().size.height) * PAGE_SHARE / f32::from(line)) as usize
    }
}

fn row_list<'a>(
    lists: &'a mut HashMap<ThreadId, ChangesList>,
    id: ThreadId,
    cx: &App,
) -> &'a mut ChangesList {
    lists.entry(id).or_insert_with(|| ChangesList {
        focus: cx.focus_handle(),
        rows: RowList::new(),
    })
}

impl Workspace {
    fn selected_review_target(&self, cx: &App) -> Option<(ThreadId, String, String)> {
        let id = self.state.read(cx).conversation_thread()?.id;
        let lists = self.changes_lists.borrow();
        let list = &lists.get(&id)?.rows;
        let header_ix = list.visible.file_at(list.selected?)?.header_ix;
        let (path, file) = list.rows.file(header_ix)?;
        Some((id, path.into(), file.fingerprint.clone()?))
    }

    pub(super) fn review_change_reason(&self, cx: &App) -> Option<String> {
        let Some((id, path, fingerprint)) = self.selected_review_target(cx) else {
            return Some("Select a file with a complete comparison in Changes first".into());
        };
        commands::review_change_reason(self.state.read(cx), id, &path, Some(&fingerprint))
    }

    pub(super) fn toggle_change_reviewed(
        &mut self,
        action: &ToggleChangeReviewed,
        cx: &mut Context<Self>,
    ) {
        let Some((id, path, fingerprint)) = action
            .target
            .clone()
            .or_else(|| self.selected_review_target(cx))
        else {
            return;
        };
        self.state.update(cx, |state, cx| {
            if commands::review_change_reason(state, id, &path, Some(&fingerprint)).is_none() {
                state.toggle_change_reviewed(id, &path, &fingerprint);
                cx.emit(crate::app::PresentationChange::Thread(id));
                cx.notify();
            }
        });
        cx.notify();
    }

    pub(super) fn changes_focus(&self, id: ThreadId, cx: &App) -> FocusHandle {
        row_list(&mut self.changes_lists.borrow_mut(), id, cx)
            .focus
            .clone()
    }

    fn select_change(
        &mut self,
        id: ThreadId,
        motion: Motion,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let line = window.line_height();
        if let Some(list) = self.changes_lists.borrow_mut().get_mut(&id) {
            let page = list.rows.page(line);
            list.rows.select(motion, page);
        }
        cx.notify();
    }

    fn select_change_at(
        &mut self,
        id: ThreadId,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(list) = self.changes_lists.borrow_mut().get_mut(&id) {
            list.rows.selected = Some(ix);
            list.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn current_change_rows(&self, thread: ThreadId, cx: &App) -> Option<Ref<'_, RowList>> {
        let diff = self
            .state
            .read(cx)
            .conversation_diff(thread)?
            .result
            .as_ref()?
            .as_ref()
            .ok()?;
        Ref::filter_map(self.changes_lists.borrow(), |lists| {
            let rows = &lists.get(&thread)?.rows;
            Arc::ptr_eq(&rows.rows, &diff.rows).then_some(rows)
        })
        .ok()
    }

    pub(super) fn open_change_reason(&self, cx: &App) -> Option<String> {
        let state = self.state.read(cx);
        let Some(thread) = state.conversation_thread() else {
            return Some("Select a conversation first.".into());
        };
        self.open_change_reason_at(thread.id, None, cx)
    }

    fn open_change_reason_at(
        &self,
        thread: ThreadId,
        at: Option<usize>,
        cx: &App,
    ) -> Option<String> {
        if self.state.read(cx).shutting_down {
            return Some("Application is shutting down.".into());
        }
        let rows = self.current_change_rows(thread, cx);
        let Some((rows, ix)) = rows
            .as_deref()
            .and_then(|rows| Some((rows, at.or(rows.selected)?)))
        else {
            return Some("Select a file or line in Changes first.".into());
        };
        rows.visible
            .file_at(ix)
            .ok_or(LocationError::NoFile)
            .and_then(|file| rows.rows.rows[file.header_ix].working_tree_path())
            .err()
            .map(|error| format!("Cannot open: {error}."))
    }

    pub(super) fn open_selected_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self
            .state
            .read(cx)
            .conversation_thread()
            .map(|thread| thread.id)
        else {
            return;
        };
        self.open_change_in_thread(thread, window, cx);
    }

    fn open_change_in_thread(
        &mut self,
        thread: ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.navigation_blocked(window, cx) {
            return;
        }
        let location = self
            .current_change_rows(thread, cx)
            .and_then(|rows| rows.location());
        match location {
            Some(Ok(location)) => self.open_file_reference(
                FileReference {
                    path: location.path,
                    line: Some(location.line),
                    column: None,
                },
                Some(thread),
                window,
                cx,
            ),
            Some(Err(error)) => self.state.update(cx, |state, cx| {
                state.notice(
                    crate::app::NoticeLevel::Warning,
                    format!("Could not open the change: {error}."),
                );
                cx.notify();
            }),
            None => {}
        }
    }
}

pub(super) fn render(
    state: &AppState,
    id: ThreadId,
    owner: &WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let remote = state
        .snapshot
        .threads
        .iter()
        .any(|thread| thread.id == id && thread.remote.is_some());
    let diff = state.conversation_diff(id);
    let loading = diff.is_none_or(|diff| diff.loading);
    let result = diff.and_then(|diff| diff.result.as_ref());
    let colors = theme::diff_colors(cx);
    let changes = owner.upgrade().and_then(|workspace| {
        let mut lists = workspace.read(cx).changes_lists.borrow_mut();
        let entry = row_list(&mut lists, id, cx);
        let list = &mut entry.rows;
        let Some(Ok(diff)) = result else {
            if !list.rows.rows.is_empty() {
                *list = RowList::new();
            }
            return None;
        };
        let layout = state.changes_layout();
        list.sync(&diff.rows, layout, |path, fingerprint| {
            state.change_reviewed(id, path, fingerprint)
        });
        Some(ChangesRows {
            id,
            owner: owner.clone(),
            list: list.list.clone(),
            rows: list.rows.clone(),
            layout,
            visible: list.visible.clone(),
            selected: list.selected,
            focus: entry.focus.clone(),
            estimated_width: list.estimated_width.clone(),
        })
    });
    let reviewed_count = changes
        .as_ref()
        .map_or(0, |changes| changes.visible.reviewed);
    let summary = match result {
        Some(Ok(diff)) if diff.changed_files > 0 => h_flex()
            .gap_2()
            .child(if diff.changed_files == 1 {
                "1 file".to_owned()
            } else {
                format!("{} files", diff.changed_files)
            })
            .child(format!("{reviewed_count} reviewed"))
            .child(
                h_flex()
                    .gap_1()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(
                        div()
                            .text_color(colors.added_sign)
                            .child(format!("+{}", diff.additions)),
                    )
                    .child(
                        div()
                            .text_color(colors.removed_sign)
                            .child(format!("−{}", diff.deletions)),
                    ),
            )
            .into_any_element(),
        Some(Ok(_)) => "Working tree clean".into_any_element(),
        Some(Err(_)) => "Changes unavailable".into_any_element(),
        None if loading => "Loading changes…".into_any_element(),
        None => "Changes not loaded".into_any_element(),
    };
    let commit_panel = owner.upgrade().and_then(|workspace| {
        let workspace = workspace.read(cx);
        if workspace.commit_panel_thread != Some(id) {
            return None;
        }
        let dialog = workspace.dialog.clone()?;
        let matches_thread =
            matches!(dialog.read(cx).kind, DialogKind::Commit(thread) if thread == id);
        matches_thread.then(|| settings::render_commit_panel(dialog, cx))
    });
    let content = match result {
        Some(Ok(diff)) if diff.rows.rows.is_empty() => div()
            .flex_1()
            .p_3()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("No uncommitted changes")
            .into_any_element(),
        Some(Ok(_)) => changes
            .map(IntoElement::into_any_element)
            .unwrap_or_else(|| div().into_any_element()),
        Some(Err(error)) => v_flex()
            .flex_1()
            .gap_2()
            .p_3()
            .text_sm()
            .child(
                Alert::error(
                    "conversation-diff-error",
                    format!("Changes could not be read: {error}"),
                )
                .small(),
            )
            .child("Retry after restoring access to the working tree.")
            .into_any_element(),
        None => div()
            .flex_1()
            .p_3()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(if loading {
                "Reading working tree changes…"
            } else {
                "Open or refresh this conversation to read changes."
            })
            .into_any_element(),
    };
    v_flex()
        .id("conversation-diff-sidebar")
        .debug_selector(|| "conversation-diff-sidebar".into())
        .flex_1()
        .min_h_0()
        .when(remote, |view| {
            view.child(
                gpui_kit::component::label::Label::new(state.thread_host_label(id))
                    .secondary("Host changes · read-only here; local Git actions are disabled"),
            )
        })
        .child(
            h_flex()
                .flex_shrink_0()
                .justify_between()
                .gap_2()
                .pl_2()
                .pr_1()
                .py_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(div().flex_1().min_w_0().child(summary))
                .child(
                    button(
                        "toggle-changes-layout",
                        Command::ToggleChangesLayout,
                        owner,
                        state,
                    )
                    .label(match state.changes_layout() {
                        ChangesLayout::Inline => "Side by side",
                        ChangesLayout::SideBySide => "Inline",
                    })
                    .when(
                        Command::ToggleChangesLayout
                            .disabled_reason(state)
                            .is_none(),
                        |button| {
                            button.tooltip_with_action(
                                Command::ToggleChangesLayout.label(),
                                &ToggleChangesLayout,
                                Some("ChangesList"),
                            )
                        },
                    )
                    .debug_selector(|| "toggle-changes-layout".into()),
                )
                .child(
                    button(
                        "increase-diff-context",
                        Command::IncreaseDiffContext,
                        owner,
                        state,
                    )
                    .label("▲")
                    .when(
                        Command::IncreaseDiffContext
                            .disabled_reason(state)
                            .is_none(),
                        |button| {
                            button.tooltip_with_action(
                                Command::IncreaseDiffContext.label(),
                                &IncreaseDiffContext,
                                Some("ChangesList"),
                            )
                        },
                    )
                    .debug_selector(|| "increase-diff-context".into()),
                )
                .child(
                    button(
                        "decrease-diff-context",
                        Command::DecreaseDiffContext,
                        owner,
                        state,
                    )
                    .label("▼")
                    .when(
                        Command::DecreaseDiffContext
                            .disabled_reason(state)
                            .is_none(),
                        |button| {
                            button.tooltip_with_action(
                                Command::DecreaseDiffContext.label(),
                                &DecreaseDiffContext,
                                Some("ChangesList"),
                            )
                        },
                    )
                    .debug_selector(|| "decrease-diff-context".into()),
                )
                .child(
                    open_button("open-change-in-neovim", id, None, remote, owner, cx)
                        .label("Open")
                        .debug_selector(|| "open-change-in-neovim".into()),
                )
                .when(!remote, |row| {
                    row.child(
                        button("commit-changes", Command::CommitChanges, owner, state)
                            .label("Commit…")
                            .debug_selector(|| "commit-changes".into()),
                    )
                }),
        )
        .when_some(commit_panel.filter(|_| !remote), |view, panel| {
            view.child(panel)
        })
        .child(content)
        .into_any_element()
}

fn open_button(
    id: impl Into<ElementId>,
    thread: ThreadId,
    at: Option<usize>,
    remote: bool,
    owner: &WeakEntity<Workspace>,
    cx: &App,
) -> Button {
    let reason = owner
        .upgrade()
        .and_then(|workspace| workspace.read(cx).open_change_reason_at(thread, at, cx));
    let owner = owner.clone();
    let label = if remote {
        commands::VIEW_HOST_FILE_LABEL
    } else {
        Command::OpenChangeInNeovim.label()
    };
    Button::new(id)
        .label(label)
        .small()
        .ghost()
        .disabled(reason.is_some())
        .map(|button| match reason {
            Some(reason) => button.tooltip(reason),
            None => button.tooltip_with_action(label, &OpenChangeInNeovim, Some("ChangesList")),
        })
        .on_click(move |_, window, cx| {
            let _ = owner.update(cx, |workspace, cx| {
                if let Some(ix) = at {
                    workspace.select_change_at(thread, ix, window, cx);
                } else {
                    workspace.changes_focus(thread, cx).focus(window, cx);
                }
            });
            window.dispatch_action(Box::new(OpenChangeInNeovim), cx);
        })
}

#[cfg(feature = "runtime-qa")]
impl Workspace {
    pub fn changes_cursor(&self, id: ThreadId, window: &Window, cx: &App) -> (Option<usize>, bool) {
        self.changes_lists
            .borrow()
            .get(&id)
            .map_or((None, false), |list| {
                (list.rows.selected, list.focus.contains_focused(window, cx))
            })
    }
}

#[derive(IntoElement)]
struct ChangesRows {
    id: ThreadId,
    owner: WeakEntity<Workspace>,
    list: ListState,
    rows: Arc<Patch>,
    layout: ChangesLayout,
    visible: Rc<VisibleRows>,
    selected: Option<usize>,
    focus: FocusHandle,
    estimated_width: Rc<Cell<Option<Pixels>>>,
}

impl RenderOnce for ChangesRows {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            owner,
            list: list_state,
            rows,
            layout,
            visible,
            selected,
            focus,
            estimated_width,
        } = self;
        let cursor = Cursor {
            selected,
            focused: focus.is_focused(window),
        };
        let row_owner = owner.clone();
        let rows_view = list(list_state.clone(), move |ix, _, cx| {
            let source = visible.source(ix);
            let row = match layout {
                ChangesLayout::Inline => rows
                    .rows
                    .get(source)
                    .map(|row| render_row(row, ix, id, &row_owner, cx)),
                ChangesLayout::SideBySide => rows
                    .split
                    .get(source)
                    .map(|split| render_split_row(&rows, *split, ix, id, &row_owner, cx)),
            };
            let Some(row) = row else {
                return div().into_any_element();
            };
            let owner = row_owner.clone();
            cursor
                .wrap(row, ix, cx)
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    let open = event.click_count >= 2;
                    let _ = owner.update(cx, |workspace, cx| {
                        workspace.select_change_at(id, ix, window, cx);
                    });
                    if open {
                        window.dispatch_action(Box::new(OpenChangeInNeovim), cx);
                    }
                })
                .into_any_element()
        })
        .size_full();
        let motion = |motion: Motion| {
            let owner = owner.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = owner.update(cx, |workspace, cx| {
                    workspace.select_change(id, motion, window, cx)
                });
            }
        };
        let (next, previous, first, last, page_down, page_up) = (
            motion(Motion::Line(1)),
            motion(Motion::Line(-1)),
            motion(Motion::First),
            motion(Motion::Last),
            motion(Motion::Page(1)),
            motion(Motion::Page(-1)),
        );
        div()
            .id("conversation-diff-patch")
            .debug_selector(|| "conversation-diff-patch".into())
            .test_support()
            .track_focus(&focus)
            .key_context("List ChangesList")
            .relative()
            .flex_1()
            .min_h_0()
            .pb_2()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(cx.theme().mono_font_size)
            .on_action(move |_: &OpenChangeInNeovim, window, cx| {
                cx.stop_propagation();
                let _ = owner.update(cx, |workspace, cx| {
                    workspace.open_change_in_thread(id, window, cx)
                });
            })
            .on_action(move |_: &commands::SelectNext, window, cx| next(window, cx))
            .on_action(move |_: &commands::SelectPrevious, window, cx| previous(window, cx))
            .on_action(move |_: &commands::SelectFirst, window, cx| first(window, cx))
            .on_action(move |_: &commands::SelectLast, window, cx| last(window, cx))
            .on_action(move |_: &commands::SelectPageDown, window, cx| page_down(window, cx))
            .on_action(move |_: &commands::SelectPageUp, window, cx| page_up(window, cx))
            .child(rows_view)
            .child(super::conversation::estimate_unmeasured_rows(
                &list_state,
                &estimated_width,
                window.line_height() * ROW_ESTIMATE,
            ))
            .vertical_scrollbar(&list_state)
    }
}

#[derive(Clone, Copy)]
struct Cursor {
    selected: Option<usize>,
    focused: bool,
}

impl Cursor {
    fn wrap(self, row: AnyElement, ix: usize, cx: &App) -> Stateful<Div> {
        let selected = self.selected == Some(ix);
        let theme = cx.theme();
        div()
            .id(("change-row", ix))
            .w_full()
            .border_l_2()
            .border_color(match (selected, self.focused) {
                (true, true) => theme.muted_foreground,
                (true, false) => theme.border,
                (false, _) => theme.transparent,
            })
            .when(selected && self.focused, |row| row.bg(theme.list_active))
            .child(row)
    }
}

fn render_row(
    row: &Row,
    ix: usize,
    id: ThreadId,
    owner: &WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let colors = theme::diff_colors(cx);
    let muted = cx.theme().muted_foreground;
    match &row.kind {
        RowKind::File(header) => file_row(row, header, ix, id, owner, cx),
        RowKind::Hunk => hunk_row(row, cx),
        RowKind::Note => note_row(row, cx),
        RowKind::Added | RowKind::Removed | RowKind::Context => {
            let (wash, sign, sign_color, number) = match row.kind {
                RowKind::Added => (Some(colors.added), "+", colors.added_sign, row.new_line),
                RowKind::Removed => (Some(colors.removed), "-", colors.removed_sign, row.old_line),
                _ => (None, " ", muted, row.new_line),
            };
            h_flex()
                .w_full()
                .items_start()
                .when_some(wash, |line, wash| line.bg(wash))
                .child(line_number(number, cx))
                .child(
                    div()
                        .flex_none()
                        .w(rems(1.))
                        .text_center()
                        .text_color(sign_color)
                        .child(sign),
                )
                .child(line_text(row, cx))
                .into_any_element()
        }
    }
}

fn render_split_row(
    patch: &Patch,
    split: SplitRow,
    ix: usize,
    id: ThreadId,
    owner: &WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let (old, new) = match split {
        SplitRow::Full(row) => {
            return patch
                .rows
                .get(row)
                .map(|row| render_row(row, ix, id, owner, cx))
                .unwrap_or_else(|| div().into_any_element());
        }
        SplitRow::Pair { old, new } => (old, new),
    };
    let side = |row: Option<usize>, old_side: bool| {
        let colors = theme::diff_colors(cx);
        let row = row.and_then(|ix| patch.rows.get(ix));
        let wash = match row.map(|row| &row.kind) {
            Some(RowKind::Added) => Some(colors.added),
            Some(RowKind::Removed) => Some(colors.removed),
            Some(_) => None,
            None => Some(cx.theme().muted.opacity(0.4)),
        };
        h_flex()
            .flex_1()
            .min_w_0()
            .items_start()
            .when_some(wash, |side, wash| side.bg(wash))
            .when(old_side, |side| {
                side.border_r_1().border_color(cx.theme().border)
            })
            .when_some(row, |side, row| {
                let number = if old_side { row.old_line } else { row.new_line };
                side.child(line_number(number, cx))
                    .child(line_text(row, cx))
            })
    };
    h_flex()
        .w_full()
        .items_stretch()
        .child(side(old, true))
        .child(side(new, false))
        .into_any_element()
}

fn line_number(number: Option<u32>, cx: &App) -> AnyElement {
    div()
        .flex_none()
        .w(rems(2.75))
        .pr_1()
        .text_right()
        .text_color(cx.theme().muted_foreground.opacity(0.7))
        .children(number.map(|number| number.to_string()))
        .into_any_element()
}

fn line_text(row: &Row, cx: &App) -> AnyElement {
    let colors = theme::diff_colors(cx);
    let emphasis = match row.kind {
        RowKind::Added => colors.added_emphasis,
        RowKind::Removed => colors.removed_emphasis,
        _ => cx.theme().transparent,
    };
    div()
        .flex_1()
        .min_w_0()
        .pl_1()
        .pr_2()
        .whitespace_normal()
        .child(if row.text.is_empty() {
            StyledText::new(" ")
        } else {
            StyledText::new(SharedString::from(&row.text)).with_highlights(row.emphasis.iter().map(
                |range| {
                    (
                        range.clone(),
                        HighlightStyle {
                            background_color: Some(emphasis),
                            ..Default::default()
                        },
                    )
                },
            ))
        })
        .into_any_element()
}

fn hunk_row(row: &Row, cx: &App) -> AnyElement {
    div()
        .px_2()
        .py_0p5()
        .bg(theme::diff_colors(cx).hunk)
        .text_color(cx.theme().muted_foreground)
        .text_xs()
        .child(SharedString::from(&row.text))
        .into_any_element()
}

fn note_row(row: &Row, cx: &App) -> AnyElement {
    div()
        .px_2()
        .py_0p5()
        .text_xs()
        .italic()
        .text_color(cx.theme().muted_foreground)
        .child(SharedString::from(&row.text))
        .into_any_element()
}

fn file_row(
    row: &Row,
    header: &FileHeader,
    ix: usize,
    id: ThreadId,
    owner: &WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let colors = theme::diff_colors(cx);
    let path = row.text.as_ref();
    let Some(workspace) = owner.upgrade() else {
        return div().into_any_element();
    };
    let workspace = workspace.read(cx);
    let state = workspace.state.read(cx);
    let reason = commands::review_change_reason(state, id, path, header.fingerprint.as_deref());
    let checked = header
        .fingerprint
        .as_deref()
        .is_some_and(|fingerprint| state.change_reviewed(id, path, fingerprint));
    let remote = state
        .snapshot
        .threads
        .iter()
        .any(|thread| thread.id == id && thread.remote.is_some());
    let open = open_button(
        SharedString::from(format!("open-change-{id}-{path}")),
        id,
        Some(ix),
        remote,
        owner,
        cx,
    )
    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    .debug_selector(|| format!("open-change-{path}"));
    let target = header
        .fingerprint
        .clone()
        .map(|fingerprint| (id, path.to_owned(), fingerprint));
    let checkbox = Checkbox::new(SharedString::from(format!("review-change-{id}-{path}")))
        .label(commands::REVIEWED_LABEL)
        .checked(checked)
        .small()
        .disabled(reason.is_some())
        .tooltip(reason.unwrap_or_else(|| Command::ToggleChangeReviewed.label().into()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .debug_selector(|| format!("review-change-{path}"))
        .on_change(move |_, window, cx| {
            window.dispatch_action(
                Box::new(ToggleChangeReviewed {
                    target: target.clone(),
                }),
                cx,
            )
        });
    let (directory, name) = match path.rfind('/') {
        Some(split) => (&path[..=split], &path[split + 1..]),
        None => ("", path),
    };
    let tag = match &header.change {
        FileChange::Added => Some(Tag::success().child("Added")),
        FileChange::Deleted => Some(Tag::danger().child("Deleted")),
        FileChange::Renamed { .. } => Some(Tag::info().child("Renamed")),
        FileChange::Modified => None,
    };
    let from = match &header.change {
        FileChange::Renamed { from } => Some(format!("from {from}")),
        _ => None,
    };
    v_flex()
        .when(ix > 0, |row| row.mt_3())
        .px_2()
        .py_1()
        .gap_0p5()
        .bg(colors.file)
        .border_y_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .flex_shrink(1.)
                                .min_w_0()
                                .text_ellipsis()
                                .text_color(cx.theme().muted_foreground)
                                .child(directory.to_owned()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(cx.theme().foreground)
                                .child(name.to_owned()),
                        ),
                )
                .child(checkbox)
                .children(tag.map(|tag| tag.xsmall()))
                .when(header.binary, |line| {
                    line.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Binary"),
                    )
                })
                .when(header.additions > 0, |line| {
                    line.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(colors.added_sign)
                            .child(format!("+{}", header.additions)),
                    )
                })
                .when(header.deletions > 0, |line| {
                    line.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(colors.removed_sign)
                            .child(format!("−{}", header.deletions)),
                    )
                }),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(header.comparison.label()),
                )
                .child(open),
        )
        .children(from.map(|from| {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .text_ellipsis()
                .child(from)
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Motion, RowList};
    use crate::{app::ChangesLayout, diff};
    use gpui_kit::{ListOffset, px};
    use std::sync::Arc;

    fn patch(lines: usize) -> Arc<diff::Patch> {
        let mut text = String::from("diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n");
        for ix in 0..lines {
            text.push_str(&format!("+line {ix}\n"));
        }
        Arc::new(diff::parse(&text))
    }

    #[test]
    fn a_new_patch_keeps_the_reader_on_a_clamped_row() {
        let mut list = RowList::new();
        let long = patch(20);
        list.sync(&long, ChangesLayout::Inline, |_, _| false);
        assert_eq!(list.list.item_count(), 22);
        list.list.scroll_to(ListOffset {
            item_ix: 15,
            offset_in_item: px(4.),
        });
        list.selected = Some(16);
        list.sync(&long, ChangesLayout::Inline, |_, _| false);
        assert_eq!(list.list.logical_scroll_top().item_ix, 15);

        list.sync(&patch(30), ChangesLayout::Inline, |_, _| false);
        assert_eq!(list.list.item_count(), 32);
        assert_eq!(list.list.logical_scroll_top().item_ix, 15);
        assert_eq!(list.list.logical_scroll_top().offset_in_item, px(4.));
        assert_eq!(list.selected, Some(16));

        list.sync(&patch(3), ChangesLayout::Inline, |_, _| false);
        assert_eq!(list.list.item_count(), 5);
        assert_eq!(list.list.logical_scroll_top().item_ix, 4);
        assert_eq!(list.list.logical_scroll_top().offset_in_item, px(0.));
        assert_eq!(list.selected, Some(4), "the cursor clamps to the last row");

        list.sync(&Arc::new(diff::parse("")), ChangesLayout::Inline, |_, _| {
            false
        });
        assert_eq!(list.selected, None, "no rows leave no cursor");
    }

    fn two_files(first_line: &str) -> Arc<diff::Patch> {
        Arc::new(diff::parse(&format!(
            "diff --git a/a b/a\n@@ -1 +1 @@\n-old\n+{first_line}\ndiff --git a/b b/b\n@@ -8,2 +8,2 @@\n-before\n+after\n tail\n"
        )))
    }

    #[test]
    fn reviewing_a_line_folds_to_its_header_and_navigation_skips_the_body() {
        let rows = two_files("first");
        let mut list = RowList::new();
        let first_reviewed = |path: &str, _: &str| path == "a";
        list.sync(&rows, ChangesLayout::Inline, |_, _| false);
        list.select(Motion::Page(1), 3);
        list.list.scroll_to(ListOffset {
            item_ix: 3,
            offset_in_item: px(4.),
        });
        list.sync(&rows, ChangesLayout::Inline, first_reviewed);
        assert_eq!(list.selected, Some(0));
        assert_eq!(list.list.logical_scroll_top().item_ix, 0);
        assert_eq!(list.list.logical_scroll_top().offset_in_item, px(0.));
        assert_eq!(list.location().unwrap().unwrap().path, "a");
        list.select(Motion::Line(1), 1);
        assert_eq!(list.location().unwrap().unwrap().path, "b");
        list.select(Motion::Last, 1);
        let tail = list.location().unwrap().unwrap();
        assert_eq!((tail.path.as_str(), tail.line), ("b", 9));
        list.sync(&rows, ChangesLayout::SideBySide, first_reviewed);
        assert_eq!(list.list.item_count(), 5);
        assert_eq!(list.location().unwrap().unwrap(), tail);
        list.sync(&rows, ChangesLayout::SideBySide, |_, _| false);
        assert_eq!(list.list.item_count(), 7);
        assert_eq!(list.location().unwrap().unwrap(), tail);
        list.select(Motion::First, 1);
        list.select(Motion::Line(1), 1);
        assert_eq!(
            list.location().unwrap().unwrap().path,
            "a",
            "unreview restores the first hunk"
        );
    }

    #[test]
    fn a_changed_fingerprint_reopens_only_its_file_without_moving_the_reader_to_another_file() {
        let rows = two_files("first");
        let fingerprint = rows.file(0).unwrap().1.fingerprint.as_deref().unwrap();
        let reviewed =
            |path: &str, current: &str| path == "b" || (path == "a" && current == fingerprint);
        for layout in [ChangesLayout::Inline, ChangesLayout::SideBySide] {
            let mut list = RowList::new();
            list.sync(&rows, layout, reviewed);
            assert_eq!(list.list.item_count(), 2);
            list.select(Motion::Last, 1);
            list.list.scroll_to(ListOffset {
                item_ix: 1,
                offset_in_item: px(4.),
            });
            list.sync(&two_files("edited"), layout, reviewed);
            let header = list.list.item_count() - 1;
            assert!(header > 1);
            assert_eq!(list.selected, Some(header));
            assert_eq!(list.list.logical_scroll_top().item_ix, header);
            assert_eq!(list.list.logical_scroll_top().offset_in_item, px(4.));
            assert_eq!(list.location().unwrap().unwrap().path, "b");
            list.select(Motion::Line(-1), 1);
            assert_eq!(list.location().unwrap().unwrap().path, "a");
        }
    }

    #[test]
    fn refresh_preserves_the_section_of_a_file_with_staged_and_unstaged_changes() {
        let patch = || {
            Arc::new(diff::parse(
                "Changes\ndiff --git a/a b/a\n@@ -1 +1 @@\n-old\n+first\ndiff --git a/a b/a\n@@ -42 +42 @@\n-old\n+second\n",
            ))
        };
        let mut list = RowList::new();
        let rows = patch();
        list.sync(&rows, ChangesLayout::Inline, |_, _| false);
        assert_eq!(
            list.location().unwrap().unwrap().path,
            "a",
            "initial selection skips the preamble"
        );
        list.select(Motion::Last, 1);
        list.sync(&rows, ChangesLayout::Inline, |_, _| true);
        assert_eq!(
            list.visible.reviewed, 1,
            "two sections represent one reviewed file"
        );
        assert_eq!(
            list.list.item_count(),
            3,
            "the preamble and both headers remain visible"
        );
        list.sync(&patch(), ChangesLayout::SideBySide, |_, _| true);
        assert_eq!(list.location().unwrap().unwrap().line, 42);
    }

    #[test]
    fn switching_layout_keeps_the_cursor_on_its_line() {
        let rows = Arc::new(diff::parse(
            "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,3 +1,3 @@\n keep\n-old 1\n-old 2\n+new 1\n+new 2\n tail\n",
        ));
        let mut list = RowList::new();
        list.sync(&rows, ChangesLayout::Inline, |_, _| false);
        assert_eq!(list.list.item_count(), 8);
        list.selected = Some(6);
        list.sync(&rows, ChangesLayout::SideBySide, |_, _| false);
        assert_eq!(list.list.item_count(), 6);
        assert_eq!(list.selected, Some(4));
        assert_eq!(
            list.location().unwrap().map(|location| location.line),
            Ok(3),
            "a pair opens on its new side"
        );
        list.sync(&rows, ChangesLayout::Inline, |_, _| false);
        assert_eq!(list.selected, Some(4), "back inline, the pair's first row");
        assert_eq!(
            list.location().unwrap().map(|location| location.line),
            Ok(2)
        );
    }

    #[test]
    fn motions_move_the_cursor_within_the_rows() {
        let mut list = RowList::new();
        list.select(Motion::Line(1), 10);
        assert_eq!(list.selected, None, "an empty list has no cursor");
        assert!(list.location().is_none());

        list.sync(&patch(20), ChangesLayout::Inline, |_, _| false);
        assert_eq!(list.selected, Some(0), "the first file is ready to open");
        list.select(Motion::Line(1), 10);
        assert_eq!(list.selected, Some(1));
        list.select(Motion::First, 10);
        assert_eq!(list.selected, Some(0));
        list.select(Motion::Line(-1), 10);
        assert_eq!(list.selected, Some(0), "never wraps");
        list.select(Motion::Page(1), 10);
        assert_eq!(list.selected, Some(10));
        list.select(Motion::Last, 10);
        list.select(Motion::Line(1), 10);
        assert_eq!(list.selected, Some(21));
        assert_eq!(
            list.location()
                .unwrap()
                .map(|location| (location.path, location.line)),
            Ok(("a".to_owned(), 20))
        );
    }
}
