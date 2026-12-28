//! SYNTHETIC: a player has left the APC of a squad beside its road, on the
//! crews' floor, with its nose at something it can neither pass nor climb.
use super::*;
use crate::{bot_structure_collision::StructureObstacles, bot_vehicles::crews::OFF_THE_ROAD};

#[path = "bot_vehicles_steeper_tests.rs"]
mod steeper;

/// Where it was left: 9 m to the left of the road.
const LEFT_X: f32 = 118.;
const LEFT_Z: f32 = LINE_Z + 9.;
type Box = ([f64; 3], [f64; 3]);

/// The way it points, 90 degrees being down the road.
fn facing(degrees: f32) -> [f32; 4] {
    turned([0., 1., 0.], degrees)
}

/// Something 0.9 m high right before its nose, with it down the road.
fn at_its_nose() -> Box {
    let x = f64::from(LEFT_X) + HALF[1] + 0.3;
    let z = f64::from(LEFT_Z);
    ([x, 2., z - 1.5], [x + 1., 2.9, z + 1.5])
}

/// So far behind it across its whole width.
fn wall_behind(metres: f64) -> Box {
    let x = f64::from(LEFT_X) - HALF[1] - metres;
    let z = f64::from(LEFT_Z);
    ([x - 0.5, 2., z - 3.], [x, 5., z + 3.])
}

/// Something at its nose, and on the road where steeper ways from a little farther
/// back would get to that.
fn at_its_nose_and_on_the_road() -> [Box; 3] {
    let [x, z] = [f64::from(LEFT_X), f64::from(LINE_Z)];
    let on_the_road = ([x + 13., 2., z], [x + 14., 2.9, z + 1.5]);
    [floor(), at_its_nose(), on_the_road]
}

fn floor() -> Box {
    ([40., 1., 70.], [260., f64::from(FLOOR), 130.])
}

fn solid(engine: &mut World, boxes: &[Box]) {
    engine.collision_world = Some(mesh(engine.map_name(), boxes));
}

/// The squad's bots sit in the APC, which a player has driven here.
fn left_here(assaults: bool, boxes: &[Box], degrees: f32) -> (World, Vec<u16>, u64) {
    let (mut engine, bots) = if assaults {
        assault(&ROUND_IT)
    } else {
        landing(&ROUND_IT)
    };
    let now = until(&mut engine, START_MS, 5000, has(6));
    engine.stop_vehicle(OURS, at(now), 1).unwrap();
    solid(&mut engine, boxes);
    put_vehicle(&mut engine, OURS, [LEFT_X, 3., LEFT_Z], facing(degrees));
    engine.writer.clear();
    (engine, bots, now)
}

fn started_back(engine: &World) -> Option<f64> {
    let rows = records(engine, "bot_drive");
    let mut back = rows
        .iter()
        .filter_map(|row| row["straight_back_m"].as_f64());
    back.next()
}

/// The parts of a record of why it stays: the reason and the room for each road.
fn no_way_back(engine: &World) -> Vec<(String, f64)> {
    let rows = events(engine, "no_way_back");
    let roads = rows.iter().flat_map(|row| row["roads"].as_array().unwrap());
    roads
        .map(|road| {
            let why = road["why"].as_str().unwrap().to_owned();
            (why, road["room_behind_m"].as_f64().unwrap())
        })
        .collect()
}

#[test]
fn one_with_its_nose_at_something_backs_up_and_drives_on() {
    // Its nose along the road, to the road, and away from it.
    for (assaults, degrees) in [(true, 90.), (false, 90.), (true, 130.), (true, 20.)] {
        let (sin, cos) = f64::from(degrees - 90.).to_radians().sin_cos();
        // The thing at its nose, turned with it.
        let far = HALF[1] + 0.8;
        let [x, z] = [f64::from(LEFT_X) + far * cos, f64::from(LEFT_Z) - far * sin];
        let thing = ([x - 0.5, 2., z - 0.5], [x + 0.5, 2.9, z + 0.5]);
        let (mut engine, _, now) = left_here(assaults, &[floor(), thing], degrees);
        let there = [f64::from(LEFT_X), f64::from(LEFT_Z)];
        let mut farthest = 0_f64;
        let mut straight = true;
        run(&mut engine, now, now + 60_000, |engine, _| {
            let body = road::outline_of(pose(engine, OURS), HALF);
            assert!(gap(&body, [x, z]) > 0.1, "{degrees}");
            if started_back(engine).is_some() && states(engine).len() < 3 {
                let at = pose(engine, OURS).position;
                let [dx, dz] = [f64::from(at.x) - there[0], f64::from(at.z) - there[1]];
                straight &= (dx * sin + dz * cos).abs() < 0.05;
                farthest = farthest.max(-dx * cos + dz * sin);
            }
        });
        let metres = started_back(&engine).unwrap_or_else(|| panic!("{:#?}", rows(&engine)));
        assert!(straight && (1. ..=15.).contains(&metres), "{metres}");
        assert!((farthest - metres).abs() < 0.3, "{farthest} {metres}");
        assert_eq!(states(&engine).last().unwrap(), "ended arrived");
        assert!(events(&engine, "no_way_back").is_empty());
    }
}

