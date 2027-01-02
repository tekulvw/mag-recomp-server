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

* Throw from gear 4 and gear 5. Check `fire_grenade` for `projectile_created`,
  `ammo_index` and `ammo_remaining`. Each special starts at two. Check
  `human_static_resupply_tick` for the pulse's `after` and `gear5_after`.
  The existing soft count logs `ammo_over_budget` and accepts a valid throw
  when the server may have missed a refill.
* Observe smoke from a second client and join while it is active. Check
  `smoke_terminals` for `created`, `volume_index` and a 30000 ms duration.
  Verify disappearance and index reuse. Bot sight treats the authored 8 m
  smoke radius as an opaque sphere. This is a server policy inferred from
  the effect extent. It does not suppress hearing.
* Face a nearby flash, then repeat looking away and behind solid cover.
  Check `flash_terminals` for the exposed player's positive `duration_s`.
  The server uses accepted yaw and cover to select human recipients.
  There is no inferred bot stun.
* Put a human and bot near a gas detonation. Check `smoke_terminals`
  for the shared volume and `gas_grenade_pulse` for affected pairs.
  Confirm health loss after warmup and cessation outside the cloud.
  Gas tests distance without a cover ray. Static worlds reuse on-foot
  character samples. Acquisition and Domination use their collision bodies.

Catalog validation and synthetic packet tests cannot confirm client
presentation, timing or behavior in a live match.
