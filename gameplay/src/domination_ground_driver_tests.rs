//! Domination APC driver admission and authenticated owner flow using synthetic sources.
use super::*;

pub(super) fn driver_setup(first_apc: u16) -> (Engine<Vec<u8>>, Value) {
    let (engine, mut value) = domination_apc_setup_at(first_apc);
    let apcs = first_apc..first_apc + 8;
    value["driver_seats"] = json!(
        apcs.clone()
            .map(|index| json!({
                "vehicle_index":index,"seat":0,"maximum_speed_mps":25.
            }))
            .collect::<Vec<_>>()
    );
    for (row, index) in apcs.enumerate() {
        value["vehicles"][usize::from(index)]["maximum_mount_distance_m"] = json!(8.);
        value["vehicles"][usize::from(index)]["maximum_mount_position_age_ms"] = json!(750);
        value["seat_visibility"]["vehicles"][row]["seats"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"seat":0,"occupant_visible":false}));
    }
    (engine, value)
}

#[test]
fn domination_apc_driver_admission_uses_source_kind_in_each_layout() {
    for first_apc in [0, 8] {
        let (engine, source) = driver_setup(first_apc);
        let spawns = engine.spawn_catalog.as_ref().unwrap();
        let load = |value: &Value| Catalog::from_json(&value.to_string(), spawns);
        let catalog = load(&source).unwrap();
        let first_motor_pool = 8 - first_apc;
        assert!(catalog.driver_seat(first_motor_pool).is_none());
        for index in first_apc..first_apc + 8 {
            assert_eq!(catalog.driver_seat(index).unwrap().seat, 0);
            assert_eq!(catalog.seat_occupant_visible(index, 0), Some(false));
            // A v1.0 APC's seats 2-4 are ordinary passenger seats.
            assert!((0..=16).all(|seat| !catalog.is_unserved_gunport(index, seat)));
        }

        let mut partial = source.clone();
        partial["driver_seats"].as_array_mut().unwrap().pop();
        assert!(load(&partial).is_err());

        let mut foreign = source.clone();
        foreign["driver_seats"][0]["vehicle_index"] = json!(first_motor_pool);
        for (field, policy) in [
            ("maximum_mount_distance_m", json!(8.)),
            ("maximum_mount_position_age_ms", json!(750)),
            (
                "passenger_exit_candidates",
                source["vehicles"][usize::from(first_apc)]["passenger_exit_candidates"].clone(),
            ),
        ] {
            foreign["vehicles"][usize::from(first_motor_pool)][field] = policy;
        }
        // Isolate source-kind rejection independently of visibility coverage.
        foreign.as_object_mut().unwrap().remove("seat_visibility");
        assert_eq!(
            load(&foreign).unwrap_err().to_string(),
            "invalid_ground_driver_policy"
        );

        let mut gunner = source.clone();
        gunner["driver_seats"][0]["seat"] = json!(1);
        gunner.as_object_mut().unwrap().remove("seat_visibility");
        assert_eq!(
            load(&gunner).unwrap_err().to_string(),
            "invalid_ground_driver_policy"
        );

        let mut foreign_passenger = source.clone();
        let motor_pool = &mut foreign_passenger["vehicles"][usize::from(first_motor_pool)];
        motor_pool["passenger_seats"] = json!([2]);
        motor_pool["maximum_occupancy"] = json!(1);
        foreign_passenger
            .as_object_mut()
            .unwrap()
            .remove("seat_visibility");
        assert!(load(&foreign_passenger).is_err());

        let mut wrong_passenger = source.clone();
        wrong_passenger["vehicles"][usize::from(first_apc)]["passenger_seats"][0] = json!(1);
        wrong_passenger
            .as_object_mut()
            .unwrap()
            .remove("seat_visibility");
        assert!(load(&wrong_passenger).is_err());

        let mut wrong_capacity = source.clone();
        wrong_capacity["vehicles"][usize::from(first_apc)]["maximum_occupancy"] = json!(7);
        assert!(load(&wrong_capacity).is_err());

        let mut missing_policy = source.clone();
        let apc = missing_policy["vehicles"][usize::from(first_apc)]
            .as_object_mut()
            .unwrap();
        apc.remove("maximum_mount_distance_m");
        apc.remove("maximum_mount_position_age_ms");
        assert_eq!(
            load(&missing_policy).unwrap_err().to_string(),
            "invalid_ground_driver_policy"
        );

        let mut missing_visibility = source.clone();
        missing_visibility["seat_visibility"]["vehicles"][0]["seats"]
            .as_array_mut()
            .unwrap()
            .remove(0);
        assert_eq!(
            load(&missing_visibility).unwrap_err().to_string(),
            "invalid_ground_seat_visibility_inventory"
        );

        let (engine, legacy) = domination_apc_setup_at(first_apc);
        let catalog =
            Catalog::from_json(&legacy.to_string(), engine.spawn_catalog.as_ref().unwrap())
                .unwrap();
        assert!(catalog.driver_seat(first_apc).is_none());
    }
}

