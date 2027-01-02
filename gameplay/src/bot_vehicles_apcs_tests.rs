//! SYNTHETIC Interdiction: the bots of a squad and the vehicle at that squad's
//! spawn point, on the floor and the straight road of the crews' tests. Posts,
//! squads and roads are invented.
use super::*;
use crate::{
    bot_escalation_objectives::{Board, Point},
    bot_ground_seats::tests::bodies,
    bot_vehicles::crews::VehicleCrew,
    ground_turrets::{PolicyKind, tests::synthetic_policy},
    spawn_catalog::SpawnCatalog,
    spawn_progression::tests::ground_vehicle_runtime::spawn_apc,
};

#[path = "bot_vehicles_assault_tests.rs"]
mod assault;
#[path = "bot_vehicles_deploy_screen_tests.rs"]
mod deploy_screen;

/// The APC of squad 0, and the one of squad 16 on the other side.
const OURS: u16 = ESCORT;
const THEIRS: u16 = OTHER;
const SQUAD: u16 = 0;
const ENEMIES: u16 = 16;
/// The post at the end of the road, the one beside it, and one without a road.
const POST: u16 = 0;
const BESIDE_ROAD: u16 = 1;
const NO_ROAD: u16 = 2;
const PLACES: [[f32; 3]; 3] = [[240., 2., 100.], [160., 2., 124.], [50., 2., 125.]];
/// Where the road to the second post leaves the straight one.
const FORK: f32 = 140.;

/// Squads 0 and 1 of one side and 16 of the other. The vehicles are the spawn
/// points of 0 and 16; `own` is the squad a player of this catalog is in.
fn spawns(engine: &World, own: u16) -> SpawnCatalog {
    let point = |vehicle: u16| {
        let vehicles = engine.ground_vehicles.as_ref().unwrap();
        vehicles.vehicle(vehicle).unwrap().spawn_point_index
    };
    let squads = [
        (SQUAD, 0, 1, point(OURS)),
        (1, 0, 1, ON_FOOT),
        (ENEMIES, 1, 2, point(THEIRS)),
    ];
    spawns_of(engine, own, teams::INTERDICTION_GAME_TYPE, &squads)
}

/// The point everybody can spawn at.
const ON_FOOT: u16 = 40;

/// `squads` as (squad, team, faction, spawn point).
fn spawns_of(
    engine: &World,
    own: u16,
    game_type: i8,
    squads: &[(u16, u8, u8, u16)],
) -> SpawnCatalog {
    serde_json::from_value(spawns_with(engine, own, game_type, squads)).unwrap()
}

fn spawns_with(engine: &World, own: u16, game_type: i8, squads: &[(u16, u8, u8, u16)]) -> Value {
    let on_foot = ON_FOOT;
    let squads = squads.iter().map(|&(index, team, faction, vehicle)| {
        json!({"index":index,"team":team,"platoon":0,"squad":index % 16,"faction":faction,
            "available":[vehicle, on_foot],"default_spawn":on_foot})
    });
    let squads: Vec<_> = squads.collect();
    json!({
        "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC APC crews",
        "active":{"map_name":engine.map_name(),"squad_index":own,
            "default_spawn":on_foot,"available":[on_foot]},
        "match_profile":{"game_type":game_type,"auto_assign_teams":true,
            "team_capacity":16,"squad_capacity":8,"factions":[1,2],
            "spawn_wave_ms":[20000,20000],"initial_spawn_delay_ms":[0,0],
            "maximum_points":[1000,1000],"has_bunkers":false,"has_objectives":false},
        "maps":[{"name":engine.map_name(),"owner_faction":2,"spawn_count":1,
            "locations":[{"index":on_foot,"token":1,"kind":"on_foot",
                "position":{"x":AWAY[0],"y":AWAY[1],"z":AWAY[2]}}],
            "squads":squads}]})
}

fn board() -> Board {
    let point = |objective: u16, center| Point {
        objective,
        center,
        owner: None,
        capturing: None,
        locked: objective == u16::MAX,
        neutral_capture: false,
    };
    let [a, b, c] = [POST, BESIDE_ROAD, NO_ROAD].map(|n| point(n, PLACES[usize::from(n)]));
    Board {
        points: [a, b, c, point(u16::MAX, PLACES[0])],
        points_left: [1000, 1000].into(),
    }
}

/// The straight road of a vehicle to the first post.
fn to_post(vehicle: u16, alternative: u8) -> Value {
    let name = format!("road-{vehicle}-{alternative}");
    let mut road = prepared_road(&name, vehicle, json!({"objective":POST}));
    road["kind"] = json!("apc");
    road["alternative"] = json!(alternative);
    if vehicle == THEIRS {
        for point in road["points"].as_array_mut().unwrap() {
            point[2] = json!(OTHER_Z);
        }
    }
    road
}

/// The road of our APC to the second post: straight on, then to the left.
fn to_the_side() -> Value {
    let mut road = to_post(OURS, 0);
    road["name"] = json!("side");
    road["goal"] = json!({"objective":BESIDE_ROAD});
    let straight = (0..=10).map(|n| [START + 4. * n as f32, FLOOR, LINE_Z]);
    let aside = (1..=7).map(|n| 2.8 * n as f32);
    let aside = aside.map(|far| [FORK + far, FLOOR, LINE_Z + far]);
    road["points"] = json!(straight.chain(aside).collect::<Vec<_>>());
    road
}

/// The other road of our APC to the first post, 12 m beside the straight one in
/// the middle.
fn round() -> Value {
    let mut road = to_post(OURS, 1);
    let points = (0..=30).map(|n| {
        let aside = (n as f32).min(30. - n as f32).min(8.);
        [START + 4. * n as f32, FLOOR, LINE_Z + 1.5 * aside]
    });
    road["points"] = json!(points.collect::<Vec<_>>());
    road
}

/// The objective every squad here works on.
fn work_on(engine: &mut World, post: u16) {
    let orders = &mut engine.bot_registry.director.squad_orders;
    for squad in [SQUAD, 1, ENEMIES] {
        orders.current.insert(squad, Some(post));
    }
}

fn join(engine: &mut World, squad: u16) {
    let catalog = Arc::new(spawns(engine, squad));
    engine.active.as_mut().unwrap().squad_catalog = catalog;
}

/// `bots` as (squad, x, z) on foot round our APC at the start of its road, all
/// of whose squads work on the first post. The player is far away and of
/// another squad.
fn landing(bots: &[(u16, f32, f32)]) -> (World, Vec<u16>) {
    let (mut engine, bots) = camp(bots);
    engine.acquisition_gameplay = None;
    engine.acquisition_round = None;
    engine.objective_catalog = None;
    engine.objective_world = None;
    engine.spawn_catalog = Some(spawns(&engine, 1));
    engine.v212 = Some(dialect("apcs"));
    engine.dynamic_body_resources = Some(bodies());
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    for vehicle in vehicles.creations_mut() {
        vehicle.passenger_seats = (5..=15).collect();
        vehicle.maximum_occupancy = Some(11);
        if vehicle.index == OURS {
            vehicle.position = position([START, 3., LINE_Z]);
        }
    }
    vehicles.set_spawn_type(OURS, 3);
    vehicles.set_spawn_type(THEIRS, 3);
    let mut config = crate::interdiction_config::tests::synthetic();
    for (n, place) in PLACES.iter().enumerate() {
        config["objectives"][n]["position"] = json!(place);
    }
    let config = crate::interdiction_config::Config::from_json(&config.to_string()).unwrap();
    engine.interdiction_config = Some(Arc::new(config));
    engine.set_bot_escalation_board(Some(board())).unwrap();
    engine.match_started = true;
    work_on(&mut engine, POST);
    join(&mut engine, 1);
    let there = vec![to_post(OURS, 0), to_the_side(), to_post(THEIRS, 0)];
    roads(&mut engine, there);
    engine.writer.clear();
    (engine, bots)
}

