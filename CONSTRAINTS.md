# Constraints

## Floor (always enforced)
- No new suppression comments (`@ts-ignore`, `eslint-disable`, `#[allow(`, `nosemgrep`, `gitleaks:allow`)
- No skipped, `.only`, `#[ignore]`, assertionless, or tautological tests
- No empty `catch` blocks or unimplemented stubs (`todo!()`, `unimplemented!()`)
- No secrets, tokens, or unredacted credentials in telemetry logs
- No edits to `SPEC.md`, `CONSTRAINTS.md`, `TASKS.json`, or `.constraintsignore` during autonomous runs

## Enforced with numbers
| Dimension | Rule | Checked by | Runs at |
|-----------|------|-----------|---------|
| Conformance & observability tests | 100% pass | `cargo test` | task end |
| Build & warnings | Zero compile errors | `cargo check --all-targets` | every edit |
| Floor & contract lock | Zero violations | `agent-loop check-gates` | every edit |
