# Retail ground-vehicle creation

`--ground-vehicles /absolute/VEHICLES.json` enables an explicit external catalog
for retail Acquisition or the qualified Domination profile scope. Loading requires the exact spawn catalog SHA256,
verified native spawn pool identities, matching spawn tokens, active points and
the configured side/faction. Missing or unverified bindings fail before startup.
No vehicle IDs, properties or placements are inferred from authored row ordinals.

The catalog has `format: "mag_ground_vehicles"`, `schema_version: 1`, a `source`
object and a `vehicles` array. `source` requires SHA256 strings named
`spawn_catalog_sha256`, `native_elf_sha256`, `native_binding_sha256` and
`vehicle_properties_sha256`. These identify externally reviewed inputs; syntax
validation is not independent certification of the underlying native evidence.

Each vehicle supplies separate `index` and `spawn_point_index` values,
`spawn_point_token`, `vehicle_type_token`, `faction`, `team`, `modifier`,
`position: {x,y,z}`, normalized `rotation: [x,y,z,w]` and
`health_quarter_points`. The registry allows32 unique ground-vehicle indices
and distinct active spawn bindings. It publishes at most16 creations per packet
within the existing transport budget.

The retail type1 creation path emits30 field-presence bits and the evidenced
initial active/owner/type/faction/state/turret-owner/damage/team/spawn/transform
fields. Position uses the shared49-bit codec, rotation uses44 bits and the
effective shared damage payload uses120 bits. Fresh operational health and no-hit
values are explicit server policy. Optional armed inventories and turret angle
state retain native defaults; they are not fabricated from incomplete equipment
information.

Initial delivery and late join each receive the configured vehicle snapshot.
Creation batches use ordinary replication history, sequence and NAK replay.
Batch progress commits only after successful evidence recording.

The [APC passenger insertion path](apc-insertion.md) adds explicit player-point
bindings, per-vehicle passenger occupancy, mounted respawn, snapshots and qualified
static exits. The maintained `project-retail-apc-insertion.py` joins initial-load
spawn bindings to original faction properties and independently qualified exits.
It supports each opposing attacker on each of the three Acquisition maps. Its
initial-load proof concerns a fresh/reset compiled load before dynamic creation;
it does not observe an existing process's pool occupancy. Vehicle network indices
remain an explicit local allocation policy, separate from native spawn indices.

Explicit driver catalogs connect qualified Acquisition Escorts and opted-in
Domination APCs to the shared manual seating and owner-motion path. A spawn row
alone does not grant driving or turret authority. Native game acceptance,
deployment and a release require their own review.

## Admitted-seat visibility

`project-retail-ground-seat-visibility.py` reads the original vehicle registry and the exact faction/modifier property member for each admitted seat. It expands authored physical seat counts and requires the runtime passenger/operator role to match the authored slot. The projection stores the original archive, registry and per-property member digests alongside an explicit `occupant_visible` boolean. It accepts the qualified Acquisition and Domination creation scopes; arbitrary scope names remain rejected.

```sh
python3 tools/extraction/project-retail-ground-seat-visibility.py --source-set retail-v1.0 \
  --ground-catalog /absolute/GROUND.json \
  --game-archive /absolute/game.psarc \
  --output /absolute/UPGRADED-GROUND.json
```

The output must be outside the source checkout. Repeat with `--check` to verify exact reproduction. For Domination, passenger APC allocations supply the admitted seats; motor-pool source allocations without admitted seats produce no visibility rows. Providing this property does not enable driver or gunner control.

A bound Structural objective with nonzero periodic area radius and damage requires complete visibility for every admitted ground seat before gameplay starts. The area scan can encounter any occupied seat before applying its distance test, so leaving one vehicle unqualified can interrupt processing even if it is far from the objective. Hidden passengers are skipped without damage while the scan cursor still advances. Maps with no enabled periodic Structural effect retain optional visibility compatibility.

Updating a Domination ground catalog changes its bytes. Regenerate the paired ground-lifecycle projection with those exact upgraded ground files and update the gameplay configuration's lifecycle path and SHA256; retain the matching spawn catalogs and active-ability sidecars. An old lifecycle digest cannot bind upgraded ground data. These source checks remain separate from native live-match review.

## Domination APC driver opt-in

The Domination ground projector can explicitly enable manual driver and passenger entry for the eight source-type3 attacker APCs. Vehicle indices are source allocations: select by kind rather than assuming that APCs occupy the lowest indices. Type7 motor-pool sources receive no new seating or control authority, and turret seat1 remains excluded.