/// Six bots of the squad right beside its APC.
const ROUND_IT: [(u16, f32, f32); 6] = [
    (0, 100., 102.5),
    (0, 98., 102.5),
    (0, 102., 102.5),
    (0, 100., 97.5),
    (0, 98., 97.5),
    (0, 102., 97.5),
];

/// More than have room.
fn twelve() -> Vec<(u16, f32, f32)> {
    let row = |z: f32| (0..6).map(move |n| (SQUAD, 95.5 + 1.8 * n as f32, z));
    row(102.5).chain(row(97.5)).collect()
}

fn has(count: usize) -> impl Fn(&World) -> bool {
    move |engine| engine.bots_aboard(OURS).count() == count
}

/// The six aboard at full speed, and the time.
fn on_the_road() -> (World, Vec<u16>, u64) {
    drive_off(landing(&ROUND_IT))
}

fn drive_off((mut engine, bots): (World, Vec<u16>)) -> (World, Vec<u16>, u64) {
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    assert!(has(6)(&engine), "{:#?}", rows(&engine));
    let now = until(&mut engine, now, 6000, |engine| speed(engine, OURS) > 8.9);
    (engine, bots, now)
}

fn route_of(engine: &World, vehicle: u16) -> &str {
    &engine.bot_vehicles.trips[&vehicle].route.name
}

/// The last thing said of the crew of `vehicle` when it was over.
fn over(engine: &World, vehicle: u16) -> Vec<Value> {
    let mut rows = events(engine, "over");
    rows.retain(|row| row["vehicle_index"] == vehicle);
    rows.iter().map(|row| row["reason"].clone()).collect()
}

/// [`until`] with everything else bots do in a world tick.
fn live(engine: &mut World, from: u64, within: u64, done: impl Fn(&World) -> bool) -> u64 {
    for ms in (from + 50..=from + within).step_by(50) {
        engine.active.as_mut().unwrap().last_event = at(ms);
        step(engine, ms);
        engine.tick_bots(at(ms), 1).unwrap();
        clear(engine);
        if done(engine) {
            return ms;
        }
    }
    panic!("never; {:#?}", rows(engine))
}

/// The APC of side 0 as a motor-pool truck with a wheel, a roof gun and seats.
fn as_truck(engine: &mut World, at: [f32; 3]) {
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    vehicles.set_spawn_type(APC, 7);
    let gun = synthetic_policy(PolicyKind::Truck, 5);
    vehicles.set_turret_policies([(APC, gun)].into());
    let runtime = engine.ground_runtime.as_mut().unwrap();
    runtime.configure_turrets(vehicles);
    bring(engine, APC, at, [0., 0., 0., 1.]);
    let roles = [WHEEL, GUN].map(|seat| engine.ground_roles(APC, seat.into()));
    assert!(roles[0].driver && roles[1].gunner);
}

/// It is a player's, and in the way as every other vehicle is.
#[test]
fn bots_leave_a_truck_alone_and_drive_on_when_it_is_gone() {
    let (mut engine, _) = landing(&ROUND_IT);
    as_truck(&mut engine, [112., 3., LINE_Z]);
    let now = START_MS + 40_000;
    run(&mut engine, START_MS, now, |engine, ms| {
        assert_eq!(engine.bots_aboard(APC).count(), 0, "{ms}");
        assert!(engine.bot_vehicles.trips.is_empty(), "{ms}");
        assert!(!engine.bot_vehicles.crews.contains_key(&APC), "{ms}");
    });
    assert!(!engine.ground_turret(APC).unwrap().has_grant());
    let road = engine.vehicle_routes.as_ref().unwrap().of(OURS).next();
    let road = road.unwrap().clone();
    assert_eq!(engine.parked_on(OURS, &road), Some(APC));
    // A player drives it off.
    bring(&mut engine, APC, [112., 3., 125.], [0., 0., 0., 1.]);
    until(&mut engine, now, 90_000, drives(OURS));
    assert_eq!(engine.bots_aboard(APC).count(), 0);
}

#[test]
fn a_squad_of_bots_drives_its_apc_to_its_post_and_walks_in() {
    let there = [
        (0, 85., 85.),
        (0, 85., 88.),
        (0, 85., 110.),
        (0, 80., 110.),
        (0, 75., 100.),
        // It would walk as far to the post, and one of another squad right beside.
        (0, 170., 100.),
        (1, 100., 102.5),
    ];
    let (engine, bots) = landing(&there);
    let mut engine = walkable(engine);
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.autonomous = true;
    config.objective_policy = Some(crate::bot_objectives::ObjectivePolicy::bundled());
    let now = live(&mut engine, START_MS, 20_000, drives(OURS));
    let mut aboard: Vec<_> = engine.bots_aboard(OURS).map(|(bot, _)| bot).collect();
    aboard.sort();
    assert_eq!(aboard, bots[..5], "{:#?}", rows(&engine));
    let called = &events(&engine, "called")[0];
    assert_eq!(
        (&called["for"], &called["objective"]),
        (&json!("post"), &json!(POST))
    );
    // The one that walked would take the only place this post has.
    engine.bot_registry.bots.get_mut(&bots[5]).unwrap().health = 0;
    let now = live(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    assert!((217. ..=221.).contains(&x(&engine, OURS)));
    let now = live(&mut engine, now, 1000, has(1));
    let [(GUN, gunner)] = seats(&engine, OURS)[..] else {
        panic!("{:?}", seats(&engine, OURS))
    };
    // The others are free, and the first of them walks in.
    let now = live(&mut engine, now, 20_000, |engine| {
        let mut nearest = f32::MAX;
        for bot in bots[..5].iter().filter(|bot| **bot != gunner) {
            let held = &engine.bot_registry.bots[bot];
            assert!(held.health > 0 && !held.crew_walk && held.seat.is_none());
            let place = held.target.runtime.unwrap().position;
            nearest = nearest.min((place.x - PLACES[0][0]).hypot(place.z - PLACES[0][2]));
        }
        nearest < 5.
    });
    // Nobody gets in again for the same post, and in the end nobody is aboard.
    let now = live(&mut engine, now, 60_000, has(0));
    assert_eq!(over(&engine, OURS), ["arrived"]);
    run(&mut engine, now, now + 10_000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && has(0)(engine));
    });
    assert_eq!(events(&engine, "called").len(), 1);
}

/// A short wall close to the left of the straight road, from `x` on.
fn wall_beside(engine: &mut World, x: f64) {
    let floor = ([40., 1., 70.], [260., f64::from(FLOOR), 130.]);
    let wall = ([x, 2., 102.5], [x + 2., 5., 107.]);
    engine.collision_world = Some(mesh(engine.map_name(), &[floor, wall]));
}

/// Every bot that was sent to our APC in the first 10 s, with these on foot and
/// the first post to go to, once `change` has happened.
fn called_from(
    there: &[(u16, f32, f32)],
    change: impl Fn(&mut World, &[u16]),
) -> (Vec<u16>, Vec<u16>) {
    let (engine, bots) = landing(there);
    let mut engine = walkable(engine);
    change(&mut engine, &bots);
    let mut called = Vec::new();
    run(&mut engine, START_MS, START_MS + 10_000, |engine, _| {
        called.extend(walkers(engine));
    });
    called.sort();
    called.dedup();
    (called, bots)
}

#[test]
fn a_squad_fetches_its_apc_from_a_start_far_from_it() {
    // 66 m from the APC, and 200 m from the post.
    let (called, bots) = called_from(&[(0, 42., 128.), (0, 42., 125.)], |_, _| {});
    assert_eq!(called, bots);
}

