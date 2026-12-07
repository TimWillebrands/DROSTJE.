use super::*;
use crate::harness::{ChildPermission, permission_bounds, resolve_child_permission};
use crate::network::subagents::{
    self as network_subagents, Action, Admission, ChildRun, Isolation, MAX_RUNNING, Spawn,
};

pub(super) type ToolReply = std::sync::mpsc::Sender<std::result::Result<Value, String>>;

pub const STOP_RUNNING_SUBAGENTS_FIRST: &str = "Stop its running Subagents first";
pub const NOT_A_SUBAGENT: &str = "This Conversation is not a Subagent";
pub const SUBAGENT_NOT_RUNNING: &str = "Subagent is not running";
pub const PARENT_ARCHIVED: &str = "Parent Conversation was archived";
pub const PARENT_IN_ANOTHER_SPACE: &str = "Parent Conversation is in another Space";
pub const PARENT_MISSING: &str = "Parent Conversation no longer exists";
pub const SUBAGENT_CANNOT_START_SUBAGENTS: &str = "A Subagent cannot start Subagents of its own";
const MAX_TITLE_CHARS: usize = 200;
const RUNTIME_STOPPED: &str = "Runtime stopped before the turn reported an end";
const FAILED_WITHOUT_REASON: &str = "The harness reported a failed turn without a reason";
const ENDED_WITHOUT_OUTCOME: &str = "The harness ended the turn without reporting how it ended";
const MAX_START_FAILURE_CHARS: usize = 2000;
const SPAWN_CANCELLED_BY_PARENT_STOP: &str =
    "The parent was interrupted before the Subagent's worktree was ready; nothing was started";
const NEEDS_AUTOMATIC_DELIVERY: &str = "Join the Space network and allow automatic delivery before starting Subagents; their reports arrive as network messages";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    Starting,
    Running,
    Queued,
    Completed,
    Stopped,
    Failed,
    Unknown,
}

