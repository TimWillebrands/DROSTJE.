use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum TabScope {
    Others,
    All,
}

pub(in crate::ui) const NO_TAB_TO_CLOSE: &str = "Open a tab first";
pub(in crate::ui) const NO_OTHER_TABS: &str = "No other tabs in this group";

pub(super) fn tabs_in_scope<T: Copy + PartialEq>(
    group: &[T],
    target: T,
    scope: TabScope,
) -> Vec<T> {
    if !group.contains(&target) {
        return Vec::new();
    }
    match scope {
        TabScope::Others => group.iter().copied().filter(|tab| *tab != target).collect(),
        TabScope::All => group.to_vec(),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct BusyTabsCopy {
    pub title: String,
    pub description: String,
    pub ok: String,
}

pub(super) fn busy_tabs_copy(names: &[String]) -> BusyTabsCopy {
    let title = match names {
        [name] => format!("Close {name}?"),
        _ => format!("Close {} busy tabs?", names.len()),
    };
    BusyTabsCopy {
        title,
        description: format!(
            "Closing stops running jobs and discards unwritten Neovim changes in {}.",
            names.join(", ")
        ),
        ok: match names.len() {
            1 => "Close tab".into(),
            count => format!("Close {count} tabs"),
        },
    }
}

impl PanelKind {
    pub(super) fn is_tab(self) -> bool {
        matches!(self, Self::Thread(_) | Self::Terminal(_) | Self::Browser(_))
    }
}

#[derive(Clone)]
pub(in crate::ui) struct TabTarget {
    pub kind: PanelKind,
    pub group: WeakEntity<TabGroup>,
}

impl WorkspacePanel {
    pub(super) fn tab_target(&self) -> Option<TabTarget> {
        Some(TabTarget {
            kind: self.kind.is_tab().then_some(self.kind)?,
            group: self.group.clone()?,
        })
    }
}

impl Workspace {
    pub(super) fn tab_panel(&self, kind: PanelKind) -> Option<Entity<WorkspacePanel>> {
        match kind {
            PanelKind::Thread(id) => self.threads.borrow().get(&id).cloned(),
            PanelKind::Terminal(id) => self.terminals.borrow().get(&id).cloned(),
            PanelKind::Browser(id) => self.browsers.panels.borrow().get(&id).cloned(),
            PanelKind::Projects | PanelKind::Welcome => None,
        }
    }

    pub(in crate::ui) fn active_tab(&self, cx: &App) -> Option<TabTarget> {
        self.thread_target(cx)
            .and_then(|panel| panel.read(cx).tab_target())
    }

    fn group_tabs(&self, group: &WeakEntity<TabGroup>, cx: &App) -> Vec<PanelKind> {
        let Some(group) = group.upgrade() else {
            return Vec::new();
        };
        let registered: Vec<(EntityId, PanelKind)> = self
            .threads
            .borrow()
            .iter()
            .map(|(id, panel)| (panel.entity_id(), PanelKind::Thread(*id)))
            .chain(
                self.terminals
                    .borrow()
                    .iter()
                    .map(|(id, panel)| (panel.entity_id(), PanelKind::Terminal(*id))),
            )
            .chain(
                self.browsers
                    .panels
                    .borrow()
                    .iter()
                    .map(|(id, panel)| (panel.entity_id(), PanelKind::Browser(*id))),
            )
            .collect();
        let state = self.state.read(cx);
        group
            .read(cx)
            .panels()
            .iter()
            .filter_map(|panel| {
                let entity = panel.view().entity_id();
                registered
                    .iter()
                    .find(|(candidate, _)| *candidate == entity)
                    .map(|(_, kind)| *kind)
            })
            .filter(|kind| match kind {
                PanelKind::Thread(id) => state.thread_in_active_space(*id),
                _ => true,
            })
            .collect()
    }

    pub(in crate::ui) fn close_tabs_reason(
        &self,
        target: Option<&TabTarget>,
        scope: TabScope,
        cx: &App,
    ) -> Option<String> {
        let Some(target) = target else {
            return Some(NO_TAB_TO_CLOSE.into());
        };
        tabs_in_scope(&self.group_tabs(&target.group, cx), target.kind, scope)
            .is_empty()
            .then(|| match scope {
                TabScope::Others => NO_OTHER_TABS.into(),
                TabScope::All => NO_TAB_TO_CLOSE.into(),
            })
    }

    pub(in crate::ui) fn close_tab(
        &mut self,
        kind: PanelKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            PanelKind::Thread(id) => self.close_thread_tab(id, window, cx),
            PanelKind::Terminal(id) => self.close_terminal_tab(id, window, cx),
            PanelKind::Browser(id) => self.close_browser(id, window, cx),
            PanelKind::Projects | PanelKind::Welcome => {}
        }
    }

    fn tab_stop_check(&self, kind: PanelKind, cx: &App) -> Task<bool> {
        let pane = match kind {
            PanelKind::Thread(id) => self.sidebar_terminal(id),
            PanelKind::Terminal(_) => self
                .tab_panel(kind)
                .and_then(|panel| panel.read(cx).terminal.clone()),
            PanelKind::Browser(_) | PanelKind::Projects | PanelKind::Welcome => None,
        };
        pane.map_or_else(
            || Task::ready(false),
            |pane| pane.read(cx).stop_needs_confirmation(cx),
        )
    }

    fn close_tab_now(&mut self, kind: PanelKind, window: &mut Window, cx: &mut Context<Self>) {
        match kind {
            PanelKind::Thread(id) => self.finish_thread_close(id, window, cx),
            PanelKind::Terminal(id) => self.finish_terminal_stop(id, false, window, cx),
            PanelKind::Browser(id) => self.close_browser(id, window, cx),
            PanelKind::Projects | PanelKind::Welcome => {}
        }
    }

    pub(in crate::ui) fn close_tabs(
        &mut self,
        target: TabTarget,
        scope: TabScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_confirmation
            || self.preparing_space_change
            || self.state.read(cx).shutting_down
        {
            return;
        }
        let tabs: Vec<_> = tabs_in_scope(&self.group_tabs(&target.group, cx), target.kind, scope)
            .into_iter()
            .filter_map(|kind| self.tab_panel(kind).map(|panel| (kind, panel)))
            .collect();
        if tabs.is_empty() {
            return;
        }
        let checks: Vec<_> = tabs
            .iter()
            .map(|(kind, _)| self.tab_stop_check(*kind, cx))
            .collect();
        self.terminal_confirmation = true;
        cx.notify();
        cx.spawn_in(window, async move |workspace, window| {
            let mut busy = Vec::with_capacity(checks.len());
            for check in checks {
                busy.push(check.await);
            }
            let _ = workspace.update_in(window, |workspace, window, cx| {
                workspace.terminal_confirmation = false;
                cx.notify();
                if workspace.navigation_blocked(window, cx) {
                    return;
                }
                let (busy, quiet): (Vec<_>, Vec<_>) = tabs
                    .into_iter()
                    .zip(busy)
                    .filter(|((kind, panel), _)| workspace.tab_panel(*kind).as_ref() == Some(panel))
                    .partition(|(_, busy)| *busy);
                for ((kind, _), _) in quiet {
                    workspace.close_tab_now(kind, window, cx);
                }
                let busy: Vec<_> = busy.into_iter().map(|(tab, _)| tab).collect();
                if !busy.is_empty() {
                    workspace.confirm_closing_busy_tabs(busy, window, cx);
                }
            });
        })
        .detach();
    }

    fn confirm_closing_busy_tabs(
        &mut self,
        tabs: Vec<(PanelKind, Entity<WorkspacePanel>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names: Vec<_> = tabs
            .iter()
            .map(|(_, panel)| panel.read(cx).panel_title(cx))
            .collect();
        let copy = busy_tabs_copy(&names);
        self.terminal_confirmation = true;
        let owner = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let confirm = owner.clone();
            let cancel = owner.clone();
            let tabs = tabs.clone();
            alert
                .title(
                    div()
                        .id("busy-tabs-confirmation")
                        .test_support()
                        .child(copy.title.clone()),
                )
                .description(copy.description.clone())
                .button_props(
                    DialogButtonProps::default()
                        .ok_text(copy.ok.clone())
                        .cancel_text("Cancel")
                        .show_cancel(true),
                )
                .on_ok(move |_, window, cx| {
                    let confirm = confirm.clone();
                    let tabs = tabs.clone();
                    window.defer(cx, move |window, cx| {
                        window.close_dialog(cx);
                        let _ = confirm.update(cx, |workspace, cx| {
                            workspace.terminal_confirmation = false;
                            for (kind, panel) in tabs {
                                if workspace.tab_panel(kind).as_ref() == Some(&panel) {
                                    workspace.close_tab_now(kind, window, cx);
                                }
                            }
                            cx.notify();
                        });
                    });
                    false
                })
                .on_cancel(move |_, _, cx| {
                    let _ = cancel.update(cx, |workspace, cx| {
                        workspace.terminal_confirmation = false;
                        cx.notify();
                    });
                    true
                })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{BusyTabsCopy, TabScope, busy_tabs_copy, tabs_in_scope};

    #[test]
    fn closing_others_keeps_only_the_target_and_all_takes_the_whole_group() {
        let group = ['a', 'b', 'c'];
        assert_eq!(tabs_in_scope(&group, 'b', TabScope::Others), ['a', 'c']);
        assert_eq!(tabs_in_scope(&group, 'b', TabScope::All), ['a', 'b', 'c']);
        assert!(tabs_in_scope(&['a'], 'a', TabScope::Others).is_empty());
    }

    #[test]
    fn a_target_outside_the_group_closes_nothing() {
        assert!(tabs_in_scope(&['a', 'b'], 'z', TabScope::All).is_empty());
        assert!(tabs_in_scope(&['a', 'b'], 'z', TabScope::Others).is_empty());
    }

    #[test]
    fn busy_tab_confirmation_names_every_tab_it_stops() {
        assert_eq!(
            busy_tabs_copy(&["Terminal — drost".into()]),
            BusyTabsCopy {
                title: "Close Terminal — drost?".into(),
                description: "Closing stops running jobs and discards unwritten Neovim changes in Terminal — drost.".into(),
                ok: "Close tab".into(),
            }
        );
        let two = busy_tabs_copy(&["Release notes".into(), "Neovim — main.rs".into()]);
        assert_eq!(two.title, "Close 2 busy tabs?");
        assert!(
            two.description
                .ends_with("in Release notes, Neovim — main.rs.")
        );
        assert_eq!(two.ok, "Close 2 tabs");
    }
}