#[test]
fn bots_at_their_post_do_not_go_back_for_the_apc() {
    // 55 m from the APC, and 10 m from the post they work on.
    let there = [(0, 150., 124.), (0, 153., 124.)];
    let (called, _) = called_from(&there, |engine, _| work_on(engine, BESIDE_ROAD));
    assert!(called.is_empty(), "{called:?}");
}

#[test]
fn a_bot_that_fights_is_not_called_to_the_apc() {
    let there = [(0, 85., 85.), (0, 85., 110.)];
    let (called, bots) = called_from(&there, |engine, bots| {
        engine.bot_perception.hold_for_test(bots[0], at(START_MS));
    });
    assert_eq!(called, bots[1..]);
}

/// The APC is lost, and another appears where it stood by `now`, a second later,
/// with the squad round it. It has the number and may have the generation of the
/// first.
fn lose_and_bring(engine: &mut World, bots: &[u16], now: u64) {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(OURS).unwrap().key;
    let goes_up = ground::Capabilities {
        destruction: Some(ground::Destruction {
            damage: 0.,
            full_radius: 0.,
            half_radius: 0.,
        }),
        ..Default::default()
    };
    runtime.configure(key, goes_up).unwrap();
    drop(runtime.apply_lethal(key, u32::MAX, true).unwrap());
    drop(runtime.update(key, 0., now - 1000).unwrap());
    for (&bot, (_, x, z)) in bots.iter().zip(ROUND_IT) {
        engine.vacate_bot_seat(bot);
        stand(engine, bot, [x, FLOOR, z]);
    }
    run(engine, now - 1000, now, |_, _| {});
    let ahead = turned([0., 1., 0.], 90.);
    bring(engine, OURS, [START, 3., LINE_Z], ahead);
    let runtime = engine.ground_runtime.as_ref().unwrap();
    let key = runtime.get(OURS).unwrap().key;
    assert!(engine.current(key).is_some());
}

#[test]
fn a_squad_with_players_has_60_s_and_again_for_a_new_apc() {
    let (mut engine, bots) = landing(&ROUND_IT);
    let untouched = |engine: &mut World, _| {
        assert!(
            has(0)(engine) && walkers(engine).is_empty(),
            "{:#?}",
            rows(engine)
        );
    };
    let boards = |engine: &World| engine.bots_aboard(OURS).next().is_some();
    // The player of the squad is still to appear: that is when its time begins.
    join(&mut engine, SQUAD);
    engine.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 1 };
    run(&mut engine, START_MS, START_MS + 20_000, untouched);
    let appears = START_MS + 20_000;
    engine.active.as_mut().unwrap().life = CharacterLife::Alive {
        generation: 2,
        health_quarter_points: 400,
    };
    let until_then = |engine: &World, now| engine.head_start(OURS, at(now));
    run(&mut engine, appears, appears + 59_900, untouched);
    let begun = at(appears + 50);
    let sixty = Duration::from_secs(60);
    assert_eq!(until_then(&engine, appears + 59_900), Some(begun + sixty));
    let now = until(&mut engine, appears + 59_900, 1000, boards);
    assert_eq!(until_then(&engine, now), None);
    let now = until(&mut engine, now, 17_000, drives(OURS));
    // Another APC, another 60 s. One player alive is enough from its first moment.
    let now = now + 1000;
    lose_and_bring(&mut engine, &bots, now);
    run(&mut engine, now, now + 60_000, untouched);
    until(&mut engine, now + 60_000, 1000, boards);

    // Those who never appear hold it for 60 s too, and no longer.
    let (mut engine, _) = landing(&ROUND_IT);
    join(&mut engine, SQUAD);
    engine.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 1 };
    run(&mut engine, START_MS, START_MS + 60_000, untouched);
    until(&mut engine, START_MS + 60_000, 1000, boards);

    // A squad of bots alone has none.
    let (mut engine, _) = landing(&ROUND_IT);
    until(&mut engine, START_MS, 500, boards);
}

/// The player gets out of our APC `off` its line at `x`, with the squad's bots
/// round it, and stands 12 m away. When the first of them gets in.
fn parks(engine: &mut World, bots: &[u16], x: f32, now: u64) -> u64 {
    let ahead = turned([0., 1., 0.], 90.);
    put_vehicle(engine, OURS, [x, 3., LINE_Z], ahead);
    for (&bot, (_, from, z)) in bots.iter().zip(ROUND_IT) {
        if engine.bot_registry.bots[&bot].seat.is_none() {
            stand(engine, bot, [x + from - START, FLOOR, z]);
        }
    }
    engine.active.as_mut().unwrap().ground_seat = None;
    walk_to(engine, [x, FLOOR, LINE_Z + 12.], now);
    clear(engine);
    let on_foot = |engine: &World| {
        let mut places = bots
            .iter()
            .filter_map(|bot| engine.bot_registry.bots.get(bot));
        places.any(|held| held.seat.is_none())
    };
    assert!(on_foot(engine));
    until(engine, now, 30_000, |engine| {
        engine.bot_driver(OURS).is_some()
    })
}

#[test]
fn a_player_who_has_driven_it_gets_20_s_again_when_they_park_it() {
    // They drive off in their 60 s while the bots are at the post: it never has a
    // crew.
    let (mut engine, bots) = landing(&ROUND_IT);
    join(&mut engine, SQUAD);
    walk_to(&mut engine, [START, FLOOR, LINE_Z + 12.], START_MS);
    let now = START_MS + 30_000;
    run(&mut engine, START_MS, now, |_, _| {});
    player_takes_wheel(&mut engine, OURS, now);
    for (n, &bot) in bots.iter().enumerate() {
        stand(&mut engine, bot, [240., FLOOR, 90. + 3. * n as f32]);
    }
    let left = START_MS + 65_000;
    let now = drives_off(&mut engine, OURS, 10., now + 100);
    run(&mut engine, now, left, |engine, _| {
        assert!(engine.bot_vehicles.crews.is_empty());
    });
    let took = parks(&mut engine, &bots, START + 20., left);
    assert!((20_000..23_000).contains(&(took - left)), "{}", took - left);
}

