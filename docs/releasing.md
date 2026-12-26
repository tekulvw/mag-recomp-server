# Releases, container images and Helm chart

## The `v1` branch

`v1` releases patches for retail v1.0. The rest of this document describes
`main`; on `v1` these points differ:

| | `main` | `v1` |
| --- | --- | --- |
| Components released | Medius, gameplay, portal, chart | Medius, gameplay |
| Versions | 1.0.0 and later (portal and chart have their own) | gameplay 0.21.x, Medius 0.16.x, patches only |
| Release PR | `chore: release main`, from `release-please--branches--main` | `chore(v1): release patches`, from `release-please--branches--v1` |
| GitHub release | can be the repository's **Latest** | marked **Pre-release**, so it never is |
| Release image tags | `X.Y.Z`, `X.Y`, `latest` | `0.21.Z` and `0.21` (Medius `0.16.Z` and `0.16`), never `latest` |
| Images of each push | `main`, `tree-<tree>`, `sha-<commit>` | `v1`, `v1-tree-<tree>`, `sha-<commit>` |
| Layer caches | `buildcache`, `buildcache-world-registry` | `buildcache-v1`, `buildcache-world-registry-v1` |

- `versioning: always-bump-patch` makes every commit type a patch. A
  `Release-As` footer still overrides it, so `.github/scripts/check-v1-versions.sh`
  checks the manifest before Release Please can create a tag.
- Release Please finds the previous release through the version in v1's own
  manifest and that version's tag, so newer releases from `main` do not matter.
  It looks up release PRs by their base branch, so both lines can use the same
  labels.
- `group-pull-request-title-pattern` is required. Release Please would read its
  default title, `chore: release v1`, back as version 1 and fail.
- The pre-release mark (`prerelease: true`) keeps **Latest** with `main`; Release
  Please has no setting for GitHub's `make_latest`. It says nothing about the
  quality of a v1 patch.
- The manifest still lists the portal and the chart, but the configuration does
  not, so they are never released here. The chart is one package for both game
  versions and pins neither: a second line of chart versions could collide with
  the one on `main`.
- [main-images-values.yaml](main-images-values.yaml) selects the `v1` images here.

## Components

Release Please versions Medius, gameplay, the portal and the Helm chart independently. It
collects all pending component releases into **one release PR** and updates
`.release-please-manifest.json` once. A PR may contain one or more version
bumps; merging it publishes only those components. Independent versions do not
require separate PRs.

| Component | Path | Release tag | Version source | Artifact |
| --- | --- | --- | --- | --- |
| Medius, including embedded DME | `horizon/` | `medius-vX.Y.Z` | `horizon/version.txt` | Medius image |
| Gameplay | `gameplay/` | `gameplay-vX.Y.Z` | `gameplay/Cargo.toml` and `Cargo.lock` | Gameplay image |
| Portal | `portal/` | `portal-vX.Y.Z` | `portal/Cargo.toml` and `Cargo.lock` | Portal image |
| Helm chart | `charts/mag-recomp-server/` | `chart-vX.Y.Z` | `Chart.yaml` `version` | OCI Helm chart |

One combined PR avoids sibling release PRs conflicting on their central manifest.
When several components have pending releases, they share one review and merge;
they still retain separate versions, tags, release notes and publication gates.
Ordinary source changes can still require refreshing a stale release PR.

The Rust strategy keeps the gameplay crate and lockfile version in step with its
image version. The simple Medius strategy updates its version file and local
changelog. The Helm strategy updates chart `version` and its local changelog,
while preserving `appVersion` and explicit image tags. Operators can choose
Medius and gameplay versions separately in deployment values. Use a verified
compatible pair: a bridge protocol change can require changes and releases in
both server paths. Independent version numbers do not establish compatibility.

Runtime data revision is a separate operator-controlled value. Artifact
publication never embeds or increments the external game catalogs.

## Human release ownership

The human maintainer reviews changes in a live match before cutting a release
and always performs the release action manually. Agents may prepare source fixes,
focused source PRs, checks and clearly identified unreleased test builds within
their authorized scope. Agents must not merge release PRs, create release tags,
publish releases or initiate release publication on the maintainer's behalf.
Passing checks, source integration and deployment readiness do not grant that
authorization.

