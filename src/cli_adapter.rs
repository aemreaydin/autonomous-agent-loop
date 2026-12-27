use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::auditors::{AuditFinding, AuditInput, AuditorReport, AuditorRunner};
use crate::contract::SliceSpec;
use crate::json::{parse_json, JsonValue};
use crate::loop_harness::{DoubtFinding, DoubtReviewer, LoopWorker};

fn invoke_cli_json(command: &str, cwd: &Path, payload: &JsonValue) -> Result<JsonValue, String> {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    let mut child = cmd
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed spawning CLI adapter '{}': {}", command, e))?;

    if let Some(mut stdin) = child.stdin.take() {
        let body = payload.to_json_string();
        stdin
            .write_all(body.as_bytes())
            .map_err(|e| format!("Failed writing stdin to CLI adapter: {}", e))?;
    }

    let out = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting on CLI adapter: {}", e))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(format!(
            "CLI adapter '{}' exited {:?}: {}",
            command,
            out.status.code(),
            if stderr.is_empty() { stdout } else { stderr }
        ));
    }
    if stdout.is_empty() {
        return Ok(JsonValue::Object(BTreeMap::new()));
    }
    match parse_json(&stdout) {
        Ok(v) => Ok(v),
        Err(_) => {
            let mut m = BTreeMap::new();
            m.insert("output".into(), JsonValue::String(stdout));
            Ok(JsonValue::Object(m))
        }
    }
}

pub struct CliWorker {
    pub worker_cmd: String,
    pub research_cmd: Option<String>,
    pub simplify_cmd: Option<String>,
}

impl LoopWorker for CliWorker {
    fn has_research(&self) -> bool {
        self.research_cmd.is_some()
    }

