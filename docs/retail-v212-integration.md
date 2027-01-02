# MAG 2.12 support

`main` is the retail 2.12 line, released as 1.0.0 and later. The `v1` branch
keeps the last v1.0 line (gameplay 0.21, Medius 0.16) and releases its patches.

2.12 is protocol 1793 and off by default. `MagProtocolVersion: 1793` selects it
in Medius (chart value `runtime.protocolVersion`), and
`MAG_GAMEPLAY_PROTOCOL_1793=1` lets a gameplay worker accept 1793 worlds (see
[Gameplay protocol selection](#gameplay-protocol-selection)). Without them a
server built from `main` serves v1.0, protocol 1740. The Helm chart has no value
for the worker's switch yet, so a 2.12 deployment adds that variable itself.

Checks, `main` images and releases are the ordinary ones; see
[releasing.md](releasing.md). Until this line became `main` it lived on the
branch `codex/retail-v2.12`, with its own `v212-` image tags and `-v212`
versions. Older documents and plans still name them.

## Current readiness and deployment handoff

The current source adds an explicitly configured protocol1793 session path for
MAPS patch completion, authentication, character slots/creation, MAS character
login/data, and the MLS protocol/keepalive/logout handshake. Each connection pins
its protocol before its initial reply. The legacy application APIs/defaults stay
unchanged. The selected IDs and changed character-field widths were checked
against the exact2.12 engine; the source includes only independently written
code and selected protocol constants, with raw analysis kept private.

Synthetic checks cover both required signed portal tickets and explicit local
development names, three empty/unlocked slots, named-slot creation, login,
record extensions, wrong IDs/profiles, truncated fields, and profile pinning
through config reload. New record extension values default to zero as explicit
local policy; their meanings and accepted native defaults remain unknown.

**This is not native-client acceptance or a gameplay activation contract.**
Queue/status/clan/party wire formats and training rewards remain unqualified under1793, and no old
codec fallback is allowed for them. The explicit bootstrap catalog profile below
supports the first authentication-only test; client boot readiness and the
deployment owner's ready handoff are still required before live acceptance.

## Authentication-only character catalogs

Protocol 1793 startup requires `MAG_CHARACTER_BOOTSTRAP_PROFILE`. The maintained
extractor reads the exact supported engine and three effective resource files:

```sh
python3 tools/extraction/extract-retail-v212-bootstrap.py \
  --engine /external/input/engine.elf \
  --headers /external/input/data_scripts_headers.zrb \
  --classes /external/input/character_class.zrb \
  --equipment /external/input/equipment_headers.zrb \
  --output-dir /external/private/new-bootstrap
```

The output directory must be new. All source SHA256 values are checked before
writing; foreign inputs and output overwrites fail. The bounded reflective
reader retains unknown layouts as opaque values, and projection rejects opaque
progression fields. No original inputs or generated catalogs belong in public
Git, CI artifacts or container layers. Public tests use invented resources.

Mount the three generated files as siblings and set absolute paths:

```text
MAG_CHARACTER_BOOTSTRAP_PROFILE=/data/retail-v212-bootstrap-profile.json
MAG_RETAIL_ARMORY_CATALOG=/data/retail-v212-bootstrap-armory.json
MAG_PROGRESSION_CATALOG=/data/retail-v212-bootstrap-progression.json
MAG_LOCAL_DME=0
```

The profile binds app 20231/protocol 1793, exact engine/resource identities and
both catalog content hashes. Startup checks the same bytes supplied to the
existing Armory/progression consumers before opening the database or listeners.
It rejects a missing profile, altered catalogs, a gameplay DME or world registry,
legacy skill/training catalogs, training-level overrides and respec overrides.
Omit `MAG_WORLD_REGISTRY`, `MAG_RETAIL_SKILL_CATALOG`,
`MAG_TRAINING_COMPLETION_CATALOG`, `MAG_TRAINING_LEVEL`,
`MAG_RESPEC_POINTS_FLOOR` and `MAG_RESPEC_FEE_CAP`. Omit
`MAG_STARTING_LEVEL` or set it to 1. Keep gameplay Deployments at zero replicas.

The selected **operator policy** starts at level 1 with zero additional skill or
leadership points, three authored starter inventories and two cleared wire
inventories per faction, update IDs 1, and ownership of the starter-item union.
There are no purchased-skill grants. Actual authored level grants still apply;
zero additional points does not mean zero total points. No old skill Tiers or
training catalog is synthesized. The private manifest retains static diagnostic
qualification and `native_acceptance: false`, including residual uncertainty
about live item vectors, native identity canonicalization and postload helpers.
These offline checks do not establish native creation/login acceptance.

The deployment owner can package only these three JSON files using the existing
private data-bundle format. Pin its archive digest, member digests and immutable
storage version alongside the image/source pins in the private rollout receipt.

The homelab chat owns the separate `mag-212` test deployment and its own storage,
private DNS, portal audience/status and network policy matching modes. Existing
accounts, services and mutable stores remain separate. Recomp owns native
launcher/engine readiness. Coordinate credentials through the existing secret
workflow, never source commits or public PR bodies.

The planned first native test uses app 20231/protocol 1793 and fresh isolated
test identity selected in private coordination. The client owner has qualified the original2.12 local-name
setter and no-ticket path. Only the mag-212 instance may use the existing explicit
`MAG_PORTAL_TICKETS=off` development-name policy for that test; preserve every
existing row and all other worlds' auth. Portal staff status/admin HMAC remains
independent. Restore required tickets once the2.12 client ticket hook is qualified.
No SVO endpoint is provisioned or inferred from the portal URL.

The deployment owner supplies exact endpoint/secret references and must await
an explicit ready handoff. Use the deployment owner's verified private host/address, with MAPS bootstrap
TCP10073 (not the internal container10471), MAS10475, MLS10478 and MPS10477;
noMAPSUDP. The initial gameplayTCP10473/UDP pool remains unqualified by login
tests. Exact addresses, storage and identity details belong in private receipts. Mode IDs and effective2.12 item/skill/world
catalogs must be verified before gameplay. The first live acceptance target is
launcher boot, character creation and login using the isolated test identity.

## Character catalogs with skills and Training

The character profile replaces the bootstrap profile when skills, respec and
Training are wanted. Its extractor reads the same engine and three resources:

```sh
python3 tools/extraction/extract-retail-v212-character.py \
  --engine /external/input/engine.elf \
  --headers /external/input/data_scripts_headers.zrb \
  --classes /external/input/character_class.zrb \
  --equipment /external/input/equipment_headers.zrb \
  --output-dir /external/private/new-character
```

It writes `retail-v212-lobby-{profile,armory,progression,skills}.json`
(manifest format `mag-retail-v212-lobby-v1`). Mount them as siblings:

```text
MAG_CHARACTER_BOOTSTRAP_PROFILE=/data/retail-v212-lobby-profile.json
MAG_RETAIL_ARMORY_CATALOG=/data/retail-v212-lobby-armory.json
MAG_PROGRESSION_CATALOG=/data/retail-v212-lobby-progression.json
MAG_TRAINING_COMPLETION_CATALOG=/data/retail-v212-lobby-progression.json
MAG_RETAIL_SKILL_CATALOG=/data/retail-v212-lobby-skills.json
MAG_LOCAL_DME=0
```

Startup selects this profile from the manifest's format, checks every catalog's
SHA256 and source identity, and then applies `MAG_STARTING_LEVEL`,
`MAG_TRAINING_LEVEL`, `MAG_RESPEC_POINTS_FLOOR` and `MAG_RESPEC_FEE_CAP` as for
1740 (each optional; the Training level must not exceed the catalog's maximum
level). `MAG_TRAINING_COMPLETION_CATALOG` is optional and must name the
progression member. `MAG_WORLD_REGISTRY` and a local DME stay refused: gameplay is
still unqualified for 1793. A bootstrap-format manifest keeps its earlier,
stricter behaviour.

- **Skills.** The 2.12 table is not the v1.0 Tiers table. Its 160 skills form
  trees: a skill names its parent skill (none for a tree root) and may name a
  prerequisite skill and a minimum level. The catalog (schema 3,
  `rules: parent-tree`) lists them by ordinal, the vector position the client
  sends as a signed 16-bit value. A purchase needs the skill to exist, be
  unowned and available to the character's faction, the parent and any
  prerequisite to be owned, the level prerequisite (when above 1) to be met and
  enough skill points; it spends the authored cost. Ordinals run 0..159 (five
  ownership words). This mirrors the 2.12 client's purchase predicate plus
  points; original server policy was not recovered.
- **Starter skill.** Ordinal 0 is free and awards the starter equipment. As in
  v1.0, the Armory grants it at creation with that equipment and the
  starter-kit items, and respec keeps it.
- **Respec.** The authored fee schedule comes from the skill table. The fee cap
  bounds it and the points floor tops up the balance, as for 1740.
- **Training.** The 2.12 engine's completion handler sets the same record flag as
  v1.0 (mask 1). The progression catalog carries that mask and the authored bonus
  experience. The authored 2.12 command-point bonus is not awarded.

The manifest keeps `native_acceptance: false` and lists these residuals.

## Training completion (protocol 1793)

`002D` keeps its ID and header-only layout. A 1740 MLS answers it with the
rewarded record. With the character profile's Training rule, a 1793 MLS rewards
it the same way, once, and answers with the rewarded record as the 1793
notification `0267`. Any other Training catalog, including a 1740 one, is not
qualified for 1793: the MLS then grants nothing and changes nothing, but answers
with the character's unchanged record as `0267` instead of staying silent. The
status is `training-not-rewarded-catalog-not-qualified-for-1793`.

## Armory, player card, nominations and respec IDs (protocol 1793)

These 1740 bodies are unchanged under 1793; only their IDs move:

| message | 1740 | 1793 |
|---|---|---|
| loadout update request/response | `021F`/`0220` | `0231`/`0232` |
| loadout delete request/response | `0221`/`0222` | `0233`/`0234` |
| player game-info request/response | `022B`/`022C` | `023F`/`0240` |
| player online request/response | `022D`/`022E` | `0241`/`0242` |
| nominations | `0243` | `025B` |
| skill respec request/response | `0254`/`0255` | `026C`/`026D` |

The 1793 game-info reply adds a third trailing byte; "not in a game" sends
all three as `FF`. The respec reply's record uses the 1793 record tail. MLS
serves these with the existing 1740 handlers. Under the bootstrap profile
respec is refused (no skill catalog); the character profile allows it. Loadout
delete is refused without a gameplay lobby's layout capability, exactly as 1740
would.

A saved nomination is answered with the character's record (`0267`), which 1740
sessions do not get. The client compares a new choice with the nominations in the
record it holds, sends nothing when they agree, and never changes that record itself.
Without the answer a player who withdraws and volunteers again stays withdrawn.
The client's own nominations result (`025C`) changes no record, so it is not sent.

## Optional incoming payload capture

`MAG_V212_PAYLOAD_CAPTURE_DIR=<dir>` records the client messages that sessions
pinned to app 20231/protocol 1793 receive on MAPS, MAS and MLS. Unset or empty
leaves it off: nothing is written and each message costs one null check. Other
profiles are never recorded, even when the variable is set.

Each process appends JSON Lines to `<dir>/v212-capture-<maps|mas|mls>-<UTC date>.jsonl`.
A line has `ts`, `role`, `session` (the server's channel ID, never an account
name), `msg` (wire ID), `length`, `hex` (the full payload), and the session
`state` and `replies` after handling when they are known. MLS messages routed to
the gameplay lobby (party, status, queue join/cancel) are written with state
`gameplay-routed` and no reply count.

Redaction:

- `0x0036` (NP ticket) and `0x0030` (account login, which carries the common RSA
  header and the DNAS signature) are written as `length` and `"redacted": true`
  only. Any payload that parses as a ticket or login request is redacted too.
- Many client messages start with sixteen RSA words. When those 64 bytes are
  not all zero they are written as zeros and the line has `"header_masked": true`;
  this applies to unknown message types as well.
- Names and other fields in remaining payloads are kept.

Each file stops at 64 MiB with one warning. Any IO error logs one warning and
disables the capture for the process; it never fails a request. The 2.12
no-reply log line also redacts `0x0036` and `0x0030` under protocol 1793.
Capture files are private runtime data: keep them on private storage and never
commit them.

## Gameplay protocol selection

The gameplay worker selects its wire profile by application **and protocol**.
2.12 keeps application 20231 but renumbers and reshapes most gameplay
messages, and many v1.0 numbers name a different 2.12 message (v1.0 `0x0217`
DisMountSeat is 2.12 TaggedObject), so a 2.12 client decoded with the v1.0
table would be misread rather than rejected.

- `configure_match` accepts an optional `protocol`. Omitted, it means the
  application's legacy protocol (1725 prototype, 1740 retail v1.0), so existing
  bridges and v1.0 behaviour are unchanged. `protocol: 1793` is refused with
  `gameplay_protocol_1793_unsupported`; any other mismatch is refused with
  `unsupported_gameplay_protocol`. Each refusal is logged as
  `gameplay_protocol_refused`.
- A client whose ProtocolInfo (`0x0002`, the same layout in every retail
  protocol) names a protocol other than its profile's is refused with
  `client_protocol_refused` and logged once as `client_protocol_refused` with
  the reported and expected protocols. Every later event from that reservation
  is refused without being decoded.

Without the opt-in below, 1793 stays refused exactly as described here.

### Live 1793 worlds (opt-in)

A worker started with `MAG_GAMEPLAY_PROTOCOL_1793=1` accepts a
`configure_match` with application 20231 and `protocol: 1793`. That world runs
the unchanged v1.0 retail engine behind a boundary transcoder
(`gameplay/src/protocol_v212/live.rs`): every client event is rewritten to its
v1.0 form before the engine decodes or records it, and every engine message is
rewritten to its 2.12 form before it leaves the worker (event replies and world
frames alike). A 1740 world on the same worker, and every worker without the
switch, never reach the transcoder, so v1.0 bytes are unchanged. The world's
ProtocolInfo check then expects 1793, and a 1740 client is refused.

`match_configured` records `protocol` and `v212_squad_entries` for a 1793
world only. The worker logs
`protocol_1793_enabled` at startup when the switch is set.

- **Client to engine.** Message IDs come from the 2.12 table. Packed handles in
  Hit, Repair, Mount/Dismount, `03EA`, TaggedObject, Resupply, Heal,
  Resuscitate, FireGrenade, rocket lock and command ability bodies move back
  to v1.0 numbering, and a command ability's own number to the engine's; a handle to a Deployable, Turret or GroundDrone is
  refused, except that a Repair or Hit aimed at a Turret goes to its parent
  vehicle (see the ground vehicles below). The optional [guided launcher](guided-launcher-runtime.md#retail-212-turret-lock)
  admits a gear-3 launch with an unrepresentable target as logged
  unguided fire. The shooter still has to resolve. Both aim and launch use
  the mapped family 14 parent for a defensive emplacement.
  Two entity families past the
  replication types were renumbered too and move back the same way: spawn
  points (2.12 family 39, v1.0 35) and static supply providers (2.12 45,
  v1.0 42), so a Resupply target reaches the engine as `0x2A80_0000 | slot`.
  A 2.12 handle whose family is 35 or 42 names some other 2.12 entity and is
  refused (`v212_handle_family_without_v1`); other families pass unchanged.
  The engine and its catalogs keep the v1.0 family numbers. The claim is rewritten to the v1.0 layout with a zero local IP, so
  the voice flag and the console OpenPSID are dropped before anything can
  decode or record them. Repair's two vectors are dropped. Client
  ObjectUpdates (Character owner fields, projectiles 17..20) are transcoded
  field by field, and the 2.12-only Character bool (15) is stripped. A valid
  2.12 message with no v1.0 counterpart (the platoon frago, unknown numbers) is
  answered with success and recorded once per number and reason by length
  only (`v212_transcode_note`); an invalid one is refused with its reason.
- **Engine to client.** GameInfo `0005` becomes GameInfo `020C` (team 0 the
  attacking faction, team 1 the defending one, team 2 absent) followed by
  ClientReservationResponse `0005` with the claimant's client index. Its game
  type is renumbered to the 2.12 enum: Sabotage stays 0, Acquisition 1 → 2
  (GameType128), Domination 2 → 4 (GameType256), Suppression 3 → 5
  (GameTypeFactionExercise).
  ScoreChange and EndOfGame widen the team to 2 bits, CharacterStats gets its
  trailing bit as 0, `03EA` handles are renumbered, CorrectionAck object types
  and field indices are renumbered (an item for a field the other build lacks
  is dropped). A message with no 2.12 form is dropped and noted.
- **ObjectUpdate bodies** (`protocol_v212/live_objects.rs`) are transcoded
  from a table of the field codecs the engine writes: Character 22 → 23
  fields with the 2-bit team, GameState 10 → 12, Squad 26 → 28 plus the
  configured entries, Objective under its new number with the 2.12
  StateActor (field 2: state u8, change time u32, actor u16, then two u8
  members new in 2.12, the owner and controller teams; 64 bits instead of
  48), and Projectile, Mine
  and DmgVolume under their new numbers. Handles inside fields (the squad tag,
  damage attacker and source, ability targets, projectile shooter) are
  renumbered. Platoon and Company carry the ability state of worlds with 2.12
  ability rules ("Squad, Platoon and Company layouts" below), vehicles and
  emplacements have their own section, and AiSquad, Observer and the new 2.12
  types without an engine source are dropped from the update; when a dropped list sits
  in front of a list that must be transcoded, only the header goes out, with
  the same sequence, so the client sees no gap. Every drop is noted.
- **Oversized updates are split, not dropped.** 2.12 objects are wider (an
  objective StateActor gains 16 bits), so an update the engine filled near
  the 1397-byte limit can outgrow it in 2.12; the 90-objective Domination
  mission start did. Such an update is split in two at an object boundary
  (a vehicle list moves whole), again until every part fits, and noted
  `v212_update_split`. The parts take consecutive 2.12 sequences and every
  later update to that client moves up by the extra parts; the client's NAKs
  and CorrectionAck server sequences are mapped back to the engine's, and a
  resent update keeps its numbers. Until a client's first split the mapping
  is the identity, so nothing else changes.

One assumption is explicit configuration:

| Variable | Default | Meaning |
|---|---|---|
| `MAG_GAMEPLAY_V212_SQUAD_ENTRIES` | `1` | The (signed char, u16) "spawnMembers" pairs at the end of a 2.12 Squad. 2.12 always has exactly one (30 fields, v1.0 fields 24 and 25), confirmed by a native join where 0 hung the client; this only overrides it (0-16). |

**CharacterStats (`0215`).** 2.12 renumbered the stat IDs: only None,
TotalExperience and BattleExperience keep their v1.0 numbers. It inserted
BattleExperienceRaw (3), AutoMatchBonus (8), HappyHourBonus (12),
TotalAwardedCash (13), EnemyVehicleAssists (23) and EnemyTurretAssists (26) and
appended IDs from 127, so v1.0 IDs 3-6 move up by 1, 7-9 by 2, 0x0A-0x12 by 4,
0x13-0x14 by 5 and 0x15-0x78 by 6 (Deaths 0x0C becomes 0x10). v1.0 IDs above
0x78 have no 2.12 number and are dropped (noted `v212_stat_without_212_id`).
The trailing bit selects how the client applies the values: clear updates the
scoreboard row (TotalExperience, BattleExperience, kills, assists, deaths,
streak); set stores every ID into the local player's full stat sheet, which
the results screens read. A recipient's own StatUpdate that comes last before
CharacterStatsComplete (`0216`) in a reply is its end-of-game sheet: it goes
out twice, first with the bit clear (its scoreboard row, read by the squad
stats and MVP views) and then with the bit set; every other one keeps the bit
clear. Every row and sheet also carries BattleExperienceRaw (3), new in 2.12,
equal to BattleExperience: the engine keeps no pre-bonus XP. TotalExperience (1) is the character's post-award career
total from its reservation snapshot, and only that; it is omitted when the
reservation has no progression.

**Holding gameplay messages.** The 2.12 client builds its replication pools
lazily after GameInfo, and an ObjectUpdate that arrives before they exist hangs
it in its loading screen. It sends EnterGame only once it holds GameState #0.
So every gameplay message for a 1793 recipient is held, in order; after the
delay from the first held message, one update carrying only GameState #0,
with every one of its 12 fields present (the values the engine last set, else
active 1 and zero) under the sequence of the latest update that changed it, is
sent; the client's
EnterGame releases the rest. A long queue drains within the bridge's reply
bounds (at most 112 held messages and 20,000 bytes per reply) over the next
replies and world frames. The DME-level messages (ProtocolInfo, TimeResponse,
GameInfo, ClientReservationResponse, PluginId) are never held. Each step is
recorded as `v212_snapshot_stage` (`gamestate_sent` or `released`, with its
trigger and the queue length).

| Variable | Default | Meaning |
|---|---|---|
| `MAG_GAMEPLAY_V212_SNAPSHOT_HOLD` | `gamestate-then-enter` | `delay-all` releases everything after the delay instead; `off` sends at once (the v1.0 timing). |
| `MAG_GAMEPLAY_V212_SNAPSHOT_DELAY_MS` | `1500` | The delay, 0-120000 ms. |
| `MAG_GAMEPLAY_V212_GAMESTATE_FLAGS` | unset | A u8 (decimal or `0x..`) sent as the flags byte (index 11) in that GameState update. The v1.0 engine never sets its flags byte. |

The `gamestate_sent` stage records the field values sent (`game_state_fields`,
hex, `null` for defaults) and the flags override.

2.12 builds no client pool for types 0, 6 (DynamicSupplyPoint), 7, 15, 16 or
22, so no update for them is ever sent.

Two diagnostic switches help bisect a native join:

| Variable | Default | Meaning |
|---|---|---|
| `MAG_GAMEPLAY_V212_SNAPSHOT_TYPES` | all | The object types ObjectUpdates may carry, as names (`character`, `mine`, `dmgvolume`, `dsp`, `gamestate`, `squad`, `objective`, `projectile`) or 2.12 numbers, separated by `,` or `+`. Other lists are parsed past, dropped and noted as `v212_type_filtered`; an update left empty keeps its sequence. |
| `MAG_GAMEPLAY_V212_HEXDUMP` | `0` | `1` records each transcoded outbound ObjectUpdate, CharacterStats, CharacterStatsComplete and ClockEndGameTime as `op: v212_update_hex` (the bytes sent). Client messages and the claim are never dumped. |

Both are recorded in `match_configured` and `protocol_1793_enabled`. Two
finer switches go with them:

| Variable | Default | Meaning |
|---|---|---|
| `MAG_GAMEPLAY_V212_FIELDS` | all | `type:field,...;type:...` with type names or 2.12 numbers and 2.12 field indices. A changed field not listed for its type goes out unchanged (noted `v212_field_filtered`); unlisted types keep every field. For projectiles (17–20), allowing state (3) while excluding position (5) refuses startup with `v212_projectile_state_requires_position`. Keep field 2 for [launcher impact timing](infantry-rocket-runtime.md#remote-impacts-on-212). |
| `MAG_GAMEPLAY_V212_OBJECTIVE_STATES` | identity | `v1=v212` pairs (u8) renumbering the objective StateActor state, in case 2.12 renumbered its states. |
| `MAG_GAMEPLAY_V212_ROUND_SECONDS` | `1200` | After GameInfo, 1793 clients get ClockEndGameTime (`020E`: one u32, the round's end in server-clock ms) at the match start plus this many seconds, for the HUD's countdown (0-86400; 0 sends none in any mode). Escalation and Interdiction, whose rounds end on a clock, ignore the number: their clients get the end their rules' `clock_ms` gives, with GameInfo and once more when the round starts (see [the match clock](escalation-gameplay.md#the-match-clock)). It is a gameplay message, so the snapshot hold holds it. EndOfGame (`020D`) stays the real round end only. |
| `MAG_GAMEPLAY_V212_STATEACTOR_EXTRA` | unset | Overrides, as `<owner>,<controller>`, the two team indices 2.12 appends to every objective's StateActor (numbers, or `attacker` = team 0 / `defender` = team 1). By default the owner is the objective catalog's owning team and the controller is the owner, or the attacking team while the objective is Activated, Deactivating, Completed or Retaking. Domination uses the same rule: a capture-specific order (the acting team first) flipped the sides on live 2.12 clients. |
| `MAG_GAMEPLAY_V212_ESC_HELD_STATE` | `1` | Escalation: the StateActor state of a capture point its team holds after capturing it. `1` sends Deactivated, which the 2.12 minimap colours by owner (Ally for the holder's team, Enemy for the others); `7` sends Completed, the earlier behaviour, which the minimap inverts (the Sabotage "taken from its owner" meaning). A hold after a defence and D opened for its holder are Deactivated either way. Escalation never sends Repairing (5) or, by default, Completed (7) for A-D: a capture in progress is Activating (2), then Activated (3), and Deactivating (4) while another team stops it, with the acting character as actor, the pre-capture holder (or none) as owner and no controller. Its completion goes out as two updates, 3 already owned by the new holder and then the held state, so the client's "Secured X" banner sees the new owner. Locked A-D send field 6 = 0. See [the Escalation wire mapping](escalation-gameplay.md#212-wire-mapping). `match_configured` carries `v212_esc_held_state`. |
| `MAG_GAMEPLAY_V212_DEFER_TYPES` | none | Object types (names or 2.12 numbers) whose updates wait until the client sends EnterGame, whatever the snapshot hold does. A mixed update is split: the rest goes as usual, the deferred part (same sequence) after EnterGame. Recorded as `v212_snapshot_stage` `deferred_released`. |
| `MAG_GAMEPLAY_V212_DROP_MESSAGES` | none | Up to 8 hex 2.12 message IDs (for example `0215`) that are never sent (noted `v212_message_dropped_by_config`). |

`MAG_GAMEPLAY_V212_SQUAD_INDEX_MAP` and `MAG_GAMEPLAY_V212_OBJECTIVE_INDEX_MAP`
take `v1=v212` index pairs (for example `0=12,1=13`) for a 2.12 level that
registers squads or objectives under other indices. They apply to object list
indices, packed handles in fields and message bodies, CharacterInfo's squad,
the squad's objective field, ability squad indices, ChangePlayerSquad,
CommandAbility and CorrectionAck items. Unlisted indices are unchanged; both
sides of a list must be unique. The Sabotage Cosmodrome level authors no
objective IDs, and its objective and squad order matches v1.0, so no remap is
needed there.

Platoon and Company are sent only by worlds with 2.12 ability rules; the engine
makes no such object otherwise.

**Vehicles, emplacements and turrets.** 2.12 moves every vehicle's turrets
into separate Turret (21) objects that the parent references by slot index, so
the engine's v1.0 ground vehicle (1), helo (2) and defensive emplacement (13)
lists have no 2.12 form yet. They are parsed with the engine's v1.0 field
lists (the 25 shared vehicle fields; ground vehicles add position, rotation,
brake, throttle and smoke, helos add path time and flight state) and dropped,
noted `v212_vehicle_dropped`. The other lists in the same update still go out.
A vehicle list setting a field the engine never writes still refuses the
update (`v212_unknown_field_codec`, header only). GroundDrone (22) has no 2.12
client pool, so a drone is never sent. The Sabotage maps author no vehicle,
emplacement or turret spawn points in either build.

Each vehicle family is switched on separately, so a client hang can be bisected
to one of them:

| Variable | Default | Meaning |
|---|---|---|
| `MAG_GAMEPLAY_V212_VEHICLES` | none | `,`-separated families sent to 1793 clients: `emplacement`, `turret`, `ground`, `helo`. A family that is off is dropped as above. `turret` applies to the turrets of a family that is on. A life selected at a hospital (with `emplacement` off) or at a vehicle passenger point (with `ground` off) starts on foot at the squad's alternate insertion instead (`spawn_fallback` reason `v212_hospital_not_sent` / `v212_ground_vehicle_not_sent`; a helicopter point with `helo` off: `v212_helo_not_sent`): the client never received that mount and would get a life it cannot show. In Domination, a ground vehicle that is not sent (`ground` off, or left out by `MAG_GAMEPLAY_V212_GROUND_ONLY`) still runs its motor-pool cycle and waves on the server, but has no collision body, so blasts and projectiles pass it, and its destruction (`domination_unsent_ground_blast_skipped`) or respawn never hurts or moves a character. |
| `MAG_GAMEPLAY_V212_EMPLACEMENT_INDEX_MAP` | identity | `v1=v212` index pairs for defensive emplacements, both 0-15 (anything else refuses startup). The server chooses the index: the 2.12 client takes any free one and binds the emplacement by its spawn point field, so no map is needed. List indices, packed emplacement handles (damage sources, seats) and CorrectionAck items follow the map. An emplacement whose own index is another pair's target is not sent (`v212_vehicle_index_taken`). |
| `MAG_GAMEPLAY_V212_EMPLACEMENT_ONLY` | unset | Test aid: `<v1 index>:<2.12 index>` (both 0-15) sends that one emplacement, at that 2.12 index, and drops every other (`v212_emplacement_filtered`). The 2.12 client binds an emplacement to its hospital by spawn point (field 12), not by index. |
| `MAG_GAMEPLAY_V212_TURRET_CREATE_FIRST` | on with `turret` | By default, the Turrets an update creates go out in an update of their own, ahead of the update that creates their parent with its `turret_N` (`v212_turret_created_first`). That update has the same header and only the Turret list: active, owner 0x105, `turret_owner`, inventory. `0` restores the single update. The 2.12 client decodes an update's lists in ascending type order. An emplacement (14) created in the same update as its Turret (21) therefore names a Turret that does not exist yet, and the seat's turret kit is never attached. Live (2026-11-30), only the separate order gave the gunner its tracers, heat bar and hits, and gave other clients the turret's rotation, fire and kills. |
| `MAG_GAMEPLAY_V212_GROUND_ONLY` | unset | Test aid: `<v1 index>` (0-31) sends that one ground vehicle and its Turrets and drops every other (`v212_ground_filtered`), to bisect a client hang on the ground list. The vehicle keeps its index, so its seats, handles, driver reports and Turret slots need no remap. A life whose spawn would seat it in another vehicle starts on foot (`spawn_fallback` reason `v212_ground_vehicle_not_sent`). |
| `MAG_GAMEPLAY_V212_GROUND_THROTTLE` | `1` | Fallback: `0` strips the GroundVehicle throttle (2.12 f19, v1.0 28) in both directions (`v212_ground_throttle_stripped`). The width is one constant, `GROUND_THROTTLE_BITS` in `live_vehicles.rs` (10, client-confirmed); stripping cannot fix a wrong width in client reports, only the constant can. |
| `MAG_GAMEPLAY_V212_GROUND_CREATE_FIELDS` | unset | Test aid: `f<n>=<value>,...` (decimal or `0x` hex) fills 2.12 GroundVehicle fields the engine leaves out of a creation: f2 (update rate), f6–f9 (turret_N), f11–f15 (team, spawn point, overheat, rocket lock, timed flag), each within its width. For example `f2=0,f7=0xffff,f13=0,f14=0,f15=0`. A field the engine sends keeps its value; updates that are no creation get nothing. With f2, no `MAG_GAMEPLAY_V212_VEHICLE_FOLLOW_MS` is sent. Recorded as `v212_ground_create_fields`. |
| `MAG_GAMEPLAY_V212_VEHICLE_FOLLOW_MS` | `150` | How long, in ms, the client of a player aboard a ground vehicle takes to follow each position the server sends of it (GroundVehicle f2, update rate). It gets the value in an update of its own right behind the one that seats its player, in any seat, and 0 (the client's own default, 50 ms) behind the one that ends it. Only that client gets it: a longer interval shows the vehicle further behind (at 9 m/s about 2.6 m instead of 1.5 m, calculated), and the server judges rockets, and whom a bot's vehicle runs over, by where the vehicle really is. Why: the vehicle rolls on for about 0.28 s after its last position instead of about 0.17 s (calculated), so that it is still moving on that screen when the pause of `MAG_GAMEPLAY_WHEEL_PAUSE_MS` is over. The interval does not decide whether the vehicle stands still for a new driver: 6 of the lab's 13 standstills happened at 150 ms. That the client applies a new value to a vehicle it already has is supported by the lab's data (about 90 % sure, **not certain**). `0` sends none; any other whole number up to 65535 is used; anything else refuses startup (`invalid_v212_vehicle_follow`). Sent only with `escorts` or `apcs` in `MAG_GAMEPLAY_V212_BOT_CREWS`: without them no bot drives, and every packet is as it was before. Not sent either when `MAG_GAMEPLAY_V212_GROUND_CREATE_FIELDS` names f2, which then holds for everyone. Helicopters and v1.0 have none. Recorded with these crews as `v212_vehicle_follow_ms`. |
| `MAG_GAMEPLAY_WHEEL_PAUSE_MS` | `100` | How long, in ms, a player aboard a ground vehicle waits for the wheel when a bot drives it at 1 m/s or faster. From the request on, that player's client is sent no position or rotation of this vehicle; the bot drives on, and everyone else sees it. The wheel is given on the first world tick (every 50 ms) after the pause. Why: of 39 lab takeovers at 9 m/s, the vehicle stood still on the new driver's screen in 13 of the 18 in which the client's first report as driver came at most 278 ms after the last position it was sent, and in none of the 21 in which it came after 288 ms or more. The likely reason is that a client that takes in the last position together with the wheel puts the vehicle, now its own, right onto that position. That the pause cures it is **not confirmed** in the lab yet. The wheel is given at once if the vehicle becomes slower than 1 m/s or the bot is gone, and not at all if the player leaves the seat or dies ([more](bot-crews.md#how-a-bot-drives)). `0` turns it off; at most `500`; anything else refuses startup (`invalid_wheel_pause`). Recorded with `escorts` or `apcs` as `wheel_pause_ms`; each pause is a `wheel_pause` record. |
| `MAG_GAMEPLAY_V212_GROUND_ROTATION` | `1` | Test aid: `0` leaves the rotation (2.12 f17, 44 bits as v1.0's field 26) out of every server-sent GroundVehicle (`v212_ground_rotation_stripped`), to A/B the rotation codec. |
| `MAG_GAMEPLAY_V212_DEFER_DELAY_MS` | `0` | Test aid: the `MAG_GAMEPLAY_V212_DEFER_TYPES` object types wait this many ms after EnterGame (0–120000) instead of going out once the client entered; later ones then go straight out. With `ground` (and `turret`), the GroundVehicle creates reach the client after its vehicle packs, requested at create time, are resident. Recorded as `v212_defer_delay_ms`. |
| `MAG_GAMEPLAY_V212_VEHICLE_WAVE_DEADLINES` | `1` | The next vehicle wave of a team goes out as the GameState vehicle spawn deadline (v1.0 and 2.12 field 6 + 2 × team), once per recipient and change (`team_vehicle_wave_deadlines_published`). The 2.12 client keeps one deadline per team in every mode and looks it up by the team of the vehicle: a destroyed vehicle waiting for its wave starts its respawn effect shortly before that time. Nothing found in the client makes a first spawn wait for it. Each player gets both teams' deadlines in Acquisition and Domination; Domination sends them only while the `ground` family is on. v1.0 never sent it. `0` turns it off. |
| `MAG_GAMEPLAY_V212_ORDER_HOLD_MS` | `0` (off) | `<ms>` (0–60000): a squad's next automatic (bot-led) order waits this long after the objective its current order names closes (completed or destroyed). The 2.12 client drops that objective's completion banner, XP toast and marker change when the squad's order changes in the same update; 4000 lets them show. Human leaders' own orders are unaffected. Recorded as `v212_order_hold_ms`. |
| `MAG_GAMEPLAY_V212_TEAM_DAMAGE_SCALE` | unset (mode default) | A finite scale in 0–1 for the damage a character takes from a teammate (never self-damage or enemy damage) when the world has no character-damage rules file (`docs/character-damage-rules.md`); a loaded rules file's `friendly_fire_multiplier` wins. Unset or empty keeps the mode's authored default: 0.5 in Escalation and Interdiction (`docs/escalation-gameplay.md`, `docs/interdiction-gameplay.md`), 1 elsewhere. Any other value refuses startup (`invalid_v212_team_damage_scale`). Recorded as `v212_team_damage_scale` (null when unset). |
| `MAG_GAMEPLAY_V212_BOT_CREWS` | unset (none) | `,`-separated crews bots form. `turrets`: in Domination and Acquisition, one bot of the bunker's own side walks to each working bunker turret and mans it, and gives it up to players ([bot-crews.md](bot-crews.md)). At the start of a match one for each turret starts there (`MAG_GAMEPLAY_V212_BOT_CREW_STARTS`). The bot fires it at enemies on foot. `escorts`: in Acquisition, bots crew the Escorts their side has captured and drive them along prepared roads to their delivery ([bot-crews.md](bot-crews.md#bots-crew-the-escorts-they-capture)). The bot at an Escort's gun fires it at enemies on foot. Bots walk right up to a vehicle before they are seated in it **(not confirmed)**. `apcs`: in Interdiction, the bots of a squad drive the APC they spawn at along prepared roads to the squad's post, and one fires its gun ([bot-crews.md](bot-crews.md#bots-drive-their-squads-apc)). In Domination the attackers' bots do the same, to the bunker line and then to an open objective ([bot-crews.md](bot-crews.md#in-domination)). It is accepted in every mode. `escorts` and `apcs` need `--vehicle-collision-rules` (`v212_bot_escorts_need_vehicle_collision_rules`, `v212_bot_apcs_need_vehicle_collision_rules`). Unset or empty, bots form no crews. Four more refusals stop startup: `rockets` (`v212_bot_crews_not_built`); any other name, including an empty one between commas (`unknown_v212_bot_crews`); `turrets` without both `emplacement` and `turret` in `MAG_GAMEPLAY_V212_VEHICLES`, because a client that is sent no turret could never show or take the gun (`v212_bot_crews_require_emplacement_and_turret`); and `escorts` or `apcs` without `ground` there (`v212_bot_crews_require_ground`). Recorded as `v212_bot_crews`, for example `["turrets","escorts"]`, only when set. With `escorts`, `match_configured` of an Acquisition match also has `v212_bot_escorts`: `on`, with the Escorts no prepared road takes to a delivery in `vehicles_without_route`, or `no_routes` when the profile has no `vehicle_routes`. Beside `on`, `vehicle_guns_unusable` names the Escorts, and the APCs with a gunner's seat, whose gun the loaded data cannot fire, with a `reason`, if there are any. With `apcs`, it has `v212_bot_apcs`: `on`, with the posts each APC has no prepared road to in `apcs_without_route` (`vehicle_index` and `objectives`) and unusable guns in `vehicle_guns_unusable`; `no_routes`; or `not_in_this_mode` outside Interdiction and Domination. In Domination `apcs_without_route` is a list of the APCs without any prepared road, and `apcs_without_bunker_route` of those without one to the bunker line. |
| `MAG_GAMEPLAY_V212_BOT_CREW_STARTS` | `1` | With `turrets` in `MAG_GAMEPLAY_V212_BOT_CREWS`, one bot for each bunker turret starts the match on foot beside it ([bot-crews.md](bot-crews.md#bots-that-start-the-match-at-their-gun)), and the first bots of both sides come in only once the match has started and its bunkers stand. `0` turns only that off, for measurements: bots then walk there. Any other value refuses startup (`invalid_v212_bot_crew_starts`), also without turret crews. Recorded with turret crews only, as `v212_bot_crew_starts`. |
| `MAG_GAMEPLAY_V212_BOT_APC_STARTS` | `1` | With `apcs` in `MAG_GAMEPLAY_V212_BOT_CREWS`, in Interdiction and Domination, the first bots of a squad without a player start the match on foot beside the squad's APC if that can drive off at once ([bot-crews.md](bot-crews.md#bots-that-start-the-match-at-their-apc)). Of a squad with players one does, and stays there to drive them ([bot-crews.md](bot-crews.md#one-stays-by-the-apc-of-a-squad-with-players)). The first bots of both sides then come in only once the match has started **(not confirmed)**. `0` turns only that off, for measurements: all start at their normal start points, and fetch the APC if the ride is worth the walk. Any other value refuses startup (`invalid_v212_bot_apc_starts`), also without APC crews. Recorded with APC crews only, as `v212_bot_apc_starts`. |
| `MAG_GAMEPLAY_V212_KILL_BOX` | `1` | A living character on foot below -300 m, or outside the 0-2048 m world square, dies by its own hand (see [Leaving the world](#leaving-the-world)). `0` turns it off; any other value refuses startup (`invalid_v212_kill_box`). Recorded as `v212_kill_box`. |
| `MAG_GAMEPLAY_V212_MAP_BORDER` | `1` | On maps whose profile has a `map_border`, a living player on foot outside its own team's border dies by its own hand (see [Crossing the map border](#crossing-the-map-border)). `all` judges bots too, `0` turns it off; any other value refuses startup (`invalid_v212_map_border`). Recorded as `v212_map_border`: `humans`, `humans_and_bots`, `off`, or `no_data` when the selected map has no border file. |
| `MAG_GAMEPLAY_V212_WEAPON_SCAVENGE` | `0` (off) | Players take the primary weapon of a dead enemy (see [Taking a dead character's weapon](#taking-a-dead-characters-weapon)). `prompt` only tells the other clients when a character is finally dead, so that they offer its weapon, and records their requests; `swap` also exchanges the weapons. Unset, empty or `0` is off; any other value refuses startup (`invalid_v212_weapon_scavenge`). Recorded as `v212_weapon_scavenge` (`off`, `prompt` or `swap`). |
| `MAG_GAMEPLAY_V212_TURRET_INVENTORY_SLOTS` | unset | The 2.12 client's NetTurretInventory slot count (0-8). The count is not on the wire: the client takes it from its own turret data. Unset, the inventory field is never sent (`v212_turret_inventory_dropped`). |

**Vehicle index ranges.** The 2.12 client accepts any free index the server
names for a ground vehicle (0-31), helo (0-7) or emplacement (0-15), and does
not check it: an index past the pool makes it read outside it. The worker
therefore refuses one twice. At load, the ground vehicle, helo, hospital and
turret catalogs must stay inside the pools, and so must
`MAG_GAMEPLAY_V212_EMPLACEMENT_INDEX_MAP` and the pool references of
`MAG_GAMEPLAY_V212_GROUND_CREATE_FIELDS` (`turret_N` below 72, spawn point below
128, or `0xffff`). At send, a vehicle outside its pool is left out of the update
(`v212_vehicle_index_out_of_pool`), and a handle or a seat naming one refuses the
update, header only (`v212_vehicle_handle_out_of_pool`). Turret slots are
derived from the parent's index and stay below 72; a ground vehicle's second
turret block has slots for indices 0-7 only, so at a higher index it is not sent
(`v212_turret_without_slot`; the engine writes no second block today). The
numbers themselves come from `tools/extraction/v212_vehicle_slots.py`
([native-projectors.md](native-projectors.md)).

A seated character (Character state 14) names its vehicle in the state's
three user-data bytes: object type, index and seat. The type is renumbered in
both directions (an emplacement is 13 in v1.0 and 14 in 2.12) and an
emplacement's index follows the emplacement index map, whether or not the
emplacement family is switched on. The seat messages (MountSeat `0228`,
DisMountSeat `0229`) name their vehicle as `type << 24 | index` without the
handle flag; such flagless object IDs in message bodies are renumbered and
remapped like handles (an emplacement is 14 from the client, 13 for the engine).
`MAG_GAMEPLAY_V212_SEAT_MOUNT_MESSAGES=1`
(a test aid, off by default) follows every outbound ObjectUpdate that seats a
character with a 2.12 MountSeat (`0228`: the vehicle's packed handle, the
seat, the character's packed handle), in case the 2.12 client needs the mount
event as well as the state; the engine never sends MountSeat. `flagless` sends
the vehicle as `type << 24 | index`, the form the client's own MountSeat uses.
The client keeps its own Character state: it answers a server-written state
for its own character with a refused CorrectionAck (field 4), whether that
state seats or unseats it. The server
sends no seat-type values, so 2.12's renumbered seat types (None 3 → 5) need
no change here.

With `emplacement`, a v1.0 emplacement (type 13, 25 fields) goes out as a 2.12
emplacement (type 14, 16 fields): fields 0-5 as in v1.0 (active, owner, update
rate, type token, faction and modifier, state), `turret_0..3` (6-9, Turret slot
indices), then damage, team, spawn point and overheat from internal fields
18-21. The bridge copies the [rocket warning](guided-launcher-runtime.md)
from internal field 24 to 2.12 field 14, preserving the state byte on
ground vehicles, helos and emplacements. Field 15 is a separate timed
Boolean. Every emplacement field is server-owned. Client updates naming
an emplacement are still refused.

Without `turret`, the v1.0 turret owners and turret blocks are dropped
(`v212_field_without_212_slot`) and `turret_N` keeps its constructor value.
With `turret`, each turret block becomes a Turret (21) object at a fixed slot,
`2 × v1.0 emplacement index + block` (0-31 of the client's 72), because the
transcoder keeps no state; the real server takes the first free slot, and the
client only follows the parent's `turret_N`. Block 0 is created with its
emplacement: active and owner 0x105 (the server) on the Turret, `turret_0` on
the parent. Block 1 is created only when the engine gives it a gunner or turret
fields. The parent's `turret_N` goes with the creation only, because re-sending
it resets the client's turret kit. Turret `turret_owner` (f2) is the gunner's
client index (from v1.0 6/7), or 0xffff when the turret is empty, including at
creation. It is sent whenever the engine's turret owner changes (mount, seat
change, exit). The 2.12 client gives a Turret's client-authored fields (aim,
items, u8) to its `turret_owner`, not to its owner (f1). With the parent's index
in f2, client 0 owned every hospital turret in a live test, and no other
gunner could equip or fire (2026-11-30). Other Turret fields: yaw and pitch (the
same 11 and 10 bits in both builds), inventory (re-encoded to the configured
slot count; an item past it is dropped, `v212_turret_item_dropped`) and the
primary and secondary items. The Turret's last u8 is never sent. A gunner's
2.12 Turret reports (yaw, pitch, items) go back to the engine as its v1.0
emplacement turret fields, inserted before any projectile list; their
server-owned fields (active, owner, `turret_owner`, inventory, u8) are stripped
(`v212_turret_server_field_stripped`). A slot outside 0-31 is refused. The
settings are recorded in `match_configured` (`v212_vehicles`,
`v212_turret_inventory_slots`, `v212_emplacement_only`,
`v212_emplacement_index_map`).

With `ground`, a v1.0 ground vehicle (30 fields) goes out as a 2.12
GroundVehicle (21 fields): the 16 shared fields as for emplacements, then
v1.0 fields 25-29 as 2.12 f16-f20, with the same widths in both builds
(client-confirmed, 2026-11-30):
- f16 position, 49 bits (x u16, y s17, z u16; 11 integer and 5 fraction bits);
- f17 rotation, 4 × s11 (a sign, 2 integer and 8 fraction bits);
- f18 a bool (v1.0 27, the engine's brake; 2.12 has no brake, steer or gear
  field, and the bool's 2.12 meaning is not yet named);
- f19 throttle, 10 bits (ThrottleFloatMarkup: a sign, 1 integer and 8
  fraction bits);
- f20 a bool (v1.0 29, smoke screen).

Its index is unchanged. With
`turret` too, ground block 0 becomes Turret slot `32 + index` (indices 0-31)
and block 1 slot `64 + index` (indices 0-7). A driver's 2.12 report goes back
to the engine as v1.0 fields 25-29, merged with the same vehicle's gunner
report into one row ahead of the Character list; the shared fields are
server-owned and stripped (`v212_vehicle_server_field_stripped`). With `helo`,
a v1.0 helo (27 fields) goes out as a 2.12 HeloVehicle (18 fields): the 16
shared fields, then path time and flight state from v1.0 25 and 26. Helos have
no turret slot (`v212_turret_without_slot` if the engine ever writes one), and
client helo updates stay refused. GroundDrone (22) shares the ground field
list, but the client has no pool for it, so none is ever sent.

The engine names a ground vehicle `0x0100_0000 | index`, without the handle
flag, in its repair, collision and seat checks. A 2.12 Repair target, the
vehicle of a VehicleReport (collision) and the vehicle of a MountSeat or
DisMountSeat therefore reach it in that form whether or not the client set
the flag. A Repair or Hit aimed at a Turret goes to its parent: an
emplacement's as its packed handle, a ground vehicle's (slots 32-71) as
`0x0100_0000 | index`. A seated character's user data (type 1, index, seat)
passes unchanged: the Escort's 2.12 seats equal v1.0's (driver 0, gunner 1 on
Turret `32 + index`, passengers 2-9). The APC's 2.12 seats changed (gunports 2-4,
passengers 5-15). A row whose ground catalog comes from 2.12 data already uses
them, so it needs no remap and can have an APC crew (driver 0, gunner 1; the
gunports are not admitted). A row with v1.0 ground data must keep APC crew off,
and its passengers sit in 2-9. APC crew has not been tried on a 2.12 client yet.
The motor-pool trucks have the Escort's seats and room for four; see
[motor-pool trucks](ground-vehicles.md#motor-pool-trucks-212).

#### Hospital turrets and hospital destruction

`MAG_GAMEPLAY_V212_HOSPITAL_TURRET_WRECK` is on unless set to `0`. With it on,
damage (bullets, frags, rockets, C4) can destroy only a 2.12 hospital's turret.
When damage, or the critical bleed, empties the hospital's health:
- the hospital is sent as `MAG_GAMEPLAY_V212_TURRET_WRECK_WIRE` says:
  - `operational` (default): f5 stays 2 (Operational). f10 carries the damage
    bits without the destroyed bit, with health at least 1 quarter point. The
    Turret's inventory (f5) goes out empty, so there are no weapons.
  - `destroyed`: f5 4 (Destroyed) with health 0 and the destroyed bit. The
    client shows the roof turret as a wreck, but its spawn picker greys a
    hospital whose state is not 1, 2 or 6, and its repair tool skips a
    Destroyed emplacement.
  - `destroyed-nobit`: f5 4 with health 0, without the destroyed bit.
  - Turret-object variants (untested on the client). Each is `operational`,
    plus the wreck carried by the Turret, undone by the rebuild:
    - `operational-destroyedbit` keeps the f10 destroyed bit;
    - `operational-turret-inactive` sets Turret f0 to 0;
    - `operational-turret-f8:<0-255>` sets Turret f8.
    The engine carries the Turret's active flag in the emplacement's active
    field without the type token, and the Turret's u8 in the overheat byte,
    which also still goes to the emplacement's f13.
- the turret is released (Turret f2 0xffff), and only its gunner (seat 0) is
  killed;
- the passengers stay seated and alive;
- the hospital keeps its spawn points, its passenger seats and its server
  collision. Its gunner seat is closed (`bunker_turret_destroyed`).

The engineer repair tool fixes a damaged, critical or wrecked turret per the
hospital's data. 2.12 hospitals take 40 s to repair and rebuild at 100 %. The
use that reaches full health puts the hospital back to Operational (f5 2) and
opens the gunner seat. The same update restores the Turret's inventory.
turret_owner stays 0xffff until someone mounts.

The hospital itself is destroyed only by completing its objective (the v1.0
objective cycle). That kills every occupant, withdraws its spawn points and
swaps in the hulk. On 2.12, the occupants it kills and its destroy blast are
credited to the player who completed the objective (the objective's actor),
not to the objective itself. The objective's restore brings the hospital back,
wrecked turret included. `0` restores v1.0 behaviour: damage destroys the hospital as the
objective does. `match_configured` records the setting as
`v212_hospital_turret_wreck`.

#### Hospital (bunker) boarding

A player on foot may board a hospital (bunker) near one of its authored mount
points. Each has an authored radius. The server knows the player's feet
position and accepts the request when, for at least one mount point:

- the mount point is level with the feet or at most 2.7 m above them, and the
  feet are, measured horizontally, no farther from it than its radius plus
  1.0 m, or
- the feet are above the mount point (in a jump, on a crate) and no farther from
  it than its radius, measured in a straight line.

So with a radius of 2 m a player may board from up to 3 m away, but not from a
floor below. Everyone else gets
`bunker_mount_position_unavailable_or_out_of_range`. A wall in between is not
checked. Changing seats inside a hospital has no distance check.

This is server policy. The client decides where it offers boarding, and its rule
is not known. The server's check only keeps players from boarding from far away
or through a floor, so it is wider than what the client does. Measured with a
real 2.12 client at mount points with a radius of 2 m, from its last reported
feet position:

| Horizontal distance | Mount point above the feet | Prompt |
|---|---|---|
| 0.58 m to 2.38 m | 1.97 m to 2.00 m | yes |
| up to 2.0 m | 1.89 m | yes |
| 1.77 m | 1.01 m | yes |
| 2.2 m to 2.7 m | 1.89 m | no |

The height limit leaves room for the uneven ground around the bunkers of the
Domination and Acquisition maps. The rule is the same in both modes, and for v1.0
clients. APCs and Escorts use their own [8 m limit](ground-vehicles.md).

#### Hospital (bunker) exits

A hospital's authored exit points say only roughly where an occupant stands
after leaving. Many sit a few centimetres inside the hospital's own structure
(its floor or apron), so a body placed exactly there would overlap solid
geometry; on some maps (Unalaska in Domination, Alaska in Acquisition) every
point of most hospitals does. The worker therefore, for each point:

1. looks down from 1 m above to 2 m below the point, under the centre,
   corners and edge midpoints of a 0.7 m square footprint, against the
   collision world and the placed Domination or Acquisition structures, and
   puts the feet 0.05 m above the highest surface found;
2. requires the standing body (0.7 m wide, 1.8 m tall, from 0.05 m above the
   feet) to meet no surface, and room for it 0.75 m away, up at most a 0.35 m
   step, in at least one of eight directions.

A player leaves on the side the camera looks to. The points are tried in the
order of the angle between the camera's direction and the direction from the
hospital to the point, smallest first; of two equal angles the earlier authored
point comes first. When the best point is blocked, the next nearest by angle
follows, not the next authored one. The camera's angle counts 0 degrees along +z
and 90 along +x, so a larger angle is further to the player's left. With an
angle above 360 degrees (no view, as for a death in the seat) the authored order
stays. The player goes on looking where the camera looked, also when another
point had to be used.

Points that need at most a 0.3 m step come first in that order, then higher
landings. The first such point with no character or vehicle body on it is used.
Without one:

1. a free place 0.75 m to 3 m from a point (eight directions) that passes the
   same test and has nothing solid between it and a point that passes
   (`nearby_search`). Without that line it could be inside the hospital, which
   is hollow, or behind a wall;
2. the best point that passes, even with another character on it, but not with
   a vehicle on it (`occupied_point`);
3. the squad's on-foot alternate insertion (`alternate_insertion`; an exit, not
   a death: no death notice, no ticket). When no point passes, nothing shows
   which places nearby are outside, and the occupant goes straight here. No
   hospital in the 2.12 data is like that.

Only a squad without an alternate insertion then gets the best point with a
vehicle on it (`occupied_point`), or the preferred point on its highest surface
when none passes. An exit is refused only when the map's collision or body
resources are missing. Each exit's `dismount_seat` record carries `exit`: the
`candidate_index`, `position`, `lift_m` (feet above the authored point),
`fallback` (`null`, `nearby_search`, `occupied_point`, `alternate_insertion`,
`alternate_insertion_forced` or `unqualified_authored_point`), `map` and
`bunker_index`.

#### Ground vehicle exits

An occupant of an APC or Escort leaves at the vehicle's first authored exit
point that is clear where the vehicle now stands. With none clear:

1. the server searches 0.75 m to 3 m around those points for a place that
   passes the hospital standing test above, has no body on it, is no nearer to
   the vehicle than its closest exit point, and has nothing solid between it
   and the vehicle's origin or 1 m above that (`nearby_search`);
2. otherwise the occupant goes to the squad's on-foot alternate insertion, as
   for hospitals (`alternate_insertion`). Acquisition squads that insert on
   foot have no alternate; they use their ordinary on-foot insertion
   (`on_foot_spawn`). This is an exit, not a death, and costs no ticket.

An insertion with something solid or a vehicle on it is searched around in the
same way. The exit is still refused with
`ground_exit_no_qualified_current_candidate` when every insertion is blocked
too, or when the squad has only vehicle insertions. The `dismount_seat` record
carries `exit`: `candidate_index`, `position`, `fallback`, `spawn_point` and
`map`. The server has no playable-area boundary data: a found place always has
collision floor under it and an open line to the vehicle or insertion.

#### Which seat an exit leaves

A client can show a player in another seat than the server has them in. An
exit from a hospital, legacy bunker, ground vehicle or helicopter therefore
needs only the right character and the right vehicle. The seat number in the
request is ignored: the driver, gunner, turret and passenger clean-up follow
the seat the server holds. When the two differ, the event's `decoded` record
has the server's in `server_seat` beside the client's `seat_id`.

A request can also be left over from an earlier seat: a repeated packet, or a
dead occupant's once-a-second retry that arrives after the respawn. So for 2 s
after the server puts a player in a seat, and while that update still waits to
be sent, an exit that names another seat of the vehicle is refused with
`exit_names_earlier_seat`. Two seconds are two retry periods. A client that
really shows another seat gets out with a later press; an exit that names the
server's seat is never delayed.

A seat grant normally goes straight back to the player who asked. If other
players' updates still wait in that player's queue (such as the exit that freed
the seat), the grant waits behind them and is recorded as `ordered_seat`. An
exit waits in the same way behind the player's own queued grant or seated
respawn.

A respawn into a vehicle or hospital seat waits in the same way and is recorded
as `ordered_health`. A respawn on foot does not, and neither does a seated one
when nothing is queued. The server counts the player as alive and seated at
once, so the deploy screen's repeated requests start no second life while the
update waits, and the orders for the new life follow it. A player's own queued
seat, respawn, health and death updates don't count toward the ordinary queue
bound, so a queue full of ordinary updates doesn't disconnect it for them. They
do count toward the separate, equally large bound for state that is never sent
again.

#### Leaving the world

The 2.12 server settings give every map the same kill box: a character whose
height is below -300 m, or whose X or Z is outside 0-2048 m, takes 1000 damage
of type 1 from itself. The worker applies it in every mode of a 1793 world
(`MAG_GAMEPLAY_V212_KILL_BOX`, on by default). Without it a player who gets
under the map falls forever, because no other rule ends that life.

The death is the one Kill Self gives: final (never a down), with Kill Self's
death notice to the squad, one death and one suicide for a human or one death
for a bot, nothing for anybody else, and the usual place in the next respawn
wave. Each one is recorded as `out_of_bounds_death` with the cause (`kill_box`)
and the position.

| Character | Judged? |
|---|---|
| Human on foot or under a parachute | Yes, at the last position its own client reported. There is no upper height limit, so a parachute drop is never too high. |
| Bot outside a seat, also while climbing or under its parachute | Yes, at its simulated position. |
| Anyone in a vehicle, helicopter insertion or bunker seat | No. The vehicle places its occupants. They can always get out, and are then on foot. |
| Downed | No. The client's position is not followed while downed; the life ends by bleed-out, give-up or a finishing hit. |
| Dead, waiting to spawn, loading or on the deploy screen | No. |
| Human whose last position came from the server (spawn, vehicle exit, correction) | Not until its client reports a position. |
| Human in the first moments of a life | A report from outside counts only once the same life was reported inside, or 3 s after it began. Reports the client sent before it saw the respawn still show the old body, which may be falling. |
| Anyone after the round ended | No. |

On the wire a character's X and Z are unsigned and stop just short of 2048, so
no client can report a position outside the square; for humans the height is
the part of the box that acts. The sides act for bots, whose position the
worker computes.

The cost is one look at a stored position per character and 50 ms tick, linear
in the number of characters. Only a death writes or sends anything.

#### Crossing the map border

Each 2.12 level draws one closed line per team on the ground. The client warns
its player within 15 m of its own team's line by itself; the server kills
whoever is outside it, at once and without a countdown, with 1000 damage of
type 2 (explosive) from the character to itself, source type 8. Height plays no
part. The line keeps, for example, the defenders out of the attackers' rear.

The worker applies it to players on foot, on maps whose match profile names a
`map_border` ([worker-match-profiles.md](worker-match-profiles.md)). The file
is private data, projected from the 2.12 level by
`tools/extraction/project-retail-v212-map-borders.py`
([native-projectors.md](native-projectors.md#212-map-borders)). A map without
one has no border rule, and its `match_configured` record says so once per
match (`v212_map_border: no_data`). Delivering the file therefore is what
starts the rule on a map; `MAG_GAMEPLAY_V212_MAP_BORDER=0` stops it everywhere
without a new bundle.

Everything else is as in [Leaving the world](#leaving-the-world): the same
final death with one death and one suicide, the same characters left alone, the
same protection for the first moments of a life, and the same
`out_of_bounds_death` record, with the cause `map_border`. A vehicle that
crosses the border is not stopped yet, and its occupants are safe while seated;
who gets out beyond the border dies with the next position its client reports.

The worker checks at startup that the file is of the profile's map, has a line
for each team, and has every spawn of every squad, parachute lines and
objective-opened spawns included, inside that squad's own line
(`map_border_excludes_a_spawn`).

**Bots are left out by default.** Their goals and routes do not know the
borders. In simulated Acquisition matches the defenders' bots go to the
attackers' extraction points, far outside the defenders' line, and bots of both
sides cut corners of their own line there and, rarely, on other maps. `all` judges them as well,
which today costs them lives a player would not lose.

The cost is one box comparison per living player on foot and 50 ms tick, and
for those inside the box one pass over the outline (at most 256 corners, fewer
than 40 on the retail maps). It grows with the number of players and the
number of corners, and nothing else.

#### Taking a dead character's weapon

In retail a player can take the primary weapon of a dead enemy: the player's
own primary stays with the body. `MAG_GAMEPLAY_V212_WEAPON_SCAVENGE` turns this
on in two steps, and only 1793 worlds have it:

- `prompt`: the client offers the weapon, and the worker records who asks for
  it. Nobody gets one. **Proven with a real 2.12 client**: it shows the prompt.
- `swap`: a request also exchanges the two weapons. **Proven with two real 2.12
  clients**: weapons taken from bots and from a player's body, what one player
  left taken by the other, and a player whose weapon was taken about a second
  before the respawn wave returning with their own. Not seen with a real client,
  only in synthetic tests: a body killed by an explosion, and a respawn while
  the exchange is still waiting to be sent.

**The death stage.** The first of the three user-data bytes of the death state
(7) is the stage of the death. The client offers the weapon only of another
character at stage 3. Without the setting the worker always sends stage 0. With
it, a character that nobody can revive any more goes out at stage 3, with 0 in
the other two bytes:

| Character | Other clients | Its own client |
|---|---|---|
| Downed, human or bot | Stage 0, as without the setting. While a human is downed, its own client's reports are passed on as before. | Unchanged |
| Killed outright, finished while downed, or giving up | Stage 3 | Unchanged (stage 0) |
| Downed time over | State 7 at stage 3 in the same update as the health field; without the setting the health field goes out alone | Unchanged (the health field alone) |
| Finally dead when another client joins | Stage 3 in its snapshot | - |

A player's own client never gets stage 3 from the worker, because what it does
with it is not known. It reports its own stages as before. Revival, respawn,
the exit from a seat at death, fall damage and position corrections do not
change.

**The request.** The client asks with message `0x0230`: one big-endian u16, the
Character index of the corpse. It never gets a reply. With `prompt` the worker
changes nothing and writes a `weapon_scavenge_requested` record with the looter
(alive, downed or dead; seated; team; primary item), the corpse (human or bot;
alive, downed or dead; same team; primary item; `dead_for_ms`, known for bots
only), the distance and height difference in metres (corpse minus looter), and
null for `corpse` when no character has that index. Item IDs are the worker's
own. Each player gets at most one record per 500 ms; the next one says how many
were left out (`dropped_since_last_record`). A request of any other size is refused
(`invalid_v212_weapon_scavenge_length`) and noted once per player, like other
malformed messages. With the setting off, `0x0230` is noted once per player as
an unmapped message.

**The swap.** With `swap` the worker checks, in this order, and refuses with the
first reason that applies:

| `refused` | Meaning |
|---|---|
| `no_such_character` | Nobody has that index (any more) |
| `body_not_finally_dead` | Alive again, or only downed |
| `same_team` | Not an enemy |
| `body_without_primary` | The body has no primary weapon |
| `match_not_running` | Before the start or after the end of the match |
| `looter_not_alive`, `looter_mounted`, `looter_without_primary` | The player is downed or dead, sits in a vehicle or turret, or has no primary to leave |
| `position_unknown`, `too_far` | More than 5 m sideways or 3 m in height. The client measures to the falling body, not to the reported position |
| `too_soon` | Less than 2.5 s since this player's last swap (the client waits 3 s) |
| `no_weapon_rules` | The worker has no damage rules for that weapon or one of its attachments; `weapon_rules` says which rule refused. The player would get a gun that does no damage |

A refusal changes nothing and sends nothing. It is the
`weapon_scavenge_requested` record above with `refused`, under the same limit.

Otherwise both characters get a single inventory: a copy of what they carry,
with the primary weapon and its attachments (slots 0 and 14 to 17) exchanged.
Their inventory handle selects it (index 5) with the next update ID; 0 is
skipped. Both characters' single inventory and handle (2.12 fields 17 and 18)
go to every client, the two players' own included, in one update per character.
The weapon in hand (field 11) is not sent, because that would empty the
player's reserve ammunition. A client that joins later gets the single
inventories in its snapshots. The body can be used again, by the same player or
by another one.

The worker sets the rifle magazine to full. Each underbarrel attachment keeps
its own spent rounds and refire deadline for the player’s current life, even
when the player takes back a rifle from a body. Hits, kill notices, armor,
healing, repairs and resupply read the inventory the handle selects. The
player's reports may still name the old update ID for a moment. Their movement
counts, their weapon fields are dropped, and there is no correction.

A new life starts with the chosen loadout, or for a bot with its own kit, under
a new update ID. Nothing is saved. Bots take no weapons.

Each swap writes a `weapon_scavenged` record: `player_id`, `corpse_index`,
`corpse_kind` (`human` or `bot`), `taken_item`, `left_item`, both new update IDs
(`looter_update_id`, `corpse_update_id`), `distance_m` and
`height_difference_m`.

#### Acquisition test levers (2.12 only)

Three levers help test Acquisition on 2.12 without a full match. Each is off
unless set, applies only to a 1793 world, and is recorded in
`match_configured` (`v212_dev_acq_capture_ms`, `v212_dev_acq_auto_deliver_ms`,
`v212_dev_spawn_point`). `MAG_GAMEPLAY_V212_ROUND_SECONDS` covers the round
clock. A fourth, `MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD`, does the same for
Escalation (`v212_dev_escalation_prehold`). A fifth,
`MAG_GAMEPLAY_V212_DEV_SQUAD`, picks a joining human's squad in any mode
(`v212_dev_squad`). A sixth, `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE`, moves a
player or a ground vehicle on request (`v212_dev_placement_file`; see
[Test-only placement file](#test-only-placement-file)). A seventh,
`MAG_GAMEPLAY_V212_DEV_FORCE_BUNKER_EXIT_FALLBACK`, shows the last step of
[hospital exits](#hospital-bunker-exits) on every exit
(`v212_dev_force_bunker_exit_fallback`).

| Variable | Default | Meaning |
|---|---|---|
| `MAG_GAMEPLAY_V212_DEV_ACQ_CAPTURE_SECONDS` | unset | A human's Acquisition capture (or retake) takes this many seconds (0 excluded, up to 3600, fractions allowed) instead of the objective's authored time. The capture time modifier still applies on top. Structural objectives, defusing and bot captures are unchanged. |
| `MAG_GAMEPLAY_V212_DEV_ACQ_AUTO_DELIVER` | unset | This many seconds (0-3600) after a capture completes, while its Arrival is open and its Escort is operational, the server delivers the Escort wherever it is, with or without a driver. The delivery is the ordinary one (occupant exits, Arrival Completed, the award, the next objective and the round end), recorded as `acquisition_delivery` with rule `v212_dev_auto_deliver`. A driver gets the delivery credit; without one the Arrival has no actor and no delivery reward. |
| `MAG_GAMEPLAY_V212_DEV_SPAWN_POINT` | unset | `<token>` or `<token>@<dx>,<dy>,<dz>` (decimal or `0x` token, offset in metres, each at most 100). A human life that would start on foot starts at that spawn point's authored position plus the offset instead, whatever point it chose. Seated and parachute lives are unchanged. The token is any point of the map's pool, for example a capture's FSP from `objectives[].fsp.spawn_point_token` in the Acquisition configuration. That point is the Escort's own source, so give an offset that clears the vehicle. The owner update record carries `v212_dev_spawn_point` (the point index and position, or why it was not used: `v212_dev_spawn_point_unknown`, `v212_dev_spawn_point_out_of_range`). |
| `MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD` | unset | `<team>:<objective index>`, comma-separated, at most three (team slot 0-2; the objective's pool index, the config's `object_index`: on Silverback Ridge A is 0, B 1, C 2). In an Escalation world each named A, B or C starts every round held by that team (Completed in the rules, sent as `MAG_GAMEPLAY_V212_ESC_HELD_STATE` says, owner and controller set) and is held again after each D reset; the rules then re-check the holds, so the team's bleed (or, with two, its escalation) applies. Lets one human reach D: with `2:1`, a team-2 capture of A escalates and D opens 5 s later. An index that is not A, B or C refuses the world's configuration. `match_configured` carries `v212_dev_escalation_prehold`. |
| `MAG_GAMEPLAY_V212_DEV_SQUAD` | unset | Squad indexes (0-47, `16 * team + squad`), comma-separated, each once, in order of preference. A joining human goes to the first listed squad that is on a team its faction may join and has room (for its whole group, if it joins with one), instead of the emptiest squad. With none, the ordinary rule applies. It is an ordinary membership: the spawn list, leadership and bot slots follow. It lets a lone player join a squad that owns an APC, the only squads the 2.12 client offers its driver's seat. `match_configured` carries `v212_dev_squad`. A bad value refuses startup. |
| `MAG_GAMEPLAY_V212_DEV_FORCE_BUNKER_EXIT_FALLBACK` | unset | `1`: every hospital (bunker) occupant who leaves goes straight to their squad's on-foot alternate insertion, the last step of a [hospital exit](#hospital-bunker-exits), recorded with fallback `alternate_insertion_forced`. A squad without an alternate insertion exits as usual. Unset, empty or `0` is off; any other value refuses startup. Test worlds only. |
| `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE` | unset | Absolute path of a request file the worker watches, for example `/logs/dev-placement.json`. Test worlds only. See [Test-only placement file](#test-only-placement-file). `match_configured` carries `v212_dev_placement_file`. A relative path refuses startup. |

The 2.12 client is expected to send the Arrival Activate (`03EA`, target the
2.12 objective handle `0x0D80_0000 | ID`) from the Escort's driver, as v1.0
does; that is not yet confirmed live. Without it only the auto delivery
completes an Arrival.

#### Acquisition field-hospital occupant kills

On 2.12, when an Acquisition field hospital's objective completes and its
forward spawn destroys the hospital, its occupants are killed by the player
who completed the objective (`0x0380_0000 | actor`), as in Domination. An
actorless completion, or a v1.0 world, keeps the objective as their attacker.
Acquisition binds no destroy blast for hospitals. The `hospital_occupant_damage`
record carries `last_attacker`.

#### Objective field override (test aid)

`MAG_GAMEPLAY_V212_OBJECTIVE_FIELD_OVERRIDE=<index>:f<field>=<value>,...`
(unset: off) fixes objective fields on every outbound update that carries the
objective. Only fields 0 (active), 5 (bool), 6 and 7 (u8) and 9 (s32, the
native sequence index) can be set, and the index is the engine's (v1.0) objective index. Each
override is noted as `v212_objective_field_overridden`, and the setting is
recorded in `match_configured` as `v212_objective_field_overrides`.

A Repair (`022F`) aimed at an emplacement's Turret (type 21) repairs the
Turret's parent emplacement. v1.0 has no Turret objects.

#### Test-only hospital starting health

`--development-hospital-health QUARTER_POINTS`, or `INDEX:QUARTER_POINTS` for
one hospital (repeatable; the index is the engine's emplacement index), starts
operational hospitals at that health instead of their maximum.
- **When it applies:** when the worker starts, when a match profile loads, and
  on every match reset. Each reset records `development_hospital_health` with
  the hospitals it set. The worker also logs
  `development_hospital_health_enabled` at startup.
- **What it leaves alone:** each hospital's maximum and its damage thresholds,
  so repair still restores full health. Destroyed hospitals are not touched.
- It is off by default and meant for test worlds only.

The damage stages are condition bits below 70 %, 40 % and 15 % of maximum
health. A critical hospital bleeds 3 % of its maximum per second until it is
destroyed. For a 2.12 hospital (175 HP, 700 quarter points) that means:
- light below 490 quarter points;
- heavy below 280;
- critical below 105, bleeding 21 quarter points a second.

In 1793 worlds (with the default `MAG_GAMEPLAY_V212_HOSPITAL_TURRET_WRECK`),
damage that empties a hospital wrecks only its turret. The repair tool fixes a
damaged, critical or wrecked turret. In v1.0 worlds, a critical hospital must be
destroyed first (`critical_bunker_repair_requires_destruction`), and a destroyed
one comes back only through its objective cycle.

#### Test-only spawn position correction

`--development-spawn-correction FACTION:x,y,z` (faction `0`/`valor`,
`1`/`raven` or `2`/`sver`) and `--development-spawn-correction-delay-ms MS`
(default 3000, at most 120000) move a player of that faction to a fixed point
a delay after each life starts, so test clients can meet each other or an
objective quickly. It is off by default; without the flag the logs and
messages are unchanged. It is for test worlds only: the points apply to every
map the worker serves.

Repeat the flag for one faction to give it an ordered list of up to 8 points.
Each player's lives in a round take them in order (first life, first point;
second life, second point; ...) and wrap after the last. The count is per
player and starts again with each new round. For example:

```
--development-spawn-correction valor:B_POINT
--development-spawn-correction valor:A_POINT
--development-spawn-correction valor:C_POINT
```

A faction with one point behaves exactly as before. Records for a list of
more than one point also carry `life_index`, `point_index` and `point_count`.

The push is one ordinary reliable Character update with only field 5
(position) set, sent to every recipient in the world, the owner included, with
each recipient's next sequence. Character keeps type 3 and field indices
below 15 under 1793, so the transcoder carries it unchanged in the 23-field
layout. The 2.12 client is expected to apply a server position to its own
Character when the update's sequence is newer than its last correction, and
to answer with `0009` items `{u32 server sequence, u32 client sequence,
u8 type 3, u16 index, u8 field 5}`; that expectation comes from reading the
client and still needs a live check. Until the ACK, the server holds the new
position and queues the owner's reports, as for any server correction; a push
not acknowledged within 5 s is dropped and the owner's newest report wins.
A player seated when the delay ends is left alone for that life.

The worker logs `development_spawn_correction_enabled` at startup and
records `op: development_spawn_correction` with `phase` `queued` (position,
previous position, recipients, update hex), `sent` (the owner's
`update_sequence`), `resolved` (normally the ACK, which the event record also
shows as a `correction_ack`), `abandoned` or `skipped`.

#### Test-only placement file

`MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE=/logs/dev-placement.json` lets a test
coordinator move a player, or a ground vehicle, without walking or driving
there, or hold a bot still as a target (see
[Holding a bot still](#holding-a-bot-still)). It is for test worlds only and off by default. Unset, the worker
reads no file, and its logs and messages are unchanged. It acts only while the
worker serves a 1793 world. The worker logs `dev_placement_enabled` at startup.

Each world tick checks the file's modification time and size, and reads the
file only when one changed. Write it in one go, for example with
`kubectl exec <pod> -- sh -c 'cat > /logs/dev-placement.json'`. It holds one
request, or an array of up to 8. A request id is applied once per worker
process. Any id in the file when the worker starts counts as already seen, so
a leftover file does nothing. A refused request uses up its id too: write a
new id to try again.

| Field | Meaning |
|---|---|
| `id` | 1-64 bytes, required. |
| `player` | The target's player index (`player_id` in records). |
| `reservation_prefix` | The start of the target's reservation id. With `player`, both must match. Exactly one human must match. |
| `position` | `[x, y, z]` in metres: the feet, or the vehicle's origin. Required, except for a bot. |
| `yaw_deg` | Optional facing in degrees from +z (north) towards +x (west): 0 north, 90 west, 180 south, 270 east. Sent as the packed yaw `yaw_deg / 360 * 1024` (spawn points use the same convention), or as a vehicle rotation about +y. Without it, a vehicle keeps its rotation. |
| `snap_to_ground` | Optional. Casts straight down from 2 m above `y` and puts the feet 0.25 m (a vehicle 0.5 m) above the first collision-world surface. To land on the highest surface at x,z, give a high `y`. |
| `vehicle` | Optional. `{"mode":"driven"}`: the ground vehicle the target drives (an optional `index` must match it). `{"mode":"empty","index":N}`: ground vehicle N, which nobody may sit in; takes no target. |
| `bot` | Optional. `{"index":N,"hold_seconds":S}` holds bot N; `{"index":N,"gun":H}` puts it at the gun of bunker H ([Putting a bot at a bunker gun](#putting-a-bot-at-a-bunker-gun)); `{"index":N,"release":true}` ends either. Takes no `player`, `reservation_prefix` or `vehicle`. |
| `in_front_of_player` | Optional, bots only, instead of `position`: `{"player":P,"distance_m":D}` (D from 0.5 to 50). |

Examples:

```json
{"id":"lab-001","player":3,"position":[412.5,30,1180.25],"yaw_deg":90,"snap_to_ground":true}
{"id":"lab-002","player":3,"position":[600,80,950],"snap_to_ground":true,"vehicle":{"mode":"driven"}}
{"id":"lab-003","position":[402,40,1175],"yaw_deg":180,"snap_to_ground":true,"vehicle":{"mode":"empty","index":4}}
```

Each mode uses a placement the server already sends:

- **On foot**: the push the Acquisition spawn blockers and
  `--development-spawn-correction` use. That is one Character update with
  field 5 (position), and field 7 (yaw) when `yaw_deg` is given, sent to every
  client in the world, owner included. The server takes the new position as a
  server correction: the owner's reports wait for its `0009` ACK, the fall
  tracker restarts at the new height, and the pair of client samples used for
  motion is cleared. A push not acknowledged within 5 s is dropped, and the
  owner's newest report wins. A mounted player is refused; use `driven`.
- **Driven vehicle**: the vehicle respawn's forced pose (GroundVehicle fields
  25 and 26), sent to every ready client, driver included. Driver ownership
  stays as it is. The driver's movement credit restarts at the new pose, as
  when it takes the seat, so the jump is not counted as driving. Occupants
  sit on the vehicle's pose, so they move with it and exit from the new spot.
  Their fall trackers restart there. A seat position the server set (a
  mounted spawn, a gunner's turret) follows.
- **Empty vehicle**: the same forced pose for an operational vehicle with
  nobody in it.

If `x` or `z` lies outside the loaded collision world's bounds, the request is
refused. Each request gets one `op: dev_placement` record. It holds the
`request_id`, the `target`, the `reservation_id` and `player_id` found, the
`requested_position`, `final_position`, `from` (the previous tracked position
or vehicle pose), `yaw_deg` and `packed_yaw` or `final_rotation`, the
`ground_snap` (`surface_y`, `clearance_m`), the `vehicle` mode and index, the
`occupants`, the `mechanism` and the `outcome` (`applied` or `refused`). A
refused request also carries a `reason`:

- target: `target_required`, `target_not_found`, `target_ambiguous`,
  `not_alive`, `not_in_game`, `mounted`, `not_mounted`,
  `not_in_ground_vehicle`, `mounted_but_not_driver`,
  `not_driving_that_vehicle`;
- position: `position_invalid`, `outside_collision_world`,
  `no_collision_world`, `no_ground_below`, `ground_query_failed`;
- vehicle: `no_ground_vehicles`, `vehicle_not_found`,
  `vehicle_not_operational`, `vehicle_not_sent_to_clients`,
  `vehicle_occupied`;
- file: `file_invalid`, `file_unreadable`, `file_too_large`,
  `file_too_many_requests`, `request_invalid`. A file-level refusal has
  `request_id` null.

An on-foot placement is followed by `op: dev_placement_ack` with `phase`
`resolved` (normally the owner's ACK), `abandoned` (after 5 s), or `dropped`
(`target_left`, `life_ended`, `superseded`).

##### Holding a bot still

A bot request holds one bot still for up to 300 s, so a lab client has a
target that stays where it was put. `index` is the bot's object index
(`object_index` in bot records; its character id is `0x0380_0000 | index`).
`hold_seconds` is more than 0 and at most 300, 60 when absent.

```json
{"id":"hold-001","bot":{"index":205,"hold_seconds":60},"in_front_of_player":{"player":0,"distance_m":5.5}}
{"id":"hold-002","bot":{"index":205,"hold_seconds":60},"position":[412.5,30,1180.25],"yaw_deg":90,"snap_to_ground":true}
{"id":"hold-003","bot":{"index":205,"hold_seconds":120}}
{"id":"hold-004","bot":{"index":205,"release":true}}
```

- **In front of a player** (`hold-001`): the bot is placed `distance_m`
  straight ahead of the player's last accepted position, along the player's
  last reported facing, on the first collision-world surface below (cast from
  2 m above the player's feet, feet 0.25 m above it). It faces the way the
  player faces, so the player sees its back; `yaw_deg` overrides that facing.
- **At a position** (`hold-002`): as on foot, with `yaw_deg` and
  `snap_to_ground` optional. Without `yaw_deg` the bot keeps its facing.
- **Where it stands** (`hold-003`): no `position`; the bot only stops.

A placed bot must fit there: a body inside a wall is refused. The placement is
the bots' own force-position correction (the one Acquisition character moves
use): the route, task, passage state and collision reservation restart at the
new spot, and one Character update with field 5 (position), and field 7 (yaw)
with a facing, goes to every client that already holds the bot, the same way
each bot step is published. A client that meets the bot later gets it from
its snapshot, which reads the same position and facing. A cover episode ends
(standing the bot up) and a medic approach ends.

While held, the bot takes no route, objective task or operator role, no
cover, traffic yield, medic approach or resupply, does not heal itself and is
not healed by bot medics, and does not aim or fire. It still stands under the
bots' idle physics, so it settles onto the ground. It stays an ordinary
character: hits apply as to any bot (damage, downed, killed), other bots may
still shoot it, and humans may heal it. Its respawn is unchanged.

A request for a bot already held replaces its hold. The hold ends with one
`op: dev_bot_hold_ended` record (`request_id`, `object_index`, `generation`,
`held_ms`, `position`, `health_quarter_points`) whose `reason` is `expired`,
`released`, `replaced`, `downed`, `killed` or `bot_removed`. The bot then plans
again from where it stands.

The `dev_placement` record of a bot request carries `bot`,
`in_front_of_player`, `object_index`, `action` (`hold` or `release`),
`generation`, `from`, `player_position` and `player_packed_yaw` (in front of a
player), `requested_position`, `final_position`, `packed_yaw`, `hold_ms`,
`mechanism` (`bot_character_position_correction`) and `publication_hex`.
Refusal reasons:

- request: `bot_takes_no_other_target`, `release_takes_nothing_else`,
  `invalid_hold_seconds`, `position_or_in_front_of_player`,
  `invalid_distance`, `in_front_of_player_needs_bot`, `position_required` (a
  request that is not for a bot);
- bot: `bot_not_found`, `bot_not_alive` (dead or downed), `bot_mounted` (on a
  ladder or in a seat), `bot_parachuting`, `bot_busy` with `busy_with`
  (`resupply`, `passage`, `objective_operator`, `traffic_yield`),
  `bot_not_held` (a release of a bot that is neither held nor in a bunker seat);
- player: `player_not_found`, `player_position_unknown`,
  `player_yaw_unknown`;
- position: as above, and `position_blocked`.

Client acceptance: the 2.12 client is expected to take a server Character
position (see the spawn correction above) and a GroundVehicle pose correction
for a vehicle it drives, and to take a server-owned vehicle's forced pose as
it does at a respawn. None of the three is confirmed on a 2.12 client. If the
driver's client ignores the pose, its next reports are refused as
`ground_vehicle_owner_pose_out_of_range`. To bring the server back to the
client, request the record's `from` position.

##### Putting a bot at a bunker gun

With `MAG_GAMEPLAY_V212_BOT_CREWS=turrets`, a bot request with `gun` seats one
bot at a bunker's gun, so a lab client can try taking it from a bot. This is a
lab tool: production sets neither the placement file nor such a request.

```json
{"id":"gun-001","bot":{"index":205,"gun":5}}
{"id":"gun-002","bot":{"index":205,"release":true}}
```

`gun-001` puts bot 205 at the gun of bunker 5 (a hospital's family-13 index,
`bunker_index` in records). The bot goes there from wherever it is on foot: how
far it is and how it would walk there are the only things not checked. From a
passenger seat of the same bunker it moves to the gun. From then on it is an
ordinary gunner. It leaves the gun to players and goes back to it as
[bot-crews.md](bot-crews.md) describes, starting with the next check of the crews,
normally in the same world tick. A player already within 5 m makes it give way at
once, for 10 s. With a player aboard it gives way at once and stays off the gun
until they leave, so ask for a gunner while the bunker is empty.

`gun-002` takes the bot out of the bunker, from the gun or from a passenger seat,
and leaves the gun without a bot. In Domination and Acquisition another bot, or the
same one, is sent to it after 10 s. If there is no place to stand beside the
bunker, the bot is taken out of the match until its side's next wave
(`exit.outcome` `removed` in its `bot_seat` record).

`gun` takes no `hold_seconds`: the bot stays until it is released, gives the gun
up to a player who keeps it, dies, or gives the post up as any gunner does: a bot
whose squad is following its player leader's order is sent back to that order at the
next check. A bot that was walking to that gun, or a walk of the requested bot to
another gun, ends with the request. A held bot must be released before it can
be sent to a gun, and a bot in a seat cannot be held.

The `dev_placement` record comes first, with `action` `gun` or `release`,
`object_index`, `bunker_index` and `from_seat` (`null` from on foot), and for a
gun request the bot's `generation`. An applied request is followed by a
`bot_seat` record with `reason` `dev_placement`. Refusal reasons:

- request: `gun_takes_no_hold` (with `hold_seconds`), `gun_takes_no_position`
  (with `position`, `in_front_of_player`, `yaw_deg` or `snap_to_ground`),
  `release_takes_nothing_else` (`release` with `gun`), and
  `bot_takes_no_other_target` as above;
- setting: `bot_crews_off` (`MAG_GAMEPLAY_V212_BOT_CREWS` does not name
  `turrets`);
- bot: `bot_not_found`, `bot_not_alive`, `bot_parachuting`, `bot_mounted` (on a
  ladder, or in a seat of another bunker), `bot_busy` with `busy_with` as above
  or `dev_hold` (held by this file), `bot_already_at_gun`;
- gun: `bot_gun_not_found` (no such bunker, or it has no gun),
  `bot_gun_not_operational` (the turret is wrecked or the bunker destroyed),
  `bot_gun_side_mismatch` (the other side's bunker), `bot_gun_taken` (a player or
  another bot is at it, or its own bot is only making way for a player),
  `bot_gun_bunker_full`;
- a release of a bot in a bunker seat: `bot_not_alive` (dead or downed) and
  `bot_seat_exit_unavailable` (the server knows no position to put it at);
- turret: `hospital_turret_bot_grants_exhausted` (bots have taken this turret so
  often in this match that the rest is kept for players) and
  `hospital_turret_publication_budget_exceeded` (a client is too far behind to be
  sent its new owner; try again).

One 2.12 client on one map has confirmed that it frees the gun when the bot leaves
it. That client showed no figure or name at the gun from outside. See
[bot-crews.md](bot-crews.md) for what else has been seen in the game.

##### Having a bot drive a vehicle

With `escorts` or `apcs` in `MAG_GAMEPLAY_V212_BOT_CREWS`, a `drive` request has a bot drive a
vehicle down one of the prepared roads of the match profile's `vehicle_routes`. This
is a lab tool, as `gun` is.

A server from before `vehicle_routes` refuses to start with match profiles that have
them. So update the server first and then the data; to go back, take the data back
first and then the server.

```json
{"id":"drive-001","drive":{"vehicle":4,"route":"NAME","bot":205,"open_road":true}}
{"id":"drive-002","drive":{"vehicle":4,"stop":true}}
```

- `vehicle` is the ground vehicle's index. An Escort can be driven once its capture is
  complete.
- `route` is the name of a road of that vehicle. Without it, the vehicle takes its main
  road.
- `bot` is put at the wheel from wherever it is on foot. Without it, the bot already at
  the wheel drives, or else the nearest one of the vehicle's team that is free.
- `open_road` destroys the gates on the road that still stand, as
  `MAG_SIM_COMPLETE_STRUCTURALS` does. Without it the vehicle sets off and waits at the
  first gate until somebody destroys it.
- `stop` ends the drive and lets the bots aboard out. The vehicle stays where it is.

[bot-crews.md](bot-crews.md#a-bot-drives-an-escort-to-its-delivery) says how the bot
drives. Once a player has taken the wheel the request is spent: to have a bot drive on
from there, send another with a new `id`.

The `dev_placement` record has `action` (`drive` or `stop`), `drive` (the request),
`route`, `object_index` (the driver) and, with `open_road`, `opens`, the objectives
whose gates it destroys. If several drives are asked for at once, one starts in each
world tick. Refusal reasons:

- request: `drive_takes_nothing_else` (with a target, `vehicle`, `bot`, `position`,
  `in_front_of_player`, `yaw_deg` or `snap_to_ground` beside `drive`) and
  `stop_takes_nothing_else`;
- setting: `bot_crews_off` (`MAG_GAMEPLAY_V212_BOT_CREWS` names neither `escorts` nor `apcs`);
- vehicle: `vehicle_not_found`, `vehicle_not_operational`, `vehicle_already_driven`,
  `vehicle_not_driven` (a `stop` for a vehicle without a bot),
  `vehicle_not_sent_to_clients`, `vehicle_without_wheel`, `vehicle_has_a_driver` (a
  player) and `vehicle_full`;
- road: `no_vehicle_routes`, `route_not_found`, `vehicle_without_route`,
  `route_of_another_vehicle`, and the reasons the drive itself cannot begin, such as
  `vehicle_joins_route_too_late` (the vehicle stands beside the last part of the road
  and could not get onto it before its end);
- bot: `bot_not_found`, `bot_not_alive`, `bot_mounted`, `bot_busy` with `busy_with`,
  `bot_vehicle_side_mismatch` and `no_free_bot`;
- `open_road`: `acquisition_structural_unavailable` and
  `acquisition_structural_entry_unbound` (a gate the profile has no structure for);
- `match_ended`.

#### Players whose own client never moves them

The 2.12 client moves its own character only when the level's collision data
loaded. If that load fails, the match still starts: the player can look around,
fire and enter the jump state, but never settles, lands or walks, and the
client reports no position and no error. The worker records it as
`op: owner_never_moved` with the `profile_id`, `round`, `generation`, how long
the condition held (`held_ms`), the owner updates received in that time
(`updates`) and the `rule`:

- `no_position_since_spawn`: at least 5 s and 3 owner updates after the spawn,
  none has carried a position, and the player has shown input in this life.
- `stuck_in_jumpfall`: 5 s after the client reported state 11 (jump or fall) it
  has reported neither another state nor a position.
- `no_position_while_idle`: 30 s after the spawn there is still neither a
  position nor any input. This is weaker evidence, because nobody tried to
  move. It is still worth a look: a healthy client reports a position within
  about a second of the spawn, as the character settles, without any input.

A life has at most one record, except that one of the first two rules may
follow `no_position_while_idle`. To count players who could not move, leave
`no_position_while_idle` out.

An owner update carries no stick or key input. What shows input is a second,
different value of the pitch, the yaw, a weapon's slot, ammunition or reload
bit, or the weapon in hand; a jump; or a projectile. The first value of each in
a life does not count, because clients send some of them on their own right
after the spawn.

Only a living player on foot is watched, and only until the match ends. A seat
ends the spawn rules for that life. A pause of more than 2.5 s between updates
restarts the clocks, because a client that went silent is a network matter. The
record changes nothing in the match, needs no option, and v1.0 worlds never
write it. The usual suspect is that client's own copy of the map, but a
character wedged at its spawn point looks the same.

### Offline 2.12 gameplay wire

`gameplay/src/protocol_v212.rs` holds an explicit 1793 message-ID table for
every message the gameplay server handles, and `protocol_v212/first_match.rs`
holds the first-match codecs. Both are reachable only with an `OptIn`, which
exists only when `MAG_GAMEPLAY_PROTOCOL_1793=1`. The live transcoder above
builds on them. The IDs and
layouts come from a private review of the 2.12 client's message serializers;
only numbers, widths and orders are recorded in source.

**Verified** (identical serializers, or the fields read one by one):

- The ID table. The shift is not a constant offset, so no arithmetic mapping
  is used. Lookups take the sending side, since a number can name different
  messages in the two directions (2.12 `020F` is Death from the server, v1.0
  `020F` is Hit from the client). Unknown numbers and v1.0 numbers the server
  does not handle fail closed.
- Bodies whose only change is their number: ProtocolInfo, ClientReady,
  EnterGame, TimeRequest/Response, CorrectionAck items, Hit, FireGrenade,
  Heal, Death, the respawn, seat, squad and spawn-selection messages, and the
  others marked `Same` in the table.
- ClaimReservation `0004`. The u32 local IP is removed. After the three key
  strings come a bool saying whether the console's voice port (headset) is
  available, then the console's 16-byte **OpenPSID**: low 8 bytes, then high 8
  bytes, both unaligned behind the bool, and zero if the console's lookup
  failed.
  - The OpenPSID is a hardware identifier. It is opaque
    (`ConsoleOpenPsid`), never required or validated, and never logged.
  - `Debug` redacts it, along with the NP identity and keys.
  - A 2.12-shaped claim reaching a v1.0 worker is refused as `claim_refused`
    and recorded by length only, because event records otherwise keep the raw
    payload.
  - Any voice-flag value is accepted.
- GameInfo `020C`, in wire order:
  1. level name;
  2. u32 match start time, in ms on the server clock;
  3. u32 match end time. The original server fills it; this one sends 0 and a
     ClockEndGameTime right after;
  4. three faction bytes for teams 0, 1 and 2 (`0xFF` for none);
  5. i8 asset faction. A faction 0 to 2 here replaces the faction of every team
     but team 0 when the client loads vehicle equipment and abilities; −1
     replaces nothing. The original server sends the faction that owns the
     level. Two-team matches send team 1's faction, three-team ones −1, so that
     every team gets its own;
  6. 3×i16 maximum (starting) points;
  7. 3×i16 current points;
  8. i8 game type (4 when there are no match settings, otherwise the mode);
  9. u8 vehicle spawns: 1 when the level has a spawn point for a vehicle or a
     bunker, otherwise 0. The mode, sides and factions play no part. Only with
     1 does the client load the vehicle equipment of every team's faction,
     which holds the models of the bunker miniguns and the other mounted guns
     that have their own model; with 0 those guns work but are not drawn. The
     worker reads it from the selected profile's spawn catalog
     (`SpawnCatalog::has_vehicle_spawns`): a bunker, vehicle or drop zone
     point counts, a drop zone because one of each platoon's names its aircraft.
     Escalation's catalogs list their bunker and helicopter points as on-foot
     insertion points, so its worlds send 0 until those rows say what they are.
     An Interdiction catalog without its ground vehicle step
     (`project-retail-interdiction-ground.py`) lists its APC points as
     unsupported and would send 0 too.

  A two-team match sends team 2 with faction `0xFF` and zero points
  (`GameInfo::two_teams`). The message no longer carries the client index.
- The new ClientReservationResponse `0005`, a u16 client index.
- The ObjectUpdate header: v1.0 order, with a 23-bit type mask (151 bits).
- Replication object types (`protocol_v212/objects.rs`):
  - Deployable is inserted at type 7, so every v1.0 type from 7 up moves up by
    one: GameState 8, Squad 9, Observer 10, Platoon 11, Company 12, Objective
    13, Emplacement 14 and Projectiles 17 to 20.
  - Turret (21) and GroundDrone (22) are new. Bits 15 and 16 name no type.
  - Packed handles (`type << 24 | 0x800000 | index`) for those types move with
    them. That includes handles inside Hit, Repair, MountSeat, `03EA` and
    TaggedObject bodies, and the CorrectionAck object-type byte. Character
    handles do not change.
- Infantry-path object field lists:
  - Character: 23 fields. An owner-only bool is new at index 15 (that index
    comes from registration order), and the CharacterInfo team member is 2
    bits.
  - GameState: 12 fields, with spawn times for three teams. The flags byte is
    at index 11.
  - Objective, Projectile, Mine, DynamicSupplyPoint and DmgVolume keep their
    v1.0 layouts.
- CharacterStats `0215` appends one bit. ScoreChange `0219` and EndOfGame
  `020D` widen the team to 2 bits. Repair `022F` appends two 3×f32 vectors.

**Provisional or unknown** (each fails closed or needs an explicit value):

- **Replication bodies.** No 2.12 object body is encoded or decoded yet. An
  update naming only infantry-path types is refused as
  `v212_object_bodies_unimplemented`. These types are refused by name:
  - vehicles and emplacements, whose turret blocks moved into separate Turret
    objects and whose throttle field uses an underived codec;
  - Turret, GroundDrone and Deployable;
  - AiSquad and Observer, which are low confidence.

  The live transcoder (above) supplies the infantry-path bodies and handle
  renumbering for opted-in worlds.
- **DME ProtocolInfo value.** The 2.12 client sends 1793 to the lobby. The
  review found no client check on the DME's announced value. The DME still
  announces 1740; when 1793 gameplay is enabled it should echo the client's
  value or send 1793. The gameplay worker refuses a 1793 ProtocolInfo either
  way.
- **GameInfo.** Item 2 is read as the match start time because it takes v1.0's
  start-time slot (medium confidence). The GameInfo-then-ClientReservationResponse
  send order comes from a single code path.
- **Other unnamed members.** The CharacterStats trailing bit and the two Repair
  vectors are unnamed. So are team values 2 and 3 in ScoreChange and
  EndOfGame; they are presumably the third team.
- **Squad, Platoon and Company layouts.** Read from the 2.12 constructors; in each,
  only the ability-data fields are registered in a loop, everything else once.
  - **Squad (type 9).** The base has 18 fields:
    - common active and owner;
    - 8 member u16;
    - leader, spawn point and objective u16;
    - u32 order;
    - waypoint vector;
    - bool;
    - a new bool and a new u32 (indices 16 and 17).

    The MAG part follows: 8 ability-data fields (18 to 25), then u16 running and
    available commands (26, 27) and the trailing entries from index 28 (signed
    char, u16). The live client registers one of each: 30 fields.
  - **Platoon (type 11), 15 fields.** Common active and owner, 8 ability-data
    fields (2 to 9), u16 leader, enabled, running and available commands (10 to
    13), one signed char.
  - **Company (type 12), 15 fields.** Common active and owner, 9 ability-data
    fields (2 to 10), u16 leader, running and available orders (11 to 13), one
    signed char.
  - **Ability data** is 177 bits: a position, u16 squad, u32 start time, the
    enabled-at-start bool and a u32 target.
  - **When they are sent.** With 2.12 ability rules the engine sends squad, platoon
    and company ability state in updates of their own. Without those rules no
    ability state is sent.
  - **Seen on a real 2.12 client** (Domination, a defending squad leader): the join
    with Platoon and Company state, the command menu with its marker and cooldown,
    Mortar Barrage with its explosions and credited kills, and Guided Artillery's
    burst in the air 9.0 to 9.2 seconds after the call.
  - **Not seen yet:** a late join and the deploy screen while an ability runs,
    Acquisition, Guided Artillery's burst above a vehicle, and the other abilities.
    Synthetic tests cover the state they send, not what the client shows.
- **TaggedObject/frago collision.** SquadPlatoonFrago (u32 + u16) is
  constructed with TaggedObject's `0217`, while the receiver handles `0218`.
  The table splits `0217` by body length (4 bytes tag, 6 bytes frago) as a
  provisional rule, refuses other lengths, and leaves `0218` unknown until a
  capture shows the wire value.
- **Voice.** VoiceCategory moves to `0271` with an unchanged one-byte body.
  The relay channel/group numbering and the new Acquire/ReleaseVoiceChannel
  messages (probably `0259`/`025A`) are unverified and not in the table.
- **Not compared.** The PluginId `0011` body and v1.0 `01FC` / 2.12 `01FD`.

The live transcoder covers the infantry path and the squad, platoon and company
ability state. Vehicles, emplacements and turrets are switched on family by family
("Vehicles, emplacements and turrets" above).
Still to be confirmed on a real client: the Character bool's index and the 2.12
item numbering of the world's data.

## MLS wallet, server status and unlocks (protocol 1793)

Right after its MLS sign-in the 2.12 client sends three messages that 1740
lacks or sends elsewhere. It logs out 45 seconds later ("Operation timed out")
when one of them goes unanswered.

- `0279` RetrieveWallet request: the type alone, no common header. MLS
  answers `027A`: a success bit, then, only when set, 23 unaligned 32-bit
  values (five groups of one signed and three unsigned, then three unsigned).
  This server has no wallet or currency, so the answer is success with every
  value zero (95 bytes). The values' meanings are unknown.
- `0263` server status request (1740 `024B`, common header only). 1740
  answers from the gameplay lobby; a 1793 profile has none, so MLS answers
  `0264` with the request's transaction and every counter, contract value and
  queue control zero.
- `0257` Unlocks (new in 2.12) has no response message; see below.

The payload capture masks the RSA words only in messages the 1793 codec reads
with the common header, so headerless and unknown messages are recorded byte
for byte. `0257` is the exception: see below.

## Unlocks and entitlements (protocol 1793)

`0257` NetMessageUnlocks carries no common header. It is one MSB-first bit
stream with no alignment. Its fields are:

1. u16 count A, then A s32 values;
2. a **one-bit** flag;
3. u16 count B, then B s32 values;
4. a 52-byte identity tail: the console's OpenPSID (two u64) and the player's
   SceNpId (36 bytes);
5. seven padding bits.

The message is 59 bytes plus 4 per index, so five owned products and no title
products make 79. The flag was first documented as a byte. That gives the same
size, but it reads the first seven OpenPSID bits as part of count B, so every
live `0257` failed as `title-list-past-end/owned-count=5`. The order and widths
were read from the 2.12 client's own writer (`0x003D736C`), whose flag helper
(`0x000F6BD8`) sets one bit and advances the position by one.

The lists are 0-based indices into the client's own UnlockTable product
lists: A is the products it considers owned, B the products of its running
title. They are not entitlement IDs. The client registers no reply.

- **MLS** answers nothing. It logs only the list sizes
  (`unlocks-received-no-reply/owned=5/title=0/all-products-owned`) and keeps
  only the owned indices, for the DLC join guard below. Item ownership is never
  decided from them.
- **Unreadable.** A `0257` that does not fit this layout keeps no owned set and
  is logged by the first field that did not fit, plus the u16 right after the
  type, which lies before the tail:
  `unlocks-unreadable-no-reply/bytes=79/reason=tail-not-52/owned-count=5/all-products-owned`.
  The count is left out when the message is too short to hold the tail after it.
  The owned list is not used even when it was well formed: a rest that does not
  fit means an unknown layout, where a missing index proves nothing.
- **Privacy:** the identity tail is never read into a model, logged or
  captured.
  - The tail starts inside the last list byte. The capture therefore writes the
    bytes before the tail from the parsed fields, with the tail's bits zero,
    plus the lists and `tail_redacted: 52`. An unreadable `0257` is written as
    length only.
  - MLS log heads print `redacted` for it.
- **Grant-all.** Every product counts as owned for every character. With
  `MAG_RETAIL_DEPOT_CATALOG` naming the depot catalog
  (`retail-v212-lobby-depot.json` from `extract-retail-v212-depot.py`), every
  item of every UnlockTable product list is merged into the character
  record's owned items for each faction the Armory gives it.
  - The merge happens on read, like the creation grants. It is never stored,
    so a respec or a later catalog change cannot strip or leak it.
  - Gates are ignored: an entitlement-gated, title-gated or ungated product
    is granted alike.
  - The catalog must be a sibling of the manifest with the same 2.12 source
    identity. A manifest member named `depot` is SHA256-checked like the other
    members. Startup logs the number of granted items and the catalog digest.
  - Unset, only the creation grants and skill awards own items.
- **DLC join guard.** See "DLC mode join guard" below: an Escalation or
  Interdiction join is refused with join result 8 when the owned list leaves out
  that pack. No other join is refused for an entitlement.
- **No server-delivered settings.** The patch reply sends no settings or
  script, so the client's `CheckEntitlements` setting is entirely
  client-side.

Server-side ownership gates, for reference:

- **Armory saves** (`SaveLoadoutForAccount`, last-used selection) refuse a
  magazine weapon the character does not own. Other authored gear that no
  grant or skill awards passes. This is where downloadable weapons were
  refused before the grant above.
- **Skill purchases** follow the 2.12 trees: cost, parent, prerequisite,
  level and per-faction availability. These are progression, not
  entitlement.
- **The 1.0 rules extractor** reads `scripts/entitled_gear.zpr` for coverage
  only; no catalog or runtime check uses it.
- **Gameplay admission** checks only the add-on packs, through the DLC join
  guard below.

## DLC mode join guard (protocol 1793)

Escalation and Interdiction need their add-on packs. A client without the pack
that queues is admitted, cannot load the level and drops with "Unknown network
error" about 15 s later. Clients that read the pack's licence lock the mode's
tile; older and modified clients still queue. MLS therefore checks each 2.12
join by mode (kind 1) for an add-on mode against the session's `0257` owned
list (`MagV212DlcJoinGuard`):

| mode | join mask | lobby type | product index |
|---|---|---|---|
| Interdiction | `0x08` | 5 | 0 (`power_pack_1`) |
| Escalation | `0x02` | 4 | 1 (`power_pack_2`) |

The other indices are 2 `gear_pack_1`, 3 `demo_mag_unlock` and 4 `mag_unlock`.
Clients that claim every add-on always send 0..4.

- **Pack listed:** the join goes to the lobby as before.
- **Pack missing:** MLS answers `0013` with result 8 (see "Join refusal codes"),
  the request's transaction and no endpoint, and the join never reaches the
  lobby. The client says the mode needs downloadable content. One line is logged:
  `MAG 2.12 DLC join refused: mode=Escalation reason=pack-not-owned product=1 owned=0,2,3,4 result=8`.
- **No `0257`, or an unreadable one:** the join is allowed (fail open) and
  logged: `MAG 2.12 DLC join allowed: mode=Escalation reason=no-unlocks-received (fail open)`
  or `reason=unlocks-unreadable`.
- **An empty owned list:** allowed (fail open) and logged with
  `reason=owned-list-empty`. The client sends one when its product table is not
  loaded. A client that loaded it lists at least `gear_pack_1`, which the base
  update installs.
- **Client versions.** Up to mag-recomp v0.18.1, public clients list 0..4
  whatever is installed, so they are never refused. From v0.19.0 a pack is
  listed exactly when its licence file is installed, so an installed pack is
  never refused.
- **Base modes, joins by location and every 1740 session** are never checked.
- **Privacy:** the guard keeps only the owned indices. Its lines name the mode,
  the reason and those indices, never an account, OpenPSID or SceNpId.

| Variable | Default | Meaning |
|---|---|---|
| `MAG_V212_DLC_JOIN_GUARD` | unset (on) | Unset, empty or `1`: the guard is on for every 2.12 session that reaches a gameplay lobby (the local 2.12 worlds). `0` turns it off, and add-on joins reach the lobby whatever the client owns. Any other value refuses to start. Startup logs `2.12 DLC join guard: on` or `off`. |

## Join refusal codes (protocol 1793)

The result in `0013` is the 2.12 client's own short list, not a NetResult
number (`MagJoinResult212`; mapped from the client):

| code | the player sees | sent when |
|---|---|---|
| 2 | The requested game could not be joined. | anything not listed below: a join by location (kind 2), a party ID, an unknown client type, a session without a usable character, a player already in a match, a match that is just ending, a refused admission |
| 3 | The queue for this game type has been disabled. | no world serves the mode, its world is down or not started, or its worker does not answer |
| 4 | This game does not support your faction. | the mode's world has no match profile for the faction (`faction_not_served`), or the world does not admit it |
| 5 | The requested game cannot be found. | never sent |
| 6 | The requested game is full. | only when it is: every seat or every DME port is taken |
| 8 | You do not have the downloadable content required to join this gametype. | the DLC join guard |

- The lobby keeps its v1.0 numbers inside (6 is "not now", which keeps a queued
  player waiting). A refusal also names its 2.12 code (`Result212`), and only
  the 2.12 translation reads it. A lobby 6 that names none is sent as 2.
- A 1740 session is sent the same results as before. Whether this list applies
  to v1.0 is not known.
- Each refusal sent is logged: `MAG 2.12 join refused: result=3 (QueueDisabled)`.

## Deploy queue controls (protocol 1793)

`01FE` NetMessageQueueControls is the only message that opens or closes the
Deploy menu's mode tiles. A closed tile shows a padlock and ignores select. The
client reads the enable flags of status `0264` and discards them. MLS sends the
message unasked (`MagV212QueueControls`), 86 bytes, MSB-first and unaligned:

| field | sent |
|---|---|
| u16 type, 16 x u32, s32 transaction | `01FE`, then zeros. The client stores the key words and the transaction and reads neither for this message. |
| six rows, 2.12 types 0-5: u16 minimum level, clan flag, enabled for Valor, Raven, S.V.E.R. | level 0, clan flag 1, and the flags below |
| 3 bits: Clan Deploy available, unknown, unknown | 1, 1, 0, as the client itself starts |

It replaces everything the client holds, so every row is always sent. The
client ignores a shorter message.

- **Closed:** a mode with no configured world (Suppression today), for everyone;
  and a mode with no match profile for a faction, for that faction.
- **Open:** everything else, including a mode whose world is down or has not
  started. A join is then refused with result 3, which is better than a padlock
  on a mode that is back in seconds. Profiles are kept while a world is down.
- **Sent** right after every accepted MLS sign-in (`0037`): the client keeps the
  flags until the next message or a restart, and may carry another server's.
  Sent once more with the first status reply 5 s or later after that, because a
  client with no handler registered yet drops the message silently.
- **Changes** are sent only beside a later status reply and only after they held
  for 60 s. The one change a running server can see is an extra world that
  starts late and does not serve every faction. An open Deploy screen shows new
  flags when it is opened again.
- **Multiqueue** has no flag and stays open. The client leaves closed modes out
  of its mask.
- Each message is logged:
  `MAG 2.12 queue controls sent: reason=sign-in closed=Interdiction(Raven), Suppression`.

| Variable | Default | Meaning |
|---|---|---|
| `MAG_V212_QUEUE_CONTROLS` | unset (on) | Unset, empty or `1`: on for a server with local 2.12 worlds. `0` sends nothing, and the client keeps the flags it has. Any other value refuses to start. Startup logs `2.12 queue controls: on` or `off`. |
| `MAG_V212_LAB_QUEUE_FLAGS` | unset (off) | **Lab only.** Replaces the flags of the named modes with three 0/1 digits for Valor, Raven and S.V.E.R., for example `suppression=111,interdiction=101`. It changes only what the client shows: a join is still refused when no world serves it. Read at startup and logged as a warning. Refuses to start when malformed, or where no queue controls are sent. |

## Multiqueue (protocol 1793)

The Deploy menu's Multiqueue sends one join (`0012`, kind 1) whose mask has a
bit per ticked mode; the client leaves out the modes it shows as closed. MLS
chooses one of them (`MagV212Multiqueue`) and the lobby then handles an
ordinary join for that mode, with the request's transaction.

- **Eligible:** the mode's world is up, it has a match profile for the player's
  faction, and the player owns the mode's pack by the DLC join guard's rule
  (allowed when `0257` is missing, unreadable or empty, or the guard is off).
- **Choice**, best first: humans to meet in a match that starts or runs now,
  humans waiting, a mode this player can start at once, any other. Within a
  step the mode with the most humans wins and equal modes are drawn at random.
  A mode whose running match has no seat for the player counts as "any other".
- **None eligible:** refused with the code the player can act on: 8 if an open
  mode only lacks its pack, else 4 if a mode does not serve the faction, else 3.
- The player waits in the chosen mode only, and is not moved when another mode
  fills later. A cancel (`0015`) names no mode, so it works as for one mode.
  The join answer names no mode either, and confirm `003B` stays unsent.
- One line is logged:
  `MAG 2.12 Multiqueue chose Sabotage from Sabotage(humans=2,starts_now=1) Escalation(ContentRequired) Suppression(QueueDisabled)`.

| Variable | Default | Meaning |
|---|---|---|
| `MAG_V212_MULTIQUEUE` | unset (on) | Unset, empty or `1`: on for every 2.12 session that reaches a gameplay lobby (the local 2.12 worlds). `0` turns it off, and a mask with several modes is refused with result 3. Any other value refuses to start. Startup logs `2.12 Multiqueue: on` or `off`. |

## Supply Depot and "everything owned" (protocol 1793)

In 2.12 weapons and gear come from the Supply Depot. Its catalog (prices, level
gates, categories, item groups) is client data; ownership travels in the
character record's item bitset (bit = wire ID & 1023) and cash in the record's
2.12 tail (u32[1] + u32[2]). The private depot catalog comes from
`extract-retail-v212-depot.py`, which writes the whole lobby set with
`retail-v212-lobby-depot.json` listed in the lobby manifest.

`MAG_RETAIL_DEPOT_CATALOG` alone grants every UnlockTable product item (see
the unlocks section). `MAG_V212_EVERYTHING_OWNED=1` additionally grants every
2.12 character every depot item of its faction, merged on read and never stored,
and shows 10,000,000 cash in every record (tail u32[1], u32[2] zero). Vehicle and
turret weapons and other items outside the depot stay unowned. Unset or `0`
turns it off; any other value, or the switch without the depot catalog, fails
startup.

MLS answers every depot request (the client has two pending slots with a 15 s
timeout); none carries the common header:

| request | answer with the switch | answer without it |
|---|---|---|
| `0275` purchase (s16 item) | `0276`: success and the unchanged record | `0276`: failure bit |
| `0277` refund (s16 item) | `0278`: success and the unchanged record (the item stays owned) | `0278`: failure bit |
| `027B` assign wallet (s32, s32) | `027C`: success, u32 0, u32 0, the empty 23-value wallet and the record | `027C`: failure bit, u32 0, u32 0 |

Item -1 is refused. The wallet (`0279`/`027A`) holds account vouchers, not
cash, and stays empty. Nothing is written to the store.

## MLS queue join and cancel without a lobby (protocol 1793)

Join `0012`, join response `0013` and cancel `0015` keep their 1740 IDs and
layouts. A 1793 profile has no gameplay lobby or worlds, so MLS refuses every
join at once the way 1740 refuses a join it cannot place: `0013` with result 3
(2 for a join by location), the request's transaction and an empty endpoint. Without that answer the client
waits about 30 seconds, cancels and shows "Unable to connect to game server
(13:2)". A cancel is recorded and, as in 1740, not answered. Join updates
(`0014`, 18 counters) and confirms (`003B`, unverified bitset order) are never
sent.

## One local 2.12 gameplay world (protocol 1793, opt-in)

With the 2.12 character profile, `MAG_V212_LOCAL_GAMEPLAY=1` together with
`MAG_LOCAL_DME=1` starts the standalone local DME and its one gameplay worker
(`MAG_GAMEPLAY_HOST`, `MAG_GAMEPLAY_PORT`, default `mag-gameplay:31000`). The
world registry stays refused. Unset or `0`, the profile still requires
`MAG_LOCAL_DME=0` and every join is refused as above. Nothing changes for 1740.

- **configure_match** carries `"protocol": 1793` in addition to the usual
  fields; a 1740 request is byte-for-byte unchanged (no `protocol` key). The
  worker must accept it (`MAG_GAMEPLAY_PROTOCOL_1793=1`).
- **DME ProtocolInfo** (`0002`, after the plugin-id greeting `0011`) names
  1793 instead of 1740. The server sends it before the client's own, so it
  states the world's protocol, which 2.12 clients share.
- Horizon's DME forwards every client event and every worker message as raw
  bytes in order. It parses no gameplay body (claims and GameInfo included),
  so the 2.12 claim layout and the `020C` + `0005` pair need nothing here.

MLS hands a 2.12 session's queue messages to the same lobby as 1740 and
translates at that boundary (`Mag212LobbyTranslation`):

| 2.12 game type | engine name | mode | mask bit | v1.0 lobby type | evidence |
|---|---|---|---|---|---|
| 0 | GameType64 | Sabotage | `0x01` | 0 | real joins |
| 1 | GameType_96_Sabotage | 96-player Sabotage variant | `0x02` | none | enum order |
| 2 | GameType128 | Acquisition | `0x04` | 1 | enum order, player count |
| 3 | GameTypeInterdiction | Interdiction | `0x08` | none | enum order |
| 4 | GameType256 | Domination | `0x10` | 2 | enum order, player count |
| 5 | GameTypeFactionExercise | Suppression | `0x20` | 3 | real joins |
| 6 | GameTypeTraining | Training | `0x40` | none | enum order |

- **Join `0012`**, kind 1, names its mode as a mask (bit i = 2.12 game type
  i). A mask with exactly one mapped bit becomes that v1.0 game type. A mask with
  several is a Multiqueue (above). Any other mask (none, a mode with no v1.0
  lobby type, or several with Multiqueue off) is refused like a
  mode the world does not serve: `0013` result 3. Each join is logged with its
  kind, mask and mapped type.
- **Join response `0013`** keeps the v1.0 endpoint layout: world, address,
  port and access key.
- **Waiting update `0014`** has 18 counters indexed 2.12 type * 3 + faction;
  its queued type is translated by the same table.
- **Status `0264`** is filled from the lobby's status:
  - players in game, Shadow War score and queue size, in the 18-slot order;
  - minimum players and, for served modes, `MagMaximumPlayers` per type;
  - queue enabled per faction (the last three bools of each type's control
    row). The client discards these; see "Deploy queue controls".
  The other fields (each control row's u16 and first bool, the control flags
  and the tail) are unknown and stay zero. The 15 contract owners are all -1
  ("none"), since the v1.0 nine have no known place among them.
- **Join confirm `003B`** is never sent. The 2.12 client only stores its mode
  mask, and nothing in the join waits for it. A 1740 server never sends `0039`
  either.

Environment for the first 2.12 world (one Medius, one worker):

```sh
MAG_LOCAL_DME=1
MAG_V212_LOCAL_GAMEPLAY=1
MAG_GAMEPLAY_HOST=<gameplay service>   # bridge TCP
MAG_GAMEPLAY_PORT=31000
# no MAG_WORLD_REGISTRY
```

`MagGameType` (game type of a worker without match profiles; default 2,
Domination) must name the worker's mode in the **v1.0** numbering: 0 for
Sabotage.

## Extra local 2.12 worlds for Domination and Acquisition (opt-in)

The one local world above serves one mode. Each mode below may add one more
gameplay worker of its own on the same local DME, so the main world (Sabotage,
`MagGameType` 0) and the extra worlds run side by side. A mode's world is enabled
by its `_GAMEPLAY_HOST` variable; its other variables without that host refuse
to start. Any extra world is accepted only with the 2.12 character profile,
`MAG_LOCAL_DME=1`, `MAG_V212_LOCAL_GAMEPLAY=1` and no `MAG_WORLD_REGISTRY`;
anything else refuses to start. With no extra world set, Medius runs the single
world exactly as before.

| Mode | 2.12 mask | v1.0 type | Admin name | Default minimum | Per-side minimum |
|---|---|---|---|---|---|
| Domination | `0x10` | 2 | `domination` | 2 | 1 and 1 |
| Acquisition | `0x04` | 1 | `acquisition` | 1 (lowest 1) | 0 and 0 |

Domination:

| Variable | Default | Meaning |
|---|---|---|
| `MAG_V212_DOMINATION_GAMEPLAY_HOST` | unset (off) | Bridge host of the Domination worker. |
| `MAG_V212_DOMINATION_GAMEPLAY_PORT` | `31000` | Its bridge port. |
| `MAG_V212_DOMINATION_MINIMUM_PLAYERS` | `2` | Minimum humans to form a match. Solo bot-fill validation lowers the default to 1. |
| `MAG_V212_DOMINATION_DEVELOPMENT_SOLO_BOT_FILL` | unset (off) | Set to `1` to allow one human on a Domination profile with bot fill; `1` requires `MAG_LOCAL_DME=1`, no `MAG_WORLD_REGISTRY` and a Domination host, or startup is refused. Unset, empty or `0` keep ordinary startup and never refuse it. Any other value is refused. |
| `MAG_V212_DOMINATION_MAXIMUM_PLAYERS` | `32` | Humans the world admits (2-64). |
| `MAG_V212_DOMINATION_WORLD_CAPACITY` | `256` | Characters the world may hold; profiles larger than this are not offered. |

Acquisition:

| Variable | Default | Meaning |
|---|---|---|
| `MAG_V212_ACQUISITION_GAMEPLAY_HOST` | unset (off) | Bridge host of the Acquisition worker. |
| `MAG_V212_ACQUISITION_GAMEPLAY_PORT` | `31000` | Its bridge port. |
| `MAG_V212_ACQUISITION_MINIMUM_PLAYERS` | `1` | Humans a match needs (1-maximum). No side needs a human. |
| `MAG_V212_ACQUISITION_MAXIMUM_PLAYERS` | `32` | Humans the world admits (1-64). |
| `MAG_V212_ACQUISITION_WORLD_CAPACITY` | `256` | Characters the world may hold; profiles larger than this are not offered. |

- Each worker runs `--match-profiles`. Its world may advertise only some ordered
  faction pairs (the 2.12 Domination test world serves one, Baku with Valor
  attacking SVER). A join from a faction that no advertised pair includes is
  refused at once with result 4 and logged as `faction_not_served`. It does not
  wait in a queue that could never form a match.
- Solo Domination validation requires application 20231, protocol 1793,
  `MAG_LOCAL_DME=1`, `MAG_V212_LOCAL_GAMEPLAY=1`, a Domination worker host
  and an unset `MAG_WORLD_REGISTRY`. With the flag enabled, a profile that
  advertises `bot_fill_total` and the `bot_fill_v1` capability can form with one
  human and per-side minima of 0 and 0. An explicit larger
  `MAG_V212_DOMINATION_MINIMUM_PLAYERS` still applies. Human-only Domination
  profiles always require at least one human on each side.
- Acquisition's per-side minimum of 0 lets one human start a match alone, but
  only on a profile the worker fills with bots (`bot_fill_total`, capability
  `bot_fill_v1`). A profile without bots still needs a human on each side.
- A 2.12 join's mode mask is translated to the v1.0 game type (mask `0x10`,
  GameType256, is Domination, 2; mask `0x04`, GameType128, is Acquisition, 1).
  A join for a mode with an extra world goes to that world's faction
  matchmaking. Every other join goes to the main world as before, answered
  through the queue reply; with `MAG_V212_ACQUISITION_GAMEPLAY_HOST` unset, an
  Acquisition join is refused there as `mode_not_current`, as before.
- Status `0x0264` adds each started extra world's rows to the main world's, and
  takes that mode's minimum players from its world.
- The main world must start. If an extra world's worker cannot be reached, the
  main world and the other extra worlds still start, that mode's joins are
  refused with result 3 (`extra_world_unavailable`), and that world is started
  again every 10 s. Each extra world's admin name (kill, status) is its mode
  name above, and the status mode is `local-worlds`.

### No map twice in a row

A player who starts a new match should not get the map they just played. Medius
remembers, per account, the last map it admitted the player to (forming the match
or joining it late) and prefers another when a 2.12 local world forms a match
(`MagMapHistory`, `MagFactionMatchmaking.Select`):

- Among the matches that can form now, those on the oldest queued human's last map
  are left out. Of the rest, the ones repeating a map for the fewest other seated
  humans are kept. The opponent, side and Escalation map are then drawn as before.
- It never delays or refuses a match, and never seats fewer humans: when every
  match that can form repeats, the map repeats.
- An opponent faction with humans queued is chosen first; only the map within that
  pairing is narrowed. A development pin (below) also wins. Joining a running match
  is unchanged.
- There is one last map per account across all modes. It is kept in memory for the
  4096 most recently admitted accounts, and a Medius restart forgets it.
- A worker's rows do not name their map, so the map is taken from the row. In the
  two-team modes it is the defending faction's home map in that mode, whichever
  faction attacks (a worker always sends the map's owner as the defender). When a
  mode has several rows for one ordered pair, their position among that pair's rows
  tells the maps apart, so list the maps in the same order for every pair; these
  rows are then drawn at random instead of the first always being used. Every
  Escalation row is its own map.

| Variable | Default | Meaning |
|---|---|---|
| `MAG_V212_AVOID_MAP_REPEATS` | unset (on) | Unset, empty or `1`: on for the 2.12 local worlds (never with `MAG_WORLD_REGISTRY`, nor for 1740). `0` turns it off: matches are chosen without looking at earlier maps. Any other value refuses to start. Startup logs `2.12 avoid map repeats: on` or `off`. |

### Development profile pin (opt-in)

Each world picks, at random, among the match profiles that serve the oldest
queued human's faction, so a client smoke test cannot aim at one map or faction
pair. A development pin names the profile a world forms next:

| Variable | Default | Meaning |
|---|---|---|
| `MAG_V212_DEV_PIN_PROFILES` | unset (off) | Comma-separated `world=profile_id`, read once at startup. |
| `MAG_V212_DEV_PIN_PROFILES_FILE` | unset (off) | Path of a file with the same list (commas or new lines, `#` comments), read again at match formation whenever it changes. A missing or empty file pins nothing. |

- A world is `main` (alias `sabotage`) or a configured extra world's admin name
  (`domination`, `acquisition`, `escalation`, `interdiction`). Profile ids are the
  ids the world's worker advertises, for example
  `MAG_V212_DEV_PIN_PROFILES=main=mode0-attack1-defend0,domination=mag_canal_final-SVER`.
- When the oldest queued human's faction is served by the pinned profile and that
  profile can form now (a profile without bot fill still needs a human on each
  side), the world forms it. Otherwise the world selects as usual and logs
  `Development profile pin not used`. Each match formed on the pin logs
  `Development profile pin formed`, and each world logs its pin at startup.
- Either variable requires application 20231, protocol 1793, `MAG_LOCAL_DME=1`,
  `MAG_V212_LOCAL_GAMEPLAY=1` and no `MAG_WORLD_REGISTRY`; setting both, a
  malformed list, a world that is not configured or a profile the world's worker
  does not offer refuses startup (the main world) or that world's start (an extra
  world, retried every 10 s). A pin file changed later to an invalid list or an
  unknown profile is logged as an error and pins nothing until it is fixed.
- Unset or empty, matchmaking is unchanged.

## Offline checks

`MagClan212Codec` provides direction-specific offline clan query methods for
app 20231/protocol 1793. The selected native outgoing and incoming routes use
outer `01FD`, followed by raw little-endian body fields and no RSA header.
Request subtypes are `02` (clan list), `0E` (invitations) and `15` (SetEvents).
Raw flag bytes are retained for inspection without assigning them new policy.

The empty list/invitation constructors use status 9 and a full final byte of 1;
both produce ten-byte bodies or twelve-byte wrapped packets. SetEvents returns
a nine-byte body or eleven-byte packet with an explicit caller-supplied status.
Zero is a reader-qualified acknowledgement candidate. These bodies are inverse
constructions checked against selected native readers; no native server writer,
nonempty membership data, subscription behavior or live UI acceptance is claimed.

Invitation requests and empty responses share subtype and length. Callers must
select direction explicitly. The general message codec does not guess. Existing
1740 clan APIs keep outer `01FC`, older subtypes and their existing no-clan status.

## MLS after login (protocol 1793)

A real 2.12 client, unlike 1740, repeats its NP sign-in on MLS: after `0001`/`0002`
it sends `0036` and waits about 30 seconds for the answer, then sends logout
`0032` and shows a universe connection error. A 1740 MLS never receives a
sign-in; its next messages are the `01FC` clan queries. The 1793 MLS therefore:

- answers `0036` with `0037` (the reply a 1793 MAS sends), success only when the
  sign-in names the account the connection's MAS login ticket already bound.
  Portal tickets are verified as on MAS but claim no second portal session;
  without tickets the explicit development-name policy applies. A refusal is
  answered with the success bit clear, so the client never waits;
- answers `01FD` clan queries with the 1740 semantics through `MagClan212Codec`:
  clan list `02` (no clans, status 9), events `15` (acknowledged, status 0) and
  invitations `0E` (none, status 9). Other subtypes are reported unanswered.

The `0036`/`0030` bytes are never logged. A real 2.12 client reached the main
menu with these replies. Its clan reply handlers treat statuses 0, 1 and 9 as
success and the 1740 list status 10 as an error, so the list must stay 9. The
client's repeated FEvent_KickedFromClan comes from its InClan poll, not from
these replies; only server-pushed clan events (subtypes 22-30, never sent) raise
it otherwise.

Seven explicit 2.12 queue/status models support offline inspection through
`TryParseForProtocol` / `SerializeForProtocol` with app 20231/protocol 1793:
join request/response `0012`/`0013`, update `0014`, cancel `0015`, confirm `003b`,
and status request/response `0263`/`0264`. The model's internal `MessageType`
retains the canonical identifier; serialization applies the selected wire ID.

The update contains 18 counters. The status response contains six-row counters,
15 signed contract values, structured queue controls and an unaligned tail,
for 2,805 body bits after the common header. Unknown fields keep raw names;
the two float32 fields retain their exact bits, including negative zero and
NaN payloads. Confirm has only a transaction word before its body, without
the common RSA header. All fixed arrays and trailing padding are checked.

The new models do not inherit the legacy request classes, and the general
client parser refuses them. Live dispatch goes only through the MLS answers
described above: the no-lobby refusal, or the opt-in local world's
translation to and from the v1.0 lobby. Legacy queue DTOs are refused under
1793; older profiles retain their layouts.

The explicit 1793 codec also supports offline purchase-message inspection:
`MagPurchaseSkill212Request` uses wire ID `0268` and a signed 16-bit ordinal,
without the common RSA/transaction header. `MagPurchaseSkillResponse` uses
`0269`, one success bit and the full 1793 record unconditionally, including on
failure. Use `TryParseForProtocol` / `SerializeForProtocol` with app 20231 and
protocol 1793. The older request DTO and signed-byte format remain distinct.

**Live purchase dispatch uses the 1740 semantics.** A 1793 MLS parses `0268`
and answers every request with `0269`: the result of the same character store
call 1740 makes, with the character's full record even on failure. The store
accepts ordinals 0..127 with a v1.0 table or no catalog, and 0..159 with the
2.12 tree table (the wire keeps the full signed range). The bootstrap profile
loads no skill catalog, so every purchase there is an explicit denial
(`skill-catalog-unavailable`, or `invalid-skill-purchase` out of range), and no
character is changed. The character profile loads the 2.12 skill trees (see
above). Native purchase acceptance remains unverified. No legacy Tiers table is
substituted for the changed 2.12 resource fields.

```sh
dotnet run --project horizon/Tests.MagPlugin -- patch
python3 tools/check_public_tree.py
```

The complete Medius suite includes Linux-only durable store operations; run it
on the existing Linux CI runner or the Dockerfile's check target. macOS codec
checks are narrower evidence and do not replace the Linux suite.
