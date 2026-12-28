//! SYNTHETIC parked APC whose way aside leads back along the road, towards the
//! Escort that waits for it, before it swings out to beside the road.
use super::*;

/// Where the APC stands.
const PARKED: f32 = 180.;
/// Where the front stands for an APC nobody moves: 3 m short of its body.
const RIGHT_BEHIND: std::ops::Range<f64> = 172. ..173.6;

/// Facing against the road, with a way aside of two bends and a straight end.
/// `aside` is false for one no way is prepared for.
fn park_facing_back(engine: &mut World, x: f32, aside: bool) {
    bring(engine, APC, [x, 3., LINE_Z], turned([0., 1., 0.], -90.));
    let mut all = vec![to_delivery(engine, ESCORT, 0)];
    all.extend(aside.then(|| way_facing_back(x)));
    roads(engine, all);
}

fn way_facing_back(x: f32) -> Value {
    let bend = |n: i32| {
        let (sin, cos) = (f64::from(n) * 11.25).to_radians().sin_cos();
        [10. * sin, 10. * (1. - cos)]
    };
    let [back, out] = bend(4);
    let first = (0..=4).map(bend);
    let second = (0..4).rev().map(|n| {
        let [along, across] = bend(n);
        [2. * back - along, 2. * out - across]
    });
    let straight = [2., 4.].map(|on| [2. * back + on, 2. * out]);
    let points: Vec<_> = first
        .chain(second)
        .chain(straight)
        .map(|[back, out]| [f64::from(x) - back, FLOOR.into(), f64::from(LINE_Z) + out])
        .collect();
    let mut way = prepared_road("aside", APC, json!("aside"));
    way["points"] = json!(points);
    way
}

/// The crew of the Escort, and one bot more by the APC that is `held`.
fn with_one_held(aside: bool) -> (World, u16) {
    let mut there = BESIDE.to_vec();
    there.push((2, PARKED, 96.));
    let (mut engine, bots) = camp(&there);
    park_facing_back(&mut engine, PARKED, aside);
    hold(&mut engine, bots[4], true);
    (engine, bots[4])
}

fn hold(engine: &mut World, bot: u16, held: bool) {
    engine.bot_registry.bots.get_mut(&bot).unwrap().dev_held = held;
}

fn player_in_the_apc(engine: &mut World, there: bool) {
    let seat = there.then(|| in_seat(APC, 3));
    engine.active.as_mut().unwrap().ground_seat = seat;
}

fn front(engine: &World) -> f64 {
    f64::from(x(engine, ESCORT)) + HALF[1]
}

/// The least room between the two bodies.
fn apart(engine: &World) -> f64 {
    let [own, its] = [ESCORT, APC].map(|vehicle| road::outline_of(pose(engine, vehicle), HALF));
    let gaps = |a: road::Outline, b: road::Outline| a.map(|corner| gap(&b, corner));
    let all = gaps(own, its).into_iter().chain(gaps(its, own));
    all.fold(f64::INFINITY, f64::min)
}

/// Until the Escort, which has set off, stands and waits for the APC.
fn until_it_waits(engine: &mut World, from: u64) -> u64 {
    let off = until(engine, from, 40_000, drives(ESCORT));
    until(engine, off + 100, 20_000, |engine| {
        let trip = &engine.bot_vehicles.trips[&ESCORT];
        trip.waits_for == Some(Wait::Vehicle(APC))
    })
}

fn given_up(engine: &World) -> usize {
    events(engine, "gives_up").len()
}

/// The Escort gets past, and nothing touches on the way.
fn until_it_is_past(engine: &mut World, from: u64, within: u64) {
    let least = until_past(engine, from, within);
    assert!(least > 0.9, "{least}");
}

/// The least room between the two until it is past.
fn until_past(engine: &mut World, from: u64, within: u64) -> f64 {
    let mut least = f64::INFINITY;
    let past = |engine: &World| x(engine, ESCORT) > PARKED + 5.;
    let mut now = from;
    while !past(engine) {
        assert!(now < from + within, "never; {:#?}", rows(engine));
        run(engine, now, now + 50, |_, _| {});
        now += 50;
        least = least.min(apart(engine));
    }
    least
}

