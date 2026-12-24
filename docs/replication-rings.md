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

MEASUREMENTS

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
