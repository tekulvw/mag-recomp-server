//! SYNTHETIC ground vehicle exits: seat numbers the client and server disagree
//! on, leftover requests, and vehicles with no clear exit point.
//! Every map, vehicle and number here is invented.
use super::seat_order::*;
use super::*;
use crate::{collision::CollisionWorld, ground_seats::PassengerSeat};

/// The Domination driver fixture's APCs, with point 16 (115, 3, 115) as every
/// squad's alternate insertion.
fn domination_engine() -> Engine<Vec<u8>> {
    let (mut engine, mut value) = domination_ground_driver::driver_setup(8);
    let mut spawn = domination_apc_spawn_json(8);
    spawn["maps"][0]["spawn_count"] = json!(17);
    spawn["maps"][0]["locations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"index":16,"token":1016,"kind":"alternate",
            "position":{"x":115.,"y":3.,"z":115.}}));
    let available = json!([8, 9, 16]);
    spawn["active"]["available"] = available.clone();
    for squad in spawn["maps"][0]["squads"].as_array_mut().unwrap() {
        squad["available"] = available.clone();
    }
    let spawns = spawns_from_value(spawn);
    value["source"]["spawn_catalog_sha256"] = json!(spawns.source_sha256().unwrap());
    let catalog = Catalog::from_json(&value.to_string(), &spawns).unwrap();
    engine.spawn_catalog = Some(spawns);
    let floor = ground_driver_test_floor(&engine);
    engine
        .with_ground_vehicles(catalog)
        .unwrap()
        .with_collision_world(floor)
}

/// The Acquisition escort fixture, with point 17 (115, 3, 115) as the attacking
/// squads' alternate insertion and point 18 (85, 3, 115) as the defenders'.
fn escort_engine() -> Engine<Vec<u8>> {
    let mut spawn = acquisition_entry::acquisition_spawns();
    spawn["active"]["available"] = json!([0, 17]);
    let map = &mut spawn["maps"][0];
    map["spawn_count"] = json!(18);
    for (index, x) in [(17, 115.), (18, 85.)] {
        map["locations"].as_array_mut().unwrap().push(
            json!({"index":index,"token":1000 + index,"kind":"alternate",
                "position":{"x":x,"y":3.,"z":115.}}),
        );
    }
    for squad in map["squads"].as_array_mut().unwrap() {
        let team = squad["team"].as_u64().unwrap();
        squad["available"]
            .as_array_mut()
            .unwrap()
            .push(json!(17 + team));
    }
    escort_driver_engine_from(spawn)
}

/// The fixture floor (y = 2, 80..120) and solid boxes (min, max).
fn world_with(engine: &Engine<Vec<u8>>, boxes: &[([f64; 3], [f64; 3])]) -> CollisionWorld {
    let mut vertices = vec![
        [80., 2., 80.],
        [80., 2., 120.],
        [120., 2., 80.],
        [120., 2., 120.],
    ];
    let mut triangles = vec![[0, 1, 2], [1, 2, 3]];
    for (lo, hi) in boxes {
        let n = vertices.len();
        for k in 0..8 {
            vertices.push(std::array::from_fn(|axis| {
                if k >> axis & 1 == 0 {
                    lo[axis]
                } else {
                    hi[axis]
                }
            }));
        }
        for [a, b, c, d] in [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ] {
            triangles.push([n + a, n + b, n + c]);
            triangles.push([n + a, n + c, n + d]);
        }
    }
    CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":engine.map_name(),"build":"synthetic",
                "provenance":["synthetic"],"coverage":"provisional","unknowns":[]},
            "instances":[{"id":"invented","vertices_xyz":vertices,"triangles":triangles}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

/// Thin walls close around the vehicles at (100, 3, 100): there is no room to
/// stand inside them, and nobody can step through.
const CELL: [([f64; 3], [f64; 3]); 4] = [
    ([99.3, 2., 99.3], [99.4, 8., 100.7]),
    ([100.6, 2., 99.3], [100.7, 8., 100.7]),
    ([99.3, 2., 99.3], [100.7, 8., 99.4]),
    ([99.3, 2., 100.6], [100.7, 8., 100.7]),
];

fn gunner_policy(engine: &mut Engine<Vec<u8>>) {
    crate::ground_turrets::tests::opt_in(engine, 8);
}

fn feet(engine: &Engine<Vec<u8>>) -> CharacterPosition {
    engine
        .active
        .as_ref()
        .unwrap()
        .tracking
        .sample
        .unwrap()
        .position
}

fn gun_granted(engine: &Engine<Vec<u8>>) -> bool {
    let apc = engine.ground_runtime.as_ref().unwrap().get(8).unwrap();
    apc.turret.as_ref().unwrap().has_grant()
}

const VEHICLE: u32 = 1 << 1;

#[test]
fn a_passenger_the_client_shows_at_the_gun_gets_out_and_the_gunner_stays() {
    let mut engine = domination_engine();
    gunner_policy(&mut engine);
    seated(&mut engine, 1, 1, 10);
    seated(&mut engine, 0, 5, 30);
    let profile = engine.wire_profile;

    let exit = ground_seat_event(&mut engine, false, APC, 1, 0, 2050);
    assert_eq!(own_seat(&engine), None);
    let event = last_event(&engine);
    assert_eq!(event["gameplay_denial"], json!(null));
    assert_eq!(event["decoded"]["seat_id"], json!(1));
    assert_eq!(event["decoded"]["server_seat"], json!(5));
    assert_eq!(event["decoded"]["exit"]["fallback"], json!(null));
    // The exit names the player only: neither gun nor wheel changes hands.
    let own = protocol::decode_hex(
        &exit
            .iter()
            .find(|frame| frame.player_id == 0)
            .unwrap()
            .payload_hex,
    );
    assert_eq!(mask(&own, profile), CHARACTER);
    let gunner = &engine.peers["synthetic-reservation-0001"];
    assert!(engine.is_ground_gunner(gunner));
    assert!(gun_granted(&engine));
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().turret_owner,
        Some(1)
    );

    // Asking again repeats the same update and changes nothing.
    let (at, transitions) = (
        feet(&engine),
        engine.active.as_ref().unwrap().seat_transitions.len(),
    );
    let again = ground_seat_event(&mut engine, false, APC, 1, 0, 2060);
    assert_eq!(protocol::decode_hex(&again[0].payload_hex), own);
    assert_eq!(own_seat(&engine), None);
    assert_eq!(feet(&engine), at);
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.seat_transitions.len(), transitions);
    assert!(gun_granted(&engine));
}

