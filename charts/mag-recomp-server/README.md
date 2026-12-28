# MAG server Helm chart

This chart deploys the source server with operator-supplied private runtime catalogs and stable keys. Kubernetes 1.27 or newer, an amd64 worker, application images, a mixed TCP/UDP LoadBalancer controller, and private runtime inputs are prerequisites. The chart contains no game data, accounts, credentials, certificates, or private addresses. It does not run a game client or deploy anything during packaging.

Chart `version` and application image tags have separate release lifecycles. The retail defaults in this source target the paired **gameplay 0.2.0 and chart 0.2.0 feature release**: `ghcr.io/tekulvw/mag-recomp-server-game:0.2.0` with Medius independently pinned to `ghcr.io/tekulvw/mag-recomp-server-medius:0.1.0`. Both the gameplay image and chart feature release must be published before deploying these defaults; the source change alone does not make those artifacts available. Earlier official gameplay 0.1.0/0.1.1 images lack the required `--application-id` CLI, so rendering a retail profile with those tag pins fails with a compatibility error.

Set `images.medius.tag` and `images.gameplay.tag` explicitly when selecting other application releases. An optional `images.gameplay.digest: sha256:...` selects an immutable image instead of its tag. Custom repositories and digest pins are accepted without inferring their feature support from an unrelated tag; the operator must verify that the selected image implements this runtime contract. Neither chart `appVersion` nor its release number automatically selects application images. The current source supports a captured development authentication profile. This chart explicitly enables that profile for Medius and MAPS; it is a development server deployment, and does not implement a production identity provider.

## Runtime layout

| Component | Placement | Network | Persistent state |
| --- | --- | --- | --- |
| Gameplay | One Pod, or one Pod per entry in `gameplayWorkers` | Private ClusterIP TCP 31000 per Pod | None; read-only catalogs |
| Main Medius + local DME | One container in the Medius Pod | TCP 10475 auth, 10478 lobby, 10477 proxy, external 10473 to container 10073; UDP 10474 (or `network.udpPortRange`) | Account PVC read/write |
| MAPS | Second container in the same Medius Pod, same image | TCP `network.mapsPort` (retail default 10073) to auth 10471, 10472 lobby, 10476 proxy | Same account PVC read-only |
| Optional DNS | Separate Pod, disabled by default | TCP/UDP 53 to container port 1053 | None |

Medius and MAPS have separate `/config/main` and `/config/maps` directories in a writable `emptyDir`, with separate listener ports. The main role enables MAS, account login, character data and local DME. MAPS enables the plugin adapter and reads the same character store. Both load the same stable operator-supplied RSA keys. The source server's `MAG_ADVERTISE_IPV4`, `MAG_AUTH_DNS`, `MAG_AUTH_PORT`, `MAG_LOBBY_PORT` and `MAG_GAME_TCP_PORT` environment settings are provided by the chart. DME binds internally on TCP 10073 and UDP 10474; the Service maps the external TCP port.

