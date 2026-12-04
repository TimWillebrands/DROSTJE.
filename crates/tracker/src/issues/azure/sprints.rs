use super::*;

pub(in crate::issues) fn sprints(
    client: &Client<'_>,
    team: Option<&str>,
    current_only: bool,
) -> Result<Vec<Sprint>, TrackerError> {
    let team_segment = team.map_or_else(String::new, |team| format!("/{}", escape(team)));
    let path = if current_only {
        "work/teamsettings/iterations?$timeframe=current"
    } else {
        "work/teamsettings/iterations"
    };
    let result = request(client, "GET", &team_segment, path, "7.1", None)?;
    decode(&result, current_only)
}

fn decode(value: &Value, current_only: bool) -> Result<Vec<Sprint>, TrackerError> {
    let values = value
        .get("value")
        .or_else(|| value.get("values"))
        .unwrap_or(value);
    let mut sprints = array(values)?
        .iter()
        .map(|value| {
            let path = required(&value["path"])?.trim_start_matches('\\');
            if path.is_empty() {
                return Err(invalid_response());
            }
            Ok(Sprint {
                name: required(&value["name"])?.to_owned(),
                path: path.to_owned(),
                start: value["attributes"]["startDate"].as_str().map(str::to_owned),
                current: current_only
                    || value["attributes"]["timeFrame"]
                        .as_str()
                        .is_some_and(|frame| frame.eq_ignore_ascii_case("current")),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    sprints.sort_by(|a, b| {
        b.current
            .cmp(&a.current)
            .then_with(|| a.start.is_none().cmp(&b.start.is_none()))
            .then_with(|| b.start.cmp(&a.start))
            .then_with(|| a.path.cmp(&b.path))
    });
    let mut seen = std::collections::HashSet::new();
    sprints.retain(|sprint| seen.insert(sprint.path.to_lowercase()));
    Ok(sprints)
}

#[derive(Clone, Copy)]
pub(super) enum SprintSlice<'a> {
    All,
    Only(&'a [String]),
    First(&'a [String]),
    Other(&'a [String]),
}

impl<'a> SprintSlice<'a> {
    pub(super) fn parse(
        filter: &'a SprintFilter,
        cursor: Option<&str>,
    ) -> Result<Option<(Self, Option<u64>)>, TrackerError> {
        let slice = match filter {
            SprintFilter::Only(paths) if paths.is_empty() => return Ok(None),
            SprintFilter::Only(paths) => Self::Only(paths),
            SprintFilter::First(paths) if !paths.is_empty() => Self::First(paths),
            _ => Self::All,
        };
        let (slice, cursor) = match (
            slice,
            cursor.and_then(|cursor| cursor.strip_prefix("other:")),
        ) {
            (Self::First(paths), Some(rest)) => {
                (Self::Other(paths), (!rest.is_empty()).then_some(rest))
            }
            (_, Some(_)) => return Err(invalid_response()),
            _ => (slice, cursor),
        };
        let before = cursor
            .map(|cursor| cursor.parse::<u64>().map_err(|_| invalid_response()))
            .transpose()?;
        Ok(Some((slice, before)))
    }

    pub(super) fn other(self) -> Self {
        match self {
            Self::First(paths) => Self::Other(paths),
            _ => self,
        }
    }

    pub(super) fn next(self, before: Option<u64>) -> Option<String> {
        match (self, before) {
            (Self::First(_), None) => Some("other:".into()),
            (Self::Other(_), Some(before)) => Some(format!("other:{before}")),
            (_, before) => before.map(|id| id.to_string()),
        }
    }

    pub(super) fn clause(self) -> Option<String> {
        let (paths, negated) = match self {
            Self::All => return None,
            Self::Only(paths) | Self::First(paths) => (paths, false),
            Self::Other(paths) => (paths, true),
        };
        let values = paths
            .iter()
            .map(|path| quoted(path))
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "[System.IterationPath] {}IN ({values})",
            if negated { "NOT " } else { "" }
        ))
    }

    pub(super) fn matches(self, path: Option<&str>) -> bool {
        let within = |paths: &[String]| {
            path.is_some_and(|path| {
                paths.iter().any(|wanted| {
                    wanted.eq_ignore_ascii_case(path)
                        || wanted.to_lowercase() == path.to_lowercase()
                })
            })
        };
        match self {
            Self::All => true,
            Self::Only(paths) | Self::First(paths) => within(paths),
            Self::Other(paths) => !within(paths),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprint_catalog_lists_current_first_then_newest_and_keeps_distinct_paths() {
        let response = json!({"value": [
            {"name":"Sprint 2", "path":"Project\\Release B\\Sprint 2", "attributes":{"timeFrame":"future", "startDate":"2026-12-10T00:00:00Z"}},
            {"name":"Sprint 2", "path":"Project\\Release A\\Sprint 2", "attributes":{"timeFrame":"current", "startDate":"2026-12-01T00:00:00Z"}},
            {"name":"Sprint 1", "path":"Project\\Release A\\Sprint 1", "attributes":{"timeFrame":"past", "startDate":"2026-11-17T00:00:00Z"}}
        ]});
        let sprints = decode(&response, false).unwrap();
        assert_eq!(
            sprints
                .iter()
                .map(|sprint| sprint.path.as_str())
                .collect::<Vec<_>>(),
            [
                "Project\\Release A\\Sprint 2",
                "Project\\Release B\\Sprint 2",
                "Project\\Release A\\Sprint 1",
            ]
        );
        assert!(decode(&json!({"values": []}), true).unwrap().is_empty());
    }

    #[test]
    fn current_sprint_first_pages_other_work_items_after_exhausting_current_items() {
        let path = "Project\\December's sprint";
        let query = Query {
            text: "charts".into(),
            state: "Active".into(),
            assignee: "@me".into(),
            sprints: SprintFilter::First(vec![path.into()]),
        };
        let (current, before) = SprintSlice::parse(&query.sprints, None).unwrap().unwrap();
        assert!(before.is_none());
        let next = current.next(Some(42)).unwrap();
        let (current, before) = SprintSlice::parse(&query.sprints, Some(&next))
            .unwrap()
            .unwrap();
        let current_query = wiql(&query, before, current);
        assert!(current_query.contains("[System.Id] < 42"));
        assert!(
            current_query.contains("[System.IterationPath] IN ('Project\\December''s sprint')")
        );
        assert!(current_query.contains("[System.State] = 'Active' AND [System.AssignedTo] = @Me"));
        assert!(current.matches(Some(path)) && !current.matches(Some("Project\\Next sprint")));

        let next = current.next(None).unwrap();
        let (other, before) = SprintSlice::parse(&query.sprints, Some(&next))
            .unwrap()
            .unwrap();
        assert!(
            before.is_none(),
            "other items can have larger IDs than any item in the sprint"
        );
        assert!(
            wiql(&query, before, other)
                .contains("[System.IterationPath] NOT IN ('Project\\December''s sprint')")
        );
        assert!(!other.matches(Some(path)) && other.matches(Some("Project\\Next sprint")));
        let next = other.next(Some(86)).unwrap();
        let (other, before) = SprintSlice::parse(&query.sprints, Some(&next))
            .unwrap()
            .unwrap();
        assert_eq!(before, Some(86));
        assert!(other.next(None).is_none());
    }

    #[test]
    fn current_only_with_no_current_sprint_never_lists_unfiltered_items() {
        assert!(
            SprintSlice::parse(&SprintFilter::Only(Vec::new()), None)
                .unwrap()
                .is_none()
        );
        let filter = SprintFilter::First(Vec::new());
        let (slice, _) = SprintSlice::parse(&filter, None).unwrap().unwrap();
        assert!(slice.clause().is_none());
    }
}
