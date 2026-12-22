use super::*;
use serde_json::json;
mod reader;
pub(super) use reader::read_item;
mod sprints;
use sprints::SprintSlice;
pub(super) use sprints::sprints;

const CRITERIA: &str = "Microsoft.VSTS.Common.AcceptanceCriteria";

fn api(
    client: &Client<'_>,
    method: &str,
    path: &str,
    version: &str,
    payload: Option<&Value>,
) -> Result<Value, TrackerError> {
    request(client, method, "", &format!("wit/{path}"), version, payload)
}

fn request(
    client: &Client<'_>,
    method: &str,
    team_segment: &str,
    path: &str,
    version: &str,
    payload: Option<&Value>,
) -> Result<Value, TrackerError> {
    let separator = if path.contains('?') { '&' } else { '?' };
    let url = format!(
        "{}{team_segment}/_apis/{path}{separator}api-version={version}",
        client.scope.web_url()
    );
    let mut args = vec![
        "rest",
        "--only-show-errors",
        "--output",
        "json",
        "--resource",
        "499b84ac-1321-427f-aa17-267ca6975798",
        "--method",
        method,
        "--url",
        &url,
    ];
    if payload.is_some() {
        let content_type = if payload.is_some_and(Value::is_array) {
            "Content-Type=application/json-patch+json"
        } else {
            "Content-Type=application/json"
        };
        args.extend(["--headers", content_type, "--body", "@/dev/stdin"]);
    }
    client.run(&args, payload)
}

fn summary(value: &Value) -> Result<Summary, TrackerError> {
    let fields = &value["fields"];
    let assignee = &fields["System.AssignedTo"];
    let assignee = assignee["uniqueName"]
        .as_str()
        .or(assignee["displayName"].as_str())
        .or(assignee.as_str());
    Ok(Summary {
        number: number(&value["id"])?,
        title: required(&fields["System.Title"])?.into(),
        kind: required(&fields["System.WorkItemType"])?.into(),
        state: required(&fields["System.State"])?.into(),
        assignees: assignee.into_iter().map(str::to_owned).collect(),
        iteration: fields["System.IterationPath"].as_str().map(str::to_owned),
        labels: fields["System.Tags"]
            .as_str()
            .unwrap_or_default()
            .split(';')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_owned)
            .collect(),
    })
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn wiql(query: &Query, before: Option<u64>, slice: SprintSlice<'_>) -> String {
    let mut clauses = vec!["[System.TeamProject] = @project".to_owned()];
    if let Some(id) = before {
        clauses.push(format!("[System.Id] < {id}"));
    }
    if let Some(clause) = slice.clause() {
        clauses.push(clause);
    }
    if !query.text.is_empty() {
        let term = quoted(&query.text);
        clauses.push(format!(
            "([System.Title] CONTAINS {term} OR [System.Description] CONTAINS {term})"
        ));
    }
    if !query.state.is_empty() {
        clauses.push(format!("[System.State] = {}", quoted(&query.state)));
    }
    if !query.assignee.is_empty() {
        let who = if query.assignee == "@me" {
            "@Me".into()
        } else {
            quoted(&query.assignee)
        };
        clauses.push(format!("[System.AssignedTo] = {who}"));
    }
    format!(
        "SELECT [System.Id] FROM WorkItems WHERE {} ORDER BY [System.Id] DESC",
        clauses.join(" AND ")
    )
}

pub(super) fn list(
    client: &Client<'_>,
    query: &Query,
    cursor: Option<&str>,
) -> Result<Page<Summary>, TrackerError> {
    let Some((slice, before)) = SprintSlice::parse(&query.sprints, cursor)? else {
        return Ok(Page {
            items: Vec::new(),
            next: None,
        });
    };
    let mut page = list_slice(client, query, before, slice)?;
    if page.items.is_empty() && page.next.as_deref() == Some("other:") {
        page = list_slice(client, query, None, slice.other())?;
    }
    Ok(page)
}