#[test]
fn it_goes_back_no_farther_than_to_the_first_place_with_a_way() {
    let (mut engine, _, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    let now = until(&mut engine, now, 10_000, drives(OURS));
    let metres = started_back(&engine).unwrap();
    engine.end_trip(OURS, "stopped", at(now), 1).unwrap();
    let road = engine.vehicle_routes.as_ref().unwrap();
    let road = road.to(OURS, Goal::BunkerLine).next().unwrap().clone();
    let ways: Vec<_> = (0..=metres as u8)
        .map(|back| {
            let x = LEFT_X - f32::from(back);
            put_vehicle(&mut engine, OURS, [x, 3., LEFT_Z], facing(90.));
            for _ in 0..20 {
                engine.bot_vehicles.ways.next_tick(at(now + 5000));
                engine.look_at_way(OURS, &road);
                engine.look_on();
            }
            // The steeper ways are only for where it was left.
            engine.drives_on_from_beside(OURS, &road)
                && engine.clear_run_in(OURS, &road) == Some(5.)
        })
        .collect();
    let (last, others) = ways.split_last().unwrap();
    assert!(*last && !others.contains(&true), "{ways:?}");
}

#[test]
fn one_that_can_go_forward_does_not_back_up() {
    let (mut engine, _, now) = left_here(true, &[floor()], 90.);
    run(&mut engine, now, now + 40_000, |engine, _| {
        assert!(x(engine, OURS) >= LEFT_X - 0.01);
    });
    assert_eq!(started_back(&engine), None);
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
}

#[test]
fn without_a_way_the_crew_gets_out_at_once_and_nobody_is_called() {
    let hole = |from: f64| {
        let x = f64::from(LEFT_X) - HALF[1] - from;
        vec![
            ([40., 1., 70.], [x - 1.5, f64::from(FLOOR), 130.]),
            ([x, 1., 70.], [260., f64::from(FLOOR), 130.]),
        ]
    };
    let z = f64::from(LEFT_Z);
    let step = |x: f64| ([x - 3., 2., z - 3.], [x, 3., z + 3.]);
    let drop = |x: f64| {
        vec![
            ([40., 0., 70.], [x, 1., 130.]),
            ([x, 1., 70.], [260., f64::from(FLOOR), 130.]),
        ]
    };
    let rear = f64::from(LEFT_X) - HALF[1];
    let cases = [
        // What is behind it, and the room it leaves less 1.5 m.
        (vec![floor(), wall_behind(1.)], 0.),
        (vec![floor(), wall_behind(3.2)], 1.5),
        (hole(2.7), 1.),
        (vec![floor(), step(rear - 2.2)], 0.5),
        (drop(rear - 2.2), 0.5),
    ];
    for (mut boxes, room) in cases {
        boxes.push(at_its_nose());
        let (mut engine, _, now) = left_here(true, &boxes, 90.);
        until(&mut engine, now, 1500, has(0));
        assert_eq!(over(&engine, OURS), ["off_the_road"]);
        assert_eq!(no_way_back(&engine), [("ground".to_owned(), room)]);
        run(&mut engine, now, now + 130_000, |engine, _| {
            assert!(!drives(OURS)(engine) && events(engine, "called").is_empty());
        });
        assert_eq!(x(&engine, OURS), LEFT_X);
        assert_eq!(events(&engine, "no_way_back").len(), 1);
    }
}

#[test]
fn what_stands_or_waits_behind_it_holds_it() {
    let boxes = [floor(), at_its_nose()];
    // A teammate it would touch: it waits for them and goes on.
    let (mut engine, bots, now) = left_here(true, &boxes, 90.);
    let mate = another_bot(&mut engine, bots[0], 1);
    let behind = [LEFT_X - HALF[1] as f32 - 2., FLOOR, LEFT_Z];
    let health = engine.bot_registry.bots[&mate].health;
    run(&mut engine, now, now + 8000, |engine, _| {
        stand(engine, mate, behind);
        let body = road::outline_of(pose(engine, OURS), HALF);
        assert!(gap(&body, [behind[0], behind[2]].map(f64::from)) > 0.5);
    });
    assert!(drives(OURS)(&engine) && speed(&engine, OURS) == 0.);
    stand(&mut engine, mate, AWAY);
    until(&mut engine, now + 8000, 60_000, |engine| {
        states(engine).last().unwrap() == "ended arrived"
    });
    assert_eq!(engine.bot_registry.bots[&mate].health, health);
    // Another vehicle: they give up after a while as for any blockage, and come
    // back when it is gone.
    let (mut engine, _, now) = left_here(true, &boxes, 90.);
    let other = [LEFT_X - 2. * HALF[1] as f32 - 1., 3., LEFT_Z];
    bring(&mut engine, OTHER, other, facing(90.));
    run(&mut engine, now, now + 29_000, |engine, _| {
        assert!(has(6)(engine) && !drives(OURS)(engine));
    });
    until(&mut engine, now + 29_000, 5000, has(0));
    assert_eq!(over(&engine, OURS), ["blocked"]);
    assert_eq!(x(&engine, OURS), LEFT_X);
}

#[test]
fn a_player_who_takes_the_wheel_on_the_way_back_has_the_apc() {
    let (mut engine, _, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    let now = until(&mut engine, now, 10_000, |engine| {
        x(engine, OURS) < LEFT_X - 0.5
    });
    join(&mut engine, SQUAD);
    let driver = seats(&engine, OURS)[0].1;
    engine.vacate_bot_seat(driver);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, WHEEL));
    run(&mut engine, now, now + 1000, |_, _| {});
    let there = pose(&engine, OURS);
    run(&mut engine, now + 1000, now + 30_000, |engine, _| {
        assert!(!drives(OURS)(engine) && pose(engine, OURS) == there);
    });
}

