# Optional human guided launchers

The source-bound `mag_retail_guided_launchers_v1` catalog enables Skill 25's three
faction launchers in Acquisition and Domination. Configure its external path as
`guided_launchers` or `core.guided_launchers`, respectively. The existing stock
`infantry_rockets` catalog is independent and remains byte compatible. Neither
catalog is implicitly enabled. The guided catalog validates original equipment,
required sights, ammunition, finite counts, motion values and source digests;
its native proof pin binds motion, ordered-update and network qualification.
The companion projector documentation describes the external inputs.

For 2.12 use the [Supply Depot projector](native-projectors.md#212-guided-launchers-supply-depot)
and the [per-mode configuration](underbarrel-launcher-runtime.md#retail-212-configuration).
Protocol 1793 maps
`0222` to the launch and `023d` to the lock warning. Sabotage and
Escalation support unlocked shots. Interdiction also tracks the current
APC pose. At zero rounds the server admits a shot and logs
`rounds_over_budget` because the client can refill before a server pulse
or without a supply catalog. Rifle exchanges never replace gear 3.
The allowance stays at zero until a pulse or a new life. Authored refire
and client reload timing still apply.

### Gear 3 and sight slot 21

On 1793 with guided rules enabled the current gear-3 weapon selects the launcher, ammunition and
guidance. The Armory can save a change to gear 3 independently of slot 21.
The native edit setter (2.12 engine 0x4a70bc) writes one slot, the commit
path (0x623e7c) copies all 22, and the lock update (0x655618) checks the
weapon's lock flag. We therefore allow an empty sight or either installed
launcher catalog's sight for the character's faction. A different item
causes `infantry_rocket_sight_unqualified`. The denied launch record names
the item IDs in `decoded.gear` and `decoded.sight`. The same equipment check
applies at static supply and after exchanging a rifle. This leaves the
saved inventory, starter kits, bot kits and catalog checks unchanged.
Without guided rules, stock fire retains its gear-only check.

Horizon checks ownership when saving a kit. The 2.12 Supply Depot rules
need no skill. On 1740 the guided launcher still requires its exact sight
and Skill 25. Stock fire on 1740 still checks the weapon alone.

The launch path reuses authenticated current living on-foot ownership,
internal `0x0210` bytes, four common projectile slots,
refire fencing, duplicate detection, source collision and existing typed blast
receivers. Three guided rounds have their own current-life budget, independent
of stock and underbarrel reserves. Static resupply refills that same budget.
There is no additional reload deadline beyond the existing authored refire
policy. Failed recording or shared-publication capacity leaves admission,
ammunition and warnings uncommitted.

## Retail 2.12 turret lock

The shot captures its own target. The 2.12 sight saves a single vehicle ID
at 0x53b3c0. RocketLockState (`0x023d`, internal `0x0229`) writes it with
a state byte at 0x3d4e20. FireGrenade (`0x0222`, internal `0x0210`) reads
the same ID after lock completion at 0x6432d8 and writes it after the
10-bit power, before the shooter (0x3dbc38, 0x3dbe2c). An unlocked shot
uses `0xffffffff`. A prior state 2 report is unnecessary and later reports
cannot retarget a flight. Addresses here refer to the retail 2.12 engine,
SHA-256 `705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3`.

Both messages use the same families (decimal). The sight checks the first
physics hit (0x5bffd8) with the vehicle predicate at 0x3de534. Passing the
family check alone does not prove that a class appears or acquires in a match.

| 1793 family | Internal target | Server coverage |
| --- | --- | --- |
| 1 GroundVehicle | 1 | Ground vehicles including their mounted guns in Acquisition, Domination and Interdiction |
| 2 Helo | 2 | Domination with the helo profile and a current damageable carrier |
| 14 DefensiveEmplacement | 13 | Acquisition and Domination field hospitals, including the bunker gun |
| 22 GroundDrone | None | No represented pool |
| 37 FixedWingVehicle | None | No represented flight. The class-4 factory at 0x5e8cf4 constructs this type at 0xdb09d0 |
| 21 Turret, 33 and all other families | None | Outside the sight predicate |

The bunker gun has no separate lock family. The 2.12 emplacement and
its gunner share the parent vehicle as the target. The sight checks a
live allocation, an additional unidentified flag (0x5c02a8), destroyed
and critical conditions (0x5dd028, 0x5dd084), and the enemy team,
excluding 255 (0x5c0308–0x5c037c). No seat test was found. Consequently
the replacement admits an unmanned enemy emplacement. Changing gunners
preserves the lock. Wrecking the gun or disabling the spawn invalidates
the old target even across a rebuild. World, round, source, allocation,
visibility and mapped slot must agree. The worker accepts the low 16-bit
index with or without the active bit and refuses other middle bits for
tracking. Sabotage and Escalation have no represented vehicle target.

At 0x67c834–0x67ca5c the native launch path selects Dumb for MAX or a
nonvehicle ID. With 1793 guided rules and a matching gear-3 kit the server
also uses this motion for an unresolvable, friendly, critical or stale
target. This extension preserves an otherwise valid shot and its ammo,
collision and damage checks without fabricating a target or warning.
Look for `launch_target` and `guided_fallback.motion=unguided` with
`guided_fallback.reason` on `infantry_rocket_launch`. MAX is ordinary
unlocked fire and carries no fallback record. Shooter, world and message
checks stay strict. Protocol 1740 keeps its previous refusal of unsupported
targets and its original allocation rules.

### Acquisition damage inputs

Use `MAG_GAMEPLAY_PROTOCOL_1793=1`, protocol 1793 and
`MAG_GAMEPLAY_V212_VEHICLES=ground,emplacement,turret` for Acquisition
and Domination. Keep the default hospital turret wreck policy enabled.
For Domination's helo profiles append `,helo`. Domination already supplies
the qualified hospital bodies and blast areas. To add the same guided
weapon contact and vehicle damage path in Acquisition, put this optional
object beside `guided_launchers` in each referenced Acquisition gameplay
file loaded through `--match-profiles`. Paths are examples.

```json
{
  "guided_emplacements": {
    "hospital_hulks": "resources/hospital-bodies.json",
    "hospital_blast_areas": "resources/hospital-blast-areas-v2.json"
  }
}
```

Use the matching 2.12 hospital assets, structure digest, damage rows,
turret rules and projectile contacts. Startup validates the bindings.
Omitting the object keeps Acquisition's previous Structural damage scope.
Only guided launcher rounds, including unlocked ones, use the additional
operational surfaces. The shared area, armor, team, visibility and
falloff checks determine the dose. A lethal turret hit kills seat 0 through
the existing occupant path and preserves passengers and the forward spawn.
In both modes, a 1793 critical gun retains the firing player’s world and
allocation until the wreck. If that player has left, the gunner’s damage
uses the existing self fallback. A new player at the same index receives
no kill. Structural destruction retains its separate whole-bunker lifecycle.
Inspect `infantry_rocket_terminal.hospital_effects`, then the
`acquisition_turret_damage` and `hospital_occupant_damage` records for a
wreck with a gunner.

## Tracking and motion

With `anchor_policy=retail_constructor_seed`, the current vehicle root receives
world-Y offsets Ground +0.8 m, Helo −2 m and Hospital +1 m (v1.0 rules; 2.12 rules:
Ground −1 m, Helo −2 m, Hospital +1 m, see [native-projectors.md](native-projectors.md)),
before the separate guidance bias. The reflected placement offset is not the guidance member. Later native
writes to these constructor seeds remain a fidelity boundary. Missing current
allocation/pose or a strictly rearward target permanently latches steering loss.
Loss keeps heading and does not switch propulsion, reacquire, or release the
flight's warning. A degenerate biased direction explicitly holds heading and
bias as a bounded replacement choice; launch separation zero is refused.

The motion module implements the verified ordered algebra: initialization draws
an interval and records unbiased initial target distance; decisions use the old
bias, replace the next bias with `max(.5,.1*distance/initial_distance)`, and apply
the perpendicular .07 cap using the normalized .93/.07 blend. Cadence is sampled
from .01–.10s. An already negative clock is skipped; a due clock discards
overshoot and installs the new interval before its one direction decision.
Unlocked Dumb preserves its initial heading through the strict 2 m cruise boundary,
then samples two signed .005 transverse perturbations in the verified order.
Even fixed intervals and magnitude bounds consume their random draws.

Collision sweeps take at most 10 ms each, with a limit of 1,201 per advance.
For unlocked 1793 shots from guided launchers, the firing client's local
projectile checks the steering timer once per update and discards overshoot.
The .01 s interval can expire on every frame. It does not imply 100 turns/s.
The worker approximates 30 updates/s with launch-relative frames of 33, 34
and 33 ms, splitting sweeps at frame boundaries. This estimate comes from
roughly 2 m increments at 60 m/s in 2.12 owner reports. Actual client frame
timing can vary. A lower-half sign draw selects the positive transverse axis
on 1793. The worker still simulates the flight independently, rejects owner
motion reports and sends corrections to the owner, so visible jumps remain
possible. Locked and 1740 flights retain their per-substep clock.

Current-root strict age/range checks precede steering and sweeping.
The active guided/unlocked age limit is 10 s; the separate two-second native age
validator allowance does not extend this active limit. Stock flight timing is
unchanged. Guided reads the source global 150 m range; Dumb reads its ammo range.
The latest committed target pose is sampled for the outer tick. Initial velocity
retains launch power's f32 FMA modifier and extra velocity; a due decision resets
velocity to heading×60 m/s. Capsules and peer snapshots follow current heading.

A deterministic per-flight xorshift32 stream is seeded from recorded owner
allocation, round, player, slot and launch time. Samples use low 30-bit bits converted
to f32. This preserves owned state and draw order, not the original per-thread
PRNG sequence or bit-identical SIMD/Havok scheduling. The existing deterministic
collision provider chooses earliest represented contacts. Current-root age/range
checks win before that substep's sweep. Native initial contact timers are .1s
and zero. On 1793, substeps starting before arming skip teammate bodies
so a player at the muzzle cannot consume the shot. A pre-arm contact with
another obstacle conservatively retires without damage or bounce. Existing
Character/Ground/Helo/Hospital damage qualifiers and record-first terminal cleanup remain authoritative; authored
objective damage alone does not enable an unqualified logical objective route.

## Warnings

Internal `0x0229` carries seven bytes including the opcode, big-endian
target and full state byte 0–2. With 1793 guided rules, state 0 releases
the current owner’s aim even if the target is stale, filtered or MAX.
Any rocket in flight keeps its own warning. Protocol 1740 still requires
a represented target for state 0. The payload supplies no shooter.
The worker checks the enemy team for 1793 guided rules.
It adds no lock-time, LOS or range requirement and never uses
the warning state as a launch gate. This bounded
owner route requires current living on-foot readiness and an existing Character.
Aim contributions and live guided-flight state 2 contributions remain separate;
aggregate priority is 2, then 1, then 0. Repeated reports do not duplicate counts.

The protocol 1793 bridge sends internal Vehicle field 24 as the shared
2.12 field 14 byte. The 2.12 engine's Vehicle registration (0x3cab98)
places this field at offset 892. The RocketLockState handler (0x689ae4)
updates the vehicle counters (0x6d73cc and 0x6d74a4) whose setter
(0x3bc31c) writes this field. The client read at 0x5fa864 accepts states
0 through 2. The adjacent field 15 is Boolean and stays separate.
For a gunner the warning goes through the parent family 14 ObjectUpdate
(`0x0008`). The DefensiveEmplacement update (0x601a28, 0x60172c) reaches
the Vehicle reader. Local seat/vehicle checks at 0x5fa304 and the cue
selection at 0x5fa638 and 0x5fa6a0 support an occupied-vehicle warning.
No separate gunner packet was identified. Exact presentation needs a live
client check. For Interdiction use `MAG_GAMEPLAY_V212_VEHICLES=ground,turret` to show
the APCs and their turrets.

Warning candidates combine changed fields into one ordinary native ObjectUpdate
with canonical family 1/2/13 lists and shared Vehicle field 24 u8. Ground/Helo/
Hospital lists retain 30/27/25 fields. An observer receives only families whose
base creation is known. Per-observer allocation state tracks the last queued
warning, allowing a later observer to receive the current nonzero state without
replaying aim contributions. It is not a confirmed-network-delivery receipt.
Owner events stage combined warning changes before their record. World ticks
batch changes after all projectile terminals, reserving a future warning frame
in terminal publication checks. Ordinary immutable shared FIFO delivery can
span multiple bounded drains; warnings are not a direct fanout batch.

Death/downing, mounting, new spawn, owner removal, round changes and stale target
allocations prune aim ownership. Flight contributions derive from the existing
recorded shared-slot state and survive steering loss until terminal/retirement.
Speculative damage callbacks do not mutate a second warning counter. Refused
records retain the original slot and contribution. No warning grants damage,
health, XP or equipment authority. Native presentation, warning audio/rumble,
exact dirty-field fanout and timing still require human live review. Releases
remain manual.
