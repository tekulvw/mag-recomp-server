//! A vehicle at the edge of the world. A position names 0 to just below 2048 on
//! X and Z; the vehicle is inside, but its doors and its gun can reach over it.
use super::*;
use crate::{
    ground_turrets::tests::opt_in,
    manual_ground_repair_domination_tests::add_peer,
    replication::ObjectUpdate,
    spawn_progression::tests::{
        ground_vehicle_runtime::{
            domination_ground_driver::{driver_engine, ready_on_foot},
            ground_driver_relay,
        },
        reserve_faction,
    },
};

const FIRST: f32 = 0.;
const LAST: f32 = 2048. - 1. / 32.;
const GUN: u8 = 1;
/// Facing +z, +x, -z and -x: some door is over the edge in one of them.
const TURNS: [[f32; 4]; 4] = [
    [0., 0., 0., 1.],
    [
        0.,
        std::f32::consts::FRAC_1_SQRT_2,
        0.,
        std::f32::consts::FRAC_1_SQRT_2,
    ],
    [0., 1., 0., 0.],
    [
        0.,
        -std::f32::consts::FRAC_1_SQRT_2,
        0.,
        std::f32::consts::FRAC_1_SQRT_2,
    ],
];

fn put(engine: &mut Engine<Vec<u8>>, index: u16, x: f32, z: f32, rotation: [f32; 4]) {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let current = runtime.get(index).unwrap();
    let position = CharacterPosition {
        x,
        z,
        ..current.pose.position
    };
    let key = current.key;
    runtime
        .force_pose(key, ground::Pose { position, rotation })
        .unwrap();
}

fn hello(engine: &Engine<Vec<u8>>) -> Vec<u8> {
    let header = replication::UpdateHeader {
        sequence: engine.active.as_ref().unwrap().latest_owner_sequence + 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 0,
        timestamp_ms: 0,
    };
    ObjectUpdate { header, wire: &[] }
        .encode_empty_with_profile(engine.wire_profile)
        .unwrap()
}

/// The server takes the driver's word for where the vehicle is, up to the edge.
#[test]
fn a_driver_can_report_the_edge_of_the_world() {
    for (from, to) in [(FIRST + 1., FIRST), (LAST - 1., LAST)] {
        let mut engine = driver_engine(APC);
        ready_on_foot(&mut engine, 0, 10);
        engine.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
            vehicle_index: APC,
            seat: 0,
        });
        put(&mut engine, APC, from, 100., TURNS[0]);
        let runtime = engine.ground_runtime.as_mut().unwrap();
        runtime.begin_driver(APC, 800).unwrap();
        let report = ground_driver_relay(engine.wire_profile, APC, 20, (to * 32.) as u32);
        dispatch(&mut engine, &report, 900).unwrap();
        assert_eq!(engine.current_ground_vehicle(APC).unwrap().position.x, to);
    }
}

#[test]
fn a_player_joins_while_a_vehicle_stands_at_the_edge_of_the_world() {
    for (x, z) in [(FIRST, 100.), (LAST, 100.), (100., FIRST), (100., LAST)] {
        for turn in TURNS {
            let mut engine = driver_engine(APC);
            put(&mut engine, APC, x, z, turn);
            reserve_faction(&mut engine, 0, 1);
            ready_to_join(&mut engine);
            let hello = hello(&engine);
            let sent = dispatch(&mut engine, &hello, 900);
            assert!(sent.is_ok(), "{x} {z} {turn:?}: {:?}", sent.err());
            let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
            for batch in 0..batches {
                engine.current_ground_batch(batch, 2, 900).unwrap();
            }
            let joined = engine.active.as_ref().unwrap();
            assert!(joined.ground_vehicle_batch > 0, "{x} {z} {turn:?}");
        }
    }
}

fn ready_to_join(engine: &mut Engine<Vec<u8>>) {
    let actor = engine.active.as_mut().unwrap();
    actor.ready_for_updates = true;
    actor.entered_game = true;
    actor.initial_objects = Some(Vec::new());
    actor.emplacement_creation = Some(Vec::new());
    actor.objective_delta = Some(Vec::new());
    actor.objective_assigned = true;
    actor.outbound_sequence = 1;
    actor.ground_vehicle_batch = 0;
}

/// The grenade goes off near the vehicle, which stands with a door over the edge.
#[test]
fn an_explosion_damages_a_vehicle_at_the_edge_of_the_world() {
    for turn in TURNS {
        let mut engine = fixture_with_drivers(APC, 1, true, true);
        put(&mut engine, APC, FIRST, TARGET.z, turn);
        let wire = owner_terminal(&engine, 200);
        dispatch(&mut engine, &wire, 1100).unwrap();
        let audit = event(&engine);
        assert_eq!(audit["gameplay_denial"], Value::Null, "{turn:?}: {audit}");
        assert!(
            damage_wire(&engine, APC).health_quarter_points < 600,
            "{turn:?}: {audit}"
        );
    }
}

/// The gun of another vehicle is over the edge, with a player at it.
#[test]
fn an_explosion_does_its_damage_with_a_gunner_over_the_edge_of_the_world() {
    for turn in TURNS {
        let mut engine = fixture_with_drivers(MOTOR_POOL, 1, true, true);
        opt_in(&mut engine, APC);
        put(&mut engine, APC, FIRST, 1000., turn);
        let gunner = add_peer(&mut engine, 1, 0, 0);
        engine.peers.get_mut(&gunner).unwrap().ground_seat = Some(ground_seats::PassengerSeat {
            vehicle_index: APC,
            seat: GUN,
        });
        let wire = owner_terminal(&engine, 200);
        dispatch(&mut engine, &wire, 1100).unwrap();
        let audit = event(&engine);
        assert_eq!(audit["gameplay_denial"], Value::Null, "{turn:?}: {audit}");
        assert!(
            damage_wire(&engine, MOTOR_POOL).health_quarter_points < 600,
            "{turn:?}: {audit}"
        );
        let place = engine.ground_seat_position(ground_seats::PassengerSeat {
            vehicle_index: APC,
            seat: GUN,
        });
        place.unwrap().validate().unwrap();
    }
}

/// Where nobody drives, people get out at the exit itself. One beyond the edge is
/// no place, and whoever asks looks for another, as beside a wall.
#[test]
fn an_exit_over_the_edge_of_the_world_has_no_room() {
    let mut engine = fixture_with_drivers(APC, 1, true, false);
    let mut blocked = 0;
    for turn in TURNS {
        put(&mut engine, APC, FIRST, 1000., turn);
        let vehicle = engine.current_ground_vehicle(APC).unwrap();
        assert!(engine.ground_driver_seat(APC).is_none());
        match engine.ground_exit(&vehicle, 0) {
            Ok(exit) => exit.position.validate().unwrap(),
            Err(why) => {
                assert_eq!(why, ground_seats::EXIT_BLOCKED);
                blocked += 1;
            }
        }
    }
    assert!((1..4).contains(&blocked), "{blocked}");
}
