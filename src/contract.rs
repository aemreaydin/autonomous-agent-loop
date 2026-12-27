use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::json::{parse_json, JsonValue};
use crate::sha256::sha256_file_normalized;

pub const CONTRACT_FILES: [&str; 3] = ["SPEC.md", "CONSTRAINTS.md", "TASKS.json"];
pub const LOCK_REL_PATH: &str = ".loop/contract.lock.json";

#[derive(Debug, Clone)]
pub struct ContractIssue {
    pub code: String,
    pub source: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct SliceSpec {
    pub id: String,
    pub title: String,
    pub requirements: Vec<String>,
    pub acceptance_test: String,
    pub allowed_paths: Option<Vec<String>>,
    pub allow_already_green: bool,
}

#[derive(Debug, Clone)]
pub struct FreezeResult {
    pub ok: bool,
    pub exit_code: i32,
    pub reason: String,
    pub hashes: BTreeMap<String, String>,
    pub issues: Vec<ContractIssue>,
}

#[derive(Debug, Clone)]
pub struct LockCheckResult {
    pub ok: bool,
    pub exit_code: i32,
    pub hashes: BTreeMap<String, String>,
    pub violations: Vec<(String, String)>,
    pub message: String,
}

fn strip_fenced_code_blocks(md: &str) -> Vec<String> {
    let mut in_fence = false;
    md.lines()
        .map(|line| {
            if line.trim_start().starts_with("```") {
                in_fence = !in_fence;
                String::new()
            } else if in_fence {
                String::new()
            } else {
                line.to_string()
            }
        })
        .collect()
}

fn has_word_ci(haystack: &str, word: &str) -> bool {
    let lower = haystack.to_ascii_lowercase();
    let target = word.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let tbytes = target.as_bytes();
    if tbytes.len() > bytes.len() {
        return false;
    }
    for i in 0..=(bytes.len() - tbytes.len()) {
        if &bytes[i..i + tbytes.len()] == tbytes {
            let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let right_ok =
                i + tbytes.len() == bytes.len() || !bytes[i + tbytes.len()].is_ascii_alphanumeric();
            if left_ok && right_ok {
                return true;
            }
        }
    }
    false
}

fn is_trivial_command(cmd: &str) -> bool {
    let t = cmd.trim().to_ascii_lowercase();
    t.is_empty() || t == "true" || t == ":" || t == "exit 0" || t.starts_with("echo ") || t == "echo"
}

fn is_valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn parse_tasks_slices(tasks_val: &JsonValue) -> Result<Vec<SliceSpec>, Vec<ContractIssue>> {
    let mut issues = Vec::new();
    let slices_arr = match tasks_val.get("slices").and_then(|v| v.as_array()) {
        Some(arr) if !arr.is_empty() => arr,
        _ => {
            issues.push(ContractIssue {
                code: "invalid-tasks".into(),
                source: "TASKS.json".into(),
                detail: "TASKS.json must contain a non-empty slices array".into(),
            });
            return Err(issues);
        }
    };

    let mut seen_ids = HashSet::new();
    let mut out = Vec::new();
    for (idx, item) in slices_arr.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            issues.push(ContractIssue {
                code: "invalid-slice".into(),
                source: format!("TASKS.json[{}]", idx),
                detail: "Slice must be a JSON object".into(),
            });
            continue;
        };
        let id = match obj.get("id").and_then(|v| v.as_str()) {
            Some(s) if is_valid_id(s) => s.to_string(),
            _ => {
                issues.push(ContractIssue {
                    code: "invalid-slice-id".into(),
                    source: format!("TASKS.json[{}]", idx),
                    detail: "Slice requires a valid string id".into(),
                });
                continue;
            }
        };
        if !seen_ids.insert(id.clone()) {
            issues.push(ContractIssue {
                code: "duplicate-slice-id".into(),
                source: "TASKS.json".into(),
                detail: format!("Duplicate slice id: {}", id),
            });
        }
        let acceptance_test = match obj.get("acceptanceTest").and_then(|v| v.as_str()) {
            Some(s) if !is_trivial_command(s) => s.to_string(),
            _ => {
                issues.push(ContractIssue {
                    code: "invalid-acceptance-test".into(),
                    source: format!("TASKS.json#{}", id),
                    detail: format!("Slice {} requires a non-trivial acceptanceTest command", id),
                });
                String::new()
            }
        };
        let requirements: Vec<String> = match obj.get("requirements").and_then(|v| v.as_array()) {
            Some(arr) if !arr.is_empty() => {
                let mut reqs = Vec::new();
                for r in arr {
                    if let Some(rs) = r.as_str() {
                        if !rs.trim().is_empty() {
                            reqs.push(rs.to_string());
                        }
                    }
                }
                if reqs.len() != arr.len() {
                    issues.push(ContractIssue {
                        code: "missing-requirements".into(),
                        source: format!("TASKS.json#{}", id),
                        detail: format!("Slice {} requirements must be non-empty strings", id),
                    });
                }
                reqs
            }
            _ => {
                issues.push(ContractIssue {
                    code: "missing-requirements".into(),
                    source: format!("TASKS.json#{}", id),
                    detail: format!("Slice {} must map to at least one SPEC requirement", id),
                });
                Vec::new()
            }
        };
        let allowed_paths = match obj.get("allowedPaths") {
            None => None,
            Some(JsonValue::Array(arr)) => {
                let mut paths = Vec::new();
                let mut valid = true;
                for p in arr {
                    if let Some(ps) = p.as_str() {
                        if ps.trim().is_empty()
                            || Path::new(ps).is_absolute()
                            || ps.contains("..")
                            || ps.starts_with("./")
                        {
                            valid = false;
                        } else {
                            paths.push(ps.to_string());
                        }
                    } else {
                        valid = false;
                    }
                }
                if !valid {
                    issues.push(ContractIssue {
                        code: "invalid-allowed-paths".into(),
                        source: format!("TASKS.json#{}", id),
                        detail: format!("Slice {} allowedPaths must be safe repo-relative paths", id),
                    });
                }
                Some(paths)
            }
            Some(_) => {
                issues.push(ContractIssue {
                    code: "invalid-allowed-paths".into(),
                    source: format!("TASKS.json#{}", id),
                    detail: format!("Slice {} allowedPaths must be an array", id),
                });
                None
            }
        };

