# Native resource projectors

These offline tools complete several extraction and projection steps described in
[the catalog inventory](../tools/extraction/catalog-manifest.json). Every input and
output path is explicit. They do not execute game code, start a game, inspect a
running process, generate disassembly, or acquire native capture evidence. Keep
original inputs and generated outputs in an operator-owned location outside this
repository. No resulting catalog or proof bundle is included in the release.

The distinction between extraction and projection matters here. The falling
extractor reads supported original files directly. Structure projection also needs
external native rules. Blast, bootstrap, combat and purchase projection require
qualified external evidence; the acquisition and semantic analysis needed to
produce that evidence are not supplied. An owner attestation is trusted input,
not independent process verification. Synthetic tests demonstrate the code's
contracts and do not establish game compatibility.

All commands below are run with Python 3.11 or newer from the repository root.
Their dependencies are the Python standard library and neighboring public parser
modules. Output files are created exclusively: existing files are preserved.
`--check` on a projector compares an existing output byte for byte without writing.
The binding comparator creates a fresh review report and has no `--check` mode.

## Prototype structures

```sh
python3 tools/extraction/extract-structure-catalog.py \
  --assets INPUT_SCRIPTS --items INPUT_ITEMS \
  --native-rules INPUT_NATIVE_RULES --output OUTPUT_STRUCTURES
```

`INPUT_SCRIPTS` is the prototype `scripts` directory. The tool requires its sibling
`settings` directory and the source members listed in its `SOURCES` tuple. It
parses literal Lua/ZPR, projects equipment references, authored durability,
repair metadata and ammunition, and retains source hashes and literal provenance.
It never executes Lua or substitutes a missing durability profile.

`INPUT_NATIVE_RULES` is an externally qualified JSON object with
`health_condition_threshold_percent` (three descending finite percentages),
`dead_below_health`, `minimum_rebuilt_health_percent`, and any native provenance
needed by the operator. The native values are absent from authored resources and
are not bundled. The public runtime loader applies its own validation too.
The output is `prototype-structures.json`.

## Character blast preparation

```sh
python3 tools/extraction/project-character-blast-rules.py \
  --evidence INPUT_WITNESS_DIRECTORY --checker INPUT_ORIGINAL_CHECKER \
  --output OUTPUT_BLAST_RULES
```

This produces `character-blast-rules.json` only from the exact qualified witness
bytes identified by the tool's SHA256 pins. Required relative witness names are
`comparison.json`, `blast-callback.json`, `blast-armor-literal.json`, `toc-cells.json`
and `dev/dev-blast-armor-literal.json`. The external original checker source must
match the hash recorded by the pinned comparison report. That checker and the
witness acquisition tools are not supplied here. The projector verifies callback
range continuity and byte digests, literal cell consistency, original build
identities, TOC associations and agreement with the qualified comparison finding.
The source contains no original instruction-word table.

A bounded helper can create the DEV literal witness from its exact hash-qualified
original file without executing it:

```sh
python3 tools/extraction/project-character-blast-rules.py \
  --retain-dev-literal --dev-elf INPUT_DEV_ELF --output OUTPUT_DEV_LITERAL
```

This helper does not create the remaining witnesses or the comparison finding.
The complete witness bundle remains an external prerequisite.

## Native item bindings and bootstrap equipment

```sh
python3 tools/extraction/compare-native-item-catalog.py \
  --snapshot INPUT_NATIVE_SNAPSHOT --catalog INPUT_RETAIL_ITEMS \
  --owner-attestation INPUT_ATTESTATION --output OUTPUT_BINDING_REPORT

python3 tools/extraction/project-retail-bootstrap.py \
  --snapshot INPUT_NATIVE_SNAPSHOT --catalog INPUT_RETAIL_ITEMS \
  --owner-attestation INPUT_ATTESTATION --rules INPUT_RETAIL_RULES \
  --gear-slots INPUT_QUALIFIED_SLOT_ENUM --class-ref CharacterClassInfoN \
  --faction FACTION_NUMBER --output OUTPUT_BOOTSTRAP
```

The comparator requires the complete supported four-list native snapshot, the
matching authored item catalog, and an owner attestation tied to its exact digest
and original build. It checks every position and emits bindings only on a complete
match. Missing, altered, reordered or unattested inputs fail. Its report describes
only these supplied inputs; it does not establish a universal retail hash rule.

The bootstrap projector invokes that comparator, checks catalog/rule provenance,
and requires the exact hash-qualified gear-slot enumeration. It resolves three
starter inventories for the explicitly selected class and numeric faction. These
inputs are not acquired from a live process by either tool. Single-faction and
multiple-faction outputs follow the same `retail-all-factions-bootstrap-loadouts.json`
runtime schema; use multiple-faction mode when the runtime needs all three.

For multiple factions, repeat `--faction-class NUMBER:CharacterClassInfoN` for all
three mappings instead of `--class-ref` and `--faction`. Also supply
`--faction-enum INPUT_QUALIFIED_FACTION_ENUM` and
`--faction-identities INPUT_IDENTITIES`. The identities JSON maps numeric faction
keys to `[enum_label, display_name, authored_level_name, authored_display_name]`.
The enum has a pinned digest. The projector checks faction numbers against it and
checks authored class and display-level identities against the explicit rules
catalog. No built-in map or display-name table is supplied.

## Retail combat

```sh
python3 tools/extraction/project-retail-combat.py --source-set retail-v1.0 \
  --catalog INPUT_RETAIL_ITEMS --bindings INPUT_BINDING_REPORT \
  --bootstrap INPUT_BOOTSTRAP --bullet-witness INPUT_QUALIFIED_BULLET_PROOF \
  --melee-witness INPUT_QUALIFIED_MELEE_PROOF --selection INPUT_SELECTION \
  --runtime-policy INPUT_SERVER_POLICY --output OUTPUT_COMBAT
```

This produces `retail-combat.json`. Binding, bootstrap and bullet-witness inputs
must match the exact retained evidence digests compiled into the projector. This
retains the existing evidence qualification boundary; editing or regenerating an
upstream artifact does not silently qualify a new artifact. The melee witness is
external trusted native analysis. `INPUT_SELECTION` contains four nonempty,
duplicate-free equipment-name arrays: `bullets`, `melee`, `grenades`, and `healing`,
plus `melee_witness_sha256`. Choose names from the explicitly supplied authored
catalog and independently qualify the selection against the native witnesses.
The tool resolves unique definitions and validates numeric, timing, range,
body and binding constraints. Selection does not constitute new native proof.

`INPUT_SERVER_POLICY` supplies the existing runtime policy fields:
`projectile_motion`, `grenade_token_basis`, `projectile_expiry_grace_ms`,
`healing_tick_policy` and `healing_tick_seconds`. String policy identifiers must
match the runtime's supported modes; the expiry grace must be an integer from
zero through 10000 milliseconds and the supported healing cadence is the integer
one second. No weapon balance, equipment-name selection list or expiry grace
default is embedded in the public tool. Output provenance records the selection
and policy digests. Native physics, collision and live acceptance remain separate
questions.

```sh
python3 tools/extraction/project-retail-combat.py --source-set retail-v2.12 \
  --catalog INPUT_212_ITEMS --armory INPUT_212_ARMORY \
  --native-witnesses INPUT_212_WITNESSES --game-archive INPUT_212_SCRIPT_OVERLAY \
  --runtime-policy INPUT_SERVER_POLICY [--mounted-usage hospital_primary ...] \
  --output OUTPUT_COMBAT
```

The 2.12 path takes none of the v1.0 inputs and refuses a v1.0 file in any role, naming it.
The item catalog and script overlay must be the set's `items` and `game_archive`, and every
catalog resource must match its overlay member. Wire IDs and the class default kits come from
the 2.12 Armory (`extract-retail-v212-bootstrap.py` or `extract-retail-v212-character.py`,
bound to the 2.12 engine). The melee facing thresholds and the ordinary ranged falloff come
from the `melee` and `bullet` sections of `project-retail-native-witnesses.py`; an incomplete
section, or falloff constants that differ from the runtime formula, is refused.

The selection is derived, not supplied: bullets are the kits' Primary and Backup firearms,
melee their Swipe knives, grenades the damaging timed debris grenades in their Gear slots, and
healing every Armory active item with an authored heal percent and duration. Each
`--mounted-usage` (`hospital_primary`, `ground_escort_primary`, `ground_apc_primary`) adds the
first turret primary of each faction variant of the matching 2.12 vehicle registry type
(`DefensiveEmplacement`, `Escort`, `APC`). The 2.12 engine reads no per-weapon melee
`max_angle` (weapons author a global `MeleeAngleRange`, recorded in provenance), so knives
without one carry none; a knife whose authored `max_range` is below its effective range is
projected with `max_range` equal to the effective range, and provenance lists it. Armor
arithmetic and health normalization are not re-derived from the 2.12 engine.

## Retail falling damage

```sh
python3 tools/extraction/extract-retail-falling-damage.py \
  --elf INPUT_RETAIL_ELF --game-archive INPUT_RETAIL_ARCHIVE \
  --config-output OUTPUT_FALLING_RULES
```

This directly produces `retail-falling-damage.json` from the exact supported
retail ELF and decrypted archive identified by SHA256. The ELF reader requires
PPC64 big-endian encoding, bounded program headers, valid file-backed segments
and unique bounded address mappings. The extractor parses the archive's
`server.zpr` using the public literal parser and reads the existing supported-build
scalar offsets. It checks runtime field bounds and finite numeric values.
Unsupported or changed files fail before extraction. No DEV ELF, debugger,
disassembler, copied instruction verifier, debug string or raw native witness
output is needed or generated. The fixed layout is not a general ELF analyzer.

## Retail skill purchases

```sh
python3 tools/extraction/extract-retail-skill-purchases.py \
  --inputs INPUT_QUALIFIED_FILE_MANIFEST --output OUTPUT_SKILL_PURCHASES
```

This produces `retail-skill-purchases.json`. `--inputs` is a JSON object mapping
each logical source key below to an explicit file path. These are schema keys,
not implicit locations in an installed checkout. Each file must match its pinned
SHA256; the acquisition of these proofs is not supplied.

- `gameplay/evidence/retail-skill-unlocks-native-20261026.json`
- `gameplay/data/retail-skills.json`
- `gameplay/data/retail-items.json`
- `gameplay/data/retail-item-bindings.json`
- `gameplay/data/retail-itemlist-native-order.json`
- `gameplay/evidence/dev-itemlist-globalindex-49242c-20261024.json`

The projector validates source identity, catalog bindings, purchase bounds and
native equipment-bit semantics. It preserves authored costs, tiers and modifiers,
projects the first matching native item ID to its available-item bit, and records
missing native tokens as skipped equipment awards. It does not invent a binding.
There is one explicit output; it does not also write a hidden fixture copy.

## Verification and provenance

Run `python3 -B -m unittest discover -s tests -p 'test_native_projectors.py'` and
`python3 -B tools/check_public_tree.py`. Tests build invented resources, scalars,
ELF segments and PSARC members in temporary directories. Some positive tests
repin a fresh in-memory module instance to their synthetic inputs; production
commands have no pin-override option. Source precursor fingerprints are recorded
in [PROVENANCE.md](../tools/extraction/PROVENANCE.md). Retaining tool source and
hash identifiers conveys no rights in externally supplied game material.

## Source sets (retail v1.0 and 2.12)

