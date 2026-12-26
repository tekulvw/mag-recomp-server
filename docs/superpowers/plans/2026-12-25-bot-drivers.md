# Bot Drivers Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In retail 2.12, bots drive an Escort to its delivery in Acquisition, breaking what blocks its road, and drive APCs to the fight in Interdiction and Domination, while any player who may have the wheel or the gun can take it at any time.

**Architecture:** The server moves a bot's vehicle along a prepared line, 20 times a second, and sends the pose the way it relays a player driver's report. Four parts that don't know each other are built first: the route file, the pure driving core, bots in vehicle seats, and what a moving vehicle does to people. One engine module, `bot_vehicles.rs`, joins them, first on request for one vehicle, then with crews that form by themselves.

**Tech Stack:** Rust (`gameplay/`, one crate), serde_json records, Python 3 for the route projector, the in-process headless simulation. No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-24-bots-vehicles-turrets-design.md`, steps 2 and 3 of "Order of work". Planned against `6824a9a`. Previous plan: `docs/superpowers/plans/2026-12-25-bot-seats-and-bunker-turrets.md`.

## Order, and what runs at the same time

| Task | Needs | May run beside |
|---|---|---|
| 1 Route files | nothing | 2, 3, 5, 6 |
| 2 Driving core | nothing | 1, 3, 5, 6 |
| 3 Bots in vehicle seats | nothing | 1, 2, 5, 6 |
| 4 One Escort driven on request | 1, 2, 3 | 5, 6 |
| **Lab check A** | 4 | |
| 5 People in the way | nothing | 1 to 4, 6 |
| 6 Breach jobs | nothing | 1 to 5 |
| 7 Escort crews | 4, 5, 6 | 9 |
| 8 Blocked, stuck and lost vehicles | 7 | 9 |
| **Lab check B** | 8 | |
| 9 Vehicle gunners | 3, and Task 10 of the previous plan merged | 7, 8 |
| 10 APCs in Interdiction | 8 | 9 |
| 11 APCs in Domination | 10 | |
| 12 Cost and match runs | after 4, 8, 10 and 11 | |
| 13 Real-client checks | A after 4, B after 8, C after 11 | |

With three implementers: 1, 2, 3 at once; then 4 (whoever did 3), 5 and 6 at once. A task marked "may run beside" changes no file the other changes, apart from one `mod` line in `lib.rs`.

## Where the design, the code and the routes don't fit, and what this plan does

1. **The route files don't say what must be open.** They have only a yes/no flag, and the study's working files are gone. Task 1 works it out again by moving the vehicle's outline along each route through the placed structures that `MAG_SIM_PLACED_STRUCTURES` writes. Its labels already carry the objective's index.
2. **Vehicle, team, goal and alternative are only in the route's name.** Task 1 turns them into fields. No file has headings; the driving core takes them from the line.
3. **No clear width per point.** So a driver doesn't steer round a teammate. After 5 s it creeps on at walking pace and hurts nobody. The design allows either.
4. **Missing routes:** two Canal APCs, one Raven team's first post, and some near goals on other vehicles. A vehicle without a route to its squad's goal stays parked, and the bots walk as today. Nothing is made up. The start-up record lists them.
5. **Panama** is computed for containers turned half round and with a narrower body. Its rows ship without a route file until Task 4's survey and lab check A2 agree. Until then its Escorts wait for players, as today.
6. **Code says the bot's index owns a vehicle it drives; the game client has only been shown the server as owner.** `current_ground_batch` sends `ground_driver_owner`, which since the seat work can be a bot. Everything tried with a real client kept `SERVER_OWNER`. Task 3 sends `SERVER_OWNER` for a bot driver everywhere.
7. **A driver shown in another seat needs two seats.** `seat_holders` says so in a comment and yields one today. Counting both would make a vehicle look fuller than it is. Task 3 settles it.
8. **Bots aboard a dying or delivered vehicle are forgotten.** `Effect::KillOccupants`, `Effect::DismountOccupants` and `plan_acquisition_occupant_exits` look at players only, and `vacate_bot_seat` doesn't free a vehicle's gun. Task 3 fixes this before any bot sits in one.
9. **The delivery needs a client's request** unless the server sees container contact, which it often can't. A bot driver therefore files the `ArrivalRequest` itself, as the design says.
10. **A road can't be told broken "for good".** `bot_breach::Book.broken` never forgets a defence, even one repaired since. Task 6 adds jobs beside it that read the live state and leaves the old rule for everything else.
11. **Bots with crews are bound to bunkers.** `bot_crews::Post` holds hospital exits and is still being changed on `feat/v212-bot-turrets`. Vehicle crews get their own module and state.

**One question for the user** (work can start without the answer; it only affects Task 8): a player drives an Escort off its road and leaves it there. Should bots do anything? **Recommended:** if it stands within 12 m of a prepared road with a clear way back, they drive on from there. Otherwise they leave it, and only a player can finish that delivery.

## Global Constraints

- `MAG_GAMEPLAY_V212_BOT_CREWS` unset: today's behaviour exactly (same packets, records and bot decisions). `escorts` and `apcs` join `turrets` as separate values; `rockets` and unknown values still refuse start-up. `turrets` alone behaves as before this plan.
- The server moves vehicles along prepared routes only. 8 to 10 m/s, less on bends and slopes.
- Bots don't stop or slow for enemy players: they run them over. **They never hurt a teammate.**
- Gunners fire at people only. Bots fight vehicles only with rocket launchers, which this plan doesn't build.
- An entitled player always gets the wheel or the gun. "Entitled" is the server's own grant check. The bot changes places or gets out. When a player takes the wheel, no server pose is sent for that vehicle from that moment.
- A squad with players has a **60 s** head start on its APC, from its first player's spawn with the APC in place, and again at each new APC. Bots leave any vehicle alone for **20 s** if an entitled player is within **30 m**.
- Never drive off while a player is boarding. Never seat a player and unseat a bot in one update. A dismount always works.
- Record before commit. Nothing moves after the match result.
- Measure from `runtime.position` or `physical_position()`, never `target.position` (that is the birthplace).
- Added cost on the 256-character Domination server: at most **0.5 ms** a tick on average and **1 ms** at the 99th percentile, for all vehicle work together.
- Every route and value comes from 2.12 files and stays private. No coordinates, tokens, item numbers, real player names or claude.ai links in commits. A missing input fails clearly.
- Not here: rockets, helicopters, defender trucks, gun ports.
- Shared Mac: `nice -n 15`, `CARGO_BUILD_JOBS=2`, `CARGO_INCREMENTAL=0`, `--test-threads 2`, a private `CARGO_TARGET_DIR` deleted afterwards.
- Every task ends with `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, the full `cargo test` (all with `--manifest-path gameplay/Cargo.toml`), `python3 tools/check_public_tree.py`, and its real-map run. Commit trailer: `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>`, no session links.

"Run `x`" means `cargo test --manifest-path gameplay/Cargo.toml x -- --test-threads 2`: once before the code, where it must fail, and once after, where it must pass.

## Review Focus

1. A player gets in and out of a moving vehicle, or presses the wheel key twice: they are never stuck in a seat, and never in one the bot still holds. Pinned in Tasks 3 and 4.
2. The vehicle goes while its driver is shown in the back: destroyed, delivered, respawned or the map changes. No seat, grant or drive survives. Pinned in Tasks 3 and 4.
3. A client joins, or returns from the deploy screen, while a bot drives: it sees the vehicle where it is now and the bot in the seat it is shown in. Pinned in Task 3.
4. A bridge or a slope: the vehicle stays on the ground its wheels are on, and never drops to the terrain under a bridge. Pinned in Task 2.
5. A slow tick (0.9 s): the vehicle doesn't jump, pass through a gate, or run over a teammate it would have stopped for. Pinned in Tasks 2 and 4.

---

## File Structure