The integrated DME gives each connected human their own UDP port: the lowest free port from 10474 upward, shared across every world and released on disconnect. The start is fixed at 10474. The chart forwards only UDP 10474 by default. Set `network.udpPortRange.end` (start stays 10474, at most 256 ports) to cover the most humans connected at once across all worlds; the chart adds each port to the Medius Service and container as `game-udp-<port>`, so the Service needs no manual patching. For example, `{start: 10474, end: 10505}` forwards 32 ports. The chart also passes the range end to Medius as `MAG_DME_UDP_PORT_END`, and Medius admits at most one human per forwarded port across all worlds: with every port in use, queued players keep waiting (a party waits until every member has a port) and the DME never hands out a port past the range. The default range therefore admits one human at a time. `network.dmeHumanCapacity` (`MAG_DME_HUMAN_CAPACITY`) can lower that cap below the range size; it cannot exceed it. Behind port translation, `network.udpAdvertisedBase` (`MAG_GAME_UDP_BASE_PORT`, default unset) moves only the ports clients are told: the human bound to 10474 + n is told the base + n, so the router must forward each advertised port to its bound one; the Service and container ports stay at 10474 upward. The base plus the range must stay within 65535. See [DME port capacity](../../docs/configured-world-registry.md#dme-port-capacity). When the admin API is enabled with its port inside that range, its NetworkPolicy keeps UDP open on that port; only TCP is restricted. The advertised address must be reachable by the client and match the LoadBalancer address or the address actually routed to it.

The supported deployment is one Medius Pod and either one gameplay Pod or the configured gameplay workers below, each using `Recreate` updates. `replicaCount` values other than one are rejected. Horizontal scaling and rolling overlap would need additional coordination for session state, listeners and the account writer.

## Supply private inputs

Create an existing Kubernetes Secret in the release namespace using your private secret manager or an operator-only file. Set `runtime.existingSecret` to its name. Its required keys are `scert-mas-certificate.bin`, `scert-mls-certificate.bin`, and `medius-keys.json`. The MAS binary SCERT template must be at least 468 bytes, with its 64-byte RSA modulus field starting at offset 0x194; the MLS template must be nonempty. Both SCERT certificate templates must be compatible with the selected client and stable RSA keys; supply them privately from your existing runtime setup. The `medius-keys.json` key must hold a JSON object containing exactly `MPSKey` and `DefaultKey`; each has `n`, `e`, and `d` positive decimal strings matching the source `RsaKeyPairConverter`. Use your existing compatible stable key material. Do not put its content in Helm values, Git, chart artifacts, command-line literals, or a runtime-data bundle. The chart neither generates keys nor relies on ephemeral per-process development keys.

A Python init container merges these keys into public role settings, writes mode-0600 `medius.json` files in the writable configuration volume, and optionally copies the Secret's `db.config.json` into both role directories. The applications receive `HORIZON_SCERT_MAS_CERTIFICATE_PATH=/runtime-secrets/scert-mas-certificate.bin` and `HORIZON_SCERT_MLS_CERTIFICATE_PATH=/runtime-secrets/scert-mls-certificate.bin`. The complete Secret is mounted read-only at `/runtime-secrets` in both applications, so any separately supplied certificate files remain external. This chart does not create a TLS/SVO listener; DNS changes do not supply HTTPS certificates. When using an external database configuration, ensure its persistence and access policy separately. `simulated.db` is transient configuration-volume state; the MAG character/account store is the persistent `/accounts/characters.json` file.

By default, `accounts.existingClaim` is empty and the chart creates a retained `ReadWriteOnce` account PVC. Set `accounts.storageClass` to an appropriate block CSI class for your cluster; leaving it empty selects the cluster default. A private homelab using Synology block CSI can use its local `synostorage` class in private values. This chart does not install a storage driver or use host paths. Alternatively set `accounts.existingClaim` to an existing claim. Provision or migrate existing account files privately, retain their ownership, and allow UID/GID 10001 to read and write the main account store. MAPS mounts that claim read-only within the same Pod, avoiding an additional RWO attachment. Back up the account PVC separately; `helm.sh/resource-policy: keep` retains a chart-created claim on uninstall but is not a backup.

For catalogs, the default `data.mode: existingClaim` references the placeholder claim `mag-runtime-data`. This is a reference to operator-provisioned storage, not a fake chart-created data claim. Both application Pods mount it read-only at `/data`. Use RWX storage for Pods on different nodes, or enforce co-location with private scheduling values if the storage and driver support that access pattern. An RWO claim alone does not make independent Pods portable across nodes.

The recommended mode for RustFS or S3 is `data.mode: s3`. Each Pod downloads and verifies the same immutable bundle into its own `emptyDir`; accounts remain on their separate PVC. For example, a private values file can contain:

```yaml
network:
  advertisedIPv4: 203.0.113.10 # Documentation address: replace privately.
  authDns: auth.example.invalid
runtime:
  existingSecret: mag-runtime-keys
accounts:
  existingClaim: mag-accounts
data:
  mode: s3
  s3:
    endpoint: https://objects.example.invalid
    region: us-east-1
    bucket: private-runtime
    key: bundles/catalogs-v1.tar.gz
    versionId: "" # Set if your object store provides immutable version IDs.
    sha256: REPLACE_WITH_THE_64_CHARACTER_ARCHIVE_SHA256
    existingSecret: mag-object-store
    forcePathStyle: true
```

The object-store Secret uses `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`, with optional `AWS_SESSION_TOKEN`. Credentials are visible only to the AWS CLI download init container through `envFrom`. Give them read access to the selected object, use HTTPS with a trusted certificate, and provide a custom trusted-CA AWS CLI image if your endpoint requires a private CA. No credentials are accepted as chart values. `endpoint` may be empty for AWS S3. The init container writes an AWS configuration file to a private writable scratch volume and selects path-style requests for RustFS when `forcePathStyle` is true. Object keys, region, endpoint and version are passed through environment variables rather than shell interpolation.

The verification init container runs the bundled public `data_bundle.py` with `unpack --archive /download/bundle.tar.gz --sha256 ... --output-dir /catalogs`. It verifies the archive checksum and per-file manifest, rejects unsafe members, then makes extracted files read-only. SHA-256 is mandatory even when a version ID is supplied. Use a fresh object key and checksum for every data update; do not overwrite a pinned release. See [private bundle preparation](../../docs/data-bundles.md) for the explicit input selection and packaging commands. The default verifier limits are 512 MiB per file, 2 GiB total/archive, and 4096 files; its 1 GiB memory limit is configurable through `resources.init` and must accommodate parsed JSON, not just compressed archive size. `data.emptyDirSizeLimit` bounds each archive and extracted-data volume separately; account for both when sizing node ephemeral storage. A completed data init container is not a live synchronizer. Failed verification prevents the application from starting.

The default runtime is retail application **20231**, protocol **1740**, with Suppression game type **3**. The `data.files` table selects private paths relative to `/data`. The chart launches gameplay with `--application-id 20231` and all nine explicit absolute inputs:

| Values key under `data.files` | Gameplay flag | Default private filename |
| --- | --- | --- |
| `items` | `--item-catalog` | `retail-items.json` |
| `spawns` | `--spawn-catalog` | `retail-sver-sup-spawns.json` |
| `wireProfiles` | `--wire-profiles` | `wire-profiles.json` |
| `characterBlastRules` | `--character-blast-rules` | `character-blast-rules.json` |
| `bootstrapLoadouts` | `--bootstrap-loadouts` | `retail-all-factions-bootstrap-loadouts.json` |
| `retailCombatMetadata` | `--retail-combat-metadata` | `retail-combat.json` |
| `retailArmory` | `--retail-armory-catalog` | `retail-armory.json` |
| `skills` | `--skill-catalog` | `retail-skills.json` |
| `fallDamageRules` | `--fall-damage-rules` | `retail-falling-damage.json` |

These are external files, not files packaged with the chart or application image. Their names alone establish no source provenance. Supply a qualified retail spawn catalog for the selected map with `has_bunkers: false` and, for the supported Suppression entry policy, `has_objectives: false`. Retail structure and bunker authority remains unsupported: the chart adds no structure, bunker or bunker-exit inputs and rejects those flags in retail extra arguments. Falling damage uses the required retail rules. See [the explicit retail startup contract](../../docs/retail-runtime.md) for offline `--validate-catalogs` checks, exact-item hash links, feature limits and the distinction between schema/profile validation and client acceptance.

Medius consumes `data.files.retailArmory` through `MAG_RETAIL_ARMORY_CATALOG` and **`data.files.retailSkills` through `MAG_RETAIL_SKILL_CATALOG`** in both main Medius and MAPS. The latter defaults to `retail-skill-purchases.json`, a purchase-tier/cost projection. Gameplay's `data.files.skills` defaults to the different raw modifier input `retail-skills.json`; do not interchange those files. Retail Medius configuration omits the prototype item, loadout-default, skill and development-progression paths entirely, so an otherwise unused prototype file is not needed to start the retail profile.

`data.files.trainingCompletion` and `data.files.progression` are optional for either application and default empty. A nonempty value is mounted through `MAG_TRAINING_COMPLETION_CATALOG` or `MAG_PROGRESSION_CATALOG` in both main Medius and MAPS; retain these values when migrating a runtime that already uses them. For example, a qualified retail progression input can supply both roles:

```yaml
data:
  files:
    trainingCompletion: retail-progression.json
    progression: retail-progression.json
```

Empty values omit the respective environment variable and leave that feature disabled; the chart does not substitute an embedded policy. These inputs must match the selected application and the loader's schema. They are separate from legacy `data.files.developmentProgression`, which is never referenced in the retail configuration.

Two optional operator levels build on these catalogs and are set as `MAG_STARTING_LEVEL` and `MAG_TRAINING_LEVEL` in both main Medius and MAPS. `runtime.startingLevel` makes new characters start at that level as if earned: the level's XP threshold and the skill points of every gained level. `runtime.trainingLevel` raises a character that completes Training to at least that level the same way, after the Training XP bonus; a character already at or above it keeps the bonus alone, and a repeated completion awards nothing. It applies only to new completions, not to characters that completed Training before it was set. Each needs `data.files.progression` (and `runtime.trainingLevel` also `data.files.trainingCompletion`) and a level within the catalog; otherwise Medius refuses to start, naming the variable. Both default to `null`, which keeps the catalog behaviour.

`runtime.respecPointsFloor` (0 to 4294967295) sets `MAG_RESPEC_POINTS_FLOOR` in both main Medius and MAPS: every character has at least that many respec points whenever its record is built, so a respec's spend is topped back up, and a higher stored balance is kept. It is applied on read and rewrites no row. The default `null` leaves balances as stored. See `docs/skill-respec.md`.

`runtime.respecFeeCap` (0 to 4294967295) sets `MAG_RESPEC_FEE_CAP` in both main Medius and MAPS: no respec costs more than that, whatever the character's respec count, and the client is shown the capped fee. With `respecPointsFloor` at the same value, players can respec without limit. `0` makes respecs free. The default `null` charges the authored, rising fees.

`runtime.rewardLedgerOpenMatchTtlHours` (1 to 720) sets `MAG_REWARD_LEDGER_OPEN_MATCH_TTL_HOURS` in both main Medius and MAPS. It is the number of hours an open match reward row may go without a reward before the character store may compact it. Such rows are left open when a player leaves early or a match, world or worker goes away. The default `null` keeps Medius's 24 hours. See "Reward ledger bounds" in `horizon/README.md`.

`characterStore.backend: postgres` keeps characters, reward receipts and match progress in PostgreSQL instead of `/accounts/characters.json` (see "PostgreSQL character store" in `horizon/README.md`). It needs `characterStore.postgres.existingSecret`, an existing Secret with `host`, `port`, `dbname`, `user` and `password` keys, such as the `<cluster>-app` Secret CloudNativePG creates. Only those keys are mounted read-only at `/character-db` in main Medius and MAPS; MAPS connects read-only. `characterStore.postgres.caSecret` optionally names a Secret with the server CA as `ca.crt` (CloudNativePG's `<cluster>-ca`); only `ca.crt` is mounted, never the CA key, and the server certificate is then verified. `characterStore.postgres.ledgerRetentionDays` (1 to 90) sets `MAG_REWARD_LEDGER_RETENTION_DAYS`. Setting `existingSecret` while `backend` stays `json` stages the database for `mag-admin character-store import`: the settings are mounted, but the JSON store stays in use. The default (`backend: json`, no Secret) renders exactly what earlier chart versions rendered. The `/accounts` volume stays mounted in both modes for session markers and the JSON rollback file. Move a JSON store across with `mag-admin character-store import` before switching (docs/admin-cli.md).

Additional collision or other optional gameplay inputs can be supplied as the string array `data.gameplayExtraArgs`, using `/data/...` paths. The chart rejects overrides of its managed application ID, listener, event log and catalog flags, including `--flag=value` variants. It also rejects `--validate-catalogs` in the service launcher; run validation separately before deploying. Optional flags remain subject to the selected application's source checks.

To use a legacy prototype deployment explicitly, select application 20230, its matching protocol/game type and its own filenames. The legacy launcher keeps the original four catalog arguments and omits the new `--application-id` flag, so official gameplay 0.1.0/0.1.1 remains usable for that branch. The following is a legacy example, not a retail input fallback:

```yaml
runtime:
  applicationId: 20230
  protocolVersion: 1725
  gameType: 2
images:
  gameplay:
    tag: "0.1.0"
data:
  files:
    items: items.json
    spawns: spawns.json
    wireProfiles: wire-profiles.json
    skills: skills.json
    loadoutDefaults: loadout-defaults.json
    developmentProgression: development-progression.json
    trainingCompletion: training-completion.json
    progression: progression.json
```

Legacy-specific optional inputs can still be passed through `data.gameplayExtraArgs` when its chart-managed flags are not overridden. Both profiles require compatible source data and a separately authorized deployment; changing the profile does not migrate accounts.

Catalog mounts are read-only in application containers. Logs and temporary files use writable `emptyDir` volumes. Gameplay refuses events it cannot record, so a full event log stops the game server. Set `logs.rotation.segmentBytes` (at least 65536) to split the event log, and tick telemetry when enabled, into numbered segments at record boundaries, and `logs.rotation.retentionSeconds` to delete closed segments older than that. Retention bounds disk use by age only, and the kubelet evicts a Pod whose log volume passes `logs.sizeLimit`, which ends its match. Set `logs.rotation.maxTotalBytes` as well to bound it by size, as a last resort: only when the next record would take the event log and tick telemetry together past it, closed segments are deleted, oldest first, and each deletion is a `log_removed_by_size_cap` line with the file and its size in the container's log. The segments being written are never deleted. It must be at least twice `segmentBytes`, and at least two segments below `logs.sizeLimit`, which leaves room for what the file system allocates ahead of the segments being written (with 32 MiB segments: 2080374784 for `2Gi`, 1006632960 for `1Gi`, 469762048 for `512Mi`). Rotation needs a gameplay image that supports `--log-segment-bytes`, and the size bound one that supports `--log-max-total-bytes`; both are off by default. Gameplay creates a unique event-log directory `/logs/run.*` on each container start because the server rejects reuse of an existing event-log path. The directories of earlier runs survive a container restart. With `maxTotalBytes` their files count towards it and are deleted before any segment of the current run, oldest first, so the end of the previous run stays readable until its room is needed; without it nothing removes them. The applications run as UID/GID 10001, drop Linux capabilities, use the runtime-default seccomp profile, and do not receive a service-account token. Application root filesystems remain writable for compatibility with Horizon's startup writes. The optional DNS image uses a read-only root filesystem and adds only the `NET_BIND_SERVICE` capability to its otherwise empty capability set, because the upstream image marks its binary with that file capability and cannot execute with it removed from the bounding set. It still runs without privilege escalation on port 1053.

## Configured gameplay workers

`gameplayWorkers` runs 2 to 16 gameplay workers behind one Medius [configured world registry](../../docs/configured-world-registry.md), for example one worker per mode. Leave it empty (the default) for the single gameplay Deployment; the chart then renders exactly as before. Each entry gets its own Deployment and ClusterIP Service `<release>-mag-recomp-server-gameplay-<name>` on bridge port 31000, its own S3 data bundle unpacked into its own `emptyDir`, and `--worker-id <id> --match-profiles /data/<matchProfiles>`. It needs retail application 20231, gameplay images that support `--worker-id` and `--match-profiles`, and a Medius image that supports the registry's `$MAG_ADVERTISE_IPV4` client address (newer than Medius 0.7.1). The default `images` pins predate the registry, so set both explicitly.

```yaml
network:
  udpPortRange: {start: 10474, end: 10505}
data:
  mode: s3 # Medius keeps its own bundle for progression, skills and armory.
  s3:
    endpoint: https://objects.example.invalid
    bucket: private-runtime
    key: medius/catalogs-v1.tar.gz
    sha256: REPLACE_WITH_THE_MEDIUS_BUNDLE_SHA256
    existingSecret: mag-object-store
gameplayWorkers:
  - id: sabotage
    matchProfiles: sabotage/match-profiles.json
    data:
      s3: {key: workers/sabotage-v1.tar.gz, sha256: REPLACE_WITH_ITS_SHA256}
  - id: acquisition
    matchProfiles: acquisition/match-profiles.json
    data:
      s3: {key: workers/acquisition-v1.tar.gz, sha256: REPLACE_WITH_ITS_SHA256}
    maximumPlayers: 16
  - id: domination
    matchProfiles: domination/match-profiles.json
    data:
      s3: {key: workers/domination-v1.tar.gz, sha256: REPLACE_WITH_ITS_SHA256}
      files: {spawns: domination/spawns.json} # Overrides data.files for this bundle only.
    navigation:
      s3: {key: navigation/domination-v1.tar.gz, sha256: REPLACE_WITH_ITS_SHA256}
      emptyDirSizeLimit: 4Gi
    emptyDirSizeLimit: 12Gi
    resources: {requests: {cpu: "2", memory: 2Gi}, limits: {memory: 4Gi}}
```

A worker bundle needs its own `key` and `sha256`. Its endpoint, region, bucket, Secret and `forcePathStyle` default to `data.s3`, and its `versionId` never inherits. Gameplay file names default to `data.files`; a worker's `data.files` overrides them for its bundle. `data.gameplayExtraArgs` is not used; put a worker's optional flags, such as `--party-reservations`, in its `extraArgs`, which reject the chart-managed flags including `--worker-id` and `--match-profiles`. The optional `navigation` bundle is fetched and verified the same way into its own `emptyDir` (size `navigation.emptyDirSizeLimit`, default `data.emptyDirSizeLimit`) and mounted read-only at `navigation.mountPath` (default `/navigation`), where the worker's match profiles can name it by absolute path. `resources`, `nodeSelector`, `tolerations`, `affinity` and `emptyDirSizeLimit` default to the top-level values. `name` changes only the resource suffix; `id` stays the worker identity.

The chart renders the registry into the ConfigMap `<release>-mag-recomp-server-world-registry`, mounts it read-only into the main Medius container and sets `MAG_WORLD_REGISTRY` with `MAG_LOCAL_DME=1`. Each worker row takes `minimumPlayers` (default 2), `maximumPlayers` (default `runtime.maximumPlayers`), `minimumPlayersPerTeam` (default `[1, 1]`) and `draining` (default false); Medius applies its own floors to these values. A row's `maximumPlayers` is the largest world that worker may form, up to 256. Up to 64 it is also the worker's human limit, as before. Set it to 128 or 256 for a worker whose profiles have that many Characters (Acquisition 128, Domination 256): Medius offers those profiles only on a row that large, and admits at most 32 humans per world and 16 per side there, with bots in every other seat; the DME port budget (`network.udpPortRange`) still caps humans across all worlds. `runtime.maximumPlayers` stays at most 64. Such worlds also need the opt-in worker flags `--coalesce-character-replication` and `--per-recipient-reply-budget` in the worker's `extraArgs`; deploy a Horizon that accepts `reply_budget_per_recipient_v1` first (see [docs/bridge-reply-budget.md](../../docs/bridge-reply-budget.md) and [docs/faction-matchmaking.md](../../docs/faction-matchmaking.md#world-size-and-human-capacity)). `worldRegistry.partyInviteSeconds` enables private parties. The registry's `client_address` is the literal `$MAG_ADVERTISE_IPV4`, which Medius replaces with its `MAG_ADVERTISE_IPV4` environment value, so a process that keeps that variable current on the Medius Deployment also keeps the registry current.

Medius adopts a worker that restarts on its own, or that was unreachable when Medius started, for that world only: the old process's players return to the menu, its unconfirmed rewards are logged as lost and the world reopens once the new process answers with the same profile matrix, while the other worlds continue (see [docs/configured-world-registry.md](../../docs/configured-world-registry.md#worker-restart-adoption)). `worldRegistry.workerRestartAdoption` sets `enabled` (default true), `maxAdoptions` (default 3) and `windowSeconds` (default 600) per world; `enabled: false` restores the previous behaviour, where that world stays unavailable until Medius restarts. An upgrade can change a worker's profile matrix, which adoption refuses, so the chart still couples the rollouts:

- The Medius Pod carries a checksum of every rendered worker Deployment, so any change that restarts a worker also restarts Medius. A change to a worker's registry row other than `draining` restarts Medius alone.
- `draining` is excluded from those checksums. Kubernetes updates the mounted registry file in place (typically within a minute) and Medius reloads drain flags each second without restarting.
- The `wait-for-workers` init container holds Medius until every worker Service accepts a TCP connection, for up to `worldRegistry.workerWaitSeconds` (default 300; 0 disables it). It opens and closes one connection per worker, which the worker logs as an incomplete request. After the limit Medius starts with the workers it can reach.

`gameplayShutdown.drainSeconds` and `receiptFlushSeconds` (default `null`) set how long a gameplay Pod drains on `SIGTERM` and its `terminationGracePeriodSeconds`; see [docs/worker-shutdown.md](../../docs/worker-shutdown.md), which also describes draining a world before restarting it.

A worker restart outside Helm (a crash, OOM kill, eviction or node drain) is adopted without restarting Medius. Medius logs `Configured worker adopted`, or why it refused (`Configured worker adoption refused`, `Configured worker adoption cap reached`); only then restart Medius, for example with `kubectl rollout restart deployment/<release>-mag-recomp-server-medius`, which disconnects every world, so drain first when there is time. A crashed worker's unsent rewards are not recovered; the ones it had reported are logged as lost.

## Optional portal game tickets

`portalTickets.mode: required` makes MAPS and MAS accept only portal game tickets instead of the development player name. Set `portalTickets.audience` to the host name players connect to and `portalTickets.keys` to key ID to base64 SubjectPublicKeyInfo entries from the portal's `GET /api/v1/ticket-keys`; they are public keys. The chart then sets `MAG_PORTAL_TICKETS`, `MAG_PORTAL_TICKET_AUDIENCE` and `MAG_PORTAL_TICKET_KEYS` in both Medius containers, and refuses to render `required` without an audience and a key. The default `"off"` (quote it; bare `off` is a YAML boolean) sets nothing. See [docs/portal-ticket.md](../../docs/portal-ticket.md#medius-verification-operators) for rollout and rotation.

```yaml
portalTickets:
  mode: required
  audience: play.example.test
  keys:
    "1": <base64 SPKI from /api/v1/ticket-keys>
```

## Optional internal admin API

`adminApi.enabled: true` starts the authenticated character-maintenance API (see [docs/admin-cli.md](../../docs/admin-cli.md#admin-api)) in the main `medius` container only; MAPS never gets it. Create a Secret yourself holding a random secret of at least 32 bytes under `adminApi.secretKey` (default `admin-api-secret`), give the calling portal the same value, and name the Secret in `adminApi.existingSecret`. The chart mounts it read-only, sets `MAG_ADMIN_API_LISTEN=0.0.0.0:<port>` and `MAG_ADMIN_API_SECRET_FILE`, and adds a ClusterIP Service `<release>-mag-recomp-server-admin-api` exposing only `adminApi.port` (default 10490). A NetworkPolicy admits that port only from pods in namespaces matching `adminApi.allowedNamespaceSelector`, which is required. Because the policy selects the medius pods, it also opens every other TCP and UDP port to all sources as two port ranges per protocol around the admin port, so player traffic is unchanged on clusters that enforce NetworkPolicy, including game ports added to the Service outside this chart. Those ranges use NetworkPolicy `endPort`, which needs Kubernetes 1.25 or later and a CNI that implements it (Calico and Cilium do); on a CNI without `endPort` support, do not enable the admin API. The secret is read at startup; bump `runtime.revision` after rotating it. Never route the Service through a Gateway, Ingress or LoadBalancer.

```sh
kubectl create secret generic mag-admin-api -n <namespace> \
  --from-literal=admin-api-secret="$(openssl rand -hex 32)"
```

```yaml
adminApi:
  enabled: true
  existingSecret: mag-admin-api
  allowedNamespaceSelector:
    matchLabels:
      kubernetes.io/metadata.name: mag-portal
```

## Optional metrics

`metrics.enabled: true` serves Prometheus metrics (see [docs/metrics.md](../../docs/metrics.md)) at `GET /metrics` on `metrics.port` (default 9464) of every gameplay Pod and of the main `medius` container; MAPS never serves them. The chart sets `MAG_METRICS_LISTEN` and names the container port `metrics`; images that predate metrics ignore the variable. It adds no Service: scrape the Pods, for example with a `PodMonitor` selecting `app.kubernetes.io/name: mag-recomp-server` and the port `metrics`. The endpoint has no authentication and carries counts only, never a player name; keep it inside the cluster. Turning it on or changing the port restarts Medius and every worker.

## Optional forwarding DNS

Set `dns.enabled: true`, `dns.answerIPv4` to the reachable server address, and `dns.hostnames` to the exact original game hostnames observed for the client build. Retained retail client evidence identifies `mag.ps3.online.scea.com` as the original MAPS hostname; the prototype uses numeric addresses and cannot be redirected by DNS alone. The default hostname list stays empty so enabling DNS always requires an explicit choice. The observed original retail settings use TCP 10073 and UDP 10072 for that bootstrap endpoint. The example below overrides only the retail MAPS hostname and maps its TCP bootstrap port to the chart MAPS listener. Supply a separately verified compatible retail runtime profile and matching private catalogs; this snippet does not select a protocol version:

```yaml
network:
  mapsPort: 10073
dns:
  enabled: true
  answerIPv4: 203.0.113.10
  hostnames:
    - mag.ps3.online.scea.com
  upstreams:
    - /etc/resolv.conf
  service:
    type: LoadBalancer
    loadBalancerSourceRanges:
      - 203.0.113.0/24 # Replace privately with your LAN or VPN client CIDRs.
```

The pinned CoreDNS 1.12.4 Deployment listens without privileges on port 1053; its Service exposes both UDP and TCP 53. Exact host entries return the configured IPv4. Unrelated questions fall through to the configured upstream resolver, with no reverse records generated. This is a forwarding resolver with selected host overrides; it does not configure delegated authoritative zones or change public DNS. The CoreDNS header plugin clears the AA bit and sets RA on responses, including local host overrides. The cache plugin is omitted because its cached response path can bypass those header changes in the selected release. A/AAAA/PTR behavior follows the [CoreDNS hosts plugin](https://coredns.io/plugins/hosts/); unsupported or unmatched records follow its fallthrough behavior. The configuration uses `/dev/null` for the hosts file to avoid also serving the container's `/etc/hosts`. [CoreDNS 1.12.4 release details](https://github.com/coredns/coredns/releases/tag/v1.12.4) describe the selected release.

Configure the console's DNS resolver, your LAN/VPN DHCP configuration, or a router's conditional forwarding to use the DNS Service's reachable address. An in-cluster `ClusterIP` DNS Service is available by setting `dns.service.type: ClusterIP`; clients outside the cluster then need a separately managed reachable forwarder. Avoid an upstream that points back to this DNS Service, which would create a forwarding loop. The chart requires nonempty `dns.service.loadBalancerSourceRanges` for a DNS LoadBalancer; restrict it to your LAN/VPN and ensure your LoadBalancer honors those ranges. Do not expose it as an unrestricted Internet resolver.

The chart implements this original MAPS TCP bootstrap mapping. It does not invent a MAPS UDP target for the observed original UDP10072 setting: the chart's UDP10474 listener belongs to local DME gameplay, a different service. DNS changes a hostname's address, not a URL scheme, port or path, and does not make an original HTTPS certificate valid for a new endpoint. Set `network.mapsPort` to the port in the original MAPS client endpoint when using a DNS-only redirect; the Service translates it to MAPS container port 10471. This external port must not overlap the other exposed TCP listeners. Other original endpoint port differences require a compatible Service or separately managed port mapping; a hostname override cannot translate ports. The game server still needs the compatible services and private TLS setup for whichever endpoints the client uses. The DNS Service can have its own `dns.service.loadBalancerIP` and controller-specific annotations. Sharing the game LoadBalancer address is controller-specific and requires matching private annotations; it is not assumed by the chart.

## Render, package and update

Required operator values intentionally have no working public defaults: provide a reachable `network.advertisedIPv4`, `network.authDns`, and `runtime.existingSecret` before linting or installing. The checked-in `ci-values.yaml` contains only reserved example addresses and external resource names for offline validation; it does not create the referenced Secret, catalogs or LoadBalancer.

```sh
helm lint charts/mag-recomp-server -f charts/mag-recomp-server/ci-values.yaml
helm template mag charts/mag-recomp-server -f charts/mag-recomp-server/ci-values.yaml
helm package charts/mag-recomp-server --destination /tmp/mag-chart-packages
python3 -m unittest discover -s tests -p test_helm_chart.py
```

The Python graph tests require PyYAML 6.0.3 and Helm 3.19 or newer. They render local manifests, reject invalid values, inspect role/storage/Secret boundaries and the optional DNS graph, execute the rendered launcher with a harmless argument recorder to verify the retail and legacy CLI contracts, and package into a temporary directory. They do not start the application executable or contact a cluster.

Application startup and readiness probes inspect the exact role port in Linux's
`/proc/net/tcp` and `/proc/net/tcp6` tables for TCP state `0A` (LISTEN). They use
`/bin/sh` and `awk`, which must be available in custom images as they are in the
published application images. Either readable address-family table can satisfy
the check; unavailable tables or an absent listener fail the probe. Probe periods
and startup thresholds are unchanged.

These probes open no client connections. The previous TCP socket probes closed
without sending a gameplay request or SCERT handshake, which produced repeated
incomplete-request and disconnect diagnostics despite healthy listeners. Server
diagnostics for actual client traffic are unchanged. The dedicated DNS Pod keeps
its existing HTTP probes.

A listening socket alone does not prove Pod-IP reachability, engine/bridge health,
client login, complete game behavior, data compatibility, external routing, DNS
propagation or load characteristics. The chart binds application listeners to
wildcard addresses; changing that binding needs separate reachability checks.
Test these properties with private operator inputs when deployment is authorized.

After the paired gameplay 0.2.0 and chart 0.2.0 artifacts have been published and deployment is authorized, use your reviewed private values and the chart's independent version:

```sh
helm upgrade --install mag oci://ghcr.io/tekulvw/charts/mag-recomp-server \
  --version 0.2.0 --namespace mag --create-namespace -f /secure/operator-values.yaml
```

The command is an operator example, not a chart hook. No deployment hooks, account migration jobs or cluster-administration resources are installed. Updating public settings, bundle checksum or the bundled scripts changes the Pod template hash and restarts the affected application Pods. For changes to external Secret contents, bump `runtime.revision`; for existing-claim data replacement, bump `data.revision` after preparing consistent data. Neither external Secret rotation nor existing-claim mutation is detected automatically. Recreate updates cause downtime; ephemeral event logs disappear when their Pod is replaced. Preserve any logs you need privately before an update.

### Optional bot identities

Set `data.files.botNames` to a private JSON member in the verified bundle or data PVC to pass `--bot-names /data/<member>`. Empty keeps synthetic defaults. The gameplay image must contain the external identity loader (0.2.0 does not). See [operator bot identities](../../docs/bot-identities.md) for the schema and startup validation.

## In-game NEWS from the selected images

The Medius image embeds its own release changelog. A `prepare-news` init
container uses the same gameplay image tag or digest as the gameplay
Deployment and copies its bundled changelog into a small `emptyDir`, mounted
read-only by Medius and MAPS. A gameplay image change also rolls those
containers so independently deployed gameplay releases update NEWS. Older
worker images without bundled notes remain supported and supply no gameplay
section. Use immutable version tags or digests; changing the contents behind
an unchanged moving tag does not trigger a rollout.

NEWS contains only the latest Medius and gameplay changelog sections from
those images. Chart changelogs and repository release feeds are never read.
Publishing a release does not change NEWS on existing Pods; the selected
server images must be deployed. A chart-only update with unchanged image
pins retains the same notes and release-date timestamp.
