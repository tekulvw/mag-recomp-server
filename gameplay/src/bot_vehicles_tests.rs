//! SYNTHETIC trips: a bot drives the Escort of the seat fixture down a straight
//! road, past an invented gate and into an invented trigger box.
use super::*;
use crate::spawn_progression::tests::{from_deploy_screen, to_deploy_screen};
use crate::{
    bot_ground_seats::tests::{
        Client, Clients, VehicleFixture, another_bot, ask, board, bot_seat, feet, fixture, focus,
        get_out, in_seat, own_seat, player, put_vehicle, squad_owned, turned, walk_to,
    },
    bot_seats::tests::{at, position, records, stand},
    bot_structure_collision::StructureObstacles,
    collision::CollisionWorld,
    replication::CharacterPosition,
    spawn_progression::{
        dispatch,
        tests::{
            dynamic_bodies::acquisition_gameplay_tests::delivery::{
                delivery_fixture, delivery_fixture_with_container,
            },
            ground_vehicle_runtime::{
                domination_ground_driver::{ready_on_foot, vehicle_collision},
                ground_driver_relay,
            },
        },
    },
    vehicle_routes::{Need, VehicleKind},
};

#[path = "bot_vehicles_crews_tests.rs"]
mod crews;
#[path = "bot_vehicles_wheel_pause_tests.rs"]
mod wheel_pause;

const WHEEL: u8 = 0;
const GUN: u8 = 1;
/// The fixture floor's height, and the line every road here follows.
const FLOOR: f32 = 2.;
const LINE_Z: f32 = 100.;
const HALF: [f64; 2] = [1.5, 3.5];
/// Where the vehicle starts, facing +x. Its road is 120 m long.
const START: f32 = 100.;
const GATE: u16 = 5;
/// The trips begin at this time.
const T0: u64 = 2000;
/// Far from the vehicle, and from everywhere it goes.
const AWAY: [f32; 3] = [60., FLOOR, 85.];

fn mesh(map: &str, boxes: &[([f64; 3], [f64; 3])]) -> CollisionWorld {
    sloped(map, boxes, 0.)
}

/// The same boxes on ground that rises by `grade` metres a metre from START on.
fn sloped(map: &str, boxes: &[([f64; 3], [f64; 3])], grade: f64) -> CollisionWorld {
    let (mut vertices, mut triangles) = (Vec::new(), Vec::new());
    for (low, high) in boxes {
        let n = vertices.len();
        vertices.extend((0..8usize).map(|corner| -> [f64; 3] {
            let mut at = std::array::from_fn(|axis| [low, high][corner >> axis & 1][axis]);
            at[1] += grade * (at[0] - f64::from(START));
            at
        }));
        for [a, b, c, d] in [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ] {
            triangles.extend([[n + a, n + b, n + c], [n + a, n + c, n + d]]);
        }
    }
    CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":map,"build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[],
                "physics_regions":[{"min":[39.,-20.,69.],"max":[261.,30.,131.],
                    "ground_verified":true,"obstacles_verified":true,
                    "provenance":["synthetic floor"]}]},
            "instances":[{"id":"boxes","triangles":triangles,"vertices_xyz":vertices}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

/// The seat fixture on a long floor, its Escort facing +x and its player away.
fn world() -> (Engine<Vec<u8>>, u16, u16) {
    let (mut engine, vehicle, bot) = fixture(VehicleFixture::Escort);
    lay_out(&mut engine, vehicle);
    (engine, vehicle, bot)
}

fn lay_out(engine: &mut Engine<Vec<u8>>, vehicle: u16) {
    let floor = ([40., 1., 70.], [260., f64::from(FLOOR), 130.]);
    engine.collision_world = Some(mesh(engine.map_name(), &[floor]));
    put_vehicle(
        engine,
        vehicle,
        [START, 3., LINE_Z],
        turned([0., 1., 0.], 90.),
    );
    walk_to(engine, AWAY, T0 - 500);
    clear(engine);
}

fn clear(engine: &mut Engine<Vec<u8>>) {
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.pending_shared.clear();
    }
}

fn route(vehicle: u16, goal: Goal, needs: &[(u16, bool)]) -> Arc<Route> {
    let points: Vec<_> = (0..=30)
        .map(|n| {
            [
                f64::from(START) + 4. * f64::from(n),
                f64::from(FLOOR),
                f64::from(LINE_Z),
            ]
        })
        .collect();
    Arc::new(Route {
        name: "straight".into(),
        vehicle,
        kind: VehicleKind::Escort,
        goal,
        alternative: 0,
        needs: needs
            .iter()
            .map(|&(objective, destroyed)| Need {
                objective,
                destroyed,
            })
            .collect(),
        parked: Vec::new(),
        half_extents: HALF,
        points: points.into(),
    })
}

fn take_wheel(engine: &mut Engine<Vec<u8>>, bot: u16, vehicle: u16) {
    engine
        .seat_bot_in_vehicle(bot, in_seat(vehicle, WHEEL), None, "test", at(T0 - 100), 1)
        .unwrap();
}

/// A bot takes the wheel and sets off down the straight road at `T0`.
fn set_off(engine: &mut Engine<Vec<u8>>, bot: u16, vehicle: u16, needs: &[(u16, bool)]) {
    take_wheel(engine, bot, vehicle);
    let route = route(vehicle, Goal::Aside, needs);
    engine
        .start_trip(vehicle, bot, &route, Why::Requested, at(T0), 1)
        .unwrap();
    clear(engine);
}

fn step(engine: &mut Engine<Vec<u8>>, ms: u64) {
    engine.tick_wheel_pauses(at(ms), 1).unwrap();
    engine.tick_bot_vehicles(at(ms), 1).unwrap();
}

/// Tick every 50 ms from after `from` to `to`, looking at the world each time.
fn drive(
    engine: &mut Engine<Vec<u8>>,
    from: u64,
    to: u64,
    mut look: impl FnMut(&mut Engine<Vec<u8>>, u64),
) {
    for ms in (from + 50..=to).step_by(50) {
        step(engine, ms);
        look(engine, ms);
    }
}

fn pose(engine: &Engine<Vec<u8>>, vehicle: u16) -> Pose {
    let runtime = engine.ground_runtime.as_ref().unwrap();
    runtime.get(vehicle).unwrap().pose
}

fn x(engine: &Engine<Vec<u8>>, vehicle: u16) -> f32 {
    pose(engine, vehicle).position.x
}

fn speed(engine: &Engine<Vec<u8>>, vehicle: u16) -> f64 {
    engine.bot_vehicles.trips[&vehicle].drive.speed()
}

/// Drive until it does 9 m/s; the time then.
fn to_full_speed(engine: &mut Engine<Vec<u8>>, vehicle: u16) -> u64 {
    let mut now = T0;
    while speed(engine, vehicle) < 8.9 {
        now += 50;
        step(engine, now);
        assert!(now < T0 + 6000, "it stays slow");
    }
    now
}

/// Every update of `vehicle` that waits for a player, as its place if it has
/// one; the queue is empty afterwards.
fn told(engine: &mut Engine<Vec<u8>>, player: u16, vehicle: u16) -> Vec<Option<CharacterPosition>> {
    let profile = engine.wire_profile;
    let mut actors = engine.active.iter_mut().chain(engine.peers.values_mut());
    let actor = actors.find(|a| a.reservation.player == player).unwrap();
    actor
        .pending_shared
        .drain(..)
        .filter_map(|wire| {
            let update = replication::ObjectUpdate::decode_with_profile(&wire, profile).unwrap();
            if update.header.object_type_mask != 1 << 1 {
                return None;
            }
            let mut client = Client::default();
            client.read(&wire, profile);
            Some(client.vehicles.get(&vehicle).copied())
        })
        .collect()
}

fn states(engine: &Engine<Vec<u8>>) -> Vec<String> {
    records(engine, "bot_drive")
        .iter()
        .map(|row| match &row["reason"] {
            Value::String(reason) => format!("{} {reason}", row["state"].as_str().unwrap()),
            _ => row["state"].as_str().unwrap().to_owned(),
        })
        .collect()
}

/// An objective world whose one objective is in this state.
fn objective(engine: &mut Engine<Vec<u8>>, state: replication::ObjectiveState) {
    let catalog: objective_catalog::ObjectiveCatalog = serde_json::from_value(json!({
        "schema_version":1,"format":"mag_retail_objective_catalog",
        "application_id":20231,"protocol":protocol::ProtocolInfo::RETAIL_PROTOCOL,
        "game_type":1,"map_name":engine.map_name(),"entity_family":12,"network_type":12,
        "source":{"authored_catalog_sha256":"0".repeat(64),
            "binding_capture_sha256":"1".repeat(64),"startup_proof_sha256":"2".repeat(64),
            "source_image_sha256":"3".repeat(64),
            "capture_qualification":"bounded_concurrent_token_slot_capture"},
        "objects":[{"token":"0x0000000a","object_index":GATE,"initial_state":state as u8,
            "interaction":{"owner_team":1,"activate_ms":100,"complete_ms":20_000,
                "deactivate_ms":100,"can_deactivate":true,"position":[50.,0.,10.],
                "trigger_count":1,"maximum_distance_m":3.,
                "distance_policy":"development_point_distance"}}],
        "squads":[]}))
    .unwrap();
    engine.objective_world = Some(objective_control::ObjectiveWorld::new(&catalog));
}

fn structures(engine: &mut Engine<Vec<u8>>, revision: u32, placed: Vec<(&str, f64, f64)>) {
    let map = engine.map_name().to_owned();
    let placed = placed
        .into_iter()
        .map(|(label, from, to)| {
            let wall = ([from, 2., 90.], [to, 6., 110.]);
            let origin = dynamic_collision::Pose::at([0.; 3]);
            (label.to_owned(), origin, mesh(&map, &[wall]))
        })
        .collect();
    let placed = StructureObstacles::from_surfaces((1, revision), placed);
    let world = engine.collision_world.as_mut().unwrap();
    world.set_bot_structures(Some(Arc::new(placed)));
}

/// A gate across the road at `x` stands, and its objective says so.
fn close(engine: &mut Engine<Vec<u8>>, revision: u32, x: f64) {
    objective(engine, replication::ObjectiveState::Deactivated);
    structures(engine, revision, vec![("objective-5-1-0", x, x + 0.5)]);
}