/// A player waits in the back of the APC, which stands in front of something and
/// before a wall, until a bot would have been called.
fn waits_without_a_way() -> (World, u64) {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    // The squad's time to itself runs while the APC is at its start.
    nobody_comes(&mut engine, START_MS, START_MS + 1000);
    solid(&mut engine, &[floor(), at_its_nose(), wall_behind(1.)]);
    engine = walkable(engine);
    put_vehicle(&mut engine, OURS, [LEFT_X, 3., LEFT_Z], facing(90.));
    nobody_comes(&mut engine, START_MS + 1000, CALLED_MS + 30_000);
    (engine, CALLED_MS + 30_000)
}

#[test]
fn nobody_is_called_for_a_player_without_a_way_and_the_record_says_why() {
    let (engine, _) = waits_without_a_way();
    assert_eq!(no_way_back(&engine), [("ground".to_owned(), 0.)]);
    let row = &events(&engine, "no_way_back")[0];
    assert_eq!(
        (&row["for"], &row["roads"][0]["route"]),
        (&json!("bunker_line"), &json!(format!("line-{OURS}-0")))
    );
    assert!(when(row) >= CALLED_MS && when(row) < CALLED_MS + 5000);
    // Only once.
    let others = events(&engine, "nobody_comes");
    assert!(others.is_empty(), "{others:#?}");
}

#[test]
fn a_post_nobody_gets_a_player_to_is_named_too() {
    // The bunker has fallen, and there is no other road than the one to the post.
    let (mut engine, _) = aboard(BACK, &AHEAD);
    now_are(&mut engine, &[(BUNKER, Completed), (GATE, Completed)]);
    roads(&mut engine, vec![to_capture()]);
    solid(&mut engine, &[floor(), at_its_nose(), wall_behind(1.)]);
    put_vehicle(&mut engine, OURS, [LEFT_X, 3., LEFT_Z], facing(90.));
    nobody_comes(&mut engine, START_MS, CALLED_MS + 5000);
    assert_eq!(no_way_back(&engine), [("ground".to_owned(), 0.)]);
    assert_eq!(events(&engine, "no_way_back")[0]["for"], json!("post"));
}

#[test]
fn a_place_is_told_once_for_each_goal_it_has_no_way_to() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    now_are(&mut engine, &[(BUNKER, Completed), (GATE, Completed)]);
    let other = straight(OURS, 0, json!({"objective":BESIDE_ROAD}), 180.);
    roads(&mut engine, vec![to_capture(), other]);
    solid(&mut engine, &[floor(), at_its_nose(), wall_behind(1.)]);
    put_vehicle(&mut engine, OURS, [LEFT_X, 3., LEFT_Z], facing(90.));
    // The squad is sent on to the other point and back again.
    let mut now = START_MS;
    for (point, ms) in [(POST, 75_000), (BESIDE_ROAD, 20_000), (POST, 20_000)] {
        work_on(&mut engine, point);
        nobody_comes(&mut engine, now, now + ms);
        now += ms;
    }
    let rows = events(&engine, "no_way_back");
    let goals: Vec<_> = rows.iter().map(|row| row["objective"].clone()).collect();
    assert_eq!(goals, [POST, BESIDE_ROAD]);
    let others = events(&engine, "nobody_comes");
    assert!(others.is_empty(), "{others:#?}");
}

