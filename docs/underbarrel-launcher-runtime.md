# Rifle underbarrel launchers

The optional retail path accepts the three stock-rifle launcher pairs in the
version-one catalog. Version two adds the three tier-two rifle pairs, and
version three adds the three tier-four rifle pairs. Worker configuration
requires ordinary firearm projections for the included hosts. Generate the
catalogs from owner-supplied retail inputs with
`tools/extraction/project-retail-underbarrel-launchers.py`.
Keep the generated rules outside the public source.
Set `underbarrel_launchers` in Acquisition configuration, or
`core.underbarrel_launchers` in Domination configuration, to that file.
Relative paths resolve against the configuration. Omission leaves the feature
disabled. `--validate-catalogs` validates resources without opening a listener;
readiness reports `underbarrel_launchers_validated`.

The catalog binds the loaded retail item/combat source hashes, original native
build, exact faction rifle/attachment pairing, separate launcher WeaponData,
finite magazine and ammo definition. Normal saved-loadout eligibility remains
responsible for purchasing and equipping the attachment. Required contact and
classified damage resources are the same as the supported infantry launcher
profile. Switching profiles clears or replaces this optional binding.

## Retail 2.12 configuration

Generate the [Depot catalog](native-projectors.md#212-infantry-and-underbarrel-launchers)
with `--source-set retail-v2.12 --hosts depot`. Its twelve pairs cover four
rifles per faction. The 2.12 Armory and Depot identify each compatible pair.
The item catalog's attachment `weapon_name` selects its separate weapon
definition. Three attachment names differ from that definition's name.

Both optional catalogs use the following relative paths in this example.

| Mode | Where to put the keys |
| --- | --- |
| Acquisition | Top level of each Acquisition gameplay file |
| Domination | Inside `core` of each Domination gameplay file, including any helo profiles |
| Sabotage, Escalation, Interdiction | In each applicable row of `profiles.json` |

```json
{
  "underbarrel_launchers": "resources/rifle-launchers.json",
  "guided_launchers": "resources/guided-launchers.json"
}
```

Each key is independent. Omit both to leave existing stock launcher behavior
unchanged. The three modes configured in profile rows require a matching
2.12 map, collision world and Character damage rules. Interdiction's
vehicle profiles also need their ground resources, dynamic bodies and
partitions. Acquisition and Domination use their existing infantry rocket
contact and damage prerequisites. A missing file, mismatched build or
unsupported scene fails startup. Check `--validate-catalogs` for
`underbarrel_launchers_validated` and `guided_launchers_validated`.
These flags each report whether any profile loaded that catalog.

Serve those profiles with `MAG_GAMEPLAY_PROTOCOL_1793=1` and protocol 1793.
Keep projectile snapshots enabled. The 2.12 client sends `0222`, which
the protocol bridge converts to internal `0210`. The worker records
`infantry_rocket_launch` with `gear` 17 and `rounds_remaining`, then
`infantry_rocket_terminal` with the launching attachment and effects.

## Fire and ammunition

Authenticated native `0210` requests use ammo index17 for the equipped primary
launcher. The projectile slot is a separate identity. The owner must be alive,
initialized, on foot, and in an open combat round. Unsupported rifles, factions
and attachment combinations remain refused. Ordinary rifle hits continue to
use the host rifle's ammunition and damage path.

Each launcher has its own life-scoped finite supply and authored refire fence.
Returning to a previously used launcher in the same life preserves its spent
rounds and refire deadline. A 2.12 weapon exchange can expose all twelve
pairs in one life. The budget follows the player and attachment ID across
inventory versions. Normally a launch at zero is admitted and logged with
`rounds_over_budget` because a client can refill before the first server
pulse or without a supply catalog. The counter stays at zero.

Only a 1793 player who exchanged rifles in this life gets
`launcher_ammo_empty` on a spent attachment. Swapping back cannot restore
its allowance. A recorded [supply pulse](human-static-resupply-runtime.md)
refills the equipped attachment. A new life starts fresh and removes the
exchange restriction. Gear 3 stays with the player across exchanges, so
guided and stock rockets retain the ordinary over-budget policy. Protocol
1740 is unchanged.

Firing an equipped rocket does not replenish it, and firing a grenade does not
replenish rockets. Exact active-launch retries do not spend ammunition twice.
The native client handles reload timing and presentation. An admitted static
supply pulse stages both allowances, frag replenishment and any health change
in one recorded transaction, retaining active flights and refire fences.

The native writer clamps reported launch power; the server applies the current
owned throw-power modifier to the decoded value once. The launch quaternion
rotates authored local forward speed, and the transmitted additional world
velocity is added once. As with current rockets, launch position and additional
velocity remain authenticated client spatial inputs. Independent muzzle/origin
validation is a separate boundary.

## Server motion and impact

The server advances a translated capsule with source-derived world gravity and
authored damping. Work is bounded by fixed steps, sweep counts and the shared
collision query budget. Current static, sequence and dynamic bodies supply
contacts. Capsule orientation remains fixed at launch.

Arming eligibility uses the enclosing bounded update end, consistent with
timer decrement before native contact consumption. An early contact consumes
that event and preserves the projectile. The replacement uses authored
restitution for a normal response and backs off along already clear incoming
space. An unchanged overlap cannot become a delayed armed impact. An unresolved
normal retains the projectile without inventing a separation or damage event.
A newly approaching contact after separation can detonate when armed.

In protocol 1793 a Character can move into a round between world updates.
A fresh overlap counts at the start of the sweep if its normal points
against the incoming motion. This applies both to the static map capsule
and to the Acquisition and Domination scene. Repeated contacts with the
same body still need a clear sweep first. Substeps starting before arming
exclude teammates from the body search so they cannot block a shot at
the muzzle. Walls and vehicles still participate. This replacement rule
leaves friendly blast damage and armed hits unchanged.

This is a bounded replacement policy. Exact Havok friction, angular motion,
material mixing and contact manifolds are outside its acceptance. The separate
authored bounce damping fields are retained in the validated catalog and are
not multiplied into motion without a proved consumer. Generic maximum age plus
native grace bounds projectiles that never reach an armed contact.

## Damage and lifecycle

One armed impact or age expiry produces one normal explosion. The selected
retail terminal path does not consume an extra direct-impact damage scalar;
the server does not add one. Character damage uses the existing qualified
Character callback and its own armor rules. Vehicle receivers preserve the
ammo-specific armor pierce and reduction as well as radial and material tests.
Domination uses the vehicle channel for its operational hospital bodies.
Acquisition bunkers follow the Structural objective and charge lifecycle.
Both 2.12 ammo definitions have `destroy_objective=false`. The worker
preserves objective state on blast alone because the numeric objective
channel supplies no evidence of a damage callback. Static-world profiles
use the [stock launcher scene](infantry-rocket-runtime.md#sabotage),
including Interdiction vehicle bodies where configured.

The launcher shares the established projectile slot, reliable queue, late-join
and cleanup machinery with rockets. Reservation/allocation and round identity
remain attached to the shot through the owner's death or respawn. Replaced
allocations cannot inherit it. Terminal publication and all prepared damage
record before installation; recorder refusal and queue pressure retain a
retryable flight without partially applying effects.

Synthetic and original-input checks establish the source behavior only. Native
rendering, packet arrival, ammunition HUD and live-match acceptance remain to be
reviewed separately. Releases remain manual after the maintainer's review.