fn open(engine: &mut Engine<Vec<u8>>, revision: u32) {
    objective(engine, replication::ObjectiveState::Completed);
    structures(engine, revision, Vec::new());
}

/// The player stands at this distance from the vehicle, beside the road.
fn stand_beside(engine: &mut Engine<Vec<u8>>, vehicle: u16, metres: f32, now: u64) {
    let place = position([x(engine, vehicle), FLOOR + 1., LINE_Z + metres]);
    let actor = engine.active.as_mut().unwrap();
    let origin = player_tracking::PositionOrigin::ServerSpawn;
    actor.tracking.server_position(place, origin, now);
}

#[test]
fn a_requested_escort_drives_its_road_and_is_delivered() {
    let mut engine = delivery_fixture();
    engine.active.as_mut().unwrap().ground_seat = None;
    let bot = board(&mut engine, 4, WHEEL, None, 3250);
    let setup = &engine.acquisition_gameplay.as_ref().unwrap().setup;
    let arrival = setup.controller.chains()[0].arrival_token;
    let route = Arc::new(Route {
        points: (0..=23)
            .map(|n| [1000., 2., 1000. + 2. * f64::from(n)])
            .collect(),
        ..Arc::into_inner(self::route(4, Goal::Delivery(arrival), &[])).unwrap()
    });
    let before = engine.acquisition_round.as_ref().unwrap().points();
    let statistics = format!("{:?}", engine.active.as_ref().unwrap().reward_statistics);
    engine
        .start_trip(4, bot, &route, Why::Requested, at(3250), 1)
        .unwrap();
    let mut now = 3250;
    while engine.bot_vehicles.drives(4) {
        now += 50;
        assert!(now < 40_000, "it never arrives");
        engine.tick_bot_vehicles(at(now), 1).unwrap();
        engine.tick_acquisition_objectives(at(now), 1).unwrap();
    }
    let vehicle = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(vehicle.state, 8);
    let points = engine.acquisition_round.as_ref().unwrap().points();
    assert_eq!(points, [before[0], before[1] - 600]);
    assert_eq!(engine.bots_aboard(4).count(), 0);
    assert!(engine.bot_registry.bots[&bot].health > 0);
    let after = format!("{:?}", engine.active.as_ref().unwrap().reward_statistics);
    assert_eq!(after, statistics);
    // Asked once, by the bot, at the box.
    let asked = records(&engine, "acquisition_arrival_request");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["bot"], json!(bot));
    assert_eq!(asked[0]["accepted"], json!(true));
    let states = states(&engine);
    assert_eq!(states.first().unwrap(), "started");
    assert_eq!(states.last().unwrap(), "ended delivered");
}

/// The prepared roads end with the vehicle a little before the trigger box, and
/// not always square to it.
#[test]
fn an_escort_goes_on_from_the_end_of_its_road_until_it_touches_the_box() {
    // The last delivery ends the match in the same tick.
    for match_ends in [false, true] {
        let mut engine = delivery_fixture_with_container(false);
        engine.active.as_mut().unwrap().ground_seat = None;
        let bot = board(&mut engine, 4, WHEEL, None, 3250);
        let setup = &engine.acquisition_gameplay.as_ref().unwrap().setup;
        let arrival = setup.controller.chains()[0].arrival_token;
        // The box is from 1037 to 1043, so half a body more is not enough.
        let route = Arc::new(Route {
            points: (0..=16)
                .map(|n| [1000., 2., 1000. + 2. * f64::from(n)])
                .collect(),
            ..Arc::into_inner(self::route(4, Goal::Delivery(arrival), &[])).unwrap()
        });
        engine
            .start_trip(4, bot, &route, Why::Requested, at(3250), 1)
            .unwrap();
        let mut now = 3250;
        while engine.bot_vehicles.drives(4) {
            now += 50;
            assert!(now < 40_000, "it never arrives");
            engine.tick_bot_vehicles(at(now), 1).unwrap();
            engine.tick_acquisition_objectives(at(now), 1).unwrap();
            let state = engine
                .ground_runtime
                .as_ref()
                .unwrap()
                .get(4)
                .unwrap()
                .state;
            if match_ends && state == 8 {
                engine.match_terminal = Some(terminal());
            }
        }
        assert_eq!(states(&engine).last().unwrap(), "ended delivered");
        let vehicle = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
        let front = f64::from(vehicle.pose.position.z) + HALF[1];
        assert!((1037. ..1040.).contains(&front), "{front}");
    }
}

#[test]
fn a_delivery_that_is_not_open_yet_is_asked_for_each_second() {
    let mut engine = delivery_fixture();
    engine.active.as_mut().unwrap().ground_seat = None;
    let bot = board(&mut engine, 4, WHEEL, None, 3250);
    let setup = &engine.acquisition_gameplay.as_ref().unwrap().setup;
    // The Arrival of another Escort: this one is not linked to it.
    let arrival = setup.controller.chains()[1].arrival_token;
    let route = Arc::new(Route {
        points: (0..=5)
            .map(|n| [1000., 2., 1000. + 2. * f64::from(n)])
            .collect(),
        ..Arc::into_inner(self::route(4, Goal::Delivery(arrival), &[])).unwrap()
    });
    engine
        .start_trip(4, bot, &route, Why::Requested, at(3250), 1)
        .unwrap();
    let mut asked = Vec::new();
    drive(&mut engine, 3250, 23_250, |engine, _| {
        let last = engine.bot_vehicles.trips[&4].asked;
        if last != asked.last().copied().flatten() {
            asked.push(last);
        }
    });
    assert!(asked.len() > 10, "{asked:?}");
    let requests = &engine.acquisition_gameplay.as_ref().unwrap();
    assert!(requests.arrival_requests.is_empty());
    let rows = records(&engine, "acquisition_arrival_request");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["accepted"], json!(false));
}

#[test]
fn clients_get_one_driver_pose_a_tick_and_none_while_it_stands() {
    let (mut engine, vehicle, bot) = world();
    let who = player(&engine);
    close(&mut engine, 1, 150.);
    set_off(&mut engine, bot, vehicle, &[(GATE, true)]);
    let (mut moved, mut last) = (0, START);
    let mut quiet = 0;
    drive(&mut engine, T0, T0 + 15_000, |engine, ms| {
        let now = x(engine, vehicle);
        let told = told(engine, who, vehicle);
        if speed(engine, vehicle) > 0. {
            assert_eq!(told.len(), 1, "at {ms}");
            let place = told[0].unwrap();
            assert!((place.x - now).abs() <= 1. / 32. && now > last - 0.01);
            let runtime = engine.ground_runtime.as_ref().unwrap();
            let motion = runtime.get(vehicle).unwrap().driver_motion();
            assert_eq!(motion.1.unwrap().at_ms, ms);
            moved += 1;
        } else {
            quiet += 1;
            // The first says that it stands.
            assert_eq!(told.len(), usize::from(quiet == 1), "at {ms}");
        }
        last = now;
    });
    assert!(moved > 60 && quiet > 60, "{moved} {quiet}");
    let shown = engine.bot_vehicles.trips[&vehicle].shown.unwrap();
    assert_eq!((shown.throttle, shown.brake), (Some(0.), Some(false)));
    // Whoever meets it now meets a standing vehicle.
    let runtime = engine.ground_runtime.as_ref().unwrap();
    let (before, now) = runtime.get(vehicle).unwrap().driver_motion();
    assert_eq!(before.unwrap().position, now.unwrap().position);
}

#[test]
fn a_client_that_was_away_is_told_once_where_the_vehicle_is() {
    let (mut engine, vehicle, bot) = world();
    let who = player(&engine);
    set_off(&mut engine, bot, vehicle, &[]);
    to_deploy_screen(engine.active.as_mut().unwrap());
    drive(&mut engine, T0, T0 + 1000, |_, _| {});
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
    engine
        .end_trip(vehicle, "stopped", at(T0 + 1010), 1)
        .unwrap();
    step(&mut engine, T0 + 1050);
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
    from_deploy_screen(engine.active.as_mut().unwrap());
    for ms in [1100, 1150, 1200] {
        step(&mut engine, T0 + ms);
    }
    let told = told(&mut engine, who, vehicle);
    assert_eq!(told.len(), 1);
    assert!((told[0].unwrap().x - x(&engine, vehicle)).abs() <= 1. / 32.);
    assert!(engine.bot_vehicles.idle());
}

#[test]
fn a_gate_that_closes_ahead_stops_it_short_and_opening_it_lets_it_go() {
    let (mut engine, vehicle, bot) = world();
    open(&mut engine, 1);
    set_off(&mut engine, bot, vehicle, &[(GATE, true)]);
    let now = to_full_speed(&mut engine, vehicle);
    let front = f64::from(x(&engine, vehicle)) + HALF[1];
    let gate = front + 12.;
    close(&mut engine, 2, gate);
    let mut farthest = front;
    drive(&mut engine, now, now + 8000, |engine, _| {
        farthest = farthest.max(f64::from(x(engine, vehicle)) + HALF[1]);
    });
    assert!(farthest < gate - 1., "{farthest} at {gate}");
    assert!(farthest > gate - 4., "{farthest} at {gate}");
    let trip = &engine.bot_vehicles.trips[&vehicle];
    assert_eq!(trip.waits_for, Some(Wait::Road(GATE)));
    assert!(trip.waiting_since.is_some());
    let waits = records(&engine, "bot_drive").pop().unwrap();
    assert_eq!(waits["state"], "waiting");
    assert_eq!(waits["waits"], json!({"for":"road","index":GATE}));

    open(&mut engine, 3);
    drive(&mut engine, now + 8000, now + 14_000, |_, _| {});
    assert!(f64::from(x(&engine, vehicle)) > gate + 5.);
    assert_eq!(engine.bot_vehicles.trips[&vehicle].waits_for, None);
    assert_eq!(states(&engine), ["started", "waiting", "moving"]);
}

