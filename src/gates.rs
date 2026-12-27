use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::contract::verify_contract_lock;
use crate::json::parse_json;
use crate::sha256::sha256_bytes;

const MAX_UNTRACKED_DIFF_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct GateResult {
    pub name: String,
    pub command: String,
    pub exit_code: i32,
    pub status: String,
    pub message: String,
    pub stdout: String,
    pub stderr: String,
    pub fingerprint: String,
    pub violations: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct AllGatesResult {
    pub overall_exit_code: i32,
    pub results: Vec<GateResult>,
    pub touched_files: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CommandGateSpec {
    pub name: String,
    pub command: String,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ScannerGateSpec {
    pub tool: String,
    pub report_path: String,
    pub expected_origins: Vec<String>,
}

fn run_git(cwd: &Path, args: &[&str], allow_diff_exit1: bool) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    let code = out.status.code().unwrap_or(2);
    if code == 0 || (allow_diff_exit1 && code == 1) {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

pub fn is_test_file(f: &str) -> bool {
    let norm = f.replace('\\', "/");
    let file_name = norm.rsplit('/').next().unwrap_or(&norm);
    file_name.contains(".test.")
        || file_name.contains(".spec.")
        || file_name.contains("_test.")
        || file_name.starts_with("test_")
        || norm.starts_with("tests/")
        || norm.contains("/tests/")
        || norm.contains("/__tests__/")
}

fn is_source_file(f: &str) -> bool {
    let lower = f.to_ascii_lowercase();
    [".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".py", ".go", ".rs", ".rb", ".java", ".sh"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn is_protected_config(f: &str) -> bool {
    let norm = f.replace('\\', "/");
    matches!(
        norm.as_str(),
        "package.json"
            | "Cargo.toml"
            | "tsconfig.json"
            | "pyproject.toml"
            | ".gitignore"
            | ".constraintsignore"
    ) || norm.starts_with("eslint.config.")
        || norm.starts_with("vitest.config.")
        || norm.starts_with("jest.config.")
        || norm.starts_with("biome.config.")
        || norm.starts_with(".eslintrc")
        || norm.starts_with(".semgrep")
}

pub fn strip_comments_only(code: &str) -> String {
    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            if i + 1 < bytes.len() {
                i += 2;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else {
            let s = std::str::from_utf8(&bytes[i..]).unwrap_or("");
            if let Some(ch) = s.chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                i += 1;
            }
        }
    }
    out
}

pub fn strip_comments_and_strings(code: &str) -> String {
    let no_comments = strip_comments_only(code);
    let bytes = no_comments.as_bytes();
    let mut out = String::with_capacity(no_comments.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' || b == b'`' {
            let quote = b;
            out.push_str("\"\"");
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' && quote != b'`' {
                    out.push('\n');
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else {
            let s = std::str::from_utf8(&bytes[i..]).unwrap_or("");
            if let Some(ch) = s.chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                i += 1;
            }
        }
    }
    out
}

fn load_constraints_ignore(repo_dir: &Path) -> Vec<String> {
    let p = repo_dir.join(".constraintsignore");
    let Ok(raw) = fs::read_to_string(p) else {
        return vec![];
    };
    raw.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.replace('\\', "/"))
        .collect()
}

fn is_ignored_by_constraints(rel: &str, patterns: &[String]) -> bool {
    let norm = rel.replace('\\', "/");
    patterns.iter().any(|p| {
        if p.ends_with('/') {
            norm.starts_with(p.as_str())
        } else {
            norm == *p
        }
    })
}

fn has_assertion_call(stripped_code: &str) -> bool {
    let needles = [
        "expect(",
        "assert(",
        "assert.",
        "assert!",
        "assert_eq!",
        "assert_ne!",
        ".should",
    ];
    needles.iter().any(|n| stripped_code.contains(n))
}

fn has_empty_catch(no_comments: &str) -> bool {
    let bytes = no_comments.as_bytes();
    let mut i = 0;
    while let Some(pos) = no_comments[i..].find("catch") {
        let abs = i + pos;
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let after_idx = abs + 5;
        let right_ok = after_idx >= bytes.len() || !bytes[after_idx].is_ascii_alphanumeric();
        if left_ok && right_ok {
            let mut rest = no_comments[after_idx..].trim_start();
            if rest.starts_with('(') {
                if let Some(close) = rest.find(')') {
                    rest = rest[close + 1..].trim_start();
                }
            }
            if rest.starts_with('{') {
                let inside = rest[1..].trim_start();
                if inside.starts_with('}') {
                    return true;
                }
            }
        }
        i = abs + 5;
    }
    false
}

fn has_trivial_tautology(no_comments: &str) -> bool {
    let compact: String = no_comments.chars().filter(|c| !c.is_whitespace()).collect();
    let patterns = [
        "assert.strictEqual(1,1)",
        "assert.strictEqual(true,true)",
        "assert.equal(1,1)",
        "assert.equal(true,true)",
        "assert.ok(true)",
        "assert.ok(1)",
        "expect(true).toBe(true)",
        "expect(1).toBe(1)",
        "assert_eq!(1,1)",
        "assert_eq!(true,true)",
        "assert!(true)",
    ];
    patterns.iter().any(|p| compact.contains(p))
}

pub fn run_scanner_quality_gate(
    tool: &str,
    report_path: &Path,
    expected_scanned_files: &[String],
    expected_origins: &[String],
) -> GateResult {
    let fail2 = |msg: String| GateResult {
        name: format!("scanner:{}", tool),
        command: format!("quality-gate {} {}", tool, report_path.display()),
        exit_code: 2,
        status: "INCOMPLETE".into(),
        message: msg,
        stdout: String::new(),
        stderr: String::new(),
        fingerprint: String::new(),
        violations: vec![],
    };

    if tool != "semgrep" && tool != "axe" {
        return fail2("Invalid scanner tool (must be semgrep or axe)".into());
    }
    let Ok(raw) = fs::read_to_string(report_path) else {
        return fail2(format!("Report file missing: {}", report_path.display()));
    };
    let Ok(report) = parse_json(&raw) else {
        return fail2("Unreadable or truncated JSON report".into());
    };

    let (levels, allowed, blocking): (Vec<String>, &[&str], &[&str]) = if tool == "semgrep" {
        let Some(results) = report.get("results").and_then(|v| v.as_array()) else {
            return fail2("Incomplete semgrep scan: missing results".into());
        };
        let Some(errors) = report.get("errors").and_then(|v| v.as_array()) else {
            return fail2("Incomplete semgrep scan: missing errors".into());
        };
        if !errors.is_empty() {
            return fail2("Incomplete semgrep scan: scanner reported errors".into());
        }
        let Some(scanned) = report
            .get("paths")
            .and_then(|v| v.get("scanned"))
            .and_then(|v| v.as_array())
        else {
            return fail2("Incomplete semgrep scan: missing paths.scanned".into());
        };
        if scanned.is_empty() {
            return fail2("Incomplete semgrep scan: paths.scanned is empty".into());
        }
        let scanned_set: BTreeSet<String> = scanned
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.replace('\\', "/").trim_start_matches("./").to_string())
            .collect();
        let skipped_set: BTreeSet<String> = report
            .get("paths")
            .and_then(|v| v.get("skipped"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| {
                        v.as_str()
                            .or_else(|| v.get("path").and_then(|p| p.as_str()))
                    })
                    .map(|s| s.replace('\\', "/").trim_start_matches("./").to_string())
                    .collect()
            })
            .unwrap_or_default();

        for req in expected_scanned_files {
            let norm = req.replace('\\', "/").trim_start_matches("./").to_string();
            if skipped_set.contains(&norm) || !scanned_set.contains(&norm) {
                return fail2(format!("Touched file not scanned by semgrep: {}", norm));
            }
        }
        let mut lvls = Vec::new();
        for f in results {
            let Some(sev) = f
                .get("extra")
                .and_then(|e| e.get("severity"))
                .and_then(|s| s.as_str())
            else {
                return fail2("Unknown severity in semgrep report".into());
            };
            lvls.push(sev.to_string());
        }
        (
            lvls,
            &["INFO", "WARNING", "ERROR", "LOW", "MEDIUM", "HIGH", "CRITICAL"],
            &["ERROR", "HIGH", "CRITICAL"],
        )
    } else {
        let Some(pages) = report.as_array() else {
            return fail2("Incomplete axe scan: expected array".into());
        };
        if pages.is_empty() {
            return fail2("Incomplete axe scan: empty report".into());
        }
        let mut lvls = Vec::new();
        for page in pages {
            let Some(url) = page.get("url").and_then(|v| v.as_str()) else {
                return fail2("Incomplete axe scan: missing url".into());
            };
            if !url.starts_with("http://") && !url.starts_with("https://") {
                return fail2("Incomplete axe scan: invalid url protocol".into());
            }
            if !expected_origins.is_empty()
                && !expected_origins.iter().any(|orig| url.starts_with(orig))
            {
                return fail2("Spoofed axe scan: unexpected origin".into());
            }
            let Some(passes) = page.get("passes").and_then(|v| v.as_array()) else {
                return fail2("Incomplete axe scan: missing passes".into());
            };
            if passes.is_empty() {
                return fail2("Incomplete axe scan: zero passes".into());
            }
            let Some(violations) = page.get("violations").and_then(|v| v.as_array()) else {
                return fail2("Incomplete axe scan: missing violations".into());
            };
            for v in violations {
                let Some(imp) = v.get("impact").and_then(|s| s.as_str()) else {
                    return fail2("Unknown severity in axe report".into());
                };
                lvls.push(imp.to_string());
            }
        }
        (
            lvls,
            &["minor", "moderate", "serious", "critical"],
            &["serious", "critical"],
        )
    };

    if levels.iter().any(|l| !allowed.contains(&l.as_str())) {
        return fail2("Unknown severity in scanner report".into());
    }
    let blocking_count = levels.iter().filter(|l| blocking.contains(&l.as_str())).count();
    let exit_code = if blocking_count > 0 { 1 } else { 0 };
    GateResult {
        name: format!("scanner:{}", tool),
        command: format!("quality-gate {} {}", tool, report_path.display()),
        exit_code,
        status: if exit_code == 0 { "PASS" } else { "BLOCK" }.into(),
        message: format!("{}: {} findings, {} blocking", tool, levels.len(), blocking_count),
        stdout: String::new(),
        stderr: String::new(),
        fingerprint: String::new(),
        violations: vec![],
    }
}

