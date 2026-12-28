//! SYNTHETIC crews: bots of the attackers man the Escort of a completed capture
//! on the straight road of the trips' tests, with an invented trigger box at
//! its end.
use super::*;
use crate::{
    bot_vehicles::crews::{CREW_REACH_M, Duty},
    vehicle_driving::CREEP_MPS,
};

#[path = "bot_vehicles_apcs_tests.rs"]
mod apcs;
#[path = "bot_vehicles_aside_tests.rs"]
mod aside;
#[path = "bot_vehicles_blocked_tests.rs"]
mod blocked;
#[path = "bot_both_crews_tests.rs"]
mod both_crews;

/// The Escort of the first capture, and the one of the second platoon's.
const ESCORT: u16 = 4;
const OTHER: u16 = 6;
/// A vehicle without a capture: it stands for an APC.
const APC: u16 = 5;
const GUN: u8 = 1;
/// The capture is complete by then.
const START_MS: u64 = 4000;
/// Where the second Escort stands and drives.
const OTHER_Z: f32 = 120.;
type World = Engine<Vec<u8>>;

/// The captured Escort at the start of its road, with room for six, and `bots`
/// as (squad, x, z) on foot. The player is far away.
fn camp(bots: &[(u16, f32, f32)]) -> (World, Vec<u16>) {
    let mut engine = delivery_fixture_with_container(false);
    engine.active.as_mut().unwrap().ground_seat = None;
    crate::ground_turrets::tests::opt_in(&mut engine, ESCORT);
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    for vehicle in vehicles.creations_mut() {
        vehicle.passenger_seats = (2..8).collect();
        vehicle.maximum_occupancy = Some(6);
    }
    engine.v212 = Some(dialect("escorts"));
    let rules = vehicle_collision::scene(2, 400);
    engine.vehicle_collision_rules = rules.vehicle_collision_rules;
    engine.item_catalog = rules.item_catalog;
    lay_out(&mut engine, ESCORT);
    let first = crate::character_seats::tests::add_bot(&mut engine, 1, 1);
    let known = engine.bot_registry.bots.get_mut(&first).unwrap();
    known.target.object_index = first;
    let bots: Vec<_> = bots
        .iter()
        .enumerate()
        .map(|(n, &(squad, x, z))| {
            let bot = match n {
                0 => first,
                _ => another_bot(&mut engine, first, squad),
            };
            let target = &mut engine.bot_registry.bots.get_mut(&bot).unwrap().target;
            target.squad = replication::SquadAddress::from_index(squad).unwrap();
            stand(&mut engine, bot, [x, FLOOR, z]);
            bot
        })
        .collect();
    if bots.is_empty() {
        engine.bot_registry.bots.clear();
    }
    populate(&mut engine);
    let runtime = engine.acquisition_gameplay.as_mut().unwrap();
    let setup = Arc::get_mut(&mut runtime.setup).unwrap();
    for (n, z) in [(0, LINE_Z), (2, OTHER_Z)] {
        let arrival = setup.controller.chains()[n].arrival_token;
        let trigger = setup.arrival_triggers.get_mut(&arrival).unwrap();
        trigger.centre = [225., 3., z];
    }
    let road = to_delivery(&engine, ESCORT, 0);
    roads(&mut engine, vec![road]);
    engine.writer.clear();
    (engine, bots)
}

/// Stand a bot where it can walk: a body that touches the floor is stuck in it.
fn stand(engine: &mut World, bot: u16, [x, y, z]: [f32; 3]) {
    super::stand(engine, bot, [x, y + 0.01, z]);
}

/// Bots are neither added nor retired: they and the player are all there are.
fn populate(engine: &mut World) {
    let total = engine.bot_registry.bots.len() + 1;
    bot_registry::identity_tests::adopt_population(engine, total);
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.regional_team = Some(0);
    let slot = config.slots[0].clone();
    config.slots.resize(total, slot);
}

fn dialect(crews: &str) -> protocol_v212::live::Dialect {
    protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap()
            .with_bot_crews(Some(crews))
            .unwrap(),
    )
}

fn arrival(engine: &World, escort: u16) -> u32 {
    let setup = &engine.acquisition_gameplay.as_ref().unwrap().setup;
    setup.controller.chains()[usize::from(escort - ESCORT)].arrival_token
}

/// The straight road of `escort` to its delivery.
fn to_delivery(engine: &World, escort: u16, alternative: u8) -> Value {
    let goal = json!({"delivery":arrival(engine, escort)});
    let mut road = prepared_road(&format!("road-{escort}-{alternative}"), escort, goal);
    road["alternative"] = json!(alternative);
    road
}

fn roads(engine: &mut World, roads: Vec<Value>) {
    engine.vehicle_routes = Some(Arc::new(document(roads)));
}

/// What is ticked with the vehicles, every 50 ms from after `from` to `to`.
fn run(engine: &mut World, from: u64, to: u64, mut look: impl FnMut(&mut World, u64)) {
    for ms in (from + 50..=to).step_by(50) {
        engine.active.as_mut().unwrap().last_event = at(ms);
        step(engine, ms);
        clear(engine);
        look(engine, ms);
    }
}

/// [`run`] until `done`; when that was.
fn until(engine: &mut World, from: u64, within: u64, done: impl Fn(&World) -> bool) -> u64 {
    let mut met = None;
    for ms in (from + 50..=from + within).step_by(50) {
        run(engine, ms - 50, ms, |_, _| {});
        if done(engine) {
            met = Some(ms);
            break;
        }
    }
    met.unwrap_or_else(|| panic!("never; {:#?}", rows(engine)))
}

fn rows(engine: &World) -> Vec<String> {
    let mut rows = Vec::new();
    for line in String::from_utf8_lossy(&engine.writer).lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        match row["op"].as_str() {
            Some("bot_vehicle_crew") => rows.push(line.to_owned()),
            Some("bot_drive" | "bot_seat" | "bot_road_breach") => rows.push(line.to_owned()),
            _ => {}
        }
    }
    rows
}

/// The crew events of this kind, with their bots.
fn events(engine: &World, event: &str) -> Vec<Value> {
    let mut rows = records(engine, "bot_vehicle_crew");
    rows.retain(|row| row["event"] == event);
    rows
}

/// The seats bots hold in `vehicle`, lowest first.
fn seats(engine: &World, vehicle: u16) -> Vec<(u8, u16)> {
    let aboard = engine.bots_aboard(vehicle);
    let mut seats: Vec<_> = aboard.map(|(bot, seat)| (seat.seat, bot)).collect();
    seats.sort();
    seats
}

fn full(vehicle: u16) -> impl Fn(&World) -> bool {
    move |engine| engine.bots_aboard(vehicle).count() == 4
}

fn drives(vehicle: u16) -> impl Fn(&World) -> bool {
    move |engine| engine.bot_vehicles.trips.contains_key(&vehicle)
}

fn walkers(engine: &World) -> Vec<u16> {
    let bots = engine.bot_registry.bots.iter();
    bots.filter(|(_, bot)| bot.crew_walk)
        .map(|(&index, _)| index)
        .collect()
}

/// How far from the hull of a vehicle a bot stands.
fn off_the_hull(engine: &World, bot: u16, vehicle: u16) -> f64 {
    let at = feet(engine, bot);
    let hull = road::outline_of(pose(engine, vehicle), HALF);
    gap(&hull, [at.x.into(), at.z.into()])
}

/// Four bots of three squads right beside the Escort.
const BESIDE: [(u16, f32, f32); 4] = [
    (1, 100., 102.5),
    (1, 98., 102.5),
    (2, 100., 97.5),
    (3, 98., 97.5),
];

/// A full crew that has just set off, and the time.
fn under_way() -> (World, Vec<u16>, u64) {
    let (mut engine, bots) = camp(&BESIDE);
    let now = until(&mut engine, START_MS, 5000, drives(ESCORT));
    assert!(full(ESCORT)(&engine), "{:#?}", rows(&engine));
    (engine, bots, now)
}

/// The same at full speed.
fn at_speed() -> (World, Vec<u16>, u64) {
    let (mut engine, bots, now) = under_way();
    let now = until(&mut engine, now, 6000, |engine| speed(engine, ESCORT) > 8.9);
    (engine, bots, now)
}

/// The world's own walking floor, for bots to walk on.
fn walkable(engine: World) -> World {
    walkable_on(engine, &[41., 259.], &[71., 129.], &[])
}

