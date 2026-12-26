# Bots drive vehicles and man turrets, and players can take over

Status: approved 2026-12-24. Retail 2.12 only (`codex/retail-v2.12`).

## Why

- Bots never use bunker turrets.
- Bots cannot complete an Acquisition match, because nobody drives the Escorts.
- Bots do not use vehicles in Domination or Interdiction.

When bots do take a wheel or a gun, a player on their team must be able to take it from them, with the bot changing places.

## What the lab showed (2026-12-24, retail 2.12 client, VOZ)

| Question | Result |
|---|---|
| Boarding an APC with a bot aboard | Works; the prompt is normal |
| Bot shown at the wheel | The client never offers that seat |
| Bot shown in a rear seat, server drives | The player gets the wheel at once, parked or moving at 1 m/s |
| Bot shown at the wheel, then moved to the rear while a player is aboard | The next seat changes reach the wheel; the display updates cleanly |
| Who is offered an APC's wheel | Only its owning squad; an Escort has no owner, so any teammate |
| Server moving an APC along a prepared path (1-2 m/s, 20 updates a second) | Follows bends, stays on the ground, no visible jumps |
| Bot gun fire, APC | Visible only while the bot is shown in the gun seat; the turret kit link does not matter |
| Bot gun fire, bunker | The same: it fires on screen only while the bot is shown in the gun seat, and only turns when the seat is empty |
| Server grants a seat the client shows as taken | The player is stuck until that seat frees |

Two Acquisition matches ran to the end; both were defender wins. In the one with a full log, bots captured both first-stage objectives with 619 and 504 seconds left, and no Escort moved. They gave up on the barricades on the Escort roads (see "Breaching for Escorts"). At least six of eight bunkers fall within about six minutes.

Not tested: driving above 2 m/s, slopes, wheels and engine sound, taking a gun from a bot, and boarding a bunker whose gun a bot holds.

## Goals

1. Defending bots man bunker turrets in Domination and Acquisition.
2. Attacking bots deliver Escorts, so a match without players can be won by either side.
3. Bots drive APCs in Domination and Interdiction, and man their guns.
4. A teammate can take the wheel or the gun from a bot, and the bot changes seat.
5. Bots that carry a rocket launcher use it against enemy vehicles.

## Not in this work

Helicopters, defender trucks, APC gun ports, v1.0, and full vehicle physics.

**It has failed if** a player is ever trapped, a bot refuses to give up a seat, players are run over by their own team's bots, or the 256-character Domination server gets noticeably slower.

## Approaches

**Taking over from a bot.** (A) Show the bot driver in a rear seat, so the wheel always looks free. (B) Show it where it really sits and have it move when a teammate wants the seat. The user picked A with B as the fallback. The lab proved both for the wheel, and proved that A cannot work for a gun. **Design: both, by situation** (see "Giving up a seat").

**Driving.** (1) The server moves vehicles along routes prepared from the 2.12 maps. (2) Full vehicle physics on the server. (3) Free path-finding at run time. The user picked 1. Option 2 is far more work, and option 3 costs time the 256-character server does not have.

## Design

### Seats

A bot can hold a real seat: driver, gunner or passenger, in a vehicle or bunker. One seat record covers players and bots, and every check that asks "is this seat taken?" sees both. This includes capacity, turret ownership, exits, death, respawn, vehicle destruction and a bot being replaced by a joining player.

The seat **shown** to clients can differ from the bot's **role**, but only for a driver. Both count as taken when the server hands out passenger seats, which prevents the trap found in the lab. The driver's and gunner's roles never block an entitled player.

### Giving up a seat

"Entitled" means a living teammate who would really get that seat: the client offers it **and** the server grants it. For a squad's APC, only the owning squad is offered the wheel, and the server keeps eight of its eleven places for that squad (`ground_seats.rs:262-298`), so other squads can take the gun only while an open place is left. Escorts and bunkers are open to the whole team. The bot asks the same check the server uses for the grant, so it never gives up a seat the player is then refused.

