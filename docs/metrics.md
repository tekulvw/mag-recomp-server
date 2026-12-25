# Metrics

`mag-gameplay` and main Medius can each serve Prometheus metrics: how late a world runs, how far away players are, and how
matches go. The endpoint is off by default.

## Turning it on

Set `MAG_METRICS_LISTEN` to an `IP:port`, for example `0.0.0.0:9464`, on each gameplay worker and on main Medius. With the
Helm chart, set `metrics.enabled: true`, which does this and names the container port `metrics`.

- `GET /metrics` answers in the Prometheus text format. Nothing else is served.
- There is no authentication. The answer holds counts, durations, world IDs and fixed reasons, never an account, character
  or player name, an address or a match ID. Keep the port inside the cluster.
- An invalid value, or a port already in use, stops startup with an error naming the variable. An image that predates
  metrics ignores the variable.
- MAPS does not serve metrics and refuses to start with the variable set.
- Totals start at zero whenever the process restarts.

## Gameplay workers

Each worker serves one world, so these carry no world label; tell them apart by Pod.

| Metric | Meaning |
| --- | --- |
| `mag_world_step_seconds` (histogram) | Time one world step took, waiting for the world lock included. A step above `0.05` ran late |
| `mag_world_step_interval_seconds` | The step interval, `0.05` |
| `mag_world_steps_skipped_total` | Steps dropped because an earlier one ran late |
| `mag_world_step_lock_wait_seconds_total` | The part of the step time spent waiting for client events to finish |
| `mag_world_step_failures_total` | Steps that ended in an error |
| `mag_bridge_event_seconds` (histogram) | Time one client event took, waiting for the lock included |
| `mag_gameplay_build_info` | The version, as a label |

A world steps only while Medius is subscribed to it, whether or not a match is running. The share of late steps:

```promql
1 - sum(rate(mag_world_step_seconds_bucket{le="0.05"}[5m])) by (pod) / sum(rate(mag_world_step_seconds_count[5m])) by (pod)
```

## Medius

`world` is the worker ID. Without a world registry it is `gameplay`, and each extra 2.12 world has its mode's name. `mode` is the game type.

| Metric | Meaning |
| --- | --- |
| `mag_players_online` | Accounts holding a live login; absent when unknown |
| `mag_queue_humans{mode}` | Humans waiting for a match, in the global queue or in the queues of separate worlds |
| `mag_dme_ports_in_use`, `mag_dme_ports_capacity` | Game ports held, and available |
| `mag_world_open{world,state}` | 1 while the world admits players; `state` is the [server status](admin-cli.md#admin-api) state |
| `mag_match_humans{world,mode,side}`, `mag_match_bots{world,mode}` | The running match; absent without one. `side` takes the same values as `winner` |
| `mag_player_round_trip_seconds{world}` (histogram) | Round-trip time of each player's game connection, sampled about every 5 seconds |
| `mag_queue_wait_seconds{mode}` (histogram) | Time from joining the queue to being admitted. Cancelled waits are not included |
| `mag_matches_finished_total{world,mode,winner}` | Matches that reached a result; `winner` is `attacker` or `defender`, or `team_0` to `team_2` in Escalation |
| `mag_match_duration_seconds{world,mode}` (histogram) | Length of those matches, from the first human admitted to the result |
| `mag_admissions_total{world,result}` | Humans offered to a world: `accepted`, `deferred` (they keep waiting) or `refused` |
| `mag_admissions_unanswered_total{world}` | Admissions the worker never answered |
| `mag_player_releases_total{world,phase,reason}` | Admitted humans who left. `phase` is `match` before the result and `results` after it |
| `mag_world_stream_interruptions_total{world}` | Times a healthy connection to a worker broke |
| `mag_metrics_failures_total` | Samples lost to a defect in the metrics themselves; should stay 0 |
| `mag_medius_build_info` | The version, as a label |

Notes:

- **Escalation** has three teams and no attacker. Its teams are numbered in the map's order, so the same number is not
  the same faction on every map.
- **Round trips** are timed with the server's clock from sending an echo to receiving its answer over the game's TCP
  connection, so they include the client's own delay in answering. The echo itself is unchanged.
- **A match everyone leaves** never reaches a result Medius sees, so it is not counted as finished. The next human to join
  starts a new match.
- **`phase="match"`** is a player gone before the result, whether they quit, lost their connection
  (`transport_closed`) or were dropped by the server (`world_stream_gap`, `worker_restarted`, `event_queue_full`).