        out.push(SliceSpec {
            id: id.clone(),
            title: obj
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .to_string(),
            requirements,
            acceptance_test,
            allowed_paths,
            allow_already_green: obj
                .get("allowAlreadyGreen")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        });
    }

    if issues.is_empty() {
        Ok(out)
    } else {
        Err(issues)
    }
}

pub fn detect_spec_ambiguities(
    spec_text: &str,
    constraints_text: &str,
    tasks_val: &JsonValue,
) -> Vec<ContractIssue> {
    let mut issues = Vec::new();
    let spec_lines = strip_fenced_code_blocks(spec_text);

    // 1. Unresolved placeholders / open questions
    let markers = ["TBD", "TODO", "FIXME", "TBA", "OPEN QUESTION", "UNDECIDED"];
    for (idx, line) in spec_lines.iter().enumerate() {
        for m in markers {
            if has_word_ci(line, m) {
                issues.push(ContractIssue {
                    code: "unresolved-marker".into(),
                    source: format!("SPEC.md:{}", idx + 1),
                    detail: format!("Unresolved specification ambiguity: {}", line.trim()),
                });
            }
        }
        if line.contains("???") {
            issues.push(ContractIssue {
                code: "question-placeholder".into(),
                source: format!("SPEC.md:{}", idx + 1),
                detail: format!("Unresolved question placeholder: {}", line.trim()),
            });
        }
    }

    // 2. Contradiction detection: MUST vs MUST NOT / SHALL vs SHALL NOT on same subject+predicate
    let mut req_map: HashMap<String, (bool, usize, String)> = HashMap::new();
    for (idx, line) in spec_lines.iter().enumerate() {
        let upper = line.to_ascii_uppercase();
        for (needle, is_neg) in [
            (" MUST NOT ", true),
            (" SHALL NOT ", true),
            (" MUST ", false),
            (" SHALL ", false),
        ] {
            if let Some(pos) = upper.find(needle) {
                let left = line[..pos].trim();
                let subject = left
                    .split_whitespace()
                    .last()
                    .unwrap_or("")
                    .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                    .to_ascii_lowercase();
                let predicate = line[pos + needle.len()..]
                    .split(['.', ';'])
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_ascii_lowercase();
                if subject.len() >= 3 && !predicate.is_empty() {
                    let key = format!("{}::{}", subject, predicate);
                    if let Some((prev_neg, prev_line, prev_text)) = req_map.get(&key) {
                        if *prev_neg != is_neg {
                            issues.push(ContractIssue {
                                code: "spec-contradiction".into(),
                                source: format!("SPEC.md:{} vs SPEC.md:{}", prev_line, idx + 1),
                                detail: format!(
                                    "Contradictory requirement for \"{}\": \"{}\" vs \"{}\"",
                                    subject,
                                    prev_text,
                                    line.trim()
                                ),
                            });
                        }
                    } else {
                        req_map.insert(key, (is_neg, idx + 1, line.trim().to_string()));
                    }
                }
                break;
            }
        }
    }

    // Conflicting HTTP status codes for same condition
    let mut status_map: HashMap<String, (String, usize)> = HashMap::new();
    for (idx, line) in spec_lines.iter().enumerate() {
        let lower = line.to_ascii_lowercase();
        for prefix in ["on ", "for ", "when "] {
            if let Some(start) = lower.find(prefix) {
                let rest = &lower[start + prefix.len()..];
                if let Some(ret_pos) = rest.find("return ") {
                    let cond = rest[..ret_pos]
                        .trim()
                        .trim_end_matches("must")
                        .trim()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let after_ret = rest[ret_pos + 7..].trim().trim_start_matches("http ").trim();
                    let code: String = after_ret.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if cond.len() >= 4 && code.len() == 3 {
                        if let Some((prev_code, prev_line)) = status_map.get(&cond) {
                            if prev_code != &code {
                                issues.push(ContractIssue {
                                    code: "spec-contradiction".into(),
                                    source: format!("SPEC.md:{} vs SPEC.md:{}", prev_line, idx + 1),
                                    detail: format!(
                                        "Conflicting status codes for \"{}\": {} vs {}",
                                        cond, prev_code, code
                                    ),
                                });
                            }
                        } else {
                            status_map.insert(cond, (code, idx + 1));
                        }
                    }
                }
            }
        }
    }

    // 3. CONSTRAINTS.md check
    if constraints_text.trim().is_empty() {
        issues.push(ContractIssue {
            code: "empty-constraints".into(),
            source: "CONSTRAINTS.md".into(),
            detail: "CONSTRAINTS.md is empty".into(),
        });
    } else {
        let has_section = constraints_text.contains("| Dimension |")
            || constraints_text.to_ascii_lowercase().contains("## floor");
        let has_rule = constraints_text.lines().any(|l| {
            let t = l.trim();
            (t.starts_with("- ") || t.starts_with("* ")) && t.len() > 2
                || (t.starts_with('|')
                    && t.matches('|').count() >= 3
                    && !t.to_ascii_lowercase().contains("| dimension")
                    && !t.contains("---"))
        });
        if !has_section || !has_rule {
            issues.push(ContractIssue {
                code: "malformed-constraints".into(),
                source: "CONSTRAINTS.md".into(),
                detail: "CONSTRAINTS.md must define Floor or Enforced dimensions with concrete rules".into(),
            });
        }
    }

    // 4. TASKS.json validation
    if let Err(task_issues) = parse_tasks_slices(tasks_val) {
        issues.extend(task_issues);
    }

    issues
}

