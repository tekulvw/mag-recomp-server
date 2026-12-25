# Taking a dead enemy's weapon: short design

Approved by the user on 2026-12-25. 2.12 first; v1.0 follows as its own change on the `v1` branch.

## What the player gets
At the body of an enemy who is finally dead, the client shows its own on-screen prompt to take the weapon with the action button. Pressing it swaps primaries: the player gets the dead enemy's primary with its attachments and full ammunition, the body gets the player's. The player keeps it until they die; the next life starts with the chosen loadout. Somebody else can take the weapon from the body, and the same player can swap back. There is no limit by faction, class or level. Bots don't take weapons; their bodies can be used.

## Behaviour
1. **Prompt.** Other clients learn that a character is finally dead (death stage 3). The player's own client is told nothing new. Built already.
2. **Request.** One 16-bit character index. Checked in this order: the body exists as a character; it's finally dead, not just downed; it's of another team; its current inventory has a primary.
3. **Our own checks** (the original has none of them): the player is alive, not downed, on foot; the body is within 5 m horizontally and 3 m vertically, because the client measures to the falling body and not to the reported position; at least 2.5 s have passed since this player's last swap (the client waits 3 s).
4. A refused request changes nothing and sends nothing. It's recorded with its reason, within the existing limit.
5. **Swap.** Both current inventories are copied whole, and five slots are exchanged: the primary (0) and its attachments (14 to 17). Each copy becomes that character's single inventory, and its inventory handle selects it: index 5, update id plus one, skipping 0. The handle can already be at 5.
6. **What is sent.** For both characters, to every client including the player: the single inventory and the handle in the same update. The held weapon is NOT sent to the player, because that would empty their reserve ammunition. There's no other answer.
7. **Ammunition.** The server's own count for the new weapon starts full: one magazine loaded and the weapon's normal reserve. This is so on every swap.
8. **Afterwards.** The player's client plays a short pickup state (0x21), then reports its weapon with the new update id. Both are accepted and passed on as usual. Reports that still carry the old update id are ignored without a correction. Shots, reloads, damage, kill notices and resupply use the new weapon.
9. **End.** Respawning selects the chosen loadout with a new update id. A swap is never written to the character's saved loadout, and it doesn't survive a match change.
10. **Late joiners** get the single inventory of everyone whose handle is at 5.

## Setting
`MAG_GAMEPLAY_V212_WEAPON_SCAVENGE`: unset or `0` off, `prompt` for the prompt and records only, `swap` for everything. Off until the lab test has passed.

## Approaches
- **The original's single inventory with index 5 (chosen).** The clients have it built in and set up ammunition, model and animation by themselves.
- Overwriting one of the five loadout inventories: the clients would show it, but the chosen loadout would be lost for the next life. Rejected.
- Sending the held weapon as well: empties the reserve. Rejected.

## Not included
v1.0 (message 0x021E, a 1 s wait, field numbers one lower; needs its own check), bots taking weapons, any limit on swapping again and again for ammunition (the original has none).

## Proof
Synthetic tests for every point above, then a match with a real 2.12 client on a test server: swap, shoot, reload, swap back after 3 s, die and respawn, and a second client's view.