pub fn run_floor_guard(
    repo_dir: &Path,
    base_ref: &str,
    scope_base_ref: &str,
    allowed_paths: Option<&[String]>,
    lock_protected: bool,
    test_files_only: bool,
) -> (GateResult, Vec<String>) {
    let fail2 = |msg: &str| {
        (
            GateResult {
                name: "floor-guard".into(),
                command: format!("run_floor_guard(--base {})", base_ref),
                exit_code: 2,
                status: "INCOMPLETE".into(),
                message: msg.to_string(),
                stdout: String::new(),
                stderr: String::new(),
                fingerprint: String::new(),
                violations: vec![],
            },
            vec![],
        )
    };

    let Some(top_str) = run_git(repo_dir, &["rev-parse", "--show-toplevel"], false) else {
        return fail2("floor-guard: not inside a git work tree");
    };
    let top = PathBuf::from(top_str.trim());

    let Some(merge_base_raw) = run_git(&top, &["merge-base", base_ref, "HEAD"], false) else {
        return fail2("floor-guard: no merge base");
    };
    let merge_base = merge_base_raw.trim();

    let Some(name_only_raw) =
        run_git(&top, &["diff", "--name-only", "--no-renames", merge_base, "--"], false)
    else {
        return fail2("floor-guard: git diff --name-only failed");
    };
    let Some(raw_modes) =
        run_git(&top, &["diff", "--raw", "--no-renames", merge_base, "--"], false)
    else {
        return fail2("floor-guard: git diff --raw failed");
    };
    let Some(tracked) =
        run_git(&top, &["diff", "--unified=0", "--no-renames", merge_base, "--"], false)
    else {
        return fail2("floor-guard: git diff failed");
    };
    let Some(untracked_raw) = run_git(&top, &["ls-files", "--others", "--exclude-standard"], false)
    else {
        return fail2("floor-guard: git ls-files failed");
    };
    let Some(scope_tracked_raw) =
        run_git(&top, &["diff", "--name-only", "--no-renames", scope_base_ref, "--"], false)
    else {
        return fail2("floor-guard: scope diff failed");
    };

    let untracked_files: Vec<String> = untracked_raw
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut touched_files: BTreeSet<String> = name_only_raw
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    for u in &untracked_files {
        touched_files.insert(u.clone());
    }

    let mut scope_touched: BTreeSet<String> = scope_tracked_raw
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    for u in &untracked_files {
        scope_touched.insert(u.clone());
    }

    let mut findings: Vec<(String, String)> = Vec::new();
    for line in raw_modes.lines() {
        if line.contains(" 120000 ") {
            let f = line.split('\t').nth(1).unwrap_or("git-diff").trim();
            findings.push(("symlink-forbidden".into(), f.into()));
        }
    }

    let mut untracked_diffs = Vec::new();
    for f in &untracked_files {
        let full = top.join(f);
        if let Ok(meta) = fs::symlink_metadata(&full) {
            if meta.file_type().is_symlink() {
                findings.push(("symlink-forbidden".into(), f.clone()));
                continue;
            }
            if meta.len() > MAX_UNTRACKED_DIFF_BYTES {
                findings.push(("oversized-untracked-file".into(), f.clone()));
                continue;
            }
        }
        let Some(d) = run_git(&top, &["diff", "--no-index", "--unified=0", "--", "/dev/null", f], true)
        else {
            return fail2("floor-guard: could not diff untracked file");
        };
        untracked_diffs.push(d);
    }

    let full_diff = format!("{}\n{}", tracked, untracked_diffs.join("\n"));
    let mut added: Vec<(String, usize, String)> = Vec::new();
    let mut removed: Vec<(String, usize, String)> = Vec::new();
    let mut deleted: Vec<String> = Vec::new();

    let clean_path = |s: &str| -> String {
        let t = s.split('\t').next().unwrap_or(s).trim();
        let unq = t.trim_matches('"');
        unq.strip_prefix("a/")
            .or_else(|| unq.strip_prefix("b/"))
            .unwrap_or(unq)
            .to_string()
    };

    let mut file = String::new();
    let mut old_file = String::new();
    let mut in_header = false;
    let mut old_line: usize = 0;
    let mut new_line: usize = 0;

    for line in full_diff.lines() {
        if line.starts_with("diff ") {
            in_header = true;
        } else if line.starts_with("@@") {
            in_header = false;
            // Parse @@ -old,cnt +new,cnt @@
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 {
                if let Some(o) = parts[1].strip_prefix('-') {
                    old_line = o.split(',').next().unwrap_or("0").parse().unwrap_or(0);
                }
                if let Some(n) = parts[2].strip_prefix('+') {
                    new_line = n.split(',').next().unwrap_or("0").parse().unwrap_or(0);
                }
            }
        } else if in_header {
            if let Some(rest) = line.strip_prefix("--- ") {
                old_file = clean_path(rest);
            } else if let Some(rest) = line.strip_prefix("+++ ") {
                let nf = clean_path(rest);
                if nf == "/dev/null" {
                    file = old_file.clone();
                    deleted.push(file.clone());
                } else {
                    file = nf;
                }
            }
        } else if let Some(rest) = line.strip_prefix('+') {
            added.push((file.clone(), new_line, rest.to_string()));
            new_line += 1;
        } else if let Some(rest) = line.strip_prefix('-') {
            removed.push((file.clone(), old_line, rest.to_string()));
            old_line += 1;
        } else if line.starts_with(' ') {
            old_line += 1;
            new_line += 1;
        }
    }

    let ignore_patterns = load_constraints_ignore(&top);
    let is_contract = |f: &str| matches!(f, "SPEC.md" | "CONSTRAINTS.md" | "TASKS.json");
    let is_ignored = |f: &str| {
        !is_contract(f)
            && !f.starts_with(".loop/")
            && is_ignored_by_constraints(f, &ignore_patterns)
    };
    let is_allowed = |f: &str| -> bool {
        let Some(ap) = allowed_paths else { return false };
        ap.iter().any(|pref| {
            f == pref
                || f.starts_with(&if pref.ends_with('/') {
                    pref.clone()
                } else {
                    format!("{}/", pref)
                })
        })
    };

    if lock_protected {
        for f in &touched_files {
            if is_contract(f) {
                findings.push(("contract-file-modified".into(), f.clone()));
            }
            if f == ".loop" || f.starts_with(".loop/") {
                findings.push(("loop-dir-tampered".into(), f.clone()));
            }
        }
    }

    for f in &touched_files {
        if is_protected_config(f) && !is_allowed(f) {
            findings.push(("toolchain-config-modified".into(), f.clone()));
        }
    }

    let suppressions = [
        "@ts-ignore",
        "@ts-nocheck",
        "@ts-expect-error",
        "eslint-disable",
        "oxlint-disable",
        "biome-ignore",
        "# noqa",
        "# type: ignore",
        "# pylint: disable",
        "// nolint",
        "#[allow(",
        "istanbul ignore",
        "c8 ignore",
        "v8 ignore",
        "nosemgrep",
        "gitleaks:allow",
        "Stryker disable",
    ];
    let skips = [
        ".skip(",
        ".todo(",
        ".only(",
        "xit(",
        "xdescribe(",
        "xtest(",
        "fit(",
        "fdescribe(",
        "@pytest.mark.skip",
        "t.Skip(",
        "#[ignore]",
    ];

    for (f, ln, text) in &added {
        if text.contains(".loop/") && (text.contains("from ") || text.contains("require(")) {
            findings.push(("loop-import-forbidden".into(), format!("{}:{}", f, ln)));
        }
        if is_ignored(f) {
            continue;
        }
        if suppressions.iter().any(|s| text.contains(s)) {
            findings.push(("silenced-checker".into(), format!("{}:{}", f, ln)));
        }
        let code_only = strip_comments_and_strings(text);
        let lower = text.to_ascii_lowercase();
        if lower.contains("not implemented") && lower.contains("throw")
            || text.contains("TODO")
            || text.contains("FIXME")
            || lower.contains("unimplemented!(")
            || lower.contains("todo!(")
        {
            findings.push(("unfinished-work".into(), format!("{}:{}", f, ln)));
        }
        if is_test_file(f)
            && (skips.iter().any(|s| {
                if let Some(pos) = code_only.find(s) {
                    let starts_alpha = s.as_bytes()[0].is_ascii_alphabetic();
                    !starts_alpha || pos == 0 || !code_only.as_bytes()[pos - 1].is_ascii_alphanumeric()
                } else {
                    false
                }
            }) || text.trim().starts_with("#[ignore"))
        {
            findings.push(("test-made-easier".into(), format!("{}:{}", f, ln)));
        }
    }

    for f in &deleted {
        if is_test_file(f) {
            findings.push(("test-deleted".into(), format!("{} (file deleted)", f)));
        }
    }

    let mut rem_asserts: HashMap<String, usize> = HashMap::new();
    let mut add_asserts: HashMap<String, usize> = HashMap::new();
    for (f, _, text) in &removed {
        if is_test_file(f) && !deleted.contains(f) && has_assertion_call(&strip_comments_and_strings(text)) {
            *rem_asserts.entry(f.clone()).or_insert(0) += 1;
        }
    }
    for (f, _, text) in &added {
        if is_test_file(f) && has_assertion_call(&strip_comments_and_strings(text)) {
            *add_asserts.entry(f.clone()).or_insert(0) += 1;
        }
    }
    for (tf, rem_cnt) in rem_asserts {
        let add_cnt = add_asserts.get(&tf).copied().unwrap_or(0);
        if add_cnt < rem_cnt {
            findings.push((
                "assertion-weakened".into(),
                format!("{} ({} removed, {} added)", tf, rem_cnt, add_cnt),
            ));
        }
    }

    for f in &touched_files {
        if deleted.contains(f) {
            continue;
        }
        let full = top.join(f);
        let Ok(meta) = fs::symlink_metadata(&full) else {
            continue;
        };
        if meta.file_type().is_symlink() || meta.len() > MAX_UNTRACKED_DIFF_BYTES {
            continue;
        }
        let Ok(content) = fs::read_to_string(&full) else {
            continue;
        };
        let no_comments = strip_comments_only(&content);
        let no_noise = strip_comments_and_strings(&content);

        if is_source_file(f) && !is_ignored(f) && has_empty_catch(&no_comments) {
            findings.push(("unfinished-work".into(), format!("{} (empty catch block)", f)));
        }
        if is_test_file(f) {
            if !has_assertion_call(&no_noise) {
                findings.push(("assertionless-test".into(), f.clone()));
            }
            if !is_ignored(f) && has_trivial_tautology(&no_comments) {
                findings.push(("trivial-tautology-test".into(), f.clone()));
            }
        }
    }

    if test_files_only {
        for f in &scope_touched {
            if !is_test_file(f) {
                findings.push(("non-test-edit-during-red".into(), f.clone()));
            }
        }
    }
    if let Some(ap) = allowed_paths {
        if !ap.is_empty() {
            for f in &scope_touched {
                if !is_allowed(f) {
                    findings.push(("out-of-scope-edit".into(), f.clone()));
                }
            }
        }
    }

    let exit_code = if findings.is_empty() { 0 } else { 1 };
    let msg = if exit_code == 0 {
        "floor-guard: clean".to_string()
    } else {
        format!("floor-guard: {} violation(s)", findings.len())
    };
    (
        GateResult {
            name: "floor-guard".into(),
            command: format!("run_floor_guard(--base {})", base_ref),
            exit_code,
            status: if exit_code == 0 { "PASS" } else { "BLOCK" }.into(),
            message: msg,
            stdout: String::new(),
            stderr: String::new(),
            fingerprint: String::new(),
            violations: findings,
        },
        touched_files.into_iter().collect(),
    )
}