#[test]
fn an_escort_leaves_a_parked_apc_its_way_aside() {
    // Nobody is on the way to the APC when the Escort comes.
    let (mut engine, mover) = with_one_held(true);
    let now = until_it_waits(&mut engine, START_MS);
    assert_eq!(engine.bots_aboard(APC).count(), 0);
    assert!(!engine.bot_vehicles.sent(mover));
    // 3 m short of every place the APC has on its way.
    let own = engine.bot_vehicles.trips[&ESCORT].drive.clone();
    let routes = engine.vehicle_routes.clone().unwrap();
    let aside = routes.to(APC, Goal::Aside).next().unwrap();
    let (_, way) = engine.plan_road(APC, aside).unwrap();
    let length = way.track().length() - HALF[1];
    let first = (0..)
        .map(|n| own.along() + f64::from(n) * 0.1)
        .find(|s| {
            let body = own.outline(*s);
            let mut its = (0..=(length * 10.) as u32).map(|n| way.outline(f64::from(n) * 0.1));
            its.any(|place| road::overlap(&body, &place))
        })
        .unwrap();
    let short = first - own.along();
    assert!((3. ..6.).contains(&short), "{short}");
    assert!(front(&engine) < RIGHT_BEHIND.start - 3.);

    // The mover sets out, the APC pulls out, and the Escort drives on by itself.
    run(&mut engine, now, now + 5000, |_, _| {});
    hold(&mut engine, mover, false);
    until_it_is_past(&mut engine, now + 5000, 30_000);
    assert_eq!(given_up(&engine), 0);
    let ends = records(&engine, "bot_drive");
    let arrived = |row: &&Value| row["vehicle_index"] == APC && row["reason"] == "arrived";
    assert_eq!(ends.iter().filter(arrived).count(), 1);
}

#[test]
fn an_escort_goes_up_to_an_apc_bots_do_not_move() {
    for case in ["no way aside", "a player aboard", "moved before", "theirs"] {
        let (mut engine, _) = with_one_held(case != "no way aside");
        match case {
            "a player aboard" => player_in_the_apc(&mut engine, true),
            "moved before" => {
                let runtime = engine.ground_runtime.as_ref().unwrap();
                let key = runtime.get(APC).unwrap().key;
                engine.bot_vehicles.moved.push(key);
            }
            "theirs" => {
                let mut all = engine.ground_vehicles.as_mut().unwrap().creations_mut();
                all.find(|vehicle| vehicle.index == APC).unwrap().team = 1;
            }
            _ => {}
        }
        until_it_waits(&mut engine, START_MS);
        assert!(
            RIGHT_BEHIND.contains(&front(&engine)),
            "{case}: {}",
            front(&engine)
        );
    }
}

#[test]
fn an_escort_waits_for_an_apc_that_waits_for_teammates_on_its_way_aside() {
    let mut there = BESIDE.to_vec();
    there.push((2, PARKED, 96.));
    there.push((2, PARKED - 12., LINE_Z + 5.));
    let (mut engine, bots) = camp(&there);
    park_facing_back(&mut engine, PARKED, true);
    hold(&mut engine, bots[4], true);
    hold(&mut engine, bots[5], true);
    let now = until_it_waits(&mut engine, START_MS);
    hold(&mut engine, bots[4], false);
    // One who doesn't step aside stands in front of the APC.
    let held = until(&mut engine, now, 20_000, |engine| {
        let mut trips = engine.bot_vehicles.trips.values();
        trips.any(|trip| {
            trip.vehicle.index == APC && matches!(trip.waits_for, Some(Wait::Teammate(_)))
        })
    });
    run(&mut engine, held, held + 60_000, |_, _| {});
    assert_eq!(given_up(&engine), 0);
    stand(&mut engine, bots[5], [PARKED, FLOOR, 80.]);
    until_it_is_past(&mut engine, held + 60_000, 30_000);
}

