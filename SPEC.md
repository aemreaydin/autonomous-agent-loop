# Observability Specification for Autonomous Agentic Loop

## Operator & Agent Questions
1. What did the agent do, in what exact order, and how long did each stage, gate, and auditor take?
2. Why did a slice retry, fail a gate, or trip a circuit breaker?
3. What are the aggregate error rates and p50/p95/p99 latencies across stages and gates?
4. How can a human or inspecting agent query a completed or escalated run without reading raw chatter?

## Requirements
- REQ-OBS-1: TelemetryRecorder MUST emit structured JSONL events to `events.jsonl` with stable `event` names, `runId` correlation ID, `entryPoint` (`cli` or `library`), `level` (`info`/`warn`/`error`), and automatic redaction of secrets/tokens (`api_key`, `token`, `password`, `secret`, `Bearer`).
- REQ-OBS-2: TelemetryRecorder MUST emit parent-child execution spans to `trace.jsonl` (`spanId`, `parentSpanId`, `runId`, `stage`, `sliceId`, `status`, `durationMs`) and low-cardinality RED metrics with p50/p95/p99 latency percentiles to `metrics.json`.
- REQ-OBS-3: `run_autonomous_loop` MUST instrument every lifecycle stage, gate evaluation, retry, auditor verdict, and circuit-breaker halt so an induced failure can be diagnosed from telemetry files alone.
- REQ-OBS-4: `agent-loop inspect --repo <dir> --run <runId> [--stage <stage>] [--failures-only] [--json]` MUST load `.loop/runs/<runId>/` telemetry and render a timeline, span breakdown, failure summary, and RED metrics for both humans and agents.
