use super::*;
use crate::{
    model::IssueLink,
    tracker::{
        TrackerError,
        issues::{Client, Detail, Scope},
    },
};

#[derive(Clone)]
pub(crate) struct IssueContext {
    pub project: ProjectId,
    pub name: String,
    root: PathBuf,
    pub binding: Option<String>,
    pub azure_sprint_team: Option<String>,
    gh: Option<String>,
    az: Option<String>,
}

impl IssueContext {
    pub fn scope(&self) -> Result<Option<Scope>, TrackerError> {
        if let Some(binding) = &self.binding {
            return Scope::from_url(binding).map(Some).ok_or_else(|| {
                TrackerError::Failed(
                    "The saved tracker address is invalid. Change the tracker to continue.".into(),
                )
            });
        }
        Ok(platform::git(&self.root, &["remote", "get-url", "origin"])
            .ok()
            .as_deref()
            .and_then(Scope::from_remote))
    }

    pub fn with_client<T>(
        &self,
        scope: &Scope,
        run: impl FnOnce(Client<'_>) -> Result<T, TrackerError>,
    ) -> Result<T, TrackerError> {
        use crate::tracker::issues::Provider;
        let provider = scope.provider();
        let configured = match provider {
            Provider::GitHub => &self.gh,
            Provider::AzureDevOps => &self.az,
        };
        let path = platform::resolve_executable(provider.executable(), configured.as_deref())
            .map_err(|error| TrackerError::Unavailable(error.to_string()))?;
        run(Client {
            scope,
            executable: &path,
        })
    }
}

impl AppState {
    pub(crate) fn has_thread_issues(&self, id: ThreadId) -> bool {
        self.thread_issues(id).next().is_some()
    }

    pub(crate) fn thread_issues(
        &self,
        id: ThreadId,
    ) -> impl Iterator<Item = (Option<&str>, u64, &str)> {
        let thread = self.snapshot.threads.iter().find(|thread| thread.id == id);
        let linked = thread
            .into_iter()
            .flat_map(|thread| &thread.issues)
            .map(|link| (Some(link.scope.as_str()), link.number, link.title.as_str()));
        let review = thread
            .and_then(|thread| thread.pull_request.as_ref())
            .into_iter()
            .flat_map(|pr| {
                let scope = pr
                    .url
                    .split_once("/_git/")
                    .map_or(pr.url.as_str(), |(scope, _)| scope);
                pr.work_items
                    .iter()
                    .map(move |&number| (Some(scope), number, "Pull request"))
            });
        let factory = thread
            .filter(|thread| thread.kind == ThreadKind::Factory)
            .and_then(|thread| {
                let configured = thread
                    .factory
                    .as_ref()
                    .filter(|config| {
                        config.source_kind == crate::model::FactorySourceKind::WorkItem
                    })
                    .and_then(|config| config.source.trim().parse::<i32>().ok())
                    .filter(|id| *id > 0);
                configured.or_else(|| {
                    self.snapshot
                        .launches
                        .iter()
                        .find(|launch| launch.factory_thread_id == id)
                        .and_then(|launch| launch.work_item_id)
                        .filter(|id| *id > 0)
                })
            });
        linked
            .chain(review)
            .chain(factory.map(|number| (None, number as u64, "Factory")))
    }

    pub(crate) fn issue_context(&self) -> Option<IssueContext> {
        self.project_issue_context(self.project()?.id)
    }

    pub(crate) fn project_issue_context(&self, id: ProjectId) -> Option<IssueContext> {
        let project = self
            .snapshot
            .projects
            .iter()
            .find(|project| project.id == id)?;
        let executable = |name| {
            self.snapshot
                .settings
                .get("executables")
                .and_then(|tools| tools.get(name))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        Some(IssueContext {
            project: project.id,
            name: project.name.clone(),
            root: project.root.clone(),
            binding: project.defaults.issue_scope.clone(),
            azure_sprint_team: project.defaults.azure_sprint_team.clone(),
            gh: executable("gh"),
            az: executable("az"),
        })
    }

    pub(crate) fn issue_change_reason(&self, project: ProjectId) -> Option<String> {
        if self.project().is_none_or(|selected| selected.id != project) {
            return Some("Select this Project before making changes.".into());
        }
        self.mutable_project_reason()
    }

    pub(crate) fn set_issue_scope(
        &mut self,
        project: ProjectId,
        address: &str,
        team: &str,
    ) -> Result<()> {
        if let Some(reason) = self.issue_change_reason(project) {
            anyhow::bail!(reason);
        }
        let mut project = self.project().context("Select a Project")?.clone();
        let team = team.trim();
        anyhow::ensure!(
            !matches!(team, "." | "..")
                && !team.contains(['/', '\\'])
                && !team.chars().any(char::is_control),
            "Enter an Azure Boards team name or ID."
        );
        project.defaults.azure_sprint_team = (!team.is_empty()).then(|| team.to_owned());
        project.defaults.issue_scope = if address.trim().is_empty() {
            None
        } else {
            Some(
                Scope::from_url(address)
                    .context("Enter a GitHub repository or an Azure DevOps project URL.")?
                    .web_url(),
            )
        };
        self.save_project(project);
        Ok(())
    }

    pub(crate) fn set_thread_issue(
        &mut self,
        project: ProjectId,
        id: ThreadId,
        link: IssueLink,
        linked: bool,
    ) -> Result<()> {
        if let Some(reason) = self.issue_change_reason(project) {
            anyhow::bail!(reason);
        }
        let mut thread = self
            .snapshot
            .threads
            .iter()
            .find(|thread| {
                thread.id == id
                    && thread.project_id == project
                    && !thread.archived
                    && self.thread_listed_in(thread, self.active_space)
            })
            .context("Select an active Thread in this Project.")?
            .clone();
        let matches = |old: &IssueLink| {
            old.scope.eq_ignore_ascii_case(&link.scope) && old.number == link.number
        };
        if linked && !thread.issues.iter().any(matches) {
            thread.issues.push(link);
        } else if !linked {
            thread.issues.retain(|old| !matches(old));
        } else {
            return Ok(());
        }
        self.save_thread(thread);
        Ok(())
    }

    pub(crate) fn new_conversation_from_issue(
        &mut self,
        project: ProjectId,
        scope: &Scope,
        issue: &Detail,
    ) -> Result<()> {
        if let Some(reason) = self
            .issue_change_reason(project)
            .or_else(|| self.space_mutation_reason())
        {
            anyhow::bail!(reason);
        }
        let project = self.project().context("Select a Project")?.clone();
        let id = Uuid::new_v4();
        let mut thread = self.build_conversation(&project, None, id, None);
        let link = IssueLink {
            scope: scope.web_url(),
            number: issue.summary.number,
            title: issue.summary.title.clone(),
        };
        let mut draft = format!(
            "Work on {} #{}: {}\n{}",
            issue.summary.kind,
            link.number,
            link.title,
            scope.item_url(link.number)
        );
        if !issue.body.is_empty() {
            draft.push_str("\n\nDescription:\n");
            draft.push_str(&issue.body);
        }
        if let Some(criteria) = &issue.acceptance_criteria
            && !criteria.is_empty()
        {
            draft.push_str("\n\nAcceptance criteria:\n");
            draft.push_str(criteria);
        }
        thread.draft = draft;
        thread.issues.push(link);
        self.save_thread(thread);
        self.register_thread_membership(id, project.id, self.active_space)?;
        self.select_thread(id);
        Ok(())
    }
}
