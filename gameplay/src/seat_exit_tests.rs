//! SYNTHETIC hospital, legacy bunker and helicopter exits asked for under a
//! seat number the server does not hold. Ground vehicles have their own in
//! ground_vehicle_exit_tests.rs.
use crate::{
    replication::CharacterPosition,
    spawn_progression::dispatch,
    vehicle_exit::{BunkerExitPolicy, BunkerTransform, ExitCandidate},
    *,
};

fn dismount(
    engine: &mut Engine<Vec<u8>>,
    vehicle: u32,
    seat: u32,
    player: u16,
    now: u64,
) -> Vec<OutboundMessage> {
    dismount_looking(engine, vehicle, seat, player, 90, now)
}

fn dismount_looking(
    engine: &mut Engine<Vec<u8>>,
    vehicle: u32,
    seat: u32,
    player: u16,
    camera: u32,
    now: u64,
) -> Vec<OutboundMessage> {
    let mut wire = 0x0217u16.to_be_bytes().to_vec();
    for word in [vehicle, seat, 0x0380_0000 | u32::from(player), camera] {
        wire.extend(word.to_be_bytes());
    }
    dispatch(engine, &wire, now).unwrap()
}

fn last_event(engine: &Engine<Vec<u8>>) -> Value {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["op"] == "event")
        .unwrap()
}

fn mounted(engine: &Engine<Vec<u8>>) -> bool {
    engine.active.as_ref().unwrap().is_mounted()
}

fn floor(engine: &Engine<Vec<u8>>) -> collision::CollisionWorld {
    collision::CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":engine.map_name(),"build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[]},
            "instances":[{"id":"floor","triangles":[[0,1,2],[0,2,3]],
                "vertices_xyz":[[0.,0.,0.],[0.,0.,60.],[60.,0.,60.],[60.,0.,0.]]}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

/// The player at the turret of hospital 5, with bodies and a floor loaded.
fn hospital() -> Engine<Vec<u8>> {
    let mut engine = hospital_rocket_runtime::tests::tick_fixture();
    engine.collision_world = Some(floor(&engine));
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(
        (actor.mounted_bunker, actor.mounted_seat),
        (Some(5), Some(0))
    );
    engine
}

/// The exit point the gunner of a hospital at (30, 30) leaves at. The points
/// are 6 m out at 180, 90, 0 and 30 degrees, in that authored order; crossed
/// walls stand on each of the `blocked` ones.
fn hospital_exit(camera: u32, blocked: &[usize]) -> Value {
    const POINTS: [[f32; 3]; 4] = [[0., 0., -6.], [6., 0., 0.], [0., 0., 6.], [3., 0., 5.196]];
    let mut engine = hospital();
    let mut world: Value = json!({
        "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":engine.map_name(),"build":"synthetic",
            "coverage":"provisional","provenance":["synthetic"],"unknowns":[]},
        "instances":[{"id":"floor","triangles":[[0,1,2],[0,2,3]],
            "vertices_xyz":[[0.,0.,0.],[0.,0.,60.],[60.,0.,60.],[60.,0.,0.]]}]
    });
    for &point in blocked {
        let [x, _, z] = POINTS[point].map(|v| v + 30.);
        world["instances"].as_array_mut().unwrap().push(json!({
            "id":format!("walls-{point}"),
            "triangles":[[0,1,2],[0,2,3],[4,5,6],[4,6,7]],
            "vertices_xyz":[
                [x - 0.3, 0., z],[x + 0.3, 0., z],[x + 0.3, 3., z],[x - 0.3, 3., z],
                [x, 0., z - 0.3],[x, 0., z + 0.3],[x, 3., z + 0.3],[x, 3., z - 0.3]]}));
    }
    engine.collision_world = Some(
        collision::CollisionWorld::from_bytes(world.to_string().as_bytes(), Default::default())
            .unwrap(),
    );
    let bunkers = engine.bunker_world.as_mut().unwrap();
    bunkers.set_synthetic_hospital_transform(
        5,
        BunkerTransform {
            position: CharacterPosition {
                x: 30.,
                y: 0.,
                z: 30.,
            },
            rotation_xyzw: [0., 0., 0., 1.],
        },
    );
    bunkers.set_synthetic_hospital_exits(5, &POINTS);
    assert!(!dismount_looking(&mut engine, 0x0d00_0005, 0, 0, camera, 1010).is_empty());
    let exit = last_event(&engine)["decoded"]["exit"].clone();
    assert_eq!(exit["fallback"], json!(null));
    exit["candidate_index"].clone()
}