Release Please may keep an open candidate PR up to date. Agents must leave that
release decision to the human and must not enable automatic merging of release
PRs. The publication pipeline below remains downstream of the human's release
action; it is not an autonomous release decision. Source-only documentation or
implementation merges do not satisfy the live-match review requirement.

## Migration from the initial shared release

The historical `v0.1.0` release published both server images at `0.1.0`. That tag,
release and its image versions remain intact; the root `CHANGELOG.md` remains
historical. The obsolete root `version.txt` is replaced by Medius's version file.
The chart's existing `chart-v0.1.0` release also remains intact.

Both server paths inherit version `0.1.0` in the manifest. The configuration's
`bootstrap-sha` points to the merged initial chart release, after the shared
application release. Until component releases are discoverable for both server
paths, this bounds history so already-published features are not replayed as new
releases. Once all configured component releases are discoverable, Release
Please uses their release SHAs and ignores the bootstrap boundary. No alias tags
or rewritten historical releases are needed. The migration itself is a `chore`
and does not request another application or chart release.

## Repository setup

Enable GitHub Actions and allow the pinned actions used by the workflows. In
**Settings > Actions > General > Workflow permissions**, enable **Allow GitHub
Actions to create and approve pull requests**. Organization policies must also
allow these operations. The workflows request permissions for individual jobs;
the repository does not need a globally writable default token.

The built-in `GITHUB_TOKEN` can create release PRs and releases and publish both
images and the OCI chart. No registry secret is required. An optional
`RELEASE_PLEASE_TOKEN` secret can provide a GitHub App installation token or
suitable personal access token when the repository needs release PR events to
trigger other workflows. GitHub suppresses most events caused by `GITHUB_TOKEN`,
including checks on a release PR it creates. Without the optional token,
maintainers can close and reopen that PR to trigger the normal pull request
checks. The release workflow always checks the tagged source before publication.

