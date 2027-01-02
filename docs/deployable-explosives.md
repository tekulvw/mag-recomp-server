# Placed explosives on protocol 1793

## Inventory and evidence

The 2.12 Supply Depot offers one personnel mine and one anti-vehicle mine per
faction. The personnel mine is the claymore. No separate omnidirectional
personnel weapon appeared. Equipment slots 4 and 5 are the server's two
throwable slots. The request ammo byte is the inventory slot, distinct from
the projectile table ordinal below. This interpretation for mines needs a
client check.

| Faction | Item ID | Kind | Slot | Projectile ordinal | Initial count |
|---|---:|---|---|---:|---:|
| Valor | 1100 | Claymore | 4 or 5 | 22 | 2 |
| Raven | 2124 | Claymore | 4 or 5 | 23 | 2 |
| SVER | 3150 | Claymore | 4 or 5 | 24 | 2 |
| Valor | 1101 | Vehicle | 4 or 5 | 25 | 3 |
| Raven | 2123 | Vehicle | 4 or 5 | 26 | 3 |
| SVER | 3149 | Vehicle | 4 or 5 | 27 | 3 |
| All | 13 | Simple C4 | 7 | none | none |
| All | none | Remote weapon variants | unbound | 28 | 3 |
| All | 17 | EMP | equipment, absent from Depot | 34 | 3 |

| Kind | Character / vehicle / objective / mine damage | Half / outer radius (m) | Trigger | Damage threshold |
|---|---|---|---|---:|
| Claymore | 200 / 60 / 60 / 30 | 8 / 15 | Character, 6 m, height 2 m, speed 0.1, arc 30°, blast arc 45°, close threshold 1 m | 14 |
| Vehicle | 175 / 1500 / 1500 / 20 | 5 / 7 | Vehicle, 3 m, speed 1, no cone | 20 |
| Remote | 300 / 2500 / 2500 / 50 | 3 / 10 | Player command | 20 |
| EMP | 0 / 0 / 0 / 0 | 8 / 10 | Vehicle, 3 m, speed 1, shock | 20 |

The ammo rows give zero maximum lifetime, 0.2 m shooting radius and 1.7
material penetration. They give a 0.3 s enemy check interval (remote disables
the check), no confirmed arming delay. Simple C4 lacks these parameters.
The three remote weapons have grenade and detonate fire modes but no assigned
item in the list. Using 13 to select ammo 28 is experimental. Objective
planting remains independent. EMP shock is outside the explosive path and
the body projector excludes it.

The following SHA-256 digests identify the local sources.

* The resolved 2.12 game overlay
  `be9db71b4aef758f9838c7bc3d025e3d8ee72bfe4ce2e40ab8d49a4affd3ba40`
  supplies item_list.zpr, weapons.lua, simple_items.lua and projectileammo.lua.
  The items projection
  `2ab9706c8a74ade3af109cec40f40fc27ee08d366f92478952ba6e99de8529d5`
  carries a stale build label. Its archive digest matches the 2.12 source set.
  Counts use initial magazine count with capacity one. Ordinals come from
  the numbered projectile rows. The threshold is cumulative mine damage.
* Armory `f83c8322050cf743b4a82e14b67c9bb18cfafed2a9ff18e22f7ff65f6614f7cf`
  binds authored references to wire IDs and factions and puts C4 in default
  slot 7. Depot `ac181723cc2facd46714b2945c7f240c4aa617cfaa14b319598e98cbf3a481cf`
  (1793) confirms the six purchasable IDs. Neither lists a remote weapon ID.
* 2.12 mage_g.elf
  `705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3`
  is the sole program witness below. Addresses are virtual addresses.

## Wire interpretation

* FireGrenade 0x0222 carries placement as well as throws and launches
  (constructor 0x3d6044, codec 0x3dbc38 / 0x3da314). The 57-byte message
  includes pose, velocity, gear, power, target, shooter and two indices.
  Stationary placement uses the reported pose near the tracked owner.
* NetObjectMine is type 4 (vtable 0x15504a8, construction 0x3c8598,
  registration 0x3c78f8). After active and owner come u16, u8, token,
  vector, quaternion and u32. Infer rate, state, ammo, position, rotation
  and shooter from the field types and projectile layout. Reuse compressed
  position and rotation. State values, pool capacity, object numbering and
  token resolution require observation. Send inactive for retirement.
* DetonateMine 0x0238 (0x3d464c, 0x3d4eb8, 0x3d4d1c, send 0x644c7c)
  carries one byte. Interpret it as gear on the authenticated owner.
  MineInteraction 0x0239 (0x3d4344, 0x3d55c0, 0x3d5118, send 0x52072c)
  carries one u16. Interpret it as mine index, with detector disarm decided
  by the server. No separate arming packet observed.