pub(crate) fn driver_engine(first_apc: u16) -> Engine<Vec<u8>> {
    let (engine, source) = driver_setup(first_apc);
    let catalog =
        Catalog::from_json(&source.to_string(), engine.spawn_catalog.as_ref().unwrap()).unwrap();
    let floor = ground_driver_test_floor(&engine);
    engine
        .with_ground_vehicles(catalog)
        .unwrap()
        .with_collision_world(floor)
}

pub(crate) fn ready_on_foot(engine: &mut Engine<Vec<u8>>, player: u16, now: u64) {
    ready_on_foot_for(engine, player, 1, now);
}

pub(crate) fn ready_on_foot_for(engine: &mut Engine<Vec<u8>>, player: u16, faction: u8, now: u64) {
    reserve_faction(engine, player, faction);
    let actor = engine.active.as_mut().unwrap();
    ready(actor);
    actor.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    owner_update(engine, now, 0);
}

fn ownership_field(wire: &[u8], profile: wire_profile::WireProfile, index: u16) -> u32 {
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    assert_eq!(bits.read(16), Ok(index.into()));
    if bits.read(1) == Ok(1) {
        assert_eq!(bits.read(1), Ok(1)); // Active field in a creation only.
    }
    assert_eq!(bits.read(1), Ok(1));
    bits.read(16).unwrap()
}

fn wire_packets(
    frames: &[OutboundMessage],
    profile: wire_profile::WireProfile,
    mask: u32,
) -> Vec<Vec<u8>> {
    frames
        .iter()
        .filter_map(|frame| {
            let wire = protocol::decode_hex(&frame.payload_hex);
            let update = ObjectUpdate::decode_with_profile(&wire, profile).ok()?;
            (update.header.object_type_mask == mask).then_some(wire)
        })
        .collect()
}