fn list_slice(
    client: &Client<'_>,
    query: &Query,
    before: Option<u64>,
    slice: SprintSlice<'_>,
) -> Result<Page<Summary>, TrackerError> {
    let wiql = wiql(query, before, slice);
    let rows = api(
        client,
        "POST",
        &format!("wiql?$top={}", PAGE_SIZE + 1),
        "7.1",
        Some(&json!({"query": wiql})),
    )?;
    let mut ids = array(&rows["workItems"])?
        .iter()
        .map(|row| number(&row["id"]))
        .collect::<Result<Vec<_>, _>>()?;
    let next = slice.next((ids.len() > PAGE_SIZE).then(|| ids[PAGE_SIZE - 1]));
    ids.truncate(PAGE_SIZE);
    if ids.is_empty() {
        return Ok(Page {
            items: Vec::new(),
            next,
        });
    }
    let rows = api(
        client,
        "POST",
        "workitemsbatch",
        "7.1",
        Some(
            &json!({"ids": ids, "errorPolicy": "Omit", "fields": ["System.Id", "System.TeamProject", "System.Title", "System.State", "System.WorkItemType", "System.AssignedTo", "System.Tags", "System.IterationPath"]}),
        ),
    )?;
    let mut items = array(&rows["value"])?
        .iter()
        .filter(|value| belongs(client, value))
        .map(summary)
        .collect::<Result<Vec<_>, _>>()?;
    items.retain(|row| slice.matches(row.iteration.as_deref()));
    items.sort_by_key(|row| std::cmp::Reverse(row.number));
    Ok(Page { items, next })
}

fn belongs(client: &Client<'_>, value: &Value) -> bool {
    value["fields"]["System.TeamProject"]
        .as_str()
        .is_some_and(|project| project.to_lowercase() == client.scope.container.to_lowercase())
}

fn work_item(client: &Client<'_>, id: u64) -> Result<Value, TrackerError> {
    let item = api(client, "GET", &format!("workitems/{id}"), "7.1", None)?;
    check_item(client, id, &item)?;
    Ok(item)
}

fn check_item(client: &Client<'_>, id: u64, item: &Value) -> Result<(), TrackerError> {
    if number(&item["id"])? != id {
        return Err(invalid_response());
    }
    if !belongs(client, item) {
        return Err(TrackerError::NotFound(
            "This work item belongs to a different Azure DevOps project.".into(),
        ));
    }
    Ok(())
}

fn work_item_type(value: &Value) -> Result<WorkItemType, TrackerError> {
    Ok(WorkItemType {
        name: required(&value["name"])?.into(),
        states: value["states"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|state| {
                Ok(State {
                    name: required(&state["name"])?.into(),
                    completed: matches!(state["category"].as_str(), Some("Completed" | "Removed")),
                })
            })
            .collect::<Result<Vec<_>, TrackerError>>()?,
        acceptance_criteria: value["fieldInstances"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|field| field["referenceName"] == CRITERIA),
    })
}

pub(super) fn types(client: &Client<'_>) -> Result<Vec<WorkItemType>, TrackerError> {
    let result = api(client, "GET", "workitemtypes", "7.1", None)?;
    array(&result["value"])?
        .iter()
        .filter(|value| value["isDisabled"].as_bool() != Some(true))
        .map(work_item_type)
        .collect()
}

pub(super) fn detail(client: &Client<'_>, id: u64) -> Result<Detail, TrackerError> {
    let item = work_item(client, id)?;
    let summary = summary(&item)?;
    let fields = &item["fields"];
    let path = format!("workitemtypes/{}", escape(&summary.kind));
    let mut workflow = work_item_type(&api(client, "GET", &path, "7.1", None)?)?;
    if workflow.states.is_empty() {
        let states = api(client, "GET", &format!("{path}/states"), "7.1", None)?;
        workflow.states =
            work_item_type(&json!({"name": summary.kind, "states": states["value"]}))?.states;
    }
    if !workflow
        .states
        .iter()
        .any(|state| state.name == summary.state)
    {
        workflow.states.insert(
            0,
            State {
                name: summary.state.clone(),
                completed: false,
            },
        );
    }
    workflow.acceptance_criteria |= fields[CRITERIA].is_string();
    Ok(Detail {
        summary,
        body: plain(&text(&fields["System.Description"])),
        acceptance_criteria: workflow
            .acceptance_criteria
            .then(|| plain(&text(&fields[CRITERIA]))),
        comments: read_comments(client, id, None),
        workflow,
        revision: item["rev"].as_i64(),
    })
}

pub(super) fn comments(
    client: &Client<'_>,
    id: u64,
    cursor: Option<&str>,
) -> Result<Page<Comment>, TrackerError> {
    work_item(client, id)?;
    read_comments(client, id, cursor)
}

