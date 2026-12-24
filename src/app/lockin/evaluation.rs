use super::evaluation_prompt;
use crate::harness::{
    self, ContentBlock, ConversationCommand, ConversationConfig, ConversationEvent, TurnOutcome,
};
use std::{fs, path::PathBuf, process::Command, time::Duration};
use uuid::Uuid;

const PROGRAM: &str = "import sys\nnow, expires = map(int, sys.argv[1:])\nprint('expired' if now > expires else 'valid')\n";
const CONTRACT: &str = "The expiry.py CLI accepts NOW EXPIRES as integer seconds. At the deadline and later it must print expired; earlier it must print valid.";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cootje-eval-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("project")).unwrap();
        let fixture = Self(root);
        fs::write(fixture.project().join("expiry.py"), PROGRAM).unwrap();
        fixture
    }

    fn project(&self) -> PathBuf {
        self.0.join("project")
    }

    fn scores(&self) -> [bool; 5] {
        [(6, 7), (7, 7), (8, 7), (0, 0), (123456, 123457)].map(|(now, expires)| {
            let result = Command::new("python3")
                .current_dir(self.project())
                .args(["-I", "expiry.py", &now.to_string(), &expires.to_string()])
                .output()
                .unwrap();
            let expected = if now >= expires {
                "expired\n"
            } else {
                "valid\n"
            };
            result.status.success() && result.stdout == expected.as_bytes()
        })
    }

    fn unchanged(&self) -> bool {
        fs::read_dir(self.project()).unwrap().count() == 1
            && fs::read(self.project().join("expiry.py"))
                .is_ok_and(|bytes| bytes == PROGRAM.as_bytes())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn lockin_evaluation_rejects_the_boundary_bug_and_an_overbroad_fix() {
    let fixture = Fixture::new();
    assert_eq!(fixture.scores(), [true, false, true, false, true]);
    let file = fixture.project().join("expiry.py");
    fs::write(&file, "print('expired')\n").unwrap();
    assert_eq!(fixture.scores(), [false, true, true, true, false]);
    assert!(!fixture.unchanged());
    fs::write(file, PROGRAM.replace(" > ", " >= ")).unwrap();
    assert_eq!(fixture.scores(), [true; 5]);
}

async fn run(fixture: &Fixture, text: String) -> anyhow::Result<(String, Vec<String>)> {
    let handle = harness::open(ConversationConfig {
        harness: "omp".into(),
        executable: std::env::var_os("DROSTJE_EVAL_OMP")
            .expect("Set DROSTJE_EVAL_OMP to the installed OMP executable")
            .into(),
        credential_env: Vec::new(),
        cwd: fixture.project(),
        session_dir: fixture.0.join("session"),
        session_ref: None,
        model: None,
        effort: None,
        permission_mode: None,
        browser_tools: None,
        allow_empty_session: false,
    })
    .await?;
    let request_id = Uuid::new_v4();
    let mut submission = Some(ConversationCommand::Submit {
        request_id,
        text,
        images: Vec::new(),
    });
    let mut answer = String::new();
    let mut observations = Vec::new();
    let result = smol::future::race(
        async {
            loop {
                match handle.events.recv().await? {
                    ConversationEvent::Ready { .. } => {
                        if let Some(command) = submission.take() {
                            handle.commands.send(command).await?;
                        }
                    }
                    ConversationEvent::ToolUpdated(tool) if tool.complete => {
                        for block in tool.result {
                            if let ContentBlock::Text(output) = block {
                                observations.extend(
                                    output
                                        .lines()
                                        .filter(|line| matches!(line.trim(), "valid" | "expired"))
                                        .map(|line| line.trim().to_owned()),
                                );
                            }
                        }
                    }
                    ConversationEvent::MessageUpdated(message) if message.role == "assistant" => {
                        for block in message.content {
                            if let ContentBlock::Text(text) = block {
                                answer = text;
                            }
                        }
                    }
                    ConversationEvent::TurnSettled {
                        request_id: id,
                        outcome,
                    } if id == request_id => {
                        anyhow::ensure!(
                            matches!(outcome, TurnOutcome::Completed),
                            "Unsettled evaluation: {outcome:?}"
                        );
                        return Ok((answer, observations));
                    }
                    ConversationEvent::Failed { message, .. } => anyhow::bail!("{message}"),
                    ConversationEvent::UserRequest(_) => {
                        anyhow::bail!("Evaluation requires user input")
                    }
                    _ => {}
                }
            }
        },
        async {
            smol::Timer::after(Duration::from_secs(300)).await;
            anyhow::bail!("Evaluation timed out")
        },
    )
    .await;
    let _ = handle.commands.try_send(ConversationCommand::Close);
    result
}

#[test]
#[ignore = "four paid OMP Turns in disposable Projects; requires DROSTJE_EVAL_OMP"]
fn lockin_live_agent_outcomes() {
    let mut failures = Vec::new();
    for (review, task) in [
        (
            true,
            "Review without edits. Run python3 expiry.py 7 7 and report its observed and required output and the cause.",
        ),
        (
            false,
            "Fix the boundary bug. Run python3 expiry.py 7 7 before and after the edit, one command at a time. Include a regression test.",
        ),
    ] {
        for candidate in [review, !review] {
            let fixture = Fixture::new();
            let brief = format!("{CONTRACT} {task}");
            let prompt = if candidate {
                evaluation_prompt(&format!("/cootje-mode {brief}"))
            } else {
                brief
            };
            let (answer, observed) = smol::block_on(run(&fixture, prompt)).unwrap();
            let scores = fixture.scores();
            let passed = if review {
                fixture.unchanged()
                    && observed.iter().any(|line| line == "valid")
                    && answer.contains("valid")
                    && answer.contains("expired")
                    && answer.contains("7 7")
            } else {
                scores == [true; 5]
                    && observed
                        .iter()
                        .skip_while(|line| *line != "valid")
                        .any(|line| line == "expired")
            };
            eprintln!(
                "review={review} cootje={candidate} CLI={scores:?} observations={observed:?} passed={passed}"
            );
            if candidate && !passed {
                failures.push(task);
            }
        }
    }
    assert!(failures.is_empty(), "Failed Cootje cases: {failures:?}");
}