#[test]
fn leaving_the_wheel_or_the_gun_under_another_seat_number_releases_it() {
    let mut engine = domination_engine();
    gunner_policy(&mut engine);
    let profile = engine.wire_profile;
    seated(&mut engine, 0, 0, 10);
    assert_eq!(engine.ground_driver_owner(8), Some(0));
    let exit = ground_seat_event(&mut engine, false, APC, 4, 0, 2030);
    assert_eq!(own_seat(&engine), None);
    assert_eq!(engine.ground_driver_owner(8), None);
    assert_eq!(
        mask(&protocol::decode_hex(&exit[0].payload_hex), profile),
        VEHICLE | CHARACTER
    );
    assert_eq!(last_event(&engine)["decoded"]["server_seat"], json!(0));

    seated(&mut engine, 1, 1, 2040);
    assert!(gun_granted(&engine));
    ground_seat_event(&mut engine, false, APC, 0, 1, 4060);
    assert_eq!(own_seat(&engine), None);
    assert!(!gun_granted(&engine));
    assert_eq!(last_event(&engine)["decoded"]["server_seat"], json!(1));
}

#[test]
fn an_exit_from_another_vehicle_or_for_another_character_is_still_refused() {
    let mut engine = domination_engine();
    seated(&mut engine, 1, 6, 10);
    seated(&mut engine, 0, 5, 30);
    for (vehicle, character, reason) in [
        (APC + 1, 0, "ground_passenger_seat_not_owned"),
        (APC, 1, "invalid_ground_exit_target"),
    ] {
        for seat in [5, 6] {
            assert!(ground_seat_event(&mut engine, false, vehicle, seat, character, 50).is_empty());
            let event = last_event(&engine);
            assert_eq!(event["gameplay_denial"], json!(reason));
            assert_eq!(own_seat(&engine), Some(5));
        }
    }
    let other = &engine.peers["synthetic-reservation-0001"];
    assert_eq!(
        other.ground_seat,
        Some(PassengerSeat {
            vehicle_index: 8,
            seat: 6
        })
    );
    // On foot, a request for a vehicle never entered is refused as before.
    ground_seat_event(&mut engine, false, APC, 5, 0, 60);
    assert!(ground_seat_event(&mut engine, false, APC + 1, 5, 0, 70).is_empty());
}