| File (under `gameplay/src/`) | Task | Responsibility |
|---|---|---|
| `vehicle_routes.rs` (new) | 1 | Route document, checks, lookup |
| `tools/extraction/project-retail-v212-vehicle-routes.py` (new, repository root) | 1 | Study output and placed structures to route document |
| `vehicle_driving.rs` (new) | 2 | One vehicle along one line; pure |
| `bot_ground_seats.rs` (new) | 3 | A bot boards, changes seat in, is shown in and leaves a vehicle |
| `events/ground_seat_room.rs` (new) | 3 | A player's request for a bot's place in a vehicle |
| `bot_vehicles.rs` (new) | 4, 7, 8, 10, 11 | State, tick, yielding, crews, deliveries |
| `dev_placement_drive.rs` (new) | 4 | The lab's "drive this" request |
| `vehicle_contacts.rs` (new) | 5 | Who is in a vehicle's way; the damage a bot driver does |
| `bot_road_breach.rs` (new) | 6 | Breach jobs for Escort roads |

Each has a `*_tests.rs` beside it. `docs/bot-crews.md` gains one section per behaviour.

### Private data

| What | Where |
|---|---|
| Study routes and maps | `mag-recomp-server/local/bot-routes-20261224/<map>.routes.json`, `.png`, scripts in `scripts/` |
| Projected route documents | `mag-recomp-server/local/bot-routes-v2/<map>.json` |
| Run scripts | `mag-recomp-server/local/lab/bot-vehicles/` (start from `../bot-crew-maps/sim.sh` and `cost.sh`) |

The server gets routes one way only: a match profile row names a file in an optional `vehicle_routes` member, as it names `map_border`. For a headless run, copy the unpacked bundle directory and add the member. For test212, build a new private data bundle with `tools/data-bundle.py`. No route file enters the repository.

### Merging with the open branches

Order: **`feat/v212-bot-gunners`, then `feat/v212-bot-turrets`** (as already ruled), then this branch merges the result and goes on. Merge once before Task 4 if they are ready, and in any case before Task 9.

| File | Other branch | Here | Resolution |
|---|---|---|---|
| `bot_crews.rs` | turrets | not touched; `free_for_crew` and `follows_order` become `pub(crate)` in Task 7 | keep theirs, repeat the visibility change |
| `tick_timing.rs`, `world_tick.rs` | gunners adds `BotsGunners` | Task 4 adds `BotsVehicles` | keep both; correct the length of `Phase::ALL` |
| `bot_shots.rs`, `bot_gunners.rs`, `hospital_turrets.rs`, `bot_firearms.rs` | gunners | only Task 9, after the merge | none before |
| `character_seats.rs`, `bot_seats.rs`, `lib.rs`, `resources.rs`, `docs/bot-crews.md` | either | Tasks 3 and 4 | both sides add; keep both |

---

### Task 1: Route files

