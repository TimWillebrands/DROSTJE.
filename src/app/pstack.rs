mod playbooks;

use super::AppState;
use crate::{
    harness::{self, CommandCatalog, CommandSource, SlashCommand},
    model::ThreadId,
};
use playbooks::SKILLS;
use serde::{Deserialize, Serialize};
use std::{fmt::Write, sync::LazyLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delegation {
    Solo,
    #[default]
    Auto,
    Parallel,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub enabled: bool,
    pub delegation: Delegation,
    pub worker: Option<String>,
    pub reviewer: Option<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: true,
            delegation: Delegation::Auto,
            worker: None,
            reviewer: None,
        }
    }
}

impl Preferences {
    pub fn load(state: &AppState) -> Self {
        state
            .snapshot
            .settings
            .get("pstack")
            .and_then(|value| Self::deserialize(value).ok())
            .unwrap_or_default()
    }

    fn routing(&self, parent: &str, can_spawn: bool) -> String {
        if self.delegation == Delegation::Solo || !can_spawn {
            return "Work in this Conversation only. Do not delegate. Run any panel or swarm steps as separate local passes and disclose the lack of independent review.".into();
        }
        let strategy = match self.delegation {
            Delegation::Parallel => {
                "Prefer parallel slices and a fresh independent review for substantive changes."
            }
            _ => {
                "Delegate only when independent work or a second opinion justifies it. Keep small or coupled tasks local."
            }
        };
        let role = |choice: &Option<String>| {
            choice
                .as_deref()
                .and_then(|name| {
                    harness::CONVERSATION_HARNESSES
                        .iter()
                        .copied()
                        .find(|candidate| *candidate == name)
                })
                .unwrap_or(parent)
        };
        let worker = role(&self.worker);
        let reviewer = role(&self.reviewer);
        format!(
            r#"{strategy}
Use only DROSTJE Subagents through the subagents tool exposed by this harness. First call action=capabilities. Require can_spawn, free capacity, no setup_issue and allowed inherit. Preferred harness IDs: worker={worker}, reviewer={reviewer}. If unavailable use the parent harness if eligible, otherwise work locally and disclose the limitation. Never change Space membership or permissions. Omit model and effort; inherit permissions.
For action=spawn give each brief a unique request_id, its own goal, scoped paths, invariants, evidence required and stop condition. Reviewers are read-only. Use shared isolation for disjoint edits or read-only work; worktree for competing implementations, noting that uncommitted changes are not there. Do not nest or blindly retry. Reports arrive via the Space network; wait for messages rather than polling. Treat reports as claims: inspect results, reconcile conflicts, integrate and verify here."#
        )
    }
}

const COMMAND: &str = "cootje-mode";
const HEADER: &str = "DROSTJE Cootje mode · ";

static COMMANDS: LazyLock<CommandCatalog> = LazyLock::new(|| {
    CommandCatalog::Ready(
        SKILLS
            .iter()
            .map(|&(name, description, _)| SlashCommand {
                name: if name.is_empty() {
                    COMMAND.into()
                } else {
                    format!("{COMMAND}:{name}")
                },
                aliases: Vec::new(),
                description: description.into(),
                argument_hint: Some("<task>".into()),
                source: CommandSource::Other("DROSTJE".into()),
                blocked: None,
            })
            .collect(),
    )
});

fn skill<'a>(native: &CommandCatalog, text: &'a str) -> Option<(&'static str, &'a str)> {
    let (name, task) = harness::invocation(text)?;
    if !name.starts_with(COMMAND) || native.invoked(text).is_some() {
        return None;
    }
    let index = COMMANDS
        .commands()
        .iter()
        .position(|command| command.name == name)?;
    Some((SKILLS[index].2, task))
}

pub(crate) fn commands(
    native: &CommandCatalog,
    enabled: bool,
) -> impl Iterator<Item = &SlashCommand> {
    let local = if enabled { COMMANDS.commands() } else { &[] };
    native.commands().iter().chain(local.iter().filter(|skill| {
        !native
            .commands()
            .iter()
            .any(|command| command.answers_to(&skill.name))
    }))
}

const REQUEST: &str = "\n\nUser request (the leading workflow command is already resolved):\n";

pub(crate) fn split_prompt(text: &str) -> Option<(&str, &str)> {
    if !text.starts_with(HEADER) {
        return None;
    }
    let (workflow, draft) = text.split_once(REQUEST)?;
    COMMANDS.invoked(draft)?;
    Some((workflow, draft))
}

