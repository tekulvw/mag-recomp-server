# Explicit retail gameplay startup

Select application `20231` explicitly when starting the retail gameplay bridge.
The selected application becomes the initial wire profile and is fixed for the
life of that runtime instance. A later `ConfigureMatch` request for another
application fails. The legacy mode without `--application-id` remains available
for existing prototype integrations; it is not the retail startup contract.

Retail startup requires all nine inputs below as explicit absolute paths. There
are no prototype sibling-file defaults for these inputs when retail is selected.
Catalogs stay outside the public source tree and container image.

| Gameplay argument | External input |
| --- | --- |
| `--item-catalog` | Raw retail item catalog, schema 2/application 20231 |
| `--spawn-catalog` | Selected neutral runtime spawn catalog and explicit match feature policy |
| `--wire-profiles` | Wire profile catalog containing application 20231; a retail-only catalog is accepted |
| `--character-blast-rules` | Qualified shared character blast rules accepted for the selected application |
| `--bootstrap-loadouts` | Retail starter equipment for all three supported factions |
| `--retail-combat-metadata` | Retail combat projection matching the raw item catalog |
| `--retail-armory-catalog` | Retail saved-equipment projection matching the raw item catalog |
| `--skill-catalog` | Raw retail skill table, schema 2/application 20231, for owned character modifiers |
| `--fall-damage-rules` | Retail falling-damage rules; this input is required and falling damage is enabled |

## Validate privately before starting services

Set `CATALOG_DIR` to an absolute directory containing the operator-selected
catalogs. The following filenames illustrate the input roles; choose filenames
that match the private extraction and selected map.

```sh
: "${CATALOG_DIR:?Set an absolute private catalog directory}"

mag-gameplay --application-id 20231 --validate-catalogs \
  --item-catalog "$CATALOG_DIR/retail-items.json" \
  --spawn-catalog "$CATALOG_DIR/selected-retail-spawns.json" \
  --wire-profiles "$CATALOG_DIR/wire-profiles.json" \
  --character-blast-rules "$CATALOG_DIR/character-blast-rules.json" \
  --bootstrap-loadouts "$CATALOG_DIR/retail-all-factions-bootstrap-loadouts.json" \
  --retail-combat-metadata "$CATALOG_DIR/retail-combat.json" \
  --retail-armory-catalog "$CATALOG_DIR/retail-armory.json" \
  --skill-catalog "$CATALOG_DIR/retail-skills.json" \
  --fall-damage-rules "$CATALOG_DIR/retail-falling-damage.json"
```

`--validate-catalogs` loads and validates the selected catalogs, then exits. It
requires `--application-id`, opens no gameplay listener, starts no world
scheduler, and does not create gameplay or telemetry logs. Omit `--log` and
`--tick-telemetry`; supplying either is an error. A successful receipt has
`event: "catalogs_validated"` and identifies its scope as schema and profile
validation, without claiming client acceptance.

## Event log rotation and retention

Gameplay records every accepted action in its `--log` evidence file and refuses
actions it cannot record. Without rotation that file is capped at 64 MiB; once
it is full, gameplay rejects every client event and Medius ends the affected
sessions. `--log-segment-bytes BYTES` (at least 65536) removes that cap: the log,
and `--tick-telemetry` when enabled, continue in numbered segments
(`events.jsonl.000001`, ...), rotating only between whole records. Every segment
is created new; existing files are never overwritten. `--log-retention-s
SECONDS` additionally deletes closed segments once they have been closed that
long; the active segment is never deleted. Sequence numbers continue across
segments, so retention gaps are visible. Retention bounds disk use by age, not
size: a full 256-player world can write about 30 MiB a minute.

`--log-max-total-bytes BYTES` (at least two segments) bounds it by size, with or
without retention. One cap covers the event log and tick telemetry together,
whichever directories they are in. It is a last resort: only when the next record
would take the total past the cap, closed segments of either log are deleted,
oldest first, and stderr reports each one as
`{"event":"log_removed_by_size_cap","file":PATH,"bytes":N}`. The active segments
count but are never deleted. Only a single record larger than a segment, or files
that cannot be deleted, can take the total past the cap. The cap counts file
sizes; keep it at least two segments below the volume's limit, because file
systems may allocate space ahead of a file that is being written.

