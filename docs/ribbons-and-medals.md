# Retail 2.12 ribbons and medals

## Award decisions and presentation

The server chooses the awards. In 1793 the end-of-game character sheet is
only part of the results. The client reads separate bits for the awards,
builds a list of ribbon slots for the scoreboard, increments earned counts
and sets medal flags. This answers the announcement part of
[Escalation Q9](escalation-gameplay.md). The award table supplies no
repeat interval. The one-bit representation and the client's increment of
one per set bit support one ribbon per slot per match and one medal per
slot per career.

These are static observations from the 2.12 mage_g.elf, SHA-256
`705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3`.
Addresses below are virtual addresses unless marked as file offsets.

| Evidence | What the client consumes |
|---|---|
| Constructors 0x7123bc and 0x712568, dispatch 0x6c640 with jump table 0x6c6a8 | 0x025d CharacterGameAwards calls 0x60fc8. 0x025e CharacterMedalAwards calls 0x626f0. |
| Vtables 0x1571b88 and 0x1571bb0, writer 0x712334, reader 0x712264 | Each body is five big-endian u32s. Both consumers use the last four as a 128-bit set. Index i selects bit i modulo 32 in word floor(i / 32), least significant bit first. The first word is unused by these handlers. The server sends zero. |
| 0x5b3f8, 0xa2960, 0xa364c, 0xa358c | The results view counts and enumerates the ribbon mask. Its ribbon XP is count times the truncated experience-table rate. |
| 0x70d5c and 0x712d8 | The match handlers increment local ribbon totals and mark earned medals. The medal path at 0x62870 also invokes a UI callback per earned slot. |
| 0x72f7c0, 0x734a2c, 0x734770, 0x735068 | A separate SVO binary query passes accountID, gameMode 0 and blobType 1 to the statistics download path. |
| 0x72f71c, 0x72faf8, 0xac020 and 0xaa1e4 | The service record reads the cached awards blob. Its header bytes are 0x90, 1, 1. Next come 256 big-endian 32-bit ribbon counts and eight big-endian medal words. Total size is 1,059 bytes. |

The chosen publication point is an inference. On receipt of durable settlement
the worker retains the award for the owning character in the originating
round. It sends the local 0x0215 sheet with statistic 6 (ribbon count) and
13 (award cash) when ribbons were earned, then nonempty 0x025d and 0x025e
messages before 0x0216. It consumes that result once. No separate mid-match
ribbon popup or lobby push was established. The 0x0267 record refresh carries
the updated progression and cash. The player card needs the SVO query for
counts. The HTTP framing and timing still need live client confirmation.

## Private input and activation

Run the extractor outside the public output tree, with all three retail 2.12
inputs. It verifies file hashes, parses the script as data and creates a new
file. It refuses to overwrite an existing file.

```sh
python3 -I tools/extraction/extract-v212-awards.py \
  "$SCRIPT_DIR/character_awards.zpr" "$CLIENT_ELF" "$SCRIPT_DIR/experience.zpr" \
  "$PRIVATE_OUTPUT/awards.json"
```

* The 33,908-byte character_awards.zpr, SHA-256
  `6300445245fe1c2552b0099c3a98cc3ba9e473e0fe23466512ce45b122177bf6`,
  has 78 medal slots and 61 ribbon slots. Of these 66 and 48 respectively
  are populated. Ignore the empty slots without renumbering their neighbors.
  The table supplies localization keys, statistic names, thresholds and cash.
  Scope follows the group. Interdiction and Escalation restrictions are
  inferred from the statistic token. Generic rows apply to all five modes.
* The stat key array starts at ELF file offset 0x15fcd4c. Match the complete
  token and use its array index. The Barracks display order is unrelated.
* The 2.12 experience.zpr, SHA-256
  `3eb7cfb93c36cc9dbf508f197c4253a6baf14e83b4f09a572b065e8f8d6b4e97`,
  assigns 5 XP to each ribbon and 0 XP to each medal. Medal cash is zero.
  Each ribbon's cash comes from its own award row.

For **Sabotage, Acquisition, Domination, Escalation and Interdiction**, use
the same catalog with each existing 1793 worker. Put the projected JSON at
the configured file path, outside the repository.

```sh
MAG_GAMEPLAY_PROTOCOL_1793=1
MAG_GAMEPLAY_V212_AWARDS=/data/awards.json
```

The worker checks the complete file against
`4c5a97b4f8398a7b3eb70940e44480f87c8680b8c281338c87ab41d37f1c24cb`.
An absent switch leaves the feature off. A set switch needs 1793 opt-in
and a readable matching file. The worker advertises `v212_awards_v1` only
when configured. A 1740 admission receives no award data.

Main Medius needs the [2.12 character profile](retail-v212-integration.md)
and its matching `MAG_PROGRESSION_CATALOG=/data/retail-v212-lobby-progression.json`.
Keep `MAG_LOCAL_DME=1`, `MAG_V212_LOCAL_GAMEPLAY=1` and no
`MAG_WORLD_REGISTRY`. For a five-world setup keep the existing bridge
hosts below, with the two gameplay settings above on each worker.

| Mode | Main Medius bridge host variable |
|---|---|
| Sabotage | `MAG_GAMEPLAY_HOST` |
| Acquisition | `MAG_V212_ACQUISITION_GAMEPLAY_HOST` |
| Domination | `MAG_V212_DOMINATION_GAMEPLAY_HOST` |
| Escalation | `MAG_V212_ESCALATION_GAMEPLAY_HOST` |
| Interdiction | `MAG_V212_INTERDICTION_GAMEPLAY_HOST` |