#[test]
fn a_player_who_has_driven_it_from_the_post_gets_20_s_again() {
    let (mut engine, bots) = landing(&ROUND_IT);
    join(&mut engine, SQUAD);
    walk_to(&mut engine, [START, FLOOR, LINE_Z + 12.], START_MS);
    run(&mut engine, START_MS, START_MS + 1000, |_, _| {});
    walk_to(&mut engine, AWAY, START_MS + 1000);
    clear(&mut engine);
    let now = until(&mut engine, START_MS + 1000, 80_000, drives(OURS));
    let now = until(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
    // Its crew is only a gunner now.
    let now = until(&mut engine, now, 1000, has(1));
    player_takes_wheel(&mut engine, OURS, now);
    let left = now + 10_000;
    let now = drives_off(&mut engine, OURS, 10., now + 100);
    run(&mut engine, now, left, |_, _| {});
    work_on(&mut engine, BESIDE_ROAD);
    let took = parks(&mut engine, &bots, START + 2., left);
    assert!((20_000..23_000).contains(&(took - left)), "{}", took - left);
}

/// Two of the squad under way, and the driver is gone as for a player who joins.
/// The gunner, and the time when it stands.
fn without_driver(bots: &[(u16, f32, f32)]) -> (World, Vec<u16>, u16, u64) {
    let (mut engine, bots) = landing(bots);
    let now = until(&mut engine, START_MS, 20_000, drives(OURS));
    let now = until(&mut engine, now, 6000, |engine| speed(engine, OURS) > 8.9);
    let [(WHEEL, driver), (GUN, gunner)] = seats(&engine, OURS)[..] else {
        panic!("{:?}", seats(&engine, OURS))
    };
    engine.bot_registry.bots.remove(&driver);
    let now = until(&mut engine, now, 4000, |engine| !drives(OURS)(engine));
    (engine, bots, gunner, now)
}

#[test]
fn a_gunner_left_alone_takes_the_wheel() {
    let (mut engine, _, gunner, now) = without_driver(&ROUND_IT[..2]);
    let took = until(&mut engine, now, 6000, |engine| {
        engine.bot_driver(OURS).is_some()
    });
    assert_eq!(seats(&engine, OURS), [(WHEEL, gunner)]);
    let now = until(&mut engine, took, 17_000, drives(OURS));
    until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
}

#[test]
fn a_gunner_stays_at_the_gun_if_somebody_else_can_drive() {
    // One of the squad comes; until then it was too far away.
    let mut there = ROUND_IT[..2].to_vec();
    there.push((SQUAD, 200., 100.));
    let (mut engine, bots, gunner, now) = without_driver(&there);
    let there = [x(&engine, OURS), FLOOR, LINE_Z + 2.5];
    stand(&mut engine, bots[2], there);
    let now = until(&mut engine, now, 6000, |engine| {
        engine.bot_driver(OURS).is_some()
    });
    let crew = [(WHEEL, bots[2]), (GUN, gunner)];
    assert_eq!(seats(&engine, OURS), crew);
    until(&mut engine, now, 17_000, drives(OURS));

    // A player of the squad rides in the back, and has their 20 s for the wheel.
    let (mut engine, _, _, now) = without_driver(&ROUND_IT[..2]);
    join(&mut engine, SQUAD);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, 5));
    run(&mut engine, now, now + 19_500, |engine, _| {
        assert!(engine.bot_driver(OURS).is_none());
    });
}

#[test]
fn an_order_given_while_its_start_is_queued_counts() {
    let (mut engine, _) = landing(&ROUND_IT);
    let now = until(&mut engine, START_MS, 5000, has(6));
    // Others are to start first, one in each tick.
    let road = engine.roads_to(OURS, Goal::Objective(POST))[0].clone();
    for _ in 0..400 {
        engine.bot_vehicles.queue(999, 999, road.clone(), Why::Crew);
    }
    let queued = |engine: &World| {
        let mut starts = engine.bot_vehicles.starting.iter();
        starts.any(|start| start.vehicle == OURS)
    };
    let now = until(&mut engine, now, 17_000, queued);
    let orders = &mut engine.bot_registry.director.squad_orders;
    orders.ordered.insert(SQUAD);
    orders.current.insert(SQUAD, Some(BESIDE_ROAD));
    let under_way = |engine: &World| engine.bot_vehicles.trips.contains_key(&OURS);
    until(&mut engine, now, 30_000, under_way);
    assert_eq!(route_of(&engine, OURS), "side");
}

#[test]
fn a_player_who_joins_an_all_bot_squad_under_way_does_not_stop_it() {
    let (mut engine, _, now) = on_the_road();
    join(&mut engine, SQUAD);
    run(&mut engine, now, now + 5000, |engine, _| {
        assert!(speed(engine, OURS) > 8.9);
    });
    until(&mut engine, now + 5000, 10_000, |engine| {
        !drives(OURS)(engine)
    });
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");

    // Those who have only just got in make room for the player.
    let (mut engine, _) = landing(&ROUND_IT[..2]);
    let now = until(&mut engine, START_MS, 1000, has(1));
    join(&mut engine, SQUAD);
    let now = until(&mut engine, now, 1000, has(0));
    run(&mut engine, now, now + 50_000, |engine, _| {
        assert!(has(0)(engine))
    });
}

#[test]
fn only_the_owning_squad_crews_it_and_only_its_players_get_the_wheel() {
    // Two of squad 1 are nearer than the only one of squad 0.
    let (mut engine, bots) = landing(&[(1, 100., 102.5), (1, 98., 102.5), (0, 100., 97.5)]);
    // So is their player, who is nobody the APC has to wait for.
    walk_to(&mut engine, [START - 4., FLOOR, LINE_Z - 4.], START_MS);
    clear(&mut engine);
    let now = until(&mut engine, START_MS, 1000, has(1));
    assert_eq!(seats(&engine, OURS), [(WHEEL, bots[2])]);
    let shown = |engine: &World| {
        let mut held = engine.seat_holders().filter(|holder| !holder.unseen);
        held.any(|holder| holder.seat.number() == WHEEL)
    };
    assert!(shown(&engine));
    let mut seen = Clients::default();
    let refused = ask(&mut engine, &mut seen, OURS, WHEEL, now + 10);
    assert_eq!(refused.as_deref(), Some("ground_wheel_of_another_squad"));
    assert_eq!(seats(&engine, OURS), [(WHEEL, bots[2])]);
    // One of its own squad gets it, whoever has it.
    join(&mut engine, SQUAD);
    let refused = ask(&mut engine, &mut seen, OURS, WHEEL, now + 20);
    assert_eq!((refused, own_seat(&engine)), (None, Some(WHEEL)));

    // The rule is the client's, and changes nothing where bots drive no APC.
    let (mut engine, _) = landing(&[]);
    engine.v212 = Some(dialect("turrets"));
    walk_to(&mut engine, [START - 4., FLOOR, LINE_Z - 4.], START_MS);
    assert_eq!(
        ask(&mut engine, &mut seen, OURS, WHEEL, START_MS + 10),
        None
    );
}

#[test]
fn an_order_sets_the_goal() {
    let (mut engine, _) = landing(&ROUND_IT);
    let orders = &mut engine.bot_registry.director.squad_orders;
    orders.ordered.insert(SQUAD);
    orders.current.insert(SQUAD, Some(BESIDE_ROAD));
    assert_eq!(engine.apc_goal(OURS), Some(Goal::Objective(BESIDE_ROAD)));
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(route_of(&engine, OURS), "side");
    until(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    let there = pose(&engine, OURS).position;
    assert!((there.x - 159.6).hypot(there.z - 119.6) < 1.5, "{there:?}");
}

#[test]
fn a_vehicle_without_a_road_stays_and_its_squad_walks() {
    let (mut engine, _) = landing(&ROUND_IT);
    work_on(&mut engine, NO_ROAD);
    assert_eq!(engine.apc_goal(OURS), None);
    run(&mut engine, START_MS, START_MS + 10_000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && walkers(engine).is_empty());
        assert_eq!(x(engine, OURS), START);
    });
    assert!(rows(&engine).is_empty());
    // It is theirs as soon as they have a post with a road.
    work_on(&mut engine, POST);
    until(&mut engine, START_MS + 10_000, 5000, drives(OURS));
}

