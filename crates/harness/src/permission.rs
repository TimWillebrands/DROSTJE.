use crate::{display_name, permission_modes};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PermissionRank {
    ReadOnly,
    Ask,
    AcceptEdits,
    Auto,
    FullAccess,
    Unranked,
}

impl fmt::Display for PermissionRank {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::ReadOnly => "Read only",
            Self::Ask => "Ask",
            Self::AcceptEdits => "Accept edits",
            Self::Auto => "Auto",
            Self::FullAccess => "Full access",
            Self::Unranked => "Unranked",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankBounds {
    pub floor: PermissionRank,
    pub ceiling: PermissionRank,
}

impl RankBounds {
    const fn exact(rank: PermissionRank) -> Self {
        Self {
            floor: rank,
            ceiling: rank,
        }
    }

    const fn between(floor: PermissionRank, ceiling: PermissionRank) -> Self {
        Self { floor, ceiling }
    }
}

fn offered_mode_rank(harness: &str, mode: &str) -> Option<PermissionRank> {
    use PermissionRank::*;
    Some(match (harness, mode) {
        ("claude-code", "plan") => ReadOnly,
        ("claude-code", "default" | "dontAsk") => Ask,
        ("claude-code", "acceptEdits") => AcceptEdits,
        ("claude-code", "auto") => Auto,
        ("claude-code", "bypassPermissions") => FullAccess,
        ("codex", "read-only") => ReadOnly,
        ("codex", "ask") => AcceptEdits,
        ("codex", "auto") => Auto,
        ("codex", "full-access") => FullAccess,
        ("opencode", "plan") => ReadOnly,
        ("opencode", "build") => Ask,
        ("antigravity", "default" | "plan") => Ask,
        ("antigravity", "accept-edits") => AcceptEdits,
        ("antigravity", "auto") => Auto,
        _ => return None,
    })
}

pub fn permission_bounds(harness: &str, mode: Option<&str>) -> RankBounds {
    use PermissionRank::*;
    match (harness, mode) {
        ("omp" | "pi", _) => RankBounds::exact(FullAccess),
        (_, Some(mode)) => offered_mode_rank(harness, mode)
            .map_or(RankBounds::between(ReadOnly, Unranked), RankBounds::exact),
        (_, None) => RankBounds::between(ReadOnly, Unranked),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildPermission<'a> {
    Inherit,
    Mode(&'a str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionRefusal {
    Unsupported {
        harness: String,
        mode: String,
    },
    Broader {
        mode: String,
        parent: PermissionRank,
    },
    NoneWithin {
        harness: String,
        parent: PermissionRank,
    },
}

impl fmt::Display for PermissionRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported { harness, mode } => {
                let offered: Vec<&str> = permission_modes(harness)
                    .iter()
                    .map(|(value, _)| *value)
                    .collect();
                if offered.is_empty() {
                    write!(
                        formatter,
                        "{} has no permission modes, so it cannot run with {mode}; leave the permission out",
                        display_name(harness)
                    )
                } else {
                    write!(
                        formatter,
                        "{} does not offer permission mode {mode}; use one of: {}",
                        display_name(harness),
                        offered.join(", ")
                    )
                }
            }
            Self::Broader { mode, parent } => write!(
                formatter,
                "Permission mode {mode} allows more than the parent's {parent} permissions"
            ),
            Self::NoneWithin { harness, parent } => write!(
                formatter,
                "{} offers no permission mode within the parent's {parent} permissions",
                display_name(harness)
            ),
        }
    }
}

impl std::error::Error for PermissionRefusal {}

