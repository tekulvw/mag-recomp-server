# Ground-vehicle impacts on characters

A driven ground vehicle hurts the characters it hits. The feature is opt-in:
supply an absolute `--vehicle-collision-rules /absolute/VEHICLE_COLLISION.json`
with `--application-id 20231`. Without it the server still decodes every
report and refuses it with `vehicle_collision_rules_missing`, so the gap stays
visible in the event log.

## Who reports a hit

For a vehicle a player drives, the server does not simulate contact with
characters. That player's retail client detects it and sends VehicleReport
(`0x021f` on 2.12, `0x020d` on 1.0).

| Bytes | Field |
| --- | --- |
| 1 | Kind: 0 stuck, 1 collision, 2 catastrophic collision |
| 4 | Attacker: the vehicle's object ID (`0x0100xxxx` for a ground vehicle) |
| 4 | Defender: the character's object ID (`0x0380xxxx`) |

The server accepts a collision report only from the vehicle's current driver
(seat 0 with the driving grant) while the round allows combat. A report about
any other vehicle is refused with `vehicle_report_requires_vehicle_driver`.
A vehicle with no driver therefore never hurts anyone, as in retail, where a
vehicle without an owning client applies no impact damage. Helicopters have no
character-impact damage in retail; a helicopter report is recorded with outcome
`helicopter_collisions_have_no_effect` and changes nothing. Stuck reports are
not supported yet and are refused with `vehicle_stuck_report_unsupported`.

The victim is a human in the same world who is on foot and alive or downed, or
a registered bot. A character that got out of this same vehicle less than
`recent_exit_grace_ms` ago is not hit by it (outcome `recent_occupant`), so a
squad leaving an APC is not run over when the driver pulls away.

## Vehicles driven by bots

In 2.12, [bot crews](bot-crews.md) can drive captured Escorts in Acquisition
and squad APCs in Domination and Interdiction.

A bot has no client to report for it, so the server finds the contacts of its
vehicle (`gameplay/src/vehicle_contacts.rs`). `people_in_the_way` takes the
vehicle's outline before and after a move and lists everyone on foot whose body
meets the area between, with how far the vehicle goes before it touches them.

- A body is 0.4 m round and 1.9 m high. It must share more than 0.1 m of height
  with the vehicle, so people on a bridge above, under the bridge it drives on,
  or on its roof are not in the way.
- The vehicle goes from the first outline to the second in one steady turn. A
  slow tick passes over nobody, the corners of a turning vehicle count, and a
  standing vehicle has its own outline.
- The dead and everyone in a seat are not listed. Downed people are.
- Nobody in the air is in the way of a vehicle on the ground. A bot under its
  parachute is left out until it lands, because the server already keeps its
  body at the landing spot, and `run_over` does nothing to it. A player under a
  parachute is at the height of the drop point and then of their own client's
  reports.
- The list is made once a world tick, from a grid of everyone on foot, and only
  when a vehicle asks.

`run_over` checks the minimum speed before looking up everyone in the world.
This check and the ordinary damage calculation use the same closing speed
as a player driver's report, including the quarter speed for a runner on
2.12. The following rules apply to bot drivers.

- **A teammate is never hurt**, whatever the friendly-fire setting:
  `run_over_teammate`.
- A person who was just hit is not hit again for one second, by this vehicle or
  another. That includes a life that begins within that second.
- A standing vehicle hurts nobody who walks into it.
- Nothing happens once the bot is dead, has been replaced or has left the
  wheel, or once the match is over. None of these is an error.
- If one victim's damage cannot be calculated, the event log gets
  `bot_run_over_refused` with the reason and the match goes on.

Each hit is logged as `bot_run_over` before anything changes. The bot gets the
kill and is named in the death notice, and a player's death is counted. As with
a player's vehicle kill, nobody gets an assist.

## Damage

An ordinary collision uses the closing speed. The server estimates each
velocity from the two latest accepted positions in the driver's vehicle reports
and the human victim's own reports. It divides by at
least `minimum_motion_interval_ms` and treats a position older than
`motion_freshness_ms` as standing still. For a bot driver the server uses
the speed it drove and the direction of its last move. A bot victim counts
as standing still.

For ordinary 1793 impacts a parked vehicle has zero closing speed, even if
someone runs into it. With a moving vehicle the server subtracts one quarter
of the victim's velocity along the direction of travel from the vehicle speed
and takes the magnitude. It ignores weighted victim speeds below 0.001 m/s.
For example, a vehicle travelling at 10 m/s meets a runner going 4 m/s
towards it at a closing speed of 11 m/s. The 2.12 calculation reads vehicle
speed at 0x69ad34, returns zero for nonpositive speed at 0x69adc0–0x69ae9c
and weights the victim at 0x69aef4–0x69af04 before projection at 0x69ae00.

