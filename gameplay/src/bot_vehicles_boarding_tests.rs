//! SYNTHETIC: bots walk right up to a vehicle before they are seated in it. Its
//! places to get in and out at are 0.9 m beside the hull, two on each side, and
//! 3.4 m before and behind it.
use super::*;
use crate::vehicle_exit::ExitCandidate;

const AT_ITS_SIDE: [[f32; 2]; 4] = [[2.4, 1.], [2.4, -1.], [-2.4, 1.], [-2.4, -1.]];
const AT_ITS_ENDS: [[f32; 2]; 2] = [[0., 6.9], [0., -6.9]];
/// From farther than this nobody was seated before either.
const REACH_M: f64 = 2.;

fn places_at(engine: &mut World, places: &[[f32; 2]]) {
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    for vehicle in vehicles.creations_mut() {
        let candidate = |&[x, z]: &[f32; 2]| ExitCandidate {
            ranking_offset: [x, 0., z],
            position_offset: [x, -1., z],
        };
        vehicle.passenger_exit_candidates = places.iter().map(candidate).collect();
    }
}

fn everywhere(engine: &mut World) {
    places_at(engine, &[&AT_ITS_SIDE[..], &AT_ITS_ENDS[..]].concat());
}

/// How a bot got in: how far from the hull it was seated, and how long after it
/// first came within reach.
#[derive(Debug)]
struct Boarded {
    bot: u16,
    off: f64,
    after: u64,
}

/// Go on until `vehicle` has `count` bots aboard. `walks` says whether they move.
fn board(
    engine: &mut World,
    vehicle: u16,
    (count, walks): (usize, bool),
    from: u64,
    within: u64,
) -> (u64, Vec<Boarded>) {
    let mut near = BTreeMap::new();
    let mut boarded: Vec<Boarded> = Vec::new();
    for now in (from..from + within).step_by(50) {
        let bots: Vec<_> = engine.bot_registry.bots.keys().copied().collect();
        let stood: BTreeMap<_, _> = bots
            .into_iter()
            .map(|bot| (bot, off_the_hull(engine, bot, vehicle)))
            .collect();
        for (&bot, _) in stood.iter().filter(|(_, off)| **off <= REACH_M) {
            near.entry(bot).or_insert(now);
        }
        match walks {
            true => {
                live(engine, now, 50, |_| true);
            }
            false => run(engine, now, now + 50, |_, _| {}),
        }
        for (_, bot) in seats(engine, vehicle) {
            if boarded.iter().all(|other| other.bot != bot) {
                let after = now + 50 - near.get(&bot).copied().unwrap_or(now + 50);
                let off = stood[&bot];
                boarded.push(Boarded { bot, off, after });
            }
        }
        if boarded.len() == count {
            return (now + 50, boarded);
        }
    }
    panic!("{boarded:?} {:#?}", rows(engine))
}

/// Everybody walked to within 1.5 m of the hull, or a step more.
fn right_beside(boarded: &[Boarded]) {
    for one in boarded {
        assert!(one.off <= 1.5, "{boarded:?}");
        assert!(one.after <= 2050, "{boarded:?}");
    }
}

#[test]
fn the_crew_of_an_escort_walks_up_to_it() {
    let bots = [(1, 85., 85.), (1, 85., 88.), (2, 85., 110.), (3, 75., 100.)];
    let (engine, _) = camp(&bots);
    let mut engine = walkable(engine);
    everywhere(&mut engine);
    let (now, boarded) = board(&mut engine, ESCORT, (4, true), START_MS, 15_000);
    right_beside(&boarded);
    // The driver has waited for them.
    assert!(!drives(ESCORT)(&engine) && events(&engine, "released").is_empty());
    live(&mut engine, now, 1500, drives(ESCORT));
}

#[test]
fn the_crew_of_a_squads_apc_walks_up_to_it() {
    let bots = [(0, 85., 85.), (0, 85., 112.), (0, 75., 100.)];
    for domination in [true, false] {
        let (engine, _) = if domination {
            assault(&bots)
        } else {
            landing(&bots)
        };
        let mut engine = walkable(engine);
        everywhere(&mut engine);
        let (now, boarded) = board(&mut engine, OURS, (3, true), START_MS, 15_000);
        right_beside(&boarded);
        live(&mut engine, now, 1500, drives(OURS));
    }
}

#[test]
fn a_driver_who_is_called_walks_up_to_the_apc() {
    let (mut engine, bots) = aboard(BACK, &AHEAD);
    everywhere(&mut engine);
    nobody_comes(&mut engine, START_MS, CALLED_MS);
    let (_, boarded) = board(&mut engine, OURS, (1, true), CALLED_MS, 60_000);
    assert_eq!(boarded[0].bot, bots[0]);
    right_beside(&boarded);
}

