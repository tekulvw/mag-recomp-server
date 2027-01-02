//! SYNTHETIC blockages: something stands on the straight road of a crewed
//! Escort, or the Escort itself is off its road, on its side, or destroyed.
use super::*;
use crate::vehicle_driving::angles;

/// Facing down the road.
fn ahead() -> [f32; 4] {
    turned([0., 1., 0.], 90.)
}

/// Facing down the road, and this many degrees over on its side.
fn tipped(degrees: f32) -> [f32; 4] {
    let ([x, _, _, w], [_, y, _, v]) = (turned([1., 0., 0.], degrees), ahead());
    [x * v, w * y, x * y, w * v]
}

/// Why each crew was let go, in order.
fn over(engine: &World) -> Vec<(u16, String)> {
    let rows = events(engine, "over");
    let row = |row: &Value| {
        let vehicle = row["vehicle_index"].as_u64().unwrap() as u16;
        (vehicle, row["reason"].as_str().unwrap().to_owned())
    };
    rows.iter().map(row).collect()
}

fn calls(engine: &World, vehicle: u16) -> usize {
    let rows = events(engine, "called");
    rows.iter()
        .filter(|row| row["vehicle_index"] == vehicle)
        .count()
}

fn count(engine: &World, state: &str) -> usize {
    let rows = records(engine, "bot_drive");
    rows.iter().filter(|row| row["state"] == state).count()
}

fn front(engine: &World) -> f64 {
    f64::from(x(engine, ESCORT)) + HALF[1]
}

/// The crew is out, alive and free.
fn on_foot(engine: &World, crew: &[u16]) {
    for bot in crew {
        let known = &engine.bot_registry.bots[bot];
        assert!(known.health > 0 && known.seat.is_none() && !known.crew_walk);
    }
    assert_eq!(engine.bots_aboard(ESCORT).count(), 0);
}

/// They stand on the ground again, as their first tick on foot makes sure.
fn settle(engine: &mut World, crew: &[u16]) {
    for bot in crew {
        let [x, _, z] = place(engine, *bot);
        stand(engine, *bot, [x, FLOOR, z]);
    }
}

fn place(engine: &World, bot: u16) -> [f32; 3] {
    let feet = feet(engine, bot);
    [feet.x, feet.y, feet.z]
}

/// Until the Escort stands; when that was.
fn until_it_stands(engine: &mut World, now: u64) -> u64 {
    let there = |engine: &World| drives(ESCORT)(engine) && speed(engine, ESCORT) == 0.;
    until(engine, now, 20_000, there)
}

/// The road of `vehicle`, `off` metres beside the usual one.
fn beside(engine: &World, vehicle: u16, alternative: u8, off: f64) -> Value {
    let mut road = to_delivery(engine, vehicle, alternative);
    for point in road["points"].as_array_mut().unwrap() {
        point[2] = json!(f64::from(LINE_Z) + off);
    }
    road
}

/// These Escorts are captured too, whoever may capture them now.
fn capture(engine: &mut World, others: &[u16]) {
    let runtime = engine.acquisition_gameplay.as_mut().unwrap();
    for &vehicle in others {
        let chain = &runtime.setup.controller.chains()[usize::from(vehicle - ESCORT)];
        let completed = replication::ObjectiveState::Completed;
        runtime
            .state
            .request_state(chain.capture_token, completed)
            .unwrap();
    }
    let done = at(START_MS + 3100);
    engine.tick_acquisition_objectives(done, 1).unwrap();
    engine.tick_acquisition_ground_registration(1).unwrap();
    let runtime = engine.acquisition_gameplay.as_ref().unwrap();
    let ground = engine.ground_runtime.as_ref().unwrap();
    for &vehicle in others {
        let chain = &runtime.setup.controller.chains()[usize::from(vehicle - ESCORT)];
        let linked = acquisition_delivery::linked_escort(runtime, ground, chain);
        assert_eq!(linked.unwrap().map(|key| key.index), Some(vehicle));
    }
    engine.writer.clear();
}

/// A vehicle nobody drives, a little left of the road's middle at `x`.
fn obstruct(engine: &mut World, x: f32) {
    bring(engine, APC, [x, 3., LINE_Z - 3.], ahead());
}

#[test]
fn a_parked_vehicle_ahead_is_waited_for_then_gone_round_then_left() {
    // Another road goes by beside it.
    let (mut engine, _) = camp(&BESIDE);
    obstruct(&mut engine, 160.);
    let all = vec![
        to_delivery(&engine, ESCORT, 0),
        beside(&engine, ESCORT, 1, 2.5),
    ];
    roads(&mut engine, all);
    let set_off = until(&mut engine, START_MS, 5000, drives(ESCORT));
    let stood = until_it_stands(&mut engine, set_off + 100);
    // 3 m short of its rear, 3.7 m from its middle.
    assert!(
        (152. ..153.3).contains(&front(&engine)),
        "{}",
        front(&engine)
    );
    run(&mut engine, stood, stood + 9900, |engine, _| {
        assert_eq!(speed(engine, ESCORT), 0.);
    });
    let mut least = f64::INFINITY;
    let its = road::outline_of(pose(&engine, APC), [1.8, 3.7]);
    let gone = until(&mut engine, stood + 9900, 1000, |engine| {
        speed(engine, ESCORT) > 0.
    });
    run(&mut engine, gone, gone + 12_000, |engine, _| {
        let own = road::outline_of(pose(engine, ESCORT), HALF);
        for corner in own {
            least = least.min(gap(&its, corner));
        }
    });
    assert!(least > 0.1, "{least}");
    assert!(x(&engine, ESCORT) > 175., "{}", x(&engine, ESCORT));
    assert_eq!((count(&engine, "backs_up"), over(&engine)), (0, vec![]));

    // There is no other road. It backs up once and tries again.
    let (mut engine, bots) = camp(&BESIDE);
    obstruct(&mut engine, 160.);
    let set_off = until(&mut engine, START_MS, 5000, drives(ESCORT));
    let stood = until_it_stands(&mut engine, set_off + 100);
    let (there, mut back) = (front(&engine), f64::INFINITY);
    run(&mut engine, stood, stood + 29_500, |engine, _| {
        back = back.min(front(engine));
        assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
    });
    assert!((9.5..10.5).contains(&(there - back)), "{}", there - back);
    assert!((front(&engine) - there).abs() < 0.3);
    assert_eq!(count(&engine, "backs_up"), 1);
    run(&mut engine, stood + 29_500, stood + 31_000, |_, _| {});
    on_foot(&engine, &bots);
    assert_eq!(over(&engine), [(ESCORT, "blocked".into())]);
    assert!(engine.bot_vehicles.trips.is_empty());
    // It is left for a minute, also when the way is free before that.
    settle(&mut engine, &bots);
    let left = stood + 30_000;
    obstruct_no_more(&mut engine);
    run(&mut engine, stood + 31_000, left + 59_000, |engine, _| {
        assert_eq!(calls(engine, ESCORT), 1);
    });
    until(&mut engine, left + 59_000, 20_000, |engine| {
        x(engine, ESCORT) > 165.
    });
}

