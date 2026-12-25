//! `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE` with ground vehicles, on the
//! synthetic APC driver fixture.
use super::domination_ground_driver::{driver_engine, ready_on_foot};
use super::*;
use crate::dev_placement::tests::{records, request_path, write};

fn ground_v212(engine: &mut Engine<Vec<u8>>) {
    engine.v212 = Some(crate::protocol_v212::live::Dialect::new(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        crate::protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap(),
    ));
}
fn place(engine: &mut Engine<Vec<u8>>, ms: u64) {
    engine
        .tick_dev_placement(Duration::from_millis(ms), ms / 1000)
        .unwrap();
}
fn last(engine: &Engine<Vec<u8>>) -> Value {
    records(engine, "dev_placement").pop().unwrap()
}
fn queued_hex(actor: &Active) -> Vec<String> {
    actor
        .pending_shared
        .iter()
        .map(|wire| protocol::encode_hex(wire))
        .collect()
}

#[test]
fn a_driven_vehicle_moves_with_its_occupants() {
    let mut engine = driver_engine(0);
    let vehicle = 0x0100_0000;
    ready_on_foot(&mut engine, 0, 10);
    engine.active.as_mut().unwrap().tracking.server_position(
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        760,
    );
    assert!(!ground_seat_event(&mut engine, true, vehicle, 0, 0, 770).is_empty());
    assert_eq!(engine.ground_driver_owner(0), Some(0));
    // A second human spawns into the APC's seat 9.
    spawn_apc(&mut engine, 1, 1, 0, 780);
    assert_eq!(engine.active.as_ref().unwrap().ground_seat.unwrap().seat, 9);
    for actor in engine.peers.values_mut().chain(engine.active.iter_mut()) {
        actor.entered_game = true;
        actor.pending_shared.clear();
    }
    ground_v212(&mut engine);
    let path = request_path("driven");
    let mut engine = engine.with_dev_placement_file(path.clone());

    // The passenger is not the driver.
    write(
        &path,
        &json!({"id":"d0","player":1,"position":[110,3,90],"vehicle":{"mode":"driven"}}),
    );
    place(&mut engine, 800);
    assert_eq!(last(&engine)["reason"], "mounted_but_not_driver");
    // The driver's own vehicle, snapped to the floor (y 2) and turned west.
    write(
        &path,
        &json!({"id":"d1","player":0,"position":[110,9,90],"yaw_deg":90,
            "snap_to_ground":true,"vehicle":{"mode":"driven","index":0}}),
    );
    place(&mut engine, 850);
    let row = last(&engine);
    assert_eq!(row["outcome"], "applied", "{row}");
    assert_eq!(row["mechanism"], "ground_vehicle_force_pose");
    assert_eq!(row["vehicle_index"], 0);
    assert_eq!(row["ground_snap"]["surface_y"], 2.0);
    assert_eq!(row["final_position"], json!({"x":110.0,"y":2.5,"z":90.0}));
    assert_eq!(row["from"], json!({"x":100.0,"y":3.0,"z":100.0}));
    assert_eq!(row["occupants"].as_array().unwrap().len(), 2);

    let current = engine.ground_runtime.as_ref().unwrap().get(0).unwrap();
    assert_eq!(
        (
            current.pose.position.x,
            current.pose.position.y,
            current.pose.position.z
        ),
        (110., 2.5, 90.)
    );
    let [x, y, z, w] = current.pose.rotation;
    assert!(x == 0. && z == 0. && (y - w).abs() < 1e-6);
    // The driver keeps the vehicle, and its credit restarts at the new pose:
    // the jump is not motion.
    assert_eq!(engine.ground_driver_owner(0), Some(0));
    let (previous, latest) = current.driver_motion();
    assert!(previous.is_none());
    assert_eq!(latest.unwrap().at_ms, 850);
    // Occupants sit on the vehicle, and exit from where it is now.
    assert_eq!(engine.current_ground_vehicle(0).unwrap().position.x, 110.);
    for id in ["synthetic-reservation-0000", "synthetic-reservation-0001"] {
        let actor = engine
            .active
            .iter()
            .chain(engine.peers.values())
            .find(|a| a.reservation.id == id)
            .unwrap();
        assert!(
            format!("{:?}", actor.fall_tracker).contains("position_y: Some(2.5)"),
            "{id}: {:?}",
            actor.fall_tracker
        );
        // Every ready client, the driver included, gets the forced pose.
        let hex = row["publication_hex"].as_str().unwrap().to_owned();
        assert!(queued_hex(actor).contains(&hex), "{id}");
    }
    // The passenger spawned into its seat; its server position follows.
    let passenger = &engine.active.as_ref().unwrap().tracking.sample.unwrap();
    assert_eq!(passenger.position.x, 110.);

    // An empty-vehicle request cannot take an occupied one.
    write(
        &path,
        &json!({"id":"d2","position":[90,3,90],"vehicle":{"mode":"empty","index":0}}),
    );
    place(&mut engine, 900);
    assert_eq!(last(&engine)["reason"], "vehicle_occupied");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_empty_vehicle_is_forced_to_the_point() {
    let mut engine = driver_engine(0);
    ready_on_foot(&mut engine, 0, 10);
    let active = engine.active.as_mut().unwrap();
    active.entered_game = true;
    active.pending_shared.clear();
    ground_v212(&mut engine);
    let path = request_path("empty");
    let mut engine = engine.with_dev_placement_file(path.clone());
    let before = engine.ground_runtime.as_ref().unwrap().get(1).unwrap().pose;

    write(
        &path,
        &json!({"id":"e0","position":[130,3,90],"vehicle":{"mode":"empty","index":1}}),
    );
    place(&mut engine, 100);
    assert_eq!(last(&engine)["reason"], "outside_collision_world");
    write(
        &path,
        &json!({"id":"e1","position":[90,3,90],"vehicle":{"mode":"empty","index":99}}),
    );
    place(&mut engine, 150);
    assert_eq!(last(&engine)["reason"], "vehicle_not_found");
    assert_eq!(
        engine.ground_runtime.as_ref().unwrap().get(1).unwrap().pose,
        before
    );

    write(
        &path,
        &json!({"id":"e2","position":[90,3,95],"snap_to_ground":true,
            "vehicle":{"mode":"empty","index":1}}),
    );
    place(&mut engine, 200);
    let row = last(&engine);
    assert_eq!(row["outcome"], "applied", "{row}");
    assert_eq!(row["final_position"], json!({"x":90.0,"y":2.5,"z":95.0}));
    // Without a facing the rotation is kept.
    assert_eq!(row["final_rotation"], json!(before.rotation));
    let current = engine.ground_runtime.as_ref().unwrap().get(1).unwrap();
    assert_eq!(current.pose.position.z, 95.);
    let hex = row["publication_hex"].as_str().unwrap().to_owned();
    assert!(queued_hex(engine.active.as_ref().unwrap()).contains(&hex));
    // The update carries only the forced position and rotation (25, 26).
    let wire = protocol::decode_hex(&hex);
    let update = ObjectUpdate::decode_with_profile(&wire, engine.wire_profile).unwrap();
    assert_eq!(update.header.object_type_mask, 1 << 1);

    // Without a ground vehicle family on the 2.12 wire, nothing is moved.
    engine.v212 = crate::dev_placement::tests::v212();
    write(
        &path,
        &json!({"id":"e3","position":[95,3,95],"vehicle":{"mode":"empty","index":1}}),
    );
    place(&mut engine, 250);
    assert_eq!(last(&engine)["reason"], "vehicle_not_sent_to_clients");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_vehicle_with_a_bot_aboard_is_not_empty() {
    use crate::character_seats::tests::{add_bot, sit};
    let mut engine = driver_engine(0);
    ready_on_foot(&mut engine, 0, 10);
    ground_v212(&mut engine);
    let bot = add_bot(&mut engine, 0, 1);
    sit(
        &mut engine,
        bot,
        crate::seated_death::SeatIdentity::Ground(ground_seats::PassengerSeat {
            vehicle_index: 0,
            seat: 9,
        }),
    );
    let path = request_path("bot-aboard");
    let mut engine = engine.with_dev_placement_file(path.clone());
    write(
        &path,
        &json!({"id":"b0","position":[90,3,90],"vehicle":{"mode":"empty","index":0}}),
    );
    place(&mut engine, 800);
    assert_eq!(last(&engine)["reason"], "vehicle_occupied");
    std::fs::remove_file(path).unwrap();
}
