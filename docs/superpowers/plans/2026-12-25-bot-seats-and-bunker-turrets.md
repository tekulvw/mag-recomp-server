# Bot Seats and Bunker Turrets Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Defending bots man bunker turrets in retail 2.12 Domination and Acquisition, sit in real seats, and always give the gun up to a player.

**Architecture:** A bot's seat is stored on `WorldBot` with the seat type players already have (`SeatIdentity`), and one iterator over players and bots answers every "is this seat taken?" check. A bot always leaves or changes seat in its own recorded update, sent before the player's request is planned, so the seat-grant queue from PR #692 puts the player's grant behind it. A list of posts (one per turret) decides who walks there, boards, yields and returns; a separate gunner tick aims and fires, sharing the damage commit with bot rifles.

**Tech Stack:** Rust (`gameplay/`, one crate, edition as in `gameplay/Cargo.toml`), serde_json records, the in-process headless simulation. No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-24-bots-vehicles-turrets-design.md`, step 1 of "Order of work". Planned against `codex/retail-v2.12` at `ca45fa0`. In code, "bunker" is an indexed hospital: object family 13, gun seat 0, passenger seats `1..=passenger_seats`.

## Global Constraints

- Work on a new branch `feat/v212-bot-turrets` from freshly fetched `origin/codex/retail-v2.12`. Nothing from `spike/bot-seats` is merged or copied.
- `MAG_GAMEPLAY_V212_BOT_CREWS` unset: today's behaviour exactly (same packets, same records, same bot decisions). Only `turrets` is built; `escorts`, `apcs`, `rockets` and unknown values refuse start-up.
- Gunners fire only at people on foot, never at vehicles. Seated people, players or bots, cannot be shot.
- The bot is always shown in the seat it holds. (A later driver role is the only one that may differ.)
- An entitled player always wins over a bot. "Entitled" is the server's own grant check, not a copy of it.
- Yield when an entitled player boards, or comes within **5 m on foot**. While such a player is aboard, the bot stays off the gun. For a player on foot it stays off for **10 seconds**, and not again for the same player until they move away, board or start another life.
- Never seat a player and unseat a bot in one update. The bot's update goes first, separately.
- A dismount always works (PR #692); no task may add a reason to refuse one.
- Record before commit: a failed evidence record leaves seats, grants, health and queues unchanged.
- Added cost on the 256-character Domination server: at most 0.5 ms per tick on average and 1 ms at the 99th percentile.
- Tests are synthetic. No game data, private values, real player names or claude.ai links in commits. Game values are named by where the code loads them.
- Shared Mac: `nice -n 15`, `CARGO_BUILD_JOBS=2`, `--test-threads 2`, a private `CARGO_TARGET_DIR` deleted afterwards; its disk is nearly full, so build on another host if one is free.
- Every task ends with `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and the full `cargo test` (all with `--manifest-path gameplay/Cargo.toml`), the named tests, and `python3 tools/check_public_tree.py`. Commit trailer: `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>` and no session links.

"Run `x`" below means `cargo test --manifest-path gameplay/Cargo.toml x -- --test-threads 2`.

## Review Focus

1. Several teammates stand at the bunker at match start (player lives begin seated there): each can take the gun. One who does not want it silences it for as long as they sit in the bunker, and once, for 10 s, on foot beside it. Pinned in Task 6.
2. A player asks for the gun just as the bot goes back to it: the player gets it and is never stuck. Pinned in Task 6.
3. A player's client joins, or returns from the deploy screen, while a bot is at the gun: it is told the right seat, owner and turret inventory. Pinned in Task 4.
4. The match resets or the map changes with bots seated, walking or yielding: no grant, seat or post survives. Pinned in Tasks 5 and 8.
5. The turret is wrecked while its bot is walking, boarding or waiting out a yield: the bot never boards a dead gun and goes back to normal work. Pinned in Task 8.

---

## File Structure

| File (under `gameplay/src/`) | Responsibility |
|---|---|
| `character_seats.rs` (new) | `BotSeat`, `SeatHolder`, `Engine::seat_holders()`: who sits where |
| `bot_seats.rs` (new) | A bot boards, changes seat, leaves, is removed; making room for a player |
| `bot_crews.rs` (new) | Posts, yielding, picking and walking a gunner |
| `bot_gunners.rs` (new) | Target, aim, bursts, turret updates |
| `bot_shots.rs` (new) | The damage, kill and statistics commit shared by rifles and gunners |
| `docs/bot-crews.md` (new) | Behaviour, switch, records, measurements |

Each new source file has a `*_tests.rs` beside it. The merge conflicts to expect are with `fix/v212-kill-box` and `feat/v212-map-border`: `world_tick.rs` (phase list), `protocol_v212/live.rs` and `live_tests.rs` (settings), `lib.rs`, `admission.rs`, `death_notifications.rs`, `docs/retail-v212-integration.md`. Rebase before Tasks 2, 5 and 9. Any new way to die on those branches must reach `commit_planned_bot_damage` for bots, which Task 5 makes seat-safe, and must not treat a seated bot's position as a fall.

Tasks 3 to 7 make the riskiest client behaviour testable in the lab (a player taking a bunker gun from a bot) before any crew picking or combat is written. **Stop after Task 7 for that lab check.**

---

### Task 1: Baseline measurement

**Files:**
- Create: `docs/bot-crews.md` (section "Measurements" only)

**Interfaces:**
- Produces: the baseline table and the exact run recipe Task 11 repeats.

- [ ] **Step 1: Build the baseline worker** from `origin/codex/retail-v2.12` with `cargo build --release --manifest-path gameplay/Cargo.toml --bin mag-gameplay` on the Linux measuring host. Record the commit, CPU model, and that nothing else is loading the host.
- [ ] **Step 2: Run the 2.12 Domination 256-character profile** for each of two maps whose bunkers have turrets, three seeds or repeats each, with the current 2.12 worker arguments and resources:

```sh
MAG_GAMEPLAY_PROTOCOL_1793=1 MAG_GAMEPLAY_V212_VEHICLES=emplacement,turret,ground \
MAG_SIM_PROFILE="$PROFILE" MAG_SIM_START_MATCH=1 MAG_SIM_OBSERVERS=32 MAG_SIM_EVENT_HZ=10 \
MAG_SIM_WARMUP_S=20 MAG_SIM_TICKS="$OUT.ticks.jsonl" \
mag-gameplay --bind 127.0.0.1:0 --log "$OUT.jsonl" "${WORKER_ARGS[@]}" --headless-sim-seconds 300
```

300 seconds, because bunkers fall within minutes and a longer run would average in time with no gunner. Expected: one `headless_sim_summary` line per run, `evictions` 0, `bots_max` = 256 minus observers.

- [ ] **Step 3: Write the table**: per run and median, tick work (`tick_ms` minus `sim.worker_wait`) mean, p50, p99; `phase_ms` for `perception`, `bots`, `firearms`; and the spread between repeats. State the spread plainly: if it exceeds 0.5 ms, the on/off difference alone cannot prove the budget and Task 11 relies on the new phases.
- [ ] **Step 4: Commit** `docs: record the bot crew performance baseline`. Raw logs stay in the private workspace.

---

### Task 2: The switch