/// Out of everybody's way.
fn obstruct_no_more(engine: &mut World) {
    put_vehicle(engine, APC, [200., 3., 75.], ahead());
}

#[test]
fn nobody_walks_to_a_blocked_vehicle_again_before_its_road_is_free() {
    let (mut engine, bots) = camp(&BESIDE);
    obstruct(&mut engine, 160.);
    let now = until(&mut engine, START_MS, 60_000, |engine| {
        !over(engine).is_empty()
    });
    settle(&mut engine, &bots);
    run(&mut engine, now, now + 90_000, |engine, _| {
        assert_eq!(calls(engine, ESCORT), 1);
    });
    obstruct_no_more(&mut engine);
    until(&mut engine, now + 90_000, 20_000, |engine| {
        x(engine, ESCORT) > 165.
    });
}

/// The Escort is left, and a player is at its wheel. The time.
fn left_with_a_player_at_the_wheel() -> (World, u64) {
    let (mut engine, bots) = camp(&BESIDE);
    obstruct(&mut engine, 160.);
    let now = until(&mut engine, START_MS, 90_000, |engine| {
        !over(engine).is_empty()
    });
    settle(&mut engine, &bots);
    assert!(engine.bot_vehicles.left.contains_key(&ESCORT));
    player_takes_wheel(&mut engine, ESCORT, now);
    (engine, now + 50)
}

fn is_left(engine: &mut World, now: u64) -> bool {
    let key = engine
        .ground_runtime
        .as_ref()
        .unwrap()
        .get(ESCORT)
        .unwrap()
        .key;
    let goal = Goal::Delivery(arrival(engine, ESCORT));
    engine.is_left(key, goal, at(now))
}

/// The client reports a way back of so many metres in all, 0.5 m each time.
fn goes_back(engine: &mut World, metres: f32, now: u64) -> u64 {
    let ticks = (metres / 0.5) as u64;
    for n in 0..ticks {
        reports(engine, ESCORT, -0.5, now + 50 * n + 40);
        run(engine, now + 50 * n, now + 50 * (n + 1), |_, _| {});
    }
    now + 50 * ticks
}

#[test]
fn one_a_player_has_moved_is_no_longer_left() {
    // Whether they drove it or it only rolled.
    let (mut engine, now) = left_with_a_player_at_the_wheel();
    let now = goes_back(&mut engine, 5., now);
    assert!(!is_left(&mut engine, now));
}

#[test]
fn one_a_player_has_only_sat_in_is_still_left() {
    let (mut engine, now) = left_with_a_player_at_the_wheel();
    let now = goes_back(&mut engine, 1., now);
    assert!(is_left(&mut engine, now));
}

#[test]
fn one_a_player_has_driven_and_brought_back_is_no_longer_left() {
    let (mut engine, now) = left_with_a_player_at_the_wheel();
    let place = x(&engine, ESCORT);
    for (n, metres) in [-0.4; 10].into_iter().chain([0.4; 10]).enumerate() {
        let throttle = Some(if metres < 0. { 1. } else { -1. });
        report(
            &mut engine,
            ESCORT,
            metres,
            throttle,
            now + 100 + 50 * n as u64,
        );
    }
    assert!((x(&engine, ESCORT) - place).abs() < 1.);
    assert!(!is_left(&mut engine, now + 1000));
}

#[test]
fn it_backs_up_no_nearer_to_a_teammate_behind_it() {
    let (mut engine, bots) = camp(&BESIDE);
    obstruct(&mut engine, 160.);
    let set_off = until(&mut engine, START_MS, 5000, drives(ESCORT));
    let stood = until_it_stands(&mut engine, set_off + 100);
    let mate = another_bot(&mut engine, bots[0], 2);
    engine.bot_registry.bots.get_mut(&mate).unwrap().dev_held = true;
    let rear = f64::from(x(&engine, ESCORT)) - HALF[1];
    let behind = [rear - 6., f64::from(LINE_Z)];
    stand(&mut engine, mate, [behind[0] as f32, FLOOR, LINE_Z]);
    let (mut least, mut back) = (f64::INFINITY, f64::INFINITY);
    run(&mut engine, stood, stood + 20_000, |engine, _| {
        let body = road::outline_of(pose(engine, ESCORT), HALF);
        least = least.min(gap(&body, behind));
        back = back.min(f64::from(x(engine, ESCORT)) - HALF[1]);
    });
    assert!(rear - back > 3., "{}", rear - back);
    assert!(least > 1., "{least}");
    // One who runs in behind it stops it.
    let (mut engine, bots) = camp(&BESIDE);
    obstruct(&mut engine, 160.);
    let set_off = until(&mut engine, START_MS, 5000, drives(ESCORT));
    let stood = until_it_stands(&mut engine, set_off + 100);
    let backs = |engine: &World| x(engine, ESCORT) < 148.;
    let now = until(&mut engine, stood, 14_000, backs);
    let mate = another_bot(&mut engine, bots[0], 2);
    engine.bot_registry.bots.get_mut(&mate).unwrap().dev_held = true;
    let behind = x(&engine, ESCORT) - HALF[1] as f32 - 1.;
    stand(&mut engine, mate, [behind, FLOOR, LINE_Z]);
    run(&mut engine, now, now + 3000, |engine, _| {
        assert!(x(engine, ESCORT) - HALF[1] as f32 > behind + 0.4);
    });
    assert_eq!(engine.bot_registry.bots[&mate].health, 400);
}

/// Eight bots, four beside each of two Escorts at these places on the line.
fn two_crews(first: f32, second: f32) -> (World, Vec<u16>) {
    let near = |x: f32| [(x, 102.5), (x - 2., 102.5), (x, 97.5), (x - 2., 97.5)];
    let squads = [1, 1, 2, 3, 4, 4, 5, 5];
    let places = near(first).into_iter().chain(near(second));
    let bots: Vec<_> = squads
        .into_iter()
        .zip(places)
        .map(|(squad, (x, z))| (squad, x, z))
        .collect();
    let (mut engine, bots) = camp(&bots);
    capture(&mut engine, &[OTHER]);
    (engine, bots)
}

