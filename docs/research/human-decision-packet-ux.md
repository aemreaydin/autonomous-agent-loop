# Research: Human-Centered Decision Packet UX for Autonomous Coding Agents

**Repository:** `autonomous-agent-loop`  
**Target Artifact:** `DECISION_PACKET.md` / `decision-packet.json` emitted by [`src/decision_packet.rs`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/src/decision_packet.rs)  
**Research Question:** How should an autonomous coding agent's Back-Door Decision Packet present `HUMAN_SIGN_OFF` items so a human reviewer can understand and act on them immediately (in under 5 minutes) without dumping a wall of generic `PENDING_HUMAN` rows and without forcing the reviewer to run individual `git diff` commands for each item?

---

## 1. Diagnosis of the Current Artifact (`run-1798335109472516300`)

Inspecting [`src/decision_packet.rs`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/src/decision_packet.rs), [`DECISION_PACKET.md`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/.loop/runs/run-1798335109472516300/DECISION_PACKET.md), and the standing [`definition-of-done.md`](file:///C:/Users/aeayd/.gemini/config/plugins/agent-skills/references/definition-of-done.md) reveals four structural UX failures in the current packet:

1. **14 of 20 DoD rows are generic `PENDING_HUMAN` walls.** In `run-1798335109472516300`, 6 items are `AUTOMATED / PASS` and **14 items** are `HUMAN_SIGN_OFF / PENDING_HUMAN` with boilerplate text like `"Human verifies edge/error coverage"` or `"Human spot-check on doc edits"`.
2. **Inapplicable (N/A) noise is presented as mandatory sign-off.** The branch `loop/run-1798335109472516300` is a pure-Rust CLI addition (9 files, `+795 / -1`, 0 SQL/migration files, 0 config schemas, 0 `.md` doc files). Yet the packet asks the human to sign off on *"Database migrations, config changes, and feature flags accounted for"* and *"Documentation describes current state in timeless language"*.
3. **Zero inline behavioral or code evidence.** The packet includes `git diff --stat` (`src/observability.rs | 332 +++`) and commit subjects, but **no API deltas, no high-risk snippets, and no test-assertion transcripts**. To genuinely verify any of the 14 items, the reviewer must manually run `git diff` across 795 lines—exceeding empirical cognitive-load ceilings by 2×.
4. **Flat, unranked layout buries blast radius.** Only **58 lines** touch existing files (`src/loop_harness.rs` +32/-1, `src/main.rs` +23, `src/lib.rs` +2, `src/decision_packet.rs` +1), while **738 lines** are brand-new isolated modules and tests. The packet hides this critical risk distinction inside a flat alphabetical `diff --stat` at Section 5.

---

## 2. Primary-Source Evidence & Design Principles

### 2.1 Safety-Critical Checklists & Human-Automation Interaction

| Principle | Primary Source | Application to `DECISION_PACKET.md` |
|---|---|---|
| **"Do-Confirm" vs. "Read-Do" & Checklist Hygiene** | Degani, A., & Wiener, E. L. (1990), *Human Factors of Flight-Deck Checklists: The Normal Checklist*, NASA Contractor Report 177549 / NASA Ames Research Center; Degani & Wiener (1993), *Human Factors*, 35(2):345–359. | Normal verification uses short **Do-Confirm** challenge-response items with explicit verifiable states—never vague `"checked"` prompts or 20+ item walls. Long, repetitive lists induce skipped checks and *"responding without looking"*. |
| **"Dark Cockpit" & Management by Exception** | FAA Advisory Circular AC 120-71B (*Standard Operating Procedures and Pilot Monitoring Duties for Flight Deck Crewmembers*, 2017); ICAO/Airbus/Boeing dark-cockpit HMI design standards. | **Darkness = nominal.** Items already verified continuously by deterministic automation (tests, contract-lock, floor-guard, lint) should stay collapsed in a 1-line green rollup. Only **exceptions** (failures, non-zero auditor findings, and genuine human judgments) should illuminate the primary view. |
| **Phase-Gated Concise Checklists with Local Adaptation** | Haynes, A. B., Gawande, A. A., et al. (2009), *A Surgical Safety Checklist to Reduce Morbidity and Mortality in a Global Population*, *NEJM*, 360(5):491–499; *WHO Guidelines for Safe Surgery* (2009). | The WHO checklist limits each pause point (*Sign In*, *Time Out*, *Sign Out*) to **5–7 high-leverage items** and explicitly requires local adaptation so irrelevant items never erode trust in the checklist. |
| **Automation Complacency & Automation Bias** | Bainbridge, L. (1983), *Ironies of Automation*, *Automatica*, 19(6):775–779; Parasuraman, R., & Manzey, D. H. (2010), *Complacency and Bias in Human Use of Automation: An Attentional Integration*, *Human Factors*, 52(3):381–410. | Presenting 14 `PENDING_HUMAN` rows tagged `(advisory: APPROVE)` creates a textbook **automation bias** trap: reviewers stop inspecting raw evidence and rubber-stamp `"LGTM"`. Countermeasure: reduce human items to **3–5 concrete questions** and put the raw micro-evidence **directly beneath each question** so verification takes seconds, not a context switch. |

### 2.2 Empirical Code Review & Cognitive Load Research

| Principle | Primary Source | Application to `DECISION_PACKET.md` |
|---|---|---|
| **Understanding Is the Primary Bottleneck** | Bacchelli, A., & Bird, C. (2013), *Expectations, Outcomes, and Challenges of Modern Code Review*, ICSE 2013 (Microsoft Research). | Reviewers spend most of their effort trying to understand *what* changed, *why*, and *how* it fits the system—and raw text diffs force ad-hoc local tooling. The packet must deliver **pre-assembled change understanding** inline. |
| **200–400 LOC Cognitive Ceiling** | Cohen, J. (2006), *Best Kept Secrets of Peer Code Review* (SmartBear / Cisco MeetingPlace 10-month study, 2,500 reviews). | Defect detection drops sharply beyond **200–400 LOC** reviewed at once or **500 LOC/hr**. At 795 LOC, `run-1798335109472516300` cannot be reviewed as a raw diff in <5 minutes; it must be distilled into **<80 lines of high-signal micro-evidence** + risk-ranked slices. |
| **Small, Focused Review Units (<5 min entry)** | Sadowski, C., et al. (2018), *Modern Code Review: A Case Study at Google*, ICSE-SEIP 2018; Google Engineering Practices (`google.github.io/eng-practices/review/developer/small-cls.html`). | Google's Critique data shows small, self-contained units enable immediate review entry (~5 min) rather than procrastination or superficial rubber-stamping. |
| **Optimal Reading Order Beats Alphabetical Diffs** | Baum, T., Schneider, K., & Bacchelli, A. (2017/2019), *On the Optimal Order of Reading Source Code Changes for Review*. | Alphabetical `git diff` order (`decision_packet.rs` → `inspect.rs` → `lib.rs` → `loop_harness.rs`) forces mental juggling. Order evidence by **risk & dependency**: (1) modifications to existing critical paths, (2) public API/CLI contracts, (3) security-sensitive logic, (4) behavioral test proofs. |
| **Mandatory Concrete Test Plan** | Meta / Facebook Phabricator Differential (`arc diff` mandatory *Test Plan* field). | `"tests exit=0"` is an assertion of execution, not proof of behavior. Reviewers need a **behavioral proof**: which exact scenarios were asserted (e.g., secret redaction, induced failure diagnosis) and what the output looks like. |
| **Two-Level Progressive Disclosure** | Nielsen, J. (2006), *Progressive Disclosure*, Nielsen Norman Group (`nngroup.com/articles/progressive-disclosure/`). | Keep the primary view focused on the **80% decision path** (Triage + Guided Sign-Off); defer full tables, raw gate commands, and N/A proofs into collapsible `<details>` blocks so they remain auditable without cluttering working memory. |

### 2.3 Agentic & Human-in-the-Loop Code Review Patterns

| Pattern | Primary Source | Application to `autonomous-agent-loop` |
|---|---|---|
| **Severity-Tiered & Evidence-Backed Walkthroughs** | Cognition AI *Devin Review* (`cognition.com` / `devinreview.com`); Anthropic *Building Effective Agents* (`anthropic.com`) & Claude Code `/code-review` (`claude.com`). | Fight "Lazy LGTM" on AI-generated diffs by leading with a structured walkthrough, separating **Important / Blocking** from **Advisory / Nit**, and pairing every claim with deterministic sandbox verification output. |
| **Stacked / Slice-Ordered Review** | Graphite stacked PR workflow (`graphite.com`); Qodo / PR-Agent risk-ranked review effort (`qodo.ai`). | `autonomous-agent-loop` already builds in atomic TDD slices (`slice-1`, `slice-2`, `slice-3`). Group behavioral proofs by slice and classify review effort (e.g., *Low: additive module* vs. *Medium: modifies core loop harness*). |

---

## 3. Concrete Architecture for `autonomous-agent-loop`

`autonomous-agent-loop` is a zero-dependency Rust CLI that emits `DECISION_PACKET.md` and `decision-packet.json`. The redesign requires **zero external crates** and preserves the standing 20-item [`definition-of-done.md`](file:///C:/Users/aeayd/.gemini/config/plugins/agent-skills/references/definition-of-done.md) contract with zero unverified claims.

### 3.1 Diff-Aware Applicability Engine (Eliminating N/A Noise Automatically)

Add a deterministic `DiffSurfaceAnalysis` pass in `src/decision_packet.rs` (computed from `git diff --numstat <base>..HEAD` and the raw unified diff already available in `loop_harness.rs`):

```rust
pub struct DiffSurfaceAnalysis {
    pub modified_existing_files: Vec<FileDelta>, // blast radius (highest review priority)
    pub added_prod_files: Vec<FileDelta>,        // new modules
    pub test_files: Vec<FileDelta>,              // verification code
    pub doc_files: Vec<String>,                  // *.md, docs/*
    pub migration_or_config_files: Vec<String>,  // *.sql, migrations/, *.toml, *.yaml, .env*
    pub public_api_deltas: Vec<ApiDelta>,        // added/changed `pub fn`, `pub struct`, `pub mod`, CLI arms
    pub security_sensitive_hunks: Vec<CodeSnippet>, // auth, redact, Command::new, fs::write, parse_*
    pub removed_or_changed_pub_items: Vec<String>,  // backward-compat risk detector
}
```

Use `DiffSurfaceAnalysis` to classify every DoD item into **four** statuses instead of two (`PASS` / `PENDING_HUMAN`):

1. **`AUTO_PASS`** — Deterministically verified by gates (tests, TDD red→green, contract-lock, floor-guard, lint). Hidden in the collapsible Audit Appendix unless failed.
2. **`AUTO_NA`** — Deterministically proved **not applicable** by the diff (with machine-verifiable proof). Examples for `run-1798335109472516300`:
   - *Migrations / config / feature flags*: `AUTO_NA (0 migration, schema, or config files touched)`
   - *Documentation describes current state in timeless language*: `AUTO_NA (0 documentation files modified)`
   - *Backward compatibility for public API changes*: Auto-classified as **additive-only** if `removed_or_changed_pub_items` is empty, or **elevated to a Human Sign-Off Card** if an existing `pub struct` (like `LoopConfig` gaining `pub entry_point: String`) or `pub fn` signature changed! *(Note: in `run-1798335109472516300`, `LoopConfig` gained a public field `entry_point: String`—a real struct-literal breaking change in Rust! Diff-aware analysis catches this automatically and turns a generic row into a laser-focused 10-second check.)*
3. **`HUMAN_JUDGMENT`** — Only the **3–5 items** that genuinely require human judgment on *this specific diff*, each promoted into a self-contained **Guided Sign-Off Card**.
4. **`BLOCK`** — Any failed gate, blocking auditor finding, or missing rollback. Illuminates the top banner in red.

### 3.2 Inline Self-Contained Micro-Evidence (Replacing `git diff` Scavenger Hunts)

Every `HUMAN_JUDGMENT` card embeds **3–10 lines of deterministic micro-evidence** extracted directly from the worktree/diff so the reviewer never leaves the packet for routine verification:

| Evidence Type | Pure-Rust Extraction Method | What It Replaces |
|---|---|---|
| **Public API & CLI Delta** | Scan added/removed `+pub ` / `-pub ` lines and `main.rs` subcommand match arms from the unified diff. | Manually running `git diff src/lib.rs src/main.rs src/loop_harness.rs` |
| **Existing-Code Blast Radius** | Extract exact unified-diff hunks for *modified existing production files* (capped at 10 lines/hunk, excluding brand-new files). | Scrolling through 795 lines of `git diff` to find the 34 lines that touched `loop_harness.rs` |
| **Security-Sensitive Hunk** | Match diff hunks touching sensitive keywords (`redact`, `secret`, `token`, `password`, `Command::new`, `unsafe`, `fs::remove`) and embed the exact 6–10 line snippet. | Hunting through `src/observability.rs` to check how secrets are redacted |
| **Behavioral Test Transcript** | Extract `#[test] fn <name>` + `assert*!` lines from added test files (or run `cargo test -- --nocapture` summary) + 1 sample redacted event/CLI output line. | Opening 3 test files to verify edge cases aren't trivial happy-path stubs |
| **Auditor & Doubt Notes** | Inline any non-blocking findings (`AuditorReport.findings`) or `doubt_notes` right on the relevant card instead of only showing `0` counts. | Guessing what `code-reviewer` or `security-auditor` actually looked at |

### 3.3 Three-Tier Progressive Disclosure Layout (<5-Minute Budget)

1. **Tier 1 — 30-Second Executive Triage (Dark-Cockpit Header)**
   - **Verdict & Action:** `READY_FOR_HUMAN_REVIEW` (or `BLOCK`), estimated review time (`~3 min`), and exact count of human decisions (`4 judgments required; 11 automated PASS; 5 N/A`).
   - **Blast Radius Bar:** Separates **Existing Code Modified** (`4 files, +57 / -1`) from **New Additive Code** (`2 prod files +542`, `3 test files +196`) and **Risk Tier** (`LOW-MEDIUM`).
   - **Automation Rollup (1 line):** Only expands if a gate failed or an auditor flagged a finding.
2. **Tier 2 — 3-Minute Guided Sign-Off (3–5 Challenge-Response Cards)**
   - Ordered by **risk** (existing-code / API compatibility → security-sensitive logic → edge-case test proofs → docs/ADR necessity).
   - Each card uses **Do-Confirm challenge-response** phrasing:
     - **Question:** Concrete Yes/No question specific to this diff (e.g., *"Is adding `pub entry_point: String` to `LoopConfig` acceptable as a struct-literal change?"*).
     - **Inline Micro-Evidence:** 3–10 line code/diff/test snippet.
     - **Judgment Prompt:** `- [ ] YES / [ ] NO` + 1-line escape-hatch command (`git diff 6b16e7c..loop/... -- <file>`) *only* if the reviewer wants to drill deeper.
3. **Tier 3 — Collapsible Full Audit Appendix (`<details>`)**
   - Full 20-item DoD Audit Map (zero unverified claims preserved for compliance/auditability).
   - Requirement-to-Test Matrix, raw gate exit codes, full auditor table, commit log, diff stat, and copy-paste **Ship (`git merge`)** / **Rollback** commands.

### 3.4 Output Formats: Markdown + JSON (+ Optional CLI Interactive Review)

- **`DECISION_PACKET.md` (Primary):** GitHub-Flavored Markdown with `<details><summary>` works natively in VS Code, GitHub, Cursor, and Antigravity editors with zero tooling overhead.
- **`decision-packet.json` (Machine-Readable):** Extend the current 5-field JSON to serialize `blastRadius`, `judgments[]` (with `id`, `question`, `risk`, `evidence`, `defaultApplicable`), and `dod[]` so downstream tools or agents can consume it cleanly.
- **Optional Future Enhancement (`agent-loop review --run <id>`):** A 50-line terminal walker in `src/inspect.rs` that steps through `decision-packet.json`'s 3–5 `judgments[]` interactively (`[y/n/d(iff)]`) and executes the merge or rollback command on final confirmation. No HTML generator is needed unless the team reviews packets outside Markdown-capable editors.

---

## 4. Concrete Before / After Mockup for `run-1798335109472516300`

### Before (Current `DECISION_PACKET.md` — 94 lines, 14 `PENDING_HUMAN` rows, 0 inline evidence)

- Reviewer sees 6 tables first, then **14 consecutive `HUMAN_SIGN_OFF | PENDING_HUMAN`** rows (including irrelevant DB migration & doc-edit rows), followed by a raw `diff --stat` of 795 lines and three generic checkboxes at the bottom.
- Reviewer must manually run `git diff` across 9 files to verify *anything*.

### After (Proposed `DECISION_PACKET.md` — 30s Triage + 3m Guided Sign-Off + Collapsible Appendix)

````markdown
# Back-Door Decision Packet — `run-1798335109472516300`

> **Verdict:** **READY_FOR_HUMAN_REVIEW** · **Review Budget:** ~3 min (**4 judgments**)  
> **Automation:** 11/11 gates & checks **PASS** (7 gates exit=0 · 3/3 auditors APPROVE · 0 blocking findings · 0 mid-loop interventions)  
> **Blast Radius:** **LOW-MEDIUM** — Existing prod modified: **4 files (`+57 / -1`)** · New prod: **2 files (`+542`)** · New tests: **3 files (`+196`)**  
> **Branch:** `loop/run-1798335109472516300` (base `6b16e7c`, untouched) · **Duration:** 94.2s

---

## Guided Human Sign-Off (4 Decisions · ~3 min)

### 1. Public API Compatibility — New Field on `LoopConfig` + New CLI Subcommand
**Question:** `LoopConfig` gained `pub entry_point: String` (defaults to `"library"` in `LoopConfig::new()`), and `main.rs` added `agent-loop inspect`. Is this additive/breaking struct-literal change acceptable?

```diff
// src/loop_harness.rs (+2)
 pub struct LoopConfig {
     pub keep_worktree: bool,
+    pub entry_point: String, // default: "library"
 }
// src/lib.rs (+2): pub mod observability; pub mod inspect;
// src/main.rs (+21): subcommand `inspect [--run <id>] [--stage <name>] [--failures-only] [--json]`
```
- [ ] **APPROVE** API/CLI surface · *(drill-down: `git diff 6b16e7c..loop/run-1798335109472516300 -- src/loop_harness.rs src/main.rs`)*

---

### 2. Security — Secret Redaction in `src/observability.rs`
**Question:** Telemetry writes `events.jsonl` and `trace.jsonl` to `.loop/runs/<id>/`. Does `redact_secrets()` cover the secret formats this CLI handles? *(Advisory: `security-auditor=APPROVE`; no semgrep scanner configured.)*

```rust
// src/observability.rs:55-80 (micro-evidence)
pub fn redact_secrets(input: &str) -> String {
    // Redacts: "Bearer <token>" -> "Bearer [REDACTED]"
    // Redacts key=value / key:value for: ["api_key", "apikey", "password", "secret", "token"]
}
// Proven in tests/observability_telemetry.rs:
//   "Bearer super-secret-jwt-token and api_key=sk-live-1234567890" -> "[REDACTED]"
//   assert_eq!(redact_secrets("password=mysecretval ok"), "password=[REDACTED] ok");
```
- [ ] **APPROVE** redaction scope · *(drill-down: `git show loop/run-1798335109472516300:src/observability.rs`)*

---

### 3. Edge Cases & Failure-Path Coverage
**Question:** Do the 3 acceptance tests prove both happy paths and failure/escalation diagnosis without relying on mocks that hide real I/O? *(Advisory: `test-engineer=APPROVE`.)*

```text
tests/observability_telemetry.rs :: telemetry_recorder_emits_redacted_events_spans_and_red_metrics
  ✓ Asserts secret redaction, parentSpanId linkage, and stage/gate/auditor RED metrics JSON
tests/observability_loop.rs      :: induced_failure_is_diagnosable_from_telemetry_files_alone
  ✓ Runs real `run_autonomous_loop` with FailingWorker in temp git repo; verifies circuit_breaker_tripped
tests/observability_inspect.rs   :: inspect_renders_timeline_failures_and_json_for_agents
  ✓ Verifies `--stage implement --failures-only` filtering and `--json` schema output
```
- [ ] **APPROVE** edge/error coverage

---

### 4. Documentation & ADR Scope
**Question:** `0` `.md` files were modified in this run. Does the new `agent-loop inspect` CLI command require a `README.md` update or ADR before merge, or is deferring docs acceptable?
- [ ] **APPROVE** (no doc/ADR blocker for this merge) · *(Note: `Cross-model doubt review skipped: non-interactive context`)*

---

## Final Decision

- [ ] **SHIP:** `git merge --no-ff loop/run-1798335109472516300`
- [ ] **BLOCK / ROLLBACK:** `git worktree remove --force "<worktree>" && git branch -D loop/run-1798335109472516300`

---

<details>
<summary>Full Audit Appendix (20/20 DoD Map · 7 Raw Gates · 3 Auditors · Commits & Diff Stat)</summary>

*(Contains the complete 20-item Definition of Done table with `AUTO_PASS`, `AUTO_NA` + deterministic proofs, and `HUMAN_JUDGMENT` links; Requirement-to-Test Matrix; raw gate exit codes; auditor verdicts; contract lock SHA-256 hashes; full commit log; and `diff --stat`.)*

</details>
````

---

## 5. Primary Sources Cited

### Internal Repository Artifacts
1. [`src/decision_packet.rs`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/src/decision_packet.rs) — Current `build_dod_checklist()` and `write_decision_packet()` implementation.
2. [`DECISION_PACKET.md` (`run-1798335109472516300`)](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/.loop/runs/run-1798335109472516300/DECISION_PACKET.md) — Actual generated packet exhibiting 14 `PENDING_HUMAN` rows.
3. [`src/auditors.rs`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/src/auditors.rs) — Parallel auditor fan-out structs (`AuditFinding`, `AuditorReport`).
4. [`definition-of-done.md`](file:///C:/Users/aeayd/.gemini/config/plugins/agent-skills/references/definition-of-done.md) — Standing 20-item Definition of Done checklist.

### External Primary Sources
5. Degani, A., & Wiener, E. L. (1990). *Human Factors of Flight-Deck Checklists: The Normal Checklist*. NASA Contractor Report 177549 (NASA Ames Research Center); and Degani & Wiener (1993), *Human Factors*, 35(2):345–359.
6. Federal Aviation Administration (2017). *Advisory Circular AC 120-71B: Standard Operating Procedures and Pilot Monitoring Duties for Flight Deck Crewmembers*. https://www.faa.gov/documentLibrary/media/Advisory_Circular/AC_120-71B.pdf
7. Haynes, A. B., Weiser, T. G., Berry, W. R., Lipsitz, S. R., Breizat, A. H. S., Dellinger, E. P., Herbosa, T., Joseph, S., Kibatala, P. L., Lapitan, M. C. M., Merry, A. F., Moorthy, K., Reznick, R. K., Taylor, B., & Gawande, A. A. (2009). *A Surgical Safety Checklist to Reduce Morbidity and Mortality in a Global Population*. *New England Journal of Medicine*, 360(5):491–499. https://www.nejm.org/doi/full/10.1056/NEJMsa0810119
8. World Health Organization (2009). *WHO Guidelines for Safe Surgery 2009: Safe Surgery Saves Lives*. https://www.who.int/publications/i/item/9789241598552
9. Bainbridge, L. (1983). *Ironies of Automation*. *Automatica*, 19(6):775–779.
10. Parasuraman, R., & Manzey, D. H. (2010). *Complacency and Bias in Human Use of Automation: An Attentional Integration*. *Human Factors*, 52(3):381–410. https://pubmed.ncbi.nlm.nih.gov/20734865/
11. Bacchelli, A., & Bird, C. (2013). *Expectations, Outcomes, and Challenges of Modern Code Review*. Proceedings of ICSE 2013 (Microsoft Research). https://www.microsoft.com/en-us/research/publication/expectations-outcomes-and-challenges-of-modern-code-review/
12. Sadowski, C., Söderberg, E., Church, L., Sipko, M., & Bacchelli, A. (2018). *Modern Code Review: A Case Study at Google*. Proceedings of ICSE-SEIP 2018.
13. Google Engineering Practices Documentation — *Small CLs* & *How to Do a Code Review*. https://google.github.io/eng-practices/review/
14. Cohen, J. (2006). *Best Kept Secrets of Peer Code Review* (SmartBear / Cisco Systems Case Study). https://smartbear.com/learn/code-review/best-practices-for-peer-code-review/
15. Rigby, P. C., & Bird, C. (2013). *Convergent Contemporary Software Peer Review Practices*. Proceedings of ESEC/FSE 2013. https://www.microsoft.com/en-us/research/publication/convergent-contemporary-software-peer-review-practices/
16. Baum, T., Schneider, K., & Bacchelli, A. (2019). *Associating Working Memory Capacity and Code Change Ordering with Code Review Performance*. *Empirical Software Engineering*, 24:1762–1798.
17. Nielsen, J. (2006). *Progressive Disclosure*. Nielsen Norman Group. https://www.nngroup.com/articles/progressive-disclosure/
18. Anthropic (2024). *Building Effective Agents*. https://www.anthropic.com/research/building-effective-agents
19. Cognition AI — *Devin Review* (`devinreview.com`). https://cognition.ai/
20. Graphite — *Stacked PRs & Code Review Guide*. https://graphite.dev/
21. Qodo / PR-Agent — *AI Code Review & Structured Walkthroughs*. https://www.qodo.ai/
