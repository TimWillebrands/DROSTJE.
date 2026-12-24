#[cfg(test)]
mod evaluation;
mod playbooks;
mod procedures;
mod verification;

use super::AppState;
use crate::{
    harness::{self, CommandCatalog, CommandSource, SlashCommand},
    model::ThreadId,
};
use playbooks::{EXPLICIT, PRINCIPLES, SKILLS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fmt::Write, sync::LazyLock};

const SETTING_SAVED_BEFORE_RENAME: &str = "pstack";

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
            .lockin_setting()
            .and_then(|value| Self::deserialize(value).ok())
            .unwrap_or_default()
    }

    fn routing(&self, parent: &str, start_reason: Option<&str>, setup: bool) -> String {
        let role = |choice: &Option<String>| {
            choice
                .as_deref()
                .and_then(|name| {
                    harness::CONVERSATION_HARNESSES
                        .into_iter()
                        .find(|id| *id == name)
                })
                .unwrap_or(parent)
        };
        let worker = role(&self.worker);
        let reviewer = role(&self.reviewer);
        if setup {
            return format!(
                "Settings → Cootje mode: delegation={:?}, Conversation={parent}, worker={worker}, reviewer={reviewer}. These are defaults, not permission to delegate.",
                self.delegation
            );
        }
        let strategy = match self.delegation {
            Delegation::Solo => {
                return "Solo is selected in Settings → Cootje mode. Do not delegate. If the user requires multiple agents, explain the setting instead of simulating a swarm or independent review.".into();
            }
            Delegation::Parallel => {
                "Prefer parallel slices and a fresh independent review for substantive changes."
            }
            Delegation::Auto => {
                "Delegate when requested or when independent work or a second opinion justifies it. Keep small or coupled tasks local."
            }
        };
        let mut routing = format!(
            r#"{strategy}
For a swarm or independent panel, use real DROSTJE Subagents. Before delegating, check the live subagents tool with action=capabilities. Require can_spawn, free capacity, no setup_issue and allowed inherit. Preferred harness IDs: worker={worker}, reviewer={reviewer}. If unavailable use the parent harness if eligible. Never change Space membership or permissions. Inherit permissions. Honor explicit user choices and the Cootje role table in applicable Project instructions for feature, bug fix, refactor, performance, mechanical, judgment, prose, arena and review seats. Validate each harness, provider/model pair and effort against live capabilities. Omit model and effort by default; report unavailable pins rather than inventing IDs or silently escalating cost.
Lead the plan, integration and verification. Give independent implementation slices to workers and judgment to fresh reviewers; use different configured panel seats for competing solutions. Start each child prompt with /cootje-mode followed by the scoped brief so the child receives the same procedures, or /cootje-mode:interrogate for a review. Include the relevant steps and constraints explicitly if a native command shadows it. Child briefs must forbid further delegation.
If blocked, report the actual capability reason when delegation matters. If the tool is absent, use the status below if available. Do not substitute local passes for requested independent work. Otherwise continue locally without announcing a route or an unused fallback.
For action=spawn give each brief a unique request_id, its own goal, scoped paths, invariants, evidence required and stop condition. Reviewers are read-only. Use shared isolation for disjoint edits or read-only work; worktree for competing implementations, noting that uncommitted changes are not there. Do not nest or blindly retry. Reports arrive privately in this Thread group without joining the Space network; use network wait(event=message) rather than polling. Treat reports as claims: inspect results, reconcile conflicts, integrate and verify here."#
        );
        if let Some(reason) = start_reason {
            let _ = write!(
                routing,
                "\nDROSTJE Subagent status at submission (live capabilities take precedence): {reason}"
            );
        }
        routing
    }
}

const COMMAND: &str = "cootje-mode";
const HEADER: &str = "DROSTJE Cootje mode · ";

