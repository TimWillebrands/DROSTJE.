use super::*;
use crate::tracker::issues::{Client, Sprint};
use gpui_kit::component::{Selectable, spinner::Spinner};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    All,
    Current,
    CurrentFirst,
    Named(String),
}

impl Mode {
    pub(super) fn is_all(&self) -> bool {
        *self == Self::All
    }

    pub(super) fn resolve(
        self,
        client: &Client<'_>,
        team: Option<&str>,
    ) -> Result<(SprintFilter, Option<String>), TrackerError> {
        let current_first = self == Self::CurrentFirst;
        match self {
            Self::All => Ok((SprintFilter::All, None)),
            Self::Named(path) => Ok((SprintFilter::Only(vec![path]), None)),
            Self::Current | Self::CurrentFirst => {
                let current = client.sprints(team, true)?;
                let note = if current.is_empty() {
                    let team = team.unwrap_or("the default team");
                    if current_first {
                        format!("No current sprint for {team}. Showing all sprints.")
                    } else {
                        format!("No current sprint for {team}.")
                    }
                } else {
                    let names: Vec<_> = current.iter().map(|sprint| sprint.name.as_str()).collect();
                    format!("Current sprint: {}", names.join(", "))
                };
                let paths = current.into_iter().map(|sprint| sprint.path).collect();
                let filter = if current_first {
                    SprintFilter::First(paths)
                } else {
                    SprintFilter::Only(paths)
                };
                Ok((filter, Some(note)))
            }
        }
    }
}

#[derive(Clone)]
struct Choice {
    mode: Mode,
    title: SharedString,
}

impl SearchableListItem for Choice {
    type Value = Mode;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &Mode {
        &self.mode
    }
}

fn choices(sprints: Vec<Sprint>) -> Vec<Choice> {
    let standard = [
        (Mode::All, "All sprints"),
        (Mode::Current, "Current sprint"),
        (Mode::CurrentFirst, "Current sprint first"),
    ];
    standard
        .into_iter()
        .map(|(mode, title)| Choice {
            mode,
            title: title.into(),
        })
        .chain(sprints.into_iter().map(|sprint| {
            let date = sprint.start.as_deref().and_then(|date| date.get(..10));
            let path = sprint
                .path
                .split_once('\\')
                .map_or(sprint.path.as_str(), |(_, relative)| relative);
            let title = match date {
                Some(date) => format!("{path} ({date})").into(),
                None => path.to_owned().into(),
            };
            Choice {
                mode: Mode::Named(sprint.path),
                title,
            }
        }))
        .collect()
}

#[derive(Default)]
enum Catalog {
    #[default]
    Idle,
    Loading,
    Empty,
    Ready,
    Error(String),
}

pub(super) struct SprintPicker {
    pub(super) mode: Mode,
    pub(super) note: Option<String>,
    select: Entity<SelectState<Vec<Choice>>>,
    catalog: Catalog,
    generation: u64,
    _subscription: Subscription,
}

impl SprintPicker {
    pub(super) fn new(window: &mut Window, cx: &mut Context<IssueView>) -> Self {
        let select = cx.new(|cx| {
            let mut select =
                SelectState::new(choices(Vec::new()), None, window, cx).searchable(true);
            select.set_selected_value(&Mode::All, window, cx);
            select
        });
        let subscription = cx.subscribe_in(
            &select,
            window,
            |view, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                if let SelectEvent::Confirm(Some(mode)) = event {
                    view.select_sprint(mode.clone(), window, cx);
                }
            },
        );
        Self {
            mode: Mode::All,
            note: None,
            select,
            catalog: Catalog::Idle,
            generation: 0,
            _subscription: subscription,
        }
    }

    pub(super) fn reset(&mut self, window: &mut Window, cx: &mut App) {
        self.generation += 1;
        self.mode = Mode::All;
        self.note = None;
        self.catalog = Catalog::Idle;
        self.select.update(cx, |select, cx| {
            select.set_items(choices(Vec::new()), window, cx);
            select.set_selected_value(&Mode::All, window, cx);
        });
    }
}