impl RowStatus {
    pub fn running(self) -> bool {
        match self {
            Self::Starting | Self::Running => true,
            Self::Queued | Self::Completed | Self::Stopped | Self::Failed | Self::Unknown => false,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Queued => "queued",
            Self::Completed => "completed",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentRow {
    pub thread: ThreadId,
    pub request_id: String,
    pub title: String,
    pub status: RowStatus,
    pub harness: String,
    pub model: Option<ModelKey>,
    pub effort: Option<String>,
    pub permission: Option<String>,
    pub worktree: Option<String>,
    pub tokens: Option<SpendStatus>,
    pub started_at: Option<String>,
    pub settled_at: Option<String>,
}

impl SubagentRow {
    fn json(&self) -> Value {
        json!({
            "child": self.thread,
            "request_id": self.request_id,
            "title": self.title,
            "status": self.status.as_str(),
            "harness": self.harness,
            "model": self.model,
            "effort": self.effort,
            "permission": self.permission,
            "worktree": self.worktree,
            "started_at": self.started_at,
            "settled_at": self.settled_at,
        })
    }
}

pub(super) fn row(
    thread: &Thread,
    session: Option<&ConversationSession>,
    active: bool,
    worktree: Option<&Worktree>,
) -> SubagentRow {
    let link = thread.subagent.as_ref();
    let turn = link.and_then(|link| link.turn.as_ref());
    let dispatching = !thread.queued.is_empty()
        && session.is_some_and(|session| {
            session.auto_dispatch
                && !matches!(
                    session.state,
                    ConversationState::Disconnected | ConversationState::Failed
                )
        });
    let status = if active || session.is_some_and(|session| session.preparing) {
        RowStatus::Running
    } else if dispatching {
        RowStatus::Starting
    } else {
        match turn.map(|turn| turn.outcome) {
            None if !thread.queued.is_empty() => RowStatus::Queued,
            None => RowStatus::Unknown,
            Some(None) | Some(Some(SubagentOutcome::Unknown)) => RowStatus::Unknown,
            Some(Some(SubagentOutcome::Completed)) => RowStatus::Completed,
            Some(Some(SubagentOutcome::Stopped)) => RowStatus::Stopped,
            Some(Some(SubagentOutcome::Failed)) => RowStatus::Failed,
        }
    };
    SubagentRow {
        thread: thread.id,
        request_id: link.map(|link| link.request_id.clone()).unwrap_or_default(),
        title: thread.title.clone(),
        status,
        harness: thread.harness.clone(),
        model: thread.model.clone(),
        effort: thread.effort.clone(),
        permission: thread.permission_mode.clone(),
        worktree: worktree.map(|worktree| worktree.branch.clone()),
        tokens: session.map(|session| session.spend_status(&thread.harness)),
        started_at: turn.map(|turn| turn.started_at.clone()),
        settled_at: turn.and_then(|turn| turn.settled_at.clone()),
    }
}

pub(super) fn turn_outcome(
    outcome: &TurnOutcome,
    error: Option<&str>,
) -> (SubagentOutcome, SubagentReportOutcome) {
    match outcome {
        TurnOutcome::Completed => (SubagentOutcome::Completed, SubagentReportOutcome::Completed),
        TurnOutcome::Interrupted => (SubagentOutcome::Stopped, SubagentReportOutcome::Stopped),
        TurnOutcome::Failed => (
            SubagentOutcome::Failed,
            SubagentReportOutcome::Failed {
                reason: error.unwrap_or(FAILED_WITHOUT_REASON).to_owned(),
            },
        ),
        TurnOutcome::Unknown => (
            SubagentOutcome::Unknown,
            SubagentReportOutcome::Unknown {
                reason: ENDED_WITHOUT_OUTCOME.into(),
            },
        ),
    }
}

pub(super) fn runtime_stopped() -> (SubagentOutcome, SubagentReportOutcome) {
    (
        SubagentOutcome::Unknown,
        SubagentReportOutcome::Unknown {
            reason: RUNTIME_STOPPED.into(),
        },
    )
}

pub(super) fn failed_start() -> (Uuid, SubagentTurn) {
    let turn = Uuid::new_v4();
    let now = platform::now();
    (
        turn,
        SubagentTurn {
            id: turn,
            started_at: now.clone(),
            settled_at: Some(now),
            outcome: Some(SubagentOutcome::Failed),
        },
    )
}

pub(super) fn start_failure_reason(error: &str) -> String {
    let error: String = error.trim().chars().take(MAX_START_FAILURE_CHARS).collect();
    format!("The Subagent's runtime could not start: {error}")
}

pub(super) fn record_settled_turn(
    thread: &mut Thread,
    turn: Uuid,
    outcome: SubagentOutcome,
) -> bool {
    let Some(open) = thread
        .subagent
        .as_mut()
        .and_then(|link| link.turn.as_mut())
        .filter(|open| open.id == turn && open.outcome.is_none())
    else {
        return false;
    };
    open.outcome = Some(outcome);
    open.settled_at = Some(platform::now());
    true
}

pub(super) fn last_assistant_text(messages: &[Arc<Message>]) -> String {
    for message in messages.iter().rev() {
        match message.role.as_str() {
            "assistant" => {
                let text: Vec<&str> = message
                    .content
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::Text(text) => {
                            (!text.trim().is_empty()).then_some(text.as_str())
                        }
                        ContentBlock::Thinking(_)
                        | ContentBlock::Image(_)
                        | ContentBlock::ImageError(_)
                        | ContentBlock::PeerMessage(_)
                        | ContentBlock::ToolCall { .. } => None,
                    })
                    .collect();
                if !text.is_empty() {
                    return text.join("\n\n");
                }
            }
            "user" | "peer" => break,
            _ => {}
        }
    }
    String::new()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Settlement {
    Report,
    ParentStopped,
    NotLive,
}

#[derive(Clone, Debug)]
pub(super) struct ChildPlan {
    child: ThreadId,
    request_id: String,
    title: Option<String>,
    harness: String,
    model: Option<ModelKey>,
    effort: Option<String>,
    requested: RequestedPermission,
    permission: Option<String>,
    prompt: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RequestedPermission {
    Inherit,
    Mode(String),
}

impl RequestedPermission {
    fn resolve_under(
        &self,
        parent: &Thread,
        harness: &str,
    ) -> std::result::Result<Option<String>, String> {
        let requested = match self {
            Self::Inherit => ChildPermission::Inherit,
            Self::Mode(mode) => ChildPermission::Mode(mode),
        };
        resolve_child_permission(
            &parent.harness,
            parent.permission_mode.as_deref(),
            harness,
            requested,
        )
        .map_err(|refusal| refusal.to_string())
    }
}

pub(super) struct PendingSpawn {
    parent: ThreadId,
    plan: ChildPlan,
    base: String,
    waiters: Vec<ToolReply>,
}

#[derive(Default)]
pub(super) struct Subagents {
    live: HashMap<ThreadId, Uuid>,
    parent_stops: HashSet<(ThreadId, Uuid)>,
    worktree_spawns: HashMap<ProjectId, VecDeque<PendingSpawn>>,
}

impl Subagents {
    pub(super) fn turn_started(&mut self, child: ThreadId, turn: Uuid) {
        self.live.insert(child, turn);
        self.parent_stops
            .retain(|(stopped, stopped_turn)| *stopped != child || *stopped_turn == turn);
    }

    pub(super) fn live_turn(&self, child: ThreadId) -> Option<Uuid> {
        self.live.get(&child).copied()
    }

    pub(super) fn parent_stop(
        &mut self,
        child: ThreadId,
        starting: impl IntoIterator<Item = Uuid>,
    ) {
        let live = self.live.get(&child).copied();
        self.parent_stops
            .extend(live.into_iter().chain(starting).map(|turn| (child, turn)));
    }

    pub(super) fn settle(&mut self, child: ThreadId, turn: Uuid) -> Settlement {
        if self.live.get(&child) != Some(&turn) {
            return Settlement::NotLive;
        }
        self.live.remove(&child);
        if self.parent_stops.remove(&(child, turn)) {
            Settlement::ParentStopped
        } else {
            Settlement::Report
        }
    }

    fn pending(&self, parent: ThreadId) -> impl Iterator<Item = &PendingSpawn> {
        self.worktree_spawns
            .values()
            .flatten()
            .filter(move |pending| pending.parent == parent)
    }

    fn pending_child_mut(&mut self, child: ThreadId) -> Option<&mut PendingSpawn> {
        self.worktree_spawns
            .values_mut()
            .flatten()
            .find(|pending| pending.plan.child == child)
    }
}

impl AppState {
    pub fn subagent_tool(
        &mut self,
        thread: ThreadId,
        token: Uuid,
        action: Action,
        reply: ToolReply,
    ) {
        if let Err(error) = self.runtime_caller(thread, token) {
            let _ = reply.send(Err(error));
            return;
        }
        let result = match action {
            Action::Capabilities {} => Ok(self.subagent_capabilities(thread)),
            Action::List {} => Ok(json!({
                "subagents": self
                    .subagent_rows(thread)
                    .iter()
                    .map(SubagentRow::json)
                    .collect::<Vec<_>>(),
            })),
            Action::Stop { child } => self.stop_subagent_for_parent(thread, child),
            Action::Spawn(spawn) => {
                self.spawn_subagent(thread, spawn, reply);
                return;
            }
        };
        let _ = reply.send(result);
    }

    pub fn subagent_rows(&self, parent: ThreadId) -> Vec<SubagentRow> {
        let mut rows: Vec<_> = self
            .snapshot
            .threads
            .iter()
            .filter(|thread| {
                thread
                    .subagent
                    .as_ref()
                    .is_some_and(|link| link.parent == parent)
            })
            .map(|thread| self.subagent_row(thread))
            .collect();
        rows.sort_by(|a, b| {
            let created = |row: &SubagentRow| {
                self.snapshot
                    .threads
                    .iter()
                    .find(|thread| thread.id == row.thread)
                    .map(|thread| thread.created_at.clone())
            };
            created(a).cmp(&created(b))
        });
        rows
    }

    fn subagent_row(&self, thread: &Thread) -> SubagentRow {
        let worktree = self
            .thread_worktree(thread)
            .filter(|worktree| worktree.created_by == thread.id);
        row(
            thread,
            self.conversations.get(&thread.id),
            self.active_threads.contains(&thread.id),
            worktree,
        )
    }

    pub fn subagent_running(&self, child: ThreadId) -> bool {
        self.snapshot
            .threads
            .iter()
            .find(|thread| thread.id == child && thread.subagent.is_some())
            .is_some_and(|thread| self.subagent_row(thread).status.running())
    }

    pub fn running_subagents(&self, parent: ThreadId) -> Vec<ThreadId> {
        self.snapshot
            .threads
            .iter()
            .filter(|thread| {
                thread
                    .subagent
                    .as_ref()
                    .is_some_and(|link| link.parent == parent)
            })
            .filter(|thread| self.subagent_row(thread).status.running())
            .map(|thread| thread.id)
            .collect()
    }

    pub fn stop_subagent_reason(&self, child: ThreadId) -> Option<String> {
        if !self
            .snapshot
            .threads
            .iter()
            .any(|thread| thread.id == child && thread.subagent.is_some())
        {
            return Some(NOT_A_SUBAGENT.into());
        }
        (!self.subagent_running(child)).then(|| SUBAGENT_NOT_RUNNING.into())
    }

    pub fn stop_subagent(&mut self, child: ThreadId) {
        if self.stop_subagent_reason(child).is_some() {
            return;
        }
        if self.active_threads.contains(&child) {
            self.interrupt(child);
        } else if let Some(session) = self.conversations.get_mut(&child) {
            session.auto_dispatch = false;
        }
    }

    pub(super) fn stop_running_subagents(&mut self, parent: ThreadId) {
        for child in self.running_subagents(parent) {
            self.stop_subagent(child);
        }
        self.cancel_worktree_spawns(parent);
    }

    fn cancel_worktree_spawns(&mut self, parent: ThreadId) {
        let mut moved_on = Vec::new();
        for (project, queue) in &mut self.subagents.worktree_spawns {
            let in_progress = queue.front().is_some_and(|front| front.parent == parent);
            let (cancelled, kept): (VecDeque<_>, VecDeque<_>) = std::mem::take(queue)
                .into_iter()
                .partition(|pending| pending.parent == parent);
            *queue = kept;
            for waiter in cancelled.into_iter().flat_map(|pending| pending.waiters) {
                let _ = waiter.send(Err(SPAWN_CANCELLED_BY_PARENT_STOP.into()));
            }
            if in_progress && !queue.is_empty() {
                moved_on.push(*project);
            }
        }
        self.subagents
            .worktree_spawns
            .retain(|_, queue| !queue.is_empty());
        for project in moved_on {
            self.start_worktree_spawn(project);
        }
    }

    fn stop_subagent_for_parent(
        &mut self,
        parent: ThreadId,
        child: ThreadId,
    ) -> std::result::Result<Value, String> {
        if !self.snapshot.threads.iter().any(|thread| {
            thread.id == child
                && thread
                    .subagent
                    .as_ref()
                    .is_some_and(|link| link.parent == parent)
        }) {
            return Err(format!("{child} is not one of your Subagents"));
        }
        if let Some(reason) = self.stop_subagent_reason(child) {
            return Err(reason);
        }
        let interrupted = self.active_threads.contains(&child);
        let starting = self
            .network_turn_starting(child)
            .into_iter()
            .chain(self.artifact_turn_starting(child));
        self.subagents.parent_stop(child, starting);
        self.stop_subagent(child);
        Ok(json!({
            "child": child,
            "status": if interrupted { "stopping" } else { "queued" },
        }))
    }

    pub fn open_parent_reason(&self, child: ThreadId) -> Option<String> {
        let Some(link) = self
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == child)
            .and_then(|thread| thread.subagent.as_ref())
        else {
            return Some(NOT_A_SUBAGENT.into());
        };
        match self
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == link.parent)
        {
            None => Some(PARENT_MISSING.into()),
            Some(parent) if parent.archived => Some(PARENT_ARCHIVED.into()),
            Some(_) if !self.thread_in_active_space(link.parent) => {
                Some(PARENT_IN_ANOTHER_SPACE.into())
            }
            Some(_) => None,
        }
    }

    pub fn open_parent(&mut self, child: ThreadId) {
        if self.open_parent_reason(child).is_some() {
            return;
        }
        if let Some(parent) = self
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == child)
            .and_then(|thread| thread.subagent.as_ref())
            .map(|link| link.parent)
        {
            self.select_thread(parent);
        }
    }