#[test]
fn the_gunner_stays_while_it_has_targets() {
    let arrive = || {
        let (mut engine, bots) = landing(&ROUND_IT);
        crate::bot_gunners::tests::vehicles::arm_apc(&mut engine, OURS);
        let (mut engine, bots, now) = drive_off((engine, bots));
        let now = until(&mut engine, now, 15_000, |engine| !drives(OURS)(engine));
        let now = until(&mut engine, now, 500, has(1));
        let [(GUN, gunner)] = seats(&engine, OURS)[..] else {
            panic!("{:?}", seats(&engine, OURS))
        };
        (engine, bots, gunner, now)
    };
    // Without a target, 60 s.
    let (mut engine, _, _, now) = arrive();
    let left = until(&mut engine, now, 62_000, has(0));
    assert!((58_000..=61_000).contains(&(left - now)), "{}", left - now);

    // The post is won, or the leader wants them elsewhere.
    let (mut engine, _, _, now) = arrive();
    run(&mut engine, now, now + 5000, |engine, _| {
        assert!(has(1)(engine))
    });
    work_on(&mut engine, NO_ROAD);
    until(&mut engine, now + 5000, 500, has(0));

    // An enemy in sight keeps it there, and 60 s more.
    let (mut engine, bots, gunner, now) = arrive();
    let foe = enemy(&mut engine, bots[0], 240.);
    let armed = engine.bot_registry.bots[&gunner].target.loadout.clone();
    let foe_is = engine.bot_registry.bots.get_mut(&foe).unwrap();
    foe_is.target.loadout = armed;
    let fight = |engine: &mut World, ms: u64| {
        engine.tick_bot_gunners(at(ms), 1).unwrap();
        clear(engine);
    };
    run(&mut engine, now, now + 90_000, |engine, ms| {
        fight(engine, ms);
        assert_eq!(seats(engine, OURS), [(GUN, gunner)]);
    });
    engine.bot_registry.bots.get_mut(&foe).unwrap().health = 0;
    let end = now + 90_000;
    run(&mut engine, end, end + 58_000, |engine, ms| {
        fight(engine, ms);
        assert!(has(1)(engine));
    });
    until(&mut engine, end + 58_000, 4000, has(0));
}

/// Clients can appear in the APC of this fixture, which the squads of one side
/// share.
#[test]
fn a_player_who_spawns_in_a_moving_full_apc_gets_a_place() {
    let (mut engine, apc, first) = fixture(VehicleFixture::Apc);
    lay_out(&mut engine, apc);
    engine.v212 = Some(dialect("apcs"));
    engine.vehicle_collision_rules = vehicle_collision::scene(2, 400).vehicle_collision_rules;
    let spawns = engine.spawn_catalog.as_mut().unwrap();
    spawns.set_game_type_for_test(teams::INTERDICTION_GAME_TYPE);
    engine.match_started = true;
    let squad = engine.apc_squad(apc).unwrap();
    engine
        .bot_registry
        .bots
        .get_mut(&first)
        .unwrap()
        .target
        .squad = replication::SquadAddress::from_index(squad).unwrap();
    stand(&mut engine, first, [100., FLOOR, 97.5]);
    for (n, (_, x, z)) in twelve().into_iter().enumerate().take(7) {
        let bot = another_bot(&mut engine, first, squad);
        stand(&mut engine, bot, [x, FLOOR, z + n as f32 * 0.01]);
    }
    populate(&mut engine);
    let orders = &mut engine.bot_registry.director.squad_orders;
    orders.current.insert(squad, Some(POST));
    engine.set_bot_escalation_board(Some(board())).unwrap();
    let road = to_post(apc, 0);
    roads(&mut engine, vec![road]);
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    vehicles
        .creations_mut()
        .find(|v| v.index == apc)
        .unwrap()
        .position = position([START, 3., LINE_Z]);
    // The player of the fixture is of this squad too, and has had their time.
    let now = START_MS + 60_000;
    run(&mut engine, START_MS, now, |_, _| {});
    let now = until(&mut engine, now, 17_000, drives(apc));
    let now = until(&mut engine, now, 6000, |engine| speed(engine, apc) > 8.9);
    assert_eq!(engine.bots_aboard(apc).count(), 8, "{:#?}", rows(&engine));
    let before = x(&engine, apc);
    drop(spawn_apc(&mut engine, 7, 1, apc, now + 10));
    let own = engine.active.as_ref().unwrap();
    assert_eq!((own.reservation.player, own.life.is_alive()), (7, true));
    assert_eq!(own.ground_seat.map(|seat| seat.vehicle_index), Some(apc));
    assert_eq!(engine.bots_aboard(apc).count(), 7);
    // It goes on: the wheel was not the place that was needed.
    run(&mut engine, now + 50, now + 5050, |_, _| {});
    assert!(drives(apc)(&engine) && x(&engine, apc) > before + 25.);
}

#[test]
fn both_sides_drive() {
    let mut there = ROUND_IT.to_vec();
    there.extend([(0, 100., 122.5), (0, 98., 122.5), (0, 102., 122.5)]);
    let (mut engine, bots) = landing(&there);
    for &bot in &bots[6..] {
        let target = &mut engine.bot_registry.bots.get_mut(&bot).unwrap().target;
        target.squad = replication::SquadAddress::from_index(ENEMIES).unwrap();
        target.faction = 2;
    }
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    let mut vehicles = vehicles.creations_mut();
    let theirs = vehicles.find(|vehicle| vehicle.index == THEIRS).unwrap();
    (theirs.team, theirs.faction) = (1, 2);
    drop(vehicles);
    let level = turned([0., 1., 0.], 90.);
    bring(&mut engine, THEIRS, [START, 3., OTHER_Z], level);
    until(&mut engine, START_MS, 20_000, |engine| {
        x(engine, OURS) > 215. && x(engine, THEIRS) > 215.
    });
    let mut crew: Vec<_> = engine.bots_aboard(THEIRS).map(|(bot, _)| bot).collect();
    crew.sort();
    assert_eq!(crew, bots[6..]);
}

#[test]
fn apcs_alone_leaves_escorts_to_players() {
    let (mut engine, _) = camp(&BESIDE);
    engine.v212 = Some(dialect("apcs"));
    run(&mut engine, START_MS, START_MS + 5000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && walkers(engine).is_empty());
    });
    // And Escort crews alone leave the APCs of Interdiction.
    let (mut engine, _) = landing(&ROUND_IT);
    engine.v212 = Some(dialect("turrets,escorts"));
    run(&mut engine, START_MS, START_MS + 5000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && walkers(engine).is_empty());
    });
    // With both, each crew has its mode.
    engine.v212 = Some(dialect("escorts,apcs"));
    until(&mut engine, START_MS + 5000, 5000, drives(OURS));
}

#[test]
fn a_place_is_left_for_each_player_of_the_squad_near_it() {
    for (squad, metres, aboard) in [(SQUAD, 20., 10), (SQUAD, 40., 11), (1, 20., 11)] {
        let (mut engine, _) = landing(&twelve());
        join(&mut engine, squad);
        // Those of the squad have had their time.
        let head_start = if squad == SQUAD { 60_000 } else { 0 };
        let now = START_MS + head_start;
        run(&mut engine, START_MS, now, |_, _| {});
        let place = [START - metres, FLOOR, LINE_Z];
        walk_to(&mut engine, place, now);
        clear(&mut engine);
        // Beside it, those of the squad have 20 s more.
        let mut most = 0;
        run(&mut engine, now, now + 25_000, |engine, _| {
            most = most.max(engine.bots_aboard(OURS).count());
        });
        assert_eq!(most, aboard, "{squad} {metres}: {:#?}", rows(&engine));
    }
}

