//! SYNTHETIC checks of Interdiction's opt-in APC insertions: loading, the
//! wreck and respawn wave, and blasts. Every shape and number is invented.
use super::*;
use crate::spawn_progression::tests::ground_vehicle_runtime::ground_deploy_screen::client_ready;
use crate::{
    acquisition_ground_runtime::Vehicle, dynamic_collision::Catalog,
    dynamic_collision_runtime::RuntimeBindings, match_profiles::Registry, retail_build::V212,
    spawn_catalog::SpawnCatalog, static_collision_partition::Partition,
};
use sha2::{Digest, Sha256};

const MAP: &str = "mag_interdiction_raven_final";
const APC: u32 = 110;
/// (spawn type, faction) of the six Domination vehicle variants.
const VARIANTS: [(u8, u8); 6] = [(3, 0), (3, 1), (3, 2), (7, 0), (7, 1), (7, 2)];
/// Each side's APC: its vehicle index (never the point's own) and place.
pub(crate) const SIDES: [(u16, f32); 2] = [(9, 100.), (3, 200.)];

fn sha(value: &Value) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(value).unwrap()))
}

fn bodies() -> Catalog {
    let mut value = crate::synthetic_dynamic_collision::fixture();
    let mut hulk = value["templates"][0].clone();
    hulk["id"] = json!("invented-hulk");
    hulk["roots"].as_array_mut().unwrap().truncate(1);
    hulk["roots"][0]["id"] = json!("hulk");
    hulk["roots"][0]["layer"] = json!(27);
    let templates = value["templates"].as_array_mut().unwrap();
    for (role, faction) in VARIANTS {
        let mut vehicle = templates[0].clone();
        vehicle["id"] = json!(format!("source-{role}-{faction}"));
        templates.push(vehicle);
    }
    templates.push(hulk);
    Catalog::from_json(&value.to_string()).unwrap()
}

fn bindings() -> RuntimeBindings {
    serde_json::from_value(json!({"character_template":"invented-character",
        "vehicles":VARIANTS.iter().map(|(role, faction)| json!({
            "vehicle_type_token":APC + u32::from(*role == 7),"faction":faction,
            "template":format!("source-{role}-{faction}"),"hulk_template":"invented-hulk"}))
            .collect::<Vec<_>>()}))
    .unwrap()
}

fn partition() -> Partition {
    Partition::from_json(
        &json!({"format":"mag_static_filter_partition","schema_version":1,"map_name":MAP,
            "scope":"initial_compiled_collision_and_type1_terrain",
            "source":{"native_binding_sha256":"a".repeat(64),"root_inventory_sha256":"b".repeat(64),
                "level_archive_sha256":"c".repeat(64),"compiled_catalog_sha256":"d".repeat(64)},
            "root_count":1,"root_filters":[{"filter_info":9,"root_count":1}]})
        .to_string(),
    )
    .unwrap()
}

/// Point 0/2 is team 0/1's APC, point 1/3 its alternate on foot.
fn spawn_catalog(world: &World, path: &std::path::Path) -> std::path::PathBuf {
    let mut value: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let (_, archive, clv) = V212
        .levels
        .iter()
        .find(|(name, _, _)| *name == MAP)
        .unwrap();
    value["source"] = json!(
        json!({"level_archive_sha256":archive,"level_clv_sha256":clv,
        "pool_census":{"qualification":"v212_pool_census","engine_sha256":V212.engine,
            "layer_sha256":"9".repeat(64),"format":"mag_v212_spawn_pool_bindings",
            "census_sha256":["c".repeat(64)],"joiner":"tools/extraction/join-v212-pool-census.py"}})
        .to_string()
    );
    let map = &mut value["maps"][0];
    map["spawn_count"] = json!(4);
    map["runtime_indices_verified"] = json!(true);
    map["runtime_indices_basis"] = json!("synthetic");
    map["locations"] = json!(
        (0..4)
            .map(|index| json!({"index":index,"token":1000 + index,
            "kind":if index % 2 == 0 {"vehicle_passenger"} else {"alternate"},
            "position":{"x":SIDES[index / 2].1 + (index % 2) as f32 * 30.,"y":2.,"z":0.}}))
            .collect::<Vec<_>>()
    );
    for squad in map["squads"].as_array_mut().unwrap() {
        let first = squad["team"].as_u64().unwrap() * 2;
        squad["available"] = json!([first, first + 1]);
        squad["default_spawn"] = json!(first);
    }
    value["active"]["available"] = json!([0, 1]);
    world.write("ground-spawns.json", value)
}

fn ground_catalog(spawns: &SpawnCatalog) -> Value {
    let rows: Vec<_> = SIDES
        .iter()
        .enumerate()
        .map(|(team, (index, x))| (team, *index, *x, team * 2, 1000 + team * 2))
        .collect();
    json!({"format":"mag_ground_vehicles","schema_version":1,
        "source":{"spawn_catalog_sha256":spawns.source_sha256().unwrap(),
            "native_elf_sha256":V212.engine,"index_basis":"server_rule",
            "native_binding_sha256":"9".repeat(64),"vehicle_properties_sha256":"c".repeat(64),
            "creation_scope":"native_interdiction_vehicle_source_points"},
        "vehicles":rows.iter().map(|(team, index, x, point, token)| json!({
            "index":index,"spawn_point_index":point,"spawn_point_token":token,
            "vehicle_type_token":APC,"faction":team,"team":team,"modifier":0,
            "position":{"x":x,"y":2.,"z":0.},"rotation":[0.,0.,0.,1.],
            "health_quarter_points":800,"passenger_seats":(5..=15).collect::<Vec<u8>>(),
            "maximum_occupancy":11,
            "passenger_exit_candidates":[{"ranking_offset":[1.,0.,0.],"position_offset":[3.,0.,0.]}],
        })).collect::<Vec<_>>(),
        "vehicle_sources":rows.iter().map(|(team, index, _, point, token)| json!({
            "vehicle_index":index,"spawn_point_index":point,"spawn_point_token":token,
            "vehicle_type_token":APC,"spawn_type":3,"user_class":0,"source_family":35,
            "authored_active":true,"team":team})).collect::<Vec<_>>(),
        "passenger_spawns":rows.iter().map(|(_, index, _, point, token)| json!({
            "spawn_point_index":point,"spawn_point_token":token,"vehicle_index":index}))
            .collect::<Vec<_>>(),
        "seat_visibility":{"archive_sha256":V212.game_archive,"registry_member_sha256":"2".repeat(64),
            "vehicles":rows.iter().map(|(_, index, ..)| json!({
                "vehicle_index":index,"properties_member_sha256":"3".repeat(64),
                "seats":(5..=15).map(|seat| json!({"seat":seat,"occupant_visible":false}))
                    .collect::<Vec<_>>()})).collect::<Vec<_>>()}})
}

