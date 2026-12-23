# Retail static supply provider data

Owners can project static supply points from their BCUS98110 01.00 ELF and the original level archive. Supply the selected map’s source-bound spawn catalog and matching collision-world file. Run once for each faction profile you want to bind.

| Mode | Supported maps |
| --- | --- |
| Sabotage | Cosmodrome, Kennicott, Remote Comms |
| Acquisition | Alaska Subpen, Panama, VOZ |
| Domination | Baku, Canal, Unalaska |

```sh
python3 -B tools/project-retail-human-resupply.py --source-set retail-v1.0 \
  --elf "$RETAIL_ELF" \
  --level-archive "$RETAIL_LEVEL_ARCHIVE" \
  --spawn-catalog "$SPAWN_CATALOG" \
  --collision-world "$COLLISION_WORLD" \
  --out "$PRIVATE_DATA/static-supply.json" \
  --receipt "$PRIVATE_DATA/static-supply.receipt.json"
```

Use new output paths outside the source checkout. The receipt is optional and lists the original ELF span digests and the output digest. Add `--check` to verify the same output byte-for-byte without writing files. Keep the projected files with the owner’s runtime resources.

The catalog binds the exact supplied spawn and collision files by SHA-256 and records the original client, level archive and CLV fingerprints. Acquisition spawn catalogs carry the original ELF digest directly. Domination spawn catalogs carry the qualified native spawn witness digest. Sabotage spawn catalogs carry the original rules archive digest, and the worker binds the ELF through the profile's objective catalog. Each provider has a packed `020b` interaction target, its low16 slot and source-instance witnesses. The original load model uses the compiled prefab tree, the LevelLoaded callback order and the first clear slot in each fresh family-42 pool. The projection assumes successful creation with the original factories, empty pools at load and no unrelated family-42 allocations during the initial callbacks.

Each provider’s box carries its authored center, three oriented axes, full axis scales and the original Start tolerance. The half extent along each axis is its full scale times `unit_half_extent`. Apply `start_tolerance_m` along each box axis for an inclusive Start range test. `tick_rate_seconds` and `percent_refresh_rate` preserve independent authored properties. Refill counts and caps belong to the equipped item and refill logic. The catalog describes the original source model and supplies external data for a later gameplay consumer.

## Retail 2.12

`--source-set retail-v2.12` reads only 2.12 inputs and never a v1.0 value:

```sh
python3 -B tools/project-retail-human-resupply.py --source-set retail-v2.12 \
  --elf "$RETAIL_212_ELF" --native-map "$NATIVE_MAP" \
  --map mag_canal_final --level-archive "$CLEAN_LEVEL_OVERLAY" \
  --authored-out "$PRIVATE_DATA/static-supply-authored.json" \
  --native-out "$PRIVATE_DATA/static-supply-native.json" \
  --supply-bindings "$SUPPLY_BINDINGS" --spawn-catalog "$SPAWN_CATALOG" \
  --collision-world "$COLLISION_WORLD" \
  --out "$PRIVATE_DATA/static-supply.json" --receipt "$PRIVATE_DATA/static-supply.receipt.json"
```

- The level archive must be the source set's clean overlay for `--map`; the authored layer
  (`mag_v212_static_supply_authored`) lists the boxes, rates and instance witnesses in authored order.
- Engine facts come from the 2.12 engine. The native map (`tools/extraction/native_matcher.py` with
  `native-targets/retail-v1.0-to-v2.12.json`) locates the Sim level-loaded entry, the client pool
  registration, the participation entry and the box membership query; the engine's own class tables,
  its automatic-ID request sites and pool registrations, and a unique Start range query confirm and
  complete them. The supply family, pool capacity, Start tolerance and unit half extent are read there.
  Any place without a confident 2.12 counterpart stops the run.
- Slots come only from a `mag_v212_supply_bindings` layer (a 2.12 client pool census joined by
  `tools/extraction/join-v212-pool-census.py`). Its engine, map, row and supply family must match, and it
  must bind every authored provider. When the row's own census recorded no positions, another faction row
  of the same map may be given instead, with the row's own layer as `--row-supply-bindings`: it must hold
  exactly the slots the other row bound, and the receipt names both. No static 2.12 allocation replay is made because the allocation
  functions have no confident 2.12 counterpart. The receipt says whether the census slots follow
  authored order.
- Interdiction (`mag_interdiction_{raven,sver,valor}_final`, mode 5) exists only here. Its level archives are
  the original add-on files, and its spawn catalogs come from `project-retail-interdiction-spawns.py`.
- Escalation (`mag_3fsabotage_valor_final`, `mag_3fsabotage_raven_final`, `mag_3f_sabotage_sver_final`, mode 4) is also 2.12 only. Its supply bindings name three
  `factions` instead of a pair, and the catalog's `attacking_faction` is team 0's.
- The spawn catalog must name the same 2.12 level and CLV and no v1.0 identity; the collision world must
  be the `retail-bcus98110-02.12` build of that CLV.
- The catalog keeps the worker's internal supply family and packed form (`entity_family` 42,
  `0x2a80_0000 | slot`). The 2.12 client family and packed IDs are in the receipt; the 1793 boundary
  renumbers the family byte. The worker also needs the census slots dense from zero.