`--log-earlier-runs PREFIX` (an absolute path; needs the cap) also counts what
earlier runs left on the same volume. With `--log-earlier-runs /logs/run.`, each
directory `/logs/run.*` other than this run's own is an earlier run. The regular
files directly inside count towards the cap from startup and are deleted before
any segment of this run, oldest first, so the end of the previous run is kept as
long as it fits. Retention does not apply to them. Emptied run directories are
removed; symbolic links are not followed, and nothing else is touched. The prefix
must end in the start of a directory name, not in `/`. Whatever cannot be read,
including a missing parent directory of the prefix, is reported on stderr as
`log_earlier_run_skipped` and left alone. Skipped files are not counted, so the
volume can then hold more than the cap. Do not point the prefix at the
directories of another running worker.

A closed segment that cannot be deleted, by retention or by the cap, never stops
gameplay. Stderr reports it once as `log_removal_failed`; it stays counted, the
cap deletes the next oldest file instead, and the deletion is tried again
whenever a log closes a segment.

These flags are rejected with `--validate-catalogs` and `--collision-query`.

A served worker writes the event log from its own thread, so a slow disk never
holds the world lock that ticks and bridge requests share. Up to 32 MiB of
records wait in memory; beyond that, records are dropped rather than stalling
the match, each drop leaves a gap in the record sequence numbers, and stderr
reports `{"event":"event_log_records_dropped","dropped":N,"dropped_total":T}`
once the writer catches up. A storage error still stops gameplay from accepting
actions, one record later than a direct write would.

The bridge tolerates short worker stalls: event requests wait up to 6 seconds
and control requests 2 seconds, and Medius ends the world stream only after 12
seconds without a frame (gameplay sends a heartbeat every second and ends a
subscription after 10 silent seconds). A recipient whose reliable shared or
notification queue exceeds 512 entries is evicted with
`replication_backlog_released`, which records the lengths
of all three queues: shared, notifications and waiting direct messages (see
[bridge-reply-budget.md](bridge-reply-budget.md)).

### Resuming the world stream (`world_stream_resume_v1`)

A served worker numbers each world frame it sends within an epoch drawn once per
process, and keeps the last 512 frames (at most about 16 MiB) in a journal.
Medius asks for these positions when the worker's hello lists
`world_stream_resume_v1`. The acknowledgement of a subscription carries the
position the next frame follows, and Medius checks that every frame is exactly
the next one. When the stream breaks with a transport error, Medius keeps every
reservation (players stay connected and their events still reach the worker,
while admission stays closed), reconfigures a legacy match, and subscribes again
with `resume: {epoch, after}` naming the last frame it routed. The same process
replays the frames after that position and continues live, and Medius logs
`Gameplay world stream resumed`. Medius releases the players with
`world_stream_gap`, as before, when:

- the worker refuses the resume with `world_resume_unavailable`, because it is
  another process (a restart) or no longer holds the frames;
- the interruption lasts 20 seconds;
- a frame is out of sequence, misaddressed or malformed, or the worker reports
  `match_not_configured`.

An interruption begins with the first break and ends when a stream has proved
healthy: with the first frame Medius handles 5 seconds or more after that stream's
acknowledgement. A resume alone does not end it. The worker acknowledges and
replays without running a world step, and closes the stream at the first step
that fails, so a world whose steps keep failing accepts every resume and breaks
again at once. Its players are released at the first break after the 20 seconds,
or 20 seconds after the first break if the stream is down then; a stream that
is up is never closed for this. `Gameplay world stream resumed` therefore
reports `gap_ms` since the first break, and in `breaks` how often the stream
broke since. After the release Medius subscribes afresh and admission opens
again, as after any other gap.

The acknowledgement does not say where the replay ends. If Medius itself falls 5
seconds behind while it handles a replay, for example because storing receipts is
slow, a replayed frame ends the interruption too, and the next break starts a new
20 seconds.