fn each_side(row: impl Fn(u8) -> Value) -> Vec<Value> {
    (0..2).map(row).collect()
}

struct Inputs {
    row: Value,
    ground: Value,
    rules: Value,
}

fn inputs(world: &World) -> Inputs {
    inputs_from(world, |_| ())
}

/// The inputs with `edit` applied to the ground catalog.
fn inputs_from(world: &World, edit: impl FnOnce(&mut Value)) -> Inputs {
    // Writes the base spawn catalog `interdiction_files` starts from.
    drop(world.engine());
    let [spawns, config, collision] = interdiction_files(world, MAP, [1000, 1000]);
    let spawns = spawn_catalog(world, &spawns);
    let mut ground = ground_catalog(&SpawnCatalog::load(&spawns).unwrap());
    edit(&mut ground);
    let ground_bytes = serde_json::to_vec(&ground).unwrap();
    let damage = json!({"friendly_fire_multiplier":0.5,
        "profiles":each_side(|faction| json!({"vehicle_type_token":APC,"faction":faction,
            "max_health":200.,"critical_loss_percent_per_second":10.,
            "armor":{"rating":0.,"prevention":0.,"coverage":[0.,0.,0.,0.]}})),
        "areas":vec![json!({"armor_area":0,"multiplier":1.}); 11]});
    let mut areas =
        crate::acquisition_frag_ground::Catalog::synthetic_v212_domination([APC, APC + 1]);
    areas["source"]["dynamic_catalog_sha256"] = json!(bodies().fingerprint());
    let spawn_sha = ground["source"]["spawn_catalog_sha256"].clone();
    let rules = json!({"schema":"mag_interdiction_ground_v1","map_name":MAP,
        "native_elf_sha256":V212.engine,"spawn_catalog_sha256":spawn_sha,
        "ground_catalog_sha256":format!("{:x}", Sha256::digest(&ground_bytes)),
        "team_interval_ms":[20000,20000],
        "ground_damage":{"path":"ground-damage.json","sha256":sha(&damage)},
        "blast_areas":{"path":"blast-areas.json","sha256":sha(&areas)},
        "vehicles":each_side(|faction| json!({"vehicle_type_token":APC,"faction":faction,
            "maximum_health_quarter_points":800,
            "capabilities":{"delivered_inert_seconds":null,"hulk_template":"invented-hulk",
                "destruction":{"damage":300.,"full_radius":8.,"half_radius":7.}}}))});
    world.write("ground-damage.json", damage);
    world.write("blast-areas.json", areas);
    let mut rows = [u32::MAX; 32];
    rows[6] = (1 << 22) | (1 << 21) | (1 << 6);
    rows[21] = 1 << 6;
    let row = json!({"profile_id":"interdiction-ground","spawn_catalog":spawns,
        "interdiction_config":config,"collision_world":collision,
        "collision_filter_rows":world.write("rows.json", json!(rows)),
        "ground_vehicles":world.write("ground.json", ground.clone()),
        "character_damage_rules":world.write("character-damage.json", json!({
            "schema_version":1,"application_id":20231,"map_name":MAP,
            "game_type":crate::teams::INTERDICTION_GAME_TYPE,"friendly_fire_multiplier":0.5,
            "provenance":{"source":"synthetic","spawn_catalog_sha256":spawn_sha}})),
        "interdiction_ground":world.write("interdiction-ground.json", rules.clone())});
    Inputs { row, ground, rules }
}

fn registry(world: &World, row: Value) -> Result<Registry, String> {
    Registry::load(world.write(
        "ground-profiles.json",
        json!({"format":"mag_match_profiles_v1","profiles":[row]}),
    ))
    .map_err(|error| error.to_string())
}

/// An idle worker whose own map is the Interdiction map, as it is deployed.
fn idle(row: &Value) -> Engine<Vec<u8>> {
    let spawns = SpawnCatalog::load(row["spawn_catalog"].as_str().unwrap()).unwrap();
    let resources = crate::EngineResources::for_application(
        crate::resources::tests::retail_items(),
        spawns,
        None,
        crate::resources::tests::wire_profiles(),
        20231,
    )
    .unwrap();
    let mut engine = Engine::from_resources(Vec::new(), 10_000_000, resources);
    // Vehicle hits read the rounds' combat rows.
    engine.item_catalog = crate::human_kill_reward_tests::vehicle_grenade_items_with_cover(100.);
    engine
}

/// A started match: player `t` is team `t`, standing at x = 0.
pub(crate) fn started(world: &World) -> Engine<Vec<u8>> {
    started_from(world, inputs(world))
}

fn started_from(world: &World, inputs: Inputs) -> Engine<Vec<u8>> {
    let mut engine = idle(&inputs.row)
        .with_dynamic_collision_bodies(bodies(), bindings())
        .unwrap()
        .with_acquisition_static_partitions(vec![partition()])
        .unwrap()
        .with_match_profiles(registry(world, inputs.row).unwrap())
        .unwrap();
    engine.enable_protocol_1793(
        OptIn::from_value(Some("1")).unwrap(),
        LiveConfig::default()
            .with_vehicles(Some("ground"), None, None)
            .unwrap(),
    );
    start_interdiction(&mut engine, "interdiction-ground");
    let armed = crate::human_kill_reward_tests::fixture();
    let armed = crate::human_kill_reward_tests::victim(&armed);
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.spawned_loadout.clone_from(&armed.spawned_loadout);
        actor.current_inventory_handle = armed.current_inventory_handle;
    }
    for player in 0..2 {
        stand(&mut engine, player, 0.);
    }
    engine
}

