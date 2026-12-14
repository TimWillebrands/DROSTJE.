use super::stdio::{Commands, StdioChild, sleep_for};
use super::*;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use drostje_platform::IdleSleepAssertion;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const FRAME: usize = 1_048_576;
const TRANSCRIPT: &str = "conversation.jsonl";
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const COMMANDS_TIMEOUT: Duration = Duration::from_secs(10);
const SESSION_ID_BOUND: usize = 64;
const TOOL_SERVER: &str = "drostje";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Agent {
    OpenCode,
    Antigravity,
}

impl Agent {
    fn of(harness: &str) -> Result<Self> {
        match harness {
            "opencode" => Ok(Self::OpenCode),
            "antigravity" => Ok(Self::Antigravity),
            harness => bail!("Unsupported conversation harness: {harness}"),
        }
    }

    fn harness(self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::Antigravity => "antigravity",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode",
            Self::Antigravity => "Antigravity",
        }
    }

    fn replaces_the_running_prompt(self) -> bool {
        self == Self::Antigravity
    }

    fn provider_of_a_bare_model(self, id: &str) -> &str {
        match self {
            Self::OpenCode => id,
            Self::Antigravity => "antigravity",
        }
    }

    fn reports_spend(self) -> bool {
        self == Self::Antigravity
    }

    fn auto_mode(self) -> Option<&'static str> {
        crate::auto_permission_mode(self.harness())
    }

    fn sign_in_hint(self, code: Option<i64>) -> &'static str {
        match (self, code) {
            (Self::Antigravity, Some(AUTH_REQUIRED)) => {
                ". Sign in with `agy login` in a terminal, then retry"
            }
            _ => "",
        }
    }
}

const AUTH_REQUIRED: i64 = -32000;

fn prompt_frame(session: &str, prompt: Vec<Value>, id: u64) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"session/prompt",
        "params":{"sessionId":session,"prompt":prompt}})
}

pub(super) fn submission_size_for_lengths(text: &str, images: &[(&str, u64)]) -> Result<u64> {
    let prompt = std::iter::once(json!({"type":"text","text":text}))
        .chain(
            images
                .iter()
                .map(|(mime, _)| json!({"type":"image","mimeType":mime,"data":""})),
        )
        .collect();
    let frame = prompt_frame(&"x".repeat(SESSION_ID_BOUND), prompt, u64::MAX);
    let mut size = serde_json::to_vec(&frame)?.len() as u64 + 1;
    for (_, length) in images {
        size = size
            .checked_add(
                length
                    .div_ceil(3)
                    .checked_mul(4)
                    .context("Image size overflow")?,
            )
            .context("Request size overflow")?;
    }
    Ok(size)
}

pub(super) fn submission_size(text: &str, images: &[ImageAttachment]) -> Result<u64> {
    let lengths = images
        .iter()
        .map(|image| Ok((image.mime.as_str(), fs::metadata(&image.path)?.len())))
        .collect::<Result<Vec<_>>>()?;
    submission_size_for_lengths(text, &lengths)
}

fn saved_session(label: &str, reference: &str, cwd: &Path) -> Result<String> {
    let saved: Value = serde_json::from_str(reference).with_context(|| {
        format!("Invalid saved {label} session reference; create a new conversation explicitly")
    })?;
    ensure!(
        saved["cwd"].as_str() == cwd.to_str(),
        "Saved {label} session belongs to a different project"
    );
    saved["session"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .with_context(|| format!("Saved {label} session ID is missing"))
}

fn session_reference(session: &str, cwd: &Path) -> Result<String> {
    Ok(serde_json::to_string(
        &json!({"session":session,"cwd":cwd}),
    )?)
}

fn prepare(config: &mut ConversationConfig) -> Result<(Agent, StdioChild, Option<String>)> {
    let agent = Agent::of(&config.harness)?;
    let label = agent.label();
    config.cwd = fs::canonicalize(&config.cwd).context("Project root is unavailable")?;
    ensure!(config.cwd.is_dir(), "Project root is not a directory");
    fs::create_dir_all(&config.session_dir)?;
    config.session_dir = fs::canonicalize(&config.session_dir)?;
    if let Some(mode) = &config.permission_mode {
        ensure!(
            permission_modes(agent.harness())
                .iter()
                .any(|(value, _)| value == mode),
            "Unsupported {label} mode: {mode}"
        );
    }
    let mut command = Command::new(&config.executable);
    for key in &config.credential_env {
        command.env_remove(key);
    }
    command.arg("acp").current_dir(&config.cwd);
    let warning = match agent {
        Agent::OpenCode => drostje_browser_tools::configure_harness(
            &mut command,
            agent.harness(),
            &config.session_dir,
            config.browser_tools.as_ref(),
        ),
        Agent::Antigravity => None,
    };
    let child = StdioChild::spawn(command, label, FRAME)?;
    Ok((agent, child, warning))
}

pub(super) async fn open(mut config: ConversationConfig) -> Result<ConversationHandle> {
    let (commands, input) = async_channel::bounded(64);
    let (output, events) = async_channel::bounded(128);
    smol::unblock(move || -> Result<()> {
        let (agent, child, warning) = prepare(&mut config)?;
        let mut actor = Actor::new(agent, config, child, input, output)?;
        if let Some(text) = warning {
            actor.notice("warning", text);
        }
        std::thread::Builder::new()
            .name(format!("drostje-{}", agent.harness()))
            .spawn(move || {
                let mut actor = actor;
                if let Err(error) = actor.run() {
                    actor.disconnect(format!("{error:#}"));
                }
                actor.child.close();
                for event in actor.events.drain(..) {
                    if actor.output.send_blocking(event).is_err() {
                        break;
                    }
                }
            })
            .with_context(|| format!("Start {} actor", agent.label()))?;
        Ok(())
    })
    .await?;
    Ok(ConversationHandle { commands, events })
}

#[derive(Debug)]
enum Pending {
    Initialize,
    NewSession,
    LoadSession,
    Setup,
    SelectModel(ModelKey),
    AutoMode,
    Prompt(Uuid),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Initializing,
    Opening,
    Setup,
    Ready,
}

struct UserTurn {
    id: Uuid,
    rpc: u64,
    accepted: bool,
}

struct PeerAttempt {
    attempt: Uuid,
    rpc: u64,
    messages: Vec<PeerMessage>,
    turn: bool,
    started: bool,
    accepted: bool,
}

struct Permission {
    rpc: Value,
    options: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, Default)]
struct ToolState {
    native: String,
    kind: String,
    name: String,
    intent: Option<String>,
    input: Value,
    status: String,
    result: Vec<ContentBlock>,
    exit_code: Option<i64>,
    raw: Value,
}

impl ToolState {
    fn complete(&self) -> bool {
        matches!(self.status.as_str(), "completed" | "failed")
    }
    fn error(&self) -> bool {
        self.status == "failed" || self.exit_code.is_some_and(|code| code != 0)
    }
}

#[derive(Default)]
struct Records {
    users: HashMap<String, Vec<ImageAttachment>>,
    peers: HashMap<String, (Uuid, Vec<PeerMessage>)>,
}

impl Records {
    fn observe(&mut self, record: &Value) {
        let Some(text) = record["text"].as_str() else {
            return;
        };
        match record["type"].as_str() {
            Some("drostje_user") => {
                let images = serde_json::from_value(record["images"].clone()).unwrap_or_default();
                self.users.entry(text.to_owned()).or_insert(images);
            }
            Some("drostje_peer") => {
                if let (Ok(id), Ok(messages)) = (
                    serde_json::from_value::<Uuid>(record["id"].clone()),
                    serde_json::from_value::<Vec<PeerMessage>>(record["messages"].clone()),
                ) {
                    self.peers.insert(text.to_owned(), (id, messages));
                }
            }
            _ => {}
        }
    }

    fn present(&self, message: &Message) -> Message {
        if message.role != "user" {
            return message.clone();
        }
        let text = message_text(message);
        if let Some((_, messages)) = self.peers.get(&text) {
            return Message {
                role: "peer".into(),
                content: messages
                    .iter()
                    .cloned()
                    .map(ContentBlock::PeerMessage)
                    .collect(),
                ..message.clone()
            };
        }
        if let Some(images) = self.users.get(&text).filter(|images| !images.is_empty())
            && !message
                .content
                .iter()
                .any(|block| matches!(block, ContentBlock::Image(_)))
        {
            let mut message = message.clone();
            message
                .content
                .extend(images.iter().cloned().map(ContentBlock::Image));
            return message;
        }
        message.clone()
    }
}

fn message_text(message: &Message) -> String {
    message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn read_transcript(path: &Path) -> Result<Vec<Value>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    BufReader::new(file)
        .lines()
        .map(|line| serde_json::from_str(&line?).context("Malformed saved conversation transcript"))
        .collect()
}

struct Actor {
    agent: Agent,
    label: &'static str,
    session_tools: Option<drostje_browser_tools::SessionTools>,
    spend: crate::spend::RunningTotal,
    settled_spend: Option<TokenSpend>,
    prompt_spend: Option<TokenSpend>,
    config: ConversationConfig,
    child: StdioChild,
    commands: Commands,
    output: async_channel::Sender<ConversationEvent>,
    events: VecDeque<ConversationEvent>,
    state: ConversationState,
    phase: Phase,
    startup_deadline: Instant,
    closing: bool,
    next_id: u64,
    pending: HashMap<u64, Pending>,
    session: Option<String>,
    session_ref: String,
    image_input: bool,
    config_options: Value,
    setup: VecDeque<&'static str>,
    replaying: bool,
    transcript: File,
    records: Records,
    messages: Vec<Message>,
    message_ix: HashMap<String, usize>,
    dirty: Vec<String>,
    tools: HashMap<String, ToolState>,
    dirty_tools: Vec<String>,
    images: ImageCache,
    user: Option<UserTurn>,
    peer: Option<PeerAttempt>,
    interrupting: bool,
    permissions: HashMap<String, Permission>,
    idle_sleep_assertion: Option<IdleSleepAssertion>,
    commands_listed: bool,
    commands_deadline: Option<Instant>,
}