#[test]
fn parked_vehicles_leave_front_first() {
    let (mut engine, bots) = two_crews(100., 112.);
    put_vehicle(&mut engine, OTHER, [112., 3., LINE_Z], ahead());
    let all = vec![
        to_delivery(&engine, ESCORT, 0),
        to_delivery(&engine, OTHER, 0),
    ];
    roads(&mut engine, all);
    // The crew of the one in front comes later.
    for bot in &bots[4..] {
        engine.bot_registry.bots.get_mut(bot).unwrap().dev_held = true;
    }
    let start = START_MS + 4000;
    run(&mut engine, start, start + 12_000, |engine, _| {
        assert_eq!(x(engine, ESCORT), START);
        assert!(!drives(ESCORT)(engine));
    });
    for bot in &bots[4..] {
        engine.bot_registry.bots.get_mut(bot).unwrap().dev_held = false;
    }
    let start = start + 12_000;
    let first = until(&mut engine, start, 20_000, drives(OTHER));
    let next = until(&mut engine, first, 20_000, drives(ESCORT));
    assert!(x(&engine, OTHER) > 112. + 12., "{}", x(&engine, OTHER));
    until(&mut engine, next, 20_000, |engine| x(engine, ESCORT) > 180.);
    assert!(over(&engine).is_empty(), "{:?}", over(&engine));
    assert_eq!(count(&engine, "backs_up"), 0);
}

/// Two that drive towards each other on one road.
fn meeting() -> World {
    let (mut engine, _) = two_crews(100., 170.);
    put_vehicle(
        &mut engine,
        OTHER,
        [170., 3., LINE_Z],
        turned([0., 1., 0.], -90.),
    );
    // It comes from beside the other's road and goes down it the other way.
    let mut road = to_delivery(&engine, OTHER, 0);
    let mut points = Vec::new();
    points.extend((0..6).map(|n| [200., 2., 128. - 3.5 * f64::from(n)]));
    points.extend((0..=8).map(|n| {
        let (sin, cos) = (f64::from(n) * 11.25_f64).to_radians().sin_cos();
        [190. + 10. * cos, 2., 110. - 10. * sin]
    }));
    points.extend((1..33).map(|n| [190. - 4. * f64::from(n), 2., f64::from(LINE_Z)]));
    road["points"] = json!(points);
    let own = to_delivery(&engine, ESCORT, 0);
    roads(&mut engine, vec![own, road]);
    engine
}

#[test]
fn one_that_made_room_stands_for_three_seconds() {
    let mut engine = meeting();
    let start = START_MS + 4000;
    let (mut backed, mut since, mut times) = (false, None, 0);
    run(&mut engine, start, start + 40_000, |engine, ms| {
        let Some(trip) = engine.bot_vehicles.trips.get(&OTHER) else {
            return;
        };
        let backs = trip.drive.backs();
        if backed && !backs {
            since = Some(ms);
            times += 1;
        }
        backed = backs;
        if let Some(since) = since.filter(|since| ms - since < 2900) {
            assert!(!backs && trip.drive.speed() == 0., "{}", ms - since);
        }
    });
    assert!(times > 0);
}

#[test]
fn two_that_meet_do_not_wait_for_ever() {
    let mut engine = meeting();
    let start = START_MS + 4000;
    let mut met = false;
    let end = until(&mut engine, start, 120_000, |engine| {
        x(engine, ESCORT) > 205.
    });
    for row in records(&engine, "bot_drive") {
        // Only the one with the higher number makes room.
        met |= row["waits"]["for"] == "vehicle" && row["vehicle_index"] == ESCORT;
        assert!(row["state"] != "backs_up" || row["vehicle_index"] == OTHER);
    }
    assert!(met && count(&engine, "backs_up") > 1);
    until(&mut engine, end, 60_000, |engine| x(engine, OTHER) < 110.);
    assert!(over(&engine).iter().all(|(_, reason)| reason != "blocked"));
}

#[test]
fn a_gate_that_stays_shut_is_left_after_30_s_unless_it_is_being_broken() {
    for broken in [false, true] {
        let (mut engine, bots) = camp(&BESIDE);
        gate(&mut engine, 1, 190., false);
        let needs: &[u16] = if broken { &[GATE] } else { &[] };
        let road = needing(to_delivery(&engine, ESCORT, 0), needs);
        roads(&mut engine, vec![road]);
        let now = until(&mut engine, START_MS, 8000, |engine| {
            drives(ESCORT)(engine) && x(engine, ESCORT) > 120.
        });
        // It shuts ahead of the vehicle.
        gate(&mut engine, 2, 190., true);
        let stood = until_it_stands(&mut engine, now);
        run(&mut engine, stood, stood + 29_500, |engine, _| {
            assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
        });
        if !broken {
            run(&mut engine, stood + 29_500, stood + 31_000, |_, _| {});
            on_foot(&engine, &bots);
            continue;
        }
        let there = x(&engine, ESCORT);
        run(&mut engine, stood + 29_500, stood + 120_000, |engine, _| {
            assert_eq!(x(engine, ESCORT), there);
            assert_eq!(jobs(engine), [(ESCORT, vec![GATE])]);
        });
        assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
        gate(&mut engine, 3, 190., false);
        let now = stood + 120_000;
        until(&mut engine, now, 10_000, |engine| x(engine, ESCORT) > 195.);
    }
}

#[test]
fn a_job_that_comes_late_keeps_the_crew_aboard() {
    let (mut engine, _) = camp(&BESIDE);
    gate(&mut engine, 1, 190., false);
    let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    roads(&mut engine, vec![road]);
    let now = until(&mut engine, START_MS, 8000, |engine| {
        drives(ESCORT)(engine) && x(engine, ESCORT) > 120.
    });
    gate(&mut engine, 2, 190., true);
    let stood = until_it_stands(&mut engine, now);
    // Nobody could break it for a while.
    let trip = engine.bot_vehicles.trips.get_mut(&ESCORT).unwrap();
    trip.blocked_since(Duration::ZERO);
    run(&mut engine, stood, stood + 40_000, |engine, _| {
        assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
    });
}

