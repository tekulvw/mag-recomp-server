# Assist credit

Match assist counters are optional. Pass an explicit external rules file with
`--firearm-assist-rules /absolute/ASSISTS.json` for application 20231. Without
that option the feature is disabled. Protocol 1740 uses schema 1 with
`application_id` 20231 and unsigned `assist_timeout_ms`. A zero timeout permits
credit only at the same instant.

The maintained projector consumes the existing neutral retail-rules extraction:

```sh
python3 tools/project-retail-firearm-assist-rules.py \
  --retail-rules /absolute/retail-rules.json \
  --out /absolute/ASSISTS.json \
  --receipt /absolute/ASSISTS.receipt.json
```

Add `--check` to reproduce existing bytes. The projector selects the named
MAGCharacterStats table, verifies the numeric value against its exact source
literal, and emits a separate input/member provenance receipt. Original files
and extracted catalogs remain operator-supplied private inputs.

## Protocol 1793

For Sabotage, Acquisition, Domination, Escalation and Interdiction, add
`--protocol 1793` to the projector command above using the 2.12 extraction.
Start the existing 1793 worker with `MAG_GAMEPLAY_PROTOCOL_1793=1`,
`--application-id 20231` and `--firearm-assist-rules /absolute/ASSISTS.json`.
Use the [matching Horizon lobby catalogs](retail-v212-integration.md).
Run the same worker arguments with `--validate-catalogs` and check
`firearm_assists_enabled`. Schema 1 on a 1793 worker enables only character
assists and never advertises vehicle rewards. It carries no source version,
so verify its provenance against the 2.12 extraction. Schema 2 is refused
without the opt-in and on a 1740 world.

Schema 2 keeps the character timeout and requires a `v212` object containing
`protocol` 1793, `vehicle_timeout_ms` and `turret_timeout_ms`. The projector
checks all three list sizes and timing literals in the 2.12
`settings/magrootsettings.lua` table. The following values describe those
inputs, the 1793 progression catalog and the 2.12 character stat order.
They are never substituted for missing configuration.

| Target | Timeout (ms) | Award in table.Awards | Base XP | Native stat |
| --- | ---: | --- | ---: | ---: |
| Character | 5000 | EnemyKillAssist | 3 | 15 |
| Vehicle | 15000 | EnemyVehicleAssist | 5 | 23 |
| Turret | 25000 | EnemyTurretAssist | 5 | 26 |

Character credit also covers admitted mounted hits, melee, driver impacts,
attributed command strikes and gas, including registered bot victims.
Launchers using the rocket path share launch attribution. Damage must come
from a supported runtime with its own inputs. A bare attacker slot cannot
establish a delayed effect's owner. A confirmed human driver shares character
credit from either a human or a bot holding the ground gun grant. Each
contributor's team must still match at settlement.

Human hits on ground vehicles, carriers and bunker turrets use separate
target ledgers. The server waits for destruction, including critical decay,
and excludes the responsible attacker. A command blast can settle carrier
assists only with a retained commander allocation and team. Carrier recovery
advances the hull life even after its wave marker clears. Applying the
character replacement policy to these five-entry lists and sharing nonlethal
crew hits are server choices.

Horizon negotiates `vehicle_assist_rewards_v1` with both awards
in a 1793 catalog. Each eligible human receives a single-unit receipt without
a FRAGO modifier. If an already admitted reward arrives after its optional
price disappears, Horizon commits a zero-XP receipt and preserves fractional
carry. No separate spotting or support assist was identified
in the 2.12 award table.

## Rollout and rollback

**Rollout for both stores.** Back up the character store. Upgrade **all
lobbies** first, then upgrade workers and validate the mode inputs. Only then
enable schema 2 with `--firearm-assist-rules` and its path. Use the matching
1793 lobby catalog. An older lobby rejects the entire worker reply if it lists
even one pending vehicle or turret assist reward, regardless of the store.

