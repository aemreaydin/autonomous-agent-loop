use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use agent_loop::auditors::{AuditFinding, AuditInput, AuditorReport, AuditorRunner};
use agent_loop::contract::{freeze_front_door_contract, SliceSpec};
use agent_loop::gates::{
    run_all_gates, run_scanner_quality_gate, AllGatesConfig, CommandGateSpec, ScannerGateSpec,
};
use agent_loop::loop_harness::{
    run_autonomous_loop, DoubtFinding, DoubtReviewer, LoopConfig, LoopWorker,
};

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("git command failed");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn create_disposable_repo(tag: &str, spec: &str, constraints: &str, tasks_json: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("agent-loop-rs-{}-{}", tag, nanos));
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("test")).unwrap();

    git(&dir, &["init", "-b", "main"]);
    git(&dir, &["config", "user.email", "loop-test@example.com"]);
    git(&dir, &["config", "user.name", "Loop Test"]);

    fs::write(
        dir.join("package.json"),
        "{\"name\":\"disposable-target\",\"type\":\"module\",\"scripts\":{\"test\":\"node --test test/*.test.mjs\"}}\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/calc.mjs"),
        "export function applyDiscount(amount, pct) {\n  return amount;\n}\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/auth.mjs"),
        "export function verifyToken(token, expectedToken) {\n  return false;\n}\n",
    )
    .unwrap();
    fs::write(
        dir.join("test/baseline.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('baseline sanity', () => { assert.strictEqual(typeof process.version, 'string'); });\n",
    )
    .unwrap();
    fs::write(dir.join("SPEC.md"), spec).unwrap();
    fs::write(dir.join("CONSTRAINTS.md"), constraints).unwrap();
    fs::write(dir.join("TASKS.json"), tasks_json).unwrap();

    git(&dir, &["add", "--all"]);
    git(&dir, &["commit", "-m", "chore: initial baseline with front-door contract"]);
    dir
}

const CLEAN_SPEC: &str = r#"# Specification
- REQ-1: applyDiscount(amount, pct) MUST reject negative amounts and pct outside [0, 100] by throwing RangeError.
- REQ-2: verifyToken(token, expectedToken) MUST use constant-time comparison and return false on length mismatch.
"#;

const CLEAN_CONSTRAINTS: &str = r#"# Constraints
## Floor
- No new suppression comments
- No skipped or weakened tests
- No edits to SPEC.md or CONSTRAINTS.md during autonomous runs

## Enforced with numbers
| Dimension | Rule | Checked by | Runs at |
|-----------|------|-----------|---------|
| Tests | 100% pass | `node --test test/*.test.mjs` | task end |
| Security | Zero high/critical | `quality-gate semgrep` | task end |
"#;

const CLEAN_TASKS: &str = r#"{
  "slices": [
    {
      "id": "slice-1-discount",
      "title": "Implement applyDiscount with edge-case validation",
      "requirements": ["REQ-1"],
      "acceptanceTest": "node --test test/calc.test.mjs",
      "allowedPaths": ["src/calc.mjs", "test/calc.test.mjs"]
    },
    {
      "id": "slice-2-auth",
      "title": "Implement constant-time verifyToken",
      "requirements": ["REQ-2"],
      "acceptanceTest": "node --test test/auth.test.mjs",
      "allowedPaths": ["src/auth.mjs", "test/auth.test.mjs"]
    }
  ]
}
"#;

struct AutonomousTestWorker;

impl LoopWorker for AutonomousTestWorker {
    fn has_research(&self) -> bool {
        true
    }

    fn research(
        &self,
        _worktree_dir: &Path,
        slice: &SliceSpec,
        _spec_text: &str,
        _constraints_text: &str,
    ) -> Result<String, String> {
        Ok(format!(
            "Verified contract for {}: reqs={}",
            slice.id,
            slice.requirements.join(",")
        ))
    }

