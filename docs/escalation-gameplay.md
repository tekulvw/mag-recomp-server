# Escalation (2.12, three factions): behaviour specification

Escalation is the 2.12 mode the client calls `GameType_96_Sabotage`. Valor,
Raven and S.V.E.R. fight in one 96-player world over the same objectives. This
document says, in our own words, how an Escalation match behaves. It is the
reference for the server implementation. The engineering plan for teaching the
server a third team is [three-team-design.md](three-team-design.md).

No gameplay code exists yet. The 2.12 integration rules in
[retail-v212-integration.md](retail-v212-integration.md) apply: Escalation is
opt-in, 1793-only, and changes nothing for v1.0 worlds or the other modes.

Clean-room note: the behaviour below was written from data values and from
observing what the 2.12 data asks for. It is not a port of the original
scripts. Where the data fixes a number (a timing, a point value, a threshold)
the number is used as is. Every point the data does not settle is marked
**(inferred)** and listed again at the end with its open client question.

## Sources (identities only)

Nothing below is copied from these files. They are named so a reviewer can
check the values against the same inputs.

| Input | Identity |
|---|---|
| 2.12 `tpps` archive (base game data) | 3,155,363 bytes, sha256 `b8899bd154e8aae9…` |
| `settings/gameproperties.zpr`, creation entry `GameCreationType1` | 51,298 bytes, sha256 `b229233ab0353780…` |
| `scripts/objective_control/gametype_96_escalation.lua` | 23,410 bytes, sha256 `0bda01a6c62ee691…` |
| `scripts/character_awards.zpr` | 33,908 bytes, sha256 `6300445245fe1c25…` |
| `scripts/character_stats.zpr` | 42,019 bytes, sha256 `8950038ec97a3ddc…` |
| `scripts/abilities/global_ability_properties.zpr` | 11,565 bytes, sha256 `64638eec9041bb69…` |
| `scripts/game_objective_descriptions/gametype_96_sabotage_descriptions.zpr` | 2,750 bytes, sha256 `eaca85c81bf5f1f9…` |
| DLC `MAGPOWERPACK0002` level `mag_3fsabotage_valor_final.psarc` | 151,473,361 bytes, sha256 `f7bb8ebfd1e31e3a…` |
| DLC level `mag_3fsabotage_raven_final.psarc` | 107,809,699 bytes, sha256 `37cc7bb20b834fe7…` |
| DLC level `mag_3f_sabotage_sver_final.psarc` | 136,659,124 bytes, sha256 `9cf1d717dadb8f81…` |

