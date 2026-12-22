use crate::ui::{
    commands::{
        AddProject, ArchiveThread, CollapseProject, Command, Dismiss, ExpandProject, NextSpace,
        PreviousSpace, RenameThread, SearchThreads, SelectNext, ShowArchived, ToggleProjects,
    },
    harness_icons::harness_icon,
    workspace::{Workspace, activity},
};
use crate::{
    app::{AppState, RowStatus, ThreadActivity, ThreadCondition},
    model::{Project, ProjectId, PullRequestLink, SpaceId, Thread, ThreadId, ThreadKind},
};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, TITLE_BAR_HEIGHT,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        list::ListItem,
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
        shimmer::ShimmerText,
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const TRAFFIC_LIGHTS_WIDTH: Pixels = px(80.);

pub(in crate::ui) fn inline_editor(
    input: &Entity<InputState>,
    error: Option<String>,
    owner: &WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let cancel = owner.clone();
    let confirm = owner.clone();
    v_flex()
        .key_context("InlineRename NativeInput")
        .on_action(move |_: &Dismiss, window, cx| {
            cx.stop_propagation();
            let _ = cancel.update(cx, |workspace, cx| workspace.cancel_rename(window, cx));
        })
        .on_action(move |_: &crate::ui::commands::Confirm, window, cx| {
            cx.stop_propagation();
            let _ = confirm.update(cx, |workspace, cx| workspace.commit_rename(window, cx));
        })
        .min_w_0()
        .child(Input::new(input).small().appearance(false))
        .when_some(error, |view, error| {
            view.child(div().text_xs().text_color(cx.theme().danger).child(error))
        })
        .into_any_element()
}
const SPACE_SWIPE_DISTANCE: f32 = 80.;
pub(in crate::ui) const SPACE_SWIPE_IDLE: Duration = Duration::from_millis(150);

#[derive(Debug, Default)]
pub struct SpaceSwipe {
    travelled: Point<f32>,
    stepped: bool,
    touching: bool,
    last_event: Option<Instant>,
}

impl SpaceSwipe {
    pub fn feed(&mut self, delta: Point<f32>, phase: TouchPhase, now: Instant) -> Option<Command> {
        let idle = self
            .last_event
            .is_none_or(|last| now.duration_since(last) > SPACE_SWIPE_IDLE);
        if phase == TouchPhase::Started || (idle && !self.touching) {
            *self = Self::default();
            self.touching = phase == TouchPhase::Started;
        }
        self.last_event = Some(now);
        if self.stepped {
            return None;
        }
        if phase == TouchPhase::Cancelled {
            self.finish();
            return None;
        }
        self.travelled.x += delta.x;
        self.travelled.y += delta.y;
        if phase == TouchPhase::Ended {
            return self.release();
        }
        None
    }

    pub(in crate::ui) fn progress(&self) -> Option<f32> {
        if self.stepped {
            return None;
        }
        Some(if self.travelled.x.abs() >= 2. * self.travelled.y.abs() {
            self.travelled.x
        } else {
            0.
        })
    }

    pub(in crate::ui) fn needs_idle_release(&self) -> bool {
        !self.touching && !self.stepped
    }

    pub(in crate::ui) fn release(&mut self) -> Option<Command> {
        let distance = self.progress().unwrap_or(0.);
        self.finish();
        (distance.abs() >= SPACE_SWIPE_DISTANCE).then_some(if distance > 0. {
            Command::PreviousSpace
        } else {
            Command::NextSpace
        })
    }

    pub(in crate::ui) fn finish(&mut self) {
        self.stepped = true;
        self.touching = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Project(ProjectId),
    Thread(ThreadId),
}
pub fn rows(state: &AppState, query: &str) -> Vec<Row> {
    outline(state, state.active_space, query).rows
}

#[derive(Default)]
pub(super) struct Outline<'a> {
    pub rows: Vec<Row>,
    pub groups: HashMap<ThreadId, Vec<&'a Thread>>,
    pub first_match: Option<Row>,
}

pub(super) fn outline<'a>(state: &'a AppState, space: SpaceId, query: &str) -> Outline<'a> {
    let active = space == state.active_space;
    let session = state.space_session(space);
    let (collapsed, show_archived, selected) = if active {
        (&state.collapsed, state.show_archived, state.selected_thread)
    } else {
        (
            session.map_or(&state.collapsed, |session| &session.collapsed),
            session.is_some_and(|session| session.show_archived),
            session.and_then(|session| session.selected_thread),
        )
    };
    visible_outline(
        state
            .snapshot
            .projects
            .iter()
            .filter(|project| state.project_in_space(project.id, space)),
        state
            .snapshot
            .threads
            .iter()
            .filter(|thread| state.thread_listed_in(thread, space)),
        collapsed,
        &state.collapsed_thread_groups,
        selected,
        show_archived,
        query,
    )
}

fn visible_outline<'a>(
    projects: impl IntoIterator<Item = &'a Project>,
    threads: impl IntoIterator<Item = &'a Thread>,
    collapsed: &HashSet<ProjectId>,
    collapsed_groups: &HashSet<ThreadId>,
    selected: Option<ThreadId>,
    show_archived: bool,
    query: &str,
) -> Outline<'a> {
    let query = query.trim().to_lowercase();
    let mut result = Outline::default();
    let mut by_project = HashMap::<_, Vec<_>>::new();
    for thread in threads {
        if (show_archived || !thread.archived)
            && (!query.is_empty() || !collapsed.contains(&thread.project_id))
        {
            by_project
                .entry(thread.project_id)
                .or_default()
                .push(thread);
        }
    }
    for project in projects
        .into_iter()
        .filter(|p| show_archived || !p.archived)
    {
        let project_matches = query.is_empty() || project.name.to_lowercase().contains(&query);
        let project_ix = result.rows.len();
        result.rows.push(Row::Project(project.id));
        let mut heads = by_project.remove(&project.id).unwrap_or_default();
        if heads.iter().any(|t| t.subagent.is_some()) {
            let parents: HashSet<_> = heads
                .iter()
                .filter(|t| t.subagent.is_none() && t.kind == ThreadKind::Conversation)
                .map(|t| t.id)
                .collect();
            heads.retain(|thread| {
                if let Some(link) = &thread.subagent
                    && parents.contains(&link.parent)
                {
                    result.groups.entry(link.parent).or_default().push(*thread);
                    false
                } else {
                    true
                }
            });
        }
        heads.sort_by_key(|t| std::cmp::Reverse(unix_seconds(&t.updated_at)));
        for head in heads {
            let matches = project_matches || head.title.to_lowercase().contains(&query);
            let children = result.groups.get_mut(&head.id);
            let heading = Row::Thread(head.id);
            if matches {
                result.first_match.get_or_insert(heading);
                result.rows.push(heading);
            }
            let Some(children) = children else {
                continue;
            };
            if !matches {
                children.retain(|child| child.title.to_lowercase().contains(&query));
                if children.is_empty() {
                    continue;
                }
                result.rows.push(heading);
            }
            children.sort_by_key(|child| &child.created_at);
            let folded = query.is_empty() && collapsed_groups.contains(&head.id);
            for child in children {
                if !folded || selected == Some(child.id) {
                    let row = Row::Thread(child.id);
                    result.first_match.get_or_insert(row);
                    result.rows.push(row);
                }
            }
        }
        if !project_matches && result.rows.len() == project_ix + 1 {
            result.rows.pop();
        }
    }
    result.first_match = result.first_match.or_else(|| result.rows.first().copied());
    result
}

