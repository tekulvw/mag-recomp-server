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
The authenticated awards callback receives a character with these totals.
Ordinary PostgreSQL account and character reads omit them.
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
|32|Kill/death ratio|–|–|S (derived)|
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
|84/85|Bunker turret gun / rocket kills|–|–|M C S|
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
  regions. ID 72 covers qualified frag damage. In Acquisition and Domination,
  an enemy collapse from a field hospital's turret gun gives 84 and its
  secondary rocket gives 85. The launch records the source because the
  shooter can leave the seat before impact and infantry launchers share
  the blast code. ID 86 covers vehicle collisions. APC, truck and escort
  gun kills give 87, including vehicle gun kills in Interdiction. Earlier
  totals cannot distinguish the two kinds of gun.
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
  60 seconds and flush on release or outcome. Count a spawn on its delta
  and a drop on its parachute spawn. At outcome only entered, claimed
  participants receive a battle, a major/minor outcome and their current
  leadership outcome. Leaving early preserves earned counters without
  manufacturing a result. Record attack/defence only for asymmetric modes.
  Derive wins as 94 + 95 and losses as 96 + 97 within each mode/faction.
* Weapon accuracy, hits and shots belong to separate weapon statistics.

## Career kill/death ratio

Horizon calculates ID 32 at read time from all five modes combined. Divide
total enemy kills (14) by total deaths (16), using one as the divisor if
there are no deaths. A character with five kills and no deaths gets 5.00.
An unused character gets 0.00. The worker's `events/statistics.rs::died`
counts a self-kill in both deaths and suicides (17), so it contributes one
death. Leave 17 out of the calculation. Neither snapshots nor career
totals accept a stored 32.

The 2.12 English description identifies average kills per death. The
original career service calculation, suicide accounting and zero-death
rule are unknown. The formula above is our policy. Multiply the fraction
by 10,000, truncate and cap at 2,147,483,647 for the XML. Use 128-bit
integer intermediates on the full 64-bit totals, before any display caps.
For 1 kill and 8 deaths the XML carries 1250. The client divides by
10,000 and formats 0.125 to two places. Expect **0.13** based on the
formatter's decimal rounding branch. Verify on hardware.

### Static 2.12 evidence

* Lines 45–50 of the 2.12 `character_stats.zpr` identify the custom update
  and floating display. The compiled 489979
  `data_scripts_headers.zrb` has ID 32, update type 3 and display type 2
  at file offsets `0xa408e`, `0xa40ea` and `0xa4115`. This is the only
  floating character row. None uses the percentage type. The English
  description is at `0xd9d0` in `data_scripts_english.zrb`.
* In the ELF, virtual addresses `0x72de80–0x72de94` route both character
  families to `0x72dfd0–0x72e04c`. The reader parses decimal integers,
  resolves the XML name at `0x726448` and writes separate value and
  percentile arrays. The callback at `0xaa778` resolves the selected
  row at `0x725a18`, reads the signed word via `0x434758` and takes the
  display type from row offset 52. The switch at `0x7262b4` sends type
  2 to `0x7263ec–0x726420` for single-precision division by 10,000
  and two decimal places. The decimal formatter rounds a discarded digit
  above four up at `0xae42a0–0xae42ac` and `0xae4684–0xae468c`.
* In the 489979 `ui_frontend.zrb` movie at file offset `0x10790`,
  movie offsets `0x3b18e–0x3b204` request each value and percentile by
  account, career and row. The list assigns the value at
  `0x3c254–0x3c26a`. The selected row supplies the name and percentile
  for the comparison at `0x3c3bc–0x3c41c`. No gameplay mode selector
  occurs in this path.
* Match statistics are separate. The 0x0215 dispatch at `0x6c640` calls
  `0x6602c`. Its final sheet path at `0x5cdb0–0x5ce20` copies supplied
  values by ID. The worker omits 32. The results display filter at
  `0xa24a4–0xa24f4` excludes it because its XP multiplier is zero
  (`0x728938` dispatches to `0x728a64` for 32). The scoreboard instead
  maps 14 and 16 to slots 3 and 5, skipping 17 and 32 (`0x5c710–0x5c784`).
  It computes slot 7 as **kills / (deaths + 1)** even with positive
  deaths (`0x5c834–0x5c8b0`, also `0x5d854–0x5d8b0`). With zero deaths
  the result is the kill count. This separate value does not supply
  the career page.