pub fn freeze_front_door_contract(repo_dir: &Path, owner: &str, force: bool) -> FreezeResult {
    let mut missing = Vec::new();
    for f in CONTRACT_FILES {
        if !repo_dir.join(f).exists() {
            missing.push(f);
        }
    }
    if !missing.is_empty() {
        return FreezeResult {
            ok: false,
            exit_code: 2,
            reason: format!("Missing required front-door artifacts: {}", missing.join(", ")),
            hashes: BTreeMap::new(),
            issues: missing
                .into_iter()
                .map(|m| ContractIssue {
                    code: "missing-artifact".into(),
                    source: m.into(),
                    detail: format!("{} not found", m),
                })
                .collect(),
        };
    }

    let spec_text = match fs::read_to_string(repo_dir.join("SPEC.md")) {
        Ok(s) => s,
        Err(e) => {
            return FreezeResult {
                ok: false,
                exit_code: 2,
                reason: format!("Failed to read SPEC.md: {}", e),
                hashes: BTreeMap::new(),
                issues: vec![],
            };
        }
    };
    let constraints_text = match fs::read_to_string(repo_dir.join("CONSTRAINTS.md")) {
        Ok(s) => s,
        Err(e) => {
            return FreezeResult {
                ok: false,
                exit_code: 2,
                reason: format!("Failed to read CONSTRAINTS.md: {}", e),
                hashes: BTreeMap::new(),
                issues: vec![],
            };
        }
    };
    let tasks_raw = match fs::read_to_string(repo_dir.join("TASKS.json")) {
        Ok(s) => s,
        Err(e) => {
            return FreezeResult {
                ok: false,
                exit_code: 2,
                reason: format!("Failed to read TASKS.json: {}", e),
                hashes: BTreeMap::new(),
                issues: vec![],
            };
        }
    };
    let tasks_val = match parse_json(&tasks_raw) {
        Ok(v) => v,
        Err(e) => {
            return FreezeResult {
                ok: false,
                exit_code: 2,
                reason: format!("TASKS.json is not valid JSON: {}", e),
                hashes: BTreeMap::new(),
                issues: vec![ContractIssue {
                    code: "invalid-json".into(),
                    source: "TASKS.json".into(),
                    detail: e,
                }],
            };
        }
    };

    let issues = detect_spec_ambiguities(&spec_text, &constraints_text, &tasks_val);
    if !issues.is_empty() && !force {
        return FreezeResult {
            ok: false,
            exit_code: 1,
            reason: format!("Front-door contract blocked: {} issue(s) found", issues.len()),
            hashes: BTreeMap::new(),
            issues,
        };
    }

    let mut hashes = BTreeMap::new();
    for f in CONTRACT_FILES {
        match sha256_file_normalized(&repo_dir.join(f)) {
            Ok(h) => {
                hashes.insert(f.to_string(), h);
            }
            Err(e) => {
                return FreezeResult {
                    ok: false,
                    exit_code: 2,
                    reason: format!("Failed hashing {}: {}", f, e),
                    hashes: BTreeMap::new(),
                    issues: vec![],
                };
            }
        }
    }

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut hash_obj = BTreeMap::new();
    for (k, v) in &hashes {
        hash_obj.insert(k.clone(), JsonValue::String(v.clone()));
    }
    let slice_count = tasks_val
        .get("slices")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    let mut lock_obj = BTreeMap::new();
    lock_obj.insert("schemaVersion".into(), JsonValue::Number(1.0));
    lock_obj.insert("frozenAtEpoch".into(), JsonValue::Number(now_secs as f64));
    lock_obj.insert("owner".into(), JsonValue::String(owner.to_string()));
    lock_obj.insert("hashes".into(), JsonValue::Object(hash_obj));
    lock_obj.insert("sliceCount".into(), JsonValue::Number(slice_count as f64));

    let lock_path = repo_dir.join(LOCK_REL_PATH);
    if let Some(parent) = lock_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = fs::write(&lock_path, JsonValue::Object(lock_obj).to_json_string() + "\n") {
        return FreezeResult {
            ok: false,
            exit_code: 2,
            reason: format!("Failed writing contract lock: {}", e),
            hashes: BTreeMap::new(),
            issues: vec![],
        };
    }

    FreezeResult {
        ok: true,
        exit_code: 0,
        reason: "Contract frozen".into(),
        hashes,
        issues: vec![],
    }
}