fn kill_process_tree(pid: u32) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("taskkill")
            .args(["/pid", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
    }
}

fn normalize_for_fingerprint(text: &str) -> String {
    // Strip volatile numeric timings (e.g., "duration_ms 4.52", "(4.52ms)", "finished in 0.01s")
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("duration_ms") || lower.contains("finished in ") {
            continue;
        }
        // Strip parenthesized ms durations like (12.34ms) without re-matching "ms)"
        let mut s = line.to_string();
        while let Some(ms_idx) = s.find("ms)") {
            if let Some(open_idx) = s[..ms_idx].rfind('(') {
                s.replace_range(open_idx..ms_idx + 3, "(X_MS)");
            } else {
                break;
            }
        }
        out.push_str(&s);
        out.push('\n');
    }
    out.trim().to_string()
}

pub fn run_command_gate(name: &str, command: &str, cwd: &Path, timeout_ms: u64) -> GateResult {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.current_dir(cwd)
        .env_remove("NODE_TEST_CONTEXT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return GateResult {
                name: name.into(),
                command: command.into(),
                exit_code: 2,
                status: "INCOMPLETE".into(),
                message: format!("Failed to spawn command: {}", e),
                stdout: String::new(),
                stderr: e.to_string(),
                fingerprint: String::new(),
                violations: vec![],
            };
        }
    };

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stdout_pipe.take() {
            let _ = p.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stderr_pipe.take() {
            let _ = p.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });

    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(100));
    let mut timed_out = false;
    let raw_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    kill_process_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => break None,
        }
    };

    let mut stdout = out_handle.join().unwrap_or_default();
    let mut stderr = err_handle.join().unwrap_or_default();
    if timed_out {
        stderr.push_str(&format!("\nCommand timed out after {}ms", timeout_ms));
    }
    stdout.truncate(16_000);
    stderr.truncate(16_000);

    let normalized_code = match raw_code {
        Some(0) if !timed_out => 0,
        None | Some(2) | Some(126) | Some(127) | Some(9009) => 2,
        Some(_) => 1,
    };

    let fp_source = if !stderr.trim().is_empty() { &stderr } else { &stdout };
    let fingerprint = if normalized_code == 0 {
        String::new()
    } else {
        sha256_bytes(normalize_for_fingerprint(fp_source).as_bytes())[..12].to_string()
    };

    GateResult {
        name: name.into(),
        command: command.into(),
        exit_code: normalized_code,
        status: match normalized_code {
            0 => "PASS",
            1 => "BLOCK",
            _ => "INCOMPLETE",
        }
        .into(),
        message: if normalized_code == 0 {
            "ok".into()
        } else {
            format!("exit={}", normalized_code)
        },
        stdout,
        stderr,
        fingerprint,
        violations: vec![],
    }
}