Workers and Medius without the capability keep the previous behaviour, and a
configured worker registry never resumes. The worker produces frames only while
a subscription is registered, so the journal only has to cover frames in flight
when a stream broke.

### A worker that outlives Medius (`control_plane_rebind_v1`)

A served worker keeps running when the Medius process that admitted its players
restarts, but those players' DME connections ended with that process. When the
worker's hello lists `control_plane_rebind_v1`, Medius names its own process on
every `subscribe_world` (`control_plane`, 16 to 64 letters, digits, `-` or `_`,
fresh for each Medius host). A reconnect from the same process changes nothing,
so a resume still works. A different name means the previous process is gone,
and before it answers, the worker:

- releases every reservation that process made, live or showing results,
  through the ordinary idle-expiry path (journal `expired` with
  `cause: "control_plane_rebound"`); a match left without humans resets, as
  after an idle timeout, and the old reservation IDs stay retired;
- drops the rewards and loadout selections only that process could have
  acknowledged. The journal records each one: all loadout selections and the
  first 256 rewards in the `control_plane_rebound` row, further rewards in
  `control_plane_dropped_rewards` rows of up to 256 each. Nothing replays them,
  and the worker reports the rewards as lost in its next `reward_backlog` line;
- moves a finished match's terminal to the new world ID, without the old
  members.

Without this, a worker still holding the old players refused the new world ID
with `subscription_world_mismatch`. A worker that had already finished its match
was acknowledged but then sent, on every frame, a terminal that named the old
world. Medius treated that as a malformed stream and resubscribed once a second
for as long as the worker ran. The worker prints
`{"event":"control_plane_rebound",...}` with the counts. Workers and Medius
without the capability keep the previous behaviour.

Medius also gives configured worlds their IDs in configuration order before it
contacts any worker, so a restarted Medius gives each row the same ID again.
Every stream failure is logged with the worker, the world, the stage
(`subscribe` or `frame`) and the reason, for example
`Gameplay world stream interrupted: worker=sabotage world=2 failure=GameplayWorldSubscriptionRefusedException stage=subscribe refusal=subscription_world_mismatch`.

### Shutting a worker down (`worker_drain_v1`)

See [worker shutdown](worker-shutdown.md).

### Retrying events (`event_replay_v1`)

A served worker keeps its last 512 event replies by request ID and answers a
repeated ID with the original reply without applying the event again. When the
worker's hello lists `event_replay_v1`, Medius sends an unanswered event again
with the same request ID, up to three attempts in all, 250 ms apart, before any
later event in the same queue. Without the capability Medius never repeats an
event, because a repeat could apply an uncertain shot twice.

### Operator kill (`admin_kill_v1`)