    fn research(
        &self,
        worktree_dir: &Path,
        slice: &SliceSpec,
        spec_text: &str,
        constraints_text: &str,
    ) -> Result<String, String> {
        let Some(ref cmd) = self.research_cmd else {
            return Ok(String::new());
        };
        let mut m = BTreeMap::new();
        m.insert("stage".into(), JsonValue::String("research".into()));
        m.insert("sliceId".into(), JsonValue::String(slice.id.clone()));
        m.insert("specText".into(), JsonValue::String(spec_text.into()));
        m.insert("constraintsText".into(), JsonValue::String(constraints_text.into()));
        let res = invoke_cli_json(cmd, worktree_dir, &JsonValue::Object(m))?;
        Ok(res
            .get("digest")
            .or_else(|| res.get("output"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| res.to_json_string()))
    }

    fn write_test(
        &self,
        worktree_dir: &Path,
        slice: &SliceSpec,
        spec_text: &str,
        constraints_text: &str,
        research_digest: &str,
        attempt: usize,
    ) -> Result<(), String> {
        let mut m = BTreeMap::new();
        m.insert("stage".into(), JsonValue::String("writeTest".into()));
        m.insert("sliceId".into(), JsonValue::String(slice.id.clone()));
        m.insert("specText".into(), JsonValue::String(spec_text.into()));
        m.insert("constraintsText".into(), JsonValue::String(constraints_text.into()));
        m.insert("researchDigest".into(), JsonValue::String(research_digest.into()));
        m.insert("attempt".into(), JsonValue::Number(attempt as f64));
        invoke_cli_json(&self.worker_cmd, worktree_dir, &JsonValue::Object(m))?;
        Ok(())
    }

    fn implement(
        &self,
        worktree_dir: &Path,
        slice: &SliceSpec,
        spec_text: &str,
        constraints_text: &str,
        research_digest: &str,
        attempt: usize,
        raw_error_output: &str,
    ) -> Result<(), String> {
        let mut m = BTreeMap::new();
        m.insert("stage".into(), JsonValue::String("implement".into()));
        m.insert("sliceId".into(), JsonValue::String(slice.id.clone()));
        m.insert("specText".into(), JsonValue::String(spec_text.into()));
        m.insert("constraintsText".into(), JsonValue::String(constraints_text.into()));
        m.insert("researchDigest".into(), JsonValue::String(research_digest.into()));
        m.insert("attempt".into(), JsonValue::Number(attempt as f64));
        m.insert("rawErrorOutput".into(), JsonValue::String(raw_error_output.into()));
        invoke_cli_json(&self.worker_cmd, worktree_dir, &JsonValue::Object(m))?;
        Ok(())
    }

    fn simplify(&self, worktree_dir: &Path, slice: &SliceSpec) -> Result<bool, String> {
        let Some(ref cmd) = self.simplify_cmd else {
            return Ok(false);
        };
        let mut m = BTreeMap::new();
        m.insert("stage".into(), JsonValue::String("simplify".into()));
        m.insert("sliceId".into(), JsonValue::String(slice.id.clone()));
        invoke_cli_json(cmd, worktree_dir, &JsonValue::Object(m))?;
        Ok(true)
    }

    fn fix_audit_findings(
        &self,
        worktree_dir: &Path,
        findings: &[AuditFinding],
        spec_text: &str,
        constraints_text: &str,
        cycle: usize,
    ) -> Result<(), String> {
        let mut m = BTreeMap::new();
        m.insert("stage".into(), JsonValue::String("fixAuditFindings".into()));
        m.insert("cycle".into(), JsonValue::Number(cycle as f64));
        m.insert("specText".into(), JsonValue::String(spec_text.into()));
        m.insert("constraintsText".into(), JsonValue::String(constraints_text.into()));
        let arr: Vec<JsonValue> = findings
            .iter()
            .map(|f| {
                let mut fo = BTreeMap::new();
                fo.insert("persona".into(), JsonValue::String(f.persona.clone()));
                fo.insert("severity".into(), JsonValue::String(f.severity.clone()));
                fo.insert("file".into(), JsonValue::String(f.file.clone()));
                fo.insert("line".into(), JsonValue::Number(f.line as f64));
                fo.insert("rule".into(), JsonValue::String(f.rule.clone()));
                fo.insert("description".into(), JsonValue::String(f.description.clone()));
                fo.insert("fix".into(), JsonValue::String(f.fix.clone()));
                JsonValue::Object(fo)
            })
            .collect();
        m.insert("findings".into(), JsonValue::Array(arr));
        invoke_cli_json(&self.worker_cmd, worktree_dir, &JsonValue::Object(m))?;
        Ok(())
    }
}

pub struct CliDoubtReviewer {
    pub doubt_cmd: String,
}

impl DoubtReviewer for CliDoubtReviewer {
    fn review(
        &self,
        artifact: &str,
        contract: &str,
        slice_id: &str,
        cycle: usize,
    ) -> Result<Vec<DoubtFinding>, String> {
        let mut m = BTreeMap::new();
        m.insert("stage".into(), JsonValue::String("doubt".into()));
        m.insert("artifact".into(), JsonValue::String(artifact.into()));
        m.insert("contract".into(), JsonValue::String(contract.into()));
        m.insert("sliceId".into(), JsonValue::String(slice_id.into()));
        m.insert("cycle".into(), JsonValue::Number(cycle as f64));
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let res = invoke_cli_json(&self.doubt_cmd, &cwd, &JsonValue::Object(m))?;
        let mut out = Vec::new();
        if let Some(arr) = res.get("findings").and_then(|v| v.as_array()) {
            for item in arr {
                out.push(DoubtFinding {
                    classification: item
                        .get("classification")
                        .and_then(|v| v.as_str())
                        .unwrap_or("trivial")
                        .to_string(),
                    detail: item
                        .get("detail")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                });
            }
        }
        Ok(out)
    }
}

pub struct CliAuditorRunner {
    pub auditor_cmd: String,
}

impl AuditorRunner for CliAuditorRunner {
    fn audit(&self, input: &AuditInput<'_>) -> Result<AuditorReport, String> {
        let mut m = BTreeMap::new();
        m.insert("stage".into(), JsonValue::String("audit".into()));
        m.insert("personaName".into(), JsonValue::String(input.persona_name.into()));
        m.insert("personaPrompt".into(), JsonValue::String(input.persona_prompt.into()));
        m.insert("diffText".into(), JsonValue::String(input.diff_text.into()));
        m.insert(
            "touchedFiles".into(),
            JsonValue::Array(
                input
                    .touched_files
                    .iter()
                    .map(|f| JsonValue::String(f.clone()))
                    .collect(),
            ),
        );
        let res = invoke_cli_json(&self.auditor_cmd, input.repo_dir, &JsonValue::Object(m))?;
        let verdict = res
            .get("verdict")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Missing verdict from {}", input.persona_name))?
            .to_string();
        let arr = res
            .get("findings")
            .and_then(|v| v.as_array())
            .ok_or_else(|| format!("Missing findings array from {}", input.persona_name))?;
        let mut findings = Vec::new();
        for item in arr {
            findings.push(AuditFinding {
                persona: input.persona_name.to_string(),
                severity: item
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("INFO")
                    .to_string(),
                file: item
                    .get("file")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                line: item
                    .get("line")
                    .and_then(|v| match v {
                        JsonValue::Number(n) => Some(*n as usize),
                        _ => None,
                    })
                    .unwrap_or(1),
                rule: item
                    .get("rule")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                description: item
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                fix: item
                    .get("fix")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
        let blocking_count = findings
            .iter()
            .filter(|f| matches!(f.severity.as_str(), "CRITICAL" | "HIGH" | "REQUIRED"))
            .count();
        Ok(AuditorReport {
            persona: input.persona_name.to_string(),
            verdict,
            blocking_count,
            findings,
        })
    }
}
