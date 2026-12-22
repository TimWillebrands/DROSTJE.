use super::{
    SurfaceContent,
    fields::{Choice, Controls},
};
use crate::{
    app::pstack::{Delegation, Preferences},
    harness,
};
use gpui_kit::{App, Window};

pub(super) const KEYS: [&str; 4] = [
    "pstack_enabled",
    "pstack_delegation",
    "pstack_worker",
    "pstack_reviewer",
];

pub(super) fn controls(
    preferences: Preferences,
    controls: &mut Controls,
    window: &mut Window,
    cx: &mut App,
) {
    controls.select(
        "pstack_enabled",
        "Cootje mode commands",
        vec![Choice::new("on", "On"), Choice::new("off", "Off")],
        if preferences.enabled { "on" } else { "off" },
        window,
        cx,
    );
    controls.select(
        "pstack_delegation",
        "Delegation",
        vec![
            Choice::new("solo", "Solo — work without Subagents"),
            Choice::new("auto", "Auto — delegate when useful"),
            Choice::new("parallel", "Parallel — delegate independent tasks"),
        ],
        match preferences.delegation {
            Delegation::Solo => "solo",
            Delegation::Auto => "auto",
            Delegation::Parallel => "parallel",
        },
        window,
        cx,
    );
    for (key, label, selected) in [
        ("pstack_worker", "Worker harness", preferences.worker),
        ("pstack_reviewer", "Reviewer harness", preferences.reviewer),
    ] {
        let selected = selected.as_deref().unwrap_or("");
        let mut choices = std::iter::once(Choice::new("", "Conversation harness"))
            .chain(
                harness::CONVERSATION_HARNESSES
                    .map(|name| Choice::new(name, harness::display_name(name))),
            )
            .collect::<Vec<_>>();
        if !selected.is_empty() && !harness::CONVERSATION_HARNESSES.contains(&selected) {
            choices.push(Choice {
                value: selected.to_owned(),
                label: format!("{selected} (unsupported; using Conversation harness)").into(),
                unavailable: true,
            });
        }
        controls.select(key, label, choices, selected, window, cx);
    }
}

impl SurfaceContent {
    pub(super) fn pstack_preferences(&self, cx: &App) -> Preferences {
        let harness = |key| {
            let name = self.value(key, cx);
            (!name.is_empty()).then_some(name)
        };
        Preferences {
            enabled: self.value("pstack_enabled", cx) == "on",
            delegation: match self.value("pstack_delegation", cx).as_str() {
                "solo" => Delegation::Solo,
                "parallel" => Delegation::Parallel,
                _ => Delegation::Auto,
            },
            worker: harness("pstack_worker"),
            reviewer: harness("pstack_reviewer"),
        }
    }
}
