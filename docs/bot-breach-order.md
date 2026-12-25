# Attacking bots break a lane's defences before its capture

Attacking population bots used to go straight for their lane's capture. In a
live Acquisition match on 0.17.1, every attacker objective task went to the two
stage-one vehicle captures. Not one went to a gate, bunker or anti-air gun,
and no structure fell. Domination attackers went to their secure-and-hold
point too. There, only the small demolition teams
([bot-demolition.md](bot-demolition.md)) touched the structures in front of
it. Bots now break each lane's defences first, outermost first, and then take
the capture. This is a replacement design written for this server.

## What retail decides

Neither mode locks a capture behind the defenders' structures:

- In Acquisition, each platoon's first vehicle capture is active from mission
  start. The authored controller links only captures and deliveries: a
  delivered first vehicle locks its chain and enables the second capture.
  Squad objective lists name only the vehicle captures and deliveries.
- In Domination, the controller links points to stage tokens, and each squad's
  native primary is a point.

The structures still decide how a lane plays:

- Gates and barricades are standing collision on the approach. Bot routing
  treats them as walls ([bot-structure-collision.md](bot-structure-collision.md)).
- A bunker is a defenders' forward spawn (in Acquisition a field hospital with
  its turret). Destroying it closes that spawn.
- Destroying an anti-air structure opens the attacking platoon's parachute
  drop zones and switches on its air strikes. A repair closes them again
  ([acquisition-gameplay.md](acquisition-gameplay.md#parachute-drops)).

Mortars, sensors and motor pools sit
beside or behind the captures. They help, but they are not in the way.

## A lane and its defences

- **Acquisition.** A lane is one attacking platoon's pair of vehicle chains.
  It is seen from the platoon's first delivery point, which is on the
  attackers' side.
- **Domination.** A lane is a point that attacking squads with bots share as
  their native primary while they may capture it. It is seen from the mean of
  those squads' home spawns. A secured point is held, not breached.

A lane's defences are the defending side's demolition structures that stand
nearer the lane's origin than its nearest capture, within the mode's reach of
a capture. Of those, only these count:

| Kind | Read from | Lane |
| --- | --- | --- |
| bunker | the structure is the forward spawn of an on-foot squad point of the owners | the lane of the owner squad that spawns there |
| anti-air | its destruction opens spawn points of the other side or switches command abilities on (Acquisition: its authored anti-air hook and the drop zones it opens; Domination: a completion hook that enables abilities) | the lane of the attacking squads whose drop zones it opens, else the nearest |
| obstacle | no authored links: only its own geometry (gates, barricades) | the lane with the nearest capture |

Structures with any other link (mortars and sensors, which only switch the
defenders' abilities off, motor pools and vehicle sources) are support, and
are never lane defences. A
structure the attackers own is never a defence. Defences are worked in order
of their distance from the lane's origin, outermost first.

## Who works which defence

The squads are re-planned every bot tick, while the match is playing:

1. While some of a lane's defences stand, are not broken, and the attackers
   may capture the lane's objective now, each attacking squad of the lane
   that has bots and whose lane objective is that capture works a defence
   instead. Squads are ranked by squad index, and the n-th takes the n-th
   standing defence, so a lane's squads work its outermost defences side by
   side. The last `attacker_reserve_squads` of them stay on the capture
   (in Domination also up to the assault policy's `breach_reserve_squads`,
   but never the lane's last squad; see
   [bot-assault.md](bot-assault.md#defences)).
2. The lane's defending squads spread the same way over the defences the
   attackers work. The last `defender_reserve_squads` (default one) stay on
   the capture.
3. A defence is broken once it has been destroyed. A repair does not send the
   lane back. It also counts as broken once attacking squads have worked it
   for `give_up_ms` without destroying it, so a lane that cannot break a
   defence still reaches its capture. When the last defence breaks, the
   squads move on to the capture.

The defence a squad works replaces its lane objective everywhere the lane is
read: objective tasks, the bot-led squad's automatic FRAGO
([bot-squad-orders.md](bot-squad-orders.md)), spawn selection and demolition
team reach. A human leader's FRAGO still comes first. A human member of a
bot-led squad therefore sees the gate or bunker its bots attack as the
squad's order. The squad's current objective (FRAGO, then defence or lane,
then the nearest objective of the team) is available to other bot
subsystems.

Duties still come first for the bots that hold them, in their existing order:
armed-objective duties and blast evacuation, repair, demolition teams, then
the squad's objective. Demolition teams leave out the defences that whole
squads work now and take other structures. Their team size, team count, rest
and give-up settings are unchanged.

## Jobs for a road

An Escort can only drive once the gates and barricades on its road are gone,
and it needs them gone until it has passed. The lanes' plan does not promise
that: it passes a defence by after `give_up_ms` and never returns to a
repaired one. A breach job does. It names one vehicle, its team and the
structures that must be destroyed on its road.

They are listed in the attackers' approach order: first the one the attackers
can reach while all the others still stand. That can differ from the order in
which the vehicle meets them, and the route files do not contain it, so
whoever sets the job sorts the list. It also leaves out structures that must
stay whole, such as a bridge (`destroyed: false` in a route's needs). A job
cannot see that a player took the vehicle or that the vehicle has passed an
obstacle; whoever set the job clears it then. A squad goes on without a break
when its job is cleared and another vehicle gets one for the same obstacle
before the next bot tick. A job with an empty list is the
same as none.

Nothing sets a job yet. The Escort crews will. Without one, nothing in this
section runs and the squads act as described above.

1. A job's work is the first obstacle on its list that stands now. There is no
   give-up time. An obstacle repaired behind the squads is work again.
2. An obstacle gets one squad at once: the one whose living bots are nearest to
   it on average. It gets a second one once a road has been blocked there for
   90 s. It never has more than two, however many vehicles wait behind it.
   When it falls, squads whose vehicles go on to different obstacles part.
3. All jobs together take at most half of the team's squads (rounded down, at
   least one). Squads without bots and squads that follow their player's open
   order do not count and are never used. First squads come before second ones
   and older jobs before younger ones. The rest wait, and get a squad as soon
   as one is free. A job without a squad takes an older job's second squad if
   nothing else is free.
4. A squad led by a player who gave no order is used only when the team has no
   other, and is let go as soon as one is free.
5. When nothing on the road stands, the squads return to their lanes, but the
   job stays. If an obstacle is repaired later, the job calls squads again and
   its 90 s start anew.
6. The job ends when its vehicle is delivered or destroyed, when the match has
   a result, or when it is cleared. A new match or map starts without jobs.

A squad with a job works it instead of its lane, also when its lane has no
objective left. It is left out when the lane's squads are spread over the
defences. The lanes' other attackers leave the obstacle to it, as demolition
teams do; defenders still hold it. Breach jobs run whether or not the lanes'
plan is enabled for the mode.

Two rules apply only to the squads on a job:

- The planter keeps its task while it is off the ground for up to a second,
  for example on a step. Otherwise each step hands the task to another bot.
  An action to drop from a height still ends it.
- A supporter whose place lies beyond the standing obstacle waits before it at
  once, instead of after 20 s of failed searches. Bots queue 2 m apart
  (`reservation_spacing_m`) along the way that ends nearest to their place, or
  stay where they are if that is not at least 5 m nearer. When any gate
  changes, they look for their places again. This holds only for searches that
  end at a gate (`navmesh_ground_segment_incomplete`): they cover all the
  ground there is and are the most expensive ones. Finding the end of the way
  is a second one, so it comes on the bot's next turn. A place that is out of
  reach for another reason is followed by the next place, as without a job.
  Guards of an armed charge also try their next place, since part of their
  ring may lie on this side.

## Configuration

The population file's `breach` object. Omitted fields use these defaults:

```json
"breach": {"enabled": true, "game_types": [1, 2], "give_up_ms": 300000,
  "attacker_reserve_squads": 0, "defender_reserve_squads": 1,
  "acquisition_reach_m": 300.0, "domination_reach_m": 100.0}
```

- `"enabled": false` restores the previous behaviour: every squad on its
  lane objective, capture first.
- `game_types` lists the match game types it runs in (1 is Acquisition, 2 is
  Domination). Other modes are unaffected.

## Evidence

- `bot_breach_plan`: each lane's captures, defending side and defences
  (objective and kind) in order. Recorded whenever the plan is rebuilt: once
  per match in Acquisition, and when the attackers' points change in
  Domination.
- `bot_breach`: recorded when the squads' defences change or a defence
  breaks. It carries the defences that broke this tick, with `reason`
  `destroyed` or `gave_up`, each lane's standing defences, and each squad's
  `lane_objective` and the defence `objective` it works instead.
- `bot_road_breach`: one record per change of a breach job, with its
  `vehicle_index` and an `event`:
  - `opened`: a job for a road, with its `team` and `obstacles`.
  - `assigned`, `second_squad`: a squad joins, with the `objective` it works.
    A squad that goes on for another vehicle is `assigned` again.
  - `released`: a squad leaves a blocked road: `unavailable` (no bots left, or
    its player gave an order), `relieved` (another squad is free),
    `needed_elsewhere` (it goes to a job without a squad) or `enough` (more
    than the rules allow).
  - `broken`, `repaired`: an `objective` on the road fell or stands again.
  - `cleared`: the job ended, with `reason` `delivered`, `destroyed`,
    `match_over` or `released`. A new match or map drops jobs without a record.
- `bot_breach_wait`: a job's supporter waits at `spot` because it cannot reach
  `unreachable_goal`.
- `bot_objective_task` and `bot_squad_orders` show the defence as the
  squad's objective.

## Not implemented

- Telling gates from barricades. Both are obstacles.
- Attacking structures with weapons. Bots only plant charges.
- Breaking defences in Sabotage.
- Winning the ground around an obstacle first. Squads walk there bot by bot as
  they respawn. Where defenders hold an obstacle, planters keep dying and
  charges are defused. In headless runs with four vehicles waiting, about a
  third of the barricades stood for more than five minutes after the squads
  had reached the point where they were next.
