# Research: Deterministic WHAT / WHY / HOW Change Briefing for `DECISION_PACKET.md`

**Repository:** `autonomous-agent-loop`  
**Target Artifact:** `DECISION_PACKET.md` / `decision-packet.json` emitted by [`src/decision_packet.rs`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/src/decision_packet.rs)  
**Research Question:** Our Back-Door Decision Packet now implements a 3-tier Dark-Cockpit Executive Triage, Guided Human Sign-Off cards, and a collapsible 20/20 DoD Appendix—but it jumps straight from telemetry rollups into sign-off cards without first explaining **WHAT** changed, **WHY** those changes were made, and **HOW** they work end-to-end. How should `src/decision_packet.rs` synthesize a grounded, zero-hallucination **Change Briefing (WHY / WHAT / HOW)** deterministically in pure Rust so a reviewer builds a complete mental model before signing off?

---

## 1. Diagnosis of the Current Artifact (`run-1798379343051361500`)

Inspecting [`DECISION_PACKET.md`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/.loop/runs/run-1798379343051361500/DECISION_PACKET.md), [`src/decision_packet.rs`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/src/decision_packet.rs), [`SPEC.md`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/SPEC.md), and [`TASKS.json`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/TASKS.json) exposes a classic **inverted comprehension order**:

1. **Line 9 jumps directly into low-level struct fields.** Immediately after the 3-bullet Executive Triage, Card #1 asks *"Do the added/changed public signatures and CLI commands match your intended contract?"* and displays 16 lines of `InspectOptions`, `InspectedSpan`, and `InspectedEvent` fields. At that moment, the reviewer has not even been told that this run implemented an observability subsystem (`events.jsonl`, `trace.jsonl`, `metrics.json`, and `agent-loop inspect`).
2. **Zero grounding in `SPEC.md` problem & requirements.** The frozen `SPEC.md` already contains the exact four operator questions (*"What did the agent do..."*, *"Why did a slice retry..."*) and four normative `REQ-OBS-1..4` requirements. None of this appears in Tier 1 or Tier 2; only bare IDs (`REQ-OBS-1`) appear inside the collapsed Tier 3 appendix table.
3. **No slice-level capability grouping.** `TASKS.json` decomposes the work into three clean vertical slices (`slice-1-telemetry-core`, `slice-2-loop-instrumentation`, `slice-3-inspect-cli`), each with a human-readable `title`, `requirements`, `allowedPaths`, and `acceptanceTest`. In `DECISION_PACKET.md`, those slices are hidden in the collapsed appendix while Card #4 dumps a flat alphabetical file list (`src/inspect.rs, src/observability.rs, ...`).
4. **No end-to-end mental model (HOW).** Card #1 shows `src/inspect.rs` structs, Card #2 shows `src/observability.rs` redaction lines, and Card #3 shows test assertions—leaving the reviewer to mentally stitch together how `src/main.rs` → `src/loop_harness.rs` → `src/observability.rs` → `.loop/runs/<id>/*.jsonl` → `src/inspect.rs` → `src/main.rs` connect.

---

## 2. Primary-Source Evidence & Design Principles

### 2.1 How Engineers Comprehend Code Changes (Mental Model Before Verification)