/// An APC on its way aside, held by a player who stands in front of it, and
/// since when.
fn until_a_player_holds_it(engine: &mut World, from: u64) -> u64 {
    until(engine, from, 30_000, |engine| {
        let trip = engine.bot_vehicles.trips.get(&APC);
        let waits = trip.and_then(|trip| trip.waits_for);
        matches!(waits, Some(Wait::Teammate(who)) if !engine.bot_registry.bots.contains_key(&who))
    })
}

/// The Escort on its way and the APC held by a player, since when the first
/// waits, and the time.
fn held_by_a_player() -> (World, u64, u64) {
    let (mut engine, mover) = with_one_held(true);
    let waits = until_it_waits(&mut engine, START_MS);
    walk_to(&mut engine, [PARKED - 12., FLOOR, LINE_Z + 5.], waits);
    hold(&mut engine, mover, false);
    let now = until_a_player_holds_it(&mut engine, waits);
    (engine, waits, now)
}

fn until_given_up(engine: &mut World, now: u64) -> u64 {
    until(engine, now, 120_000, |engine| given_up(engine) == 1)
}

#[test]
fn an_escort_does_not_wait_for_good_for_an_apc_a_player_holds() {
    let (mut engine, waits, now) = held_by_a_player();
    let left = until_given_up(&mut engine, now);
    let waited = left - waits;
    assert!((90_000..=90_100).contains(&waited), "{waited}");
    // Its crew gets out, and is back after a minute. The APC is still held.
    let out = until(&mut engine, left, 5000, |engine| {
        engine.bots_aboard(ESCORT).next().is_none()
    });
    let again = until(&mut engine, out, 65_000, |engine| {
        let called = events(engine, "called").into_iter();
        called.filter(|row| row["vehicle_index"] == ESCORT).count() == 2
    });
    assert!(again >= left + 60_000);
    assert!(drives(APC)(&engine));
    // The player goes, and both get on.
    walk_to(&mut engine, [PARKED, FLOOR, 80.], again);
    for bot in engine.bot_registry.bots.keys().copied().collect::<Vec<_>>() {
        let feet = feet(&engine, bot);
        stand(&mut engine, bot, [feet.x, FLOOR, feet.z]);
    }
    until_it_is_past(&mut engine, again, 60_000);
}

/// The next time it meets this APC, or the one that replaces it, is a new wait.
#[test]
fn an_escort_that_is_past_an_apc_has_waited_for_it_no_longer() {
    for destroyed in [false, true] {
        let (mut engine, waits, now) = held_by_a_player();
        let stood_for = |engine: &World| engine.bot_vehicles.trips[&ESCORT].stood_for;
        let since = |engine: &World| stood_for(engine).map(|(_, since)| since);
        let first = since(&engine);
        assert!(first.is_some());
        run(&mut engine, now, now + 5000, |engine, _| {
            assert_eq!(
                since(engine),
                first,
                "creeping behind it is no getting past"
            );
        });
        if destroyed {
            // The next APC with its number is another one.
            let runtime = engine.ground_runtime.as_mut().unwrap();
            runtime.as_motor_pool(APC);
            blocked::destroy(&mut engine, APC);
            run(&mut engine, now + 5000, now + 5100, |_, _| {});
            assert_eq!(since(&engine), None);
            continue;
        }
        walk_to(&mut engine, [PARKED, FLOOR, 80.], now + 5000);
        until_it_is_past(&mut engine, now + 5000, 60_000);
        let after = now + 65_000;
        assert!(after > waits);
        run(&mut engine, after, after + 1000, |_, _| {});
        let trip = engine.bot_vehicles.trips.get(&ESCORT);
        assert!(trip.is_none_or(|trip| trip.stood_for.is_none()));
    }
}