pub fn resolve_child_permission(
    parent_harness: &str,
    parent_mode: Option<&str>,
    child_harness: &str,
    requested: ChildPermission<'_>,
) -> Result<Option<String>, PermissionRefusal> {
    let parent = permission_bounds(parent_harness, parent_mode).floor;
    let fits = |mode: Option<&str>| permission_bounds(child_harness, mode).ceiling <= parent;
    match requested {
        ChildPermission::Inherit if child_harness == parent_harness => {
            Ok(parent_mode.map(str::to_owned))
        }
        ChildPermission::Inherit => permission_modes(child_harness)
            .iter()
            .map(|(value, _)| Some(*value))
            .chain(std::iter::once(None))
            .filter(|mode| fits(*mode))
            .rev()
            .max_by_key(|mode| permission_bounds(child_harness, *mode).ceiling)
            .map(|mode| mode.map(str::to_owned))
            .ok_or_else(|| PermissionRefusal::NoneWithin {
                harness: child_harness.to_owned(),
                parent,
            }),
        ChildPermission::Mode(mode) => {
            if !permission_modes(child_harness)
                .iter()
                .any(|(value, _)| *value == mode)
            {
                Err(PermissionRefusal::Unsupported {
                    harness: child_harness.to_owned(),
                    mode: mode.to_owned(),
                })
            } else if !fits(Some(mode)) {
                Err(PermissionRefusal::Broader {
                    mode: mode.to_owned(),
                    parent,
                })
            } else {
                Ok(Some(mode.to_owned()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ChildPermission, PermissionRank, PermissionRefusal, RankBounds, permission_bounds,
        resolve_child_permission,
    };
    use crate::{CONVERSATION_HARNESSES, permission_modes};
    use PermissionRank::*;

    fn resolve(
        parent: (&str, Option<&str>),
        child: &str,
        requested: ChildPermission<'_>,
    ) -> Result<Option<String>, PermissionRefusal> {
        resolve_child_permission(parent.0, parent.1, child, requested)
    }

    #[test]
    fn every_offered_mode_has_one_exact_rank() {
        for harness in CONVERSATION_HARNESSES {
            for (mode, _) in permission_modes(harness) {
                let bounds = permission_bounds(harness, Some(mode));
                assert_eq!(bounds.floor, bounds.ceiling, "{harness} {mode}");
                assert_ne!(bounds.ceiling, Unranked, "{harness} {mode}");
            }
        }
    }

    #[test]
    fn rank_table_places_each_mode_on_one_axis() {
        let table = [
            ("claude-code", "plan", ReadOnly),
            ("claude-code", "dontAsk", Ask),
            ("claude-code", "default", Ask),
            ("claude-code", "acceptEdits", AcceptEdits),
            ("claude-code", "auto", Auto),
            ("claude-code", "bypassPermissions", FullAccess),
            ("codex", "read-only", ReadOnly),
            ("codex", "ask", AcceptEdits),
            ("codex", "auto", Auto),
            ("codex", "full-access", FullAccess),
            ("opencode", "plan", ReadOnly),
            ("opencode", "build", Ask),
            ("antigravity", "default", Ask),
            ("antigravity", "plan", Ask),
            ("antigravity", "accept-edits", AcceptEdits),
            ("antigravity", "auto", Auto),
        ];
        for (harness, mode, rank) in table {
            assert_eq!(
                permission_bounds(harness, Some(mode)),
                RankBounds::exact(rank),
                "{harness} {mode}"
            );
        }
        let ranked: usize = ["claude-code", "codex", "opencode", "antigravity"]
            .iter()
            .map(|harness| permission_modes(harness).len())
            .sum();
        assert_eq!(ranked, table.len(), "every offered mode is in the table");
    }

    #[test]
    fn harness_default_comes_from_user_config_so_it_could_be_read_only_or_anything() {
        for harness in ["claude-code", "codex", "opencode", "antigravity"] {
            assert_eq!(
                permission_bounds(harness, None),
                RankBounds::between(ReadOnly, Unranked),
                "{harness}"
            );
        }
    }

    #[test]
    fn unknown_mode_or_harness_restricts_as_read_only_and_allows_as_unranked() {
        let unknown = RankBounds::between(ReadOnly, Unranked);
        assert_eq!(permission_bounds("claude-code", Some("yolo")), unknown);
        assert_eq!(permission_bounds("codex", Some("plan")), unknown);
        assert_eq!(permission_bounds("opencode", Some("auto")), unknown);
        assert_eq!(permission_bounds("cursor", None), unknown);
        assert_eq!(permission_bounds("cursor", Some("ask")), unknown);
    }

    #[test]
    fn omp_and_pi_always_run_with_full_access() {
        for harness in ["omp", "pi"] {
            assert_eq!(
                permission_bounds(harness, None),
                RankBounds::exact(FullAccess)
            );
            assert_eq!(
                permission_bounds(harness, Some("plan")),
                RankBounds::exact(FullAccess)
            );
        }
    }

    #[test]
    fn inherit_on_the_same_harness_keeps_the_parent_mode_including_the_default() {
        for (harness, mode) in [
            ("claude-code", Some("acceptEdits")),
            ("claude-code", None),
            ("codex", Some("full-access")),
            ("opencode", None),
            ("omp", None),
            ("claude-code", Some("unknown-mode")),
        ] {
            assert_eq!(
                resolve((harness, mode), harness, ChildPermission::Inherit),
                Ok(mode.map(str::to_owned)),
                "{harness} {mode:?}"
            );
        }
    }

    #[test]
    fn inherit_into_another_harness_takes_its_broadest_mode_within_the_parent_floor() {
        for (parent, child, expected) in [
            (("claude-code", Some("auto")), "codex", "auto"),
            (("claude-code", Some("acceptEdits")), "codex", "ask"),
            (
                ("codex", Some("full-access")),
                "claude-code",
                "bypassPermissions",
            ),
            (("codex", Some("ask")), "opencode", "build"),
            (("codex", None), "claude-code", "plan"),
            (("claude-code", Some("default")), "codex", "read-only"),
            (("claude-code", Some("plan")), "claude-code", "plan"),
            (("opencode", Some("plan")), "codex", "read-only"),
            (("omp", None), "claude-code", "bypassPermissions"),
            (("claude-code", Some("unknown-mode")), "codex", "read-only"),
        ] {
            assert_eq!(
                resolve(parent, child, ChildPermission::Inherit),
                Ok(Some(expected.to_owned())),
                "{parent:?} into {child}"
            );
        }
    }

    #[test]
    fn inherit_between_equally_ranked_modes_takes_the_first_offered() {
        assert_eq!(
            resolve(
                ("opencode", Some("build")),
                "claude-code",
                ChildPermission::Inherit
            ),
            Ok(Some("default".to_owned()))
        );
    }

    #[test]
    fn inherit_into_a_harness_with_nothing_narrow_enough_is_refused_as_none_within() {
        assert_eq!(
            resolve(("codex", Some("read-only")), "pi", ChildPermission::Inherit),
            Err(PermissionRefusal::NoneWithin {
                harness: "pi".into(),
                parent: ReadOnly
            })
        );
    }

    #[test]
    fn omp_child_is_refused_under_an_auto_parent() {
        assert_eq!(
            resolve(
                ("claude-code", Some("auto")),
                "omp",
                ChildPermission::Inherit
            ),
            Err(PermissionRefusal::NoneWithin {
                harness: "omp".into(),
                parent: Auto
            })
        );
        assert_eq!(
            resolve(("omp", None), "omp", ChildPermission::Inherit),
            Ok(None)
        );
        assert_eq!(
            resolve(
                ("codex", Some("full-access")),
                "omp",
                ChildPermission::Inherit
            ),
            Ok(None)
        );
    }

    #[test]
    fn explicit_mode_must_be_offered_by_the_child_harness() {
        assert_eq!(
            resolve(("omp", None), "codex", ChildPermission::Mode("plan")),
            Err(PermissionRefusal::Unsupported {
                harness: "codex".into(),
                mode: "plan".into()
            })
        );
        assert_eq!(
            resolve(("omp", None), "omp", ChildPermission::Mode("plan")),
            Err(PermissionRefusal::Unsupported {
                harness: "omp".into(),
                mode: "plan".into()
            })
        );
    }

    #[test]
    fn explicit_mode_broader_than_the_parent_floor_is_refused() {
        assert_eq!(
            resolve(
                ("claude-code", Some("default")),
                "codex",
                ChildPermission::Mode("ask")
            ),
            Err(PermissionRefusal::Broader {
                mode: "ask".into(),
                parent: Ask
            })
        );
        assert_eq!(
            resolve(
                ("claude-code", Some("plan")),
                "claude-code",
                ChildPermission::Mode("dontAsk")
            ),
            Err(PermissionRefusal::Broader {
                mode: "dontAsk".into(),
                parent: ReadOnly
            })
        );
        assert_eq!(
            resolve(
                ("claude-code", None),
                "claude-code",
                ChildPermission::Mode("default")
            ),
            Err(PermissionRefusal::Broader {
                mode: "default".into(),
                parent: ReadOnly
            })
        );
        assert_eq!(
            resolve(
                ("claude-code", Some("unknown-mode")),
                "claude-code",
                ChildPermission::Mode("default")
            ),
            Err(PermissionRefusal::Broader {
                mode: "default".into(),
                parent: ReadOnly
            })
        );
    }

    #[test]
    fn explicit_mode_within_the_parent_floor_is_kept() {
        for (parent, child, mode) in [
            (("claude-code", Some("auto")), "codex", "auto"),
            (("claude-code", None), "claude-code", "plan"),
            (("codex", Some("ask")), "opencode", "plan"),
            (("codex", Some("ask")), "claude-code", "acceptEdits"),
            (("claude-code", Some("unknown-mode")), "claude-code", "plan"),
        ] {
            assert_eq!(
                resolve(parent, child, ChildPermission::Mode(mode)),
                Ok(Some(mode.to_owned())),
                "{parent:?} into {child} {mode}"
            );
        }
    }

    #[test]
    fn refusals_name_what_the_agent_can_ask_for_instead() {
        let unsupported = PermissionRefusal::Unsupported {
            harness: "opencode".into(),
            mode: "auto".into(),
        }
        .to_string();
        assert!(unsupported.contains("OpenCode") && unsupported.contains("build, plan"));
        let modeless = PermissionRefusal::Unsupported {
            harness: "omp".into(),
            mode: "plan".into(),
        }
        .to_string();
        assert!(modeless.contains("leave the permission out"), "{modeless}");
        let broader = PermissionRefusal::Broader {
            mode: "full-access".into(),
            parent: Auto,
        }
        .to_string();
        assert!(broader.contains("full-access") && broader.contains("Auto"));
    }
}