**Driver**
- Normally shown at the wheel, so players can see who is driving.
- When an entitled player is aboard, or on foot within 10 m, it is shown in a rear seat and keeps driving. The player's first press then gives them the wheel.
- For a player on foot who is heading for the vehicle, it also slows to walking pace.
- When the player takes the wheel, server driving stops in the same update and the bot becomes a passenger.

**Gunner**
- Always shown at the gun, because its fire is invisible otherwise.
- When an entitled player boards, comes within 5 m on foot, or changes seat inside, it stops firing and moves to a free passenger seat for 10 seconds. If nobody takes the gun, it returns, but in a bunker never while an entitled player is aboard: in the lab on 2026-12-25 the client greyed out the seat change and sent no request while the bot had the gun.
- The change-seat key is a usable signal: with the gun taken, a client in an APC asks for a gun port instead.
- The same bot does not give up the gun again for a player who stayed nearby without taking it, until that player moves away or changes seat. In a bunker this holds only for a player on foot, until they move away or board; for one aboard, the bot stays off the gun.

**No free seat:** the bot gets out on foot. If there is no clear place to stand, it is removed and respawns normally. A player always wins over a bot when a vehicle is full.

### Driving

- Routes are lists of points about 3 m apart, prepared offline and kept in the private map data. Each names its vehicle type, start, goal, and the gates, barricades and bridges that must be open.
- Target speed is 8-10 m/s, less on bends and slopes. The body follows the ground.
- **Enemies on foot:** it does not slow down. Run-over kills are new server work: today the driver's own client reports each contact (`events/vehicle_collision.rs:65`). For a bot driver the server finds the contact from the vehicle's body and path, then uses the existing damage rules, and credits the bot.
- **Teammates on foot:** it slows and stops short of them, waits, and after 5 seconds steers round them or creeps forward. It never damages them.
- **Other vehicles, closed gates and solid objects:** it stops. After 10 seconds it tries another route, then backs up, then the crew gets out and carries on on foot.
- Parked vehicles leave in order, front first.

### Gunners

- A gunner looks for enemies in its arc and range a few times a second, needs a clear line of sight, and fires in bursts with aim error.
- Damage uses the turret's own 2.12 weapon data. Hits on people on foot extend the server's bot-rifle checks, which today cover only people on foot (`bot_firearms.rs:614-680`). Kills are credited to the bot.
- **Decided by the user:** gunners fire only at people. Against vehicles, bots use rockets only (see below). The 2.12 data supports this: armour takes a fixed amount off every hit and then most of the rest, so pistols, SMGs and assault rifles do nothing to an APC, and an APC's own main gun takes only a few of its 200 health per hit.
- Seated people still cannot be shot, players or bots, as today. Attackers remove a manned bunker by destroying it.
- One gunner per turret, sent at match start, because bunkers fall early.
- **Starts at the gun. Decided by the user on 2026-12-25**, for Acquisition and Domination: one defending bot per bunker gun starts the match on foot at its bunker and boards by the normal rules. On foot most guns would stay empty for the first minute, and the first Acquisition bunker falls before anybody can walk there. Only the first lives of a match start there. A player always comes first, and attackers get a harder start.
- A bot leaves a turret that is about to be destroyed only if it is ordered away; otherwise it dies with it, as a player would.

### Rockets against vehicles

- A bot whose kit has a rocket launcher fires it at enemy ground vehicles. Kits can already carry one, but no bot fires it today (`docs/bot-kits.md`).
- It fires only with a clear line of sight, inside the rocket's real range, with no teammate in the way or in the blast. It leads a moving target with some aim error, then reloads at the weapon's real speed and carries no more rockets than a player with that kit.
- The rocket is the same one a player fires: the server's existing flight, blast and vehicle damage. A healthy APC takes about four hits.
- At most two bots of a team aim at the same vehicle at once, so a player's vehicle is not destroyed the moment it is seen.
- How many bots carry a launcher follows the 2.12 kits. If too few do, that is raised with the user, not changed quietly.