type Workflow = (&'static str, &'static str, &'static str);

fn workflows() -> impl Iterator<Item = Workflow> {
    SKILLS.iter().chain(EXPLICIT).copied()
}

static AUTOMATIC: LazyLock<String> = LazyLock::new(|| {
    let mut instructions = String::from(SKILLS[0].2);
    instructions.push_str("\n\nSpecialist procedures. Apply only those called for by the selected steps or requested outcome, not the entire catalog. Their local stop conditions apply to that step. Never expand scope. Use architect across boundaries, tdd for cheap deterministic regressions, interrogate for adversarial review, benchmark-checklist for measured claims, and TypeScript guidance for TypeScript. Use existing checks first; verify and maintain-verification create or repair infrastructure only when requested. Use formal for high-risk properties beyond examples, maintain-formal for drift, statechart for proof visualization. Do not silently substitute tests for a proof.");
    for &(name, _, body) in &SKILLS[1..] {
        let _ = write!(instructions, "\n\n{name}:\n{body}");
    }
    instructions
});

static COMMANDS: LazyLock<CommandCatalog> = LazyLock::new(|| {
    CommandCatalog::Ready(
        workflows()
            .map(|(name, description, _)| SlashCommand {
                name: if name.is_empty() {
                    COMMAND.into()
                } else {
                    format!("{COMMAND}:{name}")
                },
                aliases: Vec::new(),
                description: description.into(),
                argument_hint: (name != "setup").then(|| "<task>".into()),
                source: CommandSource::Other("DROSTJE".into()),
                blocked: None,
            })
            .collect(),
    )
});

fn skill<'a>(native: &CommandCatalog, text: &'a str) -> Option<(Workflow, &'a str)> {
    let (name, task) = harness::invocation(text)?;
    if !name.starts_with(COMMAND) || native.invoked(text).is_some() {
        return None;
    }
    let suffix = if name == COMMAND {
        ""
    } else {
        name.strip_prefix(COMMAND)?
            .strip_prefix(':')
            .filter(|s| !s.is_empty())?
    };
    Some((workflows().find(|entry| entry.0 == suffix)?, task))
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
    fn lockin_setting(&self) -> Option<&Value> {
        let settings = &self.snapshot.settings;
        settings
            .get("lockin")
            .or_else(|| settings.get(SETTING_SAVED_BEFORE_RENAME))
    }

    pub(crate) fn lockin_enabled(&self) -> bool {
        self.lockin_setting()
            .and_then(|value| value.get("enabled"))
            .and_then(|value| value.as_bool())
            .unwrap_or(true)
    }

    pub(crate) fn draft_command(&self, id: ThreadId, text: &str) -> Option<&SlashCommand> {
        let native = &self.conversations.get(&id)?.slash_commands;
        native.invoked(text).or_else(|| {
            if self.lockin_enabled() {
                COMMANDS.invoked(text)
            } else {
                None
            }
        })
    }

    pub(super) fn lockin_refusal(&self, native: &CommandCatalog, text: &str) -> Option<String> {
        skill(native, text)?;
        (!self.lockin_enabled())
            .then(|| "Enable Cootje mode in Settings or remove the command".into())
    }

    pub(super) fn lockin_prompt(&self, id: ThreadId, harness: &str, text: &str) -> Option<String> {
        let selected @ ((name, _, _), _) =
            skill(&self.conversations.get(&id)?.slash_commands, text)?;
        let routing = if self
            .snapshot
            .threads
            .iter()
            .any(|t| t.id == id && t.subagent.is_some())
        {
            "You are a Subagent. Do not delegate. Follow the parent brief, work only inside its scope and return checks, outcomes and blockers to the parent.".into()
        } else {
            Preferences::load(self).routing(
                harness,
                self.subagent_start_reason(id).as_deref(),
                name == "setup",
            )
        };
        Some(expand(harness, text, selected, &routing))
    }
}

fn expand(
    harness: &str,
    text: &str,
    ((name, _, body), task): (Workflow, &str),
    routing: &str,
) -> String {
    let mut prompt = format!(
        "{HEADER}{} · this Turn only\n",
        harness::display_name(harness)
    );
    let needs_task = task.is_empty() && name != "setup";
    if name == "setup" {
        let _ = write!(prompt, "{routing}\n\n{body}");
    } else if needs_task {
        prompt.push_str("No task supplied. Explain this workflow briefly and ask for the target. Do not start work.");
    } else {
        let instructions = if name.is_empty() {
            AUTOMATIC.as_str()
        } else {
            body
        };
        let _ = write!(prompt, "{PRINCIPLES}\n\n{routing}\n\n{instructions}");
    }
    if needs_task || name == "help" {
        prompt.push_str("\nAvailable DROSTJE commands:");
        for command in COMMANDS.commands() {
            let _ = write!(prompt, "\n/{} — {}", command.name, command.description);
        }
    }
    prompt.push_str(REQUEST);
    prompt.push_str(text);
    prompt
}

