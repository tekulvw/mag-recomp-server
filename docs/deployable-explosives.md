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

* Placement most likely uses FireGrenade 0x0222 (constructor 0x3d6044,
  codec 0x3dbc38 / 0x3da314). There is no separate named placement message
  among the network classes. Use the existing 57-byte pose, velocity, slot,
  power, target, shooter and client/projectile indices. Stationary placement
  uses the reported pose near the tracked owner, never a client-supplied victim.
* NetObjectMine is type 4 (vtable 0x15504a8, construction 0x3c8598,
  registration 0x3c78f8). After active and owner come u16, u8, token,
  vector, quaternion and u32. Infer rate, state, ammo, position, rotation
  and shooter from the field types and projectile layout. Reuse compressed
  position and rotation. State values, pool capacity, object numbering and
  token resolution require observation. Send inactive for retirement.
* DetonateMine 0x0238 (0x3d464c, 0x3d4eb8, 0x3d4d1c, send 0x644c7c)
  carries one byte. Interpret it as gear on the authenticated owner.
  MineInteraction 0x0239 (0x3d4344, 0x3d55c0, 0x3d5118, send 0x52072c)
  carries one u16. Interpret it as mine index, with owner recovery or
  enemy disarm decided by the server. No separate arming packet observed.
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
then clears active. The visual effect and transition timing remain inferred.

## Replacement policy and live checks

Use the same world clock and typed explosion effects in Sabotage, Acquisition,
Domination, Escalation and Interdiction. Admit only the current authenticated
on-foot life and equipped faction item. Bound charges per item per life to
the initial count, with owner pickup returning a charge. Fence ownership by
world, round, allocation, life, team and squad. Retire on loss of ownership
or round end. Interpret lifetime zero as no independent expiry. Use the first
check interval for arming, positive local Z for forward and angles as cone
half widths. Check moving enemies including bots, then apply ordinary blast
visibility, armor and friendly-fire rules. These are replacement decisions.

The server requires a visible supported point within reach, uses a one-second
placement interval and checks proximity every 300 ms. A visible interaction
within 2.5 m is immediate. A qualifying shot can detonate a charge during
arming. Each world has 256 slots. Rotate through at most 32 visibility rays
per proximity sample and process up to four pending explosions per tick.
Reconcile at most eight routine object additions and removals per recipient
per tick. Explosions use the existing damage publication budget.

Enable with `MAG_GAMEPLAY_V212_DEPLOYABLES=1` for the six Depot weapons or
`MAG_GAMEPLAY_V212_DEPLOYABLES=mines+c4` for the additional slot-7 experiment.
Omission or `0` leaves the feature off. Use application 20231 with
`MAG_GAMEPLAY_PROTOCOL_1793=1`, the verified 2.12 items, armory, combat
catalog and match profiles with collision and blast support. Keep type 4
in any snapshot allowlist. Vehicle triggers require an active ground runtime
in Acquisition, Domination or Interdiction.

Look for `deployable` records with action, request and denial, then
`deployable_trigger` for proximity and `deployable_blast` for credited effects.
`deployable_retire` tracks stale owners and rounds. Investigate any
`deployable_failed` reason before relying on damage.
Check both equipment slots, predicted projectile cleanup, facing, late join,
passing behind cover, a moving hostile vehicle, shooting, interaction,
remote byte, kill feed, XP and death/round cleanup on a real 1793 client.
Synthetic tests cannot establish client compatibility.