pub fn verify_contract_lock(
    repo_dir: &Path,
    expected_hashes: Option<&BTreeMap<String, String>>,
) -> LockCheckResult {
    let hashes: BTreeMap<String, String> = match expected_hashes {
        Some(h) => h.clone(),
        None => {
            let lock_path = repo_dir.join(LOCK_REL_PATH);
            if !lock_path.exists() {
                return LockCheckResult {
                    ok: false,
                    exit_code: 2,
                    hashes: BTreeMap::new(),
                    violations: vec![("missing-contract-lock".into(), LOCK_REL_PATH.into())],
                    message: "Contract lock missing; run front-door freeze first".into(),
                };
            }
            let raw = match fs::read_to_string(&lock_path) {
                Ok(s) => s,
                Err(_) => {
                    return LockCheckResult {
                        ok: false,
                        exit_code: 2,
                        hashes: BTreeMap::new(),
                        violations: vec![("corrupt-contract-lock".into(), LOCK_REL_PATH.into())],
                        message: "Contract lock unreadable".into(),
                    };
                }
            };
            let parsed = match parse_json(&raw) {
                Ok(v) => v,
                Err(_) => {
                    return LockCheckResult {
                        ok: false,
                        exit_code: 2,
                        hashes: BTreeMap::new(),
                        violations: vec![("corrupt-contract-lock".into(), LOCK_REL_PATH.into())],
                        message: "Contract lock is invalid JSON".into(),
                    };
                }
            };
            let Some(hobj) = parsed.get("hashes").and_then(|v| v.as_object()) else {
                return LockCheckResult {
                    ok: false,
                    exit_code: 2,
                    hashes: BTreeMap::new(),
                    violations: vec![("invalid-contract-lock".into(), LOCK_REL_PATH.into())],
                    message: "Contract lock missing hashes object".into(),
                };
            };
            let mut m = BTreeMap::new();
            for (k, v) in hobj {
                if let Some(s) = v.as_str() {
                    m.insert(k.clone(), s.to_string());
                }
            }
            m
        }
    };

    let mut violations = Vec::new();
    for f in CONTRACT_FILES {
        let full = repo_dir.join(f);
        if !full.exists() {
            violations.push(("contract-file-deleted".into(), f.into()));
            continue;
        }
        let Some(exp) = hashes.get(f) else {
            return LockCheckResult {
                ok: false,
                exit_code: 2,
                hashes: BTreeMap::new(),
                violations: vec![("invalid-lock-hash".into(), f.into())],
                message: format!("Missing lock hash for {}", f),
            };
        };
        if exp.len() != 64 || !exp.bytes().all(|b| b.is_ascii_hexdigit()) {
            return LockCheckResult {
                ok: false,
                exit_code: 2,
                hashes: BTreeMap::new(),
                violations: vec![("invalid-lock-hash".into(), f.into())],
                message: format!("Invalid lock hash for {}", f),
            };
        }
        match sha256_file_normalized(&full) {
            Ok(actual) if actual != *exp => {
                violations.push(("contract-tampered".into(), f.into()));
            }
            Err(_) => {
                violations.push(("contract-unreadable".into(), f.into()));
            }
            _ => {}
        }
    }

    if !violations.is_empty() {
        return LockCheckResult {
            ok: false,
            exit_code: 1,
            hashes,
            message: format!(
                "Contract integrity failed: {}",
                violations
                    .iter()
                    .map(|(r, w)| format!("{}@{}", r, w))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            violations,
        };
    }

    LockCheckResult {
        ok: true,
        exit_code: 0,
        hashes,
        violations: vec![],
        message: "Contract lock verified".into(),
    }
}
