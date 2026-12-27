//! SYNTHETIC: a player has left the APC of a squad beside its road, on the
//! crews' floor, with its nose at something it can neither pass nor climb.
use super::*;
use crate::{bot_structure_collision::StructureObstacles, bot_vehicles::crews::OFF_THE_ROAD};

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
    until(&mut engine, now, 10_000, drives(OURS));
    let metres = started_back(&engine).unwrap();
    engine.end_trip(OURS, "stopped", at(now), 1).unwrap();
    let road = engine.vehicle_routes.as_ref().unwrap();
    let road = road.to(OURS, Goal::BunkerLine).next().unwrap().clone();
    let ways: Vec<_> = (0..=metres as u8)
        .map(|back| {
            let x = LEFT_X - f32::from(back);
            put_vehicle(&mut engine, OURS, [x, 3., LEFT_Z], facing(90.));
            engine.bot_vehicles.ways.next_tick();
            engine.drives_on_from_beside(OURS, &road)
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
    assert_eq!(engine.hindrance(OURS, &road), None);
    live(&mut engine, now, 1000, |engine| {
        events(engine, "called").len() == 1
    });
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