`tools/extraction/source_sets.py` names every input a build's data is derived from, by role,
with its SHA-256 (and size where fixed): the engine, the script archives, the four 2.12 patch
archives, the DLC level archives, the clean 2.12 level overlays and the derived rules, maps and
item catalogs. Only identities are recorded; locations come from the command line or from a
private `{role: path}` manifest that `source_sets.py --source-set NAME --manifest M` verifies.

A tool that adopts the source sets takes `--source-set retail-v1.0|retail-v2.12`. The option is
required (there is no default), and the tool then accepts only that set's identity for each role
it reads. A crossed input fails and names the build it belongs to; a missing role is an error,
never a fallback to the other build.

The worker-wide tools that take it: `extract-item-catalog.py` (retail mode), `extract-retail-rules.py`,
`extract-retail-maps.py`, `extract-retail-catalogs.py` (2.12 structures take their native rules
from the 2.12 witnesses; see "2.12 structure catalogs"), `extract-retail-incapacitation-rules.py`,
`project-retail-squad-orders.py`, `project-retail-leadership-role-policy.py`,
`project-retail-character-damage-rules.py`, `project-retail-domination-round.py`,
`project-retail-combat.py` and `tools/navmesh/project-retail-movement-profile.py` (2.12 reads the
`hdd_scripts` archive). They read the set's `game_archive` (and, for 2.12, its pinned `items`
catalog); the level archives `extract-retail-maps.py` reads under `--disc` are not yet pinned by
the sets.

## v1.0 to 2.12 native function map

The 2.12 engine was recompiled, so the fixed v1.0 addresses the projectors read do not apply
to it. `tools/extraction/native_matcher.py` finds the 2.12 counterpart of each v1.0 place listed
in `tools/extraction/native-targets/retail-v1.0-to-v2.12.json` (v1.0 addresses only):

- Function starts come from the descriptor table, direct call targets (through TOC-switching
  stubs) and prologues after a terminating instruction; a function without a descriptor takes the
  TOC of the nearest described function before it.
- Candidates come from relocation-, register- and layout-masked anchor windows and from callers
  of confidently matched callees. They are scored by register-masked aligned similarity, callee
  agreement and float-literal agreement; link order only breaks near-ties. Each function gets a
  confidence (`exact`, `high`, `medium`, `low`) from the score and its margin over the next
  candidate.
- A reference (an immediate, or a TOC-relative constant) is mapped through the function
  alignment, else through a value-aware block search (TOC float loads compared by value), and
  must satisfy its semantic role where one is given (which comparison path reaches which scalar,
  or which stack slot an immediate is stored to). Data places reached by several v1.0
  instructions must agree on one 2.12 place.

The map names only addresses, sizes, hashes, scores and the scalar values read there.
`project-retail-native-witnesses.py --source-set retail-v2.12` re-reads every mapped value from
the 2.12 engine and writes the witness document the 2.12 paths of these projectors read:
`project-character-blast-rules.py`, `project-retail-leadership-passives.py`,
`project-retail-frago-rules.py` (engine default radius), `extract-retail-falling-damage.py` and
`project-retail-combat.py` (melee facing and ranged falloff).
A section without a confident 2.12 counterpart is reported as incomplete and the projector refuses
it; nothing is filled from v1.0. `project-retail-collision-filter-rows.py` reads the initial
collision filter pairs from the mapped 2.12 filter setup function and builds the 32 filter rows.

Target files can be split by topic: `--targets` repeats, every file must pin the same two
engines, and target names and sections must not collide. A target file may declare witness
`sections` (`{section: {field: target name}}`) that the map carries and the witness projector
adds to its built-in ones. A field may name a matched function instead of a reference: the
witness then records the function's 2.12 bounds and code hashes (a code witness, re-checked
against the engine). Besides `simm`, `uimm`, `toc_<scalar>` and `tocptr_f32x4`, references and
data places can read `tocptr_cstring` / `tocptr2_cstring` (a C string behind one or two
pointers from the TOC cell) and `tocptr_u32x2|4|8` (a table of words behind the cell). References
can also read `f32_const`: a float constant loaded either straight from a TOC cell or through a
pointer a TOC cell holds (the pointer load must closely precede the float load with nothing else
naming its register), for constants a later compile moved behind a pointer.

Two role kinds place code the 2.12 compiler reordered or moved. `{"struct_field": K,
"store_opcode": OP}` holds at an immediate (`li` or `ori`) whose register is stored to a stack
slot D such that the same function takes the address of a frame structure at D - K: field K of a
structure on the frame, wherever each build's frame puts it (stack offsets differ between the
builds, so `stores_to` cannot follow them). `{"loads_string": S, "indirection": 1|2}` holds at a
TOC word load that reaches the C string S, and `{"follows_string": S, ...}` at an immediate with
such a load among the instructions before it (a property key and the field offset registered with
it); `{"near_string": S, ...}` accepts the load before or after the immediate (2.12 schedules some
registration immediates ahead of their key). With `"search": "image"`, a string identity role that finds no match inside the matched
function is searched over the whole 2.12 text and must match exactly once: property registrations
are long runs of look-alike blocks that code similarity cannot tell apart, but their keys can.

`native-targets/v212-wave3-ground.json` holds the ground-vehicle places: the destruction material
penetration cell the vehicle property factories load (sections `ground_lifecycle` and
`helo_damage`, with the two 2.12 ground property factories as code witnesses that must load the
same cell), the Helo inherited maximum health, the named-seat lookup the APC and Escort seat
poses rely on (`apc_seat_pose`) and the APC turret field-registration, allocation and inventory
code (`apc_wire_code`, informational: several of those functions have no confident 2.12
counterpart, and the worker encodes its own wire layout and converts it at the 2.12 boundary).

`native-targets/v212-wave3-ground-helo.json` holds the Helo places: the collision filter layer
and motion type the Helo rigid body is built with (`helo_body`, `struct_field` roles inside the
Helo body builder, scoped from the matched flight update), the initial flight delay scale, the
random source and flight update code (`helo_flight`), and the property keys the 2.12 damage-property,
Helo and path-controller registrations read, with the field offset `MaxHitpoints` is registered at
(`helo_properties`).

### 2.12 map borders

```sh
python3 tools/extraction/project-retail-v212-map-borders.py --source-set retail-v2.12 \
  --level MAP=LEVEL_ARCHIVE [--level MAP=LEVEL_ARCHIVE ...] --output-dir PRIVATE_DIRECTORY
```

writes one `mag_map_borders` document (`MAP--borders.json`) per level for the `map_border` member
of that map's match profiles. Every level archive must be the set's pinned `level:<map>`. The
level's one `GameInfoObjectProperties` record names a border path per team (attackers, defenders
and, on Escalation levels, the third team), and the level's one path table, the same that holds
the Helo flights, holds the knots. Only their X and Z are kept, as a closed outline. The tool
refuses a level with no or several such records or tables, a named path that is missing, and an
outline with fewer than three corners, no area or a corner outside the world square. `--check`
compares existing files instead of writing. How the worker uses them is described in
[retail-v212-integration.md](retail-v212-integration.md#crossing-the-map-border).

### 2.12 vehicle routes

```sh
python3 tools/extraction/project-retail-v212-vehicle-routes.py --study STUDY_ROUTES \
  --ground-catalog GROUND_VEHICLES (--acquisition-control CONTROL | --goals GOALS) \
  (--placed-structures PLACED_JSON | --no-placed-structures) [--solid-boxes BOXES] \
  --half-extents WIDTH LENGTH --parked-body SPAWN_TYPE WIDTH LENGTH [--parked-body ...] \
  --output PRIVATE_FILE
```

writes one map's `mag_vehicle_routes` document for the `vehicle_routes` member of its match
profiles. The study is private operator data: lines of ground points worked out offline from the
2.12 level collision for one size of body, which `--half-extents` repeats. Its vehicle, goal and
variant are only in each line's name; the tool reads them with the map's catalogs and refuses any
other form of name. It then lays the vehicle's outline along each line through the structures that
stand at the start of a match ([headless-simulation.md](headless-simulation.md),
`MAG_SIM_PLACED_STRUCTURES`) and lists what must hold for the road to be open: an objective that
crosses the outline must be destroyed, one that carries the wheels must stand. Anything else in the
way is an error. Roads after the main one name the parked vehicles that stand on it and not on them,
each with the size `--parked-body` gives its spawn type. An APC that is parked on an Escort's road
has a short line of its own, with the goal `aside`: it ends at least 1 m clear of all the Escorts'
roads of the study, meets no parked vehicle and needs nothing destroyed or standing, or the tool
refuses it. The tool's own description has the name forms and the exact rules.

Some things the players' game shows as solid are in neither the level collision nor the placed
structures, such as the container at an Acquisition delivery. `--solid-boxes` names them as a private
`mag_solid_boxes_v1` document, `{"format", "map_name", "boxes"}`, each box with a `label`, its
`centre`, three unit `axes` at right angles and its `half_extents` along them. The centre and the
half extents are in metres, the centre and the axes in the world frame of the study and the level
collision (x, y up, z), not in that of the object the box belongs to. A road or line that brings its
vehicle within 0.2 m of one is refused, and so is a file without a box. The boxes change nothing in
the document.

### 2.12 Domination Helo

The Helo chain takes a required `--source-set`; retail-v1.0 reproduces its private receipts
exactly as before, and a crossed input stops a run, naming its build. For 2.12:

```sh
python3 tools/extraction/project-retail-domination-helo-paths.py --source-set retail-v2.12 \
  --level mag_baku_final=BAKU --level mag_canal_final=CANAL --level mag_unalaska_final=UNALASKA --output PATHS
python3 tools/extraction/project-retail-domination-helo-models.py --source-set retail-v2.12 \
  --elf ENGINE_2_12 --game-archive GAME_ARCHIVE --main-archive MAIN_ARCHIVE --native-witnesses WITNESSES --output MODELS
python3 tools/extraction/project-retail-domination-helo-damage.py --source-set retail-v2.12 \
  --elf ENGINE_2_12 --game-archive GAME_ARCHIVE --models MODELS --native-witnesses WITNESSES --output DAMAGE
# after the census: one map's links, then its fleet
python3 tools/extraction/project-retail-domination-helo.py --source-set retail-v2.12 --mode aircraft-links \
  --spawn-catalog CENSUS_BOUND_SPAWNS --vehicle-slots VEHICLE_SLOTS \
  --native-witnesses WDOM_WITNESSES --game-archive GAME_ARCHIVE --authored-spawns AUTHORED_SPAWNS --output LINKS
python3 tools/extraction/project-retail-domination-helo.py --source-set retail-v2.12 \
  --spawn-catalog CENSUS_BOUND_SPAWNS --aircraft-links LINKS --paths PATHS --models MODELS --output FLEET
```

The paths come from the level CLVs alone: each Helo spawn point names its path, drop knot and
flight times, and the CLV's one path table holds the knots. The models read the properties and
the single physics resource of each faction's Helo; the collision layer, motion type, random bit
count and the `MaxHitpoints` registration come from the witnesses. 2.12 Helos author
`DamageProperties.MaxHitpoints` (the inherited engine default applies only where it is absent),
and the grenade material penetration is the value every damaging projectile ammo row shares.
The aircraft links keep the 2.12 client families (Helo 2, spawn 39) and packed IDs as the census
records them; the fleet orders carriers by Helo slot and needs slots 0..3.

The links' `lalo` block states why each authored LALO drop zone (spawn type 5) creates no server
vehicle on 2.12, from the engine places `native-targets/v212-wave4-wdom.json` locates (witness
sections `w4wdom_lalo_*`; the witnesses come from the matcher run over that target file alone):
the spawn point's create step stops on a null registry lookup, the registry walk yields null for
a type `vehicles.zpr` does not define (`v212_absent_registry_returns_null`), and the factory
returns null for the one class its gate names, which on 2.12 is the `VehicleClass_FixedWing`
enum value (`v212_factory_class_returns_null`). 2.12 inserts a new class (`GroundDrone` 3)
before `FixedWing`, so the gate moved from 3 (v1.0) to 4; the v1.0 proof labels are never 2.12
evidence. A point without a verdict is written with `server_link: null` and the worker refuses it.

The 2.12 source set also pins `main_archive`, the effective global resources: the disc main
archive with the content patches over it (`tools/collision/overlay_levels.py --global-resources`).
2.12 hospital, hulk and vehicle models are patch members, so model readers take this overlay,
not `disc_main_archive`.

## 2.12 structure catalogs

The structure catalog's native rules are engine constants: a vehicle's light, heavy and critical
condition bits are set below three percentages of its maximum health, health below a small floor
becomes zero, and a destroyed vehicle recovers at the larger of its authored `RepairedHealthPct`
and a minimum percentage. The targets in `native-targets/v212-wave3-struct.json` locate the 2.12
health setter, the state refresh (a second consumer of the floor and the three percentages) and
the damage-properties initialisation; their witness section is `struct_health`.

```sh
python3 tools/extraction/extract-structure-catalog.py --source-set retail-v2.12 \
  --game-archive GAME_ARCHIVE --items ITEMS --armory ARMORY_2_12 \
  --elf ENGINE_2_12 --native-witnesses WITNESSES --output STRUCTURES
python3 tools/extraction/extract-retail-catalogs.py --source-set retail-v2.12 \
  --game-archive GAME_ARCHIVE --items ITEMS --skills-output SKILLS \
  --structures-output STRUCTURES_SCHEMA2 --elf ENGINE_2_12 --native-witnesses WITNESSES
```

`extract-structure-catalog.py` writes the worker's catalog (schema 1, `bunker_structure` /
`repair_catalog`); `extract-retail-catalogs.py` the combined schema-2 one. Both re-read every rule
from the 2.12 engine (`structure_rules.py`), require the two consumers to agree, and project every
`vehicles.zpr` emplacement row: `DefensiveEmplacement`, `IFV_Spawn` and `IFV_DefensiveEmplacement`
(2.12 has no `DefensiveEmplacementNoTurret` row). Another emplacement type, or a properties file
missing from the archive, stops the run. The repair kit's wire ID comes from the 2.12 Armory. The
worker builds structures from the `DefensiveEmplacement` profiles only.

