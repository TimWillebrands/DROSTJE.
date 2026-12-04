use super::subagents::{
    EMPTY_TITLE, Section, SubagentList, effort_label, elapsed_label, model_label, status_label,
    title, token_label,
};
use crate::{
    app::{RowStatus, SubagentRow},
    model::ThreadId,
    ui::{
        commands::{Command, StopSubagent},
        conversation::usage::spend_text,
        theme,
        workspace::Workspace,
    },
};
use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, IndexPath, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        label::Label,
        list::{ListDelegate, ListItem, ListState},
        spinner::Spinner,
        tag::Tag,
        tooltip::Tooltip,
        v_flex,
    },
    *,
};

pub(super) const LIST_CONTEXT: &str = "SubagentList";

pub(super) struct SubagentRows {
    pub(super) list: SubagentList,
    pub(super) start_reason: Option<String>,
    parent: ThreadId,
    owner: WeakEntity<Workspace>,
}

impl SubagentRows {
    pub(super) fn new(parent: ThreadId, owner: WeakEntity<Workspace>) -> Self {
        Self {
            list: SubagentList::default(),
            start_reason: None,
            parent,
            owner,
        }
    }

    pub(super) fn selected_path(&self) -> Option<IndexPath> {
        self.list
            .selected_index()
            .map(|(section, row)| IndexPath::new(row).section(section.index()))
    }

    fn run(
        owner: &WeakEntity<Workspace>,
        parent: ThreadId,
        command: Command,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = owner.update(cx, |workspace, cx| {
            workspace
                .state
                .update(cx, |state, _| state.select_thread(parent));
            workspace.execute(command, window, cx);
        });
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn glyph(status: RowStatus, cx: &App) -> AnyElement {
    let icon = |name: IconName, color: Hsla| {
        Icon::new(name)
            .xsmall()
            .text_color(color)
            .into_any_element()
    };
    let muted = cx.theme().muted_foreground;
    let glyph = match status {
        RowStatus::Running if !cx.reduce_motion() => Spinner::new()
            .xsmall()
            .color(theme::signature(cx))
            .into_any_element(),
        RowStatus::Running => icon(IconName::Loader, theme::signature(cx)),
        RowStatus::Starting => icon(IconName::LoaderCircle, muted),
        RowStatus::Queued => icon(IconName::Pause, muted),
        RowStatus::Completed => icon(IconName::CircleCheck, cx.theme().success),
        RowStatus::Stopped => icon(IconName::Square, muted),
        RowStatus::Failed => icon(IconName::CircleX, cx.theme().danger),
        RowStatus::Unknown => icon(IconName::CircleAlert, cx.theme().warning),
    };
    div()
        .flex_shrink_0()
        .size_4()
        .flex()
        .items_center()
        .justify_center()
        .child(glyph)
        .into_any_element()
}

fn tokens(row: &SubagentRow, cx: &App) -> AnyElement {
    let label = token_label(row.tokens);
    let element = div()
        .id(SharedString::from(format!(
            "subagent-tokens-{}",
            row.thread
        )))
        .flex_shrink_0()
        .font_family(cx.theme().mono_font_family.clone())
        .child(label);
    match row.tokens {
        Some(status) => {
            let tooltip = spend_text(status, crate::harness::display_name(&row.harness)).1;
            element
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .into_any_element()
        }
        None => element
            .tooltip(|window, cx| {
                Tooltip::new("Token spend: this Subagent has no runtime yet").build(window, cx)
            })
            .into_any_element(),
    }
}

impl ListDelegate for SubagentRows {
    type Item = ListItem;

    fn sections_count(&self, _: &App) -> usize {
        Section::ALL.len()
    }

    fn items_count(&self, section: usize, _: &App) -> usize {
        Section::ALL
            .get(section)
            .map_or(0, |section| self.list.section(*section).len())
    }

    fn render_section_header(
        &mut self,
        section: usize,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        let section = *Section::ALL.get(section)?;
        Some(
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(section.label()),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let how = match &self.start_reason {
            Some(reason) => reason.clone(),
            None => "This Conversation's agent can start Subagents; each appears here while it runs and after it reports.".into(),
        };
        v_flex()
            .id("subagents-empty")
            .debug_selector(|| "subagents-empty".into())
            .test_support()
            .p_3()
            .gap_1()
            .child(Label::new(EMPTY_TITLE).text_sm())
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(how),
            )
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let section = *Section::ALL.get(ix.section)?;
        let row = self.list.row(section, ix.row)?.clone();
        let selected = self.list.selected_index() == Some((section, ix.row));
        let muted = cx.theme().muted_foreground;
        let id = row.thread;
        let first = h_flex()
            .min_w_0()
            .gap_2()
            .items_center()
            .child(glyph(row.status, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_ellipsis()
                    .child(title(&row).to_owned()),
            )
            .child(
                div()
                    .id(SharedString::from(format!("subagent-elapsed-{id}")))
                    .debug_selector(move || format!("subagent-elapsed-{id}"))
                    .test_support()
                    .flex_shrink_0()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(muted)
                    .child(elapsed_label(&row, unix_now())),
            );
        let second = h_flex()
            .min_w_0()
            .gap_2()
            .items_center()
            .pl_6()
            .text_xs()
            .text_color(muted)
            .child(
                div()
                    .flex_shrink_0()
                    .child(crate::harness::display_name(&row.harness).to_owned()),
            )
            .child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .child(model_label(row.model.as_ref()).to_owned()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .child(effort_label(row.effort.as_deref()).to_owned()),
            )
            .child(tokens(&row, cx))
            .child(div().flex_1())
            .child(
                Tag::secondary()
                    .outline()
                    .xsmall()
                    .child(status_label(row.status)),
            );
        let item = ListItem::new(SharedString::from(format!("subagent-row-{id}")))
            .selected(selected)
            .accessibility_label(format!("{}, {}", title(&row), status_label(row.status)))
            .child(
                v_flex()
                    .w_0()
                    .min_w_full()
                    .gap_0p5()
                    .child(first)
                    .child(second),
            );
        let running = row.status.running();
        let (owner, parent, list) = (self.owner.clone(), self.parent, cx.entity().downgrade());
        Some(item.suffix(move |_, _| {
            let slot = div().flex_shrink_0().size_5();
            if !running {
                return slot;
            }
            let (owner, list) = (owner.clone(), list.clone());
            slot.child(
                Button::new(SharedString::from(format!("stop-subagent-{id}")))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Square)
                    .tab_stop(false)
                    .tooltip_with_action(
                        Command::StopSubagent.label(),
                        &StopSubagent,
                        Some(LIST_CONTEXT),
                    )
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let _ = list.update(cx, |list, cx| {
                            if let Some((section, row)) = list.delegate().list.position(id) {
                                list.delegate_mut().list.select(section, row);
                                let path = list.delegate().selected_path();
                                list.set_selected_index(path, window, cx);
                            }
                        });
                        Self::run(&owner, parent, Command::StopSubagent, window, cx);
                    }),
            )
        }))
    }

    fn set_selected_index(
        &mut self,
        selected: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        if let Some(ix) = selected
            && let Some(section) = Section::ALL.get(ix.section)
        {
            self.list.select(*section, ix.row);
        }
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let (owner, parent) = (self.owner.clone(), self.parent);
        window.defer(cx, move |window, cx| {
            Self::run(&owner, parent, Command::OpenSubagent, window, cx)
        });
    }
}
