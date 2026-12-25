# 2.12 review fixes implementation plan

> **For agentic workers:** Use superpowers:executing-plans for each owned task. Steps use checkbox syntax.

**Goal:** Correct all eight findings reviewed at a911d94 before advancing Interdiction support.

**Architecture:** Preserve the existing Rust gameplay boundary transcoder and C# lobby. Make held packet delivery transactional with valid bridge responses, centralize local-world join intent, and reconnect Escalation to shared contact, damage and reward contracts.

**Tech stack:** Rust 1.99, C#/.NET 10, existing synthetic test harnesses.

**Spec:** The eight findings and reproduced invariants approved in this chat on December 1, 2026; existing docs/escalation-gameplay.md.

## Global constraints

- Work in the isolated review clone on codex/v212-review-fixes; baseline a911d94 with freshly fetched main reconciled at 579c07a.
- Preserve default-off 1793 integration and existing 1740 behavior.
- No game launches, deployment changes or release actions as part of offline implementation.
- Public source contains replacement implementation and invented fixtures only. Private resource evidence stays private.
- Preserve authoritative working trees, indices, services and sessions.

## Review focus

- An exhausted packet budget retains the joining client's preview for retry.
- Successful control replies and failed requests never consume or carry held gameplay.
- Idempotent and rejected reservations retain the live transcoder lifecycle.
- Replacing or cancelling a join invalidates an earlier asynchronous admission across local worlds.
- Losing trigger contact stops human hold actions; ordinary autonomous capture can continue after activation.

## Task 1: Wire lifecycle and budget

Files: gameplay/src/lib.rs, protocol_v212/hold.rs, client_protocol_tests.rs.

- [x] Bring the review probes into maintained test coverage, including budget retry, control/error replies and exact Reserve replay; run red.
- [x] Gate draining on successful message-bearing responses, preserve state on no-op/rejected lifecycle operations, and consume previews only when they fit.
- [x] Run focused lifecycle tests and affected shared-engine checks.

## Task 2: Cross-world admission ownership

Files: horizon/Server.Medius/Medius/MagLocalGameplayWorlds.cs and related admission/tests.

- [x] Add controlled asynchronous checks for switching modes and cancelling during allocation; run red.
- [x] Maintain one current intent across hosts; fence queued and direct in-flight admissions and validate shared DME registration.
- [x] Run local-world, queue, admission and protocol compatibility checks.

## Task 3: Escalation contact, friendly fire and rewards

Files: gameplay/src/events/escalation.rs, escalation_match_flow.rs, character_damage_rules.rs, match_profiles.rs and escalation tests.

- [x] Preserve the review's movement, rules-load, multiplier and reward probes in maintained coverage; run red.
- [x] Revalidate a human holder against the specific objective trigger, support explicit mode-4 damage rules, and award attributed ordinary objective transitions through existing receipt semantics.
- [x] Verify contact loss, correct teammate/enemy multipliers, duplicate-safe rewards, ordinary stats and legacy behavior.

## Task 4: Integrate and verify

- [x] Review all changes together and run the complete gameplay suite plus affected Horizon and Python checks. Local Rust: 2,258 library tests plus CLI/integration/doc tests passed (one ignored); Clippy and formatting passed. Horizon: 38 affected synthetic checks passed; the complete durable-store suite requires Linux CI. The 39 affected Python checks passed.
- [x] Run public-tree guard and inspect the final diff/status. The staged tree passes across 1,725 source files, including every new file; no private inputs are included.
- [ ] Commit focused source changes, reconcile remote ancestry, and prepare a focused public PR into codex/retail-v2.12. Releases remain manual.

## Interdiction follow-on

- [x] Independently inventory retained 2.12 scripts, level metadata, protocol enums and prior evidence.
- [x] Record observed rules, uncertain native semantics and an explicit external-data schema.
- [x] Implement a source-bound vertical slice through the existing mode/profile, objective, score and lobby boundaries with synthetic tests; refuse missing or unsupported runtime resources clearly.

## Final review resolutions

The independent source review identified lifecycle gaps beyond the original eight:
accepted-entry gating; retirement of held packets; Interdiction round reset;
stale queue insertion; claim/replacement atomicity; direct-response requeue
classification; intent retention; configured bleed deadlines; the 128/64 capacity
contract; required collision; and native action/trigger validation. Each received
an observed failing regression and a focused fix before final verification.

The operator-kill methodology audit additionally reproduced a 1793 internal Kill
Self dispatch error. Internal owned events now bypass client protocol decoding;
the outer bridge still translates output once. Production admin authentication,
reservation checks and ordinary death/respawn behavior are retained.

Rulings: Interdiction is an explicit infantry/post/ticket vertical slice. Native
pool bindings, APC insertion, mortar/ability effects and novel mode-specific
awards remain unqualified. Neutral capture and clock ties use documented
replacement policies. Regular connected profiles require explicit map-matching
nonempty collision; invented test worlds supply their own invented floor.
The client session owns launches and input; this server chat owns server
changes and supported server controls. Live acceptance requires an exact-build
ready handoff and preserves any human-controlled session.