#[test]
fn domination_apc_driver_moves_with_passengers_and_uses_current_exit_geometry() {
    let mut engine = driver_engine(0);
    let profile = engine.wire_profile;
    let vehicle = 0x0100_0000;
    ready_on_foot(&mut engine, 0, 10);
    assert!(ground_seat_event(&mut engine, true, vehicle, 0, 0, 751).is_empty());
    let actor = engine.active.as_mut().unwrap();
    actor.tracking.server_position(
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        760,
    );
    assert!(ground_seat_event(&mut engine, true, vehicle, 1, 0, 761).is_empty());
    assert!(ground_seat_event(&mut engine, true, vehicle | 8, 0, 0, 762).is_empty());
    assert!(ground_seat_event(&mut engine, true, vehicle, 0, 1, 763).is_empty());
    let grant = ground_seat_event(&mut engine, true, vehicle, 0, 0, 770);
    let grant = wire_packets(&grant, profile, (1 << 1) | (1 << 3));
    assert_eq!(ownership_field(&grant[0], profile, 0), 0);
    assert_eq!(engine.ground_driver_owner(0), Some(0));

    spawn_apc(&mut engine, 1, 1, 0, 780);
    // This Ground-only fixture has no objective snapshot to send after spawn.
    let passenger = engine.active.as_mut().unwrap();
    passenger.objective_delta = Some(Vec::new());
    passenger.objective_assigned = true;
    assert_eq!(engine.active.as_ref().unwrap().ground_seat.unwrap().seat, 9);
    assert!(ground_seat_event(&mut engine, true, vehicle, 0, 1, 800).is_empty());
    let report = |sequence, x| ground_driver_relay(profile, 0, sequence, x);
    dispatch(&mut engine, &report(20, 3232), 840).unwrap();
    assert_eq!(engine.current_ground_vehicle(0).unwrap().position.x, 100.);

    focus(&mut engine, 0);
    dispatch(&mut engine, &report(40, 3232), 870).unwrap();
    assert_eq!(engine.current_ground_vehicle(0).unwrap().position.x, 101.);
    let current = engine.ground_runtime.as_ref().unwrap().get(0).unwrap();
    assert_eq!(current.driver_controls.brake, Some(true));
    let passenger = &engine.peers["synthetic-reservation-0001"];
    assert!(passenger.pending_shared.iter().any(|wire| {
        ObjectUpdate::decode_with_profile(wire, profile)
            .ok()
            .and_then(|update| ground_vehicles::OwnerDynamics::decode(&update, profile).ok())
            .is_some_and(|reports| {
                reports.iter().any(|report| {
                    report.index == 0
                        && report.position.is_some_and(|position| position.x == 101.)
                        && report.brake == Some(true)
                })
            })
    }));
    dispatch(&mut engine, &report(39, 3248), 880).unwrap();
    assert_eq!(engine.current_ground_vehicle(0).unwrap().position.x, 101.);

    reserve_faction(&mut engine, 2, 1);
    ready(engine.active.as_mut().unwrap());
    let late = wire_packets(&owner_update(&mut engine, 890, 0), profile, 1 << 1);
    assert_eq!(ownership_field(&late[0], profile, 0), 0);
    // The first creation row includes the current transform and brake control.
    let mut bits = BitReader::with_profile(&late[0], profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    assert_eq!(bits.read(16), Ok(0));
    for field in 0..30 {
        if bits.read(1).unwrap() == 0 {
            assert!(!matches!(field, 25 | 27));
            continue;
        }
        match field {
            0 => {
                bits.read(1).unwrap();
            }
            1 | 6 | 7 | 20 => {
                bits.read(16).unwrap();
            }
            3 => {
                bits.read(32).unwrap();
            }
            4 | 5 | 19 => {
                bits.read(8).unwrap();
            }
            18 => {
                for width in [8, 16, 32, 32, 32] {
                    bits.read(width).unwrap();
                }
            }
            25 => {
                assert_eq!(bits.read(16), Ok(3232));
                bits.read(17).unwrap();
                bits.read(16).unwrap();
            }
            26 => {
                for _ in 0..4 {
                    bits.read(11).unwrap();
                }
            }
            27 => assert_eq!(bits.read(1), Ok(1)),
            _ => panic!("unexpected vehicle field {field}"),
        }
    }

    focus(&mut engine, 0);
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let current = runtime.get(0).unwrap();
    let (key, pose) = (current.key, current.pose);
    let mut raised = pose;
    raised.position.y = 10.;
    runtime.force_pose(key, raised).unwrap();
    assert!(ground_seat_event(&mut engine, false, vehicle, 0, 0, 900).is_empty());
    assert_eq!(engine.ground_driver_owner(0), Some(0));
    assert_eq!(engine.active.as_ref().unwrap().ground_seat.unwrap().seat, 0);
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .force_pose(key, pose)
        .unwrap();

    let exit = ground_seat_event(&mut engine, false, vehicle, 0, 0, 910);
    let revoke = wire_packets(&exit, profile, (1 << 1) | (1 << 3));
    assert_eq!(
        ownership_field(&revoke[0], profile, 0),
        u32::from(ground_vehicles::SERVER_OWNER)
    );
    assert_eq!(engine.ground_driver_owner(0), None);
    let exit_position = engine
        .active
        .as_ref()
        .unwrap()
        .tracking
        .sample
        .unwrap()
        .position;
    assert_eq!((exit_position.x, exit_position.y), (102., 2.09375));
}

#[test]
fn domination_apc_driver_switch_and_release_revoke_high_slot_without_ejecting_passenger() {
    let mut engine = driver_engine(8);
    let profile = engine.wire_profile;
    let vehicle = 0x0100_0008;
    ready_on_foot(&mut engine, 0, 10);
    assert!(!ground_seat_event(&mut engine, true, vehicle, 0, 0, 20).is_empty());
    assert_eq!(engine.ground_driver_owner(8), Some(0));
    let switched = ground_seat_event(&mut engine, true, vehicle, 2, 0, 25);
    let revoke = wire_packets(&switched, profile, (1 << 1) | (1 << 3));
    assert_eq!(
        ownership_field(&revoke[0], profile, 8),
        u32::from(ground_vehicles::SERVER_OWNER)
    );
    assert_eq!(engine.ground_driver_owner(8), None);
    assert_eq!(engine.active.as_ref().unwrap().ground_seat.unwrap().seat, 2);
    assert!(!ground_seat_event(&mut engine, true, vehicle, 0, 0, 30).is_empty());

    spawn_apc(&mut engine, 1, 1, 8, 40);
    let released = engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "synthetic-domination-driver-release".into(),
            reservation_id: "synthetic-reservation-0000".into(),
        },
        Duration::from_millis(70),
        1,
    );
    assert!(released.ok, "{:?}", released.error);
    assert_eq!(engine.ground_driver_owner(8), None);
    assert_eq!(
        engine.peers["synthetic-reservation-0001"].ground_seat,
        Some(ground_seats::PassengerSeat {
            vehicle_index: 8,
            seat: 9
        })
    );
    assert!(
        wire_packets(&released.messages, profile, 1 << 1)
            .iter()
            .any(|wire| {
                let mut bits = BitReader::with_profile(wire, profile);
                bits.position = profile.header_bits();
                bits.read(19) == Ok((1 << 18) | (8 << 2) | 1)
                    && bits.read(16) == Ok(u32::from(ground_vehicles::SERVER_OWNER))
            })
    );
}

#[test]
fn domination_apc_driver_dynamics_roll_back_on_record_failure() {
    let mut engine = driver_engine(8);
    let profile = engine.wire_profile;
    ready_on_foot(&mut engine, 0, 10);
    assert!(!ground_seat_event(&mut engine, true, 0x0100_0008, 0, 0, 20).is_empty());
    let before = engine.ground_runtime.clone();
    engine.max_log = engine.written;
    assert!(dispatch(&mut engine, &ground_driver_relay(profile, 8, 20, 3232), 120).is_err());
    assert_eq!(engine.ground_runtime, before);
    assert_eq!(engine.ground_driver_owner(8), Some(0));
}

/// Player 0 on foot, in a world whose vehicles can be destroyed.
fn destructible_driver_engine() -> Engine<Vec<u8>> {
    let mut engine = driver_engine(0);
    let spawn_hash = engine
        .spawn_catalog
        .as_ref()
        .unwrap()
        .source_sha256()
        .unwrap();
    let rules = character_damage_rules::Rules::from_json(&json!({
        "schema_version":1,"application_id":20231,"map_name":"synthetic_arena","game_type":2,
        "friendly_fire_multiplier":0.5,"provenance":{"spawn_catalog_sha256":spawn_hash,"source":"synthetic"}
    }).to_string()).unwrap();
    engine = engine.with_character_damage_rules(rules).unwrap();
    engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
    ready_on_foot(&mut engine, 0, 10);
    armored_loadout(&mut engine);
    engine
}

