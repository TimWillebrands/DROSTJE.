use super::*;
use std::collections::BTreeMap;

type Links = BTreeMap<u64, String>;

pub(in crate::issues) fn read_item(client: &Client<'_>, id: u64) -> Result<ReadItem, TrackerError> {
    let item = api(
        client,
        "GET",
        &format!("workitems/{id}?$expand=relations"),
        "7.1",
        None,
    )?;
    check_item(client, id, &item)?;
    let summary = summary(&item)?;
    let fields = &item["fields"];
    let mut notes = extra_fields(fields);
    let mut links = relations(client.scope, &item, &mut notes);
    let mut related = Vec::new();
    let ids = links.keys().copied().collect::<Vec<_>>();
    for batch in ids.chunks(200) {
        let response = api(
            client,
            "POST",
            "workitemsbatch",
            "7.1",
            Some(&json!({
                "ids": batch, "errorPolicy": "Omit",
                "fields": ["System.Id", "System.TeamProject", "System.Title"]
            })),
        );
        if let Err(error) = response.and_then(|rows| {
            for row in array(&rows["value"])? {
                if let Some(target) = resolve(client.scope, row, &mut links) {
                    related.push(target);
                }
            }
            Ok(())
        }) {
            notes.push(("Related work items unavailable".into(), error.to_string()));
            break;
        }
    }
    for (number, relation) in links {
        notes.push((relation, format!("#{number} (unavailable)")));
    }
    Ok(ReadItem {
        summary,
        body: fields["System.Description"]
            .as_str()
            .map(plain)
            .unwrap_or_default(),
        acceptance_criteria: fields[CRITERIA].as_str().map(plain),
        comments: read_comments(client, id, None),
        related,
        notes,
    })
}

fn extra_fields(fields: &Value) -> Vec<(String, String)> {
    let mut notes = Vec::new();
    for (name, field) in [
        ("Area", "System.AreaPath"),
        ("Reason", "System.Reason"),
        ("Created by", "System.CreatedBy"),
        ("Created", "System.CreatedDate"),
        ("Updated", "System.ChangedDate"),
        ("Priority", "Microsoft.VSTS.Common.Priority"),
        ("Severity", "Microsoft.VSTS.Common.Severity"),
        ("Story points", "Microsoft.VSTS.Scheduling.StoryPoints"),
        ("Effort", "Microsoft.VSTS.Scheduling.Effort"),
        ("Steps to reproduce", "Microsoft.VSTS.TCM.ReproSteps"),
        ("System information", "Microsoft.VSTS.TCM.SystemInfo"),
        ("Resolution", "Microsoft.VSTS.Common.Resolution"),
    ] {
        let value = &fields[field];
        let value = match value {
            Value::Number(n) => n.to_string(),
            Value::String(s) => plain(s),
            Value::Object(_) => text(&value["displayName"]),
            _ => continue,
        };
        if !value.is_empty() {
            notes.push((name.into(), value));
        }
    }
    notes
}

fn relations(scope: &Scope, item: &Value, notes: &mut Vec<(String, String)>) -> Links {
    let mut links = Links::new();
    if let Ok(parent) = number(&item["fields"]["System.Parent"]) {
        links.insert(parent, "Parent".into());
    }
    for row in item["relations"].as_array().into_iter().flatten() {
        let kind = row["rel"].as_str().unwrap_or("Link");
        let url = row["url"].as_str().unwrap_or_default();
        let name = row["attributes"]["name"].as_str().filter(|s| !s.is_empty());
        let label = match kind {
            "AttachedFile" => "Attachment",
            "ArtifactLink" => "Artifact",
            "Hyperlink" => "Link",
            "System.LinkTypes.Hierarchy-Reverse" => "Parent",
            "System.LinkTypes.Hierarchy-Forward" => "Child",
            "System.LinkTypes.Related" => "Related",
            "System.LinkTypes.Dependency-Reverse" => "Predecessor",
            "System.LinkTypes.Dependency-Forward" => "Successor",
            _ => name.unwrap_or(kind),
        };
        if matches!(kind, "AttachedFile" | "ArtifactLink" | "Hyperlink") {
            notes.push((label.into(), name.unwrap_or(url).into()));
        } else if let Some(id) = work_item_id(scope, url) {
            links.insert(id, label.into());
        } else {
            notes.push((label.into(), url.into()));
        }
    }
    links
}

fn work_item_id(scope: &Scope, url: &str) -> Option<u64> {
    let (base, id) = url.trim_end_matches('/').rsplit_once('/')?;
    let (base, endpoint) = base.rsplit_once("/_apis/")?;
    if !endpoint.eq_ignore_ascii_case("wit/workitems") {
        return None;
    }
    let address = base.strip_prefix("https://")?;
    let (host, path) = address.split_once('/').unwrap_or((address, ""));
    let owner = if host.eq_ignore_ascii_case("dev.azure.com") {
        path.split('/').next()?
    } else {
        host.strip_suffix(".visualstudio.com")?
    };
    if !owner.eq_ignore_ascii_case(&scope.owner) {
        return None;
    }
    id.parse().ok().filter(|n| *n > 0)
}

fn resolve(scope: &Scope, row: &Value, links: &mut Links) -> Option<RelatedItem> {
    let number = number(&row["id"]).ok()?;
    let project = row["fields"]["System.TeamProject"].as_str()?;
    let scope = Scope::from_url(&format!(
        "https://dev.azure.com/{}/{}",
        scope.owner,
        escape(project)
    ))?;
    Some(RelatedItem {
        scope,
        number,
        relation: links.remove(&number)?,
        title: row["fields"]["System.Title"].as_str().map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_resolves_org_ids_to_their_actual_project_and_keeps_attachment_names() {
        let scope = Scope::from_url("https://dev.azure.com/acme/Team").unwrap();
        let item = json!({
            "fields": {"System.Parent": 12},
            "relations": [
                {"rel":"System.LinkTypes.Hierarchy-Reverse", "url":"https://dev.azure.com/acme/_apis/wit/workItems/12"},
                {"rel":"System.LinkTypes.Hierarchy-Forward", "url":"https://acme.visualstudio.com/_apis/wit/workItems/13"},
                {"rel":"System.LinkTypes.Related", "url":"https://dev.azure.com/other/_apis/wit/workItems/14"},
                {"rel":"AttachedFile", "attributes":{"name":"report.pdf"}},
                {"rel":"Hyperlink", "url":"https://dev.azure.com/acme/_apis/wit/workItems/15"}
            ]
        });
        let mut notes = Vec::new();
        let mut links = relations(&scope, &item, &mut notes);
        assert_eq!(
            links,
            Links::from([(12, "Parent".into()), (13, "Child".into())])
        );
        assert!(notes.contains(&("Attachment".into(), "report.pdf".into())));
        let mut row = json!({"id":13, "fields":{"System.TeamProject":"Team B", "System.Title":"Implementation"}});
        let child = resolve(&scope, &row, &mut links).unwrap();
        assert_eq!(child.scope.web_url(), "https://dev.azure.com/acme/Team%20B");
        assert_eq!(child.title.as_deref(), Some("Implementation"));
        row["id"] = json!(14);
        assert!(resolve(&scope, &row, &mut links).is_none());
    }

    #[test]
    fn bug_fields_preserve_list_boundaries_without_html() {
        let fields = json!({"Microsoft.VSTS.TCM.ReproSteps":"<div>Open &amp; click</div><ol><li>A</li><li>B</li></ol>"});
        assert_eq!(
            extra_fields(&fields),
            [("Steps to reproduce".into(), "Open & click\n• A\n• B".into())]
        );
    }
}
