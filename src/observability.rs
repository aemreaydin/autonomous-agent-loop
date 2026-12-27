use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::json::JsonValue;

#[derive(Debug, Clone)]
pub struct SpanHandle {
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub stage: String,
    pub slice_id: Option<String>,
    pub started_epoch_ms: u128,
    started_at: Instant,
}

#[derive(Debug, Default)]
struct StageStats {
    durations_ms: Vec<u64>,
    error_count: usize,
}

#[derive(Debug, Default)]
struct GateStats {
    pass_count: usize,
    block_count: usize,
    incomplete_count: usize,
}

#[derive(Debug, Default)]
struct AuditorStats {
    approve_count: usize,
    request_changes_count: usize,
    total_blocking_findings: usize,
}

pub struct TelemetryRecorder {
    out_dir: PathBuf,
    run_id: String,
    entry_point: String,
    next_span_num: usize,
    total_events: usize,
    total_spans: usize,
    stage_stats: BTreeMap<String, StageStats>,
    gate_stats: BTreeMap<String, GateStats>,
    auditor_stats: BTreeMap<String, AuditorStats>,
}

fn now_epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn redact_secrets(input: &str) -> String {
    let mut out = input.to_string();
    // Redact Bearer tokens
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(pos) = lower.find("bearer ") else { break };
        let val_start = pos + 7;
        let val_end = out[val_start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '}'))
            .map(|o| val_start + o)
            .unwrap_or(out.len());
        if &out[val_start..val_end] == "[REDACTED]" {
            break;
        }
        out.replace_range(val_start..val_end, "[REDACTED]");
    }

    // Redact key=value / key:value for sensitive keys
    let keys = ["api_key", "apikey", "password", "secret", "token"];
    for key in keys {
        let mut search_from = 0;
        loop {
            let lower = out.to_ascii_lowercase();
            let Some(rel) = lower[search_from..].find(key) else { break };
            let abs = search_from + rel;
            let after_key = abs + key.len();
            let bytes = out.as_bytes();
            if after_key < bytes.len() && matches!(bytes[after_key], b'=' | b':') {
                let mut val_start = after_key + 1;
                while val_start < bytes.len() && matches!(bytes[val_start], b' ' | b'"' | b'\'') {
                    val_start += 1;
                }
                let val_end = out[val_start..]
                    .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '}' | ')'))
                    .map(|o| val_start + o)
                    .unwrap_or(out.len());
                if val_end > val_start && &out[val_start..val_end] != "[REDACTED]" {
                    out.replace_range(val_start..val_end, "[REDACTED]");
                    search_from = val_start + "[REDACTED]".len();
                    continue;
                }
            }
            search_from = after_key;
        }
    }
    out
}

fn redact_json(val: &JsonValue) -> JsonValue {
    match val {
        JsonValue::String(s) => JsonValue::String(redact_secrets(s)),
        JsonValue::Array(items) => JsonValue::Array(items.iter().map(redact_json).collect()),
        JsonValue::Object(map) => {
            let mut m = BTreeMap::new();
            for (k, v) in map {
                let lk = k.to_ascii_lowercase();
                if lk.contains("secret") || lk.contains("password") || lk.contains("token") || lk.contains("api_key") {
                    m.insert(k.clone(), JsonValue::String("[REDACTED]".into()));
                } else {
                    m.insert(k.clone(), redact_json(v));
                }
            }
            JsonValue::Object(m)
        }
        other => other.clone(),
    }
}

fn percentile(sorted: &[u64], pct: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * pct).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

impl TelemetryRecorder {
    pub fn new(out_dir: &Path, run_id: &str, entry_point: &str) -> Self {
        let _ = fs::create_dir_all(out_dir);
        Self {
            out_dir: out_dir.to_path_buf(),
            run_id: run_id.to_string(),
            entry_point: entry_point.to_string(),
            next_span_num: 0,
            total_events: 0,
            total_spans: 0,
            stage_stats: BTreeMap::new(),
            gate_stats: BTreeMap::new(),
            auditor_stats: BTreeMap::new(),
        }
    }