pub(crate) fn apc(engine: &Engine<Vec<u8>>, team: usize) -> Vehicle {
    let ground = engine.ground_runtime.as_ref().unwrap();
    ground.get(SIDES[team].0).unwrap().clone()
}

fn health(engine: &Engine<Vec<u8>>, player: u16) -> Option<u16> {
    engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find(|actor| actor.reservation.player == player)
        .unwrap()
        .life
        .damage_health()
        .map(|(_, health)| health)
}

fn run(engine: &mut Engine<Vec<u8>>, from: u64, to: u64) {
    for now in (from..=to).step_by(100) {
        engine.tick_match_clock(at(now), 1).unwrap();
    }
}

#[test]
fn a_profile_opts_in_with_its_vehicles_and_their_rules_together() {
    let world = World::new();
    let Inputs { row, rules, ground } = inputs(&world);
    assert!(
        registry(&world, row.clone())
            .unwrap()
            .has_interdiction_ground()
    );
    for field in ["ground_vehicles", "interdiction_ground"] {
        let mut one = row.clone();
        one.as_object_mut().unwrap().remove(field);
        assert_eq!(
            registry(&world, one).err().unwrap(),
            "interdiction_ground_requires_interdiction_ground_vehicles",
            "{field}"
        );
    }
    // Without them, an APC destroyed with somebody aboard would fail every tick
    // from then on.
    let mut without = row.clone();
    without
        .as_object_mut()
        .unwrap()
        .remove("character_damage_rules");
    assert_eq!(
        registry(&world, without).err().unwrap(),
        "interdiction_ground_requires_character_damage_rules"
    );
    for (field, value, code) in [
        (
            "team_interval_ms",
            json!([20000, 5000]),
            "interdiction_ground_wave_interval_mismatch",
        ),
        (
            "ground_catalog_sha256",
            json!("0".repeat(64)),
            "interdiction_ground_source_mismatch",
        ),
        (
            "map_name",
            json!("another_map"),
            "interdiction_ground_source_mismatch",
        ),
        (
            "vehicles",
            json!([rules["vehicles"][0]]),
            "unbound_interdiction_ground_vehicle",
        ),
    ] {
        let mut changed = rules.clone();
        changed[field] = value;
        world.write("interdiction-ground.json", changed);
        assert_eq!(
            registry(&world, row.clone()).err().unwrap(),
            code,
            "{field}"
        );
    }
    world.write("interdiction-ground.json", rules.clone());
    let mut plain = row.clone();
    plain
        .as_object_mut()
        .unwrap()
        .remove("collision_filter_rows");
    assert_eq!(
        registry(&world, plain).err().unwrap(),
        "interdiction_ground_requires_filter_rows"
    );
    // One side's APCs alone, or the v1.0 seats, are not an insertion catalog.
    let spawns = SpawnCatalog::load(row["spawn_catalog"].as_str().unwrap()).unwrap();
    let load = |value: &Value| {
        crate::ground_vehicles::Catalog::from_json(&value.to_string(), &spawns)
            .map(|_| ())
            .map_err(|error| error.to_string())
    };
    load(&ground).unwrap();
    let catalog = crate::ground_vehicles::Catalog::from_json(&ground.to_string(), &spawns).unwrap();
    for (index, _) in SIDES {
        assert!(
            (0..=16).all(|seat| {
                catalog.is_unserved_gunport(index, seat) == (2..=4).contains(&seat)
            })
        );
    }
    let mut single = ground.clone();
    for list in ["vehicles", "vehicle_sources", "passenger_spawns"] {
        single[list].as_array_mut().unwrap().truncate(1);
    }
    single["seat_visibility"]["vehicles"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    assert!(load(&single).is_err());
    let mut domination = ground.clone();
    domination["source"]["creation_scope"] = json!("native_domination_vehicle_source_points");
    assert!(load(&domination).is_err());
}

#[test]
fn the_worker_needs_the_vehicles_bodies_and_the_maps_partition() {
    let world = World::new();
    let row = inputs(&world).row;
    let load = || registry(&world, row.clone()).unwrap();
    assert_eq!(
        idle(&row).with_match_profiles(load()).err(),
        Some("interdiction_ground_requires_dynamic_bodies")
    );
    assert_eq!(
        idle(&row)
            .with_dynamic_collision_bodies(bodies(), bindings())
            .unwrap()
            .with_match_profiles(load())
            .err(),
        Some("match_profile_interdiction_static_partition_missing")
    );
}

#[test]
fn a_destroyed_apc_blasts_wrecks_and_returns_with_its_teams_wave() {
    let world = World::new();
    let mut engine = started(&world);
    run(&mut engine, 100, 1000);
    let before = apc(&engine, 1);
    assert_eq!((before.state, before.health_quarter_points), (2, 800));
    assert!(records(&engine, "interdiction_ground_update").is_empty());
    // Player 0 stands beside team 1's APC; player 1 is far away.
    stand(&mut engine, 0, SIDES[1].1 + 4.);
    let key = before.key;
    let ground = engine.ground_runtime.as_mut().unwrap();
    ground
        .apply_explosion_damage(key, 500., 0x0380_0000)
        .unwrap();
    run(&mut engine, 1100, 3000);
    assert_ne!(apc(&engine, 1).state, 2);
    assert_ne!(
        health(&engine, 0),
        Some(400),
        "the wreck's blast reaches player 0"
    );
    assert_eq!(health(&engine, 1), Some(400));
    assert_eq!(apc(&engine, 0), {
        let mut own = apc(&engine, 0);
        own.state = 2;
        own.health_quarter_points = 800;
        own
    });
    let mut waited = false;
    let mut now = 3100;
    while now < 90_000 && apc(&engine, 1).state != 2 {
        engine.tick_match_clock(at(now), 1).unwrap();
        waited |= apc(&engine, 1).state == 6;
        now += 100;
    }
    let after = apc(&engine, 1);
    assert!(waited, "a destroyed APC waits for a wave");
    assert_eq!((after.state, after.health_quarter_points), (2, 800));
    assert_eq!(now.saturating_sub(100) % 20_000, 0, "{now}");
    assert!(!records(&engine, "interdiction_ground_update").is_empty());
}

/// Whoever is aboard dies with it, a player or a bot, and the world goes on.
#[test]
fn an_apc_destroyed_with_a_player_and_a_bot_aboard_kills_both() {
    let world = World::new();
    let mut engine = started(&world);
    run(&mut engine, 100, 1000);
    let bot = crate::character_seats::tests::add_bot(&mut engine, 16, 1);
    let worn = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find_map(|actor| actor.spawned_loadout.clone());
    engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .target
        .loadout = worn.unwrap();
    let key = apc(&engine, 1).key;
    let seat = |seat| crate::ground_seats::PassengerSeat {
        vehicle_index: key.index,
        seat,
    };
    engine
        .seat_bot_in_vehicle(bot, seat(6), None, "test", at(1000), 1)
        .unwrap();
    let mut people = engine.active.iter_mut().chain(engine.peers.values_mut());
    let rider = people.find(|actor| actor.reservation.player == 1).unwrap();
    rider.ground_seat = Some(seat(5));
    let ground = engine.ground_runtime.as_mut().unwrap();
    ground
        .apply_explosion_damage(key, 500., 0x0380_0000)
        .unwrap();
    run(&mut engine, 1100, 3000);
    assert_ne!(apc(&engine, 1).state, 2);
    assert_eq!(health(&engine, 1).unwrap_or(0), 0);
    let bot = &engine.bot_registry.bots[&bot];
    assert_eq!((bot.health, bot.seat), (0, None));
}

/// Interdiction's reinforcement wave: team 1's APC, destroyed and due again.
#[test]
fn an_apc_appears_whoever_is_in_its_place() {
    use crate::acquisition_spawn_effects::clearance_tests::{Arrival, every_arrival_succeeds};
    let world = World::new();
    let waiting = || {
        let mut engine = started(&world);
        run(&mut engine, 100, 1000);
        let key = apc(&engine, 1).key;
        let ground = engine.ground_runtime.as_mut().unwrap();
        ground
            .apply_explosion_damage(key, 500., 0x0380_0001)
            .unwrap();
        let mut now = 1100;
        while apc(&engine, 1).state != 6 {
            engine.tick_match_clock(at(now), 1).unwrap();
            now += 100;
            assert!(now < 90_000);
        }
        let catalog = engine.ground_vehicles.as_ref().unwrap();
        let place = catalog.vehicle(SIDES[1].0).unwrap().position;
        Arrival {
            engine,
            place,
            now: at(now),
        }
    };
    every_arrival_succeeds(waiting, |engine| {
        let waves = engine.interdiction_ground.as_ref().unwrap();
        let due = waves.vehicle_waves.as_ref().unwrap().next_timestamp(1)?;
        for now in [due, due + 50, due + 100] {
            engine.tick_interdiction_ground(at(u64::from(now)), 1)?;
        }
        assert_eq!(apc(engine, 1).state, 2);
        Ok(())
    });
}

/// What a client shows of one vehicle: its state and health, kept up to date
/// with the ground updates it is sent.
struct Shown {
    player: u16,
    state: u8,
    health: u16,
    updates: usize,
}
impl Shown {
    fn drain(&mut self, engine: &mut Engine<Vec<u8>>, vehicle: u16) {
        let (profile, player) = (engine.wire_profile, self.player);
        loop {
            let messages = engine.drain_shared(Vec::new(), 1).unwrap();
            if messages.is_empty() {
                break;
            }
            for message in messages.iter().filter(|m| m.player_id == player) {
                let wire = protocol::decode_hex(&message.payload_hex);
                let Ok(update) =
                    crate::replication::ObjectUpdate::decode_with_profile(&wire, profile)
                else {
                    continue;
                };
                if update.header.object_type_mask == 1 << 1 {
                    self.apply(&wire, profile, vehicle);
                }
            }
        }
    }

    fn apply(&mut self, wire: &[u8], profile: crate::wire_profile::WireProfile, vehicle: u16) {
        self.updates += 1;
        let mut bits = crate::replication::BitReader::with_profile(wire, profile);
        bits.position = profile.header_bits();
        while bits.read(1).unwrap() != 0 {
            let own = bits.read(16).unwrap() == u32::from(vehicle);
            for field in 0..30 {
                if bits.read(1).unwrap() == 0 {
                    continue;
                }
                match field {
                    5 => {
                        let state = bits.read(8).unwrap() as u8;
                        if own {
                            self.state = state;
                        }
                    }
                    18 => {
                        bits.read(8).unwrap();
                        let health = bits.read(16).unwrap() as u16 & 0xfff;
                        for _ in 0..3 {
                            bits.read(32).unwrap();
                        }
                        if own {
                            self.health = health;
                        }
                    }
                    25 => {
                        bits.read(32).unwrap();
                        bits.read(17).unwrap();
                    }
                    26 => {
                        bits.read(22).unwrap();
                        bits.read(22).unwrap();
                    }
                    other => panic!("field {other} in a ground update"),
                }
            }
        }
    }

    fn assert_current(&self, engine: &Engine<Vec<u8>>, team: usize) {
        let vehicle = apc(engine, team);
        assert_eq!(
            (self.state, self.health),
            (vehicle.state, vehicle.health_quarter_points)
        );
    }
}

/// Both clients hold the vehicles; the active player's screen shows team 1's.
fn holding_vehicles(engine: &mut Engine<Vec<u8>>) -> Shown {
    let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.ground_vehicle_batch = batches;
        actor.pending_shared.clear();
        actor.state_frames.clear();
    }
    let vehicle = apc(engine, 1);
    Shown {
        player: engine.active.as_ref().unwrap().reservation.player,
        state: vehicle.state,
        health: vehicle.health_quarter_points,
        updates: 0,
    }
}