#[test]
fn a_gate_that_shuts_before_it_has_set_off_is_left_too() {
    // A bridge nobody can build up again.
    let (mut engine, bots) = camp(&BESIDE);
    let state = replication::ObjectiveState::Completed;
    objectives(&mut engine, &[(GATE, 190.)], state);
    let mut road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    road["needs"][0]["destroyed"] = json!(false);
    roads(&mut engine, vec![road]);
    let now = until(&mut engine, START_MS, 5000, full(ESCORT));
    run(&mut engine, now, now + 28_000, |engine, _| {
        assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
    });
    run(&mut engine, now + 28_000, now + 32_000, |_, _| {});
    on_foot(&engine, &bots);
    assert_eq!(x(&engine, ESCORT), START);
}

#[test]
fn one_on_its_side_is_left_and_its_crew_can_get_out() {
    for degrees in [40., 60.] {
        let (mut engine, bots) = camp(&BESIDE);
        gate(&mut engine, 1, 190., true);
        let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
        roads(&mut engine, vec![road]);
        let now = until(&mut engine, START_MS, 5000, full(ESCORT));
        let rotation = tipped(degrees);
        let (_, _, roll) = angles(rotation.map(f64::from));
        assert!((roll.to_degrees().abs() - f64::from(degrees)).abs() < 0.1);
        put_vehicle(&mut engine, ESCORT, [START, 3., LINE_Z], rotation);
        run(&mut engine, now, now + 500, |_, _| {});
        if degrees < 45. {
            assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
            continue;
        }
        on_foot(&engine, &bots);
        assert_eq!(over(&engine), [(ESCORT, "on_its_side".into())]);
        settle(&mut engine, &bots);
        gate(&mut engine, 2, 190., false);
        run(&mut engine, now + 500, now + 90_000, |engine, _| {
            assert_eq!(calls(engine, ESCORT), 1);
        });
        // Whoever puts it up again, bots take it.
        put_vehicle(&mut engine, ESCORT, [START, 3., LINE_Z], ahead());
        until(&mut engine, now + 90_000, 5000, drives(ESCORT));
    }
}

#[test]
fn one_without_ground_under_it_is_left_at_once() {
    let (mut engine, bots, now) = under_way();
    let floor = ([40., 1., 70.], [130., f64::from(FLOOR), 130.]);
    engine.collision_world = Some(mesh(engine.map_name(), &[floor]));
    let gone = until(&mut engine, now, 8000, |engine| !drives(ESCORT)(engine));
    run(&mut engine, gone, gone + 500, |_, _| {});
    assert_eq!(over(&engine), [(ESCORT, "no_ground".into())]);
    assert_eq!(engine.bots_aboard(ESCORT).count(), 0);
    assert!(
        bots.iter()
            .any(|bot| engine.bot_registry.bots[bot].health > 0)
    );
}

/// The vehicle is destroyed with everybody aboard.
pub(super) fn destroy(engine: &mut World, vehicle: u16) {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(vehicle).unwrap().key;
    let destruction = ground::Destruction {
        damage: 1.,
        full_radius: 1.,
        half_radius: 2.,
    };
    let known = ground::Capabilities {
        destruction: Some(destruction),
        ..Default::default()
    };
    runtime.configure(key, known).unwrap();
    drop(runtime.apply_lethal(key, u32::MAX, true).unwrap());
    drop(runtime.update(key, 0.05, 0).unwrap());
    let aboard: Vec<_> = engine.bots_aboard(vehicle).map(|(bot, _)| bot).collect();
    for bot in aboard {
        engine.bot_registry.bots.get_mut(&bot).unwrap().health = 0;
        engine.vacate_bot_seat(bot);
    }
}

#[test]
fn one_destroyed_under_way_frees_its_crew_for_the_next() {
    let (mut engine, bots) = two_crews(100., 100.);
    for bot in &bots[4..] {
        engine.bot_registry.bots.remove(bot);
    }
    populate(&mut engine);
    put_vehicle(&mut engine, OTHER, [100., 3., OTHER_Z], ahead());
    let next = beside(&engine, OTHER, 0, f64::from(OTHER_Z - LINE_Z));
    let own = to_delivery(&engine, ESCORT, 0);
    roads(&mut engine, vec![own, next]);
    let start = START_MS + 4000;
    let now = until(&mut engine, start, 10_000, |engine| {
        drives(ESCORT)(engine) && x(engine, ESCORT) > 110.
    });
    assert_eq!(engine.bots_aboard(OTHER).count(), 0);
    destroy(&mut engine, ESCORT);
    run(&mut engine, now, now + 500, |_, _| {});
    assert_eq!(over(&engine), [(ESCORT, "vehicle_gone".into())]);
    assert!(!drives(ESCORT)(&engine));
    // They come back with the next wave.
    for (n, bot) in bots[..4].iter().enumerate() {
        let known = engine.bot_registry.bots.get_mut(bot).unwrap();
        known.health = 400;
        known.target.runtime.as_mut().unwrap().generation += 1;
        stand(&mut engine, *bot, [98. + n as f32, FLOOR, OTHER_Z + 2.5]);
    }
    until(&mut engine, now + 500, 25_000, |engine| {
        drives(OTHER)(engine) && x(engine, OTHER) > 110.
    });
    assert!(engine.bots_aboard(OTHER).count() >= 3);
}

#[test]
fn a_wreck_on_the_road_counts_as_a_vehicle() {
    let (mut engine, bots) = camp(&BESIDE);
    obstruct(&mut engine, 160.);
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(APC).unwrap().key;
    let known = ground::Capabilities {
        destruction: Some(ground::Destruction {
            damage: 1.,
            full_radius: 2.,
            half_radius: 1.,
        }),
        wreck_fades: Some(ground::WreckFades {
            fx_seconds: 3.,
            hulk_seconds: 2.,
        }),
        hulk_template: Some("invented-vehicle".into()),
        ..Default::default()
    };
    runtime.configure(key, known).unwrap();
    let capture = 0x0c80_0000 | u32::from(GATE);
    runtime.enable_cycle(key, capture).unwrap();
    runtime.as_motor_pool(APC);
    drop(runtime.apply_lethal(key, u32::MAX, false).unwrap());
    drop(runtime.update(key, 0.05, 0).unwrap());
    let body = &runtime.get(APC).unwrap().body;
    assert!(matches!(body, ground::Body::Hulk { .. }), "{body:?}");
    let set_off = until(&mut engine, START_MS, 5000, drives(ESCORT));
    let stood = until_it_stands(&mut engine, set_off + 100);
    assert!(
        (152. ..153.3).contains(&front(&engine)),
        "{}",
        front(&engine)
    );
    run(&mut engine, stood, stood + 31_000, |engine, _| {
        assert!(front(engine) < 153.5);
    });
    on_foot(&engine, &bots);
    settle(&mut engine, &bots);
    // It goes on when the wreck is gone.
    let runtime = engine.ground_runtime.as_mut().unwrap();
    runtime.update(key, 0., 40000).unwrap();
    runtime.admit_queued_respawn(key).unwrap();
    runtime.expire_wreck(key, 36000, 40000).unwrap();
    assert_eq!(runtime.get(APC).unwrap().body, ground::Body::Inactive);
    until(&mut engine, stood + 31_000, 80_000, |engine| {
        x(engine, ESCORT) > 165.
    });
}

