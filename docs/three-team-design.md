# Three teams: engineering design

The server is two-team throughout. Escalation (2.12 `GameType_96_Sabotage`,
see [escalation-gameplay.md](escalation-gameplay.md)) needs a third team. This
document says how to add one without changing what any existing world does,
and splits the work into PRs that agents can do in parallel.

Status: design only. No code exists yet.

## Goals and invariants

- **A match has a team count, 2 or 3.** Every existing configuration is 2 and
  stays exactly as it is.
- **Byte-identical two-team output.** With a team count of 2, every wire
  message, every bridge JSON line and every event record is unchanged for
  v1.0, the 2.12 transcoder, Sabotage, Domination, Acquisition and Suppression.
  Each PR below proves this with golden tests (see [Tests](#test-plan)).
- **Three teams only where they are needed.** A team count of 3 is accepted
  only for game type Escalation, application 20231, protocol 1793, with match
  profiles. Every other combination is refused at configuration time with a
  named reason, never at runtime.
- **Fail closed off the Escalation path.** Code that Escalation never reaches
  (Acquisition, Domination, bunkers, leadership abilities, hospitals, vehicle
  turrets) keeps its `team > 1` refusals. They stay correct because a 3-team
  world never loads those modules; the configuration check above guarantees it.

## The team model

### `team_count` and `PerTeam<T>`

- `MAX_TEAMS = 3`.
- `MatchProfile` gains `team_count: u8` (2 by default; 3 only for Escalation).
- A small type `PerTeam<T>` (new file `gameplay/src/teams.rs`) holds
  `[T; MAX_TEAMS]` plus the active count:
  - `get(team)` / `get_mut(team)` refuse a team ≥ the count;
  - `iter()` visits only the active teams;
  - `others(team)` visits the active teams except one (the "enemies" of a team);
  - serde writes and reads **exactly `team_count` elements**, so a two-team
    `PerTeam` serialises as the same two-element JSON array as today's `[T; 2]`.
- `MatchProfile::faction_of(team)` replaces every
  `if team == 0 { attacking_faction } else { defending_faction }`.
  For two teams it returns the same values. For three it returns the profile's
  `factions[team]`, whose order differs per map.

Two-element arrays become `PerTeam` only where a third team flows through
them. The rest stay `[T; 2]`.

### What is on the Escalation path

The planning survey found about 40 team range checks (`team > 1`,
`owner_team > 1` and similar) and about 218 two-element arrays in non-test
gameplay code (not all are team-indexed). The table sorts the team-indexed
ones by whether an Escalation match reaches them.

| Area | Files | Escalation needs | Treatment |
|---|---|---|---|
| Match policy | `spawn_catalog.rs` (`MatchProfile`, `MatchProfileFile`: `spawn_wave_ms`, `initial_spawn_delay_ms`, `maximum_points`, `attacking_faction`) | yes | `PerTeam`; `team_count`; optional `factions` |
| Profiles | `match_profiles.rs` (`Summary`, `SelectedMatch`, `squad_counts`, capacity checks) | yes | `factions` instead of the pair for 3 teams (see [contract](#match-profile-contract)) |
| Bridge | `lib.rs` (`Request::ConfigureMatch.minimum_players_per_team`, `round_scores`, `team_waves`, `minimum_players_per_team`) | yes | `PerTeam`; validation by team count |
| Quorum and admission | `multiplayer.rs` (quorum, team counts), `admission.rs` (`team_capacity * 2`, `actor_matches_team`), `world_capacity.rs` (`team_capacity * 2`) | yes | multiply by the team count; `faction_of` |
| Squads | `replication.rs` `SquadAddress` (`team > 1`, index < 32) | yes | team < team count, index < 16 × team count |
| Waves | `lib.rs` `team_waves`, `events/respawn_queue.rs` (`started`), `match_cohorts.rs`, `resources.rs`, `main.rs` (`parse_team_delays`) | yes | `PerTeam`; the CLI keeps two values, 3 teams come from profiles only |
| Round scores | `match_flow.rs` (`Round.scores`, `NativeScoreRate`, winner `scores[0] == 0`), `score_clock.rs` | yes | `PerTeam` scores; the outcome rule becomes a per-mode function (two-team rule unchanged) |
| Wire | `protocol.rs` (GameInfo, ScoreChange 1-bit team, EndOfGame `winning_team > 1`), `replication.rs` (CharacterInfo 1-bit team; GameState deadlines `5 + 2 * team`, `team > 1`), `wire_profile.rs` | yes | see [Wire](#reaching-the-212-wire) |
| 2.12 transcoder | `protocol_v212/live.rs` (`GameInfo::two_teams`, `widen_team`, `game_type_to_v212`), `protocol_v212/live_objects.rs` (CharacterInfo `v212_team_without_v1`, `owner_and_controller` 2-team rule, GameState), `protocol_v212/first_match.rs` (`team_factions: [u8; 2]`) | yes | see [Wire](#reaching-the-212-wire) |
| Combat | `retail_combat.rs`, firearm and frag damage team comparisons | yes | already `==`/`!=` in the live paths; audit for `1 - team` (the ones found are in tests) |
| Bots | `bot_registry.rs` (`team > 1`, `sides_started`, `respawn_delays`, `1 - team`, faction by team), `bot_objectives.rs` (`owner_team` attacker/defender rules), `bot_spawn_selection.rs`, `bot_perception.rs`, `bot_firearms.rs` | yes | see [Bots](#bots) |
| Statistics | the 2.12 stat table (`stat_to_v212`) | yes | add the six Escalation IDs |
| Acquisition, Domination, hospitals, bunkers, ground vehicles, turrets, leadership abilities, strategic abilities, `structures.rs`, `objective_catalog.rs` capture rules, `domination_objective_runtime.rs`, `bot_breach.rs`, `bot_demolition.rs` | many | no | unchanged; their `team > 1` checks stay as the fail-closed guard |

### Escalation's own state

New files hold the mode itself, written from
[escalation-gameplay.md](escalation-gameplay.md):

- `escalation_rules.rs`: a pure state machine with no engine access. Inputs:
  committed point state changes and clock ticks. Outputs: point states, owners
  and controllers, per-team bleed rates, score changes with reasons, the
  outcome. All the rules (escalation, primary phase, reset, bonus, bleed
  timing, win, clock end, major victory) live here and are unit-tested here.
- `escalation_objectives.rs`: the three-team capture point (Neutral, being
  captured by T, owned by O, locked), reusing the existing hold mechanics
  (contact, trigger, life, release) but with an owner that changes on capture.
  The existing two-team `SecureHold` is not modified.
- `escalation_match_flow.rs`: wires the rules into the engine (objective
  requests, round scores, publication, rewards, results).
- `escalation_config.rs`: the external per-map input (which objectives are A,
  B, C, D, the phase marker and the helicopter spawns; hold timings), validated
  like the other gameplay configurations.

## Reaching the 2.12 wire

A 1793 world runs the v1.0 engine behind a boundary transcoder
(`protocol_v212/live.rs`). Today the engine writes team fields in 1 bit and
the transcoder widens them to 2. Team 2 cannot pass through a 1-bit field, and
the v1.0 GameInfo and GameState have no room for a third team.

Options:

1. **Internal three-team dialect (chosen).** When the world's team count is 3
   (which implies protocol 1793), the engine writes the team-bearing fields at
   their 2.12 width and shape, and the transcoder copies them instead of
   widening:
   - CharacterInfo team, ScoreChange team and EndOfGame team: 2 bits;
   - GameState: 12 fields, three deadline pairs, flags at 11 (the transcoder
     still renumbers the object type 7 → 8);
   - Objective StateActor: the 64-bit 2.12 form with the owner and controller
     the Escalation rules computed (the transcoder's two-team
     `owner_and_controller` derivation is skipped);
   - GameInfo: the v1.0 layout followed by an internal trailer (third
     faction, its maximum and current points); the transcoder builds
     `GameInfo::three_teams` from it.

   These forms exist only between the engine and the transcoder. They can never
   reach a v1.0 client: a 3-team world must be 1793, and every 1793 engine
   message passes through the transcoder. A `WireProfile` flag
   (`team_bits() -> 1 | 2`, derived from the team count) selects them, so a
   two-team world's encoders take exactly today's code path.
2. **Native 2.12 writers** for every team-bearing message, bypassing the
   transcoder. Cleaner in the long term, but it duplicates the encoders the
   transcoder already relies on and changes many more files. Revisit when the
   2.12 build stops running the v1.0 engine.

The transcoder also learns:

- `LiveConfig.team_count`; with 3, `widen_team` copies 2 bits, CharacterInfo
  copies 2 bits, and GameState/StateActor are copied whole;
- `game_type_to_v212`: an explicit arm `4 → 1` (Escalation) and no
  pass-through for unknown values (today `other => other` would map internal 4
  to 2.12 Domination);
- squad indices 32–47 and platoon 8–11 for team 2 in its index maps;
- `stat_to_v212`: identity rows for `0x84`–`0x89` (v1.0 has no such IDs, so
  only Escalation worlds can emit them);
- the GameInfo asset faction: none, so each team keeps its own.

## Game type

v1.0 has no Escalation game type, and the worker, Horizon's lobby and the
profiles all use v1.0 numbering. **Escalation is internal game type 4**, the
next unused v1.0 value. It is mapped to 2.12 game type 1 (mask `0x02`) at the
two 2.12 boundaries: `Mag212LobbyTranslation` in Medius and
`game_type_to_v212` in the transcoder. The existing mode checks (`0..=2`,
`0..=3`, `1 | 2`) never match 4, so no existing mode's code runs for it. Two
of them fall back instead of refusing and must learn 4 in PR 1:
`admission.rs` (world capacity falls back to 8) and the profile validation in
`match_profiles.rs` (`0..=2`). Using the 2.12 value 1 internally was rejected:
it is Acquisition in v1.0 numbering.

## Match-profile contract

One contract is shared by the Rust worker and C# Horizon
(`match_profiles.rs` and `GameplayMatchProfileCodec.cs`). A two-faction row
is unchanged. A three-faction row replaces the attacking/defending pair with
an ordered `factions` list:

```json
{
  "profile_id": "escalation-silverback",
  "game_type": 4,
  "factions": [1, 0, 2],
  "owner_faction": 0,
  "maximum_players": 96,
  "team_capacity": 32,
  "squad_capacity": 8,
  "squad_counts": [4, 4, 4],
  "bot_fill_total": 96,
  "human_capacity": 32,
  "human_team_capacity": 16
}
```

Rules:

- A row has **either** `attacking_faction` + `defending_faction` **or**
  `factions` + `owner_faction`, never both.
- `factions` is valid only with `game_type` 4 and must hold 0, 1 and 2 once
  each, in any order: entry i is team i's faction. `owner_faction` is 0–2.
- `team_count` is the length of `factions` (2 for a pair row).
- Per-team lists (`squad_counts`) have `team_count` entries.
- `maximum_players ≤ team_capacity × team_count`; a world is large when
  `maximum_players > 64` (`world_capacity_v1` then applies). Human caps:
  `human_capacity ≤ min(32, maximum_players, human_team_capacity × team_count)`.
  `world_capacity.rs` and `MagWorldCapacity` take the team count instead of
  assuming 2.
- `SelectedMatch` / `GameplaySelectedMatch` carry the same choice: the pair,
  or `factions` + `owner_faction`.
- A worker with any three-faction row advertises the capability
  **`three_faction_profiles_v1`**. Horizon refuses a three-faction row from a
  worker without it, and an older Horizon refuses the unknown field. Both fail
  at startup, never mid-match. Operators give Escalation its own worker and
  manifest, so no existing world's manifest changes.

`configure_match`:

- `minimum_players_per_team` takes `team_count` entries (`[0, 0, 0]` or
  `[1, 0, 1]`, for example); two entries still mean two teams, and an omitted
  value still defaults to `[0, 0]` for two-team worlds.
- Its length must equal the selected profile's team count; otherwise it is
  refused as `invalid_team_quorum`.
- `match_configured` and `match_configuration_confirmed` print the array as
  given, so two-team records are unchanged.

Bot fill: `bot_fill_total` fills all three teams to `team_capacity` each,
humans first. A bot-filled three-faction profile may start with any faction
minima the operator sets, including `[0, 0, 0]`.

## Bots

- **Enemy = any other team.** Perception and firearm targeting already
  compare `team != me.team`; keep that and remove each `1 - team` on the
  Escalation path (`bot_registry.rs` wave-deadline fallback: use the earliest
  running wave of any other team; spawn side preference: own team first, then
  the others in index order).
- `bot_registry.rs`: `sides_started` and `respawn_delays` become `PerTeam`;
  `team > 1` population checks become `team ≥ team_count`; faction from
  `faction_of`; slots for team 2 use squads 32–35.
- **Objective goals (`bot_objectives.rs` plus a new
  `bot_escalation_objectives.rs`).** The existing attacker/defender rules
  stay for the two-team modes. For Escalation a bot's team:
  - attacks every sub-objective it does not own that is not locked (Neutral
    first, then the one held by the team closest to escalating);
  - defends its own sub-objectives when an enemy is capturing them;
  - in the primary phase: the holder defends D; the other two teams attack D.
  Squad assignment spreads a team's four squads over its goals as the
  existing squad-order code does.
- **Acting on a point.** Escalation worlds have no objective catalog, so the
  points, their triggers and who may act come from the rules and the map's
  `escalation_config`. For each of A-D one bot of a team the rules let act
  (capture, or stop another team's capture) is drafted as the point's
  operator and walks into an authored trigger box; any living, grounded bot
  in a trigger then sends the same request a client does, through the same
  rules, and lets go of its hold when it leaves the trigger. While a capture
  runs the bots see the point as still owned by the team it is being taken
  from, so that team's bots come back and stop it. Bots of the third team, and
  of both others on a neutral point, stop a capture too when they stand in its
  trigger, and so take it over. The capture's clock runs on through that, so
  bots stopping each other cannot keep a point open.
- Bot names, kits and faction appearance already key on faction.

## Medius routing

- **Translation.** `Mag212LobbyTranslation.GameTypes` row 1 becomes
  `(1, "GameType_96_Sabotage", "Escalation", 4, true)`. Mask `0x02` then maps
  to internal type 4; type 4 maps back to 2.12 type 1 in waiting updates and
  status. A join of kind 2 (by location) is refused with result 2 and logged
  with its value until Q11 of the spec is answered.
- **Extra world.** `ExtraWorldMode.Escalation = ("escalation",
  "MAG_V212_ESCALATION", 4, default minimum 1, minimum per team [0, 0, 0])`,
  with the same variables as the other extra worlds:

  | Variable | Default | Meaning |
  |---|---|---|
  | `MAG_V212_ESCALATION_GAMEPLAY_HOST` | unset (off) | Bridge host of the Escalation worker. |
  | `MAG_V212_ESCALATION_GAMEPLAY_PORT` | `31000` | Its bridge port. |
  | `MAG_V212_ESCALATION_MINIMUM_PLAYERS` | `1` | Humans a match needs. |
  | `MAG_V212_ESCALATION_MINIMUM_PER_FACTION` | `0,0,0` | Humans each faction needs (Valor, Raven, S.V.E.R.). |
  | `MAG_V212_ESCALATION_MAXIMUM_PLAYERS` | `32` | Humans the world admits. |
  | `MAG_V212_ESCALATION_WORLD_CAPACITY` | `256` | Characters; larger profiles are not offered. |

  With the host unset, an Escalation join is refused as today
  (`mode_not_current`), and nothing else changes.
- **Three-faction admission** (`MagFactionMatchmaking`): a three-faction
  profile has no opponent draw and no orientation. Every queued Escalation
  human is eligible for their own faction's team. Formation needs
  the total minimum and each faction's minimum; the oldest ticket still sets
  the order. Among several Escalation profiles (maps) the choice is random,
  as the data's random map selection asks. Late joins fill any faction up to
  its human cap. Parties stay together on their faction.
- **Status `0264`.** The Escalation world's rows go straight to 2.12 slots
  3–5 (players in game and queue size per faction), its queue control row
  (index 1; enable per faction) and its minimum/maximum players (index 1). The
  v1.0 lobby's 12-slot arrays are not widened: a v1.0 session never sees
  Escalation.
- `MagServerStatus` and the portal show the world's three factions from the
  selection's `factions` instead of the pair.

## Level data

The three DLC maps need the same external inputs as the other modes, made by
the extraction tools from the private DLC archives (never committed):

- spawn catalog with three teams' spawn groups and the third team's boundary;
- Escalation configuration (A, B, C, D, phase marker, helicopter spawns, hold
  timings, trigger volumes);
- collision world, navigation mesh and movement profile;
- character damage rules (friendly fire 0.5) and the rules table above.

Tools under `tools/extraction/` gain a three-team path; their two-team output
stays byte-identical (pinned hashes).

## Test plan

### Synthetic (CI, no game data)

- `teams.rs`: `PerTeam` serde round trips; two-team JSON identical to `[T; 2]`.
- **Golden two-team output.** Before any change, record the encodings of
  GameInfo, ScoreChange, EndOfGame, CharacterInfo, GameState deadlines, the
  bridge `match_configured` line and round records from the existing fixtures
  (v1.0 and the 2.12 transcoder, each mode). Every PR keeps them identical.
- Three-team encoders and transcoder: team 2 in every message; StateActor
  owner `0xFF`; GameInfo with three factions; game type 4 → 1; unknown game
  types refused.
- `escalation_rules.rs`: every rule in the spec, including: one sub each for
  two teams (both bleed); escalation on a second sub; lock; D bleed 30; D
  capture (bonus, reset, bleeds 0); win at 0 from a tick and from the bonus;
  clock end with and without ties; major/minor; quick victory at 719 s and
  721 s; bleed interval kept when unrelated points change.
- Profiles and configuration: pair XOR factions; any order of 0, 1, 2; refusal of
  team count 3 for any other mode, protocol 1740 or a missing capability.
- Medius: codec, three-faction cohort selection, mask `0x02` routing, status
  slots 3–5, the `MAG_V212_ESCALATION_*` variables, and unchanged behaviour
  with them unset.
- Headless simulation: a synthetic three-team world with bots only, running a
  full round to a win (`headless_sim`).

### Live lab (humans drive the clients)

Prerequisites: the Escalation DLC level archives installed on both clients,
the Escalation worker with one map's data, `MAG_V212_ESCALATION_*` set,
minimum per faction `1,0,1`, bot fill to 96.

- **Valor: Mac client. S.V.E.R.: PC client. Raven: bots only.**
- Join with mode `0x02` on both clients; both land in one world.
- Three score bars at 800; A, B, C neutral; D locked.
- Valor captures A: only Valor's bar falls, 15 per 15 s.
- S.V.E.R. captures B: both bars fall.
- Valor captures C (or B from S.V.E.R.): A–C lock, D opens for Valor, Valor
  falls 30 per 15 s, the others stop.
- S.V.E.R. captures D: S.V.E.R. drops 30 at once (answers Q4), all points
  return to neutral, D locks, bleed stops.
- Raven bots take and defend points and attack D when it is not theirs.
- Play to a win at 0; check EndOfGame, the results screen (Q8) and rewards.
- A second run with a test-only short clock checks the clock-end winner.
- Record the answers to the spec's open questions in the 2.12 notes.

## Work breakdown

PR 1 lands first; it is the foundation the others build on. PRs 2–7 then run
in parallel: each owns its files outright, and no two touch the same file. PR
8 closes. Every PR targets `codex/retail-v2.12`.

| PR | Title | Owns (exclusive) | Depends on |
|---|---|---|---|
| 1 | `feat(gameplay): add a team count and per-team values to match profiles` | new `teams.rs`; `spawn_catalog.rs`, `match_profiles.rs`, `lib.rs`, `multiplayer.rs`, `admission.rs`, `world_capacity.rs`, `resources.rs`, `main.rs`, `match_cohorts.rs`, `events/respawn_queue.rs`, `events/mod.rs`, `replication.rs` (`SquadAddress` only), `match_flow.rs`, `score_clock.rs` | none |
| 2 | `feat(gameplay): carry a third team on the 2.12 wire` | `protocol.rs`, `replication.rs` (encoders), `wire_profile.rs`, `protocol_v212/live.rs`, `protocol_v212/live_objects.rs`, `protocol_v212/first_match.rs`, their tests | 1 |
| 3 | `feat(gameplay): add the Escalation objective rules` | new `escalation_rules.rs`, `escalation_objectives.rs`, `escalation_config.rs`, `escalation_match_flow.rs` and their tests; one registration line each in `lib.rs` | 1 |
| 4 | `feat(gameplay): let bots fight for three teams` | `bot_registry.rs`, `bot_objectives.rs`, new `bot_escalation_objectives.rs`, `bot_spawn_selection.rs`, `bot_perception.rs`, `bot_firearms.rs` | 1 |
| 5 | `feat(medius): accept three-faction match profiles` | `GameplayMatchProfileCodec.cs`, `MagFactionMatchmaking.cs`, `MagMatchStartupPolicy.cs`, `MagWorldRegistryConfig.cs`, their checks in `Tests.MagPlugin` (new `ThreeFactionChecks.cs`) | contract above |
| 6 | `feat(medius): route 2.12 Escalation joins to their own world` | `Mag212LobbyTranslation.cs`, `MagLocalGameplayWorlds.cs`, `MagServerStatus.cs`, `LocalDmeHost.Matchmaking.cs`, `Join212Checks.cs`, `LocalWorldsChecks.cs` | contract above (5 for the full flow) |
| 7 | `feat(tools): project the Escalation maps for three teams` | `tools/extraction/` (new Escalation projector, three-team spawn path) | none (inputs private) |
| 8 | `docs(gameplay): document the Escalation world` plus the headless three-team simulation | `headless_sim.rs`, `docs/retail-v212-integration.md`, `docs/worker-match-profiles.md`, `docs/faction-matchmaking.md`, this document | 2–7 |

Notes on ownership:

- PR 3 adds its module declarations to `lib.rs`. To avoid a conflict with PR
  1, PR 1 adds the empty modules (`mod escalation_rules;` and the others) and
  PR 3 fills them.
- PR 2 and PR 1 both touch `replication.rs`; PR 1 changes only
  `SquadAddress` and lands first, so PR 2 rebases on it.
- Statistics (`0x84`–`0x89`) are in PR 2 (the stat table) and PR 3 (when to
  credit them).
- PRs 5 and 6 share only the contract in this document. PR 6 can use a stub
  profile until PR 5 merges.
- Changes to the profile contract after this document require updating it
  first, so the Rust and C# sides do not drift.