impl Actor {
    fn new(
        agent: Agent,
        config: ConversationConfig,
        child: StdioChild,
        commands: async_channel::Receiver<ConversationCommand>,
        output: async_channel::Sender<ConversationEvent>,
    ) -> Result<Self> {
        let path = config.session_dir.join(TRANSCRIPT);
        let mut records = Records::default();
        for record in read_transcript(&path)? {
            records.observe(&record);
        }
        let transcript = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("Open {} transcript", agent.label()))?;
        let session_tools = match agent {
            Agent::OpenCode => None,
            Agent::Antigravity => {
                drostje_browser_tools::session_tools(agent.harness(), config.browser_tools.as_ref())
            }
        };
        Ok(Self {
            agent,
            label: agent.label(),
            session_tools,
            spend: crate::spend::RunningTotal::new(false),
            settled_spend: None,
            prompt_spend: None,
            config,
            child,
            commands: Commands::new(commands)?,
            output,
            events: VecDeque::from([ConversationEvent::StateChanged(ConversationState::Starting)]),
            state: ConversationState::Starting,
            phase: Phase::Initializing,
            startup_deadline: Instant::now() + STARTUP_TIMEOUT,
            closing: false,
            next_id: 1,
            pending: HashMap::new(),
            session: None,
            session_ref: String::new(),
            image_input: false,
            config_options: Value::Array(Vec::new()),
            setup: VecDeque::new(),
            replaying: false,
            transcript,
            records,
            messages: Vec::new(),
            message_ix: HashMap::new(),
            dirty: Vec::new(),
            tools: HashMap::new(),
            dirty_tools: Vec::new(),
            images: ImageCache::default(),
            user: None,
            peer: None,
            interrupting: false,
            permissions: HashMap::new(),
            idle_sleep_assertion: None,
            commands_listed: false,
            commands_deadline: None,
        })
    }

    fn emit(&mut self, event: ConversationEvent) {
        if !matches!(
            event,
            ConversationEvent::MessageUpdated(_) | ConversationEvent::ToolUpdated(_)
        ) && !(self.dirty.is_empty() && self.dirty_tools.is_empty())
        {
            self.flush_dirty();
        }
        self.events.push_back(event);
    }

    fn notice(&mut self, level: &str, text: impl Into<String>) {
        self.emit(ConversationEvent::Notice {
            level: level.into(),
            text: text.into(),
        });
    }

    fn state(&mut self, state: ConversationState) {
        if self.state != state {
            self.state = state.clone();
            self.emit(ConversationEvent::StateChanged(state));
        }
    }

    fn request(&mut self, method: &str, params: Value, purpose: Pending) -> Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        self.child
            .queue(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        self.pending.insert(id, purpose);
        Ok(id)
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.child
            .queue(&json!({"jsonrpc":"2.0","method":method,"params":params}))
    }

    fn respond(&mut self, id: Value, result: Value) -> Result<()> {
        self.child
            .queue(&json!({"jsonrpc":"2.0","id":id,"result":result}))
    }

    fn record(&mut self, value: &Value) -> Result<()> {
        serde_json::to_writer(&mut self.transcript, value)?;
        self.transcript.write_all(b"\n")?;
        self.transcript.flush()?;
        self.records.observe(value);
        Ok(())
    }

    fn session_id(&self) -> Result<String> {
        self.session
            .clone()
            .with_context(|| format!("{} session is not open", self.label))
    }

    fn run(&mut self) -> Result<()> {
        self.request(
            "initialize",
            json!({
                "protocolVersion":1,
                "clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false},
                "clientInfo":{"name":"drostje","title":"DROSTJE.","version":env!("CARGO_PKG_VERSION")},
            }),
            Pending::Initialize,
        )?;
        loop {
            while let Some(event) = self.events.pop_front() {
                match self.output.try_send(event) {
                    Ok(()) => {}
                    Err(async_channel::TrySendError::Full(event)) => {
                        self.events.push_front(event);
                        break;
                    }
                    Err(async_channel::TrySendError::Closed(_)) => {
                        self.closing = true;
                        self.events.clear();
                        break;
                    }
                }
            }
            ensure!(
                self.events.len() < 512,
                "Conversation display stopped consuming {} events",
                self.label
            );
            for _ in 0..16 {
                match self.commands.recv() {
                    Ok(command) => self.command(command)?,
                    Err(async_channel::TryRecvError::Empty) => break,
                    Err(async_channel::TryRecvError::Closed) => {
                        self.closing = true;
                        break;
                    }
                }
            }
            if self.closing {
                self.stop_peer(PeerDeliveryOutcome::Unknown(format!(
                    "{} closed before confirming the peer context",
                    self.label
                )));
                self.settle_all(TurnOutcome::Unknown);
                self.state(ConversationState::Disconnected);
                return Ok(());
            }
            self.child.flush()?;
            ensure!(
                self.phase == Phase::Ready || Instant::now() < self.startup_deadline,
                "{} did not open a session within 60 seconds",
                self.label
            );
            if !self.commands_listed
                && self
                    .commands_deadline
                    .is_some_and(|deadline| Instant::now() >= deadline)
            {
                self.commands_deadline = None;
                self.emit(ConversationEvent::CommandsUnavailable(format!(
                    "{} did not list its commands",
                    self.label
                )));
            }
            for _ in 0..64 {
                if self.closing || self.events.len() >= 256 {
                    break;
                }
                let Some(frame) = self.child.read_frame()? else {
                    break;
                };
                self.frame(frame)?;
            }
            self.flush_dirty();
            if self.closing {
                continue;
            }
            if let Some(status) = self.child.exited()? {
                bail!("{} process exited: {status}", self.label);
            }
            if let Some(text) = self.child.read_stderr()? {
                self.notice("diagnostic", text);
            }
            let timeout = sleep_for(&self.events, &self.output, false);
            self.child.wait(&mut self.commands, timeout)?;
        }
    }

    fn command(&mut self, command: ConversationCommand) -> Result<()> {
        if self.closing {
            if let ConversationCommand::DeliverPeer(delivery) = command {
                self.emit(ConversationEvent::PeerDelivery {
                    attempt: delivery.attempt,
                    outcome: PeerDeliveryOutcome::Rejected(format!(
                        "{} runtime is closing",
                        self.label
                    )),
                });
            }
            return Ok(());
        }
        match command {
            ConversationCommand::Close => self.closing = true,
            ConversationCommand::DeliverPeer(delivery) => {
                let attempt = delivery.attempt;
                if let Err(error) = self.deliver_peer(delivery) {
                    self.emit(ConversationEvent::PeerDelivery {
                        attempt,
                        outcome: PeerDeliveryOutcome::Rejected(format!("{error:#}")),
                    });
                }
            }
            ConversationCommand::LoadHistory { cursor } => {
                if cursor.is_none() && self.phase == Phase::Ready {
                    self.emit_history();
                }
            }
            ConversationCommand::SelectModel(model) => {
                let result = (|| -> Result<()> {
                    ensure!(
                        self.phase == Phase::Ready,
                        "{} has not opened its session yet",
                        self.label
                    );
                    ensure!(
                        self.user.is_none() && self.peer.is_none(),
                        "Model selection requires an idle {} conversation",
                        self.label
                    );
                    let session = self.session_id()?;
                    self.request(
                        "session/set_config_option",
                        json!({"sessionId":session,"configId":"model","value":model.id}),
                        Pending::SelectModel(model),
                    )?;
                    Ok(())
                })();
                if let Err(error) = result {
                    self.emit(ConversationEvent::Failed {
                        request_id: None,
                        message: format!("{error:#}"),
                    });
                }
            }
            ConversationCommand::Interrupt => {
                let running = self.user.is_some() || self.peer.is_some();
                if running && !self.interrupting {
                    let session = self.session_id()?;
                    self.notify("session/cancel", json!({"sessionId":session}))?;
                    self.interrupting = true;
                    for (request_id, permission) in std::mem::take(&mut self.permissions) {
                        self.respond(permission.rpc, json!({"outcome":{"outcome":"cancelled"}}))?;
                        self.emit(ConversationEvent::UserRequestDismissed { request_id });
                    }
                    self.state(ConversationState::Interrupting);
                }
            }
            ConversationCommand::Respond { request_id, answer } => {
                let Some(permission) = self.permissions.get(&request_id) else {
                    return Ok(());
                };
                let auto = matches!(answer, UserAnswer::PermissionAuto)
                    && self.agent.auto_mode().is_some();
                let chosen = if auto {
                    UserAnswer::Confirmed(true)
                } else {
                    answer
                };
                let Some(outcome) = permission_outcome(&permission.options, &chosen) else {
                    self.notice(
                        "error",
                        format!("{} request does not accept that answer", self.label),
                    );
                    return Ok(());
                };
                if let Some(permission) = self.permissions.remove(&request_id) {
                    self.respond(permission.rpc, json!({ "outcome": outcome }))?;
                }
                if auto {
                    self.switch_to_auto(&request_id)?;
                }
                self.emit(ConversationEvent::UserRequestDismissed { request_id });
                if self.permissions.is_empty() && !self.interrupting {
                    let running =
                        self.user.is_some() || self.peer.as_ref().is_some_and(|peer| peer.started);
                    self.state(if running {
                        ConversationState::Running
                    } else {
                        ConversationState::Ready
                    });
                }
            }
            ConversationCommand::Submit {
                request_id,
                text,
                images,
            } => {
                if let Err(error) = self.submit(request_id, text, images) {
                    self.emit(ConversationEvent::Failed {
                        request_id: Some(request_id),
                        message: format!("{error:#}"),
                    });
                }
            }
        }
        Ok(())
    }

    fn submit(
        &mut self,
        request_id: Uuid,
        text: String,
        images: Vec<ImageAttachment>,
    ) -> Result<()> {
        ensure!(
            self.phase == Phase::Ready,
            "{} has not opened its session yet",
            self.label
        );
        ensure!(
            self.user.is_none() && self.peer.is_none(),
            "A conversation already has an active turn"
        );
        ensure!(
            !text.trim().is_empty() || !images.is_empty(),
            "A prompt needs text or images"
        );
        ensure!(
            images.is_empty() || self.image_input,
            "{} does not accept image prompts",
            self.label
        );
        ensure!(
            submission_size(&text, &images)? <= FRAME as u64,
            "Prompt exceeds 1 MiB; explicitly optimize images or reduce the draft"
        );
        let mut prompt = vec![json!({"type":"text","text":text})];
        for image in &images {
            let bytes = crate::attachments::read_original(&image.path)?;
            let (_, mime, _) = crate::attachments::decode(&bytes)?;
            ensure!(
                mime == image.mime,
                "Attachment bytes do not match its MIME type"
            );
            prompt.push(json!({"type":"image","mimeType":mime,"data":STANDARD.encode(bytes)}));
        }
        let session = self.session_id()?;
        let id = self.next_id;
        self.child.queue(&prompt_frame(&session, prompt, id))?;
        self.next_id += 1;
        self.pending.insert(id, Pending::Prompt(request_id));
        self.record(&json!({"type":"drostje_user","id":request_id,"text":text,"images":images}))?;
        match IdleSleepAssertion::acquire("DROSTJE. conversation turn") {
            Ok(assertion) => self.idle_sleep_assertion = Some(assertion),
            Err(error) => self.notice(
                "warning",
                format!(
                    "Could not prevent idle sleep during this conversation turn: {error:#}. Keep your Mac awake manually until the turn finishes."
                ),
            ),
        }
        let mut content = Vec::new();
        if !text.is_empty() {
            content.push(ContentBlock::Text(text));
        }
        content.extend(images.into_iter().map(ContentBlock::Image));
        self.upsert(Message {
            id: request_id.to_string(),
            role: "user".into(),
            content,
            raw: None,
            tool_call_id: None,
            error: false,
            exit_code: None,
        });
        self.user = Some(UserTurn {
            id: request_id,
            rpc: id,
            accepted: false,
        });
        self.state(ConversationState::Running);
        Ok(())
    }

    fn deliver_peer(&mut self, delivery: PeerDelivery) -> Result<()> {
        ensure!(
            self.phase == Phase::Ready,
            "{} has not opened its session yet",
            self.label
        );
        ensure!(
            self.permissions.is_empty() && !self.interrupting,
            "{} peer delivery is blocked by a pending request or interrupt",
            self.label
        );
        ensure!(
            self.peer.is_none(),
            "Another peer delivery is still unconfirmed"
        );
        ensure!(
            !delivery.cancelled.is_closed() && delivery.cancelled.is_empty(),
            "Peer delivery cancelled before dispatch"
        );
        ensure!(
            !delivery.messages.is_empty() && delivery.messages.len() <= 128,
            "Invalid peer delivery message count"
        );
        ensure!(
            self.child.is_running(),
            "{} runtime has stopped",
            self.label
        );
        let text = super::peer_context(&delivery.messages)?;
        let session = self.session_id()?;
        let id = self.next_id;
        self.child.queue(&prompt_frame(
            &session,
            vec![json!({"type":"text","text":text})],
            id,
        ))?;
        self.next_id += 1;
        self.pending.insert(id, Pending::Prompt(delivery.attempt));
        self.record(&json!({"type":"drostje_peer","id":delivery.attempt,
            "messages":delivery.messages,"text":text}))?;
        self.peer = Some(PeerAttempt {
            attempt: delivery.attempt,
            rpc: id,
            messages: delivery.messages,
            turn: self.user.is_none(),
            started: false,
            accepted: false,
        });
        Ok(())
    }

    fn start_peer(&mut self) {
        let Some(peer) = self.peer.as_mut().filter(|peer| peer.turn && !peer.started) else {
            return;
        };
        peer.started = true;
        let attempt = peer.attempt;
        if self.idle_sleep_assertion.is_none() {
            match IdleSleepAssertion::acquire("DROSTJE. peer conversation turn") {
                Ok(assertion) => self.idle_sleep_assertion = Some(assertion),
                Err(error) => self.notice(
                    "warning",
                    format!("Could not prevent idle sleep during peer turn: {error:#}"),
                ),
            }
        }
        self.emit(ConversationEvent::PeerTurnStarted {
            request_id: attempt,
        });
        self.state(ConversationState::Running);
        self.accept_peer();
    }

    fn accept_peer(&mut self) {
        let Some(peer) = self.peer.as_mut().filter(|peer| !peer.accepted) else {
            return;
        };
        peer.accepted = true;
        let attempt = peer.attempt;
        let messages = peer.messages.clone();
        self.emit(ConversationEvent::PeerDelivery {
            attempt,
            outcome: PeerDeliveryOutcome::Accepted,
        });
        self.upsert(Message {
            id: attempt.to_string(),
            role: "peer".into(),
            content: messages
                .into_iter()
                .map(ContentBlock::PeerMessage)
                .collect(),
            raw: None,
            tool_call_id: None,
            error: false,
            exit_code: None,
        });
    }

    fn stop_peer(&mut self, outcome: PeerDeliveryOutcome) {
        let Some(peer) = self.peer.take() else {
            return;
        };
        if !peer.accepted {
            self.emit(ConversationEvent::PeerDelivery {
                attempt: peer.attempt,
                outcome,
            });
        }
        if peer.started {
            self.emit(ConversationEvent::TurnSettled {
                request_id: peer.attempt,
                outcome: TurnOutcome::Unknown,
            });
        }
    }

    fn settle_all(&mut self, outcome: TurnOutcome) {
        if let Some(user) = self.user.take() {
            self.emit(ConversationEvent::TurnSettled {
                request_id: user.id,
                outcome,
            });
        }
        self.idle_sleep_assertion = None;
        self.interrupting = false;
        self.permissions.clear();
    }

    fn observe_activity(&mut self) {
        if self.replaying {
            return;
        }
        if let Some(user) = self.user.as_mut().filter(|user| !user.accepted) {
            user.accepted = true;
            let request_id = user.id;
            self.emit(ConversationEvent::SubmissionAccepted { request_id });
        }
        if self.user.is_none() {
            self.start_peer();
        }
    }

    fn disconnect(&mut self, message: String) {
        self.stop_peer(PeerDeliveryOutcome::Unknown(format!(
            "{} disconnected before confirming the peer context",
            self.label
        )));
        self.settle_all(TurnOutcome::Unknown);
        self.state(ConversationState::Failed);
        self.emit(ConversationEvent::Failed {
            request_id: None,
            message,
        });
    }

    fn upsert(&mut self, message: Message) {
        let id = message.id.clone();
        match self.message_ix.get(&id) {
            Some(&ix) => self.messages[ix] = message,
            None => {
                self.message_ix.insert(id.clone(), self.messages.len());
                self.messages.push(message);
            }
        }
        self.mark(id);
    }

    fn mark(&mut self, id: String) {
        if !self.replaying && !self.dirty.contains(&id) {
            self.dirty.push(id);
        }
    }

    fn flush_dirty(&mut self) {
        for id in std::mem::take(&mut self.dirty) {
            if let Some(&ix) = self.message_ix.get(&id) {
                let message = self.records.present(&self.messages[ix]);
                self.emit(ConversationEvent::MessageUpdated(message));
            }
        }
        for id in std::mem::take(&mut self.dirty_tools) {
            if let Some(tool) = self.tools.get(&id) {
                let activity = ToolActivity {
                    id: id.clone(),
                    name: tool.name.clone(),
                    intent: tool.intent.clone(),
                    input: tool.input.clone(),
                    result: tool.result.clone(),
                    error: tool.error(),
                    exit_code: tool.exit_code,
                    complete: tool.complete(),
                    raw: Some(tool.raw.clone()),
                };
                self.emit(ConversationEvent::ToolUpdated(activity));
            }
        }
    }

    fn emit_history(&mut self) {
        self.emit(ConversationEvent::HistoryReset);
        let messages = self
            .messages
            .iter()
            .map(|message| self.records.present(message))
            .collect();
        self.emit(ConversationEvent::History {
            messages,
            next_cursor: None,
        });
    }

    fn models(&self) -> Vec<ModelChoice> {
        parse_models(self.agent, &self.config_options, self.image_input)
    }

    fn report_ready(&mut self) -> Result<()> {
        self.phase = Phase::Ready;
        let models = self.models();
        self.emit(ConversationEvent::Ready {
            peer_delivery: true,
            session_ref: self.session_ref.clone(),
            models,
        });
        self.emit(ConversationEvent::PeerDeliveryAvailable {
            available: true,
            reason: None,
        });
        self.emit_history();
        self.state(ConversationState::Ready);
        if !self.commands_listed {
            self.commands_deadline = Some(Instant::now() + COMMANDS_TIMEOUT);
        }
        Ok(())
    }

    fn session_params(&self) -> Value {
        let mut params = json!({"cwd": self.config.cwd, "mcpServers": []});
        if let Some(tools) = &self.session_tools {
            params["mcpServers"] =
                json!([{"type":"http","name":TOOL_SERVER,"url":tools.url,"headers":[]}]);
            params["_meta"] = json!({"antigravity":{
                "systemPrompt":{"append":tools.instructions},
                "eagerMcpServers":[TOOL_SERVER],
            }});
        }
        params
    }

    fn session_opened(&mut self, result: &Value, fresh: bool) -> Result<()> {
        if let Some(id) = result["sessionId"].as_str() {
            self.session = Some(id.to_owned());
        }
        if self.agent.reports_spend() {
            self.spend = crate::spend::RunningTotal::new(fresh);
            self.settled_spend = None;
            self.prompt_spend = None;
            if let Some(spend) = self.spend.current() {
                self.emit(ConversationEvent::UsageUpdated(spend));
            }
        }
        let session = self.session_id()?;
        self.session_ref = session_reference(&session, &self.config.cwd)?;
        self.config_options = result["configOptions"].clone();
        self.replaying = false;
        self.phase = Phase::Setup;
        self.setup = VecDeque::from(["model", "effort", "mode"]);
        self.advance_setup()
    }

    fn advance_setup(&mut self) -> Result<()> {
        while let Some(config_id) = self.setup.pop_front() {
            let wanted = match config_id {
                "model" => self.config.model.as_ref().map(|model| model.id.clone()),
                "effort" => self.config.effort.clone(),
                _ => self.config.permission_mode.clone(),
            };
            let Some(wanted) = wanted else {
                continue;
            };
            let option = config_option(&self.config_options, config_id).cloned();
            let Some(option) = option else {
                self.notice(
                    "warning",
                    format!(
                        "{} does not offer a {config_id} setting here; using its default instead of {wanted}",
                        self.label
                    ),
                );
                continue;
            };
            if option["currentValue"].as_str() == Some(wanted.as_str()) {
                continue;
            }
            if !option_values(&option).any(|value| value == wanted) {
                self.notice(
                    "warning",
                    format!(
                        "{} does not offer {config_id} {wanted}; using {}",
                        self.label,
                        option["currentValue"].as_str().unwrap_or("its default")
                    ),
                );
                continue;
            }
            let session = self.session_id()?;
            let option_id = option["id"].as_str().unwrap_or(config_id);
            self.request(
                "session/set_config_option",
                json!({"sessionId":session,"configId":option_id,"value":wanted}),
                Pending::Setup,
            )?;
            return Ok(());
        }
        self.report_ready()
    }

    fn frame(&mut self, frame: Value) -> Result<()> {
        match (frame.get("method").and_then(Value::as_str), frame.get("id")) {
            (Some(method), Some(id)) => {
                let (method, id) = (method.to_owned(), id.clone());
                self.server_request(&method, id, frame)
            }
            (Some(method), None) => {
                let method = method.to_owned();
                self.notification(&method, frame)
            }
            (None, Some(id)) => {
                let Some(id) = id.as_u64() else {
                    self.emit(ConversationEvent::Diagnostic {
                        label: format!("Uncorrelated {} response", self.label),
                        raw: frame,
                    });
                    return Ok(());
                };
                self.response(id, frame)
            }
            (None, None) => {
                self.emit(ConversationEvent::Diagnostic {
                    label: format!("{} frame", self.label),
                    raw: frame,
                });
                Ok(())
            }
        }
    }

    fn response(&mut self, id: u64, frame: Value) -> Result<()> {
        let Some(purpose) = self.pending.remove(&id) else {
            self.emit(ConversationEvent::Diagnostic {
                label: format!("Uncorrelated {} response", self.label),
                raw: frame,
            });
            return Ok(());
        };
        let label = self.label;
        let error = frame.get("error").map(|error| {
            format!(
                "{}{}",
                error["message"].as_str().unwrap_or("request rejected"),
                self.agent.sign_in_hint(error["code"].as_i64())
            )
        });
        let result = &frame["result"];
        match purpose {
            Pending::Initialize => {
                if let Some(error) = error {
                    bail!("{label} initialize failed: {error}");
                }
                self.image_input =
                    result["agentCapabilities"]["promptCapabilities"]["image"] == true;
                self.phase = Phase::Opening;
                let saved = self
                    .config
                    .session_ref
                    .clone()
                    .map(|reference| saved_session(label, &reference, &self.config.cwd))
                    .transpose()?;
                match saved {
                    Some(session) => {
                        ensure!(
                            result["agentCapabilities"]["loadSession"] == true,
                            "This {label} cannot reopen saved sessions"
                        );
                        self.session = Some(session.clone());
                        self.replaying = true;
                        let mut params = self.session_params();
                        params["sessionId"] = json!(session);
                        self.request("session/load", params, Pending::LoadSession)?;
                    }
                    None => {
                        let params = self.session_params();
                        self.request("session/new", params, Pending::NewSession)?;
                    }
                }
            }
            Pending::LoadSession => match error {
                None => self.session_opened(result, false)?,
                Some(error) if self.config.allow_empty_session => {
                    self.replaying = false;
                    self.messages.clear();
                    self.message_ix.clear();
                    self.tools.clear();
                    self.session = None;
                    self.notice(
                        "warning",
                        format!("{label} could not reopen the saved session ({error}); started a new session for this unsent Draft"),
                    );
                    let params = self.session_params();
                    self.request("session/new", params, Pending::NewSession)?;
                }
                Some(error) => bail!(
                    "{label} could not reopen the saved session: {error}. Start a new conversation explicitly."
                ),
            },
            Pending::NewSession => {
                if let Some(error) = error {
                    bail!("{label} could not start a session: {error}");
                }
                ensure!(
                    result["sessionId"]
                        .as_str()
                        .is_some_and(|id| !id.is_empty()),
                    "{label} session/new omitted its session ID"
                );
                self.session_opened(result, true)?;
            }
            Pending::Setup => {
                match error {
                    Some(error) => self.notice(
                        "warning",
                        format!("{label} did not apply a saved setting: {error}"),
                    ),
                    None => self.update_options(result["configOptions"].clone()),
                }
                self.advance_setup()?;
            }
            Pending::SelectModel(model) => match error {
                Some(error) => self.emit(ConversationEvent::Failed {
                    request_id: None,
                    message: format!("{label} did not switch to {}: {error}", model.id),
                }),
                None => {
                    self.update_options(result["configOptions"].clone());
                    self.emit(ConversationEvent::ModelSelected(model));
                    let models = self.models();
                    self.emit(ConversationEvent::Ready {
                        peer_delivery: true,
                        session_ref: self.session_ref.clone(),
                        models,
                    });
                }
            },
            Pending::AutoMode => match error {
                Some(error) => self.notice(
                    "warning",
                    format!("{label} did not switch to its auto mode: {error}"),
                ),
                None => self.update_options(result["configOptions"].clone()),
            },
            Pending::Prompt(owner) => self.prompt_settled(id, owner, error, result)?,
        }
        Ok(())
    }

    fn report_spend(&mut self) {
        let total = match (self.settled_spend, self.prompt_spend) {
            (Some(settled), Some(prompt)) => settled.plus(prompt),
            (Some(spend), None) | (None, Some(spend)) => spend,
            (None, None) => return,
        };
        if let Some(spend) = self.spend.observe(total) {
            self.emit(ConversationEvent::UsageUpdated(spend));
        }
    }

    fn settle_prompt_spend(&mut self, usage: &Value) {
        if !self.agent.reports_spend() {
            return;
        }
        let Some(spend) = parse_spend(usage).or(self.prompt_spend) else {
            return;
        };
        self.prompt_spend = None;
        self.settled_spend = Some(match self.settled_spend {
            Some(settled) => settled.plus(spend),
            None => spend,
        });
        self.report_spend();
    }

    fn switch_to_auto(&mut self, answered: &str) -> Result<()> {
        let Some(auto) = self.agent.auto_mode() else {
            return Ok(());
        };
        let others: Vec<String> = self
            .permissions
            .keys()
            .filter(|id| id.as_str() != answered)
            .cloned()
            .collect();
        for request_id in others {
            let Some(outcome) = self
                .permissions
                .get(&request_id)
                .and_then(|other| permission_outcome(&other.options, &UserAnswer::Confirmed(true)))
            else {
                continue;
            };
            if let Some(other) = self.permissions.remove(&request_id) {
                self.respond(other.rpc, json!({ "outcome": outcome }))?;
                self.emit(ConversationEvent::UserRequestDismissed { request_id });
            }
        }
        let Some(option) = config_option(&self.config_options, "mode").cloned() else {
            self.notice(
                "warning",
                format!("{} does not offer a mode setting here", self.label),
            );
            return Ok(());
        };
        if option["currentValue"].as_str() == Some(auto) {
            return Ok(());
        }
        let session = self.session_id()?;
        let option_id = option["id"].as_str().unwrap_or("mode");
        self.request(
            "session/set_config_option",
            json!({"sessionId":session,"configId":option_id,"value":auto}),
            Pending::AutoMode,
        )?;
        Ok(())
    }

    fn update_options(&mut self, options: Value) {
        if options.is_array() {
            self.config_options = options;
        }
    }

    fn prompt_settled(
        &mut self,
        rpc: u64,
        owner: Uuid,
        error: Option<String>,
        result: &Value,
    ) -> Result<()> {
        let label = self.label;
        let stop = result["stopReason"].as_str().unwrap_or("");
        if let Some(text) = stop_notice(stop) {
            self.notice("warning", format!("{label} {text}"));
        }
        self.settle_prompt_spend(&result["usage"]);
        if error.is_none()
            && stop != "cancelled"
            && self.agent.replaces_the_running_prompt()
            && let Some(user) = self
                .user
                .as_mut()
                .filter(|user| user.rpc == rpc && user.id == owner)
            && let Some(peer) = self.peer.take_if(|peer| !peer.turn)
        {
            user.rpc = peer.rpc;
            let user_id = user.id;
            if !user.accepted {
                user.accepted = true;
                self.emit(ConversationEvent::SubmissionAccepted {
                    request_id: user_id,
                });
            }
            self.pending.insert(peer.rpc, Pending::Prompt(user_id));
            self.peer = Some(peer);
            self.accept_peer();
            self.peer = None;
            return Ok(());
        }
        if let Some(user) = self
            .user
            .take_if(|user| user.rpc == rpc && user.id == owner)
        {
            match &error {
                Some(error) if !user.accepted => {
                    self.emit(ConversationEvent::Failed {
                        request_id: Some(user.id),
                        message: format!("{label} rejected the prompt: {error}"),
                    });
                }
                _ => {
                    if !user.accepted {
                        self.emit(ConversationEvent::SubmissionAccepted {
                            request_id: user.id,
                        });
                    }
                    if let Some(error) = &error {
                        self.notice("error", format!("{label} turn failed: {error}"));
                    }
                    let outcome = match &error {
                        Some(_) => TurnOutcome::Failed,
                        None => turn_outcome(stop, self.interrupting),
                    };
                    self.emit(ConversationEvent::TurnSettled {
                        request_id: user.id,
                        outcome,
                    });
                }
            }
            self.permissions.clear();
            if let Some(peer) = self.peer.as_mut().filter(|peer| !peer.turn) {
                peer.turn = true;
                self.start_peer();
            }
        } else if self
            .peer
            .as_ref()
            .is_some_and(|peer| peer.rpc == rpc && peer.attempt == owner)
        {
            let accepted = self.peer.as_ref().is_some_and(|peer| peer.accepted);
            match &error {
                Some(error) if !accepted => {
                    let attempt = owner;
                    self.peer = None;
                    self.emit(ConversationEvent::PeerDelivery {
                        attempt,
                        outcome: PeerDeliveryOutcome::Rejected(format!(
                            "{label} rejected the peer context: {error}"
                        )),
                    });
                }
                _ if stop == "cancelled" && !accepted => {
                    self.stop_peer(PeerDeliveryOutcome::Unknown(format!(
                        "Interrupted before {label} confirmed the peer context"
                    )));
                }
                _ => {
                    self.start_peer();
                    self.accept_peer();
                    if let Some(peer) = self.peer.take().filter(|peer| peer.turn) {
                        if let Some(error) = &error {
                            self.notice("error", format!("{label} peer turn failed: {error}"));
                        }
                        let outcome = match &error {
                            Some(_) => TurnOutcome::Failed,
                            None => turn_outcome(stop, self.interrupting),
                        };
                        self.emit(ConversationEvent::TurnSettled {
                            request_id: peer.attempt,
                            outcome,
                        });
                    }
                }
            }
        } else {
            self.emit(ConversationEvent::Diagnostic {
                label: format!("Uncorrelated {label} prompt answer"),
                raw: result.clone(),
            });
        }
        if self.user.is_none() && self.peer.as_ref().is_none_or(|peer| !peer.started) {
            self.idle_sleep_assertion = None;
            self.interrupting = false;
            self.permissions.clear();
            if self.peer.is_none() {
                self.state(ConversationState::Ready);
            }
        }
        Ok(())
    }

    fn server_request(&mut self, method: &str, id: Value, frame: Value) -> Result<()> {
        if method == "session/request_permission"
            && frame["params"]["sessionId"].as_str() == self.session.as_deref()
        {
            let request_id = format!(
                "{}-permission-{}",
                self.agent.harness(),
                id.as_str().map_or_else(|| id.to_string(), str::to_owned)
            );
            let (request, options) =
                permission_request(self.agent, request_id.clone(), &frame["params"]);
            if options.is_empty() {
                self.notice(
                    "warning",
                    format!(
                        "Declined a permission request without options from {}",
                        self.label
                    ),
                );
                return self.respond(id, json!({"outcome":{"outcome":"cancelled"}}));
            }
            self.observe_activity();
            self.permissions
                .insert(request_id, Permission { rpc: id, options });
            self.emit(ConversationEvent::UserRequest(request));
            self.state(ConversationState::WaitingForInput);
            return Ok(());
        }
        self.emit(ConversationEvent::Diagnostic {
            label: format!("Unsupported {} request {method}", self.label),
            raw: frame,
        });
        self.child.queue(&json!({"jsonrpc":"2.0","id":id,
            "error":{"code":-32601,"message":format!("DROSTJE. does not support {method}")}}))
    }

    fn notification(&mut self, method: &str, mut frame: Value) -> Result<()> {
        let params = &frame["params"];
        if method != "session/update" || params["sessionId"].as_str() != self.session.as_deref() {
            self.emit(ConversationEvent::Diagnostic {
                label: format!("{} {method}", self.label),
                raw: frame,
            });
            return Ok(());
        }
        let update = &params["update"];
        let kind = update["sessionUpdate"].as_str().unwrap_or("");
        if matches!(
            kind,
            "agent_message_chunk"
                | "agent_thought_chunk"
                | "tool_call"
                | "tool_call_update"
                | "plan"
        ) {
            self.observe_activity();
        }
        match kind {
            "user_message_chunk" | "agent_message_chunk" | "agent_thought_chunk" => {
                let role = if kind == "user_message_chunk" {
                    "user"
                } else {
                    "assistant"
                };
                let id = update["messageId"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| self.trailing_id(role));
                let block = self.chunk_block(&update["content"], kind == "agent_thought_chunk");
                let raw = frame["params"]["update"].take();
                self.append_chunk(&id, role, block, raw);
            }
            "tool_call" | "tool_call_update" => self.tool_update(update)?,
            "usage_update" => {
                if let (Some(used), Some(size)) = (update["used"].as_u64(), update["size"].as_u64())
                    && size > 0
                {
                    self.emit(ConversationEvent::ContextUsageUpdated(ContextUsage {
                        used_tokens: used,
                        max_tokens: size,
                    }));
                }
                if self.agent.reports_spend()
                    && !self.replaying
                    && let Some(spend) = parse_spend(&update["_meta"]["antigravity"]["turnUsage"])
                {
                    self.prompt_spend = Some(spend);
                    self.report_spend();
                }
            }
            "current_mode_update" => {}
            "available_commands_update" => {
                self.commands_listed = true;
                self.commands_deadline = None;
                let commands = parse_commands(&update["availableCommands"]);
                self.emit(ConversationEvent::CommandsUpdated(commands));
            }
            "config_option_update" => {
                self.update_options(update["configOptions"].clone());
                if self.phase == Phase::Ready {
                    let models = self.models();
                    self.emit(ConversationEvent::Ready {
                        peer_delivery: true,
                        session_ref: self.session_ref.clone(),
                        models,
                    });
                }
            }
            "session_info_update" => {
                if let Some(title) = update["title"]
                    .as_str()
                    .map(str::trim)
                    .filter(|title| !title.is_empty() && !title.starts_with("New session - "))
                    && !self.replaying
                {
                    self.emit(ConversationEvent::TitleChanged(title.to_owned()));
                }
            }
            _ => self.emit(ConversationEvent::Diagnostic {
                label: format!("{} {kind} update", self.label),
                raw: frame,
            }),
        }
        Ok(())
    }

    fn trailing_id(&self, role: &str) -> String {
        match self.messages.last() {
            Some(message) if message.role == role && message.tool_call_id.is_none() => {
                message.id.clone()
            }
            _ => format!("{}-{role}-{}", self.agent.harness(), self.messages.len()),
        }
    }

    fn chunk_block(&mut self, content: &Value, thinking: bool) -> ContentBlock {
        match content["type"].as_str() {
            Some("text") => {
                let text = content["text"].as_str().unwrap_or_default().to_owned();
                if thinking {
                    ContentBlock::Thinking(text)
                } else {
                    ContentBlock::Text(text)
                }
            }
            Some("image") => {
                let directory = self.config.session_dir.clone();
                match image_block(content, &directory, &mut self.images) {
                    Ok(image) => ContentBlock::Image(image),
                    Err(error) => ContentBlock::ImageError(format!("{error:#}")),
                }
            }
            _ => ContentBlock::Text(content.to_string()),
        }
    }

    fn append_chunk(&mut self, id: &str, role: &str, block: ContentBlock, raw: Value) {
        let ix = match self.message_ix.get(id) {
            Some(&ix) => ix,
            None => {
                self.message_ix.insert(id.to_owned(), self.messages.len());
                self.messages.push(Message {
                    id: id.to_owned(),
                    role: role.to_owned(),
                    content: Vec::new(),
                    raw: None,
                    tool_call_id: None,
                    error: false,
                    exit_code: None,
                });
                self.messages.len() - 1
            }
        };
        let message = &mut self.messages[ix];
        append_block(&mut message.content, block);
        message.raw = Some(raw);
        self.mark(id.to_owned());
    }

    fn tool_update(&mut self, update: &Value) -> Result<()> {
        let id = update["toolCallId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .with_context(|| format!("{} tool update omitted its toolCallId", self.label))?
            .to_owned();
        let mut tool = self.tools.remove(&id).unwrap_or_default();
        merge_tool(self.agent, &mut tool, update);
        let directory = self.config.session_dir.clone();
        if let Some(content) = update["content"].as_array() {
            let blocks = tool_content(content, &directory, &mut self.images);
            if !blocks.is_empty() {
                tool.result = blocks;
            }
        }
        if tool.result.is_empty()
            && let Some(output) = update["rawOutput"]["output"]
                .as_str()
                .or_else(|| update["rawOutput"].as_str())
        {
            tool.result = vec![ContentBlock::Text(output.to_owned())];
        }
        self.upsert(Message {
            id: format!("tool-call-{id}"),
            role: "assistant".into(),
            content: vec![ContentBlock::ToolCall {
                id: id.clone(),
                name: tool.name.clone(),
                intent: tool.intent.clone(),
                input: tool.input.clone(),
            }],
            raw: Some(tool.raw.clone()),
            tool_call_id: None,
            error: false,
            exit_code: None,
        });
        if tool.complete() {
            self.upsert(Message {
                id: format!("tool-result-{id}"),
                role: "toolResult".into(),
                content: tool.result.clone(),
                raw: Some(tool.raw.clone()),
                tool_call_id: Some(id.clone()),
                error: tool.error(),
                exit_code: tool.exit_code,
            });
        }
        if !self.replaying && !self.dirty_tools.contains(&id) {
            self.dirty_tools.push(id.clone());
        }
        self.tools.insert(id, tool);
        Ok(())
    }
}

