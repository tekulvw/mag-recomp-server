//! SYNTHETIC: the APC was left beside its road, and something stands where it
//! would come over to that by a metre in five. It tries by one in three and in two
//! before it backs up.
use super::*;

/// From so far to so far ahead of it, and so far beside the road on its side.
fn beside(ahead: [f64; 2], off: [f64; 2], high: f64) -> Box {
    let [x, z] = [f64::from(LEFT_X), f64::from(LINE_Z)];
    let min = [x + ahead[0], 2., z + off[0]];
    (min, [x + ahead[1], 2. + high, z + off[1]])
}

/// In the way by a metre in five, but in no steeper one.
fn on_the_first_way() -> Box {
    beside([24., 25.], [4., 5.], 3.)
}

/// In the way by a metre in five and in three.
fn on_two_ways() -> Box {
    beside([13., 14.], [5.6, 6.2], 3.)
}

/// In the ways by a metre in three and in two.
fn on_the_steeper_ways(high: f64) -> Box {
    beside([20., 21.], [0., 1.], high)
}

fn touches(engine: &World, (min, max): Box) -> bool {
    let body = road::outline_of(pose(engine, OURS), HALF);
    let [x, z] = [[min[0], max[0]], [min[2], max[2]]];
    let its = [[x[0], z[0]], [x[1], z[0]], [x[1], z[1]], [x[0], z[1]]];
    road::overlap(&body, &its)
}

struct Ride {
    engine: World,
    /// In how many ticks it was looked before it set off, and when it did.
    looks: u32,
    off_at: u64,
    /// How many metres it drove along the road for each one across.
    per: f64,
    arrived_at: u64,
}

/// The crew drives it on from where it was left to the bunker line, forwards.
fn drives_on(solid: &[Box]) -> Ride {
    let mut boxes = vec![floor()];
    boxes.extend(solid);
    let (mut engine, _, start) = left_here(true, &boxes, 90.);
    let mut looks = 0;
    let off_at = until(&mut engine, start, 10_000, |engine| drives(OURS)(engine));
    // The same once more, to count.
    let (mut again, _, _) = left_here(true, &boxes, 90.);
    run(&mut again, start, off_at, |engine, _| {
        let now = engine.bot_vehicles.ways.looks();
        assert!(now <= 1);
        looks += now;
    });
    let mut across = Vec::new();
    let mut now = off_at;
    while drives(OURS)(&engine) {
        run(&mut engine, now, now + 50, |engine, _| {
            let hit = solid.iter().any(|solid| touches(engine, *solid));
            assert!(!hit, "{:?}", pose(engine, OURS));
        });
        now += 50;
        let at = pose(&engine, OURS).position;
        if at.z < LINE_Z + 8. && at.z > LINE_Z + 1. {
            across.push([at.x, at.z].map(f64::from));
        }
    }
    assert_eq!(started_back(&engine), None);
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    let [first, .., last] = across[..] else {
        panic!("{across:?}")
    };
    Ride {
        engine,
        looks,
        off_at,
        per: (last[0] - first[0]) / (first[1] - last[1]),
        arrived_at: now,
    }
}

#[test]
fn where_the_first_way_is_clear_nothing_else_is_looked_at() {
    let ride = drives_on(&[]);
    assert!((ride.per - 5.).abs() < 0.01, "{}", ride.per);
    // As before there were others.
    assert_eq!((ride.looks, ride.off_at), (4, START_MS + 800));
    let clear = drives_on(&[on_the_steeper_ways(3.)]);
    let same = |ride: &Ride| (ride.looks, ride.off_at, ride.arrived_at);
    assert_eq!(same(&clear), same(&ride));
    assert_eq!(pose(&clear.engine, OURS), pose(&ride.engine, OURS));
}

#[test]
fn it_comes_over_by_a_metre_in_three_where_five_are_too_many() {
    let ride = drives_on(&[on_the_first_way()]);
    assert!((ride.per - 3.).abs() < 0.01, "{}", ride.per);
}

#[test]
fn it_comes_over_by_a_metre_in_two_where_only_that_is_clear() {
    let ride = drives_on(&[on_two_ways()]);
    assert!((ride.per - 2.).abs() < 0.01, "{}", ride.per);
}