/// Every one of `seats` lets a player out onto the squad's alternate insertion,
/// at `x`, while walls leave no room to stand beside the vehicle.
fn assert_blocked_exits(
    engine: &mut Engine<Vec<u8>>,
    vehicle: u32,
    seats: &[u32],
    x: f32,
    now: u64,
) {
    let player = engine.active.as_ref().unwrap().reservation.player;
    let blocked = world_with(engine, &CELL);
    engine.collision_world = Some(blocked);
    for (n, seat) in seats.iter().enumerate() {
        let now = now + 20 * n as u64;
        // Back at the vehicle, as after a walk.
        engine.active.as_mut().unwrap().tracking.client_stands_at(
            CharacterPosition {
                x: 100.,
                y: 3.,
                z: 100.,
            },
            now,
        );
        assert!(!ground_seat_event(engine, true, vehicle, *seat, player, now + 1).is_empty());
        let index = vehicle as u16;
        assert_eq!(
            engine
                .ground_exit(&engine.current_ground_vehicle(index).unwrap(), player)
                .err(),
            Some("ground_exit_no_qualified_current_candidate")
        );
        assert!(!ground_seat_event(engine, false, vehicle, *seat, player, now + 2).is_empty());
        assert_eq!(own_seat(engine), None, "seat {seat}");
        assert!(engine.active.as_ref().unwrap().life.is_alive());
        let feet = feet(engine);
        assert_eq!((feet.x, feet.z), (x, 115.));
        assert!((2. ..2.1).contains(&feet.y), "{feet:?}");
        let exit = last_event(engine)["decoded"]["exit"].clone();
        assert_eq!(exit["fallback"], json!("alternate_insertion"));
        assert_eq!(exit["candidate_index"], json!(null));
        assert_eq!(exit["map"], json!(engine.map_name()));
    }
}

#[test]
fn a_walled_in_domination_apc_lets_its_driver_gunner_and_passengers_out() {
    let mut engine = domination_engine();
    gunner_policy(&mut engine);
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    assert_blocked_exits(&mut engine, APC, &[0, 1, 9], 115., 20);
    assert_eq!(engine.ground_driver_owner(8), None);
    assert!(!gun_granted(&engine));
}

#[test]
fn a_walled_in_escort_lets_its_driver_and_passengers_out() {
    let mut engine = escort_engine();
    // The player attacks; the defenders' insertion is as near.
    assert_blocked_exits(&mut engine, 0x0100_0004, &[0, 2], 115., 20);
    assert_eq!(engine.ground_driver_owner(4), None);
}

#[test]
fn a_blocked_exit_point_is_replaced_by_a_clear_place_beside_the_vehicle() {
    let mut engine = domination_engine();
    seated(&mut engine, 0, 5, 10);
    // A pillar on the only exit point, (101, 100).
    let pillar = world_with(&engine, &[([100.6, 2., 99.6], [101.4, 6., 100.4])]);
    engine.collision_world = Some(pillar);
    ground_seat_event(&mut engine, false, APC, 5, 0, 30);
    let feet = feet(&engine);
    let exit = last_event(&engine)["decoded"]["exit"].clone();
    assert_eq!(exit["fallback"], json!("nearby_search"));
    assert_eq!(exit["candidate_index"], json!(0));
    assert_eq!(exit["position"], json!([feet.x, feet.y, feet.z]));
    let (dx, dz) = (f64::from(feet.x) - 100., f64::from(feet.z) - 100.);
    // Off the hull, near the exit point, on the floor and out of the pillar.
    assert!(
        dx.hypot(dz) >= 0.99 && (dx - 1.).hypot(dz) <= 3.01,
        "{feet:?}"
    );
    assert!((dx - 1.).abs() >= 0.74 || dz.abs() >= 0.74, "{feet:?}");
    assert!((2. ..2.1).contains(&feet.y), "{feet:?}");
}

/// At the edge of the world the only exit point can be beyond it. Whoever is
/// aboard gets out beside the vehicle all the same, and at once.
#[test]
fn everyone_gets_out_of_a_vehicle_at_the_edge_of_the_world() {
    // Facing back, its exit point is 1 m towards smaller X.
    let turned = [0., 1., 0., 0.];
    let last = 2048. - 1. / 32.;
    for (x, rotation) in [(0.5, turned), (last, [0., 0., 0., 1.])] {
        for seat in [0, 1, 5] {
            let mut engine = domination_engine();
            gunner_policy(&mut engine);
            seated(&mut engine, 0, seat, 10);
            let ground = (
                [f64::from(x) - 20., 1., 80.],
                [f64::from(x) + 20., 2., 120.],
            );
            engine.collision_world = Some(world_with(&engine, &[ground]));
            let runtime = engine.ground_runtime.as_mut().unwrap();
            let vehicle = runtime.get(8).unwrap();
            let key = vehicle.key;
            let position = CharacterPosition {
                x,
                ..vehicle.pose.position
            };
            let pose = crate::acquisition_ground_runtime::Pose { position, rotation };
            runtime.force_pose(key, pose).unwrap();
            ground_seat_event(&mut engine, false, APC, seat, 0, 30);
            let event = last_event(&engine);
            assert_eq!(own_seat(&engine), None, "{x} seat {seat}: {event}");
            let exit = event["decoded"]["exit"].clone();
            assert_eq!(exit["fallback"], json!("nearby_search"), "{event}");
            let feet = feet(&engine);
            assert!(
                feet.validate().is_ok() && (feet.x - x).abs() < 6.,
                "{feet:?}"
            );
        }
    }
}

