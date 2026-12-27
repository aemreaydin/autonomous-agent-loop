use std::collections::BTreeMap;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use agent_loop::json::{parse_json, JsonValue};
use agent_loop::observability::{redact_secrets, TelemetryRecorder};

#[test]
fn telemetry_recorder_emits_redacted_events_spans_and_red_metrics() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("obs-telemetry-test-{}", nanos));
    let mut rec = TelemetryRecorder::new(&dir, "run-obs-1", "cli");

    let mut fields = BTreeMap::new();
    fields.insert(
        "note".into(),
        JsonValue::String("auth header Bearer super-secret-jwt-token and api_key=sk-live-1234567890".into()),
    );
    rec.record_event("info", "run_started", None, fields);

    let root = rec.start_span("run", None, None);
    let child = rec.start_span("implement", Some("slice-1"), Some(&root.span_id));
    rec.finish_span(child, "ok", Some(0), "implemented slice-1");
    rec.record_gate("tests", 0, 42);
    rec.record_gate("floor-guard", 1, 15);
    rec.record_auditor("security-auditor", "APPROVE", 0, 120);
    rec.finish_span(root, "ok", Some(0), "run complete");
    rec.flush_metrics();

    let events_raw = fs::read_to_string(dir.join("events.jsonl")).unwrap();
    assert!(!events_raw.contains("super-secret-jwt-token"));
    assert!(!events_raw.contains("sk-live-1234567890"));
    assert!(events_raw.contains("[REDACTED]"));

    let first_event = parse_json(events_raw.lines().next().unwrap()).unwrap();
    assert_eq!(first_event.get("runId").and_then(|v| v.as_str()), Some("run-obs-1"));
    assert_eq!(first_event.get("entryPoint").and_then(|v| v.as_str()), Some("cli"));
    assert_eq!(first_event.get("event").and_then(|v| v.as_str()), Some("run_started"));

    let trace_raw = fs::read_to_string(dir.join("trace.jsonl")).unwrap();
    let spans: Vec<JsonValue> = trace_raw.lines().map(|l| parse_json(l).unwrap()).collect();
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0].get("stage").and_then(|v| v.as_str()), Some("implement"));
    assert_eq!(spans[0].get("parentSpanId").and_then(|v| v.as_str()), Some("span-1"));

    let metrics_raw = fs::read_to_string(dir.join("metrics.json")).unwrap();
    let metrics = parse_json(&metrics_raw).unwrap();
    assert_eq!(metrics.get("runId").and_then(|v| v.as_str()), Some("run-obs-1"));
    assert!(metrics.get("stageMetrics").and_then(|v| v.get("implement")).is_some());
    assert!(metrics.get("gateMetrics").and_then(|v| v.get("tests")).is_some());
    assert!(metrics.get("auditorMetrics").and_then(|v| v.get("security-auditor")).is_some());

    assert_eq!(redact_secrets("password=mysecretval ok"), "password=[REDACTED] ok");
    let _ = fs::remove_dir_all(&dir);
}