/// The client gets its vehicles once. What becomes of them while it is on its
/// deploy screen must reach it when it returns.
#[test]
fn a_client_back_from_its_deploy_screen_sees_what_became_of_an_apc() {
    let world = World::new();
    let mut engine = started(&world);
    run(&mut engine, 100, 1000);
    let mut shown = holding_vehicles(&mut engine);
    let vehicle = SIDES[1].0;

    // Destroyed while it is away. Nothing is sent to a deploy screen.
    client_ready(&mut engine, false, 1000);
    let key = apc(&engine, 1).key;
    let ground = engine.ground_runtime.as_mut().unwrap();
    ground
        .apply_explosion_damage(key, 500., 0x0380_0000)
        .unwrap();
    let ground = engine.ground_runtime.as_ref().unwrap();
    let damaged = engine
        .encode_ground_changes(ground, &[(vehicle, 1 << 18)].into(), at(1050))
        .unwrap()
        .unwrap();
    engine.broadcast_ground_packet(damaged);
    run(&mut engine, 1100, 3000);
    shown.drain(&mut engine, vehicle);
    assert_eq!((shown.state, shown.updates), (2, 0));
    assert!(!matches!(apc(&engine, 1).state, 2 | 3));
    client_ready(&mut engine, true, 3000);
    shown.drain(&mut engine, vehicle);
    shown.assert_current(&engine, 1);

    // Back in service while it is away again.
    client_ready(&mut engine, false, 3050);
    let mut now = 3100;
    while now < 90_000 && apc(&engine, 1).state != 2 {
        engine.tick_match_clock(at(now), 1).unwrap();
        now += 100;
    }
    client_ready(&mut engine, true, now);
    shown.drain(&mut engine, vehicle);
    shown.assert_current(&engine, 1);
    assert_eq!((shown.state, shown.health), (2, 800));
}