    pub fn subagent_start_reason(&self, parent: ThreadId) -> Option<String> {
        let Some(caller) = self.snapshot.threads.iter().find(|t| t.id == parent) else {
            return Some("Conversation no longer exists".into());
        };
        if caller.subagent.is_some() {
            return Some(SUBAGENT_CANNOT_START_SUBAGENTS.into());
        }
        self.subagent_parent_reason(caller)
    }

    fn subagent_capabilities(&self, parent: ThreadId) -> Value {
        let Some(caller) = self.snapshot.threads.iter().find(|t| t.id == parent) else {
            return json!({"can_spawn": false, "reason": "Conversation no longer exists"});
        };
        let refusal = if caller.subagent.is_some() {
            Some(network_subagents::SpawnRefusal::Nested.to_string())
        } else {
            self.subagent_parent_reason(caller)
        };
        let rank = permission_bounds(&caller.harness, caller.permission_mode.as_deref()).floor;
        let harnesses: Vec<Value> = harness::CONVERSATION_HARNESSES
            .iter()
            .map(|name| {
                let modes: Vec<Value> = harness::permission_modes(name)
                    .iter()
                    .map(|(mode, label)| {
                        json!({
                            "mode": mode,
                            "label": label,
                            "allowed": resolve_child_permission(
                                &caller.harness,
                                caller.permission_mode.as_deref(),
                                name,
                                ChildPermission::Mode(mode),
                            )
                            .is_ok(),
                        })
                    })
                    .collect();
                let inherit = match resolve_child_permission(
                    &caller.harness,
                    caller.permission_mode.as_deref(),
                    name,
                    ChildPermission::Inherit,
                ) {
                    Ok(mode) => json!({"mode": mode}),
                    Err(refusal) => json!({"refused": refusal.to_string()}),
                };
                json!({
                    "harness": name,
                    "name": harness::display_name(name),
                    "setup_issue": self.harness_setup_issue(name),
                    "permissions": modes,
                    "inherit": inherit,
                    "models": self.live_models(name).map(|models| models
                        .iter()
                        .map(|model| json!({
                            "provider": model.key.provider,
                            "id": model.key.id,
                            "name": model.name,
                            "efforts": model.efforts,
                        }))
                        .collect::<Vec<_>>()),
                })
            })
            .collect();
        json!({
            "can_spawn": refusal.is_none(),
            "reason": refusal,
            "max_running": MAX_RUNNING,
            "running": self.running_subagents(parent).len()
                + self.subagents.pending(parent).count(),
            "parent": {
                "harness": caller.harness,
                "permission": caller.permission_mode,
                "permission_rank": rank.to_string(),
            },
            "isolation": ["shared", "worktree"],
            "harnesses": harnesses,
        })
    }