A worker that lists `admin_kill_v1` in its hello accepts `admin_kill`, which
Medius sends for [`mag-admin character kill`](admin-cli.md#operator-kill) to
free a stuck player:

```json
{"v":2,"op":"admin_kill","request_id":"…","reservation_id":"…","world_id":2,
 "player_id":5,"operator":"mag-admin:alice","reason":"stuck in a parachute"}
```

`operator` is 1 to 254 printable ASCII characters and the optional `reason` at
most 256. The worker checks that the reservation is a placed character of that
world and player slot, then records an `admin_kill` row (reservation, world,
player, operator, reason, and whether the character was alive or downed) and
applies exactly the event the player's own client would send for Kill Self
(`0x0215` naming its own Character), through the ordinary event path. Death,
death notice, seat exit, a downed player's give-up, match statistics and the
respawn wave are therefore those of a Kill Self, and the journal's next row is
that event. No experience is awarded or taken.

The reply is an event reply: it carries the player's own replies, which Medius
routes like an event's, and an `admin_kill` outcome, `{"result":"killed"}`,
`{"result":"gave_up"}` for a downed character, or
`{"result":"refused","reason":code}` when the Kill Self planner denied it (for
example `mounted_death_not_supported`). A denial still answers `ok` because its
replies may carry publications that must be delivered. Nothing is applied, and
the reply is `ok: false`, for `not_in_match` (no such reservation in this world
and slot, or not yet placed), `match_finished` (the match has ended or the
reservation shows results) and `not_alive` (dead or waiting for a first spawn).
A served worker answers a repeated request ID with its first reply, as for
events. Medius sends the request in the owning world's event queue, so it is
ordered with that world's client events, and never resends it.

Do not combine the validator with `--collision-query`; diagnostic queries are a
separate command. When an explicit application selects an optional collision
world, its map must match the selected spawn catalog in both offline validation
and normal startup.

Validation checks the selected item and skill applications, the wire profile,
starter equipment availability for all factions, and starter equipment validity
against the retail Armory. Bootstrap, combat, Armory and raw skill metadata must
identify the SHA-256 of the exact selected raw item JSON bytes. Changing those
bytes requires matching projections; a shared application ID alone is
insufficient. These links check consistency between supplied files. They do not
independently prove that the files were extracted from the intended originals.

Every populated starter and saved-equipment slot must also resolve through the
raw retail item catalog. Armory membership alone cannot accept an unresolved raw
item definition. Admission and equipment replication enforce this check across
all five inventories, including inventories that are not currently selected.
Unresolved item IDs fail explicitly; they are not renamed or converted.

The neutral spawn schema does not encode an application identity. Operators must
verify its source provenance, selected map, match policy and runtime identity
evidence separately. A successful application/profile check cannot establish
that a neutral spawn file came from retail. Existing retail entry catalogs can
retain unverified pool indices and pre-terrain-snap positions; parsing them does
not upgrade that evidence.

When ready for an authorized service start, use the same explicit inputs, remove
`--validate-catalogs`, and add `--log` pointing to a new runtime log outside the
catalog directory. The executable refuses to overwrite an existing log. Choose
the bind address and any additional optional feature inputs through the private
deployment configuration. This document does not change chart interfaces or
version pins.

## Enabled features and remaining limits

Retail bunker authority is unsupported in this startup mode. The selected match
profile must explicitly disable bunkers. Do not supply `--structure-catalog`,
`--bunker-catalog` or `--bunker-exit-policy`; these inputs are rejected for retail.
The runtime carries no bunker world and reports the feature as disabled because
its authority is unverified. It still publishes spawn-pool setup. This is not a
claim that the original map contains no bunkers.

Objectives require a compatible explicit objective catalog whenever the selected
match policy enables them. The offline validator checks the objective map and
wire profile before returning success. An entry policy that disables objectives
does not establish complete original match behavior.

Falling damage uses the required retail rules. Other combat behavior remains
bounded by the authority declarations and implemented paths in the supplied
combat catalog. Candidate ammo tokens do not become a generally verified live
ammo table, and unresolved authored item definitions remain unsupported. The
runtime and validator make no claim that all retail items, protocol operations or gameplay features are resolved. Private
client acceptance remains separate from public synthetic checks.

## Gameplay skills and Medius skill purchases are different inputs

Gameplay's `--skill-catalog` consumes the **raw retail skill table**, commonly
named `retail-skills.json`. It resolves the modifiers for a character's already
owned skill bits.

Medius uses `MAG_RETAIL_SKILL_CATALOG` for the **retail skill purchase projection**,
commonly named `retail-skill-purchases.json`. That projection includes purchase
tiers, costs and qualified equipment-award bindings. Supplying the raw modifier
table there is insufficient. Prepare it with the separate
[retail skill purchase projector](native-projectors.md#retail-skill-purchases).
Medius selects application 20231 through its `MagApplicationId` configuration and
uses `MAG_RETAIL_ARMORY_CATALOG` for retail saved equipment. Prototype
`MAG_SKILL_CATALOG` and `MAG_LOADOUT_DEFAULTS` inputs do not substitute for those
retail projections.

Use the private bundle workflow in [data-bundles.md](data-bundles.md) to select
and distribute the exact inputs needed by each service. The bundle tool does
not infer these distinctions from filenames.

## Spawn facing

A spawn location may carry an optional `yaw`, its authored facing as the wire's
10-bit packed yaw: `atan2(forward.x, forward.z) / 2π × 1024`, so 0 faces +z and
256 faces +x. A human who respawns on foot at that point faces it. Hospital
seats, helo and ground-vehicle seats keep their own poses, and a parachute
point's `parachute.yaw` still wins. A location without `yaw` keeps the earlier
fixed facing 0, so existing catalogs behave as before. Values above 1023 fail
validation (`invalid_spawn_yaw`). Older gameplay releases refuse a catalog that
has the field.

`tools/extraction/add-spawn-facing.py` adds `yaw` to a projected catalog. It
matches each location by token against the all-map extraction's authored
`rotation_xyz` (degrees), composes it as Rz·Ry·Rx (X applied first) and takes
the forward of +z.
That composition matched the client's own SpawnPoint orientations in a
qualified private capture. The tool changes nothing else in the catalog.

## Objective-driven forward and parachute spawns

The optional `maps[].forward_spawns` array links an objective's completion to a
squad's available points and shared default. Each entry contains
`objective_index`, `squad_index` and `spawn_point_index`. These are explicit
external runtime indices. They require `runtime_indices_verified: true` and a
nonempty `runtime_indices_basis`, describing initial-load pool order. This
identity qualification does not certify live behavior at every point.

Bindings must reference existing squads and initially inactive supported points,
exclude those points from initial availability, and cannot share a target across
incompatible squad sides/factions. Duplicate objective/squad and squad/point
bindings fail validation. The selected objective catalog must contain each
referenced objective and squad. Both startup and `--validate-catalogs` check these
links before opening listeners. An objective's owner side can describe the
opposing structure being completed; it does not imply that the benefiting squad
has that same side. Catalogs without forward bindings retain their existing
initial availability and selection behavior.

Only the bound objective reaching `Completed` (native state 7) activates a rule.
Assigning a later objective, or merely activating the bound objective, does not.
Completion updates every affected squad, including empty squads, and new human
admissions inherit the progressed default. Existing members following the old
shared default follow the new point; personal overrides remain selected. The
runtime publishes an availability-only GameState update, squad assignments and
private character assignments through the existing reliable queues. This does
not move or respawn a living character. Subsequent leader selections remain
constrained to the squad's currently available points.

A spawn location with `kind: "parachute"` requires an external `parachute` object:

```json
{
  "forward": [0.6, 0.0, 0.8],
  "spacing_m": 5.0,
  "yaw": 377
}
```

These example values are synthetic. `position` is the reviewed world-space
**airborne center**; the server supplies no launch height or terrain correction.
`forward` must be finite and approximately unit length (squared-length tolerance
0.001); spacing must be finite, positive and at most 64 meters; yaw is the native
10-bit value 0–1023. All eight possible offsets must fit the existing position
wire range. Other spawn kinds cannot carry a parachute pose, and parachute points
must begin inactive and unavailable.

A committed human parachute respawn carries character state 17, stance 0, zero user
data, the external yaw, normal inventory fields and no mounted vehicle state.
It requires a resolved replication inventory. Ordinary on-foot spawns retain
state 1. For each point and actual pending respawn-wave deadline, committed humans
use ordinal 0, 1, … and `center + forward * spacing_m * ordinal`, bounded by configured
squad capacity. Selection, confirmation retries, deferred replies, recording
failures and replication replay do not consume an ordinal. New wave deadlines
start at 0; delayed older pending waves retain their own counter. Round reset
clears activation, shared defaults and counters using immutable in-memory source
bindings, without rereading files.

This support covers the human candidate/protocol path and offline synthetic
verification. It does not establish aircraft simulation or full original client
entry parity. Objective progression does not teleport living bots into parachute
locations; a bot life spawned at an open drop zone descends under its
parachute ([bot-active-spawns.md](bot-active-spawns.md#parachute-points)). Extracted
world poses, runtime identity evidence and any private client acceptance remain
external inputs and evidence, outside public source distribution.