Protocol 1740 retains its existing calculation. It uses the full velocity
component and takes the moving party's speed when the other is stationary.

```
raw = damage_per_mps * (closing_speed - minimum_velocity_mps)   when closing_speed > minimum_velocity_mps
```

Slower collisions do nothing (outcome `below_minimum_speed`).

The 2.12 server settings (`settings/server.zpr`) give a minimum of 7 m/s
and 35 HP per m/s above it. With no modifiers or armor reduction, an ordinary
hit takes all 100 HP at about 9.86 m/s closing speed. For a player running
at 5 m/s, only 1.25 m/s counts. The vehicle speed needed for a lethal hit
changes as follows, holding the 2.12 settings fixed.

| Runner's direction | 2.12 quarter speed | Previous full speed calculation |
| --- | ---: | ---: |
| Towards the vehicle | 8.6 m/s | 4.9 m/s |
| Away from the vehicle | 11.1 m/s | 14.9 m/s |

For example, a fleeing runner takes 26.25 HP at a vehicle speed of 9 m/s
and 96.25 HP at 11 m/s, whether a bot or an untrained player drives.

In a 1793 world the current human driver’s Cow Catcher skills affect ordinary
impacts on the opposing side only. Before comparing speeds, scale the minimum
by one plus the owned `kCharModVehicleMinDamageCausingVel` sum and the factor
by one plus the owned `kCharModVehicleImpactDamage` sum. Both come from the
matching `--skill-catalog`. A zero minimum still requires positive closing
speed. The 2.12 impact path skips driver scaling for allies and takes a
separate catastrophic branch (0x69b0dc–0x69b158, 0x69b2c8–0x69b384).
Bot drivers have no owned ranks. An invalid entry or one that takes the
minimum below zero is ignored with a startup warning. Other ranks still apply.

A catastrophic collision deals a flat `catastrophic_damage_hp`. When the victim
is on the vehicle's side and the match's friendly-fire multiplier is above
zero, the raw amount is first divided by that multiplier. The friendly-fire
base applied next cancels the division, so a catastrophic hit still kills a
teammate whenever friendly fire is on. With friendly fire off it does nothing.
Without `--character-damage-rules` the multiplier is 1.

The raw amount then goes through the victim's ordinary damage path: the
friendly-fire base and owned `kCharModDamageTaken` and
`kCharModImpactDamageTaken` modifiers, then armor at hit location 0 with no
armor reduction. The damage kind is ExternalKinetic (5) without the
KineticResponse flag. A lethal impact can therefore down a player under the
[incapacitation](incapacitation.md) rules, like a bullet, if the adjusted damage
is below the downing threshold. Damage at or above it kills outright.

The driver is the attacker of record and the vehicle is the source object.
Kill and friendly-kill statistics, the enemy-kill reward, the finishing reward
for a downed enemy and the bot's death count follow the existing rules for
damage the driver caused. The death notice names source type Vehicle (3) with
the vehicle's object ID as its index and goes to both squads.

## Producing the rules

```sh
python3 tools/extraction/extract-retail-vehicle-collision.py --source-set retail-v1.0 \
  --elf /absolute/RETAIL_ELF --game-archive /absolute/game.psarc \
  --output /absolute/VEHICLE_COLLISION.json
```

For 2.12, pass `--source-set retail-v2.12 --native-witnesses WITNESSES.json`.
The game archive must be the 2.12 script overlay. The engine operands come from
the `vehicle_collision` section of `project-retail-native-witnesses.py`, and
each value is read again from the 2.12 engine. The run stops if a value has no
confident 2.12 counterpart.

The tool checks both inputs' SHA-256. It reads `VehicleCollisionDamageMinVelocity`
and `VehicleCollisionDamageFactor` from the archive's server properties and
the other values from fixed supported-build operands, after checking each
operand's instruction encoding. The output records the source digests in
`provenance`. Repeat with `--check` to verify reproduction. Keep the output
outside this repository with the other private data bundle files.

The schema is strict:

```json
{
  "schema_version": 1, "source_build": "retail", "application_id": 20231,
  "minimum_velocity_mps": 4.0, "damage_per_mps": 20.0,
  "catastrophic_damage_hp": 250.0, "recent_exit_grace_ms": 1500,
  "motion_freshness_ms": 2500, "minimum_motion_interval_ms": 40.0,
  "damage_type": 5, "damage_source_type": 3
}
```

These numbers are invented for illustration and are not the retail values.

## Limits

- A player driver's client decides that a contact happened and whether it was
  catastrophic. The server bounds the driver's reported vehicle speed but does
  not check the contact geometry.
- Retail also marks a hit victim as recently struck for 1.5 s, which its
  movement verification appears to use to excuse the push. This server has no
  equivalent; the victim's own client moves it.
- A bot's vehicle makes ordinary collisions only, never catastrophic ones. If a
  contact lasts longer than a second, it can hurt the same person again.