#[test]
fn a_road_that_ends_too_soon_for_the_first_way_may_do_for_a_steeper_one() {
    let (mut engine, _, now) = left_here(true, &[floor()], 90.);
    // 9 m across need 45 m, or 27 m.
    roads(&mut engine, vec![to_capture(), to_line(0, LEFT_X + 35.)]);
    let now = until(&mut engine, now, 2000, drives(OURS));
    assert_eq!(started_back(&engine), None);
    arrives(&mut engine, now);
    assert!((z(&engine, OURS) - LINE_Z).abs() < 0.6);
}

#[test]
fn without_any_way_forward_it_backs_up_as_before() {
    let (mut engine, _, now) = left_here(true, &[floor(), at_its_nose()], 90.);
    let now = until(&mut engine, now, 10_000, drives(OURS));
    assert_eq!(started_back(&engine), Some(12.));
    arrives(&mut engine, now);
}

/// Something in every way, and a wall behind it.
fn has_no_way(first: Box, others: Box) -> Vec<Box> {
    vec![floor(), first, others, wall_behind(1.)]
}

#[test]
fn the_record_says_what_is_in_the_steepest_way() {
    let boxes = has_no_way(on_the_first_way(), on_the_steeper_ways(0.9));
    let (mut engine, _, now) = left_here(true, &boxes, 90.);
    until(&mut engine, now, 2000, has(0));
    assert_eq!(no_way_back(&engine), [("ground".to_owned(), 0.)]);
}

#[test]
fn what_is_built_on_the_first_way_counts_when_the_steeper_ones_are_blocked_too() {
    // 35 m ahead, where the steeper ways have ended.
    let built = beside([35., 36.], [2.9, 3.6], 3.);
    let boxes = [floor(), on_the_steeper_ways(3.), wall_behind(1.)];
    let (mut engine, bots, now) = left_here(true, &boxes, 90.);
    nobody_lives(&mut engine, bots);
    placed(&mut engine, 3, &[built]);
    let road = road_to_line(&engine);
    let now = until(&mut engine, now, 2000, |engine| {
        engine.hindrance(OURS, &road);
        engine.no_way_back(OURS, Goal::BunkerLine).is_some()
    });
    let world = engine.collision_world.as_mut().unwrap();
    world.set_bot_structures(None);
    until(&mut engine, now, 2000, |engine| {
        engine.hindrance(OURS, &road).is_none()
    });
}

#[test]
fn one_under_way_tries_only_the_first() {
    // It drives along its road, and another leads by 9 m to its right.
    let (mut engine, _) = assault(&ROUND_IT);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    let now = until(&mut engine, now, 10_000, |engine| x(engine, OURS) > 110.);
    let mut post = straight(OURS, 0, json!({"objective":POST}), 250.);
    post["points"] = points(START, 250., LINE_Z - 9.);
    roads(&mut engine, vec![post, to_line(0, LINE_END)]);
    let known = engine.vehicle_routes.as_ref().unwrap();
    let post = known.to(OURS, Goal::Objective(POST)).next().unwrap();
    let post = post.clone();
    let at = f64::from(x(&engine, OURS));
    let z = f64::from(LINE_Z) - 9.;
    let first = ([at + 24., 2., z + 4.], [at + 25., 5., z + 5.]);
    solid(&mut engine, &[floor(), first]);
    engine.bot_vehicles.ways.next_tick(super::at(now));
    engine.look_at_way(OURS, &post);
    assert_eq!(engine.bot_vehicles.ways.looks(), 1);
    assert!(!engine.is_asked_for(OURS, &post));
    assert!(!engine.drives_on_from_beside(OURS, &post));
}

// ---- With another vehicle there -------------------------------------------

/// So far ahead of it, and so far beside the road on its side.
type Spot = [f32; 2];
/// In the way by a metre in three, but not in the one by one in two.
const ON_THE_SECOND_WAY: Spot = [15., 6.9];
/// At the edge of the road, in both.
const ON_BOTH_STEEPER_WAYS: Spot = [17., 1.];
/// On both too, but not across the road.
const BESIDE_THE_ROAD: [f32; 2] = [17., 3.5];
/// In none of them, but on the road right ahead, so that it would have to wait.
const ON_THE_ROAD: Spot = [6., -1.];
const OUT_OF_THE_WAY: Spot = [60., 25.];