#[test]
fn one_left_30_m_off_the_road_is_driven_on_and_one_at_31_m_is_not() {
    // How far off, what stands between it and the road, and whether bots go on.
    let cases = [
        (12., "", true),
        (14., "", true),
        (30., "", true),
        (31., "", false),
        (30., "wall", false),
        (12., "wall", false),
        (12., "structure", false),
        (12., "hole", false),
        (12., "vehicle", false),
    ];
    for (off, between, goes) in cases {
        let (mut engine, _) = camp(&BESIDE);
        gate(&mut engine, 1, 215., true);
        let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
        roads(&mut engine, vec![road]);
        let now = until(&mut engine, START_MS, 5000, full(ESCORT));
        let map = engine.map_name().to_owned();
        let floor = |from: f64, to: f64| ([40., 1., from], [260., f64::from(FLOOR), to]);
        // From farther off it comes over more steeply.
        let wall = if off > 12. {
            ([145., 2., 113.], [155., 5., 117.])
        } else {
            ([140., 2., 103.], [150., 5., 107.])
        };
        let mut solid = match between {
            "wall" => vec![floor(70., 140.), wall],
            "hole" => vec![
                floor(70., 103.),
                floor(108., 140.),
                ([40., 1., 103.], [140., f64::from(FLOOR), 108.]),
                ([160., 1., 103.], [260., f64::from(FLOOR), 108.]),
            ],
            _ => vec![floor(70., 140.)],
        };
        if ["wall", "structure", "hole"].contains(&between) {
            // With room behind it might back up to where there is a way.
            let z = f64::from(LINE_Z + off);
            solid.push(([115., 2., z - 2.], [115.5, 5., z + 2.]));
        }
        engine.collision_world = Some(mesh(&map, &solid));
        gate(&mut engine, 2, 215., false);
        match between {
            "structure" => {
                let its = mesh(&map, &[wall]);
                let origin = dynamic_collision::Pose::at([0.; 3]);
                let placed = vec![("hulk-9".to_owned(), origin, its)];
                let placed = StructureObstacles::from_surfaces((1, 3), placed);
                let world = engine.collision_world.as_mut().unwrap();
                world.set_bot_structures(Some(Arc::new(placed)));
            }
            "vehicle" => bring(&mut engine, APC, [145., 3., 105.], ahead()),
            _ => {}
        }
        // A player has driven it here and has gone.
        let z = LINE_Z + off;
        put_vehicle(&mut engine, ESCORT, [120., 3., z], ahead());
        let mut off_the_road = 0.;
        run(&mut engine, now, now + 34_000, |engine, _| {
            off_the_road = f64::from(pose(engine, ESCORT).position.z - LINE_Z);
        });
        if goes {
            assert!(off_the_road.abs() < 0.1, "{off_the_road}");
            assert!(x(&engine, ESCORT) > 190.);
            continue;
        }
        assert_eq!(x(&engine, ESCORT), 120., "{off} {between}");
        assert_eq!(engine.bots_aboard(ESCORT).count(), 0, "{off} {between}");
        run(&mut engine, now + 34_000, now + 130_000, |engine, _| {
            assert_eq!(calls(engine, ESCORT), 1, "{off} {between}");
        });
    }
}

#[test]
fn a_new_escort_after_a_respawn_starts_afresh() {
    let (mut engine, bots) = camp(&BESIDE);
    obstruct(&mut engine, 160.);
    // This player has had their 20 s, and stays.
    walk_to(&mut engine, [START - 25., FLOOR, LINE_Z], START_MS);
    let now = until(&mut engine, START_MS, 90_000, |engine| {
        !over(engine).is_empty()
    });
    let (offered, called) = (
        engine.left_to_players(ESCORT, at(now)),
        calls(&engine, ESCORT),
    );
    assert_eq!((offered, called), (None, 1));
    destroy(&mut engine, ESCORT);
    obstruct_no_more(&mut engine);
    run(&mut engine, now, now + 5000, |_, _| {});
    // It is captured again, and a new one appears where the first one did.
    let fresh = |engine: &mut World| {
        bring(engine, ESCORT, [START, 3., LINE_Z], ahead());
        for (bot, (_, x, z)) in bots.iter().zip(BESIDE) {
            stand(engine, *bot, [x, FLOOR, z]);
        }
    };
    fresh(&mut engine);
    let now = now + 5000;
    run(&mut engine, now, now + 500, |_, _| {});
    // Called at once, not after the minute the first one was left for.
    assert_eq!(calls(&engine, ESCORT), 2);
    // And it is the players' again for 20 s.
    let left = engine.left_to_players(ESCORT, at(now + 500));
    assert!(left.is_some());
    let off = until(&mut engine, now + 500, 25_000, drives(ESCORT));
    assert!((20_000..23_000).contains(&(off - now)), "{}", off - now);
}

#[test]
fn a_gate_between_its_middle_and_its_front_does_not_hold_it_for_ever() {
    // Beside the road and with its nose turned away, its front may be farther
    // along than it is counted.
    let (mut engine, bots) = camp(&BESIDE.map(|(squad, x, z)| (squad, x + 30., z + 5.)));
    gate(&mut engine, 1, 190., false);
    put_vehicle(
        &mut engine,
        ESCORT,
        [130., 3., LINE_Z + 2.5],
        turned([0., 1., 0.], 20.),
    );
    let now = until(&mut engine, START_MS, 20_000, drives(ESCORT));
    let drive = &engine.bot_vehicles.trips[&ESCORT].drive;
    let ahead = drive.stopping_distance();
    assert!(ahead > 0.4, "{ahead}");
    let shut = 100. + drive.along() + HALF[1] + 0.1;
    gate(&mut engine, 2, shut, true);
    let from = x(&engine, ESCORT);
    run(&mut engine, now, now + 45_000, |engine, _| {
        assert!(x(engine, ESCORT) < from + 1.);
    });
    on_foot(&engine, &bots);
}

