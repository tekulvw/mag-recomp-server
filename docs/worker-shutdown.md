# Worker shutdown and drain

A served gameplay worker (`mag-gameplay --bind ...`) handles `SIGTERM` and
`SIGINT`. The container runs the binary as PID 1. The kernel ignores a signal
sent to PID 1 when no handler is installed, so before this change a
Kubernetes rollout's `SIGTERM` did nothing. The worker kept running for the
whole termination grace period, 30 seconds by default, until the kubelet's
`SIGKILL`.

## What the worker does

On the first signal the worker:

1. **Stops admitting.** `reserve`, `reserve_party` and `select_match_profile`
   are refused with `worker_draining`. Events, releases, result delivery and
   reward acknowledgements continue.
2. **Tells Medius.** When the worker's hello lists `worker_drain_v1`, Medius
   asks for `drain_notices` on `subscribe_world`. The subscription
   acknowledgement and every later frame then carry `worker_draining: true`.
   Medius logs `Gameplay worker draining: worker=... world=...` once and closes
   that world to placement at once. Other worlds keep admitting. The world opens
   again with the next worker process; see
   [when the world opens again](#when-the-world-opens-again).
3. **Lets the match finish.** It waits up to `--drain-seconds` (default 0) for
   every human to leave. Humans leave when the match ends and its results are
   delivered, or when Medius releases them.
4. **Flushes receipts.** It then waits up to `--receipt-flush-seconds`
   (default 5) for Medius to acknowledge the rewards and loadout selections it
   has already reported. Medius settles them from world frames as usual.
5. **Exits with status 0.** It closes its journal first, so queued records reach
   disk.

The worker prints `{"event":"worker_draining",...}` when the drain starts and
`{"event":"worker_exiting","reason":"drained"|"drain_deadline",...}` with the
humans and unsettled receipts left. A second signal exits at once with status
143.

Players still in the match when the worker exits lose its world stream. In the
configured registry Medius then releases them at once, and their DME
connections close (`Gameplay world stream interrupted: worker=... failure=IOException`).
A legacy single-world Medius waits up to 20 seconds for a resume first. The
retail client then returns to the menu, as on any world-stream gap. A worker
that stops sending frames without closing the stream is released the same way
after 12 seconds. Medius never keeps a session on a world it can no longer hear.

Rewards that the worker reported but Medius had not confirmed when the process
exited are lost, as on a crash. Restart adoption logs them (`Gameplay receipt
lost with worker incarnation`); see
[configured world registry](configured-world-registry.md#worker-restart-adoption).

**Before a rollout, check that no rewards are waiting.** After a database stall
thousands can wait in the worker's memory. Medius stores them one after another
in lists of 32, at most one list per 100 ms tick, so the speed depends on the
database: at 5 ms per reward, the default flush of 5 seconds saves about 800.
After a database error or a missing answer, Medius waits a second before the
next list. A refused reward holds up only the later rewards of the same
character in the same match. While more than 256 wait, the worker prints every
30 seconds

    {"event":"reward_backlog","pending":...,"oldest_seconds":...,"dropped":...}

and `reward_backlog_cleared` once at most 128 wait. After a `reward_backlog`
line, wait for `reward_backlog_cleared` before you stop the worker or Medius
(a new Medius process does not settle the old one's rewards). `oldest_seconds`
falls when the database answers again. If it keeps growing although Medius
commits other rewards, Medius does not take the oldest one, and its log says why
every five minutes (`Gameplay reward not committed`, or `Gameplay reward
rejected` for an unknown player). `Gameplay rewards blocked` means that all 32
rewards the worker lists are refused: that world's other rewards are not stored
until the cause is gone, and are lost if the worker stops first. The worker
shares out the 32 places among the players and matches that wait, so this takes
32 of them, or nothing else waiting.

**Update Medius before the workers**, or together with them. An older Medius
stops a list at the first reward it refuses, such as one whose identity does not
match its admission, and stores nothing after it. A worker that shares out the
places lists such a reward earlier than one that lists its oldest 32, so with an
older Medius it can block that world's rewards sooner.

## When the world opens again

A draining process never stops draining, so the drain ends with that process.
Medius needs no restart:

- **Single worlds** (no worker ID: the main world and each extra world). Medius
  keeps the world and subscribes to whichever worker answers next. While the
  draining process still answers, its acknowledgement carries
  `worker_draining: true` and the world stays closed, also after a reconnect. An
  acknowledgement without the mark comes from another process. Medius then logs
  `Gameplay worker replaced after its drain: worker=... world=...` and admits
  players again. A frame without the mark is no such sign, because a resumed
  stream replays frames from before the drain.
- **Configured registry worlds.** Every worker process has its own incarnation,
  and Medius adopts it with a new host that never saw the drain (see
  [restart adoption](configured-world-registry.md#worker-restart-adoption)). The
  operator's `draining: true` belongs to the registry row, so it stays in force
  for the new worker until the row is changed.

When a single world loses its stream and needs a fresh subscription, Medius
reads the worker's capabilities again. On **protocol 1793 (2.12)** the world
stays closed until the worker answers `hello` and Medius confirms the same
capabilities with a second `hello` on subscription acknowledgement. Each read
has six seconds. A successful numbered resume skips both reads. A draining
worker still keeps admission closed.

Look for `Gameplay worker capability read failed` with the worker, world,
`reason` and `closed_seconds`. A refusal includes the worker's `error` code.
For `missing_required_capabilities`, check that the worker lists both
`committed_loadout_selection_v1` and `active_loadout_refresh_v1`. Medius logs
each change of reason and repeats the warning about every 30 seconds while
the failure continues. When admission reopens after a failed read, Medius logs
`Gameplay worker capability read recovered` once with the total closure time,
even if the capabilities stayed the same. `Gameplay worker capabilities changed`
lists any additions and removals.

A replacement without `worker_drain_v1` is not asked for drain notices. Medius
asks for stream positions and voice groups again when the next worker lists
them. Its match profiles, its party support and whether it keeps finished matches
apart (`independent_match_cohorts_v1`) are read only when the world starts, so a
replacement that differs in one of those needs a Medius restart.

Players already waiting in a world's queue keep their place during the drain and
are placed on the next worker. That includes a player whose admission was under
way when the worker drained, crashed or was replaced, or that the worker refused
with `worker_draining` before its notice arrived. In a configured registry such a
player goes back to the shared queue.

A worker can also vanish without closing its stream, which Medius notices only
after 12 seconds without a frame. If a replacement refuses an admission with
`match_not_configured` before that, Medius closes the single world at once,
releases the old worker's players, reconnects the stream and keeps the queue.

A player who asks to
join a single world during the drain is refused (2.12 shows the queue as
disabled); a configured registry keeps the player waiting for any open world.

## Helm values

```yaml
gameplayShutdown:
  drainSeconds: 900        # let a running match finish (up to 15 minutes)
  receiptFlushSeconds: 10
```

Both default to `null`, which passes no flags (the image defaults are 0 and 5)
and keeps the Kubernetes 30-second grace period. A set value also sets each
gameplay Pod's `terminationGracePeriodSeconds` to
`drainSeconds + receiptFlushSeconds + 15`. With the default `Recreate`
strategy, the replacement Pod starts only after the old one exits, so a long
drain delays that mode's return by up to `drainSeconds`. No `preStop` hook is
needed, because the worker itself acts on `SIGTERM`. The flags are chart-managed
and cannot be set in `extraArgs`.

Suggested values for the live server: `drainSeconds: 0` (the default) for
routine rollouts that may interrupt a match, or the longest expected match for
a rollout that should let matches end, with `receiptFlushSeconds: 10`.

## Operator flow: drain a world, then restart it

To restart a worker without cutting a match short:

1. **Stop placement.** Set the worker's registry row to `draining: true`
   (`gameplayWorkers[].draining` in Helm). Medius reloads drain flags each
   second without restarting. No new match or late join goes to that world;
   the running match continues.
2. **Let the match end.** Wait until the world holds no players. Each departure
   is logged as `Gameplay reservation released: worker=<id> world=<n> ...`
   (and `admission accepted` lines count arrivals). After the match's results,
   its players requeue or leave.
3. **Restart the worker.** For example
   `kubectl rollout restart deployment/<release>-mag-recomp-server-gameplay-<name>`,
   or apply the upgrade. The worker exits as soon as it receives `SIGTERM`,
   because it is already empty. Medius adopts the new incarnation for that world
   only (see [restart adoption](configured-world-registry.md#worker-restart-adoption)).
4. **Reopen.** Set `draining: false` again.

Without step 1, set `gameplayShutdown.drainSeconds` to a match length. The
`SIGTERM` itself then stops placement and lets the match finish, at the cost of
holding up the rollout.

A Helm upgrade that changes a worker's Deployment also restarts Medius, which
disconnects every world (see the chart README). A worker that keeps running
through a Medius restart is reconnected cleanly
([`control_plane_rebind_v1`](retail-runtime.md#a-worker-that-outlives-medius-control_plane_rebind_v1)).
