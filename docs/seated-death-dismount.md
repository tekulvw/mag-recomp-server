# Seated death leaves the seat

A character that dies or goes down while it occupies a seat leaves the seat
in the update that publishes the death. This holds for every seat family the
server runs (indexed Hospital and legacy Alpha bunkers, Ground vehicles in any
seat, and Helo passengers) and for every cause of death (KillSelf, firearm
hits, grenade and other pending damage, blast, burning, volume and vehicle or
structure destruction effects).

## Behaviour

The original server treats a death in a seat as a seat exit. When a mounted
character's state changes away from the mounted state, the vehicle releases
that occupant. The occupant is then given the downed state (7) when it is not
alive, or the on-foot state (1) otherwise, together with a server-chosen exit
position and facing. Ownership of the vehicle changes in the same frame.

A client that is still seated does not act on a downed state alone. In a lab
run of the replacement server, a seated KillSelf that published only the
downed state and terminal health left the client seated. It then asked to
dismount once a second, and each request was refused because the seat had
already been released. The death showed later, when the player next left the
seat. Both sides kept the wrong state for the rest of the session: deaths were
counted that the client never showed, and a later seated spawn put the player
on foot with no reserve ammunition.

## Replacement rule

1. One resolver, `Engine::seated_death_exit`, maps an occupant's current seat
   to an exit:
   - Hospital: the current clear authored exit, or else the bunker's authored
     preferred exit with no camera preference.
   - Legacy Alpha bunker: the configured exit with no camera preference.
   - Ground: the current qualified vehicle exit, or else the vehicle's authored
     preferred exit.
   - Helo: the carrier's current body position and heading.
   - When none of these resolves, the occupant's last tracked position and
     facing.
2. Every lethal or downing Character damage update for a human goes through
   `Engine::character_damage_update`. If the target is seated, the update's
   Character record carries state 7, the exit position (field 5), the exit
   facing (field 7) and the damage (field 8). A bunker exit also carries the
   bunker's post-release ownership in the same packet. A Ground driver's exit
   also returns driving authority to the server in the same packet.
3. Releasing a seat on death always goes through `Active::release_seat_on_death`.
   It clears every seat mirror and remembers which seat was left. A dead
   character asking to dismount from that vehicle gets a freshly sequenced copy of
   the terminal exit instead of a refusal. The record is cleared by the next
   life.
4. A client on its deploy screen is told as well. The next occupant's change
   into the seat waits in its queue, and without the death before it the client
   would come back to two people in one seat. A death from the player's own
   request is queued for it like any other. So is one that the world deals in a
   seat: volume, blast and destruction of the vehicle or bunker
   (`Engine::broadcast_character_packets`). Bot fire passes over seated
   players. A death that the world or a bot deals on foot is not queued.
5. A seat grant normally goes straight back to the player who asked. If other
   players' updates still wait in that player's queue (such as the death or the
   exit that freed the seat), the grant waits behind them and is recorded as
   `ordered_seat`. An exit waits in the same way behind the player's own queued
   grant or seated respawn, and so do its later health and life updates; none
   of these can disconnect a player whose queue is full of ordinary updates
   (rule 7). While a seat change waits, an exit that names the seat the client
   still shows is refused
   ([seat-exits.md](seat-exits.md#which-seat-an-exit-leaves)).
6. Other effects keep their existing paths: turret-grant revocation, the
   Hospital and Ground ownership corrections already sent to every recipient,
   and Helo fleet release on KillSelf. These follow the terminal update in the
   same event.
7. A respawn into a vehicle or hospital seat waits as in rule 5 when anything is
   queued for the player, and is recorded as `ordered_health`. A respawn on foot
   waits only behind one of the player's own queued health, life or seat updates
   or a queued [weapon exchange](incapacitation.md#taking-a-dead-characters-weapon),
   and a seated one doesn't wait when nothing is queued. The server counts the
   player as alive and seated at once, so the deploy screen's repeated requests
   start no second life while the update waits, and the orders for the new life
   follow it. A player's own queued seat, respawn, health and death
   updates don't count toward the ordinary queue bound, so a queue full of
   ordinary updates doesn't disconnect it for them. They do count toward the
   separate, equally large bound for state that is never sent again.

Bots are not seated in this server and keep their existing death updates.

## Checks

Synthetic native-event tests cover a seated death for each family and cause
that can reach a seated human here. Each death publishes one update with
state 7, the exit position and facing, and the damage. A dead occupant's
repeated dismount gets the terminal exit instead of `bunker_seat_not_owned`.
A Hospital death followed by the next wave seats the new life with its full
loadout. Live controls, camera behaviour and presentation still need a human
lab review.