/// Three captured Escorts side by side, each with its own obstacle on its road
/// and one bot, and the objectives' numbers.
fn three() -> (World, Vec<u16>) {
    let places = [(1, 100., 102.5), (2, 100., 112.5), (3, 100., 122.5)];
    let (mut engine, bots) = camp(&places);
    capture(&mut engine, &[APC, OTHER]);
    let state = replication::ObjectiveState::Deactivated;
    let mut all = Vec::new();
    for (n, vehicle) in [ESCORT, APC, OTHER].into_iter().enumerate() {
        let z = LINE_Z + 10. * n as f32;
        put_vehicle(&mut engine, vehicle, [START, 3., z], ahead());
        let road = beside(&engine, vehicle, 0, 10. * n as f64);
        all.push(needing(road, &[OBSTACLES[n]]));
    }
    roads(&mut engine, all);
    let places = OBSTACLES.map(|objective| (objective, 190.));
    objectives(&mut engine, &places, state);
    engine.writer.clear();
    (engine, bots)
}
const OBSTACLES: [u16; 3] = [5, 7, 8];

#[test]
fn a_vehicle_gives_its_turn_to_the_next_road_after_five_minutes() {
    let (mut engine, bots) = three();
    let start = START_MS + 4000;
    let now = until(&mut engine, start, 5000, |engine| jobs(engine).len() == 2);
    let asked = |vehicle: u16, objective: u16| (vehicle, vec![objective]);
    let first = [asked(ESCORT, 5), asked(APC, 7)];
    // The third gets no turn: its crew goes back to the fight, and stays there.
    run(&mut engine, now, now + 290_000, |engine, _| {
        assert_eq!(jobs(engine), first);
    });
    assert_eq!(over(&engine), [(OTHER, "blocked".into())]);
    assert_eq!(calls(&engine, OTHER), 1);
    settle(&mut engine, &bots[2..]);
    let now = now + 290_000;
    let next = until(&mut engine, now, 40_000, |engine| {
        jobs(engine).contains(&asked(OTHER, 8))
    });
    assert!(next - now < 25_000, "{}", next - now);
    let turns = over(&engine);
    assert!(turns.contains(&(ESCORT, "gives_turn".into())), "{turns:?}");
    settle(&mut engine, &bots[..1]);
    // It comes back when a road is open and there is room for its own.
    use replication::ObjectiveState::{Completed, Deactivated};
    let places = [
        (5, 190., Deactivated),
        (7, 190., Completed),
        (8, 190., Deactivated),
    ];
    objectives_in(&mut engine, places.into());
    until(&mut engine, next, 90_000, |engine| {
        jobs(engine).contains(&asked(ESCORT, 5))
    });
}

#[test]
fn a_vehicle_alone_on_its_road_keeps_its_turn() {
    let (mut engine, _) = camp(&BESIDE);
    gate(&mut engine, 1, 190., true);
    let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    roads(&mut engine, vec![road]);
    let now = until(&mut engine, START_MS, 5000, full(ESCORT));
    run(&mut engine, now, now + 400_000, |_, _| {});
    assert_eq!(jobs(&engine), [(ESCORT, vec![GATE])]);
    assert!(over(&engine).is_empty());
}

/// An Escort under way that something ahead of it has just stopped: a bridge is
/// down, and nothing on the road shows where.
fn before_a_bridge_nobody_finds() -> (World, Vec<u16>, u64) {
    let (mut engine, bots) = camp(&BESIDE);
    gate(&mut engine, 1, 190., true);
    structures(&mut engine, 2, Vec::new());
    let mut road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    road["needs"][0]["destroyed"] = json!(false);
    roads(&mut engine, vec![road]);
    let now = until(&mut engine, START_MS, 8000, |engine| {
        drives(ESCORT)(engine) && x(engine, ESCORT) > 120.
    });
    gate(&mut engine, 3, 190., false);
    let stood = until_it_stands(&mut engine, now);
    (engine, bots, stood)
}

#[test]
fn what_is_ahead_does_not_keep_it_from_backing_up() {
    let (mut engine, bots, stood) = before_a_bridge_nobody_finds();
    let (there, mut back) = (x(&engine, ESCORT), f32::INFINITY);
    run(&mut engine, stood, stood + 29_500, |engine, _| {
        back = back.min(x(engine, ESCORT));
        assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
    });
    assert_eq!(count(&engine, "backs_up"), 1);
    assert!((9.5..10.5).contains(&(there - back)), "{}", there - back);
    run(&mut engine, stood + 29_500, stood + 31_000, |_, _| {});
    on_foot(&engine, &bots);
    assert_eq!(over(&engine), [(ESCORT, "blocked".into())]);
}

#[test]
fn one_that_cannot_back_up_is_left_in_time() {
    let (mut engine, _, stood) = before_a_bridge_nobody_finds();
    // Looking for the ground behind it takes more work than a tick has.
    let map = engine.map_name().to_owned();
    let top = f64::from(FLOOR);
    let rear = f64::from(x(&engine, ESCORT)) - HALF[1];
    let slab = ([rear - 6., top - 0.1, 90.], [rear - 2., top, 110.]);
    let mut boxes = vec![([40., 1., 70.], [260., top, 130.])];
    boxes.extend(std::iter::repeat_n(slab, WORK_PER_TICK / 6));
    engine.collision_world = Some(mesh(&map, &boxes));
    let mut held = 0;
    run(&mut engine, stood, stood + 31_000, |engine, _| {
        let trip = engine.bot_vehicles.trips.get(&ESCORT);
        held += trip.map_or(0, |trip| {
            usize::from(trip.drive.backs() && trip.drive.speed() == 0.)
        });
    });
    assert!(held > 100, "{held}");
    assert!(!drives(ESCORT)(&engine));
    assert_eq!(engine.bots_aboard(ESCORT).count(), 0);
    assert_eq!(over(&engine), [(ESCORT, "blocked".into())]);
}