#[test]
fn one_a_player_moves_again_is_looked_at_anew_at_once() {
    // Out of the crew's hands a moment ago.
    let boxes = [floor(), at_its_nose(), wall_behind(1.)];
    let (engine, _, now) = left_here(true, &boxes, 90.);
    let mut engine = walkable(engine);
    let now = live(&mut engine, now, 1500, has(0));
    let road = engine.vehicle_routes.as_ref().unwrap();
    let road = road.to(OURS, Goal::BunkerLine).next().unwrap().clone();
    assert_eq!(engine.hindrance(OURS, &road), Some(OFF_THE_ROAD));
    let seat = in_seat(OURS, WHEEL);
    engine
        .player_took_vehicle_seat(None, seat, at(now), 1)
        .unwrap();
    put_vehicle(
        &mut engine,
        OURS,
        [START + 4., 3., LINE_Z + 4.],
        facing(90.),
    );
    engine.hindrance(OURS, &road);
    live(&mut engine, now, 1000, |engine| {
        events(engine, "called").len() == 1
    });
    assert_eq!(engine.hindrance(OURS, &road), None);
    // The same with a player who waits.
    let (mut engine, now) = waits_without_a_way();
    put_vehicle(
        &mut engine,
        OURS,
        [START + 4., 3., LINE_Z + 4.],
        facing(90.),
    );
    live(&mut engine, now, 1000, |engine| {
        events(engine, "called").len() == 1
    });
}

