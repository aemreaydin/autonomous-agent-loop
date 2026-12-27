use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::json::{parse_json, JsonValue};

#[derive(Debug, Clone)]
pub struct InspectOptions {
    pub run_id: Option<String>,
    pub stage_filter: Option<String>,
    pub failures_only: bool,
}

#[derive(Debug, Clone)]
pub struct InspectedSpan {
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub stage: String,
    pub slice_id: Option<String>,
    pub status: String,
    pub duration_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct InspectedEvent {
    pub ts_epoch_ms: u128,
    pub level: String,
    pub event: String,
    pub slice_id: Option<String>,
    pub raw_fields: String,
}

#[derive(Debug, Clone)]
pub struct InspectReport {
    pub run_id: String,
    pub spans: Vec<InspectedSpan>,
    pub events: Vec<InspectedEvent>,
    pub metrics: JsonValue,
}

fn resolve_run_id(repo_dir: &Path, requested: Option<&str>) -> Result<String, String> {
    if let Some(id) = requested {
        return Ok(id.to_string());
    }
    let runs_dir = repo_dir.join(".loop/runs");
    let entries = fs::read_dir(&runs_dir)
        .map_err(|e| format!("No runs found in {}: {}", runs_dir.display(), e))?;
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names.pop().ok_or_else(|| "No run directories found".to_string())
}

pub fn inspect_run(repo_dir: &Path, opts: &InspectOptions) -> Result<InspectReport, String> {
    let run_id = resolve_run_id(repo_dir, opts.run_id.as_deref())?;
    let run_dir = repo_dir.join(".loop/runs").join(&run_id);
    if !run_dir.exists() {
        return Err(format!("Run directory not found: {}", run_dir.display()));
    }

    let mut spans = Vec::new();
    if let Ok(raw) = fs::read_to_string(run_dir.join("trace.jsonl")) {
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(v) = parse_json(line) {
                let stage = v.get("stage").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let status = v.get("status").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if let Some(ref sf) = opts.stage_filter {
                    if &stage != sf {
                        continue;
                    }
                }
                if opts.failures_only && status == "ok" {
                    continue;
                }
                spans.push(InspectedSpan {
                    span_id: v.get("spanId").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    parent_span_id: v.get("parentSpanId").and_then(|x| x.as_str()).map(|s| s.to_string()),
                    stage,
                    slice_id: v.get("sliceId").and_then(|x| x.as_str()).map(|s| s.to_string()),
                    status,
                    duration_ms: v
                        .get("durationMs")
                        .and_then(|x| match x {
                            JsonValue::Number(n) => Some(*n as u64),
                            _ => None,
                        })
                        .unwrap_or(0),
                    detail: v.get("detail").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                });
            }
        }
    }

    let mut events = Vec::new();
    if let Ok(raw) = fs::read_to_string(run_dir.join("events.jsonl")) {
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(v) = parse_json(line) {
                let level = v.get("level").and_then(|x| x.as_str()).unwrap_or("info").to_string();
                if opts.failures_only && level == "info" {
                    continue;
                }
                events.push(InspectedEvent {
                    ts_epoch_ms: v
                        .get("tsEpochMs")
                        .and_then(|x| match x {
                            JsonValue::Number(n) => Some(*n as u128),
                            _ => None,
                        })
                        .unwrap_or(0),
                    level,
                    event: v.get("event").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    slice_id: v.get("sliceId").and_then(|x| x.as_str()).map(|s| s.to_string()),
                    raw_fields: v
                        .get("fields")
                        .map(|f| f.to_json_string())
                        .unwrap_or_else(|| "{}".into()),
                });
            }
        }
    }

    let metrics = fs::read_to_string(run_dir.join("metrics.json"))
        .ok()
        .and_then(|raw| parse_json(&raw).ok())
        .unwrap_or(JsonValue::Null);

    Ok(InspectReport {
        run_id,
        spans,
        events,
        metrics,
    })
}

pub fn render_inspect_text(report: &InspectReport) -> String {
    let mut lines = vec![
        format!("=== Agent Loop Inspect: {} ===", report.run_id),
        String::new(),
        format!("Spans ({}):", report.spans.len()),
    ];
    for s in &report.spans {
        let slice = s.slice_id.as_deref().unwrap_or("-");
        let parent = s.parent_span_id.as_deref().unwrap_or("root");
        lines.push(format!(
            "  [{}] {} (parent={}) slice={} status={} duration={}ms detail={}",
            s.span_id, s.stage, parent, slice, s.status, s.duration_ms, s.detail
        ));
    }
    lines.push(String::new());
    lines.push(format!("Events ({}):", report.events.len()));
    for e in &report.events {
        let slice = e.slice_id.as_deref().unwrap_or("-");
        lines.push(format!(
            "  [{}] {} slice={} fields={}",
            e.level, e.event, slice, e.raw_fields
        ));
    }
    lines.push(String::new());
    lines.push(format!("RED Metrics: {}", report.metrics.to_json_string()));
    lines.join("\n")
}

pub fn render_inspect_json(report: &InspectReport) -> String {
    let spans: Vec<JsonValue> = report
        .spans
        .iter()
        .map(|s| {
            let mut m = BTreeMap::new();
            m.insert("spanId".into(), JsonValue::String(s.span_id.clone()));
            if let Some(ref p) = s.parent_span_id {
                m.insert("parentSpanId".into(), JsonValue::String(p.clone()));
            }
            m.insert("stage".into(), JsonValue::String(s.stage.clone()));
            if let Some(ref sid) = s.slice_id {
                m.insert("sliceId".into(), JsonValue::String(sid.clone()));
            }
            m.insert("status".into(), JsonValue::String(s.status.clone()));
            m.insert("durationMs".into(), JsonValue::Number(s.duration_ms as f64));
            m.insert("detail".into(), JsonValue::String(s.detail.clone()));
            JsonValue::Object(m)
        })
        .collect();

    let events: Vec<JsonValue> = report
        .events
        .iter()
        .map(|e| {
            let mut m = BTreeMap::new();
            m.insert("tsEpochMs".into(), JsonValue::Number(e.ts_epoch_ms as f64));
            m.insert("level".into(), JsonValue::String(e.level.clone()));
            m.insert("event".into(), JsonValue::String(e.event.clone()));
            if let Some(ref sid) = e.slice_id {
                m.insert("sliceId".into(), JsonValue::String(sid.clone()));
            }
            m.insert("fields".into(), JsonValue::String(e.raw_fields.clone()));
            JsonValue::Object(m)
        })
        .collect();

    let mut root = BTreeMap::new();
    root.insert("runId".into(), JsonValue::String(report.run_id.clone()));
    root.insert("spans".into(), JsonValue::Array(spans));
    root.insert("events".into(), JsonValue::Array(events));
    root.insert("metrics".into(), report.metrics.clone());
    JsonValue::Object(root).to_json_string()
}
