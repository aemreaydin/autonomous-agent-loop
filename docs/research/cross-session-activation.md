# Cross-Session Activation Strategy for `agent-loop`

**Date:** 2026-12-27  
**Question:** Now that `agent-loop.exe` is installed globally at `C:\Users\aeayd\.cargo\bin\agent-loop.exe`, should we add a global Skill, update global `AGENTS.md` / `CLAUDE.md`, package an Antigravity Plugin, or do nothing to reliably invoke and run `agent-loop` in a brand-new session across Antigravity, Claude Code, and Codex?

---

## Executive Recommendation

**Choose Option C: Author a single global Skill at `C:\Users\aeayd\.agents\skills\agent-loop\SKILL.md` and expose it to Claude Code via a Windows directory junction at `C:\Users\aeayd\.claude\skills\agent-loop`.**

- **Do NOT touch `AGENTS.md` or `CLAUDE.md`** (Option B): always-on rule files tax every unrelated session and are redundant once a skill's `name` + `description` is already injected at session startup.
- **Do NOT wrap it in an Antigravity Plugin yet** (Option D): `agent-loop` currently has no MCP server, no lifecycle `hooks.json`, and no always-on rules; a plugin adds Antigravity-only boilerplate without cross-agent discovery.
- **Do NOT leave it undocumented** (Option A): `agent-loop.exe` currently has no `--help` flag, omits `inspect` and all CLI flags from its usage line, and expects non-obvious JSON stdin/stdout contracts and front-door schemas that a cold session cannot guess.

---

## Primary-Source Findings

### 1. Antigravity Customization System (First-Party)

From `C:\Users\aeayd\.gemini\antigravity\builtin\skills\agy-customizations\SKILL.md`, `docs/skills.md`, `docs/rules.md`, and `docs/plugins.md`:

- **Skills (`skills/<name>/SKILL.md`)** use **progressive disclosure**: only `name` and `description` from YAML frontmatter are injected at session start. The full body loads on demand when the user or model activates it, and optional `references/` or `scripts/` files are read/executed only when needed.
- **Rules (`AGENTS.md` / `GEMINI.md`)** are **always-on** for their scope. Antigravity caps each rule file at **24,000 bytes** and enforces an aggregate **20,000-token** `defaultRulesBudget` across always-on/global rules (over-budget rules are demoted to file-path pointers).
- **Plugins (`plugins/<name>/plugin.json`)** are namespaced bundles intended for packaging **multiple** customization types (skills + rules + MCP servers + `hooks.json`) that must toggle on/off as a single unit or be distributed via the Agent Marketplace (`plugin/SKILL.md`).
- **Existing global rule file (`C:\Users\aeayd\.gemini\config\rules\AGENTS.md`)** is intentionally lean (37 lines) and contains only universal working rules, simplicity heuristics, response style, and code-comment standards.

### 2. Claude Code & OpenAI Codex (Official Standards)

- **Claude Code** (`code.claude.com` / `claude.com` documentation):
  - `~/.claude/CLAUDE.md` is always loaded into every session; putting task-specific workflows there bloats context and degrades focus.
  - `~/.claude/skills/<name>/SKILL.md` implements 3-layer progressive disclosure: (1) frontmatter metadata always scanned, (2) `SKILL.md` body loaded on trigger, (3) linked reference docs and executable scripts loaded/run only when needed.
- **OpenAI Codex & Agent Skills open standard** (`openai.com`, `agentskills.io`, `agents.md`):
  - `AGENTS.md` is always-on standing instructions and repository conventions.
  - Codex natively discovers user-level global skills from **`~/.agents/skills/<name>/SKILL.md`** using the same YAML frontmatter (`name`, `description`) progressive-disclosure model.

### 3. Existing Skill Layout on This Machine

