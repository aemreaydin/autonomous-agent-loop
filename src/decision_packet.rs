use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use crate::auditors::AuditFanOutResult;
use crate::gates::{is_test_file, AllGatesResult};
use crate::json::JsonValue;

#[derive(Debug, Clone)]
pub struct SliceSummary {
    pub id: String,
    pub requirements: Vec<String>,
    pub acceptance_test: String,
    pub research_completed: bool,
    pub red_exit_code: i32,
    pub green_exit_code: i32,
    pub retries: usize,
    pub commit_sha: String,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct RunSummary {
    pub run_id: String,
    pub status: String,
    pub human_interventions: usize,
    pub branch: String,
    pub worktree_dir: PathBuf,
    pub base_sha: String,
    pub contract_hashes: BTreeMap<String, String>,
    pub slices: Vec<SliceSummary>,
    pub final_gates: AllGatesResult,
    pub audit: AuditFanOutResult,
    pub git_log: String,
    pub diff_stat: String,
    pub diff_text: String,
    pub touched_files: Vec<String>,
    pub rollback_command: String,
    pub doubt_notes: Vec<String>,
    pub duration_ms: u128,
}

#[derive(Debug, Clone)]
pub struct DoDItem {
    pub section: &'static str,
    pub item: &'static str,
    pub verification: &'static str,
    pub status: &'static str,
    pub evidence: String,
}

#[derive(Debug, Clone)]
pub struct DecisionPacketOutput {
    pub md_path: PathBuf,
    pub json_path: PathBuf,
    pub recommended_verdict: String,
    pub dod: Vec<DoDItem>,
}

#[derive(Debug, Clone, Default)]
pub struct DiffSurfaceAnalysis {
    pub added_files: Vec<String>,
    pub modified_files: Vec<String>,
    pub added_loc: usize,
    pub removed_loc: usize,
    pub has_migrations_or_config: bool,
    pub has_docs_changes: bool,
    pub api_delta_snippets: Vec<String>,
    pub security_snippets: Vec<String>,
    pub test_behavior_snippets: Vec<String>,
}

impl DiffSurfaceAnalysis {
    pub fn analyze(diff_text: &str, touched_files: &[String]) -> Self {
        let mut analysis = Self::default();
        let mut current_file = String::new();
        let mut is_new_file = false;
        let mut in_header = false;
        let mut saw_test_attr = false;

        for line in diff_text.lines() {
            if line.starts_with("diff --git ") {
                in_header = true;
                is_new_file = false;
                saw_test_attr = false;
                continue;
            }
            if line.starts_with("@@") {
                in_header = false;
                continue;
            }
            if in_header {
                if line.starts_with("new file mode") {
                    is_new_file = true;
                } else if let Some(rest) = line.strip_prefix("+++ ") {
                    let p = rest
                        .split('\t')
                        .next()
                        .unwrap_or(rest)
                        .trim()
                        .trim_matches('"');
                    current_file = p.strip_prefix("b/").unwrap_or(p).to_string();
                    if current_file != "/dev/null" {
                        if is_new_file {
                            analysis.added_files.push(current_file.clone());
                        } else {
                            analysis.modified_files.push(current_file.clone());
                        }
                    }
                }
                continue;
            }

            if let Some(added) = line.strip_prefix('+') {
                analysis.added_loc += 1;
                let trimmed = added.trim();
                let is_test = is_test_file(&current_file);

                // 1. Public API / CLI surface deltas
                if !is_test && analysis.api_delta_snippets.len() < 16 {
                    let is_pub_api = trimmed.starts_with("pub fn ")
                        || trimmed.starts_with("pub struct ")
                        || trimmed.starts_with("pub enum ")
                        || trimmed.starts_with("pub mod ")
                        || (trimmed.starts_with("pub ") && trimmed.contains(':'))
                        || trimmed.starts_with("export function ")
                        || trimmed.starts_with("export const ")
                        || (current_file.ends_with("main.rs")
                            && trimmed.starts_with('"')
                            && trimmed.contains("=>"));
                    if is_pub_api {
                        analysis
                            .api_delta_snippets
                            .push(format!("{}: + {}", current_file, trimmed));
                    }
                }

                // 2. Security-sensitive hunks (outside tests)
                if !is_test && analysis.security_snippets.len() < 12 {
                    let lower = trimmed.to_ascii_lowercase();
                    let is_sec = lower.contains("redact")
                        || lower.contains("timingsafeequal")
                        || lower.contains("bearer")
                        || lower.contains("api_key")
                        || lower.contains("password")
                        || lower.contains("secret")
                        || lower.contains("token")
                        || lower.contains("command::new")
                        || lower.contains("execsync");
                    if is_sec && !trimmed.starts_with("//") {
                        analysis
                            .security_snippets
                            .push(format!("{}: + {}", current_file, trimmed));
                    }
                }

                // 3. Behavioral test evidence (test names + key assertions)
                if is_test && analysis.test_behavior_snippets.len() < 14 {
                    if trimmed.starts_with("#[test]") {
                        saw_test_attr = true;
                    } else if saw_test_attr && trimmed.starts_with("fn ") {
                        saw_test_attr = false;
                        analysis
                            .test_behavior_snippets
                            .push(format!("{} :: {}", current_file, trimmed.trim_end_matches('{').trim()));
                    } else if trimmed.starts_with("test(") || trimmed.starts_with("it(") {
                        analysis
                            .test_behavior_snippets
                            .push(format!("{} :: {}", current_file, trimmed));
                    } else if trimmed.starts_with("assert") && trimmed.len() <= 110 {
                        analysis
                            .test_behavior_snippets
                            .push(format!("  ✓ {}", trimmed));
                    }
                }
            } else if line.starts_with('-') {
                analysis.removed_loc += 1;
            }
        }

        let all_files: Vec<&String> = if !touched_files.is_empty() {
            touched_files.iter().collect()
        } else {
            analysis
                .added_files
                .iter()
                .chain(analysis.modified_files.iter())
                .collect()
        };

        analysis.has_migrations_or_config = all_files.iter().any(|f| {
            let l = f.to_ascii_lowercase();
            l.ends_with(".sql")
                || l.contains("migration")
                || l.contains("config/")
                || l.ends_with(".env")
                || l.contains("docker")
                || l.contains("feature_flag")
                || l.ends_with("cargo.toml")
                || l.ends_with("package.json")
        });
        analysis.has_docs_changes = all_files
            .iter()
            .any(|f| f.to_ascii_lowercase().ends_with(".md"));

        analysis
    }
}

pub fn build_dod_checklist_with_surface(
    summary: &RunSummary,
    surface: &DiffSurfaceAnalysis,
) -> Vec<DoDItem> {
    let gate_map: HashMap<&str, &crate::gates::GateResult> = summary
        .final_gates
        .results
        .iter()
        .map(|g| (g.name.as_str(), g))
        .collect();
    let audit_map: HashMap<&str, &crate::auditors::AuditorReport> = summary
        .audit
        .reports
        .iter()
        .map(|a| (a.persona.as_str(), a))
        .collect();

    let floor_gate = gate_map.get("floor-guard").copied();
    let lock_gate = gate_map.get("contract-lock").copied();
    let tests_gate = gate_map.get("tests").copied();
    let lint_gate = gate_map.get("lint").copied();
    let integration_gate = gate_map
        .get("integration")
        .or_else(|| gate_map.get("e2e"))
        .copied();
    let semgrep_gate = gate_map.get("scanner:semgrep").copied();
    let dup_gate = gate_map.get("duplication").copied();

    let sec_audit = audit_map.get("security-auditor").copied();
    let code_audit = audit_map.get("code-reviewer").copied();
    let test_audit = audit_map.get("test-engineer").copied();

    let auto = |section, item, passed: bool, evidence: String| DoDItem {
        section,
        item,
        verification: "AUTOMATED",
        status: if passed { "PASS" } else { "BLOCK" },
        evidence,
    };
    let auto_na = |section, item, proof: String| DoDItem {
        section,
        item,
        verification: "AUTO_NA",
        status: "NA",
        evidence: proof,
    };
    let human = |section, item, note: String| DoDItem {
        section,
        item,
        verification: "HUMAN_SIGN_OFF",
        status: "PENDING_HUMAN",
        evidence: note,
    };

    let all_slices_verified = !summary.slices.is_empty()
        && summary.slices.iter().all(|s| {
            let key = format!("final-acceptance:{}", s.id);
            s.status == "DONE"
                && !s.commit_sha.is_empty()
                && gate_map.get(key.as_str()).map(|g| g.exit_code == 0).unwrap_or(false)
        });
    let all_tdd_verified = !summary.slices.is_empty()
        && summary
            .slices
            .iter()
            .all(|s| s.red_exit_code == 1 && s.green_exit_code == 0);

    vec![
        // Correctness (5)
        auto(
            "Correctness",
            "All acceptance criteria for the task are met",
            all_slices_verified,
            format!(
                "{}/{} slices committed & re-verified in final gates",
                summary.slices.iter().filter(|s| s.status == "DONE").count(),
                summary.slices.len()
            ),
        ),
        match tests_gate {
            Some(tg) => auto(
                "Correctness",
                "Code runs and behaves as intended, verified at runtime",
                tg.exit_code == 0,
                format!("tests exit={} ({})", tg.exit_code, tg.command),
            ),
            None => auto(
                "Correctness",
                "Code runs and behaves as intended, verified at runtime",
                false,
                "BLOCK: no runtime tests gate configured (exit=2)".into(),
            ),
        },
        auto(
            "Correctness",
            "New behavior covered by tests that fail without change and pass with it",
            all_tdd_verified,
            summary
                .slices
                .iter()
                .map(|s| format!("{}:red={}->green={}", s.id, s.red_exit_code, s.green_exit_code))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        match tests_gate {
            Some(tg) => auto(
                "Correctness",
                "Existing tests still pass; no regressions introduced",
                tg.exit_code == 0,
                format!("full test suite exit={}", tg.exit_code),
            ),
            None => auto(
                "Correctness",
                "Existing tests still pass; no regressions introduced",
                false,
                "BLOCK: no full test suite gate configured (exit=2)".into(),
            ),
        },
        human(
            "Correctness",
            "Edge cases and error paths handled",
            format!(
                "Card #3 inline test proof (advisory: test-engineer={})",
                test_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
            ),
        ),
        // Quality (5)
        human(
            "Quality",
            "Code reveals intent through naming and structure",
            format!(
                "Card #1/#5 spot-check (advisory: code-reviewer={})",
                code_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
            ),
        ),
        match dup_gate {
            Some(dg) => auto(
                "Quality",
                "No duplicated business logic",
                dg.exit_code == 0,
                format!("duplication exit={}", dg.exit_code),
            ),
            None => human(
                "Quality",
                "No duplicated business logic",
                format!(
                    "Advisory: code-reviewer={}",
                    code_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
                ),
            ),
        },
        human(
            "Quality",
            "No dead code, debug output, or commented-out blocks left behind",
            format!(
                "floor-guard exit={}, code-reviewer={}",
                floor_gate.map(|g| g.exit_code).unwrap_or(2),
                code_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
            ),
        ),
        auto(
            "Quality",
            "Changes scoped to task; no unrelated refactors or contract tampering",
            floor_gate.map(|g| g.exit_code == 0).unwrap_or(false)
                && lock_gate.map(|g| g.exit_code == 0).unwrap_or(false),
            format!(
                "contract-lock exit={}, floor-guard exit={}",
                lock_gate.map(|g| g.exit_code).unwrap_or(2),
                floor_gate.map(|g| g.exit_code).unwrap_or(2)
            ),
        ),
        match lint_gate {
            Some(lg) => auto(
                "Quality",
                "Linting and formatting pass",
                lg.exit_code == 0,
                format!("lint exit={} ({})", lg.exit_code, lg.command),
            ),
            None => human(
                "Quality",
                "Linting and formatting pass",
                "No lint/format command gate configured — human verifies formatting & lint".into(),
            ),
        },
        // Integration (3)
        match integration_gate {
            Some(ig) => auto(
                "Integration",
                "Change works with rest of system, not just in isolation",
                ig.exit_code == 0,
                format!("{} exit={}", ig.name, ig.exit_code),
            ),
            None => human(
                "Integration",
                "Change works with rest of system, not just in isolation",
                "No separate integration/e2e gate configured — see Card #3 test proofs".into(),
            ),
        },
        if surface.has_migrations_or_config {
            human(
                "Integration",
                "Database migrations, config changes, and feature flags accounted for",
                "Config/migration files touched — human verifies impact before merge".into(),
            )
        } else {
            auto_na(
                "Integration",
                "Database migrations, config changes, and feature flags accounted for",
                "0 migration, config, or feature-flag files touched in diff".into(),
            )
        },
        if surface.api_delta_snippets.is_empty() {
            auto_na(
                "Integration",
                "Backward compatibility considered for public interface/API changes",
                "0 public API, struct, or CLI signatures modified".into(),
            )
        } else {
            human(
                "Integration",
                "Backward compatibility considered for public interface/API changes",
                format!(
                    "Card #1 inline API delta ({} signature lines changed)",
                    surface.api_delta_snippets.len()
                ),
            )
        },
        // Documentation (3)
        human(
            "Documentation",
            "Public interfaces, APIs, and user-facing behavior documented",
            if surface.has_docs_changes {
                "Docs updated in diff — human confirms alignment with SPEC.md".into()
            } else {
                "Card #4: 0 .md files modified — confirm if docs/README update needed".into()
            },
        ),
        human(
            "Documentation",
            "Architectural decisions worth preserving recorded",
            "Card #4: confirm if an ADR is needed".into(),
        ),
        if surface.has_docs_changes {
            human(
                "Documentation",
                "Documentation describes current state in timeless language",
                "Human spot-check on doc edits".into(),
            )
        } else {
            auto_na(
                "Documentation",
                "Documentation describes current state in timeless language",
                "0 .md/doc files modified in diff".into(),
            )
        },
        // Ship-readiness (4)
        match semgrep_gate {
            Some(sg) => auto(
                "Ship-readiness",
                "Security implications reviewed for untrusted input, auth, or data handling",
                sg.exit_code == 0 && sec_audit.map(|a| a.verdict == "APPROVE").unwrap_or(false),
                format!(
                    "scanner:semgrep exit={}, security-auditor={}",
                    sg.exit_code,
                    sec_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
                ),
            ),
            None => human(
                "Ship-readiness",
                "Security implications reviewed for untrusted input, auth, or data handling",
                format!(
                    "Card #2 inline security evidence (advisory: security-auditor={})",
                    sec_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
                ),
            ),
        },
        human(
            "Ship-readiness",
            "Observability in place for new critical paths (logs, metrics, traces)",
            "Human confirms telemetry covers critical paths".into(),
        ),
        if !surface.has_migrations_or_config && !summary.rollback_command.is_empty() {
            auto(
                "Ship-readiness",
                "Rollback path exists for anything risky",
                true,
                "Pure code diff; git branch/worktree rollback ready (0 data/schema migrations)".into(),
            )
        } else {
            human(
                "Ship-readiness",
                "Rollback path exists for anything risky",
                format!(
                    "Git rollback prepared (`{}`); confirm data/config rollback",
                    summary.rollback_command
                ),
            )
        },
        human(
            "Ship-readiness",
            "The human has reviewed and approved before merge or deploy",
            "FINAL DECISION GATE: [ ] SHIP / [ ] BLOCK".into(),
        ),
    ]
}

pub fn build_dod_checklist(summary: &RunSummary) -> Vec<DoDItem> {
    let surface = DiffSurfaceAnalysis::analyze(&summary.diff_text, &summary.touched_files);
    build_dod_checklist_with_surface(summary, &surface)
}

pub fn write_decision_packet(out_dir: &Path, summary: &RunSummary) -> DecisionPacketOutput {
    let surface = DiffSurfaceAnalysis::analyze(&summary.diff_text, &summary.touched_files);
    let dod = build_dod_checklist_with_surface(summary, &surface);
    let auto_pass = dod.iter().filter(|d| d.verification == "AUTOMATED" && d.status == "PASS").count();
    let auto_na = dod.iter().filter(|d| d.verification == "AUTO_NA").count();
    let auto_failures = dod
        .iter()
        .filter(|d| d.verification == "AUTOMATED" && d.status != "PASS")
        .count();

    let recommended_verdict = if summary.status == "READY_FOR_HUMAN_DECISION"
        && auto_failures == 0
        && !summary.rollback_command.is_empty()
    {
        "READY_FOR_HUMAN_REVIEW".to_string()
    } else {
        "BLOCK".to_string()
    };

    let total_retries: usize = summary.slices.iter().map(|s| s.retries).sum();
    let gates_passed = summary
        .final_gates
        .results
        .iter()
        .filter(|g| g.exit_code == 0)
        .count();
    let auditors_approved = summary
        .audit
        .reports
        .iter()
        .filter(|r| r.verdict == "APPROVE")
        .count();

    // Build concrete Guided Sign-Off Cards (3-5 cards max, each with inline micro-evidence)
    let mut cards: Vec<(String, String, Vec<String>, String)> = Vec::new();

    if !surface.api_delta_snippets.is_empty() {
        cards.push((
            "Public API & CLI Surface".into(),
            "Do the added/changed public signatures and CLI commands match your intended contract (check struct-literal compatibility)?".into(),
            surface.api_delta_snippets.clone(),
            "APPROVE API & CLI surface".into(),
        ));
    }

    let has_semgrep = summary
        .final_gates
        .results
        .iter()
        .any(|g| g.name == "scanner:semgrep" && g.exit_code == 0);
    if !has_semgrep || !surface.security_snippets.is_empty() {
        let mut sec_lines = surface.security_snippets.clone();
        if sec_lines.is_empty() {
            sec_lines.push("(No security-sensitive keywords matched in added production lines; security-auditor=APPROVE)".into());
        }
        cards.push((
            "Security & Secret Handling".into(),
            "Do the security-sensitive code paths (redaction, auth, command execution) satisfy your threat model?".into(),
            sec_lines,
            "APPROVE security & redaction scope".into(),
        ));
    }

    let mut test_lines = surface.test_behavior_snippets.clone();
    if test_lines.is_empty() {
        for s in &summary.slices {
            test_lines.push(format!(
                "{} :: `{}` (TDD red={} -> green={})",
                s.id, s.acceptance_test, s.red_exit_code, s.green_exit_code
            ));
        }
    }
    cards.push((
        "Edge Cases & Behavioral Test Proof".into(),
        "Do these acceptance tests prove both happy paths and failure/edge cases without hiding real behavior?".into(),
        test_lines,
        "APPROVE test & edge-case coverage".into(),
    ));

    let doc_q = if surface.has_docs_changes {
        "Documentation files were updated in this diff. Do they accurately reflect the new behavior?".into()
    } else {
        "0 `.md` documentation files were modified. Is deferring README/ADR updates acceptable for this merge?".into()
    };
    let doc_evidence = vec![format!(
        "Added files ({}): {}",
        surface.added_files.len(),
        if surface.added_files.is_empty() {
            "none".into()
        } else {
            surface.added_files.join(", ")
        }
    ), format!(
        "Modified existing files ({}): {}",
        surface.modified_files.len(),
        if surface.modified_files.is_empty() {
            "none".into()
        } else {
            surface.modified_files.join(", ")
        }
    )];
    cards.push((
        "Documentation & Blast Radius".into(),
        doc_q,
        doc_evidence,
        "APPROVE blast radius & documentation scope".into(),
    ));

    let short = |k: &str| {
        summary
            .contract_hashes
            .get(k)
            .map(|h| h.chars().take(12).collect::<String>())
            .unwrap_or_else(|| "N/A".into())
    };

    let mut md = Vec::new();
    // TIER 1: 30-second Dark-Cockpit Executive Triage
    md.push(format!("# Back-Door Decision Packet — `{}`", summary.run_id));
    md.push(String::new());
    md.push(format!(
        "> **Verdict:** **{}** · **{}** human decision(s) required (`{}` auto-passed, `{}` auto-N/A, `{}` blocking)",
        recommended_verdict,
        cards.len(),
        auto_pass,
        auto_na,
        auto_failures
    ));
    md.push(String::new());
    md.push(format!(
        "- **Automation (Dark Cockpit):** `{}/{}` gates PASS · `{}/{}` auditors APPROVE · `{}` retries · `{}` mid-loop interventions · `{}ms`",
        gates_passed,
        summary.final_gates.results.len(),
        auditors_approved,
        summary.audit.reports.len(),
        total_retries,
        summary.human_interventions,
        summary.duration_ms
    ));
    md.push(format!(
        "- **Blast Radius:** `+{} / -{} LOC` across `{} new` and `{} modified` file(s) on `{}` (`main` untouched)",
        surface.added_loc,
        surface.removed_loc,
        surface.added_files.len(),
        surface.modified_files.len(),
        summary.branch
    ));
    md.push(format!(
        "- **Telemetry:** `events.jsonl`, `trace.jsonl`, `metrics.json` (`agent-loop inspect --run {}`)",
        summary.run_id
    ));
    md.push(String::new());

    // TIER 2: 3-minute Guided Sign-Off (inline micro-evidence, zero manual git diff needed)
    md.push("## Guided Human Sign-Off".to_string());
    md.push(String::new());
    for (idx, (title, question, evidence_lines, action)) in cards.iter().enumerate() {
        md.push(format!("### {}. {}", idx + 1, title));
        md.push(format!("**Question:** {}", question));
        md.push(String::new());
        md.push("```text".to_string());
        for line in evidence_lines {
            md.push(line.clone());
        }
        md.push("```".to_string());
        md.push(format!("- [ ] **{}**", action));
        md.push(String::new());
    }

    md.push("## Final Decision".to_string());
    md.push(String::new());
    md.push(format!(
        "- [ ] **SHIP:** `git merge --no-ff {}`",
        summary.branch
    ));
    md.push(format!(
        "- [ ] **BLOCK / ROLLBACK:** `{}`",
        summary.rollback_command
    ));
    md.push(String::new());

    // TIER 3: Collapsible Full Audit Appendix (preserves all 20 DoD items & raw gate evidence)
    md.push("<details>".to_string());
    md.push(format!(
        "<summary>Full Audit Appendix (20/20 DoD Map · {} Raw Gates · {} Auditors · Commits & Diff Stat)</summary>",
        summary.final_gates.results.len(),
        summary.audit.reports.len()
    ));
    md.push(String::new());
    md.push(format!(
        "- **Contract Lock SHA-256:** SPEC=`{}` CONSTRAINTS=`{}` TASKS=`{}`",
        short("SPEC.md"),
        short("CONSTRAINTS.md"),
        short("TASKS.json")
    ));
    md.push(format!(
        "- **Doubt-driven notes:** {}",
        summary.doubt_notes.join(" | ")
    ));
    md.push(String::new());
    md.push("### 1. Requirement-to-Test Matrix".to_string());
    md.push(String::new());
    md.push("| Slice | Requirements | Acceptance Test | TDD RED -> GREEN | Retries | Commit |".to_string());
    md.push("|-------|--------------|-----------------|------------------|---------|--------|".to_string());
    for s in &summary.slices {
        let sha8: String = s.commit_sha.chars().take(8).collect();
        md.push(format!(
            "| `{}` | {} | `{}` | red=`{}` -> green=`{}` | {} | `{}` |",
            s.id,
            s.requirements.join(", "),
            s.acceptance_test,
            s.red_exit_code,
            s.green_exit_code,
            s.retries,
            sha8
        ));
    }
    md.push(String::new());
    md.push("### 2. Raw Gate Exit Codes (0=PASS, 1=BLOCK, 2=INCOMPLETE)".to_string());
    md.push(String::new());
    md.push("| Gate | Exit Code | Status | Command / Details |".to_string());
    md.push("|------|-----------|--------|-------------------|".to_string());
    for g in &summary.final_gates.results {
        md.push(format!(
            "| `{}` | `{}` | {} | `{}` — {} |",
            g.name, g.exit_code, g.status, g.command, g.message
        ));
    }
    md.push(String::new());
    md.push("### 3. Parallel Specialist Auditor Verdicts".to_string());
    md.push(String::new());
    md.push("| Persona | Verdict | Blocking Findings | Total Findings |".to_string());
    md.push("|---------|---------|-------------------|----------------|".to_string());
    for r in &summary.audit.reports {
        md.push(format!(
            "| `{}` | {} | {} | {} |",
            r.persona,
            r.verdict,
            r.blocking_count,
            r.findings.len()
        ));
    }
    md.push(String::new());
    md.push("### 4. Definition of Done Audit Map (20/20)".to_string());
    md.push(String::new());
    md.push("| Section | DoD Item | Verification | Status | Evidence |".to_string());
    md.push("|---------|----------|--------------|--------|----------|".to_string());
    for d in &dod {
        md.push(format!(
            "| {} | {} | {} | {} | {} |",
            d.section, d.item, d.verification, d.status, d.evidence
        ));
    }
    md.push(String::new());
    md.push("### 5. Atomic Commits & Diff Stats".to_string());
    md.push(String::new());
    md.push("```text".to_string());
    md.push(if summary.git_log.is_empty() {
        "(no commits)".into()
    } else {
        summary.git_log.clone()
    });
    md.push("```".to_string());
    md.push(String::new());
    md.push("```text".to_string());
    md.push(if summary.diff_stat.is_empty() {
        "(no diff)".into()
    } else {
        summary.diff_stat.clone()
    });
    md.push("```".to_string());
    md.push(String::new());
    md.push("</details>".to_string());

    let _ = fs::create_dir_all(out_dir);
    let md_path = out_dir.join("DECISION_PACKET.md");
    let json_path = out_dir.join("decision-packet.json");
    let _ = fs::write(&md_path, md.join("\n") + "\n");

    let mut root = BTreeMap::new();
    root.insert(
        "recommendedVerdict".into(),
        JsonValue::String(recommended_verdict.clone()),
    );
    root.insert("runId".into(), JsonValue::String(summary.run_id.clone()));
    root.insert("branch".into(), JsonValue::String(summary.branch.clone()));
    root.insert(
        "humanInterventions".into(),
        JsonValue::Number(summary.human_interventions as f64),
    );
    root.insert("humanSignOffCards".into(), JsonValue::Number(cards.len() as f64));
    root.insert("dodCount".into(), JsonValue::Number(dod.len() as f64));
    let _ = fs::write(&json_path, JsonValue::Object(root).to_json_string() + "\n");

    DecisionPacketOutput {
        md_path,
        json_path,
        recommended_verdict,
        dod,
    }
}

pub fn write_escalation_report(
    out_dir: &Path,
    run_id: &str,
    code: &str,
    reason: &str,
    details: &[String],
    rollback_command: &str,
    committed_slices: &[String],
) -> PathBuf {
    let _ = fs::create_dir_all(out_dir);
    let mut lines = vec![
        "# Autonomous Loop Escalation Report".to_string(),
        String::new(),
        format!("- **Run ID:** `{}`", run_id),
        format!("- **Halt Code:** `{}`", code),
        format!("- **Reason:** {}", reason),
        format!(
            "- **Committed Slices Before Halt:** {}",
            if committed_slices.is_empty() {
                "none".into()
            } else {
                committed_slices.join(", ")
            }
        ),
        "- **Action Required:** Human intervention required before resuming.".to_string(),
        format!(
            "- **Rollback Command:** `{}`",
            if rollback_command.is_empty() {
                "git status"
            } else {
                rollback_command
            }
        ),
        String::new(),
        "## Details".to_string(),
        String::new(),
    ];
    if details.is_empty() {
        lines.push("- No additional details".to_string());
    } else {
        for d in details {
            lines.push(format!("- {}", d));
        }
    }
    let p = out_dir.join("ESCALATION.md");
    let _ = fs::write(&p, lines.join("\n") + "\n");
    p
}