/// Gives the active character the live loadout that blast damage reads.
pub(super) fn armored_loadout(engine: &mut Engine<Vec<u8>>) {
    let actor = engine.active.as_mut().unwrap();
    let mut loadout = actor
        .reservation
        .character
        .loadouts
        .as_ref()
        .unwrap()
        .loadout(&engine.item_catalog, 0)
        .unwrap();
    loadout.inventories[0].slots[12] = Some(3);
    actor.current_inventory_handle = Some(loadout.handle);
    actor.spawned_loadout = Some(loadout);
}

/// Destroys APC 0 with its occupants, and returns the update it sends.
fn destroy_apc(engine: &mut Engine<Vec<u8>>, now_ms: u64) -> Vec<u8> {
    destroy_vehicle(engine, 0, now_ms)
}

/// Destroys vehicle `index` with its occupants, and returns the update it sends.
pub(super) fn destroy_vehicle(engine: &mut Engine<Vec<u8>>, index: u16, now_ms: u64) -> Vec<u8> {
    use crate::{
        acquisition_ground_effects::GroundFrame,
        acquisition_ground_runtime::{Capabilities, Destruction},
        acquisition_vehicle_waves::VehicleWaves,
        domination_structural_world::{BlastCollision, SequenceCollisionState},
    };

    let mut ground = engine.ground_runtime.clone().unwrap();
    let key = ground.get(index).unwrap().key;
    // Isolate the destruction callback and occupants from unrelated blast targets.
    ground
        .configure(
            key,
            Capabilities {
                destruction: Some(Destruction {
                    damage: 0.,
                    full_radius: 0.,
                    half_radius: 0.,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    ground.apply_lethal(key, u32::MAX, true).unwrap();
    let now = Duration::from_millis(now_ms);
    let mut waves = VehicleWaves::start(0, [100, 100]).unwrap();
    let mut changes = std::collections::BTreeMap::new();
    let mut native = engine.owned_acquisition_characters();
    engine
        .stage_ground_updates(
            GroundFrame {
                now,
                dt: 0.,
                waves: &mut waves,
                policy: None,
                filter_row: 0,
                limits: Default::default(),
                domination_blast: Some((
                    BlastCollision {
                        filter_rows: &[0; 32],
                        limits: Default::default(),
                        sequences: &SequenceCollisionState::default(),
                        material_costs: &Default::default(),
                        terrain_materials: None,
                    },
                    0.,
                )),
            },
            &mut ground,
            &mut native,
            &mut changes,
        )
        .unwrap();
    let wire = engine
        .encode_ground_changes(&ground, &changes, now)
        .unwrap()
        .unwrap();
    engine.ground_runtime = Some(ground);
    wire
}

#[test]
fn domination_apc_driver_is_revoked_by_vehicle_destruction() {
    let mut engine = destructible_driver_engine();
    let profile = engine.wire_profile;
    assert!(!ground_seat_event(&mut engine, true, 0x0100_0000, 0, 0, 20).is_empty());
    let wire = destroy_apc(&mut engine, 30);
    assert_eq!(
        ownership_field(&wire, profile, 0),
        u32::from(ground_vehicles::SERVER_OWNER)
    );
    assert_eq!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(0)
            .unwrap()
            .state,
        5
    );
    assert_eq!(engine.ground_driver_owner(0), None);
    assert!(!engine.active.as_ref().unwrap().life.is_alive());
    assert!(engine.active.as_ref().unwrap().ground_seat.is_none());
    dispatch(&mut engine, &ground_driver_relay(profile, 0, 20, 3232), 120).unwrap();
    assert_eq!(engine.current_ground_vehicle(0).unwrap().position.x, 100.);
}

#[test]
fn a_destroyed_apc_kills_the_bots_at_its_wheel_and_gun_and_its_passenger() {
    use crate::{
        acquisition_ground_effects::GroundFrame,
        acquisition_ground_runtime::{Capabilities, Destruction},
        acquisition_vehicle_waves::VehicleWaves,
        domination_structural_world::{BlastCollision, SequenceCollisionState},
    };

    let mut engine = driver_engine(0);
    let spawn_hash = engine
        .spawn_catalog
        .as_ref()
        .unwrap()
        .source_sha256()
        .unwrap();
    let rules = character_damage_rules::Rules::from_json(&json!({
        "schema_version":1,"application_id":20231,"map_name":"synthetic_arena","game_type":2,
        "friendly_fire_multiplier":0.5,"provenance":{"spawn_catalog_sha256":spawn_hash,"source":"synthetic"}
    }).to_string()).unwrap();
    engine = engine.with_character_damage_rules(rules).unwrap();
    engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
    ready_on_foot(&mut engine, 0, 10);
    crate::ground_turrets::tests::opt_in(&mut engine, 0);
    let actor = engine.active.as_mut().unwrap();
    let mut loadout = actor
        .reservation
        .character
        .loadouts
        .as_ref()
        .unwrap()
        .loadout(&engine.item_catalog, 0)
        .unwrap();
    loadout.inventories[0].slots[12] = Some(3);
    actor.current_inventory_handle = Some(loadout.handle);
    actor.spawned_loadout = Some(loadout.clone());
    let bots = [(0, Some(5)), (1, None)].map(|(seat, shown)| {
        crate::bot_ground_seats::tests::board(&mut engine, 0, seat, shown, 15)
    });
    for bot in bots {
        let bot = engine.bot_registry.bots.get_mut(&bot).unwrap();
        bot.target.loadout = loadout.clone();
    }
    ground_seat_event(&mut engine, true, 0x0100_0000, 2, 0, 20);
    assert_eq!(engine.active.as_ref().unwrap().ground_seat.unwrap().seat, 2);

    let mut ground = engine.ground_runtime.clone().unwrap();
    let key = ground.get(0).unwrap().key;
    // Isolate the destruction callback and occupants from unrelated blast targets.
    ground
        .configure(
            key,
            Capabilities {
                destruction: Some(Destruction {
                    damage: 0.,
                    full_radius: 0.,
                    half_radius: 0.,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    ground.apply_lethal(key, u32::MAX, true).unwrap();
    let now = Duration::from_millis(30);
    let mut waves = VehicleWaves::start(0, [100, 100]).unwrap();
    let mut changes = std::collections::BTreeMap::new();
    let mut native = engine.owned_acquisition_characters();
    engine
        .stage_ground_updates(
            GroundFrame {
                now,
                dt: 0.,
                waves: &mut waves,
                policy: None,
                filter_row: 0,
                limits: Default::default(),
                domination_blast: Some((
                    BlastCollision {
                        filter_rows: &[0; 32],
                        limits: Default::default(),
                        sequences: &SequenceCollisionState::default(),
                        material_costs: &Default::default(),
                        terrain_materials: None,
                    },
                    0.,
                )),
            },
            &mut ground,
            &mut native,
            &mut changes,
        )
        .unwrap();
    // The vehicle's own update follows the deaths, as in the tick.
    let wire = engine
        .encode_ground_changes(&ground, &changes, now)
        .unwrap()
        .unwrap();
    engine.ground_runtime = Some(ground);
    engine.revoke_stale_bot_ground_turrets();
    engine.active.as_mut().unwrap().queue_shared(wire);
    for bot in bots {
        let bot = &engine.bot_registry.bots[&bot];
        assert_eq!((bot.health, bot.seat), (0, None));
    }
    let actor = engine.active.as_ref().unwrap();
    assert!(!actor.life.is_alive() && actor.ground_seat.is_none());
    let apc = engine.ground_runtime.as_ref().unwrap().get(0).unwrap();
    assert_eq!(apc.state, 5);
    assert!(!apc.turret.as_ref().unwrap().has_grant());
    let sight = crate::bot_ground_seats::tests::Sight::of(&engine);
    for body in [0, bots[0], bots[1]] {
        assert_eq!(sight.seat(0, body), None);
    }
    assert_eq!(sight.wheel_and_gun(0, 0), (Some(0x105), Some(u16::MAX)));
}

/// A client that has none of the creation list yet is sent the driver taking the
/// APC and driving it off by the relays, and its loss and return as broadcasts.
#[test]
fn a_joiner_does_not_keep_the_driver_or_the_place_of_an_apc_that_was_lost() {
    let mut engine = destructible_driver_engine();
    let profile = engine.wire_profile;
    let start = engine.current_ground_vehicle(0).unwrap().position.x;
    reserve_faction(&mut engine, 1, 1);
    ready(engine.active.as_mut().unwrap());
    engine.active.as_mut().unwrap().pending_shared.clear();
    focus(&mut engine, 0);

    let actor = engine.active.as_ref().unwrap();
    let mut mount = 0x0216u16.to_be_bytes().to_vec();
    for value in [0x0100_0000u32, 0, 0x0380_0000] {
        mount.extend(value.to_be_bytes());
    }
    let request = Request::Event {
        v: BRIDGE_VERSION,
        request_id: "synthetic-driver-mount".into(),
        reservation_id: actor.reservation.id.clone(),
        world_id: actor.reservation.world,
        player_id: 0,
        transport: Transport::Udp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(&mount),
    };
    let response = engine.handle(request, Duration::from_millis(20), 1);
    assert!(response.ok, "{:?}", response.error);
    assert_eq!(engine.ground_driver_owner(0), Some(0));
    focus(&mut engine, 0);
    dispatch(&mut engine, &ground_driver_relay(profile, 0, 20, 3232), 120).unwrap();
    assert_ne!(engine.current_ground_vehicle(0).unwrap().position.x, start);
    let queued = engine.peers["synthetic-reservation-0001"]
        .pending_shared
        .len();
    assert!(queued >= 2, "{queued}");

    let lost = destroy_apc(&mut engine, 130);
    engine.broadcast_ground_packet(lost);
    let ground = engine.ground_runtime.as_mut().unwrap();
    let vehicle = ground.get(0).unwrap();
    let (key, mut pose) = (vehicle.key, vehicle.pose);
    pose.position.x = start;
    ground.force_pose(key, pose).unwrap();
    let back = engine
        .encode_ground_changes(
            engine.ground_runtime.as_ref().unwrap(),
            &[(0, (1 << 25) | (1 << 26))].into(),
            Duration::from_millis(140),
        )
        .unwrap()
        .unwrap();
    engine.broadcast_ground_packet(back);

    focus(&mut engine, 1);
    assert!(super::ground_deploy_screen::assert_ends_on_the_current_state(&mut engine, 0, 200) > 0);
}

/// SYNTHETIC: APC 0 is the spawn point of squad 1 only; every other squad,
/// including squad 0 where the first human lands, uses APC 1.
pub(crate) fn squad_owned_apc_engine() -> Engine<Vec<u8>> {
    let mut engine = driver_engine(0);
    let mut spawn = domination_apc_spawn_json(0);
    spawn["active"]["default_spawn"] = json!(1);
    spawn["active"]["available"] = json!([1]);
    for squad in spawn["maps"][0]["squads"].as_array_mut().unwrap() {
        let owns_apc_zero = squad["index"] == 1;
        squad["default_spawn"] = json!(if owns_apc_zero { 0 } else { 1 });
        squad["available"] = json!([if owns_apc_zero { 0 } else { 1 }]);
    }
    engine.spawn_catalog = Some(spawns(spawn).unwrap());
    engine
}

fn on_foot_at_apcs(engine: &mut Engine<Vec<u8>>, now: u64) {
    engine.active.as_mut().unwrap().tracking.server_position(
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        now,
    );
}

fn last_denial(engine: &Engine<Vec<u8>>) -> Option<String> {
    let log = String::from_utf8(engine.writer.clone()).unwrap();
    log.lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|record| record["decoded"]["type"] == "mount_seat")
        .and_then(|record| record["gameplay_denial"].as_str().map(str::to_owned))
}

#[test]
fn a_squad_apc_seats_only_its_own_squad_while_its_seats_are_held() {
    let mut engine = squad_owned_apc_engine();
    ready_on_foot(&mut engine, 0, 10);
    assert_eq!(
        engine.active.as_ref().unwrap().squad_catalog.squad_index(),
        0
    );
    on_foot_at_apcs(&mut engine, 760);
    // Squad 0 does not own APC 0: its eight held seats fill the whole APC.
    assert!(ground_seat_event(&mut engine, true, 0x0100_0000, 2, 0, 770).is_empty());
    assert_eq!(
        last_denial(&engine).as_deref(),
        Some("ground_seats_reserved_for_other_squads")
    );
    assert_eq!(engine.active.as_ref().unwrap().ground_seat, None);
    // Its own APC 1 seats it.
    assert!(!ground_seat_event(&mut engine, true, 0x0100_0001, 2, 0, 780).is_empty());
    assert_eq!(
        engine
            .active
            .as_ref()
            .unwrap()
            .ground_seat
            .unwrap()
            .vehicle_index,
        1
    );
}

#[test]
fn a_member_of_the_owning_squad_can_take_a_squad_apc_seat() {
    let mut engine = squad_owned_apc_engine();
    ready_on_foot(&mut engine, 0, 10);
    let actor = engine.active.as_mut().unwrap();
    actor.squad_catalog = std::sync::Arc::new(actor.squad_catalog.for_squad(1).unwrap());
    on_foot_at_apcs(&mut engine, 760);
    assert!(!ground_seat_event(&mut engine, true, 0x0100_0000, 2, 0, 770).is_empty());
    assert_eq!(
        engine.active.as_ref().unwrap().ground_seat,
        Some(crate::ground_seats::PassengerSeat {
            vehicle_index: 0,
            seat: 2,
        })
    );
}

#[test]
fn an_apc_that_no_squad_spawns_at_seats_anyone_on_its_side() {
    let mut engine = squad_owned_apc_engine();
    ready_on_foot(&mut engine, 0, 10);
    on_foot_at_apcs(&mut engine, 760);
    // APC 2 is no squad's spawn point, so it holds no seats.
    assert!(!ground_seat_event(&mut engine, true, 0x0100_0002, 2, 0, 770).is_empty());
    assert_eq!(
        engine
            .active
            .as_ref()
            .unwrap()
            .ground_seat
            .unwrap()
            .vehicle_index,
        2
    );
}

/// One client packet through the whole request path, where shared packets are
/// relayed to the other players.
pub(crate) fn client_packet(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    wire: &[u8],
    now_ms: u64,
) -> Vec<OutboundMessage> {
    let response = engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: format!("synthetic-packet-{player}-{now_ms}"),
            reservation_id: format!("synthetic-reservation-{player:04}"),
            world_id: 1,
            player_id: player,
            transport: Transport::Udp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(wire),
        },
        Duration::from_millis(now_ms),
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    response.messages
}

/// The object updates in a response for one recipient, in order.
pub(super) fn updates(messages: &[OutboundMessage], id: &str) -> Vec<Vec<u8>> {
    messages
        .iter()
        .filter(|message| message.reservation_id == id)
        .map(|message| protocol::decode_hex(&message.payload_hex))
        .filter(|wire| wire.starts_with(&[0, 8]))
        .collect()
}

fn masks(updates: &[Vec<u8>], profile: wire_profile::WireProfile) -> Vec<u32> {
    updates
        .iter()
        .map(|wire| {
            ObjectUpdate::decode_with_profile(wire, profile)
                .unwrap()
                .header
                .object_type_mask
        })
        .collect()
}

/// The 2.12 updates a client gets for these, with every vehicle family sent:
/// their object type masks, and whether they create Turrets.
fn sent_212(updates: &[Vec<u8>]) -> (Vec<u32>, bool) {
    use crate::protocol_v212::{
        OptIn,
        live::{Dialect, LiveConfig},
    };
    let dialect = Dialect::new(
        OptIn::from_value(Some("1")).unwrap(),
        LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap(),
    );
    let mut masks = Vec::new();
    let mut turrets_created = false;
    for update in updates {
        let sent = dialect.outbound(update);
        turrets_created |= sent.notes.contains(&"v212_turret_created_first");
        // The 23-bit object type mask follows the 96-bit header start.
        masks.extend(
            sent.messages
                .iter()
                .map(|wire| u32::from_be_bytes([0, wire[12], wire[13], wire[14]]) >> 1),
        );
    }
    (masks, turrets_created)
}

/// A joiner on its first update, before any of its creation lists.
pub(crate) fn joining(engine: &mut Engine<Vec<u8>>, player: u16) {
    reserve_faction(engine, player, 1);
    let joiner = engine.active.as_mut().unwrap();
    ready(joiner);
    joiner.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
}

pub(crate) fn empty_update(
    profile: wire_profile::WireProfile,
    sequence: u32,
    timestamp_ms: u32,
) -> Vec<u8> {
    ObjectUpdate {
        header: UpdateHeader {
            sequence,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms,
        },
        wire: &[],
    }
    .encode_empty_with_profile(profile)
    .unwrap()
}

/// A joiner's ground vehicle list is a creation (`active` with a type token).
/// A second creation makes a 2.12 client destroy and rebuild its vehicles, and
/// it deletes guns of bunkers that are not rebuilt. A driver's vehicle is put
/// back where the server last had it. Later vehicle updates stay shared.
#[test]
fn a_joiners_ground_vehicle_creation_is_not_sent_to_a_bunker_gunner_or_a_driver() {
    const GUNNER: &str = "synthetic-reservation-0000";
    const DRIVER: &str = "synthetic-reservation-0001";
    const JOINER: &str = "synthetic-reservation-0002";
    let mut engine = driver_engine(0);
    let profile = engine.wire_profile;
    ready_on_foot(&mut engine, 0, 10);
    let gunner = engine.active.as_mut().unwrap();
    gunner.mounted_bunker = Some(0);
    gunner.mounted_seat = Some(0);
    ready_on_foot(&mut engine, 1, 20);
    engine.active.as_mut().unwrap().tracking.server_position(
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        760,
    );
    assert!(!ground_seat_event(&mut engine, true, 0x0100_0000, 0, 1, 770).is_empty());
    assert_eq!(engine.ground_driver_owner(0), Some(1));

    // Settle what the two are still owed before the join.
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.pending_shared.clear();
    }

    joining(&mut engine, 2);
    let messages = client_packet(&mut engine, 2, &empty_update(profile, 1, 800), 800);
    let joined = updates(&messages, JOINER);
    assert_eq!(masks(&joined, profile), [1 << 1]);
    assert_eq!(sent_212(&joined), (vec![1 << 21, 1 << 1], true));
    for held in [GUNNER, DRIVER] {
        assert_eq!(
            masks(&updates(&messages, held), profile),
            [0u32; 0],
            "{held}"
        );
        assert!(engine.peers[held].pending_shared.is_empty(), "{held}");
    }

    // The driver's vehicle still moves for the gunner: an update of vehicle 0
    // that carries movement only (the decoder refuses any creation field) and
    // in 2.12 form touches no Turret.
    let report = ground_driver_relay(profile, 0, 40, 3232);
    let messages = client_packet(&mut engine, 1, &report, 870);
    let shared = updates(&messages, GUNNER);
    assert_eq!(shared.len(), 1);
    let update = ObjectUpdate::decode_with_profile(&shared[0], profile).unwrap();
    let moved = ground_vehicles::OwnerDynamics::decode(&update, profile).unwrap();
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].index, 0);
    assert_eq!(moved[0].position.unwrap().x, 101.);
    assert_eq!(sent_212(&shared), (vec![1 << 1], false));
    // The same decoder refuses the joiner's creation.
    let creation = ObjectUpdate::decode_with_profile(&joined[0], profile).unwrap();
    assert!(ground_vehicles::OwnerDynamics::decode(&creation, profile).is_err());
}

/// More than 16 vehicles take a second creation packet, on the joiner's next
/// update. Neither packet reaches the players already there.
#[test]
fn every_packet_of_a_joiners_ground_vehicle_creation_stays_with_the_joiner() {
    const VEHICLES: u16 = 17;
    const HELD: &str = "synthetic-reservation-0000";
    const JOINER: &str = "synthetic-reservation-0001";
    let mut engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    let mut spawn = acquisition_entry::acquisition_spawns();
    spawn["maps"][0]["spawn_count"] = json!(VEHICLES);
    spawn["maps"][0]["locations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"index":16,"token":1016,"kind":"insertion",
            "position":{"x":132.,"y":3.,"z":100.}}));
    engine.spawn_catalog = Some(spawns(spawn).unwrap());
    let mut value = catalog(&engine);
    let template = value["vehicles"][0].clone();
    value["vehicles"] = json!(
        (0..VEHICLES)
            .map(|index| {
                let mut vehicle = template.clone();
                vehicle["index"] = json!(index);
                vehicle["spawn_point_index"] = json!(index);
                vehicle["spawn_point_token"] = json!(1000 + index);
                vehicle
            })
            .collect::<Vec<_>>()
    );
    let vehicles =
        Catalog::from_json(&value.to_string(), engine.spawn_catalog.as_ref().unwrap()).unwrap();
    assert_eq!(vehicles.batch_count(), 2);
    let mut engine = engine.with_ground_vehicles(vehicles).unwrap();
    let profile = engine.wire_profile;
    ready_on_foot(&mut engine, 0, 10);
    owner_update(&mut engine, 20, 0);
    assert_eq!(engine.active.as_ref().unwrap().ground_vehicle_batch, 2);
    engine.active.as_mut().unwrap().pending_shared.clear();

    joining(&mut engine, 1);
    let mut created = Vec::new();
    for sequence in 1..=2 {
        let now = 800 + sequence * 50;
        let wire = empty_update(profile, sequence, now);
        let messages = client_packet(&mut engine, 1, &wire, now.into());
        let joined = updates(&messages, JOINER);
        assert_eq!(masks(&joined, profile), [1 << 1], "packet {sequence}");
        assert_eq!(
            sent_212(&joined),
            (vec![1 << 21, 1 << 1], true),
            "{sequence}"
        );
        let mut bits = BitReader::with_profile(&joined[0], profile);
        bits.position = profile.header_bits();
        assert_eq!(bits.read(1), Ok(1));
        created.push(bits.read(16).unwrap());
        assert_eq!(updates(&messages, HELD), [[0u8; 0]; 0], "packet {sequence}");
        assert!(engine.peers[HELD].pending_shared.is_empty());
    }
    assert_eq!(created, [0, 16]);
    assert_eq!(
        engine.active.as_ref().unwrap().ground_vehicle_batch,
        2,
        "the joiner holds the whole list"
    );
}

