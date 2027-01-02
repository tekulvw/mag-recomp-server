# Stock infantry launchers

The optional retail launcher path supports the three faction Heavy-kit weapons
projected by `tools/extraction/project-retail-infantry-rockets.py`. Keep the
generated catalog with the owner's private runtime resources. Set
`infantry_rockets` to its path in Acquisition gameplay configuration, or
`core.infantry_rockets` in Domination configuration. Relative paths resolve
against that configuration file. Omission keeps the path disabled.

Startup binds the catalog to the loaded retail item/combat provenance, actual
weapon and ammunition definitions, faction and any installed starter kits.
Acquisition requires its explicit projectile-contact binding, Structural scene,
dynamic bodies and classified Ground areas including Escorts. Domination's
first supported configuration uses the existing combined Hospital-rocket
receiver profile, including its Ground and Hospital resources and Helo
receivers when that domain exists. Infantry-only Domination configuration
without that combined receiver setup is outside this increment.

Sabotage needs no launcher catalog. See [Sabotage](#sabotage) below.

Use `--validate-catalogs` to check the resources without opening a listener.
Readiness reports `infantry_rockets_validated`; readiness does not establish
native client presentation or a completed live-match test.

## Launch and ammunition

Authenticated retail `0210` requests select the current equipped gear-3 item.
On 1793 the [launcher sight rules](guided-launcher-runtime.md#gear-3-and-sight-slot-21)
also apply to stock weapons. Equipping a guided sight leaves stock flight straight.
The owner must be alive, entered, initialized, on foot and in an open round.
The shared projectile slot must be free of active frags, rockets and pending
cleanup. An exact active-flight retry does not spend another round.

The allowance comes from the weapon's configured magazine capacity and
initial magazine count. Refire uses the authored interval. Native reload
presentation and timing remain client-owned. An authorized static supply pulse
restores spent launcher allowance in the same recorded candidate as its timer,
frag refill and health effect; it preserves active flights and refire timing.

The client refills its own rounds at a supply point, and the server cannot
witness every refill: a pulse lands only after a full interval inside the box,
and a world without a supply catalog sees none. A spent allowance therefore
does not refuse a launch. The launch is admitted, the allowance stays at zero
and the launch record carries `rounds_over_budget`. Refire still applies.

The client gives each launch one of its projectile slots and frees it only when
the server removes that projectile. A refused launch creates nothing, so the
worker hands the slot back to the owner alone with a removal, unless the server
still holds an object in that slot. Without it each refusal would keep a slot
taken for the rest of the session, across respawns, until the client could not
fire again. The slot is reused only after that removal is delivered.

The traced retail creation path consumes launch position, quaternion and
additional velocity from the authenticated client's request. This
implementation treats those spatial inputs as client-trusted while validating
finite rigid/wire values.
It does not independently bind the reported muzzle or inherited velocity to the
actor's physical pose. The server computes launch power with the effective
`kCharModGrenadeThrowPower`, adds the reported velocity and owns subsequent
flight queries, terminals and admitted damage.

## Flight, effects and lifecycle

Each flight uses the authored capsule with its fixed launch orientation.
Queries sweep translation against the selected represented contact scene and
current admitted dynamic bodies. The terminal blast uses the projectile's
reference/root position. An earlier armed contact takes priority over the
strict sampled displacement/range check; the configured lifetime and native
age grace provide the remaining bound.

Retail pre-arm contact bypasses impact detonation, but its physical continuation
is not reconstructed here. A blocked pre-arm flight is retired without blast
as an explicit unsupported-response limit. It does not pass through the
obstacle or apply a fabricated bounce. Fixed orientation and scheduler sampling
are the current replacement scope, not a claim of full native rigid-body parity.

The separate Character and vehicle damage channels use the existing classified
receivers and material tests. Acquisition includes operational roles 3, 7 and 9;
Domination uses its Ground, Hospital and optional Helo receivers. Logical
objective damage is not inferred from a vehicle or Character channel.

Creation, ammunition and terminal effects record before installation. The
source retains its original reservation/allocation and round; death or respawn
within that allocation does not transfer credit. Released or replaced sources
cannot inherit a flight. Late joins receive active creations, reliable queues
defer terminals when full, and cleanup waits behind undelivered terminal state.

Source and offline checks remain separate from native packet-arrival, visual,
HUD and live-match review. Releases remain the maintainer's manual action.

With the optional retail firearm-assist rules enabled, positive effective
Character damage from infantry rockets and hospital secondary rockets shares
the firearm and ordinary-frag stat-11 ledger. The projectile's launching
allocation retains attribution through its owner's death or respawn. Each
victim's first collapse settles prior eligible contributors once. A blast's
Character HP, assist ledger, statistic publication and any negotiated human
assist XP receipts are installed together after the terminal record.
See [assist credit and experience](firearm-assist-credit.md).

### Remote impacts on 2.12

On protocol 1793, stock and guided rockets, rifle launcher grenades and
hospital secondary rockets use the same impact order. For a ready listener
the reliable queue carries earlier motion, then the terminal with the final
position, then blast health. A Character death notice waits for the reliable
queue to drain. The worker commits damage on the impact tick. It publishes
ordinary positions at most once every 200 ms and sends the terminal without
waiting for that interval. A reply budget can split this sequence across
replies. The 500 ms cleanup grace applies to removal only.

In the 2.12 engine, remote projectile update `0x5bcff0` samples position
using field 2 in milliseconds (`0x5bd568`–`0x5bd594`). The interpolator
at `0xb53dc8` estimates an interval when this field is zero. It always adds
100 ms to the interval when calculating speed (`0xb53e68`), even when the
server supplies a positive value. State 2 arms a pending explosion
(`0x5bd468`–`0x5bd47c`). The normal update checks interpolation completion
before calling the explosion handler (`0x5bd5a0`–`0x5bd5d8`, `0x5bde58`).
This can leave the projectile visibly flying after the listener sees damage.

The worker sets field 2 to 1 ms only in the terminal update, alongside
state 2 and the impact position. This is the shortest positive interval.
It gives the speed calculation a 101 ms denominator. The time to reach the
impact point also depends on earlier position samples.

For the example 2.12 shot of about 36 m, with motion updates at 245 and
493 ms and impact at 643 ms, the calculated gap from the listener's health
change to the explosion is about **325–355 ms before** the change and
**155–190 ms after** it. For a close shot where the terminal is the only
position sample after launch, the calculated gap is **200–217 ms** with
the change. These are estimates from the 2.12 interpolation calculation.
They assume health and impact arrive together. No client footage was used
to measure these ranges.

The terminal adds two bytes and no extra message. Keep projectile fields
enabled, including field 6 for guided rotation. This path leaves hand-thrown
grenades and protocol 1740 unchanged. Check the listener's
`shared_replication` records alongside `infantry_rocket_terminal` or
`hospital_rocket_terminal`. Only a client recording can confirm visual timing.

## Sabotage

A direct retail Sabotage launch (`--objective-catalog`, no
`--acquisition-gameplay` or `--match-profiles`) enables the stock launchers by
itself when it loads `--collision-world` for its map and `--character-damage-rules`.
It derives the three launcher rows from the item catalog (`--item-catalog`), the
same way [firearm coverage](retail-firearm-coverage.md) derives bullet rows, and
only when the combat metadata's `provenance.catalog_sha256` names that exact item
catalog. Each faction must author exactly one dumb-fire rocket launcher (a
`kWepCategoryRocketLauncher` weapon whose rocket uses
`kWepPropulsionStrategyRocketDumb`) and its required sight. A derived row carries
the same authored values as a projected row and passes the same checks: magazine,
refire and reload; rocket radius, capsule, speed, arming time, range and
lifetime; and the blast's inner and outer radius, material penetration and
Character and vehicle damage. The startup `listening` event and
`--validate-catalogs` report the derived launcher item IDs under
`infantry_rockets` (`static_world_infantry_rockets` when validating), or the reason
nothing was derived.

A `--match-profiles` registry worker applies the same rule per profile. Every
Sabotage profile (game type 0, no Acquisition or Domination configuration) that
names a non-empty `collision_world` for its own map and its own
`character_damage_rules` derives the same rows from the worker's item catalog,
under the same provenance check. Selecting that profile installs the rows with
its world and friendly-fire rules; selecting any other profile clears them. A
Sabotage profile with a world but no damage rules, or a worker whose item
catalog fails derivation, keeps the rows off and reports why. In registry mode,
`listening` and `--validate-catalogs` report `{"per_profile":{PROFILE_ID:STATUS}}`
under the same keys, where `STATUS` is the direct-launch object, the represented
Acquisition or Domination rows (`"scene":"represented_projectile_scene"`), or
`null` when the profile has no launcher. Each `match_profile_selected` record
carries the selected profile's status under `character_weapons`.

2.12 Escalation and Interdiction profiles (internal game types 4 and 5) follow
the same registry rule and use the same static-world flights. Interdiction
also checks configured APC bodies for contact, guided tracking and damage.

Sabotage loads no represented projectile scene, so its launcher flights use the
static collision world instead:

- Launch, ammunition, refire and replication follow the rules above.
- Each flight step traces the rocket's centre line against the static map
  triangles, and against an upright body for every living, on-foot human and
  registered bot other than the shooter. A body is the replacement's upright
  Character radius around a vertical segment from the feet to the stance's
  blast anchor height. A world contact stops the rocket's centre one rocket
  radius short of the surface. Contact before the authored arming time retires
  the rocket without a blast, as in the other modes.
- The blast doses every Character whose stance anchor lies inside the authored
  outer radius, with the authored falloff (full dose at the centre, half at the
  inner radius, nothing at the outer radius). Any static triangle between the
  blast and the anchor blocks the dose. Material penetration is not applied,
  because the Sabotage world carries no material bindings. The shooter's own
  blast can hurt the shooter.
- Doses go through the ordinary rocket Character callback: armour, the
  friendly-fire multiplier from `--character-damage-rules`, incapacitation,
  death notices, statistics and rewards.

Sabotage has no vehicle targets or launcher damage to logical objectives.
The three static-world modes can load [2.12 underbarrel and guided launchers](underbarrel-launcher-runtime.md#retail-212-configuration)
in their profile rows. A configured static supply pulse refills equipped
launchers. A gear-3 item without a launcher
row is refused with `infantry_rocket_gear_empty` (nothing equipped),
`infantry_rocket_guided_launcher_unqualified` (a guided launcher) or
`infantry_rocket_weapon_unqualified` (anything else). Coverage outside the static
world's verified physics regions is only as complete as that world.