## 2.12 Structural effects and Acquisition Structural bindings

`project-retail-domination-structural-effects.py --source-set retail-v2.12` reads the map's clean
level overlay (`level:<map>`), the 2.12 Domination map metadata (Domination) or the set's
`retail_maps` catalog (Acquisition, `--mode GameType128`) and requires the set's `main_archive`
and `game_archive`. The material penetration costs (the `global_common.zrb` physics records named
by `materialproperties.zpr`) and the absent-resource lookups come from those 2.12 archives, so
`collision_lookup_archives` names `[main_archive, game_archive]` of 2.12. Exported collision packs
are labelled `retail-bcus98110-02.12`.

`project-retail-acquisition-structural.py --source-set retail-v2.12` binds the Structural rows from
the 2.12 authored level (`--level-archive`), the 2.12 server scripts (`--game`) and census indices:
`--objective-catalog` is the pool-census objective catalog of `project-retail-acquisition-initial-objectives.py`
and `--spawn-catalog` a census-bound spawn catalog. With `--native-elf` (the 2.12 engine),
`--objective-layer` (the census objective layer: per-objective trigger order and Sim order) and
`--trigger-volumes` (the 2.12 authored trigger volumes) it also writes the ordinary interaction
catalog. An objective trigger the census does not order, or a census Sim order that differs from
the catalog, stops the run. A hook naming a ScriptObject that the level never places is skipped
(Subpen has four such Deactivated hooks).

## 2.12 field-hospital placer sources

`project-retail-v212-hospital-placer.py --source-set retail-v2.12` writes three documents from the
2.12 `retail_maps` catalog, `game_archive`, `main_archive` and each map's 2.12 compiled static
collision world (`--world MAP=PATH`):

- placer inputs: every type-8 field-hospital point (token, team, squad link, vehicle type, authored
  transform) and, per owner faction, the emplacement properties (mounts, seats, dismount offsets,
  `Placement_Y_Offset`), its render hierarchy and body collision members in `main_archive`;
- static clearance: the emplacement origin (authored translation raised by `Placement_Y_Offset` along
  world Y, Rz*Ry*Rx Euler orientation; recorded as `engine_verified: false`, because the 2.12
  level-load emplacement creation has no confident counterpart yet, see the `placer_engine`
  witness section) and each dismount offset settled on the highest static floor below it (within
  `Placement_Y_Offset` plus one standing height); an exit is clear when the 2.12 standing capsule
  (`scripts/character.zpr`) on those feet touches neither static collision nor a placed hospital
  body (bodies are never floors);
- passenger pose: node zero of each 2.12 hospital model (the passenger seat names no node).

With `--native-witnesses` (the `w4placer_*` sections of `native-targets/v212-wave4-exit.json`) the
height offset part of the placement is checked against the 2.12 engine: the registered
`Placement_Y_Offset` field is the one read at initial vehicle creation and at respawn
(`placement_rule.height_offset.engine_verified: true`). The Euler convention (the 2.12 instance
transform's composition is restructured and has no confident counterpart) and terrain snap (the
property is registered, but no reader that moves a vehicle was matched) stay rules we chose; each
placement records how much they could matter on the 2.12 data (`placement_checks`: the authored
translation's height over the static floor, and how far the exits move between the catalog Euler
order and the reverse order).

## 2.12 ground-vehicle passenger exits

`project-retail-v212-ground-exits.py --source-set retail-v2.12 project` reads the native witnesses
of `native-targets/v212-wave4-exit.json` (sections `w4exit_*`: the ground exit candidate generator,
the shared exit test, the class dispatcher, the vehicle class registration, all matched high or
exact), the 2.12 authored ground vehicle sources, the 2.12 chassis bounds, the 2.12 `game_archive`
(standing capsule) and each map's 2.12 static world. It writes the exit rule (per 2.12 ground model:
inflated physics box, side distance, longitudinal step and every candidate in engine search order)
and the qualified exits: for every authored APC, motor-pool and Escort point and faction, the
candidates that pass the engine's exit test at the stationary source placement, in engine order,
as the rows `project-retail-apc-insertion.py --exits` reads. The clearance shape (the 2.12
standing capsule), the static-only world and the worker wire check are rules we chose and are
marked `engine_verified: false`. `bind-domination --exits E --ground-sources BOUND --map M` wraps
one map's APC rows for a census-bound Domination ground source (`mag_domination_ground_exits_v1`,
the `--exits` input of `project-retail-domination-ground.py`).

`project-retail-domination-hospitals.py --source-set retail-v2.12` (Domination, or Acquisition with
`--authored-hospitals`) joins them with the census supply layer (emplacement slots) and a
census-bound spawn catalog: it writes the server-numbered allocation, the promoted spawn catalog and the
`mag_domination_hospital_placements_v1` placements.

## 2.12 pool census consumers

A 2.12 catalog never takes its runtime indices from a v1.0 capture. The objective and spawn
projectors read the binding layers `tools/extraction/join-v212-pool-census.py` writes from a
census of our own 2.12 client (`tools/extraction/v212_census.py` validates them: the 2.12
engine, `qualification: v212_pool_census`, no v1.0 input, packed IDs matching family and slot):

| projector | `--source-set retail-v2.12` input | output identity |
|---|---|---|
| `project-retail-objective-runtime.py` | `--census-bindings` (objective layer, with the mission-start phase) | `capture_qualification: v212_pool_census`, 2.12 engine |
| `project-retail-acquisition-initial-objectives.py` | `--census-bindings`, `--authored-catalog` (2.12 retail maps), `--level-archive` | `v212_pool_census` with `initial_load_scope` |
| `project-retail-domination-initial-objectives.py` | `--census-bindings`, `--level-archive` | `v212_pool_census` with `initial_load_scope` |
| `project-retail-domination-triggers.py` | `--census-bindings` (census trigger order only) | trigger vectors from the census |
| `project-retail-domination-gameplay-objectives.py` | `--census-bindings` (startup and registration order) | `v212_pool_census` |
| `build-retail-spawn-catalog.py` | `--pool-bindings` (spawn layer); Sabotage also `--objective-catalog`, `--authored-spawns` | `runtime_indices_basis: v212_pool_census_slots` (or `v212_pool_census_point_index`) |
| `project-retail-domination-spawns.py` | `--pool-bindings` | as above |
| `project-retail-domination-fsp.py` | `--pool-bindings` (checked against the joined contract) | unchanged format |
| `project-retail-domination-lalo.py`, `project-retail-acquisition-lalo.py` | `--source` (2.12 authored drop zones) | parachute poses from authored rotation |
| `project-retail-v212-ground-sources.py bind` | `--vehicle-slots` (server numbering), `--spawn-bindings` (one per captured row) | vehicle index = server number, `index_basis: server_rule` |
| `project-retail-apc-insertion.py` | `--pool-bindings` (spawn layer), `--vehicle-slots` (server numbering) | APC vehicle index = server number, `index_basis: server_rule` |
| `project-retail-domination-helo.py --mode aircraft-links`, `project-retail-domination-hospitals.py` | `--vehicle-slots` (server numbering) on a census-bound spawn catalog | helo and emplacement index = server number |

Ground vehicle, helo and hospital indices are our server's own numbers (next section), not census
slots and not v1.0's first-free order. Counts are the authored 2.12 ones (one vehicle per authored
APC and motor-pool point in Domination, per active player APC insertion point in Acquisition). The
spawn index each vehicle sends is the client's family-39 slot from the census; a point without a
number, a numbering made for another slot, or one for another authored vehicle type is refused. The
Domination ground, APC turret and lifecycle projectors and the Acquisition APC crew compose take
indices, roles and counts from the bound sources and read no role from an index; their v1.0 paths
keep the v1.0 rosters.

### Server numbering of vehicles, helos and hospitals (2.12)

`tools/extraction/v212_vehicle_slots.py` chooses the index of every ground vehicle (family 1), helo
(2) and emplacement/hospital (14) of a map. This is **our choice, not a retail fact**. In the 2.12
client the creator of such an object names its index and the creator is our server; the client
accepts any free index of its pool, authors no index, and does not check the bound. A census of
those pools therefore only reads our own numbering back.

The rule (`ascending_spawn_slot_v1`): per map and family, the authored 2.12 spawn points whose spawn
type creates the family (ground 3, 7, 9; helo 4; emplacement 8) are sorted by family-39 slot,
ascending, and numbered consecutively from 0. Every authored point gets a number, whether or not a
mode or faction creates its vehicle, so the numbering is the same for every faction row of a map and
an index says nothing about role, faction or wave: read those from the row. We chose the family-39
slot because it is the one identity that ties the vehicle to the client: the vehicle's `spawnpoint`
field must be that slot, or the client cannot bind it to its spawn point and objectives cannot find
it. Two vehicles naming one slot would steal each other's link, so each slot is used once.