**Files:**
- Modify: `gameplay/src/protocol_v212/live.rs`, `gameplay/src/lib.rs` (the `match_configured` record near `v212_order_hold_ms`), `docs/retail-v212-integration.md` (settings table)
- Test: `gameplay/src/protocol_v212/live_tests.rs`

**Interfaces:**
- Consumes: `LiveConfig::from_env`, `LiveConfig::with_vehicles`, `Vehicles::{emplacements, turrets}`.
- Produces: `pub const BOT_CREWS_ENV: &str = "MAG_GAMEPLAY_V212_BOT_CREWS"`; `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub struct BotCrews { pub turrets: bool }` with `pub fn parse(value: Option<&str>) -> Result<Self, &'static str>`; `LiveConfig::bot_crews: BotCrews`; `LiveConfig::with_bot_crews(self, Option<&str>) -> Result<Self, &'static str>`; `Engine::v212_bot_crews(&self) -> BotCrews` (default without a 2.12 dialect).

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn bot_crews_are_off_by_default_and_refuse_what_is_not_built() {
    assert_eq!(LiveConfig::default().bot_crews, BotCrews::default());
    let sent = || LiveConfig::default().with_vehicles(Some("emplacement,turret"), None, None).unwrap();
    for off in [None, Some(""), Some("  ")] {
        assert!(!sent().with_bot_crews(off).unwrap().bot_crews.turrets);
    }
    assert!(sent().with_bot_crews(Some(" turrets ")).unwrap().bot_crews.turrets);
    for (value, error) in [
        ("escorts", "v212_bot_crews_not_built"),
        ("turrets,apcs", "v212_bot_crews_not_built"),
        ("rockets", "v212_bot_crews_not_built"),
        ("turret", "unknown_v212_bot_crews"),
        ("turrets,,", "unknown_v212_bot_crews"),
        ("1", "unknown_v212_bot_crews"),
    ] {
        assert_eq!(sent().with_bot_crews(Some(value)).err(), Some(error), "{value}");
    }
    // A client that is sent no turret could never show or take the gun.
    assert_eq!(
        LiveConfig::default().with_bot_crews(Some("turrets")).err(),
        Some("v212_bot_crews_require_emplacement_and_turret")
    );
}
```

- [ ] **Step 2: Run** `bot_crews_are_off_by_default`. Expected: does not compile, `BotCrews` missing.
- [ ] **Step 3: Implement.** Call `with_bot_crews` last in `from_env`, after `with_vehicles`. Start-up already turns the error into a failed start (`main.rs`, `LiveConfig::from_env().map_err(io::Error::other)?`). Add `v212_bot_crews` (a list, `[]` or `["turrets"]`) to `match_configured`.
- [ ] **Step 4: Run** `bot_crews` and `protocol_v212`. Expected: PASS.
- [ ] **Step 5: Add the settings-table row** (values, default, the three refusals, "only `turrets` is built") and commit `feat(gameplay): add the bot crew switch`.

---

### Task 3: One seat record for players and bots

**Files:**
- Create: `gameplay/src/character_seats.rs`, `gameplay/src/character_seats_tests.rs`
- Modify: `gameplay/src/lib.rs` (module), `gameplay/src/bot_registry.rs` (`WorldBot` field and its construction in `reconcile_bot_population`), `gameplay/src/bunker_seats.rs`, `gameplay/src/events/bunker_seats.rs`, `gameplay/src/hospital_redeploy.rs`, `gameplay/src/hospital_turrets.rs` (`hospital_authority`), `gameplay/src/ground_seats.rs`, `gameplay/src/ground_turrets.rs`, `gameplay/src/ground_vehicles.rs`, `gameplay/src/events/seats.rs`

**Interfaces:**
- Consumes: `SeatIdentity`, `Active::seat_identity()` (`seated_death.rs`).
- Produces:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BotSeat { pub(crate) seat: SeatIdentity, pub(crate) since: Duration }
impl BotSeat {
    /// The seat clients are shown. A driver may later show another one;
    /// `SeatHolder` then yields both, so neither is given to a passenger.
    pub(crate) fn shown(&self) -> SeatIdentity;
    pub(crate) fn state(&self) -> replication::CharacterState; // state 14, [family, index, seat]
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SeatHolder { pub(crate) character: u16, pub(crate) seat: SeatIdentity, pub(crate) squad: u16, pub(crate) world: u32, pub(crate) bot: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Count { Everyone, PlayersOnly }
// WorldBot: pub(crate) seat: Option<BotSeat>;  pub(crate) fn seated(&self) -> bool;
// Engine:
pub(crate) fn seat_holders(&self) -> impl Iterator<Item = SeatHolder> + '_;
pub(crate) fn bunker_occupants(&self, index: u16, count: Count) -> impl Iterator<Item = (u8, u16)> + '_; // (seat, character)
pub(crate) fn ground_occupants(&self, vehicle: u16) -> impl Iterator<Item = SeatHolder> + '_;
```

The seat lives on `WorldBot`, not in a side table, because `EffectState` (`acquisition_character_effects.rs`) clones and rolls back bots, so a refused damage plan restores it for free. A bot's `world` is the world of the subscribed players, as `accepts_subscription_world` defines it.

