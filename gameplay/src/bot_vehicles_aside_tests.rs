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
    let mut all = vec![to_delivery(engine, ESCORT, 0)];
    all.extend(aside.then_some(way));
    roads(engine, all);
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
    let mut least = f64::INFINITY;
    let past = |engine: &World| x(engine, ESCORT) > PARKED + 5.;
    let mut now = from;
    while !past(engine) {
        assert!(now < from + within, "never; {:#?}", rows(engine));
        run(engine, now, now + 50, |_, _| {});
        now += 50;
        least = least.min(apart(engine));
    }
    assert!(least > 0.9, "{least}");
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
