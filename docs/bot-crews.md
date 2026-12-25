# Bot crews

In 2.12 Domination and Acquisition, a bot of the bunker's own side walks to the
gun on top of each bunker, mans it and fires it at enemies on foot. Players always come
first: a bot gives its seat up to any player who could have it.

Off by default. Turn it on with `MAG_GAMEPLAY_V212_BOT_CREWS=turrets` (see the
settings table in [retail-v212-integration.md](retail-v212-integration.md)).
Unset, bots never sit down, and packets, records and bot decisions are as
before.

**State of this feature:** bots choose guns, walk to them and fire them by themselves.
Synthetic tests cover the behaviour below on the server, and headless runs on the real
maps were counted ([Measurements](#measurements)). No bot has walked to a gun or fired one
in a real game yet.

**What a real game has shown:** one 2.12 client on one map, a defender in
Acquisition, tried it twice on 2026-12-25, the second time with the rule that a bot
stays off the gun while a player is aboard. The test-only placement file put the
bot at the gun both times
([Putting a bot at a bunker gun](retail-v212-integration.md#putting-a-bot-at-a-bunker-gun)).
Points marked **(seen)** worked there. Points marked **(not confirmed)** have only
synthetic tests. How a second client sees any of this, and Domination, have not
been tried.

## Behaviour

### What a player sees

- **You can't see from outside that a bot is at the gun until it fires.** The
  client showed no figure and no name at the gun from 13 m away, as one client saw
  it on one map **(seen)**. Whether a player at the gun looks the same was not
  compared. Its fire gives it away, as described [below](#how-a-gunner-fights)
  **(not confirmed)**. The prompt to board is the normal one **(seen)**.
- **You come near on foot.** If you could be given the gun and come within
  **5 m** of a place to board the bunker, the bot leaves the gun **(seen)**. It
  moves to a passenger seat, or gets out when none is free **(not confirmed)**.
  The gun then stays free for **10 seconds** **(seen)**. If those
  10 seconds are already running for someone else when you come near, you have
  what is left of them **(not confirmed)**. If you walk up and board in that time,
  you get the gun directly **(seen)**.
- **You do nothing outside.** After the 10 seconds the bot goes back to the gun,
  and does not give way to you again while you stay there **(seen)**. It does once
  you go farther than **8 m** away on foot and come back, or board **(seen)**, or
  start another life **(not confirmed)**. Each player is treated separately, so
  your teammate still gets the gun by walking up **(not confirmed)**.
- **You board the bunker**, or begin your life in it: you are in a passenger seat
  at once, and the bot leaves the gun within the same second **(seen)**. It stays
  off the gun for as long as you are aboard **(seen** for 29 seconds, in one
  passenger seat**)**, whichever passenger seat you are in **(not confirmed)**. You
  take the gun with the change-seat key at any time: CHANGE SEATS stayed lit, and
  changing seat gave the gun after 29 seconds **(seen)**. This matters because the
  client greys out CHANGE SEATS and sends no request while a bot is
  at the gun **(seen)**. The price is a silent gun while someone sits inside
  without taking it.
- **The last player aboard leaves.** If they get out and stay within 5 m, the gun
  is left to them for 10 seconds from then. If they die or go away at once, the
  bot returns, but not before its own 10 seconds are over. Someone else who comes
  near on foot meanwhile has what is left of the 10 seconds if they are running,
  and otherwise 10 seconds. **(Not confirmed.)**
- **You ask for the gun while the bot has it:** the server gives it to you at
  once, and the bot's leaving reaches your game before your own seat does **(not
  confirmed)**. From inside the bunker the client does not ask.
- **You have the gun.** You can aim and fire it, and the bot gets out of the
  bunker within the same second **(seen; whether your shots hit was not tested)**.
  It then goes back to its normal work, and no bot takes the gun while you have
  it, or in the 10 seconds after you leave it, unless you go more than 8 m away on
  foot sooner **(not confirmed)**. After that a bot is sent to it again **(not
  confirmed)**.
- **A bot is on its way when you want the gun.** It does not take it from you. If
  you are aboard it turns back, and none is sent while you are aboard. If you stand
  within 5 m of a place to board, it waits beside the bunker for up to 10 seconds and
  then boards. **(Not confirmed.)**
- **The bunker is full.** If a bot has a place in it, you get that place, also
  when you begin a life there. A passenger bot goes before the gunner. A gunner
  that had to get out this way comes back only if the gun is still free 10 seconds
  later and no player is aboard. **(Not confirmed.)**
- **You can always get out**, whatever the bot is doing **(seen** from the gun,
  from a passenger seat and within the 10 seconds**)**.

You could be given the gun if you are alive, not downed, on the bunker's side
and in the game, and the bunker stands with a working gun. Enemies, people in
other vehicles and people in other bunkers do not make the bot move
**(not confirmed)**. If you stop qualifying while aboard, you no longer keep the
bot off the gun **(not confirmed)**.

A bot leaves only to a place where it can stand. If there is none around the
bunker, it is taken out of the match and comes back with its side's next wave;
nobody gets a kill for it **(not confirmed)**.

While it is seated, a bot does no other work, cannot be shot, and cannot leave
the map **(not confirmed)**. It dies with the turret, or with the bunker, like a
player in that seat **(not confirmed)**.

### How bots choose and reach a gun

Everything here is **(not confirmed)** in a real game.

Every bunker whose turret works and whose data the server knows has one post, from
the moment the match starts. The test aid `MAG_GAMEPLAY_V212_EMPLACEMENT_ONLY` leaves
only the bunker it names with one. Posts without a bot look for one at match start
and then four times a second.

**Who goes.** A living bot on the ground, of the bunker's own side, without other
work: not planting, disarming, guarding or repairing anything, not on its way to a
patient or to supplies, not in a passage, seat or test hold, and not in a squad that is
following its player leader's order. It must also be able to walk there now: at least
one place people get out of the bunker at is within 120 m and on the floor it stands
on, without a zipline, ladder or drop between. A bot still up at its spawn is passed
over, not given up: it may go once it is down. Among the rest the choice is, in this
order:

1. a bot whose life began at that bunker,
2. a bot without a medkit,
3. the bot nearest to such a place.

All of this goes by where the bot is now, not by where its life began. A squad gives a
second gunner only when no other squad can give one.

**The way there.** The bot walks to the nearest of those places it can reach on foot,
at most **120 m**, never through a zipline, ladder or drop. It boards as soon as it is
within reach of a place to board, or within 1.5 m of where it was going: some guns are
too high to reach from the ground. On the way it takes no other work and no cover.
It still stops to fight. When something in its way stops it, or its route ends early, it
waits for the way to clear and then plans another from where it stands: after
**1 second**, then after 2, and from then on after 4 each time. When it got at least
**5 m** nearer on its last route it starts again at 1 second.

At some bunkers bots cannot get close enough to every place people get out at. When a
walk to one has stopped **twice within 1 m**, the second time at least **2 seconds**
after the first, with nobody within 1.5 m of the bot, that place is closed for bots
until the bunker is rebuilt or the map changes, and the bot goes on to the nearest other
one it can walk to. If none is left the gun is left for
**60 seconds**, and then all its places are open again. The bot has not failed. They
are also open again when a gun has been empty for 10 seconds and some bot could walk
only to closed ones.

At most two routes are planned in one tick, for all guns together. A bot whose way turns
out to be longer than 120 m is no choice for that gun until it can have walked the rest
at 4.5 m/s, and for **5 seconds** at least; one that has no way at all, for 5 seconds.
It has not failed: it may be nearer later. Bots not yet tried go first,
also a squad's second gunner; then the others have another turn, the one that has waited
longest first.

**When it does not get there.** A bot that gets no nearer for **6 seconds** gives up.
Stopping to fight does not count, and a new route after a stop starts both the distance
and the 6 seconds anew. A walk of **90 seconds** ends in any case. The bot has failed,
as has a bot that is refused at the gun. A bot that failed is not sent to that gun
again in its present life. After a refusal the next bot sets out **10 seconds** later
at the earliest. After three different bots failed, the gun is left for
**60 seconds**.

**What ends it.** A walker or gunner goes back to its other work when its squad starts
to follow its player leader's order, whatever the order is, when it changes side, and
when the turret is wrecked. That the turret is about to fall does not make it leave.
A gun that lost its gunner gets another bot after **10 seconds**, one whose walker
turned back at the next look. A wrecked turret gets one once it works again.

Once a turret has been taken about 200 times, by players or bots, since it was last
reset, bots leave it to players.

A gun that wants a bot and has had none to send for **10 seconds** says why in a
`bot_crew_unreachable` record.

### How a gunner fights

Everything here is **(not confirmed)** in a real game.

A bot at the gun fires its main weapon at enemies on foot, by the same rules as a bot with
a rifle: players and bots alike, but nobody who is dead, downed, under a parachute or in
a seat. It never fires at vehicles, and never fires the gun's rockets.

**What it can hit.** People within **120 m**, or the weapon's own range if that is less, and
within the arc a gunner turns through: **60°** to either side of straight ahead, **10°** down
and **30°** up. It must have a free line from the muzzle to the middle of the body. A wall, a
placed structure or any other person in between holds its fire, and it does not follow
people through walls. The one exception is the bunker's own gun: the shape of a bunker
holds it as it stands at rest, so that bunker's shape counts only from **0.5 m** before the
muzzle on. All other structures, the map and people count from the muzzle.

**How well it fights** is set by the bots' firearm policy (`firearms` in the bot settings),
which the rifle bots use too: how long it takes to react, how fast it turns, how near to
the target it must point and how often a shot can hit at which range. The hit chance falls
over the 120 m. On top of that each shot strays up to **1°** from the barrel, so far targets
are missed more. Before a target it has lost sight of it needs its whole reaction time
again.

It looks for people four times a second, at no more than four of them each time, the nearest
first and the next four at the next look. It keeps its target as long as it can see it, and
for up to **1 second** while somebody else is in the line. Someone whose line the server
cannot check does not keep it from looking at the others. The gunners share 8 sight rays per
tick; those with a target go first, but each gun in its turn comes before all others, so one
that is still looking always gets to it.

**The gun** fires bursts of **1 second** with **0.8 seconds** between them, one shot per world
tick (50 ms) at most. Damage, rate of fire, magazine and reload time are the weapon's own from
the loaded data, never those of the bot's rifle. It has no end of ammunition, and it reloads
with one round left, so clients never see an empty gun. A kill names the bot and the
bunker's gun.

**What clients are shown.** The way the gun points and its ammunition, as for a player:
each shot in one update with the way it went, and a gun that only turns at most ten times a
second. A client whose queue is more than half full is left out and gets the whole state of
all guns once it has room. When the bot leaves the gun it stays where it points, and clients
are shown a full magazine: they keep the last count they saw for the next gunner. A
player who takes the gun over gets nothing half-finished. The heat a player's client
reported for the gun is forgotten when a bot gets it: neither the bot's updates nor what
late joiners are sent hold any until a player reports it again.

A turret the loaded data cannot fire gets no bot at all, and `bot_crew_unavailable` says so.

### What a server operator sees

- `match_configured` has `v212_bot_crews`: `["turrets"]`, or `[]` when off.
- `bot_crew_assigned`, when a bot sets out for a gun: `object_index`, `generation`,
  `bunker_index`, `squad_index`, `spawned_there` (its life began at that bunker),
  `goal`, `route_m` and `ended` (the cover that setting out ended, as a
  `bot_cover_end`).
- `bot_crew_boarded`, when it takes the gun; `bot_crew_yielded`, when it leaves the
  gun to a player (`to_seat`, `null` for on foot, and `reason`); `bot_crew_returned`,
  when it goes back to it. The `bot_seat` record of the move follows each. All have
  `object_index`, `generation` and `bunker_index`.
- `bot_crew_released`, when a walker or gunner no longer has the post, with the same
  fields and a `reason`:

  | `reason` | |
  |---|---|
  | `squad_order` | its squad follows its player leader's order |
  | `side_changed` | it no longer belongs to the bunker's side |
  | `gun_unavailable` | the turret is wrecked, or no bot can have it now |
  | `gun_refused` | it reached the gun and was refused it; `code` says why |
  | `player_took_gun`, `player_aboard` | a player has the gun, or is aboard while the bot was on its way |
  | `no_progress` | it got no nearer for 6 seconds, or was under way for 90 |
  | `exits_closed` | bots stop short of every place to get out at it could walk to |
  | `died`, `removed`, `left_bunker` | it died, a joining player has its place, or it was out of the bunker when its 10 seconds were over |
  | `other_work`, `dev_hold`, `dev_placement` | it was given something else, or the test-only placement file moved it or sent another bot |
  | `match_ended` | the match was over before it arrived |

- `bot_crew_exit_closed`, when bots stop using a place people get out of the bunker at
  as a goal: `object_index`, `generation` and `bunker_index` as above, `exit`, the
  `position` the bot stopped at, and `next`, where it goes instead (`null` for
  nowhere).
- `bot_crew_unavailable`, once per match for each turret no bot is sent to because the
  loaded data cannot fire it: `bunker_index` and a `reason`.

  | `reason` | |
  |---|---|
  | `turret_muzzle_missing` | no muzzle is loaded for it: it comes with the bunkers' rocket rules |
  | `unsupported_turret_muzzle_rotation` | its muzzle does not point straight ahead at rest |
  | `retail_combat_unavailable`, `unsupported_hospital_primary_bullet` | the combat data has no row for its main weapon |
  | `unsupported_firearm_schedule` | that row has no rate of fire or reload time |
  | `unsupported_turret_magazine` | its magazine holds a single round |
- `bot_gunner_shot`, for every shot of a gunner: the fields of `bot_firearm_shot` without the
  recoil and the reserve, plus `bunker_index`. The records of a hit's consequences are the
  rifle's own (`bot_firearm_lifecycle_planned`, `bot_firearm_death_planned`).
- `bot_gunner_blocked`, at most once a second per gun, with `object_index`, `generation`,
  `bunker_index` and a `reason`: `world_blocked`, `structure_blocked` or `body_blocked` for
  what was between the muzzle and a person, `geometry_coverage_unknown` where the map data is
  not verified, or `perception_budget`, `geometry_query_budget` or `body_query_budget` when the
  gunners' share of the tick was used up and the look waits for the next one.
- `bot_crew_unreachable`, with `bunker_index` and a `reason`, in three cases:
  - Three bots failed and the gun is left for a minute: `reason` is `tries_failed`, with
    `rest_ms` and `failures`, the three bots with a `reason` each: `no_progress`, or the
    code of a refusal at the gun.
  - A walker had no place to get out at left to walk to and the gun is left for a minute:
    `reason` is `exits_closed`, with `rest_ms`.
  - The gun has wanted a bot for 10 seconds and there was none to send. `open_ms` is
    how long, `candidates` how many bots the bunker's side has, and `dropped` how many of
    them were out for each cause below. `reason` is the most common cause; of two as
    common, the one further down.

    | Cause | |
    |---|---|
    | `dead` | dead or downed |
    | `too_far` | every place to get out at is more than 120 m away |
    | `busy` | has other work, is at or on its way to a gun, is held, or is off the ground |
    | `squad_order` | its squad follows its player leader's order |
    | `barred` | failed to get to this gun in its present life; `barred_for` counts what for |
    | `no_navmesh` | the server has no navmesh for this map; always the `reason` then |
    | `off_navmesh` | stands where the navmesh has no floor |
    | `no_exit_on_foot` | no place to get out at is on the floor it stands on |
    | `exits_closed` | bots stop short of every such place on that floor |
    | `not_yet_tried` | its way has not been planned yet, because other bots had their turn first |
    | `route_too_long` | the way there is longer than 120 m |
    | `route_through_passage`, `exit_off_navmesh`, or the route planner's own code | no other way there was found |

    With no bots on that side, `reason` is `no_bots`. It is recorded once, and again only
    after a bot had the gun or when the `reason` is another, at most every 10 seconds. A
    gun kept free for a player, one left for a minute and one whose turret is wrecked have
    no such record, and neither has one bots leave to players after about 200 grants.
- `bot_seat`, for every seat a bot takes, changes or leaves: `object_index` (the
  bot), `generation` (its life), `bunker_index`, `from_seat` and `to_seat` (0 is
  the gun, `null` is on foot), `reason`, `exit` and, when it boards, `ended` (the
  cover or medic work that boarding ended). `exit.outcome` is `on_foot`, or
  `removed` when there was no place to stand.

  | `reason` | The bot |
  |---|---|
  | `player_wants_gun` | leaves the gun to a player near it or aboard |
  | `player_took_seat` | makes room for a player who asked for a seat or begins a life there |
  | `player_took_gun` | gets out because a player has the gun |
  | `gun_not_taken` | goes back to the gun: nobody aboard wants it, and the 10 seconds are over |
  | `sent_to_gun` | takes the gun it walked to |
  | `gun_unavailable` | gets out because the turret is wrecked or it cannot have the gun again |
  | `squad_order`, `side_changed` | gets out for the reason in its `bot_crew_released` |
  | `dev_placement` | was sent to the gun, or out, by the test-only placement file |

  While a player aboard keeps the bot off the gun, nothing is recorded.

- `bot_seat_refused`, when a bot should have moved but could not: the same
  `object_index`, `generation`, `bunker_index`, `from_seat`, `to_seat` and
  `reason`, and a `code` that says why. It stays where it is and tries again on
  every world tick. Each code is recorded once per gun, and again only after the
  gun's bot was asked for something else or moved. The code to expect is
  `hospital_turret_publication_budget_exceeded`: a client is too far behind to be
  sent the turret's new owner.
- A bot that dies in its seat, or whose place a joining player takes, has no
  `bot_seat` row for it. The post's `bot_crew_released` names the reason.
- Once the match has a result, bots stay in the seats they have, and those on their
  way turn back. A player who asks for a bot's seat before the match closes still
  gets it.

## Measurements

How many guns bots reach on the real maps, and how long they take: not measured
yet.

What gunners do there, counted in 5 simulated minutes without players on each of the 6
Domination and 6 Acquisition set-ups (one run each):

| | Domination | Acquisition |
|---|---|---|
| guns a bot held | 94 | 20 |
| of those, guns that fired | 94 | 15 |
| shots, hits, kills | 39,880, 3,525, 572 | 2,382, 197, 32 |

Of the 5 guns that did not fire, 3 had nobody within range and arc whom they looked at,
and the other 2 saw only people behind parts of the map. Every kill had its death notice.
No gun checked is walled in: each has free lines over its whole arc, to both sides.