fn read_comments(
    client: &Client<'_>,
    id: u64,
    cursor: Option<&str>,
) -> Result<Page<Comment>, TrackerError> {
    let mut path = format!("workItems/{id}/comments?$top={PAGE_SIZE}&order=desc");
    if let Some(cursor) = cursor {
        path.push_str(&format!("&continuationToken={}", escape(cursor)));
    }
    let result = api(client, "GET", &path, "7.1-preview.4", None)?;
    let items = result["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|comment| comment["isDeleted"].as_bool() != Some(true))
        .map(|comment| Comment {
            author: text(&comment["createdBy"]["displayName"]),
            body: if comment["format"].as_str() == Some("markdown") {
                text(&comment["text"])
            } else {
                plain(&text(&comment["text"]))
            },
            created: text(&comment["createdDate"]),
        })
        .collect();
    let next = result["continuationToken"]
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Ok(Page { items, next })
}

pub(super) fn write(
    client: &Client<'_>,
    detail: Option<&Detail>,
    kind: &WorkItemType,
    changes: &Changes,
) -> Result<Summary, TrackerError> {
    let mut patch = Vec::new();
    if let Some(detail) = detail {
        let item = work_item(client, detail.summary.number)?;
        let revision = detail.revision.ok_or_else(invalid_response)?;
        if item["rev"].as_i64() != Some(revision) {
            return Err(TrackerError::Failed("This work item changed since you opened it. Cancel editing and refresh before applying your changes.".into()));
        }
        patch.push(json!({"op":"test", "path":"/rev", "value": revision}));
    }
    let mut add = |field: &str, value: &str| {
        patch.push(json!({"op":"add", "path": format!("/fields/{field}"), "value": value}))
    };
    for (field, value) in [
        ("System.Title", &changes.title),
        ("System.State", &changes.state),
    ] {
        if let Some(value) = value {
            add(field, value);
        }
    }
    if let Some(body) = &changes.body {
        add("System.Description", &html(body));
    }
    if let Some(criteria) = &changes.acceptance_criteria {
        if !kind.acceptance_criteria {
            return Err(TrackerError::Failed(
                "This work-item type has no acceptance criteria field.".into(),
            ));
        }
        add(CRITERIA, &html(criteria));
    }
    if let Some(assignees) = &changes.assignees {
        if assignees.len() > 1 {
            return Err(TrackerError::Failed(
                "Azure DevOps accepts one assignee. Enter one account or leave the field blank."
                    .into(),
            ));
        }
        add(
            "System.AssignedTo",
            assignees.first().map_or("", String::as_str),
        );
    }
    let (method, path) = match detail {
        Some(detail) => ("PATCH", format!("workitems/{}", detail.summary.number)),
        None => ("POST", format!("workitems/${}", escape(&kind.name))),
    };
    summary(&api(
        client,
        method,
        &path,
        "7.1",
        Some(&Value::Array(patch)),
    )?)
}

pub(super) fn comment(client: &Client<'_>, id: u64, body: &str) -> Result<(), TrackerError> {
    work_item(client, id)?;
    api(
        client,
        "POST",
        &format!("workItems/{id}/comments?format=html"),
        "7.1-preview.4",
        Some(&json!({"text": html(body)})),
    )
    .map(|_| ())
}

fn html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\n', "<br>")
}

fn plain(mut rest: &str) -> String {
    let mut out = String::new();
    while let Some((before, tag)) = rest.split_once('<') {
        out.push_str(before);
        let Some((tag, after)) = tag.split_once('>') else {
            out.push('<');
            rest = tag;
            break;
        };
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .find(|part| !part.is_empty())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name == "br"
            || (tag.starts_with('/') && matches!(name.as_str(), "p" | "div" | "li" | "tr" | "pre"))
        {
            out.push('\n');
        } else if name == "li" && !tag.starts_with('/') {
            out.push_str("• ");
        }
        rest = after;
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_workflow_preserves_state_names_and_acceptance_criteria() {
        let kind = work_item_type(&json!({"name":"Product Backlog Item","states":[{"name":"Waiting for review","category":"InProgress"},{"name":"Shipped","category":"Completed"}],"fieldInstances":[{"referenceName":CRITERIA}]})).unwrap();
        assert_eq!(kind.name, "Product Backlog Item");
        assert!(kind.acceptance_criteria);
        assert_eq!(kind.states[0].name, "Waiting for review");
        assert!(!kind.states[0].completed);
        assert!(kind.states[1].completed);
        assert_eq!(
            plain(&html("One line\nUse <input> & verify")),
            "One line\nUse <input> & verify"
        );
    }
}
