use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use crate::auditors::AuditFanOutResult;
use crate::gates::AllGatesResult;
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

pub fn build_dod_checklist(summary: &RunSummary) -> Vec<DoDItem> {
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
                "Human verifies edge/error coverage (advisory: test-engineer={})",
                test_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
            ),
        ),
        // Quality (5)
        human(
            "Quality",
            "Code reveals intent through naming and structure",
            format!(
                "Human spot-check (advisory: code-reviewer={})",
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
                    "Human verifies no duplicated logic (advisory: code-reviewer={})",
                    code_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
                ),
            ),
        },
        human(
            "Quality",
            "No dead code, debug output, or commented-out blocks left behind",
            format!(
                "Automated floor-guard exit={}, code-reviewer={}; human confirms no dead code/commented blocks",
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
                "No integration/e2e gate configured — human verifies system integration".into(),
            ),
        },
        human(
            "Integration",
            "Database migrations, config changes, and feature flags accounted for",
            "Human verifies config/migration impact before merge".into(),
        ),
        human(
            "Integration",
            "Backward compatibility considered for public interface/API changes",
            "Human confirms public API compatibility".into(),
        ),
        // Documentation (3)
        human(
            "Documentation",
            "Public interfaces, APIs, and user-facing behavior documented",
            "Human confirms docs match SPEC.md".into(),
        ),
        human(
            "Documentation",
            "Architectural decisions worth preserving recorded",
            "Human confirms ADR requirement (if any)".into(),
        ),
        human(
            "Documentation",
            "Documentation describes current state in timeless language",
            "Human spot-check on doc edits".into(),
        ),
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
                    "Advisory: security-auditor={} (no semgrep scanner gate); human confirms security review",
                    sec_audit.map(|a| a.verdict.as_str()).unwrap_or("MISSING")
                ),
            ),
        },
        human(
            "Ship-readiness",
            "Observability in place for new critical paths (logs, metrics, traces)",
            "Human confirms observability for production paths".into(),
        ),
        human(
            "Ship-readiness",
            "Rollback path exists for anything risky",
            format!(
                "Git rollback prepared (`{}`); human confirms rollback covers data/config/deploy risk",
                summary.rollback_command
            ),
        ),
        human(
            "Ship-readiness",
            "The human has reviewed and approved before merge or deploy",
            "BACK-DOOR GATE: [ ] APPROVE / [ ] REJECT".into(),
        ),
    ]
}

pub fn write_decision_packet(out_dir: &Path, summary: &RunSummary) -> DecisionPacketOutput {
    let dod = build_dod_checklist(summary);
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

    let short = |k: &str| {
        summary
            .contract_hashes
            .get(k)
            .map(|h| h.chars().take(12).collect::<String>())
            .unwrap_or_else(|| "N/A".into())
    };

    let mut md = Vec::new();
    md.push("# Back-Door Decision Packet".to_string());
    md.push(String::new());
    md.push(format!("- **Run ID:** `{}`", summary.run_id));
    md.push(format!("- **Recommended Verdict:** **{}**", recommended_verdict));
    md.push(format!(
        "- **Branch / Worktree:** `{}` (`{}`)",
        summary.branch,
        summary.worktree_dir.display()
    ));
    md.push(format!(
        "- **Contract Lock SHA-256:** SPEC=`{}` CONSTRAINTS=`{}` TASKS=`{}`",
        short("SPEC.md"),
        short("CONSTRAINTS.md"),
        short("TASKS.json")
    ));
    md.push(format!(
        "- **Mid-Loop Human Interventions:** `{}`",
        summary.human_interventions
    ));
    md.push(format!("- **Duration:** {}ms", summary.duration_ms));
    md.push(String::new());
    md.push("## 1. Requirement-to-Test Matrix".to_string());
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
    md.push("## 2. Raw Gate Exit Codes (0=PASS, 1=BLOCK, 2=INCOMPLETE)".to_string());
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
    md.push("## 3. Parallel Specialist Auditor Verdicts".to_string());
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
    md.push("## 4. Definition of Done Audit Map (Zero Unverified Claims)".to_string());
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
    md.push("## 5. Atomic Commits & Diff Stats".to_string());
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
    md.push("## 6. Risk & Rollback Plan".to_string());
    md.push(String::new());
    md.push(format!(
        "- Isolated execution branch: `{}` (base branch untouched until human merge).",
        summary.branch
    ));
    md.push(format!("- Rollback command: `{}`", summary.rollback_command));
    md.push(format!(
        "- Doubt-driven notes: {}",
        summary.doubt_notes.join(" | ")
    ));
    md.push(String::new());
    md.push("## 7. Human Sign-Off".to_string());
    md.push(String::new());
    md.push("- [ ] Verified Requirement-to-Test Matrix and raw gate exit codes".to_string());
    md.push("- [ ] Verified all `HUMAN_SIGN_OFF` DoD items above".to_string());
    md.push(format!(
        "- [ ] Decision: **SHIP (merge `{}`)** or **BLOCK (run rollback command)**",
        summary.branch
    ));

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
    root.insert(
        "dodCount".into(),
        JsonValue::Number(dod.len() as f64),
    );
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