/// The same made of rectangles between these lines, without some of them.
fn walkable_on(engine: World, xs: &[f64], zs: &[f64], without: &[(usize, usize)]) -> World {
    let floor: Vec<_> = zs
        .iter()
        .flat_map(|z| xs.iter().map(|x| [*x, f64::from(FLOOR), *z]))
        .collect();
    let row = xs.len();
    let triangles: Vec<_> = (0..zs.len() - 1)
        .flat_map(|z| (0..row - 1).map(move |x| (x, z)))
        .filter(|at| !without.contains(at))
        .flat_map(|(x, z)| {
            let [a, b] = [z * row + x, (z + 1) * row + x];
            [[a, b + 1, a + 1], [a, b, b + 1]].map(|corners| corners.map(|n| n as u32))
        })
        .collect();
    let world = engine.collision_world.as_ref().unwrap();
    let artifact = navmesh::bake(navmesh::BakeInput {
        format: "mag_navmesh_bake_input_v1".into(),
        map_name: engine.map_name().into(),
        world_sha256: world.source_sha256().into(),
        geometry_sha256: crate::bot_armed_objectives::tests::geometry_hash(&floor, &triangles),
        bounds: navmesh::Bounds {
            min: [40., 0., 70.],
            max: [260., 6., 130.],
        },
        physics_regions: world.metadata().physics_regions.clone(),
        vertices: floor.iter().map(|p| p.map(|x| x as f32)).collect(),
        triangles,
    })
    .unwrap();
    let mesh = navmesh::NavMesh::load(artifact, world.source_sha256(), engine.map_name()).unwrap();
    engine.with_navmesh_world(mesh)
}

#[test]
fn a_walk_is_planned_up_to_the_limit_and_refused_beyond_it() {
    // A cut across the floor makes the bot walk round its end.
    let plan = |end: f64, longest: f64| {
        let (engine, bots) = camp(&[(1, 85., 85.)]);
        let engine = walkable_on(
            engine,
            &[41., end, 259.],
            &[71., 100., 104., 129.],
            &[(0, 1)],
        );
        let to = CharacterPosition {
            x: 85.,
            y: FLOOR,
            z: 120.,
        };
        let walk = engine.plan_bot_walk(bots[0], to, longest, at(START_MS));
        walk.map(|(target, long)| (target.registry_route().unwrap().waypoints.clone(), long))
    };
    let (way, long) = plan(155., 1000.).unwrap();
    assert!((140. ..150.).contains(&long), "{long}");
    for limit in [CREW_REACH_M, long] {
        assert_eq!(plan(155., limit), Ok((way.clone(), long)));
    }
    assert!(plan(155., long - 0.01).is_err());
    let (_, long) = plan(165., 1000.).unwrap();
    assert!((150. ..170.).contains(&long), "{long}");
    assert_eq!(plan(165., CREW_REACH_M), Err(navmesh::TOO_LONG));
}

#[test]
fn a_capture_calls_a_crew_that_drives_and_delivers() {
    let bots = [
        (1, 85., 85.),
        (1, 85., 88.),
        (2, 85., 110.),
        (2, 80., 110.),
        (3, 75., 100.),
    ];
    let (engine, _) = camp(&bots);
    let mut engine = walkable(engine);
    let before = engine.acquisition_round.as_ref().unwrap().points();
    let mut walked = 0;
    let mut now = START_MS;
    let mut wheel_at = None;
    loop {
        now += 50;
        assert!(now < START_MS + 60_000, "{:#?}", rows(&engine));
        engine.active.as_mut().unwrap().last_event = at(now);
        step(&mut engine, now);
        engine.tick_bots(at(now), 1).unwrap();
        engine.tick_acquisition_objectives(at(now), 1).unwrap();
        clear(&mut engine);
        walked = walked.max(walkers(&engine).len());
        if wheel_at.is_none() && engine.bots_aboard(ESCORT).next().is_some() {
            wheel_at = Some(now);
            assert_eq!(seats(&engine, ESCORT)[0].0, WHEEL);
        }
        let runtime = engine.ground_runtime.as_ref().unwrap();
        if runtime.get(ESCORT).unwrap().state == 8 {
            break;
        }
    }
    assert_eq!(walked, 4);
    let started = &records(&engine, "bot_drive")[0];
    assert_eq!(started["why"], "crew");
    assert_eq!(events(&engine, "called").len(), 1);
    assert_eq!(events(&engine, "boarded").len(), 4);
    let points = engine.acquisition_round.as_ref().unwrap().points();
    assert_eq!(points, [before[0], before[1] - 600]);
    run(&mut engine, now, now + 1000, |_, _| {});
    assert_eq!(engine.bots_aboard(ESCORT).count(), 0);
    assert!(walkers(&engine).is_empty());
    assert!(engine.bot_vehicles.idle(), "{:#?}", rows(&engine));
    assert_eq!(states(&engine).last().unwrap(), "ended delivered");
}

#[test]
fn it_waits_for_players_nearby_for_20_s_and_no_longer() {
    for (metres, waits) in [(25., true), (35., false)] {
        let (mut engine, _) = camp(&BESIDE);
        walk_to(&mut engine, [START - metres, FLOOR, LINE_Z], START_MS);
        clear(&mut engine);
        let left = |engine: &World, now| engine.left_to_players(ESCORT, at(now));
        let boards = |engine: &World| engine.bots_aboard(ESCORT).next().is_some();
        let first = until(&mut engine, START_MS, 22_000, boards);
        let since = first - START_MS;
        if waits {
            assert!((20_000..20_500).contains(&since), "{since}");
        } else {
            assert!(since <= 500, "{since}");
        }
        assert_eq!(left(&engine, first), None);
        // The player is still there. That is no second 20 s.
        let off = until(&mut engine, first, 5000, drives(ESCORT));
        assert_eq!(left(&engine, off), None);
        run(&mut engine, off, off + 3000, |_, _| {});
        assert!(x(&engine, ESCORT) > START + 3.);
    }
}

#[test]
fn the_crew_comes_from_squads_without_a_players_order_first() {
    // Those of squad 1 are the nearest; its leader is a player with an order.
    let bots = [
        (1, 100., 102.5),
        (1, 98., 102.5),
        (2, 100., 97.5),
        (3, 100., 110.),
        (3, 60., 100.),
    ];
    let (engine, bots) = camp(&bots);
    let mut engine = walkable(engine);
    let orders = &mut engine.bot_registry.director.squad_orders;
    orders.ordered.insert(1);
    orders.current.insert(1, Some(GATE));
    run(&mut engine, START_MS, START_MS + 1100, |_, _| {});
    let mut sent: Vec<_> = events(&engine, "assigned")
        .iter()
        .map(|row| row["object_index"].as_u64().unwrap() as u16)
        .collect();
    assert_eq!(sent, [bots[2], bots[3], bots[4], bots[0]]);
    sent.sort();
    // The order was there before it was sent, so it doesn't call it away.
    assert!(events(&engine, "released").is_empty());
    // One who is alone at its squad's objective stays there.
    for squad in [2, 3] {
        let (mut engine, bots) = camp(&[(2, 100., 97.5), (3, 98., 97.5)]);
        objectives(
            &mut engine,
            &[(GATE, 100.)],
            replication::ObjectiveState::Deactivated,
        );
        let orders = &mut engine.bot_registry.director.squad_orders;
        orders.current.insert(squad, Some(GATE));
        run(&mut engine, START_MS, START_MS + 1000, |_, _| {});
        let other = bots[usize::from(squad == 2)];
        assert_eq!(seats(&engine, ESCORT), [(WHEEL, other)]);
    }
}

/// The second platoon's Escort is captured too.
fn capture_other(engine: &mut World) {
    let runtime = engine.acquisition_gameplay.as_ref().unwrap();
    let capture = runtime.setup.controller.chains()[2].capture_token;
    // Whoever captures it must stay there.
    walk_to(engine, [100., 3., 100.], START_MS);
    let outcome = engine.objective_world.as_mut().unwrap().interact(
        protocol::ObjectiveInteraction {
            kind: protocol::ObjectiveInteractionKind::Activate,
            target_object_id: 0x0c80_0000 | capture,
            actor_index: 0,
            trigger_index: 0,
        },
        objective_control::ObjectiveActor {
            player: 0,
            team: 0,
            generation: 1,
            position: position([100., 3., 100.]),
        },
        at(START_MS),
    );
    assert!(outcome.accepted, "{}", outcome.reason);
    let done = at(START_MS + 3100);
    engine.tick_acquisition_objectives(done, 1).unwrap();
    walk_to(engine, AWAY, START_MS + 3100);
    engine.tick_acquisition_ground_registration(1).unwrap();
    let runtime = engine.acquisition_gameplay.as_ref().unwrap();
    let chain = &runtime.setup.controller.chains()[2];
    let ground = engine.ground_runtime.as_ref().unwrap();
    let linked = acquisition_delivery::linked_escort(runtime, ground, chain);
    assert_eq!(linked.unwrap().unwrap().index, OTHER);
    put_vehicle(
        engine,
        OTHER,
        [START, 3., OTHER_Z],
        turned([0., 1., 0.], 90.),
    );
    let mut road = to_delivery(engine, OTHER, 0);
    for point in road["points"].as_array_mut().unwrap() {
        point[2] = json!(OTHER_Z);
    }
    let own = to_delivery(engine, ESCORT, 0);
    roads(engine, vec![own, road]);
    engine.writer.clear();
}

