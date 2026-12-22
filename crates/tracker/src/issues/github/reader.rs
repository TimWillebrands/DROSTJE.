use super::*;

pub(in crate::issues) fn read_item(client: &Client<'_>, id: u64) -> Result<ReadItem, TrackerError> {
    let path = format!("{}/issues/{id}", repo(client));
    let issue = api(client, "GET", &path, None)?;
    let summary = summary(&issue)?;
    if summary.number != id || issue_scope(&issue)? != *client.scope {
        return Err(TrackerError::NotFound(
            "GitHub returned a different issue. Check the linked repository and number.".into(),
        ));
    }
    let mut notes = Vec::new();
    for (name, value) in [
        ("Opened by", &issue["user"]["login"]),
        ("Created", &issue["created_at"]),
        ("Updated", &issue["updated_at"]),
        ("Milestone", &issue["milestone"]["title"]),
        ("Type", &issue["type"]["name"]),
        ("State reason", &issue["state_reason"]),
    ] {
        if let Some(value) = value.as_str().filter(|s| !s.is_empty()) {
            notes.push((name.into(), value.into()));
        }
    }
    let mut related = Vec::new();
    match api(client, "GET", &format!("{path}/parent"), None) {
        Err(TrackerError::NotFound(_)) if issue["parent_issue_url"].is_null() => (),
        response => match response.and_then(|parent| relation(&parent, "Parent")) {
            Ok(parent) => related.push(parent),
            Err(error) => notes.push(("Parent unavailable".into(), error.to_string())),
        },
    }
    let total = issue["sub_issues_summary"]["total"].as_u64();
    if total != Some(0) {
        let children = api(
            client,
            "GET",
            &format!("{path}/sub_issues?per_page=100"),
            None,
        );
        if let Err(error) = children.and_then(|result| {
            let rows = array(&result)?;
            let mut missing = false;
            for row in rows {
                match relation(row, "Sub-issue") {
                    Ok(child) => related.push(child),
                    Err(_) => missing = true,
                }
            }
            if missing || total.is_some_and(|n| n > rows.len() as u64) {
                notes.push((
                    "Sub-issues".into(),
                    "Some sub-issues are unavailable.".into(),
                ));
            }
            Ok(())
        }) {
            notes.push(("Sub-issues unavailable".into(), error.to_string()));
        }
    }
    Ok(ReadItem {
        summary,
        body: text(&issue["body"]),
        acceptance_criteria: None,
        comments: comments(client, id, None),
        related,
        notes,
    })
}

fn issue_scope(issue: &Value) -> Result<Scope, TrackerError> {
    let (url, suffix) = required(&issue["html_url"])?
        .rsplit_once("/issues/")
        .ok_or_else(invalid_response)?;
    let scope = Scope::from_url(url).ok_or_else(invalid_response)?;
    if scope.provider != Provider::GitHub
        || suffix.parse::<u64>().ok() != Some(number(&issue["number"])?)
    {
        return Err(invalid_response());
    }
    Ok(scope)
}

fn relation(issue: &Value, relation: &str) -> Result<RelatedItem, TrackerError> {
    if issue.get("pull_request").is_some() {
        return Err(invalid_response());
    }
    Ok(RelatedItem {
        scope: issue_scope(issue)?,
        number: number(&issue["number"])?,
        relation: relation.into(),
        title: issue["title"].as_str().map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_keeps_the_target_repository_and_rejects_mismatched_links() {
        let mut row = json!({
            "number": 19, "title": "Shared project",
            "html_url": "https://github.com/Other/Shared/issues/19"
        });
        let parent = relation(&row, "Parent").unwrap();
        assert_eq!(
            parent.scope.item_url(parent.number),
            "https://github.com/other/shared/issues/19"
        );
        assert_eq!(parent.title.as_deref(), Some("Shared project"));
        row["number"] = json!(20);
        assert!(relation(&row, "Sub-issue").is_err());
        row["html_url"] = json!("https://dev.azure.com/Other/Shared/issues/20");
        assert!(relation(&row, "Sub-issue").is_err());
    }
}
