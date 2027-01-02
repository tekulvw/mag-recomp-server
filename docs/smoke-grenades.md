# Retail stock smoke grenades

For protocol 1793, use the [2.12 Supply Depot grenade rules](v212-grenades.md).

The offline projector reads an owner's original retail files and the retained,
attested all-faction item binding. It selects gear 4 from each stock Marksman
kit, verifies its faction and original ItemList row, resolves the original ammo
token and checks the complete weapon/ammo definitions against their source
archive members. It requires finite grenade inventory, Thrown/Timer/Volume/Smoke
strategies, zero damage in every channel and disabled objective destruction and
hearing loss. Projectile flight lifetime and the separate volume duration are
projected independently.

Use Python 3.10 or newer. Supply paths to files you own and have permission to
use; none are bundled in this repository:

```sh
python3 tools/extraction/project-retail-smoke-grenades.py \
  --elf /path/to/original/mage_g.elf \
  --game-archive /path/to/original/game.psarc \
  --item-catalog /path/to/retail-items.json \
  --item-bindings /path/to/retail-item-bindings.json \
  --bootstrap-loadouts /path/to/retail-all-factions-bootstrap-loadouts.json \
  --output /path/to/private/smoke-grenades.json \
  --proof-output /path/to/private/smoke-grenades-proof.json
```

Repeat with `--check` to reproduce the existing output without rewriting it. The
tool rejects input/output aliases. Its proof identifies original inputs, source
members, native instruction spans and each selected weapon/ammo definition.
Keep the generated resource files and proof private.

To enable the source capability, pass the generated rules to the gameplay
worker with `--smoke-grenade-rules /absolute/SMOKE.json`. This one flag
configures smoke for every mode: Sabotage, Acquisition and Domination. The
rules are map-independent, like the falling and incapacitation rules, so one
worker-wide file serves every world the worker runs.

- A direct worker (no `--match-profiles`) also needs `--objective-catalog`, whose
  source image identifies the executable the rules were projected from. This
  includes a direct Acquisition worker started with `--acquisition-gameplay`.
- A [match-profile registry worker](worker-match-profiles.md) binds the rules
  to each profile's own objective catalog, so it needs no base
  `--objective-catalog`. Startup refuses the flag if any profile lacks an
  objective catalog, or if a game-type 1 or 2 profile has no Acquisition or
  Domination gameplay configuration. Selecting any profile installs that
  profile's smoke, and the next selection replaces it.

Acquisition and Domination gameplay configurations no longer accept
`smoke_grenades` or `core.smoke_grenades`. Startup refuses either field with an
error that names `--smoke-grenade-rules`. In the Helm chart, put the file in the
data bundle and add the flag to `data.gameplayExtraArgs`. For
`gameplayWorkers`, put the file in each worker's bundle and add the flag to that
worker's `extraArgs`.

The catalog must match the loaded retail item, binding, bootstrap, archive and
executable provenance. Omit the flag to leave support off; a smoke
throw is then refused like any other unconfigured item, so no peer sees it.
Ordinary frag configuration remains separate. `--validate-catalogs` reports
whether configured smoke profiles were validated, without opening listeners.

A saved kit can hold a throwable in either equipment gear, 4 or 5, and the
launch request names the gear it was thrown from. The server accepts the
normal authenticated launch from either gear for the item equipped there, and
consumes that gear's finite inventory once. Each gear keeps its own count,
seeded from its own item at spawn and refilled by static supply. Accepted owner state 2 or 4 latches the
terminal; the authored fuse and a reported terminal position gate volume
creation. Peer presentation receives state 2. The thrower already executed the
local Timer/Volume effect, and does not receive that visual trigger again; it
still receives the volume and both removals. Smoke never enters the frag damage
planners. Static supply uses the same item/faction capability and inventory cap
as launch.

Up to 32 volumes can be active, with duration measured from explosion. An
exploded parent remains available to late-join snapshots until that deadline,
including after the owner's death. Expiry and reservation teardown queue both
object removals. Reuse waits for pending removals to enter reliable recipient
history. Pool pressure defers a terminal without consuming more inventory; an
unresolved terminal reaching its flight lifetime retires without creating a
volume. Missing position data never substitutes the original launch position.
One-time smoke bootstrap has a separate bounded 96-packet allowance so it does
not exhaust the ordinary reliable queue in a large match.

The retail volume uses family 5, with active, server-owner and position fields.
Its wire row carries no ammo or remaining-duration field. The separate projectile
replication path invokes the client Volume strategy. Server lifecycle tests and
codec fixtures do not establish rendered smoke, exact late-join visual age or
visibility/occlusion behavior. Those require native live-match review before a
human release.
