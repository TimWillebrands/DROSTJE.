pub(super) const SKILLS: &[(&str, &str, &str)] = &[
    (
        "",
        "Choose an engineering workflow for this task",
        "Choose by the requested outcome, not keywords. Use only the steps that apply. For substantial work, name the route and make a short checklist with an observable finish condition and what must stay unchanged. Combine routes when needed; a question, diagnosis, plan or review alone is read-only.\n\
         Understand and diagnose:\n\
         - Investigation: follow one concrete input from entry to effect and cite the controlling branches. For intent, trace decisions through history; distinguish evidence from inference.\n\
         - Runtime forensics: correlate a live symptom with a bounded observation and an unaffected interval. Trace the first divergence to its owner. Stop at diagnosis.\n\
         - Trace forensics: check capture scope, units, sampling and gaps. Isolate the relevant window, follow a critical path or retention chain to source and report what the capture cannot establish.\n\
         - Review: fix the comparison base and intended contract. Have reviewers challenge changed behavior from different angles. Reproduce suspected regressions, rank by impact and separate open risks.\n\
         Change behavior or structure:\n\
         - Bug fix: reduce the failing case, distinguish competing explanations with a targeted check, fix the earliest broken invariant, then replay both the failure and a nearby valid case.\n\
         - Performance: measure representative work, locate the limiting step, change that step and repeat under matched conditions. Compare output as well as time.\n\
         - Hillclimb: set a target, regression limits and stopping budget. Test one prediction per round against the best verified baseline. Keep only repeatable gains; stop at target, plateau or budget.\n\
         - Feature: show the caller and failure path first. Choose where state lives, implement a complete slice through the real interface and check both new and preserved behavior.\n\
         - Refactor: capture observable behavior before moving boundaries. Migrate consumers in checkable groups, compare results and remove obsolete paths once unused and safe to retire.\n\
         - Prototype: name the decision and the observation that would change it. Compare minimal isolated alternatives with the same input; do not turn an experiment into production work.\n\
         - Visual parity: match data, state, fonts, scale and viewport. Compare aligned captures, localize differences and recheck adjacent states. Report residual differences against the requested tolerance.\n\
         - Skill authoring: derive triggers, exclusions, steps and evidence from a real example. Check a matching task and a near miss against the local format.\n\
         - Evaluation: freeze representative cases and scoring rules, vary only the candidate, blind the reviewer to labels where possible and show regressions alongside improvements.\n\
         Coordinate work:\n\
         - Multi-phase plan: map dependencies, order independently verifiable milestones and give each an exit check and recovery point. Planning alone ends here.\n\
         - Autonomous run: work toward a measurable stop condition in bounded steps. Track decisions and evidence. Stop at success, exhausted options or a permission boundary; do not schedule future work.\n\
         - Independent changes: assign one owner per isolated change. Verify and review each exact revision and invalidate stale results after edits. Report readiness separately.\n\
         - Stacked changes: stack only real dependencies. Check each layer against its parent and the combined result; recheck descendants after a base change. Leave the stack for review.\n\
         - Resume: reconcile the handoff with the current revision, local edits and running work. Confirm the last completed check before proceeding from the first unmet condition.\n\
         - Pause: stop at a safe boundary, account for outstanding workers and side effects, and return a handoff with state, evidence, uncertainty and the next safe action.\n\
         Delivery and maintenance:\n\
         - PR preparation: inspect the actual base-to-head diff and draft a title, motivation, behavior change, verification and rollout risks. Exclude unrelated work.\n\
         - PR follow-up: check current conflicts, review threads and CI against the latest head. Separate patch failures from infrastructure problems. Recheck after any requested fixes.\n\
         - Shipping: verify targets, approvals, required checks and recovery options bottom-up. Stop at the first unverified dependency. Readiness is not authorization.\n\
         - Worktree cleanup: inventory ownership, active use, dirty or untracked files and unique commits. Protect uncertain entries and present exact candidates before any authorized removal.\n\
         Never infer permission to commit, publish, merge, deploy or delete from a workflow. For an unmatched task, derive a short procedure from risks and checks. Close with the outcome, supporting evidence and any skipped checks that affect confidence.",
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
        "Ground the design in actual callers, constraints and existing interfaces. Sketch ordinary use and failure handling before internals. Compare substantially different ownership or data models, including reusing what exists. Choose by invariants, coupling, migration cost and testability. Show the proposed contract, rejected trade-off and a verification path. Stop at the sketch for a checkpoint or design-only request. If implementation is requested, migrate real callers and revisit the design if they need repeated exceptions.",
    ),
    (
        "arena",
        "Compare independent solutions to the same brief",
        "Give each worker the same brief, starting point, constraints and acceptance examples. Set comparison criteria before seeing results. Keep candidates independent; isolate writes or compare read-only proposals. Have a reviewer judge anonymized candidates where possible on correctness first, then fit, complexity and evidence. Apply the same decisive check to each. Explain the winner and trade-offs, including if none qualify. Only for requested implementation, integrate one coherent solution and verify the combined result anew.",
    ),
    (
        "swarm",
        "Divide independent work and reconcile the results",
        "Inventory the full scope and partition it into disjoint slices with stable identifiers. Give each worker a boundary, shared contract, allowed actions, completion check and report format: covered items, outcome, evidence, blockers. Keep shared edits and integration with one owner. Respect dependencies and capacity. Reconcile every slice against the inventory, resolve conflicting reports with direct checks and verify interactions across boundaries. Return one report distinguishing passed, failed, blocked and uncovered work.",
    ),
    (
        "interrogate",
        "Challenge a change with evidence-backed review",
        "Review without edits. Establish the exact base, head, scope and intended behavior. Give reviewers independent lenses such as contract violations, state transitions and downstream regressions. For each suspected defect identify a reachable trigger, expected and actual effects, and whether the change introduced it. Seek a minimal reproduction or decisive counterexample. Deduplicate by cause. Lead with confirmed findings by severity, with locations and evidence. Separate unverified risks and consequential dismissals with reasons. State coverage gaps even if nothing failed.",
    ),
    (
        "blast-radius",
        "Check which consumers a change could break",
        "Read only. Describe the contract delta, then trace direct callers and indirect consumers through persisted data, events, configuration, defaults and version boundaries as relevant. For each exposed path identify the assumption keeping it safe. Try to falsify the riskiest assumption with an isolated consumer-level check, including an old input where compatibility matters. Report affected consumers, demonstrated protections, remaining unknowns and the smallest mitigation.",
    ),
    (
        "tdd",
        "Prove a failure before changing production code",
        "Choose the cheapest deterministic boundary that exposes the requested behavior. Write one consumer-facing example and run it against unchanged production code. Confirm it fails for the intended reason, not setup or compilation. If already green, find the missing distinguishing case rather than weakening the assertion. Make the smallest complete change, rerun the example and nearby cases, then simplify while keeping them green. Repeat per behavior. Report actual red and green evidence or the precise gap if execution was blocked.",
    ),
    (
        "benchmark-checklist",
        "Audit a performance claim before relying on it",
        "Audit without changing the product. Identify the user-visible metric, workload, units and timed region. Check equivalent outputs and work counts, errors, build settings, warmup, cache state, contention and instrumentation cost. Compare matched repeated samples, alternating order where possible. Show sample size, spread and absolute as well as relative change. Identify the limiting resource and whether the effect survives end to end. Withhold a speedup claim if noise or a confounder could explain it.",
    ),
    (
        "statechart",
        "Map state transitions and look for broken invariants",
        "Read only. Derive initial, intermediate and terminal states from actual handlers or a supplied model. Map events, guards, effects and ownership in a compact diagram or table. Check a named invariant against reachable transitions, including cancellation, duplicates and late results where relevant. Show the shortest counterexample you found with source references. Distinguish a checked proof from a bounded search or manual walkthrough and state what remains uncovered.",
    ),
    (
        "figure-it-out",
        "Design a workflow for an unfamiliar task",
        "Define the deliverable, non-goals, constraints and an independent way to recognize success. Map the largest unknowns to cheap observations that would change the approach. Order work by dependency and reversibility, giving each stage an artifact, check and stop condition. Carry out only the requested scope. If a check fails, test the assumption behind it before changing course. Return evidence against the original goal, not just completed steps.",
    ),
    (
        "show-me-your-work",
        "Summarize decisions and the evidence behind them",
        "Provide a concise audit trail of consequential actions and decisions for the requested work. For each record the affected artifact or revision, decision, observable constraint, check and result. Include material failures, reversals and unresolved risks. Distinguish historical reports from fresh observations. Use a table in the reply unless a file was requested. Do not invent timestamps, results or rationales.",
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
        "Inspect the requested scope for comments that restate code, conceal an invariant or contradict behavior. Prefer a better name, smaller scope, explicit type or behavior check when it removes the need for explanation. Preserve licenses, tool directives, required safety reasoning, public contracts and non-obvious constraints. For review only, present findings; for requested edits, verify unchanged behavior and any generated documentation affected.",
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
