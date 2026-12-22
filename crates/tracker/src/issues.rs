mod azure;
mod github;

use crate::TrackerError;
use serde_json::Value;
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provider {
    GitHub,
    AzureDevOps,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::AzureDevOps => "Azure DevOps",
        }
    }
    pub fn executable(self) -> &'static str {
        match self {
            Self::GitHub => "gh",
            Self::AzureDevOps => "az",
        }
    }
    fn login(self) -> &'static str {
        match self {
            Self::GitHub => "gh auth login",
            Self::AzureDevOps => "az login --allow-no-subscriptions",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scope {
    provider: Provider,
    owner: String,
    container: String,
}

impl Scope {
    pub fn from_remote(remote: &str) -> Option<Self> {
        Self::parse(remote, false)
    }

    pub fn from_url(url: &str) -> Option<Self> {
        Self::parse(url, true)
    }

    fn parse(value: &str, web: bool) -> Option<Self> {
        let value = value.trim().trim_end_matches('/');
        let (host, path) = match value.split_once("://") {
            Some(("https" | "http", rest)) => rest.split_once('/')?,
            Some(("ssh", rest)) if !web => rest.split_once('/')?,
            None if !web => value.split_once(':')?,
            _ => return None,
        };
        let host = host.rsplit('@').next()?.to_ascii_lowercase();
        let parts: Vec<_> = path.split('/').collect();
        let (provider, owner, container) = match (host.as_str(), parts.as_slice()) {
            ("github.com", [owner, repo]) => (
                Provider::GitHub,
                *owner,
                if web {
                    repo
                } else {
                    repo.strip_suffix(".git").unwrap_or(repo)
                },
            ),
            ("dev.azure.com", [org, project]) if web => (Provider::AzureDevOps, *org, *project),
            ("dev.azure.com", [org, project, "_git", _]) if !web => {
                (Provider::AzureDevOps, *org, *project)
            }
            ("ssh.dev.azure.com" | "vs-ssh.visualstudio.com", ["v3", org, project, _]) if !web => {
                (Provider::AzureDevOps, *org, *project)
            }
            (legacy, [project, "_git", _]) if !web => (
                Provider::AzureDevOps,
                legacy.strip_suffix(".visualstudio.com")?,
                *project,
            ),
            (legacy, [project]) if web => (
                Provider::AzureDevOps,
                legacy.strip_suffix(".visualstudio.com")?,
                *project,
            ),
            _ => return None,
        };
        let owner = unescape(owner)?.to_ascii_lowercase();
        let mut container = unescape(container)?;
        if provider == Provider::GitHub {
            container.make_ascii_lowercase();
        }
        let slug = |s: &str| {
            s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        };
        (slug(&owner) && (provider != Provider::GitHub || slug(&container))).then_some(Self {
            provider,
            owner,
            container,
        })
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    pub fn web_url(&self) -> String {
        let host = match self.provider {
            Provider::GitHub => "github.com",
            Provider::AzureDevOps => "dev.azure.com",
        };
        format!("https://{host}/{}/{}", self.owner, escape(&self.container))
    }

    pub fn item_url(&self, number: u64) -> String {
        let path = match self.provider {
            Provider::GitHub => "issues",
            Provider::AzureDevOps => "_workitems/edit",
        };
        format!("{}/{path}/{number}", self.web_url())
    }
}

fn unescape(value: &str) -> Option<String> {
    let mut bytes = value.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte);
        }
    }
    let decoded = String::from_utf8(decoded).ok()?;
    (!decoded.trim().is_empty()
        && decoded != "."
        && decoded != ".."
        && !decoded.contains(['/', '\\', '?', '#'])
        && !decoded.chars().any(char::is_control))
    .then_some(decoded)
}

fn escape(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub kind: String,
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
    pub iteration: Option<String>,
}

pub struct SavedIssue {
    pub summary: Summary,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub author: String,
    pub body: String,
    pub created: String,
}

#[derive(Clone, Debug)]
pub struct State {
    pub name: String,
    pub completed: bool,
}

#[derive(Clone, Debug)]
pub struct WorkItemType {
    pub name: String,
    pub states: Vec<State>,
    pub acceptance_criteria: bool,
}