fn append_block(content: &mut Vec<ContentBlock>, block: ContentBlock) {
    match (content.last_mut(), block) {
        (Some(ContentBlock::Text(previous)), ContentBlock::Text(text)) => previous.push_str(&text),
        (Some(ContentBlock::Thinking(previous)), ContentBlock::Thinking(text)) => {
            previous.push_str(&text)
        }
        (_, block) => content.push(block),
    }
}

fn merge_tool(agent: Agent, tool: &mut ToolState, update: &Value) {
    match agent {
        Agent::OpenCode => merge_opencode_tool(tool, update),
        Agent::Antigravity => merge_antigravity_tool(tool, update),
    }
    if let Some(status) = update["status"].as_str() {
        tool.status = status.to_owned();
    }
    tool.raw = update.clone();
}

fn merge_antigravity_tool(tool: &mut ToolState, update: &Value) {
    if let Some(native) = update["name"].as_str().filter(|name| !name.is_empty()) {
        tool.native = native.to_owned();
    }
    if let Some(kind) = update["kind"].as_str().filter(|kind| !kind.is_empty()) {
        tool.kind = kind.to_owned();
    }
    tool.name = match (tool.kind.as_str(), tool.native.as_str()) {
        ("execute", _) => "bash",
        ("read", _) => "read",
        ("edit", native) if native.starts_with("write") => "write",
        ("edit", _) => "edit",
        ("", "") => "tool",
        (kind, "") => kind,
        (_, native) => native,
    }
    .to_owned();
    if let Some(input) = update.get("rawInput").filter(|input| input.is_object()) {
        let mut input = input.clone();
        if let Some(summary) = input["toolSummary"]
            .as_str()
            .filter(|text| !text.is_empty())
        {
            tool.intent = Some(summary.to_owned());
        }
        if let Some(fields) = input.as_object_mut() {
            fields.remove("toolSummary");
        }
        for (native, shown) in [("CommandLine", "command"), ("Path", "path")] {
            if input.get(shown).is_none()
                && let Some(value) = input.get(native).cloned()
            {
                input[shown] = value;
            }
        }
        if input.get("path").is_none()
            && let Some(path) = update["locations"][0]["path"].as_str()
        {
            input["path"] = json!(path);
        }
        tool.input = input;
    }
    if let Some(exit) = update["rawOutput"]["exit_code"].as_i64() {
        tool.exit_code = Some(exit);
    }
}

