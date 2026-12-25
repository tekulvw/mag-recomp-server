# Replication rings

`--replication-rings` is an opt-in worker flag. It is off by default, and
without it every frame is queued exactly as before. With it, each recipient
gets another object's movement at a rate set by how far that object is from
the recipient's own viewpoint, so a client spends its bandwidth and its
per-frame work on what is near it.

| Ring | Distance | Movement rate to the recipient |
|---|---|---|
| R1 | up to 150 m | every update the source produces; a human source at most 120 Hz |
| R2 | 150 m to 250 m | at most 5 Hz (one update per 200 ms on average) |
| R3 | beyond 250 m | at most ~3.3 Hz (one update per 300 ms on average) |

Distance is 3D, between the source's position and the recipient's viewpoint.
The thresholds are fixed for every map for now.

R1 never slows anything below the rate the server produces it. A near human
reaches the recipient at its client's report rate (capped at 120 Hz); a near
bot at its movement step, which is every 250 ms (4 Hz). A bot's planning runs on
the 50 ms world tick, but its position only advances, and is published, on
that step. R2 therefore changes nothing for bots today (4 Hz is under its cap);
R3 lowers far bots to about 3.2 Hz.

## What is paced

Only a *pose*: a single-row server update of one of these object types whose
present fields are all pose fields:

| Object | Pose fields | Sources |
|---|---|---|
| Character | position, pitch, yaw | bot movement steps; human owner-report relays |
| Ground vehicle (type 1) | driver position, rotation, brake, throttle, smoke screen; gunner yaw, pitch | driver and gunner owner-report relays |
| Helicopter (type 2) | elapsed path time | the Domination flight tick |
| Hospital turret (type 13) | gunner yaw, pitch | gunner owner-report relays |

Vehicle shapes apply to the retail 2.12 wire profile only. Anything else goes
out at once, exactly as without the flag. That includes state, damage,
inventory, ammunition, ownership, seats, creation, removal, a helicopter
flight-state change and server teleports of vehicles.

## Nothing is lost or reordered

- A pose that is not due is *held*. A newer pose of the same object merges
  into it, newest value per field. A held yaw therefore survives a later
  position-only pose. The merged pose is re-encoded bit for bit as the server
  encodes that row.
- Before any frame is queued for a recipient, a held pose of an object that
  frame names is queued first. So the recipient still applies each object's
  fields in the order they were produced. A frame whose rows cannot be
  attributed (several rows, or rows of several types) releases every held
  pose of the types in its mask. Rows of one type cannot name another type's
  objects.
- Each world tick (before the drain) releases a pose held for a full ring
  interval with nothing newer to carry it. So an object that stops moving
  still arrives at its final pose, at most one interval late.
- A released pose carries the wire time of the tick or frame that releases
  it. Nothing newer was produced, so it is the object's state then. On that
  time the coalescing drain can join it with the tick's other rows.
- A held bot pose is dropped, not sent, once the recipient no longer holds
  that bot's snapshot. It will be sent a fresh snapshot instead.
- Pacing runs only while the world clock runs, so a held pose is always
  released.
- An unheld pose is queued byte for byte as without the flag. The coalescing
  drain (`--coalesce-character-replication`) still joins Character poses of
  one tick into one update.

Rates are paced on a schedule with half an interval of slack, not "one
interval after the last send". A source slightly faster than its cap keeps
close to the cap instead of halving, and the long-run average never exceeds
it. For example, a 125 Hz client in R1 gets about 115 Hz, and a 4 Hz bot in R3
gets about 3.2 Hz, not 2 Hz.

## Far humans go out with the world tick

Coalescing joins only Character rows that carry the same wire time. Bot rows
carry their world tick's time. A human relay carries its client report's
time, so without rings every human update is a message of its own. With
rings and `--coalesce-character-replication`, a human pose for a recipient in
R2 or R3 is always held, then released by the world tick on the tick's time,
as often as its ring allows. The coalescing drain then joins it with that
tick's other Character rows. Near (R1) humans are never delayed, and without
coalescing nothing is tick-aligned. The cost is at most one 50 ms tick of
extra delay for a human more than 150 m away.

## Viewpoint

A recipient's viewpoint is its own body while it is in the game, ready, and
alive or downed. While it is mounted, the viewpoint is the vehicle it rides,
as of the last world tick:
- a ground seat uses the vehicle's pose;
- a helicopter rider uses its tracked position, which follows the helicopter;
- a hospital gunner uses the hospital's position.

A recipient with no viewpoint has nothing held for it. That covers loading,
the deploy screen, dead, and a mount without a known position. An object
without a known position counts as near.

## Evidence

At most every 10 wall seconds, the worker records `replication_rings` with:
- poses offered per ring;
- poses held and merged;
- holds released ahead of another frame;
- unattributed frames;
- holds released by the tick;
- holds discarded;
- holds pending now;
- per recipient, how many bots and humans stand in each ring.

## Measured effect

