# DROSTJE.

Desktop app (Rust 2024, GPUI through `gpui-kit`; a Cargo workspace whose domain seams are crates under `crates/`, see `CODING_STANDARDS.md` › Layering) that drives local coding agents, edits prompts in embedded Neovim and launches Compliance Software Factory runs. Code, comments, commits, docs and UI strings are English; `README.md` is Dutch and written for users.

## Done means

- `cargo check --all-targets` and `cargo test` pass for the whole workspace (both cover every crate). `cargo test` makes no provider calls, so run it freely.
- For a test run another agent can diagnose, use `python3 tools/feedback/suite.py` from the root (optional `-p PACKAGE --lib --exact TEST`). It runs Cargo and records a worktree-local report. Read it with MCP `run_summary` or `python3 tools/feedback/evidence.py run_summary RUN_ID`.
- `rustfmt --edition 2024 <files>` on the files you touched only (`cargo fmt -- <files>` reformats whole packages); the tree often holds other people's work in progress.
- `cargo clippy --all-targets` shows no warning your change introduced.
- No comments and no new Markdown: `cargo test` runs `crates/lint`, which rejects any comment except `// SAFETY:` above `unsafe` and any `.md` file outside its list. Say it in a name, type, test, `expect` message or error instead; report results in the conversation, not in files.
- Every visible control does real work. Mock conversations, fake rows, placeholder data and simulated providers are never acceptable, not even temporarily.
- New behaviour has a test at the lowest layer that proves it; a deterministic bug gets its failing test before the fix.
- A UI change renders each new state (empty, loading, error, disabled with reason) and was driven from the keyboard in a test. "Compiles" and "looks right" are not proof.

## Invariants that break silently

- GPUI is reached only through the `gpui_kit` facade; `gpui`, `gpui-component`, `gpui-base` and Zed crates stay out of `Cargo.toml`, and `gpui-kit` stays pinned to one git `rev` with `version = "=…"`, the same in the root, `crates/ghostty-terminal` and `mobile/`. Look up APIs in the pinned source under `~/.cargo/git/checkouts/gpui-kit-*/fbc3ebf/crates/component/src` and `crates/base/src`.
- Only `crates/harness/src/omp.rs` knows OMP wire fields; only `crates/factory/src/launch.rs` builds Factory argv.
- Child processes get separated argv, never a shell string, and never `--yolo`, `--ignore-capacity`, `--clean` or `--tui`.
- `unsafe` lives only in `crates/platform` or a transport module (`crates/ghostty-terminal` FFI), each block with a `// SAFETY:` comment; callers use its safe wrappers (`platform::new_session`, `kill_process_group`, …).
- Process, file and network I/O run on background executors, never in `render` or on the GPUI thread; results carry a revision or identity so stale ones are dropped.
- An unknown outcome stays `Unknown`. Exit 0 without a terminal event is not success, and nothing auto-retries, auto-resends or auto-submits, including after a crash or reconnect.
- Editor buffers stay out of project files and raw keys are never replayed; submitting needs a committed Draft revision.
- A `null` model means the harness default; leave it `null` rather than filling in a name.
- Each command is one `Action` whose label and disabled reason live in `src/ui/commands.rs`; palette, menu, button and key binding all dispatch that Action.
- The app shows missing or unauthenticated tools as setup issues in Settings and leaves installing, upgrading and logging in to the user.
- Add or upgrade crates only when the user asks, with `cargo add`, and commit `Cargo.lock`.

## Read first

- Changing anything under `src/ui/`: read `docs/agents/ui.md` and use the `gpui-kit-ui` skill (`.agents/skills/gpui-kit-ui/`, including `scripts/audit.sh`).
- Writing or reviewing Rust: follow `CODING_STANDARDS.md` (layering, errors, naming, test layers).
- Naming anything a user sees: use the terms in `CONTEXT.md`.
- Running `#[ignore]` window tests (`--features runtime-qa`): they need `DROSTJE_RUNTIME_FIXTURE`; `README.md` › Ontwikkelen has the throwaway-repo recipe. Tests only ever touch `mktemp -d` fixtures, never the user's repositories.

Keep this file short: add a line only when an agent can't find the fact by looking and every session needs it. Everything else goes behind a pointer above or into a check.

## Agent skills

### Issue tracker

GitHub Issues on `TimWillebrands/DROSTJE.` via `gh` (pass `-R TimWillebrands/DROSTJE.` if it asks); "publish to the issue tracker" means `gh issue create`. The Azure DevOps remote is a code mirror only: never file or read work items there. PRs are a triage surface too; for external ones keep `authorAssociation` `CONTRIBUTOR`, `FIRST_TIME_CONTRIBUTOR` or `NONE`. Issues and PRs share one number space.

### Triage labels

`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`, used as named.

### Domain docs

Single-context: `CONTEXT.md` is the glossary and binds UI strings, docs and code names. ADRs go in `docs/adr/NNNN-title.md`, created only when the user settles a decision; read the ones that touch your area and say so when your work contradicts one.
