use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::auditors::{run_parallel_audit_fan_out, AuditFinding, AuditorRunner, DEFAULT_PLUGIN_DIR};
use crate::contract::{
    detect_spec_ambiguities, parse_tasks_slices, verify_contract_lock, SliceSpec,
};
use crate::decision_packet::{
    write_decision_packet, write_escalation_report, DecisionPacketOutput, RunSummary, SliceSummary,
};
use crate::gates::{
    run_all_gates, run_command_gate, AllGatesConfig, CommandGateSpec, ScannerGateSpec,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use crate::json::{parse_json, JsonValue};
use crate::observability::TelemetryRecorder;

const MAX_PAYLOAD_BYTES: usize = 64_000;

#[derive(Debug, Clone)]
pub struct DoubtFinding {
    pub classification: String,
    pub detail: String,
}

pub trait DoubtReviewer {
    fn review(
        &self,
        artifact: &str,
        contract: &str,
        slice_id: &str,
        cycle: usize,
    ) -> Result<Vec<DoubtFinding>, String>;
}

pub trait LoopWorker {
    fn has_research(&self) -> bool {
        false
    }
    fn research(
        &self,
        _worktree_dir: &Path,
        _slice: &SliceSpec,
        _spec_text: &str,
        _constraints_text: &str,
    ) -> Result<String, String> {
        Ok(String::new())
    }
    fn write_test(
        &self,
        worktree_dir: &Path,
        slice: &SliceSpec,
        spec_text: &str,
        constraints_text: &str,
        research_digest: &str,
        attempt: usize,
    ) -> Result<(), String>;
    fn implement(
        &self,
        worktree_dir: &Path,
        slice: &SliceSpec,
        spec_text: &str,
        constraints_text: &str,
        research_digest: &str,
        attempt: usize,
        raw_error_output: &str,
    ) -> Result<(), String>;
    fn simplify(&self, _worktree_dir: &Path, _slice: &SliceSpec) -> Result<bool, String> {
        Ok(false)
    }
    fn fix_audit_findings(
        &self,
        worktree_dir: &Path,
        findings: &[AuditFinding],
        spec_text: &str,
        constraints_text: &str,
        cycle: usize,
    ) -> Result<(), String>;
}

pub struct LoopConfig {
    pub repo_dir: PathBuf,
    pub run_id: Option<String>,
    pub plugin_dir: PathBuf,
    pub worktree_root: Option<PathBuf>,
    pub max_retries_per_slice: usize,
    pub max_audit_fix_cycles: usize,
    pub max_wall_clock_ms: u64,
    pub max_stage_invocations: usize,
    pub gate_commands: Vec<CommandGateSpec>,
    pub scanners: Vec<ScannerGateSpec>,
    pub scanner_report_dir: Option<PathBuf>,
    pub keep_worktree: bool,
    pub entry_point: String,
}

impl LoopConfig {
    pub fn new(repo_dir: PathBuf) -> Self {
        Self {
            repo_dir,
            run_id: None,
            plugin_dir: PathBuf::from(DEFAULT_PLUGIN_DIR),
            worktree_root: None,
            max_retries_per_slice: 3,
            max_audit_fix_cycles: 2,
            max_wall_clock_ms: 300_000,
            max_stage_invocations: 50,
            gate_commands: vec![],
            scanners: vec![],
            scanner_report_dir: None,
            keep_worktree: true,
            entry_point: "library".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoopOutcome {
    pub status: String,
    pub exit_code: i32,
    pub halt_code: Option<String>,
    pub reason: Option<String>,
    pub branch: Option<String>,
    pub worktree_dir: Option<PathBuf>,
    pub escalation_path: Option<PathBuf>,
    pub packet: Option<DecisionPacketOutput>,
    pub run_summary: Option<RunSummary>,
}

struct GitOut {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn git(cwd: &Path, args: &[&str]) -> GitOut {
    match Command::new("git")
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
    {
        Ok(o) => GitOut {
            ok: o.status.success(),
            stdout: String::from_utf8_lossy(&o.stdout).trim().to_string(),
            stderr: String::from_utf8_lossy(&o.stderr).trim().to_string(),
        },
        Err(e) => GitOut {
            ok: false,
            stdout: String::new(),
            stderr: e.to_string(),
        },
    }
}

fn truncate_payload(s: &str) -> String {
    if s.len() <= MAX_PAYLOAD_BYTES {
        return s.to_string();
    }
    let mut end = MAX_PAYLOAD_BYTES;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n...[TRUNCATED]", &s[..end])
}

fn build_working_diff_including_untracked(worktree_dir: &Path) -> String {
    let tracked = git(worktree_dir, &["diff", "HEAD", "--"]).stdout;
    let untracked_raw = git(worktree_dir, &["ls-files", "--others", "--exclude-standard"]).stdout;
    let mut parts = Vec::new();
    if !tracked.is_empty() {
        parts.push(tracked);
    }
    for f in untracked_raw.lines().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        if let Ok(o) = Command::new("git")
            .args(["diff", "--no-index", "--", "/dev/null", f])
            .current_dir(worktree_dir)
            .output()
        {
            let s = String::from_utf8_lossy(&o.stdout).into_owned();
            if !s.is_empty() {
                parts.push(s);
            }
        }
    }
    truncate_payload(&parts.join("\n"))
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    // Howard Hinnant's civil-from-days algorithm (UTC YYYY-MM-DD, zero dependencies).
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

fn generate_readable_run_id(repo_dir: &Path) -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    let short_hex = format!("{:04x}", (dur.subsec_nanos() ^ (secs as u32)) & 0xffff);

    let raw_slug = fs::read_to_string(repo_dir.join("SPEC.md"))
        .ok()
        .and_then(|s| {
            s.lines()
                .map(|l| l.trim())
                .find(|l| l.starts_with("# "))
                .map(|l| l.trim_start_matches("# ").to_string())
        })
        .unwrap_or_else(|| "run".into());

    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in raw_slug.to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 28 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "run" } else { slug };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}-{}-{}", y, m, d, hh, mm, ss, slug, short_hex)
}

pub fn run_autonomous_loop(
    cfg: &LoopConfig,
    worker: &dyn LoopWorker,
    doubt_reviewer: Option<&dyn DoubtReviewer>,
    auditor_runner: &dyn AuditorRunner,
) -> LoopOutcome {
    let start = Instant::now();
    let run_id = cfg
        .run_id
        .clone()
        .unwrap_or_else(|| generate_readable_run_id(&cfg.repo_dir));
    if !run_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return LoopOutcome {
            status: "ESCALATED".into(),
            exit_code: 2,
            halt_code: Some("INVALID_RUN_ID".into()),
            reason: Some(format!("Invalid runId: {}", run_id)),
            branch: None,
            worktree_dir: None,
            escalation_path: None,
            packet: None,
            run_summary: None,
        };
    }

    let artifacts_dir = cfg.repo_dir.join(".loop").join("runs").join(&run_id);
    let _ = fs::create_dir_all(&artifacts_dir);
    let telemetry = RefCell::new(TelemetryRecorder::new(&artifacts_dir, &run_id, &cfg.entry_point));
    telemetry.borrow_mut().record_event("info", "run_started", None, BTreeMap::new());
    let root_span = telemetry.borrow_mut().start_span("run", None, None);

    let escalate_early = |code: &str, exit_code: i32, reason: String, details: Vec<String>| {
        let mut f = BTreeMap::new();
        f.insert("haltCode".into(), JsonValue::String(code.into()));
        f.insert("reason".into(), JsonValue::String(reason.clone()));
        telemetry.borrow_mut().record_event("error", "circuit_breaker_tripped", None, f);
        telemetry.borrow().flush_metrics();
        let esc = write_escalation_report(&artifacts_dir, &run_id, code, &reason, &details, "", &[]);
        LoopOutcome {
            status: "ESCALATED".into(),
            exit_code,
            halt_code: Some(code.into()),
            reason: Some(reason),
            branch: None,
            worktree_dir: None,
            escalation_path: Some(esc),
            packet: None,
            run_summary: None,
        }
    };

    // 1. Pre-flight: valid git repo, HEAD exists, clean working tree
    let status_res = git(&cfg.repo_dir, &["status", "--porcelain"]);
    if !status_res.ok {
        return escalate_early("NOT_A_GIT_REPO", 2, "Target is not a valid git repository".into(), vec![]);
    }
    let head_res = git(&cfg.repo_dir, &["rev-parse", "--verify", "HEAD"]);
    if !head_res.ok {
        return escalate_early("UNBORN_HEAD", 2, "Repository has no HEAD commit".into(), vec![]);
    }
    let base_sha = head_res.stdout;

    let dirty: Vec<String> = status_res
        .stdout
        .lines()
        .filter(|l| l.len() >= 3)
        .map(|l| l[3..].trim().to_string())
        .filter(|p| p != ".loop" && !p.starts_with(".loop/"))
        .collect();
    if !dirty.is_empty() {
        return escalate_early(
            "DIRTY_WORKTREE",
            2,
            "Refusing to start autonomous loop on a dirty working tree".into(),
            dirty,
        );
    }

    // 2. Contract lock + ambiguity check
    let lock_check = verify_contract_lock(&cfg.repo_dir, None);
    if !lock_check.ok {
        return escalate_early(
            "CONTRACT_LOCK_INVALID",
            lock_check.exit_code,
            lock_check.message,
            lock_check
                .violations
                .iter()
                .map(|(r, w)| format!("{}@{}", r, w))
                .collect(),
        );
    }
    let trusted_hashes = lock_check.hashes;

    let spec_text = match fs::read_to_string(cfg.repo_dir.join("SPEC.md")) {
        Ok(s) => s,
        Err(e) => return escalate_early("MALFORMED_CONTRACT", 2, e.to_string(), vec![]),
    };
    let constraints_text = match fs::read_to_string(cfg.repo_dir.join("CONSTRAINTS.md")) {
        Ok(s) => s,
        Err(e) => return escalate_early("MALFORMED_CONTRACT", 2, e.to_string(), vec![]),
    };
    let tasks_raw = match fs::read_to_string(cfg.repo_dir.join("TASKS.json")) {
        Ok(s) => s,
        Err(e) => return escalate_early("MALFORMED_CONTRACT", 2, e.to_string(), vec![]),
    };
    let tasks_val = match parse_json(&tasks_raw) {
        Ok(v) => v,
        Err(e) => return escalate_early("MALFORMED_CONTRACT", 2, e, vec![]),
    };
    let ambiguities = detect_spec_ambiguities(&spec_text, &constraints_text, &tasks_val);
    if !ambiguities.is_empty() {
        return escalate_early(
            "SPEC_AMBIGUITY",
            1,
            "Spec ambiguity or contradiction detected; halting instead of guessing silently".into(),
            ambiguities
                .iter()
                .map(|i| format!("{} ({}): {}", i.code, i.source, i.detail))
                .collect(),
        );
    }
    let slices = match parse_tasks_slices(&tasks_val) {
        Ok(s) => s,
        Err(e) => {
            return escalate_early(
                "MALFORMED_CONTRACT",
                1,
                "Invalid TASKS.json".into(),
                e.iter().map(|i| i.detail.clone()).collect(),
            );
        }
    };

    // 3. Create isolated git worktree & branch (outside repoDir, no dot-dir in path)
    let branch = format!("loop/{}", run_id);
    let wt_base = cfg
        .worktree_root
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("agent-loop-worktrees"));
    let _ = fs::create_dir_all(&wt_base);
    let worktree_dir = wt_base.join(&run_id);
    let rollback_cmd = format!(
        "git -C \"{}\" worktree remove --force \"{}\" && git -C \"{}\" branch -D {}",
        cfg.repo_dir.display(),
        worktree_dir.display(),
        cfg.repo_dir.display(),
        branch
    );

    let wt_str = worktree_dir.to_string_lossy().into_owned();
    let wt_add = git(&cfg.repo_dir, &["worktree", "add", "-b", &branch, &wt_str, &base_sha]);
    if !wt_add.ok {
        return escalate_early(
            "WORKTREE_CREATE_FAILED",
            2,
            format!("Failed to create isolated worktree: {}", wt_add.stderr),
            vec![],
        );
    }

    let remaining_ms = || -> u64 {
        let elapsed = start.elapsed().as_millis() as u64;
        cfg.max_wall_clock_ms.saturating_sub(elapsed).max(1)
    };

    let mut stage_invocations: usize = 0;
    let mut slice_summaries: Vec<SliceSummary> = Vec::new();
    let mut doubt_notes: Vec<String> = vec!["Cross-model skipped: non-interactive context.".into()];

    let fail_loop = |code: &str,
                     reason: String,
                     details: Vec<String>,
                     summaries: &[SliceSummary]|
     -> LoopOutcome {
        let mut f = BTreeMap::new();
        f.insert("haltCode".into(), JsonValue::String(code.into()));
        f.insert("reason".into(), JsonValue::String(reason.clone()));
        telemetry.borrow_mut().record_event("error", "circuit_breaker_tripped", None, f);
        telemetry.borrow().flush_metrics();
        let committed: Vec<String> = summaries.iter().map(|s| s.id.clone()).collect();
        let esc = write_escalation_report(
            &artifacts_dir,
            &run_id,
            code,
            &reason,
            &details,
            &rollback_cmd,
            &committed,
        );
        if !cfg.keep_worktree {
            if worktree_dir.exists() {
                let _ = git(&cfg.repo_dir, &["worktree", "remove", "--force", &wt_str]);
            }
            let _ = git(&cfg.repo_dir, &["branch", "-D", &branch]);
        }
        LoopOutcome {
            status: "ESCALATED".into(),
            exit_code: if code == "INCOMPLETE_EVIDENCE" { 2 } else { 1 },
            halt_code: Some(code.into()),
            reason: Some(reason),
            branch: Some(branch.clone()),
            worktree_dir: Some(worktree_dir.clone()),
            escalation_path: Some(esc),
            packet: None,
            run_summary: None,
        }
    };

    let rollback_uncommitted = || -> Result<(), String> {
        let r1 = git(&worktree_dir, &["reset", "--hard", "HEAD"]);
        let r2 = git(&worktree_dir, &["clean", "-fd"]);
        if !r1.ok || !r2.ok {
            return Err(format!("Rollback failed: {} {}", r1.stderr, r2.stderr));
        }
        Ok(())
    };

    let all_allowed_paths: Option<Vec<String>> = if slices
        .iter()
        .all(|s| s.allowed_paths.as_ref().map(|v| !v.is_empty()).unwrap_or(false))
    {
        let set: BTreeSet<String> = slices
            .iter()
            .flat_map(|s| s.allowed_paths.clone().unwrap_or_default())
            .collect();
        Some(set.into_iter().collect())
    } else {
        None
    };

    let verify_slice_and_gates = |slice: Option<&SliceSpec>,
                                  scope_base: &str,
                                  allowed: Option<&[String]>,
                                  completed: &[SliceSpec]| {
        let mut cmds: Vec<CommandGateSpec> = completed
            .iter()
            .map(|cs| CommandGateSpec {
                name: format!("final-acceptance:{}", cs.id),
                command: cs.acceptance_test.clone(),
                timeout_ms: 60_000,
            })
            .collect();
        if let Some(s) = slice {
            cmds.push(CommandGateSpec {
                name: format!("green:{}", s.id),
                command: s.acceptance_test.clone(),
                timeout_ms: 60_000,
            });
        }
        cmds.extend(cfg.gate_commands.iter().cloned());

        let report_dir = cfg
            .scanner_report_dir
            .as_deref()
            .unwrap_or(&artifacts_dir);

        run_all_gates(
            &worktree_dir,
            &AllGatesConfig {
                base_ref: &base_sha,
                scope_base_ref: scope_base,
                expected_hashes: Some(&trusted_hashes),
                allowed_paths: allowed,
                test_files_only: false,
                commands: &cmds,
                scanners: &cfg.scanners,
                scanner_report_dir: Some(report_dir),
                remaining_budget_ms: remaining_ms(),
            },
        )
    };

    // 4. Inner deterministic loop over ordered slices
    for slice in &slices {
        let mut retries: usize = 0;
        let mut prev_failure_count: usize = usize::MAX;
        let mut seen_sigs: HashSet<String> = HashSet::new();
        let mut red_exit_code: Option<i32> = None;
        let mut green_exit_code: i32;
        let mut last_err = String::new();
        let mut research_digest = String::new();
        let mut research_completed = false;
        let mut slice_done = false;

        // Stage 0: Read-only research isolation (Pattern 5 + source-driven-development)
        if worker.has_research() {
            if start.elapsed().as_millis() as u64 > cfg.max_wall_clock_ms {
                return fail_loop("WALL_CLOCK_CAP", "Wall-clock budget exceeded".into(), vec![], &slice_summaries);
            }
            if stage_invocations >= cfg.max_stage_invocations {
                return fail_loop("STAGE_CAP", "Stage invocation cap exceeded".into(), vec![], &slice_summaries);
            }
            stage_invocations += 1;
            let res_span = telemetry.borrow_mut().start_span("research", Some(&slice.id), Some(&root_span.span_id));
            let raw_digest = match worker.research(&worktree_dir, slice, &spec_text, &constraints_text) {
                Ok(d) => d,
                Err(e) => return fail_loop("RESEARCH_ERROR", e, vec![], &slice_summaries),
            };
            let post_res = git(&worktree_dir, &["status", "--porcelain"]);
            if !post_res.ok || !post_res.stdout.is_empty() {
                let _ = rollback_uncommitted();
                return fail_loop(
                    "RESEARCH_MUTATION_VIOLATION",
                    format!("Read-only research stage mutated worktree on {}", slice.id),
                    vec![post_res.stdout],
                    &slice_summaries,
                );
            }
            research_digest = truncate_payload(&raw_digest);
            telemetry.borrow_mut().finish_span(res_span, "ok", Some(0), "research digest produced");
            research_completed = true;
        }

        while retries <= cfg.max_retries_per_slice {
            if start.elapsed().as_millis() as u64 > cfg.max_wall_clock_ms {
                return fail_loop("WALL_CLOCK_CAP", "Wall-clock budget exceeded".into(), vec![], &slice_summaries);
            }
            if stage_invocations >= cfg.max_stage_invocations {
                return fail_loop("STAGE_CAP", "Stage invocation cap exceeded".into(), vec![], &slice_summaries);
            }
            stage_invocations += 1;

            // Stage A: TDD RED
            if red_exit_code != Some(1) {
                let red_span = telemetry.borrow_mut().start_span("tdd_red", Some(&slice.id), Some(&root_span.span_id));
                if let Err(e) = worker.write_test(
                    &worktree_dir,
                    slice,
                    &spec_text,
                    &constraints_text,
                    &research_digest,
                    retries,
                ) {
                    let _ = rollback_uncommitted();
                    return fail_loop("WORKER_ERROR", e, vec![], &slice_summaries);
                }
                let red_floor = run_all_gates(
                    &worktree_dir,
                    &AllGatesConfig {
                        base_ref: &base_sha,
                        scope_base_ref: "HEAD",
                        expected_hashes: Some(&trusted_hashes),
                        allowed_paths: slice.allowed_paths.as_deref(),
                        test_files_only: true,
                        commands: &[],
                        scanners: &[],
                        scanner_report_dir: None,
                        remaining_budget_ms: remaining_ms(),
                    },
                );
                if red_floor.overall_exit_code != 0 {
                    let _ = rollback_uncommitted();
                    return fail_loop(
                        "ANTI_GAMING_BLOCK",
                        format!("TDD RED violated anti-gaming/scope gates on {}", slice.id),
                        red_floor
                            .results
                            .iter()
                            .filter(|r| r.exit_code != 0)
                            .map(|r| format!("{}: {}", r.name, r.message))
                            .collect(),
                        &slice_summaries,
                    );
                }
                let red_gate = run_command_gate(
                    &format!("red:{}", slice.id),
                    &slice.acceptance_test,
                    &worktree_dir,
                    remaining_ms().min(60_000),
                );
                red_exit_code = Some(red_gate.exit_code);
                telemetry.borrow_mut().record_gate(&red_gate.name, red_gate.exit_code, 0);
                telemetry.borrow_mut().finish_span(red_span, if red_gate.exit_code == 1 { "ok" } else { "error" }, Some(red_gate.exit_code), &red_gate.message);
                if red_gate.exit_code == 0 && !slice.allow_already_green {
                    let _ = rollback_uncommitted();
                    return fail_loop(
                        "TDD_RED_NOT_OBSERVED",
                        format!(
                            "TDD RED not observed: acceptance test passed before implementation on {}",
                            slice.id
                        ),
                        vec![],
                        &slice_summaries,
                    );
                }
                if red_gate.exit_code == 2 {
                    let _ = rollback_uncommitted();
                    return fail_loop(
                        "INCOMPLETE_EVIDENCE",
                        format!("TDD RED runner unusable (exit 2) on {}", slice.id),
                        vec![red_gate.stderr],
                        &slice_summaries,
                    );
                }
            }

            // Stage B: incremental-implementation (GREEN)
            stage_invocations += 1;
            let impl_span = telemetry.borrow_mut().start_span("implement", Some(&slice.id), Some(&root_span.span_id));
            if let Err(e) = worker.implement(
                &worktree_dir,
                slice,
                &spec_text,
                &constraints_text,
                &research_digest,
                retries,
                &truncate_payload(&last_err),
            ) {
                let _ = rollback_uncommitted();
                return fail_loop("WORKER_ERROR", e, vec![], &slice_summaries);
            }

            // Stage C: verify acceptance test + all fail-closed gates
            telemetry.borrow_mut().finish_span(impl_span, "ok", Some(0), "implementation step finished");
            let gate_res = verify_slice_and_gates(
                Some(slice),
                "HEAD",
                slice.allowed_paths.as_deref(),
                &[],
            );
            green_exit_code = gate_res
                .results
                .iter()
                .find(|r| r.name == format!("green:{}", slice.id))
                .map(|r| r.exit_code)
                .unwrap_or(2);

            for gr in &gate_res.results { telemetry.borrow_mut().record_gate(&gr.name, gr.exit_code, 0); }
            let failed: Vec<_> = gate_res.results.iter().filter(|r| r.exit_code != 0).collect();

            if failed.is_empty() {
                // Stage D: doubt-driven-development
                if let Some(reviewer) = doubt_reviewer {
                    let mut doubt_cycle = 0;
                    let mut zero_actionable_streak = 0;
                    let mut unresolved = false;
                    while doubt_cycle < 3 {
                        stage_invocations += 1;
                        doubt_cycle += 1;
                        let diff = build_working_diff_including_untracked(&worktree_dir);
                        let contract = truncate_payload(&format!("{}\n---\n{}", spec_text, constraints_text));
                        let findings = match reviewer.review(&diff, &contract, &slice.id, doubt_cycle) {
                            Ok(f) => f,
                            Err(e) => {
                                let _ = rollback_uncommitted();
                                return fail_loop("DOUBT_ERROR", e, vec![], &slice_summaries);
                            }
                        };
                        let actionable: Vec<_> = findings
                            .iter()
                            .filter(|f| f.classification == "actionable")
                            .collect();
                        let substantive_count = findings
                            .iter()
                            .filter(|f| f.classification != "trivial")
                            .count();

                        if actionable.is_empty() {
                            unresolved = false;
                            if substantive_count > 0 {
                                zero_actionable_streak += 1;
                                if zero_actionable_streak >= 2 {
                                    let _ = rollback_uncommitted();
                                    return fail_loop(
                                        "DOUBT_THEATER_ESCALATION",
                                        format!("Doubt theater detected on {}", slice.id),
                                        vec![],
                                        &slice_summaries,
                                    );
                                }
                                continue;
                            }
                            break;
                        }
                        zero_actionable_streak = 0;
                        unresolved = true;
                        stage_invocations += 1;
                        let details_str = actionable
                            .iter()
                            .map(|f| f.detail.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        if let Err(e) = worker.implement(
                            &worktree_dir,
                            slice,
                            &spec_text,
                            &constraints_text,
                            &research_digest,
                            retries,
                            &truncate_payload(&details_str),
                        ) {
                            let _ = rollback_uncommitted();
                            return fail_loop("WORKER_ERROR", e, vec![], &slice_summaries);
                        }
                        let post_doubt = verify_slice_and_gates(
                            Some(slice),
                            "HEAD",
                            slice.allowed_paths.as_deref(),
                            &[],
                        );
                        if post_doubt.overall_exit_code != 0 {
                            let _ = rollback_uncommitted();
                            return fail_loop(
                                "DOUBT_FIX_REGRESSION",
                                format!("Doubt fix broke gates on {}", slice.id),
                                vec![],
                                &slice_summaries,
                            );
                        }
                    }
                    if unresolved {
                        let _ = rollback_uncommitted();
                        return fail_loop(
                            "DOUBT_UNRESOLVED",
                            format!("Unresolved doubt findings after 3 cycles on {}", slice.id),
                            vec![],
                            &slice_summaries,
                        );
                    }
                    doubt_notes.push(format!("{}: {} doubt cycle(s)", slice.id, doubt_cycle));
                }

                // Stage E: code-simplification + re-verify
                match worker.simplify(&worktree_dir, slice) {
                    Ok(true) => {
                        stage_invocations += 1;
                        let post_simp = verify_slice_and_gates(
                            Some(slice),
                            "HEAD",
                            slice.allowed_paths.as_deref(),
                            &[],
                        );
                        if post_simp.overall_exit_code != 0 {
                            let _ = rollback_uncommitted();
                            return fail_loop(
                                "SIMPLIFICATION_REGRESSION",
                                format!("Simplification broke gates on {}", slice.id),
                                vec![],
                                &slice_summaries,
                            );
                        }
                    }
                    Ok(false) => {}
                    Err(e) => {
                        let _ = rollback_uncommitted();
                        return fail_loop("SIMPLIFY_ERROR", e, vec![], &slice_summaries);
                    }
                }

                // Atomic commit
                let add_res = git(&worktree_dir, &["add", "--all"]);
                let commit_msg = format!("feat({}): {}", slice.id, slice.title);
                let commit_res = git(&worktree_dir, &["commit", "-m", &commit_msg]);
                if !add_res.ok || !commit_res.ok {
                    return fail_loop(
                        "GIT_COMMIT_FAILED",
                        format!("git commit failed on {}: {}", slice.id, commit_res.stderr),
                        vec![],
                        &slice_summaries,
                    );
                }
                let commit_sha = git(&worktree_dir, &["rev-parse", "HEAD"]).stdout;
                slice_summaries.push(SliceSummary {
                    id: slice.id.clone(),
                    title: slice.title.clone(),
                    requirements: slice.requirements.clone(),
                    acceptance_test: slice.acceptance_test.clone(),
                    research_completed,
                    red_exit_code: red_exit_code.unwrap_or(2),
                    green_exit_code,
                    retries,
                    commit_sha,
                    status: "DONE".into(),
                });
                slice_done = true;
                break;
            }

            // Fail-closed checks
            if failed.iter().any(|g| g.exit_code == 2) {
                let _ = rollback_uncommitted();
                return fail_loop(
                    "INCOMPLETE_EVIDENCE",
                    format!("Fail-closed exit 2 (incomplete evidence) on {}", slice.id),
                    failed.iter().map(|g| format!("{}: {}", g.name, g.message)).collect(),
                    &slice_summaries,
                );
            }
            if failed.iter().any(|g| g.name == "contract-lock") {
                let _ = rollback_uncommitted();
                return fail_loop(
                    "CONTRACT_TAMPER",
                    format!("Contract tampering detected on {}", slice.id),
                    vec![],
                    &slice_summaries,
                );
            }

            let has_structured = failed.iter().any(|g| !g.violations.is_empty());
            let failure_count: usize = failed.iter().map(|g| g.violations.len().max(1)).sum();
            let mut sig_parts: Vec<String> = failed
                .iter()
                .map(|g| {
                    let detail = if !g.fingerprint.is_empty() {
                        g.fingerprint.clone()
                    } else {
                        let mut v: Vec<String> = g
                            .violations
                            .iter()
                            .map(|(r, w)| format!("{}@{}", r, w))
                            .collect();
                        v.sort();
                        v.join(",")
                    };
                    format!("{}:{}:{}", g.name, g.exit_code, detail)
                })
                .collect();
            sig_parts.sort();
            let sig = sig_parts.join("|");

            last_err = failed
                .iter()
                .map(|g| {
                    let body = if !g.stderr.is_empty() {
                        &g.stderr
                    } else if !g.stdout.is_empty() {
                        &g.stdout
                    } else {
                        &g.message
                    };
                    format!("[{} exit={}] {}", g.name, g.exit_code, body)
                })
                .collect::<Vec<_>>()
                .join("\n");

            if retries > 0 && (seen_sigs.contains(&sig) || (has_structured && failure_count >= prev_failure_count)) {
                let _ = rollback_uncommitted();
                return fail_loop(
                    "OSCILLATION_HALT",
                    format!(
                        "Oscillation or non-decreasing failure count on {} ({} -> {})",
                        slice.id, prev_failure_count, failure_count
                    ),
                    vec![sig],
                    &slice_summaries,
                );
            }
            seen_sigs.insert(sig);
            prev_failure_count = failure_count;
            retries += 1;
        }

        if !slice_done {
            let _ = rollback_uncommitted();
            return fail_loop(
                "MAX_RETRIES_EXCEEDED",
                format!("Max retries ({}) exceeded on slice {}", cfg.max_retries_per_slice, slice.id),
                vec![last_err],
                &slice_summaries,
            );
        }
    }

    // 5. Parallel Specialist Auditor Fan-Out + Bounded Audit-Fix Cycle
    let mut audit_cycle: usize = 0;
    let mut seen_audit_sigs: HashSet<String> = HashSet::new();
    let mut prev_audit_count: usize = usize::MAX;
    let final_audit;

    loop {
        if stage_invocations >= cfg.max_stage_invocations {
            return fail_loop("STAGE_CAP", "Stage invocation cap exceeded".into(), vec![], &slice_summaries);
        }
        stage_invocations += 1;
        let range = format!("{}..HEAD", base_sha);
        let diff_text = truncate_payload(&git(&worktree_dir, &["diff", &range]).stdout);
        let touched: Vec<String> = git(&worktree_dir, &["diff", "--name-only", "--no-renames", &range])
            .stdout
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();

        let audit_res = match run_parallel_audit_fan_out(
            &worktree_dir,
            &diff_text,
            &touched,
            &cfg.plugin_dir,
            auditor_runner,
        ) {
            Ok(r) => r,
            Err(e) => return fail_loop("INCOMPLETE_EVIDENCE", e, vec![], &slice_summaries),
        };

        for rep in &audit_res.reports { telemetry.borrow_mut().record_auditor(&rep.persona, &rep.verdict, rep.blocking_count, 0); }
        if audit_res.passed {
            final_audit = audit_res;
            break;
        }

        let mut asig_parts: Vec<String> = audit_res
            .blocking_findings
            .iter()
            .map(|f| format!("{}:{}:{}:{}", f.persona, f.rule, f.file, f.line))
            .collect();
        asig_parts.sort();
        let asig = asig_parts.join("|");

        if audit_cycle > 0
            && (seen_audit_sigs.contains(&asig) || audit_res.blocking_findings.len() >= prev_audit_count)
        {
            return fail_loop(
                "AUDIT_OSCILLATION_HALT",
                format!(
                    "Audit-fix oscillation or non-decreasing findings ({} -> {})",
                    prev_audit_count,
                    audit_res.blocking_findings.len()
                ),
                vec![asig],
                &slice_summaries,
            );
        }
        seen_audit_sigs.insert(asig);
        prev_audit_count = audit_res.blocking_findings.len();

        if audit_cycle == cfg.max_audit_fix_cycles {
            return fail_loop(
                "AUDIT_BLOCK",
                format!("Blocking auditor findings unresolved after {} fix cycle(s)", audit_cycle),
                audit_res
                    .blocking_findings
                    .iter()
                    .map(|f| format!("[{}] {}:{} {}", f.severity, f.file, f.line, f.rule))
                    .collect(),
                &slice_summaries,
            );
        }

        if stage_invocations >= cfg.max_stage_invocations {
            return fail_loop("STAGE_CAP", "Stage invocation cap exceeded".into(), vec![], &slice_summaries);
        }
        stage_invocations += 1;
        if let Err(e) = worker.fix_audit_findings(
            &worktree_dir,
            &audit_res.blocking_findings,
            &spec_text,
            &constraints_text,
            audit_cycle + 1,
        ) {
            let _ = rollback_uncommitted();
            return fail_loop("AUDIT_FIX_ERROR", e, vec![], &slice_summaries);
        }

        let post_fix = verify_slice_and_gates(None, "HEAD", all_allowed_paths.as_deref(), &slices);
        if post_fix.overall_exit_code != 0 {
            let _ = rollback_uncommitted();
            return fail_loop(
                "AUDIT_FIX_GATE_FAIL",
                "Audit fix violated verification gates".into(),
                post_fix
                    .results
                    .iter()
                    .filter(|r| r.exit_code != 0)
                    .map(|r| format!("{}: {}", r.name, r.message))
                    .collect(),
                &slice_summaries,
            );
        }

        let add_fix = git(&worktree_dir, &["add", "--all"]);
        let fix_msg = format!("fix(audit): resolve blocking findings cycle {}", audit_cycle + 1);
        let commit_fix = git(&worktree_dir, &["commit", "-m", &fix_msg]);
        if !add_fix.ok || !commit_fix.ok {
            return fail_loop(
                "GIT_COMMIT_FAILED",
                format!("Audit fix git commit failed: {}", commit_fix.stderr),
                vec![],
                &slice_summaries,
            );
        }
        audit_cycle += 1;
    }

    // 6. Final fail-closed gates + Decision Packet
    let final_gates = verify_slice_and_gates(None, &base_sha, all_allowed_paths.as_deref(), &slices);
    if final_gates.overall_exit_code != 0 {
        return fail_loop(
            "FINAL_GATE_FAIL",
            format!("Final verification gates failed with exit {}", final_gates.overall_exit_code),
            final_gates
                .results
                .iter()
                .filter(|r| r.exit_code != 0)
                .map(|r| format!("{}: {}", r.name, r.message))
                .collect(),
            &slice_summaries,
        );
    }

    let range = format!("{}..HEAD", base_sha);
    let git_log = git(&worktree_dir, &["log", "--oneline", &range]).stdout;
    let diff_stat = git(&worktree_dir, &["diff", "--stat", &range]).stdout;
    let diff_text = git(&worktree_dir, &["diff", "--no-renames", &range]).stdout;
    let touched_files: Vec<String> = git(&worktree_dir, &["diff", "--name-only", "--no-renames", &range])
        .stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    let run_summary = RunSummary {
        run_id: run_id.clone(),
        status: "READY_FOR_HUMAN_DECISION".into(),
        human_interventions: 0,
        branch: branch.clone(),
        worktree_dir: worktree_dir.clone(),
        base_sha,
        spec_text: spec_text.clone(),
        contract_hashes: trusted_hashes,
        slices: slice_summaries,
        final_gates,
        audit: final_audit,
        git_log,
        diff_stat,
        diff_text,
        touched_files,
        rollback_command: rollback_cmd,
        doubt_notes,
        duration_ms: start.elapsed().as_millis(),
    };

    telemetry.borrow_mut().finish_span(root_span, "ok", Some(0), "run ready for human decision");
    telemetry.borrow_mut().record_event("info", "run_finished", None, BTreeMap::new());
    telemetry.borrow().flush_metrics();
    let packet = write_decision_packet(&artifacts_dir, &run_summary);

    if !cfg.keep_worktree {
        let _ = git(&cfg.repo_dir, &["worktree", "remove", "--force", &wt_str]);
    }

    LoopOutcome {
        status: "READY_FOR_HUMAN_DECISION".into(),
        exit_code: 0,
        halt_code: None,
        reason: None,
        branch: Some(branch),
        worktree_dir: Some(worktree_dir),
        escalation_path: None,
        packet: Some(packet),
        run_summary: Some(run_summary),
    }
}