Headless simulation on private 2.12 Domination inputs: Unalaska (Raven),
the production play212 worker arguments, and 256 characters (32 observers and
about 188 live bots). Each observer follows a bot
(`MAG_SIM_RING_VIEWPOINTS=follow-bots`) and has 10 client events per second.
The run is 600 simulated seconds; statistics start after 120 s. Byte counts
are plugin payload. Per observer, on average, 40 to 48 other bots stood in R1,
44 to 50 in R2 and 89 to 100 in R3.

| Coalescing | Rings | Messages/s per client | KB/s per client | Tick errors | Evictions |
|---|---|---|---|---|---|
| off | off | 723.6 | 22.29 | 0 | 0 |
| off | on | 681.8 (−5.8%) | 21.02 (−5.7%) | 0 | 0 |
| on (production) | off | 37.8 | 9.09 | 0 | 0 |
| on (production) | on | 37.8 (±0) | 8.79 (−3.3%) | 0 | 0 |

Two runs of the same rings-off configuration gave 36.1 and 37.8 messages/s,
so these runs vary by about ±5%. With coalescing, the message rate with and
without rings is within that noise, and bytes fall about 2–3%. Run alone, the
production configuration ticked in 11.9 ms mean and 57.4 ms p99 with rings,
against 14.6 ms and 70.5 ms without. Its drain phase took 0.77 ms against
0.91 ms. Rings add no measurable cost.

The simulated reduction is small because bots publish at 4 Hz:
- R2 (5 Hz) never holds them.
- R3 trims them to about 3.2 Hz.
- With coalescing, a tick's bot rows already share one message. Rings remove
  rows (bytes), but a tick still sends one message, so messages per second stay
  set by the drain cadence.

The first version kept a released pose's original wire time, so coalescing
could not join it, and messages rose 16%. A released pose now carries the
time of the tick or frame that releases it. Nothing newer was produced, so
that is the object's state then. That brought messages back to baseline.

The larger effect should be on human, driver and gunner relays, which the
simulation does not produce. Each human report is relayed to every peer as
its own message, and coalescing never joins it. With a human population
spread over the rings like the bots above (about 22% / 24% / 54%), one
recipient among 31 other humans reporting at `f` Hz receives:

- without rings: `31 × f` messages/s;
- with rings: about `31 × (0.22 × min(f, 120) + 0.24 × min(f, 5) + 0.54 × min(f, 3.3))`.

At an assumed 30 Hz report rate that is about 930 messages/s without rings
and 300 with them (−68%). At 10 Hz it is about 310 and 160 (−48%). These are
estimates, not measurements; the client's actual report rate decides them.

### Faster bot steps

`--bot-step-ms MS` (50 to 250, in 50 ms steps) is an opt-in worker flag.
`--bot-step-ms 50` gives 20 Hz bots, the setting proposed for use with
`--replication-rings`.
Moving registry bots then advance and publish their position every `MS`
instead of every 250 ms. Position along a move is interpolated by elapsed
time, so bots do not move faster, only in finer steps. It is off by default
and separate from `--replication-rings`.

Same setup as above, with coalescing on (the production configuration):

| Bot step | Rings | Messages/s per client | KB/s per client |
|---|---|---|---|
| 250 ms (4 Hz, today) | off | 36.1 | 8.98 |
| 250 ms | on | 37.8 | 8.79 |
| 100 ms (10 Hz) | off | 39.4 | 16.01 |
| 100 ms | on | 43.8 | 11.34 (−29%) |
| 50 ms (20 Hz) | off | 44.6 | 26.16 |
| 50 ms | on | 46.4 | 13.50 (−48%) |

Every run had zero tick errors, evictions and backlog. With 20 Hz bot steps
and rings, near bots reach a client at 20 Hz for 50% more bytes than today,
against nearly three times as many without rings. The message rate stays
within about 10% either way. Tick cost, each run alone on an Apple M4 Pro with rings on (9,601 measured
ticks each):

| Bot step | Tick mean / p50 / p99 (ms) | Ticks over 50 ms | Bots phase mean / p99 (ms) |
|---|---|---|---|
| 250 ms | 14.3 / 8.3 / 65.2 | 148 | 5.3 / 31.6 |
| 100 ms | 13.3 / 8.9 / 44.7 | 93 | 5.1 / 22.4 |
| 50 ms | 14.0 / 9.9 / 44.5 | 81 | 6.0 / 24.7 |

A 50 ms step adds about 1.6 ms to the median tick and 0.7 ms to the mean bots
phase. It adds no ticks over 50 ms. Every run has the same slow tail (p99.9
about 475 ms), which comes from bot route planning and from the simulation
waiting for its cover and spawn-route workers. Live servers run those workers
beside the tick. Each setting had one run on fast hardware, so check
`--tick-telemetry` on the test server before using a faster step live.

## Status and checks before live use

- The flag is off by default. The retail client has not yet been shown a
  merged pose or a paced stream. Turn it on only on a test server, with packet
  receipts, before any live use.
- Things to watch there:
  - far characters and vehicles still move smoothly at 3.3 to 5 Hz;
  - no object warps after a death, respawn, removal or vehicle teleport;
  - helicopter flights still follow their route.
- The headless simulation does not simulate human movement, so it measures
  bot traffic only. Human, driver and gunner relays are covered by unit tests.
- Thresholds are fixed. A per-map table (map area, line of sight) is a later
  step.