fn parks(engine: &mut World, [ahead, off]: Spot) {
    let at = [LEFT_X + ahead, 3., LINE_Z + off];
    bring(engine, OTHER, at, facing(90.));
}

#[test]
fn with_a_vehicle_on_the_second_way_it_takes_the_third() {
    let (mut engine, _, now) = left_here(true, &[floor(), on_the_first_way()], 90.);
    parks(&mut engine, ON_THE_SECOND_WAY);
    let now = until(&mut engine, now, 5000, drives(OURS));
    assert_eq!(started_back(&engine), None);
    let trip = &engine.bot_vehicles.trips[&OURS];
    assert_eq!(trip.drive.run_in(), 2.);
    until(&mut engine, now, 20_000, |engine| {
        z(engine, OURS) < LINE_Z + 0.5
    });
}

#[test]
fn with_a_vehicle_on_both_steeper_ways_it_backs_up_as_before() {
    let (mut engine, _, now) = left_here(true, &[floor(), on_the_first_way()], 90.);
    parks(&mut engine, ON_BOTH_STEEPER_WAYS);
    until(&mut engine, now, 10_000, drives(OURS));
    // As far as before there were steeper ways.
    assert_eq!(started_back(&engine), Some(9.));
    assert!(events(&engine, "no_way_back").is_empty());
}

/// Steeper ways are its only ones.
fn nothing_else() -> [Box; 3] {
    [floor(), on_the_first_way(), wall_behind(1.)]
}

#[test]
fn with_a_vehicle_on_every_way_and_none_behind_it_is_waited_for() {
    let (mut engine, _, now) = left_here(true, &nothing_else(), 90.);
    // Far enough that it is worth coming back.
    roads(&mut engine, vec![to_capture(), to_line(0, 250.)]);
    parks(&mut engine, ON_BOTH_STEEPER_WAYS);
    run(&mut engine, now, now + 29_000, |engine, _| {
        assert!(has(6)(engine) && !drives(OURS)(engine));
    });
    let now = until(&mut engine, now + 29_000, 5000, has(0));
    assert_eq!(over(&engine, OURS), ["blocked"]);
    assert!(events(&engine, "no_way_back").is_empty());
    assert_eq!(x(&engine, OURS), LEFT_X);
    // They come back when it has gone, after the minute they leave it for.
    let mut engine = walkable(engine);
    let gone = now + 65_000;
    for ms in (now..gone).step_by(50) {
        live(&mut engine, ms, 50, has(0));
    }
    parks(&mut engine, OUT_OF_THE_WAY);
    live(&mut engine, gone, 60_000, drives(OURS));
    assert_eq!(started_back(&engine), None);
}

#[test]
fn it_does_not_set_off_up_to_a_vehicle_on_its_way_after_a_while() {
    let (mut engine, bots, now) = left_here(true, &nothing_else(), 90.);
    nobody_lives(&mut engine, bots);
    let road = road_to_line(&engine);
    parks(&mut engine, BESIDE_THE_ROAD);
    until(&mut engine, now, 3000, |engine| {
        engine.hindrance(OURS, &road) == Some(Wait::Vehicle(OTHER))
    });
    let waited = Duration::from_secs(60);
    let next = engine.next_road(OURS, Goal::BunkerLine, waited);
    assert!(next.is_none());
}

#[test]
fn an_escort_that_waits_for_an_apc_on_its_only_way_goes_when_that_was_driven_aside() {
    let mut there = BESIDE.to_vec();
    there.push((2, 180., 96.));
    let (mut engine, bots) = camp(&there);
    // Nobody is free to drive the APC yet.
    engine.bot_registry.bots.get_mut(&bots[4]).unwrap().dev_held = true;
    crate::bot_vehicles::tests::crews::park(&mut engine, 180.);
    let now = until(&mut engine, START_MS, 5000, full(ESCORT));
    if drives(ESCORT)(&engine) {
        engine.end_trip(ESCORT, "stopped", at(now), 1).unwrap();
    }
    solid(&mut engine, &nothing_else());
    put_vehicle(&mut engine, ESCORT, [LEFT_X, 3., LEFT_Z], facing(90.));
    run(&mut engine, now, now + 5000, |engine, _| {
        assert!(full(ESCORT)(engine) && !drives(ESCORT)(engine));
    });
    engine.bot_registry.bots.get_mut(&bots[4]).unwrap().dev_held = false;
    let now = until(&mut engine, now + 5000, 40_000, drives(APC));
    until(&mut engine, now, 40_000, |engine| x(engine, ESCORT) > 185.);
    assert!(events(&engine, "gives_up").is_empty());
    assert_eq!(started_back(&engine), None);
}