#[test]
fn one_that_stands_on_a_road_of_its_own_does_not_back_up_for_another() {
    // Bots left it there. Its road to the line leads by 9 m beside it, and
    // something is before its nose.
    let (mut engine, _, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    let mut post = to_capture();
    post["points"] = points(START, 220., LEFT_Z);
    roads(&mut engine, vec![post, to_line(0, LINE_END)]);
    run(&mut engine, now, now + 5000, |engine, _| {
        assert!(has(6)(engine) && !drives(OURS)(engine));
    });
    assert!(events(&engine, "no_way_back").is_empty());
    assert_eq!(over(&engine, OURS), [] as [Value; 0]);
}

#[test]
fn one_place_behind_it_is_looked_at_in_a_tick() {
    // Each look takes milliseconds.
    let (mut engine, _, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    let now = until(&mut engine, now, 1000, |engine| {
        engine.bot_vehicles.ways.has_looked()
    });
    let mut looks = 0;
    run(&mut engine, now, now + 3000, |engine, _| {
        let looked = engine.bot_vehicles.ways.has_looked();
        looks += u32::from(looked && !drives(OURS)(engine));
    });
    let metres = started_back(&engine).unwrap();
    assert!(
        metres >= 5. && f64::from(looks) >= metres,
        "{looks} {metres}"
    );
}

#[test]
fn a_known_place_behind_it_counts_until_a_change_far_away_has_been_looked_at() {
    let (mut engine, bots, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    // It would set off otherwise.
    let driver = engine.bot_driver(OURS).unwrap().bot;
    engine.vacate_bot_seat(driver);
    for bot in bots {
        engine.bot_registry.bots.get_mut(&bot).unwrap().health = 0;
    }
    let road = engine.vehicle_routes.as_ref().unwrap();
    let road = road.to(OURS, Goal::BunkerLine).next().unwrap().clone();
    assert_eq!(engine.hindrance(OURS, &road), Some(OFF_THE_ROAD));
    let there = |engine: &World| engine.straight_back(OURS, &road).map(|out| out.metres);
    let now = until(&mut engine, now, 2000, |engine| there(engine).is_some());
    let metres = there(&engine);
    // Something is built, first far away, then right behind it.
    let place = |engine: &mut World, key, solid: Box| {
        let its = mesh(engine.map_name(), &[solid]);
        let origin = dynamic_collision::Pose::at([0.; 3]);
        let placed = vec![("hulk-9".to_owned(), origin, its)];
        let placed = StructureObstacles::from_surfaces(key, placed);
        let world = engine.collision_world.as_mut().unwrap();
        world.set_bot_structures(Some(Arc::new(placed)));
    };
    place(&mut engine, (1, 3), ([50., 2., 75.], [51., 5., 76.]));
    assert_eq!(there(&engine), metres);
    run(&mut engine, now, now + 2000, |engine, _| {
        assert_eq!(there(engine), metres);
    });
    place(&mut engine, (1, 4), wall_behind(1.));
    run(&mut engine, now + 2000, now + 4000, |_, _| {});
    assert_eq!(there(&engine), None);
}

// ---- When it is looked, and how often ------------------------------------

/// The vehicle is reported this much farther along.
fn rolls(engine: &mut World, metres: f32, ms: u64) {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let known = runtime.get(OURS).unwrap();
    let (key, mut pose) = (known.key, known.pose);
    pose.position.x += metres;
    runtime.drive(key, pose, 0., false, ms).unwrap();
}

/// How often it is looked in each tick while something happens to it.
fn looks(engine: &mut World, now: u64, ms: u64, mut each: impl FnMut(&mut World, u64)) -> Vec<u32> {
    let mut looks = Vec::new();
    run(engine, now, now + ms, |engine, ms| {
        looks.push(engine.bot_vehicles.ways.looks());
        each(engine, ms);
    });
    looks
}

fn road_to_line(engine: &World) -> Arc<Route> {
    let roads = engine.vehicle_routes.as_ref().unwrap();
    roads.to(OURS, Goal::BunkerLine).next().unwrap().clone()
}

/// The first one that needs nothing opened.
fn open_road(engine: &World) -> Arc<Route> {
    let mut roads = engine.vehicle_routes.as_ref().unwrap().of(OURS);
    let open = |road: &&Arc<Route>| road.needs.is_empty();
    roads.find(open).unwrap().clone()
}

/// So that nobody sets off.
fn nobody_lives(engine: &mut World, bots: Vec<u16>) {
    let driver = engine.bot_driver(OURS).unwrap().bot;
    engine.vacate_bot_seat(driver);
    for bot in bots {
        engine.bot_registry.bots.get_mut(&bot).unwrap().health = 0;
    }
}

fn placed(engine: &mut World, revision: u32, solid: &[Box]) {
    let origin = dynamic_collision::Pose::at([0.; 3]);
    let its = mesh(engine.map_name(), solid);
    let all = vec![("hulk-9".to_owned(), origin, its)];
    let all = StructureObstacles::from_surfaces((1, revision), all);
    let world = engine.collision_world.as_mut().unwrap();
    world.set_bot_structures(Some(Arc::new(all)));
}

#[test]
fn nothing_is_looked_at_while_a_player_has_the_wheel() {
    for assaults in [true, false] {
        let (mut engine, _, now) = left_here(assaults, &[floor()], 90.);
        // It was driven there: the squad's 60 s are for one nobody has driven.
        rolls(&mut engine, 4., now);
        put_vehicle(&mut engine, OURS, [START, 3., LEFT_Z], facing(90.));
        join(&mut engine, SQUAD);
        let driver = seats(&engine, OURS)[0].1;
        engine.vacate_bot_seat(driver);
        engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, WHEEL));
        let road = open_road(&engine);
        let runtime = engine.ground_runtime.as_mut().unwrap();
        runtime.begin_driver(OURS, now).unwrap();
        // 9 m/s along the road, 9 m beside it, as their client reports it.
        let driving = looks(&mut engine, now, 4000, |engine, ms| {
            let throttle = (ms == now + 50).then_some(-1.);
            let mut place = pose(engine, OURS).position;
            place.x += 0.4375;
            send_report(engine, OURS, place, throttle, ms);
        });
        assert_eq!(driving, [0; 80], "{assaults}");
        // It stands, and the player still sits there, whoever asks.
        let now = now + 4000;
        let waiting = looks(&mut engine, now, 4000, |engine, ms| {
            engine.hindrance(OURS, &road);
            rolls(engine, 0., ms);
        });
        assert_eq!(waiting, [0; 80], "{assaults}");
        assert!(has(5)(&engine), "{:#?}", rows(&engine));
        // The bots drive on once the player has gone.
        engine.active.as_mut().unwrap().ground_seat = None;
        let gone = looks(&mut engine, now + 4000, 1000, |_, _| {});
        assert!(gone.contains(&1));
        arrives(&mut engine, now + 5000);
    }
}

#[test]
fn nothing_is_looked_at_while_it_rolls_without_a_driver() {
    for assaults in [true, false] {
        let (mut engine, bots, now) = left_here(assaults, &[floor()], 90.);
        nobody_lives(&mut engine, bots);
        put_vehicle(&mut engine, OURS, [START, 3., LEFT_Z], facing(90.));
        let road = open_road(&engine);
        rolls(&mut engine, 0., now);
        rolls(&mut engine, 0.45, now);
        let rolling = looks(&mut engine, now, 3000, |engine, ms| {
            engine.hindrance(OURS, &road);
            rolls(engine, 0.45, ms);
        });
        assert_eq!(rolling, [0; 60], "{assaults}");
        rolls(&mut engine, 0., now + 3000);
        let stands = looks(&mut engine, now + 3000, 500, |engine, _| {
            engine.hindrance(OURS, &road);
        });
        assert!(stands.contains(&1));
        assert_eq!(engine.hindrance(OURS, &road), None);
    }
}

#[test]
fn several_roads_are_looked_at_one_in_a_tick() {
    let (mut engine, bots, now) = left_here(true, &[floor()], 90.);
    nobody_lives(&mut engine, bots);
    let lines = (0..4).map(|n| to_line(n, LINE_END));
    roads(&mut engine, lines.collect());
    let known = engine.vehicle_routes.as_ref().unwrap();
    let lines: Vec<_> = known.of(OURS).cloned().collect();
    let looks = looks(&mut engine, now, 2000, |engine, _| {
        // All in the same tick, at a new place.
        for road in &lines {
            engine.hindrance(OURS, road);
        }
    });
    assert_eq!(looks.iter().max(), Some(&1), "{looks:?}");
    assert!(looks.iter().sum::<u32>() >= 4, "{looks:?}");
    for road in &lines {
        assert_eq!(engine.hindrance(OURS, road), None);
    }
}

#[test]
fn it_keeps_its_goal_until_its_roads_have_been_looked_at() {
    // The road to the bunker line is clear at once, the one to its post only from
    // farther back.
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(BUNKER, Completed), (GATE, Completed)]);
    let mut line = to_line(0, LINE_END);
    line["points"] = points(START, LINE_END, LEFT_Z + 9.);
    roads(&mut engine, vec![to_capture(), line]);
    let now = until(&mut engine, START_MS, 5000, has(6));
    engine.stop_vehicle(OURS, at(now), 1).unwrap();
    let between = ([140., 2., 105.2], [141., 5., 105.7]);
    let in_steeper_ways = ([138., 2., 100.], [139., 5., 101.]);
    solid(&mut engine, &[floor(), between, in_steeper_ways]);
    put_vehicle(&mut engine, OURS, [LEFT_X, 3., LEFT_Z], facing(90.));
    arrives(&mut engine, now);
    assert_eq!(goes_to(&engine), ["post"]);
    assert!(started_back(&engine).is_some());
}

