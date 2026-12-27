use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use agent_loop::auditors::{AuditFinding, AuditInput, AuditorReport, AuditorRunner};
use agent_loop::contract::{freeze_front_door_contract, SliceSpec};
use agent_loop::json::parse_json;
use agent_loop::loop_harness::{run_autonomous_loop, LoopConfig, LoopWorker};

struct FailingWorker;
impl LoopWorker for FailingWorker {
    fn write_test(&self, wt: &Path, _: &SliceSpec, _: &str, _: &str, _: &str, _: usize) -> Result<(), String> {
        fs::create_dir_all(wt.join("test")).map_err(|e| e.to_string())?;
        fs::write(
            wt.join("test/app.test.mjs"),
            "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('fails', () => { assert.strictEqual(1, 2); });\n",
        )
        .map_err(|e| e.to_string())
    }
    fn implement(&self, wt: &Path, _: &SliceSpec, _: &str, _: &str, _: &str, _: usize, _: &str) -> Result<(), String> {
        fs::write(wt.join("src/app.mjs"), "export const v = 1;\n").map_err(|e| e.to_string())
    }
    fn fix_audit_findings(&self, _: &Path, _: &[AuditFinding], _: &str, _: &str, _: usize) -> Result<(), String> {
        Ok(())
    }
}

struct OkAuditor;
impl AuditorRunner for OkAuditor {
    fn audit(&self, input: &AuditInput<'_>) -> Result<AuditorReport, String> {
        Ok(AuditorReport {
            persona: input.persona_name.into(),
            verdict: "APPROVE".into(),
            blocking_count: 0,
            findings: vec![],
        })
    }
}

#[test]
fn induced_failure_is_diagnosable_from_telemetry_files_alone() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let repo = std::env::temp_dir().join(format!("obs-loop-test-{}", nanos));
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("test")).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git").args(args).current_dir(&repo).output().unwrap();
        assert!(o.status.success());
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "t@local"]);
    git(&["config", "user.name", "T"]);
    fs::write(repo.join("src/app.mjs"), "export const v = 0;\n").unwrap();
    fs::write(repo.join("SPEC.md"), "# Spec\n- REQ-1: app MUST return 2.\n").unwrap();
    fs::write(repo.join("CONSTRAINTS.md"), "# Constraints\n## Floor\n- No skips\n").unwrap();
    fs::write(
        repo.join("TASKS.json"),
        r#"{"slices":[{"id":"s1","title":"s1","requirements":["REQ-1"],"acceptanceTest":"node --test test/app.test.mjs"}]}"#,
    )
    .unwrap();
    git(&["add", "--all"]);
    git(&["commit", "-m", "init"]);
    assert!(freeze_front_door_contract(&repo, "human", false).ok);

    let mut cfg = LoopConfig::new(repo.clone());
    cfg.run_id = Some("obs-induced-fail".into());
    cfg.entry_point = "cli".into();
    cfg.keep_worktree = false;

    let res = run_autonomous_loop(&cfg, &FailingWorker, None, &OkAuditor);
    assert_eq!(res.status, "ESCALATED");
    assert_eq!(res.halt_code.as_deref(), Some("OSCILLATION_HALT"));

    let run_dir = repo.join(".loop/runs/obs-induced-fail");
    let events_raw = fs::read_to_string(run_dir.join("events.jsonl")).unwrap();
    assert!(events_raw.contains("run_started"));
    assert!(events_raw.contains("circuit_breaker_tripped"));
    assert!(events_raw.contains("OSCILLATION_HALT"));

    let trace_raw = fs::read_to_string(run_dir.join("trace.jsonl")).unwrap();
    assert!(trace_raw.contains("tdd_red"));
    assert!(trace_raw.contains("implement"));

    let metrics = parse_json(&fs::read_to_string(run_dir.join("metrics.json")).unwrap()).unwrap();
    assert_eq!(metrics.get("runId").and_then(|v| v.as_str()), Some("obs-induced-fail"));
    assert_eq!(metrics.get("entryPoint").and_then(|v| v.as_str()), Some("cli"));
    assert!(metrics.get("stageMetrics").and_then(|v| v.get("implement")).is_some());

    let _ = fs::remove_dir_all(&repo);
}