#[test]
fn a_post_lost_under_way_turns_it_onto_a_road_nearby_or_ends_the_ride() {
    // Before the fork the other road is right here.
    let (mut engine, _, now) = on_the_road();
    work_on(&mut engine, BESIDE_ROAD);
    let now = until(&mut engine, now, 10_000, |engine| {
        drives(OURS)(engine) && route_of(engine, OURS) == "side"
    });
    assert!(has(6)(&engine));
    until(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    assert!(pose(&engine, OURS).position.z > 118.);

    // Farther on it is too far away. If their own post is won, or their player
    // leader wants them at the other, they get out where they are, and it brakes
    // like any other vehicle.
    for ordered in [false, true] {
        let (mut engine, _, now) = on_the_road();
        let now = until(&mut engine, now, 10_000, |engine| x(engine, OURS) > 158.);
        work_on(&mut engine, BESIDE_ROAD);
        if ordered {
            let orders = &mut engine.bot_registry.director.squad_orders;
            orders.ordered.insert(SQUAD);
        } else {
            let mut won = board();
            won.points[0].owner = Some(0);
            engine.set_bot_escalation_board(Some(won)).unwrap();
        }
        let from = x(&engine, OURS);
        let now = until(&mut engine, now, 5000, has(0));
        let rolled = x(&engine, OURS) - from;
        assert!((8. ..13.).contains(&rolled), "{rolled}");
        assert_eq!(over(&engine, OURS), ["no_road_to_post"]);
        run(&mut engine, now, now + 5000, |engine, _| {
            assert!(has(0)(engine) && walkers(engine).is_empty());
        });
    }

    // If only the squad's turn has changed because of a third post, they ride on.
    // Then even the gunner goes along to the new one.
    let (mut engine, _, now) = on_the_road();
    let now = until(&mut engine, now, 10_000, |engine| x(engine, OURS) > 158.);
    work_on(&mut engine, BESIDE_ROAD);
    let now = until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    assert!(x(&engine, OURS) > 217.);
    until(&mut engine, now, 2000, has(0));
    assert_eq!(over(&engine, OURS), ["arrived"]);

    // Players of the squad aboard are brought where they were going.
    let (mut engine, _, now) = on_the_road();
    join(&mut engine, SQUAD);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, 12));
    work_on(&mut engine, BESIDE_ROAD);
    until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    assert!(x(&engine, OURS) > 217.);
}

#[test]
fn it_does_not_turn_for_a_near_road_it_cannot_get_onto() {
    let (mut engine, _) = landing(&ROUND_IT);
    // The road to the other post passes ours at 8 m, the other way.
    let mut back = to_the_side();
    let points = (0..=22).map(|n| [200. - 5. * n as f32, FLOOR, LINE_Z + 8.]);
    back["points"] = json!(points.collect::<Vec<_>>());
    roads(&mut engine, vec![to_post(OURS, 0), back]);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    let now = until(&mut engine, now, 10_000, |engine| x(engine, OURS) > 130.);
    work_on(&mut engine, BESIDE_ROAD);
    until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    assert!(events(&engine, "new_post").is_empty());
    assert!(x(&engine, OURS) > 217.);
}

#[test]
fn it_goes_on_to_the_old_post_if_it_has_rolled_past_the_other_road() {
    // It could turn when the post changes, and there is a wall between once it
    // stands.
    let (mut engine, _, now) = on_the_road();
    let mut away = to_the_side();
    let points = (0..=30).map(|n| {
        let x = START + 4. * n as f32;
        [x, FLOOR, LINE_Z + 0.3 * (x - 120.).max(0.)]
    });
    away["points"] = json!(points.collect::<Vec<_>>());
    roads(&mut engine, vec![to_post(OURS, 0), away]);
    wall_beside(&mut engine, 170.);
    let now = until(&mut engine, now, 10_000, |engine| x(engine, OURS) > 153.);
    work_on(&mut engine, BESIDE_ROAD);
    let now = until(&mut engine, now, 5000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended new_post");
    let now = until(&mut engine, now, 3000, drives(OURS));
    assert_eq!(route_of(&engine, OURS), "road-4-0");
    assert!(has(6)(&engine));
    until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    let posts: Vec<_> = events(&engine, "new_post")
        .iter()
        .map(|row| row["objective"].clone())
        .collect();
    assert_eq!(posts, [json!(BESIDE_ROAD), json!(POST)]);
}

#[test]
fn a_post_that_changes_does_not_make_it_stand_longer() {
    let (mut engine, _) = landing(&ROUND_IT);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    // Somebody stops right ahead of it, where both roads are still one.
    let ahead = turned([0., 1., 0.], 90.);
    bring(&mut engine, THEIRS, [130., 3., LINE_Z], ahead);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(THEIRS, 0));
    let stood = until(&mut engine, now, 10_000, |engine| speed(engine, OURS) == 0.);
    let mut left = None;
    for (from, to, post) in [(0, 20, POST), (20, 35, BESIDE_ROAD), (35, 60, POST)] {
        work_on(&mut engine, post);
        let [from, to] = [from, to].map(|after: u64| stood + 1000 * after);
        run(&mut engine, from, to, |engine, ms| {
            if has(0)(engine) {
                left.get_or_insert(ms);
            }
        });
    }
    let stands = left.expect("nobody got out") - stood;
    assert!((25_000..=45_000).contains(&stands), "{stands}");
}

#[test]
fn near_the_end_of_its_road_it_is_there() {
    let ahead = || turned([0., 1., 0.], 90.);
    // Behind one that has arrived before it: they get out there.
    let (mut engine, _, now) = on_the_road();
    bring(&mut engine, THEIRS, [212., 3., LINE_Z], ahead());
    let now = until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    let stood = x(&engine, OURS);
    assert!((190. ..205.).contains(&stood), "{stood}");
    let now = until(&mut engine, now, 1000, has(1));
    until(&mut engine, now, 62_000, has(0));
    assert_eq!(over(&engine, OURS), ["arrived"]);

    // In the middle of the road it is in the way, and nothing has been reached.
    let (mut engine, _, now) = on_the_road();
    bring(&mut engine, THEIRS, [160., 3., LINE_Z], ahead());
    let now = until(&mut engine, now, 10_000, |engine| speed(engine, OURS) == 0.);
    run(&mut engine, now, now + 5000, |engine, _| {
        assert!(drives(OURS)(engine) && has(6)(engine));
    });

    // Their post is won when they are nearly there, also if the road to the next
    // one is right here.
    for near in [false, true] {
        let (mut engine, _, now) = on_the_road();
        if near {
            let mut on = to_the_side();
            let straight = (0..=25).map(|n| [START + 4. * n as f32, FLOOR, LINE_Z]);
            let aside = (1..=7).map(|n| [200. + 2.8 * n as f32, FLOOR, LINE_Z + 2.8 * n as f32]);
            on["points"] = json!(straight.chain(aside).collect::<Vec<_>>());
            roads(&mut engine, vec![to_post(OURS, 0), on]);
        }
        let now = until(&mut engine, now, 15_000, |engine| x(engine, OURS) > 185.);
        work_on(&mut engine, BESIDE_ROAD);
        let mut won = board();
        won.points[0].owner = Some(0);
        engine.set_bot_escalation_board(Some(won)).unwrap();
        until(&mut engine, now, 10_000, |engine| !drives(OURS)(engine));
        assert_eq!(states(&engine).last().unwrap(), "ended arrived");
        assert!(events(&engine, "new_post").is_empty());
        assert!(x(&engine, OURS) > 217.);
    }
}

/// A whole side starts in one crowd, and each squad walks to its own APC.
#[test]
fn a_bot_held_up_in_the_crowd_has_20_s_and_the_apc_does_not_wait_for_it() {
    let mut there = ROUND_IT.to_vec();
    there.push((SQUAD, 85., 110.));
    let (engine, bots) = landing(&there);
    let mut engine = walkable(engine);
    // Nobody walks here, so the last one gets no nearer.
    let of_the_last = |engine: &World, event| {
        let mut rows = events(engine, event);
        rows.retain(|row| row["object_index"] == bots[6]);
        rows
    };
    let sent = until(&mut engine, START_MS, 3000, |engine| {
        !of_the_last(engine, "assigned").is_empty()
    });
    let off = until(&mut engine, sent, 17_000, drives(OURS));
    assert!(has(6)(&engine), "{:#?}", rows(&engine));
    assert!(off - START_MS >= 15_000);
    let released = of_the_last(&engine, "released");
    assert_eq!(released.len(), 1);
    assert_eq!(released[0]["reason"], "set_off");

    // One that has the wheel to get to is replaced after that time.
    let (engine, bots) = landing(&[(SQUAD, 85., 110.)]);
    let mut engine = walkable(engine);
    run(&mut engine, START_MS, START_MS + 19_500, |_, _| {});
    assert!(
        events(&engine, "released").is_empty(),
        "{:#?}",
        rows(&engine)
    );
    run(&mut engine, START_MS + 19_500, START_MS + 21_500, |_, _| {});
    let released = events(&engine, "released");
    assert_eq!(released[0]["object_index"], bots[0]);
    assert_eq!(released[0]["reason"], "no_progress");
}

