# Human static supply healing and grenade resupply

Set `human_static_resupply` in the Acquisition gameplay configuration, or
`core.human_static_resupply` in the Domination gameplay configuration, to the
owner-projected catalog for the selected map and attacking faction. Paths
resolve relative to the gameplay configuration file. The fields are accepted
through direct Acquisition configuration and registered match profiles.
A Sabotage match profile row sets `human_static_resupply` itself; its path
resolves relative to the profile manifest, and the row needs its objective
catalog and collision world.
A 2.12 Interdiction row sets the same field; the catalog must come from the
engine its `interdiction_config` source names as `native_image`. Its maps are
the Raven, S.V.E.R. and Valor add-on levels. A 2.12 Escalation row does too,
on the three Escalation add-on levels; the catalog must be of the level its
`escalation_config` source names, and its `attacking_faction` is the faction of
team 0.
The supported Sabotage maps are Cosmodrome, Kennicott and Remote Comms. The
supported Acquisition maps are Alaska Subpen, Panama and VOZ. The
supported Domination maps are Baku, Canal and Unalaska.
Omitting the field disables human static resupply. Use offline
`--validate-catalogs` startup to verify the resource binding. The readiness output
reports `human_static_resupply_validated`.

A MAG 2.12 (protocol 1793) client names the same providers as family 45
(`0x2d80_0000 | slot`). The 1793 transcoder renumbers the `0x020b` target to
family 42 before the engine sees it, so a 2.12 world's catalog also lists
family-42 targets (`entity_family` 42); a catalog that lists the 2.12 family-45
IDs is refused.

The worker uses the supplied catalog's exact family-42 target IDs and requires
the matching map, mode, attacking faction, source ELF, spawn bytes, collision
world bytes, and retail combat catalog. Its source provenance comes from the
owner's validated extraction and the fresh successful compiled allocation model.
The worker consumes a neutral catalog and does not read original ELF or level
archive bytes. Catalog readiness provides no live client coverage.

Start and Stop use the authenticated retail `0x020b` route. Start requires a
current living, entered, initialized on-foot Character at an accepted position
inside the authored oriented box. A provider with a positive health percentage
can serve a Character without a selected frag. There is no automatic overlap
refill. Stop addresses one exact provider session. Repeated
Start preserves that session's interval and progress.

The server world scheduler tracks elapsed time per recipient and provider.
A new interval uses the authored tick rate and the effective
`kCharModResupplyRate` modifier. On a due update the worker consumes one stored
interval and refreshes it from the current modifier. The worker requires a
finite, positive effective interval. If an ordinary frag is selected, the pulse
fills its launch budget to the authored cap. The retail client uses separate
local clip and reserve timing.

The client refills its own stock, so the server cannot witness every refill:
a player who leaves before the first pulse, or a world without this catalog,
can refill on the client alone. Normally the worker admits a throw or launch
at zero, leaves the count there and records `ammo_over_budget` for a throw
or `rounds_over_budget` for a launcher. This includes guided gear 3 even
after a rifle exchange.

The exception is protocol 1793 slot 17 after a weapon exchange in the
current life. The replacement inventory can look full without a refill.
An empty attachment then gives `launcher_ammo_empty` until a recorded pulse
refills it while equipped or the player starts a new life. In a profile
without this catalog only the new life can restore that spent allowance.
This restriction can also reject a short client-only refill after a swap.

A throw or launch refused for another reason hands its projectile slot back to
the owner with a removal, so a refusal cannot leave the client unable to throw
again.

Every shipped supply definition authors a 1 second TickRate and a 10 percent
PercentRefreshRate, so a standing Character regains a tenth of its maximum HP
each second. A positive authored percentage restores that fraction of effective maximum HP
using single-precision arithmetic, capped at missing HP. Each application
truncates the resulting health to quarter-HP precision. The ordinary type-6
Character health update retains previous hit attribution. Supply healing is
uncredited and awards no XP. The worker publishes one ordered health update
per healed actor per tick. It records the session, ammo, health and updates
together before installing them. If the health packets cannot fit in the
reliable queue, the entire candidate stays due and the scheduler continues
draining the queue.

The replacement session is bound to the current reservation, actor life and
round. It ends on a mounted, incapacitated or dead actor, a departed or unavailable provider,
or a stale round. The due-time range check is a replacement policy. Original
static Start checks the box while the observed original due path resolves the
recipient without repeating that geometry test. The worker does not use the
bot's dry-ammo, idle or perception rules. Other equipment stays unchanged.