## Career percentiles

Every named character and weapon field in the 1793 career XML includes an
integer `percentile`. The 2.12 executable identified above reads that optional
attribute as base ten and defaults to zero (addresses `0x72dd80–0x72de28`,
`0x72de98–0x72df34` and `0x72dfd0–0x72e04c`). Its UI callbacks at
`0x0aa5c0` and `0x0ab060` retrieve a signed 32-bit integer and format it
as decimal, adding a percent sign in the weapon callback. These paths can
represent 0 through 100. Those readers and callbacks show no scaling,
range clamp or reversal for deaths. The interpretation below is server
policy inferred from the 2.12 comparison text. It does not establish how
the original service selected players.

* Count each undeleted character with positive progression XP or at least
  one completed battle (89) once, across accounts, slots, factions and all
  five modes. This excludes empty slots and unused characters. A departure
  with XP counts even without a completion. Count missing values as zero.
* Exclude the requested character by ID. Divide 100 times the number of
  peers with a strictly smaller value by the number of peers
  and round down. Cap at 99 to avoid displaying “more than 100%” in
  the comparison text. Against 1, 2 and 9, a 2 earns 33 and a 10 earns
  99. With no peers send zero. Higher means more, including deaths.
* Compare the same capped totals and truncated weapon accuracy as the XML.
  Each item uses all eligible peers, including those with no shots.
  For ID 32 compare exact fractions by cross-multiplication before
  truncation or saturation. For example, 12501/100000 beats 1/8 although
  both encode as 1250. Unmatched items and zero-only names keep zero
  for both value and percentile.

The configured endpoint refreshes at startup and ten minutes after each
success. No additional flag or migration is needed. JSON uses its existing
bounded document and whole-file validation. PostgreSQL scans up to 256
IDs per page in increasing order on one statistics connection and skips
deleted characters. Each page runs in a separate implicit transaction with a
one-second local statement timeout. The complete refresh has a 75-second
budget. The plain read takes no row locks. Releasing its ACCESS SHARE
lock between pages gives a waiting ALTER TABLE a chance to run before
saves queued behind it reach their three-second deadline. Refreshes use
neither the gameplay connection pool nor its outage backoff.

The endpoint publishes only after finishing all pages. Pages can observe
different commits. A peer change after its ID was read can take until
the next refresh to appear. Each populated field retains 99 thresholds
for each of three cases and one byte per character. To earn p percent
among N peers, the comparison value must beat the value at position
⌈p × N / 100⌉ in sorted order (one-based). The byte records where
removing a member's old sample shifts the thresholds to the next value.
This excludes self even after a score changes. A character absent from
the snapshot compares against all its members.

* Malformed PostgreSQL totals, including overflow across modes and rows
  over 512 KiB of JSONB text, exclude the affected character. Look for
  `MAG career percentiles skipped rows=` when the count changes, including
  a return to zero. An individual character read can still return HTTP 503.
* The builder allows 131,072 eligible characters and 6,291,456 cells.
  Round the population up to a multiple of 1,024 and multiply by the
  number of fields with any positive value, counting the ratio as four
  cells for its two 64-bit counters. This limits sample blocks
  to 24 MiB and ranks to 6 MiB per snapshot. With 542 counters plus K/D,
  11,264 characters fit.
  Exceeding either limit aborts the refresh with `reason=capacity`.
* On failure the previous snapshot can serve until one hour after
  publication. Retry after 15, 30, 60 and then 120 seconds until success.
  Without a usable snapshot readable pages show zero. Look for
  `MAG career percentiles unavailable reason=` when the reason or fallback
  changes (`fallback=last-good` or `fallback=0`). A pending page cannot
  suppress the first error. `MAG career percentiles ready characters=`
  confirms publication and `MAG career statistics reply gameMode=`
  confirms a server reply. Check rendering with a real client.

## Match-end order for awards

The separate ribbons implementation evaluates the result before the worker
records it. Pass the deciding tick's `now` through `match_result_reward` to
`match_awards` in every mode. Use the following order.