#[test]
fn a_long_way_over_is_looked_at_in_several_ticks() {
    // As far off as bots drive on from.
    let wide = ([40., 1., 70.], [260., f64::from(FLOOR), 140.]);
    let (mut engine, _, now) = left_here(true, &[wide], 90.);
    put_vehicle(&mut engine, OURS, [START, 3., LINE_Z + 28.], facing(90.));
    let mut before = 0;
    let looks = looks(&mut engine, now, 12_000, |engine, _| {
        before += u32::from(!drives(OURS)(engine) && x(engine, OURS) == START);
    });
    // With the tick in which it sets off.
    let looks = &looks[..=before as usize];
    assert!(looks.iter().sum::<u32>() > 1, "{looks:?}");
    assert_eq!(looks.iter().max(), Some(&1), "{looks:?}");
    assert!(z(&engine, OURS) < LINE_Z + 20.);
}

#[test]
fn the_crew_of_an_escort_leaves_at_once_when_none_of_its_roads_has_a_way() {
    let (mut engine, _) = camp(&BESIDE);
    let to_there: Vec<_> = (0..4).map(|n| to_delivery(&engine, ESCORT, n)).collect();
    roads(&mut engine, to_there);
    let now = until(&mut engine, START_MS, 5000, full(ESCORT));
    solid(&mut engine, &[floor(), at_its_nose(), wall_behind(1.)]);
    put_vehicle(&mut engine, ESCORT, [LEFT_X, 3., LEFT_Z], facing(90.));
    engine.writer.clear();
    // A quarter of a second later if it asked for one after the other.
    until(&mut engine, now, 1300, |engine| {
        engine.bots_aboard(ESCORT).count() == 0
    });
    assert_eq!(no_way_back(&engine).len(), 4);
}

