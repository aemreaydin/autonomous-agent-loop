use std::fs;
use std::path::Path;
use std::thread;

pub const DEFAULT_PLUGIN_DIR: &str = "C:/Users/aeayd/.gemini/config/plugins/agent-skills";
pub const BASE_AUDITORS: [&str; 3] = ["code-reviewer", "security-auditor", "test-engineer"];

#[derive(Debug, Clone)]
pub struct AuditFinding {
    pub persona: String,
    pub severity: String,
    pub file: String,
    pub line: usize,
    pub rule: String,
    pub description: String,
    pub fix: String,
}

#[derive(Debug, Clone)]
pub struct AuditorReport {
    pub persona: String,
    pub verdict: String,
    pub blocking_count: usize,
    pub findings: Vec<AuditFinding>,
}

#[derive(Debug, Clone)]
pub struct AuditFanOutResult {
    pub selected_personas: Vec<String>,
    pub reports: Vec<AuditorReport>,
    pub blocking_findings: Vec<AuditFinding>,
    pub passed: bool,
}

pub struct AuditInput<'a> {
    pub persona_name: &'a str,
    pub persona_prompt: &'a str,
    pub repo_dir: &'a Path,
    pub diff_text: &'a str,
    pub touched_files: &'a [String],
}

pub trait AuditorRunner: Sync {
    fn audit(&self, input: &AuditInput<'_>) -> Result<AuditorReport, String>;
}

fn is_ui_file(f: &str) -> bool {
    let l = f.to_ascii_lowercase();
    [".html", ".css", ".scss", ".jsx", ".tsx", ".vue", ".svelte"]
        .iter()
        .any(|ext| l.ends_with(ext))
}

fn is_perf_file(f: &str) -> bool {
    let l = f.to_ascii_lowercase();
    [".html", ".css", ".jsx", ".tsx", ".vue", ".svelte", ".png", ".jpg", ".jpeg", ".webp", ".svg"]
        .iter()
        .any(|ext| l.ends_with(ext))
}

pub fn select_auditors(touched_files: &[String]) -> Vec<String> {
    let mut selected: Vec<String> = BASE_AUDITORS.iter().map(|s| s.to_string()).collect();
    if touched_files.iter().any(|f| is_ui_file(f)) {
        selected.push("accessibility-auditor".into());
    }
    if touched_files.iter().any(|f| is_perf_file(f)) {
        selected.push("web-performance-auditor".into());
    }
    selected
}

pub fn load_persona_prompt(persona_name: &str, plugin_dir: &Path) -> Result<String, String> {
    let p = plugin_dir.join("agents").join(format!("{}.md", persona_name));
    fs::read_to_string(&p)
        .map_err(|e| format!("Persona definition not found ({}): {}", p.display(), e))
}

pub fn run_parallel_audit_fan_out(
    repo_dir: &Path,
    diff_text: &str,
    touched_files: &[String],
    plugin_dir: &Path,
    runner: &dyn AuditorRunner,
) -> Result<AuditFanOutResult, String> {
    let selected = select_auditors(touched_files);

    // Real depth-1 parallel fan-out across OS threads; fail closed if any auditor errors or returns invalid verdict.
    let results: Vec<Result<AuditorReport, String>> = thread::scope(|s| {
        let handles: Vec<_> = selected
            .iter()
            .map(|persona_name| {
                let name = persona_name.as_str();
                s.spawn(move || {
                    let prompt = load_persona_prompt(name, plugin_dir)?;
                    let input = AuditInput {
                        persona_name: name,
                        persona_prompt: &prompt,
                        repo_dir,
                        diff_text,
                        touched_files,
                    };
                    let report = runner.audit(&input)?;
                    if report.verdict != "APPROVE" && report.verdict != "REQUEST_CHANGES" {
                        return Err(format!("Malformed verdict from {}: {}", name, report.verdict));
                    }
                    Ok(report)
                })
            })
            .collect();

        handles
            .into_iter()
            .map(|h| match h.join() {
                Ok(r) => r,
                Err(_) => Err("Auditor thread panicked".to_string()),
            })
            .collect()
    });

    let mut errors = Vec::new();
    let mut reports = Vec::new();
    for r in results {
        match r {
            Ok(rep) => reports.push(rep),
            Err(e) => errors.push(e),
        }
    }
    if !errors.is_empty() {
        return Err(format!("Auditor fan-out failed closed: {}", errors.join("; ")));
    }

    let blocking_findings: Vec<AuditFinding> = reports
        .iter()
        .flat_map(|r| {
            r.findings
                .iter()
                .filter(|f| matches!(f.severity.as_str(), "CRITICAL" | "HIGH" | "REQUIRED"))
                .cloned()
        })
        .collect();

    let passed = blocking_findings.is_empty() && reports.iter().all(|r| r.verdict == "APPROVE");

    Ok(AuditFanOutResult {
        selected_personas: selected,
        reports,
        blocking_findings,
        passed,
    })
}