#[test]
fn a_closed_gate_far_down_the_road_is_known_from_the_start() {
    let (mut engine, vehicle, bot) = world();
    close(&mut engine, 1, 200.);
    set_off(&mut engine, bot, vehicle, &[(GATE, true)]);
    step(&mut engine, T0 + 50);
    let gate = engine.bot_vehicles.trips[&vehicle].gates.nearest(0.);
    let (place, objective) = gate.unwrap();
    assert!((place - (100. - HALF[1])).abs() < 0.1, "{place}");
    assert_eq!(objective, GATE);
    // And every step is told of it, however far it is.
    let trip = &engine.bot_vehicles.trips[&vehicle];
    let stop = engine
        .stops_ahead(trip, None, &mut { WORK_PER_TICK })
        .unwrap();
    let (stop, wait) = stop.unwrap();
    assert!((stop - (100. - STANDS_SHORT_M)).abs() < 0.1, "{stop}");
    assert_eq!(wait, Wait::Road(GATE));
    let started = &records(&engine, "bot_drive")[0];
    assert_eq!(started["closed_by"], json!(GATE));
    assert!(started["off_the_line_deg"].as_f64().unwrap() < 1.);
}

#[test]
fn a_gate_nobody_can_place_or_knows_holds_it_where_it_is() {
    // An objective that says it stands without a structure, and none at all.
    for known in [true, false] {
        let (mut engine, vehicle, bot) = world();
        engine.objective_world = None;
        if known {
            objective(&mut engine, replication::ObjectiveState::Deactivated);
        }
        let route = route(vehicle, Goal::Aside, &[(GATE, true)]);
        assert_eq!(engine.road_open(&route), Err(GATE));
        set_off(&mut engine, bot, vehicle, &[(GATE, true)]);
        drive(&mut engine, T0, T0 + 2000, |_, _| {});
        assert_eq!(x(&engine, vehicle), START);
        let trip = &engine.bot_vehicles.trips[&vehicle];
        assert_eq!(trip.waits_for, Some(Wait::Road(GATE)));
        open(&mut engine, 1);
        assert_eq!(engine.road_open(&route), Ok(()));
        drive(&mut engine, T0 + 2000, T0 + 4000, |_, _| {});
        assert!(x(&engine, vehicle) > START + 2.);
    }
}

#[test]
fn a_bridge_that_has_fallen_stops_it_before_the_gap() {
    let (mut engine, vehicle, bot) = world();
    // The floor ends at 150 and goes on at 170; the bridge between is gone.
    let floor = |from, to| ([from, 1., 70.], [to, f64::from(FLOOR), 130.]);
    let map = engine.map_name().to_owned();
    engine.collision_world = Some(mesh(&map, &[floor(40., 150.), floor(170., 260.)]));
    objective(&mut engine, replication::ObjectiveState::Completed);
    set_off(&mut engine, bot, vehicle, &[(GATE, false)]);
    let mut farthest = START;
    drive(&mut engine, T0, T0 + 15_000, |engine, _| {
        farthest = farthest.max(x(engine, vehicle));
    });
    assert!(farthest + 3.5 < 149. && farthest > 135., "{farthest}");
    let trip = &engine.bot_vehicles.trips[&vehicle];
    assert_eq!(trip.waits_for, Some(Wait::Road(GATE)));
}

#[test]
fn it_stops_for_a_structure_nobody_named_and_for_another_vehicle() {
    let (mut engine, vehicle, bot) = world();
    structures(&mut engine, 1, vec![("hulk-9", 150., 156.)]);
    set_off(&mut engine, bot, vehicle, &[]);
    drive(&mut engine, T0, T0 + 12_000, |_, _| {});
    let front = f64::from(x(&engine, vehicle)) + HALF[1];
    assert!((147. ..=148.).contains(&front), "{front}");
    let trip = &engine.bot_vehicles.trips[&vehicle];
    assert_eq!(trip.waits_for, Some(Wait::Road(NAMELESS)));
    let last = records(&engine, "bot_drive").pop().unwrap();
    assert_eq!(last["waits"], json!({"for":"road","index":null}));

    let mut engine = crate::spawn_progression::tests::ground_vehicle_runtime::two_escorts_engine();
    let others: Vec<_> = engine
        .ground_runtime
        .as_ref()
        .unwrap()
        .vehicles()
        .map(|vehicle| vehicle.key.index)
        .collect();
    let [own, other] = others[..] else {
        panic!("{others:?}")
    };
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let known = runtime.get(other).unwrap();
    let (key, there) = (known.key, known.pose);
    let place = ground::QualifiedRespawn {
        spawn_point_index: known.source_spawn_point_index,
        spawn_point_token: known.source_spawn_point_token,
        pose: there,
        active: true,
    };
    runtime.respawn_existing(key, place, false).unwrap();
    runtime.update(key, 0., 0).unwrap();
    let trip_bot = crate::character_seats::tests::add_bot(&mut engine, 1, 1);
    let known = engine.bot_registry.bots.get_mut(&trip_bot).unwrap();
    known.target.object_index = trip_bot;
    lay_out(&mut engine, own);
    put_vehicle(&mut engine, other, [150., 3., 101.], [0., 0., 0., 1.]);
    set_off(&mut engine, trip_bot, own, &[]);
    drive(&mut engine, T0, T0 + 12_000, |_, _| {});
    // It stands across the road, half a width of an unknown body from 150.
    let front = f64::from(x(&engine, own)) + HALF[1];
    assert!((143. ..=146.).contains(&front), "{front}");
    let trip = &engine.bot_vehicles.trips[&own];
    assert_eq!(trip.waits_for, Some(Wait::Vehicle(other)));
}

#[test]
fn a_teammate_on_the_road_stops_it_and_an_enemy_is_run_over() {
    let (mut engine, vehicle, bot) = world();
    let mate = another_bot(&mut engine, bot, 2);
    stand(&mut engine, mate, [140., FLOOR, LINE_Z]);
    set_off(&mut engine, bot, vehicle, &[]);
    // Before it creeps on.
    drive(&mut engine, T0, T0 + 10_000, |_, _| {});
    let front = f64::from(x(&engine, vehicle)) + HALF[1];
    assert!((137. ..=138.).contains(&front), "{front}");
    let trip = &engine.bot_vehicles.trips[&vehicle];
    assert_eq!(trip.waits_for, Some(Wait::Teammate(mate)));
    // One beside the body doesn't hold it.
    let beside = f32::from(front as u16) - 4.;
    stand(&mut engine, mate, [beside, FLOOR, LINE_Z + 1.8]);
    drive(&mut engine, T0 + 10_000, T0 + 12_000, |_, _| {});
    assert!(f64::from(x(&engine, vehicle)) + HALF[1] > front + 2.);
    assert_eq!(engine.bot_registry.bots[&mate].health, 400);

    let (mut engine, vehicle, bot) = world();
    let rules = vehicle_collision::scene(2, 400);
    engine.vehicle_collision_rules = rules.vehicle_collision_rules;
    engine.item_catalog = rules.item_catalog;
    engine.match_started = true;
    let enemy = another_bot(&mut engine, bot, 17);
    let target = &mut engine.bot_registry.bots.get_mut(&enemy).unwrap().target;
    target.faction = 2;
    stand(&mut engine, enemy, [140., FLOOR, LINE_Z]);
    set_off(&mut engine, bot, vehicle, &[]);
    let mut slowest = f64::MAX;
    drive(&mut engine, T0, T0 + 8000, |engine, _| {
        if x(engine, vehicle) > 130. {
            slowest = slowest.min(speed(engine, vehicle));
        }
    });
    assert!(slowest > 8., "{slowest}");
    let hits: Vec<_> = ["bot_run_over", "bot_run_over_refused"]
        .iter()
        .flat_map(|op| records(&engine, op))
        .collect();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["driver"], json!(bot));
}

/// A road along +x that turns left round a bend of 10 m, on a floor of its own
/// with this grade.
fn bent(engine: &mut Engine<Vec<u8>>, vehicle: u16, grade: f64) -> Arc<Route> {
    let floor = ([80., 1., 80.], [180., f64::from(FLOOR), 180.]);
    engine.collision_world = Some(sloped(engine.map_name(), &[floor], grade));
    let points: Vec<_> = (0..=44)
        .map(|n| bend(f64::from(n) * 1.5))
        .map(|([x, z], _)| [x, height(x, grade), z])
        .collect();
    let straight = Arc::into_inner(route(vehicle, Goal::Aside, &[])).unwrap();
    Arc::new(Route {
        points: points.into(),
        ..straight
    })
}

fn height(x: f64, grade: f64) -> f64 {
    f64::from(FLOOR) + grade * (x - f64::from(START))
}

/// The point of that road after so many metres, and the way to its left.
fn bend(s: f64) -> ([f64; 2], [f64; 2]) {
    const BEFORE: f64 = 25.;
    const RADIUS: f64 = 10.;
    let (x, z) = (f64::from(START) + BEFORE, f64::from(LINE_Z));
    let turned = ((s - BEFORE) / RADIUS).clamp(0., std::f64::consts::FRAC_PI_2);
    let (sin, cos) = turned.sin_cos();
    let past = (s - BEFORE - RADIUS * turned).max(0.);
    let before = (s - BEFORE).min(0.);
    let place = [x + before + RADIUS * sin, z + RADIUS * (1. - cos) + past];
    (place, [-sin, cos])
}

/// The body in a bend comes where its front has not been.
#[test]
fn it_touches_no_teammate_who_stands_in_a_bend() {
    let mut stopped = 0;
    for tick in [50, 900] {
        for (place, aside) in (0..26).flat_map(|n| {
            [-2.2, -1.8, -1.4, 1.4, 1.8].map(|aside| (8. + 1.5 * f64::from(n), aside))
        }) {
            let (mut engine, vehicle, bot) = world();
            let road = bent(&mut engine, vehicle, 0.);
            let mate = another_bot(&mut engine, bot, 2);
            let ([x, z], [left_x, left_z]) = bend(place);
            let there = [x + aside * left_x, f64::from(FLOOR), z + aside * left_z];
            stand(&mut engine, mate, there.map(|v| v as f32));
            take_wheel(&mut engine, bot, vehicle);
            engine
                .start_trip(vehicle, bot, &road, Why::Requested, at(T0), 1)
                .unwrap();
            let shape = |engine: &Engine<Vec<u8>>| road::outline_of(pose(engine, vehicle), HALF);
            let mut from = shape(&engine);
            for n in 1..=14_000 / tick.min(100) {
                step(&mut engine, T0 + n * tick);
                let to = shape(&engine);
                let floor = f64::from(FLOOR);
                let touched = engine.people_in_the_way(vehicle, from, to, floor, 2.5);
                assert!(touched.is_empty(), "{place} m, {aside} m aside, {tick} ms");
                from = to;
                let Some(trip) = engine.bot_vehicles.trips.get(&vehicle) else {
                    break;
                };
                if trip.waits_for == Some(Wait::Teammate(mate)) {
                    stopped += 1;
                    break;
                }
            }
        }
    }
    // Those 2.2 m aside are only in the way of a part of the bend.
    assert!(stopped >= 2 * 4 * 26, "{stopped}");
}