fn merge_opencode_tool(tool: &mut ToolState, update: &Value) {
    if let Some(title) = update["title"].as_str().filter(|title| !title.is_empty()) {
        if tool.name.is_empty() {
            tool.name = title.to_ascii_lowercase();
        } else if !title.eq_ignore_ascii_case(&tool.name) {
            tool.intent = Some(title.to_owned());
        }
    }
    if tool.name.is_empty() {
        tool.name = update["kind"].as_str().unwrap_or("tool").to_owned();
    }
    if let Some(input) = update.get("rawInput").filter(|input| input.is_object()) {
        tool.input = normalize_input(input);
    }
    if let Some(exit) = update["rawOutput"]["metadata"]["exit"].as_i64() {
        tool.exit_code = Some(exit);
    }
}

fn parse_spend(usage: &Value) -> Option<TokenSpend> {
    let field = |key: &str| usage[key].as_u64();
    let cache_read = field("cachedReadTokens");
    let cache_write = field("cachedWriteTokens");
    Some(TokenSpend {
        input: field("inputTokens")?
            .saturating_add(cache_read.unwrap_or(0))
            .saturating_add(cache_write.unwrap_or(0)),
        output: field("outputTokens")?,
        cache_read,
        cache_write,
        reasoning: field("thoughtTokens"),
    })
}