    fn harness_setup_issue(&self, name: &str) -> Option<String> {
        let executable = match harness::executable_name(name) {
            Ok(executable) => executable,
            Err(error) => return Some(format!("{error:#}")),
        };
        match self.diagnostics.get(executable) {
            Some(diagnostic) if diagnostic.starts_with("Resolved") => None,
            Some(diagnostic) => Some(format!(
                "{} is not set up ({diagnostic}); the user installs it and configures it in Settings › Tools",
                harness::display_name(name)
            )),
            None => Some(format!(
                "{} has not been checked yet; the user can review it in Settings › Tools",
                harness::display_name(name)
            )),
        }
    }

    fn live_models(&self, name: &str) -> Option<&[ModelChoice]> {
        self.conversations
            .iter()
            .filter(|(id, _)| {
                self.snapshot
                    .threads
                    .iter()
                    .any(|thread| thread.id == **id && thread.harness == name)
            })
            .map(|(_, session)| session.models.as_slice())
            .find(|models| !models.is_empty())
    }

    fn subagent_parent_reason(&self, parent: &Thread) -> Option<String> {
        if parent.kind != ThreadKind::Conversation || parent.remote.is_some() {
            return Some("Subagents can only be started from a local Conversation".into());
        }
        if parent.archived
            || self
                .snapshot
                .projects
                .iter()
                .find(|project| project.id == parent.project_id)
                .is_none_or(|project| project.archived)
        {
            return Some("Archived history is read-only".into());
        }
        if self.thread_space(parent.id).is_none() {
            return Some("This Conversation belongs to no Space".into());
        }
        if let Some(reason) = self.network_membership_reason(parent.id) {
            return Some(reason);
        }
        let automatic = self.network.snapshot.members.iter().any(|member| {
            member.thread == parent.id
                && member.automatic
                && self.thread_in_space(parent.id, member.space)
        });
        (!automatic).then(|| NEEDS_AUTOMATIC_DELIVERY.into())
    }