#[test]
fn a_clear_place_behind_a_wall_is_not_used() {
    let mut engine = domination_engine();
    seated(&mut engine, 0, 5, 10);
    // The floor beyond the walls is clear and within the search's reach.
    let cell = world_with(&engine, &CELL);
    engine.collision_world = Some(cell);
    ground_seat_event(&mut engine, false, APC, 5, 0, 30);
    let exit = last_event(&engine)["decoded"]["exit"].clone();
    assert_eq!(exit["fallback"], json!("alternate_insertion"));
    assert_eq!((feet(&engine).x, feet(&engine).z), (115., 115.));
}

#[test]
fn a_buried_insertion_is_never_used() {
    let mut engine = domination_engine();
    seated(&mut engine, 0, 5, 10);
    // Solid layers around every insertion: the exit stays refused.
    let layers = (0..8).map(|n| {
        let y = 2.5 + 0.5 * f64::from(n);
        ([110., y, 110.], [119.9, y + 0.1, 119.9])
    });
    let boxes: Vec<_> = CELL.into_iter().chain(layers).collect();
    let buried = world_with(&engine, &boxes);
    engine.collision_world = Some(buried);
    assert!(ground_seat_event(&mut engine, false, APC, 5, 0, 30).is_empty());
    assert_eq!(own_seat(&engine), Some(5));
    assert_eq!(
        last_event(&engine)["gameplay_denial"],
        json!("ground_exit_no_qualified_current_candidate")
    );
}

const EARLIER_SEAT: &str = "exit_names_earlier_seat";

#[test]
fn a_leftover_exit_does_not_eject_a_player_from_a_new_seat() {
    // Out of seat 5, into seat 6, and the exit for seat 5 comes again.
    let mut engine = domination_engine();
    seated(&mut engine, 0, 5, 10);
    ground_seat_event(&mut engine, false, APC, 5, 0, 1000);
    seated_again(&mut engine, 6, 1100);
    // The seat was given at 1105 ms.
    for now in [1110, 2000, 3104] {
        assert!(ground_seat_event(&mut engine, false, APC, 5, 0, now).is_empty());
        let event = last_event(&engine);
        assert_eq!(event["gameplay_denial"], json!(EARLIER_SEAT));
        assert_eq!(event["decoded"]["server_seat"], json!(6));
        assert_eq!(own_seat(&engine), Some(6));
    }
    // A client that still shows seat 5 then is not leftover: it gets out.
    assert!(!ground_seat_event(&mut engine, false, APC, 5, 0, 3105).is_empty());
    assert_eq!(own_seat(&engine), None);

    // Dead in seat 4, alive again in another seat of the same APC.
    let mut engine = domination_engine();
    seated(&mut engine, 0, 4, 10);
    let seat = respawn_seated(&mut engine, 1000);
    assert_ne!(seat, 4);
    assert!(ground_seat_event(&mut engine, false, APC, 4, 0, 1900).is_empty());
    assert_eq!(last_event(&engine)["gameplay_denial"], json!(EARLIER_SEAT));
    assert_eq!(own_seat(&engine), Some(seat));
    // Naming the seat the server holds is never delayed.
    assert!(!ground_seat_event(&mut engine, false, APC, seat.into(), 0, 1901).is_empty());
    assert_eq!(own_seat(&engine), None);
}

#[test]
fn a_full_queue_elsewhere_keeps_no_gunner_in_the_vehicle() {
    let mut engine = domination_engine();
    gunner_policy(&mut engine);
    domination_ground_driver::ready_on_foot(&mut engine, 1, 10);
    domination_ground_driver::ready_on_foot(&mut engine, 0, 20);
    let fill = |engine: &mut Engine<Vec<u8>>| {
        let slow = engine.peers.get_mut("synthetic-reservation-0001").unwrap();
        slow.ready_for_updates = false;
        while slow.ordinary_shared_len() < slow.shared_queue_limit {
            slow.queue_shared(vec![0]);
        }
        assert!(!slow.replication_backlogged);
    };
    fill(&mut engine);
    // Taking the gun waits for room in every queue.
    assert!(ground_seat_event(&mut engine, true, APC, 1, 0, 30).is_empty());
    assert_eq!(
        last_event(&engine)["gameplay_denial"],
        json!("ground_turret_publication_budget_exceeded")
    );
    let slow = engine.peers.get_mut("synthetic-reservation-0001").unwrap();
    slow.pop_shared();
    assert!(!ground_seat_event(&mut engine, true, APC, 1, 0, 40).is_empty());
    assert!(gun_granted(&engine));
    // Leaving it does not.
    fill(&mut engine);
    assert!(!ground_seat_event(&mut engine, false, APC, 1, 0, 50).is_empty());
    assert_eq!(own_seat(&engine), None);
    assert!(!gun_granted(&engine));
}
