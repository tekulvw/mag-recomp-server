//! SYNTHETIC ground vehicle exits: seat numbers the client and server disagree
//! on, vehicles with no clear exit point, and seat grants that wait their turn.
//! Every map, vehicle and number here is invented.
use super::*;
use crate::{collision::CollisionWorld, ground_seats::PassengerSeat};

const APC: u32 = 0x0100_0008;

/// The Domination driver fixture's APCs, with point 16 (115, 3, 115) as every
/// squad's alternate insertion.
fn domination_engine() -> Engine<Vec<u8>> {
    let (mut engine, mut value) = domination_ground_driver::driver_setup(8);
    let spawns = spawns_from_value(domination_spawns());
    value["source"]["spawn_catalog_sha256"] = json!(spawns.source_sha256().unwrap());
    let catalog = Catalog::from_json(&value.to_string(), &spawns).unwrap();
    engine.spawn_catalog = Some(spawns);
    let floor = ground_driver_test_floor(&engine);
    engine
        .with_ground_vehicles(catalog)
        .unwrap()
        .with_collision_world(floor)
}

fn domination_spawns() -> Value {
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
    spawn
}

/// Every squad of an Acquisition pool on its own on-foot point, clear of the
/// vehicles at (100, 3, 100).
fn acquisition_spawns_beside() -> Value {
    let mut spawn = acquisition_entry::acquisition_spawns();
    for point in spawn["maps"][0]["locations"].as_array_mut().unwrap() {
        point["position"]["z"] = json!(115.);
    }
    spawn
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

/// Player `player` joins on foot at the vehicles, then takes `seat`.
fn seated(engine: &mut Engine<Vec<u8>>, player: u16, seat: u32, now: u64) {
    domination_ground_driver::ready_on_foot(engine, player, now);
    seated_again(engine, seat, now);
}

/// The active player, back at the vehicles, in `seat` of the APC.
fn seated_again(engine: &mut Engine<Vec<u8>>, seat: u32, now: u64) {
    let actor = engine.active.as_mut().unwrap();
    let player = actor.reservation.player;
    actor.tracking.server_position(
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        now,
    );
    assert!(!ground_seat_event(engine, true, APC, seat, player, now + 5).is_empty());
}

fn own_seat(engine: &Engine<Vec<u8>>) -> Option<u8> {
    engine.active.as_ref().unwrap().ground_seat.map(|s| s.seat)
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

/// The last recorded player event.
fn last_event(engine: &Engine<Vec<u8>>) -> Value {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["op"] == "event")
        .unwrap()
}

fn mask(wire: &[u8], profile: wire_profile::WireProfile) -> u32 {
    ObjectUpdate::decode_with_profile(wire, profile)
        .unwrap()
        .header
        .object_type_mask
}

const VEHICLE: u32 = 1 << 1;
const CHARACTER: u32 = 1 << 3;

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

/// Every one of `seats` lets a player out onto the squad's on-foot point
/// while walls leave no room to stand beside the vehicle.
fn assert_blocked_exits(
    engine: &mut Engine<Vec<u8>>,
    vehicle: u32,
    seats: &[u32],
    fallback: &str,
    now: u64,
) {
    let player = engine.active.as_ref().unwrap().reservation.player;
    let blocked = world_with(engine, &CELL);
    engine.collision_world = Some(blocked);
    for (n, seat) in seats.iter().enumerate() {
        let now = now + 20 * n as u64;
        // Back at the vehicle, as after a walk.
        engine.active.as_mut().unwrap().tracking.server_position(
            CharacterPosition {
                x: 100.,
                y: 3.,
                z: 100.,
            },
            player_tracking::PositionOrigin::ServerSpawn,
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
        assert_eq!(feet.z, 115.);
        assert!((2. ..2.1).contains(&feet.y), "{feet:?}");
        let exit = last_event(engine)["decoded"]["exit"].clone();
        assert_eq!(exit["fallback"], json!(fallback));
        assert_eq!(exit["candidate_index"], json!(null));
        assert!(exit["spawn_point"].is_u64());
        assert_eq!(exit["map"], json!(engine.map_name()));
    }
}

#[test]
fn a_walled_in_domination_apc_lets_its_driver_gunner_and_passengers_out() {
    let mut engine = domination_engine();
    gunner_policy(&mut engine);
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    assert_blocked_exits(&mut engine, APC, &[0, 1, 9], "alternate_insertion", 20);
    assert_eq!(engine.ground_driver_owner(8), None);
    assert!(!gun_granted(&engine));
}

#[test]
fn a_walled_in_escort_lets_its_driver_and_passengers_out() {
    let mut engine = escort_driver_engine_from(acquisition_spawns_beside());
    // These squads insert on foot and have no alternate.
    assert_blocked_exits(&mut engine, 0x0100_0004, &[0, 2], "on_foot_spawn", 20);
    assert_eq!(engine.ground_driver_owner(4), None);
}

#[test]
fn a_walled_in_acquisition_apc_lets_its_driver_and_passengers_out() {
    let (_, value) = v212::acquisition_crew(3, 2, true);
    let mut spawn = v212::acquisition_crew_spawns(3, 2, true);
    for point in &mut spawn["maps"][0]["locations"].as_array_mut().unwrap()[..16] {
        point["position"]["z"] = json!(115.);
    }
    let spawns = spawns_from_value(spawn);
    let mut value = value;
    value["source"]["spawn_catalog_sha256"] = json!(spawns.source_sha256().unwrap());
    let mut catalog = Catalog::from_json(&value.to_string(), &spawns).unwrap();
    let turrets = catalog
        .creations()
        .map(|vehicle| {
            let kind = if catalog.source_spawn_type(vehicle) == Some(9) {
                crate::ground_turrets::PolicyKind::Escort
            } else {
                crate::ground_turrets::PolicyKind::Apc
            };
            (
                vehicle.index,
                crate::ground_turrets::tests::synthetic_policy(kind, 5),
            )
        })
        .collect();
    catalog.set_turret_policies(turrets);
    let apc = catalog
        .creations()
        .find(|vehicle| catalog.source_spawn_type(vehicle) == Some(3))
        .unwrap()
        .object_id();
    let mut engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    engine.spawn_catalog = Some(spawns);
    let floor = world_with(&engine, &[]);
    let mut engine = engine
        .with_ground_vehicles(catalog)
        .unwrap()
        .with_collision_world(floor);
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    assert_blocked_exits(&mut engine, apc, &[0, 1, 5], "on_foot_spawn", 20);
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
    assert_eq!(exit["spawn_point"], json!(16));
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

/// One seat request through the bridge, as Horizon sends it: relays go to the
/// other players' queues and the reply drains them.
fn bridge(
    engine: &mut Engine<Vec<u8>>,
    kind: u16,
    words: &[u32],
    player: u16,
    now: u64,
) -> Vec<OutboundMessage> {
    let mut wire = kind.to_be_bytes().to_vec();
    for word in words {
        wire.extend(word.to_be_bytes());
    }
    request(engine, &wire, player, now)
}

/// The same for any request of `player`.
fn request(
    engine: &mut Engine<Vec<u8>>,
    wire: &[u8],
    player: u16,
    now: u64,
) -> Vec<OutboundMessage> {
    let response = engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: format!("synthetic-seat-{player}-{now}"),
            reservation_id: format!("synthetic-reservation-{player:04}"),
            world_id: 1,
            player_id: player,
            transport: Transport::Udp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(wire),
        },
        Duration::from_millis(now),
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    response.messages
}

fn board(engine: &mut Engine<Vec<u8>>, seat: u32, player: u16, now: u64) -> Vec<OutboundMessage> {
    let character = 0x0380_0000 | u32::from(player);
    bridge(engine, 0x0216, &[APC, seat, character], player, now)
}

fn leave(engine: &mut Engine<Vec<u8>>, seat: u32, player: u16, now: u64) -> Vec<OutboundMessage> {
    let character = 0x0380_0000 | u32::from(player);
    bridge(engine, 0x0217, &[APC, seat, character, 90], player, now)
}

/// `player`'s object updates in order, as (sequence, bytes).
fn frames_for(
    frames: &[OutboundMessage],
    player: u16,
    profile: wire_profile::WireProfile,
) -> Vec<(u32, Vec<u8>)> {
    frames
        .iter()
        .filter(|frame| frame.player_id == player)
        .map(|frame| protocol::decode_hex(&frame.payload_hex))
        .filter_map(|wire| {
            let update = ObjectUpdate::decode_with_profile(&wire, profile).ok()?;
            Some((update.header.sequence, wire))
        })
        .collect()
}

/// Whether `wire` is a seat update of `player` alone.
fn about(wire: &[u8], player: u16, profile: wire_profile::WireProfile) -> bool {
    mask(wire, profile) == CHARACTER && subject(wire, profile) == u32::from(player)
}

/// The character a seat update names first.
fn subject(wire: &[u8], profile: wire_profile::WireProfile) -> u32 {
    assert_eq!(mask(wire, profile), CHARACTER);
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    bits.read(16).unwrap()
}

#[test]
fn a_seat_grant_follows_the_exit_that_freed_the_seat() {
    let mut engine = domination_engine();
    let profile = engine.wire_profile;
    seated(&mut engine, 0, 5, 10);
    domination_ground_driver::ready_on_foot(&mut engine, 1, 30);
    // Player 1 is sent nothing for a moment: its queue keeps the exit.
    let id = "synthetic-reservation-0001";
    engine.active.as_mut().unwrap().ready_for_updates = false;
    leave(&mut engine, 5, 0, 40);
    let waiting = &mut engine.peers.get_mut(id).unwrap();
    assert!(
        waiting
            .pending_shared
            .iter()
            .any(|wire| about(wire, 0, profile))
    );
    waiting.ready_for_updates = true;

    let frames = board(&mut engine, 5, 1, 50);
    assert_eq!(own_seat(&engine), Some(5));
    let own = frames_for(&frames, 1, profile);
    let at = |player| {
        own.iter()
            .position(|(_, wire)| about(wire, player, profile))
    };
    let (exit, grant) = (at(0).expect("the exit"), at(1).expect("the grant"));
    assert!(exit < grant, "{own:?}");
    assert!(own.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    // The other player hears of the grant once.
    let relayed = frames_for(&frames, 0, profile)
        .into_iter()
        .map(|(_, wire)| wire)
        .chain(
            engine.peers["synthetic-reservation-0000"]
                .pending_shared
                .iter()
                .cloned(),
        )
        .filter(|wire| about(wire, 1, profile))
        .count();
    assert_eq!(relayed, 1);
    // The delivered bytes are what a repeated request would get again.
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.last_seat_transition().as_ref(), Some(&own[grant].1));
}

#[test]
fn a_grant_with_an_empty_queue_is_the_direct_reply() {
    let mut engine = domination_engine();
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
    let frames = board(&mut engine, 5, 0, 20);
    let event = last_event(&engine);
    assert_eq!(event["ordered_seat"], json!(null));
    assert_eq!(event["messages"][0]["payload_hex"], frames[0].payload_hex);
}

/// Fills the active player's queue to `depth` with updates of player 7.
fn fill_queue(engine: &mut Engine<Vec<u8>>, depth: usize) {
    let filler = ground_seats::transition(
        2,
        30,
        7,
        replication::CharacterState {
            state: 1,
            stance: 0,
            user_data: [0; 3],
        },
        None,
        None,
        engine.wire_profile,
    )
    .unwrap();
    let actor = engine.active.as_mut().unwrap();
    while actor.ordinary_shared_len() < depth {
        actor.queue_shared(filler.clone());
    }
}

/// Ends the active player's life in its seat and starts the next one in the
/// APC, as a wave would. Returns the seat it gets.
fn respawn_seated(engine: &mut Engine<Vec<u8>>, now: u64) -> u8 {
    wave_due(engine, 8, now);
    owner_update(engine, now, 0);
    assert!(engine.active.as_ref().unwrap().life.is_alive());
    own_seat(engine).expect("a seat")
}

/// Ends the active player's life; the next one is due at `point` from `now`.
fn wave_due(engine: &mut Engine<Vec<u8>>, point: u16, now: u64) {
    let actor = engine.active.as_mut().unwrap();
    let player = actor.reservation.player;
    actor.release_seat_on_death();
    actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
    actor.claimed = Some(Claimed {
        wire: Vec::new(),
        np_identity: [player as u8; 36],
        game_info: protocol::GameInfo {
            client_index: player,
            level_name: "synthetic_arena".into(),
            start_time_ms: 0,
            attacking_faction: 1,
            defending_faction: 2,
            maximum_points: [100, 100],
            current_points: [100, 100],
            game_type: 2,
        },
    });
    actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
        spawn_point_index: point,
    });
    actor.pending_spawn_deadline = Some(Duration::from_millis(now));
}