1. Copy the actor's absolute match counters. Overlay
   `self.career_result_counters(actor, end, now)` by key. These are absolute
   **engine** values for time, completion, side, severity and held role.
   Convert the combined keys once with `stat_to_v212`. Disabled or legacy
   admissions contribute no overlay.
2. Include outstanding and terminal objective credits for this character
   and match once. Include Escalation's deciding step and result credits.
   If the rules use healing, include the units from any unacknowledged
   `TeammateHealed` reward in 38 for enabled characters. This credit lives
   in `RoundParticipation::settle`, outside `RewardKind::statistic`.
   Keep the ribbons fallback for absent outcomes and its Interdiction
   maximum of 130 and 44. Evaluate against the original admission baseline.
   A squad leader entering with 99 wins now contributes 1 to ID 98 on the
   winning tick, qualifying for Gold Command on win 100.
3. Validate and record before mutating live counters. Apply the mode credits,
   install the same absolute outcome values and queue the career sheet.
   A failed write must leave the actor and outbox unchanged. Late receipts
   can advance that sheet. Values only known from a future XP receipt are
   unavailable to an earlier award decision.

This branch supplies the preview and settlement. Award evaluation and
delivery require the ribbons integration.

## Persistence and replay

Horizon requests statistics only from a 1793 worker advertising
`career_statistics_v1`. A previous worker gets the old admission shape.
A worker with both protocol 1793 and career counting enabled advertises
support before the first protocol selection. A configured 1740 world
omits it and rejects requests to count statistics.
Startup discovery and `configure_match` omit sheets so a rolled-back
lobby can parse both before binding. On enabled workers the lobby adds
`"career_statistics":true` to subsequent receipt and owner-cleanup polls.
The worker still requires the configured identity fence where applicable.
Only live scoreboard changes trigger live rows. The worker sends changed
absolute sheets every minute, at release and on outcome. An XP receipt
can also advance an already closed participant's sheet. Quitting before
the outcome preserves earned counters but gives no completion, win or loss.

The optional `career_statistics_subscription_v1` capability allows Horizon
to send `"career_statistics":true` on `subscribe_world` when both ends opt in.
The flag is diagnostic. It never enables a character or retrieves a sheet.
On each accepted stream a configured worker missing that signal logs
`career_statistics_lobby_missing`. An older lobby can omit the signal even
when it requests sheets. An enabled lobby whose worker lacks
`career_statistics_v1` logs `Gameplay career statistics enabled on lobby`
once on acknowledgement. Neither warning repeats on heartbeats or polls.

The worker retains one pending sheet per reward match and character.
A newer sheet replaces the old one before marking it queued. A late
acknowledgement retires only its own version. XP gets the first 32 slots
in each reply and statistics fill unused slots. Without
`--per-recipient-reply-budget` the worker also limits the serialized sheet
rewards to 32 KiB of the 131,072-byte reply. A negotiated poll that runs
out of bytes before filling 32 slots includes `"more_statistics":true`.
Horizon keeps released owners until it receives a complete list. Use
matching builds because an earlier strict parser can refuse this field.
Statistics use a separate Horizon task and PostgreSQL pool. Results and
the eight-match limit ignore statistics. Polls rotate through waiting
sheets so a full batch of failures cannot hide later rows. Horizon
acknowledges pruned matches and permanent `character-not-owned` refusals
after validating admission,
logging `Gameplay career statistics retired reason=` once on successful
retirement. Temporary failures leave the sheet pending. The outbox is
in memory. Losing the worker or discarding its owners can lose
undelivered counters. Already committed versions replay
safely with the original match identity.

Migration 0005 creates `mag.career_totals` per character and
`mag.career_sheets` per character and match. The latter cascades on
deletion of the matching `mag.match_progress` row. For an owner without
XP, the store first commits an empty retention row so the first XP
write can proceed during a blocked statistics update. A transaction locks
statistics writers for that character, checks ownership and pruning,
then adds only positive differences from the stored maxima. ID 19 takes
the maximum. A mode change for the same key fails. `mag.match_history`
prevents reopening a pruned match. XP writes omit statistics and sibling
characters. The additive ledger holds migrations from 0005 onward so
schema-four readers still see 0004. Migration 0005 runs even with counting
off. Sign-in, public lookups, character saves and XP never query the
PostgreSQL totals table. Downloads, explicit admin character details and
sheet settlement use the statistics pool. Full backups and comparisons
always preserve career data. Statistics timeouts do not trigger the
gameplay database backoff. This replaces the unreleased 0005 draft.
A database that applied that draft will fail the digest check.