#[test]
fn two_escorts_never_share_a_bot_and_two_crews_never_share_an_escort() {
    let bots = [1, 1, 2, 2, 3, 3].map(|squad| (squad, 100., 109.));
    let (engine, _) = camp(&bots);
    let mut engine = walkable(engine);
    capture_other(&mut engine);
    let start = START_MS + 4000;
    run(&mut engine, start, start + 3000, |engine, _| {
        let crews = &engine.bot_vehicles.crews;
        let mut held: Vec<_> = crews
            .values()
            .flat_map(|crew| crew.places.iter().filter_map(|place| place.crew))
            .collect();
        let all = held.len();
        held.sort();
        held.dedup();
        assert_eq!(held.len(), all);
        assert!(all <= 6);
    });
    let crews = &engine.bot_vehicles.crews;
    assert_eq!(crews.keys().copied().collect::<Vec<_>>(), [ESCORT, OTHER]);
    // Filled in the vehicles' order: the first has its four.
    let held = |vehicle: u16| {
        let places = crews[&vehicle].places.iter();
        places.filter(|place| place.crew.is_some()).count()
    };
    assert_eq!([held(ESCORT), held(OTHER)], [4, 2]);
    assert_eq!(events(&engine, "called").len(), 2);
}

#[test]
fn an_escort_nobody_finds_a_way_to_does_not_keep_the_other_from_its_crew() {
    // As the crow flies those of squad 3 are the nearest to the first Escort,
    // but they would have to walk round the far end of a gap. There are more of
    // them than it asks in the time after which it asks one again.
    let far = (0..24).map(|n| (3, 88. + n as f32, 85.));
    // This vehicle has no gun.
    let near = [(1, 85., 125.), (2, 87., 125.), (2, 89., 125.)];
    let (engine, bots) = camp(&near.into_iter().chain(far).collect::<Vec<_>>());
    let lines = [[41., 240., 259.].as_slice(), &[71., 90., 92., 129.]];
    let mut engine = walkable_on(engine, lines[0], lines[1], &[(0, 1)]);
    capture_other(&mut engine);
    let start = START_MS + 4000;
    run(&mut engine, start, start + 5000, |_, _| {});
    let crew = &engine.bot_vehicles.crews[&OTHER];
    let mut sent: Vec<_> = crew.places.iter().filter_map(|place| place.crew).collect();
    sent.sort();
    let sent: Vec<_> = sent.iter().map(|crew| crew.bot).collect();
    assert_eq!(sent, bots[..3]);
}

#[test]
fn a_dead_driver_is_replaced_by_a_passenger_without_the_vehicle_rolling_on() {
    let (mut engine, _, now) = at_speed();
    let before = seats(&engine, ESCORT);
    let [(WHEEL, driver), (GUN, gunner), (_, passenger), _] = before[..] else {
        panic!("{before:?}")
    };
    engine.bot_registry.bots.get_mut(&driver).unwrap().health = 0;
    engine.vacate_bot_seat(driver);
    let from = x(&engine, ESCORT);
    let stopped = until(&mut engine, now, 4000, |engine| !drives(ESCORT)(engine));
    let rolled = x(&engine, ESCORT) - from;
    // From 9 m/s at 4 m/s².
    assert!((8. ..12.).contains(&rolled), "{rolled}");
    run(&mut engine, stopped, stopped + 950, |engine, _| {
        assert_eq!(x(engine, ESCORT), from + rolled);
    });
    let took = until(&mut engine, stopped + 950, 1000, |engine| {
        engine.bot_driver(ESCORT).is_some()
    });
    let after = seats(&engine, ESCORT);
    assert_eq!(after[..2], [(WHEEL, passenger), (GUN, gunner)]);
    // One place stays empty: nobody is left to fill it.
    let off = until(&mut engine, took, 16_000, drives(ESCORT));
    run(&mut engine, off, off + 3000, |_, _| {});
    assert!(x(&engine, ESCORT) > from + rolled + 5.);
}

#[test]
fn a_driver_replaced_by_a_joining_player_or_called_by_its_leader_hands_over() {
    for case in ["retired", "ordered"] {
        let (mut engine, bots, now) = at_speed();
        let before = seats(&engine, ESCORT);
        let driver = before[0].1;
        if case == "retired" {
            engine.bot_registry.bots.remove(&driver);
        } else {
            // Its squad's other bot is aboard as well, and goes too.
            let squad = engine.bot_registry.bots[&driver].target.squad.squad_index();
            assert_eq!(squad, 1);
            assert!(bots.contains(&driver));
            let orders = &mut engine.bot_registry.director.squad_orders;
            orders.ordered.insert(squad);
            orders.current.insert(squad, Some(GATE));
        }
        let stopped = until(&mut engine, now, 4000, |engine| !drives(ESCORT)(engine));
        run(&mut engine, stopped, stopped + 2000, |engine, _| {
            let wheel = engine.bot_driver(ESCORT);
            assert!(wheel.is_none_or(|crew| crew.bot != driver));
        });
        let after = seats(&engine, ESCORT);
        assert_eq!(after[0].0, WHEEL, "{case}: {after:?}");
        if case == "ordered" {
            // It got out on foot, once the vehicle stood, and is free.
            let known = &engine.bot_registry.bots[&driver];
            assert!(known.health > 0 && known.seat.is_none() && !known.crew_walk);
            assert_eq!(after.len(), 2);
            let left = records(&engine, "bot_seat");
            let reason = |row: &&Value| row["reason"] == "squad_order";
            assert_eq!(left.iter().filter(reason).count(), 2);
        }
        let off = until(&mut engine, stopped + 2000, 16_000, drives(ESCORT));
        assert!(off > stopped);
    }
}

/// Objectives in this state beside the road at `x`, which must be destroyed.
fn objectives(engine: &mut World, places: &[(u16, f64)], state: replication::ObjectiveState) {
    let places = places.iter().map(|&(index, x)| (index, x, state));
    objectives_in(engine, places.collect());
}

fn objectives_in(engine: &mut World, places: Vec<(u16, f64, replication::ObjectiveState)>) {
    let objects: Vec<_> = places
        .into_iter()
        .map(|(index, x, state)| {
            json!({"token":format!("0x{index:08x}"),"object_index":index,"initial_state":state as u8,
                "interaction":{"owner_team":1,"activate_ms":100,"complete_ms":20_000,
                    "deactivate_ms":100,"can_deactivate":true,"position":[x,2.,LINE_Z],
                    "trigger_count":1,"maximum_distance_m":3.,
                    "distance_policy":"development_point_distance"}})
        })
        .collect();
    let catalog: objective_catalog::ObjectiveCatalog = serde_json::from_value(json!({
        "schema_version":1,"format":"mag_retail_objective_catalog",
        "application_id":20231,"protocol":protocol::ProtocolInfo::RETAIL_PROTOCOL,
        "game_type":1,"map_name":engine.map_name(),"entity_family":12,"network_type":12,
        "source":{"authored_catalog_sha256":"0".repeat(64),
            "binding_capture_sha256":"1".repeat(64),"startup_proof_sha256":"2".repeat(64),
            "source_image_sha256":"3".repeat(64),
            "capture_qualification":"bounded_concurrent_token_slot_capture"},
        "objects":objects,"squads":[]}))
    .unwrap();
    engine.objective_world = Some(objective_control::ObjectiveWorld::new(&catalog));
    engine.objective_catalog = Some(catalog);
}

/// The gate of objective [`GATE`] across the road at `x` stands, or doesn't.
fn gate(engine: &mut World, revision: u32, x: f64, stands: bool) {
    let state = if stands {
        replication::ObjectiveState::Deactivated
    } else {
        replication::ObjectiveState::Completed
    };
    objectives(engine, &[(GATE, x)], state);
    let wall = stands.then_some(("objective-5-1-0", x, x + 0.5));
    structures(engine, revision, wall.into_iter().collect());
}