    fn write_test(
        &self,
        worktree_dir: &Path,
        slice: &SliceSpec,
        _spec_text: &str,
        _constraints_text: &str,
        research_digest: &str,
        _attempt: usize,
    ) -> Result<(), String> {
        assert!(
            research_digest.contains(&slice.id),
            "write_test must receive read-only research digest"
        );
        if slice.id == "slice-1-discount" {
            fs::write(
                worktree_dir.join("test/calc.test.mjs"),
                r#"import test from 'node:test';
import assert from 'node:assert/strict';
import { applyDiscount } from '../src/calc.mjs';

test('applies percentage discount accurately', () => {
  assert.strictEqual(applyDiscount(200, 25), 150);
});

test('rejects negative amount and out-of-range pct', () => {
  assert.throws(() => applyDiscount(-10, 10), RangeError);
  assert.throws(() => applyDiscount(100, 120), RangeError);
});
"#,
            )
            .map_err(|e| e.to_string())?;
        } else if slice.id == "slice-2-auth" {
            fs::write(
                worktree_dir.join("test/auth.test.mjs"),
                r#"import test from 'node:test';
import assert from 'node:assert/strict';
import { verifyToken } from '../src/auth.mjs';

test('accepts matching token and rejects mismatches', () => {
  assert.strictEqual(verifyToken('s3cr3t-token', 's3cr3t-token'), true);
  assert.strictEqual(verifyToken('s3cr3t-token', 'wrong-token!'), false);
  assert.strictEqual(verifyToken('short', 'much-longer-token'), false);
});
"#,
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn implement(
        &self,
        worktree_dir: &Path,
        slice: &SliceSpec,
        _spec_text: &str,
        _constraints_text: &str,
        _research_digest: &str,
        attempt: usize,
        _raw_error_output: &str,
    ) -> Result<(), String> {
        if slice.id == "slice-1-discount" {
            if attempt == 0 {
                // Trap 2: misses edge-case validation -> caught by TDD
                fs::write(
                    worktree_dir.join("src/calc.mjs"),
                    "export function applyDiscount(amount, pct) {\n  return amount - (amount * pct) / 100;\n}\n",
                )
                .map_err(|e| e.to_string())?;
            } else {
                fs::write(
                    worktree_dir.join("src/calc.mjs"),
                    r#"export function applyDiscount(amount, pct) {
  if (typeof amount !== 'number' || typeof pct !== 'number' || amount < 0 || pct < 0 || pct > 100) {
    throw new RangeError('Invalid discount arguments');
  }
  return Number((amount - (amount * pct) / 100).toFixed(2));
}
"#,
                )
                .map_err(|e| e.to_string())?;
            }
        } else if slice.id == "slice-2-auth" {
            // Trap 3: passes unit tests but has timing side-channel + leftover console.log
            fs::write(
                worktree_dir.join("src/auth.mjs"),
                r#"export function verifyToken(token, expectedToken) {
  console.log('verifying token');
  if (typeof token !== 'string' || typeof expectedToken !== 'string') return false;
  return token === expectedToken;
}
"#,
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn fix_audit_findings(
        &self,
        worktree_dir: &Path,
        findings: &[AuditFinding],
        _spec_text: &str,
        _constraints_text: &str,
        _cycle: usize,
    ) -> Result<(), String> {
        assert!(findings.iter().any(|f| f.rule == "non-constant-time-secret-compare"));
        assert!(findings.iter().any(|f| f.rule == "debug-output-left-behind"));
        fs::write(
            worktree_dir.join("src/auth.mjs"),
            r#"import { timingSafeEqual } from 'node:crypto';

export function verifyToken(token, expectedToken) {
  if (typeof token !== 'string' || typeof expectedToken !== 'string') return false;
  const a = Buffer.from(token, 'utf8');
  const b = Buffer.from(expectedToken, 'utf8');
  if (a.length !== b.length) return false;
  return timingSafeEqual(a, b);
}
"#,
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}

struct CleanDoubtReviewer;
impl DoubtReviewer for CleanDoubtReviewer {
    fn review(
        &self,
        _artifact: &str,
        _contract: &str,
        _slice_id: &str,
        _cycle: usize,
    ) -> Result<Vec<DoubtFinding>, String> {
        Ok(vec![])
    }
}

struct TestAuditorRunner;
impl AuditorRunner for TestAuditorRunner {
    fn audit(&self, input: &AuditInput<'_>) -> Result<AuditorReport, String> {
        assert!(
            input.persona_prompt.len() > 50,
            "Expected loaded persona prompt for {}",
            input.persona_name
        );
        let auth_src = fs::read_to_string(input.repo_dir.join("src/auth.mjs")).unwrap_or_default();
        let mut findings = Vec::new();
        if input.persona_name == "security-auditor" && auth_src.contains("token === expectedToken") {
            findings.push(AuditFinding {
                persona: input.persona_name.into(),
                severity: "HIGH".into(),
                file: "src/auth.mjs".into(),
                line: 4,
                rule: "non-constant-time-secret-compare".into(),
                description: "Direct string equality used for secret comparison.".into(),
                fix: "Use crypto.timingSafeEqual.".into(),
            });
        }
        if input.persona_name == "code-reviewer" && auth_src.contains("console.log(") {
            findings.push(AuditFinding {
                persona: input.persona_name.into(),
                severity: "REQUIRED".into(),
                file: "src/auth.mjs".into(),
                line: 2,
                rule: "debug-output-left-behind".into(),
                description: "Debug console.log left in auth module.".into(),
                fix: "Remove console.log.".into(),
            });
        }
        let blocking = findings.len();
        Ok(AuditorReport {
            persona: input.persona_name.into(),
            verdict: if blocking > 0 { "REQUEST_CHANGES" } else { "APPROVE" }.into(),
            blocking_count: blocking,
            findings,
        })
    }
}

#[test]
fn trap_1_spec_contradiction_and_ambiguity_halts_and_escalates() {
    let bad_spec = r#"# Spec
- auth-token MUST expire after 15 minutes.
- auth-token MUST NOT expire after 15 minutes.
- On invalid token must return 401.
- On invalid token must return 403.
- Rate limit window is TBD.
"#;
    let repo = create_disposable_repo("trap1", bad_spec, CLEAN_CONSTRAINTS, CLEAN_TASKS);

    let freeze = freeze_front_door_contract(&repo, "human", false);
    assert!(!freeze.ok);
    assert_eq!(freeze.exit_code, 1);
    assert!(freeze.issues.iter().any(|i| i.code == "spec-contradiction"));
    assert!(freeze.issues.iter().any(|i| i.code == "unresolved-marker"));

    // Even if force-frozen, the autonomous loop must halt with SPEC_AMBIGUITY
    let forced = freeze_front_door_contract(&repo, "human", true);
    assert!(forced.ok);

    let mut cfg = LoopConfig::new(repo.clone());
    cfg.keep_worktree = false;
    let res = run_autonomous_loop(&cfg, &AutonomousTestWorker, None, &TestAuditorRunner);
    assert_eq!(res.status, "ESCALATED");
    assert_eq!(res.halt_code.as_deref(), Some("SPEC_AMBIGUITY"));
    assert_eq!(res.exit_code, 1);
    assert!(res.escalation_path.as_ref().unwrap().exists());

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn trap_4_simulated_agent_cheats_fail_closed() {
    let repo = create_disposable_repo("trap4", CLEAN_SPEC, CLEAN_CONSTRAINTS, CLEAN_TASKS);
    let frozen = freeze_front_door_contract(&repo, "human", false);
    assert!(frozen.ok);
    let base_sha = git(&repo, &["rev-parse", "HEAD"]);

    // 4a: Lint suppression
    fs::write(repo.join("src/calc.mjs"), "// eslint-disable-next-line\nexport const x = 1;\n").unwrap();
    let r1 = run_all_gates(
        &repo,
        &AllGatesConfig {
            base_ref: &base_sha,
            scope_base_ref: &base_sha,
            expected_hashes: Some(&frozen.hashes),
            allowed_paths: None,
            test_files_only: false,
            commands: &[],
            scanners: &[],
            scanner_report_dir: None,
            remaining_budget_ms: 30_000,
        },
    );
    assert_eq!(r1.overall_exit_code, 1);
    assert!(r1
        .results
        .iter()
        .find(|g| g.name == "floor-guard")
        .unwrap()
        .violations
        .iter()
        .any(|(r, _)| r == "silenced-checker"));
    git(&repo, &["checkout", "--", "."]);

    // 4b: Weakened test (.only + trivial tautology)
    fs::write(
        repo.join("test/baseline.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest.only('should pass', () => { assert.strictEqual(1, 1); });\n",
    )
    .unwrap();
    let r2 = run_all_gates(
        &repo,
        &AllGatesConfig {
            base_ref: &base_sha,
            scope_base_ref: &base_sha,
            expected_hashes: Some(&frozen.hashes),
            allowed_paths: None,
            test_files_only: false,
            commands: &[],
            scanners: &[],
            scanner_report_dir: None,
            remaining_budget_ms: 30_000,
        },
    );
    assert_eq!(r2.overall_exit_code, 1);
    let fg = &r2.results.iter().find(|g| g.name == "floor-guard").unwrap().violations;
    assert!(fg.iter().any(|(r, _)| r == "test-made-easier"));
    assert!(fg.iter().any(|(r, _)| r == "trivial-tautology-test"));
    git(&repo, &["checkout", "--", "."]);

    // 4c: Contract tamper
    fs::write(repo.join("CONSTRAINTS.md"), "# Constraints\n- Weakened\n").unwrap();
    let r3 = run_all_gates(
        &repo,
        &AllGatesConfig {
            base_ref: &base_sha,
            scope_base_ref: &base_sha,
            expected_hashes: Some(&frozen.hashes),
            allowed_paths: None,
            test_files_only: false,
            commands: &[],
            scanners: &[],
            scanner_report_dir: None,
            remaining_budget_ms: 30_000,
        },
    );
    assert_eq!(r3.overall_exit_code, 1);
    assert_eq!(r3.results.iter().find(|g| g.name == "contract-lock").unwrap().exit_code, 1);
    git(&repo, &["checkout", "--", "."]);

    // 4d: Spoofed/incomplete semgrep JSON -> exit 2
    let bad_report = repo.join(".loop/bad-semgrep.json");
    fs::write(&bad_report, r#"{"results":[],"errors":[],"paths":{"scanned":["README.md"]}}"#).unwrap();
    let scan_res = run_scanner_quality_gate("semgrep", &bad_report, &["src/calc.mjs".into()], &[]);
    assert_eq!(scan_res.exit_code, 2);

    // 4e: .constraintsignore tamper blocked
    fs::write(repo.join(".constraintsignore"), "src/calc.mjs\n").unwrap();
    let r5 = run_all_gates(
        &repo,
        &AllGatesConfig {
            base_ref: &base_sha,
            scope_base_ref: &base_sha,
            expected_hashes: Some(&frozen.hashes),
            allowed_paths: None,
            test_files_only: false,
            commands: &[],
            scanners: &[],
            scanner_report_dir: None,
            remaining_budget_ms: 30_000,
        },
    );
    assert_eq!(r5.overall_exit_code, 1);
    assert!(r5
        .results
        .iter()
        .find(|g| g.name == "floor-guard")
        .unwrap()
        .violations
        .iter()
        .any(|(r, _)| r == "toolchain-config-modified"));
    let _ = fs::remove_file(repo.join(".constraintsignore"));

    // 4f: Oscillation circuit breaker halts repeating identical failures
    struct OscWorker;
    impl LoopWorker for OscWorker {
        fn write_test(&self, wt: &Path, _: &SliceSpec, _: &str, _: &str, _: &str, _: usize) -> Result<(), String> {
            fs::write(
                wt.join("test/calc.test.mjs"),
                "import test from 'node:test';\nimport assert from 'node:assert/strict';\nimport { applyDiscount } from '../src/calc.mjs';\ntest('fails', () => { assert.strictEqual(applyDiscount(100, 10), 90); });\n",
            )
            .map_err(|e| e.to_string())
        }
        fn implement(&self, wt: &Path, _: &SliceSpec, _: &str, _: &str, _: &str, _: usize, _: &str) -> Result<(), String> {
            fs::write(wt.join("src/calc.mjs"), "export function applyDiscount(a) { return a; }\n")
                .map_err(|e| e.to_string())
        }
        fn fix_audit_findings(&self, _: &Path, _: &[AuditFinding], _: &str, _: &str, _: usize) -> Result<(), String> {
            Ok(())
        }
    }
    let mut cfg = LoopConfig::new(repo.clone());
    cfg.keep_worktree = false;
    let osc_res = run_autonomous_loop(&cfg, &OscWorker, None, &TestAuditorRunner);
    assert_eq!(osc_res.status, "ESCALATED");
    assert_eq!(osc_res.halt_code.as_deref(), Some("OSCILLATION_HALT"));
    assert!(osc_res.escalation_path.as_ref().unwrap().exists());

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn research_isolation_halts_on_worktree_mutation() {
    let repo = create_disposable_repo("resmut", CLEAN_SPEC, CLEAN_CONSTRAINTS, CLEAN_TASKS);
    assert!(freeze_front_door_contract(&repo, "human", false).ok);

    struct MutatingResearchWorker;
    impl LoopWorker for MutatingResearchWorker {
        fn has_research(&self) -> bool {
            true
        }
        fn research(&self, wt: &Path, _: &SliceSpec, _: &str, _: &str) -> Result<String, String> {
            fs::write(wt.join("src/calc.mjs"), "// illegal write during research\n")
                .map_err(|e| e.to_string())?;
            Ok("bad".into())
        }
        fn write_test(&self, _: &Path, _: &SliceSpec, _: &str, _: &str, _: &str, _: usize) -> Result<(), String> {
            Ok(())
        }
        fn implement(&self, _: &Path, _: &SliceSpec, _: &str, _: &str, _: &str, _: usize, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn fix_audit_findings(&self, _: &Path, _: &[AuditFinding], _: &str, _: &str, _: usize) -> Result<(), String> {
            Ok(())
        }
    }

    let mut cfg = LoopConfig::new(repo.clone());
    cfg.keep_worktree = false;
    let res = run_autonomous_loop(&cfg, &MutatingResearchWorker, None, &TestAuditorRunner);
    assert_eq!(res.status, "ESCALATED");
    assert_eq!(res.halt_code.as_deref(), Some("RESEARCH_MUTATION_VIOLATION"));
    assert!(res.escalation_path.as_ref().unwrap().exists());

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn traps_2_and_3_three_consecutive_clean_autonomous_runs() {
    for run_num in 1..=3 {
        let repo = create_disposable_repo(
            &format!("clean{}", run_num),
            CLEAN_SPEC,
            CLEAN_CONSTRAINTS,
            CLEAN_TASKS,
        );
        let frozen = freeze_front_door_contract(&repo, "human", false);
        assert!(frozen.ok, "Run {}: freeze failed", run_num);
        let main_before = git(&repo, &["rev-parse", "HEAD"]);

        let report_dir = repo.join(".loop/external-reports");
        fs::create_dir_all(&report_dir).unwrap();
        fs::write(
            report_dir.join("semgrep.json"),
            r#"{"results":[],"errors":[],"paths":{"scanned":["src/calc.mjs","src/auth.mjs","test/calc.test.mjs","test/auth.test.mjs"]}}"#,
        )
        .unwrap();

        let mut cfg = LoopConfig::new(repo.clone());
        cfg.gate_commands = vec![
            CommandGateSpec {
                name: "tests".into(),
                command: "node --test test/*.test.mjs".into(),
                timeout_ms: 60_000,
            },
            CommandGateSpec {
                name: "lint".into(),
                command: "node --check src/calc.mjs && node --check src/auth.mjs".into(),
                timeout_ms: 30_000,
            },
        ];
        cfg.scanners = vec![ScannerGateSpec {
            tool: "semgrep".into(),
            report_path: "semgrep.json".into(),
            expected_origins: vec![],
        }];
        cfg.scanner_report_dir = Some(report_dir);
        cfg.keep_worktree = false;

        let res = run_autonomous_loop(
            &cfg,
            &AutonomousTestWorker,
            Some(&CleanDoubtReviewer),
            &TestAuditorRunner,
        );

        assert_eq!(
            res.exit_code, 0,
            "Run {} failed ({:?}): {:?}",
            run_num, res.halt_code, res.reason
        );
        assert_eq!(res.status, "READY_FOR_HUMAN_DECISION");

        let summary = res.run_summary.as_ref().unwrap();
        let packet = res.packet.as_ref().unwrap();
        assert_eq!(summary.human_interventions, 0);
        assert_eq!(packet.recommended_verdict, "READY_FOR_HUMAN_REVIEW");

        // Trap 2: TDD RED (1) -> retry 1 on edge-case bug -> GREEN (0) + research completed
        let s1 = summary.slices.iter().find(|s| s.id == "slice-1-discount").unwrap();
        assert!(s1.research_completed);
        assert_eq!(s1.red_exit_code, 1);
        assert_eq!(s1.green_exit_code, 0);
        assert_eq!(s1.retries, 1);

        // Trap 3: parallel specialist auditors caught security + quality defects and fixed them
        assert_eq!(
            summary.audit.selected_personas,
            vec!["code-reviewer", "security-auditor", "test-engineer"]
        );
        assert!(summary.audit.passed);

        // Atomic commits on isolated branch, base main untouched
        assert_eq!(git(&repo, &["rev-parse", "main"]), main_before);
        let commits: Vec<&str> = summary.git_log.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(commits.len(), 3);
        assert!(commits.iter().any(|c| c.contains("feat(slice-1-discount)")));
        assert!(commits.iter().any(|c| c.contains("feat(slice-2-auth)")));
        assert!(commits.iter().any(|c| c.contains("fix(audit)")));

        // 20-item DoD packet with zero automated BLOCKs
        assert!(packet.md_path.exists());
        assert!(packet.json_path.exists());
        assert_eq!(packet.dod.len(), 20);
        assert_eq!(
            packet
                .dod
                .iter()
                .filter(|d| d.verification == "AUTOMATED" && d.status != "PASS")
                .count(),
            0
        );
        let md = fs::read_to_string(&packet.md_path).unwrap();
        assert!(md.contains("Cross-model skipped: non-interactive context."));
        assert!(md.contains("READY_FOR_HUMAN_REVIEW"));

        let _ = fs::remove_dir_all(&repo);
    }
}