With counting on or off, saves lock character rows with
`FOR NO KEY UPDATE` before reading the state they will change. Two such
locks on the same row conflict. The second writer sees the first commit
before applying its own changes. Skipping unchanged siblings compares
against the snapshot taken under that lock, which lasts through commit.
Creation, deletion and restore also retain the account advisory lock.
The weaker lock allows a statistics writer's `FOR KEY SHARE` to coexist
with nominations and XP. The disabled-store regression races nominations
and XP for the same character and checks that both changes survive.
An applied character purge upgrades just the deleted character's lock to
`FOR UPDATE`, waits for statistics writers and reads its totals in the same
transaction for `mag.admin_changes.before.career`, even with counting off.

A missing or unreadable JSON document defers settlement until a retry.
Only a readable document can establish that the character is no longer
owned. JSON uses `career` totals and a `careerSheet` on the corresponding
reward progress row. It retains at most eight open statistics-only rows
per character, with an admission time cutoff to refuse stale deliveries.
Rows with XP follow existing reward retention. JSON still locks and
replaces a whole file. The 1 MiB limit also applies to JSON exports.
Use database backups for large populations. The [admin CLI](admin-cli.md)
includes totals and mode/faction breakdowns in
`mag-admin character show <character> [--slot N]`. Each character has
one faction. ID 1 uses its progression XP.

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
  Medius handler remains unchanged. Percentiles are confined to career XML.
* The separate character query command is at file offset `0x11f3af8`.
  The 2.12 query builder at address `0x72e850` uses `PlayerID` and
  `gameMode`. The response readers at `0x72e7d8` and `0x72d9bc` walk
  nested XML and look up named decimal values. The lookup at `0x726448`
  bounds the character IDs at 137. The 2.12 reader uses query families
  0 and 1 for character totals and 2 through 7 for weapon fields. These
  are download groups, independent of the gameplay mode IDs. Both
  character groups return the same 134 fields. Each weapon group returns
  the same 452 fields. Unsupported names have zero values. XML values
  are whole numbers capped at signed 32-bit.
* The login fields and reply reader at `0x11e5b8–0x11e628` and
  `0x11fd1c–0x11fe70` inform the account/status XML. The replacement
  client's forwarding contract strips login parameters and sends only
  the ticket. The server interprets PlayerID as the character ID. No
  confirmed public subset was found, so only the signed-in account's
  own active characters are readable. Cross-account, deleted, malformed,
  clan, weekly, monthly and unsupported requests get 404. A missing,
  expired or invalid session on a protected route gets 401 for re-login.

The label source is retail 2.12 `scripts/character_stats.zpr` (42,019 bytes,
SHA-256 `8950038ec97a3ddc82d160ed0c13abca32a6c7d4c11e2e7a2c1b28ab647b438a`).
The projector joins by stat key, never by list position. Of 153 rows, 134
have SVO labels and 130 match indexed IDs. IDs 0, 2, 3, 7, 8, 12, 119 and
126 lack a matching label. The four extra names are three faction kill
helpers and an Escalation minimum. They have no character wire IDs.
The weapon source is the 2.12 weapon statistics script (7,094 bytes,
SHA-256 `47835d84c079a58f22aa0e12a6c4f023dc31e5191a42807dfe5717f2da606608`)
and label components at ELF file offsets `0x1258c80–0x1258cd7`. The
projector joins by case-insensitive item name to the 2.12 item catalog.
103 of 113 slots match. The remaining ten return zero. Keep all inputs
and the output private.

Weapon attribution is inferred. Count credited kills and accepted
hostile hits for identified weapons. Estimate shots from same-magazine
decreases on accepted on-foot primary or secondary ammunition updates.
Reloads, missing ammunition, pellets and firing between updates can skew
the result. Encode accuracy as 10,000 times hits divided by shots,
truncated and capped at 10,000, or zero without observed shots. The
2.12 reader maps the accuracy suffix to weapon field 3 at `0x72d478–0x72d494`.
The callback at `0xab40c–0xab450` selects integer display for fields 0–2
and type 4 for field 3. That formatter at `0x7262c8–0x726304` divides
by 10,000, multiplies by 100 and prints two decimals and a percent sign.
Thus 5000 represents 50.00%. Percentile attributes remain whole percents.
The server estimates shots. Rendering of weapon accuracy still needs
client verification.

