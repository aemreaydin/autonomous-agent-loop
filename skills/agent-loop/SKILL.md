---
name: agent-loop
description: Run, freeze, inspect, or gate-check autonomous coding loops with the installed agent-loop Rust CLI (SPEC.md, CONSTRAINTS.md, TASKS.json, isolated git worktrees, parallel specialist auditors, and Back-Door Decision Packets). Use when the user asks to run the autonomous loop, freeze a front-door contract, inspect a loop run, or check anti-gaming gates.
---

# Agent Loop CLI

Use the installed `agent-loop` binary (`C:\Users\aeayd\.cargo\bin\agent-loop.exe`) to govern autonomous coding loops with human control strictly at the front door (frozen contract) and back door (evidence-backed Decision Packet).

## Workflow

1. **Front door (human once):** Ensure `SPEC.md`, `CONSTRAINTS.md`, and `TASKS.json` exist at the repo root, then hash-lock them:
   ```powershell
   agent-loop freeze --repo <dir> --owner <name>
   ```
   `TASKS.json` schema:
   ```json
   {
     "slices": [
       {
         "id": "slice-1-short-name",
         "title": "Human-readable slice goal",
         "requirements": ["REQ-1"],
         "acceptanceTest": "cargo test --test my_test",
         "allowedPaths": ["src/foo.rs", "tests/my_test.rs"]
       }
     ]
   }
   ```
   `acceptanceTest` must be non-trivial (`true`, `:`, `exit 0`, `echo ...` are rejected).

2. **Autonomous run (isolated git worktree):**
   ```powershell
   agent-loop run --repo <dir> `
     --worker-cmd "<cmd>" `
     --auditor-cmd "<cmd>" `
     [--research-cmd "<cmd>"] [--simplify-cmd "<cmd>"] [--doubt-cmd "<cmd>"] `
     [--test-cmd "<cmd>"] [--lint-cmd "<cmd>"] [--cleanup-worktree]
   ```
   Artifacts are written under `<repo>/.loop/runs/<YYYYMMDD-HHMMSS>-<slug>-<4hex>/` (`DECISION_PACKET.md`, `decision-packet.json`, `events.jsonl`, `trace.jsonl`, `metrics.json`) and indexed in `<repo>/.loop/runs/INDEX.md`.

3. **Inspect or gate-check:**
   - `agent-loop inspect [--repo <dir>] [--run <id>] [--stage <name>] [--failures-only] [--json]`
   - `agent-loop check-gates [--repo <dir>] [--base <ref>] [--test-cmd "<cmd>"] [--lint-cmd "<cmd>"]`
   - `agent-loop scanner-gate <semgrep|axe> <report.json>`
   - `agent-loop verify-lock [--repo <dir>]`
   - `agent-loop install-skill` / `agent-loop uninstall-skill`

## CLI Adapter Stdin/Stdout JSON Contract

Every `--*-cmd` runs in the worktree via `cmd /C` (Windows) or `sh -c` (Unix) and receives a single JSON object on **stdin**:

- `--research-cmd`: `stage: "research"` (must be read-only; mutating files halts with `RESEARCH_MUTATION_VIOLATION`). Print `{"digest": "..."}` to stdout.
- `--worker-cmd`: `stage` is `"writeTest"`, `"implement"`, or `"fixAuditFindings"` (with `sliceId`, `specText`, `constraintsText`, `researchDigest`, `attempt`/`cycle`, and `rawErrorOutput` or `findings`). Exit `0` on success.
- `--simplify-cmd`: `stage: "simplify"`. Exit `0` on success.
- `--doubt-cmd`: `stage: "doubt"` (`artifact` + `contract` only). Print `{"findings": [{"classification": "actionable|trivial", "detail": "..."}]}`.
- `--auditor-cmd`: `stage: "audit"` (`personaName`, `personaPrompt`, `diffText`, `touchedFiles`). **Must** print JSON:
  `{"verdict": "APPROVE|REQUEST_CHANGES", "findings": [{"severity": "CRITICAL|HIGH|REQUIRED|MEDIUM|LOW|INFO", "file": "...", "line": 1, "rule": "...", "description": "...", "fix": "..."}]}`

## Back Door

Never merge `loop/<runId>` into `main` without human review of `DECISION_PACKET.md`.