#[test]
fn it_goes_round_those_that_still_stand_at_their_start() {
    for stands in [true, false] {
        let (mut engine, _) = landing(&ROUND_IT);
        let mut round = round();
        round["parked"] = json!([THEIRS]);
        roads(
            &mut engine,
            vec![to_post(OURS, 0), round, to_post(THEIRS, 0)],
        );
        // Its place is on our road, farther on than ours looks when it sets off.
        let vehicles = engine.ground_vehicles.as_mut().unwrap();
        let mut vehicles = vehicles.creations_mut();
        let parked = vehicles.find(|vehicle| vehicle.index == THEIRS).unwrap();
        parked.position = position([START + 50., 3., LINE_Z]);
        drop(vehicles);
        let place = if stands { START + 50. } else { START + 90. };
        let level = turned([0., 1., 0.], 90.);
        bring(&mut engine, THEIRS, [place, 3., LINE_Z], level);
        until(&mut engine, START_MS, 5000, drives(OURS));
        let expected = format!("road-{OURS}-{}", u8::from(stands));
        assert_eq!(route_of(&engine, OURS), expected);
    }
}

#[test]
fn it_queues_for_40_s_behind_one_that_is_about_to_leave() {
    let (mut engine, _) = landing(&ROUND_IT);
    let ahead = turned([0., 1., 0.], 90.);
    bring(&mut engine, THEIRS, [START + 14., 3., LINE_Z], ahead);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(THEIRS, 0));
    let aboard = until(&mut engine, START_MS, 5000, has(6));
    let left = until(&mut engine, aboard, 45_000, has(0));
    assert_eq!(over(&engine, OURS), ["blocked"]);
    let queued = left - aboard;
    assert!((39_000..=42_000).contains(&queued), "{queued}");
}

/// No road leads past a vehicle that nobody is about to drive away.
#[test]
fn it_waits_for_no_vehicle_that_nobody_drives() {
    let ahead = || turned([0., 1., 0.], 90.);
    let (mut engine, _) = landing(&ROUND_IT);
    bring(&mut engine, THEIRS, [160., 3., LINE_Z], ahead());
    run(&mut engine, START_MS, START_MS + 10_000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && walkers(engine).is_empty());
    });
    // One with a player in it will move on.
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(THEIRS, 0));
    until(&mut engine, START_MS + 10_000, 5000, drives(OURS));
    assert_eq!(route_of(&engine, OURS), "road-4-0");

    // Another road leads round it.
    let (mut engine, _) = landing(&ROUND_IT);
    bring(&mut engine, THEIRS, [160., 3., LINE_Z], ahead());
    roads(&mut engine, vec![to_post(OURS, 0), round()]);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(route_of(&engine, OURS), "road-4-1");
    until(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
}

#[test]
fn an_apc_that_has_arrived_is_parked_though_its_gunner_stays() {
    let (mut engine, _) = landing(&ROUND_IT);
    let ahead = turned([0., 1., 0.], 90.);
    bring(&mut engine, THEIRS, [160., 3., LINE_Z], ahead);
    let theirs = engine.ground_runtime.as_ref().unwrap();
    let theirs = theirs.get(THEIRS).unwrap().key;
    let goal = Goal::Objective(POST);
    let crew = VehicleCrew::new(theirs, goal, at(START_MS));
    engine.bot_vehicles.crews.insert(THEIRS, crew);
    let road = |engine: &World| {
        let known = engine.vehicle_routes.as_ref().unwrap();
        known.to(OURS, goal).next().unwrap().clone()
    };
    let gets_past = |engine: &World| engine.gets_onto(OURS, &road(engine));
    // Its crew is about to drive it away, until it is there.
    assert!(gets_past(&engine));
    let here = road(&engine);
    engine.note_post_reached(theirs, &here);
    assert!(!gets_past(&engine));
    // It moves on to another post.
    let crew = engine.bot_vehicles.crews.get_mut(&THEIRS).unwrap();
    crew.goal = Goal::Objective(BESIDE_ROAD);
    assert!(gets_past(&engine));
}

#[test]
fn a_new_post_does_not_start_the_wait_over() {
    let (engine, _) = landing(&ROUND_IT);
    let key = engine
        .ground_runtime
        .as_ref()
        .unwrap()
        .get(OURS)
        .unwrap()
        .key;
    let mut crew = VehicleCrew::new(key, Goal::Objective(POST), at(START_MS));
    let since = Some(at(START_MS + 1000));
    crew.closed_by = Some(Wait::Vehicle(THEIRS));
    (crew.stuck_since, crew.closed_since) = (since, since);
    crew.take_to(Goal::Objective(BESIDE_ROAD), at(START_MS + 9000));
    assert_eq!((crew.stuck_since, crew.closed_since), (since, since));
    assert_eq!(crew.closed_by, Some(Wait::Vehicle(THEIRS)));
}

#[test]
fn apcs_without_collision_rules_refuse_startup() {
    let (mut engine, _) = landing(&[]);
    engine.vehicle_collision_rules = None;
    for (crews, expected) in [
        ("apcs", Err("v212_bot_apcs_need_vehicle_collision_rules")),
        (
            "turrets,apcs",
            Err("v212_bot_apcs_need_vehicle_collision_rules"),
        ),
        (
            "escorts,apcs",
            Err("v212_bot_escorts_need_vehicle_collision_rules"),
        ),
        ("turrets", Ok(())),
    ] {
        let opt_in = protocol_v212::OptIn::from_value(Some("1")).unwrap();
        engine.enable_protocol_1793(opt_in, dialect(crews).config());
        assert_eq!(engine.check_bot_crews(), expected, "{crews}");
    }
}

#[test]
fn match_configured_names_the_posts_an_apc_has_no_road_to() {
    let (mut engine, _) = landing(&[]);
    let said = |engine: &World, crews: &str| {
        let mut configured = json!({});
        engine.describe_bot_apcs(dialect(crews).config().bot_crews, &mut configured);
        configured
    };
    assert_eq!(said(&engine, "turrets,escorts"), json!({}));
    let mut both = said(&engine, "apcs");
    let guns = both["vehicle_guns_unusable"].take();
    assert_eq!(guns[0]["vehicle_index"], OURS);
    both.as_object_mut()
        .unwrap()
        .remove("vehicle_guns_unusable");
    assert_eq!(
        both,
        json!({"v212_bot_apcs":"on","apcs_without_route":[
            {"vehicle_index":OURS,"objectives":[NO_ROAD]},
            {"vehicle_index":THEIRS,"objectives":[BESIDE_ROAD, NO_ROAD]}]})
    );
    engine.vehicle_routes = None;
    assert_eq!(said(&engine, "apcs"), json!({"v212_bot_apcs":"no_routes"}));
    let mut spawns = spawns(&engine, 1);
    spawns.set_game_type_for_test(1);
    engine.spawn_catalog = Some(spawns);
    assert_eq!(
        said(&engine, "apcs"),
        json!({"v212_bot_apcs":"not_in_this_mode"})
    );
}