/// A burning vehicle's damage changes on every world tick. A client may stay on
/// its deploy screen for longer than its queue would hold.
#[test]
fn damage_during_a_long_deploy_screen_arrives_once_and_does_not_evict() {
    let world = World::new();
    let mut engine = started(&world);
    run(&mut engine, 100, 1000);
    let mut shown = holding_vehicles(&mut engine);
    let vehicle = SIDES[1].0;
    client_ready(&mut engine, false, 1000);
    let key = apc(&engine, 1).key;
    let ground = engine.ground_runtime.as_mut().unwrap();
    ground.apply_explosion_damage(key, 40., u32::MAX).unwrap();
    let limit = engine.active.as_ref().unwrap().shared_queue_limit;
    for _ in 0..=limit {
        let ground = engine.ground_runtime.as_ref().unwrap();
        let packet = engine
            .encode_ground_changes(ground, &[(vehicle, 1 << 18)].into(), at(1100))
            .unwrap()
            .unwrap();
        engine.broadcast_ground_packet(packet);
        // The other client is ready and keeps up.
        engine.drain_shared(Vec::new(), 1).unwrap();
    }
    let actor = engine.active.as_ref().unwrap();
    assert!(!actor.replication_backlogged);
    assert!(actor.pending_shared.is_empty());

    client_ready(&mut engine, true, 1200);
    shown.drain(&mut engine, vehicle);
    assert_eq!(shown.updates, 1);
    shown.assert_current(&engine, 1);
    assert_ne!(shown.health, 800);
    // It is not sent again the next time.
    client_ready(&mut engine, false, 1300);
    client_ready(&mut engine, true, 1400);
    shown.drain(&mut engine, vehicle);
    assert_eq!(shown.updates, 1);
}

/// A client that holds none of the list yet is treated the same: other changes
/// may already wait in its queue, which it gets after the list.
#[test]
fn ground_updates_wait_for_the_clients_creation_list() {
    let world = World::new();
    let mut engine = started(&world);
    run(&mut engine, 100, 1000);
    let mut shown = holding_vehicles(&mut engine);
    let vehicle = SIDES[1].0;
    client_ready(&mut engine, false, 1000);
    engine.active.as_mut().unwrap().ground_vehicle_batch = 0;
    for fields in [1 << 5, 1 << 18] {
        let ground = engine.ground_runtime.as_ref().unwrap();
        let packet = engine
            .encode_ground_changes(ground, &[(vehicle, fields)].into(), at(1100))
            .unwrap()
            .unwrap();
        engine.broadcast_ground_packet(packet);
    }
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.pending_shared.len(), 1);
    assert_eq!(actor.missed_ground_damage, [vehicle].into());
    client_ready(&mut engine, true, 1200);
    shown.drain(&mut engine, vehicle);
    assert_eq!(shown.updates, 0);
}

#[test]
fn a_new_round_starts_the_vehicle_clocks_again() {
    let world = World::new();
    let mut engine = started(&world);
    run(&mut engine, 100, 500);
    let key = apc(&engine, 0).key;
    let ground = engine.ground_runtime.as_mut().unwrap();
    ground.apply_explosion_damage(key, 500., u32::MAX).unwrap();
    run(&mut engine, 600, 1500);
    assert!(
        engine
            .interdiction_ground
            .as_ref()
            .unwrap()
            .vehicle_waves
            .is_some()
    );
    engine.reset_objective_world();
    assert!(
        engine
            .interdiction_ground
            .as_ref()
            .unwrap()
            .vehicle_waves
            .is_none()
    );
}