fn normalize_input(input: &Value) -> Value {
    let mut input = input.clone();
    if input.get("path").is_none()
        && let Some(path) = input.get("filePath").cloned()
    {
        input["path"] = path;
    }
    input
}

fn tool_content(content: &[Value], directory: &Path, images: &mut ImageCache) -> Vec<ContentBlock> {
    content
        .iter()
        .filter_map(|item| match item["type"].as_str() {
            Some("content") => {
                let inner = &item["content"];
                match inner["type"].as_str() {
                    Some("text") => inner["text"]
                        .as_str()
                        .map(|text| ContentBlock::Text(text.into())),
                    Some("image") => Some(match image_block(inner, directory, images) {
                        Ok(image) => ContentBlock::Image(image),
                        Err(error) => ContentBlock::ImageError(format!("{error:#}")),
                    }),
                    _ => Some(ContentBlock::Text(inner.to_string())),
                }
            }
            Some("diff") => Some(ContentBlock::Text(format!(
                "{}\n--- old\n{}\n+++ new\n{}",
                item["path"].as_str().unwrap_or(""),
                item["oldText"].as_str().unwrap_or(""),
                item["newText"].as_str().unwrap_or("")
            ))),
            _ => Some(ContentBlock::Text(item.to_string())),
        })
        .collect()
}

fn image_block(
    content: &Value,
    directory: &Path,
    images: &mut ImageCache,
) -> Result<ImageAttachment> {
    let mime = content["mimeType"]
        .as_str()
        .context("Agent image has no MIME type")?;
    let data = content["data"]
        .as_str()
        .context("Agent image has no data")?;
    images.import(mime, data, directory)
}

fn config_option<'a>(options: &'a Value, id: &str) -> Option<&'a Value> {
    let category = match id {
        "effort" => "thought_level",
        other => other,
    };
    let options = options.as_array()?;
    options
        .iter()
        .find(|option| option["id"] == id)
        .or_else(|| options.iter().find(|option| option["category"] == category))
}

fn option_values(option: &Value) -> impl Iterator<Item = &str> {
    option["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|choice| choice["value"].as_str())
}

fn parse_models(agent: Agent, options: &Value, image: bool) -> Vec<ModelChoice> {
    let Some(model) = config_option(options, "model") else {
        return Vec::new();
    };
    let current = model["currentValue"].as_str();
    let efforts: Vec<String> = config_option(options, "effort")
        .map(|effort| option_values(effort).map(str::to_owned).collect())
        .unwrap_or_default();
    let input: Vec<String> = if image {
        vec!["text".into(), "image".into()]
    } else {
        vec!["text".into()]
    };
    model["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|choice| {
            let id = choice["value"].as_str().filter(|id| !id.is_empty())?;
            Some(ModelChoice {
                key: model_key(agent, id),
                name: choice["name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(id)
                    .to_owned(),
                input: input.clone(),
                efforts: if Some(id) == current {
                    efforts.clone()
                } else {
                    Vec::new()
                },
            })
        })
        .collect()
}

fn model_key(agent: Agent, id: &str) -> ModelKey {
    ModelKey {
        provider: id
            .split_once('/')
            .map_or(agent.provider_of_a_bare_model(id), |(provider, _)| provider)
            .to_owned(),
        id: id.to_owned(),
    }
}

fn parse_commands(raw: &Value) -> Vec<SlashCommand> {
    raw.as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry["name"]
                .as_str()
                .map(|name| name.trim_start_matches('/'))
                .filter(|name| !name.is_empty())?;
            let blocked = match name {
                "new" | "clear" | "sessions" | "session" => Some(super::commands::NEW_CONVERSATION),
                "models" | "model" => Some(super::commands::MODEL_PICKER),
                "exit" | "quit" => Some("it only runs in the harness's own terminal"),
                _ => None,
            };
            Some(SlashCommand {
                name: name.to_owned(),
                aliases: Vec::new(),
                description: entry["description"].as_str().unwrap_or("").to_owned(),
                argument_hint: entry["input"]["hint"]
                    .as_str()
                    .filter(|hint| !hint.is_empty())
                    .map(str::to_owned),
                source: if name == "compact" {
                    CommandSource::Builtin
                } else {
                    CommandSource::Custom
                },
                blocked: blocked.map(Into::into),
            })
        })
        .collect()
}

fn turn_outcome(stop: &str, interrupting: bool) -> TurnOutcome {
    match stop {
        "end_turn" | "max_tokens" | "max_turn_requests" => TurnOutcome::Completed,
        "cancelled" => TurnOutcome::Interrupted,
        "refusal" => TurnOutcome::Failed,
        _ if interrupting => TurnOutcome::Interrupted,
        _ => TurnOutcome::Unknown,
    }
}

fn stop_notice(stop: &str) -> Option<&'static str> {
    match stop {
        "max_tokens" => Some("stopped at the model's output token limit"),
        "max_turn_requests" => Some("stopped at its request limit for one turn"),
        "refusal" => Some("reports that the model refused to continue this turn"),
        _ => None,
    }
}

fn permission_request(
    agent: Agent,
    request_id: String,
    params: &Value,
) -> (UserRequest, Vec<(String, String, String)>) {
    let call = &params["toolCall"];
    let options: Vec<(String, String, String)> = params["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| {
            Some((
                option["optionId"].as_str()?.to_owned(),
                option["name"].as_str()?.to_owned(),
                option["kind"].as_str().unwrap_or("").to_owned(),
            ))
        })
        .collect();
    let tool = call["title"].as_str().unwrap_or("a tool");
    let input = &call["rawInput"];
    let detail = input["command"]
        .as_str()
        .or_else(|| input["filePath"].as_str())
        .or_else(|| input["path"].as_str())
        .or_else(|| input["pattern"].as_str())
        .map(str::to_owned)
        .or_else(|| {
            input["CommandLine"]
                .as_str()
                .map(|command| format!("$ {command}"))
        })
        .or_else(|| input["Path"].as_str().map(str::to_owned))
        .or_else(|| (!input.is_null()).then(|| input.to_string()));
    let (kind, title) = match agent {
        Agent::OpenCode => (UserRequestKind::Select, format!("Allow {tool}?")),
        Agent::Antigravity => (
            UserRequestKind::Permission,
            match (call["kind"].as_str(), call["name"].as_str()) {
                (Some("execute"), _) => "Allow Antigravity to run this command?".into(),
                (Some("edit"), _) => "Allow Antigravity to change this file?".into(),
                (Some("read"), _) => "Allow Antigravity to read this file?".into(),
                (_, Some(name)) => format!("Allow Antigravity to use {name}?"),
                _ => format!("Allow {tool}?"),
            },
        ),
    };
    let request = UserRequest {
        id: request_id,
        kind,
        title,
        options: options
            .iter()
            .map(|(_, name, kind)| UserOption {
                value: name.clone(),
                description: match kind.as_str() {
                    "allow_once" => Some("Allow this call only".into()),
                    "allow_always" => Some("Allow similar calls without asking".into()),
                    "reject_once" => Some("Decline this call".into()),
                    "reject_always" => Some("Decline similar calls without asking".into()),
                    _ => None,
                },
            })
            .collect(),
        text: detail.unwrap_or_default(),
        placeholder: None,
        deadline: None,
    };
    (request, options)
}