```sh
python3 tools/extraction/v212_vehicle_slots.py --source-set retail-v2.12 build --map MAP \
  --authored-spawns SPAWN_EXTRACTION.json --spawn-bindings ROW1_SPAWNS.json [--spawn-bindings ROW2_SPAWNS.json] \
  --output VEHICLE_SLOTS.json
python3 tools/extraction/v212_vehicle_slots.py --source-set retail-v2.12 confirm --map MAP \
  --vehicle-slots VEHICLE_SLOTS.json --spawn-bindings SPAWNS_WHILE_THE_SERVER_USED_IT.json
```

`build` writes a `mag_v212_server_vehicle_slots` layer: `basis: "server_rule"`, the rule's text, the
hashes of the 2.12 inputs, `v1_inputs: []`, and per family the pool capacity (32, 8, 16) and entries
(`index`, `object_id`, `spawn_token`, `spawn_slot`, `spawn_type`). It refuses more points than the
pool holds, a point whose slot differs between rows, a v1.0 input, and a census in which the client
created such an object itself (`server_created` `not_server_named`). `--first-index ground=16` starts
a family elsewhere for a lab run and marks the layer `lab_numbering`. `confirm` checks what a client
did with a numbering: each linked spawn point must hold the numbered index, and the pools must hold no
other.

`project-retail-frago-rules.py` and `project-retail-objective-rewards.py` accept a 2.12 map's
catalog only with the 2.12 engine and `v212_pool_census`. Authored squad objective lists come
from the map's 2.12 CLV. A census without a mission-start phase leaves the startup mapping
unobserved and the projectors refuse rather than derive it. `project-retail-objective-observer.py`
is a v1.0-only capture aid and refuses 2.12.

## Worker identity sets for 2.12 catalogs

The worker (`gameplay/src/retail_build.rs`) pins both builds' engine, `game_archive`,
`main_archive` and default `scripts/tokenoverride.zpr` digest, and the 2.12 clean level overlays
with their CLVs. A catalog names its build through its engine; every other identity it carries
must be that build's, so a v1.0 file never completes a 2.12 set or the reverse:

| catalog | 2.12 set the worker accepts |
|---|---|
| `mag_retail_infantry_rockets_v1`, `mag_retail_guided_launchers_v1` | `retail_elf_sha256` 2.12 engine (also the objective catalog's source image), `retail_archive_sha256` and the item catalog's `build.source_archive_sha256` the 2.12 `game_archive`; the loaded combat metadata is a 2.12 one (`source_set: retail-v2.12`, `engine_sha256`, `source_archive_sha256`, `catalog_sha256` = `item_catalog_sha256`, `armory_sha256` = `item_bindings_sha256`: the 2.12 Armory takes the binding report's place); `bootstrap_sha256` is checked for syntax only (2.12 combat metadata records no bootstrap) |
| `mag_retail_underbarrel_launchers_v*` | as above, with `input_sha256.item-bindings` = `input_sha256.armory` = the combat metadata's `armory_sha256` |
| guided launchers, in addition | a 2.12 native proof is checked for syntax and may not be the v1.0 proof; the per-build damage pins are 2.12's authored 200 Character and 1300 vehicle and objective (v1.0: 175 and 1200); 2.12 rules must say `acquisition: supply_depot` (v1.0 rules may not), name the Depot as `skill_catalog_sha256` (syntax only) and carry the 2.12 anchors Ground −1, Helo −2, Hospital +1 (v1.0: +0.8, −2, +1); Supply Depot launchers need no owned skill |
| `mag_*_hospital_rockets_v1` | 2.12 engine (= hospital turret rules' and objective catalog's), 2.12 `game_archive`, `retail_main_sha256` 2.12 `main_archive`, `token_override_sha256` b06e79ab… (the 2.12 `scripts/tokenoverride.zpr`), 2.12 combat metadata (`source_set`, `engine_sha256`) |
| `mag_domination_structural_effect_inputs_v1` | `collision_lookup_archives` [2.12 `main_archive`, 2.12 `game_archive`] only with the catalog's `map`, `level_archive_sha256` and `level_clv_sha256` a pinned 2.12 level |
| `mag_private_retail_hospital_hulks_v1`, `mag_private_retail_domination_helo_models_v1` | with the 2.12 engine: the 2.12 `main_archive` (and `game_archive` for helo models); a v1.0 archive with the 2.12 engine is refused |
| Domination `mission_start` (census-bound catalog) | the census objective layer named as binding capture and startup proof, see [domination-runtime.md](domination-runtime.md) |
| `mag_domination_hospital_allocation_v1` (server numbering) | `qualification: v212_server_rule`, `source_set: retail-v2.12`, the 2.12 engine, `client_entity_family: 14`, `vehicle_slots_sha256` and `census_sha256` digests, and the map row's pinned 2.12 level and CLV, equal to the spawn catalog's; none of the three v1.0 premise flags. A v1.0 allocation keeps its premises and may carry no 2.12 identity |
| `mag_domination_hospital_placements_v1` (on a server-numbered allocation) | the hospital count is the allocation's (one per authored field-hospital point, each at its server number), not the v1.0 16 at 0..16; an index past the client's emplacement pool (16) is refused by name. Domination startup walks the placed hospitals' own indices |
| Domination `core.aircraft_links` (`mag_v212_domination_aircraft_links`) | `source_set: retail-v2.12`, the 2.12 engine (also the objective catalog's), `qualification: v212_pool_census` (the spawn indices), `index_basis: server_rule` and `vehicle_slots_sha256` (the Helo indices, each below 8), spawn family 39 and Helo family 2, the spawn catalog's own census layer, census digests, CLV and pinned 2.12 level. Helo and LALO counts are the catalog's authored spawn type 4 and 5 points (v1.0: 4 and 8). Each LALO point needs an engine-verified 2.12 verdict consistent with its registry classes; the v1.0 `class3_factory_returns_null` / `absent_registry_returns_null` proofs are refused |
| active ability rules (schema 2) and effects (schema 3) | only together and only with map bindings of the 2.12 engine; the effects' `source_archive_sha256` is the 2.12 `game_archive` |
| active ability map bindings | `source.retail_elf_sha256` the 2.12 engine only with the map's pinned 2.12 level and CLV |
| ground damage policy (`acquisition_ground_damage`, Domination `core.ground_damage`) | 11 hit-area rows (2.12) or 16 (v1.0); a hit location past the last row is refused |
| `mag_ground_vehicles` (`source.native_elf_sha256` the 2.12 engine) | `source.index_basis: server_rule`; an optional `source.source_set` must be `retail-v2.12`; the spawn catalog's provenance carries a `pool_census` (`v212_pool_census`, 2.12 engine, layer digest) and the map's pinned 2.12 level and CLV, and names this catalog's `native_binding_sha256` (APC insertion: the census spawn layer itself; Domination: `domination_ground_sources_sha256`, the 2.12 ground source). Counts come from the catalog's own sources instead of the v1.0 rosters: Domination needs one source per vehicle, one passenger spawn (and, when driven, one driver seat) per APC source and at least one APC; vehicle indices are the server's numbers, so the v1.0 sixteen-slot first-free spawn order is not required. An Acquisition APC crew drives every APC and Escort source (at least one of each). APCs are their source rows (spawn type 3 with a passenger binding) at any slot, not the v1.0 slots 0-3. Driven APC seats are 2.12's: passengers 5-15 behind the driver, turret and three turret-1 gunports, capacity 11 (v1.0: 2-9, 8). Escorts keep 2-9 / 8 (2.12 authors the same) |
| `mag_*_apc_turrets_v1`, `mag_acquisition_escort_turrets_v1` (`retail_elf_sha256` the 2.12 engine) | no fixed placements per profile (v1.0: eight Domination APCs, four Acquisition APCs, four Escorts); the active profile must cover every source of its kind in the loaded Ground catalog, in both modes |

v1.0 catalogs keep their v1.0 checks unchanged. Two v1.0 compatibility paths remain for worlds
that still bind v1.0-derived rules on 2.12 data: hospital rockets on the v1.0 engine may name the
2.12 `game_archive`, and structural effects with the v1.0 lookup pair are accepted on any level.

## 2.12 Interdiction preparation

```sh
python3 tools/extraction/project-retail-interdiction.py extract \
  --map-name mag_interdiction_raven_final --level-archive INPUT_LEVEL_PSARC \
  --settings INPUT_GAMEPROPERTIES --control-script INPUT_INTERDICTION_SCRIPT \
  --output OUTPUT_AUTHORED_METADATA

python3 tools/extraction/project-retail-interdiction.py configure \
  --metadata OUTPUT_AUTHORED_METADATA --bindings INPUT_OBJECTIVE_RECEIPT \
  --policy INPUT_PROJECTION_POLICY --native-elf INPUT_ORIGINAL_212_ELF \
  --output OUTPUT_INTERDICTION_CONFIG

python3 tools/extraction/project-retail-interdiction-spawns.py --source-set retail-v2.12 \
  --metadata OUTPUT_AUTHORED_METADATA --bindings INPUT_SPAWN_RECEIPT \
  --native-elf INPUT_ORIGINAL_212_ELF \
  --infantry-policy authored-basic-alternates --attacking-faction Valor \
  --active 0/0/0 --output OUTPUT_INFANTRY_SPAWNS
```

Extraction supports the pinned Raven, SVER and Valor DLC maps and produces only
an authored inventory. It assigns no native indices. Runtime projection requires
an externally qualified initial-load receipt whose entire SHA256 is approved in
`QUALIFIED_BINDINGS`; an absent map pin is a deliberate refusal. The private
class/factory/traversal checker and its original-derived mappings are not bundled.
Matching caller-selected ELF bytes cannot approve a new mapping. Source metadata,
all five objective bindings (including two unimplemented mortars), property
hashes and the original ELF must also match. Qualification is conditional on the
receipt's fresh, successful normal-client initial-load scope; it does not prove
live pool occupancy or post-load lifecycle behavior.

`INPUT_PROJECTION_POLICY` must contain exactly `format` set to
`mag_interdiction_projection_policy`, `schema_version` set to `1`, an explicit
boolean `restart_bleed_on_recheck`, and `clock_tie_winner` set to `0` or `1`.
These are replacement-server policies, separate from native behavior evidence.

The infantry catalog retains all 32 spawn identities and sixteen sparse squad
addresses, selects only authored Basic alternates, and leaves APC entries
unsupported. The opposing faction is explicit. Authored positions and facing
are retained; terrain snapping, collision/navigation, APC insertion, vehicles,
seats and turrets require separate qualification. A verified initial index field
never establishes native runtime acceptance. Validate generated resources with
the server's existing `--validate-catalogs` path before considering a separately
coordinated live test.

## 2.12 pool census join

```sh
python3 tools/extraction/join-v212-pool-census.py --source-set retail-v2.12 \
  --census INPUT_CENSUS [--census INPUT_CENSUS ...] \
  --authored INPUT_212_AUTHORED [--authored ...] [--engine INPUT_ORIGINAL_212_ELF] --output-dir NEW_OUTPUT_DIR
```

The v1.0 binding layers (objective token/slot bindings, startup mapping, spawn pool order and
forward-spawn contracts, supply and hospital allocation, the Domination mission start and Sim
order) came from v1.0 native captures. For 2.12 they come from a lab **pool census** of the 2.12
client (`mag_v212_pool_census_bindings`, written per row label by the client's normaliser,
mag-recomp `tools/v212_pool_census.py`): every live entry of each entity family after the map
load (`settled`) and optionally mid-match (`request`), with its slot, 2.12 packed ID
(`family << 24 | 0x800000 | slot`), authored instance token and allocation order. The joiner also
reads a richer form with mission-start network states, squad lists and pool order; what a census
lacks stays null in the layers (Domination core lists it under `missing`), never filled in. The joiner checks it against 2.12 authored catalogs (Domination map
metadata, Sabotage objective metadata, spawn catalogs, static supply placements, or a neutral
`mag_v212_authored_entities` list) and writes, per map and row:

- `mag_v212_objective_slot_bindings`: token -> slot, trigger order, Sim order, and the startup
  mapping observed across mission start (authored initial state -> network state);
- `mag_v212_spawn_pool_bindings`: token -> spawn index (the client's SpawnPoint index when the
  census reports one for every point, otherwise the family-39 slot; `index_basis` says which),
  pool positions, squad point lists and the forward-spawn contract;
- `mag_v212_supply_bindings`: static supply (family 45) slots with their allocation order;
- `mag_v212_domination_core_bindings` (Domination rows): mission start, Sim schedule, platoon
  slots and pose indexes.

Every layer also reports, under `server_created`, what the census saw of the families our server
creates: ground vehicles (1), helos (2), emplacements and hospitals (14), and the turrets (21) the
client creates for them. None of them ever becomes a binding (see the server numbering above).
Families 1, 2 and 14 are checked entry by entry: an object our server created has an object ID
without the 0x800000 flag and the name token of `Vehicle<object ID in hex>`. Any other entry is
listed under `not_server_named`. Turrets are excluded whatever their `source` tag says: there are none
on the Sabotage maps, and on the others their count and slots follow our vehicles and emplacements,
although the client tags them `level`.

All indices are the 2.12 client's; family numbers in the layers are the 2.12 ones. The worker keeps
its own v1.0 family numbering internally and renumbers handles at the protocol boundary. The
census must name the 2.12 engine and content level 489979 and be a lab capture; an authored input
that carries any v1.0 source-set identity or v1.0 binding capture identity is refused, and nothing
missing from the census is filled in. `PROVENANCE.json` lists every layer with its census and
authored identities and compares the slots of rows of the same map.

The client census also carries decoded element fields under each row's `decoded`: objectives
`state` (0..13), `owner_team`, `fsp_type`, `forward_spawn` and `net_index` (the objective's own
object ID, which is its slot); spawn points `enabled`, `spawn_type` and `linked` (the vehicle or
emplacement bound to the point); and `handle` (`{index, salt}`, an engine handle-table index that
varies per process, so identity stays slot + token). A reference the normaliser could not resolve
is the string `"unresolved"`; it is reported, never used as a link. Timed snapshots
(`trigger: "timed"` with `offset_ms`) after the settled one give the objective states after
mission start: the earliest is `mission_started`, the latest `mission_late`. With them the joiner
fills:

- the Sim order: ascending authored ID where every objective's authored u16 `ObjectID` (from the
  2.12 authored catalogs, matched by token) equals its net index; where every ID is automatic
  (`0xffffffff`) and family 13 is filled 0..n-1, ascending slot (`v212_tick_walk_ascending_slot`:
  the 2.12 engine's per-frame update walks each pool by slot and binds objectives by slot, the
  proof is in `ordered_tokens_note`); otherwise missing, with the reason;
- the startup mapping and the Domination `mission_start`, plus `late_changes` (objectives whose
  state moved again by the later snapshot). The states a client holds are the ones **our own server**
  published, so for Domination `--engine` (the 2.12 engine) replaces them with the engine's rule
  (`tools/extraction/v212_mission_start.py`): an authored-active objective requests the state its
  authored `InitialActiveState` maps to (0 Deactivated, 1 Completed, 2 Inactive, 3 Locked, 4 the new
  state 13), an inactive one stays at 0. The client's state must equal the rule's or be the one it had
  at level load; the latter are listed as `not_published_by_our_server` (2.12 Unalaska: the two
  demolitions v1.0 does not have). `project-retail-domination-gameplay-objectives.py` refuses a layer
  joined without it;
- the forward-spawn contract from each objective's decoded ForwardSpawnPoint
  (`forward_spawn_basis: census_decoded`), compared against the authored links;
- objective owners, and squad (9) and platoon (11) slots;
- the spawn layer's `server_links` (vehicles and emplacements) and `other_links` (other families)
  from the spawn points' decoded `linked` field. The client sets a link when it processes our
  creation, after the settled snapshot (the first Baku capture had none at settle and all 16
  hospitals at +15 s; most Acquisition settled files hold only some). Links are therefore read from
  the timed snapshots at +15 s or later, the latest one that has a link winning, and each names its
  `snapshot`. The settled snapshot is never used for links nor compared with. `changed` lists an
  earlier timed link that differs. These links are evidence about our numbering, not bindings.

Anything still undecoded (trigger order, squad contents) stays null and is listed under the
Domination core layer's `missing`.

What the first real Sabotage captures showed, and how the joiner reads it:

- The spawn point's decoded `enabled` byte is 0 on every point of the three Sabotage maps, the
  authored insertion points included, at load and 15 s and 60 s into the match. It is not the
  authored Active flag, so the layer keeps it as `enabled` and leaves `active` null.
  `build-retail-spawn-catalog.py` then keeps the authored 2.12 Active flag
  (`pool_census.active_basis: authored`); a census that does give Active must match it.
- A spawn point may be linked to an entity of a family no join reads (each Sabotage map links one
  drop zone to a family-37 entity). It is reported under `other_links`, never as a vehicle or
  emplacement link.
- With `--families all` the client files carry families no layer reads (characters, effects).
  They are skipped and named once in `unresolved`; they may differ between joins or repeat a
  creator's token.
- Sabotage squads: the census does not list squad contents, and a built spawn catalog leaves the
  drop zones out of its squads. The per-map `extract-retail-spawns.py` output, given as another
  `--authored` input (2.12 level and CLV checked), supplies each squad's authored point list in
  list-slot order, drop zones included (`squad_basis: authored_formula`), so the forward-spawn
  contract names the squads whose list holds the drop zone.
- The 2.12 Sabotage drop zones author radius 0 (Cosmodrome, Kennicott) or 20 (Remote Comms), not
  the Acquisition default 1. The parachute pose does not use the radius; the Sabotage forward
  projection records it (`authored_radius_m`) instead of refusing it.

Trigger order comes from the objective's own trigger array, and must name exactly the objective's
authored 2.12 triggers and stay the same across snapshots. Two readings of that array are accepted:

- `--trigger-order` (`trigger_index_basis: census_raw_array`): the array in the raw snapshots, read by
  `decode-v212-census-triggers.py` (below). It must have been read from the very snapshots the row's
  normalised files name (by SHA-256).
- the normaliser's `decoded.triggers` (`census_decoded_array`).

When both are given and differ, the join is refused. The normaliser of mag-recomp from bf09d3b on reads
the same vector (`trigger_rule`, `trigger_rejected`). Earlier ones pick an array by its number of hits and
can take a neighbouring objective's trigger, so with them, normalise without `--expected` (its trigger
arrays then stay null) and give the raw arrays. Any array that is not
exactly the authored set is refused, naming the objective a foreign trigger belongs to and this cause.
2.12 shares no trigger between objectives: the "shared triggers" accepted for a while were such
over-reads, and a layer that lists one is refused.

Supply points (family 45) carry no name token on 2.12 (`0x00000000`). They join their authored
2.12 placement by `decoded.position`: the nearest placement within 0.05 m (the engine places them
at the authored transform, so only float rounding separates the two), refused when the next
placement is less than 1 m further or two points join one placement (`join: position`,
`position_distance_m`). Positions on token-joined spawn and supply entries are a reported
cross-check (`position_check`), never a refusal (spawn points may snap to terrain).

```sh
python3 tools/extraction/decode-v212-census-triggers.py --snapshot pool-census-001.json [--snapshot ...] \
  --output TRIGGER_ORDER.json
```

reads the arrays from raw census snapshots (recorded in raw mode, family 13 included). An objective's
triggers are a vector of pointers in its element: begin at offset 404, end at 408, end of storage at 412
(2.12 engine: constructor 0x4fde44, append 0x4fa658). There are (end - begin) / 4 of them, read from the
raw element body and, when the observer gives it, checked against its `trigger_array` count. Every other
recorded pointer is ignored, because older observers' scans read past the buffers they followed into
neighbouring heap objects. A trigger's name token is at +20 of its body
and its owner, the objective's object ID, at +172: an entry owned by another objective stops the run.
All snapshots of a label must agree. On all raw captures so far (4,118 objective readings) the arrays
equal the authored triggers, in authored order.

## 2.12 hospital, turret and rocket helpers

`project-retail-hospital-turrets.py` keeps its v1.0 helpers (`require_item_binding`,
`native_witness`, `read_model`, ...) for the projectors that load it with `runpy`, and adds 2.12
counterparts alongside them:

- `require_armory_binding(catalog, armory, read_game)`: wire IDs from the 2.12 Armory
  (`project-retail-combat.py` `armory_binding`) over the source set's `items` catalog, in place of
  the v1.0 native binding report; a v1.0 Armory, catalog or evidence identity is refused.
- `open_v212_archives(game, main)`: the `game_archive` and `main_archive` overlays (2.12 models are
  patch members; the disc main archive alone is refused).
- `native_values(witnesses, engine, section, kinds)`: one complete witness section, every value and
  code witness re-read from the 2.12 engine; an incomplete section is refused.
- `V212_EMPLACEMENT_FAMILY` (14): the 2.12 client's emplacement family.

## Ground vehicle damage policy

```sh
python3 tools/extraction/project-retail-ground-damage.py --source-set retail-v2.12 \
  --game-archive GAME_ARCHIVE --map MAP --mode acquisition|domination --output OUTPUT
```

Writes the worker's ground damage policy (`core.ground_damage`, Acquisition `ground_damage`) from
the set's game archive alone: one profile per faction for every wheeled registry type with one
modifier-0 variant per faction (the variant's `MaxHitpoints`, `DamageCriticalHealthLossRate` and the
armor row its 1-based `ArmorType` selects in `vehicle_damagemodel.lua`), every authored hit-area
row of `vehicle_collision_info.lua` in order, and the map's `FriendlyFireDamageMultiplier` (2.12
keeps one rule table per level). Nothing is padded: 2.12 authors 11 directional hit areas (v1.0
authored 16 body areas), so a 2.12 policy has 11 rows and needs a worker that accepts them. The
policy document has no provenance field (the worker refuses unknown fields); the tool prints the
input identities.

## 2.12 ground vehicle sources

```sh
python3 tools/extraction/project-retail-v212-ground-sources.py --source-set retail-v2.12 authored \
  --game-archive GAME_ARCHIVE --main-archive MAIN_ARCHIVE --elf ENGINE --native-witnesses WITNESSES \
  --authored-spawns SPAWN_EXTRACTION.json [...] --output AUTHORED.json
python3 tools/extraction/project-retail-v212-ground-sources.py --source-set retail-v2.12 bind \
  --authored AUTHORED.json --vehicle-slots MAP=VEHICLE_SLOTS.json --spawn-bindings MAP=ROW_SPAWNS.json [...] \
  --output GROUND_SOURCES.json
```

`authored` needs no census: the ground vehicle source points (spawn types 3, 7, 9) of each map's
2.12 authored spawn extraction, with the quaternion of the authored Euler rotation, and every
variant those points name (2.12 properties: placement offset, health, physical and passenger seats,
authored and worker maximum occupancy, wheel phantom, destruction blast and hulk names; the 2.12
render model member). The engine's old
vehicle type token resolves to Truck, as in the engine (the `bodies_vehicle_alias` witnesses of the
dynamic bodies): such a point keeps its authored `vehicle_type_token`, which the numbering names, and gets
`resolved_vehicle_type_token`, the type its vehicle is created with (four Panama motor-pool points). Any
other type the registry does not define is listed as unregistered. `bind`
joins the Domination APC and motor-pool points to the map's server numbering (the vehicle index) and
the census spawn layer of each captured row (the spawn index) into the `mag_domination_ground_sources_v1` document the Domination
ground, APC turret and lifecycle projectors read. Rows keep the worker's internal spawn family;
the document records the 2.12 client families.

