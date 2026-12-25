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
fire yet. Synthetic tests cover the behaviour below on the server. Points marked
**(not confirmed)** depend on what the game shows, and no real client has
confirmed them yet.

## Behaviour

### What a player sees

- A bot at the gun sits in it like a player would, and leaves it like one
  **(not confirmed)**.
- **You come near on foot.** If you could be given the gun and come within
  **5 m** of a place to board the bunker, the bot leaves the gun. It moves to a
  passenger seat, or gets out when none is free. The gun then stays free for
  **10 seconds**.
- **You board the bunker**, or begin your life in it, or change seat inside it:
  the same happens.
- **You do nothing.** After the 10 seconds the bot goes back to the gun. It does
  not give way to you again while you stay where you are. It does once you board,
  change seat, start another life, or go farther than **8 m** away on foot and
  come back. Each player is treated separately, so your teammate still gets the
  gun by walking up.
- **You ask for the gun while the bot has it**, for example by changing seat:
  you get it at once **(not confirmed)**. The bot's leaving always reaches your
  game before your own seat does.
- **You have the gun.** The bot gets out of the bunker and goes back to its
  normal work. No bot takes the gun while you have it, or in the 10 seconds after
  you leave it, unless you go more than 8 m away on foot sooner.
- **The bunker is full.** If a bot has a place in it, you get that place, also
  when you begin a life there. A passenger bot goes before the gunner.
- **You can always get out**, whatever the bot is doing.

You could be given the gun if you are alive, not downed, on the bunker's side
and in the game, and the bunker stands with a working gun. Enemies, people in
other vehicles and people in other bunkers do not make the bot move.

A bot leaves only to a place where it can stand. If there is none around the
bunker, it is taken out of the match and comes back with its side's next wave;
nobody gets a kill for it.

While it is seated, a bot does no other work, cannot be shot, and cannot leave
the map. It dies with the turret, or with the bunker, like a player in that seat.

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
  | `gun_not_taken` | goes back to the gun after the 10 seconds |
  | `gun_unavailable` | gets out because it cannot have the gun again |
  | `dev_placement` | was sent to the gun, or out, by the test-only placement file |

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