```sh
python3 -I tools/extraction/project-v212-career-statistics.py \
  --elf /private/input/mage_g.elf --rules /private/input/retail-v212-rules.json \
  --items /private/input/retail-v212-items.json --output /private/output/career-labels.json
```

## Enable on an existing retail 2.12 world

Use matching Horizon and gameplay builds. On the worker set both
`MAG_GAMEPLAY_PROTOCOL_1793=1` and `MAG_CAREER_STATISTICS_212=1`.
The worker rejects an invalid statistics value or enabling it without
protocol 1793. Keep the selected mode's own 2.12 world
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

There is no extra mode switch. Omit the statistics flag on both processes
or set it to `0` to preserve the old admission. Invalid values and enabling
without the full 1793 profile fail Horizon startup. The worker requires authenticated
character progression. The same settings cover the following native
mode numbers from `protocol_v212/live.rs`.

| Mode | ID | Specific checks in addition to the common counters |
|---|---:|---|
| Sabotage | 0 | Plant/defuse, attack and defence results |
| Acquisition | 2 | Escort capture/delivery, attack and defence results |
| Domination | 4 | Structures, helicopter damage, attack and defence results |
| Escalation | 1 | Three-team result and 132–137 under the existing conditions |
| Interdiction | 3 | Capture 130 when primary-secured rewards are enabled |

### Optional authenticated downloads

On main Medius reuse the lobby's `MAG_PORTAL_TICKETS=required`,
`MAG_PORTAL_TICKET_KEYS` and `MAG_PORTAL_TICKET_AUDIENCE`. Add

```sh
MAG_CAREER_PORT_212=10492
MAG_CAREER_LABELS_212=/data/career-labels.json
MAG_CAREER_BIND_212=127.0.0.1
```

The bind IP defaults to loopback. The labels must be 15,686 bytes with
SHA-256 `c32e0fbd7d88cc2b8741829881d669d37f816441bf8477ed38805132dbfb268e`.
Incomplete settings, invalid labels and bind failure stop startup.
For persistence alone omit all three settings and leave the URL empty.

Set MAPS `MagSvoUrl=https://mag-stats.invalid:443/svo/` exactly. The
enabled replacement client maps this reserved name to its server.
Loopback URLs remain available. The operator supplies trusted HTTPS
and proxies to `http://127.0.0.1:10492/`. Both path forms with and
without the leading `/svo` work. Preserve the method, query, cookies,
body and Content-Length. Disable caching and sensitive request logging.

Keep the backend private. The proxy must buffer the entire request before
opening an upstream connection, reject bodies over 256 bytes, and send
one fixed-length HTTP/1.x request per connection. Keep headers within
8 KiB. Limit requests by the player's socket IP at the proxy. Suggested
lab starting limits are 10 requests/s with a burst of 16 and 1 login/s
with a burst of 4 per IP. Adjust for shared addresses after measuring.
Set short client header and body timeouts. Strip client-supplied forwarding
headers. The backend ignores forwarded addresses.

Headers and body share a one-second deadline. After four incomplete
reads per socket peer or 32 overall, new reads get only 150 ms for the
proxy to deliver the buffered bytes. At 64 per peer or 96 overall the
oldest incomplete read is displaced. A request already available in full
bypasses that queue. Writes have a separate one-second deadline.

Eight sign-ins can run with 32 more waiting, separate from eight
anonymous slots. For signed-in reads, up to two requests run and eight
wait per account across all its sessions. The server admits at most 80
signed-in requests including waiters. It acquires the account slot first,
then one of 16 global slots. Each slot wait is limited to 500 ms, except
that anonymous requests never queue. A career read has 750 ms including
pool acquisition. These limits are server policy.