/// On a steep road the rear is metres lower or higher than the front, and
/// swings out where a vehicle starts into a bend.
#[test]
fn it_touches_no_teammate_at_its_rear_on_a_slope() {
    let steep = [18f64, 24.].map(|slope| slope.to_radians().tan());
    let places = || (0..16).map(|n| 21. + 0.25 * f64::from(n));
    for (grade, place) in [0., steep[0], -steep[0], steep[1], -steep[1]]
        .into_iter()
        .flat_map(|grade| places().map(move |place| (grade, place)))
    {
        let (mut engine, vehicle, bot) = world();
        let road = bent(&mut engine, vehicle, grade);
        let ([from, _], _) = bend(24.);
        let up = (height(from, grade) + CLEARANCE_M) as f32;
        let level = turned([0., 1., 0.], 90.);
        put_vehicle(&mut engine, vehicle, [from as f32, up, LINE_Z], level);
        let mate = another_bot(&mut engine, bot, 2);
        let ([x, z], _) = bend(place);
        // 5 cm beside the body.
        let there = [x, height(x, grade), z - HALF[0] - 0.45];
        stand(&mut engine, mate, there.map(|v| v as f32));
        take_wheel(&mut engine, bot, vehicle);
        engine
            .start_trip(vehicle, bot, &road, Why::Requested, at(T0), 1)
            .unwrap();
        let mut least = f64::INFINITY;
        // Long enough to creep on.
        drive(&mut engine, T0, T0 + 25_000, |engine, _| {
            let body = road::outline_of(pose(engine, vehicle), HALF);
            least = least.min(gap(&body, [there[0], there[2]]));
        });
        // At most 10 cm into it.
        assert!(least > 0.3, "{grade}, {place} m: {least}");
    }
}

/// Its front is metres below its middle on a steep road.
#[test]
fn it_hits_an_enemy_down_a_slope_when_it_touches_them() {
    for slope in [24f64, 32.] {
        let grade = -slope.to_radians().tan();
        let (mut engine, vehicle, bot) = world();
        let road = bent(&mut engine, vehicle, grade);
        engine.vehicle_collision_rules = vehicle_collision::scene(2, 400).vehicle_collision_rules;
        let up = (height(100., grade) + CLEARANCE_M) as f32;
        put_vehicle(
            &mut engine,
            vehicle,
            [100., up, LINE_Z],
            turned([0., 1., 0.], 90.),
        );
        let enemy = another_bot(&mut engine, bot, 17);
        let there = [116., height(116., grade) as f32, LINE_Z];
        stand(&mut engine, enemy, there);
        take_wheel(&mut engine, bot, vehicle);
        engine
            .start_trip(vehicle, bot, &road, Why::Requested, at(T0), 1)
            .unwrap();
        let mut touched = false;
        drive(&mut engine, T0, T0 + 6000, |engine, _| {
            let body = road::outline_of(pose(engine, vehicle), HALF);
            touched |= gap(&body, [116., f64::from(LINE_Z)]) < 0.35;
            let hits = !records(engine, "bot_run_over").is_empty()
                || !records(engine, "bot_run_over_refused").is_empty();
            assert!(hits || !touched, "{slope}");
        });
        assert!(touched, "{slope}");
    }
}

#[test]
fn a_teammate_against_the_front_holds_it_and_one_against_the_side_does_not() {
    let front = START + HALF[1] as f32 + 0.2;
    let side = LINE_Z + HALF[0] as f32 + 0.2;
    for (place, goes) in [([front, LINE_Z], false), ([START, side], true)] {
        let (mut engine, vehicle, bot) = world();
        let mate = another_bot(&mut engine, bot, 2);
        stand(&mut engine, mate, [place[0], FLOOR, place[1]]);
        set_off(&mut engine, bot, vehicle, &[]);
        drive(&mut engine, T0, T0 + 3000, |_, _| {});
        assert_eq!(x(&engine, vehicle) > START + 2., goes, "{place:?}");
        assert!(goes || x(&engine, vehicle) == START);
    }
}

#[test]
fn the_nearest_thing_ahead_stops_it() {
    let (mut engine, vehicle, bot) = world();
    let mate = another_bot(&mut engine, bot, 2);
    stand(&mut engine, mate, [140., FLOOR, LINE_Z]);
    close(&mut engine, 1, 200.);
    set_off(&mut engine, bot, vehicle, &[(GATE, true)]);
    drive(&mut engine, T0, T0 + 10_000, |_, _| {});
    let front = f64::from(x(&engine, vehicle)) + HALF[1];
    assert!((137. ..=138.).contains(&front), "{front}");
    let trip = &engine.bot_vehicles.trips[&vehicle];
    assert_eq!(trip.waits_for, Some(Wait::Teammate(mate)));
}

#[test]
fn a_trip_that_starts_while_a_player_boards_waits_too() {
    let (mut engine, vehicle, bot) = world();
    let (who, mut seen) = (player(&engine), Clients::default());
    take_wheel(&mut engine, bot, vehicle);
    walk_to(&mut engine, [START + 2., FLOOR, LINE_Z + 4.], T0 - 10);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 2, T0), None);
    assert_eq!(own_seat(&engine), Some(2));
    let route = route(vehicle, Goal::Aside, &[]);
    engine
        .start_trip(vehicle, bot, &route, Why::Requested, at(T0 + 50), 1)
        .unwrap();
    drive(&mut engine, T0 + 50, T0 + 1950, |engine, _| {
        assert_eq!(x(engine, vehicle), START);
        let trip = &engine.bot_vehicles.trips[&vehicle];
        assert_eq!(trip.waits_for, Some(Wait::Boarding(who)));
    });
    drive(&mut engine, T0 + 1950, T0 + 4000, |_, _| {});
    assert!(x(&engine, vehicle) > START + 2.);
}

/// Only the player's own steps count as coming.
#[test]
fn a_player_who_stands_by_the_road_slows_it_only_within_boarding_reach() {
    // Beside the line; the body is 1.5 m wide on either side of it.
    for (aside, slows) in [(6., false), (4., false), (3., true)] {
        let (mut engine, vehicle, bot) = world();
        let who = player(&engine);
        set_off(&mut engine, bot, vehicle, &[]);
        let now = to_full_speed(&mut engine, vehicle);
        let place = [x(&engine, vehicle) + 30., FLOOR, LINE_Z + aside];
        walk_to(&mut engine, place, now + 10);
        let mut waited = 0;
        drive(&mut engine, now, now + 6000, |engine, _| {
            let Some(trip) = engine.bot_vehicles.trips.get(&vehicle) else {
                return;
            };
            waited += u32::from(trip.waits_for == Some(Wait::Player(who)));
        });
        assert_eq!(waited > 0, slows, "{aside}");
        // Behind it again, the player holds nothing up.
        assert!(waited < 40, "{waited}");
    }
}

#[test]
fn a_player_back_from_the_deploy_screen_is_told_unless_it_drives() {
    for (seat, poses) in [(WHEEL, 0), (3, 1)] {
        let (mut engine, vehicle, bot) = world();
        let who = player(&engine);
        set_off(&mut engine, bot, vehicle, &[]);
        to_deploy_screen(engine.active.as_mut().unwrap());
        drive(&mut engine, T0, T0 + 1000, |_, _| {});
        engine
            .end_trip(vehicle, "stopped", at(T0 + 1010), 1)
            .unwrap();
        engine.bot_registry.bots.get_mut(&bot).unwrap().seat = None;
        let actor = engine.active.as_mut().unwrap();
        actor.ground_seat = Some(in_seat(vehicle, seat));
        from_deploy_screen(actor);
        step(&mut engine, T0 + 1050);
        assert_eq!(told(&mut engine, who, vehicle).len(), poses, "{seat}");
        assert!(engine.bot_vehicles.idle());
    }
}

#[test]
fn a_player_at_the_wheel_takes_back_a_trip_that_has_not_begun() {
    let (mut engine, vehicle, bot) = world();
    take_wheel(&mut engine, bot, vehicle);
    let route = route(vehicle, Goal::Aside, &[]);
    engine
        .bot_vehicles
        .queue(vehicle, bot, route, Why::Requested);
    engine
        .player_took_vehicle_seat(None, in_seat(vehicle, WHEEL), at(T0), 1)
        .unwrap();
    assert!(!engine.bot_vehicles.drives(vehicle));
    step(&mut engine, T0 + 50);
    assert!(states(&engine).is_empty());
}

#[test]
fn a_vehicle_on_another_level_is_not_in_the_way() {
    let mut engine = crate::spawn_progression::tests::ground_vehicle_runtime::two_escorts_engine();
    let vehicles = engine.ground_runtime.as_ref().unwrap().vehicles();
    let [own, other] = vehicles.map(|v| v.key.index).collect::<Vec<_>>()[..] else {
        panic!("two vehicles")
    };
    let bot = crate::character_seats::tests::add_bot(&mut engine, 1, 1);
    let known = engine.bot_registry.bots.get_mut(&bot).unwrap();
    known.target.object_index = bot;
    lay_out(&mut engine, own);
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let known = runtime.get(other).unwrap();
    let (key, place) = (
        known.key,
        ground::QualifiedRespawn {
            spawn_point_index: known.source_spawn_point_index,
            spawn_point_token: known.source_spawn_point_token,
            pose: known.pose,
            active: true,
        },
    );
    runtime.respawn_existing(key, place, false).unwrap();
    runtime.update(key, 0., 0).unwrap();
    // On a bridge over the road.
    put_vehicle(&mut engine, other, [140., 9., 101.], [0., 0., 0., 1.]);
    set_off(&mut engine, bot, own, &[]);
    drive(&mut engine, T0, T0 + 9000, |_, _| {});
    assert!(x(&engine, own) > 150., "{}", x(&engine, own));
}