/// `player`'s client reports in, as it does about once a second while dead.
/// Returns what everyone was sent.
fn report(engine: &mut Engine<Vec<u8>>, player: u16, now: u64) -> Vec<OutboundMessage> {
    let mut actors = engine.active.iter().chain(engine.peers.values());
    let actor = actors.find(|a| a.reservation.player == player).unwrap();
    let header = UpdateHeader {
        sequence: actor.latest_owner_sequence + 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 0,
        timestamp_ms: now as u32,
    };
    let wire = ObjectUpdate { header, wire: &[] }
        .encode_empty_with_profile(engine.wire_profile)
        .unwrap();
    request(engine, &wire, player, now)
}

/// The character whose state `wire` changes first, and that state.
fn state_change(wire: &[u8], profile: wire_profile::WireProfile) -> Option<(u16, u8)> {
    if mask(wire, profile) & 0xf != CHARACTER {
        return None;
    }
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    let character = bits.read(16).unwrap() as u16;
    // Field 4, the first of a seat change, a death or a respawn.
    (bits.read(5) == Ok(1)).then(|| (character, bits.read(8).unwrap() as u8 & 63))
}

/// The states `wires` show of `character`, in order.
fn states_of(
    wires: &[(u32, Vec<u8>)],
    character: u16,
    profile: wire_profile::WireProfile,
) -> Vec<u8> {
    wires
        .iter()
        .filter_map(|(_, wire)| state_change(wire, profile))
        .filter(|change| change.0 == character)
        .map(|change| change.1)
        .collect()
}