Full queues, deadlines and failed reads return HTTP 503 with an empty
body and `Connection: close`. Only a missing, unknown or expired session
on a protected route calls for 401. In the replacement client's
`src/mag_stats_service.cpp` (stats-route revision `4972c103`, lines
424–446), 401 triggers a single re-login and retry. A second 401 discards
the session. A direct 503 leaves it intact and reports a failed page.
`MAG career statistics read unavailable error=` gives an exception class
without identity or request data. The backend logs at most one such
failure per five seconds and one successful reply per query family per
five seconds.

* POST `account/SP_Login_Submit_MAG.do` with the raw lobby ticket and
  no query. The lobby verifier checks signature, identity, audience and
  validity times. The signed ticket has no application field. Application
  20231 and protocol 1793 are enforced at startup. Repeated valid tickets
  receive fresh sessions without consuming a MAS login. One Secure,
  HttpOnly cookie holds a random 32-byte token. A fifth session evicts
  that account's oldest. At 4,096 total sessions a new login replaces
  an expired session or the oldest remaining session. Sessions expire
  after one hour or at ticket expiry, whichever comes first. GET or POST
  `account/Account_Logout.do` ends the session.
* GET `stats/Stats_CareerStatsByID.do?PlayerID=1&gameMode=0` uses
  unsigned decimal fields, at most ten digits each. Duplicate and
  extra fields are rejected.
* To share authentication with ribbons, pass a
  `Func<StoredCharacter, byte[]>` as `awards` to
  `MagCareerEndpoint.StartConfigured(log, awards: handler)`.
  GET `stats/Stats_BinaryStatsDownload_Submit.do?accountID=1&gameMode=0&blobType=1`
  uses the same ownership check, interpreting accountID as a character
  ID for this route. Return the encoded award body or null for 404.
  Without a handler the route returns 404 to authenticated callers.
  The ribbons service owns encoding and registration.

## Local storage check

With a disposable PostgreSQL server configured via `MAG_TEST_POSTGRES`,
set `MAG_REQUIRE_POSTGRES_CHECKS=1`. The synthetic `postgres 2.12`
checks hold a statistics trigger until XP and nominations commit, block
totals to test timeout, recovery and XP isolation, and exercise damaged
totals, ordinary account reads and concurrent saves. Percentile checks
cover changed scores, ties, deleted characters, retry and expiry, damaged
rows, the dense memory limit and a sparse 100,000-character scan. The
isolation check stalls the refresh, queues an ALTER TABLE, then saves
a character while the original blocker still holds the totals lock.
Loopback tests exercise 32 sign-ins and all eight query families plus medals. On both
JSON and PostgreSQL, a second account reads 30 times during each burst
of 32 or 64 requests from the first account at both 16 and 32 concurrent
requests. Set `MAG_TEST_CAREER_CAPACITY=1` for the additional
loopback check with 4,200 retries and a full global session table.
Set `MAG_TEST_LONG_CAREER_STALL=1` to hold the trigger for two more
minutes. Only this test extends its writer timeout. Each test creates
and drops its own database.

## Live acceptance still required

1. Record the starting totals. Enter each mode with two test characters.
   Score two assault-rifle kills without dying, one headshot, then die.
   Expect deltas 14=2, 71=2, 28=1 and 16=1, and a best streak of at least
   two. Compare results with the worker's 0x0215 and 0x0216 output.
2. Heal and revive an ally, repair damage and perform the mode action in
   the table. Check the relevant IDs with `mag-admin character show`.
   Look for `Gameplay career statistics committed` with the mode
   and `duplicate=False`, then worker `career_statistics_committed`.
3. Leave one character early. Finish with the other. Verify only the
   finisher gets 89 and one of 94–97. Reconnect and verify no additional
   increment. A retransmission should log `duplicate=True`.
4. With the HTTPS route configured, open the card and service record.
   Look for `MAG career statistics reply gameMode=` with the expected
   query family and compare the visible figures with the stored totals.
   A reply proves only server delivery. Check any leaderboard requests
   separately before assigning slots or ranks.
5. Select K/D in STATS. With one kill and eight deaths expect 0.13.
   With three eligible peers at 0/1, 2/16 and 1/1 expect 33% after
   `MAG career percentiles ready characters=4` and a fresh download.
   Check a deathless character and repeat after a self-kill. Confirm
   deaths increase once and the career ratio uses all modes combined.