#[test]
fn ground_vehicles_stay_off_without_the_opt_in() {
    let world = World::new();
    let mut engine = interdiction_world(&world);
    assert!(engine.interdiction_ground.is_none());
    run(&mut engine, 100, 500);
    assert!(engine.ground_runtime.is_none());
}

/// A frag beside an APC takes its vehicle damage from the static world's
/// line of sight: a wall between them stops it.
#[test]
fn a_frag_damages_an_apc_in_its_line_of_sight() {
    use crate::projectile::{ProjectileTerminal, ProjectileTerminalReason};
    let world = World::new();
    let mut engine = started(&world);
    let actor = engine.active.as_ref().unwrap();
    let (index, x) = SIDES[usize::from(1 - actor.team())];
    let frag = |engine: &Engine<Vec<u8>>| {
        engine
            .prepare_ground_frag(
                engine.active.as_ref().unwrap(),
                engine.ground_runtime.as_ref().unwrap(),
                None,
                &[ProjectileTerminal {
                    item_id: 4,
                    slot: 1,
                    generation: 1,
                    position: Some(CharacterPosition { x, y: 2., z: 3. }),
                    reason: ProjectileTerminalReason::ReportedDetonation,
                }],
                at(1000),
            )
            .unwrap()
    };
    let hit = frag(&engine);
    let after = hit.after.unwrap();
    assert!(after.get(index).unwrap().health_quarter_points < 800);
    assert!(hit.packet.is_some());
    let x = f64::from(x);
    engine.collision_world = Some(
        crate::collision::CollisionWorld::from_bytes(
            &serde_json::to_vec(&json!({"format":"mag_collision_world","schema_version":1,
                "coordinate_space":"world","metadata":{"map_name":MAP,"build":"synthetic",
                    "coverage":"provisional","provenance":["synthetic"],"unknowns":["Invented"]},
                "instances":[{"id":"wall","triangles":[[0,1,2],[0,2,3]],"vertices_xyz":
                    [[x - 20.,-5.,2.],[x + 20.,-5.,2.],[x + 20.,30.,2.],[x - 20.,30.,2.]]}]}))
            .unwrap(),
            Default::default(),
        )
        .unwrap(),
    );
    let covered = frag(&engine);
    assert!(covered.packet.is_none(), "{:?}", covered.audit);
}

/// Both sides' APCs with a driver seat, which qualifies exits where the
/// vehicle stands.
fn drivable(ground: &mut Value) {
    ground["driver_seats"] = json!(
        SIDES
            .map(|(index, _)| json!({"vehicle_index":index,"seat":0,"maximum_speed_mps":25.}))
            .to_vec()
    );
    for vehicle in ground["vehicles"].as_array_mut().unwrap() {
        vehicle["maximum_mount_distance_m"] = json!(8.);
        vehicle["maximum_mount_position_age_ms"] = json!(750);
    }
    for row in ground["seat_visibility"]["vehicles"]
        .as_array_mut()
        .unwrap()
    {
        let seats = row["seats"].as_array_mut().unwrap();
        seats.insert(0, json!({"seat":0,"occupant_visible":false}));
    }
}

