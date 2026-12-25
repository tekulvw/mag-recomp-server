# Bot crews

Bots of the defending side can man the gun on top of a bunker in 2.12
Domination and Acquisition. Players always come first: a bot gives its seat up
to any player who could have it.

Off by default. Turn it on with `MAG_GAMEPLAY_V212_BOT_CREWS=turrets` (see the
settings table in [retail-v212-integration.md](retail-v212-integration.md)).
Unset, bots never sit down, and packets, records and bot decisions are as
before.

**State of this feature:** so far a bot takes a gun only when the test-only
placement file asks for it
([Putting a bot at a bunker gun](retail-v212-integration.md#putting-a-bot-at-a-bunker-gun)).
Bots do not walk to guns by themselves yet, and a bot at a gun does not aim or
fire yet. Synthetic tests cover the behaviour below on the server.

**What a real game has shown:** one 2.12 client on one map, a defender in
Acquisition, tried it on 2026-12-25. Points marked **(seen)** worked there. That
build still sent the bot back to the gun after 10 seconds with a player aboard;
the rule below replaced that and has not been tried in the game.
Points marked **(not confirmed)** have only synthetic tests. How a second client
sees any of this, and Domination, have not been tried.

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
  what is left of them **(not confirmed)**.
- **You do nothing outside.** After the 10 seconds the bot goes back to the gun,
  and does not give way to you again while you stay there **(seen)**. It does once
  you go farther than **8 m** away on foot and come back, or board **(seen)**, or
  start another life **(not confirmed)**. Each player is treated separately, so
  your teammate still gets the gun by walking up **(not confirmed)**.
- **You board the bunker**, or begin your life in it: you are in a passenger seat
  at once, and the bot leaves the gun within the same second **(seen)**. It stays
  off the gun for as long as you are aboard, whichever passenger seat you are in
  **(not confirmed)**. You take the gun with the change-seat key: within the first
  10 seconds **(seen)**, and at any later time **(not confirmed)**. This matters
  because the client greys out CHANGE SEATS and sends no request while a bot is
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
  foot sooner **(not confirmed)**.
- **The bunker is full.** If a bot has a place in it, you get that place, also
  when you begin a life there. A passenger bot goes before the gunner. A gunner
  that had to get out this way does not come back by itself. **(Not confirmed.)**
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

### What a server operator sees

- `match_configured` has `v212_bot_crews`: `["turrets"]`, or `[]` when off.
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
  | `gun_unavailable` | gets out because it cannot have the gun again |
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
  `bot_seat` row. Its death or removal record is the end of it.
- Once the match has a result, bots stay in the seats they have. A player who
  asks for a bot's seat before the match closes still gets it.
