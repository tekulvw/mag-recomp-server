# Headless bot simulation

`mag-gameplay --headless-sim-seconds N` runs a match on virtual time without a
client and exits. It is a local diagnostic for bot behaviour (spawn exits, drop
admission, routing), tick cost per subsystem and per-recipient replication
traffic, against whatever catalogs, collision world, navmesh and bot population
you pass; nothing private is bundled.

How it works:

- The bridge setup Horizon would send is issued in process: `hello`, then
  `select_match_profile` when `MAG_SIM_PROFILE` names a `--match-profiles`
  registry profile (the selection configures the match, as it does live), or
  `configure_match` otherwise, for every human seat the loaded spawn catalog
  admits (64 in a 64-character world, the human cap in a larger one).
- With `MAG_GAMEPLAY_PROTOCOL_1793=1` (and the worker's other
  `MAG_GAMEPLAY_V212_*` settings), a selected profile is then configured for
  protocol 1793 the way Horizon configures a 2.12 world after a selection: one
  human for a bot-filled profile (else one per team), zero per team, and at most
  the profile's humans. The observers then get the 1793 wire 2.12 clients get,
  which a three-team Escalation or an Interdiction profile needs; without the
  opt-in they get the legacy wire. Their 1793 join holds are switched off,
  because an observer never sends the EnterGame a hold waits for.
- `MAG_SIM_START_MATCH=1` starts the match and its clock as the observers
  join, standing in for the first human's first spawn, which starts them live
  (observers never spawn). Mode round clocks, Escalation and Interdiction
  (including bot captures) run only once the clock has started. Off by
  default.
- `MAG_SIM_OBSERVERS` observers (default `1`) are reserved as players
  `0..N`. Each is ready for updates and drains its reliable FIFO and
  notification queue the way a connected client does. Its one-time creation
  bootstrap (ground vehicles, helicopters, objectives) is marked delivered,
  because a real client gets it in replies to its own events.
- The first observer is given a body far outside the map only long enough to
  start the first bot population. Every observer then stays in its first-spawn
  wait, so bots never engage them. The fill total counts observers, as it
  counts human reservations: 32 observers in a 64-player profile leave 32 bots.
- Observers alternate between the profile's attacking and defending factions,
  attacking first. `MAG_SIM_FACTION` pins all of them to one faction.
- Observers are kept from idle expiry, but not from backlog expiry: an observer
  whose reliable FIFO fills is evicted as `replication_backlogged`, as it would
  be live, and the summary reports when.
- World frames drain the shared queues once per tick, within the bridge's
  per-reply budget. Live, every client event's reply also drains them.
  `MAG_SIM_EVENT_HZ` (default `0`, at most `60`) adds that: each observer
  contributes that many reply drains per second, spread evenly. The event's
  own processing and direct replies are not simulated.
- The world advances in 50 ms ticks as fast as the CPU allows (roughly 30
  simulated minutes in about 10 s on a laptop) and writes the normal evidence
  log given by `--log`.
- `MAG_SIM_CLOCK=wall` (default `virtual`) advances virtual time the way the
  live scheduler does instead: a tick whose work takes longer than 50 ms
  delays the next tick by that much, rounded up to the 50 ms grid, so the
  world sees the same late ticks it would live. The cover and spawn-route
  workers then run beside the tick, as they do live, instead of being waited
  for. A run then depends on the CPU it runs on.
  Periodic events (snapshots, scripted structural completions) that fall
  inside a skipped interval are skipped with it.
- `MAG_SIM_CLOCK=realtime` is the wall clock that also sleeps out the rest
  of each tick's 50 ms slots, as the live scheduler waits for its next tick.
  The off-tick workers then get the idle time between ticks that they get
  live. With `wall`, ticks run back to back (1500 simulated seconds took
  about 820 s), and since world ticks take the navmesh first the spawn-route
  worker gets almost no time, far less than live. Use `realtime` to measure
  worker throughput; a run takes its full simulated time.
- `MAG_SIM_STALL=900@30` (wall clock only) adds 900 ms to one tick every 30
  simulated seconds, standing in for a slow tick, to measure whether the world
  recovers from one or keeps running late.
- Bot cover spot builds ([bot-cover.md](bot-cover.md)) run on a worker thread
  live; the simulation waits for them instead, so virtual time does not run
  ahead without cover.