fn needing(mut road: Value, objectives: &[u16]) -> Value {
    let needs = objectives.iter();
    let needs: Vec<_> = needs
        .map(|objective| json!({"objective":objective,"destroyed":true}))
        .collect();
    road["needs"] = json!(needs);
    road
}

/// What the breach jobs are asked to open, by vehicle.
fn jobs(engine: &World) -> Vec<(u16, Vec<u16>)> {
    engine.bot_registry.director.breach.jobs.asked()
}

#[test]
fn it_waits_while_a_need_stands_and_a_repaired_one_opens_the_job_again() {
    let (mut engine, _) = camp(&BESIDE);
    gate(&mut engine, 1, 190., true);
    let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    roads(&mut engine, vec![road]);
    let now = until(&mut engine, START_MS, 5000, full(ESCORT));
    run(&mut engine, now, now + 30_000, |engine, _| {
        assert_eq!(x(engine, ESCORT), START);
        assert_eq!(jobs(engine), [(ESCORT, vec![GATE])]);
    });
    gate(&mut engine, 2, 190., false);
    let off = until(&mut engine, now + 30_000, 1000, drives(ESCORT));
    assert!(jobs(&engine).is_empty());
    let now = until(&mut engine, off, 6000, |engine| speed(engine, ESCORT) > 8.9);
    // The defenders repair it in front of the vehicle.
    gate(&mut engine, 3, 190., true);
    run(&mut engine, now, now + 15_000, |_, _| {});
    let front = f64::from(x(&engine, ESCORT)) + HALF[1];
    assert!((186. ..189.).contains(&front), "{front}");
    assert_eq!(jobs(&engine), [(ESCORT, vec![GATE])]);
    gate(&mut engine, 4, 190., false);
    run(&mut engine, now + 15_000, now + 20_000, |_, _| {});
    assert!(f64::from(x(&engine, ESCORT)) > 192.);
    // Repaired behind it, it is nobody's work.
    gate(&mut engine, 5, 190., true);
    run(&mut engine, now + 20_000, now + 21_000, |_, _| {});
    assert!(jobs(&engine).is_empty(), "{:?}", jobs(&engine));
}

#[test]
fn an_obstacle_behind_a_standing_vehicle_is_nobodys_work() {
    // Whoever drove it here has come past the gate, and it was repaired.
    let (mut engine, _) = camp(&[(1, 160., 102.5), (2, 160., 97.5)]);
    gate(&mut engine, 1, 130., true);
    let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    roads(&mut engine, vec![road]);
    let ahead = turned([0., 1., 0.], 90.);
    put_vehicle(&mut engine, ESCORT, [160., 3., LINE_Z], ahead);
    run(&mut engine, START_MS, START_MS + 17_000, |engine, _| {
        assert!(jobs(engine).is_empty());
    });
    assert!(x(&engine, ESCORT) > 162.);
}

#[test]
fn jobs_ask_for_the_first_obstacle_only_and_for_two_at_a_time() {
    let (mut engine, _) = camp(&BESIDE);
    let state = replication::ObjectiveState::Deactivated;
    objectives(&mut engine, &[(7, 180.), (GATE, 150.)], state);
    let road = needing(to_delivery(&engine, ESCORT, 0), &[7, GATE]);
    roads(&mut engine, vec![road]);
    let now = until(&mut engine, START_MS, 5000, full(ESCORT));
    run(&mut engine, now, now + 500, |_, _| {});
    // In the order of the road, not of the file.
    assert_eq!(jobs(&engine), [(ESCORT, vec![GATE])]);
    // A player takes the wheel: it is the player's business now.
    let driver = seats(&engine, ESCORT)[0].1;
    engine.vacate_bot_seat(driver);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(ESCORT, WHEEL));
    run(&mut engine, now + 500, now + 1000, |_, _| {});
    assert!(jobs(&engine).is_empty());

    use crate::bot_vehicles::breaches::{Ask, asks};
    let ask = |vehicle, obstacle, stage, asked| Ask {
        vehicle,
        obstacle,
        stage,
        asked,
        gave: None,
    };
    // Those with a driver come first, and two may wait for the same.
    let all = [
        ask(1, 10, 1, false),
        ask(2, 20, 0, false),
        ask(3, 30, 0, false),
        ask(4, 20, 1, false),
    ];
    let chosen = |all: &[Ask]| {
        asks(all.to_vec())
            .iter()
            .map(|a| a.vehicle)
            .collect::<Vec<_>>()
    };
    assert_eq!(chosen(&all), [2, 3, 4]);
    // One that has squads at work keeps them.
    let mut all = all;
    all[0].asked = true;
    assert_eq!(chosen(&all), [1, 2, 4]);
}

#[test]
fn after_90_s_it_takes_an_open_other_road() {
    for open in [true, false] {
        let (mut engine, _) = camp(&BESIDE);
        let state = replication::ObjectiveState::Deactivated;
        objectives(&mut engine, &[(GATE, 190.), (7, 190.)], state);
        let main = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
        let needs: &[u16] = if open { &[] } else { &[7] };
        let other = needing(to_delivery(&engine, ESCORT, 1), needs);
        roads(&mut engine, vec![main, other]);
        run(&mut engine, START_MS, START_MS + 90_000, |engine, _| {
            assert!(!drives(ESCORT)(engine));
        });
        run(&mut engine, START_MS + 90_000, START_MS + 95_000, |_, _| {});
        assert_eq!(drives(ESCORT)(&engine), open);
        if open {
            let trip = &engine.bot_vehicles.trips[&ESCORT];
            assert_eq!(trip.route.name, "road-4-1");
            assert!(jobs(&engine).is_empty());
        }
    }
}

/// An enemy bot at this place.
fn enemy(engine: &mut World, bot: u16, x: f32) -> u16 {
    let enemy = another_bot(engine, bot, 17);
    // Its armour is looked up.
    let mut armed = vehicle_collision::scene(2, 400);
    let armed = vehicle_collision::actor(&mut armed, 1);
    let target = &mut engine.bot_registry.bots.get_mut(&enemy).unwrap().target;
    target.loadout = armed.equipped_loadout().unwrap();
    target.faction = 2;
    stand(engine, enemy, [x, FLOOR, LINE_Z]);
    enemy
}

#[test]
fn it_does_not_slow_for_an_enemy_and_kills_them() {
    let (mut engine, bots, now) = at_speed();
    let there = x(&engine, ESCORT) + 25.;
    let enemy = enemy(&mut engine, bots[0], there);
    run(&mut engine, now, now + 5000, |engine, _| {
        // The same before, at and after the contact.
        assert!(speed(engine, ESCORT) > 8.9, "{}", speed(engine, ESCORT));
    });
    assert!(x(&engine, ESCORT) > there + 5.);
    assert_eq!(engine.bot_registry.bots[&enemy].health, 0);
    assert_eq!(records(&engine, "bot_run_over").len(), 1);
}

#[test]
fn a_teammate_in_the_road_is_waited_for_then_crept_past_and_never_touched() {
    let (mut engine, _, now) = at_speed();
    // The player stands on the road and doesn't move. No bot can move them.
    let there = x(&engine, ESCORT) + 40.;
    let feet = [f64::from(there), f64::from(LINE_Z)];
    let stand = |engine: &mut World, at: [f64; 2], ms: u64| {
        walk_to(engine, [at[0] as f32, FLOOR, at[1] as f32], ms);
        clear(engine);
    };
    stand(&mut engine, feet, now);
    let body = |engine: &World| road::outline_of(pose(engine, ESCORT), HALF);
    let stopped = until(&mut engine, now, 9000, |engine| speed(engine, ESCORT) == 0.);
    let waits = gap(&body(&engine), feet);
    assert!((2.4..2.8).contains(&waits), "{waits}");
    run(&mut engine, stopped, stopped + 4800, |engine, _| {
        assert_eq!(gap(&body(engine), feet), waits);
    });
    // Then it creeps as near as half a metre, and waits there.
    run(
        &mut engine,
        stopped + 4800,
        stopped + 12_000,
        |engine, _| {
            assert!(speed(engine, ESCORT) <= CREEP_MPS + 0.01);
        },
    );
    let near = gap(&body(&engine), feet);
    assert!((0.5..0.9).contains(&near), "{near}");
    // A step aside, and it goes past them no nearer than that.
    let aside = [feet[0], feet[1] + HALF[0] + 0.55];
    let now = stopped + 12_000;
    stand(&mut engine, aside, now);
    let mut least = f64::INFINITY;
    run(&mut engine, now, now + 10_000, |engine, _| {
        least = least.min(gap(&body(engine), aside));
    });
    assert!(least >= 0.5, "{least}");
    assert!(x(&engine, ESCORT) > there + 6.);

    // One who runs in front of it at 5 m: it brakes, and does no harm.
    let (mut engine, bots, now) = at_speed();
    let mate = another_bot(&mut engine, bots[0], 2);
    let there = x(&engine, ESCORT) + HALF[1] as f32 + 5.;
    super::stand(&mut engine, mate, [there, FLOOR, LINE_Z]);
    engine.bot_registry.bots.get_mut(&mate).unwrap().dev_held = true;
    let mut last = speed(&engine, ESCORT);
    run(&mut engine, now, now + 4500, |engine, _| {
        // It cannot stop on 5 m. Whoever is under it doesn't hold it there.
        let front = x(engine, ESCORT) + HALF[1] as f32;
        let now = speed(engine, ESCORT);
        if front < there {
            assert!(now < last, "{now} after {last}");
            last = now;
        }
    });
    assert!(last < 7.5, "{last}");
    assert_eq!(engine.bot_registry.bots[&mate].health, 400);
    assert!(records(&engine, "bot_run_over").is_empty());
}

