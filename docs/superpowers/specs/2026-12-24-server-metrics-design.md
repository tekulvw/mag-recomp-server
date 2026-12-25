# Server metrics endpoint

Approved 2026-12-24.

**Why.** Operators cannot see lag or match quality after the fact. The world scheduler can time its steps, but only into
a local file; Medius knows sides, winners and drop reasons, but only logs them. Grafana needs them as metrics.

**Goals.** Per world: step time against the 50 ms interval, late and skipped steps, client-event handling time. Per
server: player round-trip time, human balance, humans and bots, match length, winning side, queue wait, players leaving
before the end, failed admissions, world stream interruptions.

**Non-goals.** Alerts, dashboards (kept with the operator's cluster configuration), per-player data, historical storage.

**Anti-goals.** Metrics must never delay the world step, block an admission, change a byte the game client receives, or
expose an account, character or player name, an address, or a match ID.

## Approaches

| | Trade-off |
|---|---|
| **Prometheus endpoint in both processes (chosen)** | Accurate and cheap; needs a server release |
| Enable `--tick-telemetry` and tail it with a sidecar | No release, but no ping or match data, and a second container per world |

## Decisions

- `MAG_METRICS_LISTEN=IP:port` turns the endpoint on in `mag-gameplay` and in main Medius. Unset is off. It is a variable,
  not a flag, because an image that predates it ignores it, where an unknown flag stops the worker.
- An invalid value or an unavailable port stops startup with an error naming the variable, like the admin API.
- `GET /metrics` only, Prometheus text format 0.0.4, no authentication: counts only. It has its own port, so scraping
  needs neither the admin API's secret nor its NetworkPolicy exception. Never route it outside the cluster.
- No new dependency in either process.
- Round-trip time is timed with the server's own monotonic clock from sending an existing `RT_MSG_SERVER_ECHO` to its
  answer. The echo itself keeps its whole-second timestamp, so the client sees no change.
- A match starts at the first accepted admission of its cohort and ends at the worker's `match_terminal`, counted once
  per match ID. A match nobody finishes is not counted as completed.
- Queue wait runs from entering the registry's global queue to an accepted admission. Cancelled waits are not recorded.
- The chart gains `metrics.enabled` (default `false`) and `metrics.port` (default `9464`). Rendering is unchanged while off.