Direct inspection of `C:\Users\aeayd\.agents\skills\`, `C:\Users\aeayd\.claude\skills\`, and `C:\Users\aeayd\.gemini\config\skills\` shows this machine **already uses `~/.agents/skills/` as the canonical cross-agent skill store**:

| Harness | Discovery Root Observed | How Shared Skills Are Exposed on This Machine |
| :--- | :--- | :--- |
| **Antigravity** | `~/.gemini/config/skills/` and `~/.agents/skills/` | Direct discovery from `~/.agents/skills/` (e.g., `antialgorithm`, `define-goal`, `design-taste-frontend`, `diagram-design`, `gestalt-ui`, `senior-architect` all load directly from `C:\Users\aeayd\.agents\skills\`) |
| **Codex** | `~/.agents/skills/` | Native direct discovery from `C:\Users\aeayd\.agents\skills\` |
| **Claude Code** | `~/.claude/skills/` | Windows directory junctions (`LinkType: Junction`) pointing to `C:\Users\aeayd\.agents\skills\<name>` (already used for `antialgorithm`, `design-taste-frontend`, `diagram-design`, `gpui-kit`, `gpui-kit-design-guides`) |

### 4. What Breaks in a Cold Session Today (`agent-loop.exe` Source Audit)

Inspecting `src/main.rs`, `src/cli_adapter.rs`, and `src/contract.rs` reveals four concrete failure modes if a new session only knows `agent-loop` is on `PATH`:

1. **No self-documenting CLI (`src/main.rs`):**
   - Running `agent-loop --help` exits with code `2` (`Unknown subcommand: --help`).
   - Running `agent-loop` with no arguments prints only:
     `Usage: agent-loop <freeze|verify-lock|check-gates|scanner-gate|run> [--repo <dir>]`
   - The `inspect` subcommand is omitted from the usage line, and none of the flags (`--owner`, `--base`, `--test-cmd`, `--lint-cmd`, `--worker-cmd`, `--auditor-cmd`, `--research-cmd`, `--simplify-cmd`, `--doubt-cmd`, `--cleanup-worktree`, `--run`, `--stage`, `--failures-only`, `--json`) are printed.
2. **Undiscoverable CLI adapter JSON protocol (`src/cli_adapter.rs`):**
   - `agent-loop run` invokes `--worker-cmd`, `--auditor-cmd`, and optional `--research-cmd` / `--simplify-cmd` / `--doubt-cmd` via `cmd /C` (Windows) or `sh -c` (Unix), piping a JSON payload to **stdin** with a `stage` discriminator (`research`, `writeTest`, `implement`, `simplify`, `fixAuditFindings`, `doubt`, `audit`).
   - `--auditor-cmd` must emit strict JSON on **stdout** containing `"verdict"` and `"findings": [{severity, file, line, rule, description, fix}]` (blocking severities: `CRITICAL`, `HIGH`, `REQUIRED`).
   - A cold session cannot infer this contract without reading `src/cli_adapter.rs` in another repository.
3. **Strict front-door contract schema (`src/contract.rs`):**
   - `agent-loop freeze` validates `SPEC.md`, `CONSTRAINTS.md`, and `TASKS.json` and writes `.loop/contract.lock.json`.
   - `TASKS.json` requires a non-empty `slices` array where each slice has a valid `id`, `requirements`, a non-trivial `acceptanceTest` command (rejecting `true`, `:`, `exit 0`, `echo ...`), and optional `allowedPaths`.
4. **Multi-step operational sequence:**
   - The required order — author front-door files -> `agent-loop freeze` -> `agent-loop run --worker-cmd ... --auditor-cmd ...` -> `agent-loop inspect` -> review decision packet — is procedural knowledge, not a one-liner.

---

## Comparison of Options

| Criterion | Option A: Nothing | Option B: Global `AGENTS.md` / `CLAUDE.md` | Option C: Global Skill (`SKILL.md`) | Option D: Antigravity Plugin |
| :--- | :--- | :--- | :--- | :--- |
| **Cold-session reliability** | Fails immediately (no `--help`, hidden JSON adapter & front-door schemas) | High, if full procedure is pasted | **High** (full workflow + schemas + optional scripts on trigger) | High in Antigravity only |
| **Unrelated-session token cost** | 0 tokens | **High** (always-on in every session; eats into 20k rules budget & degrades focus) | **Minimal** (~30–50 tokens for `name` + 1-line `description`) | Minimal for bundled skill, but adds plugin manifest overhead |
| **Cross-agent portability (Antigravity + Claude Code + Codex)** | N/A | Requires duplicating/syncing 3 separate rule files (`~/.gemini/config/rules/AGENTS.md`, `~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`) | **Native**: 1 canonical directory (`~/.agents/skills/agent-loop/`) + 1 junction for Claude Code | **Poor**: Antigravity-specific `plugin.json` layout; not discovered by Codex or Claude Code |
| **Can bundle reusable adapter scripts/references?** | No | No (single markdown file) | **Yes** (`scripts/` and `references/` loaded/run on demand) | Yes |
| **Maintenance overhead** | None | High (conflicts with lean global rules) | **Low** (single source of truth) | Medium (manifest, namespace collisions, UI enablement) |
| **When to pick** | Never, until CLI is trivial & self-documenting | Only for universal rules that apply to *every* task (style, git hygiene) | **Now** — ideal match for a specialized CLI workflow | Later, only if bundling an MCP server, `hooks.json`, or Marketplace package |

---

## Concrete Implementation Plan

### 1. Exact File Paths

- **Canonical skill directory (Antigravity + Codex discover directly):**
  `C:\Users\aeayd\.agents\skills\agent-loop\SKILL.md`
- **Optional helper directory (only if/when reusable adapter wrapper scripts are added):**
  `C:\Users\aeayd\.agents\skills\agent-loop\scripts\`
- **Claude Code exposure (Windows directory junction, matching existing skills):**
  ```powershell
  New-Item -ItemType Junction `
    -Path 'C:\Users\aeayd\.claude\skills\agent-loop' `
    -Target 'C:\Users\aeayd\.agents\skills\agent-loop'
  ```
- **No changes** to `C:\Users\aeayd\.gemini\config\rules\AGENTS.md`, `~/.claude/CLAUDE.md`, or `~/.codex/AGENTS.md`.

*(Optional companion hygiene in `autonomous-agent-loop`: adding `--help` output to `src/main.rs` is worthwhile for human CLI ergonomics, but does not replace the global Skill.)*

### 2. Minimal `SKILL.md` Content Sketch

Keep the skill concise (~60–80 lines) so it loads cheaply when triggered and covers only what a cold session cannot infer:

```markdown
---
name: agent-loop
description: >-
  Run and inspect the global `agent-loop` CLI (`SPEC.md`/`CONSTRAINTS.md`/`TASKS.json`
  contract freezing, gated autonomous TDD slices, CLI JSON worker/auditor adapters,
  and run inspection). Use when the user asks to run `agent-loop`, freeze a loop
  contract, execute an autonomous loop, check loop gates, or inspect a loop run.