impl IssueView {
    pub(super) fn load_sprint_choices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = self
            .scope
            .clone()
            .filter(|scope| scope.provider() == Provider::AzureDevOps)
        else {
            return;
        };
        if matches!(self.sprints.catalog, Catalog::Loading) {
            return;
        }
        self.sprints.catalog = Catalog::Loading;
        self.sprints.generation += 1;
        let generation = self.sprints.generation;
        let context = self.context.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = smol::unblock(move || {
                context.with_client(&scope, |client| {
                    client.sprints(context.azure_sprint_team.as_deref(), false)
                })
            })
            .await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.sprints.generation != generation {
                    return;
                }
                view.sprints.catalog = match result {
                    Ok(sprints) if sprints.is_empty() => Catalog::Empty,
                    Ok(sprints) => {
                        view.sprints.select.update(cx, |select, cx| {
                            select.set_items(choices(sprints), window, cx)
                        });
                        Catalog::Ready
                    }
                    Err(error) => Catalog::Error(error.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select_sprint(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some()
            || self.binding.is_some()
            || self.editor.is_some()
            || self
                .scope
                .as_ref()
                .is_none_or(|scope| scope.provider() != Provider::AzureDevOps)
        {
            self.sprints.select.update(cx, |select, cx| {
                select.set_selected_value(&self.sprints.mode, window, cx)
            });
            return;
        }
        if self.sprints.mode != mode {
            if self.sprints.select.read(cx).selected_value() != Some(&mode) {
                self.sprints.select.update(cx, |select, cx| {
                    select.set_selected_value(&mode, window, cx)
                });
            }
            self.sprints.mode = mode;
            self.sprints.note = None;
            self.set_page(
                Page {
                    items: Vec::new(),
                    next: None,
                },
                false,
            );
        }
        self.load_more(false, cx);
    }

    pub(super) fn render_sprints(
        &self,
        busy: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut row = h_flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .id("issue-sprints")
            .debug_selector(|| "issue-sprints".into())
            .child(div().text_sm().child("Sprint"))
            .child(
                Button::new("current-sprint")
                    .label("Current sprint")
                    .small()
                    .selected(self.sprints.mode == Mode::Current)
                    .debug_selector({
                        let selected = self.sprints.mode == Mode::Current;
                        move || {
                            if selected {
                                "current-sprint-active".into()
                            } else {
                                "current-sprint-available".into()
                            }
                        }
                    })
                    .disabled(busy)
                    .tooltip(if busy {
                        "Wait for the current request to finish."
                    } else {
                        "Show only the team’s current sprint"
                    })
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.select_sprint(Mode::Current, window, cx)
                    })),
            )
            .child(
                div().w(window.rem_size() * 15.).child(
                    Select::new(&self.sprints.select)
                        .id("issue-sprint-picker")
                        .accessibility_label("Sprint filter and sort")
                        .search_placeholder("Find a sprint…")
                        .disabled(busy),
                ),
            );
        if busy {
            row = row.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Wait for the current request to finish."),
            );
        }
        if let Some(note) = &self.sprints.note {
            row = row.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(note.clone()),
            );
        }
        match &self.sprints.catalog {
            Catalog::Idle | Catalog::Ready => row,
            Catalog::Loading => row
                .child(Spinner::new().xsmall())
                .child(div().text_sm().child("Loading sprint names…")),
            Catalog::Empty => {
                row.child(div().text_sm().child("This team has no scheduled sprints."))
            }
            Catalog::Error(error) => row
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Could not load sprint names."),
                )
                .child(
                    Button::new("retry-sprint-names")
                        .label("Retry")
                        .tooltip(error.clone())
                        .small()
                        .on_click(
                            cx.listener(|view, _, window, cx| view.load_sprint_choices(window, cx)),
                        ),
                ),
        }
    }
}
