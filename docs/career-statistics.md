# Career statistics for retail 2.12

## Interface

Use decimal **1793 IDs** below. Missing counters read as zero. In gameplay,
read a human's absolute per-match `Active.reward_statistics` (or retained
`progression::RoundParticipation.statistics`) through
`protocol_v212::live::stat_to_v212` on the keys. For example, engine keys
10, 11, 12, 24, 34 and 35 become 14, 15, 16, 30, 40 and 41. Read 2 from
`match_experience`, 1 from character progression. Never feed wire IDs back
through that converter. Escalation 132–137 already pass through unchanged.

The Horizon contract for ribbons is `StoredCharacter.CareerStatistics`
(nullable `Dictionary<byte, long>`, read only by consumers). Use
`character.CareerStatistics?.GetValueOrDefault((byte)14) ?? 0L` for kills.
These are cumulative absolute values including committed match contributions.
Take the maximum for 19 across matches. Read 1 from progression. Do not sum
ratios, cloned XP (3), or individual snapshots of the same match. Migration
0005 is reserved here, 0006 for ribbons.

## Character statistics inventory

Source for **every ID** is the indexed 2.12 character stat key table in
`mage_g.elf` (SHA-256 `705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3`,
file offset `0x15fcd4c + 4 * id`). Names below describe the keys in our own
words. Meanings are inferred from those keys. The separate display-name
table reverses the two assist/destruction pairs at 22–23 and 25–26.
No accuracy, shot count, hit count, mode or faction subscript occurs here.