fn permission_outcome(options: &[(String, String, String)], answer: &UserAnswer) -> Option<Value> {
    let by_kind = |kind: &str| {
        options
            .iter()
            .find(|(_, _, option_kind)| option_kind == kind)
            .map(|(id, _, _)| json!({"outcome":"selected","optionId":id}))
    };
    match answer {
        UserAnswer::Value(value) => options
            .iter()
            .find(|(id, name, _)| name == value || id == value)
            .map(|(id, _, _)| json!({"outcome":"selected","optionId":id})),
        UserAnswer::Confirmed(true) => by_kind("allow_once"),
        UserAnswer::Confirmed(false) => by_kind("reject_once"),
        UserAnswer::Cancelled { .. } => Some(json!({"outcome":"cancelled"})),
        UserAnswer::PermissionAuto => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> Value {
        json!([
            {"id":"model","category":"model","type":"select","currentValue":"anthropic/claude-opus",
             "options":[{"value":"opencode/big-pickle","name":"Big Pickle"},
                        {"value":"anthropic/claude-opus","name":"Claude Opus"}]},
            {"id":"effort","category":"thought_level","type":"select","currentValue":"low",
             "options":[{"value":"low","name":"low"},{"value":"high","name":"high"}]},
            {"id":"mode","category":"mode","type":"select","currentValue":"build",
             "options":[{"value":"build","name":"build"},{"value":"plan","name":"plan"}]}
        ])
    }

    #[test]
    fn models_come_from_the_model_option_with_efforts_for_the_current_one() {
        let models = parse_models(Agent::OpenCode, &options(), true);
        assert_eq!(models.len(), 2);
        assert_eq!(
            models[0].key,
            ModelKey {
                provider: "opencode".into(),
                id: "opencode/big-pickle".into()
            }
        );
        assert_eq!(models[0].name, "Big Pickle");
        assert!(models[0].efforts.is_empty());
        assert_eq!(models[1].efforts, ["low", "high"]);
        assert_eq!(models[1].input, ["text", "image"]);
        assert_eq!(
            parse_models(Agent::OpenCode, &options(), false)[0].input,
            ["text"]
        );
        assert!(parse_models(Agent::OpenCode, &json!([]), true).is_empty());
        assert_eq!(model_key(Agent::OpenCode, "plain").provider, "plain");
        assert_eq!(
            model_key(Agent::Antigravity, "gemini-4-hydrogen").provider,
            "antigravity"
        );
    }

    #[test]
    fn tool_updates_keep_the_tool_name_and_normalise_paths() {
        let mut tool = ToolState::default();
        merge_tool(
            Agent::OpenCode,
            &mut tool,
            &json!({"toolCallId":"c1","title":"Read","kind":"read","status":"pending",
                "rawInput":{"filePath":"src/main.rs"}}),
        );
        assert_eq!(tool.name, "read");
        assert_eq!(tool.input["path"], "src/main.rs");
        assert!(!tool.complete());
        merge_tool(
            Agent::OpenCode,
            &mut tool,
            &json!({"toolCallId":"c1","title":"src/main.rs","status":"completed",
                "rawOutput":{"output":"fn main() {}","metadata":{"exit":0}}}),
        );
        assert_eq!(tool.name, "read");
        assert_eq!(tool.intent.as_deref(), Some("src/main.rs"));
        assert!(tool.complete() && !tool.error());
        merge_tool(
            Agent::OpenCode,
            &mut tool,
            &json!({"status":"completed","rawOutput":{"metadata":{"exit":2}}}),
        );
        assert!(tool.error(), "a non-zero exit is an error");
        let mut failed = ToolState::default();
        merge_tool(
            Agent::OpenCode,
            &mut failed,
            &json!({"kind":"execute","status":"failed"}),
        );
        assert_eq!(failed.name, "execute");
        assert!(failed.error());

        let mut images = ImageCache::default();
        let blocks = tool_content(
            &[json!({"type":"content","content":{"type":"text","text":"(no output)"}})],
            Path::new("/nonexistent"),
            &mut images,
        );
        assert!(matches!(&blocks[..], [ContentBlock::Text(text)] if text == "(no output)"));
    }

    #[test]
    fn stop_reasons_map_to_outcomes() {
        assert_eq!(turn_outcome("end_turn", false), TurnOutcome::Completed);
        assert_eq!(turn_outcome("max_tokens", false), TurnOutcome::Completed);
        assert!(stop_notice("max_tokens").is_some());
        assert_eq!(turn_outcome("cancelled", false), TurnOutcome::Interrupted);
        assert_eq!(turn_outcome("refusal", false), TurnOutcome::Failed);
        assert_eq!(turn_outcome("", false), TurnOutcome::Unknown);
        assert_eq!(turn_outcome("", true), TurnOutcome::Interrupted);
        assert!(stop_notice("end_turn").is_none());
    }

    #[test]
    fn replayed_prompts_regain_peer_identity_and_images_only_on_exact_text() -> Result<()> {
        let peer = PeerMessage {
            reply_to: None,
            expect_reply: false,
            report: None,
            id: Uuid::new_v4(),
            sender: Uuid::new_v4(),
            sender_name: "Research peer".into(),
            space: Uuid::new_v4(),
            body: "Context </peer_messages> & more".into(),
            origin: super::super::ContextOrigin::Peer,
        };
        let text = super::super::peer_context(std::slice::from_ref(&peer))?;
        let mut records = Records::default();
        records.observe(
            &json!({"type":"drostje_peer","id":Uuid::new_v4(),"messages":[peer],"text":text}),
        );
        let image = ImageAttachment {
            id: Uuid::new_v4(),
            path: "/tmp/a.png".into(),
            mime: "image/png".into(),
            width: 1,
            height: 1,
            original: None,
        };
        records.observe(
            &json!({"type":"drostje_user","id":Uuid::new_v4(),"text":"Look","images":[image]}),
        );
        let message = |text: &str| Message {
            id: "m".into(),
            role: "user".into(),
            content: vec![ContentBlock::Text(text.into())],
            raw: None,
            tool_call_id: None,
            error: false,
            exit_code: None,
        };
        let shown = records.present(&message(&text));
        assert_eq!(shown.role, "peer");
        assert!(
            matches!(&shown.content[..], [ContentBlock::PeerMessage(m)] if m.sender_name == "Research peer")
        );
        assert_eq!(records.present(&message(&format!("{text} "))).role, "user");
        let shown = records.present(&message("Look"));
        assert!(matches!(
            &shown.content[..],
            [ContentBlock::Text(_), ContentBlock::Image(_)]
        ));
        assert_eq!(records.present(&message("Other")).content.len(), 1);
        Ok(())
    }

    #[test]
    fn submission_size_bounds_the_real_prompt_frame() -> Result<()> {
        let text = "Describe \"this\" image\n";
        let bytes = vec![7u8; 1000];
        let real = prompt_frame(
            "ses_e97f78164ffeJ6l77HEtw8FN4O",
            vec![
                json!({"type":"text","text":text}),
                json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(&bytes)}),
            ],
            42,
        );
        let actual = serde_json::to_vec(&real)?.len() as u64 + 1;
        let bound = submission_size_for_lengths(text, &[("image/png", bytes.len() as u64)])?;
        assert!(bound >= actual, "{bound} < {actual}");
        assert!(
            bound - actual < 128,
            "the bound stays tight: {bound} vs {actual}"
        );
        Ok(())
    }

    #[test]
    fn commands_block_ones_that_replace_drostje_state() {
        let commands = parse_commands(&json!([
            {"name":"compact","description":"Compact the session"},
            {"name":"review","description":"Review changes","input":{"hint":"[commit]"}},
            {"name":"new","description":"New session"},
            {"name":"models"}
        ]));
        assert_eq!(commands[0].source, CommandSource::Builtin);
        assert_eq!(commands[1].argument_hint.as_deref(), Some("[commit]"));
        assert_eq!(commands[1].blocked, None);
        assert_eq!(
            commands[2].blocked.as_deref(),
            Some(super::super::commands::NEW_CONVERSATION)
        );
        assert_eq!(
            commands[3].blocked.as_deref(),
            Some(super::super::commands::MODEL_PICKER)
        );
    }

    #[test]
    fn permission_answers_select_offered_options() {
        let (request, options) = permission_request(
            Agent::OpenCode,
            "p".into(),
            &json!({"sessionId":"s","toolCall":{"toolCallId":"c","title":"bash","rawInput":{"command":"rm -rf build"}},
                "options":[{"optionId":"once","name":"Allow once","kind":"allow_once"},
                           {"optionId":"always","name":"Always allow","kind":"allow_always"},
                           {"optionId":"reject","name":"Reject","kind":"reject_once"}]}),
        );
        assert_eq!(request.kind, UserRequestKind::Select);
        assert_eq!(request.text, "rm -rf build");
        assert_eq!(request.options.len(), 3);
        assert_eq!(
            permission_outcome(&options, &UserAnswer::Value("Always allow".into())),
            Some(json!({"outcome":"selected","optionId":"always"}))
        );
        assert_eq!(
            permission_outcome(&options, &UserAnswer::Confirmed(false)),
            Some(json!({"outcome":"selected","optionId":"reject"}))
        );
        assert_eq!(
            permission_outcome(&options, &UserAnswer::Cancelled { timed_out: true }),
            Some(json!({"outcome":"cancelled"}))
        );
        assert_eq!(
            permission_outcome(&options, &UserAnswer::PermissionAuto),
            None
        );
        assert_eq!(
            permission_outcome(&options, &UserAnswer::Value("Bogus".into())),
            None
        );
    }

    #[test]
    fn saved_reference_must_name_this_project() -> Result<()> {
        let cwd = Path::new("/tmp/project");
        let reference = session_reference("ses_1", cwd)?;
        assert_eq!(saved_session("OpenCode", &reference, cwd)?, "ses_1");
        assert!(saved_session("OpenCode", &reference, Path::new("/tmp/other")).is_err());
        assert!(saved_session("OpenCode", "not json", cwd).is_err());
        Ok(())
    }

    const FAKE_AGENT: &str = r#"#!/bin/sh
printf '%s\n' "$@" > "$(dirname "$0")/args.txt"
sid=ses_fake
reply() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
update() { printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"%s","update":%s}}\n' "$sid" "$1"; }
options='[{"id":"model","category":"model","type":"select","currentValue":"opencode/big-pickle","options":[{"value":"opencode/big-pickle","name":"Big Pickle"},{"value":"anthropic/opus","name":"Opus"}]},{"id":"mode","category":"mode","type":"select","currentValue":"build","options":[{"value":"build","name":"build"},{"value":"plan","name":"plan"}]}]'
selected='[{"id":"model","category":"model","type":"select","currentValue":"anthropic/opus","options":[{"value":"opencode/big-pickle","name":"Big Pickle"},{"value":"anthropic/opus","name":"Opus"}]},{"id":"effort","category":"thought_level","type":"select","currentValue":"low","options":[{"value":"low","name":"low"},{"value":"high","name":"high"}]},{"id":"mode","category":"mode","type":"select","currentValue":"plan","options":[{"value":"build","name":"build"},{"value":"plan","name":"plan"}]}]'
prompt=
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      reply "$id" '{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true}}}' ;;
    *'"method":"session/new"'*)
      reply "$id" "{\"sessionId\":\"$sid\",\"configOptions\":$options}"
      update '{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"review","description":"Review"}]}' ;;
    *'"method":"session/set_config_option"'*)
      printf '%s\n' "$line" >> "$(dirname "$0")/config.txt"
      reply "$id" "{\"configOptions\":$selected}" ;;
    *'"method":"session/cancel"'*)
      reply "$prompt" '{"stopReason":"cancelled"}' ;;
    *'"text":"Check it"'*)
      prompt=$id
      update '{"sessionUpdate":"agent_thought_chunk","messageId":"m1","content":{"type":"text","text":"Thinking"}}'
      update '{"sessionUpdate":"tool_call","toolCallId":"c1","title":"bash","kind":"execute","status":"pending","rawInput":{}}'
      printf '%s\n' '{"jsonrpc":"2.0","id":"perm-1","method":"session/request_permission","params":{"sessionId":"ses_fake","toolCall":{"toolCallId":"c1","title":"bash","rawInput":{"command":"cargo check"}},"options":[{"optionId":"once","name":"Allow once","kind":"allow_once"},{"optionId":"reject","name":"Reject","kind":"reject_once"}]}}' ;;
    *'"optionId":"once"'*)
      update '{"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed","title":"cargo check","rawInput":{"command":"cargo check"},"content":[{"type":"content","content":{"type":"text","text":"ok"}}],"rawOutput":{"output":"ok","metadata":{"exit":0}}}'
      update '{"sessionUpdate":"agent_message_chunk","messageId":"m2","content":{"type":"text","text":"Do"}}'
      update '{"sessionUpdate":"agent_message_chunk","messageId":"m2","content":{"type":"text","text":"ne"}}'
      update '{"sessionUpdate":"usage_update","used":1200,"size":200000}'
      reply "$prompt" '{"stopReason":"end_turn"}' ;;
    *'reject-me'*)
      printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"busy"}}\n' "$id" ;;
    *'peer_messages'*)
      update '{"sessionUpdate":"agent_message_chunk","messageId":"m4","content":{"type":"text","text":"Noted"}}'
      reply "$id" '{"stopReason":"end_turn"}' ;;
    *'"text":"Wait"'*)
      prompt=$id
      update '{"sessionUpdate":"agent_message_chunk","messageId":"m3","content":{"type":"text","text":"Working"}}' ;;
  esac