#[test]
fn it_goes_to_the_nearest_place_even_from_within_reach() {
    // 1.9 m from the hull, abreast of its middle.
    let (engine, bots) = camp(&[(1, START, 103.4)]);
    let mut engine = walkable(engine);
    everywhere(&mut engine);
    assert!(off_the_hull(&engine, bots[0], ESCORT) > 1.8);
    let (_, boarded) = board(&mut engine, ESCORT, (1, true), START_MS, 5000);
    right_beside(&boarded);
    let row = &events(&engine, "assigned")[0];
    assert!((0.5..2.).contains(&row["route_m"].as_f64().unwrap()));
    // Right there it gets in at once, without a walk.
    let (engine, _) = camp(&[(1, START + 1., 102.4)]);
    let mut engine = walkable(engine);
    everywhere(&mut engine);
    let (_, boarded) = board(&mut engine, ESCORT, (1, false), START_MS, 1000);
    assert!(
        boarded[0].off < 1. && boarded[0].after <= 300,
        "{boarded:?}"
    );
    assert_eq!(events(&engine, "assigned")[0]["route_m"], json!(0.0));
}

#[test]
fn one_who_gets_no_nearer_boards_from_there_after_2_s() {
    // Its legs do nothing.
    let (engine, _) = camp(&[(1, START, 103.4)]);
    let mut engine = walkable(engine);
    everywhere(&mut engine);
    let (_, boarded) = board(&mut engine, ESCORT, (1, false), START_MS, 5000);
    let after = boarded[0].after;
    assert!((2000..2400).contains(&after), "{after}");
    // A wall that the map of the ways knows nothing of stands before its side.
    let bots = [(1, 97., 110.), (1, 103., 112.)];
    let (engine, _) = camp(&bots);
    let mut engine = walkable(engine);
    everywhere(&mut engine);
    let floor = ([40., 1., 70.], [260., f64::from(FLOOR), 130.]);
    let wall = ([85., 2., 102.6], [115., 5., 102.8]);
    engine.collision_world = Some(mesh(engine.map_name(), &[floor, wall]));
    let (_, boarded) = board(&mut engine, ESCORT, (2, true), START_MS, 15_000);
    for one in &boarded {
        assert!(one.off > 1.5 && one.after <= 2050, "{boarded:?}");
    }
    assert!(events(&engine, "released").is_empty());
}

#[test]
fn without_a_way_to_its_side_it_boards_as_it_did() {
    // The only places are at its ends.
    let (engine, _) = camp(&[(1, 85., 100.)]);
    let mut engine = walkable(engine);
    places_at(&mut engine, &AT_ITS_ENDS);
    let (_, boarded) = board(&mut engine, ESCORT, (1, true), START_MS, 15_000);
    assert!(boarded[0].off < 5., "{boarded:?}");
    // No way at all, but it is within reach.
    let (mut engine, _) = camp(&[(1, START, 103.4)]);
    everywhere(&mut engine);
    let (_, boarded) = board(&mut engine, ESCORT, (1, true), START_MS, 1000);
    assert!(boarded[0].off > 1.8, "{boarded:?}");
}

#[test]
fn it_does_not_walk_round_the_hull_under_fire() {
    let (engine, bots) = camp(&[(1, START, 103.4)]);
    let mut engine = walkable(engine);
    everywhere(&mut engine);
    until(&mut engine, START_MS, 1000, |engine| {
        !walkers(engine).is_empty()
    });
    let now = START_MS + 1000;
    engine.bot_perception.hold_for_test(bots[0], at(now));
    let (_, boarded) = board(&mut engine, ESCORT, (1, false), now, 300);
    assert!(boarded[0].off > 1.8, "{boarded:?}");
}

#[test]
fn it_lets_go_when_a_player_drives_off_while_it_walks_up() {
    let (engine, bots) = camp(&[(1, START, 103.4)]);
    let mut engine = walkable(engine);
    everywhere(&mut engine);
    let now = until(&mut engine, START_MS, 1000, |engine| {
        !walkers(engine).is_empty()
    });
    run(&mut engine, now, now + 500, |engine, _| {
        assert_eq!(walkers(engine), bots);
    });
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(ESCORT, WHEEL));
    let level = turned([0., 1., 0.], 90.);
    put_vehicle(&mut engine, ESCORT, [START + 6., 3., LINE_Z], level);
    let now = until(&mut engine, now + 500, 100, |engine| {
        walkers(engine).is_empty()
    });
    assert_eq!(events(&engine, "released")[0]["reason"], "player_drives");
    assert!(!engine.bot_vehicles.sent(bots[0]));
    run(&mut engine, now, now + 5000, |engine, _| {
        assert!(walkers(engine).is_empty() && seats(engine, ESCORT).is_empty());
    });
}