**Rollback.** Finish matches and let all pending rewards settle. Remove both
`--firearm-assist-rules` and its path together, then roll back the workers.
Older workers refuse schema 2. Only on **PostgreSQL** may you then roll back
the lobbies. Keep using this lobby version or newer for
[`character-store export`](admin-cli.md#postgresql-character-store). An older
exporter writes the file before failing verification on these receipts with
`Malformed immutable reward receipt`.

**JSON requires this lobby version or newer** once the store holds even one
vehicle or turret assist receipt. Older lobbies cannot read any account in
that file. Disabling the flag leaves receipts in place. To use an older lobby
with JSON, restore the pre-upgrade backup, losing changes since that backup.

This reader preserves future kinds with a valid account, character and
match identity verbatim,
reserves their IDs and logs each kind once per store instance. Their match
rows stay out of compaction, so monitor ledger capacity. Upgrade the reader
before importing those rows into PostgreSQL. Known receipts still undergo
full validation.

## Character accounting

Each current victim allocation/life has five contributor entries. An admitted
ordinary firearm hit on a living opposing Character records its attacker even
if damage absorption leaves HP unchanged. A repeated contributor refreshes its
expiry. New contributors fill the first empty entry, then replace the earliest
expiry, with first-entry preference for ties. Invalid, self and friendly hits
never create a contribution.

Source-qualified ordinary frag damage shares those entries for human victims
when the typed dose drains through an accepted owner update. The queued dose
must still belong to the original thrower's allocation and team and name the
current victim's allocation and life. It can drain after the original thrower
dies or respawns. The assist timeout starts at authoritative damage application.

At the first qualifying firearm, frag or rocket collapse, eligible current contributors
other than the killer gain one assist (internal stat 11). Incapacitation settles that collapse. Finishing
or bleed-out cannot settle it again. A revived Character begins a fresh ledger.
The contributing allocation can respawn and keep eligibility, while a different
human admission or bot allocation in its slot cannot inherit old credit.

Deadlines use wide server-monotonic millisecond stamps and include the expiry instant.
This replaces the original wrapping network-time arithmetic, preserving normal
interval behavior without carrying its wraparound anomalies. The timeout comes
from disk. The implementation embeds no gameplay default.

On 1793, accepted events trigger character ledger cleanup at most once per
second per round. Cleanup removes expired entries and empty ledgers. Every
settlement still checks each deadline, including between sweeps.

Contribution/counter plans join the existing recorded damage transactions.
Recorder refusal preserves their prior state. Human assists update the existing match counters and use coalesced assist
rows in the bounded drain. Selection reads the latest total and preserves the
queued creation prefix, without waiting for unrelated later traffic. Bot assists join the creation-fenced,
unsequenced totals stream, retaining reply budgets and reliable FIFO ordering.

The firearm path covers human and registered bot victims. The frag and rocket
paths cover their source-qualified Character damage. Rocket attribution retains
the launch allocation through ordinary death or respawn.

## Human assist experience

Gameplay advertises `assist_rewards_v1`. Horizon enables the optional
`assist_rewards_enabled` admission field when a compatible retail worker and
the selected progression catalog provide the authored
`Awards.EnemyKillAssist` value. The stat 11 counter remains independent of
this handshake. Each settled human contribution produces one
`enemy_kill_assist` receipt in the enclosing damage transaction.

When the existing FRAGO capability and source-bound assignment geometry admit
the contributor or the victim's accepted position, the receipt freezes that
context. Horizon applies the authored XP through the shared fractional carry
and adds the authored FRAGO bonus. Durable replay acknowledges the same award,
and the XP acknowledgment does not increment stat 11 again. Older Horizon
readers cannot open a character store containing this receipt kind.

On 1793 the adapter translates internal stat 11 to native 15. Scoreboard
updates use message 0x0215. The XP acknowledgment publishes battle XP and
raw battle XP (2 and 3). Human results reuse the totals with the final flag
before 0x0216. Packet checks cannot establish whether the client renders a
toast or the intended results labels. Bot final-results presentation remains
separate.
Releases require the maintainer's live-match review and manual action.