---

# `agent-loop` CLI Runbook

Binary: `agent-loop` (installed globally at `C:\Users\aeayd\.cargo\bin\agent-loop.exe`).

## End-to-End Workflow

1. **Front-door contract** (repo root): ensure `SPEC.md`, `CONSTRAINTS.md`, and `TASKS.json` exist.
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
2. **Freeze contract** (writes `.loop/contract.lock.json`):
   `agent-loop freeze [--repo <dir>] [--owner <name>]`
   Verify lock anytime: `agent-loop verify-lock [--repo <dir>]`
3. **Run loop**:
   ```
   agent-loop run [--repo <dir>] \
     --worker-cmd "<cmd>" \
     --auditor-cmd "<cmd>" \
     [--test-cmd "<cmd>"] [--lint-cmd "<cmd>"] \
     [--research-cmd "<cmd>"] [--simplify-cmd "<cmd>"] [--doubt-cmd "<cmd>"] \
     [--cleanup-worktree]
   ```
   Worktree is preserved by default unless `--cleanup-worktree` is passed.
4. **Inspect run / decision packet**:
   `agent-loop inspect [--repo <dir>] [--run <id>] [--stage <name>] [--failures-only] [--json]`
5. **Standalone gate checks**:
   - `agent-loop check-gates [--repo <dir>] [--base <ref>] [--test-cmd "<cmd>"] [--lint-cmd "<cmd>"]`
   - `agent-loop scanner-gate <semgrep|axe> <report.json>`

## CLI Adapter Stdin/Stdout Contract

Commands run in the worktree/repo via `cmd /C` (Windows) or `sh -c` (Unix) and receive a single JSON object on **stdin**:

- `--worker-cmd`: `stage` is one of `writeTest`, `implement`, `fixAuditFindings` (includes `sliceId`, `specText`, `constraintsText`, `attempt`/`cycle`, and `rawErrorOutput` or `findings`). Exit 0 on success.
- `--research-cmd`: `stage: "research"`. Print JSON `{"digest": "..."}` (or plain text) to stdout.
- `--simplify-cmd`: `stage: "simplify"`. Exit 0 on success.
- `--doubt-cmd`: `stage: "doubt"`. Print JSON `{"findings": [{"classification": "blocking|trivial", "detail": "..."}]}`.
- `--auditor-cmd`: `stage: "audit"` (includes `personaName`, `personaPrompt`, `diffText`, `touchedFiles`). **Must** print JSON:
  `{"verdict": "PASS|FAIL", "findings": [{"severity": "CRITICAL|HIGH|REQUIRED|INFO", "file": "...", "line": 1, "rule": "...", "description": "...", "fix": "..."}]}`
```

---

## Sources

1. Antigravity Customization System Guide — `C:\Users\aeayd\.gemini\antigravity\builtin\skills\agy-customizations\SKILL.md`, `docs/skills.md`, `docs/rules.md`, `docs/plugins.md`
2. Antigravity Plugins Skill — `C:\Users\aeayd\.gemini\antigravity\builtin\skills\plugin\SKILL.md`
3. User Global Rules — `C:\Users\aeayd\.gemini\config\rules\AGENTS.md`
4. `agent-loop` Source Code — `C:\Users\aeayd\Projects\autonomous-agent-loop\src\main.rs`, `src\cli_adapter.rs`, `src\contract.rs`, `TASKS.json`
5. Claude Code Documentation — `CLAUDE.md` vs `~/.claude/skills/` and progressive disclosure (`code.claude.com` / `claude.com`)
6. OpenAI Codex & Agent Skills Standard — `AGENTS.md` vs `~/.agents/skills/` discovery (`openai.com`, `agentskills.io`, `agents.md`)