**Files:**
- Create: `gameplay/src/vehicle_routes.rs`, `gameplay/src/vehicle_routes_tests.rs`, `tools/extraction/project-retail-v212-vehicle-routes.py`, `tests/test_retail_v212_vehicle_routes.py`
- Modify: `gameplay/src/match_profiles.rs` (`Source`, `paths_mut`, `Loaded`, the load block beside `map_border`, `SelectMatchProfile`'s install, both test constructions and the member list in `every_relative_member_resolves_against_the_manifest_directory`), `gameplay/src/lib.rs` (`mod`, `Engine::vehicle_routes: Option<Arc<Routes>>`), `gameplay/src/resources.rs`, `docs/worker-match-profiles.md`

**Interfaces:**
- Consumes: `ground_vehicles::Catalog::vehicle(index) -> Option<&Creation>`; `map_border::Borders` as the pattern for `load` and `bind`.
- Produces:

```rust
pub const FORMAT: &str = "mag_vehicle_routes";                       // schema_version 1, source_set "retail-v2.12"
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)] #[serde(rename_all = "snake_case")]
pub(crate) enum VehicleKind { Escort, Apc }
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)] #[serde(rename_all = "snake_case")]
pub(crate) enum Goal {
    /// The Arrival of this objective token.
    Delivery(u32),
    /// The objective or post of this object index.
    Objective(u16),
    /// The bunker line in front of the squad's first objective.
    BunkerLine,
}
/// What must hold for a route to be open.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)] #[serde(deny_unknown_fields)]
pub(crate) struct Need { pub objective: u16, pub destroyed: bool }   // false: must stand (a bridge)
#[derive(Debug)]
pub(crate) struct Route {
    pub name: String,
    pub vehicle: u16,
    pub kind: VehicleKind,
    pub goal: Goal,
    /// 0 for the main road; others in the order to try them.
    pub alternative: u8,
    pub needs: Vec<Need>,
    /// Vehicles this route goes round while they stand at their start.
    pub parked: Vec<u16>,
    /// Half width and half length of the body it was computed for, metres.
    pub half_extents: [f64; 2],
    /// Ground points on the vehicle's origin line, 0.5 to 5 m apart.
    pub points: Arc<[[f64; 3]]>,
}
#[derive(Debug)] pub(crate) struct Routes { /* private */ }
impl Routes {
    pub(crate) fn load(path: &Path) -> io::Result<Self>;             // at most 4 MiB
    pub(crate) fn bind(&self, map: &str, vehicles: &ground_vehicles::Catalog) -> Result<(), &'static str>;
    /// The routes of `vehicle` to `goal`, main road first.
    pub(crate) fn to(&self, vehicle: u16, goal: Goal) -> impl Iterator<Item = &Arc<Route>> + '_;
    pub(crate) fn of(&self, vehicle: u16) -> impl Iterator<Item = &Arc<Route>> + '_;
    pub(crate) fn named(&self, name: &str) -> Option<&Arc<Route>>;
}
```

- [ ] **Step 1: Write the failing Rust tests** with synthetic documents:

```rust
#[test] fn a_document_loads_and_orders_a_vehicles_roads_by_alternative() {}
#[test] fn a_bad_document_is_refused() {
    // unknown field, other source_set, schema 2, two routes of one name, two of one vehicle, goal and
    // alternative, one point, a step of 0.4 m or 5.1 m, NaN, a point outside 0..=2048 in x or z, half extent <= 0
}
#[test] fn routes_bind_only_to_their_own_map_and_vehicles() {
    // "vehicle_routes_map_mismatch", "vehicle_routes_unknown_vehicle",
    // "vehicle_routes_start_elsewhere" (first point over 3 m from the vehicle's catalog pose in x/z)
}
#[test] fn a_profile_without_routes_loads_as_before() {}
#[test] fn selecting_a_profile_installs_its_routes_and_the_next_one_removes_them() {}
```

- [ ] **Step 2: Implement** the module and the profile member; run `vehicle_routes` and `match_profiles`.
- [ ] **Step 3: Write the failing Python tests** for the projector on a synthetic study file, spawn catalog and placed-structure file: names become fields; a wall across the road at half length becomes `{"objective": N, "destroyed": true}`; a deck under the wheels becomes `destroyed: false`; a wall the outline misses is no need; two walls of one objective are one need; an unknown name form fails; the same input gives the same bytes.
- [ ] **Step 4: Implement the projector.** Arguments: `--study`, `--ground-catalog`, `--acquisition-control` or `--goals` (goal name to object index), `--placed-structures`, `--output`. A structure is met where the body's outline (its two half extents, 0.4 to 2.0 m above the point) crosses a triangle at any point or halfway between two. A label that is no objective (`hulk-…`, `hospital-…`) in the way is an error, not a need.
- [ ] **Step 5: Project all nine maps privately.** For each, a one-second headless run with `MAG_SIM_PLACED_STRUCTURES` gives the standing structures. **Pass:** every route projects; the study's `needs_breach` flag and "has a need" agree, or each difference is explained in the private log; the list of vehicles and goals without a route equals the gaps named at the top of this plan. Load every document through a server start.
- [ ] **Step 6: Commit** `feat(gameplay): load prepared vehicle routes with a match profile`.

---

### Task 2: The driving core

**Files:**
- Create: `gameplay/src/vehicle_driving.rs`, `gameplay/src/vehicle_driving_tests.rs`
- Modify: `gameplay/src/lib.rs` (one `mod` line)

**Interfaces:**
- Consumes: `acquisition_ground_runtime::Pose { position: CharacterPosition, rotation: [f32; 4] }`. Nothing else of the engine.
- Produces:

```rust
/// The prepared line with its length and the speed each part allows.
#[derive(Debug)] pub(crate) struct Track { /* private */ }
impl Track {
    pub(crate) fn new(points: Arc<[[f64; 3]]>) -> Result<Self, &'static str>;
    pub(crate) fn length(&self) -> f64;
    /// The ground point `s` metres along.
    pub(crate) fn at(&self, s: f64) -> [f64; 3];
    /// Metres along of the nearest point, and how far off it is on the ground plane.
    pub(crate) fn nearest(&self, from: [f64; 3]) -> (f64, f64);
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Body { pub half_width: f64, pub half_length: f64, /** Origin above the ground. */ pub clearance: f64 }
/// What the surroundings allow in this step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Allowed {
    /// The front of the body must not pass this far along.
    pub stop_at: Option<f64>,
    pub top_speed: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moved { pub pose: Pose, pub speed: f64, pub throttle: f32, pub brake: bool, pub arrived: bool }
#[derive(Clone, Debug)] pub(crate) struct Drive { /* private */ }
impl Drive {
    /// Begin where the vehicle stands. Errors: "vehicle_too_far_from_route" (over 12 m),
    /// "vehicle_faces_away_from_route" (over 100 degrees, unless within 3 m of the start).
    pub(crate) fn start(track: Arc<Track>, body: Body, pose: Pose) -> Result<Self, &'static str>;
    /// `ground(point)` is the height under a point near it, or None.
    /// `elapsed` is cut to 100 ms. Error: "no_ground_under_vehicle"; nothing moves then.
    pub(crate) fn step(&mut self, allowed: Allowed, elapsed: Duration,
        ground: impl FnMut([f64; 3]) -> Option<f64>) -> Result<Moved, &'static str>;
    /// Go back this many metres along the line, then stand.
    pub(crate) fn back_up(&mut self, metres: f64);
    pub(crate) fn along(&self) -> f64;
    pub(crate) fn speed(&self) -> f64;
    /// Metres needed to stop from the present speed.
    pub(crate) fn stopping_distance(&self) -> f64;
    /// The four corners of the body at `s`, on the ground plane: front left, front right, rear right, rear left.
    pub(crate) fn outline(&self, s: f64) -> [[f64; 2]; 4];
    pub(crate) fn track(&self) -> &Arc<Track>;
}
pub(crate) const CRUISE_MPS: f64 = 9.0;
pub(crate) const WALKING_MPS: f64 = 1.5;
pub(crate) const CREEP_MPS: f64 = 1.0;
```

Rules the tests fix: speeds up at 2.5 m/s², brakes at 4 m/s² for a stop and for a slower part ahead. Sideways acceleration on bends at most 3 m/s². Above 10° of slope the limit falls evenly to 5 m/s at 25°. Heading is the direction between the line at `s - 0.6 × half_length` and `s + 0.6 × half_length`, and turns at most `max(speed, 1) / 5` radians a second. Pitch and roll come from the ground under the four wheels at 0.8 of the half extents, each changing at most 40° a second. Height is the mean of the four plus `clearance`. A start to the side of the line runs in at 1 m per 5 m driven. The position is kept unrounded.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn it_covers_a_straight_road_at_cruise_and_stops_at_the_end() {
    // 300 m, 50 ms steps: never over 9.0 m/s, no step longer than 0.5 m, 33 s <= time <= 45 s,
    // arrived once, speed 0, front within 0.5 m of the line's end
}
#[test] fn it_slows_before_a_bend_and_not_in_it() { /* v*v/r <= 3.0 + 0.1 on a 6 m radius */ }
#[test] fn it_slows_on_a_slope_and_leans_with_the_ground() { /* 20 degrees: pitch within 1 degree, wheels within 0.1 m of the ground */ }
#[test] fn a_stop_ahead_is_kept_to_from_full_speed_and_released_again() { /* stop_at 25 m ahead: front never past it */ }
#[test] fn a_stop_too_near_brakes_as_hard_as_allowed_and_never_backs_up() {}
#[test] fn a_slow_tick_moves_it_no_farther_than_two_ticks_would() { /* elapsed 900 ms */ }
#[test] fn the_wheels_stay_on_a_bridge() { /* ground() offers the deck near the asked height; the bed 6 m below is never chosen */ }
#[test] fn without_ground_it_stands_still_and_says_so() {}
#[test] fn it_joins_from_the_side_and_part_way_and_refuses_from_too_far() {}
#[test] fn it_backs_up_and_drives_on() {}
#[test] fn one_million_short_steps_do_not_drift_from_the_line() { /* loop of 400 m, off-line error < 0.01 m */ }
#[test] fn the_same_steps_give_the_same_poses() {}
```

- [ ] **Step 2: Implement; run `vehicle_driving`.**
- [ ] **Step 3: Real data.** An `#[ignore]` test reads `MAG_VEHICLE_ROUTES_DIR` (route documents, or the study files until Task 1 is done), drives every line over flat ground at its own points' height, and prints one row each. **Pass:** all arrive; no step over 0.5 m; no turn over 60° a second; average speed 5 to 9 m/s.
- [ ] **Step 4: Commit** `feat(gameplay): drive one vehicle along a prepared line`.

---

### Task 3: Bots in vehicle seats, and giving them up

**Files:**
- Create: `gameplay/src/bot_ground_seats.rs`, `gameplay/src/bot_ground_seats_tests.rs`, `gameplay/src/events/ground_seat_room.rs`
- Modify: `gameplay/src/character_seats.rs`, `gameplay/src/bot_seats.rs` (`vacate_bot_seat`, `release_bot_seat`), `gameplay/src/bot_registry.rs` (one broadcast function), `gameplay/src/ground_seats.rs`, `gameplay/src/ground_exits.rs`, `gameplay/src/ground_vehicles.rs`, `gameplay/src/ground_turrets.rs`, `gameplay/src/events/seats.rs`, `gameplay/src/events/mod.rs`, `gameplay/src/acquisition_ground_effects.rs`, `gameplay/src/acquisition_delivery.rs`, `gameplay/src/lib.rs` (`mod`)
- Test also: `gameplay/src/character_seats_tests.rs`, `acquisition_delivery_tests.rs`, `acquisition_ground_effects_tests.rs`, `ground_vehicle_exit_tests.rs`

**Interfaces:**
- Consumes: `bot_seats::{BotExit, living}`, `BotRegistry::place_seated`, `ground_seats::transition_with_turret`, `hospital_turrets::Runtime::{mount_bot, bot_grant, revoke}` (`Vehicle::turret` is this type), `events::bunker_seats` as the pattern.
- Produces:

```rust
// character_seats.rs
pub(crate) struct BotSeat { pub seat: SeatIdentity, /** Where clients see it, if not there. */ pub shown_at: Option<SeatIdentity>, pub since: Duration }
impl BotSeat { pub(crate) fn at(seat: SeatIdentity, since: Duration) -> Self; }   // shown() = shown_at.unwrap_or(seat)
pub(crate) struct SeatHolder { /* as today */ /** A seat kept by a driver clients see elsewhere. */ pub(crate) unseen: bool }
/// seat_holders() yields the shown seat, then the held one with `unseen: true` if it differs.
pub(crate) fn ground_occupants(&self, vehicle: u16, count: Count) -> impl Iterator<Item = SeatHolder> + '_;

// events/seats.rs, split out of ground_mount with the codes in today's order
pub(crate) struct GroundMountRequest { pub vehicle: u16, pub seat: u8, pub character: u32, pub accepted_route: bool, pub history_available: bool }
pub(crate) fn ground_mount_denial(&self, actor: &Active, request: &GroundMountRequest, count: Count, now: Duration) -> Option<&'static str>;
/// The same without the position and history checks: could this player have the seat if they were at the door?
pub(crate) fn may_have_ground_seat(&self, actor: &Active, vehicle: u16, seat: u8, now: Duration) -> bool;

// bot_ground_seats.rs. Each records first, then changes the seat, then tells the clients.
/// Into a seat of a vehicle, from on foot or from another seat of it. `shown_at` only with the driver's seat.
pub(crate) fn seat_bot_in_vehicle(&mut self, bot: u16, seat: PassengerSeat, shown_at: Option<u8>, reason: &'static str, now: Duration, wall: u64) -> Result<(), &'static str>;
/// Out beside the vehicle, or removed until the next wave if no place is clear.
pub(crate) fn bot_leaves_vehicle(&mut self, bot: u16, reason: &'static str, now: Duration, wall: u64) -> Result<BotExit, &'static str>;
/// The bot at the wheel, wherever it is shown.
pub(crate) fn bot_driver(&self, vehicle: u16) -> Option<Crew>;
pub(crate) fn free_ground_passenger_seat(&self, vehicle: u16) -> Option<u8>;
/// Put everyone aboard where the vehicle is now: bots, and players whose place the server keeps.
pub(crate) fn carry_occupants(&mut self, vehicle: u16, now: Duration) -> Result<(), &'static str>;

// events/ground_seat_room.rs, called where make_room_for_player is
pub(crate) fn make_ground_room_for_player(&mut self, decoded: &DecodedEvent<'_>, accepted_owner_route: bool, now: Duration, wall: u64) -> Result<(), &'static str>;
```

Rules:
- `make_ground_room_for_player` acts only when a bot sits in that vehicle, so it needs no setting: no bot sits in one while the setting is unset. It asks `ground_mount_denial(.., Count::PlayersOnly, ..)` and moves nobody for a player who would be refused.
- Wheel or gun asked for: the bot takes a free passenger seat, its shown one first, else gets out. A passenger seat or a full vehicle: a passenger bot goes first, then the gunner, then the driver. A life that begins aboard counts as such a request.
- Occupancy counts characters, so `ground_occupancy_full` and `ground_seat_reserved_for_other_squads` skip `unseen` rows. Seat checks don't. The most people a vehicle takes is no more than its passenger seats, so a seat to be shown in is always free when a place is.
- `ground_bot_driver` reads the held seat. Every encoder writes `SERVER_OWNER` for a bot driver; a gunner bot is the turret's owner, as at a bunker.
- Clients that know the vehicle but not the bot get the gun's owner alone, as `broadcast_bot_seat_packets` does for hospitals (`broadcast_bot_ground_packets`, gated on `ground_vehicle_batch`).
- `ground_turret_snapshot` includes a bot at the gun, so late joiners see it taken. `active_ground_gunners` stays players only: its callers revoke players' grants, and a bot's goes through `vacate_bot_seat`.
- `current_ground_exit(&self, vehicle: &Creation, character: u16, catalog: &SpawnCatalog, squad: u16)` replaces the form that takes `&Active`, and `on_foot_points` takes the same catalog and squad. A player passes its `squad_catalog`, a bot the engine's `spawn_catalog`.

- [ ] **Step 1: Write the failing tests.** Fixture: `character_seats_tests::fixture` with an Escort and an APC of the synthetic ground catalogs and `with_vehicles(Some("emplacement,turret,ground"), ..)`. Extend it here; Tasks 4, 5 and 9 use it as `bot_ground_seats::tests::fixture(kind: VehicleFixture) -> (Engine<Vec<u8>>, u16 /* vehicle */, u16 /* bot */)`.

```rust
#[test] fn a_bot_takes_the_wheel_the_gun_and_a_passenger_seat_and_leaves_each() { /* record, seat, turret grant, packet */ }
#[test] fn a_driver_shown_in_the_back_keeps_both_seats_and_counts_once() {}
#[test] fn the_server_stays_owner_of_a_vehicle_a_bot_drives() { /* live updates and the creation batch */ }
#[test] fn a_player_asks_for_the_wheel_and_has_it_in_their_next_update() {
    // bot shown at the wheel, and shown in the back; the bot's update is queued before the player's grant;
    // ground_driver_owner == player; the bot is a passenger; asking twice changes nothing more
}
#[test] fn a_player_asks_for_the_gun_and_has_it() {}
#[test] fn a_player_who_may_not_have_the_seat_moves_nobody() { /* enemy, dead, other squad's APC, too far away, already seated elsewhere */ }
#[test] fn a_full_vehicle_makes_room_for_a_player_on_foot_and_one_who_spawns_in_it() { /* passenger bot, then gunner, then driver */ }
#[test] fn a_vehicle_full_of_players_refuses_as_today() {}
#[test] fn a_player_always_gets_out_beside_a_bot_driver() { /* standing, and 0.5 m after the last pose */ }
#[test] fn a_bot_without_a_clear_exit_comes_back_with_the_wave() {}
#[test] fn a_dead_or_retired_bot_frees_the_wheel_the_gun_and_the_shown_seat() {}
#[test] fn a_vehicle_that_dies_kills_its_bots_and_one_that_is_delivered_lets_them_out() { /* mixed with players; exits don't overlap; one credit each */ }
#[test] fn a_client_that_joins_late_sees_the_shown_seat_the_gun_and_the_present_pose() {}
#[test] fn everyone_aboard_moves_with_the_vehicle_and_does_not_fall() {}
#[test] fn a_new_match_or_map_leaves_no_bot_in_a_vehicle() {}
#[test] fn a_failed_record_changes_nothing() { /* for each of the two operations */ }
#[test] fn without_bots_aboard_every_ground_seat_answer_is_as_before() { /* the denial codes in today's order */ }
```

- [ ] **Step 2: Split `ground_mount_denial` out** with the existing tests green and unchanged (`ground_`, `domination_ground_driver`, `acquisition_delivery`). Commit `refactor(gameplay): one check for who may have a vehicle seat`.
- [ ] **Step 3: Implement the rest; run `bot_ground_seats`, `character_seats`, `ground_`, `acquisition_`, `bot_seats`, `bot_crews`.**
- [ ] **Step 4: Real-map run.** Movement and choosing haven't changed, so this only shows nothing broke: one 300 s Domination and one Acquisition run with `turrets`. **Pass:** no tick errors, no evictions, no `bot_seat` record naming a vehicle, gunner counts within the spread of the base commit's runs.
- [ ] **Step 5: Commit** `feat(gameplay): seat bots in ground vehicles and give players their place`.

---

### Task 4: One Escort driven on request

The shortest way to something visible: no crew choosing, no breaching.

**Files:**
- Create: `gameplay/src/bot_vehicles.rs`, `gameplay/src/bot_vehicles_tests.rs`, `gameplay/src/dev_placement_drive.rs`
- Modify: `gameplay/src/protocol_v212/live.rs` and `live_tests.rs`, `gameplay/src/client_protocol_tests.rs`, `gameplay/src/lib.rs`, `gameplay/src/resources.rs`, `gameplay/src/tick_timing.rs`, `gameplay/src/world_tick.rs`, `gameplay/src/acquisition_ground_runtime.rs`, `gameplay/src/acquisition_delivery.rs`, `gameplay/src/bot_registry.rs` (`clear_bot_world`), `gameplay/src/match_profiles.rs` (`SelectMatchProfile`), `gameplay/src/dev_placement.rs`, `gameplay/src/headless_sim.rs` and tests, `docs/headless-simulation.md`, `docs/retail-v212-integration.md`, `docs/bot-crews.md`

**Interfaces:**
- Consumes: Tasks 1 to 3; `StructureObstacles::raycast(start, end, &mut budget)`, `CollisionWorld::raycast_segment_bounded`, `OwnerDynamics::encode_relay`, `ArrivalRequest`, `linked_escort` (becomes `pub(crate)`), `Setup::arrival_triggers`, `queue_acquisition_structural_state(index, ObjectiveState::Completed)`.
- Produces:

```rust
// live.rs: BotCrews { pub turrets: bool, pub escorts: bool }   (Task 10 adds apcs)
//   escorts without the `ground` family: "v212_bot_crews_require_ground"
// lib.rs: a selected Acquisition row without routes under `escorts`: match_configured["v212_bot_escorts"] = "no_routes";
//   with them: "on", and "vehicles_without_route": [indices]
// acquisition_ground_runtime.rs: the server's own driver. Sets pose and controls, keeps the last two positions
// for driver_motion(), and spends no client movement credit.
pub(crate) fn drive(&mut self, key: Key, pose: Pose, throttle: f32, brake: bool, now_ms: u64) -> Result<(), &'static str>;
// bot_vehicles.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub(crate) enum Why { Requested, Crew }
pub(crate) struct Trip { pub vehicle: Key, pub driver: Crew, pub route: Arc<Route>, pub drive: Drive, pub why: Why, pub waits_for: Option<Wait>, pub waiting_since: Option<Duration> }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub(crate) enum Wait { Boarding(u16), Road(u16), Vehicle(u16), Teammate(u16), Player(u16) }
#[derive(Default)] pub(crate) struct Vehicles { pub(crate) trips: BTreeMap<u16, Trip>, /* yields, crews (Task 7) */ }
pub(crate) fn start_trip(&mut self, vehicle: u16, driver: u16, route: &Arc<Route>, why: Why, now: Duration, wall: u64) -> Result<(), &'static str>;
pub(crate) fn end_trip(&mut self, vehicle: u16, reason: &'static str, now: Duration, wall: u64) -> Result<(), &'static str>;
pub(crate) fn tick_bot_vehicles(&mut self, now: Duration, wall: u64) -> Result<(), &'static str>;   // Phase::BotsVehicles, "bots.vehicles", right after BotsCrews
pub(crate) fn road_open(&self, route: &Route) -> Result<(), u16 /* objective */>;
pub(crate) fn forget_vehicles(&mut self);
```

Each tick, for each trip in vehicle order: end it if the vehicle's generation, its working state or its driver is gone, or a player has the wheel; look at players; look ahead; `Drive::step`; `Runtime::drive`; `carry_occupants`; queue one relay packet to clients that have the vehicle. Records: `bot_drive` with `started`, `waiting`, `moving`, `ended` and a reason; never one per tick.

Looking ahead reaches `stopping_distance() + 3 m`. It casts six rays from the body's front (left, middle, right; 0.5 and 1.5 m up) along the line against `StructureObstacles`, and stops 2 m short of a hit. Ground: four rays, 1.5 m above to 2.5 m below the line's height, against the map and the structures; the highest hit counts. One shared work limit per tick; when it runs out, vehicles not yet done stand until the next tick, which starts with them.

**Players:** an entitled player aboard, or on foot within **10 m**, has the driver shown in the back (`seat_bot_in_vehicle` with `shown_at`); with neither for 3 s it is shown at the wheel again. A player on foot within 10 m whose distance is closing at 1 m/s or more also brings the vehicle to walking pace, for at most 10 s per approach. A player whose mount request was granted in the last 2 s holds it still. When a player takes the wheel: the trip ends as `player_took_wheel`, no pose is sent again, and the others get throttle 0 once.

**Delivery:** when the origin is inside the trigger box or the line ends, the driver files `ArrivalRequest { player: bot, .. }`. `plan_acquisition_delivery_reward` already gives no reward to a bot. A deferred delivery (no clear exits) is asked for again each second.

**The lab request:** `{"id":..,"drive":{"vehicle":V,"route":"NAME","bot":N}}`. `route` absent: the main road. `bot` absent: the nearest free living bot of the team. `"open_road":true` first queues the needs that must be destroyed, as the headless `MAG_SIM_COMPLETE_STRUCTURALS` does. `"stop":true` ends the trip. The request takes the bot from other work, seats it wherever it stands, and needs `escorts` (or `apcs`) in the setting.

**The survey:** `MAG_SIM_DRIVE_ROUTES=all` or a comma-separated list of names, headless only. It drives each route once from the vehicle's catalog pose, one at a time per vehicle, ignoring the structures in the route's own `needs`, and records `sim_route_survey`: arrived, seconds, longest step, steepest pitch and roll, largest wheel gap to the ground, and every place where the body's outline at 0.5 and 1.5 m crosses the map or a structure that isn't in `needs`.

- [ ] **Step 1: Write the failing tests** (a straight synthetic road, a gate and a trigger box):

```rust
#[test] fn bot_crews_take_turrets_and_escorts_and_refuse_the_rest() {}
#[test] fn a_requested_escort_drives_its_road_and_is_delivered() { /* Arrival Completed, bots out, vehicle state delivered, no reward */ }
#[test] fn clients_get_one_driver_pose_a_tick_and_none_while_it_stands() { /* a standing vehicle: one update, then silence */ }
#[test] fn a_gate_that_closes_ahead_stops_it_short_and_opening_it_lets_it_go() { /* closes 12 m ahead at 9 m/s: never touched */ }
#[test] fn a_player_boards_while_it_pulls_away() { /* it stands within the braking distance, the player is seated, it goes on after 2 s */ }
#[test] fn a_player_takes_the_wheel_at_full_speed() { /* 9 m/s: same event; no server pose after it; the player's next report is accepted; bot is a passenger */ }
#[test] fn the_driver_is_shown_in_the_back_while_an_entitled_player_is_near_or_aboard() {}
#[test] fn an_enemy_or_a_player_of_another_squads_apc_slows_and_shows_nothing() {}
#[test] fn a_player_who_circles_the_vehicle_does_not_hold_it_for_ever() {}
#[test] fn a_trip_ends_when_the_driver_dies_is_retired_or_the_vehicle_is_destroyed() { /* no packet names the old generation */ }
#[test] fn a_slow_tick_does_not_push_it_through_a_gate() { /* 900 ms */ }
#[test] fn nothing_moves_after_the_result_or_a_new_profile() {}
#[test] fn unset_the_tick_does_no_work_and_the_request_is_refused() {}
#[test] fn the_survey_drives_each_named_route_once() {}
```

- [ ] **Step 2: Implement; run `bot_vehicles`, `dev_placement`, `headless_sim`, `live`, `tick_timing`.**
- [ ] **Step 3: Write the private scripts** `survey.sh CHECKOUT MODE PROFILE` and `drive.sh`, and add the 2.12 Interdiction arguments to the copied `sim.sh`.
- [ ] **Step 4: Survey the three Acquisition maps**, main roads and alternatives. **Pass, per route:** arrives; longest step at most 0.5 m; pitch and roll at most 30°; wheels within 0.3 m of the ground on average and 0.6 m at worst; no crossing beyond the last 5 m. A route that fails is left out of the documents and listed; the pass for the task is every main road on VOZ and Subpen. Panama is reported, not required.
- [ ] **Step 5: Cost.** Three 300 s Acquisition runs with four Escorts driving. **Pass:** `bots.vehicles` at most 0.2 ms on average and 0.6 ms at p99.
- [ ] **Step 6: Commit** `feat(gameplay): a bot drives an Escort to its delivery on request`.

**Then lab check A (Task 13), before anything below is merged on top.** If the client doesn't show the vehicle moving well, or a player can't take the wheel, stop and settle that first.

---

### Task 5: People in the way

**Files:**
- Create: `gameplay/src/vehicle_contacts.rs`, `gameplay/src/vehicle_contacts_tests.rs`
- Modify: `gameplay/src/events/vehicle_collision.rs`, `gameplay/src/vehicle_collision.rs`, `gameplay/src/lib.rs` (`mod`), `docs/vehicle-impact-damage.md`

**Interfaces:**
- Consumes: `vehicle_collision::{Rules, MotionSample}` with `Rules::raw_damage`, `closing_speed`, `estimated_velocity`; `plan_human_damage`, `plan_bot_damage`, `plan_vehicle_impact_death_notice`, `bot_firearm_kd::Plan::prepare`, `actor_grid`. No name from Tasks 1 to 4.
- Produces:

```rust
/// A person near the vehicle's path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InTheWay { pub character: u16, pub teammate: bool, /** Metres in front of the body, 0 in contact. */ pub ahead_m: f64 }
/// Everyone on foot whose body (0.4 m round, 1.9 m high) meets the area swept from `from` to `to`.
/// Each outline is front left, front right, rear right, rear left; `floor` and `height` bound it upwards.
pub(crate) fn people_in_the_way(&self, vehicle: u16, from: [[f64; 2]; 4], to: [[f64; 2]; 4], floor: f64, height: f64) -> Vec<InTheWay>;
pub(crate) struct RunOver { pub vehicle: u16, pub driver: Crew, pub victim: u16, pub speed_mps: f32 }
/// Damage by a bot's vehicle, recorded and made. Ok(false): no effect (too slow, just got out, hit already).
pub(crate) fn run_over(&mut self, hit: RunOver, now: Duration, wall: u64) -> Result<bool, &'static str>;
```

`run_over` refuses a teammate with `run_over_teammate` whatever the friendly-fire setting. It uses the player report's own rules: minimum speed, `recent_occupant`, downed victims, notice and statistics. One victim is hit at most once per second by one vehicle. The part of `events/vehicle_collision.rs` after the checks on the reporter becomes a shared function so both do the same sum. Without `--vehicle-collision-rules`, `run_over` answers `vehicle_collision_rules_missing` and Task 7 refuses to start with `escorts` (`v212_bot_crews_require_vehicle_collision_rules`).

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn it_finds_people_in_the_swept_area_and_nobody_beside_above_or_seated() { /* a bridge above; 0.1 m beside; a passenger */ }
#[test] fn an_enemy_player_hit_at_9_mps_dies_and_the_bot_is_named_and_credited() {}
#[test] fn an_enemy_bot_is_hurt_by_the_same_sum_as_a_player_report_gives() {}
#[test] fn a_teammate_is_never_hurt_at_any_speed_or_friendly_fire_setting() {}
#[test] fn below_the_minimum_speed_and_just_after_getting_out_nothing_happens() {}
#[test] fn a_downed_enemy_is_finished_off_as_a_player_driver_would() {}
#[test] fn one_contact_hurts_once() {}
#[test] fn a_failed_record_changes_nobody() {}
#[test] fn player_reports_answer_as_before() { /* existing vehicle_collision tests unchanged */ }
```

- [ ] **Step 2: Implement; run `vehicle_co`, `death_notifications`, `bot_firearm_kd`.** Its real-map run is Task 7's, where it is first used.
- [ ] **Step 3: Commit** `feat(gameplay): a bot's vehicle runs over enemies and never teammates`.

---

### Task 6: Breach jobs for Escort roads

**Files:**
- Create: `gameplay/src/bot_road_breach.rs`, `gameplay/src/bot_road_breach_tests.rs`
- Modify: `gameplay/src/bot_breach.rs` (`Book::jobs`, `instead_of`), `gameplay/src/lib.rs` (`mod`), `docs/bot-breach-order.md`

**Interfaces:**
- Consumes: `Book::instead_of(squad, lane)`, `refresh_breach`, `objective_world.state(index)`. Needs are plain indices, so nothing from Task 1.
- Produces:

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Job { pub vehicle: u16, pub team: u8, /** What must be destroyed, in road order. */ pub obstacles: Vec<u16>, pub since: Duration }
#[derive(Clone, Copy, Debug)] pub(crate) struct Helper { pub squad: u16, pub team: u8, pub human_order: bool, pub distance_m: f64 }
#[derive(Default)] pub(crate) struct Jobs { /* private */ }
impl Jobs {
    /// Add or replace the job for a vehicle; keeps `since` while any of its obstacles is the same.
    pub(crate) fn set(&mut self, job: Job);
    pub(crate) fn clear(&mut self, vehicle: u16);
    /// One squad per job, a second after 90 s; squads with a player's order only if no other is left.
    pub(crate) fn assign(&mut self, squads: &[Helper], standing: impl Fn(u16) -> bool, now: Duration);
    /// The first obstacle still standing on the squad's road.
    pub(crate) fn work_of(&self, squad: u16) -> Option<u16>;
    pub(crate) fn waited(&self, vehicle: u16, now: Duration) -> Option<Duration>;
}
```

`Book::instead_of` answers `jobs.work_of(squad)` first. So the existing charge planting, spawn ranking and order display follow without a change. A job reads the live state, so a repaired obstacle is work again, and it has no give-up time. The old plan with its five minutes stays for everything else. A squad keeps its job until it is done or cleared. Record: `bot_road_breach` with `opened`, `assigned`, `second_squad`, `repaired`, `cleared`.

- [ ] **Step 1: Write the failing tests:** one squad at once and a second at 90 s, not at 89 s; the nearest squad first; a player-led squad with an order last; the obstacles in road order; one repaired behind the first standing one is worked again; no end after 20 minutes; two jobs never share a squad while another is free; cleared on delivery, map change and result; without jobs every answer of `instead_of` is as before.
- [ ] **Step 2: Implement; run `bot_road_breach`, `bot_breach`, `bot_squad_orders`.**
- [ ] **Step 3: Check on a real map that bots can break what they are sent to.** The logged match gave up on all seven VOZ barricades. In a private headless run, set one job per Escort by hand at match start, for 900 s on VOZ and Subpen. Count per obstacle: time until destroyed, charges planted, walks that failed and why. **Pass:** every obstacle on a main road falls within 5 minutes of a squad's assignment in at least two of three runs. If one can't be reached or planted, fix that here (its approach point or plant spot), since every later task depends on it.
- [ ] **Step 4: Commit** `feat(gameplay): keep breaking what stands on an Escort's road`.

---

### Task 7: Escort crews

**Files:**
- Modify: `gameplay/src/bot_vehicles.rs`, `gameplay/src/bot_vehicles_tests.rs`, `gameplay/src/bot_crews.rs` (visibility of `free_for_crew`, `follows_order` only), `gameplay/src/protocol_v212/live.rs`, `docs/bot-crews.md`

**Interfaces:**
- Consumes: Tasks 4 to 6; `Controller::chains()`; `begin_registry_move`, `drop_cover`, `crew_walk` as `bot_crews::{plan_walk, send_gunner, release_walker}` use them.
- Produces:

```rust
pub(crate) enum Duty { Open, Walking { goal: CharacterPosition, since: Duration }, Aboard }
pub(crate) struct CrewPlace { pub seat: u8, pub crew: Option<Crew>, pub duty: Duty }
pub(crate) struct VehicleCrew { pub vehicle: Key, pub goal: Goal, pub places: Vec<CrewPlace>, pub open_since: Duration, pub ready_since: Option<Duration> }
/// Until when bots leave the vehicle to players, if they do now.
pub(crate) fn left_to_players(&self, vehicle: u16, now: Duration) -> Option<Duration>;
fn next_road(&self, vehicle: u16, goal: Goal, waited: Duration) -> Option<Arc<Route>>;
```

Rules:
- An Escort has a crew from the moment `linked_escort` names it (its capture is complete and it stands ready) until it is delivered or lost. Four places: wheel, gun, two passengers. The wheel is filled first.
- Who: `free_for_crew` bots of the team within **150 m** on foot, not a squad's last bot at an objective, first from squads without a player's order, then nearest. Two crews never hold the same bot; two Escorts are filled in vehicle order. At most one walk is planned per tick for all vehicles, and 4 looks a second.
- It sets off when a driver is aboard and either all places are filled or 15 s have passed, `left_to_players` is over, nobody is boarding, and the road is open.
- While `needs` stand: `Jobs::set`. The Escort waits at its start. After 90 s `next_road` offers an alternative whose needs are met.
- A player who takes the wheel keeps the Escort; bots aboard stay as passengers. When they leave it, the 20 s rule applies and then the crew fills up again from where it stands.
- The driver dies, is retired for a joining player, or its squad leader orders something else: the vehicle brakes to a stop, a passenger bot takes the wheel after 1 s, else a new one is sent. An order takes a bot only while the vehicle stands.
- Enemies in the swept area: `run_over`, no slowing. Teammates: stop 2 m short; after 5 s creep at `CREEP_MPS` while the body stays 0.5 m away from them, else keep waiting.
- `escorts` without collision rules refuses start-up (Task 5).

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn a_capture_calls_a_crew_that_drives_and_delivers() {}
#[test] fn it_waits_for_players_nearby_for_20_s_and_no_longer() {}
#[test] fn the_crew_comes_from_squads_without_a_players_order_first() {}
#[test] fn two_escorts_never_share_a_bot_and_two_crews_never_share_an_escort() {}
#[test] fn a_dead_driver_is_replaced_by_a_passenger_without_the_vehicle_rolling_on() {}
#[test] fn a_driver_replaced_by_a_joining_player_or_called_by_its_leader_hands_over() {}
#[test] fn it_waits_while_a_need_stands_and_a_repaired_one_opens_the_job_again() { /* repaired while driving: stops short of it */ }
#[test] fn after_90_s_it_takes_an_open_other_road() {}
#[test] fn it_does_not_slow_for_an_enemy_and_kills_them() { /* the speed is the same on both sides of the contact */ }
#[test] fn a_teammate_in_the_road_is_waited_for_then_crept_past_and_never_touched() { /* also one who runs in front at 5 m: braking plus no damage */ }
#[test] fn a_player_takes_over_and_leaves_and_bots_drive_on_from_there() {}
#[test] fn the_match_ends_while_driving_and_while_walking_to_it() {}
```

- [ ] **Step 2: Implement; run `bot_vehicles`, `bot_crews`, `bot_road_breach`.**
- [ ] **Step 3: Real maps.** VOZ and Subpen, three runs of 1800 s each with `turrets,escorts`. Count per Escort: captured, crew complete, road open, set off, delivered, lost and why; teammates hurt; enemies run over; bots left aboard. **Pass:** at least one delivery in two of three runs per map; at least 80% of the trips that set off either arrive or are destroyed by the enemy; no teammate hurt; nobody aboard a vehicle that is gone; tick p99 of `bots.vehicles` within 0.6 ms.
- [ ] **Step 4: Commit** `feat(gameplay): bots crew the Escorts they capture`.

---

### Task 8: Blocked, stuck and lost vehicles

**Files:**
- Modify: `gameplay/src/bot_vehicles.rs`, `gameplay/src/bot_vehicles_tests.rs`, `docs/bot-crews.md`

**Interfaces:**
- Produces: `fn vehicle_ahead(&self, vehicle: u16, drive: &Drive) -> Option<(u16, f64)>` (outlines from `ground_runtime` poses and the route's `half_extents`; never the full collision snapshot); `enum Unblock { Wait, OtherRoad(Arc<Route>), BackUp, GiveUp }`; `fn unblock(&self, trip: &Trip, now: Duration) -> Unblock`.

Rules, for a vehicle, closed gate or solid thing ahead: stand 3 m short. After **10 s** another road, joined at its nearest point if that is within 12 m; else back up 10 m once and try again; else, after **30 s** in all, the crew gets out and walks, and the vehicle is left for 60 s. A wait for a need being breached (`Jobs::waited` is `Some`) is no blockage: the crew stays. Two vehicles facing each other: the higher index backs up. Parked ones leave in the order in which their roads are free. A vehicle more than 45° on its side, or without ground under it, is given up at once. One left off its road by a player: see the question at the top; the recommended answer is the 12 m rule with a clear way back.

- [ ] **Step 1: Write the failing tests:** `a_parked_vehicle_ahead_is_waited_for_then_gone_round_then_left`; `parked_vehicles_leave_front_first`; `two_that_meet_do_not_wait_for_ever`; `a_gate_that_stays_shut_is_left_after_30_s_unless_it_is_being_broken`; `one_on_its_side_is_left_and_its_crew_can_get_out`; `one_destroyed_under_way_frees_its_crew_for_the_next`; `a_wreck_on_the_road_counts_as_a_vehicle`; `one_left_12_m_off_the_road_is_driven_on_and_one_at_13_m_is_not`; `a_new_escort_after_a_respawn_starts_afresh`.
- [ ] **Step 2: Implement; run `bot_vehicles`.**
- [ ] **Step 3: Real maps.** All three Acquisition maps (Panama only if its survey passed), three runs of 1800 s, with two Escorts of a side moving at once at least once. **Pass:** Task 7's marks, and no vehicle with a crew stands longer than 45 s for any reason but a breach or a player.
- [ ] **Step 4: Commit** `feat(gameplay): bots get a blocked vehicle moving or leave it`. Then lab check B.

---

### Task 9: Vehicle gunners

Starts when Task 10 of the previous plan (`bot_gunners.rs`) is merged. It needs these changes there:

**Files:**
- Modify: `gameplay/src/bot_gunners.rs` and tests, `gameplay/src/retail_combat.rs`, `gameplay/src/ground_turrets.rs`, `gameplay/src/bot_shots.rs` and `gameplay/src/death_notifications.rs` (their mounts had no vehicle form for bots), `gameplay/src/bot_absent_clients.rs`, `gameplay/src/bot_ground_seats.rs`, `gameplay/src/dynamic_collision_runtime.rs`, `docs/bot-crews.md`
- Create: `gameplay/src/bot_gunners_mounts.rs`, `gameplay/src/bot_gunners_vehicles_tests.rs`

**Interfaces:**
- Consumes: `turret_aim(body, muzzle, target)`, `GunnerState`, `tick_bot_gunners`, `plan_bot_shot` and `commit_bot_shot`, `RetailBulletProfile::from_hospital_item`, `ground_turrets::Policy::position`, `TurretUpdate`.
- Produces: gunner state keyed by `GunMount`, not by hospital index; `enum GunMount { Hospital(u16), Ground(u16) }`, which was `bot_absent_clients::Gun`; `Engine::gun_at(mount) -> Result<MountedGun, &'static str>` with the weapon, `body`, `muzzle` and arc, and `Engine::encode_guns` for the updates, in the new `gameplay/src/bot_gunners_mounts.rs`; `Policy::muzzle()` from the authored gun position, because the merged data has no muzzle for a vehicle's gun; `RetailBulletProfile::from_ground_item(catalog, kind: ground_turrets::PolicyKind, item_id) -> Result<Self, &'static str>` from `ground_apc_primary_for_damage` and `ground_escort_primary_for_damage`.

- [ ] **Step 0: Read the merged module** and correct the names above in this plan if they differ. If the merged data has no muzzle for a vehicle's gun, use the policy's authored gun position and say so in the document; don't borrow a bunker's.
- [ ] **Step 1: Write the failing tests:** a gunner in a standing and in a moving vehicle hits a visible enemy with that vehicle's own damage; the aim follows the body's turn within one update; it never fires at vehicles, seated people, teammates or the downed; the vehicle itself is not in its line; it stops in the update in which a player takes the gun; its kill names bot and gun; state goes with the vehicle; bunker gunners fire as before.
- [ ] **Step 2: Implement; run `bot_gunners`, `ground_turret`, `bot_shots`.**
- [ ] **Step 3: Real map:** three 1800 s VOZ runs. **Pass:** Escort gunners hit somebody in each run, no teammate hurt, all gunners together stay in the previous plan's budget.
- [ ] **Step 4: Commit** `feat(gameplay): bots fire the guns of their vehicles`.

---

### Task 10: APCs in Interdiction

**Files:**
- Modify: `gameplay/src/bot_vehicles.rs` and tests, `gameplay/src/protocol_v212/live.rs` and `live_tests.rs`, `docs/bot-crews.md`, `docs/retail-v212-integration.md`

**Interfaces:**
- Consumes: Task 8; `bot_squad_current_objective(squad)`, `bot_interdiction_objectives`, `spawn_catalog.map_pool().squads[..].available` (which squad owns an APC), `Goal::Objective`.
- Produces: `BotCrews::apcs`; `fn head_start(&self, vehicle: u16, now: Duration) -> Option<Duration>`; `fn apc_goal(&self, vehicle: u16) -> Option<Goal>`.

Rules:
- Only bots of a squad that owns the APC crew it. All of that squad's free bots within 60 m board, up to the places left after one for each of the squad's living players on foot within 30 m.
- Head start: a squad with a player in it has 60 s from its first player's spawn with the APC in place, and again at each new `Key` generation. A squad without players has none.
- Goal: the squad's current post if a route goes there, else the vehicle stays parked. A player leader's order names the goal. If players of the squad are aboard, the goal doesn't change under way.
- At the end of the line everyone but the gunner gets out and goes back to normal work. The gunner gets out after 60 s without a target, or when the post changes.
- A post won or lost under way changes the goal only where the new road's nearest point is within 12 m; else the crew gets out.
- A player who begins their life in the moving APC takes a bot's place (Task 3). APCs with `parked` routes use those while the named ones stand.

- [ ] **Step 1: Write the failing tests:** `a_squad_of_bots_drives_its_apc_to_its_post_and_walks_in`; `a_squad_with_players_has_60_s_and_again_for_a_new_apc`; `a_player_who_joins_an_all_bot_squad_under_way_does_not_stop_it`; `only_the_owning_squad_crews_it_and_only_its_players_get_the_wheel`; `an_order_sets_the_goal`; `a_vehicle_without_a_road_stays_and_its_squad_walks`; `the_gunner_stays_while_it_has_targets`; `a_player_who_spawns_in_a_moving_full_apc_gets_a_place`; `both_sides_drive`; `apcs_alone_leaves_escorts_to_players`.
- [ ] **Step 2: Implement; run `bot_vehicles`, `live`, `interdiction`.**
- [ ] **Step 3: Real maps.** Survey all routes of Raven, SVER and Valor (`MAG_SIM_DRIVE_ROUTES`), with Task 4's marks. Then three 900 s matches per map with `turrets,apcs` against three with `turrets`. **Pass:** at least 80% of trips arrive or end by the enemy; bots reach their first post no later than on foot (median); no teammate hurt; no vehicle stands over 45 s with a crew; both sides hold posts in every match.
- [ ] **Step 4: Commit** `feat(gameplay): bots drive their squad's APC in Interdiction`.

---

### Task 11: APCs in Domination

**Files:**
- Modify: `gameplay/src/bot_vehicles.rs` and tests, `docs/bot-crews.md`

Rules beyond Task 10: only attackers have drivable APCs. The goal is `Goal::BunkerLine` while the lane's first bunker stands, then the nearest open objective with an open road. Roads that need a gate or bridge wait for no job here: closed means the nearer goal. Squads that are breaking a defence (`Book::instead_of`) go to the bunker line, not past it. A vehicle isn't taken if its squad's bots already stand nearer to the goal than the road's end.

- [ ] **Step 1: Write the failing tests:** `attackers_stop_at_the_bunker_line_while_it_holds`; `an_open_road_leads_to_the_objective`; `a_closed_road_falls_back_to_the_bunker_line`; `bots_already_in_the_fight_do_not_walk_back_for_an_apc`; `eight_apcs_leave_their_park_in_order`; `the_players_spawn_moves_with_the_apc_only_after_their_head_start`.
- [ ] **Step 2: Implement; run `bot_vehicles`.**
- [ ] **Step 3: Real maps.** Survey Baku, Canal and Unalaska; then three 900 s runs per map with `turrets,apcs` against `turrets`. **Pass:** Task 10's marks, and the attackers' first capture is no later in the median.
- [ ] **Step 4: Commit** `feat(gameplay): bots drive their squad's APC in Domination`.

---

### Task 12: Cost and match runs

**Files:** Modify `docs/bot-crews.md` ("Measurements").

- [ ] **Step 1: After Tasks 4, 8 and 10:** the pair runs named there with `cost.sh`, on a quiet host. Stop and fix before going on if `bots.vehicles` is over 0.5 ms on average or 1 ms at p99.
- [ ] **Step 2: After Task 11, the budget itself:** 256-character Domination, 300 s, three pairs per map, `turrets` against `turrets,apcs`. Report tick work and `bots.vehicles` plus the change in `bots.crews`: mean, p50, p99, highest. **Pass:** at most 0.5 ms on average and 1 ms at p99 for the added phases. The previous plan showed that the difference of whole ticks is too noisy to prove this alone; report it, and don't claim more from it.
- [ ] **Step 3: If it fails:** first cast ground rays for half the wheels each tick, then look ahead every second tick below 5 m/s, then plan walks less often. Don't lower the pose rate; the client was only shown 20 a second.
- [ ] **Step 4: Matches:** 20 bot-only Acquisition matches per map at full length with `turrets,escorts`. **Pass:** the attackers deliver at least once in more than half, and each side wins at least two.
- [ ] **Step 5: Commit** `docs: record what bot drivers cost and change`.

---

### Task 13: Real-client checks

On test212 with an unmodified 2.12 client. Ask before using a lab machine or restarting a server that others use. Use `MAG_GAMEPLAY_V212_DEV_ACQ_CAPTURE_SECONDS` for a quick capture and leave `MAG_GAMEPLAY_V212_DEV_ACQ_AUTO_DELIVER` unset. Write pass or fail with the map into `docs/bot-crews.md`; captures stay private.

**A, after Task 4: one Escort on VOZ** (`escorts`, `drive` with `open_road`). Player attacks.

| | Steps | Expected |
|---|---|---|
| A1 | Watch it drive from its start to its delivery, from the road and from behind | Smooth at 9 m/s and on the hills; wheels turn; engine sound; it stands on the ground; the objective completes and the bot gets out |
| A2 | The same on Panama | It drives towards the delivery, and through no container |
| A3 | Walk up to it as it comes | It slows, the enter prompt appears, you board |
| A4 | **Aboard at 8 to 10 m/s, press change seat until at the wheel** | You drive at once, with no jump back or freeze; the bot is a passenger |
| A5 | Get out at speed, and from the wheel; board again | You always get out where you can walk; the bot drives on once you are away |
| A6 | Take the gun while it drives | You aim and fire; it keeps to its road |
| A7 | Join the match while it drives | It is where it should be, and moving |

A4 decides the design's hand-over rule: only up to walking pace has been tried so far. If the client can't take the wheel at speed, the fallback is to slow to walking pace whenever an entitled player is aboard. That changes what players see, so it goes to the user.

**B, after Task 8** (`turrets,escorts`):

| | Steps | Expected |
|---|---|---|
| B1 | Play a match and touch nothing | Bots break the gate and barricade, crew the Escort and deliver it |
| B2 | Stand in its road as a teammate; then run in front of it | It stops, waits, creeps past; you are never hurt |
| B3 | Stand in its road as an enemy | You die; the feed names the bot and the vehicle |
| B4 | Repair a barricade ahead of it as a defender | It stops short; bots break it again |
| B5 | Stand near a new Escort for 15 s, then board | It is still there and the wheel is yours |
| B6 | Destroy it with bots and a player aboard | All die once; the next one works |

**C, after Task 11** (`turrets,escorts,apcs`), one Interdiction and one Domination map:

| | Steps | Expected |
|---|---|---|
| C1 | Spawn in a squad with bots; wait beside the APC | Nobody touches it for 60 s, then the bots take it if you are farther than 30 m away |
| C2 | Repeat A3 to A6 in your own squad's APC; try another squad's | Yours: the same. The other: no wheel, and the bot doesn't give way |
| C3 | Die, and spawn in the moving full APC | You are inside; you can look round and get out |
| C4 | Order an objective as leader | The APC goes there if a road does |

- [ ] **Step 1: Run A, B and C** at their gates; a player trapped in a seat, a bot that refuses a seat, or a player hurt by their own side's bots stops the work.
- [ ] **Step 2: Clear the setting** and confirm vehicles are as before.
- [ ] **Step 3: Each map a mode uses is watched once with a real client** before that mode is offered for play212. Turning it on there needs the user's go-ahead and an empty world.