- [ ] **Step 1: Write the test fixture and the failing tests.** `pub(crate) fn fixture(game_type: u8) -> (Engine<Vec<u8>>, u16)` in `character_seats_tests.rs`: `domination_bunker_seat_tests::fixture_for_mode(game_type)`, `enable_synthetic_hospital_turrets`, a flat floor as in `seat_exit_tests::floor`, a 2.12 dialect with `emplacement,turret` and `turrets`, and one living bot (team 1, squad 17, the hospitals' faction) taken from `bot_registry::identity_tests::populated_engine`; returns the bot's index. `pub(crate) fn sit(engine, bot, seat: SeatIdentity)` sets `WorldBot::seat` directly.

```rust
#[test] fn a_seated_bot_blocks_its_bunker_seat_and_counts_as_an_occupant() {
    let (mut engine, bot) = fixture(2);
    sit(&mut engine, bot, SeatIdentity::Bunker { index: Some(5), seat: 12 });
    let world = engine.bunker_world.clone().unwrap();
    let hospital = world.hospital(5).unwrap();
    assert_eq!(engine.bunker_passenger_seat(&hospital, 0), Ok(11));
    assert_eq!(engine.bunker_occupants(5, Count::Everyone).collect::<Vec<_>>(), [(12, bot)]);
    assert_eq!(engine.bunker_occupants(5, Count::PlayersOnly).count(), 0);
    assert_eq!(engine.bunker_occupants(6, Count::Everyone).count(), 0);
}
#[test] fn a_bot_gunner_owns_the_bunker_and_its_turret() {
    let (mut engine, bot) = fixture(2);
    sit(&mut engine, bot, SeatIdentity::Bunker { index: Some(5), seat: 0 });
    let owner = engine.bunker_ownership_after(5, u16::MAX, None);
    assert_eq!((owner.owner, owner.turret_owner), (bot, bot));
    // A player boarding a passenger seat does not take the bot's turret.
    let owner = engine.bunker_ownership_after(5, 0, Some(3));
    assert_eq!((owner.owner, owner.turret_owner), (bot, bot));
}
#[test] fn a_seated_bot_counts_toward_a_ground_vehicle() { /* as below */ }
```

The ground test builds on the vehicle fixture in `ground_vehicle_runtime_tests.rs` with one bot in passenger seat `s`: `ground_passenger_seat` does not return `s`; with `maximum_occupancy` 1, `ground_occupancy_full` is true; and a bot of the owning squad fills one of that squad's held places in `ground_seat_reserved_for_other_squads`.

- [ ] **Step 2: Run** `character_seats`. Expected: does not compile.
- [ ] **Step 3: Implement the record** and convert every check that today walks `active` and `peers` for occupancy: `bunker_ownership_after`, `bunker_passenger_seat`, the occupied and full tests in `events/bunker_seats.rs::mount`, the exclusive-occupant counts in `prepare_hospital_redeploy`, `hospital_authority`, `ground_redeploy_association` and `ground_gunner_authority`, and `ground_occupancy_full`, `ground_seat_reserved_for_other_squads`, `ground_gunport_substitute`, `ground_passenger_seat`, `ground_driver_owner` and the occupied test in `events/seats.rs::ground_mount`. Keep denial codes and their order. Leave the v1.0 single bunker (`alpha_*`) and helicopters alone; bots never sit there.
- [ ] **Step 4: Prove nothing was missed.** Run `rg -n 'mounted_bunker == Some|ground_seat\b.*vehicle_index ==' gameplay/src` and list each remaining hit in the pull request with why it is about one player and not occupancy.
- [ ] **Step 5: Run** `character_seats`, then the full suite. Expected: PASS with no existing test edited, since no bot sits anywhere yet.
- [ ] **Step 6: Commit** `refactor(gameplay): count bots in every seat check`.

---

### Task 4: A bot boards, changes seat and leaves

**Files:**
- Create: `gameplay/src/bot_seats.rs`, `gameplay/src/bot_seats_tests.rs`
- Modify: `gameplay/src/hospital_turrets.rs`, `gameplay/src/bot_registry.rs` (`snapshot`, `tick_bots`, `actor_grid`, `bot_combat_snapshots`), and the on-foot consumers in Step 5

**Interfaces:**
- Consumes: Task 3; `replication::AlphaSeatTransition` with `encode_bunker_with_definition`, `current_bunker_exit`, `hospital_seat_position`, `broadcast_bot_state_packet`, `BotRegistry::correct_character_position`, `check_hospital_turret_queue`.
- Produces:

```rust
// hospital_turrets.rs. Grant names a player or a bot; both use one version counter.
enum Gunner { Player { reservation: String, player: u16, generation: u32 }, Bot { index: u16, generation: u32 } }
impl Runtime {
    pub(crate) fn mount_bot(&self, index: u16, generation: u32) -> Result<(Self, InventoryDefinition), &'static str>;
    pub(crate) fn bot_grant(&self, index: u16, generation: u32) -> bool;
}
// bot_seats.rs, on Engine; each records first, then commits and broadcasts.
pub(crate) enum BotExit { OnFoot, Removed }
pub(crate) fn seat_bot(&mut self, bot: u16, index: u16, seat: u8, reason: &'static str, now: Duration, wall: u64) -> Result<(), &'static str>;
pub(crate) fn unseat_bot(&mut self, bot: u16, reason: &'static str, now: Duration, wall: u64) -> Result<BotExit, &'static str>;
pub(crate) fn free_bunker_passenger_seat(&self, index: u16) -> Option<u8>; // lowest free
// WorldBot:
pub(crate) fn held_still(&self) -> bool; // dev_held || seated()
```

- [ ] **Step 1: Write the failing tests** (`bot_seats_tests.rs`; `queued(engine)` returns the active player's `pending_shared` packets, decoded through the existing replication test readers)

```rust
#[test] fn a_bot_at_the_gun_is_shown_there_and_owns_the_turret() {
    let (mut engine, bot) = fixture(2);
    let generation = life(&engine, bot);
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    assert_eq!(shown_state(&engine, bot), (14, [13, 5, 0]));
    assert!(turret(&engine, 5).bot_grant(bot, generation));
    let [update] = &queued(&engine)[..] else { panic!("one update") };
    assert_eq!((update.character, update.state, update.turret_owner), (bot, [13, 5, 0], bot));
    assert!(update.inventory.is_some());
    assert_eq!(feet(&engine, bot), engine.hospital_seat_position(5, 0).unwrap());
}
#[test] fn changing_seat_releases_the_turret_in_one_update() { /* seat 0 -> 1: no grant; owner = bot, turret_owner = 0xffff; one packet */ }
#[test] fn leaving_stands_the_bot_at_a_clear_exit_and_it_works_again() { /* OnFoot; seat None; state 1; at the authored exit; held_still() false; grounded within 20 ticks */ }
#[test] fn with_no_clear_place_the_bot_is_removed_and_respawns_normally() {
    // Fill the exit and the search rings with walls: occupied_point, alternate_insertion
    // and unqualified_authored_point are not clear places for a bot.
    assert!(matches!(engine.unseat_bot(bot, "test", at(1000), 1), Ok(BotExit::Removed)));
    assert_eq!(engine.bot_registry.bots[&bot].health, 0);
    assert!(engine.due_bot_respawn(bot, at(60_000), [1000, 1000]).unwrap().is_some());
    assert!(deaths_credited(&engine).is_empty()); // no killer, no kill, no death statistic
}
#[test] fn a_failed_record_changes_nothing() { /* record limit 0: seat None, no grant, version unchanged, empty queue */ }
#[test] fn a_seated_bot_is_neither_moved_nor_shot_nor_targeted() {
    // 40 ticks: position unchanged; a bullet_hit on it is refused as for a seated player;
    // it is absent from actor_grid, bot_combat_snapshots, rifle actors, perception bodies and cover bodies.
}
/// Review Focus 3
#[test] fn a_client_that_becomes_ready_later_is_told_who_holds_the_gun() {
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    let packets = engine.hospital_turret_late_join(at(2000)).unwrap();
    assert!(packets.len() <= hospital_turrets::MAX_LATE_JOIN_PACKETS);
    assert_eq!(late_join_owner(&packets, 5), (bot, bot));
    assert_eq!(late_join_inventory_version(&packets, 5), turret_version(&engine, 5));
    assert_eq!(snapshot_state(&engine, bot), (14, [13, 5, 0]));
}
#[test] fn the_turret_sweep_keeps_a_living_bots_grant_and_drops_a_stale_one() { /* revoke_inactive_hospital_turrets */ }
```

- [ ] **Step 2: Run** `bot_seats`. Expected: does not compile.
- [ ] **Step 3: Implement the grant.** `hospital_authority` stays for players. `revoke_inactive_hospital_turrets` today revokes any grant without a player behind it, and `hospital_turret_late_join` skips it, so both must also accept a living bot whose `seat` is that gun.
- [ ] **Step 4: Implement `seat_bot` and `unseat_bot`.** `seat_bot` stops the route, sets phase `Complete`, ends cover (`preempt_cover`) and a medic approach, sets both `target.position` and `runtime.position` to `hospital_seat_position`, and drops the bot's grid reservation. It broadcasts the joint Character and hospital update to recipients that know the bot, and the ownership and inventory alone to other recipients that hold the hospital creation. Use sequence 5: `encode_bunker_with_definition` refuses less, and draining renumbers it. `unseat_bot` takes `current_bunker_exit(index, bot, u32::MAX)` only with fallback `None` or `"nearby_search"`; otherwise it removes the bot through `commit_bot_damage` with health 0 and the state-7 update. Records: `bot_seat` with `object_index`, `generation`, `bunker_index`, `from_seat`, `to_seat`, `reason`, `exit`.
- [ ] **Step 5: Keep seated bots out of on-foot work.** Replace `dev_held` with `held_still()` where it excludes work (`bot_firearms.rs`, `bot_healing.rs`, `bot_medic_approach.rs`, `bot_resupply.rs`, `bot_cover.rs`, `bot_progress.rs`, `bot_objectives.rs`), and in `tick_bots` handle `seated()` like `climb` (skip movement and physics). Skip seated bots wherever the same function already skips a player with `is_mounted()`: `tick_bot_firearms` actors, `tick_bot_perception`, `cover_bodies`, `actor_grid`, `bot_combat_snapshots` with its generation and count partners, `static_world_frags.rs`, `static_world_rockets.rs`, `flash_grenades.rs`, `events/combat.rs`, `events/vehicle_collision.rs`, `events/objectives.rs`, `domination_gameplay_provider.rs::objective_actors`, `domination_structural_world.rs`, `acquisition_gameplay_engine.rs`, `bot_incapacitation.rs`, `events/escalation.rs`, `events/interdiction.rs`. Set `Snapshot.mounted` and `NativeState.associated_vehicle` for bots from `seated()`.
- [ ] **Step 6: Run** `bot_seats`, then the full suite. Expected: PASS.
- [ ] **Step 7: Commit** `feat(gameplay): let a bot hold a real bunker seat`.

---

### Task 5: Death, destruction, replacement and reset

**Files:**
- Modify: `gameplay/src/bot_registry.rs` (`commit_planned_bot_damage`, `retire_bot_for_human`, the respawn branch of `tick_bots`, `clear_bot_world`), `gameplay/src/bunker_seats.rs` (`stage_bunker_occupants`), `gameplay/src/seated_death.rs` (`character_damage_update`)
- Test: `gameplay/src/bot_seats_tests.rs`

**Interfaces:**
- Consumes: Task 4; `HospitalUpdate::{kills_occupants, kills_gunner}` through the two existing callers of `stage_bunker_occupants`.
- Produces: `Engine::release_bot_seat(&mut self, bot: u16, now: Duration) -> Result<(), &'static str>`: clears the seat, revokes the grant, queues ownership; no exit pose. `seat_exit(&self, player: u16, tracked: Option<(CharacterPosition, u16)>, seat: SeatIdentity)` so bots share it.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn a_destroyed_bunker_kills_its_bots_and_credits_the_attacker() {
    // Bot at seat 0, second bot at seat 3, one player at seat 4; stage_bunker_occupants(5, attacker, None, ..).
    // All three die in seat order; both bots' updates carry the seat exit; last_attacker is recorded;
    // ownership ends at (0x105, 0xffff) and is queued once.
}
#[test] fn a_wrecked_turret_kills_only_its_bot_gunner() { /* only_seat Some(0) */ }
#[test] fn a_refused_occupant_plan_leaves_the_bot_seated() { /* missing native state for the second occupant */ }
#[test] fn a_bot_replaced_by_a_joining_player_frees_its_seat_first() {
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    engine.retire_bot_for_human(bot, at(2000), 1).unwrap();
    assert!(!turret(&engine, 5).has_grant());
    // Ownership without the bot is queued before the character is removed.
    assert_eq!(queued_kinds(&engine)[1..], [Kind::BunkerOwnership, Kind::CharacterRemoval]);
}
#[test] fn a_new_life_never_starts_seated() { /* kill, respawn: seat None, state 1 */ }
/// Review Focus 4
#[test] fn a_match_reset_leaves_no_bot_seat_or_grant() { /* clear_bot_world + BunkerWorld::reset */ }
```

- [ ] **Step 2: Run** `bot_seats`. Expected: FAIL; today `stage_bunker_occupants` lists players only, so bots survive.
- [ ] **Step 3: Implement.** Death in a seat goes through `release_bot_seat` from `commit_planned_bot_damage`, including a downed result. The exit pose must be built before the seat is cleared, as for players.
- [ ] **Step 4: Run** `bot_seats`, `seated_death`, `hospital`, then the full suite. Expected: PASS.
- [ ] **Step 5: Commit** `feat(gameplay): release a bot's seat on death, removal and reset`.

---

### Task 6: A player always gets the seat

**Files:**
- Create: `gameplay/src/bot_crews.rs`, `gameplay/src/bot_crews_tests.rs`
- Modify: `gameplay/src/events/bunker_seats.rs`, `gameplay/src/events/mod.rs` (start of `handle_event`), `gameplay/src/bot_seats.rs`, `gameplay/src/structures.rs`, `gameplay/src/world_tick.rs`, `gameplay/src/tick_timing.rs`

**Interfaces:**
- Consumes: Tasks 3 to 5; `Active::{queue_seat_transition, seat_update_waiting}`; `update_actions::respawn_point`.
- Produces:

```rust
// events/bunker_seats.rs: the one admission rule, today's codes in today's order.
pub(crate) struct MountRequest { pub index: u16, pub seat: u8, pub accepted_route: bool, pub history_available: bool }
// on Engine:
pub(crate) fn bunker_mount_denial(&self, actor: &Active, request: &MountRequest, count: Count, now: Duration) -> Option<&'static str>;
/// The part that does not depend on where the player stands or who is seated.
pub(crate) fn bunker_seat_standing(&self, actor: &Active, index: u16, seat: u8, now: Duration) -> Result<(), &'static str>;
pub(crate) fn make_room_for_player(&mut self, decoded: &DecodedEvent<'_>, now: Duration, wall: u64) -> Result<(), &'static str>;
// structures.rs
impl IndexedHospital<'_> { pub(crate) fn mount_distance(&self, p: CharacterPosition) -> f32; } // to the nearest mount point, 3D
// bot_crews.rs. A post is keyed by the seat its role fills, so a driver's post is the same record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub(crate) struct Crew { pub bot: u16, pub generation: u32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub(crate) enum Place { OnFoot, Aboard }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub(crate) enum Duty { Open { retry_at: Duration }, Manned(Crew), Yielding { crew: Crew, until: Duration } }
pub(crate) struct Post { pub seat: SeatIdentity, pub duty: Duty, declined: BTreeSet<(u16, u32)>, aboard: BTreeSet<(u16, u32)>, last_player: Option<(u16, u32)> }
pub(crate) struct Crews { posts: Vec<Post> }              // Engine::bot_crews
pub(crate) fn tick_bot_crews(&mut self, now: Duration, wall: u64) -> Result<(), &'static str>; // Phase::BotsCrews, "bots.crews"
pub(crate) const YIELD_RADIUS_M: f32 = 5.0;
pub(crate) const MOVED_AWAY_M: f32 = 8.0;
pub(crate) const YIELD: Duration = Duration::from_secs(10);
```

Rules the tests below fix:
- A player **wants** the gun when `bunker_seat_standing` passes for seat 0 and they are aboard, or on foot within 5 m and not in `declined`.
- The bot does not return while such a player is aboard. (Lab, 2026-12-25: with the bot back at the gun the client greys out the seat change and sends no request.) Nothing moves and nothing is recorded meanwhile.
- On a want: the bot moves to `free_bunker_passenger_seat`, or `unseat_bot` when there is none. `duty` becomes `Yielding` until now + 10 s, and does not extend, except that a player who gets out of the bunker and is within 5 m has 10 s from then.
- At the end of a yield, every player on foot who still qualifies goes into `declined`. An entry is dropped when the player boards, is farther than 8 m, or their life ends; entries are per post and cleared with a new `Crew`.
- Gun free at the end and no entitled player aboard: a seated bot returns to it. Gun held by a player at any time: the bot leaves on foot and returns to normal work, the post is `Open`, and it stays unassigned until that player (`last_player`) has left the gun and is then either beyond 8 m on foot or 10 s have passed.
- The crew tick runs after `tick_dev_placement` and before `tick_bot_perception`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn the_split_admission_rule_keeps_every_code_and_its_order() { /* table over today's 13 denials in mount(), one failing condition added at a time */ }
#[test] fn a_player_boarding_makes_the_bot_yield_and_then_gets_the_gun() {
    let (mut engine, bot) = manned(2);                     // bot at gun 5, player on foot 20 m away
    board(&mut engine, 5, 12, 1000);                       // passenger seat: allowed while the bot holds the gun
    tick(&mut engine, 1050);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    board(&mut engine, 5, 0, 1100);
    assert_eq!(player_seat(&engine), Some((5, 0)));
    tick(&mut engine, 1150);
    assert_eq!(bot_seat(&engine, bot), None);              // out on foot, at work again
}
#[test] fn the_players_grant_waits_behind_the_bots_leaving_update() {
    // The gun request arrives before the crew tick saw the player: make_room_for_player acts.
    let order = drained(&mut engine);
    assert!(position(&order, BotLeaves(5, 0)) < position(&order, PlayerSeated(5, 0)));
    assert!(order.iter().all(|u| !(u.moves(bot) && u.moves(PLAYER))));  // never one update
}
#[test] fn within_five_metres_on_foot_the_bot_yields_and_beyond_it_does_not() { /* 4.9 yes, 5.1 no, 4.9 m but enemy team no, dead no, turret wrecked no */ }
#[test] fn the_bot_returns_after_ten_seconds_and_ignores_the_same_bystander() {
    // back at 11_050 ms; still there at 60 s with the player standing still;
    // yields again after the player went to 8.1 m and came back, and after they changed passenger seat.
}
/// Review Focus 1
#[test] fn each_of_several_players_can_take_the_gun() {
    // A sits aboard and the bot stays off; B arrives, boards seat 0 and gets it; B leaves and the gun is manned again: yields for A, who takes it.
}
/// Review Focus 2
#[test] fn a_request_just_after_the_bot_returned_still_wins() {
    // Bot back at the gun at 11_050 ms, request at 11_051 ms, before any tick: the player is seated in the gun; the bot is not.
}
#[test] fn a_full_bunker_gives_a_bots_place_to_a_player() { /* 12 occupants incl. one passenger bot; MountSeat and a due hospital respawn both succeed; the bot leaves on foot */ }
#[test] fn a_request_that_would_fail_anyway_does_not_move_the_bot() { /* out of range; wrong side; seat 13 */ }
#[test] fn a_yielding_bot_stays_out_when_a_player_took_the_gun() { /* and the post stays Open while that player is within 8 m, for 10 s after leaving the gun */ }
#[test] fn a_dismount_works_in_every_state_of_a_post() { /* Open, Manned, Yielding: player exits from passenger seat and gun */ }
```

- [ ] **Step 2: Run** `bot_crews`. Expected: does not compile.
- [ ] **Step 3: Split the admission rule.** `mount()` calls `bunker_mount_denial(.., Count::Everyone, ..)`; behaviour unchanged. Run `bunker_seat` and `hospital_turret`: PASS before going on.
- [ ] **Step 4: Implement `make_room_for_player`**, called in `handle_event` after the identity check and before the plan is built. It acts only with `turrets` on and only if the denial with `Count::Everyone` is `bunker_seat_occupied` or `bunker_seats_full` while `Count::PlayersOnly` gives none. Bot to move, in order: the one in the requested seat, else a passenger, else the gunner. For a due respawn (`pending_spawn_deadline` reached) at a hospital point, it frees one place when `bunker_passenger_seat` fails and a bot is aboard. The bot's update is committed and queued here, so the plan sees a non-empty `pending_shared` and `ordered_seat` applies as it does today.
- [ ] **Step 5: Implement the posts and yielding.** Until Task 8, posts are created only by Task 7's request and by tests.
- [ ] **Step 6: Run** `bot_crews`, `bunker_seat`, `seat_exit`, then the full suite. Expected: PASS.
- [ ] **Step 7: Commit** `feat(gameplay): give a bot's bunker seat to a player`.