#[test]
fn a_blocked_hospital_exit_gives_way_to_the_next_nearest_to_the_view() {
    // Looking at 10 degrees, the points are 170, 80, 10 and 20 degrees away.
    for (blocked, exit) in [
        (&[][..], 2),
        (&[2], 3),
        (&[2, 3], 1),
        (&[2, 3, 1], 0),
        (&[3], 2),
    ] {
        assert_eq!(hospital_exit(10, blocked), json!(exit), "{blocked:?}");
    }
    // Across 0 degrees: 160, 110, 20 and 50 degrees away.
    assert_eq!(hospital_exit(340, &[2]), json!(3));
    assert_eq!(hospital_exit(340, &[2, 3]), json!(1));
}

#[test]
fn hospital_exits_without_a_view_go_in_authored_order() {
    for camera in [361, u32::MAX] {
        assert_eq!(hospital_exit(camera, &[]), json!(0));
        assert_eq!(hospital_exit(camera, &[0]), json!(1));
        assert_eq!(hospital_exit(camera, &[0, 1]), json!(2));
    }
}

fn turret_granted(engine: &Engine<Vec<u8>>) -> bool {
    engine.bunker_world.as_ref().unwrap().hospital_turrets[&5].has_grant()
}

#[test]
fn a_hospital_gunner_the_client_shows_as_a_passenger_leaves_the_turret() {
    let mut engine = hospital();
    assert!(turret_granted(&engine));
    // Another hospital, and another character, are still refused.
    for (vehicle, player, reason) in [
        (0x0d00_0006, 0, "bunker_seat_not_owned"),
        (0x0d00_0005, 1, "invalid_bunker_exit_target"),
    ] {
        assert!(dismount(&mut engine, vehicle, 0, player, 1000).is_empty());
        assert_eq!(last_event(&engine)["gameplay_denial"], json!(reason));
        assert!(mounted(&engine) && turret_granted(&engine));
    }
    let exit = dismount(&mut engine, 0x0d00_0005, 7, 0, 1010);
    assert!(!exit.is_empty());
    assert!(!mounted(&engine));
    assert!(!turret_granted(&engine));
    let decoded = last_event(&engine)["decoded"].clone();
    assert_eq!(
        (&decoded["seat_id"], &decoded["server_seat"]),
        (&json!(7), &json!(0))
    );
    let again = dismount(&mut engine, 0x0d00_0005, 7, 0, 1020);
    assert_eq!(again[0].payload_hex, exit[0].payload_hex);
    assert!(!mounted(&engine));
}

#[test]
fn a_hospital_passenger_the_client_shows_at_the_turret_leaves_the_gunner_there() {
    let mut engine = hospital();
    // The peer holds the turret; the leaving player holds seat 3.
    let peer = engine.peers.get_mut("synthetic-rocket-target").unwrap();
    peer.mounted_bunker = Some(5);
    peer.mounted_seat = Some(0);
    let (turret, _) = engine.bunker_world.as_ref().unwrap().hospital_turrets[&5]
        .mount(peer)
        .unwrap();
    engine
        .bunker_world
        .as_mut()
        .unwrap()
        .hospital_turrets
        .insert(5, turret);
    engine.active.as_mut().unwrap().mounted_seat = Some(3);

    assert!(!dismount(&mut engine, 0x0d00_0005, 0, 0, 1010).is_empty());
    assert!(!mounted(&engine));
    assert_eq!(last_event(&engine)["decoded"]["server_seat"], json!(3));
    let peer = &engine.peers["synthetic-rocket-target"];
    assert_eq!((peer.mounted_bunker, peer.mounted_seat), (Some(5), Some(0)));
    assert!(turret_granted(&engine));
    let owners = engine.bunker_ownership_after(5, u16::MAX, None);
    assert_eq!((owners.owner, owners.turret_owner), (1, 1));
}