#[derive(Clone, Debug)]
pub struct ReadItem {
    pub summary: Summary,
    pub body: String,
    pub acceptance_criteria: Option<String>,
    pub comments: Result<Page<Comment>, TrackerError>,
    pub related: Vec<RelatedItem>,
    pub notes: Vec<(String, String)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelatedItem {
    pub scope: Scope,
    pub number: u64,
    pub relation: String,
    pub title: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Detail {
    pub summary: Summary,
    pub body: String,
    pub acceptance_criteria: Option<String>,
    pub comments: Result<Page<Comment>, TrackerError>,
    pub workflow: WorkItemType,
    pub revision: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub text: String,
    pub state: String,
    pub assignee: String,
    pub sprints: SprintFilter,
}

#[derive(Clone, Debug, Default)]
pub enum SprintFilter {
    #[default]
    All,
    Only(Vec<String>),
    First(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct Sprint {
    pub name: String,
    pub path: String,
    pub start: Option<String>,
    pub current: bool,
}

#[derive(Default)]
pub struct Changes {
    pub title: Option<String>,
    pub body: Option<String>,
    pub acceptance_criteria: Option<String>,
    pub assignees: Option<Vec<String>>,
    pub state: Option<String>,
}

pub struct Client<'a> {
    pub scope: &'a Scope,
    pub executable: &'a Path,
}

impl Client<'_> {
    pub fn sprints(
        &self,
        team: Option<&str>,
        current_only: bool,
    ) -> Result<Vec<Sprint>, TrackerError> {
        match self.scope.provider {
            Provider::AzureDevOps => azure::sprints(self, team, current_only),
            Provider::GitHub => Err(TrackerError::Failed(
                "Sprint filters are available for Azure Boards.".into(),
            )),
        }
    }

    pub fn list(&self, query: &Query, cursor: Option<&str>) -> Result<Page<Summary>, TrackerError> {
        match self.scope.provider {
            Provider::GitHub => github::list(self, query, cursor),
            Provider::AzureDevOps => azure::list(self, query, cursor),
        }
    }

    pub fn read_item(&self, number: u64) -> Result<ReadItem, TrackerError> {
        match self.scope.provider {
            Provider::GitHub => github::read_item(self, number),
            Provider::AzureDevOps => azure::read_item(self, number),
        }
    }

    pub fn detail(&self, number: u64) -> Result<Detail, TrackerError> {
        match self.scope.provider {
            Provider::GitHub => github::detail(self, number),
            Provider::AzureDevOps => azure::detail(self, number),
        }
    }

    pub fn comments(
        &self,
        number: u64,
        cursor: Option<&str>,
    ) -> Result<Page<Comment>, TrackerError> {
        match self.scope.provider {
            Provider::GitHub => github::comments(self, number, cursor),
            Provider::AzureDevOps => azure::comments(self, number, cursor),
        }
    }

    pub fn types(&self) -> Result<Vec<WorkItemType>, TrackerError> {
        match self.scope.provider {
            Provider::GitHub => Ok(vec![github::issue_type()]),
            Provider::AzureDevOps => azure::types(self),
        }
    }

    pub fn create(
        &self,
        kind: &WorkItemType,
        changes: &Changes,
    ) -> Result<SavedIssue, TrackerError> {
        if changes
            .title
            .as_ref()
            .is_none_or(|title| title.trim().is_empty())
        {
            return Err(TrackerError::Failed("Enter a title.".into()));
        }
        match self.scope.provider {
            Provider::GitHub => github::write(self, None, changes),
            Provider::AzureDevOps => {
                azure::write(self, None, kind, changes).map(|summary| SavedIssue {
                    summary,
                    warning: None,
                })
            }
        }
    }

    pub fn update(&self, detail: &Detail, changes: &Changes) -> Result<SavedIssue, TrackerError> {
        if changes
            .title
            .as_ref()
            .is_some_and(|title| title.trim().is_empty())
        {
            return Err(TrackerError::Failed("Enter a title.".into()));
        }
        if changes.state.as_ref().is_some_and(|state| {
            !detail
                .workflow
                .states
                .iter()
                .any(|allowed| &allowed.name == state)
        }) {
            return Err(TrackerError::Failed(
                "Choose a state available for this issue.".into(),
            ));
        }
        match self.scope.provider {
            Provider::GitHub => github::write(self, Some(detail.summary.number), changes),
            Provider::AzureDevOps => azure::write(self, Some(detail), &detail.workflow, changes)
                .map(|summary| SavedIssue {
                    summary,
                    warning: None,
                }),
        }
    }

    pub fn comment(&self, number: u64, body: &str) -> Result<(), TrackerError> {
        if body.trim().is_empty() {
            return Err(TrackerError::Failed("Write a comment first.".into()));
        }
        match self.scope.provider {
            Provider::GitHub => github::comment(self, number, body),
            Provider::AzureDevOps => azure::comment(self, number, body),
        }
    }

    fn run(&self, args: &[&str], input: Option<&Value>) -> Result<Value, TrackerError> {
        let provider = self.scope.provider;
        let mut child = Command::new(self.executable)
            .args(args)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                TrackerError::Unavailable(format!("Could not run {}: {e}", provider.executable()))
            })?;
        let writer = input.zip(child.stdin.take()).map(|(input, mut stdin)| {
            let bytes = input.to_string();
            std::thread::spawn(move || stdin.write_all(bytes.as_bytes()))
        });
        let stdout = child
            .stdout
            .take()
            .map(|stdout| read_pipe(stdout, 8 * 1024 * 1024));
        let stderr = child
            .stderr
            .take()
            .map(|stderr| read_pipe(stderr, 32 * 1024));
        let deadline = Instant::now() + Duration::from_secs(25);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(TrackerError::Failed(format!(
                        "{} did not confirm the request. Refresh before retrying any changes.",
                        provider.name()
                    )));
                }
            }
        };
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        let join = |pipe: Option<std::thread::JoinHandle<std::io::Result<Vec<u8>>>>| {
            pipe.and_then(|pipe| pipe.join().ok())
                .and_then(Result::ok)
                .ok_or_else(invalid_response)
        };
        if status.success() {
            return serde_json::from_slice(&join(stdout)?).map_err(|_| {
                TrackerError::Failed(format!(
                    "{} returned an unreadable response. Refresh before retrying any changes.",
                    provider.name()
                ))
            });
        }
        let errors = join(stderr)?;
        let stderr = String::from_utf8_lossy(&errors);
        let lower = stderr.to_ascii_lowercase();
        if [
            "http 401",
            "unauthorized",
            "auth login",
            "az login",
            "vs30063",
            "authentication failed",
            "tf400813",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
        {
            return Err(TrackerError::Auth(format!(
                "Sign in with {}, then refresh.",
                provider.login()
            )));
        }
        if lower.contains("404") || lower.contains("not found") {
            return Err(TrackerError::NotFound(format!(
                "{} could not find this issue or scope. Check its address and your access.",
                provider.name()
            )));
        }
        let detail: String = stderr.trim().chars().take(500).collect();
        Err(TrackerError::Failed(if detail.is_empty() {
            format!("{} rejected the request.", provider.name())
        } else {
            detail
        }))
    }
}

