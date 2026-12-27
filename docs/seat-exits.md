# Leaving a bunker or vehicle

How the server chooses where a player stands after asking to leave a seat.
A death in a seat is described in [seated-death-dismount.md](seated-death-dismount.md).

## Bunkers (hospitals)

A bunker's authored exit points say only roughly where an occupant stands after
leaving. Many sit a few centimetres inside the bunker's own floor or apron, so a
body placed exactly there overlaps solid geometry. In the v1.0 data every point
is like that at 13 of the 16 bunkers of the Unalaska Domination map and at 6 of
the 8 bunkers of the Alaska Acquisition map, and nobody could walk out of those.
For each point the server therefore:

1. looks down from 1 m above to 2 m below the point, under the centre, corners
   and edge midpoints of a 0.7 m square footprint, against the collision world
   and the placed Domination or Acquisition structures, and puts the feet 0.05 m
   above the highest surface found;
2. requires the standing body (0.7 m wide, 1.8 m tall, from 0.05 m above the
   feet) to meet no surface, and room for it 0.75 m away, up at most a 0.35 m
   step, in at least one of eight directions.

The player leaves on the side the camera looks to. The points are tried in the
order of the angle between the camera's direction and the direction from the
bunker to the point, smallest first; of two equal angles the earlier authored
point comes first. When the best point is blocked, the next nearest by angle
follows, not the next authored one. The camera's angle counts 0 degrees along +z
and 90 along +x, so a larger angle is further to the player's left. With an
angle above 360 degrees (no view, as for a death in the seat) the authored order
stays. The player goes on looking where the camera looked, also when another
point had to be used.

The player leaves at the first of these that exists:

1. a point that passes and has no character or vehicle body on it; points that
   need at most a 0.3 m step come first in that order, then higher landings
   (`fallback` is `null`);
2. the nearest free place that passes the same test 0.75 m to 3 m from a point,
   with nothing solid between it and a point that passes (`nearby_search`).
   Without that line it could be inside the bunker, which is hollow, or behind a
   wall;
3. the best point that passes, even with another character on it, but not with a
   vehicle on it (`occupied_point`);
4. the squad's on-foot insertion, see below (`alternate_insertion`).

When no point passes, nothing shows which places nearby are outside, and the
player goes straight to the insertion. No bunker in the v1.0 data is like that.

The `dismount_seat` record carries `exit`: `candidate_index`, `position`,
`lift_m` (feet above the authored point), `fallback`, `map` and `bunker_index`.

## APCs and Escorts

The camera does not choose the place here: an occupant leaves at the vehicle's
first authored exit point that is clear where the vehicle now stands. With none
clear:

1. the server searches at those points and 0.75 m to 3 m around them for a place
   that passes the bunker standing test above, has no body on it, is no nearer
   to the vehicle than its closest exit point, and has nothing solid between it
   and the vehicle's origin or 1 m above that (`nearby_search`);
2. otherwise the occupant goes to the squad's insertion, see below
   (`alternate_insertion`).

The `dismount_seat` record carries `exit`: `candidate_index` (`null` at the
insertion), `position`, `fallback` and `map`.

## Which seat an exit leaves

A client can show a player in another seat than the server has them in. An exit
from a bunker, ground vehicle or helicopter therefore needs only the right
character and the right vehicle. The seat number in the request is ignored: the
driver, gunner, turret and passenger clean-up follow the seat the server holds.
When the two differ, the `dismount_seat` record has the server's in
`server_seat` beside the client's `seat_id`. (A helicopter's record is called
`helo_dismount`.) Another vehicle and another
character are refused as before.

A request can also be left over from an earlier seat: a repeated packet, or a
dead occupant's retry that arrives after the respawn. A v1.0 client repeats an
unanswered exit once a second. So for 2 s after the server puts a player in a
seat, and while that update still waits to be sent, an exit that names another
seat of the vehicle is refused with `exit_names_earlier_seat`. A client that
really shows another seat gets out with a later request; an exit that names the
server's seat is never delayed.

A gunner can leave while another player's queue is full. Only taking the gun
waits for room in every queue.

## The squad's insertion

The last resort is the alternate insertion of the player's own squad, where a
life starts on foot when its vehicle or bunker cannot seat it. Every squad of
every v1.0 Acquisition and Domination profile has one. Going there is an exit,
not a death: no death notice and no ticket.

The place must pass the same standing test, on the map and with a floor. When
the point itself fails or somebody is on it, the server searches 0.75 m to 3 m
around it for a place with nothing solid between the two. When other players
fill all of these, the insertion itself is used, unless a vehicle stands on it.
Another squad's or the other team's insertion is never used. If there is no
such place, the exit is refused with
`bunker_exit_no_qualified_current_candidate` or
`ground_exit_no_qualified_current_candidate` and the player keeps the seat.

A dead occupant never goes to the insertion. The body stays at the bunker, at the
place the rules above give or else at its preferred authored exit, or at the
vehicle's clear or else preferred authored exit. Repeated exits of a dead player
are answered for the vehicle it died in, whatever seat they name.
