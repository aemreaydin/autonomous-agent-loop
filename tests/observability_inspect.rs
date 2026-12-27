use std::collections::BTreeMap;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use agent_loop::inspect::{inspect_run, render_inspect_json, render_inspect_text, InspectOptions};
use agent_loop::json::{parse_json, JsonValue};
use agent_loop::observability::TelemetryRecorder;

#[test]
fn inspect_renders_timeline_failures_and_json_for_agents() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let repo = std::env::temp_dir().join(format!("obs-inspect-test-{}", nanos));
    let run_dir = repo.join(".loop/runs/run-inspect-1");
    let mut rec = TelemetryRecorder::new(&run_dir, "run-inspect-1", "cli");

    let root = rec.start_span("run", None, None);
    let s1 = rec.start_span("implement", Some("slice-1"), Some(&root.span_id));
    rec.finish_span(s1, "error", Some(1), "test failed on edge case");
    rec.record_gate("tests", 1, 25);
    rec.record_event("error", "circuit_breaker_tripped", Some("slice-1"), BTreeMap::new());
    rec.finish_span(root, "error", Some(1), "escalated");
    rec.flush_metrics();

    let report = inspect_run(
        &repo,
        &InspectOptions {
            run_id: Some("run-inspect-1".into()),
            stage_filter: Some("implement".into()),
            failures_only: true,
        },
    )
    .unwrap();

    assert_eq!(report.run_id, "run-inspect-1");
    assert_eq!(report.spans.len(), 1);
    assert_eq!(report.spans[0].stage, "implement");
    assert!(!report.events.is_empty());

    let text = render_inspect_text(&report);
    assert!(text.contains("run-inspect-1"));
    assert!(text.contains("implement"));
    assert!(text.contains("circuit_breaker_tripped"));

    let json_str = render_inspect_json(&report);
    let parsed = parse_json(&json_str).unwrap();
    assert_eq!(parsed.get("runId").and_then(|v| v.as_str()), Some("run-inspect-1"));
    assert!(parsed.get("metrics").is_some());

    let _ = fs::remove_dir_all(&repo);
}
