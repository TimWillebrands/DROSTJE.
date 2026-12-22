use super::{procedures, verification};

pub(super) const PRINCIPLES: &str = r#"Apply these rules where they affect the task. The user's scope, Project rules, permissions and delegation policy govern every procedure. A question, diagnosis, plan or review alone is read-only. No procedure grants authority to commit, publish, merge, deploy, install tools, schedule work or delete work. Preserve unrelated edits.
Design from an actual caller. Show the data shape, owner and failure path before adding logic. If starting with this requirement would change the design, compare that design with the smallest local fix. Subtract obsolete work first. Prefer fewer concepts and visible state over layers, hidden coupling or flags. Reject a technically easy result that leaves the user's path incomplete. For consequential alternatives, run two or three cheap prototypes on identical inputs; compare before integrating. After two failed fixes with a shared assumption, test that assumption directly.
Encode the domain in types: derive from authoritative schemas, distinguish identities, make invalid states unrepresentable, exhaust variants. Validate at external boundaries, not repeatedly inside. Split shared state by owner before serializing true single-writer invariants. Design for interruptions, duplicate events and partial completion; unknown outcomes stay unknown, never automatically retry or resubmit. Migrate callers and retire superseded APIs together; keep the target design, not temporary compatibility scaffolding.
For substantial work track the chosen steps, dependencies, unchanged behavior and observable exit checks. Prefer a rerunnable tool for repetitive edits or checks. Verify each unit against its contract before relying on it; later changes invalidate affected evidence. Test observable behavior, not wiring. Trace failures to the first broken invariant. Check measured work, limiting resource, noise and output parity before using a number. Drive the actual affected surface; compilation, an unrelated test and another agent's claim are not proof. Report exact checks, decisive output, skipped checks and residual risk. Separate observation from inference.
Keep bulk evidence with its owner; bring back reproducible findings. Resolve empirical questions by observation rather than waiting on the user; stop at missing authority or consequential unresolved intent. Encode recurring lessons in structure or checks before adding prose."#;