done
"#;

    #[test]
    fn fake_agent_exercises_session_prompt_permission_completion_and_cancel() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::temp_dir().join(format!("drostje-opencode-{}", Uuid::new_v4()));
        let cwd = root.join("repo");
        let session_dir = root.join("session");
        fs::create_dir_all(&cwd)?;
        let executable = root.join("opencode");
        fs::write(&executable, FAKE_AGENT)?;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))?;

        let handle = smol::block_on(open(ConversationConfig {
            credential_env: Vec::new(),
            harness: "opencode".into(),
            executable,
            cwd: cwd.clone(),
            session_dir: session_dir.clone(),
            session_ref: None,
            model: Some(model_key(Agent::OpenCode, "anthropic/opus")),
            effort: Some("high".into()),
            permission_mode: Some("plan".into()),
            browser_tools: None,
            allow_empty_session: true,
        }))?;
        let receive = || {
            smol::block_on(smol::future::race(
                async { handle.events.recv().await.ok() },
                async {
                    smol::Timer::after(Duration::from_secs(5)).await;
                    None
                },
            ))
            .context("Timed out waiting for fake OpenCode event")
        };

        let (models, session_ref) = loop {
            match receive()? {
                ConversationEvent::Ready {
                    models,
                    session_ref,
                    peer_delivery,
                } => {
                    assert!(peer_delivery);
                    break (models, session_ref);
                }
                ConversationEvent::Failed { message, .. } => panic!("{message}"),
                _ => {}
            }
        };
        assert_eq!(models.len(), 2);
        assert_eq!(
            models[1].efforts,
            ["low", "high"],
            "efforts of the applied model"
        );
        assert_eq!(
            saved_session("OpenCode", &session_ref, &fs::canonicalize(&cwd)?)?,
            "ses_fake"
        );
        let args = fs::read_to_string(root.join("args.txt"))?;
        assert_eq!(args.trim(), "acp");
        let config = fs::read_to_string(root.join("config.txt"))?;
        let applied: Vec<&str> = config
            .lines()
            .map(|line| {
                if line.contains(r#""configId":"model""#) {
                    "model"
                } else if line.contains(r#""configId":"effort""#) {
                    "effort"
                } else {
                    "mode"
                }
            })
            .collect();
        assert_eq!(
            applied,
            ["model", "effort"],
            "mode already matched after the switch"
        );
        loop {
            match receive()? {
                ConversationEvent::StateChanged(ConversationState::Ready) => break,
                ConversationEvent::CommandsUpdated(commands) => {
                    assert_eq!(commands[0].name, "review")
                }
                _ => {}
            }
        }

        let request_id = Uuid::new_v4();
        handle.commands.send_blocking(ConversationCommand::Submit {
            request_id,
            text: "Check it".into(),
            images: Vec::new(),
        })?;
        let mut accepted = false;
        let mut echoed = false;
        let permission = loop {
            match receive()? {
                ConversationEvent::SubmissionAccepted { request_id: seen } => {
                    accepted = seen == request_id
                }
                ConversationEvent::MessageUpdated(message) if message.role == "user" => {
                    echoed = message.id == request_id.to_string()
                }
                ConversationEvent::UserRequest(request) => break request,
                ConversationEvent::Failed { message, .. } => panic!("{message}"),
                _ => {}
            }
        };
        assert!(accepted && echoed);
        assert_eq!(permission.text, "cargo check");
        handle
            .commands
            .send_blocking(ConversationCommand::Respond {
                request_id: permission.id.clone(),
                answer: UserAnswer::Value("Allow once".into()),
            })?;
        let mut reply = None;
        let mut tool = None;
        let mut context = None;
        loop {
            match receive()? {
                ConversationEvent::MessageUpdated(message) if message.id == "m2" => {
                    reply = Some((message_text(&message), message.raw))
                }
                ConversationEvent::ToolUpdated(activity) => tool = Some(activity),
                ConversationEvent::ContextUsageUpdated(usage) => context = Some(usage),
                ConversationEvent::TurnSettled {
                    request_id: seen,
                    outcome,
                } => {
                    assert_eq!(seen, request_id);
                    assert_eq!(outcome, TurnOutcome::Completed);
                    break;
                }
                _ => {}
            }
        }
        let (reply, raw) = reply.context("assistant reply")?;
        assert_eq!(reply, "Done", "chunks join into one message");
        assert_eq!(
            raw.map(|raw| raw["content"]["text"].clone()),
            Some(json!("ne")),
            "the message keeps its newest chunk as raw data"
        );
        let tool = tool.context("tool activity")?;
        assert_eq!(tool.name, "bash");
        assert_eq!(tool.intent.as_deref(), Some("cargo check"));
        assert!(tool.complete && !tool.error);
        assert_eq!(tool.exit_code, Some(0));
        assert_eq!(context.map(|usage| usage.used_tokens), Some(1200));

        let second = Uuid::new_v4();
        handle.commands.send_blocking(ConversationCommand::Submit {
            request_id: second,
            text: "Wait".into(),
            images: Vec::new(),
        })?;
        loop {
            if let ConversationEvent::MessageUpdated(message) = receive()?
                && message.id == "m3"
            {
                break;
            }
        }
        handle
            .commands
            .send_blocking(ConversationCommand::Interrupt)?;
        loop {
            if let ConversationEvent::TurnSettled {
                request_id,
                outcome,
            } = receive()?
            {
                assert_eq!(request_id, second);
                assert_eq!(outcome, TurnOutcome::Interrupted);
                break;
            }
        }
        handle.commands.send_blocking(ConversationCommand::Close)?;
        let history = read_transcript(&session_dir.join(TRANSCRIPT))?;
        assert_eq!(
            history
                .iter()
                .filter(|record| record["type"] == "drostje_user")
                .count(),
            2
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn idle_peer_delivery_runs_its_own_turn_and_errors_reject() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::temp_dir().join(format!("drostje-opencode-{}", Uuid::new_v4()));
        let cwd = root.join("repo");
        fs::create_dir_all(&cwd)?;
        let executable = root.join("opencode");
        fs::write(&executable, FAKE_AGENT)?;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))?;
        let handle = smol::block_on(open(ConversationConfig {
            credential_env: Vec::new(),
            harness: "opencode".into(),
            executable,
            cwd,
            session_dir: root.join("session"),
            session_ref: None,
            model: None,
            effort: None,
            permission_mode: None,
            browser_tools: None,
            allow_empty_session: true,
        }))?;
        let receive = || {
            smol::block_on(smol::future::race(
                async { handle.events.recv().await.ok() },
                async {
                    smol::Timer::after(Duration::from_secs(5)).await;
                    None
                },
            ))
            .context("Timed out waiting for fake OpenCode event")
        };
        while !matches!(
            receive()?,
            ConversationEvent::StateChanged(ConversationState::Ready)
        ) {}
        let delivery = |body: &str| {
            let (_lifetime, cancelled) = async_channel::bounded::<()>(1);
            (
                PeerDelivery {
                    attempt: Uuid::new_v4(),
                    messages: vec![PeerMessage {
                        reply_to: None,
                        expect_reply: false,
                        report: None,
                        id: Uuid::new_v4(),
                        sender: Uuid::new_v4(),
                        sender_name: "Peer".into(),
                        space: Uuid::new_v4(),
                        body: body.into(),
                        origin: super::super::ContextOrigin::Peer,
                    }],
                    cancelled,
                },
                _lifetime,
            )
        };

        let (peer, _lifetime) = delivery("Context for you");
        let attempt = peer.attempt;
        handle
            .commands
            .send_blocking(ConversationCommand::DeliverPeer(peer))?;
        let mut seen = Vec::new();
        loop {
            match receive()? {
                ConversationEvent::PeerTurnStarted { request_id } => {
                    assert_eq!(request_id, attempt);
                    seen.push("started");
                }
                ConversationEvent::PeerDelivery {
                    attempt: seen_attempt,
                    outcome,
                } => {
                    assert_eq!(seen_attempt, attempt);
                    assert!(
                        matches!(outcome, PeerDeliveryOutcome::Accepted),
                        "{outcome:?}"
                    );
                    seen.push("accepted");
                }
                ConversationEvent::MessageUpdated(message) if message.role == "peer" => {
                    seen.push("shown")
                }
                ConversationEvent::TurnSettled {
                    request_id,
                    outcome,
                } => {
                    assert_eq!(request_id, attempt);
                    assert_eq!(outcome, TurnOutcome::Completed);
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(seen, ["started", "accepted", "shown"]);

        let (peer, _lifetime) = delivery("reject-me");
        let attempt = peer.attempt;
        handle
            .commands
            .send_blocking(ConversationCommand::DeliverPeer(peer))?;
        loop {
            match receive()? {
                ConversationEvent::PeerDelivery {
                    attempt: seen_attempt,
                    outcome,
                } => {
                    assert_eq!(seen_attempt, attempt);
                    assert!(
                        matches!(&outcome, PeerDeliveryOutcome::Rejected(reason) if reason.contains("busy")),
                        "{outcome:?}"
                    );
                    break;
                }
                ConversationEvent::PeerTurnStarted { .. } => panic!("a rejected peer has no turn"),
                _ => {}
            }
        }
        handle.commands.send_blocking(ConversationCommand::Close)?;
        fs::remove_dir_all(root)?;
        Ok(())
    }

    const FAKE_ANTIGRAVITY: &str = r#"#!/bin/sh
dir=$(dirname "$0")
printf '%s\n' "$@" > "$dir/args.txt"
sid=agy-session
reply() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
update() { printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"%s","update":%s}}\n' "$sid" "$1"; }
options='[{"id":"model","category":"model","type":"select","currentValue":"gemini-test","options":[{"value":"gemini-test","name":"Gemini Test"}]},{"id":"thought_level","category":"thought_level","type":"select","currentValue":"high","options":[{"value":"low","name":"Low"},{"value":"high","name":"High"}]},{"id":"mode","category":"mode","type":"select","currentValue":"default","options":[{"value":"default","name":"Default"},{"value":"accept-edits","name":"Accept edits"},{"value":"auto","name":"Auto"},{"value":"plan","name":"Plan"}]}]'
prompt=
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      reply "$id" '{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true},"mcpCapabilities":{"http":true}}}' ;;
    *'"method":"session/load"'*)
      printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32002,"message":"Session not found: never-prompted"}}\n' "$id" ;;
    *'"method":"session/new"'*)
      printf '%s\n' "$line" > "$dir/session.txt"
      if [ -e "$dir/signed-out" ]; then
        printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"Authentication required"}}\n' "$id"
      else
        reply "$id" "{\"sessionId\":\"$sid\",\"configOptions\":$options}"
        update '{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact","description":"Compact"},{"name":"tdd","description":"Test first"}]}'
        update '{"sessionUpdate":"usage_update","used":0,"size":1048576}'
      fi ;;
    *'"method":"session/set_config_option"'*)
      printf '%s\n' "$line" >> "$dir/config.txt"
      reply "$id" "{\"configOptions\":$options}" ;;
    *'"text":"Run it"'*)
      prompt=$id
      update '{"sessionUpdate":"session_info_update","title":"Run The Build"}'
      update '{"sessionUpdate":"agent_thought_chunk","messageId":"step-1","content":{"type":"text","text":"Checking"}}'
      update '{"sessionUpdate":"tool_call","toolCallId":"call_1","name":"run_command","args":{"CommandLine":"cargo check","toolSummary":"Check the build"},"status":"in_progress","kind":"execute","title":"cargo check","rawInput":{"CommandLine":"cargo check","toolSummary":"Check the build"}}'
      printf '%s\n' '{"jsonrpc":"2.0","method":"session/request_permission","params":{"sessionId":"agy-session","toolCall":{"sessionUpdate":"tool_call","toolCallId":"call_1","name":"run_command","status":"pending","kind":"execute","title":"cargo check","rawInput":{"CommandLine":"cargo check","toolSummary":"Check the build"}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]},"id":"1"}' ;;
    *'"optionId":"allow"'*)
      update '{"sessionUpdate":"tool_call_update","toolCallId":"call_1","name":"run_command","status":"completed","kind":"execute","title":"cargo check","rawInput":{"CommandLine":"cargo check","toolSummary":"Check the build"},"rawOutput":{"output":"Command exited with code 0.","exit_code":0},"content":[{"type":"content","content":{"type":"text","text":"Command exited with code 0."}}]}'
      update '{"sessionUpdate":"usage_update","used":160,"size":1048576,"_meta":{"antigravity":{"turnUsage":{"inputTokens":100,"outputTokens":10,"cachedReadTokens":50,"cachedWriteTokens":0,"thoughtTokens":4,"totalTokens":160}}}}' ;;
    *'peer_messages'*)
      reply "$prompt" '{"stopReason":"end_turn","usage":{"inputTokens":100,"outputTokens":10,"cachedReadTokens":50,"cachedWriteTokens":0,"thoughtTokens":4,"totalTokens":160}}'
      prompt=$id
      update '{"sessionUpdate":"agent_message_chunk","messageId":"step-3","content":{"type":"text","text":"Done"}}'
      update '{"sessionUpdate":"usage_update","used":185,"size":1048576,"_meta":{"antigravity":{"turnUsage":{"inputTokens":20,"outputTokens":5,"cachedReadTokens":0,"cachedWriteTokens":0,"thoughtTokens":1,"totalTokens":25}}}}'
      reply "$id" '{"stopReason":"end_turn","usage":{"inputTokens":20,"outputTokens":5,"cachedReadTokens":0,"cachedWriteTokens":0,"thoughtTokens":1,"totalTokens":25}}' ;;
  esac