pub fn unix_seconds(timestamp: &str) -> Option<i64> {
    let field = |range: std::ops::Range<usize>| timestamp.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (field(0..4)?, field(5..7)?, field(8..10)?);
    let (hour, minute, second) = (field(11..13)?, field(14..16)?, field(17..19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn tracker_reference(
    pull_request: Option<&PullRequestLink>,
    factory_work_item: Option<i32>,
) -> Option<String> {
    let mut parts = Vec::new();
    let mut work_items: Vec<String> = factory_work_item
        .map(|id| format!("#{id}"))
        .into_iter()
        .collect();
    if let Some(pr) = pull_request {
        parts.push(format!("!{}", pr.id));
        work_items.extend(pr.work_items.iter().map(|id| format!("#{id}")));
    }
    let extra = work_items.len().saturating_sub(2);
    work_items.truncate(2);
    parts.extend(work_items);
    if extra > 0 {
        parts.push(format!("+{extra}"));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub fn relative_age(timestamp: &str, now: i64) -> Option<String> {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    let elapsed = (now - unix_seconds(timestamp)?).max(0);
    Some(match elapsed {
        s if s < MINUTE => "now".to_owned(),
        s if s < HOUR => format!("{}m", s / MINUTE),
        s if s < DAY => format!("{}h", s / HOUR),
        s if s < 7 * DAY => format!("{}d", s / DAY),
        s if s < 30 * DAY => format!("{}w", s / (7 * DAY)),
        s if s < 365 * DAY => format!("{}mo", s / (30 * DAY)),
        s => format!("{}y", s / (365 * DAY)),
    })
}

fn thread_item(
    command: Command,
    reason: Option<String>,
    owner: &WeakEntity<Workspace>,
    run: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> PopupMenuItem {
    let owner = owner.clone();
    PopupMenuItem::new(match &reason {
        Some(reason) => SharedString::from(format!("{} — {reason}", command.label())),
        None => command.label().into(),
    })
    .action(command.action())
    .disabled(reason.is_some())
    .on_click(move |_, window, cx| {
        let _ = owner.update(cx, |workspace, cx| run(workspace, window, cx));
    })
}

fn command_item(
    label: impl Into<SharedString>,
    command: Command,
    state: &AppState,
) -> PopupMenuItem {
    let label = label.into();
    let reason = command.disabled_reason(state);
    PopupMenuItem::new(match &reason {
        Some(reason) => SharedString::from(format!("{label} — {reason}")),
        None => label,
    })
    .action(command.action())
    .disabled(reason.is_some())
}

fn row_menu(
    menu: PopupMenu,
    row: Row,
    owner: &WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let _ = owner.update(cx, |workspace, cx| {
        workspace.select_row(row, matches!(row, Row::Project(_)), window, cx)
    });
    let Some(workspace) = owner.upgrade() else {
        return menu;
    };
    match row {
        Row::Project(project) => {
            let state = workspace.read(cx).state.read(cx);
            let rename_owner = owner.clone();
            menu.item(command_item(
                "New OMP conversation",
                Command::NewOmpConversation,
                state,
            ))
            .item(command_item(
                "New Pi conversation",
                Command::NewPiConversation,
                state,
            ))
            .item(command_item(
                "New Claude Code conversation",
                Command::NewClaudeCodeConversation,
                state,
            ))
            .item(command_item(
                "New Codex conversation",
                Command::NewCodexConversation,
                state,
            ))
            .item(command_item(
                "New OpenCode conversation",
                Command::NewOpenCodeConversation,
                state,
            ))
            .item(command_item(
                "New Antigravity conversation",
                Command::NewAntigravityConversation,
                state,
            ))
            .item(command_item(
                Command::NewConversationInWorktree.label(),
                Command::NewConversationInWorktree,
                state,
            ))
            .item(command_item(
                "New Factory thread",
                Command::NewFactoryThread,
                state,
            ))
            .item(command_item(
                Command::NewTerminal.label(),
                Command::NewTerminal,
                state,
            ))
            .item(command_item(
                Command::OpenIssues.label(),
                Command::OpenIssues,
                state,
            ))
            .separator()
            .item(
                PopupMenuItem::new(Command::RenameProject.label())
                    .action(Command::RenameProject.action())
                    .disabled(
                        state.mutable_project_reason().is_some()
                            || state
                                .snapshot
                                .projects
                                .iter()
                                .find(|candidate| candidate.id == project)
                                .is_none_or(|project| project.archived),
                    )
                    .on_click(move |_, window, cx| {
                        let _ = rename_owner.update(cx, |workspace, cx| {
                            workspace.start_rename(
                                super::RenameTarget::Project(project),
                                super::RenameSurface::Header,
                                window,
                                cx,
                            )
                        });
                    }),
            )
            .item(command_item(
                Command::MoveProjectToSpace.label(),
                Command::MoveProjectToSpace,
                state,
            ))
            .item(command_item(
                Command::ArchiveProject.label(),
                Command::ArchiveProject,
                state,
            ))
        }
        Row::Thread(thread) => {
            let (destinations, reason) = {
                let state = workspace.read(cx).state.read(cx);
                let destinations = state
                    .spaces
                    .iter()
                    .filter(|space| space.id != state.active_space)
                    .cloned()
                    .collect::<Vec<_>>();
                let reason = state.space_mutation_reason().or_else(|| {
                    destinations
                        .is_empty()
                        .then(|| "Create another space first.".into())
                });
                (destinations, reason)
            };
            let mut menu = {
                let state = workspace.read(cx).state.read(cx);
                let row_thread = state.snapshot.threads.iter().find(|c| c.id == thread);
                let in_worktree = row_thread.is_some_and(|c| c.worktree_id.is_some());
                let conversation = row_thread.is_some_and(|c| c.kind == ThreadKind::Conversation);
                let archived = row_thread.is_some_and(|c| c.archived);
                let opened = |command: Command| {
                    let reason = if state.selected_thread == Some(thread) {
                        command.disabled_reason(state)
                    } else {
                        None
                    };
                    thread_item(command, reason, owner, move |workspace, window, cx| {
                        workspace.select_row(row, true, window, cx);
                        workspace.execute(command, window, cx);
                    })
                };
                menu.item(thread_item(
                    Command::RenameThread,
                    state.rename_thread_reason_for(thread),
                    owner,
                    move |workspace, window, cx| workspace.rename_thread(thread, window, cx),
                ))
                .map(|menu| {
                    if archived {
                        menu.item(thread_item(
                            Command::UnarchiveThread,
                            state.unarchive_thread_reason_for(thread),
                            owner,
                            move |workspace, _, cx| workspace.unarchive_thread(thread, cx),
                        ))
                    } else {
                        menu.item(thread_item(
                            Command::ArchiveThread,
                            state.archive_thread_reason_for(thread),
                            owner,
                            move |workspace, window, cx| {
                                workspace.archive_thread(thread, window, cx)
                            },
                        ))
                    }
                })
                .when(conversation, |menu| {
                    menu.item(opened(Command::SwitchBranch))
                        .item(opened(Command::CommitChanges))
                })
                .when(in_worktree, |menu| {
                    menu.item(opened(Command::RemoveWorktree))
                })
            };
            if let Some(reason) = reason {
                menu =
                    menu.item(PopupMenuItem::new(format!("Move thread — {reason}")).disabled(true));
            } else {
                for destination in destinations {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("Move thread to {}", destination.name))
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |workspace, cx| {
                                    if let Err(error) = workspace.move_thread_to_space(
                                        thread,
                                        destination.id,
                                        window,
                                        cx,
                                    ) {
                                        workspace.state.update(cx, |state, cx| {
                                            state.notice(
                                                crate::app::NoticeLevel::Warning,
                                                format!("{error:#}"),
                                            );
                                            cx.notify();
                                        });
                                    }
                                });
                            }),
                    );
                }
            }
            let state = workspace.read(cx).state.read(cx);
            menu.separator().item(thread_item(
                Command::CloseThread,
                (!state.open_threads.contains(&thread)).then(|| "This thread is not open.".into()),
                owner,
                move |workspace, window, cx| workspace.close_thread_tab(thread, window, cx),
            ))
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct SidebarPresentation<'a> {
    pub cursor: Option<Row>,
    pub hovered: Option<Row>,
    pub slide: f32,
    pub neighbor: Option<SpaceId>,
    pub neighbor_query: &'a str,
    pub neighbor_scroll: Option<&'a ScrollHandle>,
    pub revision: u64,
}

struct ListRows {
    revision: u64,
    space: SpaceId,
    query: SharedString,
    counts: (usize, usize, usize),
    rows: Vec<Row>,
    projects: HashMap<ProjectId, usize>,
    threads: HashMap<ThreadId, ThreadFacts>,
    groups: HashMap<ThreadId, GroupFacts>,
}

struct GroupFacts {
    count: usize,
    urgent: Option<&'static str>,
}

fn child_priority(state: &AppState, child: &Thread) -> Option<(u8, &'static str)> {
    if state.thread_condition(child) == Some(ThreadCondition::Waiting) {
        return Some((5, "Waiting"));
    }
    match state.subagent_status(child) {
        RowStatus::Running | RowStatus::Starting => Some((4, "Running")),
        RowStatus::Failed => Some((3, "Failed")),
        RowStatus::Unknown => Some((3, "Unknown")),
        RowStatus::Queued => Some((2, "Queued")),
        RowStatus::Completed | RowStatus::Stopped => match state.thread_activity(child.id) {
            ThreadActivity::Unseen { .. } => Some((1, "Unread")),
            ThreadActivity::Idle | ThreadActivity::Running => None,
        },
    }
}

struct ThreadFacts {
    index: usize,
    tooltip: SharedString,
    status: Option<(&'static str, bool)>,
    branch: Option<SharedString>,
    reference: Option<SharedString>,
    untouched: bool,
    rename_reason: Option<SharedString>,
    archive_reason: Option<SharedString>,
}

impl ListRows {
    fn counts(state: &AppState) -> (usize, usize, usize) {
        (
            state.snapshot.projects.len(),
            state.snapshot.threads.len(),
            state.snapshot.launches.len(),
        )
    }

    fn matches(&self, revision: u64, space: SpaceId, query: &str, state: &AppState) -> bool {
        self.revision == revision
            && self.space == space
            && self.query.as_ref() == query
            && self.counts == Self::counts(state)
    }

    fn build(state: &AppState, revision: u64, space: SpaceId, query: &str) -> Self {
        let outline = outline(state, space, query);
        let rows = outline.rows;
        let groups = outline
            .groups
            .into_iter()
            .filter(|(_, children)| !children.is_empty())
            .map(|(id, children)| {
                let urgent = (query.trim().is_empty()
                    && state.collapsed_thread_groups.contains(&id))
                .then(|| {
                    children
                        .iter()
                        .filter_map(|child| child_priority(state, child))
                        .max_by_key(|(priority, _)| *priority)
                        .map(|(_, label)| label)
                })
                .flatten();
                (
                    id,
                    GroupFacts {
                        count: children.len(),
                        urgent,
                    },
                )
            })
            .collect();
        let projects = state
            .snapshot
            .projects
            .iter()
            .enumerate()
            .map(|(index, project)| (project.id, index))
            .collect();
        let shown: HashSet<ThreadId> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Thread(id) => Some(*id),
                Row::Project(_) => None,
            })
            .collect();
        let threads = state
            .snapshot
            .threads
            .iter()
            .enumerate()
            .filter(|(_, thread)| shown.contains(&thread.id))
            .map(|(index, thread)| (thread.id, ThreadFacts::new(state, index, thread)))
            .collect();
        Self {
            revision,
            space,
            query: query.to_owned().into(),
            counts: Self::counts(state),
            rows,
            projects,
            threads,
            groups,
        }
    }
}

impl ThreadFacts {
    fn new(state: &AppState, index: usize, thread: &Thread) -> Self {
        let id = thread.id;
        let kind = match thread.kind {
            ThreadKind::Conversation if thread.harness == "claude-code" => {
                "Claude Code conversation"
            }
            ThreadKind::Conversation if thread.harness == "pi" => "Pi conversation",
            ThreadKind::Conversation if thread.harness == "codex" => "Codex conversation",
            ThreadKind::Conversation if thread.harness == "opencode" => "OpenCode conversation",
            ThreadKind::Conversation if thread.harness == "antigravity" => {
                "Antigravity conversation"
            }
            ThreadKind::Conversation => "OMP conversation",
            ThreadKind::Factory => "Factory thread",
        };
        let worktree = state.thread_worktree(thread);
        let tooltip = format!(
            "{kind}: {}{}{}{}",
            thread.title,
            if thread.archived { " · Archived" } else { "" },
            thread
                .pull_request
                .as_ref()
                .map(|pr| format!(" · Pull request !{}: {}", pr.id, pr.title))
                .unwrap_or_default(),
            match worktree {
                Some(worktree) if worktree.is_live() => format!(
                    " · Worktree {} at {}",
                    worktree.codename,
                    worktree.path.display()
                ),
                Some(worktree) => format!(" · Worktree {} (removed)", worktree.codename),
                None => String::new(),
            }
        );
        let branch = thread
            .factory
            .as_ref()
            .map(|config| config.target_branch.trim())
            .filter(|branch| !branch.is_empty())
            .map(str::to_owned)
            .or_else(|| worktree.map(|worktree| state.worktree_branch_label(worktree)));
        let work_item = state
            .snapshot
            .launches
            .iter()
            .find(|launch| launch.factory_thread_id == id)
            .and_then(|launch| launch.work_item_id);
        Self {
            index,
            tooltip: tooltip.into(),
            status: state
                .thread_condition(thread)
                .map(|condition| (condition.label(), condition.is_problem()))
                .or_else(|| {
                    thread.subagent.as_ref().map(|_| {
                        let status = state.subagent_status(thread);
                        (
                            status.as_str(),
                            matches!(status, RowStatus::Failed | RowStatus::Unknown),
                        )
                    })
                }),
            branch: branch.map(Into::into),
            reference: tracker_reference(thread.pull_request.as_ref(), work_item).map(Into::into),
            untouched: state.is_untouched(thread),
            rename_reason: state.rename_thread_reason_for(id).map(Into::into),
            archive_reason: state.archive_thread_reason_for(id).map(Into::into),
        }
    }
}

struct Slots<T>(Vec<T>);

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Slots<T> {
    const CAPACITY: usize = 2;

    fn get(&mut self, matches: impl Fn(&T) -> bool, build: impl FnOnce() -> T) -> &T {
        let index = match self.0.iter().position(matches) {
            Some(index) => index,
            None => {
                if self.0.len() == Self::CAPACITY {
                    self.0.remove(0);
                }
                self.0.push(build());
                self.0.len() - 1
            }
        };
        &self.0[index]
    }
}

#[derive(Default)]
pub(in crate::ui) struct RowsCache(Slots<ListRows>);

#[expect(
    clippy::too_many_arguments,
    reason = "one Space's list: its state, presentation, filter, scroll and cache"
)]
fn render_list(
    state: &AppState,
    owner: &WeakEntity<Workspace>,
    space: SpaceId,
    presentation: SidebarPresentation<'_>,
    query: &str,
    scroll: Option<&ScrollHandle>,
    cache: &mut RowsCache,
    cx: &App,
) -> AnyElement {
    let SidebarPresentation {
        cursor,
        hovered: hovered_row,
        revision,
        ..
    } = presentation;
    let theme = cx.theme();
    let rename = owner
        .upgrade()
        .and_then(|workspace| workspace.read(cx).inline_rename());
    let active = space == state.active_space;
    let session = state.space_session(space);
    let collapsed_projects = if active {
        &state.collapsed
    } else {
        session.map_or(&state.collapsed, |session| &session.collapsed)
    };
    let show_archived = if active {
        state.show_archived
    } else {
        session.is_some_and(|session| session.show_archived)
    };
    let selected_project = if active {
        state.selected_project
    } else {
        session.and_then(|session| session.selected_project)
    };
    let selected_thread = if active {
        state.selected_thread
    } else {
        session.and_then(|session| session.selected_thread)
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    let mut list = v_flex()
        .id(if active {
            "project-rows"
        } else {
            "project-rows-preview"
        })
        .test_support()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .when_some(scroll, |list, scroll| list.track_scroll(scroll));
    let cached = cache.0.get(
        |rows| rows.matches(revision, space, query, state),
        || ListRows::build(state, revision, space, query),
    );
    let rows = &cached.rows;
    let mut first_project = true;
    for row in rows.iter().copied() {
        let action_owner = owner.clone();
        let menu_owner = owner.clone();
        let keyboard_cursor = cursor == Some(row);
        let pointer_hovered = hovered_row == Some(row);
        match row {
            Row::Project(id) => {
                let Some(project) = cached
                    .projects
                    .get(&id)
                    .and_then(|index| state.snapshot.projects.get(*index))
                    .filter(|project| project.id == id)
                else {
                    continue;
                };
                let collapsed = collapsed_projects.contains(&id) && query.trim().is_empty();
                let selected = selected_project == Some(id) && selected_thread.is_none();
                let revealed = keyboard_cursor || selected;
                let group: SharedString = format!("project-header-{id}").into();
                let toggle_owner = owner.clone();
                let new_owner = owner.clone();
                let error = state
                    .repositories
                    .get(&id)
                    .and_then(|repo| repo.as_ref().err());
                let title = format!(
                    "{}{}",
                    project.name,
                    if project.archived { " · Archived" } else { "" }
                );
                let project_title = if let Some((
                    super::RenameTarget::Project(target),
                    super::RenameSurface::Header,
                    input,
                    error,
                )) = &rename
                    && *target == id
                {
                    inline_editor(input, error.clone(), owner, cx)
                } else {
                    div().child(title.clone()).into_any_element()
                };
                let tooltip = error
                    .map(|error| format!("{} — Root unavailable: {error}", project.name))
                    .unwrap_or_else(|| title.clone());
                let reveal = |button: Button| {
                    button.when(!revealed, |button| {
                        button
                            .invisible()
                            .group_hover(group.clone(), |style| style.visible())
                    })
                };
                list = list.child(
                    div()
                        .group(group.clone())
                        .when(!first_project, |view| {
                            view.mt_1().border_t_1().border_color(theme.border)
                        })
                        .pt_1()
                        .child(
                            ListItem::new(SharedString::from(format!("project-{id}")))
                                .px_2()
                                .py_0p5()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .cursor_default()
                                .selected(selected)
                                .border_l_2()
                                .border_color(if keyboard_cursor {
                                    theme.muted_foreground
                                } else {
                                    theme.transparent
                                })
                                .when(keyboard_cursor, |item| {
                                    item.bg(theme.list_active).text_color(theme.foreground)
                                })
                                .tooltip(move |window, cx| {
                                    Tooltip::new(tooltip.clone()).build(window, cx)
                                })
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(project_title),
                                        )
                                        .when(error.is_some(), |view| {
                                            view.child(
                                                Icon::new(IconName::TriangleAlert)
                                                    .small()
                                                    .text_color(theme.danger),
                                            )
                                        })
                                        .child(
                                            reveal(
                                                Button::new(SharedString::from(format!(
                                                    "new-conversation-{id}"
                                                )))
                                                .ghost()
                                                .xsmall()
                                                .cursor_default()
                                                .icon(IconName::Plus)
                                                .debug_selector(move || {
                                                    format!("new-conversation-{id}")
                                                })
                                                .disabled(
                                                    project.archived
                                                        || state.storage_error.is_some(),
                                                )
                                                .tooltip(if project.archived {
                                                    "Archived project is read-only"
                                                } else {
                                                    "New conversation…"
                                                }),
                                            )
                                            .dropdown_menu(move |menu, window, cx| {
                                                let _ = new_owner.update(cx, |workspace, cx| {
                                                    workspace.select_row(row, false, window, cx)
                                                });
                                                let Some(workspace) = new_owner.upgrade() else {
                                                    return menu;
                                                };
                                                let state = workspace.read(cx).state.read(cx);
                                                menu.item(command_item(
                                                    "OMP",
                                                    Command::NewOmpConversation,
                                                    state,
                                                ))
                                                .item(command_item(
                                                    "Pi",
                                                    Command::NewPiConversation,
                                                    state,
                                                ))
                                                .item(command_item(
                                                    "Claude Code",
                                                    Command::NewClaudeCodeConversation,
                                                    state,
                                                ))
                                                .item(command_item(
                                                    "Codex",
                                                    Command::NewCodexConversation,
                                                    state,
                                                ))
                                                .item(command_item(
                                                    "OpenCode",
                                                    Command::NewOpenCodeConversation,
                                                    state,
                                                ))
                                                .item(command_item(
                                                    "Antigravity",
                                                    Command::NewAntigravityConversation,
                                                    state,
                                                ))
                                            }),
                                        )
                                        .child({
                                            let button = Button::new(SharedString::from(format!(
                                                "collapse-{id}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .cursor_default()
                                            .icon(if collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .tooltip_with_action(
                                                if collapsed {
                                                    "Expand project"
                                                } else {
                                                    "Collapse project"
                                                },
                                                if collapsed {
                                                    &ExpandProject as &dyn Action
                                                } else {
                                                    &CollapseProject
                                                },
                                                Some("ProjectsList"),
                                            )
                                            .on_click(move |_, window, cx| {
                                                cx.stop_propagation();
                                                let _ = toggle_owner.update(cx, |workspace, cx| {
                                                    workspace.select_row(row, false, window, cx)
                                                });
                                                let action: Box<dyn Action> = if collapsed {
                                                    Box::new(ExpandProject)
                                                } else {
                                                    Box::new(CollapseProject)
                                                };
                                                window.dispatch_action(action, cx);
                                            });
                                            if collapsed { button } else { reveal(button) }
                                        }),
                                )
                                .on_click(move |_, window, cx| {
                                    let _ = action_owner.update(cx, |workspace, cx| {
                                        workspace.select_row(row, false, window, cx)
                                    });
                                })
                                .context_menu(move |menu, window, cx| {
                                    row_menu(menu, row, &menu_owner, window, cx)
                                }),
                        ),
                );
                first_project = false;
            }
            Row::Thread(id) => {
                let Some((facts, thread)) = cached.threads.get(&id).and_then(|facts| {
                    let thread = state
                        .snapshot
                        .threads
                        .get(facts.index)
                        .filter(|thread| thread.id == id)?;
                    Some((facts, thread))
                }) else {
                    continue;
                };
                let icon = match thread.kind {
                    ThreadKind::Conversation => harness_icon(&thread.harness),
                    ThreadKind::Factory => Icon::new(IconName::Cpu),
                };
                let nested = thread
                    .subagent
                    .as_ref()
                    .is_some_and(|link| cached.groups.contains_key(&link.parent));
                let tooltip = facts.tooltip.clone();
                let status = facts.status;
                let branch = facts.branch.clone();
                let separator = || div().flex_shrink_0().child("•");
                let mut details = h_flex()
                    .pl_6()
                    .gap_1()
                    .items_center()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.muted_foreground);
                let mut first_detail = true;
                if let Some(group) = cached.groups.get(&id) {
                    let count = match group.count {
                        1 => "1 Subagent".to_owned(),
                        count => format!("{count} Subagents"),
                    };
                    if query.trim().is_empty() {
                        let collapsed = state.collapsed_thread_groups.contains(&id);
                        let toggle_owner = owner.clone();
                        let tooltip = if collapsed {
                            format!("Expand group: {count}")
                        } else {
                            format!("Collapse group: {count}")
                        };
                        details =
                            details.child(
                                Button::new(SharedString::from(format!("thread-group-{id}")))
                                    .ghost()
                                    .xsmall()
                                    .cursor_default()
                                    .icon(if collapsed {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .label(group.urgent.map_or_else(
                                        || SharedString::from(count),
                                        SharedString::from,
                                    ))
                                    .tooltip_with_action(
                                        tooltip,
                                        if collapsed {
                                            &ExpandProject as &dyn Action
                                        } else {
                                            &CollapseProject
                                        },
                                        Some("ProjectsList"),
                                    )
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        let _ = toggle_owner.update(cx, |workspace, cx| {
                                            workspace.cursor = Some(row);
                                            let focus = workspace.projects.read(cx).focus.clone();
                                            focus.focus(window, cx);
                                        });
                                        let action: Box<dyn Action> = if collapsed {
                                            Box::new(ExpandProject)
                                        } else {
                                            Box::new(CollapseProject)
                                        };
                                        window.dispatch_action(action, cx);
                                    }),
                            );
                    } else {
                        details = details.child(count);
                    }
                    first_detail = false;
                }
                if let Some((label, failed)) = status {
                    details = details
                        .when(!first_detail, |view| view.child(separator()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .when(failed, |view| view.text_color(theme.danger))
                                .child(label),
                        );
                    first_detail = false;
                }
                if let Some(branch) = branch {
                    details = details
                        .when(!first_detail, |view| view.child(separator()))
                        .child(
                            h_flex()
                                .min_w_0()
                                .gap_1()
                                .items_center()
                                .child(Icon::new(Lucide::GitBranch).xsmall())
                                .child(div().min_w_0().truncate().child(branch)),
                        );
                    first_detail = false;
                }
                if let Some(reference) = facts.reference.clone() {
                    details = details
                        .when(!first_detail, |view| view.child(separator()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme.mono_font_family.clone())
                                .child(reference),
                        );
                    first_detail = false;
                }
                if thread.archived {
                    details = details
                        .when(!first_detail, |view| view.child(separator()))
                        .child(div().flex_shrink_0().child("Archived"));
                    first_detail = false;
                }
                let untouched = facts.untouched;
                if untouched {
                    details = details
                        .when(!first_detail, |view| view.child(separator()))
                        .child(div().flex_shrink_0().child("Not started"));
                } else if let Some(age) = relative_age(&thread.updated_at, now) {
                    details = details
                        .when(!first_detail, |view| view.child(separator()))
                        .child(div().flex_shrink_0().child(age));
                }
                let hover_owner = owner.clone();
                let rename_owner = owner.clone();
                let rename_reason = facts.rename_reason.clone();
                let archive_owner = owner.clone();
                let archive_reason = facts.archive_reason.clone();
                list = list.child(
                    ListItem::new(SharedString::from(format!("thread-{id}")))
                        .px_2()
                        .when(nested, |item| item.pl_8())
                        .py_1()
                        .text_sm()
                        .text_color(theme.sidebar_foreground)
                        .cursor_default()
                        .selected(selected_thread == Some(id))
                        .border_l_2()
                        .border_color(if keyboard_cursor {
                            theme.muted_foreground
                        } else {
                            theme.transparent
                        })
                        .when(keyboard_cursor, |item| item.bg(theme.list_active))
                        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                        .child(
                            v_flex()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            h_flex().w_4().flex_shrink_0().justify_center().child(
                                                icon.small().text_color(theme.muted_foreground),
                                            ),
                                        )
                                        .child(if let Some((super::RenameTarget::Thread(target), super::RenameSurface::Sidebar, input, error)) = &rename
                                            && *target == id
                                        {
                                            inline_editor(input, error.clone(), owner, cx)
                                        } else {
                                            div().flex_1().min_w_0().truncate().when(untouched, |label| {
                                                label.italic().text_color(theme.muted_foreground)
                                            }).map(|label| match state.is_titling(id) {
                                                true => label.child(ShimmerText::new(thread.title.clone())),
                                                false => label.child(thread.title.clone()),
                                            }).into_any_element()
                                        })
                                        .when(!thread.archived, |view| {
                                            view.child(
                                                h_flex()
                                                    .w(rems(2.75))
                                                    .flex_shrink_0()
                                                    .justify_end()
                                                    .when(!pointer_hovered, |lane| {
                                                        lane.pr_1().children(activity::mark(
                                                            SharedString::from(format!(
                                                                "thread-activity-{}-{id}",
                                                                if active { "rows" } else { "preview" }
                                                            )),
                                                            state.thread_activity(id),
                                                            cx,
                                                        ))
                                                    })
                                                    .when(pointer_hovered, |lane| {
                                                        lane.child(
                                                            h_flex()
                                                                .id(SharedString::from(format!(
                                                                    "thread-actions-{id}"
                                                                )))
                                                                .test_support()
                                                                .gap_0p5()
                                                                .child(
                                                                    Button::new(
                                                                        SharedString::from(format!(
                                                                            "rename-thread-{id}"
                                                                        )),
                                                                    )
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .cursor_default()
                                                                    .icon(Lucide::Pencil)
                                                                    .disabled(
                                                                        rename_reason.is_some(),
                                                                    )
                                                                    .map(|button| {
                                                                        match rename_reason {
                                                                            Some(reason) => button
                                                                                .tooltip(reason),
                                                                            None => button
                                                                                .tooltip_with_action(
                                                                                    Command::RenameThread.label(),
                                                                                    &RenameThread,
                                                                                    Some("Workspace"),
                                                                                ),
                                                                        }
                                                                    })
                                                                    .on_click(
                                                                        move |_, window, cx| {
                                                                            cx.stop_propagation();
                                                                            let _ =
                                                                                rename_owner.update(
                                                                                    cx,
                                                                                    |workspace, cx| {
                                                                                        workspace.rename_thread(id, window, cx);
                                                                                    },
                                                                                );
                                                                        },
                                                                    ),
                                                                )
                                                                .child(
                                                                    Button::new(
                                                                        SharedString::from(format!(
                                                                            "archive-thread-{id}"
                                                                        )),
                                                                    )
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .cursor_default()
                                                                    .icon(Lucide::Archive)
                                                                    .disabled(
                                                                        archive_reason.is_some(),
                                                                    )
                                                                    .map(|button| {
                                                                        match archive_reason {
                                                                            Some(reason) => button
                                                                                .tooltip(reason),
                                                                            None => button
                                                                                .tooltip_with_action(
                                                                                    Command::ArchiveThread.label(),
                                                                                    &ArchiveThread,
                                                                                    Some("Workspace"),
                                                                                ),
                                                                        }
                                                                    })
                                                                    .on_click(
                                                                        move |_, window, cx| {
                                                                            cx.stop_propagation();
                                                                            let _ =
                                                                                archive_owner.update(
                                                                                    cx,
                                                                                    |workspace, cx| {
                                                                                        workspace.archive_thread(id, window, cx);
                                                                                    },
                                                                                );
                                                                        },
                                                                    ),
                                                                ),
                                                        )
                                                    }),
                                            )
                                        }),
                                )
                                .child(details),
                        )
                        .on_hover(move |hovered, _, cx| {
                            let _ = hover_owner.update(cx, |workspace, cx| {
                                workspace.set_sidebar_row_hovered(row, *hovered, cx)
                            });
                        })
                        .on_click(move |_, window, cx| {
                            let _ = action_owner.update(cx, |workspace, cx| {
                                workspace.select_row(row, true, window, cx)
                            });
                        })
                        .context_menu(move |menu, window, cx| {
                            row_menu(menu, row, &menu_owner, window, cx)
                        }),
                );
            }
        }
    }
    let empty = state
        .snapshot
        .projects
        .iter()
        .filter(|project| state.project_in_space(project.id, space))
        .all(|project| project.archived && !show_archived);
    if empty {
        list = list.child(
            v_flex()
                .p_3()
                .gap_2()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "“{}” has no visible projects. Add an existing Git working tree to begin.",
                    state
                        .spaces
                        .iter()
                        .find(|item| item.id == space)
                        .map_or("", |item| item.name.as_str())
                ))
                .child(
                    Button::new("add-project-empty")
                        .small()
                        .ghost()
                        .cursor_default()
                        .label("Add project…")
                        .disabled(Command::AddProject.disabled_reason(state).is_some())
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Command::AddProject.action(), cx)
                        }),
                ),
        );
    } else if rows.is_empty() {
        list = list.child(
            div()
                .p_3()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(format!("No threads match “{}”", query.trim())),
        );
    }
    list.into_any_element()
}