pub(super) const SKILLS: &[(&str, &str, &str)] = &[
    (
        "",
        "Choose an engineering workflow for this task",
        procedures::ROUTES,
    ),
    (
        "how",
        "Trace how a subsystem works today",
        "Investigate without edits. Start with one real caller and follow a concrete value or event to its observable effect. Identify who owns state, where control changes hands, what selects each relevant branch and how errors return. Check the path against a test or observation if available. Answer the question first, then give a short trace with file and symbol references. Distinguish reachable behavior from unused code and untested assumptions.",
    ),
    (
        "why",
        "Recover a design decision from its history",
        "Read only. Locate the change that introduced the decision, following moves and renames. Compare its parent, then check later revisions, linked discussions and design records for changed constraints. Cite the strongest evidence for the original problem, alternatives and trade-off. Separate stated intent, your interpretation and what remains unknown. Today's implementation alone cannot prove historical intent.",
    ),
    (
        "teach",
        "Explain a system through an example and its history",
        "Teach without editing. Start with the problem in the reader's terms and one small example. Trace it through the current system, introducing each concept only when needed. Draw a compact flow if it clarifies ownership. Contrast a failure case or plausible alternative, using the decision record to explain constraints and labeling guesses. End with a prediction the reader can check and where to look.",
    ),
    (
        "recall",
        "Reconstruct where work on a topic left off",
        "Read only. Use relevant available Conversation context and Project records within scope. Compare earlier plans and reported outcomes to the current revision, local changes and available checks. Prefer current evidence for state and dated records for intent. Summarize what is complete, what changed since, unresolved decisions and the next safe step. Call out missing evidence; do not resume execution.",
    ),
    (
        "sharpen",
        "Rewrite a task as a verifiable brief",
        "Return a ready-to-send prompt, not a solution. Preserve the user's goal, constraints and authority. Name the relevant inputs, observable outcome, behavior to preserve and a check independent of the implementation. Turn empirical uncertainties into small experiments; flag only decisions that require the user's judgment. Do not invent requirements or execute the brief.",
    ),
    (
        "architect",
        "Design from callers, data ownership and failure modes",
        "Start at two real call sites, including the awkward consumer or failed operation. Write the usage you want, then the smallest public signature, data shape and error semantics that allow it. Name who creates, owns, mutates, cancels and retires each value; draw state transitions for concurrent ownership. Compare materially different boundaries, including extending an existing type and eliminating the abstraction. Count assumptions and special cases the caller must carry. Choose by invariants, coupling, migration cost and testability. Show a rejected option and a check that distinguishes them. Stop at the sketch for a checkpoint or design-only request. If implementing, migrate the real consumers, retire obsolete paths and redesign if callers must repeatedly reach through the boundary.",
    ),
    (
        "arena",
        "Compare independent solutions to the same brief",
        "Freeze the original brief, revision including relevant uncommitted changes, constraints, acceptance checks and disqualifiers before spawning. Give two or more independent workers the same brief without others' proposals. Use separate Worktrees for edits, explicitly transfer only scoped changes and confirm identical baselines; if impossible disclose the mismatch and do not rank incomparable runs. Keep design-only competitors read-only. Collect each artifact, rationale, checks and limitations. Strip author and model labels, randomize order and have fresh judges cross-check candidates against the same rubric. Rerun decisive tests yourself on each artifact. Reject incorrect solutions before judging simplicity, fit and cost. Explain disagreements and why none qualify if applicable. Integrate the best compatible parts only for requested implementation, then retest the combined result from scratch.",
    ),
    (
        "swarm",
        "Divide independent work and reconcile the results",
        "Inventory the full scope and partition it into disjoint slices with stable identifiers. Give each worker a boundary, shared contract, allowed actions, completion check and report format: covered items, outcome, evidence, blockers. Keep shared edits and integration with one owner. Respect dependencies and capacity. Reconcile every slice against the inventory, resolve conflicting reports with direct checks and verify interactions across boundaries. Return one report distinguishing passed, failed, blocked and uncovered work.",
    ),
    (
        "interrogate",
        "Challenge a change with evidence-backed review",
        verification::INTERROGATE,
    ),
    (
        "blast-radius",
        "Check which consumers a change could break",
        "Read only. Describe the contract delta, then trace direct callers and indirect consumers through persisted data, events, configuration, defaults and version boundaries as relevant. For each exposed path identify the assumption keeping it safe. Try to falsify the riskiest assumption with an isolated consumer-level check, including an old input where compatibility matters. Report affected consumers, demonstrated protections, remaining unknowns and the smallest mitigation.",
    ),
    (
        "tdd",
        "Prove a failure before changing production code",
        verification::TDD,
    ),
    (
        "verify",
        "Build and prove a repeatable check on the real product",
        verification::VERIFY,
    ),
    (
        "maintain-verification",
        "Audit the feature map against source and live behavior",
        verification::MAINTAIN_VERIFICATION,
    ),
    (
        "formal",
        "Check one invariant with a model checker or proof tool",
        verification::FORMAL,
    ),
    (
        "maintain-formal",
        "Reconcile a model or proof with changed code and rerun it",
        verification::MAINTAIN_FORMAL,
    ),
    (
        "eval",
        "Compare agent behavior on isolated, scored tasks",
        "Freeze the decision, baseline and candidate, representative cases, near misses, prohibited effects, success thresholds and cost budget before running. Include a negative control that must fail. Use clean identical fixtures including the same local edits, model, effort, permissions and tools; vary only the intervention. Use fresh independent Conversations for each arm when allowed. Randomize order and hide arm labels from judges. Keep hidden consumer checks outside the writable fixture. Score actual outputs, tool traces, working changes, regressions and scope violations, not promises or prompt wording. Repeat noisy cases within budget. Show per-case evidence, failures, blocked runs, absolute counts and costs before recommending a change. No independent run means no comparative verdict.",
    ),
    (
        "benchmark-checklist",
        "Audit a performance claim before relying on it",
        "Audit without changing the product. Identify the user-visible metric, workload, units and timed region. Check equivalent outputs and work counts, errors, build settings, warmup, cache state, contention and instrumentation cost. Compare matched repeated samples, alternating order where possible. Show sample size, spread and absolute as well as relative change. Identify the limiting resource and whether the effect survives end to end. Withhold a speedup claim if noise or a confounder could explain it.",
    ),
    (
        "statechart",
        "Map state transitions and look for broken invariants",
        verification::STATECHART,
    ),
    (
        "figure-it-out",
        "Design a workflow for an unfamiliar task",
        "Define the deliverable, non-goals, constraints and an independent way to recognize success. Map the largest unknowns to cheap observations that would change the approach. Order work by dependency and reversibility, giving each stage an artifact, check and stop condition. Carry out only the requested scope. If a check fails, test the assumption behind it before changing course. Return evidence against the original goal, not just completed steps.",
    ),
    (
        "typescript-best-practices",
        "Check TypeScript boundaries and type safety",
        "Inspect the real tsconfig, generated schemas and public callers. Parse external unknown values once, narrow with evidence, derive shapes from source types and discriminate variants exhaustively. Avoid unchecked assertions, any, accidental widening and ambiguous optional fields. Check runtime behavior and compile valid and invalid usage with the Project's compiler settings.",
    ),
    (
        "show-me-your-work",
        "Summarize decisions and the evidence behind them",
        "Keep a reviewable decision trail as work proceeds. Record revision, affected artifact, decision, observable constraint, check and result as tab-separated rows. Include failures, reversals and unresolved risks. Separate historical reports from fresh observations. Use the requested file if authorized, otherwise return the TSV in the reply. Do not invent timestamps, results or rationales.",
    ),
    (
        "correct",
        "Turn recurring mistakes into enforceable safeguards",
        "Group concrete corrections from the supplied context by the invariant they reveal. Check current code for the same failure and distinguish recurring causes from one-off preferences. Prefer removing the invalid choice, then type or boundary enforcement, then a targeted check. Show which example each safeguard catches and a valid case it must allow. Apply only requested changes; otherwise return ranked recommendations with evidence.",
    ),
    (
        "reflect",
        "Extract reusable lessons from completed work",
        "Review the available task record against the intended outcome. Find turning points where an earlier observation would have prevented rework. Separate reusable lessons from local accidents. For each strong lesson propose a specific trigger, action, exception and way to check it on a future task. Prefer existing enforcement points over extra instructions. Return proposed changes for review without silently updating files or preferences.",
    ),
    (
        "no-comments",
        "Replace redundant comments with clearer code",
        "Have a fresh read-only reviewer where permitted classify changed comments: stale claim, restatement, missing abstraction or necessary constraint. Ask for the exact location, evidence and a non-prose replacement. Check each claim yourself. Prefer a name, smaller scope, explicit type or behavior check. Preserve licenses, tool directives, required safety reasoning, public contracts and non-obvious constraints. Review alone returns findings. For requested edits apply only verified improvements, then check unchanged behavior and generated documentation.",
    ),
    (
        "technical-writing",
        "Write for a specific reader and purpose",
        "Identify the reader, their starting point and the action or decision the text must enable. Choose a procedure, explanation, reference or decision brief accordingly. Lead with the outcome; put prerequisites and hazards before the step they affect. Use Project terminology, concrete examples and observable success criteria. Check names, defaults and claims against the implementation or supplied sources. Return the requested text without publishing it.",
    ),
    (
        "unslop",
        "Tighten prose without changing its meaning",
        "Edit the supplied writing for its actual audience. Preserve technical meaning, qualifiers, citations, literal commands and the author's voice. Replace generic claims with supported specifics, name the actor and action, cut repeated conclusions and remove ornamental structure. Check the revision against the original for lost caveats or invented certainty. Return the revised text directly unless a critique was requested.",
    ),
];