    fn spawn_subagent(&mut self, parent: ThreadId, spawn: Spawn, reply: ToolReply) {
        let Some(caller) = self
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == parent)
            .cloned()
        else {
            let _ = reply.send(Err("Conversation no longer exists".into()));
            return;
        };
        let records: Vec<(ThreadId, String, bool)> = self
            .snapshot
            .threads
            .iter()
            .filter_map(|thread| {
                let link = thread
                    .subagent
                    .as_ref()
                    .filter(|link| link.parent == parent)?;
                Some((
                    thread.id,
                    link.request_id.clone(),
                    self.subagent_row(thread).status.running(),
                ))
            })
            .chain(
                self.subagents
                    .pending(parent)
                    .map(|pending| (pending.plan.child, pending.plan.request_id.clone(), true)),
            )
            .collect();
        let children: Vec<ChildRun> = records
            .iter()
            .map(|(thread, request_id, running)| ChildRun {
                thread: *thread,
                request_id,
                running: *running,
            })
            .collect();
        match network_subagents::admit(caller.subagent.is_some(), &children, &spawn) {
            Err(refusal) => {
                let _ = reply.send(Err(refusal.to_string()));
            }
            Ok(Admission::Existing(child)) => {
                if let Some(pending) = self.subagents.pending_child_mut(child) {
                    pending.waiters.push(reply);
                    return;
                }
                let status = self
                    .snapshot
                    .threads
                    .iter()
                    .find(|thread| thread.id == child)
                    .map(|thread| self.subagent_row(thread).status);
                let _ = reply.send(Ok(json!({
                    "child": child,
                    "status": status.map(RowStatus::as_str),
                    "existing": true,
                })));
            }
            Ok(Admission::New) => match self.plan_subagent(&caller, &spawn) {
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
                Ok(plan) => match spawn.isolation {
                    Isolation::Shared => {
                        self.create_subagent(&caller, plan, caller.worktree_id, vec![reply])
                    }
                    Isolation::Worktree => self.queue_worktree_spawn(&caller, plan, reply),
                },
            },
        }
    }

    fn plan_subagent(
        &self,
        parent: &Thread,
        spawn: &Spawn,
    ) -> std::result::Result<ChildPlan, String> {
        if let Some(reason) = self.subagent_parent_reason(parent) {
            return Err(reason);
        }
        let harness = spawn
            .harness
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(&parent.harness)
            .to_owned();
        if !harness::CONVERSATION_HARNESSES.contains(&harness.as_str()) {
            return Err(format!(
                "Unknown harness {harness}; use one of: {}",
                harness::CONVERSATION_HARNESSES.join(", ")
            ));
        }
        if let Some(issue) = self.harness_setup_issue(&harness) {
            return Err(issue);
        }
        let known = self.live_models(&harness);
        let choice = spawn.model.as_ref().and_then(|model| {
            known.and_then(|models| models.iter().find(|choice| &choice.key == model))
        });
        if let (Some(model), Some(_), None) = (&spawn.model, known, choice) {
            return Err(format!(
                "{} does not offer model {}/{}; leave model out for the harness default",
                harness::display_name(&harness),
                model.provider,
                model.id
            ));
        }
        let effort = spawn
            .effort
            .as_deref()
            .map(str::trim)
            .filter(|effort| !effort.is_empty())
            .map(str::to_owned);
        if let (Some(effort), Some(choice)) = (&effort, choice)
            && !choice.efforts.is_empty()
            && !choice.efforts.contains(effort)
        {
            return Err(format!(
                "Model {} does not offer effort {effort}; use one of: {}",
                choice.name,
                choice.efforts.join(", ")
            ));
        }
        let requested = match spawn.permission.as_deref().map(str::trim) {
            None | Some("") | Some("inherit") => RequestedPermission::Inherit,
            Some(mode) => RequestedPermission::Mode(mode.to_owned()),
        };
        let permission = requested.resolve_under(parent, &harness)?;
        let title = spawn
            .title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_owned);
        if title
            .as_ref()
            .is_some_and(|title| title.chars().count() > MAX_TITLE_CHARS)
        {
            return Err(format!(
                "title must be at most {MAX_TITLE_CHARS} characters"
            ));
        }
        Ok(ChildPlan {
            child: Uuid::new_v4(),
            request_id: spawn.request_id.clone(),
            title,
            harness,
            model: spawn.model.clone(),
            effort,
            requested,
            permission,
            prompt: spawn.prompt.clone(),
        })
    }

    fn create_subagent(
        &mut self,
        parent: &Thread,
        plan: ChildPlan,
        worktree_id: Option<WorktreeId>,
        waiters: Vec<ToolReply>,
    ) {
        let fail = |waiters: Vec<ToolReply>, error: String| {
            for waiter in waiters {
                let _ = waiter.send(Err(error.clone()));
            }
        };
        let Some(space) = self.thread_space(parent.id) else {
            fail(waiters, "This Conversation belongs to no Space".into());
            return;
        };
        let child = build_subagent(parent, &plan, worktree_id, platform::now());
        let id = child.id;
        if let Err(error) = self.register_thread_membership(id, parent.project_id, space) {
            fail(waiters, format!("{error:#}"));
            return;
        }
        let saved = self.persist_thread(child);
        self.ensure_conversation(id);
        if let Some(session) = self.conversations.get_mut(&id) {
            session.auto_dispatch = true;
        }
        if let Err(error) = self.join_subagent(id) {
            self.notice(
                NoticeLevel::Warning,
                format!("The Subagent could not join the Space network: {error}"),
            );
        }
        let worktree = worktree_id
            .and_then(|worktree| self.worktree(worktree))
            .filter(|worktree| worktree.created_by == id)
            .map(|worktree| worktree.branch.clone());
        let response = json!({
            "child": id,
            "status": RowStatus::Starting.as_str(),
            "existing": false,
            "harness": plan.harness,
            "model": plan.model,
            "effort": plan.effort,
            "permission": plan.permission,
            "worktree": worktree,
        });
        smol::spawn(async move {
            let result = match saved.recv().await {
                Ok(Ok(())) => Ok(response),
                Ok(Err(error)) => Err(format!("The Subagent could not be saved: {error}")),
                Err(_) => Err("Storage stopped before the Subagent was saved".into()),
            };
            for waiter in waiters {
                let _ = waiter.send(result.clone());
            }
        })
        .detach();
    }

    fn subagent_base(&self, parent: &Thread) -> std::result::Result<String, String> {
        const DETACHED: &str =
            "The parent's checkout has a detached HEAD; check out a branch or use isolation shared";
        let repository = match self.repositories.get(&parent.project_id) {
            Some(Ok(repository)) => repository,
            Some(Err(error)) => return Err(format!("Project root is unavailable: {error}")),
            None => return Err("The project working tree has not been inspected yet".into()),
        };
        match self.thread_worktree(parent) {
            Some(worktree) if !worktree.is_live() => {
                Err("This Conversation's worktree was removed".into())
            }
            Some(worktree) => match self.worktree_heads.get(&worktree.id) {
                Some(Some(branch)) => Ok(branch.clone()),
                Some(None) => Err(DETACHED.into()),
                None => Ok(worktree.branch.clone()),
            },
            None => repository.branch.clone().ok_or_else(|| DETACHED.into()),
        }
    }

    fn queue_worktree_spawn(&mut self, parent: &Thread, plan: ChildPlan, reply: ToolReply) {
        let base = match self.subagent_base(parent) {
            Ok(base) => base,
            Err(error) => {
                let _ = reply.send(Err(error));
                return;
            }
        };
        let queue = self
            .subagents
            .worktree_spawns
            .entry(parent.project_id)
            .or_default();
        queue.push_back(PendingSpawn {
            parent: parent.id,
            plan,
            base,
            waiters: vec![reply],
        });
        if queue.len() == 1 {
            self.start_worktree_spawn(parent.project_id);
        }
    }

    fn start_worktree_spawn(&mut self, project: ProjectId) {
        loop {
            let Some((child, base)) = self
                .subagents
                .worktree_spawns
                .get(&project)
                .and_then(VecDeque::front)
                .map(|pending| (pending.plan.child, pending.base.clone()))
            else {
                self.subagents.worktree_spawns.remove(&project);
                return;
            };
            let prepared = self
                .snapshot
                .projects
                .iter()
                .find(|candidate| candidate.id == project && !candidate.archived)
                .cloned()
                .zip(
                    self.repositories
                        .get(&project)
                        .and_then(|repository| repository.as_ref().ok())
                        .map(|repository| repository.branches.iter().cloned().collect()),
                );
            let Some((owner, branches)) = prepared else {
                if let Some(pending) = self
                    .subagents
                    .worktree_spawns
                    .get_mut(&project)
                    .and_then(VecDeque::pop_front)
                {
                    for waiter in pending.waiters {
                        let _ = waiter.send(Err("Project root is unavailable".into()));
                    }
                }
                continue;
            };
            let plan = self.worktree_plan(&owner, base, branches, child);
            let sender = self.events.clone();
            smol::spawn(async move {
                let result = plan
                    .create_in_turn()
                    .await
                    .map(Box::new)
                    .map_err(|error| format!("{error:#}"));
                let _ = sender
                    .send(AppEvent::SubagentWorktree(project, child, result))
                    .await;
            })
            .detach();
            return;
        }
    }

    pub(super) fn subagent_worktree_created(
        &mut self,
        project: ProjectId,
        child: ThreadId,
        result: std::result::Result<Box<Worktree>, String>,
    ) {
        let Some(pending) = self
            .subagents
            .worktree_spawns
            .get_mut(&project)
            .filter(|queue| queue.front().is_some_and(|front| front.plan.child == child))
            .and_then(VecDeque::pop_front)
        else {
            if let Ok(worktree) = result {
                self.discard_created_worktree(&worktree);
            }
            return;
        };
        match result {
            Err(error) => {
                for waiter in pending.waiters {
                    let _ = waiter.send(Err(format!(
                        "The Subagent's worktree could not be created: {error}"
                    )));
                }
            }
            Ok(worktree) => {
                let PendingSpawn {
                    parent,
                    mut plan,
                    waiters,
                    ..
                } = pending;
                let parent = self
                    .snapshot
                    .threads
                    .iter()
                    .find(|thread| thread.id == parent)
                    .cloned();
                let blocked = match &parent {
                    _ if self.shutting_down => Some("Application is shutting down".to_owned()),
                    _ if self.storage_error.is_some() => {
                        Some("Storage is read-only; the Subagent was not started".to_owned())
                    }
                    None => Some("Parent Conversation no longer exists".to_owned()),
                    Some(parent) => self.subagent_parent_reason(parent).or_else(|| {
                        match plan.requested.resolve_under(parent, &plan.harness) {
                            Ok(permission) => {
                                plan.permission = permission;
                                None
                            }
                            Err(refusal) => Some(refusal),
                        }
                    }),
                };
                match (blocked, parent) {
                    (None, Some(parent)) => {
                        let worktree = *worktree;
                        let id = worktree.id;
                        self.worktree_heads
                            .insert(id, Some(worktree.branch.clone()));
                        self.save_worktree(worktree);
                        self.relist_branches(project);
                        self.create_subagent(&parent, plan, Some(id), waiters);
                    }
                    (blocked, _) => {
                        self.discard_created_worktree(&worktree);
                        let error = blocked
                            .unwrap_or_else(|| "Parent Conversation no longer exists".into());
                        for waiter in waiters {
                            let _ = waiter.send(Err(error.clone()));
                        }
                    }
                }
            }
        }
        self.start_worktree_spawn(project);
    }

    pub(super) fn subagent_turn_started(&mut self, child: ThreadId, turn: Uuid) {
        let Some(mut thread) = self
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == child && thread.subagent.is_some())
            .cloned()
        else {
            return;
        };
        if let Some(link) = &mut thread.subagent {
            link.turn = Some(SubagentTurn {
                id: turn,
                started_at: platform::now(),
                settled_at: None,
                outcome: None,
            });
        }
        self.subagents.turn_started(child, turn);
        self.save_thread(thread);
    }

    pub(super) fn subagent_start_failed(&mut self, child: ThreadId, error: &str) {
        if self.subagents.live_turn(child).is_some() {
            return;
        }
        let Some(mut thread) = self
            .snapshot
            .threads
            .iter()
            .find(|thread| {
                thread.id == child
                    && !thread.queued.is_empty()
                    && thread
                        .subagent
                        .as_ref()
                        .is_some_and(|link| link.turn.is_none())
            })
            .cloned()
        else {
            return;
        };
        let (turn, record) = failed_start();
        if let Some(link) = &mut thread.subagent {
            link.turn = Some(record);
        }
        self.subagents.turn_started(child, turn);
        self.save_thread(thread);
        self.report_subagent_turn(
            child,
            turn,
            SubagentReportOutcome::Failed {
                reason: start_failure_reason(error),
            },
        );
    }

    pub(super) fn subagent_runtime_stopped(&mut self, child: ThreadId) {
        let Some(turn) = self.subagents.live_turn(child) else {
            return;
        };
        let (outcome, report) = runtime_stopped();
        if let Some(mut thread) = self
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == child)
            .cloned()
            && record_settled_turn(&mut thread, turn, outcome)
        {
            self.save_thread(thread);
        }
        self.report_subagent_turn(child, turn, report);
    }

    pub(super) fn report_subagent_turn(
        &mut self,
        child: ThreadId,
        turn: Uuid,
        outcome: SubagentReportOutcome,
    ) {
        if self.subagents.settle(child, turn) != Settlement::Report {
            return;
        }
        let Some(parent) = self
            .snapshot
            .threads
            .iter()
            .find(|thread| thread.id == child)
            .and_then(|thread| thread.subagent.as_ref())
            .map(|link| link.parent)
        else {
            return;
        };
        let text = self
            .conversations
            .get(&child)
            .map(|session| last_assistant_text(&session.messages))
            .unwrap_or_default();
        let (body, truncated) = network_subagents::report_body(&text);
        self.send_subagent_report(
            child,
            parent,
            SubagentReport {
                turn,
                outcome,
                truncated,
            },
            body,
        );
    }
}

pub(super) fn build_subagent(
    parent: &Thread,
    plan: &ChildPlan,
    worktree_id: Option<WorktreeId>,
    now: String,
) -> Thread {
    Thread {
        id: plan.child,
        project_id: parent.project_id,
        kind: ThreadKind::Conversation,
        factory: None,
        title: plan
            .title
            .clone()
            .unwrap_or_else(|| crate::titles::DEFAULT_CONVERSATION_TITLE.into()),
        harness: plan.harness.clone(),
        session_ref: None,
        model: plan.model.clone(),
        effort: plan.effort.clone(),
        permission_mode: plan.permission.clone(),
        worktree_id,
        remote: None,
        execution_started: false,
        pull_request: None,
        issues: Vec::new(),
        subagent: Some(SubagentLink {
            parent: parent.id,
            request_id: plan.request_id.clone(),
            turn: None,
        }),
        draft: String::new(),
        attachments: Vec::new(),
        submission: None,
        queued: vec![QueuedMessage {
            id: Uuid::new_v4(),
            text: plan.prompt.clone(),
            attachments: Vec::new(),
        }],
        archived: false,
        created_at: now.clone(),
        updated_at: now,
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "runtime-qa"))]
mod app_tests;