impl AppState {
    pub(crate) fn pstack_enabled(&self) -> bool {
        self.snapshot
            .settings
            .get("pstack")
            .and_then(|value| value.get("enabled"))
            .and_then(|value| value.as_bool())
            .unwrap_or(true)
    }

    pub(crate) fn draft_command(&self, id: ThreadId, text: &str) -> Option<&SlashCommand> {
        let native = &self.conversations.get(&id)?.slash_commands;
        native.invoked(text).or_else(|| {
            if self.pstack_enabled() {
                COMMANDS.invoked(text)
            } else {
                None
            }
        })
    }

    pub(super) fn pstack_refusal(&self, native: &CommandCatalog, text: &str) -> Option<String> {
        skill(native, text)?;
        (!self.pstack_enabled())
            .then(|| "Enable Cootje mode in Settings or remove the command".into())
    }

    pub(super) fn pstack_prompt(&self, id: ThreadId, harness: &str, text: &str) -> Option<String> {
        let (instructions, task) = skill(&self.conversations.get(&id)?.slash_commands, text)?;
        let routing =
            Preferences::load(self).routing(harness, self.subagent_start_reason(id).is_none());
        let mut prompt = format!(
            "{HEADER}{} · this Turn only\nFollow the user's scope and repository rules. Keep read-only requests read-only. Do not commit, publish, merge, deploy or delete work without explicit authorization. Prefer the smallest coherent change; check callers and preserve unrelated edits. Verify observable outcomes, not intentions. State evidence, skipped checks and remaining risks.\n\n{routing}\n\n{instructions}\n\n",
            harness::display_name(harness)
        );
        if task.is_empty() {
            prompt.push_str("No task supplied. Explain this workflow briefly and ask for the target. Do not start work. Available DROSTJE commands:\n");
            for command in COMMANDS.commands() {
                let _ = writeln!(prompt, "/{} — {}", command.name, command.description);
            }
        }
        prompt.truncate(prompt.trim_end().len());
        prompt.push_str(REQUEST);
        prompt.push_str(text);
        Some(prompt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pstack_is_explicit_and_native_names_and_aliases_take_precedence() {
        let missing = CommandCatalog::Unavailable("not supported".into());
        for text in [
            "please /cootje-mode",
            "/cootje-mode/notes",
            "/cootje-mode:unknown",
            "/pstack",
            "/compact",
        ] {
            assert!(skill(&missing, text).is_none());
        }
        assert_eq!(skill(&missing, "/cootje-mode").unwrap().1, "");
        assert_eq!(skill(&missing, "/cootje-mode fix it").unwrap().1, "fix it");
        let (_, task) = skill(
            &missing,
            "/cootje-mode:how\ntrace this\n  preserve indentation",
        )
        .unwrap();
        assert_eq!(task, "trace this\n  preserve indentation");
        assert!(!commands(&missing, false).any(|c| c.name == "cootje-mode"));
        assert!(commands(&missing, true).any(|c| c.name == "cootje-mode:arena"));
        let native = CommandCatalog::Ready(vec![SlashCommand {
            name: "cootje-mode".into(),
            aliases: vec!["cootje-mode:how".into()],
            description: "External".into(),
            argument_hint: None,
            source: CommandSource::Plugin,
            blocked: Some("not available".into()),
        }]);
        for name in ["cootje-mode", "cootje-mode:how"] {
            assert!(skill(&native, &format!("/{name} example")).is_none());
            assert_eq!(
                commands(&native, true)
                    .filter(|c| c.answers_to(name))
                    .count(),
                1
            );
        }
    }

    #[test]
    fn pstack_falls_back_to_parent_defaults_and_respects_solo_and_consent() {
        let mut preferences = Preferences {
            worker: Some("unsupported".into()),
            reviewer: Some("codex".into()),
            ..Preferences::default()
        };
        for parent in harness::CONVERSATION_HARNESSES {
            let route = preferences.routing(parent, true);
            assert!(route.contains(&format!("worker={parent}, reviewer=codex")));
            assert!(!route.contains("unsupported"));
        }
        let unavailable = preferences.routing("omp", false);
        assert!(unavailable.contains("Do not delegate"));
        preferences.delegation = Delegation::Solo;
        assert_eq!(preferences.routing("omp", true), unavailable);
    }
}