/// An owner update of `player` with the position `at`.
fn report_position(engine: &mut Engine<Vec<u8>>, player: u16, at: [f32; 3], now: u64) {
    let actor = engine.active.as_ref().unwrap();
    let mut bits = crate::replication::BitWriter::with_profile(engine.wire_profile);
    crate::replication::UpdateHeader {
        sequence: actor.latest_owner_sequence + 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 3,
        timestamp_ms: now as u32,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(player.into(), 16).unwrap();
    for field in 0..22 {
        bits.write(u32::from(field == 5), 1).unwrap();
        if field == 5 {
            for (value, width) in at.into_iter().zip([16, 17, 16]) {
                bits.write((value * 32.) as u32, width).unwrap();
            }
        }
    }
    bits.write(0, 1).unwrap();
    crate::spawn_progression::dispatch(engine, &bits.finish(), now).unwrap();
}

/// SYNTHETIC: walls close around the APC. Its occupants go to their squad's
/// alternate, 30 m away, and beside another vehicle that has stopped on that
/// point.
#[test]
fn a_walled_in_apc_lets_its_occupants_out_at_the_alternate_insertion() {
    let world = World::new();
    let inputs = inputs_from(&world, drivable);
    let mut engine = started_from(&world, inputs);
    let actor = engine.active.as_mut().unwrap();
    actor.outbound_sequence = 4;
    let (player, team) = (actor.reservation.player, usize::from(actor.team()));
    let (index, x) = SIDES[team];
    let x = f64::from(x);
    let mut vertices = vec![
        [0., 0., -50.],
        [400., 0., -50.],
        [400., 0., 50.],
        [0., 0., 50.],
    ];
    let square = [[-0.6, -0.6], [0.6, -0.6], [0.6, 0.6], [-0.6, 0.6]];
    for n in 0..4 {
        let ([ax, az], [bx, bz]) = (square[n], square[(n + 1) % 4]);
        vertices.extend([
            [x + ax, 0., az],
            [x + bx, 0., bz],
            [x + bx, 8., bz],
            [x + ax, 8., az],
        ]);
    }
    let triangles: Vec<_> = (0..5)
        .flat_map(|n| [[4 * n, 4 * n + 1, 4 * n + 2], [4 * n, 4 * n + 2, 4 * n + 3]])
        .collect();
    engine.collision_world = Some(
        crate::collision::CollisionWorld::from_bytes(
            &serde_json::to_vec(&json!({"format":"mag_collision_world","schema_version":1,
                "coordinate_space":"world","metadata":{"map_name":MAP,"build":"synthetic",
                    "coverage":"provisional","provenance":["synthetic"],"unknowns":["Invented"]},
                "instances":[{"id":"walls","triangles":triangles,"vertices_xyz":vertices}]}))
            .unwrap(),
            Default::default(),
        )
        .unwrap(),
    );
    let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
    let leave = |engine: &mut Engine<Vec<u8>>, seat: u8, now: u64| {
        // The player reports a place beside the APC, boards and leaves.
        let actor = engine.active.as_mut().unwrap();
        actor.ground_vehicle_batch = batches;
        actor.tracking = Default::default();
        report_position(engine, player, [x as f32 + 2., 2., 0.], now);
        let words = [
            0x0100_0000 | u32::from(index),
            seat.into(),
            0x0380_0000 | u32::from(player),
            90,
        ];
        for (kind, words) in [(0x0216u16, &words[..3]), (0x0217, &words)] {
            let mut wire = kind.to_be_bytes().to_vec();
            for word in words {
                wire.extend(word.to_be_bytes());
            }
            let frames = crate::spawn_progression::dispatch(engine, &wire, now + 1).unwrap();
            assert!(!frames.is_empty(), "seat {seat}: {kind:#x}");
            let held = engine.active.as_ref().unwrap().ground_seat;
            assert_eq!(held.map(|held| held.seat), (kind == 0x0216).then_some(seat));
        }
        let actor = engine.active.as_ref().unwrap();
        assert!(actor.ground_seat.is_none() && actor.life.is_alive());
        actor.tracking.sample.unwrap().position
    };
    for (n, seat) in [0, 5, 15].into_iter().enumerate() {
        let feet = leave(&mut engine, seat, 1000 + 10 * n as u64);
        assert_eq!((feet.x, feet.z), (x as f32 + 30., 0.));
        assert!((0. ..0.1).contains(&feet.y), "{feet:?}");
    }
    // The other side's APC now stands on the insertion.
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let other = runtime.get(SIDES[1 - team].0).unwrap();
    let (key, mut pose) = (other.key, other.pose);
    pose.position = CharacterPosition {
        x: x as f32 + 30.,
        y: 1.,
        z: 0.,
    };
    runtime.force_pose(key, pose).unwrap();
    let feet = leave(&mut engine, 5, 1100);
    assert!((feet.x, feet.z) != (x as f32 + 30., 0.), "{feet:?}");
    let bodies = engine
        .owned_dynamic_collision_snapshot(u32::MAX, Some(player))
        .unwrap();
    assert!(!crate::bunker_seats::occupied_by_body(&bodies, player, feet, true).unwrap());
    let away = (f64::from(feet.x) - x - 30.).hypot(f64::from(feet.z));
    assert!(away <= 3.01, "{feet:?}");
}

fn wreck_inputs(world: &World, fx: f32, hulk: f32) -> Inputs {
    let mut data = inputs(world);
    for vehicle in data.rules["vehicles"].as_array_mut().unwrap() {
        vehicle["capabilities"]["wreck_fades"] = json!({"fx_seconds":fx,"hulk_seconds":hulk});
    }
    world.write("interdiction-ground.json", data.rules.clone());
    data
}

#[test]
fn wreck_only_blasts_once_at_its_queued_wave_cutoff() {
    use crate::acquisition_ground_runtime::Body;
    for (kill, fx, hulk) in [(1100, 2., 4.), (19900, 4., 2.)] {
        let world = World::new();
        let mut engine = started_from(&world, wreck_inputs(&world, fx, hulk));
        run(&mut engine, 100, 1000);
        let key = apc(&engine, 1).key;
        engine
            .ground_runtime
            .as_mut()
            .unwrap()
            .apply_explosion_damage(key, 500., 0x0380_0001)
            .unwrap();
        for now in [kill, 20000, 34999] {
            engine.tick_interdiction_ground(at(now), 1).unwrap();
            assert!(matches!(apc(&engine, 1).body, Body::Hulk { .. }));
        }
        assert_eq!(apc(&engine, 1).state, 6);
        stand(&mut engine, 0, SIDES[1].1 + 4.);
        assert_eq!(health(&engine, 0), Some(400));
        engine.tick_interdiction_ground(at(35000), 1).unwrap();
        assert_eq!(apc(&engine, 1).body, Body::Inactive);
        assert_eq!(apc(&engine, 1).state, 6);
        assert_ne!(health(&engine, 0), Some(400));
        let target = engine
            .active
            .iter()
            .chain(engine.peers.values())
            .find(|actor| actor.reservation.player == 0)
            .unwrap();
        assert_eq!(target.last_damage.last_attacker, 0x0380_0001);
        for now in [35050, 39999, 40000, 40100] {
            engine.tick_interdiction_ground(at(now), 1).unwrap();
        }
        assert_eq!(apc(&engine, 1).state, 2);
        let log = format!("{:?}", records(&engine, "interdiction_ground_update"));
        for event in [
            "WreckExplosion",
            "DeactivateHulk",
            "VehicleDestroyed",
            "KillOccupants",
        ] {
            assert_eq!(log.matches(event).count(), 1, "{event}");
        }
    }
}

pub(crate) fn started_with_wrecks(world: &World) -> Engine<Vec<u8>> {
    let data = wreck_inputs(world, 4., 2.);
    let path = data.row["collision_filter_rows"].as_str().unwrap();
    let mut rows: [u32; 32] = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    rows[23] &= !(1 << 27);
    rows[27] &= !(1 << 23);
    world.write("rows.json", json!(rows));
    started_from(world, data)
}

#[test]
fn wreck_configuration_rejects_partial_or_invalid_fades() {
    let world = World::new();
    for value in [
        json!({"fx_seconds":-1.,"hulk_seconds":2.}),
        json!({"fx_seconds":2.}),
        Value::Null,
    ] {
        let mut data = wreck_inputs(&world, 2., 4.);
        data.rules["vehicles"][0]["capabilities"]["wreck_fades"] = value;
        world.write("interdiction-ground.json", data.rules);
        assert!(registry(&world, data.row).is_err());
    }
}

#[test]
fn late_join_after_wreck_clearance_allocates_the_slot_without_a_dead_body() {
    let world = World::new();
    let mut engine = started_with_wrecks(&world);
    let index = engine
        .ground_vehicles
        .as_ref()
        .unwrap()
        .creations()
        .next()
        .unwrap()
        .index;
    let ground = engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(index).unwrap().key;
    ground.apply_lethal(key, u32::MAX, false).unwrap();
    ground.update(key, 0., 10000).unwrap();
    ground.update(key, 0., 20000).unwrap();
    ground.admit_queued_respawn(key).unwrap();
    let creation_state = |engine: &Engine<Vec<u8>>| {
        let packet = engine.current_ground_batch(0, 2, 0).unwrap();
        let mut bits = crate::replication::BitReader::with_profile(&packet, engine.wire_profile);
        bits.position = engine.wire_profile.header_bits();
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(16), Ok(index.into()));
        for width in [1, 16, 0, 32, 8] {
            assert_eq!(bits.read(1), Ok(u32::from(width != 0)));
            if width != 0 {
                bits.read(width).unwrap();
            }
        }
        assert_eq!(bits.read(1), Ok(1));
        bits.read(8).unwrap()
    };
    assert_eq!(creation_state(&engine), 6);
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .expire_wreck(key, 15000, 20000)
        .unwrap();
    assert_eq!(creation_state(&engine), 0);
    assert_eq!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(index)
            .unwrap()
            .state,
        6
    );
}