The worker handshake checks for the two XP rates. With the existing
`MAG_RETAIL_DEPOT_CATALOG=/data/retail-v212-lobby-depot.json` and
`MAG_V212_EVERYTHING_OWNED=1`, the 2.12 record displays 10,000,000 plus
earned cash, capped at 4,294,967,295. Only the earned cash is persisted.
With the override off, the record displays just the earned balance.

For lobby reads set `MAG_V212_AWARDS_SVO_PORT=18093` on main Medius only.
The listener serves the following path on 127.0.0.1 over HTTP. Four workers
accept query parameters or form POSTs of at most 4,096 bytes. A stalled
body times out after five seconds. PostgreSQL reads the requested live
character by ID. The JSON backend still reads its bounded store file.
The example uses synthetic ID 7.

```text
/stats/Stats_BinaryStatsDownload_Submit.do?accountID=7&gameMode=0&blobType=1
```

Set MAPS `MagSvoUrl` to a client-reachable loopback HTTPS base such as
`https://127.0.0.1:18443/`. This requires an operator-provided HTTPS
frontend on the client side with a route to the listener on the server
side. Forward only the path above and preserve the binary body. This
repository provides no certificate, route or other SVO handlers. Without
that route the player card cannot retrieve the stored counts. An unknown
or deleted character gets HTTP 404. A real character with no awards has
an empty record.

When integrating the career statistics lane, keep one client-facing HTTPS
base. Route the binary awards path to port 18093 and the separate login,
logout and career query paths to that lane's listener. The awards listener
does not perform login. Treat accountID as the server's character ID, as
in character records. Both the ID choice and the need for a prior SVO
login require a live check.

## Accounting and limits

Only admitted, progression-enabled humans receive a final reward. The
worker converts the engine's counters using `stat_to_v212`, includes
unacknowledged objective units and the winning Escalation step, and fills
match completion and major victory when absent. Only Sabotage, Acquisition
and Domination use the attacking and defending outcome counters (90–93).
Ribbons use the absolute match values. A ribbon's XP is a separate line
after the victory modifier.
This order is a server decision. The award is part of the final receipt's
identity. The character, cash, progression and receipt commit together.
Retries use the existing reward ledger and its retention limits.

Medals use prior character totals plus the current contribution, taking
the maximum for statistic 19. The admission adapter reads the statistics
lane's optional `StoredCharacter.CareerStatistics` and the award-specific
progress saved with the character. For overlapping counters it takes the
larger baseline to avoid adding two copies of a career. A reconnect reuses
the character's first baseline for this round. A later career checkpoint can
already contain the kills being restored. A stale snapshot across simultaneous
matches could delay a medal. Earned medals are a set.

### Results and late settlement

All five modes wait together for every reward in the round, including
ordinary rewards for players who left. With 1793 and the award catalog
enabled, the wait ends as soon as all acknowledgments arrive or 12 seconds
after the round's EndOfGame deadline, whichever comes first. This grace
period is server policy. Configuring the next match preserves the cutoff.
The worker queues PostGame after results and no earlier than the deadline.
With awards off or protocol 1740 the original wait has no time limit.

At the cutoff everyone ready for results receives the latest acknowledged
totals. A player whose final reward is still pending receives neither mask.
The worker keeps retrying the same reward ID. A later commit updates the
saved XP, cash, ribbon counts and medals without reopening results. On the
next lobby visit after settlement, refresh the character record and request
the awards blob again. A replay within receipt retention pays nothing extra.

### Rollback and export

Drain pending rewards while the new lobby is still running. **Restart the
workers, or switch awards off on them, before rolling the lobby back.**
The released lobby rejects the entire worker reply if any pending reward
contains awards, which can block lobby startup. To disable awards, unset
`MAG_GAMEPLAY_V212_AWARDS` on each worker and restart it. Restarting a
worker can discard uncommitted rewards from its in-memory queue.

For PostgreSQL-to-JSON rollback, run `mag-admin character-store export`
with the **new, awards-aware binary**. The old exporter silently drops awards.

Migration 0006 stores the same structure as JSON in `mag.characters.awards_212`.
Migrations from 0005 onward use `mag.additive_migrations`, leaving the
original ledger at 0004 for older binaries. The standalone awards build
can run before or after the independent 0005. A combined build checks both
hashes. Run the new migrator before rolling back a pre-review installation
that recorded 0006 in the original ledger. It checks the hash and moves
the entry without reapplying the SQL. Use
`mag-admin character show <character>` for per-slot counts and medal IDs.

### Eligibility and live checks

The catalog is complete. Award eligibility is limited by the statistics
the world emits. Kills, deaths, assists, revives, repairs and several
objective counters have sources in this branch. For Interdiction only,
the existing human primary-secured rewards from `events/interdiction.rs`
give the match count for 44. Use the greater of 44 and 130 for 130 so
that an incomplete or missing count cannot hide a credited post. This is inferred
from the 2.12 stat names and the two completed post transitions. It
requires extended objective rewards. Many weapon-specific counters and
Interdiction MVP (131) still lack producers. No substitute
MVP or weapon attribution is generated here. Escalation uses its existing
winner, objective and kill tie-breaks for MVP, which remain inferred. The
mode tracks a flag at 134 after both enemy tallies reach the required
minimum and contributes one to 137. Use 137 to recognize that event. The
client mask reader does not establish a required numeric value for 134.

For a live check, finish a round with 35 enemy kills. Check the results
for ribbon slot 0, 5 ribbon XP and 100 cash from that slot. Check
`1793 awards committed`, then reopen the player card and look for
`1793 awards blob served bytes=1059`. In a second qualifying round the
count should rise once more. Crossing 2,000 career kills should add medal
slot 0 once. Account for any other qualifying awards separately.