/// A request that changes nothing: an exit from a vehicle `player` is not in.
fn refused(engine: &mut Engine<Vec<u8>>, player: u16, now: u64) -> Vec<OutboundMessage> {
    let words = [APC + 1, 9, 0x0380_0000 | u32::from(player), 90];
    bridge(engine, 0x0217, &words, player, now)
}

/// Replies to the player's refused requests until its queue is empty.
fn drain(engine: &mut Engine<Vec<u8>>, player: u16, mut now: u64) -> Vec<(u32, Vec<u8>)> {
    let profile = engine.wire_profile;
    let mut own = Vec::new();
    while !engine.active.as_ref().unwrap().pending_shared.is_empty() {
        own.extend(frames_for(&refused(engine, player, now), player, profile));
        now += 10;
        assert!(now < 60_000);
    }
    own
}

const VEHICLE_POINT: u16 = 8;
const ON_FOOT_POINT: u16 = 16;

#[test]
fn a_respawn_into_the_vehicle_follows_the_last_occupants_exit_or_death() {
    for kind in [0x0217, 0x0215] {
        let mut engine = domination_engine();
        let profile = engine.wire_profile;
        // Player 0 has the seat a wave gives first.
        domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
        let seat = respawn_seated(&mut engine, 20);
        domination_ground_driver::ready_on_foot(&mut engine, 1, 30);
        wave_due(&mut engine, VEHICLE_POINT, 50);
        // Player 1 is sent nothing for a moment: its queue keeps the exit.
        engine.active.as_mut().unwrap().ready_for_updates = false;
        let words: &[u32] = match kind {
            0x0217 => &[APC, seat.into(), 0x0380_0000, 90],
            _ => &[0x0380_0000],
        };
        bridge(&mut engine, kind, words, 0, 40);
        assert_eq!(own_seat(&engine), None);
        let next = engine.peers.get_mut("synthetic-reservation-0001").unwrap();
        next.ready_for_updates = true;

        let frames = report(&mut engine, 1, 60);
        assert_eq!(own_seat(&engine), Some(seat));
        let own = frames_for(&frames, 1, profile);
        assert!(own.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
        let seen: Vec<_> = own
            .iter()
            .filter_map(|(_, wire)| state_change(wire, profile))
            .collect();
        let left = if kind == 0x0217 { 1 } else { 7 };
        assert_eq!(seen, [(0, left), (1, 14)], "request {kind:#x}");
        // The other player hears of the respawn once.
        let relayed: Vec<_> = frames_for(&frames, 0, profile)
            .into_iter()
            .chain(
                engine.peers["synthetic-reservation-0000"]
                    .pending_shared
                    .iter()
                    .map(|wire| (0, wire.clone())),
            )
            .collect();
        assert_eq!(states_of(&relayed, 1, profile), [14]);
    }
}

#[test]
fn a_respawn_that_need_not_wait_stays_the_direct_reply() {
    // On foot, whatever is queued; and into a seat with nothing queued.
    let reply = |point, queued| {
        let mut engine = domination_engine();
        domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
        fill_queue(&mut engine, queued);
        wave_due(&mut engine, point, 20);
        let frames = report(&mut engine, 0, 20);
        assert!(engine.active.as_ref().unwrap().life.is_alive());
        let event = last_event(&engine);
        assert_eq!(event["ordered_health"], json!(null));
        assert!(!engine.active.as_ref().unwrap().ordered_health_pending);
        let first = frames[0].payload_hex.clone();
        assert_eq!(event["messages"][0]["payload_hex"], json!(first));
        assert_eq!(frames.len(), 1 + queued);
        let own = frames_for(&frames[..1], 0, engine.wire_profile);
        (first, states_of(&own, 0, engine.wire_profile))
    };
    let on_foot = reply(ON_FOOT_POINT, 0);
    assert_eq!(on_foot.1, [1]);
    assert_eq!(reply(ON_FOOT_POINT, 3), on_foot);
    assert_eq!(reply(VEHICLE_POINT, 0).1, [14]);
}

#[test]
fn a_respawn_that_waits_happens_once_and_evicts_nobody() {
    let mut engine = domination_engine();
    // 32 updates a reply.
    engine.maximum_players = 8;
    let profile = engine.wire_profile;
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    let limit = engine.active.as_ref().unwrap().shared_queue_limit;
    fill_queue(&mut engine, limit);
    wave_due(&mut engine, VEHICLE_POINT, 20);
    let mut own = frames_for(&report(&mut engine, 0, 20), 0, profile);
    let seat = own_seat(&engine).expect("a seat");
    let waits = |engine: &Engine<Vec<u8>>| {
        let actor = engine.active.as_ref().unwrap();
        assert!(!actor.replication_backlogged);
        assert_eq!(actor.pending_spawn_deadline, None);
        assert!(matches!(
            actor.life,
            CharacterLife::Alive { generation: 2, .. }
        ));
        actor.seat_update_waiting()
    };
    assert!(waits(&engine));
    // The client still shows its deploy screen: it chooses a point, confirms,
    // cancels and reports again, and repeats the exit of its last life.
    let choose = [0x02, 0x19, 0, ON_FOOT_POINT as u8];
    own.extend(frames_for(
        &request(&mut engine, &choose, 0, 25),
        0,
        profile,
    ));
    assert!(waits(&engine));
    let old_seat = u32::from(seat) - 1;
    let again: [(u16, &[u32]); 4] = [
        (0x0211, &[]),
        (0x0213, &[]),
        (0x0217, &[APC, old_seat, 0x0380_0000, 90]),
        (0x0211, &[]),
    ];
    for (at, (kind, words)) in again.into_iter().enumerate() {
        fill_queue(&mut engine, limit);
        let now = 30 + 10 * at as u64;
        own.extend(frames_for(
            &bridge(&mut engine, kind, words, 0, now),
            0,
            profile,
        ));
        assert_eq!(own_seat(&engine), Some(seat), "after {kind:#x}");
        assert!(waits(&engine));
        own.extend(frames_for(&report(&mut engine, 0, now + 5), 0, profile));
        assert!(waits(&engine));
    }
    own.extend(drain(&mut engine, 0, 100));
    assert!(!waits(&engine));
    assert_eq!(states_of(&own, 0, profile), [14]);
}

#[test]
fn a_new_lifes_orders_follow_a_respawn_that_waits() {
    // Without orders to clear, the squad's assignment comes first. This world
    // has none to give, so asking for it too early fails the report.
    for (point, clear) in [
        (VEHICLE_POINT, true),
        (VEHICLE_POINT, false),
        (ON_FOOT_POINT, true),
        (ON_FOOT_POINT, false),
    ] {
        let mut engine = domination_engine();
        let profile = engine.wire_profile;
        domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
        let limit = engine.active.as_ref().unwrap().shared_queue_limit;
        fill_queue(&mut engine, limit);
        let mut spawns = domination_spawns();
        spawns["match_profile"]["has_objectives"] = json!(clear);
        engine.spawn_catalog = Some(spawns_from_value(spawns));
        // A respawn on foot waits only behind an earlier health update.
        engine.active.as_mut().unwrap().ordered_health_pending = point == ON_FOOT_POINT;
        wave_due(&mut engine, point, 20);
        let mut own = frames_for(&report(&mut engine, 0, 20), 0, profile);
        let mut now = 30;
        while engine.active.as_ref().unwrap().respawn_waiting() {
            own.extend(frames_for(&report(&mut engine, 0, now), 0, profile));
            assert_eq!(last_event(&engine)["messages"], json!([]), "at {now}");
            now += 10;
            assert!(now < 9000);
        }
        assert!(now > 40, "the respawn waited");
        assert_eq!(states_of(&own, 0, profile).len(), 1);
        if clear {
            // The orders are the next direct reply.
            let sent = report(&mut engine, 0, now);
            let first = &last_event(&engine)["messages"][0]["payload_hex"];
            assert_eq!(first, &json!(sent[0].payload_hex));
            assert!(!engine.active.as_ref().unwrap().objective_needs_clear);
        }
    }
}

#[test]
fn a_death_after_a_queued_seat_evicts_nobody() {
    // The seat was asked for, or came with the respawn; it still waits when
    // the player dies, or has just been sent.
    for (respawned, sent) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut engine = domination_engine();
        let profile = engine.wire_profile;
        domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
        let limit = engine.active.as_ref().unwrap().shared_queue_limit;
        fill_queue(&mut engine, if sent { 2 } else { limit });
        // Without a reply to carry it out yet.
        if respawned {
            respawn_seated(&mut engine, 40);
        } else {
            assert!(ground_seat_event(&mut engine, true, APC, 5, 0, 40).is_empty());
        }
        fill_queue(&mut engine, limit);
        let mut own = frames_for(&refused(&mut engine, 0, 45), 0, profile);
        fill_queue(&mut engine, limit);
        assert_eq!(engine.active.as_ref().unwrap().seat_update_waiting(), !sent);
        // The player ends its own life.
        let frames = bridge(&mut engine, 0x0215, &[0x0380_0000], 0, 50);
        own.extend(frames_for(&frames, 0, profile));
        let actor = engine.active.as_ref().unwrap();
        assert!(!actor.life.is_alive());
        let case = format!("respawned {respawned}, sent {sent}");
        assert!(!actor.replication_backlogged, "{case}");
        assert!(last_event(&engine)["ordered_health"].is_string(), "{case}");
        own.extend(drain(&mut engine, 0, 60));
        assert_eq!(states_of(&own, 0, profile)[..2], [14, 7], "{case}");
        let actor = engine.active.as_ref().unwrap();
        assert!(actor.seat_frames.is_empty() && actor.state_frames.is_empty());
    }
}

