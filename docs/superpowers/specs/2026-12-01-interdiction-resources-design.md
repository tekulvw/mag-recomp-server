# Interdiction resource preparation

The connected infantry/post/ticket runtime needs reproducible external data before
a real-map test. This work reads the retained 2.12 settings, control script and
DLC level archives without executing their code. Original inputs and generated
catalogs stay outside the public checkout.

## Approach

Extending the older spawn/objective builders would silently inherit their v1
artifact pins and allocation assumptions. Manually transcribing the private
survey would leave no reproducible preparation path. The implementation choice
is a separate Interdiction projector that reuses the existing bounded property,
archive and trigger readers.

Preparation has two explicit stages. Authored extraction produces a private
inventory with no native indices. Configuration projection requires a matching
2.12 native initial-binding receipt, including the complete five-objective pool
inventory and source witnesses. Its complete receipt digest must match an
immutable qualification pin in the source. Those pins admit only receipts from
the private native class/factory/traversal reconstruction; caller-selected ELF
witness bytes alone cannot establish the mapping. Original receipt contents
stay private. A new map or changed source needs a reviewed pin update. It refuses
missing, duplicate, unapproved or foreign bindings. Static source qualification remains distinct from runtime observation.

The runtime configuration carries three capture posts, exact authored trigger
boxes and action times, and the observed opposing-team bleed rules. Clock ties
and interval restart policy remain explicit operator inputs; neither receives an
implicit native-behavior claim. The two mortar objectives remain in the binding
inventory without being advertised as implemented gameplay.

Spawn preparation, if supported by the same source evidence, retains all 32
locations and the sparse squad addresses. An explicit infantry-only policy may
select each squad's authored Basic alternate; it never relabels an APC insertion
as an ordinary on-foot spawn. Final snapped heights and collision/navigation
qualification remain separate evidence.

## Constraints and verification

- Keep protocol 1793 opt-in and the existing engine configuration schema.
- Pin the supported original settings/script/archive identities; preserve source
  hashes in generated resources and private receipts.
- No scratch runner, inherited harness, sampler, loopback or native game run.
- No server, account, deployment, route or release changes in this source phase.
- Match finite f32 geometry, positive trigger extents capped at1000m and finite
  distance envelopes; compare deterministic outputs with bounded regular-file reads.
- Use invented fixtures to test resource joins, policy requirements, geometry,
  malformed input, output privacy and deterministic reproduction.
- Run the projector against all three retained maps privately. A missing native
  allocation proof must produce an authored inventory and a clear refusal to
  produce a runtime-ready configuration, rather than guessed pool indices.

The user has delegated routine implementation choices and resumed server work;
these choices implement the existing Interdiction scope without another proposal
approval gate.
