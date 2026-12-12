#[cfg(not(target_os = "macos"))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("The offscreen desktop interaction probe requires macOS")
}

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    if drostje::browser::serve_content_process() {
        return Ok(());
    }
    anyhow::ensure!(
        std::env::args().skip(1).eq(["--live"]),
        "Run tools/feedback/interaction.py with --live to send a provider turn"
    );
    macos::run()
}

#[cfg(target_os = "macos")]
mod macos {
    use anyhow::{Context as _, Result, ensure};
    use drostje::{
        app::{AppState, Bootstrap, ConversationSession},
        browser_tools::BrowserToolServer,
        harness::{ContentBlock, ConversationState},
        model::{DraftKey, ModelKey, Project, ThreadId},
        platform,
        store::Store,
        ui::{
            commands, theme,
            workspace::{Workspace, WorkspaceRoot},
        },
    };
    use gpui_kit::{assets::AllAssets, component::Root, test::TestWindowExt, *};
    use serde::Deserialize;
    use serde_json::{Value, json};
    use std::{
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
        sync::Arc,
        time::{Duration, Instant},
    };
    use uuid::Uuid;

    #[derive(Deserialize)]
    struct Request {
        case: String,
        prompt: String,
        model: Option<String>,
        effort: Option<String>,
        read_only: bool,
    }

    fn bootstrap(root: &Path) -> Result<(Bootstrap, Uuid)> {
        let data_dir = root.join("data");
        ensure!(
            platform::data_dir()? == data_dir,
            "Use a separate data directory for each case"
        );
        fs::create_dir(&data_dir).context("The probe requires a fresh data directory")?;
        let project = Project {
            id: Uuid::new_v4(),
            name: "Interaction QA".into(),
            root: root.join("target-repo"),
            archived: false,
            defaults: Default::default(),
        };
        let id = project.id;
        let repo = platform::inspect_repository(&project.root)?;
        let store = Store::open(data_dir.clone())?;
        let snapshot = smol::block_on(async {
            store.save_project(project).await?;
            store
                .set_setting("factory_data_root".into(), json!(root.join("factory")))
                .await?;
            store.snapshot().await
        })?;
        let bootstrap = Bootstrap {
            data_dir,
            store,
            snapshot,
            diagnostics: BTreeMap::new(),
            repositories: BTreeMap::from([(id, Ok(repo))]),
            browser_tools: Some(BrowserToolServer::start()?),
        };
        Ok((bootstrap, id))
    }