/// The player on foot at the bunker of its own team.
fn legacy_bunker() -> Engine<Vec<u8>> {
    let mut engine = structures::bunker_team_tests::fixture(1, 1, true);
    engine.bunker_exit_policy = Some(BunkerExitPolicy {
        transform: BunkerTransform {
            position: CharacterPosition {
                x: 0.,
                y: 0.,
                z: 0.,
            },
            rotation_xyzw: [0., 0., 0., 1.],
        },
        candidates: vec![ExitCandidate {
            ranking_offset: [1., 0., 0.],
            position_offset: [2., 0., 0.],
        }],
    });
    engine.active.as_mut().unwrap().outbound_sequence = 4;
    engine
}

#[test]
fn a_legacy_bunker_occupant_leaves_under_any_seat_number() {
    let mut engine = legacy_bunker();
    let actor = engine.active.as_mut().unwrap();
    actor.mounted_seat = Some(4);
    for (vehicle, player) in [(0x0d00_0001, 0), (0x0d00_0000, 1)] {
        assert!(dismount(&mut engine, vehicle, 4, player, 1000).is_empty());
        assert_eq!(
            last_event(&engine)["gameplay_denial"],
            json!("invalid_alpha_exit_target")
        );
        assert!(mounted(&engine));
    }
    let exit = dismount(&mut engine, 0x0d00_0000, 0, 0, 1010);
    assert!(!exit.is_empty());
    assert!(!mounted(&engine));
    assert_eq!(last_event(&engine)["decoded"]["server_seat"], json!(4));
    let again = dismount(&mut engine, 0x0d00_0000, 0, 0, 1020);
    assert_eq!(again[0].payload_hex, exit[0].payload_hex);
}

#[test]
fn a_helicopter_rider_leaves_the_seat_the_server_holds() {
    let (mut engine, seat, peer_seat) = helo_redeploy::tests::fixture();
    engine.collision_world = Some(floor(&engine));
    let aloft = CharacterPosition {
        x: 30.,
        y: 6.,
        z: 30.,
    };
    let carrier = helo_redeploy::tests::carrier(&mut engine, 0);
    carrier.current_pose.as_mut().unwrap().position = aloft;
    for rider in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        rider
            .tracking
            .server_position(aloft, player_tracking::PositionOrigin::ServerMount, 990);
    }
    let helo = 0x0200_0000 | u32::from(seat.object_index);
    for (vehicle, player) in [(helo + 1, 0), (helo, 1)] {
        assert!(dismount(&mut engine, vehicle, seat.seat.into(), player, 1000).is_empty());
        assert_eq!(
            last_event(&engine)["gameplay_denial"],
            json!("domination_helo_exit_not_authorized")
        );
        assert_eq!(engine.active.as_ref().unwrap().helo_seat, Some(seat));
    }
    // Just seated: an exit for another seat is left over from an earlier one.
    engine.active.as_mut().unwrap().seat_since = Some(Duration::from_millis(1000));
    assert!(dismount(&mut engine, helo, peer_seat.seat.into(), 0, 2999).is_empty());
    assert_eq!(
        last_event(&engine)["gameplay_denial"],
        json!("exit_names_earlier_seat")
    );
    assert_eq!(engine.active.as_ref().unwrap().helo_seat, Some(seat));
    // The client names the seat the other rider holds.
    let exit = dismount(&mut engine, helo, peer_seat.seat.into(), 0, 3000);
    assert!(!exit.is_empty(), "{}", last_event(&engine));
    assert!(!mounted(&engine));
    assert_eq!(
        last_event(&engine)["decoded"]["server_seat"],
        json!(seat.seat)
    );
    let riders: Vec<_> = helo_redeploy::tests::carrier(&mut engine, 0)
        .motion
        .passengers()
        .collect();
    assert_eq!(riders, [(peer_seat.seat, 1)]);
    assert_eq!(
        engine.peers["synthetic-rocket-target"].helo_seat,
        Some(peer_seat)
    );
}