```sh
python3 tools/extraction/project-retail-domination-ground.py --source-set retail-v1.0 \
  --spawn-catalog /absolute/POST-HOSPITAL-SPAWNS.json \
  --ground-sources /absolute/GROUND-SOURCES.json \
  --exits /absolute/QUALIFIED-EXITS.json \
  --enable-apc-driver --game-archive /absolute/game.psarc \
  --spawn-output /absolute/DRIVER-SPAWNS.json \
  --ground-output /absolute/DRIVER-GROUND.json
```

The explicit flag requires the original game archive. The projector verifies its digest, original registry, unique faction/modifier wheeled-class variant, exact property member, passenger layout, health and occupancy. It emits driver seat0 and immediately verifies original physical roles and visibility for every admitted driver/passenger slot. Outputs must be outside the public source checkout. Without the flag, the existing projection stays byte-identical and does not take an archive argument. Repeat with `--check` to verify reproduction. The enabled projection preserves the final spawn bytes, while ground/lifecycle/config hashes change.

Both tools take a required `--source-set`; `retail-v2.12` is described in
[native projectors](native-projectors.md#212-ground-vehicle-sources).

The generated limits are conservative replacement policy:8m manual mount distance,750ms position age and25m/s reported driver speed. They are not extracted retail constants. Every original APC variant has an authored occupancy cap8; the Engine conservatively counts all occupants against it. The original can transfer ownership to passengers. This implementation grants motion only to the authenticated operator in seat0 and revokes that grant to server owner0x105 when the driver leaves or loses authority.

An opted-in Domination catalog requires exactly eight source-type3 driver rows, each at physical seat0 with passenger slots2–9 and cap8. Legacy no-driver catalogs retain their previous behavior. Admitted operator visibility is part of the same complete seat inventory required by periodic Structural area effects.

Driving changes dismount qualification for every occupant of that APC. The runtime rechecks the candidate exit against the current rotated vehicle pose, loaded map-matched static scene and current dynamic bodies. When no exit point is clear, the occupant leaves at a clear place nearby or at the squad's on-foot insertion; see [ground vehicle exits](retail-v212-integration.md#ground-vehicle-exits). Only when those are blocked too are the seat and driver grant retained. Reproduce and test all initial poses and moved/rotated exits using the intended collision resources; a stationary source-exit receipt alone does not establish current-pose clearance. Keep each gameplay configuration's collision world and active-ability sidecar digests synchronized when staging data.

## Motor-pool trucks (2.12)

With 2.12 data that gives them crews (see [truck crews](native-projectors.md#212-truck-crews)), the
defenders can use the trucks of their motor pools in Domination and Acquisition: driver in seat 0, roof
gun in seat 1, passengers in seats 2-9, four occupants at most.

- A row crews all its trucks or none, and crewed trucks need the `truck_turrets` rules of their guns. The
  server refuses to load anything else, passenger seats without a driver seat included. Without truck
  crews in the data nothing changes: a mount is refused as `invalid_ground_mount_target`.
- Driving, seat changes, leaving, repair, AutoRepair and destruction with the occupants work as for APCs.
- The gun hurts characters, ground vehicles and helicopters with the damage of the same gun on an Escort.
- In Acquisition, bullets damage trucks once they have crews.
- v1.0 catalogs cannot carry truck crews.

## Position age for a mount

A client that moves sends an update every 50ms. One that stands still sends one
about every 1,050ms and leaves its position out, because it has not changed.
Turning on the spot leaves it out too. A 750ms limit on the last position
therefore refuses every player who stops beside a vehicle.

Worlds that run protocol 1793 (retail 2.12) count the age from the client's last
update. The limit is 2,500ms, or the vehicle's `maximum_mount_position_age_ms`
if that is longer, so one lost idle update is harmless. Existing bundles need no
change. The rule covers the driver, gunner and passenger seats. The server still
answers `ground_mount_position_stale` when:

- no update arrived within the limit;
- the server placed or corrected the player and the client has not reported a
  position since;
- the client reported a position the server did not accept, or more than 15
  updates in a row were lost (750ms of movement). An accepted position ends this.

Repeated, out-of-order and resend-request updates do not count. The distance
check is unchanged.

v1.0 clients go quiet in the same way, so v1.0 worlds refuse the same players.
They keep the old rule unless the worker runs with `--idle-mount-position`, which
is off by default.

## Squad-held APC seats

An APC that is a squad's spawn point holds eight seats for every squad whose
spawn points include it. A member of one of those squads may take any free
seat. Anyone else may take one only while more seats are free than the squads
still hold, after subtracting the seats their members already fill. Every
original APC carries eight people, and each Domination APC is the spawn point
of exactly one squad. In practice, only that squad can board it on foot. The
original client applies this rule before it shows "enter vehicle", and the
original server checks it again. This server refuses any other manual mount
with `ground_seats_reserved_for_other_squads`. A vehicle that is no squad's
spawn point, such as the Acquisition Escort, holds no seats. Changing seats in
place and spawning into the squad's own APC are unaffected.

## Changing seats in place

The client's change-seat action sends an ordinary mount request for another
seat on the vehicle it already occupies. The client picks that seat itself. It
steps through the seats in index order, skips occupied seats and wraps around.
From the driver or gunner seat it can stop on a passenger seat. From a
passenger seat it skips the other passenger seats. On a vehicle with driver
seat0, gunner seat1 and passenger seats2–9, changing seats from the gunner seat
therefore lands in seat2 first, and changing again from there reaches the
driver seat. The server honours the requested seat, with one exception.

### 2.12 APC gunports

A 2.12 APC has gunports at seats 2–4, before passenger seats 5–15.
The 2.12 client steps through driver, roof gun, the three
gunports and then the passenger seats as one step. It offers the driver's seat
only to the squads whose spawn points include the vehicle's (to anyone if none
do), so other players go round from the gun.

With the optional `gunports` table in the APC rules, the server admits the
requested port and counts all 16 places. Each gun gets a separate owner,
aim and inventory version. Before combat, a driver who requests a port
gets the lowest free passenger seat, just as with the table omitted. Changing
guns releases the old owner before granting the next gun in the same update.
A late join gets all four guns before the APC. Bots still crew only the wheel
and roof and yield their places to players.

For protocol 1793, the port, roof and bunker guns advance their inventory
version from 255 to 1. In the 2.12 program, the turret inventory writer
(0x3bbe34 calling 0x3d6eb8) skips zero. The client copies the byte to its
selected items (0x5d47bc) and compares for equality (0x5d4424). This supports
reuse after a full cycle. Each grant still clears readiness and requires the
current occupant's own report. The byte alone cannot identify a replay from
a full cycle ago. On this protocol a full observer queue no longer vetoes
a player's mount or aim report. Only that recipient enters the existing
`replication_backlogged` cleanup path.

On 1793, releasing a player's gun sends the item counts observers last saw,
aim and any accepted heat with the owner change. An empty operational gun
shows the same counts to late joiners and returning clients that missed a
bot seat change. Reports from the former gunner are still refused.
The 2.12 remote controller (0x5da5b4) compares the reported count with
the weapon's local count while occupied. A lower first count on re-entry
can therefore replay old shots. The worker keeps the observer count level
in that case and subtracts only decreases within the new grant. A refill
that reaches the observer count brings the two counts back together.
Hit checks use the actual reported items. This also
applies to roof guns and indexed hospital guns. The worker does not infer
heat from shots or accept client writes to the server-owned Turret byte.

Critical damage and destruction revoke vehicle gun ownership. The 2.12
Ground update uses the cached turret slots (0x5f439c) across changes of
vehicle state (0x60fc44). The worker keeps the visible counts for the roof
and ports through respawn, including for clients joining during the wreck.
With ports enabled, lifecycle updates that revoke ownership carry at most
eight vehicles per packet, keeping each vehicle and its gun releases together.

A wrecked bunker turret loses its items and counts. It keeps the pose for
hulk placement and the grant counter for the next gunner. Engineer repair
and objective rebuild both send the idle inventory definition (version 2)
before the next grant, replacing any empty wreck inventory.

The 2.12 APC property files select a mounted primary from turret definition
1 for all three ports. The server rotates each authored seat offset with
the hull for tracking. This approximates the shooter's position. It treats
the hidden occupants like the roof gunner for hits and blast visibility.
Aim, firing and credited damage follow the mounted primary path. The client
controls traverse, fire rate and cooling. The server checks the grant,
equipment version and hit route, without simulating those timers. View,
weapon effects and protection still need a retail client check.

All three port weapons in 2.12 `weapons.lua` select the same hitscan round
in `hitscanammo.lua`. It has 35 vehicle damage, zero vehicle armour pierce and
zero armour reduction. Material penetration is a separate property. The APC
properties supply no alternative port weapon. The 2.12 skill table includes
turret heat and cooling modifiers. No port ammunition swap, damage boost or
armour penetration modifier was found.

With the vehicle properties, `vehicle_damagemodel.lua` and the 11 unit
multipliers in `vehicle_collision_info.lua`, the worker calculates **zero**
damage against APC armour (65) or Escort armour (50). Acquisition also
rejects the port-to-Escort route because both vehicles belong to the attackers.
A full-penetration hit on an enemy truck passes (35 − 25) × (1 − 0.92)
= **0.8 HP** before wire quantization. Check `ground_bullet_hit.amount_hp`
on an eligible truck in Acquisition or Domination. In Interdiction, expect
unchanged APC health. Test kill credit against an enemy on foot in all three.

To enable the ports, run `tools/extraction/project-retail-v212-gunports.py`
outside public data paths with matching 2.12 `--game-archive`, `--item-catalog`,
`--armory`, existing `--apc-turrets` and `--combat`. Supply new paths for
`--output` and `--combat-output`. Repeat with `--check` to check both outputs.
Use the new combat file for `--retail-combat-metadata`. Replace the APC rules
reference in each selected profile and refresh any content hashes.

| Mode | APC rules reference | `MAG_GAMEPLAY_V212_VEHICLES` | Turrets created out of 72 |
|---|---|---|---|
| Interdiction | `ground_turrets` | `ground,turret` | 16 × 4 = 64 |
| Acquisition | `apc_turrets` | `ground,emplacement,turret` | 4 × 4 + 8 trucks + 4 Escorts + 8 emplacements = 36 |
| Domination | `core.ground_turrets` | `ground,emplacement,turret` | 8 × 4 + 8 trucks + 16 emplacements = 56 |

Use application 20231 with `MAG_GAMEPLAY_PROTOCOL_1793=1`,
`MAG_GAMEPLAY_V212_TURRET_INVENTORY_SLOTS=3` and
`MAG_GAMEPLAY_V212_TURRET_CREATE_FIRST=1`. Append `,helo` for Domination
profiles with helicopters. Leave Ground filtering and fills for fields 6–9
unset. Check `gunport_profiles` in `--validate-catalogs` output against the
number of profiles enabled. A partial faction table, mismatched weapon or
incompatible wire settings fail validation.

Without the table, refusing every port would leave the client asking for
the same seat again. Domination, Acquisition and Interdiction keep the
following fallback.

- From the driver's seat, the gun or on foot, the player gets the lowest free
  passenger seat. The client's next request is then the driver's seat or the gun.
- With no passenger seat free, or from a passenger seat (the client asks there
  only when no driver's seat or gun is open to the player), the request is
  refused with `ground_gunport_not_served` and the player keeps the seat.

The server itself grants the driver's seat to other squads too while enough
places are free. Only in Interdiction and Domination with bot crews for APCs
([bot-crews.md](bot-crews.md#bots-drive-their-squads-apc)) does it keep to what
the client offers and refuse them with `ground_wheel_of_another_squad`.

Every other check applies to the seat given. The event's `decoded` record has
the seat asked for in `seat_id` and any substitute in `seat_given`. v1.0 APCs and
Escorts are unaffected: their seats2–4 are passenger seats.

### Effects of a change

An in-place change is handled like a fresh mount of the new seat, without the
on-foot distance and freshness checks. The old seat is released in the same
update. Taking seat0 grants owner field1 to the new driver and starts a fresh
motion budget, exactly as a fresh driver mount does. Leaving seat0 revokes
field1 to server owner `0x105`, so nobody can drive a vehicle that has no driver.
Taking seat1 grants turret owner field6. Leaving seat1 sets field6 to `0xFFFF`
and clears the turret grant. A request for a seat that another occupant holds
is refused, and no seat or grant changes. Other clients learn who sits where
only from that character's state14 vehicle and seat user data; the vehicle has
no separate occupancy field. Late joiners receive the current field1 and
field6 owners in the creation row.
`in_place_seat_changes_grant_driving_exactly_like_a_fresh_driver_mount` and
`in_place_seat_change_into_a_held_driver_seat_is_refused` cover the Domination
APC and the Acquisition Escort.
