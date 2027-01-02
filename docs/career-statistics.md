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

## Inventory before this change

Source for **every ID** is the indexed 2.12 character stat key table in
`mage_g.elf` (SHA-256 `705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3`,
file offset `0x15fcd4c + 4 * id`). Names below describe the keys in our own
words. Meanings are inferred from those keys. The separate display-name
table reverses the two assist/destruction pairs at 22–23 and 25–26.
No accuracy, shot count, hit count, mode or faction subscript occurs here.

**R** means counted and sent to match results via CharacterStats 0x0215,
terminated by 0x0216. **L** also has live updates. **P** means saved as
progression, **–** means absent. This describes server publication, not
confirmed screen rendering. No career stat download, card or ladder mapping
is established for any row. Sources for coverage are events/statistics.rs,
progression.rs, objective_counters.rs, repair_rewards.rs, events/escalation.rs,
match_flow.rs and protocol_v212/live.rs. Escalation conditions are in
[Escalation gameplay](escalation-gameplay.md#rewards-and-statistics).

| ID | Name and meaning | Counted and sent | Saved as stat |
|---:|---|---|---|
|0|No statistic|–|–|
|1|Lifetime XP|R|P|
|2|Battle XP|L|–|
|3|Raw battle XP|Copy of 2|–|
|4|FRAGO bonus points|L|–|
|5|Victory bonus|L|–|
|6|Ribbon count|–|–|
|7|Directive bonus|–|–|
|8|Auto-match bonus|–|–|
|9|Leadership points|L|P|
|10|Shadow War bonus|–|–|
|11|Veteran level bonus|–|–|
|12|Happy hour bonus|–|–|
|13|Cash awarded|–|–|
|14|Enemy kills|L|–|
|15|Kill assists|L|–|
|16|Deaths|L|–|
|17|Suicides|L|–|
|18|Friendly kills|L|–|
|19|Longest kill streak|–|–|
|20|Long-range kills|–|–|
|21|Paratroopers killed|–|–|
|22|Enemy vehicles destroyed|–|–|
|23|Vehicle assists|–|–|
|24|Escort vehicles destroyed|–|–|
|25|Enemy turrets destroyed|–|–|
|26|Turret assists|–|–|
|27|Friendly vehicles destroyed|–|–|
|28|Headshot kills|–|–|
|29|Enemy helicopters destroyed|–|–|
|30|Finishing moves|L|–|
|31|Gas kills|–|–|
|32|Kill/death ratio|–|–|
|33|Field supports killed|–|–|
|34|Rapid assaults killed|–|–|
|35|Snipers killed|–|–|
|36|Direct actions killed|–|–|
|37|Commandos killed|–|–|
|38|Healing given to others|–|–|
|39|Self healing|–|–|
|40|Revives|L|–|
|41|Repair units|L|–|
|42|Vehicles repaired|–|–|
|43|Primary activations|L|–|
|44|Primary objectives secured|L|–|
|45|Primary completions|L|–|
|46|Secondary completions|L|–|
|47|Tagged completions|L|–|
|48/49|Defensive emplacements destroyed / repaired|L|–|
|50/51|Bridges destroyed / repaired|L|–|
|52/53|Fortifications destroyed / repaired|L|–|
|54/55|Gates destroyed / repaired|L|–|
|56/57|Mortars destroyed / repaired|L|–|
|58/59|Sensor networks destroyed / repaired|L|–|
|60/61|Anti-aircraft destroyed / repaired|L|–|
|62/63|Motor pools destroyed / repaired|L|–|
|64/65|Escort vehicles captured / delivered|L|–|
|66/67/68|Charges planted / detonated / defused|L|–|
|69/70|Mines deployed / disarmed|–|–|
|71|Assault rifle kills|–|–|
|72|Grenade kills|–|–|
|73|Grenade launcher kills|–|–|
|74|Knife kills|–|–|
|75|Machine gun kills|–|–|
|76|Claymore kills|–|–|
|77|Anti-tank mine kills|–|–|
|78|Remote mine kills|–|–|
|79|Rocket launcher kills|–|–|
|80|Shotgun kills|–|–|
|81|Sidearm kills|–|–|
|82|Sniper rifle kills|–|–|
|83|Submachine gun kills|–|–|
|84/85|Turret gun / rocket kills|–|–|
|86/87|Vehicle / vehicle weapon kills|–|–|
|88|Seconds played|–|–|
|89|Battles completed|–|–|
|90/91|Wins attacking / defending|–|–|
|92/93|Losses attacking / defending|–|–|
|94/95|Major / minor wins|–|–|
|96/97|Major / minor defeats|–|–|
|98/99|Squad leader wins / losses|–|–|
|100/101|Platoon leader wins / losses|–|–|
|102/103|Team leader wins / losses|–|–|
|104/105/106|First / second / third MVP place|–|–|
|107|Squad MVP|–|–|
|108|Spawns|–|–|
|109|Combat drops|–|–|
|110|Directive matches won|–|–|
|111/112|Air strikes ordered / kills|–|–|
|113/114|Mortar bombardments ordered / kills|–|–|
|115|Precision air strikes ordered|–|–|
|116|Surveillance UAVs ordered|–|–|
|117|Sensor networks ordered|–|–|
|118/119|Signal / communications jamming ordered|–|–|
|120|Rapid resupplies ordered|–|–|
|121|Satellite sweeps ordered|–|–|
|122|Tactical strikes ordered|–|–|
|123|Blockades ordered|–|–|
|124|Strategic charges ordered|–|–|
|125|Rapid deployments ordered|–|–|
|126|Supply line strikes ordered|–|–|
|127|Gas bombardments ordered|–|–|
|128|Strafing runs ordered|–|–|
|129|Guided artillery ordered|–|–|
|130/131|Interdiction objectives secured / MVP|–|–|
|132/133|Escalation primary secured / desecured|R|–|
|134|Escalation enemy faction killer|R|–|
|135|Escalation quick victories|R|–|
|136|Escalation MVP|R|–|
|137|Escalation enemy faction killer ribbons|R|–|