fn read_pipe(
    mut pipe: impl Read + Send + 'static,
    limit: u64,
) -> std::thread::JoinHandle<std::io::Result<Vec<u8>>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        (&mut pipe).take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            std::io::copy(&mut pipe, &mut std::io::sink())?;
            return Err(std::io::Error::other(
                "Issue tracker response exceeded its limit",
            ));
        }
        Ok(bytes)
    })
}

const PAGE_SIZE: usize = 30;

fn invalid_response() -> TrackerError {
    TrackerError::Failed(
        "The tracker returned an unexpected response. Refresh and try again.".into(),
    )
}

fn array(value: &Value) -> Result<&Vec<Value>, TrackerError> {
    value.as_array().ok_or_else(invalid_response)
}

fn required(value: &Value) -> Result<&str, TrackerError> {
    value.as_str().ok_or_else(invalid_response)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

fn number(value: &Value) -> Result<u64, TrackerError> {
    value
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(invalid_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_azure_remotes_to_the_project_and_github_remotes_to_the_repo() {
        let azure = Scope::from_remote("git@ssh.dev.azure.com:v3/acme/Team%20One/code").unwrap();
        assert_eq!(
            azure,
            Scope::from_remote("https://acme.visualstudio.com/Team%20One/_git/other").unwrap()
        );
        assert_eq!(azure.web_url(), "https://dev.azure.com/acme/Team%20One");
        let github = Scope::from_remote("git@github.com:Owner/DROSTJE..git").unwrap();
        assert_eq!(github.web_url(), "https://github.com/owner/drostje.");
        assert!(
            Scope::from_remote("https://dev.azure.com.evil.example/acme/project/_git/repo")
                .is_none()
        );
    }
}
