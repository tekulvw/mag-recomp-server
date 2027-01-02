# Interdiction gameplay

Interdiction is an opt-in protocol-1793 mode, internal game type 5 and native
2.12 game type 3 (queue mask `0x08`). It has two opposing factions, 64 players
per team, two platoons per team and four squads per platoon. A selected profile
must supply its real map, collision, spawn and objective resources explicitly.
Synthetic tests establish replacement behavior, not native compatibility.

## Rules and evidence

The 2.12 `settings/gameproperties.zpr`, `GameCreationType3`, supplies the same
rules for all three DLC levels: 1,000 tickets per team, a 20-minute clock,
20-second player waves and initial delay, no tickets lost per death, no vehicle
respawn-cycle penalty, two seconds between depletion and results, friendly fire
at 0.5 and major victory at 50 percent. Reinforcement tiers are 25/50/100 percent,
each costing zero. These are external data, never hard-coded resource defaults.

`scripts/objective_control/gametype_128_int.lua`, `ObjectiveControl`, counts
Completed posts for team 0 and Deactivated posts for team 1. Holding 0/1/2/3
posts drains the **other** team's tickets by 0/14/19/24 every 15 seconds. Both
teams can bleed concurrently. The level invokes this check on Completed and
Deactivated entry only; starting a capture does not immediately recalculate a
running bleed. Whether a recheck resets an existing interval is an explicit
configuration policy pending native 2.12 qualification; the retained two-team
rate primitive preserves its earliest outstanding deadline.

The three DLC CLVs each author three neutral SecureAndHold posts with static
OwnerTeam 1, subtype 12, category 0, and 3-second activation, 20-second completion
and 3-second deactivation. Each has one 3.5 by 1 by 2 metre trigger box. Both
settled states bind the same score-control script. The DLC's old raw
GameInfo.GameType value is 2; it must not override the current 2.12 wire enum.

Each map also contains two repairable mortar demolition objectives, one per
team. Their script enables mortar/gas/guided-artillery for both of that team's
platoons while intact and disables them when destroyed. Each level has 32
active player spawn points: an APC insertion and a basic alternate for each
of its 16 squads. The APC registry chooses a vehicle by faction. These authored
APC insertions are not interchangeable with invented on-foot insertion points.

## Implementation boundary

The independent `interdiction_config` and `interdiction_rules` modules own three
post interactions, settled-state bleed, tickets, a clock and an outcome. They
reuse only established token/range types and actor/action vocabulary. They do
not alter Escalation's owner-changing capture machine. Post publications retain
the level's fixed defensive owner; the controlling actor and state identify
which team is taking or holding a post.

A capture requires a current living on-foot actor in the authored trigger for
the activation hold, then runs on a completion timer. The opposing team can
stop that timer with a deactivation hold. Losing contact/current life aborts
the hold and restores its prior state. A stop retains the capture's completion
deadline; if the stop aborts after that deadline, completion is immediately due.
While the stop remains held, its own deadline decides the defence, matching the
existing two-team secure-hold runtime's update order.
Team 0 completes to Completed; team 1 completes to Deactivated. Neutral capture
by either team and the ownership of a neutral post during an interrupted
capture are replacement policies inferred from the two-team state machine and
the authored neutral state, pending native validation.