#[test]
fn what_it_waits_for_is_recorded_once_a_second_at_most() {
    let (mut engine, vehicle, bot) = world();
    set_off(&mut engine, bot, vehicle, &[]);
    let mut trip = engine.bot_vehicles.trips.remove(&vehicle).unwrap();
    for n in 0..60 {
        let wait = (n % 2 == 0).then_some(Wait::Teammate(7));
        engine
            .note_wait(&mut trip, wait, at(T0 + 50 * n), 1)
            .unwrap();
    }
    // The start, and one record in each of the three seconds.
    assert_eq!(states(&engine).len(), 4);
}

#[test]
fn an_escort_that_ends_beside_the_box_asks_and_says_it_waits_for_the_delivery() {
    let mut engine = delivery_fixture_with_container(false);
    engine.active.as_mut().unwrap().ground_seat = None;
    let bot = board(&mut engine, 4, WHEEL, None, 3250);
    let setup = &engine.acquisition_gameplay.as_ref().unwrap().setup;
    // The box of another Arrival, 90 m to the side and behind the end.
    let arrival = setup.controller.chains()[3].arrival_token;
    let route = Arc::new(Route {
        points: (0..=25)
            .map(|n| [1000., 2., 1000. + 2. * f64::from(n)])
            .collect(),
        ..Arc::into_inner(self::route(4, Goal::Delivery(arrival), &[])).unwrap()
    });
    engine
        .start_trip(4, bot, &route, Why::Requested, at(3250), 1)
        .unwrap();
    drive(&mut engine, 3250, 30_250, |_, _| {});
    let trip = &engine.bot_vehicles.trips[&4];
    assert_eq!(trip.drive.speed(), 0.);
    assert!(trip.asked.is_some());
    assert_eq!(trip.waits_for, Some(Wait::Delivery));
    let last = records(&engine, "bot_drive").pop().unwrap();
    assert_eq!(last["state"], "waiting");
    assert_eq!(last["waits"], json!({"for":"delivery","index":null}));
}

#[test]
fn a_player_boards_while_it_pulls_away() {
    let (mut engine, vehicle, bot) = world();
    let (who, mut seen) = (player(&engine), Clients::default());
    set_off(&mut engine, bot, vehicle, &[]);
    drive(&mut engine, T0, T0 + 900, |_, _| {});
    let now = T0 + 900;
    assert!(speed(&engine, vehicle) > 1.);
    let place = [x(&engine, vehicle) + 2., FLOOR, LINE_Z + 4.];
    walk_to(&mut engine, place, now + 10);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 2, now + 20), None);
    assert_eq!(own_seat(&engine), Some(2));
    step(&mut engine, now + 50);
    let trip = &engine.bot_vehicles.trips[&vehicle];
    assert_eq!(trip.waits_for, Some(Wait::Boarding(who)));
    drive(&mut engine, now + 50, now + 1000, |_, _| {});
    let stood = x(&engine, vehicle);
    drive(&mut engine, now + 1000, now + 2000, |engine, _| {
        assert_eq!(x(engine, vehicle), stood);
    });
    drive(&mut engine, now + 2000, now + 5000, |_, _| {});
    assert!(x(&engine, vehicle) > stood + 5.);
    assert_eq!(own_seat(&engine), Some(2));
    // The driver is still the bot, shown in the other seat in the back.
    assert_eq!(bot_seat(&engine, bot), Some((WHEEL, 3)));
}

#[test]
fn a_player_takes_the_wheel_at_full_speed() {
    let (mut engine, vehicle, bot) = world();
    let who = player(&engine);
    ready_on_foot(&mut engine, 7, 100);
    walk_to(&mut engine, AWAY, T0 - 400);
    focus(&mut engine, who);
    set_off(&mut engine, bot, vehicle, &[]);
    let now = to_full_speed(&mut engine, vehicle);
    let ahead = [x(&engine, vehicle) + 1., FLOOR, LINE_Z + 4.];
    walk_to(&mut engine, ahead, now + 10);
    step(&mut engine, now + 50);
    assert_eq!(bot_seat(&engine, bot), Some((WHEEL, 2)));
    assert!(speed(&engine, vehicle) > 8.);
    clear(&mut engine);
    let mut seen = Clients::default();
    assert_eq!(ask(&mut engine, &mut seen, vehicle, WHEEL, now + 60), None);
    assert_eq!(own_seat(&engine), Some(WHEEL));
    assert_eq!(engine.ground_driver_owner(vehicle), Some(who));
    // In the same event the trip is over and the bot a passenger.
    assert!(!engine.bot_vehicles.drives(vehicle));
    assert_eq!(states(&engine).last().unwrap(), "ended player_took_wheel");
    assert_eq!(bot_seat(&engine, bot), Some((2, 2)));
    let mut others = told(&mut engine, 7, vehicle);
    others.retain(Option::is_some);
    assert!(others.is_empty(), "{others:?}");
    let left = pose(&engine, vehicle);
    clear(&mut engine);
    drive(&mut engine, now + 50, now + 1000, |_, _| {});
    assert_eq!(pose(&engine, vehicle), left);
    assert!(told(&mut engine, who, vehicle).is_empty());
    assert!(told(&mut engine, 7, vehicle).is_empty());

    // What the player's client reports next is accepted.
    let sequence = engine.active.as_ref().unwrap().latest_owner_sequence + 1;
    let next = ((left.position.x + 0.45) * 32.) as u32;
    let report = ground_driver_relay(engine.wire_profile, vehicle, sequence, next);
    dispatch(&mut engine, &report, now + 1050).unwrap();
    assert_eq!(x(&engine, vehicle), next as f32 / 32.);
}

/// The player gets into the gun seat before the trip, which then reaches full
/// speed. Returns the time then.
fn at_full_speed_with_a_player_at_the_gun(
    engine: &mut Engine<Vec<u8>>,
    seen: &mut Clients,
    (vehicle, bot): (u16, u16),
) -> u64 {
    walk_to(engine, [START + 2., FLOOR, LINE_Z + 4.], T0 - 1100);
    assert_eq!(ask(engine, seen, vehicle, GUN, T0 - 1000), None);
    assert_eq!(own_seat(engine), Some(GUN));
    set_off(engine, bot, vehicle, &[]);
    to_full_speed(engine, vehicle)
}

#[test]
fn a_player_who_changes_seats_inside_does_not_slow_it() {
    let (mut engine, vehicle, bot) = world();
    let mut seen = Clients::default();
    let now = at_full_speed_with_a_player_at_the_gun(&mut engine, &mut seen, (vehicle, bot));
    let (before, told) = (speed(&engine, vehicle), states(&engine).len());
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 2, now + 10), None);
    assert_eq!(own_seat(&engine), Some(2));
    drive(&mut engine, now, now + 1000, |engine, _| {
        assert!(speed(engine, vehicle) >= before);
    });
    assert_eq!(states(&engine).len(), told, "{:?}", states(&engine));
}

/// A client reaches the wheel through the free seats before it.
#[test]
fn a_player_takes_the_wheel_from_inside_at_full_speed() {
    let (mut engine, vehicle, bot) = world();
    let mut seen = Clients::default();
    let now = at_full_speed_with_a_player_at_the_gun(&mut engine, &mut seen, (vehicle, bot));
    let before = speed(&engine, vehicle);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 2, now + 10), None);
    drive(&mut engine, now, now + 1000, |_, _| {});
    assert_eq!(
        ask(&mut engine, &mut seen, vehicle, WHEEL, now + 1010),
        None
    );
    // The bot drives on for another 100 ms (`wheel_pause`).
    drive(&mut engine, now + 1000, now + 1100, |engine, _| {
        assert_eq!(own_seat(engine), Some(2));
    });
    let there = pose(&engine, vehicle);
    step(&mut engine, now + 1150);
    assert_eq!(own_seat(&engine), Some(WHEEL));
    assert!(!engine.bot_vehicles.drives(vehicle));
    assert_eq!(pose(&engine, vehicle), there);
    let last = records(&engine, "bot_drive").pop().unwrap();
    assert_eq!(last["reason"], "player_took_wheel");
    assert!(
        last["speed_mps"].as_f64().unwrap() >= before - 0.01,
        "{last}"
    );
}

#[test]
fn a_seat_change_leaves_the_wait_for_a_player_who_got_in_as_it_is() {
    let (mut engine, vehicle, bot) = world();
    let (who, mut seen) = (player(&engine), Clients::default());
    take_wheel(&mut engine, bot, vehicle);
    walk_to(&mut engine, [START + 2., FLOOR, LINE_Z + 4.], T0 - 10);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, GUN, T0), None);
    let route = route(vehicle, Goal::Aside, &[]);
    engine
        .start_trip(vehicle, bot, &route, Why::Requested, at(T0 + 10), 1)
        .unwrap();
    let stands = |engine: &mut Engine<Vec<u8>>, _| {
        assert_eq!(x(engine, vehicle), START);
        let trip = &engine.bot_vehicles.trips[&vehicle];
        assert_eq!(trip.waits_for, Some(Wait::Boarding(who)));
    };
    drive(&mut engine, T0, T0 + 1000, stands);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 2, T0 + 1010), None);
    assert_eq!(own_seat(&engine), Some(2));
    drive(&mut engine, T0 + 1000, T0 + 1950, stands);
    drive(&mut engine, T0 + 1950, T0 + 2200, |_, _| {});
    assert!(speed(&engine, vehicle) > 0.);
}

/// Being in it earlier is not being in it now.
#[test]
fn a_player_who_got_out_and_gets_in_again_is_waited_for() {
    let (mut engine, vehicle, bot) = world();
    let (who, mut seen) = (player(&engine), Clients::default());
    let now = at_full_speed_with_a_player_at_the_gun(&mut engine, &mut seen, (vehicle, bot));
    assert_eq!(
        get_out(&mut engine, &mut seen, vehicle, GUN, now + 10),
        None
    );
    assert_eq!(own_seat(&engine), None);
    let beside = [x(&engine, vehicle), FLOOR, LINE_Z + 4.];
    walk_to(&mut engine, beside, now + 20);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 2, now + 30), None);
    step(&mut engine, now + 50);
    let trip = &engine.bot_vehicles.trips[&vehicle];
    assert_eq!(trip.waits_for, Some(Wait::Boarding(who)));
}