    fn append_jsonl(&self, file_name: &str, val: &JsonValue) {
        let path = self.out_dir.join(file_name);
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{}", val.to_json_string());
        }
    }

    pub fn record_event(
        &mut self,
        level: &str,
        event: &str,
        slice_id: Option<&str>,
        fields: BTreeMap<String, JsonValue>,
    ) {
        self.total_events += 1;
        let mut obj = BTreeMap::new();
        obj.insert("tsEpochMs".into(), JsonValue::Number(now_epoch_ms() as f64));
        obj.insert("runId".into(), JsonValue::String(self.run_id.clone()));
        obj.insert("entryPoint".into(), JsonValue::String(self.entry_point.clone()));
        obj.insert("level".into(), JsonValue::String(level.to_string()));
        obj.insert("event".into(), JsonValue::String(event.to_string()));
        if let Some(sid) = slice_id {
            obj.insert("sliceId".into(), JsonValue::String(sid.to_string()));
        }
        let mut redacted_fields = BTreeMap::new();
        for (k, v) in fields {
            redacted_fields.insert(k, redact_json(&v));
        }
        obj.insert("fields".into(), JsonValue::Object(redacted_fields));
        self.append_jsonl("events.jsonl", &JsonValue::Object(obj));
    }

    pub fn start_span(
        &mut self,
        stage: &str,
        slice_id: Option<&str>,
        parent_span_id: Option<&str>,
    ) -> SpanHandle {
        self.next_span_num += 1;
        SpanHandle {
            span_id: format!("span-{}", self.next_span_num),
            parent_span_id: parent_span_id.map(|s| s.to_string()),
            stage: stage.to_string(),
            slice_id: slice_id.map(|s| s.to_string()),
            started_epoch_ms: now_epoch_ms(),
            started_at: Instant::now(),
        }
    }

    pub fn finish_span(
        &mut self,
        span: SpanHandle,
        status: &str,
        exit_code: Option<i32>,
        detail: &str,
    ) {
        self.total_spans += 1;
        let duration_ms = span.started_at.elapsed().as_millis() as u64;
        let entry = self.stage_stats.entry(span.stage.clone()).or_default();
        entry.durations_ms.push(duration_ms);
        if status != "ok" {
            entry.error_count += 1;
        }

        let mut obj = BTreeMap::new();
        obj.insert("spanId".into(), JsonValue::String(span.span_id));
        if let Some(pid) = span.parent_span_id {
            obj.insert("parentSpanId".into(), JsonValue::String(pid));
        }
        obj.insert("runId".into(), JsonValue::String(self.run_id.clone()));
        obj.insert("entryPoint".into(), JsonValue::String(self.entry_point.clone()));
        obj.insert("stage".into(), JsonValue::String(span.stage));
        if let Some(sid) = span.slice_id {
            obj.insert("sliceId".into(), JsonValue::String(sid));
        }
        obj.insert("startedEpochMs".into(), JsonValue::Number(span.started_epoch_ms as f64));
        obj.insert("durationMs".into(), JsonValue::Number(duration_ms as f64));
        obj.insert("status".into(), JsonValue::String(status.to_string()));
        if let Some(code) = exit_code {
            obj.insert("exitCode".into(), JsonValue::Number(code as f64));
        }
        obj.insert("detail".into(), JsonValue::String(redact_secrets(detail)));
        self.append_jsonl("trace.jsonl", &JsonValue::Object(obj));
    }

    pub fn record_gate(&mut self, gate_name: &str, exit_code: i32, duration_ms: u64) {
        let stats = self.gate_stats.entry(gate_name.to_string()).or_default();
        match exit_code {
            0 => stats.pass_count += 1,
            1 => stats.block_count += 1,
            _ => stats.incomplete_count += 1,
        }
        let level = if exit_code == 0 { "info" } else { "error" };
        let mut fields = BTreeMap::new();
        fields.insert("gate".into(), JsonValue::String(gate_name.to_string()));
        fields.insert("exitCode".into(), JsonValue::Number(exit_code as f64));
        fields.insert("durationMs".into(), JsonValue::Number(duration_ms as f64));
        self.record_event(level, "gate_evaluated", None, fields);
    }

    pub fn record_auditor(
        &mut self,
        persona: &str,
        verdict: &str,
        blocking_count: usize,
        duration_ms: u64,
    ) {
        let stats = self.auditor_stats.entry(persona.to_string()).or_default();
        if verdict == "APPROVE" {
            stats.approve_count += 1;
        } else {
            stats.request_changes_count += 1;
        }
        stats.total_blocking_findings += blocking_count;
        let level = if blocking_count == 0 { "info" } else { "warn" };
        let mut fields = BTreeMap::new();
        fields.insert("persona".into(), JsonValue::String(persona.to_string()));
        fields.insert("verdict".into(), JsonValue::String(verdict.to_string()));
        fields.insert("blockingCount".into(), JsonValue::Number(blocking_count as f64));
        fields.insert("durationMs".into(), JsonValue::Number(duration_ms as f64));
        self.record_event(level, "auditor_completed", None, fields);
    }

    pub fn flush_metrics(&self) {
        let mut stages_obj = BTreeMap::new();
        for (stage, stats) in &self.stage_stats {
            let mut sorted = stats.durations_ms.clone();
            sorted.sort_unstable();
            let count = sorted.len();
            let err_rate = if count == 0 {
                0.0
            } else {
                stats.error_count as f64 / count as f64
            };
            let mut so = BTreeMap::new();
            so.insert("count".into(), JsonValue::Number(count as f64));
            so.insert("errorCount".into(), JsonValue::Number(stats.error_count as f64));
            so.insert("errorRate".into(), JsonValue::Number(err_rate));
            so.insert("p50Ms".into(), JsonValue::Number(percentile(&sorted, 0.50) as f64));
            so.insert("p95Ms".into(), JsonValue::Number(percentile(&sorted, 0.95) as f64));
            so.insert("p99Ms".into(), JsonValue::Number(percentile(&sorted, 0.99) as f64));
            stages_obj.insert(stage.clone(), JsonValue::Object(so));
        }

        let mut gates_obj = BTreeMap::new();
        for (gate, stats) in &self.gate_stats {
            let mut go = BTreeMap::new();
            go.insert("passCount".into(), JsonValue::Number(stats.pass_count as f64));
            go.insert("blockCount".into(), JsonValue::Number(stats.block_count as f64));
            go.insert("incompleteCount".into(), JsonValue::Number(stats.incomplete_count as f64));
            gates_obj.insert(gate.clone(), JsonValue::Object(go));
        }

        let mut aud_obj = BTreeMap::new();
        for (persona, stats) in &self.auditor_stats {
            let mut ao = BTreeMap::new();
            ao.insert("approveCount".into(), JsonValue::Number(stats.approve_count as f64));
            ao.insert(
                "requestChangesCount".into(),
                JsonValue::Number(stats.request_changes_count as f64),
            );
            ao.insert(
                "totalBlockingFindings".into(),
                JsonValue::Number(stats.total_blocking_findings as f64),
            );
            aud_obj.insert(persona.clone(), JsonValue::Object(ao));
        }

        let mut root = BTreeMap::new();
        root.insert("runId".into(), JsonValue::String(self.run_id.clone()));
        root.insert("entryPoint".into(), JsonValue::String(self.entry_point.clone()));
        root.insert("totalEvents".into(), JsonValue::Number(self.total_events as f64));
        root.insert("totalSpans".into(), JsonValue::Number(self.total_spans as f64));
        root.insert("stageMetrics".into(), JsonValue::Object(stages_obj));
        root.insert("gateMetrics".into(), JsonValue::Object(gates_obj));
        root.insert("auditorMetrics".into(), JsonValue::Object(aud_obj));

        let _ = fs::write(
            self.out_dir.join("metrics.json"),
            JsonValue::Object(root).to_json_string() + "\n",
        );
    }
}