#[cfg(test)]
fn evaluation_prompt(text: &str) -> String {
    let selected @ ((name, _, _), _) =
        skill(&CommandCatalog::Ready(Vec::new()), text).expect("Cootje evaluation draft");
    let preferences = Preferences {
        delegation: Delegation::Solo,
        ..Preferences::default()
    };
    expand(
        "omp",
        text,
        selected,
        &preferences.routing("omp", None, name == "setup"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockin_is_explicit_and_native_names_and_aliases_take_precedence() {
        let missing = CommandCatalog::Unavailable("not supported".into());
        for text in [
            "please /cootje-mode",
            "/cootje-mode/notes",
            "/cootje-mode:unknown",
            "/lockin",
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
    fn lockin_setup_starts_the_wizard_without_requiring_a_task() {
        let setup = COMMANDS.invoked("/cootje-mode:setup").unwrap();
        assert_eq!(setup.argument_hint, None);
        for draft in [
            "/cootje-mode:setup",
            "/cootje-mode:setup  \n",
            "/cootje-mode:setup Claude only",
        ] {
            let prompt = evaluation_prompt(draft);
            let (instructions, original) = split_prompt(&prompt).unwrap();
            assert_eq!(original, draft);
            assert!(instructions.contains("show_artifact"));
            assert!(instructions.contains("placement=\"composer\""));
            assert!(!instructions.contains("No task supplied"));
            assert!(!instructions.contains("Available DROSTJE commands:"));
        }
        let native = CommandCatalog::Ready(vec![setup.clone()]);
        assert!(skill(&native, "/cootje-mode:setup").is_none());
    }

    #[test]
    fn lockin_composes_specialists_without_turning_direct_checks_into_broader_work() {
        let draft = "/cootje-mode Check recovery\n\nUser request (the leading workflow command is already resolved):\nkeep this verbatim";
        let automatic = evaluation_prompt(draft);
        let (workflow, original) = split_prompt(&automatic).unwrap();
        assert_eq!(original, draft);
        for name in [
            "tdd",
            "verify",
            "maintain-verification",
            "formal",
            "maintain-formal",
            "interrogate",
            "statechart",
            "eval",
        ] {
            let direct = format!("/cootje-mode:{name} Check recovery");
            let expanded = evaluation_prompt(&direct);
            let (focused, original) = split_prompt(&expanded).unwrap();
            assert_eq!(original, direct);
            let (_, _, specialist) = workflows().find(|entry| entry.0 == name).unwrap();
            assert!(focused.ends_with(specialist), "{name}");
            assert!(workflow.contains(specialist), "{name}");
            assert!(!focused.contains(procedures::ROUTES));
        }
        let empty = evaluation_prompt("/cootje-mode:formal");
        assert!(!empty.contains(verification::FORMAL));
        assert!(empty.contains("/cootje-mode:maintain-formal"));
        assert!(!workflow.contains("action=spawn"));
    }

    #[test]
    fn lockin_falls_back_to_parent_defaults_and_respects_solo_and_consent() {
        let mut preferences = Preferences {
            worker: Some("unsupported".into()),
            reviewer: Some("codex".into()),
            ..Preferences::default()
        };
        for parent in harness::CONVERSATION_HARNESSES {
            let route = preferences.routing(parent, None, false);
            assert!(route.contains(&format!("worker={parent}, reviewer=codex")));
            assert!(!route.contains("unsupported"));
        }
        let unavailable = preferences.routing("omp", Some("Network is unavailable"), false);
        assert!(unavailable.contains("Network is unavailable"));
        preferences.delegation = Delegation::Solo;
        assert!(
            preferences
                .routing("omp", None, false)
                .contains("Do not delegate")
        );
        let setup = preferences.routing("omp", None, true);
        assert!(setup.contains("delegation=Solo"));
        assert!(setup.contains("worker=omp, reviewer=codex"));
    }
}
