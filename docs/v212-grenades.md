# Retail 2.12 hand grenades

The 2.12 Supply Depot has four hand-grenade families in each faction. Frag
already uses the character blast path. The optional rules below add smoke,
flash and gas (poison). The ItemList also names EMP equipment, but the 2.12
Depot, default grants and unlock products provide no player grant for it.
Launcher rounds and placed mines use separate paths.

## Project the private runtime file

Use the 2.12 engine, the resolved 2.12 game archive, the matching item
catalog and the 2.12 lobby Armory and Supply Depot projections. Keep the
inputs and both outputs outside this tree.

```sh
python3 -I -B tools/extraction/project-retail-v212-grenades.py \
  --engine "$ELF" --game-archive "$GAME" --item-catalog "$ITEMS" \
  --armory "$LOBBY_ARMORY" --depot "$LOBBY_DEPOT" \
  --output "$OUTPUT/retail-v212-grenades.json" \
  --proof-output "$OUTPUT/grenades-proof.json"
```

Repeat with `--check` to verify both files. The projector cross-checks
Depot offers with faction ItemList entries, the original weapon and
projectile definitions, and ammo token overrides. It checks the 2.12 engine
for pulse cadence, falloff, facing and the PlayerBlinded layout. The server
pins the resulting rules digest. Changing the projection requires reviewing
that digest in `gameplay/src/smoke_v212.rs`.

## Enable a worker

For Sabotage, Acquisition, Domination, Escalation and Interdiction, put
`retail-v212-grenades.json` in the bundle root. Keep the proof offline.
On each existing application 20231 worker using `--match-profiles`, set
`MAG_GAMEPLAY_PROTOCOL_1793=1` and append the following arguments.

```text
--v212-grenade-rules /data/retail-v212-grenades.json
```

Omitting the option leaves this feature off. A missing or changed file,
mismatched item or combat data, missing Armory offers, insufficient profile
collision or supply data, or mixing this option with legacy grenade rules
fails startup. Check the worker arguments with `--validate-catalogs` and
look for `smoke_grenades_validated`, `flash_grenades_validated` and
`gas_grenades_validated` all true. The worker installs these catalogs
only for worlds that negotiate 1793. Protocol 1740 retains its own rules.

## Runtime and live checks

* Equip smoke in Heavy (gear 3) and throw twice. The worker uses the
  current life's equipped item to distinguish frag, smoke, flash and gas
  from a launcher. Check `fire_grenade` for `projectile_created=true`,
  `ammo_index=3` and `ammo_remaining` dropping from two to one to zero.
  The independent `projectile_index` identifies the canister. If the
  client refills before the worker sees a supply pulse, a valid third
  throw still creates a projectile. Check for `ammo_over_budget=true`
  and `ammo_remaining=0`. A refusal for another reason returns the
  requested free projectile slot to the owner and leaves live slots alone.
  A static supply pulse logs `gear3_item`, `gear3_before` and `gear3_after`
  in `human_static_resupply_tick`.
* Repeat from gears 4 and 5. All three gears track stock independently
  and use the same soft limit. Check `after` and `gear5_after` for gears
  4 and 5. Choosing another loadout takes effect at spawn. Reviving or
  exchanging a primary weapon preserves the worker's grenade counts.
* A death before detonation or a disconnect removes the flying canister.
  The worker needs an authenticated owner terminal and position to create
  a cloud. An existing cloud survives death until expiry. Releasing the
  reservation removes its clouds.
* Observe smoke from a second client and join while it is active. Check
  `smoke_terminals` for `created`, `volume_index` and a 30000 ms duration.
  Verify disappearance and index reuse. Bot sight treats the authored 8 m
  smoke radius as opaque beyond 3.5 m, even with overlapping clouds.
  Rifle bots that have reacted to a hit can return fire at the attacker's
  remembered position for up to two seconds. They still check cover and
  whether the shot intersects the target. Smoke does not suppress hearing.
  The close range and return fire rules are server policy.
* Face a nearby flash, then repeat looking away and behind solid cover.
  Check `flash_terminals` for the exposed player's positive `duration_s`.
  The server uses accepted yaw and cover to select human recipients.
  There is no inferred bot stun.
* Put a human and bot near a gas detonation. Check `smoke_terminals`
  for the shared volume and `gas_grenade_pulse` for affected pairs.
  Confirm health loss after warmup and cessation outside the cloud.
  Gas tests distance without a cover ray. Static worlds reuse on-foot
  character samples. Acquisition and Domination use their collision bodies.

Smoke and gas share 32 indices. The 2.12 object registration confirms
the object size but does not establish a larger pool. A queued removal
precedes any new creation on the same reliable recipient queue, even for
a player waiting to deploy. Only 32 live clouds trigger eviction. The
oldest retained cloud is removed before the replacement is published on
the same index. Look for `smoke_volume_replaced` in `smoke_terminals`.
The two pinned lifetimes are equal, so earliest expiry identifies the
oldest cloud. The lowest index breaks ties. Parent projectiles still
use the normal cleanup and reliable queue rules.

Depot gas and 1793 Gas Bombardment share a 500 ms cooldown per target
life. The cooldown uses scheduled pulse times so a late worker tick
does not suppress the next on-time dose. After a longer stall each cloud
offers only its latest due pulse while still active.

Depot gas advances its clock even if a target cannot be evaluated. Check
`gas_grenade_targets_skipped` for a sample of up to four target IDs and
reasons per batch, including missing character poses. A world-wide
snapshot failure or a failed damage transaction
skips the batch and records `gas_grenade_pulse_failed` when possible.
One slow recipient uses the ordinary reliable queue limits independently.
Flash reports uncertain overlaps in `flash_terminals`. Frag damage records
invalid target inputs in `native_grenade_character_misses`. An invalid
queued dose is retired with a `gameplay_denial` on the owner update.
Its miss entry includes `character_id`, `damage_id`, `amount_hp` and `reason`.

Catalog validation and synthetic packet tests cannot confirm client
presentation, timing or behavior in a live match.