---

### Task 7: Lab request, and the first real-client check

**Files:**
- Modify: `gameplay/src/dev_placement_bot.rs`, `docs/retail-v212-integration.md` ("Holding a bot still")
- Create: section "Behaviour" of `docs/bot-crews.md`
- Test: the existing dev placement bot tests

**Interfaces:**
- Consumes: `seat_bot`, `Crews`.
- Produces: `BotRequest.gun: Option<u16>`; `{"id":"..","bot":{"index":N,"gun":H}}` seats bot N at hospital H's gun and makes its post `Manned`; `release` ends it with `unseat_bot`.

- [ ] **Step 1: Write the failing test** `a_gun_request_seats_the_bot_and_it_yields_like_any_gunner`: accepted, recorded as `dev_placement`; refused with `bot_crews_off` when the switch is unset, `bot_gun_taken` when a player holds it, `bot_gun_side_mismatch`, `bot_gun_not_operational`, and with today's `bot_not_alive` and `bot_busy`; `hold_seconds` in the same request is refused with `gun_takes_no_hold`.
- [ ] **Step 2: Run it.** Expected: FAIL, unknown field `gun`.
- [ ] **Step 3: Implement**; skip range and walking, nothing else.
- [ ] **Step 4: Run** `dev_placement` and the full suite. Expected: PASS. Commit `feat(gameplay): seat a bot at a bunker gun from the placement file`.
- [ ] **Step 5: Lab gate.** Run checks L1 to L6 of Task 12 on the lab server. Do not start Task 8 until L2 and L3 pass. If the client does not free the gun after the bot's seat change, change only how the bot gives up the gun: `unseat_bot` instead of moving to a passenger seat, which is the spec's own "no free seat" path. Record which form the lab proved in `docs/bot-crews.md`.