#[test]
fn whoever_takes_the_wheel_the_others_see_nobody_press_the_pedals() {
    let (mut engine, vehicle, bot) = world();
    let who = player(&engine);
    ready_on_foot(&mut engine, 7, 100);
    walk_to(&mut engine, AWAY, T0 - 400);
    focus(&mut engine, who);
    set_off(&mut engine, bot, vehicle, &[]);
    to_full_speed(&mut engine, vehicle);
    clear(&mut engine);
    let rests = OwnerDynamics {
        index: vehicle,
        throttle: Some(0.),
        brake: Some(false),
        ..Default::default()
    };
    let rests = rests.encode_relay(engine.wire_profile, 9000).unwrap();
    // The wheel is the player's: the end of the trip comes after that.
    engine.bot_registry.bots.get_mut(&bot).unwrap().seat = None;
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(vehicle, WHEEL));
    engine
        .player_took_vehicle_seat(None, in_seat(vehicle, WHEEL), at(9000), 1)
        .unwrap();
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
    let other = engine.peers.values().next().unwrap();
    assert_eq!(other.pending_shared, [rests]);
    let runtime = engine.ground_runtime.as_ref().unwrap();
    let controls = runtime.get(vehicle).unwrap().driver_controls;
    assert_eq!((controls.throttle, controls.brake), (Some(0.), Some(false)));
}

#[test]
fn the_driver_is_shown_in_the_back_while_an_entitled_player_is_near_or_aboard() {
    let (mut engine, vehicle, bot) = world();
    // The road is closed right away, so that it stands.
    close(&mut engine, 1, 104.5);
    set_off(&mut engine, bot, vehicle, &[(GATE, true)]);
    let (at_wheel, in_back) = (Some((WHEEL, WHEEL)), Some((WHEEL, 2)));
    step(&mut engine, T0 + 50);
    assert_eq!(bot_seat(&engine, bot), at_wheel);
    stand_beside(&mut engine, vehicle, 10.5, T0 + 60);
    step(&mut engine, T0 + 100);
    assert_eq!(bot_seat(&engine, bot), at_wheel);
    stand_beside(&mut engine, vehicle, 9.5, T0 + 110);
    step(&mut engine, T0 + 150);
    assert_eq!(bot_seat(&engine, bot), in_back);
    stand_beside(&mut engine, vehicle, 30., T0 + 160);
    drive(&mut engine, T0 + 150, T0 + 3100, |engine, _| {
        assert_eq!(bot_seat(engine, bot), in_back);
    });
    step(&mut engine, T0 + 3200);
    assert_eq!(bot_seat(&engine, bot), at_wheel);
    // It isn't moved about: two moves so far.
    assert_eq!(records(&engine, "bot_seat").len(), 3);

    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(vehicle, 3));
    drive(&mut engine, T0 + 3200, T0 + 9000, |engine, _| {
        assert_eq!(bot_seat(engine, bot), in_back);
    });
    engine.active.as_mut().unwrap().ground_seat = None;
    stand_beside(&mut engine, vehicle, 30., T0 + 9000);
    drive(&mut engine, T0 + 9000, T0 + 12_100, |_, _| {});
    assert_eq!(bot_seat(&engine, bot), at_wheel);
}

#[test]
fn an_enemy_or_a_player_of_another_squads_apc_slows_and_shows_nothing() {
    for other_squad in [false, true] {
        let (mut engine, vehicle, bot) = if other_squad {
            let (mut engine, vehicle, bot) = squad_owned();
            let squad = engine
                .ground_vehicle_squads(&engine.current_ground_vehicle(vehicle).unwrap())
                .first()
                .copied()
                .unwrap();
            let actor = engine.active.as_mut().unwrap();
            assert_ne!(actor.squad_catalog.squad_index(), squad);
            let mate = engine.bot_registry.bots.get_mut(&bot).unwrap();
            mate.target.squad = replication::SquadAddress::from_index(squad).unwrap();
            lay_out(&mut engine, vehicle);
            (engine, vehicle, bot)
        } else {
            let (mut engine, vehicle, bot) = world();
            let actor = engine.active.as_mut().unwrap();
            actor.reservation.character.faction = 2;
            (engine, vehicle, bot)
        };
        set_off(&mut engine, bot, vehicle, &[]);
        // Coming nearer all the time, from beside.
        let mut metres = 20.;
        drive(&mut engine, T0, T0 + 6000, |engine, ms| {
            metres = f32::max(metres - 0.15, 4.);
            stand_beside(engine, vehicle, metres, ms);
            assert_eq!(bot_seat(engine, bot), Some((WHEEL, WHEEL)));
            assert_eq!(engine.bot_vehicles.trips[&vehicle].waits_for, None);
        });
        assert!(speed(&engine, vehicle) > 8.9, "{other_squad}");
    }
}

#[test]
fn a_player_who_circles_the_vehicle_does_not_hold_it_for_ever() {
    let (mut engine, vehicle, bot) = world();
    let who = player(&engine);
    set_off(&mut engine, bot, vehicle, &[]);
    let now = to_full_speed(&mut engine, vehicle);
    // In and out between 5 and 9 m, 3 m/s, always beside it.
    let circles = |engine: &mut Engine<Vec<u8>>, ms: u64| {
        let part = (ms % 2600) as f32 / 1300.;
        let metres = if part < 1. {
            9. - 4. * part
        } else {
            1. + 4. * part
        };
        stand_beside(engine, vehicle, metres, ms);
    };
    let (mut slow, mut waited) = (0, false);
    drive(&mut engine, now, now + 13_000, |engine, ms| {
        circles(engine, ms);
        waited |= engine.bot_vehicles.trips[&vehicle].waits_for == Some(Wait::Player(who));
        slow += usize::from(speed(engine, vehicle) < WALKING_MPS + 0.01);
    });
    assert!(waited);
    // About 7 of the 10 s: the rest is braking.
    assert!((120..=200).contains(&slow), "{slow}");
    assert!(speed(&engine, vehicle) > 5.);
    // Once away for 3 s, the player can come again.
    let far = now + 13_000;
    stand_beside(&mut engine, vehicle, 40., far);
    drive(&mut engine, far, far + 3000, |engine, ms| {
        stand_beside(engine, vehicle, 40., ms)
    });
    drive(&mut engine, far + 3000, far + 3500, circles);
    assert!(
        engine.bot_vehicles.trips[&vehicle].company.near[&who]
            .came_at
            .is_some()
    );
}

#[test]
fn a_trip_ends_when_the_driver_dies_is_retired_or_the_vehicle_is_destroyed() {
    for (case, reason) in [
        ("dies", "driver_gone"),
        ("downed", "driver_gone"),
        ("retired", "driver_gone"),
        ("leaves", "driver_gone"),
        ("destroyed", "vehicle_gone"),
        ("next", "vehicle_gone"),
    ] {
        let (mut engine, vehicle, bot) = world();
        let who = player(&engine);
        set_off(&mut engine, bot, vehicle, &[]);
        let now = to_full_speed(&mut engine, vehicle);
        clear(&mut engine);
        let key = engine.bot_vehicles.trips[&vehicle].vehicle;
        let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
        let runtime = engine.ground_runtime.as_mut().unwrap();
        let there = runtime.get(vehicle).unwrap().pose;
        match case {
            "dies" => held.health = 0,
            "downed" => held.target.runtime.as_mut().unwrap().generation += 1,
            "retired" => drop(engine.bot_registry.bots.remove(&bot)),
            "leaves" => held.seat = None,
            "destroyed" => drop(runtime.apply_lethal(key, u32::MAX, true).unwrap()),
            // The vehicle that is there now is the one after this trip's.
            _ => {
                let trip = engine.bot_vehicles.trips.get_mut(&vehicle).unwrap();
                trip.vehicle.generation -= 1;
            }
        }
        let brakes = reason == "driver_gone";
        drive(&mut engine, now, now + 100, |_, _| {});
        assert_eq!(engine.bot_vehicles.drives(vehicle), brakes, "{case}");
        drive(&mut engine, now + 100, now + 3000, |_, _| {});
        assert!(!engine.bot_vehicles.drives(vehicle), "{case}");
        let ended = format!("ended {reason}");
        assert_eq!(states(&engine), ["started".to_owned(), ended], "{case}");
        // One without its driver brakes at 4 m/s², and the clients see it stop.
        // One that is gone is not named again.
        let rolled = pose(&engine, vehicle).position.x - there.position.x;
        let far = if brakes { 8. ..12. } else { 0. ..0.01 };
        assert!(far.contains(&rolled), "{case}: {rolled}");
        let told = told(&mut engine, who, vehicle);
        assert_eq!(told.is_empty(), !brakes, "{case}");
        if let Some(last) = told.last() {
            // As exact as it is sent.
            let off = last.unwrap().x - pose(&engine, vehicle).position.x;
            assert!(off.abs() < 0.05, "{case}: {off}");
        }
    }
}

#[test]
fn a_slow_tick_does_not_push_it_through_a_gate() {
    for obstacle in ["gate", "teammate"] {
        let (mut engine, vehicle, bot) = world();
        let mate = another_bot(&mut engine, bot, 2);
        open(&mut engine, 1);
        set_off(&mut engine, bot, vehicle, &[(GATE, true)]);
        let mut now = to_full_speed(&mut engine, vehicle);
        let front = f64::from(x(&engine, vehicle)) + HALF[1];
        let stop = front + 12.5;
        if obstacle == "gate" {
            close(&mut engine, 2, stop);
        } else {
            stand(&mut engine, mate, [stop as f32 + 0.4, FLOOR, LINE_Z]);
        }
        for _ in 0..60 {
            now += 900;
            step(&mut engine, now);
            let front = f64::from(x(&engine, vehicle)) + HALF[1];
            // It creeps up to half a metre from the middle of a teammate.
            let least = if obstacle == "gate" { 1. } else { 0.1 };
            assert!(front <= stop - least, "{obstacle}: {front} at {stop}");
        }
        assert_eq!(speed(&engine, vehicle), 0.);
        assert_eq!(engine.bot_registry.bots[&mate].health, 400);
    }
}

fn terminal() -> match_flow::MatchTerminal {
    match_flow::MatchTerminal {
        world_id: 1,
        match_id: "synthetic-match".into(),
        reason: "synthetic".into(),
        reservation_ids: Vec::new(),
    }
}