#[test]
fn a_teammate_close_beside_the_front_corner_does_not_hold_it_for_good() {
    for beside in [0.2, 0.28, 0.35] {
        let (mut engine, bots, now) = under_way();
        let mate = another_bot(&mut engine, bots[0], 2);
        engine.bot_registry.bots.get_mut(&mate).unwrap().dev_held = true;
        let there = [
            f64::from(x(&engine, ESCORT)) + HALF[1] - 0.1,
            f64::from(LINE_Z) + HALF[0] + beside,
        ];
        stand(&mut engine, mate, [there[0] as f32, FLOOR, there[1] as f32]);
        let mut least = f64::INFINITY;
        run(&mut engine, now, now + 15_000, |engine, _| {
            let body = road::outline_of(pose(engine, ESCORT), HALF);
            least = least.min(gap(&body, there));
        });
        assert!(x(&engine, ESCORT) > START + 15., "{beside}");
        assert!(least > beside - 0.02, "{beside}: {least}");
    }
}

#[test]
fn bots_in_the_way_step_aside_and_go_back_to_their_work() {
    let (engine, bots, now) = at_speed();
    let mut engine = walkable(engine);
    let front = x(&engine, ESCORT) + 30.;
    let [on_foot, planting, held] = [0., 2., 4.].map(|further| {
        let mate = another_bot(&mut engine, bots[0], 2);
        stand(&mut engine, mate, [front + further, FLOOR, LINE_Z + 0.3]);
        mate
    });
    populate(&mut engine);
    let known = &mut engine.bot_registry.bots;
    known.get_mut(&planting).unwrap().task.operator = true;
    known.get_mut(&held).unwrap().task.repair = Some(GATE);
    let mut now = now;
    let end = now + 14_000;
    while now < end {
        now += 50;
        engine.active.as_mut().unwrap().last_event = at(now);
        step(&mut engine, now);
        // Only those sent aside walk: the others stay at their work.
        for index in walkers(&engine) {
            assert_eq!(index, on_foot);
        }
        walk_only(&mut engine, on_foot, now);
        clear(&mut engine);
    }
    let aside = feet(&engine, on_foot);
    assert!((aside.z - LINE_Z).abs() > HALF[0] as f32 + 0.8, "{aside:?}");
    // The other two still hold it.
    let waits = engine.bot_vehicles.trips[&ESCORT].waits_for;
    assert_eq!(waits, Some(Wait::Teammate(planting)));
    let known = &mut engine.bot_registry.bots;
    known.get_mut(&planting).unwrap().task.operator = false;
    known.get_mut(&held).unwrap().task.repair = None;
    for index in [planting, held] {
        stand(&mut engine, index, [front, FLOOR, LINE_Z + 20.]);
    }
    until(&mut engine, now, 15_000, |engine| {
        x(engine, ESCORT) > front + 10.
    });
    assert!(walkers(&engine).is_empty());
    for index in [on_foot, planting, held] {
        assert_eq!(engine.bot_registry.bots[&index].health, 400);
    }
}

/// Let `bot` take its steps, and no other.
fn walk_only(engine: &mut World, bot: u16, now: u64) {
    let others: Vec<_> = engine
        .bot_registry
        .bots
        .iter_mut()
        .filter(|(index, held)| **index != bot && !held.dev_held)
        .map(|(&index, held)| {
            held.dev_held = true;
            index
        })
        .collect();
    engine.tick_bots(at(now), 1).unwrap();
    for index in others {
        let held = engine.bot_registry.bots.get_mut(&index);
        held.unwrap().dev_held = false;
    }
}

#[test]
fn a_player_takes_over_and_leaves_and_bots_drive_on_from_there() {
    let (mut engine, _) = camp(&BESIDE);
    // It has been left to this player once already.
    walk_to(&mut engine, [START - 25., FLOOR, LINE_Z], START_MS);
    clear(&mut engine);
    let now = until(&mut engine, START_MS, 28_000, |engine| {
        drives(ESCORT)(engine) && speed(engine, ESCORT) > 8.9
    });
    let who = player(&engine);
    let mut seen = Clients::default();
    let place = x(&engine, ESCORT);
    walk_to(&mut engine, [place, FLOOR, LINE_Z + 3.], now);
    let (driver, others) = (seats(&engine, ESCORT)[0].1, seats(&engine, ESCORT).len());
    assert_eq!(ask(&mut engine, &mut seen, ESCORT, WHEEL, now + 10), None);
    run(&mut engine, now + 10, now + 60, |_, _| {});
    // Asked again once the bot has made room.
    if own_seat(&engine) != Some(WHEEL) {
        ask(&mut engine, &mut seen, ESCORT, WHEEL, now + 70);
    }
    assert_eq!(own_seat(&engine), Some(WHEEL));
    assert_eq!(engine.ground_driver_owner(ESCORT), Some(who));
    // The bots stay aboard, and no server pose is sent.
    run(&mut engine, now + 100, now + 10_100, |engine, _| {
        assert!(!drives(ESCORT)(engine));
        assert!(engine.bot_driver(ESCORT).is_none());
        assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
    });
    assert_eq!(seats(&engine, ESCORT).len(), others);
    assert!(seats(&engine, ESCORT).iter().any(|&(_, bot)| bot == driver));
    // It drives a little way and gets out beside it.
    let left = drives_off(&mut engine, ESCORT, 5., now + 10_100);
    put_vehicle(
        &mut engine,
        ESCORT,
        [160., 3., LINE_Z + 4.],
        turned([0., 1., 0.], 90.),
    );
    engine.active.as_mut().unwrap().ground_seat = None;
    walk_to(&mut engine, [160., FLOOR, LINE_Z + 15.], left);
    clear(&mut engine);
    let off = until(&mut engine, left, 30_000, drives(ESCORT));
    assert!((20_000..23_000).contains(&(off - left)), "{}", off - left);
    run(&mut engine, off, off + 5000, |_, _| {});
    assert!(x(&engine, ESCORT) > 170.);
}

#[test]
fn a_walker_whose_place_a_passenger_takes_goes_back_to_its_work() {
    let (mut engine, bots) = camp(&BESIDE);
    gate(&mut engine, 1, 190., true);
    let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    roads(&mut engine, vec![road]);
    // This player has had their 20 s.
    walk_to(&mut engine, [START - 25., FLOOR, LINE_Z], START_MS);
    let now = until(&mut engine, START_MS, 25_000, full(ESCORT));
    // Now that they are beside it, the gunner sits in the back and the gun is no place.
    walk_to(&mut engine, [START, FLOOR, LINE_Z + 6.], now);
    run(&mut engine, now, now + 1000, |_, _| {});
    let mut engine = walkable(engine);
    let mate = another_bot(&mut engine, bots[0], 2);
    stand(&mut engine, mate, [START - 40., FLOOR, LINE_Z]);
    populate(&mut engine);
    let driver = engine.bot_driver(ESCORT).unwrap().bot;
    engine.bot_registry.bots.get_mut(&driver).unwrap().health = 0;
    engine.vacate_bot_seat(driver);
    let now = now + 1000;
    let sent = until(&mut engine, now, 900, |engine| walkers(engine) == [mate]);
    let took = until(&mut engine, sent, 2000, |engine| {
        engine.bot_driver(ESCORT).is_some()
    });
    run(&mut engine, took, took + 100, |engine, _| {
        assert!(walkers(engine).is_empty(), "{:#?}", rows(engine));
    });
    let released = &events(&engine, "released")[0];
    assert_eq!(released["reason"], "place_taken");
    assert_eq!(released["object_index"], mate);
    assert!(!engine.bot_vehicles.sent(mate));
}