The three level archives exist only in the Escalation DLC; neither the 2.12
patch nor the base game carries them. Their objective, spawn, boundary,
collision and navigation data has not been projected yet (see
[three-team-design.md](three-team-design.md#level-data)). This document
therefore describes objectives by role (A, B, C, D), not by authored ID.

## Factions, teams and maps

- Three teams. **A team number is a level slot, not a faction.** The match
  profile's `factions` list names the faction of each team, in team order, and
  every map has its own order (table below). The level's team 1 is the home
  side. The 2.12 client counts the GameInfo faction bytes that are 0–2 to learn
  how many teams there are, and keeps each team's faction separately, so it
  loads any order.
- Scores, objective owners, spawns, voice groups and `team_{n}_victory` use the
  team number. Kits, loadouts, bot names, matchmaking and status counts use the
  faction. Convert with `MatchProfile::faction_of` and `teams_of` (worker) or
  `TeamFactions` and `TeamOf` (Medius), never by comparing the two numbers.
- There are no attackers or defenders. Every team plays the same goal.
- Each map has an **owner faction**, its home side:

  | Map (level name) | Display name | Owner faction | Served `factions` (teams 0, 1, 2) |
  |---|---|---|---|
  | `mag_3fsabotage_valor_final` | Silverback Ridge | Valor (0) | `[1, 0, 2]` |
  | `mag_3fsabotage_raven_final` | Isla de Magma | Raven (1) | `[0, 1, 2]` |
  | `mag_3f_sabotage_sver_final` | Radiant Barrens | S.V.E.R. (2) | `[0, 2, 1]` |

  The owner faction does not change the rules, and clients are not sent it.
- The data selects a map at random among the three. A server may offer any
  subset of maps it has data for.

## Match rules

All three maps carry the same rule values.

| Rule | Value |
|---|---|
| Players | at most 96 (32 per team). The retail lobby waited for 78; our minimum is an operator setting. |
| Platoons | one platoon of four squads per team (staging text exists for platoon 0 only). Squads hold 8. |
| Starting points | 800 per team |
| Points lost per death | 0 for every team |
| Clock | 20:00 (1,200,000 ms) |
| Spawn waves | every 20 s for every team; the first wave 15 s after the match starts |
| End-game delay | 2,000 ms after a team's points reach 0 |
| Friendly fire | ×0.5 damage from teammates (self-inflicted damage is unaffected) |
| Reinforcements | light/medium/heavy at 10 / 25 / 50 %, each costing 0 points |
| Major victory threshold | 50 % |
| Directive bonus | 100 |
| Leadership abilities | none: the mode grants no squad, platoon or strategic command abilities to any team |

Points are a countdown of progress: **a team wins by bringing its own points
to 0.** Holding objectives drains the holder's points. Deaths and
reinforcements never change points.

## Objectives

### Roles

Each map has (inferred from the rules the data applies; the level data will
name the actual objectives):

- **Three sub-objectives, A, B and C.** Each is a capture point that starts
  neutral.
- **One primary, D.** It starts locked and opens for one team at a time.
- **One hidden "primary phase" marker.** It has no players' interaction; it
  only records whether the match is in the sub phase or the primary phase.
  **(inferred)** whether the level authors it as a real objective the client
  knows about (see Q6).
- **Helicopter forward spawns:** spawn objectives that start unavailable and
  are made available by a level event (see [Spawns](#spawns-and-waves)).

### Point states (our model)

We describe every capture point with these states. The 2.12 wire state numbers
are in [the wire mapping](#212-wire-mapping).

- **Neutral**: no owner. Any team may start a capture.
- **Being captured by T**, in two parts. First a member of T holds the point
  (3 s in the data); letting go puts the point back as it was, and nobody can
  stop the capture yet. Then the capture runs on its own (20 s for A–C, 30 s
  for D) and T becomes the owner when its time is up. Until then the owner, if
  there is one, stays the team from before the capture.
- **Being stopped by S**: while the capture runs on its own, a member of
  **either other team** may hold the point (3 s) to stop it, on a neutral point
  too. See [Stopping a capture](#stopping-a-capture).
- **Owned by O**: O holds the point. Any other team may start a capture.
- **Locked**: nobody can interact. The owner, if any, is kept.

A sub-objective **counts as held by O** when it is *Owned by O*, including the
moment a capture by O has been decided but its state change has not yet been
published. The point counts for its owner whether O captured it just now or
has since defended it.

Capture, defence and release follow the same hold rules as our existing
secure-and-hold points (trigger contact, on foot, the actor's current life,
release on lost contact or death; see
[sabotage-defender-control.md](sabotage-defender-control.md)). The hold
timings come from each objective's level data.

#### Stopping a capture

- **Who.** Any team but the capturing one, whether or not it ever owned the
  point. The original server checks no team at all here; the original client
  offers "deactivate" to both other teams. Refusing the capturing team on the
  server as well is **our addition**.
- **When.** Only while the capture runs on its own. During the capturer's hold,
  while another stop runs, and once the capture's time is up it is refused.
- **Let go early** (left the trigger, died, released): the capture runs on for
  its capturer. Its clock never paused.
- **Held to the end by the owner**: the capture is over and the point is *Owned
  by O* again.
- **Held to the end by any other team**: that team **takes the capture over**.
  The stopper is now the capturer, the old clock runs on (it does not start
  again), and the point becomes the stopper's team's when it runs out. The team
  that lost the capture, and the owner, may stop it in turn. On a neutral point
  every completed stop is a takeover.
- **Example.** Team 0 starts on a neutral point at 0:00. Its hold ends at 0:03,
  so the point is due at 0:23. Team 1 stops it from 0:04 to 0:07: from then on
  it is team 1's capture, and the point is team 1's at 0:23.
- **No endless exchange.** Because the clock never starts again, stops can delay
  the end by at most the one stop running when the time is up.
- **Rewards.** The finished activation hold counts for the first capturer, as
  before. An owner's completed defence counts for the stopper. A takeover earns
  nothing by itself; the completed capture counts for the character whose
  capture it was at the end.

This is the game's general rule for secure-and-hold points. The Escalation
levels do not change it: on all three maps A–D run a mode script only when a
capture completes.

**(inferred)** A team may capture a point another team owns directly; it does
not first have to neutralise it (see Q3).

### The escalation rule (sub phase)

After **every** committed state change of A, B or C, the server re-evaluates:

1. Count, for each team, how many of A, B and C it holds.
2. **If one team holds two or more**, that team *escalates*:
   - A, B and C become *Locked*. Their owners stay as they were.
   - D opens for that team: D becomes *Owned by* the escalating team (the
     team now defending it), and the match enters the primary phase.
   - Bleed (below) is replaced by the primary-phase bleed.
   Only one team can hold two of three points, so there is never a tie.
3. **Otherwise**, every team that holds **exactly one** sub-objective bleeds
   **15 points every 15 s**. A team holding none does not bleed. Two teams
   may bleed at the same time.

### The primary phase

- The team that escalated (the **holder**, H) owns D. H bleeds **30 points
  every 15 s**; the other two teams do not bleed.
- The other two teams may capture D. H may stop a capture in progress, and so
  may the third team, which then takes it over
  ([Stopping a capture](#stopping-a-capture)).
- **When another team T completes the capture of D:**
  1. H's points drop by **30 at once** (progress for the team that held D
     and lost it). **(inferred: the recipient is the former holder; see Q4.)**
  2. A, B and C return to *Neutral* with no owner.
  3. D returns to *Locked*. **(inferred)** D's owner byte keeps the last
     owner while locked, which the client does not show (see Q6).
  4. Every team's bleed stops (rate 0).
  5. The match returns to the sub phase, and the escalation rule runs again
     from the neutral points.
- If nobody captures D, H keeps bleeding 30 per 15 s until its points reach 0.
  From 800 that takes 400 s (6:40).
- Captures of D by H itself are not possible; H can only defend.

### Bleed timing

- A team's bleed is a rate (points per interval) and an interval of 15 s.
- When a team's rate goes from 0 to a positive value, its first tick is one
  full interval later.
- When a team's rate becomes 0, its pending tick is cancelled.
- **(inferred)** When a re-evaluation leaves a team's rate unchanged (for
  example, another team captured a point), its running interval is kept, so
  unrelated captures do not delay a team's tick (see Q5).
- When the rate changes from one positive value to another (15 → 30 when a
  team escalates), the new rate applies from a fresh full interval.
  **(inferred)**
- Points never go below 0.

## Round end

- **Points reach 0.** The first team whose points reach 0 wins. That covers a
  bleed tick and the one-time capture bonus. Bleed stops for every team, the
  scores freeze, and the round ends after the 2,000 ms end-game delay. If
  several teams reach 0 on the same server tick, the team with the lowest team
  index wins. **(inferred)** The tick order cannot normally produce a tie,
  because only one team bleeds in the primary phase and each tick is one team's.
- **The clock runs out (20:00).** **(inferred)** The team with the **lowest
  remaining points** (the most progress) wins. Ties between the lowest teams go
  to the lowest team index. The client's EndOfGame names only one winner and
  has no draw (Q8), so a winner must be chosen.
- **Major victory.** **(inferred)** The win is major when **every losing team
  still has at least 50 % of its starting points** (400 or more of 800). The
  existing two-team modes count the winner's own remaining points; Escalation
  counts down instead of up, so the decisive measure is how far the other teams
  still are from 0.
- **Quick victory.** A win within **720 s** (12:00) of the match start is a
  quick victory for the winning team (see [Rewards](#rewards-and-statistics)).
- The usual post-round flow follows: results, rewards, and the next cohort.

### The match clock

The 20 minutes run from the round's start, which is the first life of the
match, not from the first join. A 2.12 client shows the time left until the
last ClockEndGameTime (`020E`) it received, an absolute server time, and it
replaces the old end with each new one. It gets:

- with GameInfo, the running round's end; before the round starts, a whole
  clock counted from its own claim, because the end is not known yet;
- once more when the round starts, the real end. A client still loading then
  gets it when it is ready.

So everyone's clock reaches 00:00 when the server ends the round. Until the
round starts, a waiting client's clock already counts down, and it reads too
low by the time since the client's claim. Interdiction works the same way.
Sabotage, Acquisition and Domination have no round clock: they end when points
run out, and their clients' `020E` is not touched.

## Spawns and waves

- Every team has its own spawn groups, boundary and wave clock. The third
  team's boundary is a separate level property (`ThirdTeamBoundary`).
- All three teams use 20 s waves, with the first wave 15 s after the match
  starts. The GameState object carries a player deadline and a vehicle
  deadline per team (three pairs in 2.12).
- **Helicopter forward spawns.** One base authors helicopter spawns instead of
  bunkers: the third team's (2) on Silverback Ridge and Radiant Barrens, the
  home team's (1) on Isla de Magma. It has four helicopter spawn objectives,
  owned by that team, each naming a spawn point. They
  start Deactivated, and entering Deactivated runs the level's helicopter
  spawn script, which completes two of them; those two name the helicopter
  insertion points the team's squads list. So from the start of every match
  those two objectives are Completed (owner and controller that team) and their
  insertion points are open. The 2.12 client enables a helicopter spawn only
  while its objective is Completed, and the server does the same. There is no
  helicopter vehicle: a life chosen there starts on foot at the point.
- **Base bunkers.** Each squad base of the other two teams has a bunker (the
  level's demolition structure, initially Deactivated, owned by the base's
  team) whose forward spawn is the squad's insertion point. The 2.12 client
  enables it unless the bunker is Completed (destroyed); the server publishes
  each bunker Deactivated with its base's team as owner and accepts the point
  for that team's squads while it stands. A life starts on foot at the point.
  The server does not simulate bunker demolition in Escalation yet, so the
  bunkers stand all match; a destroyed bunker closes its spawn (Completed),
  and a player who had chosen it starts the next life at the squad's other
  point.
- Ground vehicles and reinforcements follow the map's data; reinforcements
  cost no points. A first server version may run infantry-only and must say
  so (no silent skip).

## Abilities, damage and deaths

- No leadership command abilities exist in this mode. A profile must run with
  abilities disabled.
- Rockets and frags hurt Characters only when the profile names
  `character_damage_rules`: they then use the static collision world, as in
  Sabotage. Every other faction takes the full dose, teammates the factor
  below, and the thrower its own full dose.
- The profile may name `human_static_resupply` and `bot_resupply_catalog` for
  the level's three authored supply points.
- Friendly fire multiplies teammate damage by 0.5. A world without a
  character-damage rules file uses 0.5 too unless
  `MAG_GAMEPLAY_V212_TEAM_DAMAGE_SCALE` sets another scale; a loaded rules
  file wins over both. Damage from either of the
  other two teams is ordinary enemy damage. "Enemy" always means **any other
  team**.
- Deaths cost no points.

## Rewards and statistics

2.12 adds six Escalation character statistics. The IDs are the 2.12 values
(new in 2.12; v1.0 has no counterpart):

| ID | Statistic | Credited (all **inferred** unless noted) |
|---|---|---|
| `0x84` | EscalationPrimaryObjectiveSecured | +1 to the character whose capture made their team escalate (the second held sub-objective). |
| `0x85` | EscalationPrimaryObjectiveDesecured | +1 to the character who completed a capture of D from the holder. |
| `0x86` | EscalationEnemyFactionKiller | earned in a match where the character killed at least **10 members of each** of the two enemy factions (the threshold is data). Published value: see Q9. |
| `0x87` | EscalationQuickVictory | +1 to each member of the winning team when the win came within **720 s** (data). |
| `0x88` | EscalationMVP | +1 to the match's Escalation MVP. Who that is: see Q9. |
| `0x89` | EscalationEFKRibbons | +1 each time a character earns the enemy-faction-killer ribbon (a career count). |

The data also defines a seventh, `EscalationMinKillsBothTeams`, with no 2.12
statistic ID in the client table. **(inferred)** It is a per-match helper (the
smaller of the two enemy-faction kill counts) and is never sent.

The data's ribbon and medal thresholds (for reference; awarding them is a
separate question, Q9):

| Award | Statistic | Threshold | Cash |
|---|---|---|---|
| Ribbon `RIBBONS_Power_Surge` | PrimaryObjectiveSecured | 3 | 125 |
| Ribbon `RIBBONS_Indiscriminate_Fire` | EnemyFactionKiller | 10 | 200 |
| Ribbon `RIBBONS_Pop_Quiz_Hotshot` | QuickVictory | 1 | 125 |
| Ribbon `RIBBONS_Going_Green` | MVP | 1 | 275 |
| Medal `MEDALS_Power_Monger` | PrimaryObjectiveSecured | 10 | 0 |
| Medal `MEDALS_Against_All_Enemies` | EFKRibbons | 10 | 0 |
| Medal `MEDALS_La_Vitesse` | QuickVictory | 3 | 0 |
| Medal `MEDALS_Energy_Czar` | MVP | 5 | 0 |

Kills, objective captures, healing and the other ordinary rewards work as in
the other modes, with "enemy" meaning any other team.

## Presentation

- Each sub-objective's console shows the owning faction's variant, or a
  neutral variant when it has no owner or is locked. D shows its holder's
  variant. **(inferred)** The client derives this from the objective's owner
  team and state (it has per-team model and audio slots for every state), so
  the server sends nothing extra (Q6).
- The maps also animate the objective structures on state changes. Those
  sequences are cosmetic. **(inferred)** They need no server message.

## 2.12 wire mapping

Escalation uses no message or object type of its own. It uses the 1793
messages the server already writes, with a third team in them.

- **Queue.** The 2.12 join names Escalation with mode mask `0x02` (2.12 game
  type 1, confirmed by a live join). Status `0264` slots 3–5 (type × 3 +
  faction) are Escalation's per-faction players and queue counts; its queue
  control row (per-faction enable) and minimum/maximum players are index 1 of
  their arrays.
- **GameInfo `020C`.**
  - level name: the map's level name;
  - faction bytes: `0, 1, 2` (all three valid; this is what makes the client
    build three teams, three score bars and three faction asset sets);
  - asset faction: `-1`, so the client loads every team its own faction's
    vehicle equipment and abilities. Any faction there would serve both teams
    1 and 2 **(read in the client, not yet seen in a match)**;
  - maximum points: `800, 800, 800`;
  - current points: each team's points now;
  - game type: `1`.
- **CharacterInfo** (in Character): team in 2 bits, 0–2; faction = team.
- **Squads.** Squad index = team × 16 + platoon × 4 + squad, so team 2's
  squads are 32–35 (one platoon) and its platoon is 8. The client pools already
  hold three teams.
- **GameState.** Fields 5/7/9 are the player wave deadlines and 6/8/10 the
  vehicle wave deadlines of teams 0/1/2; field 11 is the flags byte.
- **ScoreChange `0219`** (team 2 bits, points i16, reason 3 bits) **sets** a
  team's current points; it does not subtract. Send one per change: reason
  TimedBleed (4) for a bleed tick and PrimaryObjective (3) for the capture
  bonus. The client builds one score bar per team.
- **EndOfGame `020D`.** Winning team in 2 bits, the major-victory bit, the
  end time. There is no second or third place on this message.
- **Objective StateActor.** State u8, change time u32, actor u16, owner team
  u8, controller team u8.
  - **Owner**: the owning team 0–2, or `0xFF` for no owner (Neutral points,
    and D before it first opens). While a capture runs, the team that held
    the point before it began (`0xFF` from Neutral).
  - **Controller**: the owner, or `0xFF` when there is no owner **and while a
    capture runs**. The client looks at the controller before the actor: with
    one set, it offers "deactivate" on an owned point to the owner alone.
    Without one, it offers it to every team but the actor's.
  - **Actor**: during a capture, the capturing character; while it is being
    stopped, the character stopping it; none (`0xFFFF`) for a point locked by
    another point's capture. The client names
    the attacker of its banners from the actor's team when the actor is set
    and differs from the owner; otherwise it assumes two teams
    ((owner + 1) & 1), which named the wrong team (and showed "Securing" to
    everyone) on neutral points.
- **How the 2.12 client reads the states.** The minimap colours a point by
  its owner: Ally for the owner's team, Enemy for the others. Deactivated (1)
  and Repaired (6) keep that colour; Inactive (0) and Failed (8) keep it with
  a flag; Activating (2), Activated (3), Deactivating (4) and 10-12 show the
  contested look (blue for every viewer, as retail did); Completed (7) and
  Repairing (5) invert it (the Sabotage "taken from its owner" meaning);
  Locked (9) takes a two-team colour from objective field 6 bit 7; Neutral
  (13) is neutral. The "Securing X" banners exist only on Activated (3) and
  "Secured X" only on Deactivated (1) (or Completed, with the roles
  swapped). The client stores an update's owner and controller before it changes the state, so a banner
  sees the **new** owner. It walks to the new state one step at a time and
  enters every state on the way (3 to 1 goes by way of 4). Entering 3 from 4
  raises no "Securing", and going from 2 back to 1 no "Secured".
- **Banners when a point locks.** From Neutral (13) or Deactivated (1) the
  walk to Locked (9) passes 2, 3 and 7, and from Activated (3) it passes 7.
  On a point without an owner the actor's team chooses the text, so a lock
  that still names an old actor shows "Securing X" with nobody there. A
  running banner also blocks others of the same priority. Without an actor
  (`0xFFFF`) these steps are silent. So when a team escalates, only the point
  whose capture caused it keeps its actor; the other two and D are sent
  without one, and D opens without one. The reset after D's capture needs no
  such change: 9 to 13 raises no banner, and D itself has just changed hands.
  Read in the client; not yet seen in a match.
- **The progress bar.** The client starts it on entering Activating (2) or
  Deactivating (4), only for the player who is the actor. It runs to the
  expiration time in 2 and the deactivation time in 4, so both states must be
  sent with their times. Activated (3) starts no bar.
- **States.** The rules keep their own states (holds, rewards and the
  escalation key on them); A-D go out as:

  | Rules | 2.12 state, owner, controller |
  |---|---|
  | Neutral, or held by no team | Neutral (13), none, none |
  | The capturer's hold | Activating (2), the owner or none, none; actor = the capturer, expiration = the hold's end |
  | The capture running | Activated (3), the owner or none, none; actor = the capturer, expiration = the capture's end |
  | Another team stopping it | Deactivating (4), the owner or none, none; actor = the stopper, deactivation = the stop's end, expiration unchanged |
  | The stop let go | Activated (3) as before the stop |
  | The stop completed by a team that does not own the point | Activated (3), the owner or none, none; actor = the stopper, expiration unchanged |
  | The stop completed by the owner | Deactivated (1), the owner, the owner |
  | The capturer's hold given up | the state before it: Neutral (13), or held for the owner |
  | The capture completes | first Activated (3) already owned and controlled by the new holder, then the held state in the next update |
  | Owned (captured, defended, preheld, or D opened for its holder) | Deactivated (1), the holder, the holder |
  | Locked (A-C in the primary phase, D while closed) | Locked (9), owner and controller kept; field 6 = 0; actor = the capturer whose capture caused the lock, otherwise none |

  `MAG_GAMEPLAY_V212_ESC_HELD_STATE=7` sends a hold after a capture (and the
  prehold) as Completed (7) instead, the earlier behaviour. The completing
  capture that escalates, or that takes D, still shows its hold (3 then 1)
  before the same step's Locked or reset rows. The primary-phase marker and
  the helicopter forward spawns go out in the rules' states.

  So "Securing X" shows when the capturer's hold ends, 3 s after the press
  (it used to show at the press), and a takeover shows no banner until the new
  capturer's team has secured the point. The original sends a completed A–C
  capture as Completed (7) for a second and then 1; we keep 3 then 1, because
  the minimap inverts 7.

- **What each player sees and may do** (O = the owner's team, C = the capturing
  team, T = a team that is neither; on a neutral point both others are T):

  | State sent | O | C | T |
  |---|---|---|---|
  | Neutral (13) | – | – | offered "activate"; accepted |
  | Held (1) | no prompt; refused | – | offered "activate"; accepted |
  | Activating (2) | no prompt; refused | bar for the capturer; may let go | no prompt; refused |
  | Activated (3) | offered "deactivate"; accepted | no prompt; refused | offered "deactivate"; accepted |
  | Deactivating (4) | bar if stopping, may let go; others refused | no prompt; refused | bar if stopping, may let go; others refused |
  | Locked (9) | no prompt; refused | – | no prompt; refused |

  Read in the client; not yet seen in a match.

- **Statistics** `0x84`–`0x89` go out in the existing 2.12 statistics message.

## Inferred points

| # | Point | Basis |
|---|---|---|
| I1 | The faction of each away team (teams 0 and 2) | the level names only its home side, team 1; the away order is the served profile's choice, and the client keeps factions per slot |
| I2 | A team captures an enemy-owned point directly | the data counts a point for its owner in both owned states; the 2.12 server rules allow it from Deactivated |
| I3 | The one-time −30 goes to the team that held D and lost it | the reset names D's owner as the rule runs; the client reading takes that to be the team from before the capture |
| I4 | D keeps its last owner while locked | the reset clears the sub-objectives' owners, not D's |
| I5 | An unchanged bleed rate keeps its interval | the data re-states every rate on every evaluation; restarting would starve slow teams |
| I6 | A rate change 15 → 30 starts a fresh interval | consistent with I5 and the existing score clock |
| I7 | Clock end: lowest points wins, ties to the lowest index | the client can only show one winner |
| I8 | Major victory: every loser keeps ≥ 50 % | countdown mode; see above |
| I9 | Helicopter forward spawns: the level's Deactivated start completes the bound pair | the script's trigger and the authored initial state; client RE (FSP type 1 opens on Completed) |
| I10 | Statistic crediting (table above) and `MinKillsBothTeams` is never sent | statistic names and thresholds |
| I11 | Console variants and structure animations need no message | per-team model slots in the client |
| I12 | GameInfo asset faction = none (−1) | client lookup: a faction there would serve teams 1 and 2 alike |
| I13 | Controller `0xFF` while a capture runs shows nothing wrong on the HUD | bar and prompt were read in the client, other uses of the byte were not; the original sends `0xFF` too on A–C |
| I14 | A–C are secure-and-hold points starting Neutral; D starts Locked | the rule set and the client's new state names; the general stop rule applies because no level script runs on a stop |
| I15 | The primary-phase marker may be a real level objective | the rules drive one; level data not read |

## Open client questions

Each needs the level data, a static read of the 2.12 client, or a live test.

- **Q1.** Answered (static read): 2, 3 and 4 for a capture and its stop,
  whoever owns the point. Retaking (10) and Retaken (11) start only from
  Completed or Neutral, and Escalation's points do not use them.
- **Q2.** Partly answered: `0xFF` with no owner and while a capture runs; the
  owner gives the colours. Open: whether any other HUD part reads the
  controller (I13).
- **Q3.** Answered (static read): no.
- **Q4.** Who receives the one-time −30 (I3)? A live test reads it off the
  score bars.
- **Q5.** Does the client show a bleed countdown that would reveal whether
  intervals restart (I5)?
- **Q6.** Is the primary-phase marker a replicated objective the client
  creates from the level? How does the HUD show D locked for two teams and
  open for one; does it need anything beyond the owner/controller bytes?
- **Q7.** Answered: the level's helicopter spawn objectives start
  Deactivated, which completes the bound pair; they are team 2's only.
- **Q8.** Do GameResults `0266` or the character results carry second and
  third place? How does the client show a three-team result?
- **Q9.** Does the client derive ribbons and medals from the statistics, or
  must the server award them? What value does it expect for
  EnemyFactionKiller (count or flag) and who is the Escalation MVP?
- **Q10.** What does the client do when an Escalation level archive is not
  installed? It mounts `levels/<name>.psarc` and ignores the result.
- **Q11.** Join kind 2 (join by location) exists in 2.12. Does the client ever
  send it for an Escalation map, and what are its level IDs?
- **Q12.** Is Company replication needed for the third team's squads to show?
- **Q13.** The remaining unknown flags of status `0264` for Escalation's row.