#[test]
fn a_vehicle_just_behind_the_last_place_holds_it_before_it_sets_off() {
    let (mut engine, bots, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    nobody_lives(&mut engine, bots);
    let road = road_to_line(&engine);
    let mut now = until(&mut engine, now, 2000, |engine| {
        engine.hindrance(OURS, &road).is_none()
    });
    let metres = engine.way_out(OURS, &road).unwrap().metres as f32;
    // It keeps 1.5 m clear behind it.
    let holds = Some(Wait::Vehicle(OTHER));
    for (room, wait) in [(0.3, holds), (1.3, holds), (1.8, None)] {
        let other = LEFT_X - 2. * HALF[1] as f32 - metres - room;
        bring(&mut engine, OTHER, [other, 3., LEFT_Z], facing(90.));
        run(&mut engine, now, now + 500, |_, _| {});
        now += 500;
        assert_eq!(engine.hindrance(OURS, &road), wait, "{room}");
    }
}

#[test]
fn a_change_that_cannot_open_a_way_is_not_looked_at() {
    // Too high to look over, so the map is in the way whatever is built.
    let ([x0, y0, z0], [x1, _, z1]) = at_its_nose();
    let high = ([x0, y0, z0], [x1, 5., z1]);
    let far_away = ([50., 2., 75.], [51., 5., 76.]);
    let beside = ([140., 2., 109.4], [141., 5., 110.]);
    for (nose, built) in [(at_its_nose(), far_away), (high, beside)] {
        let boxes = [floor(), nose, wall_behind(1.)];
        let (mut engine, bots, now) = left_here(true, &boxes, 90.);
        nobody_lives(&mut engine, bots);
        let road = road_to_line(&engine);
        let nowhere = |engine: &World| engine.no_way_back(OURS, Goal::BunkerLine).is_some();
        let mut now = until(&mut engine, now, 2000, |engine| {
            engine.hindrance(OURS, &road);
            nowhere(engine)
        });
        for revision in 3..6 {
            placed(&mut engine, revision, &[built]);
            let looks = looks(&mut engine, now, 1000, |engine, _| {
                engine.hindrance(OURS, &road);
            });
            assert_eq!(looks, [0; 20], "{revision}");
            assert!(nowhere(&engine));
            now += 1000;
        }
    }
}

#[test]
fn a_change_that_opens_a_way_is_looked_at() {
    // What is behind it was built.
    let boxes = [floor(), at_its_nose()];
    let (mut engine, _, now) = left_here(true, &boxes, 90.);
    placed(&mut engine, 3, &[wall_behind(1.)]);
    until(&mut engine, now, 1500, has(0));
    assert_eq!(no_way_back(&engine), [("ground".to_owned(), 0.)]);
    engine
        .collision_world
        .as_mut()
        .unwrap()
        .set_bot_structures(None);
    let road = road_to_line(&engine);
    until(&mut engine, now + 1500, 2000, |engine| {
        engine.hindrance(OURS, &road).is_none()
    });
}

#[test]
fn it_does_not_back_up_because_of_a_vehicle_ahead() {
    // Also where it would have, before what was built there had gone.
    for built in [false, true] {
        let (mut engine, bots, now) = left_here(true, &[floor()], 90.);
        nobody_lives(&mut engine, bots);
        let road = road_to_line(&engine);
        let back = |engine: &World| {
            let holds = engine.hindrance(OURS, &road).is_some();
            let out = engine.way_out(OURS, &road);
            (holds, out.is_some_and(|out| out.metres > 0.))
        };
        let mut now = now;
        if built {
            let ([x0, y0, z0], [x1, _, z1]) = at_its_nose();
            placed(&mut engine, 3, &[([x0, y0, z0], [x1, 5., z1])]);
            now = until(&mut engine, now, 2000, |engine| back(engine).1);
            let world = engine.collision_world.as_mut().unwrap();
            world.set_bot_structures(None);
        }
        // From near its nose to where it is too far off to matter.
        let mut held = Vec::new();
        for metres in 0..60 {
            let ahead = LEFT_X + 2. * HALF[1] as f32 + 1. + 0.5 * metres as f32;
            bring(&mut engine, OTHER, [ahead, 3., LEFT_Z - 2.], facing(90.));
            run(&mut engine, now, now + 500, |engine, _| {
                back(engine);
            });
            now += 500;
            let (holds, backs) = back(&engine);
            assert!(!backs, "{built} {ahead}");
            held.push(holds);
        }
        assert!(held.contains(&true) && held.contains(&false), "{held:?}");
    }
}

// ---- On the way back -----------------------------------------------------

/// Half a metre back, with everybody aboard.
fn goes_back(engine: &mut World, now: u64) -> u64 {
    until(engine, now, 10_000, |engine| x(engine, OURS) < LEFT_X - 0.5)
}

fn arrives(engine: &mut World, now: u64) {
    until(engine, now, 90_000, |engine| {
        states(engine)
            .last()
            .is_some_and(|state| state == "ended arrived")
    });
}

/// It stands so near the first place with a way that it is there in a few
/// seconds.
fn stands_nearer(engine: &mut World) {
    put_vehicle(engine, OURS, [LEFT_X - 8., 3., LEFT_Z], facing(90.));
}

/// It has gone back to where it was to.
fn has_gone_back(engine: &mut World, now: u64) -> u64 {
    until(engine, now, 15_000, |engine| {
        states(engine)
            .last()
            .is_some_and(|state| state == "ended backed_out")
    })
}

/// When it has set off, and whether that was to go back.
fn starts(engine: &World) -> Vec<(u64, bool)> {
    let rows = records(engine, "bot_drive");
    let started = rows.iter().filter(|row| row["state"] == "started");
    started
        .map(|row| {
            let at = row["timestamp_ms"].as_u64().unwrap();
            (at, row.get("backs_out_to").is_some())
        })
        .collect()
}

#[test]
fn it_drives_on_as_soon_as_it_has_gone_back() {
    for assaults in [true, false] {
        let boxes = at_its_nose_and_on_the_road();
        let (mut engine, _, now) = left_here(assaults, &boxes, 90.);
        stands_nearer(&mut engine);
        let now = has_gone_back(&mut engine, now);
        until(&mut engine, now, 2000, drives(OURS));
        let [(back, true), (on, false)] = starts(&engine)[..] else {
            panic!("{:#?}", rows(&engine))
        };
        // Otherwise there are 10 s between two starts.
        assert!(on < back + 7000, "{back} {on}");
        arrives(&mut engine, now);
    }
}

#[test]
fn it_sets_off_no_more_often_because_of_that() {
    // Each time it is under way it is put back to where it has to go back first.
    let (mut engine, _, start) = left_here(true, &at_its_nose_and_on_the_road(), 90.);
    stands_nearer(&mut engine);
    let mut now = start;
    while now < start + 80_000 {
        now = until(&mut engine, now, 25_000, |engine| {
            starts(engine).last().is_some_and(|(_, back)| !back) && drives(OURS)(engine)
        });
        engine.end_trip(OURS, "stopped", at(now), 1).unwrap();
        stands_nearer(&mut engine);
    }
    let starts = starts(&engine);
    assert!(starts.len() >= 8, "{starts:?}");
    for (n, (at, back)) in starts.iter().enumerate() {
        assert_eq!(*back, n % 2 == 0);
        // One every 10 s, but those forwards may come that much earlier.
        let due = starts[0].0 + 10_000 * (n as u64 - u64::from(!back));
        assert!(*at >= due, "{starts:?}");
    }
}

#[test]
fn another_way_back_right_after_one_waits_as_before() {
    let (mut engine, _, now) = left_here(true, &at_its_nose_and_on_the_road(), 90.);
    stands_nearer(&mut engine);
    let now = has_gone_back(&mut engine, now);
    stands_nearer(&mut engine);
    until(&mut engine, now, 11_000, drives(OURS));
    let [(first, true), (second, true)] = starts(&engine)[..] else {
        panic!("{:#?}", rows(&engine))
    };
    assert!(second >= first + 10_000, "{first} {second}");
    // From there it goes on at once.
    let now = has_gone_back(&mut engine, second);
    until(&mut engine, now, 2000, drives(OURS));
}

/// The player gets in at the wheel and goes on to the back at once. They have had
/// their 20 s for the wheel long ago.
fn passes_through_the_wheel(engine: &mut World, now: u64) -> u64 {
    let generation = engine.drivable(OURS).unwrap().generation;
    let offers = &mut engine.bot_vehicles.offers;
    offers.insert(OURS, (generation, at(0)));
    player_takes_wheel(engine, OURS, now);
    let left = now + 300;
    run(engine, now + 100, left, |_, _| {});
    let refused = ask(engine, &mut Clients::default(), OURS, BACK, left);
    assert_eq!((refused, own_seat(engine)), (None, Some(BACK)));
    left
}

#[test]
fn a_pass_through_the_wheel_costs_no_more_than_10_s_from_the_last_start() {
    // Just after it has set off forwards, or before that.
    for off in [true, false] {
        let (mut engine, _, now) = left_here(true, &at_its_nose_and_on_the_road(), 90.);
        stands_nearer(&mut engine);
        let mut now = has_gone_back(&mut engine, now);
        if off {
            now = until(&mut engine, now, 2000, drives(OURS));
        }
        let last = starts(&engine).last().unwrap().0;
        join(&mut engine, SQUAD);
        let now = passes_through_the_wheel(&mut engine, now);
        assert!(!drives(OURS)(&engine));
        until(&mut engine, now, 20_000, drives(OURS));
        let next = *starts(&engine).last().unwrap();
        assert!(!next.1 && next.0 <= last + 10_500, "{off}: {last} {next:?}");
        arrives(&mut engine, next.0);
    }
}

#[test]
fn it_does_not_stop_for_an_enemy_behind_it() {
    // The user's rule: bots don't stop driving for enemies.
    let (mut engine, bots, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    let now = goes_back(&mut engine, now);
    let mate = another_bot(&mut engine, bots[0], 17);
    engine
        .bot_registry
        .bots
        .get_mut(&mate)
        .unwrap()
        .target
        .faction = 2;
    let behind = [x(&engine, OURS) - HALF[1] as f32 - 1., FLOOR, LEFT_Z];
    let mut passed = false;
    run(&mut engine, now, now + 2000, |engine, _| {
        stand(engine, mate, behind);
        if drives(OURS)(engine) && x(engine, OURS) > LEFT_X - 4. {
            assert!((speed(engine, OURS).abs() - 1.5).abs() < 0.2);
        }
        passed |= x(engine, OURS) - (HALF[1] as f32) < behind[0] - 0.3;
    });
    assert!(passed);
    stand(&mut engine, mate, AWAY);
    arrives(&mut engine, now + 2000);
}

#[test]
fn another_takes_the_wheel_if_the_driver_dies_on_the_way_back() {
    let (mut engine, _, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    let now = goes_back(&mut engine, now);
    let driver = engine.bot_driver(OURS).unwrap().bot;
    engine.bot_registry.bots.get_mut(&driver).unwrap().health = 0;
    engine.vacate_bot_seat(driver);
    let stopped = until(&mut engine, now, 1000, |engine| !drives(OURS)(engine));
    let there = x(&engine, OURS);
    run(&mut engine, stopped, stopped + 900, |engine, _| {
        assert_eq!(x(engine, OURS), there);
    });
    arrives(&mut engine, stopped + 900);
}

#[test]
fn a_gate_that_shuts_ahead_does_not_hold_it_on_the_way_back() {
    let (mut engine, _, now) = left_here(false, &[floor(), at_its_nose()], 90.);
    gate(&mut engine, 1, 190., false);
    let road = needing(to_post(OURS, 0), &[GATE]);
    roads(&mut engine, vec![road]);
    let now = goes_back(&mut engine, now);
    gate(&mut engine, 2, 190., true);
    let now = until(&mut engine, now, 15_000, |engine| !drives(OURS)(engine));
    let there = LEFT_X - started_back(&engine).unwrap() as f32;
    assert!((x(&engine, OURS) - there).abs() < 0.3);
    // It waits there until the gate is open again.
    run(&mut engine, now, now + 12_000, |engine, _| {
        assert!(has(6)(engine) && !drives(OURS)(engine));
    });
    gate(&mut engine, 3, 190., false);
    arrives(&mut engine, now + 12_000);
}