/// Two bots under way, and the driver is gone as for a player who joins. The
/// gunner, and the time when the Escort stands.
fn without_driver(bots: &[(u16, f32, f32)]) -> (World, Vec<u16>, u16, u64) {
    let (engine, bots) = camp(bots);
    let mut engine = walkable(engine);
    let now = until(&mut engine, START_MS, 25_000, drives(ESCORT));
    let now = until(&mut engine, now, 6000, |engine| speed(engine, ESCORT) > 8.9);
    let [(WHEEL, driver), (GUN, gunner)] = seats(&engine, ESCORT)[..] else {
        panic!("{:?}", seats(&engine, ESCORT))
    };
    engine.bot_registry.bots.remove(&driver);
    let now = until(&mut engine, now, 4000, |engine| !drives(ESCORT)(engine));
    (engine, bots, gunner, now)
}

#[test]
fn an_escorts_gunner_left_alone_takes_the_wheel() {
    let (mut engine, _, gunner, now) = without_driver(&BESIDE[..2]);
    let took = until(&mut engine, now, 6000, |engine| {
        engine.bot_driver(ESCORT).is_some()
    });
    assert_eq!(seats(&engine, ESCORT), [(WHEEL, gunner)]);
    let from = x(&engine, ESCORT);
    let off = until(&mut engine, took, 17_000, drives(ESCORT));
    run(&mut engine, off, off + 5000, |_, _| {});
    assert!(x(&engine, ESCORT) > from + 10.);
}

#[test]
fn an_escorts_gunner_leaves_the_wheel_to_players_and_to_bots_on_their_way() {
    // A player who has their 20 s, too far off for the gunner to sit in the back.
    let (mut engine, _, gunner, now) = without_driver(&BESIDE[..2]);
    let there = [x(&engine, ESCORT) - 20., FLOOR, LINE_Z];
    walk_to(&mut engine, there, now);
    clear(&mut engine);
    run(&mut engine, now, now + 19_500, |engine, now| {
        assert!(engine.left_to_players(ESCORT, at(now)).is_some());
        assert_eq!(seats(engine, ESCORT), [(GUN, gunner)]);
    });
    until(&mut engine, now + 19_500, 1000, |engine| {
        seats(engine, ESCORT) == [(WHEEL, gunner)]
    });

    // A bot that needs longer to get there than the gunner waits.
    let (mut engine, bots, gunner, now) = without_driver(&BESIDE[..2]);
    let mate = another_bot(&mut engine, bots[1], 2);
    let there = [x(&engine, ESCORT) - 70., FLOOR, LINE_Z];
    stand(&mut engine, mate, there);
    populate(&mut engine);
    let sent = until(&mut engine, now, 1000, |engine| walkers(engine) == [mate]);
    let mut came = None;
    run(&mut engine, sent, sent + 30_000, |engine, now| {
        if came.is_none() {
            walk_only(engine, mate, now);
            clear(engine);
            came = engine.bot_driver(ESCORT).map(|_| now);
            assert!(came.is_some() || walkers(engine) == [mate]);
        }
    });
    let walked = came.expect("nobody took the wheel") - now;
    assert!(walked > 7000, "{walked}");
    assert_eq!(seats(&engine, ESCORT)[..], [(WHEEL, mate), (GUN, gunner)]);
}

/// What the client of the player at the wheel reports each tick: that it drives
/// on by so many metres.
fn reports(engine: &mut World, vehicle: u16, metres: f32, ms: u64) {
    let sequence = engine.active.as_ref().unwrap().latest_owner_sequence + 1;
    let next = ((x(engine, vehicle) + metres) * 32.).round() as u32;
    let report = ground_driver_relay(engine.wire_profile, vehicle, sequence, next);
    dispatch(engine, &report, ms).unwrap();
}

/// The client of the player at the wheel says that the vehicle has gone on by so
/// much, and what became of the throttle.
fn report(engine: &mut World, vehicle: u16, metres: f32, throttle: Option<f32>, ms: u64) {
    let mut place = pose(engine, vehicle).position;
    place.x = ((place.x + metres) * 32.).round() / 32.;
    send_report(engine, vehicle, place, throttle, ms);
    assert_eq!(pose(engine, vehicle).position.x, place.x);
}

/// The same with this place, which the server may refuse.
fn send_report(
    engine: &mut World,
    vehicle: u16,
    place: CharacterPosition,
    throttle: Option<f32>,
    ms: u64,
) {
    let update = crate::ground_vehicles::OwnerDynamics {
        index: vehicle,
        position: Some(place),
        throttle,
        ..Default::default()
    };
    let profile = engine.wire_profile;
    let sequence = engine.active.as_ref().unwrap().latest_owner_sequence + 1;
    let wire = update.encode_relay(profile, ms as u32).unwrap();
    let wire =
        replication::multiplayer::for_recipient_with_profile(&wire, sequence, profile).unwrap();
    dispatch(engine, &wire, ms).unwrap();
}

/// The player at the wheel really drives it, so many metres at 9 m/s, back if
/// there are less than none. The time then. One who was only put there takes the
/// wheel first.
fn drives_off(engine: &mut World, vehicle: u16, metres: f32, from: u64) -> u64 {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    if runtime.get(vehicle).unwrap().wheel_taken_ms().is_none() {
        runtime.begin_driver(vehicle, from).unwrap();
    }
    let reports = (metres.abs() / 0.4375).round() as u64;
    let step = 0.4375_f32.copysign(metres);
    for n in 1..=reports {
        let throttle = (n == 1).then_some(-metres.signum());
        report(engine, vehicle, step, throttle, from + 50 * n);
    }
    from + 50 * reports
}

/// A player takes the wheel of a vehicle bots drive, and their client reports
/// 9 m/s from the next tick on.
fn player_takes_wheel(engine: &mut World, vehicle: u16, now: u64) {
    let at = pose(engine, vehicle).position;
    walk_to(engine, [at.x + 1., FLOOR, at.z + 4.], now);
    let mut seen = Clients::default();
    run(engine, now, now + 50, |_, _| {});
    assert_eq!(ask(engine, &mut seen, vehicle, WHEEL, now + 60), None);
    assert_eq!(own_seat(engine), Some(WHEEL));
}

#[test]
fn nobody_is_let_out_of_a_vehicle_a_player_drives_until_it_stands() {
    // The leaders of all their squads want them elsewhere.
    for stops in ["reported", "silent"] {
        let (mut engine, _, now) = at_speed();
        player_takes_wheel(&mut engine, ESCORT, now);
        for squad in 1..=3 {
            let orders = &mut engine.bot_registry.director.squad_orders;
            orders.ordered.insert(squad);
            orders.current.insert(squad, Some(GATE));
        }
        let mut now = now + 50;
        // From the first tick, before the client has reported anything.
        run(&mut engine, now, now + 50, |engine, _| {
            assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
        });
        now += 50;
        for _ in 0..40 {
            reports(&mut engine, ESCORT, 0.45, now + 40);
            run(&mut engine, now, now + 50, |_, _| {});
            now += 50;
            assert_eq!(engine.bots_aboard(ESCORT).count(), 4, "{stops}");
        }
        // It stops: the client says so, or sends no more places.
        let within = if stops == "reported" {
            reports(&mut engine, ESCORT, 0., now + 40);
            100
        } else {
            2100
        };
        until(&mut engine, now, within, |engine| {
            engine.bots_aboard(ESCORT).count() == 0
        });
        assert_eq!(own_seat(&engine), Some(WHEEL));
    }
}

/// A player drives a vehicle whose bots are wanted elsewhere; the time.
fn driven_by_a_player() -> (World, u64) {
    let (mut engine, _, now) = at_speed();
    player_takes_wheel(&mut engine, ESCORT, now);
    for squad in 1..=3 {
        let orders = &mut engine.bot_registry.director.squad_orders;
        orders.ordered.insert(squad);
        orders.current.insert(squad, Some(GATE));
    }
    let mut now = now + 100;
    for _ in 0..10 {
        reports(&mut engine, ESCORT, 0.45, now + 40);
        run(&mut engine, now, now + 50, |_, _| {});
        now += 50;
    }
    assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
    (engine, now)
}

#[test]
fn a_player_whose_connection_fails_is_not_taken_to_stand() {
    let (mut engine, now) = driven_by_a_player();
    // Nothing at all comes from the client: the vehicle may go on.
    engine.active.as_mut().unwrap().last_event = at(now);
    for ms in (now + 50..=now + 6000).step_by(50) {
        step(&mut engine, ms);
        clear(&mut engine);
        assert_eq!(engine.bots_aboard(ESCORT).count(), 4, "{}", ms - now);
    }
    // It is heard from again, and says nothing of the vehicle: that stands.
    until(&mut engine, now + 6000, 200, |engine| {
        engine.bots_aboard(ESCORT).count() == 0
    });
}

