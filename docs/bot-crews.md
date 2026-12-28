# Bot crews

In 2.12 Domination and Acquisition, a bot of the bunker's own side mans the gun on
top of each bunker and fires it at enemies on foot. One for each gun starts the match at
its bunker; later ones walk there. Players always come first: a bot gives its seat up to
any player who could have it.

In Acquisition, bots can also crew the Escorts their side has captured and drive them to
their delivery. In Interdiction and Domination the bots of a squad drive the squad's APC to
where the squad fights ([Bots in vehicles](#bots-in-vehicles)). The three are switched on
separately and share the bots: one at a gun, or on its way there, is never called to a
vehicle, and one of a vehicle's crew never to a gun.

Off by default. Turn the guns on with `MAG_GAMEPLAY_V212_BOT_CREWS=turrets`, the Escorts
with `escorts`, the APCs with `apcs`, and all with `turrets,escorts,apcs` (see the
settings table in [retail-v212-integration.md](retail-v212-integration.md)).
Unset, bots never sit down, and packets, records and bot decisions are as
before, except for these, which are new with or without it:

- The removal of a bot whose place a player takes no longer counts against the
  queue of updates of a client on its deploy screen. This only saves a client
  whose queue is full from being disconnected.
- In a match with one player slot, a change of seats and a respawn into a seat wait
  behind the updates that already wait for that client, as in larger matches.
- A vehicle can stand at the edge of the world with its doors, or the place of its
  gunner, outside. The gunner counts as at the edge.
- Whoever survives the end of the vehicle they are in gets out even if no place at
  its doors is free.
- The server refuses to start with an Interdiction profile that has vehicles but no
  `character_damage_rules`, and with an invalid `MAG_GAMEPLAY_V212_BOT_CREW_STARTS` or
  `MAG_GAMEPLAY_V212_BOT_APC_STARTS`.

**State of this feature:** bots choose guns, walk to them and fire them by themselves.
They crew the Escorts they capture and drive their squad's APC. Synthetic tests cover
the behaviour below on the server, and runs on the real maps without players were
counted ([Measurements](#measurements)). A 2.12 client has seen the main cases in real
games.

**What a real game has shown:** one 2.12 client, on test servers, between 2026-12-25 and
2026-12-28. The last game, in Domination, ran the present bot code together with the tactical
abilities and the other open fixes. All other games ran earlier builds.

- **Guns, in Acquisition:** a defender took the gun from a bot and gave it back. The
  test-only placement file had put the bot there
  ([Putting a bot at a bunker gun](retail-v212-integration.md#putting-a-bot-at-a-bunker-gun)).
- **Guns, in Domination:** bots manned all 16 guns by themselves at the start of three
  matches. They fired at the player, hit and killed. The player also took guns from them.
- **Escorts, in Acquisition:** bots captured one, crewed it, waited until a barrier was
  broken, drove 632 m and delivered it. They also delivered one the player had captured.
- **APCs, in Domination:** bots drove their squads' APCs to the end of the road, and came
  to drive the player who waited in one. In the last game that player sat in the back from the
  start of the match and was driven off after 69 seconds: the first minute is the squad's own.
- **An APC the player left beside its road, in Domination:** a bot had the wheel 1 to 3 seconds
  after the player got out, at two places, and brought it to the end of the road. With most of
  the squad dead it took 35 seconds until one was near enough. Seen from the roadside, the APC
  passed without a jump, and it stopped for a second for a teammate on the road. The placement
  file had put the APC at those places.
- **APCs, in Interdiction:** bots drove 680 m with the player aboard, who also took the
  wheel at full speed. A test aid started these rides.

Points marked **(seen)** worked there, by the client's picture or by the server's
records of those games. Points marked **(not confirmed)** have only synthetic tests and
runs without players. Not tried or not looked at in a real game: how a second client
sees any of this, joining while bots are at guns or driving, a squad leader's orders to
crews, a bunker destroyed with a player inside, and a bot firing the gun of a vehicle.

## Behaviour

### What a player sees

- **You can't see from outside that a bot is at the gun until it fires.** The
  client showed no figure and no name at the gun from 13 m away, as one client saw
  it **(seen)**. A player at the gun shows no figure either, but teammates see a
  name. Its fire gives it away: muzzle flash and tracers are drawn
  **(seen)**. The prompt to board is the normal one **(seen)**.
- **You come near on foot.** If you could be given the gun and come within
  **5 m** of a place to board the bunker, the bot leaves the gun **(seen)**. It
  moves to a passenger seat **(seen)**, or gets out when none is free **(not confirmed)**.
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
  confirmed)**. From inside the bunker the client does not ask. While the bot has
  the gun, every client's queue of updates needs two free places for this instead
  of one, of 512 or more; a client that full is about to be disconnected anyway.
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

A bot leaves by the same [exits](retail-v212-integration.md#hospital-bunker-exits)
as a player, but only to a free place where it can stand: never inside the bunker
or behind a wall. If there is none around the bunker, it is taken out of the match
and comes back with its side's next wave; nobody gets a kill for it **(not
confirmed)**.

While it is seated, a bot does no other work, cannot be shot, and cannot leave
the map **(not confirmed)**. It dies with the turret, or with the bunker, like a
player in that seat **(not confirmed)**.

### Bots that start the match at their gun

At the start of three Domination matches all 16 guns had a bot **(seen)**. The rest is
**(not confirmed)** in a real game.

When the first bots of a side come into a match, one of them for each of its working
guns starts beside that bunker instead of at its normal start point: on foot, on the
ground, at the place people get out nearest to the gun from which it can be boarded. It
takes the gun a moment later, by the same rules as a bot that has walked there. So a
player who stands beside the bunker still has 10 seconds to take the gun first, and a
bot whose squad follows its player leader's order goes with the squad. No other work
takes it away from there.

**The first bots of both sides come in only once the match has started and its bunkers
stand.** Usually that is long before their first wave. But while a match still waits for
more players to start, no bots are there. With the setting off they come in earlier, as
before. So a server that fills up with bots should start its matches with one player:
where it needs more (`minimumPlayers` in the Helm chart, 2 by default), a single player
walks an empty map until another joins. The wait has no time limit of its own: if the
match starts while nobody is in the game and ready, no bots come until somebody is.

This is only for a side's first bots of a match, and again after a map change or in a
new match. If they come in over several ticks, because start points are taken, guns
still get one of the bots that have just come in for up to **5 seconds**. If players
hold all the places of a side at that time, nobody starts at its guns, and a bot that
later takes a player's place starts normally. Later lives and rebuilt bunkers are as
described below.

**Who.** Any bot a gun could be given to otherwise. The choice is, in this order:

1. anybody but its squad's leader,
2. a bot of a squad that has no other bot at a gun or on its way to one,
3. a bot of a squad without a player,
4. a bot without a medkit,
5. the bot that would have started nearest.

Bunkers are start points too, so some bots begin their first life beside a gun anyway.
Such a bot is the one for that gun, and stays where it is, unless it is one of the last
choices of points 1 to 3. Then it is only if nobody else has room there.

The same match gives the same choice. All the other bots start exactly where they
would have without this, and the start points of the chosen ones stay empty. A chosen bot
still belongs to its squad and counts in it like any other, and its next life starts at
its normal start point.

**When nobody can.** Nobody starts at a gun when a player is aboard that bunker, or when no
place to get out at will do: there is no room to stand, the gun can't be boarded from
there, or somebody is there already. A bot is then sent to it on foot.

`MAG_GAMEPLAY_V212_BOT_CREW_STARTS=0` turns only this off, to compare the two.

With `apcs`, squads of bots start beside their APC in the same way, and the first bots wait for the
start of the match for that too: see
[Bots that start the match at their APC](#bots-that-start-the-match-at-their-apc).

### How bots choose and reach a gun later

A gun that had lost its gunner got the next bot **(seen)**. The rest is **(not confirmed)**
in a real game.

Every bunker whose turret works and whose data the server knows has one post, from
the moment the match starts. The test aid
`MAG_GAMEPLAY_V212_EMPLACEMENT_ONLY` leaves only the bunker it names with one. Posts without a bot look for one at match start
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
at most **120 m**, never through a zipline, ladder or drop. It boards as soon as its
body is within the radius of a place to board, or within 1.5 m of where it was going:
some guns are too high to reach from the ground. Players may board from up to 1 m
farther away, with a bot at the gun too. On the way it takes no other work and no cover.
It still stops to fight. When something in its way stops it, or its route ends early, it
waits for the way to clear and then plans another from where it stands: after
**1 second**, then after 2, and from then on after 4 each time. When it got at least
**5 m** nearer on its last route it starts again at 1 second.

At some bunkers bots cannot get close enough to every place people get out at. When a
walk to one has stopped **twice within 1 m**, the second time at least **2 seconds**
after the first, with nobody within 1.5 m of the bot, that place is closed for bots
until the bunker is rebuilt or the map changes, and the bot goes on to the nearest other
one it can walk to. If it has none left, its walk ends, but it has not failed: the next
bot goes to a place still open on another floor. When all of them are closed, the gun is
left for **60 seconds**, and then they are all open again. They
are also open again when a gun has wanted a bot for 10 seconds and had none to send,
for whatever reason. A bot that is stopped for good where the navmesh has no floor
cannot walk on itself: its walk ends, and the next bot goes to a place still open.

At most two routes are planned in one tick, for all guns together. A bot whose way turns
out to be longer than 120 m is no choice for that gun until it can have walked the rest
at 4.5 m/s, and for **5 seconds** at least; one that has no way at all, for 5 seconds.
It has not failed: it may be nearer later. Bots not yet tried go first,
also a squad's second gunner; then the others have another turn, the one that has waited
longest first. A bot whose walk ended before it got to the gun is one of those others,
and has waited since then, unless its walk ended because of a player. A bot in a new
life has not been tried yet.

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

A player attacked such guns in Domination **(seen)**: flash and tracers were drawn, cover
protected, no shot of any gunner went farther than 119 m, and the kill feed named the bot and
the gun. The player died four times, always to a single gun, 1.6 to 12.6 seconds after its
first hit, at 27 to 57 m. The rest is **(not confirmed)** in a real game.

This is about bunkers. The bot at a vehicle's gun fights by the same rules;
[what differs is below](#the-gun-of-a-vehicle).

A bot at the gun fires its main weapon at enemies on foot, by the same rules as a bot with
a rifle: players and bots alike, but nobody who is dead, downed, under a parachute or in
a seat. It never fires at vehicles, and never fires the gun's rockets.

**What it can hit.** People within **120 m**, or the weapon's own range if that is less, and
within the arc a gunner turns through: **60°** to either side of straight ahead, **10°** down
and **30°** up. It must have a free line from the muzzle to the middle of the body. A wall, a
placed structure, a ground vehicle or its wreck, or any other person in between holds its
fire, and it does not follow people behind walls, structures or vehicles. Rifle bots still look and
shoot past vehicles. The one exception is the bunker's own gun: the shape of a bunker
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

#### The gun of a vehicle

With `escorts`, the bot at the gun of an Escort fires it, standing or driving, and with `apcs`
the one at the gun of a squad's APC. `turrets` alone changes nothing in vehicles. **(not confirmed)** in a real game.

- **It fires at people on foot only**, never at vehicles or whoever is in one, also not when
  those shoot at it.
- **The gun turns all the way round**, because the 2.12 data sets it no limit to the sides, and
  takes the shorter way. It points **30°** up like a bunker's gun, and **10°** down on an Escort
  or **8°** on an APC, so whoever stands close to the vehicle is below its fire. Every Escort
  and APC gun of the 2.12 data can do that much. The angles are from the vehicle's own floor: on
  a slope the arc leans with it.
- **It keeps pointing at its target while the vehicle turns.** Without a target it turns with
  the vehicle.
- **Shots start at the authored position of the gun's seat**, the middle the gun turns about. The
  loaded data has no muzzle for the guns of vehicles, and a bunker's is not used in its place.
- **Its own vehicle is never in its line.** Every other vehicle, wreck, structure, wall and
  person is.
- **Damage, rate of fire and magazine are those of that vehicle's gun.** A kill names the bot
  and that gun.
- **You take the gun**, and the bot stops in the same update. You get it full, pointing where the
  bot left it. The same goes for whoever gets in after the bot has left it, and for the gun of
  the next vehicle after one was destroyed with a bot at its gun.
- The guns of bunkers and vehicles share the 8 sight rays per tick.

An Escort or APC whose gun the loaded data cannot fire has a bot at it that does not shoot.
`match_configured` names it in `vehicle_guns_unusable`, and also an APC that has a gunner's seat
but a gun no bot can fire.

### What a server operator sees

- `match_configured` has `v212_bot_crews`, for example `["turrets"]`, and with `turrets`
  `v212_bot_crew_starts`: whether bots start the match at their guns. When off it has neither.
- `bot_crew_starts_waiting`, when the first bots of a side are due but wait: `team` and
  the `reason`, `match_not_started` or `bunkers_not_up`. When that is over,
  `bot_crew_starts_ready` has the `team` and `waited_ms`. Each comes at most once a match
  for each side, also if only the starts at the APCs need it. There are no bots in between.
- `bot_crew_start`, for each bot that starts beside its gun: `object_index`,
  `generation`, `bunker_index`, `squad_index`, the `exit` it is at, its `position`
  and `gun_m`, how far that is from the nearest place to board. Its
  `bot_population_spawn` just before still names its normal start point. No
  `bot_crew_assigned` follows; the next record is `bot_crew_boarded` or
  `bot_crew_released`.
- `bot_crew_no_start`, for each gun nobody starts at, once that is settled: `bunker_index` and a `reason`:

  | `reason` | |
  |---|---|
  | `player_aboard` | a player is in the bunker |
  | `gun_unavailable` | the turret is wrecked, or has a bot already |
  | `exits_closed` | bots do not use any of the places to get out at |
  | `no_ground` | there is no room to stand there |
  | `out_of_reach` | one can stand there, but not board |
  | `occupied` | somebody or a vehicle is there |
  | `no_bot` | the side has no bot left that could go |
  | `bunker_exit_...` or another code | the places could not be examined |

  When the places to get out at fail for different reasons, the one named is the
  lowest in this table.
- `bot_crew_starts`, once a match for each side with guns: `team`, `guns`, `placed`, and
  `not_placed`, how many guns for each `reason`.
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
  | `off_navmesh` | it was stopped where the navmesh has no floor and could not walk on to the next place |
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
  recoil and the reserve, plus `bunker_index`, or `vehicle_index` at a vehicle's gun. The records of a hit's consequences are the
  rifle's own (`bot_firearm_lifecycle_planned`, `bot_firearm_death_planned`).
- `bot_gunner_blocked`, at most once a second per gun, with `object_index`, `generation`,
  `bunker_index` or `vehicle_index`, and a `reason`: `world_blocked`, `structure_blocked`, `vehicle_blocked` or `body_blocked` for
  what was between the muzzle and a person, `geometry_coverage_unknown` where the map data is
  not verified, or `perception_budget`, `geometry_query_budget` or `body_query_budget` when the
  gunners' share of the tick was used up and the look waits for the next one.
- `bot_crew_unreachable`, with `bunker_index` and a `reason`, in three cases:
  - Three bots failed and the gun is left for a minute: `reason` is `tries_failed`, with
    `rest_ms` and `failures`, the three bots with a `reason` each: `no_progress`, or the
    code of a refusal at the gun.
  - Every place to get out at is closed for bots and the gun is left for a minute:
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
    | a `reason` of `bot_crew_released` | its last walk there ended for this, and it waits for another turn |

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
  gun's bot was asked for something else or moved.
- The codes in `bot_seat_refused`, in a `bot_crew_released` with `gun_refused` and in
  the `failures` of a `bot_crew_unreachable`:

  | `code` | |
  |---|---|
  | `hospital_turret_publication_budget_exceeded` | a client is too far behind to be sent the turret's new owner; tried again on every tick. The one to expect |
  | `bot_seat_bot_busy` | the bot is on a ladder, under a parachute, held by the test-only placement file or at other work; tried again on every tick |
  | `bot_seat_occupied`, `bot_seat_bunker_full` | somebody has the seat, or every place in the bunker is taken |
  | `bot_seat_turret_destroyed`, `bot_seat_bunker_not_operational` | the turret is wrecked, or the bunker destroyed |
  | `bot_seat_side_mismatch` | the bunker belongs to the other side now |
  | `hospital_turret_bot_grants_exhausted` | the turret has been taken about 200 times and is left to players |
  | `bot_not_alive` | the bot is dead or downed |
  | `bot_seat_exit_unavailable` | the server knows no position to put the bot at |

  Any other code points to a fault in the server or its data.
- A bot that dies in its seat, or whose place a joining player takes, has no
  `bot_seat` row for it. The post's `bot_crew_released` names the reason.
- Once the match has a result, bots stay in the seats they have, and those on their
  way turn back. A player who asks for a bot's seat before the match closes still
  gets it.

## Bots in vehicles

Bots get into the Escorts their side has captured
([Bots crew the Escorts they capture](#bots-crew-the-escorts-they-capture)) and in Interdiction
and Domination into their squad's APC
([Bots drive their squad's APC](#bots-drive-their-squads-apc)). In Acquisition they get into an
APC only to clear it off an Escort's road. The test-only placement file can put them in either.
This is what the server does with a bot in a vehicle. A bot at the wheel, the player taking the
wheel from inside and from outside, and the bot moving to the back for it worked in a real game
**(seen)**. So did coming for an APC left beside its road, and waiting for a teammate on it
**(seen)**. The rest has synthetic tests and headless runs on real maps **(not confirmed)**.

- **Trucks are for players.** Bots neither drive a [motor-pool
  truck](ground-vehicles.md#motor-pool-trucks-212) nor man its gun. One that is parked on a road is in
  the way as every other vehicle is.
- **A bot at the wheel drives for the server.** Every client is told that the server
  owns the vehicle, and never that the bot does. The bot at the gun is the gun's owner,
  as at a bunker.
- **A driver can be shown in a passenger seat**, so that the wheel looks free. It then
  holds both seats and counts as one person.
- **You ask for a seat a bot has.** If the server would give it to you with no bots
  aboard, you get it, and the bot's move reaches your game before your own seat does.
  The bot goes to a free passenger seat, or gets out when there is none. If a driver is
  only shown in the seat you want, it drives on and is shown in another.
- **The vehicle is full.** One bot gets out for you: a passenger first, then the
  gunner, then the driver. The same goes for a life that begins in the vehicle.
- **If you may not have the seat, no bot moves.** You hear the same refusal as
  when a player is in it.
- **A bot gets out** at a place a player would be given, beside the vehicle. If there
  is none, it is taken out of the match and comes back with its side's next wave.
- **The vehicle dies or is delivered.** The bots aboard die with it, or get out, as
  players do. Whoever destroyed it is credited once for each.

While your game is on its deploy screen, the bots' changes of seat wait for it with
the players', at a gun as in a vehicle, and it reads them in order when you are back.
Once 256 packets of these wait, a bot that moves again is taken out of your game
until you are back. None of this can disconnect you.

In the records, `bot_seat` has `vehicle_index` instead of `bunker_index` for these
moves, and `shown_seat` when the bot takes a seat (0 is the wheel, 1 the gun).
`reason` is `player_took_seat` when it makes room for a player. A bot let out by a
delivery has its `bot_seat` row inside the record of that tick, with `reason`
`vehicle_let_everyone_out`. `bot_seat_refused` has `vehicle_index` as well.

### Bots crew the Escorts they capture

In Acquisition, with `MAG_GAMEPLAY_V212_BOT_CREWS=escorts` (or `turrets,escorts`). The server
refuses to start with it if it has no vehicle collision rules (`--vehicle-collision-rules`),
because bots do not stop for enemies. In a real game a crew got in after the capture, waited until a
barrier was broken, drove off, gave the player the wheel, drove on from there afterwards, moved a
parked vehicle aside, stopped for the player on the road without touching them, and delivered the
Escort **(seen)**. The rest has synthetic tests and headless runs on real maps **(not confirmed)**.

- **When the capture is complete**, up to four bots of the attackers walk to the Escort: one
  drives, one takes the gun, two ride along. They are the nearest free ones within 150 m, those
  of squads whose player has given an order last. The last bot of a squad at its objective stays
  there, and so does a bot that arms, defuses, repairs or heals.
- **They walk right up to it** before they get in: to the nearest of the places beside its body where
  people get out, at most 1.5 m from it **(seen** for the driver of a squad's APC**)**. A bot can board from 2 m off
  the body, or 1.5 m off any place where people get out, also those a few metres before and behind it.
  If it has not got to its side 2 seconds after that, has no way on or is threatened, it gets in from
  where it is. If it gets no nearer for 2 seconds before that, or there is no way to the side, it goes to
  the nearest place before or behind the vehicle instead. When the driver sets off, those who can board
  get in at once. Until then they can still be shot. The same goes for a squad's APC and for the driver
  of an APC in the way.
- **Players come first.** If someone who may drive it is within 30 m or aboard, the bots wait
  20 seconds before they get in or set off, once each time players have left it to them. Whoever
  drives keeps it, with the bots as passengers. When they leave it, the 20 seconds count again,
  and bots drive on from there.
- **Passing through the driver's seat is not driving.** The game puts whoever gets in at the wheel if
  that is free, also if they only want to be driven. This is the same for Escorts and a squad's APC. With an
  APC it worked: sitting at the wheel for a few seconds was no drive, and after a real drive a bot
  took over 20 seconds later **(seen)**. The rest is **(not confirmed)** in a real game:
  - You have driven once the vehicle has gone 3 m with the throttle pressed, forwards or backwards,
    since you took the wheel. Rolling down a slope, being pushed, standing still and a short touch of
    the throttle don't count, however far the vehicle gets.
  - A client says nothing of a throttle that is still as it was told last. So if you take a moving
    vehicle from a bot and simply drive on, the bot's throttle counts as yours until your client says
    otherwise, but only while the vehicle does at least 2 m/s. With
    `MAG_GAMEPLAY_V212_GROUND_THROTTLE=0` that speed alone decides.
  - If you haven't driven, it is as if you had not been at the wheel. No 20 seconds start, and any that
    run, or the 60 seconds of a squad's APC, go on. Those of the last real drive do too.
  - No bot gets in while you are at the wheel. Those on their way come on and wait beside the vehicle,
    never before or behind it, because it may roll. If there is no place at its sides, they wait where
    they are, and one that stands before or behind it goes back to its work after 5 seconds. After
    20 seconds at the wheel without driving all go back.
  - If you take the wheel from a bot and leave it again without having driven, a bot drives on without
    the 20 seconds.
- **While it stands and such a player is within 10 m or aboard**, the driver and the gunner sit in
  the back, so that your game offers you both seats.
- **It sets off** when all four are aboard or the driver has waited 15 seconds, and only when the
  road ahead is open: every gate and bridge as it must be, no parked APC across it and no
  vehicle within 20 m ahead. Until then bots of its side are sent to break the first obstacle
  ahead, for two obstacles on the map at a time. While it is being broken the vehicle takes
  another prepared road that is open after 90 seconds, otherwise after 10.
- **Two obstacles at a time, in turns.** If a vehicle's first obstacle still stands after 5
  minutes of work, and an Escort on another road waits for its own, the vehicle gives its turn
  and its crew to that one. It comes back later.
- **An empty APC of its own side across the road** is driven to its prepared place beside the road,
  once, by the nearest free bot. Not while a player is in it, not in the 20 seconds it is left to
  players near it, not in its first minute if a living player's squad can spawn at it (that minute
  begins with the battle if the APC stood there before), and not if something stands where it would
  go. If it stays, the Escort sets off after 30 seconds all the same and waits in front of it, 3 m
  short.
- **The Escort leaves such an APC room to pull out.** It stops 3 m short of every place the APC has
  on its way aside, whether or not a bot is coming for it yet, and drives on by itself when the APC is
  out of the way. If it stands in that way already, because a player has parked the APC there or got
  out of it later, it backs out of it at once. If it can't, because something stands behind it, it is
  given up like any other blocked vehicle, and bots come back after a minute to try again. For an APC
  bots don't move (no prepared place, a player in it, moved once before) nothing changes.
- **It loses its driver.** It brakes to a stop, and a second later one of the passengers drives on.
  If only the gunner is left and no other bot is on its way, the gunner does after 5 seconds.
  A squad leader's new order takes a bot out of the crew once the vehicle stands, and it stops for
  its driver. If a player drives, the bots stay aboard until the player stops.

**When a vehicle does not get on.** A closed gate nobody is breaking, another vehicle, a wreck or
anything else solid ahead counts as a blockage, also before the vehicle has set off:

- After 10 seconds it takes another prepared road that is open, if one passes within 12 m and the
  way onto it is clear. Otherwise it backs up once, up to 10 m, and tries again. It stays 1.5 m
  clear of everything behind it.
- After 30 seconds in all, also if it could not back up, the crew gets out and the vehicle is left
  for a minute, or after 45 if a bot is on its way to drive the APC ahead aside. Then bots come back
  as soon as a road is open or its obstacle can be broken.
- While bots break the obstacle, the crew stays, however long it takes. So do the crews of the
  vehicles queueing behind.
- An Escort's crew also stays while a bot drives the APC ahead aside, even if that has to stand for
  teammates in its way, but for 90 seconds at most from when the Escort first stood for it, and not if
  something blocks the APC too. The Escort still takes another road after 10 seconds. If a player
  stays in front of the APC, the Escort is left after the 90 seconds as above, while the APC waits
  there, and bots come back after a minute to try again.
- Of two that face each other, the one with the higher `vehicle_index` backs up at once, then
  stands for 3 seconds.
- A vehicle that leans more than 45 degrees, or has no ground under it, is left at once.
- One a player left beside its road is driven on if it is within 30 m of it, its nose is less than
  100 degrees off the road and the way back is clear. The ground, the walls and the structures are
  looked at all the way until it is on the road, and one length of the vehicle farther: no corner of
  the body moves more than 1 m from one look to the next. That is done twice. One nose comes round as
  late as at full speed, from which the vehicle has to brake first. The other does as soon as at the
  slowest it takes a corner, 0.4 m/s; only in the first centimetres, while it sets off, a real one
  turns a little more for each metre. What lies between the two is not looked at: beside all prepared
  roads the body gets at most 0.5 m outside the places looked at and those on the road, but in 2 of
  about 563,000 ways tried it was up to 0.63 m.
- It comes over to the road by 1 m in 5. If that way is not clear, 1 m in 3 is looked at in the same
  manner, and then 1 m in 2. It takes the first clear one. From farther than 12 m only 1 m in 2 is
  looked at, and one under way that turns onto another road takes 1 m in 5 or none. A shut gate of that
  road does not count: the crew waits there until it is broken. If a vehicle that was left moves 3 m or
  more with a player at its wheel, driven or not, or a player drives it and brings it back, bots take
  it again afterwards.
- If none of these ways is clear from there, it first backs up straight, at walking pace and without
  turning, to the nearest place from which 1 m in 5 is; places are looked at every metre, 15 m back at
  most. Going back stops 1.5 m short of anything solid behind it, of missing ground and of ground too
  steep for the way over. On its way back it waits for people of its own side behind it and for other
  vehicles, but not for enemies, as every vehicle that backs up. A vehicle that stands on a road of its
  own, within 3 m and with its nose the way that goes, does not do this. Neither does one with only
  another vehicle on its way by 1 m in 5: it waits for that. It does not wait for one that is on a
  steeper way, or on the road right ahead when it would take a steeper way: then it tries the next
  steeper one, and after that it backs up. If it cannot back up either, it does wait for that vehicle,
  as for any on its road: a bot may drive an APC there aside, and otherwise its crew gets out after
  30 seconds and comes back when the vehicle has gone.
- Once it has gone back, there or out of the end of a road to a bunker line, it drives forwards as soon
  as that way is known to be clear. Otherwise a vehicle sets off every 10 seconds at most. The start
  after that waits for both, so a vehicle that has to go back again and again sets off no more often
  than any other. If a player takes the wheel, the next start is due 10 seconds after the last one, as
  ever.
- If there is no such place on any of its roads, its crew gets out at once instead of after 30 seconds,
  nobody is called while it stands there, and a `no_way_back` record says why. One whose nose is more
  than 100 degrees off the road is almost always such a case: bots don't turn a vehicle round. As soon
  as it has been moved, it is looked at anew.
- All this is looked at only for a vehicle that stands and has no player at the wheel, for one road in a
  tick and part of a long way in each. So the answer takes some ticks, and for an APC with several roads
  it may take a few seconds. Until then its crew stays and nobody is called. When something is built or
  destroyed there later, only that is looked at again which this can change.

### Bots drive their squad's APC

In Interdiction and Domination, with `MAG_GAMEPLAY_V212_BOT_CREWS=apcs` (or `turrets,apcs`). It
needs the vehicle collision rules, as `escorts` does. In Domination, bots drove APCs of their own
accord to the end of the road. One left beside its road was backed up and driven on, and it stopped
for the player standing behind it **(seen)**. In Interdiction only rides that a test aid had started
were seen. The rest has synthetic tests and headless runs on real maps **(not confirmed)**. `apcs` is accepted in every mode; in the others
`match_configured` says `not_in_this_mode`. This is what bots do in Interdiction.
[In Domination](#in-domination) they go elsewhere and do the rest in the same way.

- **Only the squad that spawns at an APC crews it**, with all its free bots for whom the ride is
  worth the walk. One drives, one takes the gun, the others ride along. A place stays free for
  each player of the squad who is aboard or on foot within 30 m.
- **A ride is worth the walk** if the bot walks less that way, to the APC and on from the end of
  the road, than straight to where the squad fights, and if it is there in at most 2.5 times the
  time. Riding is seldom faster, but the APC brings armour, a gun and a place to spawn at. So a
  squad fetches it from its start points. A bot that stands at its objective or is threatened does
  not go back for it, and none walks more than 200 m. If nobody can say where the squad fights,
  none goes. This is the same in Domination.
- **A squad with players has it to itself for 60 seconds**, from when the first of them appears
  while the APC stands at its start, or has only rolled off it, and again with each new APC. For
  those who are there before the battle, the 60 seconds count from its start: the first wave of
  their side, with which its first bots come in. Loading and the countdown take nothing off them.
  While the first player of the squad is still on the deploy screen, bots wait for up to 60 seconds
  as well, from the start of the battle at the earliest. A squad of bots drives off at once. A
  player who joins it later does not stop an APC that is under way. After every drive by a player it
  is left alone for 20 seconds again while a player of the squad is within 30 m. Passing through the
  driver's seat is no drive, as for Escorts.
- **It goes to the post the squad works on.** That is the one its player leader has ordered, or
  else the squad's turn. It stays where it is and the squad walks if no prepared road leads there,
  if less than 60 m of one is left, or if a vehicle stands across every road there that nobody
  drives or is about to drive. An APC that is where it was to go is such a one, though its gunner
  stays in it. It takes a road that leads round such a vehicle if there is one.
- **A bot comes to drive you if you wait in your squad's APC.** Without this rule nobody might: the
  squad's bots can start nearer to the fight than the APC. In Domination a bot came, from up to 48 m
  away, and drove the player to the end of the road. After the player had driven the APC back from
  there, the next one came **(seen)**. The details below are **(not confirmed)** in a real game.
  - Once the squad's 60 seconds are over and you have been aboard for 10 seconds more, off the
    wheel, the nearest free bot comes, even if the ride is not worth its walk. Changing to another
    seat does not start the time again. At the wheel it stops, and starts again only if you drive.
    Somebody else who passes through the wheel takes nothing off your time. The others come only if
    it is worth it.
  - A bot that [stayed by the APC](#one-stays-by-the-apc-of-a-squad-with-players) comes first. If
    it is out of the way for another APC just then, or found no place to go to and waits a few
    seconds, the call is held for it, but for no more than 20 seconds. Then the nearest other bot
    comes.
  - Any other bot has to be within 200 m, not threatened, arming, repairing or healing, and not within
    30 m of what the squad fights for. There has to be a road the APC would take anyway.
  - If you drive before the bot is aboard, or stay at the wheel for 20 seconds, it goes back to its
    work. If you only pass through the wheel, it comes on. If it is aboard, it rides along. If you get out before it is aboard, it goes back too, unless the ride is worth
    the rest of its walk. If it is at the wheel by then, it drives off without you.
  - If it dies, cannot get there or is lost on the way with the APC, the next one is called
    20 seconds later at the earliest. After a finished ride your 10 seconds are enough.
  - At the end of the road it gets out like any crew. Nobody drives you on from there until the squad
    has somewhere else to go. If you drive the APC at least 60 m away from where it arrived, all of
    this begins again: wait in it off the wheel, and the next bot drives you to the end of the road once
    more. The wheel stays yours for the usual 20 seconds after you have driven.
- **No crew drives you out of a fight**, whether you called it or it came by itself. While a player
  of the squad is at the gun and fights, the bots get in, but the APC does not make its first start.
  **(not confirmed)** in a real game.
  - Each shot holds it for 10 seconds, without a limit.
  - Somebody whom a bot at that gun could shoot at holds it too, but for at most 60 seconds. They count
    from your last shot or from when the driver took the wheel, whichever was later.
  - This is about the first start only. An APC under way does not stop for a fight, and a passenger
    does not hold it.
- **Getting in, setting off, giving way and being blocked** are as for an Escort. A bot held up in
  the crowd at the start has 20 seconds instead of 6 before it walks to the post instead, and the
  APC does not wait for it. A side's APCs leave one after the other: behind one that has a crew,
  the next waits up to 40 seconds instead of 30 before its bots get out.
- **At the end of the road everybody but the gunner gets out** and goes on to the post. An APC that
  comes to another one parked within the last 45 m has arrived too. The gunner stays until there
  has been nobody to shoot at for 60 seconds, or the squad works on another post. No bot of the squad
  gets into an APC that has arrived to go to the same place again, also not by another road, until a
  player has driven it at least 60 m away, as the crow flies. After that the rules above decide as
  for any APC that stands. A few metres, or a look at the wheel, change nothing. A gunner who is still
  aboard rides along for as long as a player has the wheel, also when they halt, and gets out once the
  APC stands and nobody has it.
- **A gunner left alone on the way drives.** If the driver is gone and no other bot is aboard or on
  its way, the gunner takes the wheel after 5 seconds.
- **The squad's post changes on the way.** Whenever a post changes hands, all squads are given
  their turns anew. If the road to the new post is within 12 m and the APC can turn onto it, it
  does. It does not turn while something blocks it, and if it rolls past the other road it goes
  on to the old post. Otherwise it goes on as long as its side still has something to do at the
  old post, or if it is within 45 m of the end. If that post has been won, or the player leader
  has ordered the new one, the crew brakes, gets out and walks.
- **With a player of the squad aboard** the APC goes on to where it was going.
- **You begin your life in the moving APC** if it is your spawn point, and get a bot's place if it
  is full.
- **Only the squad that spawns at it gets its wheel.** The 2.12 client offers it to nobody else, and
  with `apcs` the server refuses it to others in Interdiction and Domination
  (`ground_wheel_of_another_squad`). Other squads can still ride along.

#### Bots that start the match at their APC

It is the same in Interdiction and Domination. In a Domination match 56 bots started beside seven
APCs and were aboard within 0.1 seconds, and all their rides arrived **(seen)**. The rest is
**(not confirmed)** in a real game.

When the first bots of a side come into a match, those of a squad without a player start beside the
squad's APC instead of at their normal start points: on foot, on the ground, where people get out of
it. They get in a moment later by the same rules as bots that have walked there, the first at the
wheel, the next at the gun, and drive off once all of them are aboard. Whether the ride is worth the
walk is not asked, because they have none.

- **As many as the APC has seats for bots.** Those who would have started nearest to it go first. The
  others start where they would have without this, and fetch the APC or walk by the rules above.
- **Only if they could drive off now.** The APC stands and works, nobody is aboard, and the rules
  above give it a road that is open from where it stands. An APC right behind another one counts
  as free if that one gets a crew. Otherwise the whole squad starts as ever.
- **Only one with a player in the squad**, also one who has yet to appear, and that one stays there:
  see [below](#one-stays-by-the-apc-of-a-squad-with-players). If a player joins a squad of bots
  while the bots stand beside the APC or are aboard and it has not set off, they get out and leave
  it to the player.
- **Only on free places.** Nobody starts inside or against a vehicle, where somebody stands, where the
  APC can't be boarded from, or where another APC of the side drives in the first 40 m of any road it
  may take: in Interdiction those to its squad's post, in Domination all that are open. If it has to
  go back first, that way counts too. With fewer places fewer bots start there.
- **Only a side's first bots of a match**, and again after a map change or in a new match. If they come
  in over several ticks, more of the squad may join for up to **5 seconds** while the APC stands, and it
  waits that long for them unless it has no seat left for a bot. Later lives start as ever.
- **The first bots of both sides come in only once the match has started**, as for the
  [guns](#bots-that-start-the-match-at-their-gun).

##### One stays by the APC of a squad with players

Without this the squad's bots are far ahead when a player who waits aboard gets a driver, and the
one that is called may be shot on the way back. In Domination the bot waited beside the APC, kept up
with it while it rolled, and drove about 70 seconds after the start of the battle **(seen)**. The
rest is **(not confirmed)** in a real game.

- **One bot starts on foot beside the APC**, by the rules above, whoever of the squad sits in it
  already. The others start as ever. That is also so if a player is at the wheel by then, where the
  game puts whoever gets in first. Then nobody starts before or behind the APC, because it may roll.
  An APC beside its road gets its bot too: where it can go is looked at later.
  If that player has [driven](#bots-crew-the-escorts-they-capture) it since they took the wheel, all
  start as ever. Who drove it before, changed seats and is back at the wheel gets a bot, which goes when
  they drive again.
- **It leaves the APC to the players** for the whole 60 seconds. It stands beside it, out of its way
  and of that of the side's other APCs, if there is a place no prepared road touches at all.
  Otherwise their first 40 m count, and it steps aside for an APC that bots drive there and comes
  back. It shoots back, but takes no other work.
- **Then it drives.** Once you have been aboard for 10 seconds more, off the wheel, it takes the
  wheel, even if it is being shot at. If nobody of the squad is aboard, it takes the APC if a crew
  would come for it, and goes to fight like the others if not.
- **It keeps up with an APC that rolls away** while nobody drives it: it looks for a new place right
  beside it, once a second at most, and never before or behind it while a player is at the wheel. If it
  finds no way there for 5 seconds, it goes to fight.
- **It goes to fight** as soon as a player [drives](#bots-crew-the-escorts-they-capture) the APC off or
  the APC is lost, and if a player drives it when the 60 seconds are over. 20 seconds after them it goes
  in any case, also if a player has only sat at the wheel, unless it has been called by then, a call
  is held for it because it has stepped aside, or it is still being looked at where the APC can go.
- **Nobody takes its place if it dies.** A driver is called as above, 20 seconds after that at the
  earliest.
- **Once a match.** A player who joins a squad of bots later changes nothing about its start.

`MAG_GAMEPLAY_V212_BOT_APC_STARTS=0` turns only these starts off, both kinds, to compare.

#### In Domination

Which road an APC takes here is **(not confirmed)** in a real game, only that it gets to the end of
one **(seen)**. Only the attackers have APCs. The defenders' trucks have no
seats, and bots leave them alone.

- **To the bunker line first.** The crew stops there while the outermost bunker before the point
  the squad works on stands, or while the squad has one of its lane's defences to break
  ([bot-breach-order.md](bot-breach-order.md)). Only whether the bunker stands now counts: one the
  squads have given up, one that has been repaired and one before a point their side has secured
  still hold the APC. The bunker is the first one the breach plan names for that point, and stays
  so if a later plan gives it to another point. A bunker no plan names holds nobody, and with the
  breach order switched off none does.
- **Then to an objective** their side has something to do at, and whose own outermost bunker is
  gone: the squad's own if an open road leads there, else the one with the shortest open road.
  Without any, to the bunker line as well. For an APC that stands, only roads count that it can get
  onto from there.
- **A player leader's order comes first.** The APC goes to what is ordered. If the road there is
  closed or out of its reach, or a defence of a lane is ordered, it goes to the bunker line. If no
  road leads there at all it stays, and the squad walks.
- **No APC waits for a gate or a bridge**, and no bot opens one for it. A road counts only if every
  gate ahead is gone and every bridge ahead stands. Some bunker lines have two roads: an open one
  that ends short of the line, and one through a gate. An APC that sets off once the gate is gone
  takes the second. One already at the end of the open road does not drive on.
- **When its road closes on the way**, the APC turns onto another one if it can. Otherwise the crew
  gets out and walks. That is also so with a player of the squad aboard, who is otherwise taken to
  where the APC was going. The player keeps the seat, and is offered the wheel for 20 seconds
  before the APC turns. A bunker ahead that stands again, or one a player leader's order no longer
  sends them past, closes the road in the same way; an APC already past it finishes its ride.
- **Bots that stand nearer to the fight than the road ends** do not come back for the APC. The
  others of their squad take it without them.
- **Back from the bunker.** The roads to the bunker line end tens of metres from every other road.
  An APC at the end of one goes back along it at walking pace, up to 120 m, to where the road it
  wants parts from it, and sets off again from there. It stops for whoever is behind it. It does not
  set off while a vehicle or a structure stands within the first 20 m behind it. While that is a
  structure, or a vehicle nobody drives or is about to drive, no crew is called. If the way back
  stays blocked for 30 seconds, the crew gets out, as for any blockage, and none comes back before
  those metres are free. Of two APCs behind each other the rear one leaves first. The road counts as
  open only if everything on it is from that place on.
- **It stops 1 m before the end of its prepared road**, because the front would touch a wall or a
  bunker at the end of some.

In the records, `bot_vehicle_crew` has an `event`:

| `event` | |
|---|---|
| `called` | the vehicle has a crew from now on, with `for_player` if a player who waits in a squad's APC gets a driver, and `at_start` if its first bots start the match beside it; `for` is `delivery`, `post` for a squad's APC (with the post as `objective` in every row), `bunker_line` for one in Domination, or `aside` for an APC on an Escort's road |
| `starts` | a bot starts the match beside it, with its `seat` and `position`; its `bot_population_spawn` just before still names its normal start point, and no `assigned` follows |
| `stays` | a bot of a squad with players starts the match beside its APC and stays there, with its `position`; `clear_of` is `every_road` or, if there was no such place, `first_metres`. If it is called later, its `assigned` has a `route_m` of 0. Otherwise it has a `released`, without a `called` or an `over` |
| `follows` | the bot that stays by an APC goes to a new `position` beside it, because it has moved and nobody has driven it |
| `assigned` | a bot walks to it, with `route_m` |
| `boarded`, `complete` | a bot got in; all places are filled, `after_ms` it was called |
| `released` | a bot goes back to its work; `reason` is `died`, `other_work`, `no_progress`, `squad_order`, `player_drives`, `player_at_wheel` (for 20 seconds, without driving), `no_way` (it stood where a vehicle with a player at the wheel may roll, and there is no place beside it), `place_taken`, `set_off`, `vehicle_gone`, `delivered`, `not_needed`, `match_ended`, a reason of `gives_up` and others. For one that stayed by an APC it is `died`, `vehicle_gone`, `player_drives`, `apc_left` (a player has driven it from its start and is no longer at the wheel), `no_way` (to where the APC has rolled), `not_needed`, `no_ride` (nobody needed it for 20 seconds after the players' time) or `match_ended` |
| `new_post` | the APC goes to another post (`objective`) or to the bunker line from now on, or takes another road there because its own has closed |
| `road` | `closed_by` is what closes its main road, or `null` |
| `refused` | a bot could not change its seat; `code` says why |
| `steps_aside` | a bot on foot is sent out of the vehicle's way |
| `no_way_back` | the vehicle was left beside its roads, and it can get onto none of them, not even by backing up; once for each place and goal, when its crew gets out or when a player waits in it for a driver. `roads` has for each a `route`, `why` and, if the ground behind was looked at, `room_behind_m`, how far it could go back. `why` is what is in the way forward from where it stands, by 1 m in 2, the steepest it tries: `too_far`, `faces_away`, `road_ends_too_soon` (before it would be on it, even so), `ground` (none, or too steep), `map`, `structure` or `vehicle` |
| `nobody_comes` | the call of a player who waits in their squad's APC is due, and no bot is called; `reason` says why (see below) and `waited_ms` how long they have waited |
| `gives_up` | bots leave the vehicle for at least `for_ms`; `reason` is `blocked`, `off_the_road`, `on_its_side`, `no_ground`, `cannot_start` or `gives_turn` |
| `over` | there is no crew any more; `reason` is `delivered`, `vehicle_gone`, `not_needed` or that of `gives_up`; for a squad's APC also `arrived`, `no_road_to_post`, `left_to_players` (its head start), `player_drives`, `player_at_wheel` or `nobody_near` |

`nobody_comes` only tells; it changes nothing about who drives when. It has the first `reason` that
applies in the order of this table. That is only the order for telling: whether a bot comes is decided
before, and in another one.

| `reason` | |
|---|---|
| `no_post` | the squad has nowhere to go with it, or no road there is open (`for` is `null`) |
| `arrived` | bots have driven it there, and it still stands less than 60 m from where that ended |
| `given_up` | bots have left it for a while; `given_up_for` is the `reason` of their `gives_up`, such as `gives_turn` |
| `held` | the call waits for the bot that stays by the APC, which is out of the way for the moment |
| `again_later` | the last bot called for this player was lost; the next may come in `again_in_ms` |
| `no_bot` | no bot of the squad would come |
| `at_the_end` | less than 60 m is left of every road there |
| `parked_on` | the vehicle `parked`, which nobody drives, stands on the road, on the only way onto it, or right behind if the APC has to go back first. Also if it is only that which keeps the APC from its post and it would take the bunker line instead |
| `off_the_road` | it can't get onto a road there from where it stands |

- `for` is where it would go. If it can't get to its post and has no other goal, or something parked is on
  the road to the post, that is the post.
- `left_m` is how much is left of the road with the most, counted as the 60 m are: from the middle of the
  APC to the very end. It is missing without a post.
- `nearest_bot_m` is how far the nearest living bot of the squad is, in a straight line, and
  `nearest_bot` what keeps it: `threatened`, `too_far` (more than 200 m), `at_the_post` (within 30 m of
  what the squad fights for), `other_work`, `found_no_way` (to an APC, a moment ago) or `free`. Both are
  missing if none is alive.
- A reason is told once. Another one is told when it applies, but not within 10 seconds of the last
  record. It starts anew when nobody waits any more, or once a bot has been called.
- Nothing is told while it is still looked at where the APC can go, nor of a squad without a player
  aboard. If a `no_way_back` has been recorded for the place and the goal since the player began to wait,
  the last three reasons are not told.

`match_configured` has `v212_bot_apc_starts` with `apcs`: whether squads start at their APCs. If they
do, two more records tell how it went, once that is settled:

- `bot_apc_no_start`, for each APC nobody starts at: `vehicle_index`, `squad_index` and a `reason`:

  | `reason` | |
  |---|---|
  | `player_drives` | the squad has players, and the one at the wheel has driven the APC since they took it |
  | `not_operational` | the APC is wrecked or not there |
  | `somebody_aboard` | somebody sits in it, and the squad has no player |
  | `crew_leaves` | its bots have set off or are getting out |
  | `no_bot` | no bot of the squad came in, or all have other work |
  | `no_open_road` | its crew would have no road now |
  | `no_room` | nobody can stand beside it |
  | another code | the APC can be laid on none of its roads, or the places could not be examined |

- `bot_apc_starts`, once a match for each side with APCs: `team`, `apcs`, `placed` (the APCs somebody
  started at), `bots` (with those who stay by one), and `not_placed`, how many APCs for each `reason`.

`bot_crew_starts_waiting` and `bot_crew_starts_ready` come with this as with the
[guns](#what-a-server-operator-sees).

### How a bot drives

The test-only placement file can also have a bot drive
([Having a bot drive a vehicle](retail-v212-integration.md#having-a-bot-drive-a-vehicle)).

- **It follows the road prepared for the vehicle** and is delivered when its front touches
  the trigger box, as when a player drives. The road changes on the way only when it is
  blocked (above).
- **It stops** 2 m short of a gate that still stands, of any other structure and of the gap
  where a bridge is down; 2 m short of a teammate whom any part of the vehicle would touch,
  also its side in a bend; and 3 m short of another vehicle. It drives on when the way is
  free. A teammate who already stands against its side does not hold it. It does not steer
  round anything.
- **Teammates in the way.** Free bots on foot step aside, and go back to their work when it has
  passed. It never moves a player, or a bot that is busy at an objective. After 5 seconds it
  creeps on at 1 m/s, as long as its body stays half a metre from the middle of everyone, or as
  far as they already are. Otherwise it waits.
- **It does not stop for enemies.** It runs them over.
- **You can take the wheel at any time**, also at full speed. The bot moves to another seat,
  and the vehicle is yours where it is and as fast as it is.
  If you ask from inside while it does 1 m/s or more, you get the wheel a moment later, after 0.1 to
  0.15 seconds, and the bot drives on until then. In many of the lab's takeovers the vehicle stood
  still on the new driver's screen first, probably because the game got the vehicle's last position
  together with the wheel. So your game gets no more positions of it once you have asked
  ([`MAG_GAMEPLAY_WHEEL_PAUSE_MS`](retail-v212-integration.md)). The game of everyone aboard is also
  told to follow the vehicle over a longer time, so that it still rolls on your screen when the wheel
  is yours ([`MAG_GAMEPLAY_V212_VEHICLE_FOLLOW_MS`](retail-v212-integration.md)). The pause helps, but
  it is no full cure **(seen)**: the speed broke down clearly in 12 of 12 takeovers in which the lab
  undid it, and in none of 12 with it. In a later round with the pause the picture still slowed
  down clearly in five of seven, for about a second. In one of these the vehicle really stood, as
  before; for the others that is not known. If you change seats, get out or die in that moment, you don't get the wheel.
  Another player who asks for it in that moment is refused, as if you had it already.
- **You walk up to it.** If you may have the wheel, it slows to walking pace while you walk
  towards it or stand within 2 m of it, for at most 10 seconds each time. If you only stand
  near the road, it does not. While you are within 10 m, and for 3 seconds after, the driver is
  shown in the back, so that your game offers you the wheel. When you get in, it waits 2
  seconds, also if it was only about to set off. Changing seats inside does not stop it. An
  enemy or a player of another squad's APC does not slow it.
- **The trip ends** when a player has the wheel, the vehicle is destroyed or delivered, or the
  match has a result. The vehicle then stays where it is. Without its driver it brakes first.

In the records, `bot_drive` has a `state`:

| `state` | |
|---|---|
| `started` | with `length_m`, `closed_by` (the first objective on the road whose gate or bridge is not as it must be, or `null`) and `off_the_line_deg`, how far the vehicle is turned from the road; `backs_out_to` is the road it goes back for, if it only goes back on this one, and `straight_back_m` how far, if it goes straight back from beside that road first |
| `waiting` | `waits.for` is `road` (`waits.index` is the objective, `null` for a structure without one), `vehicle`, `teammate`, `player` (slowing for one), `boarding`, or `delivery` (at the end of its road and not delivered yet) |
| `moving` | nothing holds it any more |
| `backs_up` | it goes back `metres`, because of what `waits` names |
| `other_road` | it goes on along `next_route` |
| `ended` | `reason` is `delivered`, `arrived` (a road that leads elsewhere), `player_took_wheel`, `driver_gone`, `driver_called`, `new_post`, `backed_out` (it is back where another road parts, or where it can get onto its road from), `no_road_to_post`, `vehicle_gone`, `blocked`, `no_ground`, `stopped` or `match_ended` |
| `refused` | it could not start; `reason` says why |

All have `vehicle_index`, `generation`, `driver`, `driver_generation`, `route`, `why`
(`crew` or `requested`), `along_m` and `speed_mps`. `waiting` and `moving` are recorded at most once a
second.

`wheel_pause` is recorded when a player's wait for the wheel is over: `vehicle_index`, `generation`,
`player`, `speed_mps` (when they asked), `lasted_ms`, and `given`, whether they got the wheel. `ended`
says why it was over: `time`, `slow` (below 1 m/s) or `driver_gone`, and without the wheel `left_vehicle`,
`other_seat`, `died`, `disconnected`, `vehicle_gone` or `match_ended`. If the wheel was refused in the end,
`given` is `false` and `code` says why. The request itself has two `event` records, one with
`wheel_pause_ms` when it was made and one when it was carried out.

## Measurements

### Starting at the gun or walking there

Whole rounds of the server alone on the real maps, with gunners firing: three
Domination and three Acquisition maps with two match-ups each, three rounds of each with
starts at the guns and three without, 72 in all. One build ran them all. It differed from
the server in two points: the first bots also waited for the bunkers with starts off, and
the luck of the shots was different in each of the three rounds.

**These rounds have no players, and bots don't attack a bunker the way people do.** They
show how the server behaves, not how hard the guns are on players.

Totals of 18 rounds each:

| | Domination, at the gun | Domination, on foot | Acquisition, at the gun | Acquisition, on foot |
|---|---|---|---|---|
| Guns with a bot at 30 s | 288 of 288 | 87 of 288 | 144 of 144 | 110 of 144 |
| Attackers killed by guns, first 60 s | 202 | 68 | 227 | 170 |
| ... first 3 minutes | 1500 | 1154 | 629 | 530 |
| ... whole round | 11,870 | 10,771 | 1410 | 1579 |
| Attackers killed by anything, first 3 minutes | 3210 | 2824 | 1762 | 1670 |
| Objectives completed or locked, first 3 minutes | 286 | 340 | 159 | 165 |
| ... whole round | 1042 | 1089 | 415 | 399 |
| Points defenders lost in 10 minutes, of 18,000 | 1120 | 2392 | 0 | 0 |
| Rounds attackers won | 10 | 11 | 0 | 0 |
| Guns lost, first 3 minutes | 37 | 41 | 66 | 77 |
| First gun lost, median | 108 s | 101 s | 70 s | 69 s |
| Killed by a gun within 5 s of their start | 1 | 0 | 0 | 0 |

"Killed" is what the server counts as a kill: the shot that puts somebody down, even if a
medic helps them up later.

- **Domination starts slower for attackers.** They lose more people in the first minutes
  and complete fewer objectives. After that it evens out: the same maps are won and lost.
  Differences as large as these early ones came up in about 1 of 100 random regroupings of
  the rounds. Rounds with the same input differ a lot too: in three of them the first gun
  fell after 61, 199 and 292 seconds.
- **In Acquisition only the first minute is clearly different.** Attackers never won a
  round there, either way, so these rounds can't show whether winning gets harder.
- **Hardly anybody is shot where they start.** In Domination guns fired at 96 of 25,764
  attackers within 5 seconds of their start or landing with starts at the gun, and at 99
  of 24,827 without; in Acquisition at 36 of 7799 and 44 of 7942. The nearest gun is 92 m
  or more from every place attackers start the match at; later starts can be nearer. Guns
  reach 120 m, and half of all kills are at 42 m or less in Domination and 45 m in
  Acquisition.
- **Cost.** Crews and gunners together take 0.23 ms of a server tick in Domination with
  starts and 0.21 ms without, and 0.03 ms in Acquisition both ways; 0.39 and 0.37 ms and
  0.14 and 0.12 ms in 99 of 100 ticks. The longest was 35 ms with starts and 13 ms without.
  The tick that places the first bots spends 60 ms on it instead of 53 in Domination and
  21 instead of 19 in Acquisition. A tick is 50 ms long, so in Domination that one is late
  either way. All this on a machine busy with other work.

Every gun got a bot that started beside it, and each boarded one tick later. In each set of
144 guns, 9 to 38 of these bots began there anyway and were not moved. 15 to 35 started
within 2 m of the nearest place to board; the others are up to 5.8 m away and board from
the place people get out at, as after a walk.

### What gunners do

Counted in 5 simulated minutes without players on each of the 6
Domination and 6 Acquisition set-ups (one run each):

| | Domination | Acquisition |
|---|---|---|
| guns a bot held | 94 | 20 |
| of those, guns that fired | 94 | 15 |
| shots, hits, kills | 39,880, 3,525, 572 | 2,382, 197, 32 |

Of the 5 guns that did not fire, 3 had nobody within range and arc whom they looked at,
and the other 2 saw only people behind parts of the map. Every kill had its death notice.
No gun checked is walled in: each has free lines over its whole arc, to both sides.

### What it costs

Domination with 224 bots and 32 clients on two maps with 16 turrets each: three runs of
300 simulated seconds with the setting off and three with it on, in turn, on a Mac busy
with other work (load 4 to 7.5). The first 20 seconds are left out. Tick work is the
whole tick without the simulation's own waiting. Each cell has the three runs, in ms:

| | Map 1, off | Map 1, on | Map 2, off | Map 2, on |
|---|---|---|---|---|
| Tick work, mean | 7.61, 7.66, 7.70 | 7.61, 7.21, 7.48 | 7.34, 7.71, 7.30 | 6.16, 6.86, 6.06 |
| ... median | 6.02, 5.97, 6.06 | 6.22, 5.78, 6.20 | 5.97, 6.09, 5.82 | 5.36, 5.93, 5.32 |
| ... 99th percentile | 22.7, 27.3, 23.3 | 25.6, 26.2, 23.5 | 25.1, 27.0, 24.5 | 20.4, 22.5, 18.7 |
| Crews and gunners, mean | 0.00 | 0.24, 0.24, 0.23 | 0.00 | 0.26, 0.29, 0.26 |
| ... 99th percentile | 0.00 | 0.38, 0.36, 0.37 | 0.00 | 0.37, 0.40, 0.38 |
| ... longest | 0.01 | 12.3, 0.7, 0.8 | 0.01 | 0.4, 0.7, 0.4 |
| Bots, mean (crews and gunners included) | 4.23, 4.36, 4.37 | 3.99, 3.80, 3.84 | 3.76, 4.11, 3.94 | 2.74, 3.06, 2.75 |
| Perception, mean | 0.21, 0.21, 0.22 | 0.21, 0.19, 0.21 | 0.25, 0.24, 0.22 | 0.18, 0.21, 0.17 |
| Rifles, mean | 0.56, 0.55, 0.54 | 0.53, 0.52, 0.55 | 0.61, 0.61, 0.58 | 0.58, 0.63, 0.54 |
| Sent to all clients, kB/s | 297, 300, 303 | 315, 312, 326 | 304, 300, 307 | 322, 316, 314 |

- **Within the limits** of 0.5 ms on average and 1 ms at the 99th percentile for crews and
  gunners together. Bots were at a gun in every tick counted, at 14 to 16 guns on average.
- **The whole tick does not show it.** The means are lower with the setting on, because the
  match goes differently and bots plan fewer routes. The 99th percentile on map 1 is
  2.3 ms higher with it on (medians of the runs), but the runs with it off differ by 4.6 ms
  among themselves.
- **Vehicles in the way** were added after these runs. Crews and gunners on average, in
  ms, three runs each with and without the check for them, in turn:

  | | With | Without |
  |---|---|---|
  | Map 1 | 0.23, 0.24, 0.33 | 0.24, 0.23, 0.25 |
  | Map 2 | 0.27, 0.27, 0.34 | 0.27, 0.27, 0.28 |

  Other work on the machine (load 25 to 35) slowed the two runs above 0.3; their 99th
  percentiles were 0.83 and 0.70, and 0.36 to 0.40 in the other four. Bots drove nothing there, so
  the nearest vehicle was 98 m from a gun and hid nobody. With one put 15 m before every
  gun for the measurement, vehicles did hide people, and it took 0.25 to 0.30 ms.
- **With the setting off** no cost was found. The part of the tick that handles objectives
  took 1.04 ms instead of 1.03 on average, and 1.52 ms instead of 1.47 at the 99th
  percentile, in 16 pairs of runs; runs of the same build differ by more. Two more pairs
  are left out: other work (load 26 and 38) slowed the run with this feature in both, to
  2.1 and 1.9 ms.
- Clients get 4 to 5 % more data, about 0.5 kB/s each. No client was disconnected and no
  tick failed.
- **Late ticks on one Acquisition map** (over 50 ms) come from bots that look for a way to
  an objective they cannot reach on foot, not from crews. It happens with the setting off
  too. Usually it is a few dozen ticks in the first minutes. Hundreds follow in a round in
  which one obstacle is never blown up, because then no defender behind it finds a way to
  the last objective. That was one of six rounds with starts at the guns; keeping the
  obstacle up on purpose brought it back with the setting off.
- **One tick is not in this table:** the one that places the first bots, once in a match.
  It spends about 50 ms on map 1 and 63 ms on map 2 on that with the setting on, and 11 ms
  with it off. Most of the difference is not the crews. Here the bots come in one tick
  later, when squads already have objectives and the bunkers stand, and the server then
  looks for free ground around some 27 start points for the first time. With the setting
  off and the bots held back by one tick, it took 47 ms on map 1 too, against 60 ms in
  the matching run with it on.

The same runs show the effect on the match, bots against bots:

| First 300 s | Map 1, off | Map 1, on | Map 2, off | Map 2, on |
|---|---|---|---|---|
| Attackers killed | 227, 228, 225 | 324, 372, 315 | 268, 230, 231 | 428, 417, 418 |
| Defenders killed | 193, 199, 182 | 131, 118, 165 | 281, 212, 231 | 188, 184, 182 |
| Bunkers destroyed at least once, of 16 | 4, 4, 7 | 3, 2, 4 | 2, 7, 5 | 0, 0, 0 |
| First bunker destroyed after, s | 99, 95, 96 | 111, 216, 103 | 84, 72, 76 | none |

**So manned guns make the start of a Domination match clearly harder for attacking bots:**
40 to 80 % more of them are killed, and on map 2 no bunker fell in 5 minutes. How
people cope with the guns is not known.

Seconds each bunker was destroyed at, for the first time: map 1 off 99, 101, 113, 297 /
95, 100, 153, 159 / 96, 100, 172, 186, 267, 267, 284; on 111, 121, 140 / 216, 226 / 103,
111, 141, 162. Map 2 off 84, 174 / 72, 84, 146, 154, 162, 228, 228 / 76, 90, 120, 134,
148; on none.

### Bots in vehicles

Four Escorts driving at once cost 0.09 ms of a world tick on average and 0.12 ms in the
99th percentile (`bots.vehicles`; three headless runs of 300 s on one map, on a Mac).

With the guns of the Escorts firing, in three whole matches on that map with
`turrets,escorts` and no players, the gunners of bunkers and vehicles together cost 0.05 ms on
average and 0.15 ms in the 99th percentile (`bots.gunners`). The Escorts' gunners hit 41, 33 and 37
times and killed 15, 17 and 19 people, half of the hits from 26 m or nearer. Nobody was hit by
their own side.

Sixty headless Acquisition matches at full length with `turrets,escorts`, bots only, twenty on each
of three maps. The aim was a delivery in more than half of them and at least two wins for each side:

| Map | Attackers won | Defenders won | Matches with a delivery | Escorts set off | Delivered | Length (median) |
|---|---|---|---|---|---|---|
| Subpen | 20 | 0 | 20 | 45 | 40 | 709 s |
| Panama | 18 | 2 | 20 | 45 | 38 | 918 s |
| VOZ | 15 | 5 | 16 | 41 | 31 | 926 s |

**On Subpen the defenders never won**, so that map misses the aim. With `turrets` alone they had won
three of three, one on each map. Of the 22 Escorts that did not arrive, 17 were under way when the
match ended.

**The other five stood in front of a parked APC, all on VOZ, and those are the five matches the
defenders won there.** The Escort set off after its 30 seconds although the bot that was to move the
APC aside hadn't reached it. It stopped right behind the APC, which then had no room to pull out: each
waited for the other until the Escort was given up. Now the Escort leaves that room and waits for an
APC that is on its way.

Thirty matches since then, with the roads that ended against a delivery container on VOZ and Subpen,
and one on Panama, led through its door:

| Map | Matches | Attackers won | Defenders won | Matches with a delivery | Escorts set off | Delivered | Length (median) |
|---|---|---|---|---|---|---|---|
| Subpen | 5 | 5 | 0 | 5 | 12 | 10 | 643 s |
| Panama | 5 | 5 | 0 | 5 | 10 | 10 | 1120 s |
| VOZ, the roads of the matches above | 10 | 8 | 2 | 10 | 21 | 18 | 972 s |
| VOZ, two more roads | 10 | 9 | 1 | 10 | 24 | 19 | 969 s |

No Escort and APC blocked each other. **One trip of the 67 was still given up behind a parked APC**, in
the last row: the bot that was to move it had 145 m to walk and the Escort's 45 seconds ran out while
it was under way. The attackers won that match all the same. Such a walk mostly took 32 seconds in
these matches, and 54 at most. The other nine trips that did not deliver were under way when the
match ended.

Two more matches, one on Subpen and one on VOZ, broke off and were run again: the server refused every
tick from some moment on (`acquisition_move_target_not_living`), because a vehicle was to appear
where a downed bot was lying. One run with `turrets` alone ended the same way. That is fixed: the bot is
pushed aside or killed, as a living one is.

In nine earlier matches trips waited 0 to 70 s for teammates, and bots broke an obstacle in 0.4 to
3.3 minutes. Nobody was run over by their own side in the sixty matches.

In earlier runs on the same maps bots were kept from breaking obstacles or from moving parked APCs.
There each vehicle stood for 30 s before it was given up, and its bots came back about every two to
four minutes. With all Escorts captured in the first seconds, single ticks cost up to 20 ms while
crews were being called (22 to 76 ticks over 1 ms in each run). That was the planning of walks to a
vehicle, mostly of ones refused for being longer than 150 m. Planning now ends as soon as a walk is
sure to be too long: over 66 such walks on three maps it took a fifth of the time, and all 160 walks
planned came out the same. A walk that is short enough costs what it did, up to 8 ms if it leads
round placed structures.

Fifteen headless Interdiction matches of 900 s, five on each of three maps, with `turrets,apcs` and
bots only. A ride counts as good if the APC arrived or ended face to face with an enemy vehicle. The
time to the first post is the median over the bots, then over the matches; with `turrets` alone it is
from an earlier series of three matches per map:

| Map | Good rides | Their own side had won the post | Blocked otherwise | Time to the first post, with `turrets` |
|---|---|---|---|---|
| Raven | 61 of 79 | 9 | 9 | 173 s, 161 s |
| SVER | 79 of 102 | 2 | 21 | 65 s, 135 s |
| Valor | 63 of 86 | 5 | 18 | 332 s, 419 s |

In the first two minutes 12 of 16 APCs drove off on Raven, where the other four have no road to the
first post of their squad, and 14 to 16 on the other two maps. When bots came only from within 60 m
it was 2, 14 and 8. **More APCs on the way also block each other more.** Those of the two sides meet
on the same roads, neither can pass, and the ones behind them are given up as well. On Raven bots
come to their first post about 12 s later than on foot. No APC with a crew stood for more than 40 s.
Nobody was run over by their own side.

Twelve headless Domination matches of 900 s, four on each of three maps, with `turrets,apcs`, against
three with `turrets` on each:

| Map | Rides | Arrived | First capture, with `turrets` |
|---|---|---|---|
| Baku | 12 | 12 | 26 s, 25 s |
| Canal | 23 | 22 | 46 s, 45 s |
| Unalaska | 18 | 15 | 44 s, 45 s |

**The APCs do not make the attack faster**, nor slower. Most squads there start farther from their
APC than from their objective, so for them it isn't worth the walk, and many rides are to the bunker
line later on. Six times an APC went back from the end of such a road for another one.
Nobody was run over by their own side, and no APC with a crew stood for more than 22 s.

**With the squads starting at their APCs.** Headless matches of 900 s with `turrets,apcs` and
one idle client, on newly prepared roads, each with `MAG_GAMEPLAY_V212_BOT_APC_STARTS` on and off. In
Domination the client was a defender, so that all eight squads of attackers were bots. In Interdiction
one squad of 16 had it and started as ever. A point taken in Domination is secured 20 s later.

| Map | Matches each | APCs with starters | Rides begun in the first minute, on and off | First three points taken, on | Off |
|---|---|---|---|---|---|
| Canal | 3 | 8 of 8 | 8, 4 | 24, 28, 32 s | 42 to 47, 47 to 50, 50 to 52 s |
| Baku | 1 | 8 of 8 | 8, 1 | 27, 30, 33 s | 24, 45, 58 s |
| Unalaska | 1 | 8 of 8 | 8, 0 | 34, 48, 52 s | 40, 44, 45 s |

| Map | Matches each | APCs with starters | Rides begun in the first minute, on and off | First capture begun, on | Off |
|---|---|---|---|---|---|
| Raven, Interdiction | 3 | 15 of 16 | 15, 10 to 12 | 59 s (71 s since, see below) | 71 to 106 s |
| SVER, Interdiction | 3 | 15 of 16 | 15, 15 | 48 s | 55 to 58 s |

All who started beside an APC were aboard one tick later, and most APCs set off within 2 s, the last after
13 s. Nobody was run over by their own side. On SVER as many APCs as before blocked each other on the way.

Since then the places keep clear of every road another APC may leave by, not only of its main one. Every
squad of bots still starts at its APC on all five maps, with eight bots each but for one on Raven, which
has five. There the first capture now begins after 71 s, and those of the other two posts 13 to 45 s
earlier than before. Why the first is 12 s later is not known. On Canal the first three points are taken
at the same seconds. Baku, Unalaska and SVER have not been run for longer than 5 s since, so their rows
above are from before.

Moving the bots takes 8 to 10 ms once in a Domination match on Canal, in the tick that places all 255 bots
anyway: 61 to 64 ms instead of 53, and the longest of the first 30 s with and without it. It is 69 ms on
Baku and 67 on Unalaska. In Interdiction on Raven that tick takes 12 to 13 ms. In the first 32 s, the
busiest, `bots.vehicles` took 0.25 ms on average and 0.89 in the 99th percentile on Canal at most, and over
900 s 0.07 and 0.52 on the five maps at most.

**What it costs.** Domination with 224 bots and 32 clients, 300 s, three pairs of runs on each of
Baku, Canal and Unalaska, `turrets` against `turrets,apcs`, one run at a time on a Mac. The first 20 s
are left out. Milliseconds per tick:

| | Mean | p50 | p99 | Highest |
|---|---|---|---|---|
| `bots.vehicles`, with APCs | 0.038 | 0.008 | 0.200 | 3.31 |
| `bots.crews`, without and with | 0.023, 0.023 | 0.022, 0.023 | 0.030, 0.031 | 1.93, 3.97 |
| `bots.gunners`, without and with | 0.202, 0.201 | 0.201, 0.201 | 0.326, 0.327 | 0.49, 4.34 |
| The three together | 0.225, 0.262 | 0.224, 0.257 | 0.350, 0.452 | 2.05, 4.37 |
| All work in a tick | 6.60, 6.82 | 5.00, 5.09 | 24.4, 27.9 | 42.9, 48.5 |

The limit was 0.5 ms on average and 1 ms in the 99th percentile. The costliest run had 0.068 and
0.243 ms in `bots.vehicles`. The difference in the last row proves nothing: from pair to pair it
was between -0.08 and +1.01 ms on average, and the largest came from ordinary route planning. The
APCs were on the road for only a part of the 300 s, with one to six rides in each run.

**Single long ticks.** In 27 matches of 900 s, three on each of nine maps, `bots.vehicles` took more
than 5 ms in 5 of about 486,000 ticks, 16.6 ms at most. Four of the five were one walk to an Escort,
planned in one piece. Nearly all of its time goes into leading it round placed structures: 16.3 of
16.5 ms for a walk of 54 m. The fifth, 5.2 ms, was several looks at the way back to a road and the
calling of crews in one tick. The ordinary route planning of bots has far longer single searches, with
and without vehicles, up to 50 ms. The 99th percentile of `bots.vehicles` was at most 0.63 ms, on an
Interdiction map.