* Infer shooting via Hit 0x0221 with a type-4 defender, equipped firearm,
  witnessed impact and hitscan ammo's mine damage. Neither interaction
  timing nor the exact client target encoding is confirmed.

The SimMine update at 0x67b208 (vtable 0x156a8c0) runs the proximity
strategy in state 0. States 1 and 4 select another strategy. States 2 and
5 have a cleanup window. The trigger strategy at 0x680804 uses an interval.
Field 3 has byte accessors at 0x3bc3a4 and 0x3bb988. The synchronization
path at 0x6741bc transfers state and reaches the final u32 at 0x6741ec.
The client path at 0x5bd434 reads state and transitions on 2. On that
evidence the server keeps state 0 through arming, publishes 2 on explosion,
then clears active. The state-2 transition at 0x679c88 loads 2.0 seconds
from 0x16077f4 into the timer counted down at 0x67b398. The visual effect
still needs a client check.

## Stationary placement and prediction

The 2.12 ELF registers propulsion at ammo offset 268 (0x4060c4) and
trigger type at 420 (0x4057fc). Enum registration at 0x413010–0x41318c
and 0x413410–0x4134b0 binds the names at 0x15fcb10 and 0x15fcb40.
Thrown propulsion is zero, rocket variants are nonzero, and triggers
none, character and vehicle are 0, 1 and 2 respectively. The client builder at
0x642bb8 and the simulation allocator at 0x67be00 use the same test.

* Zero propulsion with a nonzero trigger selects stationary placement.
  At 0x642d88–0x642da8 the builder sets the client index to 261 (0x105)
  and jumps to message construction. It skips the local projectile
  check at 0x642e04 and creation at 0x643060. The simulation takes the
  type-4 allocation path at 0x67c0e8–0x67c148. There is no predicted
  flight from this branch to publish in an earlier owner update.
  Independently, the worker's `ProjectileFlights::accept_owner` and
  `ProjectileReplicas::accept_owner` require existing entries. An early
  owner report alone cannot create either holder.
* A frag without a trigger or a powered launcher uses the local client
  index from 0x642dd4 and the prediction path before sending. The
  simulation uses a projectile family at 0x67c558.
* Both paths copy two bits from the kit at 0x642d40 into the projectile
  index, even for stationary placement. See 0x6430cc and 0x6430d8 for
  the two index stores. Both get the shooter object from the same kit
  method (0x643114, CharacterKit slot 23 at 0x51b790). The target defaults
  to 0xffffffff (0x6430f0) with a conditional target lookup at 0x6432ac.
  The send follows at 0x64313c. These are static observations. No packet
  ordering or individual refused request was reconstructed from a capture.

For an equipped personnel or vehicle mine in gear 4 or 5, accept 261
only with the untargeted form, an in-range index and the authenticated
player's character object (0x03800000 plus player index). Attribute the
placement to that reservation. A coincident projectile belongs to a
different action and stays untouched. The existing player-index form
still requires a free prediction slot. The remote experiment receives
no exception.

Only a committed placement spends server stock. The worker has no
verified way to refund a single local reserve charge. The 2.12 inventory
item correction descriptor (0x1550848, method 0xd0e7a8) copies equipped
item fields. That does not establish a local reserve update. The
[2.12 scavenge notes](retail-v212-integration.md) also warn that sending
the held weapon back can empty reserve ammunition. Static
resupply restores server stock and projectile removal only retires an
object. Check the HUD separately after refusal, resupply and respawn.

## Ownership, interaction and supply evidence

These addresses refer to the 2.12 ELF identified above.

* The character destructors at 0x68a728 and 0x68b3d0 clear tracked objects
  through 0x6e1c14. The only other direct caller found was 0x752fdc. It
  compares the inventory selection before and after a successful change
  (0x714758 and 0x7148e0) and clears on inequality. There is no squad or
  health comparison here. Keep the original spawn selection through a
  scavenged weapon exchange, incapacitation, revival and death. Fence by
  world, allocation, team and round as server policy.
* At 0x678870 registration looks up the equipment limit via 0x6e1e70.
  The queue operation at 0x3fdb74 (through 0xb88964) drops from the old
  end via 0x3f9d44 before adding at the new end when full. Distinguish
  this cap from available ammunition. Use the initial count per item as
  the active limit and replace the oldest untriggered charge on a valid
  placement after refill or fresh spawn.