### By mode

| Mode | What bots do |
|---|---|
| Domination, defenders | Man bunker turrets |
| Domination, attackers | A squad's bots board its APC, drive to the bunker line or an open objective, get out and fight; the gunner stays while the APC is useful |
| Acquisition, defenders | Man bunker turrets |
| Acquisition, attackers | After a capture, two to four bots crew that Escort: driver, gunner, passengers. They drive to the delivery point and send the delivery themselves |
| Interdiction, both sides | Drive APCs from the start area to a contested post, stopping outside its walls, then walk in |

**Players first.** Bots leave a vehicle alone for 20 seconds if an entitled player is within 30 m of it, and never drive off while a player is boarding. If a player is aboard as a passenger or gunner, the bot keeps to its route. A bot gives up its place to a player who spawns into a full vehicle.

**Orders.** A player squad leader's order outranks crew duty, except that Escort crews are drawn from the other squads first, so an order rarely leaves an Escort without a crew.

**A squad's APC is also its spawn point.** Driving it moves where that squad's players appear. **Decided by the user:** in a squad with players, those players get a 60-second head start. It starts when the squad's first player spawns with the APC in place, and again whenever the squad gets a new APC. After that bots may drive it, still following "Players first" above.

### Breaching for Escorts

Escort roads on VOZ need the gate and a barricade open. In the logged match bots destroyed both gates and then gave up on all seven barricades. Today's code gives up on a defence after a fixed five minutes and never retries it (`bot_breach.rs:67`, `635-678`).

New behaviour: a capture starts a breach job for whatever still stands on that Escort's road, including anything repaired since. It has no give-up time while the Escort is undelivered. If it is not open after 90 seconds, a second squad joins, and the Escort takes another prepared road if one is open. The Escort waits near its start, not at the obstacle.

### Switches and rollout

`MAG_GAMEPLAY_V212_BOT_CREWS`, unset by default, takes any of `turrets`, `escorts`, `apcs` and `rockets`. Each step goes on the lab server first, then on play212 once the lab has passed it and the world is empty. Clearing the setting restores today's behaviour.

## Constraints

- Every route, vehicle size, weapon value and turret position comes from 2.12 files, stays private, and is rebuilt by script.
- On the 256-character Domination server, the added cost must be at most 0.5 ms a tick on average and 1 ms at the 99th percentile. The last recorded figures were already over the 50 ms budget at that percentile (`docs/bot-assault.md:153`), so step 1 starts by recording a baseline with the 2.12 setup, then compares repeated runs of the same match with the setting on and off.
- The exit fix (PR 692) is merged; this work builds on it.

## Order of work

Each step is useful by itself and is approved for play212 separately.

1. Bot seats and bunker turrets.
2. Escort deliveries, with barricade breaching.
3. APCs in Interdiction, where the routes are most complete, then Domination.
4. Bots with rocket launchers against vehicles.

Prepared routes already exist for all nine maps from an offline study of the 2.12 collision data, kept in the private workspace with the scripts that made them. They have clearance, slope and required-breach details, but none has been driven in the game. Every route a mode uses is driven once on the server in a bot-only run, and one per map with a real client watching, before it ships.

Route gaps to settle on the way: Panama's delivery direction, two of Canal's eight APC starts, and one team's first post on Interdiction Raven.

## How we will know it works

- Synthetic tests for every seat change, hand-over, death, removal and full vehicle, and for each driving stop rule.
- Bot-only runs of 20 matches per Acquisition map: attackers deliver at least once in most of them, and both sides win some.
- Bots with rockets: hits, misses, a teammate in the way, a vehicle behind cover, and running out of rockets.
- Speed measured before and after on the 256-character run.
- Lab, real client: taking a gun from a bot in an APC and in a bunker, taking the wheel at 8-10 m/s, being run over, a teammate standing in the road, wheels and sound.

## Left to the builder

File layout, exact burst and aim values, how bots are picked for a crew, route file format, and timing constants within the ranges above.
