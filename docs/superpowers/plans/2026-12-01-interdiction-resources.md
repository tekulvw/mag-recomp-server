# Interdiction Resources Implementation Plan

> **For agentic workers:** Use superpowers:executing-plans for each owned task. Steps use checkbox syntax.

**Goal:** Reproduce source-bound Interdiction resources without guessing native identities.

**Architecture:** Separate authored extraction from native-bound runtime projection. Reuse existing archive, property and trigger readers, with a focused Interdiction adapter and explicit replacement policies.

**Tech Stack:** Python 3, existing synthetic unittest fixtures, current Rust catalog validator.

**Spec:** docs/superpowers/specs/2026-12-01-interdiction-resources-design.md

## Global Constraints

- Start at reconciled main/integration baseline 2f97ea3 on codex/v212-interdiction-resources in the existing isolated clone.
- All original/generated map data and native analysis remain private, outside the source checkout.
- The cancelled scratch runtime stays stopped; this phase performs no native game, server, account or deployment action.
- No automatic release actions.

## Review Focus

- Native 2.12 binding receipts must not accept a v1 factory or infer indices from an authored list.
- Post bindings must retain the two unsupported mortar slots in the complete pool inventory.
- An interval/tie policy must be deliberate and source-stamped, not an undocumented default.
- Authored Basic alternates and APC insertions retain their distinct identities.
- Reproduction must not overwrite inputs or write original-derived output into the public tree.

## Task 1: Authored inventory and objective configuration

Files: tools/extraction/project-retail-interdiction.py, tests/test_interdiction_projection.py.

- [x] Add invented rule, post, trigger, binding and policy fixtures; demonstrate failing preparation tests.
- [x] Extract the supported original settings/script/CLV fields and exact source identities, without native indices.
- [x] Project mag_interdiction_config only after complete native/source/policy joins and witness validation.
- [x] Verify malformed fields, missing/foreign bindings, geometry, deterministic output and protected output paths.

## Task 2: Native binding qualification and spawn policy

- [x] Establish the 2.12 objective/SpawnPoint factory and initial allocation order from retained original evidence.
- [x] Record proven facts and remaining unknowns privately; refuse runtime projection where the evidence is incomplete.
- [x] If qualified, add a separate synthetic-tested spawn projection retaining all32 locations and sparse squad IDs, with explicit authored-basic-alternates policy.

## Task 3: Private preparation and publication

- [x] Reproduce inventories for all three original Interdiction maps into private outputs and compare repeat digests.
- [x] Validate any fully qualified configuration with the current offline engine catalog path; do not turn a missing binding proof into a synthetic native claim.
- [x] Run affected checks and the public boundary guard including newly tracked files.
- [ ] Reconcile remote source, commit the focused source change and prepare its integration PR. No release or live rollout follows automatically.

## Verification receipt

- Focused preparation tests:31 pass after review fixes; safe offline Python suite:532 pass. One local listener test excluded to preserve the cancelled runtime path.
- All three authored inventories and objective configurations reproduce byte for byte. Final native objective and spawn receipts for all three maps are source-pinned after independent factory/traversal/index reconstruction. Each production CLI output reproduces exactly.
- Existing Rust CLI accepted invented32-location/16-squad/three-post resources with a nonempty invented floor through --validate-catalogs. This is schema/profile integration only.
- Public tree guard passes with all new files staged; no original-derived catalog or private evidence is published.
- Final read-only review produced three actionable findings; each has a failing regression followed by a passing fix. Both actual CLIs now reject the reproduced arbitrary one-byte witness forgery without creating output.