/// The road turns back beside itself. The APC stands where it comes back, and
/// crosses it before the bend on its way aside: the Escort waits before that
/// with the APC behind its middle, but ahead on the road.
#[test]
fn an_escort_waits_no_longer_for_an_apc_beyond_a_bend_that_is_behind_its_middle() {
    let far = LINE_Z + 20.;
    let mut there = BESIDE.to_vec();
    there.push((2, 140., far + 4.));
    let (mut engine, bots) = camp(&there);
    bring(&mut engine, APC, [140., 3., far], turned([0., 1., 0.], 90.));
    // A quarter turn is four steps.
    let bend = |n: i32| (f64::from(n) * 22.5).to_radians().sin_cos();
    let [line, far] = [LINE_Z, far].map(f64::from);
    let there = (0..=16).map(|n| [f64::from(START) + 5. * f64::from(n), line]);
    let round = (1..8).map(|n| {
        let (sin, cos) = bend(n);
        [180. + 10. * sin, line + 10. * (1. - cos)]
    });
    let back = (0..=16).map(|n| [180. - 5. * f64::from(n), far]);
    let mut road = to_delivery(&engine, ESCORT, 0);
    let laid = |points: Vec<[f64; 2]>| points.into_iter().map(|[x, z]| [x, FLOOR.into(), z]);
    road["points"] = json!(laid(there.chain(round).chain(back).collect()).collect::<Vec<_>>());
    let on = (0..2).map(|n| [140. + 5. * f64::from(n), far]);
    let turn = (0..=4).map(|n| {
        let (sin, cos) = bend(n);
        [150. + 10. * sin, far - 10. * (1. - cos)]
    });
    let across = (1..=5).map(|n| [160., far - 10. - 5. * f64::from(n)]);
    let mut aside = prepared_road("aside", APC, json!("aside"));
    aside["points"] = json!(laid(on.chain(turn).chain(across).collect()).collect::<Vec<_>>());
    roads(&mut engine, vec![road, aside]);

    hold(&mut engine, bots[4], true);
    let waits = until_it_waits(&mut engine, START_MS);
    let ahead = pose(&engine, APC).position.x - x(&engine, ESCORT);
    assert!(ahead < -5., "{ahead}");
    walk_to(&mut engine, [152., FLOOR, 120.], waits);
    hold(&mut engine, bots[4], false);
    let now = until_a_player_holds_it(&mut engine, waits);
    let waited = until_given_up(&mut engine, now) - waits;
    assert!((90_000..=90_100).contains(&waited), "{waited}");
}

#[test]
fn an_escort_takes_another_road_round_an_apc_that_drives_aside() {
    let (mut engine, _, now) = held_by_a_player();
    // This one passes on the side the APC doesn't pull out to.
    let mut other = to_delivery(&engine, ESCORT, 1);
    for point in other["points"].as_array_mut().unwrap() {
        point[2] = json!(LINE_Z - 6.);
    }
    let mut all = vec![to_delivery(&engine, ESCORT, 0), other];
    all.push(way_facing_back(PARKED));
    roads(&mut engine, all);
    let least = until_past(&mut engine, now, 40_000);
    assert!(least > crate::bot_vehicles::crews::SIDE_ROOM_M, "{least}");
    assert!(drives(APC)(&engine));
    assert_eq!(engine.bot_vehicles.trips[&ESCORT].route.name, "road-4-1");
}

#[test]
fn an_escort_that_has_not_set_off_waits_as_long_for_an_apc_that_drives_aside() {
    // So near ahead that it doesn't set off, with a way straight off the road.
    let near = START + 16.;
    let mut there = BESIDE.to_vec();
    there.push((2, near, 96.));
    let (mut engine, _) = camp(&there);
    park(&mut engine, near);
    walk_to(&mut engine, [near, FLOOR, LINE_Z + 7.], START_MS);
    let now = until_a_player_holds_it(&mut engine, START_MS);
    let left = until_given_up(&mut engine, now);
    assert!(
        !records(&engine, "bot_drive")
            .iter()
            .any(|row| row["vehicle_index"] == ESCORT)
    );
    let boarded = events(&engine, "boarded")[0]["timestamp_ms"]
        .as_u64()
        .unwrap();
    let waited = left - boarded;
    assert!((90_000..=93_000).contains(&waited), "{waited}");
}