- Spawn-route checks ([bot-active-spawns.md](bot-active-spawns.md#route-checks-run-off-the-world-tick))
  are queued to a worker thread as live; before each tick the simulation
  waits for the answers (outside the timed phases), so a check asked for in
  one tick is always answered on the next.
- `MAG_SIM_SNAPSHOTS=1` records `sim_bot_snapshot` every 500 ms: each live
  bot's position, drop state and goal. In Acquisition and Domination,
  `in_structure` is true when the bot's standing body penetrates a placed
  structure, and `leaving_room` when it stands in a structure's enclosed room
  or its walls ([bot-structure-collision.md](bot-structure-collision.md)).
- `MAG_SIM_COMPLETE_STRUCTURALS=24@60,27@90` (Acquisition only) completes
  each listed Structural objective (client object index) at that simulated
  second through the same queued request an authored script makes, standing in
  for attackers destroying it. Its authored hooks then run as they would live,
  for example an anti-aircraft structure opening its platoon's parachute drop
  zones. Each request is logged as `sim_structural_completion_requested`, with
  `error` set when the profile has no such Structural objective.
- `MAG_SIM_DRIVE_ROUTES=all`, or names separated by commas, drives the prepared
  roads of the profile's `vehicle_routes` when the run is over, each once from
  where its vehicle is parked. It moves nothing in the world: people and other
  vehicles are ignored, and so are the structures in the road's own `needs`. Each
  road gets one `sim_route_survey` record: `arrived`, `seconds`, `length_m`,
  `longest_step_m`, `steepest_pitch_deg`, `steepest_roll_deg`,
  `mean_wheel_gap_m` and `largest_wheel_gap_m` (from the wheels to the ground),
  `wheels_without_ground`, and `crossings`: where the body's outline, 0.5 or
  1.5 m above the ground, met the map or a structure (`what`, `at`, `height_m`,
  `from_m`, `to_m`, `from_end_m`; the first few, with `crossings_found` for how
  many there were). A road to a delivery also has `front_in_the_box_from_end_m`,
  how far from the end the front first touched the trigger box, and, about the
  end, `origin_in_the_box`, `container_known` and `container_over_origin`. A
  profile without `vehicle_routes`, or a name it does not have, fails the run. Use
  a run of a second or two: `MAG_SIM_DRIVE_ROUTES=all ... --headless-sim-seconds 2`.
- `MAG_SIM_PLACED_STRUCTURES=PATH` writes the placed structures standing when
  the run ends as `mag_placed_structures_v1`: each one's label and triangles
  in world space. A one-second run gives a profile's opening state, from which
  a navmesh bake can take bridge decks
  ([bot-structure-collision.md](bot-structure-collision.md#bridge-decks)).
  The file holds game geometry: keep it out of the public tree.

Pass the same arguments the server runs with, plus the flag, for example:

```sh
MAG_SIM_PROFILE=... MAG_SIM_OBSERVERS=32 MAG_SIM_EVENT_HZ=10 \
MAG_SIM_WARMUP_S=120 MAG_SIM_TICKS=/tmp/sim.ticks.jsonl \
mag-gameplay --bind 127.0.0.1:0 --log /tmp/sim.jsonl \
  --application-id 20231 --item-catalog ... --match-profiles ... \
  --headless-sim-seconds 900
```

Without `MAG_SIM_PROFILE`, pass the single-map arguments instead
(`--spawn-catalog`, `--collision-world`, `--navmesh-world`, `--bot-population`,
`--bot-fill-total` and so on).

The virtual clock and the random streams are the same for identical inputs, but
two runs with bots can still part: route planning stops on a wall-clock budget
(`planning_slice_us`), and the answer of a one-off background job (cover, squad
routes, structures) lands on whichever tick follows it. Compare policy changes
on the same inputs, and run the baseline twice to see that noise. Invalid `MAG_SIM_*` values fail the run instead of falling back.

## Measurements

When the run ends, one `headless_sim_summary` JSON line goes to stderr. Ticks
before `MAG_SIM_WARMUP_S` (default `0`) are left out of it.

- `tick_ms`: mean, p50, p99, p99.9 and maximum wall time of `tick_world`, plus
  `ticks_over_25ms` and `ticks_over_50ms`.
- `phase_ms`: the same statistics per subsystem. `bots.population`,
  `bots.drops`, `bots.objectives` (which includes route planning),
  `bots.crews` (who mans the bunker guns), `bots.vehicles` (vehicles that bots
  drive, and their crews) and `bots.gunners` (aim and fire of the bots at guns, also those of
  vehicles) are part of `bots`; `bots.objectives.medics` (medic approaches) is part of
  `bots.objectives`. `sim.worker_wait` is the simulation's own wait for the
  cover and spawn-route workers, which run off the tick live: it is part of
  `tick_ms` but of no other phase, so tick work is `tick_ms` minus it. The engine records these only after `enable_tick_timing`, which
  only the sim calls.
- `event_drain_ms` and `event_drains_per_s`: cost and count of the simulated
  event-reply drains. They are not part of `tick_ms`.
- `bots_max` and `bots_alive_mean`.
- `recipients`, one row per observer:
  - `sent_packets_per_s` and `sent_bytes_per_s`: messages released to it, and
    their plugin payload bytes, without RT, DME or TCP framing;
  - `offered_packets_per_s` and `offered_bytes_per_s`: what the world produced
    for it, which is sent plus queue growth;
  - `queue_depth`: messages waiting in its reliable FIFO and notification queue
    after each tick;
  - `evicted_at_ms`, when it was evicted.
- `total_sent_packets_per_s`, `total_sent_bytes_per_s` and `evictions`.
- With `MAG_SIM_CLOCK=wall`: `tick_interval_ms`, the virtual time from one tick
  to the next (50 ms when every tick keeps up); `event_wait_ms`, how long a
  client event arriving at a random time waits for the tick to release the
  engine, sampled every 10 ms of virtual time (a client's hit waits this long
  before it is applied and its reply leaves); and `stalled_share`, the share of
  virtual time spent in ticks that ran past their 50 ms slot, injected stalls
  included.

`MAG_SIM_TICKS=PATH` also writes one JSON line per tick, warmup included:
`t_ms`, `tick_ns`, `phases_ns`, `bots`, `bots_alive`, `event_drains`,
`event_drain_ns`, `sent_packets`, `sent_bytes`, and `observers` as
`[player_id, sent_packets, sent_bytes, queue_depth]` per connected observer,
`advance_ms` (virtual time to the next tick) and `injected_ms` (any
`MAG_SIM_STALL` added to this tick).

Useful evidence receipts: `bot_population_spawn` / `bot_respawn` (life starts,
with the spawn point and arrival chosen as in [bot-active-spawns.md](bot-active-spawns.md)),
`bot_drop_admission` (`queued`, `granted`, `convoy_departing`, `released` with
`reason`), `bot_drop_delay_sample` (per-passage phase timestamps) and
`bot_planning_slice`.

## Single-team regional bot allocation

A direct Acquisition worker with an existing source-qualified
`regional_collision` policy may also set `regional_team` to the native team
index `0` or `1` in its bot population file. Every slot must name that team,
its authored squad and an active insertion, alternate or on-foot spawn available
to that squad. Use the exact authored position. The server settles the body
inside the guarded region and checks that any fixed goal is also inside.

`--bot-fill-total` still counts human reservations and bots together. For
example, a fill total of two with one human reservation and one valid regional
slot permits one bot. The bot limit also respects the selected team's physical
capacity, existing squad capacity and the supplied regional slots. The
allocator waits for unavailable slots and does not substitute the other team.
Human reservations retain their ordinary admission, faction and priority.

Omit `regional_team` to keep balanced population behavior. This option does
not supply static movement coverage, create a navmesh or admit an offline
reference artifact. Regional movement still requires its qualified world and,
for route following, a matching bounded runtime navmesh.

## Related diagnostics

- `cargo run --release --example exit_floor WORLD MESH SPAWNS.jsonl` prints the
  free-flow navmesh distance from each spawn position (one JSON array per line:
  `[object_index, team, source_spawn, x, y, z]`) to every drop launch.
- `cargo run --release --example walk_out WORLD MESH "x,y,z" "x,y,z" ...`
  reports, per start/goal pair, whether the start's navmesh island reaches the
  goal on foot, and where a partial route ends.
- `mag-navmesh search-spawn-exits` accepts `seed` per group (probe around a
  point such as a spawn instead of the original drop), `min_radius_steps`,
  `min_launch_spacing_m`, `max_links_per_group`, `precise_overlap` (reject only
  physically exclusive drops, as runtime admission does) and
  `max_health_loss_quarter_points`. Defaults keep the previous behaviour.
  Rejections that used to be silent are counted in `evidence.json`.