#[test]
fn a_player_who_gets_in_and_the_end_of_the_trip_stop_it_backing_up() {
    let (mut engine, _, stood) = before_a_bridge_nobody_finds();
    let there = x(&engine, ESCORT);
    let backs = |engine: &World| x(engine, ESCORT) < there - 3.;
    let now = until(&mut engine, stood, 20_000, backs);
    let who = player(&engine);
    // The 30 seconds are over meanwhile, but not for want of a way.
    let until_then = at(stood + 32_000);
    let boarding = &mut engine.bot_vehicles.boarding;
    boarding.insert(ESCORT, (who, until_then));
    run(&mut engine, now, now + 1000, |_, _| {});
    let held = x(&engine, ESCORT);
    run(&mut engine, now + 1000, stood + 31_950, |engine, _| {
        assert_eq!(x(engine, ESCORT), held);
        assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
    });
    let now = until(&mut engine, stood + 31_950, 3000, |engine| {
        x(engine, ESCORT) < held - 1.
    });
    let trip = engine.bot_vehicles.trips.get_mut(&ESCORT).unwrap();
    trip.ends = Some("stopped");
    let there = x(&engine, ESCORT);
    until(&mut engine, now, 1500, |engine| !drives(ESCORT)(engine));
    assert!(there - x(&engine, ESCORT) < 2.);
}

#[test]
fn one_left_beside_the_road_before_a_shut_gate_keeps_its_crew_and_its_job() {
    for place in [150., 170.] {
        let (mut engine, _) = camp(&BESIDE);
        gate(&mut engine, 1, 190., true);
        let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
        roads(&mut engine, vec![road]);
        let now = until(&mut engine, START_MS, 5000, full(ESCORT));
        // A player has driven it here and has gone.
        put_vehicle(&mut engine, ESCORT, [place, 3., LINE_Z + 8.], ahead());
        run(&mut engine, now, now + 120_000, |engine, _| {
            assert_eq!(engine.bots_aboard(ESCORT).count(), 4, "{place}");
            assert_eq!(jobs(engine), [(ESCORT, vec![GATE])], "{place}");
            assert_eq!(x(engine, ESCORT), place);
        });
        let crew = &engine.bot_vehicles.crews[&ESCORT];
        assert_eq!(crew.closed_by, Some(Wait::Road(GATE)));
        gate(&mut engine, 2, 190., false);
        until(&mut engine, now + 120_000, 30_000, |engine| {
            x(engine, ESCORT) > 200.
        });
    }
}

#[test]
fn only_the_roads_own_shut_gates_are_left_out_of_the_way_back() {
    // A hulk, and the gate of an objective this road doesn't need.
    for label in ["hulk-9", "objective-7-1-0"] {
        let (mut engine, _) = camp(&BESIDE);
        gate(&mut engine, 1, 190., true);
        let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
        roads(&mut engine, vec![road]);
        let now = until(&mut engine, START_MS, 5000, full(ESCORT));
        let map = engine.map_name().to_owned();
        let origin = dynamic_collision::Pose::at([0.; 3]);
        let walls = [
            ("objective-5-1-0", ([190., 2., 90.], [190.5, 6., 110.])),
            (label, ([140., 2., 103.], [150., 5., 107.])),
        ];
        let placed = walls.map(|(label, wall)| (label.to_owned(), origin, mesh(&map, &[wall])));
        let placed = StructureObstacles::from_surfaces((1, 2), placed.into());
        let world = engine.collision_world.as_mut().unwrap();
        world.set_bot_structures(Some(Arc::new(placed)));
        put_vehicle(&mut engine, ESCORT, [120., 3., LINE_Z + 12.], ahead());
        run(&mut engine, now, now + 34_000, |_, _| {});
        assert_eq!(over(&engine), [(ESCORT, "off_the_road".into())], "{label}");
        assert_eq!(x(&engine, ESCORT), 120.);
    }
}

/// Whether the Escort drives on from beside this road, once it has been looked.
fn gets_over(engine: &World, road: &Arc<Route>) -> bool {
    for _ in 0..20 {
        engine.bot_vehicles.ways.next_tick(Duration::ZERO);
        engine.look_at_way(ESCORT, road);
        engine.look_on();
    }
    engine.drives_on_from_beside(ESCORT, road)
}

#[test]
fn a_shut_gate_is_left_out_of_the_way_back_as_ground_and_only_while_it_is_shut() {
    let (mut engine, _) = camp(&BESIDE);
    gate(&mut engine, 1, 190., true);
    // It lies across the way, so low that the body would have to climb it.
    let low = ([155., 2., 90.], [165., 3.3, 110.]);
    let origin = dynamic_collision::Pose::at([0.; 3]);
    let lies = mesh(engine.map_name(), &[low]);
    let placed = vec![("objective-5-1-0".to_owned(), origin, lies)];
    let placed = StructureObstacles::from_surfaces((1, 2), placed);
    let world = engine.collision_world.as_mut().unwrap();
    world.set_bot_structures(Some(Arc::new(placed)));
    let road = needing(to_delivery(&engine, ESCORT, 0), &[GATE]);
    roads(&mut engine, vec![road]);
    put_vehicle(&mut engine, ESCORT, [150., 3., LINE_Z + 8.], ahead());
    let drives_on = |engine: &World| {
        let known = engine.vehicle_routes.as_ref().unwrap();
        let road = known.of(ESCORT).next().unwrap().clone();
        gets_over(engine, &road)
    };
    assert!(drives_on(&engine));
    // What still lies there once the objective is done is like any other hulk.
    let done = replication::ObjectiveState::Completed;
    objectives(&mut engine, &[(GATE, 190.)], done);
    assert!(!drives_on(&engine));
}

#[test]
fn one_that_stops_farther_off_than_it_could_turn_gets_back_from_there() {
    let (mut engine, _) = camp(&BESIDE);
    let road = to_delivery(&engine, ESCORT, 0);
    roads(&mut engine, vec![road]);
    let now = until(&mut engine, START_MS, 40_000, drives(ESCORT));
    let stands = |engine: &World| {
        let known = engine.vehicle_routes.as_ref().unwrap();
        let road = known.of(ESCORT).next().unwrap();
        gets_over(engine, road)
    };
    // 14 m beside another road is too far while it is under way.
    put_vehicle(&mut engine, ESCORT, [120., 3., LINE_Z + 14.], ahead());
    assert!(!stands(&engine));
    engine.end_trip(ESCORT, "stopped", at(now), 1).unwrap();
    put_vehicle(&mut engine, ESCORT, [120., 3., LINE_Z + 14.], ahead());
    assert!(stands(&engine));
}