#[test]
fn a_vehicle_that_hardly_moves_stands() {
    let (mut engine, mut now) = driven_by_a_player();
    // Its place is told in 1/32 m. Standing, it changes by one of them.
    for part in [1., -1., 1.] {
        reports(&mut engine, ESCORT, part / 32., now + 40);
        run(&mut engine, now, now + 50, |_, _| {});
        now += 50;
    }
    until(&mut engine, now, 100, |engine| {
        engine.bots_aboard(ESCORT).count() == 0
    });
}

#[test]
fn the_mover_of_an_apc_a_player_takes_stays_aboard_until_it_stands() {
    let mut there = BESIDE.to_vec();
    there.push((2, 180., 96.));
    let (mut engine, bots) = camp(&there);
    park(&mut engine, 180.);
    let now = until(&mut engine, START_MS, 10_000, |engine| {
        drives(APC)(engine) && speed(engine, APC) > 3.
    });
    player_takes_wheel(&mut engine, APC, now);
    let mut now = now + 50;
    for _ in 0..40 {
        run(&mut engine, now, now + 50, |_, _| {});
        now += 50;
        assert_eq!(seats(&engine, APC).len(), 1);
        reports(&mut engine, APC, 0.2, now + 10);
    }
    reports(&mut engine, APC, 0., now + 20);
    until(&mut engine, now, 200, |engine| {
        engine.bots_aboard(APC).next().is_none()
    });
    let mover = &engine.bot_registry.bots[&bots[4]];
    assert!(mover.health > 0 && !mover.crew_walk);
}

#[test]
fn a_crewed_vehicle_that_stands_offers_its_wheel_and_its_gun() {
    let (mut engine, _) = camp(&BESIDE);
    gate(&mut engine, 1, 190., true);
    let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    roads(&mut engine, vec![road]);
    let now = until(&mut engine, START_MS, 5000, full(ESCORT));
    let shown = |engine: &World| -> Vec<u8> {
        let held = engine.seat_holders().filter(|holder| !holder.unseen);
        let held = held.map(|holder| holder.seat.number());
        held.collect()
    };
    assert!(shown(&engine).contains(&WHEEL) && shown(&engine).contains(&GUN));
    // A client asks for no seat that is taken.
    walk_to(&mut engine, [START, FLOOR, LINE_Z + 6.], now);
    run(&mut engine, now, now + 1000, |_, _| {});
    let seen = shown(&engine);
    assert!(!seen.contains(&WHEEL) && !seen.contains(&GUN), "{seen:?}");
    assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
    assert!(engine.bot_driver(ESCORT).is_some());
    // They take their places again when the player has gone.
    walk_to(&mut engine, AWAY, now + 1000);
    run(&mut engine, now + 1000, now + 6000, |_, _| {});
    let seen = shown(&engine);
    assert!(seen.contains(&WHEEL) && seen.contains(&GUN), "{seen:?}");
}

#[test]
fn the_match_ends_while_driving_and_while_walking_to_it() {
    let (mut engine, _, now) = at_speed();
    let there = pose(&engine, ESCORT);
    engine.match_terminal = Some(terminal());
    run(&mut engine, now, now + 2000, |_, _| {});
    assert_eq!(pose(&engine, ESCORT), there);
    assert!(engine.bot_vehicles.idle());

    let (engine, _) = camp(&[(1, 60., 100.), (2, 60., 95.)]);
    let mut engine = walkable(engine);
    run(&mut engine, START_MS, START_MS + 1000, |_, _| {});
    assert_eq!(walkers(&engine).len(), 2);
    engine.match_terminal = Some(terminal());
    let rows_before = events(&engine, "assigned").len();
    run(&mut engine, START_MS + 1000, START_MS + 3000, |_, _| {});
    assert!(walkers(&engine).is_empty() && engine.bot_vehicles.idle());
    assert_eq!(events(&engine, "assigned").len(), rows_before);
    assert_eq!(engine.bots_aboard(ESCORT).count(), 0);

    // A vehicle that is gone lets its walkers go too.
    let (engine, _) = camp(&[(1, 60., 100.), (2, 60., 95.)]);
    let mut engine = walkable(engine);
    run(&mut engine, START_MS, START_MS + 1000, |_, _| {});
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(ESCORT).unwrap().key;
    drop(runtime.apply_lethal(key, u32::MAX, true).unwrap());
    run(&mut engine, START_MS + 1000, START_MS + 1500, |_, _| {});
    assert!(walkers(&engine).is_empty() && engine.bot_vehicles.idle());
}

/// A vehicle that has not appeared yet stands here.
fn bring(engine: &mut World, vehicle: u16, at: [f32; 3], rotation: [f32; 4]) {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let parked = runtime.get(vehicle).unwrap();
    let place = ground::QualifiedRespawn {
        spawn_point_index: parked.source_spawn_point_index,
        spawn_point_token: parked.source_spawn_point_token,
        pose: parked.pose,
        active: true,
    };
    let key = parked.key;
    if parked.state != 2 {
        runtime.respawn_existing(key, place, false).unwrap();
        runtime.update(key, 0., 0).unwrap();
    }
    put_vehicle(engine, vehicle, at, rotation);
}

/// An APC across the road at `x`, with a prepared way to beside the road.
fn park(engine: &mut World, x: f32) {
    let known = engine.ground_vehicles.as_ref().unwrap();
    assert_eq!(known.vehicle(APC).unwrap().team, 0);
    bring(engine, APC, [x, 3., LINE_Z], [0., 0., 0., 1.]);
    let mut aside = prepared_road("aside", APC, json!("aside"));
    let points: Vec<_> = (0..=5)
        .map(|n| [x, FLOOR, LINE_Z + 4. * n as f32])
        .collect();
    aside["points"] = json!(points);
    let road = to_delivery(engine, ESCORT, 0);
    roads(engine, vec![road, aside]);
}

fn z(engine: &World, vehicle: u16) -> f32 {
    pose(engine, vehicle).position.z
}

#[test]
fn an_empty_apc_on_the_road_is_driven_aside_once() {
    let mut there = BESIDE.to_vec();
    there.push((2, 180., 96.));
    let (mut engine, bots) = camp(&there);
    park(&mut engine, 180.);
    let off = until(&mut engine, START_MS, 20_000, drives(ESCORT));
    // Not before the road was clear, by the bot that was nearest to it.
    assert!(z(&engine, APC) > LINE_Z + 5., "{}", z(&engine, APC));
    let first = &records(&engine, "bot_drive")[0];
    assert_eq!(
        (&first["route"], &first["driver"]),
        (&json!("aside"), &json!(bots[4]))
    );
    until(&mut engine, off, 15_000, |engine| x(engine, ESCORT) > 185.);
    assert_eq!(engine.bots_aboard(APC).count(), 0);
    let mover = &engine.bot_registry.bots[&bots[4]];
    assert!(mover.health > 0 && !mover.crew_walk);
    let drives = records(&engine, "bot_drive");
    let of_apc = |row: &&Value| row["vehicle_index"] == APC && row["state"] == "started";
    assert_eq!(drives.iter().filter(of_apc).count(), 1);

    // Back on the road by whatever hand, it is not moved again. It is waited for
    // like any other vehicle.
    let (mut engine, _) = camp(&there);
    park(&mut engine, 180.);
    let key = engine
        .ground_runtime
        .as_ref()
        .unwrap()
        .get(APC)
        .unwrap()
        .key;
    engine.bot_vehicles.moved.push(key);
    run(&mut engine, START_MS, START_MS + 15_000, |engine, _| {
        assert_eq!(engine.bots_aboard(APC).count(), 0);
    });
    assert_eq!(z(&engine, APC), LINE_Z);
    let trip = &engine.bot_vehicles.trips[&ESCORT];
    assert_eq!(trip.waits_for, Some(Wait::Vehicle(APC)));
}