#[test]
fn nothing_moves_after_the_result_or_a_new_profile() {
    let (mut engine, vehicle, bot) = world();
    let who = player(&engine);
    set_off(&mut engine, bot, vehicle, &[]);
    let now = to_full_speed(&mut engine, vehicle);
    clear(&mut engine);
    let there = pose(&engine, vehicle);
    engine.match_terminal = Some(terminal());
    let late = route(vehicle, Goal::Aside, &[]);
    drive(&mut engine, now, now + 1000, |_, _| {});
    assert_eq!(pose(&engine, vehicle), there);
    assert_eq!(told(&mut engine, who, vehicle), [None]);
    assert_eq!(states(&engine), ["started", "ended match_ended"]);
    let refused = engine.start_trip(vehicle, bot, &late, Why::Requested, at(now + 1000), 1);
    assert_eq!(refused, Err("match_ended"));

    let (mut engine, vehicle, bot) = world();
    set_off(&mut engine, bot, vehicle, &[]);
    let now = to_full_speed(&mut engine, vehicle);
    let again = route(vehicle, Goal::Aside, &[]);
    engine
        .bot_vehicles
        .queue(vehicle, bot, again, Why::Requested);
    engine.clear_seated_bots();
    assert!(engine.bot_vehicles.idle());
    let (there, written) = (pose(&engine, vehicle), engine.writer.len());
    drive(&mut engine, now, now + 500, |_, _| {});
    assert_eq!(pose(&engine, vehicle), there);
    assert_eq!(engine.writer.len(), written);
}

#[test]
fn one_trip_starts_a_tick_and_a_refused_one_is_recorded() {
    let (mut engine, vehicle, bot) = world();
    let good = route(vehicle, Goal::Aside, &[]);
    let queue = |engine: &mut Engine<Vec<u8>>, vehicle| {
        let route = good.clone();
        engine
            .bot_vehicles
            .queue(vehicle, bot, route, Why::Requested);
    };
    // Nobody is at the wheel.
    queue(&mut engine, vehicle);
    queue(&mut engine, vehicle);
    let refused = "refused bot_not_at_the_wheel";
    step(&mut engine, T0);
    assert_eq!(states(&engine), [refused]);
    step(&mut engine, T0 + 50);
    assert_eq!(states(&engine), [refused; 2]);
    take_wheel(&mut engine, bot, vehicle);
    let other = route(vehicle + 1, Goal::Aside, &[]);
    let wrong = engine.start_trip(vehicle, bot, &other, Why::Requested, at(T0 + 60), 1);
    assert_eq!(wrong, Err("route_of_another_vehicle"));
    queue(&mut engine, vehicle);
    queue(&mut engine, vehicle);
    step(&mut engine, T0 + 100);
    assert_eq!(states(&engine).pop().unwrap(), "started");
    step(&mut engine, T0 + 150);
    let refused = states(&engine).pop().unwrap();
    assert_eq!(refused, "refused vehicle_already_driven");
    assert!(x(&engine, vehicle) > START);
}

#[test]
fn a_vehicle_the_work_runs_out_for_stands_and_goes_first_in_the_next_tick() {
    let (mut engine, vehicle, bot) = world();
    set_off(&mut engine, bot, vehicle, &[]);
    let now = to_full_speed(&mut engine, vehicle);
    let there = pose(&engine, vehicle);
    let mut trip = engine.bot_vehicles.trips.remove(&vehicle).unwrap();
    let ran = trip.stepped_at;
    let spent = engine.drive_on(&mut trip, &mut 3, at(now + 50), 1).unwrap();
    assert!(matches!(spent, Driven::OutOfWork));
    assert_eq!(pose(&engine, vehicle), there);
    assert_eq!(trip.stepped_at, ran);
    // The time it stood isn't lost.
    let mut work = WORK_PER_TICK;
    let driven = engine.drive_on(&mut trip, &mut work, at(now + 100), 1);
    assert!(matches!(driven.unwrap(), Driven::On));
    assert!(x(&engine, vehicle) > there.position.x + 0.8);
    assert!(work < WORK_PER_TICK);

    let more = |engine: &mut Engine<Vec<u8>>, index| {
        let mut trip = engine
            .plan_trip(
                vehicle,
                bot,
                &route(vehicle, Goal::Aside, &[]),
                Why::Requested,
                at(now),
            )
            .unwrap();
        trip.vehicle.index = index;
        trip
    };
    for index in [2, 9, 6] {
        let trip = more(&mut engine, index);
        engine.bot_vehicles.trips.insert(index, trip);
    }
    assert_eq!(engine.trips_in_turn(), [2, 6, 9]);
    engine.bot_vehicles.first = 6;
    assert_eq!(engine.trips_in_turn(), [6, 9, 2]);
}

#[test]
fn everyone_aboard_goes_along() {
    let (mut engine, vehicle, bot) = world();
    set_off(&mut engine, bot, vehicle, &[]);
    let guest = another_bot(&mut engine, bot, 1);
    let seat = in_seat(vehicle, 2);
    engine
        .seat_bot_in_vehicle(guest, seat, None, "test", at(T0), 1)
        .unwrap();
    drive(&mut engine, T0, T0 + 3000, |_, _| {});
    assert!(x(&engine, vehicle) > START + 5.);
    for (who, seat) in [(bot, in_seat(vehicle, WHEEL)), (guest, seat)] {
        assert_eq!(
            feet(&engine, who),
            engine.ground_seat_position(seat).unwrap()
        );
    }
}

#[test]
fn match_configured_names_the_escorts_without_a_road() {
    let (mut engine, vehicle, _) = world();
    let on = BotCrews {
        escorts: true,
        ..Default::default()
    };
    let said = |engine: &Engine<Vec<u8>>, crews| {
        let mut configured = json!({"op":"match_configured"});
        engine.describe_bot_escorts(crews, &mut configured);
        configured
    };
    let nothing = json!({"op":"match_configured"});
    assert_eq!(said(&engine, Default::default()), nothing);
    let none = json!({"op":"match_configured","v212_bot_escorts":"no_routes"});
    assert_eq!(said(&engine, on), none);
    let delivery = json!({"delivery":4_000_000_000_u32});
    for (goal, driven, without) in [
        (delivery.clone(), vehicle, json!([])),
        (delivery, vehicle + 1, json!([vehicle])),
        (json!("aside"), vehicle, json!([vehicle])),
    ] {
        engine.vehicle_routes = Some(Arc::new(prepared("road", driven, goal)));
        // This world has no weapon data at all.
        assert_eq!(
            said(&engine, on),
            json!({"op":"match_configured","v212_bot_escorts":"on",
                "vehicles_without_route":without,
                "vehicle_guns_unusable":[
                    {"vehicle_index":vehicle,"reason":"retail_combat_unavailable"}]})
        );
    }
    engine.item_catalog = crate::human_kill_reward_tests::bot_firearm_items();
    let reason = &said(&engine, on)["vehicle_guns_unusable"][0]["reason"];
    assert_eq!(reason, "unsupported_ground_escort_primary_bullet");
    // Bots leave the gun of a truck alone, so it doesn't matter.
    let gun = crate::ground_turrets::tests::synthetic_policy(PolicyKind::Truck, 6);
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    vehicles.set_spawn_type(vehicle, 7);
    vehicles.set_turret_policies([(vehicle, gun)].into());
    let configured = said(&engine, on);
    assert_eq!(configured["v212_bot_escorts"], "on");
    assert_eq!(configured["vehicle_guns_unusable"], Value::Null);
}

