use super::*;
use serde_json::json;

mod reader;
pub(super) use reader::read_item;

fn api(
    client: &Client<'_>,
    method: &str,
    path: &str,
    payload: Option<&Value>,
) -> Result<Value, TrackerError> {
    let mut args = vec!["api", "--hostname", "github.com", "--method", method];
    if payload.is_some() {
        args.extend(["--input", "-"]);
    }
    args.push(path);
    client.run(&args, payload)
}

fn repo(client: &Client<'_>) -> String {
    format!("repos/{}/{}", client.scope.owner, client.scope.container)
}

fn summary(value: &Value) -> Result<Summary, TrackerError> {
    if value.get("pull_request").is_some() {
        return Err(TrackerError::NotFound(
            "This number belongs to a pull request, not an issue.".into(),
        ));
    }
    Ok(Summary {
        number: number(&value["number"])?,
        title: required(&value["title"])?.into(),
        state: required(&value["state"])?.into(),
        kind: "Issue".into(),
        iteration: None,
        assignees: array(&value["assignees"])?
            .iter()
            .map(|actor| text(&actor["login"]))
            .collect(),
        labels: array(&value["labels"])?
            .iter()
            .map(|label| text(&label["name"]))
            .collect(),
    })
}

fn page_number(cursor: Option<&str>) -> Result<usize, TrackerError> {
    cursor.map_or(Ok(1), |value| {
        value
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(invalid_response)
    })
}

pub(super) fn list(
    client: &Client<'_>,
    query: &Query,
    cursor: Option<&str>,
) -> Result<Page<Summary>, TrackerError> {
    let page = page_number(cursor)?;
    let mut terms = vec![format!(
        "repo:{}/{} is:issue",
        client.scope.owner, client.scope.container
    )];
    match query.state.as_str() {
        "" | "all" => (),
        "open" | "closed" => terms.push(format!("is:{}", query.state)),
        _ => {
            return Err(TrackerError::Failed(
                "Use open, closed, or all for GitHub state.".into(),
            ));
        }
    }
    let quoted = |value: &str| format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""));
    if !query.assignee.is_empty() {
        let assignee = if query.assignee == "@me" {
            "@me".into()
        } else {
            quoted(&query.assignee)
        };
        terms.push(format!("assignee:{assignee}"));
    }
    terms.extend(query.text.split_whitespace().map(quoted));
    let path = format!(
        "search/issues?per_page={PAGE_SIZE}&page={page}&sort=updated&order=desc&q={}",
        escape(&terms.join(" "))
    );
    let result = api(client, "GET", &path, None)?;
    let items = array(&result["items"])?
        .iter()
        .map(summary)
        .collect::<Result<Vec<_>, _>>()?;
    let consumed = page.saturating_mul(PAGE_SIZE) as u64;
    let total = result["total_count"]
        .as_u64()
        .ok_or_else(invalid_response)?;
    let next = (!items.is_empty() && consumed < total.min(1000)).then(|| (page + 1).to_string());
    Ok(Page { items, next })
}

pub(super) fn issue_type() -> WorkItemType {
    WorkItemType {
        name: "Issue".into(),
        acceptance_criteria: false,
        states: vec![
            State {
                name: "open".into(),
                completed: false,
            },
            State {
                name: "closed".into(),
                completed: true,
            },
        ],
    }
}

pub(super) fn detail(client: &Client<'_>, id: u64) -> Result<Detail, TrackerError> {
    let result = api(
        client,
        "GET",
        &format!("{}/issues/{id}", repo(client)),
        None,
    )?;
    Ok(Detail {
        summary: summary(&result)?,
        body: text(&result["body"]),
        acceptance_criteria: None,
        comments: comments(client, id, None),
        workflow: issue_type(),
        revision: None,
    })
}

pub(super) fn comments(
    client: &Client<'_>,
    id: u64,
    cursor: Option<&str>,
) -> Result<Page<Comment>, TrackerError> {
    let page = page_number(cursor)?;
    let result = api(
        client,
        "GET",
        &format!(
            "{}/issues/{id}/comments?per_page={PAGE_SIZE}&page={page}",
            repo(client)
        ),
        None,
    )?;
    let items: Vec<_> = array(&result)?
        .iter()
        .map(|comment| Comment {
            author: text(&comment["user"]["login"]),
            body: text(&comment["body"]),
            created: text(&comment["created_at"]),
        })
        .collect();
    let next = (items.len() == PAGE_SIZE).then(|| (page + 1).to_string());
    Ok(Page { items, next })
}

fn verify_issue(client: &Client<'_>, id: u64) -> Result<(), TrackerError> {
    summary(&api(
        client,
        "GET",
        &format!("{}/issues/{id}", repo(client)),
        None,
    )?)
    .map(|_| ())
}

pub(super) fn write(
    client: &Client<'_>,
    id: Option<u64>,
    changes: &Changes,
) -> Result<SavedIssue, TrackerError> {
    let path = format!("{}/issues", repo(client));
    let mut payload = serde_json::Map::new();
    for (field, value) in [
        ("title", &changes.title),
        ("body", &changes.body),
        ("state", &changes.state),
    ] {
        if let Some(value) = value {
            payload.insert(field.into(), json!(value));
        }
    }
    if let Some(assignees) = &changes.assignees {
        payload.insert("assignees".into(), json!(assignees));
    }
    let result = if let Some(id) = id {
        verify_issue(client, id)?;
        api(
            client,
            "PATCH",
            &format!("{path}/{id}"),
            Some(&Value::Object(payload)),
        )?
    } else {
        api(client, "POST", &path, Some(&Value::Object(payload)))?
    };
    let item = summary(&result)?;
    let warning = changes
        .assignees
        .as_ref()
        .is_some_and(|assignees| {
            item.assignees.len() != assignees.len()
                || !assignees.iter().all(|wanted| {
                    item.assignees
                        .iter()
                        .any(|actual| wanted.eq_ignore_ascii_case(actual))
                })
        })
        .then(|| {
            format!(
                "GitHub saved issue #{} but did not apply the requested assignees.",
                item.number
            )
        });
    Ok(SavedIssue {
        summary: item,
        warning,
    })
}

pub(super) fn comment(client: &Client<'_>, id: u64, body: &str) -> Result<(), TrackerError> {
    verify_issue(client, id)?;
    api(
        client,
        "POST",
        &format!("{}/issues/{id}/comments", repo(client)),
        Some(&json!({"body": body})),
    )
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_request_numbers_cannot_be_mistaken_for_issues() {
        let mut response = json!({"number":42,"title":"One number space","state":"open","assignees":[],"labels":[]});
        assert_eq!(summary(&response).unwrap().number, 42);
        response["pull_request"] =
            json!({"url":"https://api.github.com/repos/acme/board/pulls/42"});
        assert!(matches!(summary(&response), Err(TrackerError::NotFound(_))));
    }
}