The first two status columns describe the server **before** this change.
**R** means counted and sent to match results via CharacterStats 0x0215,
terminated by 0x0216. **L** also has live updates. **P** means saved as
progression. A dash means absent. Sources for coverage are events/statistics.rs,
progression.rs, objective_counters.rs, repair_rewards.rs, events/escalation.rs,
match_flow.rs and protocol_v212/live.rs. Escalation conditions are in
[Escalation gameplay](escalation-gameplay.md#rewards-and-statistics).

The last column describes **enabled** server paths. **M** means the match
sheet can carry this ID, **C** a durable character value and **S** a named
field available in the optional career download. **S** is a candidate for
the service record and player card. The numbers in parentheses apply to
only those IDs in the row. Credit depends on the sources below. No row
has a verified ladder slot or a confirmed on-screen rendering.

| ID | Name and meaning | Counted and sent before | Saved before | Enabled |
|---:|---|---|---|---|
|0|No statistic|–|–|–|
|1|Lifetime XP|R|P|M C S|
|2|Battle XP|L|–|M C|
|3|Raw battle XP|Copy of 2|–|M|
|4|FRAGO bonus points|L|–|M C S|
|5|Victory bonus|L|–|M C S|
|6|Ribbon count|–|–|–|
|7|Directive bonus|–|–|–|
|8|Auto-match bonus|–|–|–|
|9|Leadership points|L|P|M C S|
|10|Shadow War bonus|–|–|–|
|11|Veteran level bonus|–|–|–|
|12|Happy hour bonus|–|–|–|
|13|Cash awarded|–|–|–|
|14|Enemy kills|L|–|M C S|
|15|Kill assists|L|–|M C S|
|16|Deaths|L|–|M C S|
|17|Suicides|L|–|M C S|
|18|Friendly kills|L|–|M C S|
|19|Longest kill streak|–|–|M C S|
|20|Long-range kills|–|–|–|
|21|Paratroopers killed|–|–|–|
|22|Enemy vehicles destroyed|–|–|M C S|
|23|Vehicle assists|–|–|–|
|24|Escort vehicles destroyed|–|–|M C S|
|25|Enemy turrets destroyed|–|–|–|
|26|Turret assists|–|–|–|
|27|Friendly vehicles destroyed|–|–|M C S|
|28|Headshot kills|–|–|M C S|
|29|Enemy helicopters destroyed|–|–|M C S|
|30|Finishing moves|L|–|M C S|
|31|Gas kills|–|–|–|
|32|Kill/death ratio|–|–|–|
|33|Field supports killed|–|–|–|
|34|Rapid assaults killed|–|–|–|
|35|Snipers killed|–|–|–|
|36|Direct actions killed|–|–|–|
|37|Commandos killed|–|–|–|
|38|Healing given to others|–|–|M C S|
|39|Self healing|–|–|M C S|
|40|Revives|L|–|M C S|
|41|Repair units|L|–|M C S|
|42|Vehicles repaired|–|–|M C S|
|43|Primary activations|L|–|M C S|
|44|Primary objectives secured|L|–|M C S|
|45|Primary completions|L|–|M C S|
|46|Secondary completions|L|–|M C S|
|47|Tagged completions|L|–|M C S|
|48/49|Defensive emplacements destroyed / repaired|L|–|M C S|
|50/51|Bridges destroyed / repaired|L|–|M C S|
|52/53|Fortifications destroyed / repaired|L|–|M C S|
|54/55|Gates destroyed / repaired|L|–|M C S|
|56/57|Mortars destroyed / repaired|L|–|M C S|
|58/59|Sensor networks destroyed / repaired|L|–|M C S|
|60/61|Anti-aircraft destroyed / repaired|L|–|M C S|
|62/63|Motor pools destroyed / repaired|L|–|M C S|
|64/65|Escort vehicles captured / delivered|L|–|M C S|
|66/67/68|Charges planted / detonated / defused|L|–|M C S|
|69/70|Mines deployed / disarmed|–|–|–|
|71|Assault rifle kills|–|–|M C S|
|72|Grenade kills|–|–|M C S|
|73|Grenade launcher kills|–|–|–|
|74|Knife kills|–|–|M C S|
|75|Machine gun kills|–|–|M C S|
|76|Claymore kills|–|–|–|
|77|Anti-tank mine kills|–|–|–|
|78|Remote mine kills|–|–|–|
|79|Rocket launcher kills|–|–|–|
|80|Shotgun kills|–|–|M C S|
|81|Sidearm kills|–|–|M C S|
|82|Sniper rifle kills|–|–|M C S|
|83|Submachine gun kills|–|–|M C S|
|84/85|Turret gun / rocket kills|–|–|–|
|86/87|Vehicle / vehicle weapon kills|–|–|M C S|
|88|Seconds played|–|–|M C S|
|89|Battles completed|–|–|M C S|
|90/91|Wins attacking / defending|–|–|M C S|
|92/93|Losses attacking / defending|–|–|M C S|
|94/95|Major / minor wins|–|–|M C S|
|96/97|Major / minor defeats|–|–|M C S|
|98/99|Squad leader wins / losses|–|–|M C S|
|100/101|Platoon leader wins / losses|–|–|M C S|
|102/103|Team leader wins / losses|–|–|M C S|
|104/105/106|First / second / third MVP place|–|–|–|
|107|Squad MVP|–|–|–|
|108|Spawns|–|–|M C S|
|109|Combat drops|–|–|M C S|
|110|Directive matches won|–|–|–|
|111/112|Air strikes ordered / kills|–|–|M C S (111)|
|113/114|Mortar bombardments ordered / kills|–|–|M C S (113)|
|115|Precision air strikes ordered|–|–|M C S|
|116|Surveillance UAVs ordered|–|–|M C S|
|117|Sensor networks ordered|–|–|M C S|
|118/119|Signal / communications jamming ordered|–|–|M C S (118)|
|120|Rapid resupplies ordered|–|–|–|
|121|Satellite sweeps ordered|–|–|M C S|
|122|Tactical strikes ordered|–|–|M C S|
|123|Blockades ordered|–|–|M C S|
|124|Strategic charges ordered|–|–|–|
|125|Rapid deployments ordered|–|–|M C S|
|126|Supply line strikes ordered|–|–|–|
|127|Gas bombardments ordered|–|–|M C S|
|128|Strafing runs ordered|–|–|M C S|
|129|Guided artillery ordered|–|–|M C S|
|130/131|Interdiction objectives secured / MVP|–|–|M C S (130)|
|132/133|Escalation primary secured / desecured|R|–|M C S|
|134|Escalation enemy faction killer|R|–|M C S|
|135|Escalation quick victories|R|–|M C S|
|136|Escalation MVP|R|–|M C S|
|137|Escalation enemy faction killer ribbons|R|–|M C S|

## Counting rules

The credits below are replacement rules inferred from the names and existing
authoritative events. The 2.12 data establishes names and IDs. It does not
establish every scoring condition. The engine uses its own keys internally.
Only the output of the 1793 converter is stored in Horizon.

* Kills and deaths use the existing collapse event. A revive permits a
  later collapse. Enemy kills advance a streak, death or departure ends it.
  A friendly kill never increases it. Count class and head region on the
  resolved lethal hit, using the configured 2.12 item category and combat
  regions. ID 72 covers qualified frag damage. IDs 86 and 87 cover credited
  vehicle collisions and mounted primary kills.
* Count direct ground and helicopter deaths once on the transition from
  live to destroyed when the acting player matches the last attacker.
  Count a hostile escort or helicopter in the total and in its subset.
  Do not assume an unassigned explosion, delayed destruction, turret kill
  or another player's final hit belongs to the current player.
* ID 38 counts credited healing units when Horizon acknowledges a teammate
  heal. ID 39 uses the self-healing tick's units. ID 42 credits the eligible
  repair that returns a vehicle to full health. Existing revive, assist,
  objective, repair and Escalation callbacks retain their own policy and
  catalog requirements. ID 130 follows the Interdiction primary-secured
  reward. Order counts follow accepted command and strategic activations.
* Count whole seconds after entering a running match. Checkpoint every
  30 seconds and flush on release or outcome. Count a spawn on its delta
  and a drop on its parachute spawn. At outcome only entered, claimed
  participants receive a battle, a major/minor outcome and their current
  leadership outcome. Leaving early preserves earned counters without
  manufacturing a result. Record attack/defence only for asymmetric modes.
  Derive wins as 94 + 95 and losses as 96 + 97 within each mode/faction.
* There is no guessed credit for missing rows. In particular weapon
  accuracy, hits and shots belong to separate weapon statistics. A reader
  can calculate kills divided by deaths when deaths are positive. The
  native scaling and zero-death rule for ID 32 remain unresolved.

## Persistence and replay

The worker sends an absolute sparse sheet as one `career_statistics` reward
with one unit. Each envelope carries one mode and positive signed 32-bit
values indexed by 1793 ID, never a career history. The existing batch
limit is 32 rewards. The event ID covers the reward match, reservation,
mode and ordered counters. Horizon checks the admission owner, protocol,
world, player and character. A statistics acknowledgement retires just
that envelope. It awards no XP and cannot reset an XP snapshot.

`StoredCharacter.CareerMatches["world-<world>-<reward match>"]` holds
the per-ID maximum received for that character and match, never a sum
of checkpoints. Each update is a locked character-store transaction.
Duplicate, earlier and reordered deliveries converge even after a store
restart or XP ledger pruning. A different mode for the same key fails.
The retained match ID is the reward identity, independent of DME slot.
XP acknowledged after departure can advance the old sheet, including
after an empty world reset. `CareerByMode` groups by `"<mode>/<faction>"`
using the character's faction. Totals use 64-bit integers.

The worker outbox is bounded and in memory. Replaying a delivered sheet
after a restart is safe. A process crash before delivery, a discarded
outbox or a sustained overflow can still lose uncommitted events. A
new reward match ID is a separate match. The storage cost grows by a
sparse row per played match. The JSON backend and PostgreSQL-to-JSON
export retain the existing 1 MiB limit. Over-limit writes fail, so use
database backups for long-running stores and monitor growth.

Migration 0005 adds nullable `mag.characters.career_matches` (jsonb).
Its digest is tracked in `mag.additive_migrations`. The combined ledger
is validated on startup. This leaves the original schema ledger at 4
because the previous reader rejects higher versions. Its named-column
updates leave the new column alone. The JSON equivalent is
`careerMatches`. Character-store import, export, verification, JSON
backups and PostgreSQL administrative before-images include this field.
Use the new tools for backup and restore. See [admin CLI](admin-cli.md)
for the existing commands. `mag-admin character show <character> [--slot N]`
prints totals and one row per mode/faction. The existing experience
line supplies ID 1.

## Which client reads what

* Match and results use 0x0215. The final local sheet sets its last bit
  before 0x0216. See [the live wire adapter](retail-v212-integration.md).
  The 2.12 executable's scoreboard keys at file offsets
  `0x11f2c60–0x11f2d38` include XP, kills, deaths, assists, streak and ratio.
  A result packet carrying a value does not establish that the UI displays it.
* The card's 0x023F/0240 and 0x0241/0242 are game presence and online
  status. The 0x024D and 0x0267 character records already carry progression.
  They have no identified general counter array. The 1793 review found
  no MAG plugin call assigning IDs to MediusGetLadderStatsWide. The generic
  Medius handler remains unchanged. No global rank or percentile is supplied.
* The separate character query command is at file offset `0x11f3af8`.
  The 2.12 query builder at address `0x72e850` uses `PlayerID` and
  `gameMode`. The response readers at `0x72e7d8` and `0x72d9bc` walk
  nested XML and look up named decimal values. The lookup at `0x726448`
  bounds the character IDs at 137. The backend interprets PlayerID as
  the public character ID and query families 0 and 1 as character totals.
  These are **inferences** requiring a client check. Values are clamped
  to signed 32-bit on output. Other families and the separate weapon
  fields at offsets `0x11f3e60–0x11f3e90` are unsupported.
* The login fields and reply reader at `0x11e5b8–0x11e628` and
  `0x11fd1c–0x11fe70` inform the provisional login reply. The backend
  checks for an online MLS account. This is a presence check only.
  It issues no credentials. Character totals are public to anyone with
  access to the read endpoint. No write, session or private profile
  access is granted.

The label source is retail 2.12 `scripts/character_stats.zpr` (42,019 bytes,
SHA-256 `8950038ec97a3ddc82d160ed0c13abca32a6c7d4c11e2e7a2c1b28ab647b438a`).
The projector joins by stat key, never by list position. Of 153 rows, 134
have SVO labels and 130 match indexed IDs. IDs 0, 2, 3, 7, 8, 12, 119 and
126 lack a matching label. The four extra names are three faction kill
helpers and an Escalation minimum. They have no character wire IDs.
Keep both inputs and the output private.

```sh
python3 -I tools/extraction/project-v212-career-statistics.py \
  --elf /private/input/mage_g.elf --rules /private/input/retail-v212-rules.json \
  --output /private/output/career-labels.json
```

## Enable on an existing retail 2.12 world

Use matching Horizon and gameplay builds. On the worker set
`MAG_GAMEPLAY_PROTOCOL_1793=1`. Keep the selected mode's own 2.12 world
resources and its existing authored rewards. On main Medius use
`MagApplicationId=20231`, `MagProtocolVersion=1793`, the full character
manifest and the following settings for one local worker. Omit
`MAG_WORLD_REGISTRY`. These filenames assume the matching catalog set in
`/data`. Keep other members required by that manifest.

```sh
MAG_CHARACTER_BOOTSTRAP_PROFILE=/data/retail-v212-lobby-profile.json
MAG_RETAIL_ARMORY_CATALOG=/data/retail-v212-lobby-armory.json
MAG_PROGRESSION_CATALOG=/data/retail-v212-lobby-progression.json
MAG_TRAINING_COMPLETION_CATALOG=/data/retail-v212-lobby-progression.json
MAG_RETAIL_SKILL_CATALOG=/data/retail-v212-lobby-skills.json
MAG_LOCAL_DME=1
MAG_V212_LOCAL_GAMEPLAY=1
MAG_CAREER_STATISTICS_212=1
```

There is no extra mode switch. Omit the statistics flag or set it to
`0` to preserve the old admission. Invalid values and enabling without
the full 1793 profile fail startup. The worker requires authenticated
character progression. The same settings cover the following native
mode numbers from `protocol_v212/live.rs`.

| Mode | ID | Specific checks in addition to the common counters |
|---|---:|---|
| Sabotage | 0 | Plant/defuse, attack and defence results |
| Acquisition | 2 | Escort capture/delivery, attack and defence results |
| Domination | 4 | Structures, helicopter damage, attack and defence results |
| Escalation | 1 | Three-team result and 132–137 under the existing conditions |
| Interdiction | 3 | Capture 130 when primary-secured rewards are enabled |

For the **optional download**, set both variables on main Medius.

```sh
MAG_CAREER_PORT_212=10492
MAG_CAREER_LABELS_212=/data/career-labels.json
```

The label file must be 3,560 bytes with SHA-256
`f94dc1c71197bfc43c4a4ff98629cb9e97ac34f8f645bc6d1d6a000f0885ca87`.
An incomplete pair, invalid file or bind failure stops startup. An operator
must provide an HTTPS route reachable on **the client's loopback**, for
example MAPS `MagSvoUrl=https://127.0.0.1:10493/`, with the final slash.
The server-side destination is `http://127.0.0.1:10492/` on main Medius.
No proxy, TLS trust setup or tunnel is bundled. Preserve query/form fields
and paths for `/account/SP_Login_Submit_MAG.do`,
`/account/Account_Logout.do` and `/stats/Stats_CareerStatsByID.do`.
Do not record login contents or forward credentials. Leave the URL and
both endpoint variables unset for persistence without a download service.

## Live acceptance still required

1. Record the starting totals. Enter each mode with two test characters.
   Score two assault-rifle kills without dying, one headshot, then die.
   Expect deltas 14=2, 71=2, 28=1 and 16=1, and a best streak of at least
   two. Compare results with the worker's 0x0215 and 0x0216 output.
2. Heal and revive an ally, repair damage and perform the mode action in
   the table. Check the relevant IDs with `mag-admin character show`.
   Look for `Gameplay career statistics committed` with the character,
   mode and `duplicate=False`, then worker `career_statistics_committed`.
3. Leave one character early. Finish with the other. Verify only the
   finisher gets 89 and one of 94–97. Reconnect and verify no additional
   increment. A retransmission should log `duplicate=True`.
4. With the HTTPS route configured, open the card and service record.
   Look for `MAG career statistics reply character=` with the expected
   character and compare the visible figures with the stored totals.
   A reply proves only server delivery. Check any leaderboard requests
   separately before assigning slots or ranks.