#[test]
fn the_survey_drives_each_named_route_once() {
    use crate::headless_sim::DriveRoutes;
    let (mut engine, vehicle, _) = world();
    let named = |name: &str| DriveRoutes::Named(vec![name.into()]);
    let none = engine.survey_routes(&DriveRoutes::All, at(T0), 1);
    assert!(none.unwrap_err().contains("no vehicle routes"));
    let mut routes = vec![
        prepared_road("clear", vehicle, json!("aside")),
        prepared_road("gated", vehicle, json!({"objective":7})),
    ];
    routes[1]["needs"] = json!([{"objective":GATE,"destroyed":true}]);
    engine.vehicle_routes = Some(Arc::new(document(routes)));
    let unknown = engine.survey_routes(&named("other"), at(T0), 1);
    assert!(unknown.unwrap_err().contains("other"));
    // The catalog's vehicle faces +z; the road goes along +x.
    objective(&mut engine, replication::ObjectiveState::Deactivated);
    structures(
        &mut engine,
        1,
        vec![("objective-5-1-0", 150., 150.5), ("hulk-9", 180., 180.5)],
    );
    let (before, bots) = (
        engine.ground_runtime.clone(),
        engine.bots_aboard(vehicle).count(),
    );

    engine.survey_routes(&named("gated"), at(T0), 1).unwrap();
    let rows = records(&engine, "sim_route_survey");
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(
        (&row["route"], &row["arrived"]),
        (&json!("gated"), &json!(true))
    );
    let number = |key: &str| row[key].as_f64().unwrap();
    assert!((14. ..=30.).contains(&number("seconds")), "{row}");
    assert!((0.4..=0.5).contains(&number("longest_step_m")), "{row}");
    assert!(number("largest_wheel_gap_m") < 0.05, "{row}");
    assert!(number("steepest_pitch_deg") < 0.5 && number("steepest_roll_deg") < 0.5);
    // Its own gate is no obstacle, the hulk is: at both heights.
    let crossings = row["crossings"].as_array().unwrap();
    assert_eq!(crossings.len(), 2, "{row}");
    for crossing in crossings {
        assert_eq!(crossing["what"], "hulk-9");
        let from = crossing["from_m"].as_f64().unwrap();
        assert!((from - (80. - HALF[1])).abs() < 0.5, "{row}");
    }

    engine.survey_routes(&DriveRoutes::All, at(T0), 1).unwrap();
    let names: Vec<_> = records(&engine, "sim_route_survey")
        .iter()
        .map(|row| row["route"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["gated", "clear", "gated"]);
    assert_eq!(engine.ground_runtime, before);
    assert_eq!(engine.bots_aboard(vehicle).count(), bots);
}

/// Routes with one road of `vehicle` along the straight line.
fn prepared(name: &str, vehicle: u16, goal: Value) -> crate::vehicle_routes::Routes {
    document(vec![prepared_road(name, vehicle, goal)])
}

fn document(roads: Vec<Value>) -> crate::vehicle_routes::Routes {
    use crate::vehicle_routes::{Routes, tests as files};
    Routes::from_json(&files::document(files::MAP, roads).to_string()).unwrap()
}

fn prepared_road(name: &str, vehicle: u16, goal: Value) -> Value {
    let escorts = goal.get("delivery").is_some();
    let kind = if escorts { "escort" } else { "apc" };
    let mut road = crate::vehicle_routes::tests::road(name, vehicle, goal, 0);
    road["kind"] = json!(kind);
    let points: Vec<_> = route(vehicle, Goal::Aside, &[]).points.to_vec();
    road["points"] = json!(points);
    road["half_extents"] = json!(HALF);
    road
}

/// The requests of a test world's placement file.
mod requests {
    use super::*;
    use crate::dev_placement::{Request, parse, tests as files};

    fn watched(escorts: bool) -> (Engine<Vec<u8>>, u16, u16, std::path::PathBuf) {
        let (mut engine, vehicle, bot) = world();
        let crews = if escorts { "escorts" } else { "" };
        engine.v212 = Some(protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            protocol_v212::live::LiveConfig::default()
                .with_vehicles(Some("emplacement,turret,ground"), None, None)
                .unwrap()
                .with_bot_crews(Some(crews))
                .unwrap(),
        ));
        engine.vehicle_routes = Some(Arc::new(prepared("road", vehicle, json!("aside"))));
        let path = files::request_path("drive");
        (
            engine.with_dev_placement_file(path.clone()),
            vehicle,
            bot,
            path,
        )
    }

    /// Write one request and run a tick; what became of it.
    fn request(
        engine: &mut Engine<Vec<u8>>,
        path: &std::path::Path,
        drive: Value,
        ms: u64,
    ) -> Value {
        files::write(path, &json!({"id":format!("r{ms}"),"drive":drive}));
        engine.tick_dev_placement(at(ms), 1).unwrap();
        step(engine, ms);
        records(engine, "dev_placement").pop().unwrap()
    }

    #[test]
    fn drive_requests_parse_and_refuse_bad_combinations() {
        let one = |text: &str| parse(text).unwrap().remove(0);
        let parsed: Request =
            one(r#"{"id":"d","drive":{"vehicle":4,"route":"road","bot":9,"open_road":true}}"#)
                .unwrap();
        let drive = parsed.drive.unwrap();
        assert_eq!((drive.vehicle, drive.bot), (4, Some(9)));
        assert_eq!(drive.route.as_deref(), Some("road"));
        assert!(drive.open_road && !drive.stop);
        assert!(one(r#"{"id":"d","drive":{"vehicle":4,"stop":true}}"#).is_ok());
        for (text, reason) in [
            (
                r#"{"id":"d","player":1,"drive":{"vehicle":4}}"#,
                "drive_takes_nothing_else",
            ),
            (
                r#"{"id":"d","position":[1,2,3],"drive":{"vehicle":4}}"#,
                "drive_takes_nothing_else",
            ),
            (
                r#"{"id":"d","bot":{"index":4},"drive":{"vehicle":4}}"#,
                "drive_takes_nothing_else",
            ),
            (
                r#"{"id":"d","drive":{"vehicle":4,"stop":true,"bot":1}}"#,
                "stop_takes_nothing_else",
            ),
            (
                r#"{"id":"d","drive":{"vehicle":4,"stop":true,"open_road":true}}"#,
                "stop_takes_nothing_else",
            ),
        ] {
            assert_eq!(one(text), Err((Some("d".into()), reason.into())));
        }
        for text in [
            r#"{"id":"d","drive":{}}"#,
            r#"{"id":"d","drive":{"vehicle":4,"fast":true}}"#,
        ] {
            assert!(one(text).unwrap_err().1.starts_with("request_invalid"));
        }
    }

    #[test]
    fn a_request_takes_the_nearest_free_bot_and_stop_lets_it_out() {
        let (mut engine, vehicle, bot, path) = watched(true);
        // Nearer, but one is dead, one busy and one of the other side.
        let [dead, busy, other, near] = [1, 1, 17, 2].map(|squad| {
            let index = another_bot(&mut engine, bot, squad);
            stand(&mut engine, index, [102., FLOOR, 97.]);
            index
        });
        let bots = &mut engine.bot_registry.bots;
        bots.get_mut(&dead).unwrap().health = 0;
        bots.get_mut(&busy).unwrap().task.operator = true;
        assert_ne!(other, near);
        let row = request(&mut engine, &path, json!({"vehicle":vehicle}), T0);
        assert_eq!(row["outcome"], "applied", "{row}");
        assert_eq!(row["object_index"], json!(near));
        assert_eq!(row["route"], "road");
        assert_eq!(bot_seat(&engine, near), Some((WHEEL, WHEEL)));
        assert_eq!(states(&engine), ["started"]);
        drive(&mut engine, T0, T0 + 2000, |_, _| {});
        assert!(x(&engine, vehicle) > START + 2.);

        let again = request(
            &mut engine,
            &path,
            json!({"vehicle":vehicle,"bot":bot}),
            T0 + 2050,
        );
        assert_eq!(again["reason"], "vehicle_already_driven");
        let stop = json!({"vehicle":vehicle,"stop":true});
        let row = request(&mut engine, &path, stop.clone(), T0 + 2100);
        assert_eq!(row["outcome"], "applied");
        assert_eq!(states(&engine).pop().unwrap(), "ended stopped");
        assert_eq!(bot_seat(&engine, near), None);
        let row = request(&mut engine, &path, stop, T0 + 2150);
        assert_eq!(row["reason"], "vehicle_not_driven");
        // It drives on from where it was left, with the bot asked for.
        let on = json!({"vehicle":vehicle,"route":"road","bot":bot});
        let row = request(&mut engine, &path, on, T0 + 2200);
        assert_eq!(row["outcome"], "applied", "{row}");
        assert_eq!(bot_seat(&engine, bot), Some((WHEEL, WHEEL)));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn every_other_request_is_refused_with_its_reason() {
        let (mut engine, vehicle, bot, path) = watched(true);
        let elsewhere = another_bot(&mut engine, bot, 1);
        let lie = engine.bot_registry.bots.get_mut(&elsewhere).unwrap();
        lie.health = 0;
        let mut now = T0;
        let mut refuse = |engine: &mut Engine<Vec<u8>>, drive: Value| {
            now += 50;
            let row = request(engine, &path, drive, now);
            assert_eq!(row["outcome"], "refused", "{row}");
            assert!(records(engine, "bot_drive").is_empty());
            row["reason"].as_str().unwrap().to_owned()
        };
        for (drive, reason) in [
            (json!({"vehicle":99}), "vehicle_not_found"),
            (json!({"vehicle":vehicle,"route":"none"}), "route_not_found"),
            (json!({"vehicle":vehicle,"bot":999}), "bot_not_found"),
            (json!({"vehicle":vehicle,"bot":elsewhere}), "bot_not_alive"),
            (json!({"vehicle":vehicle,"stop":true}), "vehicle_not_driven"),
        ] {
            assert_eq!(refuse(&mut engine, drive.clone()), reason, "{drive}");
        }
        let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
        held.dev_held = true;
        let one = json!({"vehicle":vehicle,"bot":bot});
        assert_eq!(refuse(&mut engine, one), "bot_busy");
        let any = json!({"vehicle":vehicle});
        assert_eq!(refuse(&mut engine, any.clone()), "no_free_bot");
        engine.bot_registry.bots.get_mut(&bot).unwrap().dev_held = false;
        engine.active.as_mut().unwrap().ground_seat = Some(in_seat(vehicle, WHEEL));
        assert_eq!(refuse(&mut engine, any.clone()), "vehicle_has_a_driver");
        engine.active.as_mut().unwrap().ground_seat = None;
        engine.vehicle_routes = Some(Arc::new(prepared("road", 9, json!("aside"))));
        assert_eq!(refuse(&mut engine, any.clone()), "vehicle_without_route");
        let named = json!({"vehicle":vehicle,"route":"road"});
        assert_eq!(refuse(&mut engine, named), "route_of_another_vehicle");
        engine.vehicle_routes = None;
        assert_eq!(refuse(&mut engine, any), "no_vehicle_routes");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn open_road_destroys_the_gates_that_still_stand() {
        use crate::acquisition_structural::connected_tests as structures;
        let (mut engine, vehicle, _, path) = watched(true);
        let mut road = prepared_road("road", vehicle, json!({"objective":7}));
        // The bridge must stand, so it is left alone.
        road["needs"] = json!([{"objective":GATE,"destroyed":false},
            {"objective":structures::INDEX,"destroyed":true}]);
        engine.vehicle_routes = Some(Arc::new(document(vec![road])));
        let open = json!({"vehicle":vehicle,"open_road":true});
        let row = request(&mut engine, &path, open.clone(), T0);
        assert_eq!(row["reason"], "acquisition_structural_unavailable");
        assert_eq!(engine.bots_aboard(vehicle).count(), 0);

        let mut world = structures::fixture();
        let state = |engine: &Engine<Vec<u8>>| {
            let objectives = engine.objective_world.as_ref().unwrap();
            objectives.state(structures::INDEX).unwrap()
        };
        assert_ne!(state(&world), replication::ObjectiveState::Completed);
        engine.acquisition_gameplay = world.acquisition_gameplay.take();
        let row = request(&mut engine, &path, open, T0 + 50);
        assert_eq!(row["outcome"], "applied", "{row}");
        assert_eq!(row["opens"], json!([structures::INDEX]));
        // The next objective tick of its own world carries it out.
        world.acquisition_gameplay = engine.acquisition_gameplay.take();
        for tick in 1..=3 {
            world
                .tick_acquisition_objectives(at(T0 + 50 * tick), 1)
                .unwrap();
        }
        assert_eq!(state(&world), replication::ObjectiveState::Completed);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn unset_the_tick_does_no_work_and_the_request_is_refused() {
        let (mut engine, vehicle, bot, path) = watched(false);
        let row = request(&mut engine, &path, json!({"vehicle":vehicle}), T0);
        assert_eq!(row["reason"], "bot_crews_off");
        assert_eq!(bot_seat(&engine, bot), None);
        assert!(engine.bot_vehicles.idle());
        let before = (engine.ground_runtime.clone(), engine.writer.len());
        drive(&mut engine, T0, T0 + 1000, |_, _| {});
        assert_eq!((engine.ground_runtime.clone(), engine.writer.len()), before);
        assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
