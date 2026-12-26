# Bot crews

In 2.12 Domination and Acquisition, a bot of the bunker's own side walks to the
gun on top of each bunker and mans it. Players always come first: a bot gives its
seat up to any player who could have it.

Off by default. Turn it on with `MAG_GAMEPLAY_V212_BOT_CREWS=turrets` (see the
settings table in [retail-v212-integration.md](retail-v212-integration.md)).
Unset, bots never sit down, and packets, records and bot decisions are as
before.

**State of this feature:** bots choose guns and walk to them by themselves. A bot
at a gun does not aim or fire yet. Synthetic tests cover the behaviour below on the
server. Bots have not walked to a gun in a real game or on a real map yet.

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
  compared. That firing gives the bot away is **(not confirmed)**: bots do not
  fire yet. The prompt to board is the normal one **(seen)**.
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

## Bots in vehicles

Bots get into the Escorts their side has captured
([Bots crew the Escorts they capture](#bots-crew-the-escorts-they-capture)), and into an APC
only to clear it off an Escort's road. The test-only placement file can put them in either.
This is what the server does with a bot in a vehicle. It has synthetic tests and headless
runs on real maps **(not confirmed)** in a real game.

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
because bots do not stop for enemies. **(not confirmed)** in a real game: it has synthetic
tests and headless runs on real maps.

- **When the capture is complete**, up to four bots of the attackers walk to the Escort: one
  drives, one takes the gun, two ride along. They are the nearest free ones within 150 m, those
  of squads whose player has given an order last. The last bot of a squad at its objective stays
  there, and so does a bot that arms, defuses, repairs or heals.
- **Players come first.** If someone who may drive it is within 30 m or aboard, the bots wait
  20 seconds before they get in or set off, once each time players have left it to them. Whoever
  drives keeps it, with the bots as passengers. When they leave it, the 20 seconds count again,
  and bots drive on from there.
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
  players near it, not in its first minute if a living player's squad can spawn at it, and not if
  something stands where it would go. If it stays, the Escort sets off after 30 seconds all the
  same and waits in front of it.
- **It loses its driver.** It brakes to a stop, and a second later one of the passengers drives on.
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
- Of two that face each other, the one with the higher `vehicle_index` backs up at once, then
  stands for 3 seconds.
- A vehicle that leans more than 45 degrees, or has no ground under it, is left at once.
- One a player left beside its road is driven on if it is within 12 m of it and the way back is
  clear. A shut gate of that road does not count: the crew waits there until it is broken.
  Otherwise bots leave it alone. If a player has the wheel of a vehicle that was left, bots
  take it again afterwards.

In the records, `bot_vehicle_crew` has an `event`:

| `event` | |
|---|---|
| `called` | the vehicle has a crew from now on; `for` is `delivery`, or `aside` for an APC |
| `assigned` | a bot walks to it, with `route_m` |
| `boarded`, `complete` | a bot got in; all places are filled, `after_ms` it was called |
| `released` | a bot goes back to its work; `reason` is `died`, `other_work`, `no_progress`, `squad_order`, `player_drives`, `place_taken`, `set_off`, `vehicle_gone`, `delivered`, `not_needed`, `match_ended`, a reason of `gives_up` and others |
| `road` | `closed_by` is what closes its main road, or `null` |
| `refused` | a bot could not change its seat; `code` says why |
| `steps_aside` | a bot on foot is sent out of the vehicle's way |
| `gives_up` | bots leave the vehicle for at least `for_ms`; `reason` is `blocked`, `off_the_road`, `on_its_side`, `no_ground`, `cannot_start` or `gives_turn` |
| `over` | there is no crew any more; `reason` is `delivered`, `vehicle_gone`, `not_needed` or that of `gives_up` |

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
- **You walk up to it.** If you may have the wheel, it slows to walking pace while you walk
  towards it or stand within 2 m of it, for at most 10 seconds each time. If you only stand
  near the road, it does not. While you are within 10 m, and for 3 seconds after, the driver is
  shown in the back, so that your game offers you the wheel. When you get in, it waits 2
  seconds, also if it was only about to set off. An enemy or a player of another squad's APC
  does not slow it.
- **The trip ends** when a player has the wheel, the vehicle is destroyed or delivered, or the
  match has a result. The vehicle then stays where it is. Without its driver it brakes first.

In the records, `bot_drive` has a `state`:

| `state` | |
|---|---|
| `started` | with `length_m`, `closed_by` (the first objective on the road whose gate or bridge is not as it must be, or `null`) and `off_the_line_deg`, how far the vehicle is turned from the road |
| `waiting` | `waits.for` is `road` (`waits.index` is the objective, `null` for a structure without one), `vehicle`, `teammate`, `player` (slowing for one), `boarding`, or `delivery` (at the end of its road and not delivered yet) |
| `moving` | nothing holds it any more |
| `backs_up` | it goes back `metres`, because of what `waits` names |
| `other_road` | it goes on along `next_route` |
| `ended` | `reason` is `delivered`, `arrived` (a road that leads elsewhere), `player_took_wheel`, `driver_gone`, `driver_called`, `vehicle_gone`, `blocked`, `no_ground`, `stopped` or `match_ended` |
| `refused` | it could not start; `reason` says why |

All have `vehicle_index`, `generation`, `driver`, `driver_generation`, `route`, `why`
(`crew` or `requested`), `along_m` and `speed_mps`. `waiting` and `moving` are recorded at most once a
second.

## Measurements

Four Escorts driving at once cost 0.09 ms of a world tick on average and 0.12 ms in the
99th percentile (`bots.vehicles`; three headless runs of 300 s on one map, on a Mac).

Nine headless Acquisition matches on three maps with `turrets,escorts`, bots only: 21 Escorts
captured, 20 set off, 18 delivered, and two under way when the match ended. Trips waited 0 to
70 s for teammates. The attackers won all nine; with `turrets` alone the defenders had won three
of three. Bots broke an obstacle in 0.4 to 3.3 minutes. No vehicle with a driver stood for more
than 30 s for anything but an obstacle being broken, and none had to be given up. From the first
call of a crew to the last trip, `bots.vehicles` cost 0.04 ms on average, 0.09 ms in the 99th
percentile and 3 ms at most.

Vehicles were given up only in runs on the same maps in which bots were kept from breaking
obstacles or from moving parked APCs. There each stood for 30 s, and its bots came back about
every two to four minutes. With all Escorts captured in the first seconds, single ticks cost up
to 20 ms while crews were being called (22 to 76 ticks over 1 ms in each run). That was the
planning of walks to a vehicle, mostly of ones refused for being longer than 150 m. Planning now
ends as soon as a walk is sure to be too long: over 66 such walks on three maps it took a fifth
of the time, and all 160 walks planned came out the same. A walk that is short enough costs what
it did, up to 8 ms if it leads round placed structures.

How many guns bots reach on the real maps, and how long they take: not measured
yet.