`project-retail-domination-ground.py` and `project-retail-ground-seat-visibility.py` take a required
`--source-set`. Their 2.12 paths accept only that bound source, a 2.12 spawn catalog bound to the
one of the source's census spawn layers and exits naming no v1.0 evidence; the APC driver opt-in compares the
source variants with the 2.12 archive and reads 2.12 seat visibility.

`project-retail-domination-ground-lifecycle.py --source-set retail-v2.12` builds its vehicle bodies
from 2.12 sources instead of a supplied body document: for every APC and motor-pool variant of the
authored 2.12 ground sources (`--ground-sources-authored`), the 2.12 property member's health,
destruction blast and fade quantities, the hulk template (the `DestroyedHulk` stem) and the main
archive member holding that hulk model (`--bodies-output`). The destruction material penetration is
the `ground_lifecycle` witness (`--native-witnesses`), and both 2.12 ground property factories must
load its cell. With six census-bound profiles it also writes the lifecycle (`--output`); the team
wave interval comes from each profile's own 2.12 level rules and must agree.

### 2.12 ground wrecks

```sh
python3 -I tools/extraction/project-retail-v212-ground-wrecks.py --source-set retail-v2.12 \
  --game-archive GAME_ARCHIVE --input GROUND_RULES --output NEW_RULES
```

Use the Interdiction ground rules or the Domination ground lifecycle as input.
For Acquisition, use the gameplay document and add `--ground-vehicles GROUND_CATALOG`.
Update the resource path and any referring digest, including both Domination profile sets.
The projector uses the 2.12 vehicle registry and checks each APC and truck's hulk and
destruction damage and radii against the same properties member as the two fades.
It adds `capabilities.wreck_fades` with `fx_seconds` and `hulk_seconds` from
`DestroyFXFadeOutTime` and `DestroyedHulkFadeOutTime`. An opted-in roster requires
both on every spawn type 3 and 7, and neither on type 9. Omit the whole feature to
keep the old lifecycle. Protocol 1740 retains its existing behavior.

On 1793, keep `ground` in `MAG_GAMEPLAY_V212_VEHICLES` and vehicle wave deadlines
enabled. A physical state-6 wreck clears when the team's future vehicle wave is
within one second plus the longer fade. The separate effect duration does not
set this deadline. The simulation checks this at 0x69d9d8–0x69dae0 in the 2.12
engine. The active-hulk cleanup at 0x69beac calls the same destruction helper
(0x6d7288) one metre higher. Both calls read the same damage owner's character
field, so the worker keeps the destroyer for ordinary damage attribution. As
a server rule, once that player leaves, the delayed explosion has no attacker
(`4294967295`), even if another player takes the slot. It can still hurt a
vehicle without changing who last hit it.

A tick that misses the window can still reach cleanup on respawn (0x69c148).
Domination checks the due queue after admitting new wrecks, while the helicopter
collision scene is available. Acquisition and Interdiction check for missed
wrecks when draining the wave. A failed wreck blast leaves the hulk cleared
and logs `acquisition_vehicle_wave_wreck_blast_skipped`. A failure applying
deferred helicopter damage logs `domination_wreck_helo_damage_skipped`.
In either case the wave can advance without retrying that damage.
A vaporized vehicle and an Escort leave no such hulk.

The worker records `WreckExplosion` then `DeactivateHulk` under
`acquisition_ground_effect` in the mode tick. The queued slot survives. A late
join gets an allocated slot (state 0) until its ordinary respawn delta. This is
a replacement wire choice requiring live verification. While the hulk exists,
launcher sweeps also test its layer 27 against the owner's layer 5, leaving
the simulation row 23 and bullet queries intact. Bot traffic uses the same
body lifetime. The client schedules its own visual effect.

## 2.12 Acquisition row, from census to configuration

One row's catalogs, in order. Every step takes `--source-set retail-v2.12` and refuses a v1.0 identity.

1. `build-retail-spawn-catalog.py --pool-bindings`, `add-spawn-facing.py`: the census-bound spawn catalog.
2. Per map: `project-retail-acquisition-initial-objectives.py`, `project-retail-acquisition-structural.py`
   (with the interaction inputs), then `project-retail-v212-acquisition-objectives.py`, which adds the hold
   interaction of the four Escort captures from their authored times and trigger boxes, names the 2.12 rules
   and ends the initial-load scope; then `project-retail-objective-rewards.py` and `project-retail-frago-rules.py`.
