# Global Agent Skill and Installer Specification

## Operator & Agent Questions
1. How does a fresh session in Antigravity, Codex, or Claude Code discover and run `agent-loop` without bloating global `AGENTS.md`/`CLAUDE.md`?
2. How does a user install or uninstall the `agent-loop` skill across `~/.agents/skills/` and `~/.claude/skills/` in one command?
3. How can a user or agent inspect all `agent-loop` subcommands and flags via `--help` without hitting exit code 2?

## Requirements
- REQ-SKILL-1: `skills/agent-loop/SKILL.md` MUST provide valid YAML frontmatter (`name: agent-loop`, concise `description`) and document the exact front-door contract schema, `freeze`/`run`/`inspect`/`check-gates`/`scanner-gate`/`install-skill` commands, and exact stdin/stdout JSON adapter contracts (`APPROVE`/`REQUEST_CHANGES`, `actionable`/`trivial`).
- REQ-SKILL-2: `src/skill_installer.rs` MUST embed `skills/agent-loop/SKILL.md` at compile time and provide idempotent `install_skill` (writing `<agents_dir>/agent-loop/SKILL.md` and linking `<claude_dir>/agent-loop` via Windows junction or Unix symlink) and `uninstall_skill`.
- REQ-SKILL-3: `src/main.rs` MUST support `--help` / `-h` / `help` (exit `0` with complete subcommand/flag reference) and `install-skill` / `uninstall-skill` with `--agents-dir`, `--claude-dir`, and `--no-claude-link` overrides.