* The separate allocation path checks for a count above 255 at
  0x67c12c–0x67c134. When full it calls 0x3f9d44 through 0xb889a4
  at 0x67c6fc, then rejoins type-4 allocation at 0x67c138. The queue
  and handle suggest a world limit of 256 with oldest-first eviction.
  Protecting already triggered and exploding mines is server policy.
* The type-4 branch at 0x68f230 gets damage channel 9 and calls
  0x6742b4 at 0x68f308. It accumulates damage, latches the threshold
  once and passes shooter and mine IDs to a callback at 0x674350.
  MagGameServer slot 22 at 0x73eb68 resolves the shooter. Its path
  through 0x7649b8 passes counter 70 and increment 1 to 0x7615f8.
  This suggests separate destruction credit. The path shows no team
  comparison, but does not establish whether the client submits friendly
  hits or who receives blast kill credit. Our decision is to reject
  shots by the planter's teammates, allow the planter and enemies to
  shoot the mine, and retain the planter as the blast source.
* The 0x0239 dispatch at 0x665034 calls 0x688258. It checks passive type
  3 through 0x6e1a70 before looking up the target. The SimMine removal
  method at 0x67b9c0 receives zero delay. No owner exception or ammo
  refund was found. The 2.12 passive_items.lua row 3, item_list.zpr
  reference FactionItemList0:7 and armory wire ID 7 bind the explosive
  detector. Allow a detector user to remove an enemy or own mine, with
  no refund. Protect other friendly mines as server policy. The client
  interaction offered to an owner still needs verification.
* Resupply 0x021d reaches 0x65ff00 and 0x6d27fc. The supply tick at
  0x6d2118 enters 0x685d3c. A due ammo pulse at 0x685ec0 calls 0x6866c0
  then 0x6e1c98, restoring current counts to capacity except for entries
  marked infinite. The finite path at 0x6a0fe0 initializes both counts
  from magazine capacity and the same count helper, and 0x6a0d14 spends
  one. The six mine weapons are finite in weapons.lua. Refill them on
  an accepted static supply pulse. Simple item 13 is outside that weapon
  evidence, so its experimental stock resets only on respawn.
* NetObjectDmgVolume registration at 0x3c579c (vtable 0x1550568) adds
  a position to the base fields. Parse the engine's compressed position
  for type 5 and the complete mine list for type 4. Neither list can
  bypass field conversion or trailing-bit validation.

## Replacement policy and live checks

Use the same world clock and typed explosion effects in Sabotage, Acquisition,
Domination, Escalation and Interdiction. Admit only the current authenticated
on-foot life and equipped faction item. Bound charges per item per life to
the initial count between refills. Retire on loss of ownership, different
spawn selection or round end. Interpret lifetime zero as no independent
expiry. Use the first check interval for arming, positive local Z for forward and angles as cone
half widths. Check moving enemies including bots, then apply ordinary blast
visibility, armor and friendly-fire rules. These are replacement decisions.

The server requires a visible supported point within reach, uses a one-second
placement interval and checks proximity every 300 ms. Check vehicle crossings
and sight lines at the closest point between samples. For that vehicle
ID and generation alone, translate its collision roots to the trigger
point for overlap, falloff, cover and damage location, even if processing
is deferred. Use current orientation and current cover. Other vehicles
take the ordinary blast at their current positions. A reported release
within 2.5 m may be above standing shoulder height. Require the supported position to be within reach
and within 1.5 m vertically. For the player-index form return the authenticated
free projectile slot on acceptance or denial. A visible interaction within 2.5 m is
immediate. Each qualifying impact contributes damage even within the same
tick. The hit message has no proven shot nonce. A shot can detonate a
charge during arming. At 256 occupied slots, reuse the per-item retirement
if due, otherwise retire the world's oldest untriggered mine. A recipient
that knew the old mine gets inactive before the new placement at its index.
Deny with `mine_pool_full` only if no slot can be retired.

Placement, proximity, shooting and interaction rays check the static map
and the current placed structures used by shots, including closed gates
when the mode provides them. Each ray shares 50,000 work units across
both checks. Failed queries block visibility. Rotate through at most
32 visibility rays per proximity sample and process up to four pending
explosions per tick.
Queue at most eight mine updates per recipient per tick within the bot
snapshot quarter-queue budget, after the shared drain gate opens. A slow
recipient can miss a transient exploded state. Damage commits independently
of mine snapshots. An exploded index remains reserved for two seconds.

Enable with `MAG_GAMEPLAY_V212_DEPLOYABLES=1` for the six Depot weapons or
`MAG_GAMEPLAY_V212_DEPLOYABLES=mines+c4` for the additional slot-7 experiment.
Omission or `0` leaves the feature off. Use application 20231 with
`MAG_GAMEPLAY_PROTOCOL_1793=1`, the verified 2.12 items, armory, combat
catalog and match profiles with collision and blast support. Keep type 4
in any snapshot allowlist. Vehicle triggers require an active ground runtime
in Acquisition, Domination or Interdiction.