3. Step 1 again with `--objective-catalog` (the map's finished catalog): the spawn catalog then says that the
   row has its objective runtime (`has_objectives`), after the census forward links and slots agree with it.
4. `project-retail-apc-insertion.py`, `project-retail-acquisition-lalo.py`,
   `project-retail-domination-hospitals.py --mode acquisition`: APC, drop-zone and hospital spawns.
5. `project-retail-v212-acquisition-ground.py ground`: the complete ground catalog. It adds the Escorts and
   motor-pool vehicles to the APC catalog and gives APCs and Escorts their driver seats.
   `... turrets` then binds the APC and Escort gunner variants to the six rows.
6. `project-retail-acquisition-control.py`, `project-retail-hospital-turrets.py` and `-rockets.py`
   `--stage bind`, projectile contacts, frag areas, static supply.
7. `project-retail-v212-acquisition-config.py`: the row's `mag_acquisition_gameplay` configuration and its
   Arrival collision subset, from those catalogs and the 2.12 level, rules, filter rows and world.

A settled census snapshot can be taken after mission start (every objective already holds its
mission-started state). Such a row did not observe the level load, so the authored 2.12 initial state
decides whether an objective was inactive then (`v212_census.inactive_at_load`).

The configuration's damage volumes follow the 2.12 script DamageVolume call
(`native-targets/v212-acquisition.json`, section `acqcfg_damage_volume`, medium confidence): half extents are
the authored scale times one half, the centre is raised along world Y by the half height, and the convex
radius is read from the engine. The Arrival collision subset is only positive evidence for the server's
upward ray; its 5 m margin is a rule we chose. The authored squad FRAGO lists are read and must be empty.

The combat metadata of a row with driven APCs needs `project-retail-combat.py --mounted-usage
ground_apc_primary` beside `hospital_primary` and `ground_escort_primary`.

## 2.12 Domination row, from census to configuration

One map's and row's catalogs, in order. Every step takes `--source-set retail-v2.12` and refuses a v1.0
identity. Both faction rows of a map join identically, so one row's census layers bind the map's objective
catalog, mission start and Sim schedule.

1. Per map: `project-retail-domination-initial-objectives.py`, `-triggers.py`, `-gameplay-objectives.py`,
   then `project-retail-objective-rewards.py` and `project-retail-frago-rules.py`;
   `project-retail-v212-domination-sim-schedule.py`. A census that only names the objective family
   (`class: objective`) leaves the authored 2.12 class standing.
2. `build-retail-spawn-catalog.py --pool-bindings --objective-catalog` (the finished one: the row then says it
   has its objective runtime), `add-spawn-facing.py`, `project-retail-domination-lalo.py`.
3. `project-retail-domination-hospitals.py`: allocation, promoted spawn catalog and placements.
4. `project-retail-v212-ground-sources.py bind`, `project-retail-v212-ground-exits.py bind-domination`, then
   `project-retail-domination-ground.py --enable-apc-driver`: it opens the APC points, so its spawn output is
   the row's final catalog.
5. Step 3 again on that final catalog, without `--qualified-spawn-output`: the placements then name it.
   The allocation does not change.
6. On the final catalog: `project-retail-domination-fsp.py`, `-round.py`,
   `project-retail-character-damage-rules.py`, static supply, `project-retail-domination-helo.py`
   (`--mode aircraft-links`, then the fleet).
7. Over all six rows: `project-retail-apc-turrets.py`, `project-retail-domination-ground-lifecycle.py`,
   `project-retail-hospital-turrets.py` and `-rockets.py` `--stage bind`.
8. `project-retail-acquisition-projectile-contacts.py --mode domination`, once per scope: without
   `--helo-models` it writes no Helo rows, as a configuration without helicopters needs.
9. `project-retail-v212-domination-config.py`: the row's configuration and the three documents only it
   needs.

Optional last step, for Domination and Acquisition alike:
[truck crews](#212-truck-crews).

`project-retail-v212-domination-config.py` writes the qualified poses (authored root poses; trigger volume
centres in the census's trigger order), the initial squad assignments (the authored platoons, whose slots
must be the census's; the initial manual tag is the engine's, `native-targets/v212-domination-config.json`),
the initial collision filters (the pairs of the 2.12 filter rows) and the configuration, whose member paths
are `resources/<sha256>.json`. The members must name each other. With `--helo-fleet`, `--helo-models`,
`--helo-paths`, `--helo-damage` and an operator `--helo-random-seed` it takes the
`core_with_helo_insertion` scope, else `core_without_helo_insertion`. Everything but the contacts and the
`helo` block is the same in both, so one bundle can hold a match-profile registry for each.
`--infantry-rockets` (`project-retail-infantry-rockets.py`) makes the players' own launchers work: without it a
rocket hurts nobody.

The profile row itself also needs the 2.12 filter rows as `collision_filter_rows`. The three Domination worlds hold
invisible barriers on layers 11 (vehicles only), 29 (characters and vehicles) and 31. Bullets and blasts pass all three;
without the rows, bot sight and the shots and blasts the server traces stop at them (see [extraction.md](extraction.md)).

#### 2.12 truck crews

`project-retail-v212-truck-seats.py --source-set retail-v2.12` lets the defenders use the trucks of
their motor pools (spawn type 7). It works on finished rows; rows without it keep trucks nobody can enter.

1. `ground`, per row: `--spawn-catalog`, `--ground-catalog`, `--exits` (the full output of
   `project-retail-v212-ground-exits.py project`), `--game-archive`, `--elf`. Every truck gets driver
   seat 0, the authored passenger seats and capacity, exits and seat visibility. A seat that authors no
   visibility takes the default the 2.12 engine itself sets. The number authored as the truck's top speed
   becomes the server's own limit on the driver's reported speed, in m/s; the unit of the authored number
   is unconfirmed.
2. `turrets`, over the six rows of one mode: the roof guns (seat 1), as
   `mag_domination_truck_turrets_v1` or `mag_acquisition_truck_turrets_v1`. Name the file as
   `truck_turrets` in each row's configuration (Domination: in its `core`).
3. `rebind`, per rules file: the APC and Escort gunner rules and the Domination ground lifecycle name the
   digests of the ground catalogs, which step 1 changed. It refuses catalogs that differ in anything but
   their trucks. Renew the configuration's `ground_lifecycle_sha256` too.

The guns are the Escorts'. A Domination combat document needs their rows: add
`--mounted-usage ground_escort_primary` to `project-retail-combat.py`.

## 2.12 Interdiction APC insertions, from the ground sources to the profile rules

Every squad's first Interdiction spawn is an authored APC. `project-retail-interdiction-ground.py` turns a finished
spawn catalog that offers only the on-foot alternates into one with those APCs. The worker keeps them off until a
profile names the products ([interdiction-gameplay.md](interdiction-gameplay.md), "Vehicles").

1. `project-retail-v212-ground-sources.py authored` with the three Interdiction levels among its maps,
   `v212_vehicle_slots.py` per level (our server's vehicle numbers), `project-retail-v212-ground-exits.py`: the APC
   points, their chassis and qualified exits.
2. `project-retail-interdiction-ground.py vehicles`, per profile, with the profile's census spawn layer: the spawn and
   ground catalogs. It refuses an APC that does not stand on the static floor and a squad without one.
3. `project-retail-ground-damage.py --mode interdiction` per map (Interdiction's own friendly-fire factor), then
   `... turrets` over all profiles with the unbound output of `project-retail-apc-turrets.py`.
4. `project-retail-domination-ground-lifecycle.py --bodies-output`, then `... config` per profile: the
   `mag_interdiction_ground_v1` rules. The members keep their file names, so put them beside the configuration under
   the names they were given.
5. The products that name the spawn catalog again on the new one: character damage rules, bot resupply and its
   approach policy, human static supply.

The combat metadata needs `project-retail-combat.py --mounted-usage ground_apc_primary`, and the worker
`--dynamic-bodies` and one `--static-partition` per map. Bots cannot use the APC points, so their populations keep the
on-foot alternates.

## 2.12 dynamic bodies

```sh
python3 tools/extraction/project-retail-dynamic-bodies.py --source-set retail-v2.12 --elf ENGINE \
  --native-witnesses WITNESSES --game-archive GAME_OVERLAY --main-archive MAIN_OVERLAY \
  --output DYNAMIC_BODIES --sources-output BODY_SOURCES
```

Writes the worker's `--dynamic-bodies` catalog (`mag_dynamic_bodies`, schema 1) from 2.12 inputs
only; no census is needed. Character capsule, layers (live, dead, respawn), ground chassis and
wheel layers, hull and wheel convex radii, the convex-hull construction selector, the hulk and
mine layers and the engine's old vehicle type alias (resolved to Truck before the registry lookup)
are the `bodies_*` witness sections of `native-targets/v212-wave3-ground-bodies.json`, re-read
from the engine. The registry APC, Escort and Truck variants give a chassis hull (every vertex of
the one collision tag 0/9 pack of their physics resource in the main archive overlay; copies in
several blocks must agree) and a wheel box (`WheelPhantomRadiusDimensions`, `WheelPhantomOffset`);
hulk templates take the `DestroyedHulk` stem, as the ground lifecycle does, and each runtime
binding names its variant's hulk (`hulk_template`); mines are the projectile ammo entries with a
mine persistence, except EMP mines (explosion strategy `kWepExplosionStrategyShock`, listed in
the source document's `excluded_mines`; EMP is out of scope). The worker checks every hulk an
Acquisition or Domination configuration names for a ground vehicle against the binding of that
vehicle's variant (`ground_hulk_template_source_mismatch`), so a configuration that still names
a v1.0 hulk (for example `cougar_hmg_hulk`, 2.12 `cougar_hulk`) is refused at startup; v1.0
catalogs bind no hulk and keep their checks. Factions use the worker numbering (0 Valor,
1 Raven, 2 SVER). The companion source document names every member, resource, pack and copy; its
hash is `source.shape_data_sha256`, and `source.native_binding_sha256` is the witness document's.
`--source-set retail-v1.0` is refused (no v1.0 projector exists); crossed inputs name their build.

## 2.12 hospital turrets and rockets (two stages)

```sh
python3 tools/extraction/project-retail-hospital-turrets.py --source-set retail-v2.12 --stage variants \
  --elf ENGINE --game-archive GAME_OVERLAY --main-archive MAIN_OVERLAY --item-catalog ITEMS \
  --armory ARMORY --native-witnesses WITNESSES --output TURRET_VARIANTS
python3 tools/extraction/project-retail-hospital-turrets.py --source-set retail-v2.12 --stage bind \
  --mode domination|acquisition --variants TURRET_VARIANTS --structures STRUCTURES \
  --profile SPAWNS PLACEMENTS (x6) --output TURRET_RULES --proof-output TURRET_PROOF
python3 tools/extraction/project-retail-hospital-rockets.py --source-set retail-v2.12 --stage variants \
  --turret-variants TURRET_VARIANTS --item-catalog ITEMS --game-archive GAME_OVERLAY \
  --main-archive MAIN_OVERLAY --elf ENGINE --native-witnesses WITNESSES --output ROCKET_VARIANTS
python3 tools/extraction/project-retail-hospital-rockets.py --source-set retail-v2.12 --stage bind \
  --mode domination|acquisition --rocket-variants ROCKET_VARIANTS --hospital-turrets TURRET_RULES \
  --hospital-turret-proof TURRET_PROOF --output ROCKET_RULES --proof-output ROCKET_PROOF
```

The `variants` stages need no census: the three `DefensiveEmplacement` faction variants of the 2.12
registry (the IFV emplacement types beside it are listed, not projected), their properties, the
2.12 models (fallback seat, muzzle chain), wire IDs from the 2.12 Armory and the turret weapons and
rocket ballistics of the 2.12 catalog. Engine facts come from the `hosp_turret_pose`,
`hosp_turret_wire` and `rocket_launch` witness sections (`native-targets/v212-wave3-hosp.json`):
the fallback seat name, the projectile age grace, contact layer and family table, plus code
witnesses. Some are located by name inside a matched 2.12 function rather than by alignment: the
emplacement pool registration (family 14, capacity 16), the turret angle markups, the default token
override loader and the reflected `alternate_firepoint`/`use_turret_mesh` fields. Replication
layout facts not re-derived from 2.12 are listed in the proof (`not_rederived_from_2_12_engine`).

The `bind` stages take census-bound 2.12 spawn catalogs (`pool_census` qualification, 2.12 level
identities) and hospital placements, and a 2.12 structure catalog; they write the unchanged
runtime schemas. Any v1.0 identity or capture evidence in an input is refused. The v1.0 path now
takes `--source-set retail-v1.0` and is otherwise unchanged.

## 2.12 infantry and underbarrel launchers

```sh
python3 tools/extraction/project-retail-infantry-rockets.py --source-set retail-v2.12 \
  --item-catalog ITEMS --armory ARMORY --game-archive GAME_OVERLAY --elf ENGINE \
  --native-witnesses WITNESSES --output RULES [--proof-output PROOF]
python3 tools/extraction/project-retail-underbarrel-launchers.py --source-set retail-v2.12 \
  --item-catalog ITEMS --armory ARMORY --depot DEPOT --game-archive GAME_OVERLAY --elf ENGINE \
  --native-witnesses WITNESSES [--hosts stock|depot] --output RULES --proof-output PROOF
```

Infantry launchers are the Heavy launcher and HeavySight of the 2.12 Armory class default kit with an
equipped Heavy slot; the age grace and projectile facts come from the `rocket_launch` section, the
launcher code witnesses from `rocket_infantry`. 2.12 no longer grants launchers through skills (its
skill table holds modifiers): rifle underbarrel launchers and their rifles are 2.12 Supply Depot
purchases (`extract-retail-v212-depot.py`, checked against the Armory). `stock` hosts are the default
kits' Primary rifles; `depot` adds every Depot rifle whose only launcher the Depot sells (2.12: the
stock rifle and three Depot rifles per faction, `mag_retail_underbarrel_launchers_v4`, twelve
pairs), and is refused past the runtime's four variants per faction (`MAX_VARIANTS_PER_FACTION`;
the worker reads `_v1` to `_v4`, the schema naming the count per faction). The attachment slot is the
`rocket_underbarrel` section's three agreeing slot places. In the rules, the Armory stands for the
v1.0 item bindings and bootstrap and the Depot for the v1.0 skill purchases.

## 2.12 vehicle chassis bounds and hit areas

```sh
python3 tools/extraction/project-retail-hospital-rocket-ground-bounds.py --source-set retail-v2.12 \
  --ground-sources GROUND_SOURCES --game-archive GAME_OVERLAY --main-archive MAIN_OVERLAY \
  --elf ENGINE --native-witnesses WITNESSES [--hit-areas] --output CHASSIS_BOUNDS
```

Writes the cached chassis bounds of the nine 2.12 Ground variants (APC, Truck and Escort roles of
the census-free `project-retail-v212-ground-sources.py authored` document), the three Helo and the
three `DefensiveEmplacement` registry variants: each variant's `PhysicsFileName` resource in its own
render model's `main_archive` member, with the 2.12 bounds inflation (`hosp_vehicle_bounds`).
Without `--hit-areas` the rear/front thresholds stay unprojected (the wave-3 form). With it the
document (schema 2) carries the 2.12 hit-area rule (`hit_area_rule`) and each variant's
`hit_areas`; the witnesses must then hold the `w4areas_classifier` section.

### The 2.12 hit-area rule

The v1.0 classifier scaled the chassis box's z extent by one coefficient and returned six areas
(1..6). The matched 2.12 classifier (medium) was restructured; `tools/extraction/v212_hit_areas.py`
specifies it in our own words:

- The hit point is taken into the vehicle frame; the box is the cached chassis bounds widened by
  the bounds inflation on every axis.
- The outside distance is the largest, over x, y and z, of how far the point lies past the nearer
  face. Above `MaxImpactErrorDistance` (`vehicle_collision_info.lua`, 0.2) the hit is NonImpact.
- A Helo splits front, middle and rear at the box's max and min z times the Helo coefficient
  (0.33, the v1.0 value), and each band into a left (local x > 0) and a right column: FrontLeft 7,
  FrontRight 1, Left 6, Right 2, RearLeft 5, RearRight 3. A Ground vehicle splits at its own
  coefficient (0.8, new in 2.12) into Front 0, Rear 4 and, between, Left 6 or Right 2. Any other
  vehicle (the hospital emplacement) is Front 0.
- Area numbers are the authored names at the top of `vehicle_collision_info.lua`; the 2.12 ground
  damage policy authors 11 rows for them.

The engine places are `native-targets/v212-wave4-areas.json` section `w4areas_classifier`. Because
the coefficient per vehicle kind, the class predicates and the NonImpact field have no v1.0
instruction to align, they are `v212_references`: a 2.12 role (`after_predicate`, `heap_float_load`,
`registers_string`, or a v1.0-style role) that exactly one instruction of an established 2.12
scope satisfies (a matched function target, the function holding a named string, or a virtual slot
of a class named by its run-time type name), or `virtual_const`, the constant a class's vtable slot
returns, found through the 2.12 run-time type names (`N7zEntity14SimHeloVehicleE`,
`N7zEntity16SimGroundVehicleE`, `N7zEntity23SimDefensiveEmplacementE`). A role place takes its
scope's confidence, capped at high; a virtual-slot scope is at most medium.

### 2.12 area catalogs

```sh
python3 tools/extraction/project-retail-hospital-blast-areas.py --source-set retail-v2.12 --elf ENGINE \
  --game-archive GAME_OVERLAY --native-witnesses WITNESSES --chassis-bounds CHASSIS_BOUNDS \
  --hospital-collision HOSPITAL_HULKS --output BLAST_AREAS --proof-output BLAST_PROOF
python3 tools/extraction/project-retail-hospital-rocket-helo-areas.py --source-set retail-v2.12 --elf ENGINE \
  --game-archive GAME_OVERLAY --native-witnesses WITNESSES --chassis-bounds CHASSIS_BOUNDS \
  --helo-models HELO_MODELS --helo-damage HELO_DAMAGE --output HELO_AREAS --proof-output HELO_PROOF
python3 tools/extraction/project-retail-acquisition-frag-ground-areas.py --source-set retail-v2.12 \
  --mode acquisition|domination --elf ENGINE --game-archive GAME_OVERLAY --native-witnesses WITNESSES \
  --chassis-bounds CHASSIS_BOUNDS --dynamic-catalog DYNAMIC_BODIES --dynamic-sources BODY_SOURCES \
  --output FRAG_AREAS --proof-output OVERLAP_ROOTS
```

Each takes the hit-area chassis bounds, re-derives the rule from the witnesses and the game archive
and every row's areas from its cached bounds, and writes a `_v2` schema
(`mag_domination_hospital_blast_areas_v2`, `mag_domination_hospital_rocket_helo_areas_v2`,
`mag_<mode>_frag_ground_areas_v2`) with `hit_area_rule` and per-variant `hit_areas` (`class`, box,
thresholds or null, `bands` of [left, right] areas, NonImpact area and distance). Blast areas bind
each hospital to the operational body of the 2.12 hospital hulk document; Helo areas to the 2.12
Helo models (and damage naming them); frag areas to the 2.12 dynamic body templates (runtime
binding, `chassis` hull and `wheel` box on the witnessed `bodies_ground` layer, the chassis pack of
the body sources). The frag overlap-roots proof replaces the v1.0 wheel overlap proof and lists
what it does not re-derive (the v1.0 reading that a frag overlap tests both roots).
2.12 guided launchers are projected separately (see "2.12 guided launchers (Supply Depot)").

### Worker 2.12 hit areas

The worker (`gameplay/src/vehicle_hit_areas.rs`) selects the 2.12 path by schema; `_v1` inputs keep
their v1.0 results and errors. It reads `mag_domination_hospital_blast_areas_v2` (class `other`),
`mag_domination_hospital_rocket_helo_areas_v2` (`helo`, Domination rocket and frag Helo areas) and
`mag_<mode>_frag_ground_areas_v2` (`ground`, the overlap-roots proof in place of the v1.0 wheel
overlap proof). For hospital rocket Ground areas there is no separate 2.12 catalog: the worker reads
the Ground rows (APC 3, Truck 7) of the chassis bounds document itself (`core.hospital_rocket_ground`
names the `--hit-areas` output, read up to 128 KiB) and re-derives each box from the cached chassis
bounds and inflation. That document names no dynamic catalog or ground damage policy, so on 2.12
the templates are checked by name against the dynamic runtime bindings and the policy binding is
the 11-row table width (below). Every `_v2` input must name the 2.12 engine and archives and the
`retail-v2.12` source set, and carry a rule that matches the specification: the authored area
numbers, NonImpact 10, the Helo and Ground band areas and the other-vehicle area. Each variant's
thresholds must equal its box's z extent times its class coefficient.

A classified area keeps its rule. A v1.0 area (1 to 6) indexes only a 16-row damage table and a
2.12 area (0 to 7 or 10) only an 11-row one: the ground damage policy, or the structure catalog's
vehicle body table for hospitals and Helos. A mixed pair is refused. The v1.0 fixed placement
counts (16 Domination Ground vehicles, the Acquisition roster) are not required on 2.12, where the
census-bound ground sources decide them. The vehicle must still bind to a variant of its role.

Damage (2.12 engine, section `w4whit_debris_damage` of `native-targets/v212-wave4-whit.json`):
the 2.12 blast damage function calls the classifier once per vehicle. A NonImpact hit keeps the
radius falloff. A direct hit (areas 0 to 7) takes the unscaled damage. v1.0 scaled every area.
Both still skip a vehicle whose falloff is not above zero. 2.12 also multiplies vehicle damage by
one plus a field of the first seated occupant unless a projectile config field is 2 or 3. That
step is not modelled, because neither field is identified yet.

### 2.12 hospital hulks

```sh
python3 tools/extraction/project-retail-hospital-hulks.py --source-set retail-v2.12 --elf ENGINE \
  --game-archive GAME_OVERLAY --main-archive MAIN_OVERLAY --native-witnesses WITNESSES \
  --structures STRUCTURES --output HOSPITAL_HULKS
```

Writes `mag_private_retail_hospital_hulks_v1` (the worker's `core.hospital_hulks`, also the
Domination projectile contacts' `--hospital-hulks`) from 2.12 inputs: per faction the
`DestroyedHulkPhysicsModel` tag 9 body in the `DestroyedHulk` model's `main_archive` member, the
variant's destruction blast (`DestroyDamageValue`, half and full radius, fade), and the operational
body (the variant's `PhysicsFileName` tag 9 body). Engine facts are the `w4areas_hospital_hulk`
section: the emplacement factories' destruction material penetration, the hulk construction info's
initial filter and motion type, and the hospital body builder's layer and motion type (a
virtual-slot scope). The initial turret yaw is zero because every 2.12 hospital turret authors
`YawLimits = "0 0"`: a rule we chose from 2.12 data (`engine_verified: false`), since the turret yaw
seed has no confident 2.12 counterpart. Only retail-v2.12 is projected; the v1.0 document was made
outside this repository. `structures_sha256` names the structure catalog given, which must be the
one the census-bound Domination hospital placements use.

## 2.12 guided launchers (Supply Depot)

```sh
python3 tools/extraction/project-retail-guided-launchers.py --source-set retail-v2.12 \
  --item-catalog ITEMS --armory ARMORY --depot DEPOT --game-archive GAME_OVERLAY --elf ENGINE \
  --native-witnesses WITNESSES --output RULES --proof-output PROOF
```

The witnesses must include the `w4guided_*` sections of
`native-targets/v212-wave4-guided.json` (with the base and `v212-wave3-hosp.json` targets, for
`rocket_launch` and `rocket_infantry`).

**Selection.** 2.12 grants no equipment through skills (2.12 Skill 25 is a marksman modifier), so a
guided launcher is a Supply Depot purchase. Per faction the projector takes the one Depot weapon whose
2.12 definition says `is_lock_on_rocket_launcher` (smaw, panzerfaust_3, rpg7) and its required sight
(rocket_sight, rocket_sight_panzer, rocket_sight_rpg), which must be the weapon's only attachment and a
Depot row of the same faction. Both must agree with the 2.12 Armory (wire ID, ownership bit, owned by
that faction only) and be outside the faction's default-owned bits. They fill the Heavy and HeavySight
kit slots (3 and 21 in the 2.12 Armory slot order; the faction's stock launcher fills the same Heavy
slot of a 2.12 default kit). The Depot gate (level 29, 9,500 cash, loadout cost 8 for the launcher;
level 0, free, loadout cost 0 for the sight) goes into the proof; the lobby enforces it. Ammo
(rocket_green/black/red), ballistics, steering and damage come from the 2.12 catalog, the guided range
from the 2.12 global `RocketLockOnRange`, the age grace from `rocket_launch`. The rules keep the
`mag_retail_guided_launchers_v1` schema with `acquisition: supply_depot`; in `source`, the Armory stands
for the item bindings and bootstrap and the Depot for the skill catalog. The worker then requires no
skill: Horizon checked the kit's items against the character's Depot ownership bits before the kit
reached gameplay.

**Aim anchors.** The 2.12 aim point (`w4guided_anchor.aim_point_field`, matched on its read-and-add
block, medium) adds a float field of the target's definition object to the target position's Y: field
172 (v1.0: 156). The definition base constructor (high) clears it beside `Placement_Y_Offset` (152); the
base field registration (placed by that name) registers Seats, MountPoints, DisMountPoints, Turrets,
Placement_Y_Offset and, new in 2.12, four VisRange fields, but not the anchor, so it is not authored.
The anchor is the value each class constructor finally stores there for its own object (the object it
passes to the base constructor), traced to a TOC float constant with no call or outside branch in
between: Ground −1 m (`w4guided_ground`, medium), Helo −2 m (`w4guided_helo`, medium), hospital +1 m
(`w4guided_hospital`, the allocating constructor, medium; the in-place one has only a low match and is
reported, not used). The Ground constructor also stores 0.8 at field 172 of an embedded parameter
object at +180; that is not the anchor. Later native writes are not claimed. The v1.0 motion,
ordered-motion and network receipts qualified v1.0 captures; the 2.12 path takes none, and the 2.12
client's steering and network behaviour is not re-qualified.

## 2.12 Domination Sim schedule

```sh
python3 tools/extraction/project-retail-v212-domination-sim-schedule.py --source-set retail-v2.12 \
  --retail-elf ENGINE --native-witnesses WITNESSES --metadata DOMINATION_METADATA \
  --census-objectives OBJECTIVE_LAYER --census-core CORE_LAYER --output SIM_SCHEDULE
```

Writes the worker's `sim_schedule` (`mag_domination_structural_sim_schedule_v1`) for one Domination
map and census row: `retail_elf_sha256` is the 2.12 engine, `metadata_sha256` the 2.12 Domination
metadata, `client_source_bindings_sha256` the census objective layer the row's catalog is bound by,
and `maps` holds that one map. Only retail-v2.12 has a producer (the v1.0 schedule was made outside
this repository).

- Order: the objective layer's `ordered_tokens` with `ordered_tokens_basis:
  v212_tick_walk_ascending_slot` (automatic ObjectIDs, family 13 filled from slot 0). Any other
  basis, an objective the census did not bind to slots 0..n-1 in that order, a script-created or
  dynamic objective in the walked slots, a token outside the authored 2.12 objective inventory or an
  authored objective neither ordered nor reported unbound is refused. The Domination core layer of
  the same census join must carry the same `sim_schedule.ordered_tokens`, and the layer's proof note
  must name the 2.12 update, pool-walk and allocator code the witnesses matched.
- Engine facts: the `w4simsched_*` sections of `native-targets/v212-wave4-simsched.json`, re-read from
  the 2.12 engine. `completed_predicate` is the pair of states the base objective completion
  predicate accepts; the 2.12 Sim SecureAndHold and Structural vtables (found by their run-time type
  names) must hold that predicate at the slot the base objective vtable uses. The update walk, the
  pool walk and the networked-object lookup are code witnesses; the first-free allocator's full-word
  test, slot bound and handle flag must sit in one 2.12 function and agree with the census packed-ID
  form.

Sub Pen F3c findings the joiner now handles:

- **Generic tokens.** When many entries of a family share one name token (the 36 mounted turrets,
  family 21, all `0x25ed4cb7`), they are counted (`generic_token`, slots in the notes) and never
  joined by token.
- **Level or replicated.** The object ID's 0x800000 bit says which (`source`); a client `source` tag
  must agree.
- **Spawn census fields** `active` (+124), `team` (+128), `user_class`, `category` and `fsp_enabled`
  (+125) are kept as census values and compared with the authored ones in `field_check`; they never
  replace them.
- **Startup.** An authored start the mode's scripts move to more than one state is listed in
  `conflicting_initial_states` and left out of `desired_mapping` (Acquisition activates its first
  targets); a projector that needs it refuses.

The client normaliser's `source` tag (mag-recomp #567: `level` for automatic slots, `replicated`
for creator-named ones) decides which entries the layers join; only without a tag does the joiner
read the object ID's 0x800000 bit. Replicated entries are never joined; every layer lists those of
the families it reads under `replicated_entries`. From mag-recomp #569 the joiner also reads `canonical_label` (kept with the
original as `raw_label`), per-offset timed files (top-level `offset_ms`), link targets' `source`,
`raw_mismatch` and `superseded` (both noted) and objective `triggers_error`; a turret's `parent`
reference is checked for shape only.