Depleting one team's tickets gives victory to its opponent. Major victory
requires the winner to retain the configured fraction of starting tickets.
At the clock limit, higher remaining tickets win; a configured team slot wins
an exact tie. Simultaneous depletion uses that same tie slot. These clock/tie
policies are explicit replacement choices: the retained rule script does not
establish native tie resolution. An ended round freezes interactions and scores.
The clock runs from the round's start and clients are sent its end; see
[the match clock](escalation-gameplay.md#the-match-clock).

The external JSON format is `mag_interdiction_config`, schema version 1, with
`map_name`, input digest `source`, exactly three `objectives` (the existing
capture-point fields), and `rules`: `starting_points`, `clock_ms`,
`end_game_delay_ms`, `major_victory_percent`, `bleed_interval_ms`,
`bleed_by_hold_count`, `restart_bleed_on_recheck`, and `clock_tie_winner`.
Every objective starts authored state 4, has no initial gameplay owner, and
uses a validated authored trigger box or a synthetic development range. The
runtime's static owner is team 1. Duplicate tokens/indices, wrong map/team
count, invalid timing and nonmonotonic bleed rates are refused.

Supply points: each level authors its own (Raven 5, S.V.E.R. 8, Valor 9). A
profile's `human_static_resupply` serves them to players and its
`bot_resupply_catalog` to bots ([human-static-resupply.md](human-static-resupply.md),
[bot-static-resupply.md](bot-static-resupply.md)).

Rockets and frags: with `character_damage_rules` (the level's own friendly-fire
factor), stock launchers and frag grenades hurt Characters against the static
collision world, as in Sabotage. Without the file they do no damage.

Mortar damage/repair and tactical ability effects, profile-qualified
collision/navigation, native objective-pool indices, Interdiction-specific
reward attribution and native match acceptance require further integration.
Ordinary activation and secured reward callbacks use the shared deduplicated
receipt path for attributed objective entries.
The first connected slice must describe those omissions when selected, rather
than advertise complete Interdiction support. Missing explicit resources fail
before match allocation; default worlds retain their current behavior.

## Vehicles

Each squad's first spawn is an APC insertion: eight per side, on both sides.
They are off by default. A profile turns them on by naming **both** its
`ground_vehicles` catalog and an `interdiction_ground` file; one without the
other, or either in another mode, is refused at load.

- **Catalog.** `mag_ground_vehicles` with creation scope
  `native_interdiction_vehicle_source_points`: only operational APC insertions
  (spawn type 3), each bound to an active `vehicle_passenger` point, on both
  teams, with the 2.12 passenger seats (5 to 15, capacity 11). Driver seat 0 is
  given to every APC or to none.
- **Rules.** `mag_interdiction_ground_v1` binds the map, engine image, spawn
  catalog and ground catalog by digest, and gives `team_interval_ms` (must equal
  the profile's `spawn_wave_ms`), `ground_damage`, `blast_areas` (the six 2.12
  Domination vehicle variants; hit areas belong to the vehicle, not the map),
  optional `ground_turrets` (`mag_interdiction_apc_turrets_v1`), optional
  `repair_tool`, and each APC variant's maximum health, wreck template and wreck
  blast. Each named file carries its SHA-256.
- **Worker inputs.** `--dynamic-bodies` with the APCs, their wrecks and the
  passenger capsule, and a `--static-partition` for each such map. The profile
  needs `collision_filter_rows`. Without them the worker refuses to start.
  Clients are sent the APCs only with `ground` in `MAG_GAMEPLAY_V212_VEHICLES`.
- **Lifecycle.** The stages Acquisition and Domination run, on Interdiction's
  own clocks. Destruction leaves a wreck. The first wave advance queues the
  APC for a subsequent wave. With [2.12 wreck fades](native-projectors.md#212-ground-wrecks)
  the wreck explodes and clears before that return. After the round is decided
  no more APCs return. A squad whose APC cannot seat a player starts on foot at
  its alternate insertion.
- **Damage.** Bullets, frags, rockets, underbarrel rounds, gunners and wreck
  blasts, with the shared vehicle armour rules. Interdiction has no represented
  projectile scene, so a blast reaches a vehicle only over a clear line in the
  static world (as for its Character doses): it does not spend penetration on
  thin materials the way the other two modes do.

## Bots

Autonomous bots (a profile's `bot_population` with `autonomous: true` and an
`objective_policy` with interactions enabled) play the posts through the same
rules humans use. This section is the replacement behaviour; it is not taken
from the original game's bot logic.

- **What bots see.** After each committed change the world gives the bots a
  board of the three posts, the shape Escalation bots read
  (`bot_escalation_objectives`). A post is neutral, held by team 0
  (Completed), held by team 1 (Deactivated), or contested. While a capture
  runs (its activation hold, its completion timer, and any stop of it) the
  capturing team is shown capturing it and the other team owning it: that
  team may still stop it, and takes the post if it does. The board's fourth,
  primary entry has no Interdiction meaning and is always locked.
- **Goals, most urgent first.** A team defends each post the other team is
  capturing; then captures the neutral posts in config order (a neutral post
  it is itself capturing stays there, so its squads keep working it); then
  captures the posts the other team holds, the team holding more posts first;
  then guards the posts it holds. A team's squads spread over these goals in
  squad order, as in Escalation.
- **Operators.** Each post has at most one operator bot. Only a bot whose
  team the rules would hear at that moment is drafted: either team at a
  neutral post, the non-holding team at a held post, the stopping team while
  a capture runs on its completion timer, and nobody new during a hold. The
  bot holding a post stays its operator while it holds.
- **Acting.** A living, grounded bot standing in a post's trigger asks the
  rules for a capture, or for a stop of the other team's running capture.
  Requests the rules refuse change nothing. A holding bot that leaves the
  trigger releases its hold; a bot that dies loses it in the rules' own tick.
  Bots earn no objective rewards.
- **APCs.** With `apcs` in `MAG_GAMEPLAY_V212_BOT_CREWS` the bots of a squad drive
  the APC they spawn at to the post they work on
  ([bot-crews.md](bot-crews.md#bots-drive-their-squads-apc)). Otherwise they walk.

Synthetic checks cover the board in each post state, bots walking into a
trigger and capturing a post with the other team's tickets bleeding, and a
bot stopping the other team's running capture. Bot movement, fighting and
round length on a real map are qualified privately with headless runs; they
are not a claim about native bot behaviour (the original game has none).

## Rewards still to qualify

The 2.12 experience table supplies primary activation 5 XP, primary secured
15, endgame primary/secondary 25/20, charge planted/defused 5, mortar destroyed
20 and victory multipliers 0.2/0.1. Character tables name Interdiction secured
and MVP statistics, with ribbon/medal and trophy consumers. Their exact native
attribution, statistic ordinals and MVP selection are not established by the
mode script; this slice must not invent persistent credits for them.

## Verification

Synthetic checks cover configuration rejection, both teams capturing neutral
and enemy posts, interruption/death rollback, expired timer after an aborted stop,
settled-entry-only rechecks, simultaneous bleeds, ticket depletion, clock ties,
major/minor results, and post-result immutability. Real input extraction and
native correctness/performance evidence remain private and separately qualified.

## Connected profile and lobby

A regular profile names `spawn_catalog`, `interdiction_config` and a nonempty,
map-matching `collision_world`. Missing collision fails before the worker can
advertise or allocate the profile. The two-team profile may be smaller for a
synthetic test but cannot exceed 64 Characters per team or 128 in the world;
Horizon and gameplay enforce the same contract. Authored post configurations
accept exactly one trigger box per post, matching the supported level family.
The engine validates the named trigger and the established team-specific
Activate/Deactivate directions; neutral interaction remains the explicit
replacement policy described above.

For the first human infantry test, configure an extra local 1793 world using
`MAG_V212_INTERDICTION_GAMEPLAY_HOST` and `_GAMEPLAY_PORT`, with
`MAG_V212_INTERDICTION_MINIMUM_PLAYERS=2`; the host derives the
ordinary profile's one-human-per-side quorum. `_MAXIMUM_PLAYERS` defaults to 32 humans and
`_WORLD_CAPACITY` to 128 Characters. The default one-human policy is usable only
when a worker advertises a bot-filled profile whose autonomous bots play the
posts ("Bots" above). Preserve the outer
`MAG_V212_LOCAL_GAMEPLAY=1`, protocol 1793 and worker
`MAG_GAMEPLAY_PROTOCOL_1793=1` opt-ins.

The connected engine supplies initial/current scores, sorted objective
bootstrap pages, attributed requests, opposing ticket bleed, ordinary reward
receipts, depletion/clock results and a fresh match on cohort reset. All are
covered with invented resources. Real map pool bindings, APC insertion,
mortar/ability effects and native presentation remain separate qualification
work. No real map configuration or captures are bundled in the public tree.