/// Two Escorts side by side, each before a wall it could get past on another
/// road that leads by `off` metres beside its own.
fn before_two_walls(others: &[f64]) -> (World, u64) {
    let near = |z: f32| {
        [
            (100., z + 2.5),
            (98., z + 2.5),
            (100., z - 2.5),
            (98., z - 2.5),
        ]
    };
    let places = near(LINE_Z).into_iter().chain(near(LINE_Z + 20.));
    let squads = [1, 1, 2, 3, 4, 4, 5, 5].into_iter();
    let bots: Vec<_> = squads.zip(places).map(|(s, (x, z))| (s, x, z)).collect();
    let (mut engine, _) = camp(&bots);
    capture(&mut engine, &[OTHER]);
    put_vehicle(&mut engine, OTHER, [START, 3., LINE_Z + 20.], ahead());
    let mut all = Vec::new();
    for (vehicle, line) in [(ESCORT, 0.), (OTHER, 20.)] {
        let roads = [0.].iter().chain(others).enumerate();
        all.extend(roads.map(|(n, off)| beside(&engine, vehicle, n as u8, line + off)));
    }
    roads(&mut engine, all);
    let start = START_MS + 4000;
    let now = until(&mut engine, start, 20_000, |engine| {
        [ESCORT, OTHER]
            .iter()
            .all(|vehicle| drives(*vehicle)(engine) && x(engine, *vehicle) > 120.)
    });
    let map = engine.map_name().to_owned();
    let origin = dynamic_collision::Pose::at([0.; 3]);
    let walls = [("hulk-8", 0.), ("hulk-9", 20.)].map(|(label, line)| {
        let z = f64::from(LINE_Z) + line;
        let wall = ([190., 2., z - 8.], [190.5, 6., z - HALF[0] + 0.3]);
        (label.to_owned(), origin, mesh(&map, &[wall]))
    });
    let placed = StructureObstacles::from_surfaces((1, 2), walls.into());
    let world = engine.collision_world.as_mut().unwrap();
    world.set_bot_structures(Some(Arc::new(placed)));
    let now = until(&mut engine, now, 20_000, |engine| {
        [ESCORT, OTHER]
            .iter()
            .all(|vehicle| speed(engine, *vehicle) == 0.)
    });
    (engine, now)
}

#[test]
fn one_road_is_laid_out_in_a_tick_for_all_that_are_blocked() {
    let (mut engine, now) = before_two_walls(&[3.5]);
    for vehicle in [ESCORT, OTHER] {
        let trip = engine.bot_vehicles.trips.get_mut(&vehicle).unwrap();
        trip.blocked_since(at(now - 10_000));
    }
    run(&mut engine, now, now + 2000, |_, _| {});
    let mut rows = records(&engine, "bot_drive");
    rows.retain(|row| row["state"] == "other_road");
    let times: Vec<_> = rows
        .iter()
        .map(|row| row["timestamp_ms"].as_u64().unwrap() - now)
        .collect();
    assert_eq!(times, [50, 100]);
}

#[test]
fn it_tries_each_other_road_before_it_backs_up() {
    // The first leads into the wall as well.
    let (mut engine, now) = before_two_walls(&[-3., 3.5]);
    let there = |engine: &World| [ESCORT, OTHER].iter().all(|v| x(engine, *v) > 200.);
    until(&mut engine, now, 30_000, there);
    assert_eq!(count(&engine, "other_road"), 2);
    assert_eq!(count(&engine, "backs_up"), 0);
}

#[test]
fn a_vehicle_that_moves_does_not_keep_another_from_giving_its_turn() {
    let (mut engine, bots) = three();
    let start = START_MS + 4000;
    let now = until(&mut engine, start, 5000, |engine| jobs(engine).len() == 2);
    // The first of the two is still being moved when its time is over.
    run(&mut engine, now, now + 290_000, |_, _| {});
    settle(&mut engine, &bots[2..]);
    run(&mut engine, now + 290_000, now + 310_000, |engine, ms| {
        let runtime = engine.ground_runtime.as_mut().unwrap();
        let known = runtime.get(ESCORT).unwrap();
        let (key, mut pose) = (known.key, known.pose);
        pose.position.x = START + (ms / 50 % 2) as f32;
        runtime.drive(key, pose, 0., false, ms).unwrap();
    });
    let turns = over(&engine);
    assert!(turns.contains(&(APC, "gives_turn".into())), "{turns:?}");
    assert!(!turns.iter().any(|(vehicle, _)| *vehicle == ESCORT));
    assert!(jobs(&engine).contains(&(OTHER, vec![8])));
}

/// The Escort 14 or 24 m beside a road that turns off to the right by a right
/// angle, on the inside, so that its way back cuts across the bend.
fn inside_a_bend(from: f32, off: f32) -> World {
    const LINE: f32 = 124.;
    let (mut engine, _) = camp(&BESIDE);
    let mut road = to_delivery(&engine, ESCORT, 0);
    let mut points: Vec<_> = (0..=14)
        .map(|n| [100. + 5. * n as f32, FLOOR, LINE])
        .collect();
    points.extend((1..=9).map(|n| [170., FLOOR, LINE - 5. * n as f32]));
    road["points"] = json!(points);
    roads(&mut engine, vec![road]);
    put_vehicle(&mut engine, ESCORT, [from, 3., LINE - off], ahead());
    engine
}

#[test]
fn the_way_back_round_a_bend_is_looked_at_all_along() {
    let drives_on = |engine: &World| {
        let known = engine.vehicle_routes.as_ref().unwrap();
        let road = known.of(ESCORT).next().unwrap().clone();
        gets_over(engine, &road)
    };
    // Its left side comes here while its front, counted along the road, goes from
    // one side of the bend to the other in one step.
    for (from, off, [x, z]) in [(154., 14., [173.6, 118.2]), (144., 24., [173.6, 113.3])] {
        let mut engine = inside_a_bend(from, off);
        assert!(drives_on(&engine));
        let post = ([x - 0.2, 2., z - 0.2], [x + 0.2, 6., z + 0.2]);
        let origin = dynamic_collision::Pose::at([0.; 3]);
        let post = mesh(engine.map_name(), &[post]);
        let placed = vec![("hulk-9".to_owned(), origin, post)];
        let placed = StructureObstacles::from_surfaces((1, 2), placed);
        let world = engine.collision_world.as_mut().unwrap();
        world.set_bot_structures(Some(Arc::new(placed)));
        assert!(!drives_on(&engine), "{from} {off}");
    }
}