pub(in crate::ui) fn render(
    state: &AppState,
    owner: &WeakEntity<Workspace>,
    presentation: SidebarPresentation<'_>,
    search: &Entity<InputState>,
    scroll: &ScrollHandle,
    cache: &mut RowsCache,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let rename = owner
        .upgrade()
        .and_then(|workspace| workspace.read(cx).inline_rename());
    let query = search.read(cx).value();
    let slide = presentation.slide;
    let list = render_list(
        state,
        owner,
        state.active_space,
        presentation,
        &query,
        Some(scroll),
        cache,
        cx,
    );
    let preview = presentation.neighbor.filter(|_| slide != 0.).map(|space| {
        render_list(
            state,
            owner,
            space,
            SidebarPresentation {
                cursor: None,
                hovered: None,
                ..presentation
            },
            presentation.neighbor_query,
            presentation.neighbor_scroll,
            cache,
            cx,
        )
    });
    let new_owner = owner.clone();
    let search_owner = owner.clone();
    let search_next_owner = owner.clone();
    let space_menu_owner = owner.clone();
    let space_title = match &rename {
        Some((super::RenameTarget::Space(id), super::RenameSurface::Header, input, error))
            if *id == state.active_space =>
        {
            inline_editor(input, error.clone(), owner, cx)
        }
        _ => crate::ui::commands::button("space-switcher", Command::SwitchSpace, owner, state)
            .label(state.active_space_name().to_owned())
            .icon(IconName::ChevronDown)
            .flex_1()
            .min_w_0()
            .debug_selector(|| "space-switcher".to_owned())
            .into_any_element(),
    };
    let swipe_owner = owner.clone();
    v_flex()
        .size_full()
        .relative()
        .bg(theme.sidebar)
        .text_color(theme.sidebar_foreground)
        .children(crate::ui::theme::grain::layer(crate::ui::theme::grain(cx)))
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            |_, window, cx| window.dispatch_action(Box::new(PreviousSpace), cx),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Forward),
            |_, window, cx| window.dispatch_action(Box::new(NextSpace), cx),
        )
        .on_scroll(move |event, window, cx| {
            let _ = swipe_owner.update(cx, |workspace, cx| {
                workspace.swipe_space(event, window, cx);
            });
        })
        .child(
            h_flex()
                .id("thread-search-row")
                .flex_shrink_0()
                .h(TITLE_BAR_HEIGHT)
                .when(cfg!(target_os = "macos"), |row| {
                    row.pl(TRAFFIC_LIGHTS_WIDTH)
                })
                .pr_1()
                .items_center()
                .border_b_1()
                .border_color(theme.title_bar_border)
                .child(
                    div()
                        .id("thread-search")
                        .flex_1()
                        .min_w_0()
                        .key_context("NativeInput ProjectSearch")
                        .on_action(move |_: &Dismiss, window, cx| {
                            let _ = search_owner.update(cx, |workspace, cx| {
                                workspace.leave_thread_search(true, window, cx)
                            });
                        })
                        .on_action(move |_: &SelectNext, window, cx| {
                            let _ = search_next_owner.update(cx, |workspace, cx| {
                                workspace.leave_thread_search(false, window, cx)
                            });
                        })
                        .child(
                            Input::new(search)
                                .small()
                                .appearance(false)
                                .cleanable(true)
                                .prefix(
                                    Icon::new(IconName::Search)
                                        .small()
                                        .text_color(theme.muted_foreground),
                                ),
                        ),
                ),
        )
        .child(
            h_flex()
                .id("space-toolbar")
                .flex_shrink_0()
                .gap_1()
                .p_2()
                .items_center()
                .child(space_title)
                .child(
                    crate::ui::commands::button("new-space", Command::NewSpace, owner, state)
                        .label("")
                        .icon(IconName::Plus)
                        .tooltip(
                            Command::NewSpace
                                .disabled_reason(state)
                                .unwrap_or_else(|| Command::NewSpace.label().into()),
                        )
                        .debug_selector(|| "new-space".to_owned()),
                )
                .child(
                    Button::new("space-menu")
                        .ghost()
                        .small()
                        .icon(IconName::Ellipsis)
                        .tooltip("Manage space")
                        .dropdown_menu(move |menu, _, cx| {
                            let Some(workspace) = space_menu_owner.upgrade() else {
                                return menu;
                            };
                            let state = workspace.read(cx).state.read(cx);
                            menu.item(command_item(
                                Command::RenameSpace.label(),
                                Command::RenameSpace,
                                state,
                            ))
                            .item(command_item(
                                Command::MoveProjectToSpace.label(),
                                Command::MoveProjectToSpace,
                                state,
                            ))
                            .separator()
                            .item(command_item(
                                Command::DeleteSpace.label(),
                                Command::DeleteSpace,
                                state,
                            ))
                        }),
                ),
        )
        .when(state.registering, |view| {
            view.child(
                div()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Inspecting working tree…"),
            )
        })
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    v_flex()
                        .relative()
                        .size_full()
                        .left(relative(slide))
                        .child(list),
                )
                .when_some(preview, |view, preview| {
                    view.child(
                        v_flex()
                            .absolute()
                            .top_0()
                            .size_full()
                            .left(relative(slide - slide.signum()))
                            .child(preview),
                    )
                })
                .when(slide != 0., |view| {
                    view.child(div().absolute().inset_0().block_mouse_except_scroll())
                }),
        )
        .child(
            h_flex()
                .id("sidebar-toolbar")
                .flex_shrink_0()
                .gap_1()
                .p_1()
                .items_center()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    Button::new("toggle-projects")
                        .ghost()
                        .small()
                        .cursor_default()
                        .icon(IconName::PanelLeftClose)
                        .tooltip_with_action(
                            Command::ToggleProjects.label(),
                            &ToggleProjects,
                            Some("Workspace"),
                        )
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ToggleProjects), cx)
                        }),
                )
                .child(
                    Button::new("show-archived")
                        .ghost()
                        .small()
                        .cursor_default()
                        .icon(Lucide::Archive)
                        .selected(state.show_archived)
                        .toggled(state.show_archived)
                        .tooltip(Command::ShowArchived.label())
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ShowArchived), cx)
                        }),
                )
                .child(
                    Button::new("search-threads")
                        .ghost()
                        .small()
                        .cursor_default()
                        .icon(IconName::Search)
                        .tooltip_with_action(
                            Command::SearchThreads.label(),
                            &SearchThreads,
                            Some("ProjectsList"),
                        )
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(SearchThreads), cx)
                        }),
                )
                .child(div().flex_1())
                .child(
                    Button::new("add-project")
                        .ghost()
                        .small()
                        .cursor_default()
                        .icon(Lucide::FolderPlus)
                        .disabled(Command::AddProject.disabled_reason(state).is_some())
                        .tooltip(
                            Command::AddProject
                                .disabled_reason(state)
                                .unwrap_or_else(|| Command::AddProject.label().to_owned()),
                        )
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(AddProject), cx)),
                )
                .child(
                    Button::new("new-thread")
                        .ghost()
                        .small()
                        .cursor_default()
                        .icon(IconName::Plus)
                        .tooltip("New tab…")
                        .dropdown_menu(move |menu, _, cx| {
                            let Some(workspace) = new_owner.upgrade() else {
                                return menu;
                            };
                            let state = workspace.read(cx).state.read(cx);
                            menu.item(
                                command_item(
                                    "OMP conversation",
                                    Command::NewOmpConversation,
                                    state,
                                )
                                .icon(harness_icon("omp")),
                            )
                            .item(
                                command_item("Pi conversation", Command::NewPiConversation, state)
                                    .icon(harness_icon("pi")),
                            )
                            .item(
                                command_item(
                                    "Claude Code conversation",
                                    Command::NewClaudeCodeConversation,
                                    state,
                                )
                                .icon(harness_icon("claude-code")),
                            )
                            .item(
                                command_item(
                                    "Codex conversation",
                                    Command::NewCodexConversation,
                                    state,
                                )
                                .icon(harness_icon("codex")),
                            )
                            .item(
                                command_item(
                                    "OpenCode conversation",
                                    Command::NewOpenCodeConversation,
                                    state,
                                )
                                .icon(harness_icon("opencode")),
                            )
                            .item(
                                command_item(
                                    "Antigravity conversation",
                                    Command::NewAntigravityConversation,
                                    state,
                                )
                                .icon(harness_icon("antigravity")),
                            )
                            .item(
                                command_item("Factory thread", Command::NewFactoryThread, state)
                                    .icon(IconName::Cpu),
                            )
                            .item(command_item(
                                Command::NewTerminal.label(),
                                Command::NewTerminal,
                                state,
                            ))
                        }),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Row, relative_age, visible_outline};
    use crate::model::{Project, ProjectDefaults, SubagentLink, Thread, ThreadKind};
    use std::collections::HashSet;
    use uuid::Uuid;

    fn project(name: &str) -> Project {
        Project {
            id: Uuid::new_v4(),
            name: name.into(),
            root: "/nonexistent".into(),
            archived: false,
            defaults: ProjectDefaults::default(),
        }
    }

    fn thread(project: &Project, title: &str, archived: bool) -> Thread {
        Thread {
            id: Uuid::new_v4(),
            project_id: project.id,
            kind: ThreadKind::Conversation,
            factory: None,
            title: title.into(),
            harness: "omp".into(),
            session_ref: None,
            remote: None,
            execution_started: false,
            model: None,
            effort: None,
            permission_mode: None,
            worktree_id: None,
            pull_request: None,
            issues: Vec::new(),
            subagent: None,
            draft: String::new(),
            attachments: Vec::new(),
            submission: None,
            queued: Vec::new(),
            archived,
            created_at: "2026-09-16T12:00:00Z".into(),
            updated_at: "2026-09-16T12:00:00Z".into(),
        }
    }

    fn visible_rows(
        projects: &[Project],
        threads: &[Thread],
        collapsed: &HashSet<Uuid>,
        show_archived: bool,
        query: &str,
    ) -> Vec<Row> {
        visible_outline(
            projects,
            threads,
            collapsed,
            &HashSet::new(),
            None,
            show_archived,
            query,
        )
        .rows
    }

    fn child(project: &Project, parent: Uuid, title: &str) -> Thread {
        let mut child = thread(project, title, false);
        child.subagent = Some(SubagentLink {
            parent,
            request_id: title.into(),
            turn: None,
        });
        child
    }

    #[test]
    fn thread_groups_keep_the_parent_position_and_reveal_selected_and_matching_children() {
        let project = project("Editor");
        let parent = thread(&project, "Parser", false);
        let mut older = child(&project, parent.id, "Review");
        older.created_at = "2026-09-10T12:00:00Z".into();
        older.updated_at = "2026-09-21T12:00:00Z".into();
        let newer = child(&project, parent.id, "Tests");
        let mut other = thread(&project, "Release", false);
        other.updated_at = "2026-09-20T12:00:00Z".into();
        let p = Row::Project(project.id);
        let h = Row::Thread(parent.id);
        let a = Row::Thread(older.id);
        let b = Row::Thread(newer.id);
        let r = Row::Thread(other.id);
        let selected = newer.id;
        let folded = HashSet::from([parent.id]);
        let projects = [project];
        let threads = [newer, parent, other, older];
        let list = |groups: &HashSet<Uuid>, selected, query: &str| {
            visible_outline(
                &projects,
                &threads,
                &HashSet::new(),
                groups,
                selected,
                false,
                query,
            )
        };
        assert_eq!(list(&HashSet::new(), None, "").rows, [p, r, h, a, b]);
        assert_eq!(list(&folded, None, "").rows, [p, r, h]);
        assert_eq!(list(&folded, Some(selected), "").rows, [p, r, h, b]);
        let results = list(&folded, Some(selected), "review");
        assert_eq!(results.rows, [p, h, a]);
        assert_eq!(results.first_match, Some(a));
        assert_eq!(list(&folded, None, "parser").rows, [p, h, a, b]);
    }

    #[test]
    fn thread_groups_never_hide_orphans_or_leak_archived_threads() {
        let project = project("Editor");
        let parent = thread(&project, "Parser", true);
        let live = child(&project, parent.id, "Review");
        let mut archived = child(&project, parent.id, "Tests");
        archived.archived = true;
        let orphan = child(&project, Uuid::new_v4(), "Other");
        let p = Row::Project(project.id);
        let h = Row::Thread(parent.id);
        let a = Row::Thread(live.id);
        let b = Row::Thread(archived.id);
        let o = Row::Thread(orphan.id);
        let projects = [project];
        let threads = [parent, live, archived, orphan];
        let open = HashSet::new();
        assert_eq!(
            visible_rows(&projects, &threads, &open, false, ""),
            [p, a, o]
        );
        assert_eq!(
            visible_rows(&projects, &threads, &open, true, ""),
            [p, h, a, b, o]
        );
        assert!(visible_rows(&projects, &threads, &open, false, "tests").is_empty());
    }

    #[test]
    fn search_filters_threads_and_ignores_collapse() {
        let (dungeon, lighting) = (project("masters-of-the-dungeon"), project("lighting"));
        let threads = [
            thread(&dungeon, "Make the spritesheet pluggable", false),
            thread(&dungeon, "Simplify staged changes", false),
            thread(&dungeon, "Archived sprite work", true),
            thread(&lighting, "Implement handoff", false),
        ];
        let projects = [dungeon.clone(), lighting.clone()];
        let collapsed = HashSet::from([dungeon.id]);

        assert_eq!(
            visible_rows(&projects, &threads, &collapsed, false, ""),
            [
                Row::Project(dungeon.id),
                Row::Project(lighting.id),
                Row::Thread(threads[3].id),
            ]
        );
        assert_eq!(
            visible_rows(&projects, &threads, &collapsed, false, "  SPRITE "),
            [Row::Project(dungeon.id), Row::Thread(threads[0].id)]
        );
        assert_eq!(
            visible_rows(&projects, &threads, &collapsed, true, "sprite"),
            [
                Row::Project(dungeon.id),
                Row::Thread(threads[0].id),
                Row::Thread(threads[2].id),
            ]
        );
        assert_eq!(
            visible_rows(&projects, &threads, &collapsed, false, "light"),
            [Row::Project(lighting.id), Row::Thread(threads[3].id)]
        );
        assert!(visible_rows(&projects, &threads, &collapsed, false, "nothing").is_empty());
    }

    #[test]
    fn threads_are_ordered_by_last_touched_within_each_project() {
        let (dungeon, lighting) = (project("masters-of-the-dungeon"), project("lighting"));
        let touched = |mut thread: Thread, at: &str| {
            thread.updated_at = at.into();
            thread
        };
        let threads = [
            touched(thread(&dungeon, "Oldest", false), "2026-09-10T08:00:00Z"),
            touched(thread(&dungeon, "Unreadable", false), ""),
            touched(thread(&dungeon, "Newest", false), "2026-09-21T17:30:00Z"),
            touched(thread(&lighting, "Lighting", false), "2026-09-22T09:00:00Z"),
            touched(thread(&dungeon, "Middle", false), "2026-09-15T12:00:00Z"),
        ];
        let projects = [dungeon.clone(), lighting.clone()];
        let collapsed = HashSet::new();

        let expected = [
            Row::Project(dungeon.id),
            Row::Thread(threads[2].id),
            Row::Thread(threads[4].id),
            Row::Thread(threads[0].id),
            Row::Thread(threads[1].id),
            Row::Project(lighting.id),
            Row::Thread(threads[3].id),
        ];
        assert_eq!(
            visible_rows(&projects, &threads, &collapsed, false, ""),
            expected
        );
        assert_eq!(
            visible_rows(&projects, &threads, &collapsed, false, "e"),
            [
                Row::Project(dungeon.id),
                Row::Thread(threads[2].id),
                Row::Thread(threads[4].id),
                Row::Thread(threads[0].id),
                Row::Thread(threads[1].id),
            ]
        );
    }

    #[test]
    fn sideways_swipe_steps_one_space_per_gesture() {
        use super::{Command, SpaceSwipe};
        use gpui_kit::{TouchPhase, point};
        use std::time::{Duration, Instant};

        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut swipe = SpaceSwipe::default();

        assert_eq!(swipe.feed(point(50., 2.), TouchPhase::Started, at(0)), None);
        assert_eq!(swipe.feed(point(40., 1.), TouchPhase::Moved, at(16)), None);
        assert_eq!(swipe.progress(), Some(90.));
        assert!(!swipe.needs_idle_release());
        assert_eq!(swipe.feed(point(10., 0.), TouchPhase::Moved, at(500)), None);
        assert_eq!(swipe.progress(), Some(100.));
        assert_eq!(
            swipe.feed(point(0., 0.), TouchPhase::Ended, at(516)),
            Some(Command::PreviousSpace)
        );
        assert_eq!(
            swipe.feed(point(200., 0.), TouchPhase::Moved, at(532)),
            None
        );
        assert_eq!(swipe.release(), None);

        assert_eq!(
            swipe.feed(point(-90., 0.), TouchPhase::Moved, at(700)),
            None
        );
        assert!(swipe.needs_idle_release());
        assert_eq!(swipe.release(), Some(Command::NextSpace));

        assert_eq!(
            swipe.feed(point(90., 300.), TouchPhase::Started, at(800)),
            None
        );
        assert_eq!(swipe.feed(point(90., 0.), TouchPhase::Moved, at(816)), None);
        assert_eq!(swipe.release(), None);

        assert_eq!(
            swipe.feed(point(-60., 0.), TouchPhase::Moved, at(1200)),
            None
        );
        assert_eq!(swipe.release(), None);
        assert_eq!(
            swipe.feed(point(-60., 0.), TouchPhase::Moved, at(1600)),
            None
        );
        assert_eq!(swipe.release(), None);
    }

    #[test]
    fn swipe_preview_reverses_and_cancels_without_momentum_switching() {
        use super::SpaceSwipe;
        use gpui_kit::{TouchPhase, point};
        use std::time::{Duration, Instant};

        let start = Instant::now();
        let mut swipe = SpaceSwipe::default();
        let mut feed = |x, phase, ms| {
            let command = swipe.feed(point(x, 0.), phase, start + Duration::from_millis(ms));
            (command, swipe.progress())
        };
        assert_eq!(feed(-100., TouchPhase::Started, 0), (None, Some(-100.)));
        assert_eq!(feed(80., TouchPhase::Moved, 16), (None, Some(-20.)));
        assert_eq!(feed(0., TouchPhase::Ended, 32), (None, None));
        assert_eq!(feed(-100., TouchPhase::Moved, 48), (None, None));
        assert_eq!(feed(20., TouchPhase::Started, 64), (None, Some(20.)));
        swipe.finish();
        assert_eq!(swipe.progress(), None);
        assert_eq!(
            swipe.feed(
                point(100., 0.),
                TouchPhase::Moved,
                start + Duration::from_millis(80)
            ),
            None
        );
    }

    #[test]
    fn rows_are_rebuilt_only_for_a_new_key() {
        use super::Slots;
        let mut slots = Slots::default();
        let mut builds = 0;
        let mut get = |slots: &mut Slots<(u64, char)>, key: (u64, char)| {
            *slots.get(
                |cached| *cached == key,
                || {
                    builds += 1;
                    key
                },
            )
        };
        assert_eq!(get(&mut slots, (1, 'a')), (1, 'a'));
        assert_eq!(get(&mut slots, (1, 'a')), (1, 'a'));
        assert_eq!(get(&mut slots, (1, 'b')), (1, 'b'));
        assert_eq!(get(&mut slots, (1, 'a')), (1, 'a'));
        assert_eq!(get(&mut slots, (2, 'a')), (2, 'a'));
        assert_eq!(slots.0, [(1, 'b'), (2, 'a')]);
        assert_eq!(builds, 3);
    }

    #[test]
    fn tracker_reference_is_compact() {
        use crate::model::{PullRequestLink, PullRequestState};
        let pr = |work_items: Vec<u64>| PullRequestLink {
            id: 3170,
            url: String::new(),
            title: String::new(),
            state: PullRequestState::Active,
            work_items,
            archived_on_close: false,
        };
        assert_eq!(super::tracker_reference(None, None), None);
        assert_eq!(
            super::tracker_reference(None, Some(42)).as_deref(),
            Some("#42")
        );
        assert_eq!(
            super::tracker_reference(Some(&pr(vec![])), None).as_deref(),
            Some("!3170")
        );
        assert_eq!(
            super::tracker_reference(Some(&pr(vec![2596])), None).as_deref(),
            Some("!3170 #2596")
        );
        assert_eq!(
            super::tracker_reference(Some(&pr(vec![1, 2, 3, 4])), None).as_deref(),
            Some("!3170 #1 #2 +2")
        );
    }

    #[test]
    fn relative_age_uses_compact_units() {
        let base = "2026-09-16T12:00:00Z";
        let now = super::unix_seconds(base).expect("valid timestamp");
        assert_eq!(now, 1_789_560_000);
        let age = |seconds| relative_age(base, now + seconds);
        assert_eq!(age(-30).as_deref(), Some("now"));
        assert_eq!(age(59).as_deref(), Some("now"));
        assert_eq!(age(5 * 60).as_deref(), Some("5m"));
        assert_eq!(age(3 * 3_600).as_deref(), Some("3h"));
        assert_eq!(age(2 * 86_400).as_deref(), Some("2d"));
        assert_eq!(age(21 * 86_400).as_deref(), Some("3w"));
        assert_eq!(age(65 * 86_400).as_deref(), Some("2mo"));
        assert_eq!(age(400 * 86_400).as_deref(), Some("1y"));
    }

    #[test]
    fn unreadable_timestamps_have_no_age() {
        assert_eq!(relative_age("", 0), None);
        assert_eq!(relative_age("yesterday", 0), None);
        assert_eq!(relative_age("2026-13-01T00:00:00Z", 0), None);
    }
}