/// Everything a match with this setting sends, records and does in 25 s, in
/// which a player boards the squad's APC and takes the gun and the wheel. The
/// bots of both sides are free to do whatever they are set to.
fn whole_world(
    crews: Option<&str>,
    prepared: bool,
    timings: Option<&str>,
) -> (Vec<(u16, String)>, Vec<Value>, Vec<String>) {
    use crate::{
        protocol_v212::live::{Dialect, LiveConfig},
        spawn_progression::tests::ground_vehicle_runtime::domination_ground_driver::{
            client_packet, empty_update,
        },
    };
    let others = [
        (1, 110., 97.5),
        (ENEMIES, 200., 118.),
        (ENEMIES, 200., 122.),
    ];
    let (engine, _) = landing(&[&ROUND_IT[..], &others].concat());
    let mut engine = walkable(engine);
    let orders = &mut engine.bot_registry.director.squad_orders;
    orders.current.insert(1, Some(BESIDE_ROAD));
    let config = LiveConfig::default()
        .with_vehicles(Some("emplacement,turret,ground"), None, None)
        .and_then(|config| config.with_bot_crews(crews))
        .and_then(|config| config.with_vehicle_follow(timings))
        .and_then(|config| config.with_wheel_pause(timings));
    let opt_in = protocol_v212::OptIn::from_value(Some("1")).unwrap();
    engine.v212 = Some(Dialect::new(opt_in, config.unwrap()));
    if !prepared {
        engine.vehicle_routes = None;
    }
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.autonomous = true;
    let mut policy = crate::bot_objectives::ObjectivePolicy::bundled();
    // The clock of the machine is to decide nothing.
    policy.planning_slice_us = u64::MAX;
    policy.wave_planning_slice_us = u64::MAX;
    config.objective_policy = Some(policy);
    crate::bot_gunners::tests::vehicles::arm_apc(&mut engine, OURS);
    clear(&mut engine);
    engine.writer.clear();
    engine.world_tick_enabled = true;
    let client = engine.active.as_mut().unwrap();
    let player = client.reservation.player;
    client.ground_vehicle_batch = 0;
    client.emplacement_creation = None;
    let (mut sent, mut places) = (Vec::new(), Vec::new());
    let ask = |engine: &mut World, seat: u8, ms: u64| {
        let mut wire = 0x0216u16.to_be_bytes().to_vec();
        let vehicle = 0x0100_0000 | u32::from(OURS);
        for word in [vehicle, seat.into(), 0x0380_0000 | u32::from(player)] {
            wire.extend(word.to_be_bytes());
        }
        let mut reply = Response::success(format!("synthetic-seat-{ms}"));
        reply.messages = dispatch(engine, &wire, ms - 10).unwrap();
        engine.v212_outbound(engine.v212.unwrap(), &mut reply, at(ms - 10), 1);
        let seated = own_seat(engine) == Some(seat);
        let actor = engine.active.as_ref().unwrap();
        assert!(
            seated || crews.is_some_and(|crews| !crews.is_empty()),
            "{ms}: {:?}, {} lists",
            engine.last_gameplay_denial,
            actor.ground_vehicle_batch
        );
        reply.messages
    };
    for ms in (START_MS + 50..=START_MS + 25_000).step_by(50) {
        engine.active.as_mut().unwrap().last_event = at(ms);
        // Its first updates bring its client the vehicles.
        let mut messages = Vec::new();
        if ms - START_MS <= 500 {
            let sequence = engine.active.as_ref().unwrap().latest_owner_sequence + 1;
            let hello = empty_update(engine.wire_profile, sequence, ms as u32 - 20);
            messages = client_packet(&mut engine, player, &hello, ms - 20);
        }
        match ms - START_MS {
            1000 => {
                let beside = pose(&engine, OURS).position;
                walk_to(&mut engine, [beside.x, FLOOR, beside.z + 2.6], ms - 20);
                messages.extend(ask(&mut engine, 5, ms));
            }
            3000 => messages.extend(ask(&mut engine, GUN, ms)),
            6000 => messages.extend(ask(&mut engine, WHEEL, ms)),
            _ => {}
        }
        let done = engine.tick_world(at(ms), 1, format!("synthetic-{ms}"));
        assert!(done.ok, "{ms}: {:?}", done.error);
        let messages = messages.into_iter().chain(done.messages);
        sent.extend(messages.map(|message| (message.player_id, message.payload_hex)));
        for (index, bot) in &engine.bot_registry.bots {
            let runtime = bot.target.runtime.unwrap();
            places.push(format!(
                "{ms} {index} {:?} {:?}",
                runtime.position, bot.seat
            ));
        }
    }
    let log = String::from_utf8(engine.writer).unwrap();
    let rows = log.lines().map(|line| {
        let mut row: Value = serde_json::from_str(line).unwrap();
        without_timings(&mut row);
        row
    });
    (sent, rows.collect(), places)
}

/// Leaves out how long the machine took, and how often that was too long.
fn without_timings(row: &mut Value) {
    match row {
        Value::Object(fields) => {
            fields.retain(|name, _| !name.ends_with("_us") && name != "slow_ticks_over_2ms");
            fields.values_mut().for_each(without_timings);
        }
        Value::Array(rows) => rows.iter_mut().for_each(without_timings),
        _ => {}
    }
}

/// Without bot crews a match is what it was before there were any, to the byte:
/// the roads in the data and the timings of the new drivers count for nothing.
#[test]
fn without_crews_a_whole_world_sends_records_and_does_the_same() {
    let base = whole_world(None, false, Some("0"));
    assert!(base.0.len() > 100, "{}", base.0.len());
    let shots = |row: &&Value| row["op"] == "bot_firearm_shot";
    assert!(base.1.iter().filter(shots).count() > 10);
    for (crews, prepared, timings) in [
        (None, true, Some("0")),
        (None, true, None),
        (Some(""), true, None),
    ] {
        let same = whole_world(crews, prepared, timings);
        assert!(
            same.0 == base.0,
            "{crews:?} {prepared} {timings:?}: packets"
        );
        let other = same.1.iter().zip(&base.1).find(|(same, base)| same != base);
        assert!(
            same.1 == base.1,
            "{crews:?} {prepared} {timings:?}: {} and {} records, first {other:?}",
            same.1.len(),
            base.1.len()
        );
        assert!(same.2 == base.2, "{crews:?} {prepared} {timings:?}: places");
    }
    // With them the same scene is another one.
    let with = whole_world(Some("apcs"), true, None);
    assert!(with.0 != base.0 && with.2 != base.2);
}

#[test]
fn parking_route_frees_when_a_queued_wreck_clears() {
    let (mut engine, _) = landing(&ROUND_IT);
    as_truck(&mut engine, [112., 3., LINE_Z]);
    let road = engine
        .vehicle_routes
        .as_ref()
        .unwrap()
        .of(OURS)
        .next()
        .unwrap()
        .clone();
    let runtime = engine.ground_runtime.as_mut().unwrap();
    runtime.as_motor_pool(APC);
    let key = runtime.get(APC).unwrap().key;
    runtime
        .configure(
            key,
            ground::Capabilities {
                destruction: Some(ground::Destruction {
                    damage: 40.,
                    full_radius: 8.,
                    half_radius: 4.,
                }),
                hulk_template: Some("invented-vehicle".into()),
                wreck_fades: Some(ground::WreckFades {
                    fx_seconds: 4.,
                    hulk_seconds: 1.,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    runtime.apply_lethal(key, u32::MAX, false).unwrap();
    runtime.update(key, 0., 10000).unwrap();
    runtime.update(key, 0., 20000).unwrap();
    runtime.admit_queued_respawn(key).unwrap();
    assert_eq!(engine.parked_on(OURS, &road), Some(APC));
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .expire_wreck(key, 15000, 20000)
        .unwrap();
    assert_eq!(engine.parked_on(OURS, &road), None);
}