const EARLIER_SEAT: &str = "exit_names_earlier_seat";

#[test]
fn an_exit_does_not_overtake_a_waiting_respawn_into_the_vehicle() {
    let mut engine = domination_engine();
    let profile = engine.wire_profile;
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    let limit = engine.active.as_ref().unwrap().shared_queue_limit;
    fill_queue(&mut engine, 2);
    assert!(ground_seat_event(&mut engine, true, APC, 5, 0, 20).is_empty());
    fill_queue(&mut engine, limit - 4);
    // That first seat is delivered, with much still waiting behind it. The
    // player then dies in it and respawns seated, and the respawn waits.
    leave(&mut engine, 9, 0, 30);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.seat_frames.is_empty() && !actor.pending_shared.is_empty());
    let seat = respawn_seated(&mut engine, 40);
    let respawn = last_event(&engine);
    assert!(respawn["ordered_health"].is_string(), "{respawn}");
    assert!(engine.active.as_ref().unwrap().seat_update_waiting());

    // The old life's exit is refused however long the respawn waits.
    let other = u32::from(seat) - 1;
    for now in [50, 3000, 6000] {
        assert!(ground_seat_event(&mut engine, false, APC, other, 0, now).is_empty());
        assert_eq!(last_event(&engine)["gameplay_denial"], json!(EARLIER_SEAT));
        assert_eq!(own_seat(&engine), Some(seat));
    }
    // One for the same seat is accepted, and waits behind the respawn.
    assert!(ground_seat_event(&mut engine, false, APC, seat.into(), 0, 6010).is_empty());
    assert_eq!(own_seat(&engine), None);
    assert!(last_event(&engine)["ordered_seat"].is_string());
    let mut own = Vec::new();
    let mut now = 6020;
    while !engine.active.as_ref().unwrap().pending_shared.is_empty() {
        own.extend(frames_for(&leave(&mut engine, 9, 0, now), 0, profile));
        now += 10;
        assert!(now < 9000);
    }
    assert!(own.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    let seats: Vec<_> = own
        .iter()
        .filter(|(_, wire)| about(wire, 0, profile))
        .map(|(_, wire)| protocol::encode_hex(&wire[6..]))
        .collect();
    // Compared without the message type and sequence number.
    let body = |record: &Value, field: &str| record[field].as_str().unwrap()[12..].to_string();
    let exit = std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .rfind(|record| record["ordered_seat"].is_string())
        .unwrap();
    assert_eq!(
        seats[seats.len() - 2..],
        [
            body(&respawn, "ordered_health"),
            body(&exit, "ordered_seat")
        ]
    );
    assert!(!engine.active.as_ref().unwrap().seat_update_waiting());
}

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
fn an_exit_does_not_overtake_the_players_own_waiting_grant() {
    let mut engine = domination_engine();
    let profile = engine.wire_profile;
    seated(&mut engine, 0, 6, 10);
    domination_ground_driver::ready_on_foot(&mut engine, 1, 30);
    // More waiting updates than one reply may carry.
    let limit = engine.active.as_ref().unwrap().shared_queue_limit;
    fill_queue(&mut engine, limit);
    let mut own = frames_for(&board(&mut engine, 5, 1, 40), 1, profile);
    assert_eq!(own_seat(&engine), Some(5));
    let actor = engine.active.as_ref().unwrap();
    assert!(!actor.seat_frames.is_empty(), "still waiting");
    // A full queue does not evict the player that takes a seat.
    assert!(!actor.replication_backlogged);
    assert_eq!(actor.last_seat_transition(), None);

    own.extend(frames_for(&leave(&mut engine, 5, 1, 50), 1, profile));
    assert_eq!(own_seat(&engine), None);
    // Refused requests of the player carry the rest of the queue out.
    let mut now = 60;
    while !engine.active.as_ref().unwrap().pending_shared.is_empty() {
        own.extend(frames_for(&leave(&mut engine, 9, 1, now), 1, profile));
        now += 10;
        assert!(now < 5000);
    }
    assert!(own.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    let seats: Vec<_> = own
        .iter()
        .filter(|(_, wire)| about(wire, 1, profile))
        .collect();
    // The grant (no position), then the exit.
    assert_eq!(seats.len(), 2);
    assert!(seats[0].1.len() < seats[1].1.len());
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.seat_frames.is_empty() && actor.state_frames.is_empty());
    assert_eq!(actor.last_seat_transition().as_ref(), Some(&seats[1].1));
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
