# Contributing

Keep replacement implementation code and private runtime material separate.
Contribute original source, schemas, synthetic examples and synthetic tests.
Preserve upstream notices and identify changes to vendored code.

Do not add game executables, firmware, extracted resources or catalogs, raw
decompiled/generated game bodies, client packet captures, screenshots, account
records, credentials, certificate templates or private filesystem locations.
Renaming a capture or translating an extracted catalog into JSON does not make
it a synthetic fixture. The same rules apply to embedded strings and byte arrays.

Construct fixtures independently from a documented schema with invented values.
Document their origin. Strict JSON schemas can use hash-bound provenance in
`tools/synthetic-data.json`. Keep real-client acceptance tests and their inputs
in an access-controlled integration workspace.

Run the publication guard and affected synthetic checks before committing.
Pull request CI runs only the checks the changed paths need (see
`.github/scripts/select-checks.sh`); the publication guard always runs, and a
change under `.github/` runs every check. A new push, or closing the PR, cancels
its stale run.
Describe the resulting behavior and its validation. Do not claim real-client
acceptance, gameplay performance or production readiness from synthetic tests.

PR titles must be Conventional Commit headers: `<type>(optional scope)!: description`.
The scope and breaking-change `!` marker are optional. Use one of `feat`, `fix`,
`perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `style` or `revert`.
Examples: `fix(medius): reject invalid packets`, `feat(gameplay)!: change the bridge`,
and `docs: clarify deployment`. The description must be nonempty and the title
must stay on one line. Release Please's generated `chore(main): release` title
is accepted. The PR title check reruns when a title is edited.

Use the validated title as the squash commit title when squash-merging. A title
check does not validate every constituent commit or change GitHub's generated
`Merge pull request ...` commit heading; retain Conventional Commit messages
when using other merge methods. Types such as `docs` and `ci` satisfy the title
format without necessarily requesting a new artifact release.

## The `v1` maintenance branch

`v1` maintains the server for retail v1.0. It started from the gameplay 0.21.0
release; `main` continues with retail 2.12 as version 1.0.0 and later. (The `v1`
in the branch name and image tags is the game version, not a server version.)

**What goes on `v1`:** fixes for retail v1.0, and changes its own CI needs.
Features, 2.12 work, the portal and the Helm chart go to `main`, which releases
the portal and the chart for both game versions. A portal or chart change on
`v1` is checked but never released.

**A fix both lines need** goes to `main` first. Then carry the squashed commit
over in its own pull request with base `v1`:

```sh
git fetch origin
git switch -c fix/NAME-v1 origin/v1
git cherry-pick -x COMMIT_ON_MAIN
```

Keep its Conventional Commit title and name the original pull request in the
body. Leave out changes to version files, changelogs and
`.release-please-manifest.json`, and any `Release-As` footer. When live v1.0
players cannot wait, fix `v1` first and open the pull request for `main` the
same day. A fix only v1.0 needs goes to `v1` alone. Never merge one branch into
the other: each has its own workflows, versions and changelogs.

**A release** works as on `main`: Release Please keeps one pull request,
`chore(v1): release patches`, and the maintainer alone reviews and merges it.
Every commit type bumps only the patch number (gameplay 0.21.x, Medius 0.16.x),
and `.github/scripts/check-v1-versions.sh` stops the release run on any other
version. Nothing deploys by itself. See [docs/releasing.md](docs/releasing.md#the-v1-branch)
for tags, image aliases and caches.

## License

New original project contributions are made under the root MIT license. Third-party
code keeps its own attribution and terms. No contribution may grant rights in
game resources that its author does not own.
