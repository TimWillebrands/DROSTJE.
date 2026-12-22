use crate::ui::{
    commands::{Command, button},
    factory,
    workspace::Workspace,
};
use crate::{
    app::{AppState, SidebarTab},
    model::ThreadId,
};
use gpui_kit::{
    component::{
        ActiveTheme, IconName, Sizable, h_flex,
        spinner::Spinner,
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};

pub(in crate::ui) struct SidebarLayout {
    id: ThreadId,
    width: f32,
    open: bool,
    owner: WeakEntity<Workspace>,
    sizes: std::rc::Rc<
        std::cell::RefCell<
            std::collections::BTreeMap<
                ThreadId,
                Entity<gpui_kit::component::resizable::ResizableState>,
            >,
        >,
    >,
}

impl SidebarLayout {
    pub(in crate::ui) fn new(
        state: &AppState,
        id: ThreadId,
        owner: &WeakEntity<Workspace>,
        cx: &App,
    ) -> Self {
        Self {
            id,
            width: state.thread_sidebar_width(id),
            open: state.thread_sidebar_open(id),
            sizes: owner
                .upgrade()
                .map(|owner| owner.read(cx).sidebar_sizes.clone())
                .unwrap_or_default(),
            owner: owner.clone(),
        }
    }

    pub(in crate::ui) fn wrap(self, content: AnyElement, sidebar: AnyElement) -> AnyElement {
        if !self.open {
            return h_flex()
                .size_full()
                .min_w_0()
                .min_h_0()
                .items_stretch()
                .child(div().flex_1().min_w_0().h_full().child(content))
                .child(sidebar)
                .into_any_element();
        }
        SidebarSplit {
            layout: self,
            content,
            sidebar,
        }
        .into_any_element()
    }
}

#[derive(IntoElement)]
struct SidebarSplit {
    layout: SidebarLayout,
    content: AnyElement,
    sidebar: AnyElement,
}
impl RenderOnce for SidebarSplit {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel};
        let layout = self.layout;
        let existing = layout.sizes.borrow().get(&layout.id).cloned();
        let sizes = existing.unwrap_or_else(|| {
            let state = cx.new(|_| ResizableState::default());
            layout.sizes.borrow_mut().insert(layout.id, state.clone());
            state
        });
        h_resizable(SharedString::from(format!("thread-split-{}", layout.id)))
            .with_state(&sizes)
            .child(
                resizable_panel()
                    .size_range(px(240.)..Pixels::MAX)
                    .child(self.content),
            )
            .child(
                resizable_panel()
                    .size(px(layout.width.clamp(180., 1600.)))
                    .size_range(px(180.)..px(1600.))
                    .flex_none()
                    .child(self.sidebar),
            )
            .on_resize(move |sizes, _, cx| {
                if let Some(width) = sizes.read(cx).sizes().get(1).copied() {
                    let owner = layout.owner.clone();
                    let id = layout.id;
                    cx.defer(move |cx| {
                        let _ = owner.update(cx, |workspace, cx| {
                            workspace.state.update(cx, |state, _| {
                                state.set_thread_sidebar_width(id, f32::from(width))
                            });
                        });
                    });
                }
            })
    }
}

fn tabs(conversation: bool, review: bool, details: bool, issues: bool) -> Vec<SidebarTab> {
    let mut tabs = Vec::with_capacity(if conversation { 8 } else { 3 });
    if conversation {
        tabs.push(SidebarTab::Changes);
        if details {
            tabs.push(SidebarTab::Details);
        }
        if review {
            tabs.push(SidebarTab::Review);
        }
    }
    tabs.push(SidebarTab::Output);
    if issues {
        tabs.push(SidebarTab::Issues);
    }
    tabs.push(SidebarTab::Terminal);
    if conversation {
        tabs.push(SidebarTab::Agents);
        tabs.push(SidebarTab::Browser);
    }
    tabs
}

fn label(tab: SidebarTab) -> &'static str {
    match tab {
        SidebarTab::Changes => "Changes",
        SidebarTab::Details => "Details",
        SidebarTab::Issues => "Issues",
        SidebarTab::Output => "Output",
        SidebarTab::Terminal => "Terminal",
        SidebarTab::Agents => "Agents",
        SidebarTab::Browser => "Browser",
        SidebarTab::Review => "Review",
    }
}

