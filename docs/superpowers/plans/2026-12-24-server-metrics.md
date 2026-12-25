# Server Metrics Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Expose lag and match-quality metrics from `mag-gameplay` and main Medius at `GET /metrics`.

**Architecture:** Each process owns lock-free counters and a tiny HTTP listener. Hot paths only add to counters; text is built when scraped.

**Tech Stack:** Rust std, .NET 10 BCL, Helm.

**Spec:** `docs/superpowers/specs/2026-12-24-server-metrics-design.md`

## Global Constraints

- `MAG_METRICS_LISTEN=IP:port`; unset is off; invalid stops startup and names the variable.
- Prometheus text format 0.0.4; no names, addresses or match IDs; no new dependencies.
- Rendered chart output is unchanged while `metrics.enabled` is false.

## Review Focus

- The same `match_terminal` arriving in a frame and an event reply: counted once.
- A scraper that connects and sends nothing: later scrapes still answer.
- An echo answered late, twice or with an unknown timestamp: no false sample.
- A step that overruns several intervals: every missed one counts as skipped.
- Text in a label (worker ID, reason) with quotes or newlines: escaped.

### Task 1: Gameplay

**Files:** create `gameplay/src/metrics.rs`, `gameplay/tests/metrics.rs`; modify `gameplay/src/lib.rs`, `gameplay/src/main.rs`.

**Produces:** `WorldMetrics::{record_step(wait_us, engine_us, ok), record_skipped(n), record_event(us), render()}`, `metrics::listen_address(Option<String>)`, `metrics::serve(TcpListener, Arc<WorldMetrics>)`.

- [ ] Tests: cumulative buckets, failures, skipped steps, address parsing, HTTP 200/404/405, silent client. See them fail.
- [ ] Implement; record outside the engine lock. `cargo test`, `clippy`, `fmt` pass. Commit.

### Task 2: Medius

**Files:** create `horizon/Server.Medius/Medius/MagMetrics.cs`, `MagMetricsEndpoint.cs`, `horizon/Tests.MagPlugin/MetricsChecks.cs`; modify `Server.Dme/Models/ClientObject.cs`, `Server.Dme/TcpServer.cs`, `LocalDmeHost*.cs`, `MagWorldRegistry.Queue.cs`, `Program.cs`.

**Produces:** `MagMetrics.Current`, `ClientObject.RoundTripMeasured`.

- [ ] Tests: echo timing, one count per match, release phase, queue wait, status gauges, settings, HTTP. See them fail.
- [ ] Implement. The full `Tests.MagPlugin` run passes. Commit.

### Task 3: Chart and docs

**Files:** modify chart `values.yaml`, `_deployment.tpl`, `README.md`, `tests/test_helm_chart.py`; create `docs/metrics.md`.

- [ ] Tests: off renders nothing new; on sets the variable and named port on `medius` and every worker, never `maps`; port clashes fail.
- [ ] Implement. `helm lint --strict`, chart tests and `tools/check_public_tree.py` pass. Commit.