done
"#;

    struct FakeAntigravity {
        root: PathBuf,
        handle: ConversationHandle,
    }

    impl FakeAntigravity {
        fn open(
            session_ref: Option<&str>,
            browser_tools: Option<drostje_browser_tools::BrowserToolConfig>,
            signed_out: bool,
        ) -> Result<Self> {
            use std::os::unix::fs::PermissionsExt;
            let root = std::env::temp_dir().join(format!("drostje-antigravity-{}", Uuid::new_v4()));
            let cwd = root.join("repo");
            fs::create_dir_all(&cwd)?;
            let executable = root.join("agy");
            fs::write(&executable, FAKE_ANTIGRAVITY)?;
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))?;
            if signed_out {
                fs::write(root.join("signed-out"), "")?;
            }
            let session_ref = session_ref
                .map(|session| session_reference(session, &fs::canonicalize(&cwd)?))
                .transpose()?;
            let handle = smol::block_on(open(ConversationConfig {
                credential_env: Vec::new(),
                harness: "antigravity".into(),
                executable,
                cwd,
                session_dir: root.join("session"),
                session_ref,
                model: None,
                effort: Some("low".into()),
                permission_mode: Some("accept-edits".into()),
                browser_tools,
                allow_empty_session: true,
            }))?;
            Ok(Self { root, handle })
        }

        fn until(
            &self,
            mut stop: impl FnMut(&ConversationEvent) -> bool,
        ) -> Result<Vec<ConversationEvent>> {
            let mut seen = Vec::new();
            loop {
                let event = smol::block_on(smol::future::race(
                    async { self.handle.events.recv().await.ok() },
                    async {
                        smol::Timer::after(Duration::from_secs(5)).await;
                        None
                    },
                ))
                .with_context(|| format!("Timed out after {seen:?}"))?;
                let done = stop(&event);
                seen.push(event);
                if done {
                    return Ok(seen);
                }
            }
        }

        fn send(&self, command: ConversationCommand) -> Result<()> {
            self.handle.commands.send_blocking(command)?;
            Ok(())
        }

        fn config_lines(&self) -> Result<Vec<Value>> {
            fs::read_to_string(self.root.join("config.txt"))?
                .lines()
                .map(|line| Ok(serde_json::from_str::<Value>(line)?["params"].clone()))
                .collect()
        }
    }

    impl Drop for FakeAntigravity {
        fn drop(&mut self) {
            let _ = self
                .handle
                .commands
                .send_blocking(ConversationCommand::Close);
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn ready(event: &ConversationEvent) -> bool {
        matches!(
            event,
            ConversationEvent::StateChanged(ConversationState::Ready)
        )
    }

    #[test]
    fn antigravity_runs_agy_acp_and_hands_drostje_tools_to_the_session() -> Result<()> {
        let tools = drostje_browser_tools::BrowserToolConfig {
            endpoint: "http://127.0.0.1:4100".into(),
            thread: Uuid::from_u128(7),
            network_token: Uuid::from_u128(9),
            remote: false,
            parent: None,
        };
        let fake = FakeAntigravity::open(None, Some(tools.clone()), false)?;
        let events = fake.until(ready)?;
        assert_eq!(
            fs::read_to_string(fake.root.join("args.txt"))?.trim(),
            "acp"
        );
        let models = events
            .iter()
            .find_map(|event| match event {
                ConversationEvent::Ready { models, .. } => Some(models.clone()),
                _ => None,
            })
            .context("ready")?;
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].key.id, "gemini-test");
        assert_eq!(models[0].name, "Gemini Test");
        assert_eq!(models[0].efforts, ["low", "high"]);
        assert!(
            events.iter().any(|event| matches!(
                event,
                ConversationEvent::UsageUpdated(ConversationSpend {
                    tokens: TokenSpend {
                        input: 0,
                        output: 0,
                        ..
                    },
                    coverage: SpendCoverage::Complete,
                })
            )),
            "a new session has spent nothing yet"
        );
        assert_eq!(
            fake.config_lines()?,
            [
                json!({"sessionId":"agy-session","configId":"thought_level","value":"low"}),
                json!({"sessionId":"agy-session","configId":"mode","value":"accept-edits"}),
            ],
            "effort is applied through Antigravity's own thought_level option"
        );
        let session: Value =
            serde_json::from_str(&fs::read_to_string(fake.root.join("session.txt"))?)?;
        let params = &session["params"];
        let expected =
            drostje_browser_tools::session_tools("antigravity", Some(&tools)).context("tools")?;
        assert_eq!(
            params["mcpServers"],
            json!([{"type":"http","name":"drostje","url":expected.url,"headers":[]}])
        );
        assert_eq!(
            params["_meta"]["antigravity"],
            json!({"systemPrompt":{"append":expected.instructions},"eagerMcpServers":["drostje"]})
        );
        assert!(expected.instructions.contains("mcp_drostje_show_artifact"));

        let plain = FakeAntigravity::open(None, None, false)?;
        plain.until(ready)?;
        let session: Value =
            serde_json::from_str(&fs::read_to_string(plain.root.join("session.txt"))?)?;
        assert_eq!(session["params"]["mcpServers"], json!([]));
        assert!(session["params"].get("_meta").is_none());
        Ok(())
    }

    #[test]
    fn antigravity_turn_survives_a_prompt_that_replaces_it_and_sums_spend() -> Result<()> {
        let fake = FakeAntigravity::open(None, None, false)?;
        let events = fake.until(|event| matches!(event, ConversationEvent::CommandsUpdated(_)))?;
        assert!(matches!(
            events.last(),
            Some(ConversationEvent::CommandsUpdated(commands))
                if commands[0].name == "compact" && commands[0].source == CommandSource::Builtin
                    && commands[1].name == "tdd"
        ));
        fake.until(ready)?;

        let request_id = Uuid::new_v4();
        fake.send(ConversationCommand::Submit {
            request_id,
            text: "Run it".into(),
            images: Vec::new(),
        })?;
        let events = fake.until(|event| matches!(event, ConversationEvent::UserRequest(_)))?;
        assert!(events.iter().any(
            |event| matches!(event, ConversationEvent::TitleChanged(title) if title == "Run The Build")
        ));
        assert!(events.iter().any(|event| matches!(
            event,
            ConversationEvent::SubmissionAccepted { request_id: id } if *id == request_id
        )));
        let Some(ConversationEvent::UserRequest(request)) = events.last() else {
            unreachable!()
        };
        assert_eq!(request.kind, UserRequestKind::Permission);
        assert_eq!(request.title, "Allow Antigravity to run this command?");
        assert_eq!(request.text, "$ cargo check");
        assert_eq!(
            request
                .options
                .iter()
                .map(|option| option.value.as_str())
                .collect::<Vec<_>>(),
            ["Allow", "Deny"]
        );

        fake.send(ConversationCommand::Respond {
            request_id: request.id.clone(),
            answer: UserAnswer::PermissionAuto,
        })?;
        let events = fake.until(|event| matches!(event, ConversationEvent::UsageUpdated(_)))?;
        let tool = events
            .iter()
            .rev()
            .find_map(|event| match event {
                ConversationEvent::ToolUpdated(tool) if tool.complete => Some(tool.clone()),
                _ => None,
            })
            .context("completed tool")?;
        assert_eq!(tool.name, "bash");
        assert_eq!(tool.intent.as_deref(), Some("Check the build"));
        assert_eq!(
            tool.input,
            json!({"CommandLine":"cargo check","command":"cargo check"})
        );
        assert_eq!(tool.exit_code, Some(0));
        assert!(!tool.error);
        assert!(matches!(
            events.last(),
            Some(ConversationEvent::UsageUpdated(ConversationSpend {
                tokens: TokenSpend {
                    input: 150,
                    output: 10,
                    cache_read: Some(50),
                    cache_write: Some(0),
                    reasoning: Some(4),
                },
                coverage: SpendCoverage::Complete,
            }))
        ));

        let (_lifetime, cancelled) = async_channel::bounded::<()>(1);
        let attempt = Uuid::new_v4();
        fake.send(ConversationCommand::DeliverPeer(PeerDelivery {
            attempt,
            messages: vec![PeerMessage {
                reply_to: None,
                expect_reply: false,
                report: None,
                id: Uuid::new_v4(),
                sender: Uuid::new_v4(),
                sender_name: "Research".into(),
                space: Uuid::new_v4(),
                body: "The API moved".into(),
                origin: super::super::ContextOrigin::Peer,
            }],
            cancelled,
        }))?;
        let events = fake.until(|event| matches!(event, ConversationEvent::TurnSettled { .. }))?;
        let order: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                ConversationEvent::PeerDelivery {
                    attempt: id,
                    outcome: PeerDeliveryOutcome::Accepted,
                } if *id == attempt => Some("peer accepted"),
                ConversationEvent::PeerTurnStarted { .. } => Some("peer turn"),
                ConversationEvent::MessageUpdated(message) if message.role == "peer" => {
                    Some("peer shown")
                }
                ConversationEvent::MessageUpdated(message) if message.id == "step-3" => {
                    Some("reply")
                }
                ConversationEvent::TurnSettled {
                    request_id: id,
                    outcome: TurnOutcome::Completed,
                } if *id == request_id => Some("user turn settled"),
                ConversationEvent::TurnSettled { .. } => Some("other turn settled"),
                _ => None,
            })
            .collect();
        assert_eq!(
            order,
            ["peer accepted", "peer shown", "reply", "user turn settled"],
            "the replaced prompt's answer does not end the user's turn"
        );
        assert!(events.iter().any(|event| matches!(
            event,
            ConversationEvent::UsageUpdated(ConversationSpend {
                tokens: TokenSpend {
                    input: 170,
                    output: 15,
                    cache_read: Some(50),
                    cache_write: Some(0),
                    reasoning: Some(5),
                },
                coverage: SpendCoverage::Complete,
            })
        )));
        fake.until(ready)?;
        assert_eq!(
            fake.config_lines()?.last(),
            Some(&json!({"sessionId":"agy-session","configId":"mode","value":"auto"})),
            "switching to auto changes the session's own mode"
        );
        Ok(())
    }

    #[test]
    fn antigravity_replaces_a_never_prompted_session_and_names_the_sign_in_command() -> Result<()> {
        let fake = FakeAntigravity::open(Some("never-prompted"), None, false)?;
        let events = fake.until(ready)?;
        assert!(events.iter().any(|event| matches!(
            event,
            ConversationEvent::Notice { text, .. } if text.contains("Session not found")
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            ConversationEvent::Ready { session_ref, .. } if session_ref.contains("agy-session")
        )));

        let signed_out = FakeAntigravity::open(None, None, true)?;
        let events = signed_out.until(|event| matches!(event, ConversationEvent::Failed { .. }))?;
        let Some(ConversationEvent::Failed { message, .. }) = events.last() else {
            unreachable!()
        };
        assert!(
            message.contains("Authentication required") && message.contains("`agy login`"),
            "{message}"
        );
        Ok(())
    }

    #[test]
    fn antigravity_tools_show_as_drostje_cards_and_keep_their_native_arguments() {
        let mut write = ToolState::default();
        merge_tool(
            Agent::Antigravity,
            &mut write,
            &json!({"toolCallId":"c1","name":"write_file","status":"in_progress","kind":"edit",
                "title":"File ../x/hello.txt","locations":[{"path":"/repo/hello.txt"}],
                "rawInput":{"Content":"hi\n","Path":"/repo/hello.txt"}}),
        );
        assert_eq!(write.name, "write");
        assert_eq!(write.input["path"], "/repo/hello.txt");
        assert_eq!(write.input["Content"], "hi\n");
        assert_eq!(write.intent, None);
        merge_tool(
            Agent::Antigravity,
            &mut write,
            &json!({"toolCallId":"c1","name":"write_file","status":"failed","title":"File hello.txt"}),
        );
        assert_eq!(
            write.name, "write",
            "an update without a kind keeps the card"
        );
        assert!(write.complete() && write.error());

        let named = |name: &str, kind: &str| {
            let mut tool = ToolState::default();
            merge_tool(
                Agent::Antigravity,
                &mut tool,
                &json!({"toolCallId":"c","name":name,"kind":kind,"status":"completed",
                    "rawInput":{},"locations":[{"path":"/repo/a.rs"}],
                    "rawOutput":{"exit_code":-1}}),
            );
            tool
        };
        assert_eq!(named("edit_file", "edit").name, "edit");
        assert_eq!(named("read_file", "read").name, "read");
        assert_eq!(named("read_file", "read").input["path"], "/repo/a.rs");
        assert_eq!(
            named("mcp_drostje_show_artifact", "other").name,
            "mcp_drostje_show_artifact"
        );
        assert!(named("run_command", "execute").error(), "a non-zero exit");
        assert_eq!(named("", "search").name, "search");

        assert_eq!(
            parse_spend(
                &json!({"inputTokens":14617,"outputTokens":210,"cachedReadTokens":10342,
                "cachedWriteTokens":0,"thoughtTokens":129,"totalTokens":25169})
            ),
            Some(TokenSpend {
                input: 24_959,
                output: 210,
                cache_read: Some(10_342),
                cache_write: Some(0),
                reasoning: Some(129),
            }),
            "input counts cached tokens, as for the other harnesses"
        );
        assert_eq!(parse_spend(&json!({"inputTokens":4})), None);

        let (request, _) = permission_request(
            Agent::Antigravity,
            "p".into(),
            &json!({"toolCall":{"name":"mcp_drostje_network","kind":"other",
                "title":"Run mcp_drostje_network","rawInput":{"action":"members"}},
                "options":[{"optionId":"allow","name":"Allow","kind":"allow_once"}]}),
        );
        assert_eq!(
            request.title,
            "Allow Antigravity to use mcp_drostje_network?"
        );
        assert_eq!(request.text, r#"{"action":"members"}"#);
    }
}