#[path = "vehicle_collision_tests.rs"]
pub(crate) mod vehicle_collision;

#[path = "vehicle_follow_tests.rs"]
mod vehicle_follow;

#[test]
fn a_destroyed_vehicle_revokes_each_gunport_and_kills_its_occupants() {
    let mut engine = destructible_driver_engine();
    let catalog = engine.ground_vehicles.as_mut().unwrap();
    catalog.use_v212_apc_seats();
    catalog.set_turret_policies(crate::ground_turrets::tests::port_policies(0));
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .configure_turrets(catalog);
    for player in 0..4u16 {
        let now = 20 + u64::from(player) * 20;
        if player != 0 {
            ready_on_foot(&mut engine, player, now - 10);
            armored_loadout(&mut engine);
        }
        engine.active.as_mut().unwrap().ground_vehicle_batch = 2;
        assert!(
            !ground_seat_event(
                &mut engine,
                true,
                0x0100_0000,
                u32::from(player) + 1,
                player,
                now
            )
            .is_empty()
        );
    }
    assert_eq!(engine.active_ground_gunners().len(), 4);
    let wire = destroy_apc(&mut engine, 130);
    for actor in engine.active.iter().chain(engine.peers.values()) {
        assert!(!actor.life.is_alive() && actor.ground_seat.is_none());
    }
    for block in 0..4 {
        assert!(!engine.ground_turret(block * 32).unwrap().has_grant());
    }
    use crate::protocol_v212::{
        live_objects::{BitIn, IndexMap, to_v212},
        live_vehicles::Vehicles,
    };
    let vehicles = Vehicles::parse(Some("ground,turret"), Some("3"))
        .unwrap()
        .with_gunports(1)
        .unwrap();
    let done = to_v212(
        &wire,
        1,
        u32::MAX,
        &IndexMap::default().with_vehicles(vehicles),
    );
    assert!(done.notes.is_empty());
    let mut bits = BitIn::new(&done.bytes);
    for width in [64, 32, 23, 32, 1, 16] {
        bits.read(width).unwrap();
    }
    for width in [
        1, 16, 16, 32, 8, 8, 16, 16, 16, 16, 120, 8, 16, 8, 8, 1, 49, 44, 1, 10, 1,
    ] {
        if bits.read(1).unwrap() == 1 {
            if width > 64 {
                bits.read(width - 64).unwrap();
            }
            bits.read(width.min(64)).unwrap();
        }
    }
    assert_eq!(bits.read(1), Ok(0));
    for slot in [32, 48, 49, 50] {
        assert_eq!(bits.read(17), Ok(65536 + slot));
        assert_eq!(bits.read(3), Ok(1));
        assert_eq!(bits.read(16), Ok(65535));
        assert_eq!(bits.read(6), Ok(0));
    }
    assert_eq!(bits.read(1), Ok(0));
}
