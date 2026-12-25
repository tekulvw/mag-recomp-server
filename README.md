# mag-recomp-server

Replacement server implementation for MAG, with a Rust gameplay engine and a
modified Horizon transport and lobby stack. This is an experimental source
project. It is not an official Sony or Zipper Interactive service.

`main` is the line for the last retail version, 2.12. That support is
[switched on explicitly](docs/retail-v212-integration.md); without it a server
serves retail v1.0. The `v1` branch maintains the v1.0 releases.

This repository contains independently written replacement logic and attributed
open-source dependencies. It contains no original game executables, firmware,
assets, extracted game catalogs, captured client packets, accounts, or production
credentials. Operators supply required runtime resources separately.

## Layout

| Path | Contents |
| --- | --- |
| `gameplay/` | Rust gameplay state, protocol codecs, bots, collision and navigation |
| `gameplay/navmesh-sys/` | C++ navmesh bridge, its build script and raw FFI declarations |
| `gameplay/navmesh-sys/vendor/recastnavigation/` | Pinned Recast/Detour sources and original license |
| `horizon/` | Horizon SCERT/Medius transport, lobby integration and synthetic checks |
| `portal/` | Player accounts website: Google sign-in, launcher linking and signed game tickets ([portal](portal/README.md)) |
| `charts/mag-recomp-server/` | Independently versioned Helm deployment, including optional forwarding DNS |
| `tools/extraction/`, `tools/collision/`, `tools/navmesh/` | Original-input extractors and evidence-dependent projectors; see [extraction guide](docs/extraction.md) |
| `tests/`, `tools/` | Publication-boundary checks and synthetic input provenance |
| `docs/` | Build instructions and public/private resource boundary |

## Build and test

Install Rust 1.99.0, a C++11 compiler, Python 3.11 or later, and the .NET 10 SDK.
The first build downloads the dependencies named in the manifests. The Helm
contract tests also require Helm 3.19 or later and PyYAML 6.0.3; install the
Python dependency into a virtual environment before running the full suite.

```sh
python3 -m unittest discover -s tests -v
python3 tools/check_public_tree.py
cargo test --locked --manifest-path gameplay/Cargo.toml
cargo build --locked --manifest-path gameplay/Cargo.toml --bins --examples
dotnet build horizon/Horizon.Server.sln -c Release
dotnet run --project horizon/Tests.MagPlugin/Tests.MagPlugin.csproj -c Release
```

Alternatively, `docker build --target check horizon` compiles the Horizon solution
and runs its offline synthetic checks. Build the gameplay image with
`docker build gameplay`. Neither image packages game catalogs or credentials.
See [BUILDING.md](BUILDING.md) for details.

## Releases and container images

Release Please versions Medius, gameplay, the portal and the chart independently in one
combined release PR. Merging it creates releases only for the changed components
and checks their tags before publication. The `linux/amd64` image names are:

- `ghcr.io/tekulvw/mag-recomp-server-medius`
- `ghcr.io/tekulvw/mag-recomp-server-game`
- `ghcr.io/tekulvw/mag-recomp-server-portal`

Stable releases publish full version tags such as `0.1.0`, a moving minor tag
such as `0.1`, and `latest`. Images contain replacement server code and synthetic
defaults; operators still provide their own permitted runtime resources.
Checked builds of `main` also publish a rolling `main` tag and full
`sha-<commit>` tags for each image, for manual prerelease testing.
The chart keeps its existing versioned releases. See the
[main image testing guide](docs/releasing.md#main-image-testing-channel).
See [the release guide](docs/releasing.md) for setup, versioning and recovery.
In-game NEWS uses the latest gameplay and Medius changelog sections bundled
with the selected deployed images; chart releases are excluded and no release
feed is queried at runtime. See [bundled NEWS](horizon/README.md#bundled-in-game-news).

The Helm chart has a separate Release Please package at
`charts/mag-recomp-server`, tagged `chart-v<VERSION>` and published to
`oci://ghcr.io/tekulvw/charts/mag-recomp-server`. A chart-only version bump publishes only the chart; a Medius-only or gameplay-only
bump publishes only that image. All pending bumps share one release PR. Image tags in chart values are explicit and
independent of the chart version.

See [the chart guide](charts/mag-recomp-server/README.md) for deployment inputs,
storage and optional DNS overrides. Use [private immutable data bundles](docs/data-bundles.md)
for extracted JSON updates; catalogs and account state are external inputs.

## Runtime resources and status

The gameplay engine and Horizon exchange authenticated gameplay state through a
JSONL bridge. Their native protocol codecs remain distinct from that bridge.
[Gameplay admission](docs/gameplay-admission.md) retries a reserve the worker
did not answer, and requeues a queued player rather than dropping it.
Existing implementation covers admission, replication, loadouts, damage,
progression, objectives, bot behavior, and collision/navigation processing.
[Combat reward relationships](docs/combat-reward-relationships.md) distinguish
actual match sides even when opposing characters share a faction.
Optional [selected-match character damage rules](docs/character-damage-rules.md)
load the friendly-fire base from external configuration before owned modifiers and armor.
Optional [ready-human startup quorum](docs/startup-quorum.md) keeps a configured
match waiting for enough humans on each side.
Optional [ground-vehicle impact damage](docs/vehicle-impact-damage.md) applies the
driver's reported collisions to the characters a vehicle hits.
Optional [human incapacitation and resuscitation](docs/incapacitation.md) distinguishes
a downed actor from a respawnable terminal death and preserves the existing kit.
[Committed kit preferences](docs/loadout-selection.md) remember a valid in-match
selection through an owned, atomic store save. Successful Armory edits refresh
the owned reservation's saved rows for its next spawn while retaining the current kit.
Presence of code is not a claim that every feature or map is complete.

The public tests exercise synthetic inputs. They do not establish real-client
acceptance or parity with a separately configured deployment. This repository
does not include a playable game, a ready-to-use game data pack, an account
database, or a public service endpoint. See the
[resource boundary](docs/resource-boundary.md) and the
[Horizon runtime requirements](horizon/README.md).

## Contributions and license

Read [CONTRIBUTING.md](CONTRIBUTING.md) before adding sources or fixtures. New
project contributions use the [MIT license](LICENSE); separately attributed
dependencies retain their own notices in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
No license in this repository grants rights to the game or its assets.