| Principle | Primary Source | Application to `DECISION_PACKET.md` |
|---|---|---|
| **Rationale & Overall Picture Come First** | Tao, Y., Dang, Y., Xie, T., Zhang, D., & Kim, S. (2012), *How Do Software Engineers Understand Code Changes? An Exploratory Study in Industry*, Proc. ACM SIGSOFT FSE 2012 (Microsoft Research). | Tao et al.'s industrial study at Microsoft identified **Change Rationale (`I-1`: "What is the rationale behind this change?")**, completeness/correctness (`I-2..I-4`), and cross-component risk/impact (`I-9`: "Does this change break any code elsewhere?") as the core information needs—and found that **composite changes** mixing multiple sub-tasks exhaust reviewers unless decomposed into logical sub-changes. Leading with **WHY** (rationale from `SPEC.md`) and **WHAT** (decomposed by `TASKS.json` vertical slices) directly satisfies `I-1` and eliminates composite-change overload. |
| **Top-Down Domain Model Before Bottom-Up Code** | von Mayrhauser, A., & Vans, A. M. (1995), *Program Comprehension During Software Maintenance and Evolution*, *IEEE Computer*, 28(8):44–55. | Their **Integrated Metamodel** shows engineers construct three linked mental representations: a **Top-Down Domain Model** (goals/requirements), a **Situation Model** (functional abstractions and data flow), and a **Program Model** (low-level syntax/control flow). Jumping straight into Sign-Off Cards forces bottom-up Program Model reading without a Domain or Situation Model. A **WHY → WHAT → HOW** briefing establishes the Domain and Situation Models *before* the reviewer inspects any code hunk. |

### 2.2 Industry Standards for Change Narratives (Google, Linux Kernel, Meta, Graphite)

| Principle | Primary Source | Application to `DECISION_PACKET.md` |
|---|---|---|
| **Communicate Both *What* and *Why*** | Google Engineering Practices, *Writing Good CL Descriptions* (`google.github.io/eng-practices/review/developer/cl-descriptions.html`). | Google's CL Author's Guide mandates two explicit questions in every description: (1) **What change is being made** (imperative summary so readers grasp impact without reading every line) and (2) **Why these changes are being made** (context and design decisions not visible in the diff alone). |
| **Problem → Impact → Why → Series Overview** | Linux Kernel Documentation, `Documentation/process/submitting-patches.rst` (*"Describe your changes"* & *"Cover letter"*). | The Linux kernel requires every patch series to open with a **cover letter** that states the underlying problem, explains user/system impact, answers *why* the change is worth the maintenance/regression risk, and summarizes the series structure before reviewers inspect individual patches. `DECISION_PACKET.md` serves as the autonomous run's cover letter. |
| **Context → Changes → Proof (Mental Model Before Diff)** | Meta / Facebook Phabricator Differential (*Summary* + mandatory *Test Plan*); Graphite Stacked PR Walkthroughs (`graphite.com`). | Both Phabricator and Graphite enforce a **Context → Changes → Proof** contract: *"Do not make the reviewer reverse-engineer your intentions from raw code."* In Graphite, stacked PRs keep each slice scoped and show upstream/downstream relationships—mirroring `autonomous-agent-loop`'s atomic `TASKS.json` slices. |

### 2.3 Grounded, Non-Hallucinated Narrative Generation (Avoiding Anti-Pattern C)

A tempting shortcut is to call an LLM after the loop finishes to "summarize what changed." Primary evidence and this repository's own architecture rules show why **LLM-paraphrased narratives are an anti-pattern here**:

1. **Violates `orchestration-patterns.md` Anti-Pattern C (*Sequential orchestrator that paraphrases*).** [`orchestration-patterns.md`](file:///C:/Users/aeayd/.gemini/config/plugins/agent-skills/references/orchestration-patterns.md#L317-L329) explicitly forbids adding paraphrasing LLM hops because each summarization pass introduces context drift, loses nuance, and adds unverified latency/token cost at the exact boundary where human judgment matters most.
2. **Empirical LLM Hallucination in Code/PR Summaries.** Recent 2024–2025 empirical evaluations of LLM-generated code summaries and PR reviews (e.g., *HalluJudge* and repository-level hallucination benchmarks) show that abstractive LLM summaries routinely fabricate API names, behavioral guarantees, or edge-case handling absent from the diff unless deterministically grounded against AST/diff structure.
3. **Deterministic Extractive & Structural Summarization Works Without LLMs.** Foundational work—**DeltaDoc** (Buse & Weimer, ASE 2010) and **ChangeScribe** (Cortés-Coy et al., SCAM 2014)—proved that high-precision change descriptions can be synthesized **deterministically** from structural diff elements (added/modified symbols, file/module stereotypes, call/impact sets) rather than free-form prose.

**Design Rule for `autonomous-agent-loop`:** Every sentence, symbol, requirement, and arrow in the **Change Briefing** MUST be **100% deterministically derived** from immutable, hash-verified run artifacts (`SPEC.md`, `TASKS.json`, `CONSTRAINTS.md`, `git diff`, `git log`, and gate outputs)—zero LLM paraphrasing, zero unverified claims.

---

## 3. Zero-Dependency Pure-Rust Architecture for `src/decision_packet.rs`

### 3.1 Placement & Review-Time Budget

Insert a new **Tier 1.5 — Change Briefing (WHY / WHAT / HOW)** directly after **Tier 1 (30-Second Executive Triage)** and strictly **before Tier 2 (Guided Human Sign-Off)**:

```text
Tier 1   : 30s  Dark-Cockpit Executive Triage (Verdict, Automation, Blast Radius, Telemetry)
Tier 1.5 : 60s  Change Briefing — WHY (Spec) -> WHAT (Slices) -> HOW (Architecture & Flow)   <-- NEW
Tier 2   : 2-3m Guided Human Sign-Off Cards (with inline micro-evidence) + Final Decision
Tier 3   : <details> Collapsible Full Audit Appendix (20/20 DoD, Gates, Auditors, Git Stat)
```

Total briefing cap: **≤ 45 lines** (~60 seconds to read), preserving the <5-minute end-to-end review budget established in [`human-decision-packet-ux.md`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/docs/research/human-decision-packet-ux.md).

### 3.2 Minimal Additive Input Plumbing

`src/loop_harness.rs` already has `spec_text`, `constraints_text`, and `slices: Vec<SliceSpec>` in scope when constructing `RunSummary`. Two minimal, backward-compatible options exist:
- **Option A (Zero-breaking fallback):** Read `SPEC.md`, `TASKS.json`, and `CONSTRAINTS.md` directly from `summary.worktree_dir` inside `write_decision_packet()` (which are guaranteed immutable by `contract-lock`), falling back gracefully if absent in unit tests.
- **Option B (Explicit fields):** Add `pub title: String` and `pub allowed_paths: Vec<String>` to `SliceSummary` (populated from `SliceSpec`) and `pub spec_text: String` to `RunSummary`.

**Recommendation:** Use **Option A** as the primary path (or Option B + Option A fallback) so existing unit tests constructing `RunSummary` literals do not break while full runs always have frozen contract text available.

### 3.3 Core Pure-Rust Data Structures

Add a deterministic `ChangeBriefing` analyzer in `src/decision_packet.rs` (zero external crates):

```rust
#[derive(Debug, Clone, Default)]
pub struct ChangeBriefing {
    pub spec_title: String,
    pub problem_lines: Vec<String>,           // Verbatim from SPEC.md (Operator Questions / Problem / Context)
    pub matched_requirements: Vec<(String, String)>, // (REQ-ID, verbatim requirement line)
    pub constraint_notes: Vec<String>,        // Key invariants / doubt notes (if any)
    pub slice_capabilities: Vec<SliceCapability>,
    pub module_roles: Vec<ModuleRole>,
    pub flow_edges: Vec<FlowEdge>,
}

#[derive(Debug, Clone)]
pub struct SliceCapability {
    pub id: String,
    pub title: String,                        // From TASKS.json title or commit subject
    pub requirements: Vec<String>,
    pub files: Vec<(String, bool, usize, usize)>, // (path, is_new, +loc, -loc)
    pub added_symbols: Vec<String>,           // Top pub struct/fn/CLI arms in this slice's files
    pub test_proof: String,                   // acceptanceTest + TDD red->green + #[test] fn names
}

#[derive(Debug, Clone)]
pub struct ModuleRole {
    pub file: String,
    pub status: &'static str,                 // "NEW" or "MODIFIED"
    pub loc_delta: String,                    // "+332 / -0"
    pub exports: Vec<String>,                 // pub struct / pub fn / CLI subcommand
    pub io_artifacts: Vec<String>,            // Detected file literals e.g. events.jsonl, metrics.json
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FlowEdge {
    pub from: String,
    pub label: String,                        // e.g. "calls TelemetryRecorder", "writes", "reads"
    pub to: String,
}
```

### 3.4 Deterministic Extraction Algorithms

#### A. Extracting **WHY** (Grounded in Frozen `SPEC.md` & `CONSTRAINTS.md`)
1. **Spec Title:** First `# ` H1 heading in `SPEC.md`.
2. **Problem / Operator Questions:** Scan `SPEC.md` under headings matching (case-insensitive) `problem`, `motivation`, `context`, `background`, `goal`, or `question`. Extract up to 4 non-empty numbered (`1. ...`) or bulleted (`- ...`) lines verbatim.
3. **Matched Requirements:** Collect the ordered union of all `requirements` IDs across `summary.slices` (e.g., `REQ-OBS-1`..`REQ-OBS-4`). Scan `SPEC.md` for lines containing `<REQ-ID>:` (or `<REQ-ID> `) and quote them verbatim (truncating at ~180 chars if needed). Because `contract-lock` verifies `SPEC.md`'s SHA-256, every **WHY** line is cryptographically tied to the human-approved front-door contract.
4. **Constraints / Trade-offs:** If `CONSTRAINTS.md` contains explicit invariants (e.g., zero external dependencies) or `summary.doubt_notes` is non-empty, include a single concise `Constraints / Notes` bullet.

#### B. Extracting **WHAT** (Grouped by Vertical Slice / Capability)
1. **Slice Titles:** Match each `SliceSummary.id` to its `title` in `TASKS.json` (fallback: strip `feat(<slice-id>): ` prefix from the matching commit line in `summary.git_log`).
2. **Per-File Stats & Slice Mapping:** Parse `summary.diff_text` once into a per-file map `BTreeMap<String, FileDiffStats>` (`is_new`, `added_loc`, `removed_loc`, `added_pub_symbols`, `added_cli_arms`, `test_fn_names`, `added_imports`, `added_lines`). Assign each file to the slice(s) whose `allowedPaths` match it (fallback: match files touched by `s.commit_sha` or unassigned files under a `"Shared / Cross-Slice"` bucket).
3. **Concise Symbol Extraction:** For each slice's production files, extract top-level `pub struct <Name>`, `pub enum <Name>`, `pub fn <name>`, and `main.rs` match-arm commands (e.g., `"inspect" =>`). Cap at 5 symbols per slice so the table stays scannable.
4. **Behavioral Proof:** Pair each slice with its `acceptance_test`, TDD proof (`red=1 → green=0`), and extracted `#[test] fn <name>` identifiers from the slice's test file.

#### C. Extracting **HOW** (Module Responsibility Map + Call & Data-Flow Graph)
1. **Module Responsibility Map:** For every **production** file in `FileDiffStats` (excluding test files via `is_test_file()`), emit one table row: `Module | Change | Key Exports / Hooks | Artifacts / I/O`.
2. **Deterministic Edge Extraction (Pure-Rust Static Scan on Diff + New Files):**
   - **Import / Call Edges (`A -> B`):** For each production file `A`, scan `use crate::<mod>` and `use <crate_name>::<mod>` (and JS/TS `import ... from './<mod>'` for polyglot repos). If `<mod>` corresponds to another touched production file `B` (e.g., `src/observability.rs`, `src/inspect.rs`), check added lines in `A` for calls to `B`'s exported symbols (e.g., `TelemetryRecorder::new`, `.record_event`, `.start_span`, `.flush_metrics`, `inspect_run`, `render_inspect_text`). Emit edge `A --"<top 2–3 calls>"--> B`.
   - **Artifact / File I/O Edges (`A -> [artifact] -> B`):** Scan added string literals matching common data-artifact extensions (`.jsonl`, `.json`, `.sqlite`, `.db`, `.csv`, `.lock`). Classify a file as a **writer** if it contains `OpenOptions`, `fs::write`, `writeln!`, `write_all`, or `create` alongside those literals, and as a **reader** if it contains `fs::read_to_string`, `File::open`, or `parse_json`. Emit:
     - `src/observability.rs --"writes (redacted)"--> .loop/runs/<id>/{events.jsonl, trace.jsonl, metrics.json}`
     - `.loop/runs/<id>/{events.jsonl, trace.jsonl, metrics.json} --"reads"--> src/inspect.rs`
3. **Dual Rendering (ASCII Primary + Optional Mermaid):** Render a compact 3–6 line **ASCII flow** directly in a `text` code block (guaranteed readable in every terminal, diff viewer, and editor—even without Mermaid support). Optionally emit a `mermaid` `flowchart LR` block or keep ASCII as the single crisp representation to avoid visual duplication. If no cross-module edges are detected (e.g., a single-file bugfix), omit the diagram and display only the 1-row Module Responsibility entry.

---

## 4. Concrete Mockup for `run-1798379343051361500`

Below is the exact rendered output of Tier 1 + the new **Change Briefing (WHY / WHAT / HOW)** + the transition into Tier 2 for `run-1798379343051361500`, constructed **100% deterministically** from `SPEC.md`, `TASKS.json`, and the `main..loop/run-1798379343051361500` diff:

````markdown
# Back-Door Decision Packet — `run-1798379343051361500`

> **Verdict:** **READY_FOR_HUMAN_REVIEW** · **4** human decision(s) required (`7` auto-passed, `2` auto-N/A, `0` blocking)

- **Automation (Dark Cockpit):** `7/7` gates PASS · `3/3` auditors APPROVE · `0` retries · `0` mid-loop interventions · `97143ms`
- **Blast Radius:** `+794 / -1 LOC` across `5 new` and `3 modified` file(s) on `loop/run-1798379343051361500` (`main` untouched)
- **Telemetry:** `events.jsonl`, `trace.jsonl`, `metrics.json` (`agent-loop inspect --run run-1798379343051361500`)

---

## Change Briefing (WHY · WHAT · HOW)

### WHY — Problem & Frozen Contract (`SPEC.md` `809679d63962`)
**Goal:** *Observability Specification for Autonomous Agentic Loop*
- **Operator Questions Addressed:**
  1. What did the agent do, in what exact order, and how long did each stage, gate, and auditor take?
  2. Why did a slice retry, fail a gate, or trip a circuit breaker?
  3. What are the aggregate error rates and p50/p95/p99 latencies across stages and gates?
  4. How can a human or inspecting agent query a completed or escalated run without reading raw chatter?
- **Requirements Covered (4/4):**
  - `REQ-OBS-1`: TelemetryRecorder MUST emit structured JSONL events to `events.jsonl` with stable `event` names, `runId` correlation ID, `entryPoint` (`cli` or `library`), `level` (`info`/`warn`/`error`), and automatic redaction of secrets/tokens (`api_key`, `token`, `password`, `secret`, `Bearer`).
  - `REQ-OBS-2`: TelemetryRecorder MUST emit parent-child execution spans to `trace.jsonl` (`spanId`, `parentSpanId`, `runId`, `stage`, `sliceId`, `status`, `durationMs`) and low-cardinality RED metrics with p50/p95/p99 latency percentiles to `metrics.json`.
  - `REQ-OBS-3`: `run_autonomous_loop` MUST instrument every lifecycle stage, gate evaluation, retry, auditor verdict, and circuit-breaker halt so an induced failure can be diagnosed from telemetry files alone.
  - `REQ-OBS-4`: `agent-loop inspect --repo <dir> --run <runId> [--stage <stage>] [--failures-only] [--json]` MUST load `.loop/runs/<runId>/` telemetry and render a timeline, span breakdown, failure summary, and RED metrics for both humans and agents.

### WHAT — Capabilities Delivered by Vertical Slice (`3/3` DONE)

| Slice & Capability | Reqs | Files Touched | Added Public Surface | Behavioral Proof (TDD) |
|---|---|---|---|---|
| **`slice-1-telemetry-core`**<br>Zero-dependency `TelemetryRecorder` for events, spans & RED metrics | `REQ-OBS-1`, `REQ-OBS-2` | `src/observability.rs` (NEW `+332`), `src/lib.rs` (`+2`), `tests/observability_telemetry.rs` (NEW `+55`) | `TelemetryRecorder`, `SpanHandle`, `redact_secrets()` | `observability_telemetry` (`red=1 → green=0`) |
| **`slice-2-loop-instrumentation`**<br>Instrument `run_autonomous_loop` stages, gates, auditors & halts | `REQ-OBS-3` | `src/loop_harness.rs` (`+32/-1`), `tests/observability_loop.rs` (NEW `+91`) | `LoopConfig.entry_point: String` (default `"library"`) | `observability_loop` (`red=1 → green=0`) — `induced_failure_is_diagnosable_from_telemetry_files_alone` |
| **`slice-3-inspect-cli`**<br>Add `agent-loop inspect` CLI for human & agent run queries | `REQ-OBS-4` | `src/inspect.rs` (NEW `+210`), `src/main.rs` (`+23`), `tests/observability_inspect.rs` (NEW `+50`) | `InspectOptions`, `InspectReport`, `inspect_run()`, `render_inspect_{text,json}()`, CLI `inspect` | `observability_inspect` (`red=1 → green=0`) — `inspect_renders_timeline_failures_and_json_for_agents` |

### HOW — Module Responsibilities & End-to-End Flow

```text
Write Path (Execution):
  src/main.rs ("run": sets entry_point="cli")
    └─► src/loop_harness.rs (run_autonomous_loop: start_span, record_event, record_gate, record_auditor, flush_metrics)
          └─► src/observability.rs (TelemetryRecorder + redact_secrets)
                └─► writes: .loop/runs/<runId>/{events.jsonl, trace.jsonl, metrics.json}

Read Path (Inspection):
  .loop/runs/<runId>/{events.jsonl, trace.jsonl, metrics.json}
    └─► src/inspect.rs (inspect_run -> InspectReport -> render_inspect_text / render_inspect_json)
          └─► src/main.rs ("inspect" [--run] [--stage] [--failures-only] [--json])
```

| Production Module | Change | Responsibility (Derived from Diff) |
|---|---|---|
| `src/observability.rs` | NEW (`+332`) | Appends redacted JSONL events/spans and computes p50/p95/p99 RED metrics (`TelemetryRecorder`, `redact_secrets`). |
| `src/loop_harness.rs` | MOD (`+32/-1`) | Wraps `run_autonomous_loop` lifecycle (`tdd_red`, `implement`, gates, auditors, circuit-breaker halts) with `TelemetryRecorder`; adds `LoopConfig.entry_point`. |
| `src/inspect.rs` | NEW (`+210`) | Loads `.loop/runs/<runId>/` telemetry, applies `--stage` / `--failures-only` filters, and renders human text or agent JSON (`inspect_run`). |
| `src/main.rs` | MOD (`+23`) | Sets `cfg.entry_point = "cli"` for `run`; adds `inspect` subcommand wiring to `src/inspect.rs`. |
| `src/lib.rs` | MOD (`+2`) | Exports `pub mod observability;` and `pub mod inspect;`. |

---

## Guided Human Sign-Off

*(Proceeds directly into the 4 focused Sign-Off Cards—now with full mental-model context already established.)*
````

---

## 5. Primary Sources Cited

### Internal Repository Artifacts
1. [`src/decision_packet.rs`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/src/decision_packet.rs) — Current `DiffSurfaceAnalysis`, `build_dod_checklist_with_surface()`, and `write_decision_packet()`.
2. [`DECISION_PACKET.md` (`run-1798379343051361500`)](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/.loop/runs/run-1798379343051361500/DECISION_PACKET.md) — Current generated packet lacking WHAT / WHY / HOW context before Sign-Off Cards.
3. [`SPEC.md`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/SPEC.md) — Frozen front-door specification containing operator questions and `REQ-OBS-1..4`.
4. [`TASKS.json`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/TASKS.json) — Frozen vertical slice decomposition (`slice-1-telemetry-core`, `slice-2-loop-instrumentation`, `slice-3-inspect-cli`).
5. [`src/loop_harness.rs`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/src/loop_harness.rs) & git branch `loop/run-1798379343051361500` — Actual diff, imports, and telemetry instrumentation hook sites.
6. [`docs/research/human-decision-packet-ux.md`](file:///C:/Users/aeayd/.gemini/antigravity/scratch/autonomous-agent-loop/docs/research/human-decision-packet-ux.md) — Prior research establishing the 3-tier Dark-Cockpit architecture and <5-minute review budget.
7. [`orchestration-patterns.md`](file:///C:/Users/aeayd/.gemini/config/plugins/agent-skills/references/orchestration-patterns.md#L317-L329) — Anti-pattern C (*Sequential orchestrator that paraphrases*), prohibiting unverified LLM summarization hops.

### External Primary Sources
8. Tao, Y., Dang, Y., Xie, T., Zhang, D., & Kim, S. (2012). *How Do Software Engineers Understand Code Changes? An Exploratory Study in Industry*. Proceedings of the ACM SIGSOFT 20th International Symposium on the Foundations of Software Engineering (FSE '12), Microsoft Research. https://www.microsoft.com/en-us/research/publication/how-do-software-engineers-understand-code-changes-an-exploratory-study-in-industry/
9. von Mayrhauser, A., & Vans, A. M. (1995). *Program Comprehension During Software Maintenance and Evolution*. *IEEE Computer*, 28(8):44–55. https://ieeexplore.ieee.org/document/402076
10. Google Engineering Practices Documentation — *Writing Good CL Descriptions*. https://google.github.io/eng-practices/review/developer/cl-descriptions.html
11. The Linux Kernel Documentation — *Submitting patches: the essential guide to getting your code into the kernel* (`Documentation/process/submitting-patches.rst`, sections *"Describe your changes"* and *"Cover letter"*). https://docs.kernel.org/process/submitting-patches.html
12. Meta / Facebook Phabricator Differential — *Differential User Guide* (*Summary* & mandatory *Test Plan* model); Graphite — *Stacked PRs & PR Walkthroughs*. https://graphite.dev/
13. Buse, R. P. L., & Weimer, W. R. (2010). *Automatically Documenting Program Changes* (*DeltaDoc*). Proceedings of the IEEE/ACM International Conference on Automated Software Engineering (ASE 2010).
14. Cortés-Coy, L. F., Linares-Vásquez, M., Aponte, J., & Poshyvanyk, D. (2014). *On Automatically Generating Commit Messages via Summarization of Source Code Changes* (*ChangeScribe*). Proceedings of the IEEE 14th International Working Conference on Source Code Analysis and Manipulation (SCAM 2014).
15. Empirical LLM Code & Review Hallucination Studies (2024–2025) — Structural AST/diff grounding for code summarization and review generation (*HalluJudge* / repository-level hallucination evaluations).