#[test]
fn wreck_cleanup_at_respawn_if_the_whole_fade_window_was_skipped() {
    let world = World::new();
    let mut engine = started_with_wrecks(&world);
    run(&mut engine, 100, 1000);
    let key = apc(&engine, 1).key;
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .apply_lethal(key, 0x0380_0001, false)
        .unwrap();
    for now in [1100, 20000, 34999, 40100, 40200] {
        engine.tick_interdiction_ground(at(now), 1).unwrap();
    }
    assert_eq!(apc(&engine, 1).state, 2);
    let log = format!("{:?}", records(&engine, "interdiction_ground_update"));
    assert_eq!(log.matches("WreckExplosion").count(), 1);
    assert_eq!(log.matches("DeactivateHulk").count(), 1);
}

fn queued_wreck() -> Engine<Vec<u8>> {
    let world = World::new();
    let mut engine = started_with_wrecks(&world);
    run(&mut engine, 100, 1000);
    let key = apc(&engine, 1).key;
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .apply_lethal(key, 0x0380_0001, false)
        .unwrap();
    for now in [1100, 20000] {
        engine.tick_interdiction_ground(at(now), 1).unwrap();
    }
    assert_eq!(apc(&engine, 1).state, 6);
    stand(&mut engine, 0, SIDES[1].1 + 4.);
    engine
}

fn release_destroyer(engine: &mut Engine<Vec<u8>>) {
    ok(engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "wreck-destroyer-leaves".into(),
            reservation_id: reservation(1),
        },
        at(21000),
        1,
    ));
}

#[test]
fn wreck_credit_stops_at_departure_even_when_either_team_reuses_the_slot() {
    for replacement in [Some(0), Some(1), None] {
        let mut engine = queued_wreck();
        release_destroyer(&mut engine);
        if let Some(faction) = replacement {
            ok(engine.handle(
                Request::Reserve {
                    v: BRIDGE_VERSION,
                    request_id: "wreck-replacement-joins".into(),
                    reservation_id: "synthetic-replacement-0001".into(),
                    world_id: 1,
                    player_id: 1,
                    account_id: 3,
                    session_key: format!("{:016x}", 3),
                    access_key: format!("{:016x}", 19),
                    character: serde_json::from_value(
                        json!({"name":"Replacement","faction":faction,
                    "head":0,"voice":0,"universe_id":26}),
                    )
                    .unwrap(),
                },
                at(22000),
                1,
            ));
            assert_eq!(
                engine
                    .reservation_actor("synthetic-replacement-0001")
                    .unwrap()
                    .team(),
                faction
            );
        }
        engine.tick_interdiction_ground(at(35000), 1).unwrap();
        assert_ne!(health(&engine, 0), Some(400));
        let target = engine.reservation_actor(&reservation(0)).unwrap();
        assert_eq!(
            target.last_damage.last_attacker,
            u32::MAX,
            "{replacement:?}"
        );
        let records = records(&engine, "interdiction_ground_update");
        let wreck = records
            .iter()
            .flat_map(|row| row["effects"].as_array().unwrap())
            .filter_map(|effect| effect["effect"].as_str())
            .find(|effect| effect.starts_with("WreckExplosion"))
            .unwrap();
        assert!(wreck.contains("attacker: 4294967295"), "{wreck}");
    }
}

#[test]
fn retired_wreck_hurts_an_intact_apc_without_replacing_its_attacker() {
    for prior in [u32::MAX, 0x0380_0000, 0x0380_0001] {
        let mut engine = queued_wreck();
        let mut other = apc(&engine, 0);
        other.pose.position.x = SIDES[1].1 - 7.;
        let ground = engine.ground_runtime.as_mut().unwrap();
        ground.force_pose(other.key, other.pose).unwrap();
        if prior != u32::MAX {
            ground.apply_explosion_damage(other.key, 1., prior).unwrap();
        }
        release_destroyer(&mut engine);
        engine.tick_interdiction_ground(at(35000), 1).unwrap();
        let damaged = apc(&engine, 0);
        assert!(damaged.health_quarter_points < 796);
        assert_eq!(damaged.last_attacker, prior);
        assert_eq!(damaged.attacker_retired, prior == 0x0380_0001);
    }
}

#[test]
fn failed_wreck_fallback_warns_once_and_the_wave_still_respawns() {
    let mut engine = queued_wreck();
    // Fault injection after startup, only the blast needs these rules.
    engine.character_damage_rules = None;
    for now in [40100, 40200] {
        engine.tick_interdiction_ground(at(now), 1).unwrap();
    }
    assert_eq!(apc(&engine, 1).state, 2);
    let log = format!("{:?}", records(&engine, "interdiction_ground_update"));
    assert_eq!(
        log.matches("acquisition_vehicle_wave_wreck_blast_skipped")
            .count(),
        1
    );
}