fn toggle_command(tab: SidebarTab) -> Command {
    match tab {
        SidebarTab::Changes | SidebarTab::Details => Command::ToggleConversationDiffs,
        SidebarTab::Issues => Command::ToggleThreadIssues,
        SidebarTab::Output => Command::ToggleOutput,
        SidebarTab::Terminal => Command::ToggleTerminal,
        SidebarTab::Agents => Command::ToggleAgents,
        SidebarTab::Browser => Command::ToggleBrowser,
        SidebarTab::Review => Command::ToggleReview,
    }
}

pub(in crate::ui) fn render(
    state: &AppState,
    id: ThreadId,
    conversation: bool,
    owner: &WeakEntity<Workspace>,
    output_scroll: &ScrollHandle,
    network: Option<&Entity<crate::ui::network::NetworkPanel>>,
    cx: &App,
) -> AnyElement {
    let open = state.thread_sidebar_open(id);
    let has_review = state
        .snapshot
        .threads
        .iter()
        .any(|thread| thread.id == id && thread.pull_request.is_some());
    let has_details = owner.upgrade().is_some_and(|owner| {
        owner
            .read(cx)
            .tool_detail
            .as_ref()
            .is_some_and(|(thread, _)| *thread == id)
    });
    let tabs = tabs(
        conversation,
        has_review,
        has_details,
        state.has_thread_issues(id),
    );
    let active = Some(state.thread_sidebar_tab(id))
        .filter(|tab| tabs.contains(tab))
        .unwrap_or(tabs[0]);
    let toggle = button(
        "toggle-thread-sidebar",
        toggle_command(active),
        owner,
        state,
    )
    .label("")
    .icon(if open {
        IconName::ChevronRight
    } else {
        IconName::ChevronLeft
    })
    .tooltip(if open { "Hide sidebar" } else { "Show sidebar" })
    .debug_selector(|| "toggle-thread-sidebar".into());
    if !open {
        return v_flex()
            .w(rems(2.5))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .border_l_1()
            .border_color(cx.theme().border)
            .pt_2()
            .child(toggle)
            .into_any_element();
    }
    let selected = tabs.iter().position(|tab| *tab == active).unwrap_or(0);
    let tab_owner = owner.clone();
    let terminal_reason = owner.upgrade().and_then(|workspace| {
        let workspace = workspace.read(cx);
        if workspace.sidebar_terminal(id).is_some() {
            return None;
        }
        workspace
            .thread_terminals
            .get(&id)
            .and_then(|entry| entry.error.clone())
            .or_else(|| super::thread_terminal_location(state, id).err())
    });
    let loading = match active {
        SidebarTab::Changes => state.conversation_diff(id).is_none_or(|diff| diff.loading),
        SidebarTab::Review => state.review_state(id).is_some_and(|review| review.loading),
        SidebarTab::Terminal
        | SidebarTab::Details
        | SidebarTab::Issues
        | SidebarTab::Output
        | SidebarTab::Agents
        | SidebarTab::Browser => false,
    };
    let header = TabBar::new("thread-sidebar-tabs")
        .menu(true)
        .selected_index(selected)
        .children(tabs.iter().map(|tab| {
            Tab::new()
                .label(label(*tab))
                .disabled(*tab == SidebarTab::Terminal && terminal_reason.is_some())
        }))
        .on_click(move |ix, window, cx| {
            let Some(tab) = tabs.get(*ix).copied() else {
                return;
            };
            let _ = tab_owner.update(cx, |workspace, cx| {
                if tab == SidebarTab::Terminal {
                    workspace.dispatch_sidebar_terminal(id, window, cx);
                } else {
                    workspace.show_sidebar_tab(id, tab, window, cx);
                }
            });
        })
        .suffix(
            h_flex()
                .h_full()
                .items_center()
                .gap_1()
                .px_1()
                .when(loading, |row| row.child(Spinner::new().xsmall()))
                .when(active == SidebarTab::Review, |row| {
                    row.child(
                        button("refresh-review", Command::RefreshReview, owner, state)
                            .label("Refresh")
                            .debug_selector(|| "refresh-review".into()),
                    )
                })
                .when(active == SidebarTab::Changes, |row| {
                    row.child(
                        button(
                            "refresh-conversation-diff",
                            Command::RefreshConversationDiff,
                            owner,
                            state,
                        )
                        .label("Refresh")
                        .debug_selector(|| "refresh-conversation-diff".into()),
                    )
                })
                .child(toggle),
        );
    let body = match active {
        SidebarTab::Changes => crate::ui::changes::render(state, id, owner, cx),
        SidebarTab::Details => owner
            .upgrade()
            .and_then(|workspace| {
                let workspace = workspace.read(cx);
                let (_, tool) = workspace
                    .tool_detail
                    .as_ref()
                    .filter(|(thread, _)| *thread == id)?;
                Some(
                    div()
                        .id("thread-details-inspector")
                        .debug_selector(|| "thread-details-inspector".into())
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_y_scroll()
                        .track_scroll(output_scroll)
                        .p_3()
                        .child(super::overlays::render_details(
                            workspace, id, tool, owner, cx,
                        ))
                        .into_any_element(),
                )
            })
            .unwrap_or_else(|| div().p_3().child("No details selected").into_any_element()),
        SidebarTab::Review => crate::ui::changes::review::render(state, id, owner, cx),
        SidebarTab::Issues => owner
            .upgrade()
            .and_then(|owner| owner.read(cx).issue_reader(id, cx))
            .map(|reader| reader.into_any_element())
            .unwrap_or_else(|| {
                div()
                    .p_3()
                    .child("Issues are unavailable; reopen this Thread")
                    .into_any_element()
            }),
        SidebarTab::Browser => owner
            .upgrade()
            .and_then(|owner| owner.read(cx).sidebar_browser(id))
            .map(|pane| pane.into_any_element())
            .unwrap_or_else(|| {
                v_flex()
                    .p_3()
                    .gap_2()
                    .child("No browser session")
                    .child(
                        button("open-sidebar-browser", Command::ToggleBrowser, owner, state)
                            .label("Open browser"),
                    )
                    .into_any_element()
            }),
        SidebarTab::Terminal => terminal_body(id, owner, state, cx),
        SidebarTab::Output => div()
            .flex_1()
            .min_h_0()
            .child(factory::output(state, id, owner, output_scroll, cx))
            .into_any_element(),
        SidebarTab::Agents => network
            .cloned()
            .map(|panel| panel.into_any_element())
            .unwrap_or_else(|| {
                div()
                    .p_3()
                    .child("Network view is unavailable; reopen this Thread")
                    .into_any_element()
            }),
    };
    v_flex()
        .id("thread-sidebar")
        .debug_selector(|| "thread-sidebar".into())
        .w_full()
        .h_full()
        .min_w_0()
        .min_h_0()
        .flex_shrink_0()
        .border_l_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().sidebar)
        .child(header)
        .when_some(terminal_reason, |panel, reason| {
            panel.child(
                div()
                    .px_3()
                    .py_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(reason),
            )
        })
        .child(body)
        .into_any_element()
}

fn terminal_body(
    id: ThreadId,
    owner: &WeakEntity<Workspace>,
    state: &AppState,
    cx: &App,
) -> AnyElement {
    let Some(workspace) = owner.upgrade() else {
        return div().into_any_element();
    };
    let workspace = workspace.read(cx);
    if let Some(entry) = workspace.thread_terminals.get(&id) {
        if let Some(pane) = &entry.pane {
            return div()
                .id("thread-terminal")
                .debug_selector(|| "thread-terminal".into())
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(pane.clone())
                .into_any_element();
        }
        if let Some(error) = &entry.error {
            return v_flex()
                .p_3()
                .gap_2()
                .child(error.clone())
                .child(
                    button(
                        "retry-thread-terminal",
                        Command::RestartTerminal,
                        owner,
                        state,
                    )
                    .label("Retry terminal"),
                )
                .into_any_element();
        }
    }
    v_flex()
        .p_3()
        .gap_2()
        .child(Spinner::new().small())
        .child("Opening terminal…")
        .into_any_element()
}