#[test]
fn a_player_is_told_of_the_vehicle_on_the_only_way() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    // Far enough that a ride is worth it.
    roads(&mut engine, vec![to_capture(), to_line(0, 250.)]);
    nobody_comes(&mut engine, START_MS, START_MS + 1000);
    solid(&mut engine, &nothing_else());
    engine = walkable(engine);
    put_vehicle(&mut engine, OURS, [LEFT_X, 3., LEFT_Z], facing(90.));
    parks(&mut engine, BESIDE_THE_ROAD);
    nobody_comes(&mut engine, START_MS + 1000, CALLED_MS + 30_000);
    let rows = events(&engine, "nobody_comes");
    let told: Vec<_> = rows
        .iter()
        .map(|row| (&row["reason"], &row["parked"]))
        .collect();
    assert_eq!(told, [(&json!("parked_on"), &json!(OTHER))]);
    assert!(events(&engine, "no_way_back").is_empty());
}

#[test]
fn a_vehicle_that_comes_or_goes_later_counts_too() {
    let (mut engine, bots, now) = left_here(true, &[floor(), on_the_first_way()], 90.);
    nobody_lives(&mut engine, bots);
    let road = road_to_line(&engine);
    // How it would go now: so far back first, and by a metre in so many.
    let goes = |engine: &World| {
        let clear = engine.hindrance(OURS, &road).is_none();
        let back = engine.way_out(OURS, &road).map(|out| out.metres);
        clear.then(|| (back, engine.clear_run_in(OURS, &road).unwrap()))
    };
    let mut now = until(&mut engine, now, 2000, |engine| goes(engine).is_some());
    assert_eq!(goes(&engine), Some((None, 3.)));
    for (spot, back, run_in) in [
        (ON_THE_SECOND_WAY, None, Some(2.)),
        (ON_BOTH_STEEPER_WAYS, Some(9.), None),
        (ON_THE_SECOND_WAY, None, Some(2.)),
        (OUT_OF_THE_WAY, None, Some(3.)),
        (ON_THE_ROAD, Some(9.), None),
        (OUT_OF_THE_WAY, None, Some(3.)),
    ] {
        parks(&mut engine, spot);
        for _ in 0..30 {
            // It never says there is none while that is still looked at.
            let open = engine.hindrance(OURS, &road).is_none() || engine.is_looked_at(OURS);
            assert!(open, "{spot:?}");
            run(&mut engine, now, now + 50, |_, _| {});
            now += 50;
        }
        let (now_back, by) = goes(&engine).unwrap_or_else(|| panic!("{spot:?}"));
        assert_eq!(now_back, back, "{spot:?}");
        assert!(run_in.is_none_or(|run_in| run_in == by), "{spot:?} {by}");
    }
}

#[test]
fn a_way_that_was_clear_is_forgotten_as_soon_as_it_is_not() {
    let (mut engine, bots, now) = left_here(true, &[floor()], 90.);
    nobody_lives(&mut engine, bots);
    let road = road_to_line(&engine);
    let now = until(&mut engine, now, 2000, |engine| {
        engine.hindrance(OURS, &road).is_none()
    });
    let ([x0, y0, z0], [x1, _, z1]) = at_its_nose();
    placed(&mut engine, 3, &[([x0, y0, z0], [x1, 5., z1])]);
    let mut looks = 0;
    run(&mut engine, now, now + 200, |engine, _| {
        engine.hindrance(OURS, &road);
        looks += engine.bot_vehicles.ways.looks();
        assert!(looks == 0 || !engine.drives_on_from_beside(OURS, &road));
    });
    assert!(looks > 1);
}