---

### Task 8: Sending a gunner to each turret

**Files:**
- Modify: `gameplay/src/bot_crews.rs`, `gameplay/src/bot_registry.rs` (`WorldBot::crew_walk`), `gameplay/src/bot_objectives.rs`, `gameplay/src/bot_cover.rs`, `gameplay/src/bot_medic_approach.rs`, `gameplay/src/bot_resupply.rs`
- Test: `gameplay/src/bot_crews_tests.rs`

**Interfaces:**
- Consumes: Task 6; `navmesh::NavMesh::component_id`, `Target::begin_registry_move`, `registry_route`, `BunkerExitPolicy::candidate_positions`, `squad_orders.ordered` (squads following a player leader's order), `busy_with`.
- Produces: `Duty::Walking { crew: Crew, goal: CharacterPosition, best_distance_m: f64, progress_at: Duration }`; `WorldBot::crew_walk: bool`; `WorldBot::on_crew_duty(&self) -> bool` (`held_still() || crew_walk`), which replaces `held_still()` in the objective, cover, medic, resupply and duty pickers; `Crews::for_world(&BunkerWorld) -> Crews`.

Picking and walking:
- One post per hospital with a qualified, operational turret, in game types 1 and 2, once `match_started`. All posts are examined together at match start, then four times a second; at most two new routes per tick.
- Candidates: living, grounded bots of the hospital's own team, free by `busy_with`, without a repair, armed-objective, operator or medic duty, and not in a squad in `ordered`. Order: bots whose `life_spawn` is this hospital's spawn point, then bots without a medkit, then distance, then index. A defending squad gives at most one gunner while another squad can give one.
- Goal: the nearest authored exit position of the hospital on the bot's navmesh component; the route has no passages and is at most 120 m.
- The bot boards when it is within mount range (`within_mount_range`) or within 1.5 m of its goal. The exit counts because a turret's mount point can be too high to reach from the ground, while retail itself moves people between that exit and the seat.
- It never boards while a player wants the gun (Task 6). For players on foot it waits up to 10 s, then treats them as declined; while an entitled player is aboard it does not board at all, and no bot is sent, because the lab showed that the client cannot ask for a taken gun. `Duty::Open`'s `retry_at` does not cover this: ask `players_wanting`.
- No progress for 6 s ends the walk. That bot is not tried again for this post in this life. After three different bots fail, the post rests for 60 s, recorded once as `bot_crew_unreachable`.
- A bot that is off the navmesh, or on a component without an exit of the hospital, is not a candidate now: it is passed over without barring it, counting a failure or using a route try, and may go later in the same life.
- Where a bot is means its body's current position (`runtime.position`), never `target.position`, which walking does not update.
- A route that is too long, or that planning refuses for another reason, is no failure either: that bot is not planned for that gun again for 5 s, or after a route that is too long for the longer of 5 s and (route length - 120 m) / 4.5 m/s, and then after the bots not yet tried (a squad's second gunner among them), the one planned longest ago first. A bot whose walk ended without boarding, for any reason but a player's coming or its death, counts as one of those too, planned when its walk ended. Only a walk that got stuck and a lasting refusal at the gun bar a bot and count.
- When a walker's route has stopped (it ended, or the walker no longer moves along it, as after a blocked step; a pause for a fight is no stop) and it cannot board, it is planned again from where it stands, 1 s after the stop, then 2 s, and 4 s from then on, within the two routes per tick (longer waits would run into the 6 s without progress); a walk that got at least 5 m nearer on its last route, and one to another exit, starts again at 1 s; the new route starts the best distance and the 6 s anew, and the whole walk ends as `no_progress` 90 s after setting out.
- Two stops of a walk to an exit within 1 m of each other, the second at least 2 s after the first, before the bot could board and with no other bot or player within 1.5 m, close that exit as a goal of the post until the bunker is rebuilt, the map changes or the post has wanted a bot for 10 s with none to send, for whatever reason (`bot_crew_exit_closed`). The bot goes on to the nearest other exit it can walk to, as a new walk with its own 6 s, and when none is left its walk ends: the next bot goes to an exit still open on another floor, and only when no exit is open the post rests for 60 s, recorded once as `bot_crew_unreachable` with `exits_closed`, after which all its exits are open again; that bot is not barred. If the second stop is where the navmesh has no floor, the next exit is looked for from where the last route began; the bot cannot walk on from there, so its walk ends as `off_navmesh` and the post stays open for the next bot. The 1.5 m for boarding stays.
- A post that has been open, allowed and without a choice for 10 s writes one `bot_crew_unreachable` with the main reason and counts per cause (bots still waiting for their first turn are one of them; a bot too far away counts as that whatever else it does), again only after the gun was manned or the main reason changed and at most once per 10 s, and never for a gun kept free for a player, a resting post or a wrecked turret.
- A bot refused at the gun is released with the refusal's code and counts as a failed try, so a lasting refusal ends in the 60 s rest.
- An emptied post is filled again after 10 s.
- A squad that starts following its player leader's order releases its walker or gunner at the next crew tick. A bot is not released because its turret is about to fall.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn every_turret_gets_one_gunner_from_its_own_side() { /* fixture(2) and fixture(1): two hospitals, six defenders, two attackers: two Manned posts, one bot each, from different squads */ }
#[test] fn the_gunner_walks_to_the_exit_and_boards_there_when_the_mount_point_is_out_of_reach() { /* repair_points 2.4 m up, radius 2 */ }
#[test] fn with_the_switch_off_no_post_exists_and_no_record_is_written() { /* log of 200 ticks equals the log with the setting absent, byte for byte */ }
#[test] fn a_leaders_order_takes_the_gunner_and_the_post_picks_another_squad() {}
#[test] fn a_bot_on_crew_duty_gets_no_other_work() { /* not operator, repairer, medic, cover, resupply */ }
#[test] fn a_stuck_walk_is_given_up_and_an_unreachable_post_rests() {}
/// Review Focus 5
#[test] fn a_turret_wrecked_at_any_step_ends_the_duty() {
    for step in [Step::Walking, Step::AtTheExit, Step::Yielding] {
        // no bot boards; no grant; a yielding passenger leaves on foot; the bot has an objective task within 2 s;
        // after the turret is restored the post is manned again.
    }
}
/// Review Focus 4
#[test] fn a_reset_or_a_new_map_forgets_every_post() {}
#[test] fn a_joining_player_who_replaces_the_walker_leaves_no_stale_post() {}
```

- [ ] **Step 2: Run** `bot_crews`. Expected: FAIL, posts are never created.
- [ ] **Step 3: Implement.** `Crews` is rebuilt when the bunker world or match changes and cleared in `clear_bot_world`. Records: `bot_crew_assigned`, `bot_crew_boarded`, `bot_crew_yielded`, `bot_crew_returned`, `bot_crew_released` (with `reason`), `bot_crew_unreachable`.
- [ ] **Step 4: Run** `bot_crews`, then the full suite. Expected: PASS.
- [ ] **Step 5: Check on real maps** with Task 1's recipe on each Domination and Acquisition map whose bunkers have turrets: every post is manned, or has one `bot_crew_unreachable` that says why. List manned posts and time to first gunner per map in `docs/bot-crews.md` (counts only).
- [ ] **Step 6: Commit** `feat(gameplay): send bots to man bunker turrets`.

---

### Task 8b: Defending bots start the match at their bunker guns

Added on 2026-12-25 after the user approved it for Acquisition and Domination. Walking has reached its limit: the first Acquisition bunker falls after about 57 s, and the shortest walk to a gun takes longer.

**Files:**
- Create: `gameplay/src/bot_crew_starts.rs`, `gameplay/src/bot_crew_starts_tests.rs`
- Modify: `gameplay/src/bot_crews.rs`, `gameplay/src/bot_registry.rs` (`reconcile_bot_population`), `gameplay/src/bunker_seats.rs`, `gameplay/src/protocol_v212/live.rs`, `gameplay/src/lib.rs`

**Interfaces:**
- Consumes: Task 8's posts, `Duty::Walking`, `can_board_from`; `ExitWorld::stand_at`.
- Produces: `LiveConfig::bot_crew_starts` (`MAG_GAMEPLAY_V212_BOT_CREW_STARTS`), `Engine::start_gunners`.

Behaviour:
- When a match first places the bots of a side, one per operational turret of that side is put on foot at an exit of its bunker from which it can board, and has the post as if it had walked there. It boards by the rules of Task 8. It is never put into the seat directly.
- Only the first placement of a match, and again after a map change or in a new match. Later lives, replacements and rebuilt bunkers follow Task 8. The first placement of a side begins when its first bots are due, even if players hold all its places, and ends when the side is full, at most 5 s later. Until then a gun without a starter gets one of the bots that came in in the same tick.
- The first bots of both sides wait until the match has started and its bunkers stand. A bot whose life begins beside a gun anyway is its starter without being moved.
- Bots Task 8 would allow. A squad's leader goes last, then a second bot of a squad, then a bot of a squad with a player. The choice depends only on the match input.
- No usable exit, or a player aboard: nobody is put there, one record says why, and Task 8 sends a bot on foot.
- All other bots start exactly where they would have; the start point of a chosen bot stays empty. Clients meet the bot at the bunker.
- Records: `bot_crew_start`, `bot_crew_no_start`, `bot_crew_starts`.

- [ ] **Step 1: Write the failing tests:** one per point above, in both modes; a match change; every gun blocked; fewer bots than guns; a match that has not started yet; an order before boarding.
- [ ] **Step 2: Run** `bot_crew_starts`. Expected: FAIL, nobody starts at a gun.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `bot_crews`, then the full suite. Expected: PASS.
- [ ] **Step 5: Check on real maps**, with and without starts: at 30 s at least 90% of the guns still standing are manned in both modes. Report when bunkers and objectives fell, deaths per side and how long gunners lived, on against off.
- [ ] **Step 6: Commit** `feat(gameplay): let defending gunners start the match at their bunker`.

---

### Task 9: Share the shot commit

**Files:**
- Create: `gameplay/src/bot_shots.rs`
- Modify: `gameplay/src/bot_firearms.rs`, `gameplay/src/death_notifications.rs` (`death_participant` for bots)
- Test: existing bot firearm tests; `gameplay/src/bot_shots_tests.rs`

**Interfaces:**
- Consumes: the damage section of `tick_bot_firearms` (assists, `plan_bot_damage`, `plan_human_damage`, `plan_weapon_death`, `bot_firearm_kd::Plan`, `character_damage_update`).
- Produces:

```rust
pub(super) struct BotShot { pub shooter: Actor, pub weapon: death_notifications::Weapon, pub target: Actor, pub amount: f32, pub resolved: Option<replication::CharacterDamage> }
pub(super) fn plan_bot_shot(&self, world: u32, shot: BotShot, receipt: &mut Value, more: &mut Vec<Value>, now: Duration) -> Result<PlannedBotShot, &'static str>;
impl PlannedBotShot { pub(super) fn check_before_record<W: Write>(&self, engine: &Engine<W>) -> Result<(), &'static str>; }
/// Returns the victim's update; installs health, death, statistics and assists.
pub(super) fn commit_bot_shot(&mut self, plan: PlannedBotShot, actors: &mut [Actor], messages: &mut Vec<OutboundMessage>, now: Duration) -> Result<Option<Vec<u8>>, &'static str>;
/// People who can be shot: on foot, alive, in this world.
pub(super) fn bot_shot_actors(&self, world: u32, now: Duration) -> Result<Vec<Actor>, &'static str>;
```

- [ ] **Step 1: Write the failing test** `a_seated_bot_gunner_is_credited_with_the_turret`: with the bot at gun 5, `plan_weapon_death(.., Weapon::MountedPrimary(profile), ..)` returns a plan whose audit names the bot as attacker and the turret's primary as `weapon_item`; with `Weapon::Firearm(..)` it returns `None`; on foot, the reverse.
- [ ] **Step 2: Run it.** Expected: FAIL; a bot's mount is always `None`.
- [ ] **Step 3: Implement** the bot mount (`ShooterMount::Hospital` when it holds the grant), then move the code without changing it. The rifle tick keeps its record order and content.
- [ ] **Step 4: Run** `bot_firearm`, `death_notification`, `bot_shots` and the full suite. Expected: PASS with no existing test edited.
- [ ] **Step 5: Commit** `refactor(gameplay): share the bot shot commit`.

---

### Task 10: Gunners fight

**Files:**
- Create: `gameplay/src/bot_gunners.rs`, `gameplay/src/bot_gunners_tests.rs`
- Modify: `gameplay/src/hospital_turrets.rs`, `gameplay/src/hospital_turret_wire.rs`, `gameplay/src/hospital_rocket_runtime.rs` (visibility of `muzzle_pose` and its helpers), `gameplay/src/retail_combat.rs`, `gameplay/src/bot_firearms.rs` (visibility), `gameplay/src/world_tick.rs`, `gameplay/src/tick_timing.rs`

**Interfaces:**
- Consumes: Tasks 6 and 9; `Runtime::report`, `wire::encode_updates`, `muzzle_pose`, `hospital_rockets::Catalog::secondary_for(faction, item).muzzle`, `RetailCombatCatalog::hospital_primary_for_damage`, `bot_firearms::{visible, accurate, turn, intersects, Policy}`, `Engine::bot_sight_structures`.
- Produces:

```rust
impl Yaw { pub(crate) fn from_radians(radians: f64) -> Result<Self, &'static str>; }   // and Pitch; nearest step
impl RetailBulletProfile { pub(crate) fn from_hospital_item(catalog: &RetailCombatCatalog, item_id: u16) -> Result<Self, &'static str>; }
/// Turret yaw and pitch that point the muzzle at `target`: two passes of
/// "direction in the yaw node's frame, muzzle moved by the last answer".
pub(crate) fn turret_aim(body: BunkerTransform, muzzle: Muzzle, target: [f64; 3]) -> Result<(f64, f64), &'static str>;
pub(crate) struct GunnerState { target: Option<Life>, acquired: Duration, next_look: Duration, yaw: f64, pitch: f64, burst_until: Duration, pause_until: Duration, next_shot: Duration, ammo: u8, reload_until: Option<Duration>, shot_number: u64, last_aim_sent: Duration }
pub(crate) fn tick_bot_gunners(&mut self, now: Duration, wall: u64) -> Result<Vec<OutboundMessage>, &'static str>; // Phase::BotsGunners, "bots.gunners", after tick_bot_firearms
```

Values (constants in `bot_gunners.rs`; the first lab session may tune them):

| | |
|---|---|
| Look for a target | every 250 ms, posts staggered by index; at most 4 candidates, 8 sight rays per tick for all gunners, own work budget |
| Arc | 60° either side of the turret's zero yaw, 10° down to 30° up |
| Range | the lesser of 120 m and the weapon's `max_range` |
| Reaction, turn rate, hit chance by range | from `bot_firearms::Policy`, so bot difficulty applies |
| Burst, pause | 1.0 s, 0.8 s |
| Aim error | uniform in a cone of 1.0° half-angle, seeded as rifle shots are |
| Aim updates | at most 10 a second, only on change |
| Refire, reload, magazine | the turret primary's own loaded `firearm` schedule and `magazine_capacity` |

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn the_aim_points_the_muzzle_at_the_target() {
    // For a rotated body and muzzle offsets, over 40 targets inside the arc:
    let (yaw, pitch) = turret_aim(body, muzzle, target).unwrap();
    let (origin, rotation) = muzzle_pose(body, muzzle, yaw as f32, pitch as f32).unwrap();
    assert!(dot(rotate(rotation, [0., 0., 1.]), unit3(sub(target, origin))) > 0.9999);
}
#[test] fn angles_round_to_the_nearest_wire_step_and_refuse_overflow() {}
#[test] fn a_gunner_hits_a_visible_enemy_with_the_turrets_own_damage() { /* health falls by RetailBulletProfile::from_hospital_item at that range, through armour; never from the bot's rifle row */ }
#[test] fn it_holds_fire_outside_arc_or_range_or_behind_cover() { /* 61°, 121 m, wall, structure, teammate in the line */ }
#[test] fn it_never_fires_at_vehicles_seated_people_teammates_or_the_downed() {}
#[test] fn it_fires_in_bursts_and_reloads_at_the_loaded_schedule() { /* no shot in a pause; intervals >= refire_seconds */ }
#[test] fn every_shot_lowers_the_published_ammunition_and_it_never_reaches_zero() { /* clients draw fire from the falling count; refill at 1 */ }
#[test] fn a_kill_is_credited_to_the_bot_with_the_turret_as_weapon() { /* human and bot victims; assists; bot_firearm_kd */ }
#[test] fn a_yielding_bot_does_not_fire_and_starts_a_new_reaction_when_back() {}
#[test] fn a_failed_record_keeps_ammunition_health_and_aim() {}
#[test] fn a_recipient_with_a_full_queue_misses_aim_but_is_not_evicted() {}
#[test] fn without_a_loaded_muzzle_or_weapon_row_the_turret_is_not_manned() { /* one bot_crew_unavailable record with the reason, no walk */ }
```

- [ ] **Step 2: Run** `bot_gunners`. Expected: does not compile.
- [ ] **Step 3: Implement.** Two inputs are not loaded today: the primary gun's own muzzle (use the turret's loaded rocket muzzle, on the same turret head) and the turret's real arc (use the table's own values). On boarding, set the primary item through `Runtime::report` with the grant's version and a full count (`magazine_capacity`, at most 250); each shot publishes the lower count with the aim in one Turret update. Publish only to recipients that pass `check_hospital_turret_queue`. A shot hits when its scattered ray meets the target's bounds, `visible` allows it, and `accurate` passes; at most one shot per gunner per tick, as for rifles. Records `bot_gunner_shot` (as `bot_firearm_shot`, plus `bunker_index`) and `bot_gunner_blocked` (at most one a second per gunner).
- [ ] **Step 4: Run** `bot_gunners`, `bot_firearm`, `hospital`, then the full suite. Expected: PASS.
- [ ] **Step 5: Check for turrets that see nothing** in a headless run per map: a gunner whose blocked records are all `world_blocked` in every direction has its muzzle inside solid geometry. Fix the ray's start for that turret model, not the sight check.
- [ ] **Step 6: Commit** `feat(gameplay): bot gunners fire at people from bunker turrets`.

---

### Task 11: Budget check

**Files:**
- Modify: `docs/bot-crews.md`

- [ ] **Step 1: Repeat Task 1's runs** on the same host, maps and seeds with the finished branch: three with `MAG_GAMEPLAY_V212_BOT_CREWS` unset, three with `turrets`, alternating.
- [ ] **Step 2: Judge.** Pass when `bots.crews` + `bots.gunners` together are at most 0.5 ms mean and 1 ms p99 over ticks with at least one manned post, and the medians of tick work (on minus off) are within the same limits or within the off runs' own spread. Unset must match Task 1 within that spread. Also compare `total_sent_bytes_per_s`; `evictions` stays 0.
- [ ] **Step 3: If it fails,** lower the look rate, rays or aim updates (Task 10's table) and repeat. Do not ship over budget.
- [ ] **Step 4: Record** both tables, the match effect (deaths per side, time until each bunker fell), and commit `docs: record the bot turret cost`.

---

### Task 12: Real-client lab checks

On the lab server, unmodified 2.12 clients, `MAG_GAMEPLAY_V212_BOT_CREWS=turrets`, one Domination map and one Acquisition map with turret bunkers. Player A defends; player B attacks. Do bunker checks in the first minutes of a match, before the bunkers fall; hold attackers back with the placement file if needed. L1 to L6 use Task 7's request and run at the lab gate; L7 to L12 need Tasks 8 to 10. Write pass or fail with the map into `docs/bot-crews.md`; keep captures private.

| | Steps | Expected |
|---|---|---|
| L1 | Seat a bot at the gun. A looks at it, then walks up | The bot is shown at the gun; the board prompt is normal |
| L2 | A boards the bunker while the bot holds the gun | A sits in a passenger seat at once and can move the camera; the bot moves off the gun within a second |
| L3 | **Taking the gun from a bot:** A presses change seat until at the gun, within 10 s | A has the gun with aim, tracers and hits; no freeze; the bot is out on foot; B sees A fire |
| L4 | Repeat L2, but A waits 15 s, then changes seat | The bot stays off the gun; A gets the gun. (Failed on 2026-12-25 under the old rule, where the bot returned after 10 s: the client then sent no request) |
| L5 | A leaves from the gun, from a passenger seat, and during a yield | A always gets out where they can walk |
| L6 | A walks to about 4 m, stays, walks off beyond 8 m, comes back | Yields once for 10 s, then stays at the gun; yields again after coming back |
| L7 | Start a match, nobody interferes | Each reachable bunker has a gunner, on Unalaska too |
| L8 | B walks through the arc, behind cover, beyond 120 m, and in an APC | Visible flash, tracers and sound; hits only in sight and range; no fire at the APC |
| L9 | The gun kills B, then a bot | The kill feed names the bot and the turret; B's death and respawn are normal |
| L10 | Attackers wreck the turret, then destroy the bunker with a bot and A inside | The gunner dies with the turret; everyone inside dies with the bunker; respawns are normal |
| L11 | A leads a squad and orders an objective; its bot is a gunner | The bot leaves the gun; a bot of another squad replaces it |
| L12 | A joins mid-match; A spawns into a full bunker with a bot aboard | A sees the gunner in place; A spawns inside, the bot gives up its place |

- [ ] **Step 1: Run L1 to L6** at the Task 7 gate.
- [ ] **Step 2: Run L1 to L12** on the finished branch, on both modes.
- [ ] **Step 3: Clear the setting** and confirm no bot approaches a turret and players use bunkers as before.
- [ ] **Step 4: Hand over for play212:** the settings change, the passed table and Task 11's numbers. Turning it on there needs the user's go-ahead and an empty world.
