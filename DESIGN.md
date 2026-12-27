# Autonomous Agentic Loop — Architecture & Grounding

## 1. Grounding in `agent-skills` Internals

| Plugin Artifact | Rule / Constraint | How This Harness Honors It |
|---|---|---|
| `references/orchestration-patterns.md` (Anti-pattern C) | Never use an LLM sequential orchestrator that paraphrases between stages or skips human checkpoints. | Orchestration is a **deterministic Node.js state machine** (`src/loop-harness.mjs`) with zero LLM routing turns and zero paraphrasing. Only raw git SHAs, diffs, exit codes, and hash-locked contract files cross stage boundaries. |
| `references/orchestration-patterns.md` (Pattern 3, Anti-patterns B & D) | Parallel fan-out at depth 1; personas never invoke other personas. | `src/auditors.mjs` runs `code-reviewer`, `security-auditor`, `test-engineer` (plus conditional `accessibility-auditor` and `web-performance-auditor` on UI/web file diffs) via `Promise.all` against the identical read-only diff. |
| `skills/using-agent-skills/SKILL.md` | Surface assumptions; STOP on confusion/contradiction; enforce scope discipline; verify at runtime. | `detectSpecAmbiguities` halts at the front door (or emits `ESCALATION.md`) on unresolved markers or contradictions; `floor-guard` enforces `allowedPaths`; every slice runs TDD RED → GREEN. |
| `skills/constraint-driven-development/SKILL.md` & `scripts/quality-gate.mjs` | Interactive 4-question intake cannot run non-interactively; `0`/`1`/`2` fail-closed exit codes; guard against weakening the bar. | Intake is front-loaded and SHA-256 hash-locked in `.loop/contract.lock.json`. `src/gates.mjs` extends the `0` (pass) / `1` (block) / `2` (incomplete evidence) contract across lock verification, `floor-guard`, command gates, and `semgrep`/`axe` reports. |
| `skills/doubt-driven-development/SKILL.md` | Fresh-context adversarial review with ARTIFACT + CONTRACT only (no CLAIM); max 3 cycles; doubt-theater detector; cross-model skipped and announced in non-interactive mode. | `loop-harness.mjs` passes only raw diff + contract to `doubtReviewer`, caps at 3 cycles, halts on 2+ substantive-zero-actionable cycles, and logs `"Cross-model skipped: non-interactive context."` in the Decision Packet. |
| `references/definition-of-done.md` | Standing 20-item checklist ending with human approval before merge/deploy. | `src/decision-packet.mjs` maps every item to either an `AUTOMATED` gate/auditor verdict or an explicit `HUMAN_SIGN_OFF` checkbox—zero unverified claims. |

## 2. Human Checkpoints vs. Deterministic Gates

- **Front Door (Human, once):** `interview-me` → `spec-driven-development` → `constraint-driven-development` → `planning-and-task-breakdown` → `agent-loop freeze` produces SHA-256 locked `SPEC.md`, `CONSTRAINTS.md`, `TASKS.json`.
- **Autonomous Middle (Deterministic + Bounded):** Isolated `git worktree` branch → per-slice `source-driven` → `TDD RED/GREEN` → `incremental-implementation` → `doubt-driven` → `code-simplification` → fail-closed gates (`0`/`1`/`2`) → depth-1 parallel auditor fan-out → bounded audit-fix cycle.
- **Circuit Breakers (Control Theory):** `maxRetriesPerSlice`, non-decreasing failure-count / repeated-signature `OSCILLATION_HALT`, `maxWallClockMs`, `maxStageInvocations`, immediate halt on exit `2` or contract tamper, automatic `git reset --hard` + `git clean` rollback on uncommitted failure.
- **Back Door (Human, <5 min):** `DECISION_PACKET.md` + `decision-packet.json` with requirement-to-test matrix, raw gate exit codes, auditor verdicts, full DoD map, atomic commit log, diff stats, and one-line rollback command.