Each container image is connected to the source repository by its OCI source
label. GitHub creates new packages with private visibility even when the source
repo is public. After the first successful publication, set each package's
visibility to **Public** if anonymous pulls are intended. If a package with the
same name already exists, grant this repository Actions write access to it
before publishing. Apply the same visibility and repository Actions access setup
to `ghcr.io/OWNER/charts/mag-recomp-server`. See GitHub's
[container registry guide](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry)
and [package access settings](https://docs.github.com/en/packages/learn-github-packages/configuring-a-packages-access-control-and-visibility).

## Release flow

1. Merge Conventional Commits into `main`, such as `feat: add an objective` or
   `fix: reject an invalid packet`. Changed file paths route qualifying commits:
   `horizon/` to Medius, `gameplay/` to gameplay, and the chart directory to the
   chart. Scopes explain intent but do not override path routing. Root-only docs
   and workflow edits do not create component releases.
2. Release Please creates or updates one combined release PR. A fix in one
   server path bumps only that server; a chart-only fix bumps only the chart.
   A qualifying commit touching several paths can contribute to several
   component releases. There is no linked-version plugin. Before `1.0.0`, fixes
   bump patch versions and breaking changes bump minor versions.
3. After live-match review, the human maintainer manually reviews and merges that release PR. The next workflow run creates only its
   component releases, with separate `medius-v`, `gameplay-v` and `chart-v` tags.
   A manual workflow run on `main` can also reconcile a merged release PR.
4. If either application releases, the shared application check suite runs once
   against its tagged source. The two application tags refer to the same merge
   commit when both release from the combined PR. After checks pass,
   `horizon--release_created` enables only Medius image publication, while
   `gameplay--release_created` enables only gameplay image publication. Each
   publisher checks out its own component tag and uses that component's plain
   version output for image tags.
5. `charts/mag-recomp-server--release_created` independently enables tagged chart
   checks and OCI publication. Chart-only releases skip server compilation and
   image publication. The chart version does not advance either image tag.

Publishing stays in the Release Please workflow because a release made with
`GITHUB_TOKEN` does not start another release/tag workflow. A source push or
manual run that creates no release publishes no artifacts. Dispatching from a
branch other than `main` skips release creation. The reusable image publisher
requires read-only source access and package-write access; it receives no
broad repository-write permission.

`tests/release-routing.cjs` exercises the real Release Please library version
bundled by the pinned action against offline synthetic GitHub adapters. CI
checks historical bootstrap, independent path routing and version bumps, the
single combined PR and complete manifest, generated release tags, Cargo/Helm
updates, and each publication gate. It makes no GitHub writes or releases.

## Image names and tags

| Image | Contents and default entrypoint |
| --- | --- |
| `ghcr.io/tekulvw/mag-recomp-server-medius` | Horizon Medius server; also includes DME and MUIS binaries; starts `dotnet Server.Medius.dll` |
| `ghcr.io/tekulvw/mag-recomp-server-game` | Rust gameplay server and navigation tool; starts `mag-gameplay` |

The workflow derives the lower-case namespace from the repository owner, so forks
publish to their own owner namespace. Images currently target `linux/amd64`.
Each stable component release publishes its own full version, moving minor tag
and `latest` on its image name. For example, `medius-v0.1.1` updates only the
Medius image with `0.1.1`, `0.1` and `latest`; the gameplay image remains at its
separately released version. The historical `v0.1.0` published `0.1.0` on both names. Semver prereleases receive only their full prerelease
version tag; they do not advance minor or `latest` aliases. Use a full version or
image digest when a deployment needs a fixed image. Minor and `latest` tags move
on later stable releases of that image component.

```sh
docker pull ghcr.io/tekulvw/mag-recomp-server-medius:0.1.0
docker pull ghcr.io/tekulvw/mag-recomp-server-game:0.1.0
```

These commands work after that version has been released and its packages are
public or the operator has authenticated. Images contain no game files, account
database, credentials or usable production configuration. Supply permitted
runtime resources separately as described in [resource-boundary.md](resource-boundary.md)
and the [Horizon runtime guide](../horizon/README.md).

## Main image testing channel

The separate `Main container images` workflow runs after pushes to `main`.
It builds the `linux/amd64` server and portal images from that exact commit,
but only for components whose build context changed: each image is also tagged
`tree-<git-tree-sha>` with the Git tree of its directory (`horizon`, `gameplay`
or `portal`), and a component whose tree is already published is reused. Before
building, it runs the public source checks for the paths the push changed and
for every component it builds. Each built image is published as `sha-<full-commit-sha>`.
Only after every build succeeds does the workflow advance these moving aliases,
and reused images also get the commit's `sha-` tag then:

```text
ghcr.io/tekulvw/mag-recomp-server-medius:main
ghcr.io/tekulvw/mag-recomp-server-game:main
ghcr.io/tekulvw/mag-recomp-server-portal:main
```

Runs never cancel each other: a running run finishes, and a newer push replaces
only a run still waiting, so at most the running commit and the newest commit
build. Because images are keyed by tree, the waiting run reuses what the
finished run built, and a component changed only in a replaced commit is built
by the next run. Promotion checks the repository's current main
SHA, and reruns use a separate concurrency group, so rerunning an old workflow
cannot cancel current main or move `main` back to an older commit. If checks
or any build fails, the existing `main` aliases remain on the previous
successful build. Promotion consists of one registry write per image; a registry failure
or cancellation between them can temporarily leave different revisions. The next
run, or rerunning the failed promotion job for current main, finishes it. The
workflow summary names the source commit and tree of each image; the
`org.opencontainers.image.revision` label of a reused image names the commit
that first built it. Forks publish under their own lower-case owner namespace.

`Run workflow` on the `main` branch runs every check and refreshes the channel
without cutting a release; select `rebuild` to rebuild images whose tree is
already published. Dispatches on other branches do not publish. This channel creates no
Git tags or GitHub releases, never moves stable SemVer or `latest` image tags,
and does not publish a rolling chart or deploy services. Stable releases remain
under the human release process above. NEWS still contains the component release
notes bundled with the images; it is not a feed of unreleased commits.

For an existing Helm deployment, keep the chart version you want and apply
[the main image values overlay](main-images-values.yaml). It selects both `main`
image tags, clears existing digest overrides and uses `imagePullPolicy: Always`.
For example, from this checkout, with an existing installation named `mag`:

```sh
# Set this to the published chart version used by your test installation.
chart_version=0.3.0
helm upgrade mag oci://ghcr.io/tekulvw/charts/mag-recomp-server \
  --version "$chart_version" --namespace mag --reuse-values \
  --values docs/main-images-values.yaml \
  --set-string runtime.revision="main-$(date -u +%Y%m%dT%H%M%SZ)"
```

Updating a registry tag does not restart running Pods. Supply a fresh
`runtime.revision` when retesting to roll gameplay and Medius/MAPS together and
pull the new images. You can instead use a local checkout's
`./charts/mag-recomp-server` as the chart argument without publishing a chart.
External runtime resources and operator settings are still required. For a
specific source snapshot, set both image tags to the same `sha-<full-commit-sha>`;
pin image digests when exact artifact reproducibility is needed. To return to
stable, restore the selected stable tags/digests in your operator values and
roll the test deployment again. Authenticate to GHCR first if the packages are
private. This workflow never deploys either channel automatically.

## CI layer caches

Docker layer caches live in GHCR, as `buildcache` tags in the public component
packages, not in the Actions cache:

| Cache | Written by | Read by |
| --- | --- | --- |
| `mag-recomp-server-medius:buildcache` | `build-images` (main) | Medius releases and the `horizon` check, whose stage is part of the Medius build |
| `mag-recomp-server-game:buildcache` | `build-images` (main) | gameplay releases |
| `mag-recomp-server-portal:buildcache` | `build-images` (main) | portal releases |
| `mag-recomp-server-game:buildcache-world-registry` | `check-caches` (main, after checks pass) | the `registry` check |

Only `Main container images` runs on `main` write caches (`mode=max`). Pull
requests, including those from forks, and releases only read them, anonymously
because the packages are public; a missing or unreadable cache makes a build
cold, never wrong. These tags are build caches, not images: do not pull or
deploy them.

## OCI Helm chart

The chart is published to `ghcr.io/tekulvw/charts/mag-recomp-server` with the
chart's full SemVer version. Helm derives the OCI artifact name and version from
`Chart.yaml`; the workflow verifies that the package filename matches the chart
release output. There is no moving `latest` chart tag. Forks use their own
lower-case owner namespace.

After a chart release has been published and its GHCR package made public:

```sh
helm show values oci://ghcr.io/tekulvw/charts/mag-recomp-server --version 0.1.0
helm pull oci://ghcr.io/tekulvw/charts/mag-recomp-server --version 0.1.0
helm upgrade --install mag oci://ghcr.io/tekulvw/charts/mag-recomp-server \
  --version 0.1.0 --namespace mag --create-namespace --values operator-values.yaml
```

Prepare `operator-values.yaml` and required external resources using the
[chart deployment guide](../charts/mag-recomp-server/README.md) before installing.
The synthetic `ci-values.yaml` is for render validation. It supplies documentation
addresses and cannot configure a usable game service. For a private package,
authenticate with `helm registry login ghcr.io` before pulling or installing.
Changing chart version does not automatically advance its pinned application
image tags or external data revision.

## Failed publication

The GitHub release is created before artifact checks and publication. If a check
or publication job fails, correct transient runner/registry access problems and
choose **Re-run failed jobs** on that same run. This preserves the successful
release job's outputs and retries the failed jobs against the release tag. When both applications release, their
publish jobs are independent, so one can succeed while the other needs a retry.
Chart publication likewise uses its own tag and check dependency.

A fresh manual run does not republish an existing release because Release Please
will not report it as newly created. Source defects require a fix and a new
release PR for the affected component; preserve existing release tags. The
workflow does not deploy a service or start a server.

## Upstream references

- [Release Please action and token behavior](https://github.com/googleapis/release-please-action)
- [Manifest release configuration](https://github.com/googleapis/release-please/blob/v17.6.0/docs/manifest-releaser.md)
- [Path-based release exclusions](https://github.com/googleapis/release-please/blob/v17.6.0/src/util/commit-exclude.ts)
- [Helm chart version updater](https://github.com/googleapis/release-please/blob/v17.6.0/src/updaters/helm/chart-yaml.ts)
- [Helm OCI registries and package naming](https://helm.sh/docs/topics/registries/)
- [Docker semver metadata rules](https://github.com/docker/metadata-action#typesemver)
- [GitHub token permissions](https://docs.github.com/en/actions/tutorials/authenticate-with-github_token)