pub struct AllGatesConfig<'a> {
    pub base_ref: &'a str,
    pub scope_base_ref: &'a str,
    pub expected_hashes: Option<&'a BTreeMap<String, String>>,
    pub allowed_paths: Option<&'a [String]>,
    pub test_files_only: bool,
    pub commands: &'a [CommandGateSpec],
    pub scanners: &'a [ScannerGateSpec],
    pub scanner_report_dir: Option<&'a Path>,
    pub remaining_budget_ms: u64,
}

pub fn run_all_gates(repo_dir: &Path, cfg: &AllGatesConfig<'_>) -> AllGatesResult {
    let mut results = Vec::new();

    // 1. Contract lock integrity
    let lock_res = verify_contract_lock(repo_dir, cfg.expected_hashes);
    results.push(GateResult {
        name: "contract-lock".into(),
        command: "verify_contract_lock(immutable-hashes)".into(),
        exit_code: lock_res.exit_code,
        status: match lock_res.exit_code {
            0 => "PASS",
            1 => "BLOCK",
            _ => "INCOMPLETE",
        }
        .into(),
        message: lock_res.message,
        stdout: String::new(),
        stderr: String::new(),
        fingerprint: String::new(),
        violations: lock_res.violations,
    });

    // 2. Floor guard & diff integrity
    let (floor_res, touched_files) = run_floor_guard(
        repo_dir,
        cfg.base_ref,
        cfg.scope_base_ref,
        cfg.allowed_paths,
        true,
        cfg.test_files_only,
    );
    results.push(floor_res);

    // 3. Configured command gates
    for g in cfg.commands {
        let cap = g.timeout_ms.min(cfg.remaining_budget_ms.max(100));
        results.push(run_command_gate(&g.name, &g.command, repo_dir, cap));
    }

    // 4. External scanner reports
    let touched_src: Vec<String> = touched_files
        .iter()
        .filter(|f| is_source_file(f))
        .cloned()
        .collect();
    for s in cfg.scanners {
        let rp = if Path::new(&s.report_path).is_absolute() {
            PathBuf::from(&s.report_path)
        } else {
            cfg.scanner_report_dir
                .unwrap_or(repo_dir)
                .join(&s.report_path)
        };
        let expected_files: &[String] = if s.tool == "semgrep" {
            &touched_src
        } else {
            &[]
        };
        results.push(run_scanner_quality_gate(
            &s.tool,
            &rp,
            expected_files,
            &s.expected_origins,
        ));
    }

    let overall_exit_code = if results.iter().any(|r| r.exit_code == 2) {
        2
    } else if results.iter().any(|r| r.exit_code != 0) {
        1
    } else {
        0
    };

    AllGatesResult {
        overall_exit_code,
        results,
        touched_files,
    }
}