fn mount(engine: &mut Engine<Vec<u8>>, vehicle: u32, seat: u32, now: u64) {
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    for word in [vehicle, seat, 0x0380_0000] {
        wire.extend(word.to_be_bytes());
    }
    assert!(!dispatch(engine, &wire, now).unwrap().is_empty());
}

/// `vehicle`'s seat `held` was given at 1000 ms: exits naming `earlier` are
/// refused for two seconds and then work.
fn assert_leftover_exit(engine: &mut Engine<Vec<u8>>, vehicle: u32, earlier: u32, held: u8) {
    for now in [1001, 2999] {
        assert!(dismount(engine, vehicle, earlier, 0, now).is_empty());
        let event = last_event(engine);
        assert_eq!(event["gameplay_denial"], json!("exit_names_earlier_seat"));
        assert_eq!(event["decoded"]["server_seat"], json!(held));
        assert!(mounted(engine));
    }
    assert!(!dismount(engine, vehicle, earlier, 0, 3000).is_empty());
    assert!(!mounted(engine));
}

#[test]
fn a_leftover_hospital_exit_does_not_empty_the_new_seat() {
    // Out of the turret and back in as a passenger.
    let reseated = || {
        let mut engine = hospital();
        let door = engine.active.as_ref().unwrap().tracking.sample.unwrap();
        assert!(!dismount(&mut engine, 0x0d00_0005, 0, 0, 900).is_empty());
        let actor = engine.active.as_mut().unwrap();
        actor
            .tracking
            .server_position(door.position, door.origin, 950);
        mount(&mut engine, 0x0d00_0005, 3, 1000);
        engine
    };
    assert_leftover_exit(&mut reseated(), 0x0d00_0005, 0, 3);
    // An exit that names the seat the server holds is never delayed.
    let mut engine = reseated();
    assert!(!dismount(&mut engine, 0x0d00_0005, 3, 0, 1001).is_empty());
    assert!(!mounted(&engine));
}

#[test]
fn an_exit_after_a_seat_change_inside_a_hospital_leaves_the_new_seat() {
    // From the gun to an inside seat, without leaving the hospital.
    let mut engine = hospital();
    mount(&mut engine, 0x0d00_0005, 3, 1000);
    assert_leftover_exit(&mut engine, 0x0d00_0005, 0, 3);
    // And back to the gun, which the exit releases.
    let mut engine = hospital();
    mount(&mut engine, 0x0d00_0005, 3, 1000);
    mount(&mut engine, 0x0d00_0005, 0, 1010);
    let gun = |engine: &Engine<Vec<u8>>| {
        engine.bunker_world.as_ref().unwrap().hospital_turrets[&5].has_grant()
    };
    assert!(gun(&engine));
    assert!(!dismount(&mut engine, 0x0d00_0005, 0, 0, 1011).is_empty());
    assert!(!mounted(&engine) && !gun(&engine));
}

#[test]
fn a_leftover_legacy_bunker_exit_does_not_empty_the_new_seat() {
    let mut engine = legacy_bunker();
    mount(&mut engine, 0x0d00_0000, 4, 1000);
    assert_leftover_exit(&mut engine, 0x0d00_0000, 2, 4);
}