Look for `deployable` records with action, request and denial, then
`deployable_trigger` for proximity and `deployable_blast` for credited effects.
Placement records include target, shooter ID, client and projectile indices,
the first slot holder and whether an owner removal was prepared. A successful
placement has a result index and null denial. Refusals log at most once per
second per player index. The limit leaves admission and cleanup unchanged.
`deployable_retire` tracks expired blasts, stale owners and rounds.
A successful replacement records `deployable.result.replaced`. A teammate's
shot reports `mine_friendly_hit` without adding damage.
Look for `mine_items` on a `human_static_resupply_tick` pulse. Investigate any
`deployable_failed` reason before relying on damage.
Check both equipment slots, predicted projectile cleanup, facing, late join,
passing behind cover, a moving hostile vehicle, shooting, interaction,
remote byte, kill feed, XP, persistence through death and round cleanup
on a real 1793 client.
Synthetic tests cannot establish client compatibility.

## Crawling past a claymore

With deployables enabled on 1793, use the existing
`--skill-catalog /data/retail-v212-skills.json` in all five modes.
In the 2.12 overlay above, `character_skills.zpr` row 59 (Improved
Explosive Detector II) supplies `kCharModBypassMinesWhileProne` for
all three factions. Rows 58 and 60 change detection ranges. A rank III
character retains the benefit through the owned rank II row. A catalog
without the effect gives no bypass.

The 2.12 ELF binds this modifier to slot 89 at 0x38c928. The skill
application at 0x755114–0x755170 passes the character's modifier array
to the owned-row loop at 0x6fa868. On the character path of the mine
check, 0x67e794–0x67e7b8 rejects a target in state 18 when that slot is
positive. The authored +0.3 therefore always qualifies. Neither step
checks the kit for detector 7. The separate manual removal check at
0x688284 still requires it. The vehicle path at 0x67e64c bypasses the
character test.

Use the last accepted owner Character field 4. The codec at 0xd0dc5c
packs state into the low six bits and stance into the upper two.
0x6910e0–0x691130 updates these separately. The state getter at
0x6862f8 reads the byte written at 0x68db54. Registrations at
0x4e082c–0x4e0870 distinguish prone (18) from deployed prone (19).
Stance alone cannot select the bypass. Position-only updates retain
the last state. After revival the worker waits for a fresh state.

Keep sampling the crawler's position so standing and moving can trigger
the same mine on the next check. Other enemies can trigger it while
the crawler is nearby, and the blast can still hurt the crawler.
For a two-player check, crawl through an armed mine's front cone above
the 0.1 m/s floor with rank II and no detector. Check for
`decoded.owner_fields.state` 18 and accepted movement without a
`deployable_trigger` for that index. Stand and keep moving inside the
cone. Expect a trigger for the same index and a `deployable_blast`.
Repeat with rank I and detector 7. Crawling should trigger that mine.

## Driver resistance to vehicle mines

On 1793, the worker reads the current driver's owned
`kCharModVehicleMineResistance` from the ordinary `--skill-catalog` input.
No extra resource or switch is needed. Include `ground` in
`MAG_GAMEPLAY_V212_VEHICLES` for drivable targets. The 2.12
`character_skills.zpr` lists −0.1 each for rows 127–129. The skill loop
at 0x6fa8e0–0x6fa9b0 adds each owned row through 0x36f6f0. The leadership
table has no entry for this modifier.

In the 2.12 ELF above, the check at 0xdcf78c–0xdcf79c accepts triggers
2 and 3. Registration at 0x413410–0x413550 identifies these as Vehicle
and CharacterAndVehicle. Remote ammo 28 uses Player (4), so C4 gets no
reduction. Only the AT mines qualify among supported explosives.
The driver lookup at 0x6d6890 stops at role 0 (VehicleOperatorSeat,
0x43e41c–0x43e428), even when empty. After any NonImpact falloff,
0xdcfd20–0xdcfd24 adds damage times modifier 105, before friendly
scaling and armour.

For each vehicle and generation hit, use the live seat just before
applying that blast. An exit or death already processed in the same
tick removes the benefit. A later change cannot alter that hit.
Passengers, bots and missing modifiers give no reduction. Only a
nonzero adjustment adds `vehicle_mine_resistance` to that vehicle's
`deployable_blast.ground` entry. Compare `location`, `radial_scale`
and `amount_hp` at the same point with and without a skilled driver.