    fn pump(cx: &mut HeadlessAppContext, window: WindowHandle<Root>) -> Result<()> {
        cx.advance_clock(Duration::from_millis(40));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, cx| w.render_frame(cx))?;
        std::thread::sleep(Duration::from_millis(25));
        Ok(())
    }

    fn messages(session: &ConversationSession) -> impl Iterator<Item = Value> + '_ {
        session
            .messages
            .iter()
            .filter(|m| m.role == "assistant")
            .flat_map(|m| &m.content)
            .filter_map(|block| match block {
                ContentBlock::Text(text) => {
                    (!text.trim().is_empty()).then(|| json!({"text": text}))
                }
                ContentBlock::ToolCall { name, input, .. } => {
                    Some(json!({"tool": name, "input": input}))
                }
                ContentBlock::Thinking(_)
                | ContentBlock::Image(_)
                | ContentBlock::ImageError(_)
                | ContentBlock::PeerMessage(_) => None,
            })
    }

    fn report(state: &AppState, id: ThreadId) -> Value {
        let session = &state.conversations[&id];
        let messages: Vec<_> = messages(session).collect();
        let thread = id.to_string();
        let pages: Vec<_> = state
            .snapshot
            .settings
            .get("browser_sessions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|page| page["artifact"].is_string() && page["thread"] == thread)
            .collect();
        let errors: Vec<_> = session
            .tools
            .values()
            .filter(|tool| tool.error)
            .map(|tool| json!({"name": tool.name, "result": tool.result}))
            .collect();
        let requests: Vec<_> = session.requests.values().map(|r| &r.title).collect();
        json!({
            "model": session.model, "state": session.state, "outcome": session.outcome,
            "spend": session.spend, "error": session.error, "requests": requests,
            "messages": messages, "errors": errors, "pages": pages,
            "editor_error": state.editor_error, "submit_reason": state.submit_reason(id),
        })
    }

    fn measure(
        cx: &mut HeadlessAppContext,
        window: WindowHandle<Root>,
        state: &Entity<AppState>,
        id: ThreadId,
        prompt: &str,
    ) -> Result<Value> {
        let key = DraftKey::Thread(id);
        let opened = Instant::now();
        let mut submitted: Option<Instant> = None;
        let mut first_ms = None;
        let stop = loop {
            pump(cx, window)?;
            let (stop, ready) = state.read_with(cx, |app, _| -> Result<_> {
                let session = app.conversations.get(&id).context("Conversation closed")?;
                if let Some(start) = submitted
                    && first_ms.is_none()
                    && messages(session).next().is_some()
                {
                    first_ms = Some(start.elapsed().as_millis());
                }
                let stop = if !session.requests.is_empty() {
                    Some("waiting")
                } else if session.error.is_some()
                    || app.editor_error.is_some()
                    || app.storage_error.is_some()
                    || matches!(
                        session.state,
                        ConversationState::Failed | ConversationState::Disconnected
                    )
                {
                    Some("error")
                } else if submitted.is_some() && session.outcome.is_some() {
                    Some("settled")
                } else if submitted.is_some_and(|start| start.elapsed() >= Duration::from_secs(120))
                {
                    Some("turn timeout")
                } else if submitted.is_none() && opened.elapsed() >= Duration::from_secs(45) {
                    Some("startup timeout")
                } else {
                    None
                };
                let ready = if submitted.is_none()
                    && app.submit_reason(id).is_none()
                    && let Some(draft) = app.drafts.get(&key)
                    && draft.text == prompt
                {
                    Some((
                        app.editor.clone().context("Neovim is unavailable")?,
                        draft.revision(),
                    ))
                } else {
                    None
                };
                Ok((stop, ready))
            })?;
            if let Some(reason) = stop {
                break reason;
            }
            if let Some((editor, revision)) = ready {
                let snapshot = smol::block_on(editor.snapshot(key.clone()))?;
                ensure!(
                    snapshot.revision() == revision && snapshot.text == prompt,
                    "Neovim and the committed Draft differ"
                );
                submitted = Some(Instant::now());
                state.update(cx, |app, cx| app.submit_snapshot(id, snapshot, cx));
            }
        };
        let elapsed_ms = submitted.map(|start| start.elapsed().as_millis());
        let stopped = Instant::now();
        let mut result = state.read_with(cx, |app, _| report(app, id));
        result["stop"] = json!(stop);
        result["first_ms"] = json!(first_ms);
        result["elapsed_ms"] = json!(elapsed_ms);
        while stopped.elapsed() < Duration::from_secs(2) {
            pump(cx, window)?;
        }
        Ok(result)
    }

    pub fn run() -> Result<()> {
        let root =
            PathBuf::from(std::env::var_os("DROSTJE_RUNTIME_FIXTURE").context("Missing fixture")?);
        let request: Request = serde_json::from_slice(&fs::read(root.join("request.json"))?)?;
        let (bootstrap, project) = bootstrap(&root)?;
        let mut cx = HeadlessAppContext::with_platform(
            gpui_kit::platform::current_platform(true).text_system(),
            Arc::new(AllAssets),
            gpui_kit::platform::current_headless_renderer,
        );
        cx.allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::initialize(None, None, cx);
            commands::bind_keys(cx);
        });
        let state = cx.new(|cx| AppState::new(bootstrap, cx));
        let id = state.update(&mut cx, |app, _| -> Result<_> {
            app.select_project(project);
            app.new_conversation("codex")?;
            let mut thread = app.thread().context("Missing Conversation")?.clone();
            thread.title = format!("Interaction QA / {}", request.case);
            thread.model = request.model.map(|id| ModelKey {
                provider: "openai".into(),
                id,
            });
            thread.permission_mode = request.read_only.then(|| "read-only".into());
            thread.effort = request.effort;
            thread.draft = request.prompt.clone();
            let id = thread.id;
            app.save_thread(thread);
            app.ensure_conversation(id);
            Ok(id)
        })?;
        let window = cx.open_window(size(px(1240.), px(860.)), |window, cx| {
            let view = cx.new(|cx| Workspace::new(state.clone(), window, cx));
            let root = cx.new(|_| WorkspaceRoot::new(view));
            cx.new(|cx| Root::new(root, window, cx))
        })?;
        let result = measure(&mut cx, window, &state, id, &request.prompt);
        let screenshot = cx.capture_screenshot(window.into());
        state.update(&mut cx, |app, cx| app.begin_shutdown(false, cx));
        let closing = Instant::now();
        while state.read_with(&cx, |app, _| {
            !app.shutdown_complete && app.shutdown_error.is_none()
        }) && closing.elapsed() < Duration::from_secs(10)
        {
            cx.advance_clock(Duration::from_millis(40));
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::write(
            root.join("report.json"),
            serde_json::to_vec_pretty(&result?)?,
        )?;
        screenshot?.save(root.join("window.png"))?;
        let (done, error) = state.read_with(&cx, |app, _| {
            (app.shutdown_complete, app.shutdown_error.clone())
        });
        ensure!(done, "Shutdown did not finish: {error:?}");
        Ok(())
    }
}