#[test]
fn an_escort_waits_no_longer_for_an_aside_trip_that_was_asked_for() {
    let (mut engine, mover) = with_one_held(true);
    let waits = until_it_waits(&mut engine, START_MS);
    walk_to(&mut engine, [PARKED - 12., FLOOR, LINE_Z + 5.], waits);
    hold(&mut engine, mover, false);
    engine
        .seat_bot_in_vehicle(mover, in_seat(APC, 0), None, "test", at(waits), 1)
        .unwrap();
    let routes = engine.vehicle_routes.clone().unwrap();
    let way = routes.to(APC, Goal::Aside).next().unwrap();
    engine
        .start_trip(APC, mover, way, Why::Requested, at(waits), 1)
        .unwrap();
    let now = until_a_player_holds_it(&mut engine, waits);
    let left = until_given_up(&mut engine, now);
    let waited = left - waits;
    assert!((90_000..=90_100).contains(&waited), "{waited}");
}

#[test]
fn the_way_aside_of_an_apc_nobody_is_to_move_is_not_laid_out() {
    let (mut engine, _) = with_one_held(true);
    player_in_the_apc(&mut engine, true);
    until_it_waits(&mut engine, START_MS);
    assert!(!engine.bot_vehicles.asides.knows(APC));
    player_in_the_apc(&mut engine, false);
    run(&mut engine, 60_000, 60_100, |_, _| {});
    assert!(engine.bot_vehicles.asides.knows(APC));
}

/// The Escort right behind the APC, which a player has just left.
fn too_close() -> (World, u16, u64) {
    let (mut engine, mover) = with_one_held(true);
    player_in_the_apc(&mut engine, true);
    let now = until_it_waits(&mut engine, START_MS);
    assert!(RIGHT_BEHIND.contains(&front(&engine)));
    player_in_the_apc(&mut engine, false);
    (engine, mover, now)
}

#[test]
fn an_escort_that_stands_in_the_way_aside_backs_out_of_it() {
    // Late, when it would soon be given up, and after it has backed up in vain.
    for waited in [0, 25_000] {
        let (mut engine, mover) = with_one_held(true);
        player_in_the_apc(&mut engine, true);
        let now = until_it_waits(&mut engine, START_MS);
        run(&mut engine, now, now + waited, |_, _| {});
        assert!(RIGHT_BEHIND.contains(&front(&engine)));
        player_in_the_apc(&mut engine, false);
        hold(&mut engine, mover, false);
        until_it_is_past(&mut engine, now + waited, 45_000);
        assert_eq!(given_up(&engine), 0, "{waited}");
    }
}

#[test]
fn one_that_cannot_back_out_is_given_up_and_tries_again_later() {
    let (mut engine, mover, now) = too_close();
    let behind = x(&engine, ESCORT) - 9.;
    let level = turned([0., 1., 0.], 90.);
    bring(&mut engine, OTHER, [behind, 3., LINE_Z], level);
    hold(&mut engine, mover, false);
    let left = until(&mut engine, now, 60_000, |engine| {
        let mut gone = events(engine, "over").into_iter();
        gone.any(|row| row["vehicle_index"] == ESCORT)
    });
    assert!(front(&engine) > RIGHT_BEHIND.start - 1.);
    // What stood behind it is gone. Bots come back, back out and get it past.
    put_vehicle(&mut engine, OTHER, [60., 3., 75.], level);
    for bot in engine.bot_registry.bots.keys().copied().collect::<Vec<_>>() {
        let feet = feet(&engine, bot);
        stand(&mut engine, bot, [feet.x, FLOOR, feet.z]);
    }
    until_it_is_past(&mut engine, left, 180_000);
}