#[test]
fn an_apc_that_players_have_or_may_want_stays_where_it_is() {
    for case in ["aboard", "near", "no_place"] {
        let mut bots = BESIDE.to_vec();
        bots.push((2, 180., 96.));
        let (mut engine, _) = camp(&bots);
        park(&mut engine, 180.);
        match case {
            "aboard" => {
                engine.active.as_mut().unwrap().ground_seat = Some(in_seat(APC, 3));
            }
            "near" => {
                walk_to(&mut engine, [180., FLOOR, 80.], START_MS);
                clear(&mut engine);
            }
            // Another vehicle stands where it would end.
            _ => {
                let level = turned([0., 1., 0.], 90.);
                bring(&mut engine, OTHER, [180., 3., LINE_Z + 20.], level);
            }
        }
        run(&mut engine, START_MS, START_MS + 19_000, |engine, _| {
            assert_eq!(z(engine, APC), LINE_Z, "{case}");
            assert_eq!(x(engine, ESCORT), START, "{case}");
        });
        if case == "near" {
            // For 20 s, like every vehicle.
            run(&mut engine, START_MS + 19_000, START_MS + 32_000, |_, _| {});
            assert!(z(&engine, APC) > LINE_Z + 15.);
        } else {
            // It doesn't wait for ever, but goes as far as it can.
            let off = START_MS + 90_000;
            run(&mut engine, START_MS + 19_000, off + 15_000, |_, _| {});
            let front = f64::from(x(&engine, ESCORT)) + HALF[1];
            assert!((174. ..176.5).contains(&front), "{case}: {front}");
        }
    }
}

#[test]
fn an_apc_is_left_to_a_living_player_of_its_squad_for_its_first_minute() {
    // Each squad has the spawn point of its number. A bot of another squad gets
    // no seat in its APC.
    for (case, squad) in [("own", 0), ("dead", 0), ("other", 1)] {
        let mut there = BESIDE.to_vec();
        there.push((squad, 180., 96.));
        let (mut engine, bots) = camp(&there);
        park(&mut engine, 180.);
        let mut vehicles = engine.ground_vehicles.as_mut().unwrap().creations_mut();
        let apc = vehicles.find(|vehicle| vehicle.index == APC).unwrap();
        apc.spawn_point_index = squad;
        drop(vehicles);
        let player = engine.active.as_mut().unwrap();
        assert_eq!(player.squad_catalog.squad_index(), 0);
        if case == "dead" {
            player.life = CharacterLife::AwaitingRespawn { generation: 1 };
        }
        let mut now = START_MS;
        if case == "own" {
            now += 5000;
            run(&mut engine, START_MS, now, |engine, _| {
                assert!(!engine.bot_vehicles.sent(bots[4]));
                assert_eq!(engine.bots_aboard(APC).count(), 0);
            });
            let runtime = engine.ground_runtime.as_mut().unwrap();
            let key = runtime.get(APC).unwrap().key;
            drop(runtime.update(key, 60., 0).unwrap());
        }
        until(&mut engine, now, 5000, |engine| z(engine, APC) > LINE_Z);
        assert!(events(&engine, "refused").is_empty(), "{case}");
    }
}

#[test]
fn the_first_minute_of_an_apc_begins_with_the_battle_if_it_stood_there_before() {
    let mut there = BESIDE.to_vec();
    there.push((0, 180., 96.));
    let (mut engine, bots) = camp(&there);
    park(&mut engine, 180.);
    let mut vehicles = engine.ground_vehicles.as_mut().unwrap().creations_mut();
    let apc = vehicles.find(|vehicle| vehicle.index == APC).unwrap();
    apc.spawn_point_index = 0;
    drop(vehicles);
    // It has stood there for 90 s while the clients loaded.
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(APC).unwrap().key;
    drop(runtime.update(key, 90., 0).unwrap());
    let side = engine.current_ground_vehicle(APC).unwrap().team;
    let opened = crate::bot_crews::FirstStarts::Over(at(START_MS));
    engine.bot_registry.first_starts[usize::from(side)] = opened;
    let over = START_MS + 60_000;
    run(&mut engine, START_MS, over - 50, |engine, _| {
        assert!(!engine.bot_vehicles.sent(bots[4]));
        assert_eq!(engine.bots_aboard(APC).count(), 0);
    });
    // The crew of the Escort may have left it for a minute by then.
    until(&mut engine, over, 65_000, |engine| z(engine, APC) > LINE_Z);
}

#[test]
fn an_apc_whose_driver_is_shot_before_the_start_is_moved_by_the_next() {
    let mut there = BESIDE.to_vec();
    there.extend([(2, 180., 96.), (3, 182., 96.)]);
    let (mut engine, bots) = camp(&there);
    park(&mut engine, 180.);
    let now = until(&mut engine, START_MS, 5000, |engine| {
        engine.bot_driver(APC).is_some()
    });
    // Its start is queued and refused in the same tick.
    let driver = engine.bot_driver(APC).unwrap().bot;
    engine.bot_registry.bots.get_mut(&driver).unwrap().health = 0;
    engine.vacate_bot_seat(driver);
    let routes = engine.vehicle_routes.clone().unwrap();
    let aside = routes.to(APC, Goal::Aside).next().unwrap().clone();
    engine.bot_vehicles.queue(APC, driver, aside, Why::Crew);
    run(&mut engine, now, now + 50, |_, _| {});
    assert_eq!(
        states(&engine).last().unwrap(),
        "refused bot_not_at_the_wheel"
    );
    until(&mut engine, now + 50, 20_000, |engine| {
        z(engine, APC) > LINE_Z + 15.
    });
    assert!(bots[4..].contains(&driver));
}

#[test]
fn turrets_alone_call_no_crew() {
    let (mut engine, _) = camp(&BESIDE);
    engine.v212 = Some(dialect("turrets"));
    let before = (engine.ground_runtime.clone(), engine.written);
    run(&mut engine, START_MS, START_MS + 5000, |_, _| {});
    assert_eq!((engine.ground_runtime.clone(), engine.written), before);
    assert!(walkers(&engine).is_empty());
    assert!(engine.bot_vehicles.idle());
}

#[test]
fn escorts_without_collision_rules_refuse_startup() {
    let (mut engine, _) = camp(&[]);
    for (crews, refused) in [
        ("escorts", true),
        ("turrets,escorts", true),
        ("turrets", false),
    ] {
        let config = dialect(crews).config();
        let opt_in = protocol_v212::OptIn::from_value(Some("1")).unwrap();
        engine.enable_protocol_1793(opt_in, config);
        assert_eq!(engine.check_bot_crews(), Ok(()), "{crews}");
        let rules = engine.vehicle_collision_rules.take();
        let error = Err("v212_bot_escorts_need_vehicle_collision_rules");
        let expected = if refused { error } else { Ok(()) };
        assert_eq!(engine.check_bot_crews(), expected, "{crews}");
        engine.vehicle_collision_rules = rules;
    }
}

#[test]
fn every_open_place_is_named_and_walkers_have_a_goal() {
    let (engine, _) = camp(&[(1, 60., 100.)]);
    let mut engine = walkable(engine);
    run(&mut engine, START_MS, START_MS + 500, |_, _| {});
    let crew = &engine.bot_vehicles.crews[&ESCORT];
    assert_eq!(crew.goal, Goal::Delivery(arrival(&engine, ESCORT)));
    let seats: Vec<_> = crew.places.iter().map(|place| place.seat).collect();
    assert_eq!(seats, [WHEEL, GUN, 2, 3]);
    let Duty::Walking { goal, since } = crew.places[0].duty else {
        panic!("{:?}", crew.places)
    };
    assert!((goal.x - START).abs() <= 4. && since >= at(START_MS));
    let open = crew.places[1..].iter();
    assert!(open.clone().all(|place| place.duty == Duty::Open));
}

#[test]
fn match_configured_names_the_guns_of_apcs_too() {
    let (mut engine, _) = camp(&[]);
    let catalog = engine.ground_vehicles.as_mut().unwrap();
    for apc in [APC, 7] {
        catalog.set_spawn_type(apc, 3);
    }
    let named = |engine: &World| {
        let mut configured = json!({});
        let crews = engine.v212_bot_crews();
        engine.describe_bot_escorts(crews, &mut configured);
        let named = configured["vehicle_guns_unusable"].take();
        let rows = named.as_array().cloned().unwrap_or_default();
        rows.iter()
            .map(|row| (row["vehicle_index"].clone(), row["reason"].clone()))
            .collect::<Vec<_>>()
    };
    let missing = json!("ground_turret_unqualified");
    let unknown = engine.unusable_vehicle_gun(ESCORT).unwrap();
    assert_ne!(json!(unknown), missing);
    // An APC whose gun no rules describe has no gunner's seat.
    let escorts = [
        (json!(ESCORT), json!(unknown)),
        (json!(OTHER), missing.clone()),
    ];
    assert_eq!(named(&engine), escorts);
    crate::ground_turrets::tests::opt_in(&mut engine, APC);
    let all = [
        (json!(ESCORT), missing.clone()),
        (json!(APC), json!(unknown)),
        (json!(OTHER), missing),
    ];
    assert_eq!(named(&engine), all);
}