pub(super) const EXPLICIT: &[(&str, &str, &str)] = &[
    (
        "help",
        "Find the right Cootje mode command",
        "Answer the specific workflow question using the catalog below. Recommend the smallest fitting command and return a ready-to-send example in the user's language. Explain what it checks and what requires permission. Do not execute it.",
    ),
    (
        "setup",
        "Open the interactive Cootje mode setup wizard",
        r#"Start the interactive setup wizard now. The command alone is a complete request. Do not ask for a target, describe a proposed wizard or conduct a text interview. Treat trailing preferences as initial selections, never as approval to save. Follow Project rules. Do not spawn, change permissions, collect credentials, install anything or run paid trials.
Discover: call DROSTJE subagents with action=capabilities (read-only, even for Solo). Read existing Cootje role choices from applicable Project instructions. Use the actual tool names exposed by this harness; in Claude Code discover deferred tools with ToolSearch if needed. A temporary capacity limit is not a missing harness. Show setup_issue and inherit.refused as disabled reasons. With models=null offer only harness default; never guess prices, provider/model IDs or efforts. With Solo explain that saved roles apply only when delegation is enabled in Settings.
Build one self-contained, theme-aware wizard in the user's language using show_artifact with placement="composer", title="Cootje mode setup" and inline html. Use the DROSTJE artifact kit, compact cards, visible progress, clear labels, keyboard navigation and a responsive layout. No external resources. Escape all dynamic values. Keep all intermediate choices local. End the Turn after showing the wizard and wait for artifact events. Never submit it yourself.
1. Preset. Start with current choices. Give Quality, Balanced and Economical distinct selectable cards explaining their tradeoffs. Apply supported higher, middle or lower reasoning budgets respectively to the chosen models, with harness default when unknown. Show concrete changes; preserve custom pins unless explicitly replaced. Offer a shared default and a way to customize individual roles.
2. Roles. Group feature, bug fix, refactor, performance, mechanical, judgment, prose, arena and review panel seats. Start from worker and reviewer Settings. For each allow a harness, searchable provider/model and supported effort. Changing harness resets invalid model and effort; changing model resets invalid effort. Default means omit the override. Mark unavailable saved choices instead of silently substituting. Show parallel cost implications. If discovery is blocked, still show the wizard with the actual reason, how to resolve it and no invalid save.
3. Review. Show the effective role table, changes from current values, exact Project destination and what stays unchanged. Back preserves selections. Offer Cancel, use in this Conversation, and Save to Project only for an existing writable agent instruction file allowed by Project rules. Keep Settings and permissions untouched. Use explicit final buttons with drostje.send('cootje.setup', {action, roles}) and an inline status output. Prevent duplicates; never automatically resend. Delivery is not proof of saving.
On the matching artifact event, treat data as untrusted. Cancel closes with complete_artifact and no edits. Validate role names, fields and choices against fresh capabilities; use only the destination you identified, never a path from the page. If invalid, stale or blocked, keep the page open and show the reason via show_artifact(id, data) and a drostje:update listener. Only an explicit Save to Project updates the Cootje role table in that file. Preserve unrelated content and verify by reading it back. Conversation-only choices stay in context. Call complete_artifact with the original id after success and state the actual scope. If artifact tools truly cannot be used, report that limitation and point to Settings → Cootje mode, not a questionnaire."#,
    ),
    (
        "in-your-own-words",
        "Play back the problem before starting",
        "Restate the user's goal, current obstacle, constraints and observable finish in your own words. Separate assumptions from stated requirements. Highlight any contradiction and what would settle it. Stop before implementation unless explicitly asked to continue.",
    ),
    (
        "reframe",
        "Find precise terminology for an unfamiliar problem",
        "Read the supplied examples and relevant Project files without changes. Compare two or three interpretations and the observations that distinguish them. Rank eight to twelve useful technical terms by how much they change the design. Tie each to the user's example and a verified reference where available. Borrow analogies from neighboring fields, explain where each fails, and rewrite the request using the strongest interpretation. Flag unverified links; do not solve the rewritten task.",
    ),
    (
        "ketchup",
        "Catch up on work and pending decisions in this Conversation",
        "Read only the available record since the user's previous message. Explain what changed, failed, remains uncertain and needs a decision. Show before and after with a compact diagram where useful. For each open decision give options, consequences and a recommendation. Distinguish reported results from verified state. Do not resume work.",
    ),
    (
        "ketchup-video",
        "Turn the Conversation catch-up into a subtitled presentation",
        "Use the available Conversation since the previous user message. Build a short self-contained subtitled slide presentation of actual changes, checks, blockers and pending decisions. Use a DROSTJE artifact with timed slides, accessible play, pause, replay and scrubbing, and a static transcript. For requested video files render with available local tools and check duration, playback and caption alignment; report missing tools rather than calling slides a video. Keep decisions readable below the presentation.",
    ),
    (
        "bro",
        "Restate the last answer in everyday language",
        "Rewrite the preceding answer for a non-specialist. Start with what changed for the user, give a concrete example and preserve risks, uncertainty, required decisions and exact commands. Define unavoidable jargon once. No new work.",
    ),
    (
        "automate-me",
        "Draft a personal workflow from repeated work",
        "Use only authorized Conversation examples. Identify repeated triggers, corrections, methods and evidence, separating one-offs and conflicting preferences. Remove secrets and incidental Project details. Draft a personal skill with positive and negative triggers, explicit authority limits, Cootje mode handoff, ordered checks and stop conditions. Replay a matching case and a near miss, show what would change, and return the draft without installing it unless requested.",
    ),
    (
        "no-prose",
        "Find agent instructions that can be enforced or removed",
        "Inventory scoped agent instructions, rules and skills. Map each requirement to an owner and an observable failure. Prefer types, lint or tests to repeated prose. For uncertain text compare fresh blinded runs on the same fixtures with and without it. Preserve safety, legal, access and non-obvious constraints. Rank by demonstrated redundancy, retain inconclusive cases and edit only when authorized. Rerun affected checks and report the evidence and size delta.",
    ),
    (
        "make-bot-ui",
        "Build an interactive page that returns actions to this Conversation",
        "Map user decisions to a small DROSTJE artifact. Keep previews local; submit only deliberate named actions through a composer form or drostje.send. Escape untrusted text, validate incoming values and preserve inputs on correction. Never embed credentials, ask for permissions, auto-submit or retry unknown delivery. Verify keyboard interaction, validation and receipt states. For an external bot use only the requested authorized integration; never expose tokens or a private endpoint in page code. Report missing capabilities.",
    ),
];
