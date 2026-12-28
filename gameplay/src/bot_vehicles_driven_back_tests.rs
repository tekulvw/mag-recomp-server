//! SYNTHETIC: a bot has brought a player to the end of the road, and then the
//! player drives the APC away from there.
use super::*;

/// The road is 115 m long in Domination and 120 m in Interdiction.
const END: f32 = 215.;

/// The APC is there with the player in the back, and nobody else is aboard or
/// has anything to do with it. Another may have been `parked` on the road before,
/// so many metres from its end.
fn taken_there(domination: bool, parked: Option<f32>) -> (World, Vec<u16>, u64) {
    let (mut engine, bots) = if domination {
        let (mut engine, bots) = aboard(BACK, &AHEAD);
        roads(&mut engine, vec![to_capture(), to_line(0, END)]);
        (engine, bots)
    } else {
        let (engine, bots) = landing(&AHEAD);
        let mut engine = walkable(engine);
        join(&mut engine, SQUAD);
        sit(&mut engine, BACK);
        (engine, bots)
    };
    if let Some(before) = parked {
        let ahead = turned([0., 1., 0.], 90.);
        let at = if domination { END } else { 220. } - before;
        bring(&mut engine, THEIRS, [at, 3., LINE_Z], ahead);
    }
    let now = fetched(&mut engine);
    let now = live(&mut engine, now, 60_000, |engine| {
        !over(engine, OURS).is_empty()
    });
    assert_eq!(over(&engine, OURS), ["arrived"]);
    assert!(has(0)(&engine) && calls(&engine, OURS) == 1);
    // From here the ride is worth it to nobody.
    for (n, &bot) in bots.iter().enumerate() {
        stand(&mut engine, bot, [203. + 2. * n as f32, FLOOR, 106.]);
    }
    (engine, bots, now)
}

/// The player drives it back so many metres and then sits in the back again.
fn drives_back(engine: &mut World, metres: f32, now: u64) -> u64 {
    sit(engine, WHEEL);
    let now = drives_off(engine, OURS, -metres, now);
    sit(engine, BACK);
    now
}

fn nobody_is_called(engine: &mut World, from: u64) {
    run(engine, from, from + 90_000, |engine, ms| {
        assert_eq!(calls(engine, OURS), 1, "{ms}: {:#?}", rows(engine));
        assert!(has(0)(engine));
    });
}

#[test]
fn an_apc_a_player_has_driven_far_back_is_driven_there_again_and_again() {
    for (domination, rides) in [(true, 3), (false, 2)] {
        let (mut engine, bots, mut now) = taken_there(domination, None);
        let end = x(&engine, OURS);
        for ride in 2..=rides {
            let driven = drives_back(&mut engine, 100., now);
            assert!((x(&engine, OURS) - (end - 100.)).abs() < 1.);
            stand(&mut engine, bots[0], [205., FLOOR, 100.]);
            now = until(&mut engine, driven, 40_000, |engine| {
                calls(engine, OURS) == ride
            });
            assert!(
                (10_000..=13_000).contains(&(now - driven)),
                "{}",
                now - driven
            );
            let call = events(&engine, "called").pop().unwrap();
            assert_eq!(call["for_player"], true);
            now = live(&mut engine, now, 60_000, drives(OURS));
            // The wheel is theirs for the usual time after they have driven.
            assert!(now - driven >= 20_000, "{}", now - driven);
            now = live(&mut engine, now, 60_000, |engine| {
                over(engine, OURS).len() == ride
            });
            assert_eq!(over(&engine, OURS).last().unwrap(), "arrived");
            assert!((x(&engine, OURS) - end).abs() < 1.);
        }
    }
}

#[test]
fn a_player_who_stays_where_they_were_taken_gets_no_other_driver() {
    for parked in [None, Some(26.)] {
        for domination in [true, false] {
            let (mut engine, _, now) = taken_there(domination, parked);
            nobody_is_called(&mut engine, now);
        }
    }
}

#[test]
fn nobody_comes_for_one_that_is_still_near_where_it_arrived() {
    // Behind the other one it has more than 60 m of its road left after this.
    for (parked, back) in [(None, 30.), (Some(26.), 30.), (None, 3.)] {
        let (mut engine, _, now) = taken_there(true, parked);
        let now = drives_back(&mut engine, back, now);
        nobody_is_called(&mut engine, now);
    }
    // They only sit at the wheel for a while.
    let (mut engine, _, now) = taken_there(true, None);
    sit(&mut engine, WHEEL);
    run(&mut engine, now, now + 5000, |_, _| {});
    sit(&mut engine, BACK);
    nobody_is_called(&mut engine, now + 5000);
}

#[test]
fn bots_may_use_one_that_a_player_has_driven_back_and_left() {
    for domination in [true, false] {
        let (mut engine, bots, now) = taken_there(domination, None);
        let driven = drives_back(&mut engine, 100., now);
        let at = x(&engine, OURS);
        engine.active.as_mut().unwrap().ground_seat = None;
        walk_to(&mut engine, [at, FLOOR, 105.], driven);
        for (n, &bot) in bots.iter().enumerate() {
            stand(&mut engine, bot, [at + 2. * n as f32, FLOOR, 104.]);
        }
        let now = live(&mut engine, driven, 60_000, drives(OURS));
        assert!(
            (20_000..=23_000).contains(&(now - driven)),
            "{}",
            now - driven
        );
        assert_eq!(calls(&engine, OURS), 2);
        let call = events(&engine, "called").pop().unwrap();
        assert_eq!(call.get("for_player"), None);
    }
}

/// The squad's six have come without a player. All but the gunner are out again.
fn gunner_stays(domination: bool) -> (World, Vec<u16>, u64) {
    let (mut engine, bots) = if domination {
        let (mut engine, bots) = assault(&ROUND_IT);
        roads(&mut engine, vec![to_capture(), to_line(0, END)]);
        (engine, bots)
    } else {
        landing(&ROUND_IT)
    };
    let now = until(&mut engine, START_MS, 30_000, drives(OURS));
    let now = until(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    let now = until(&mut engine, now, 2000, has(1));
    assert_eq!(seats(&engine, OURS)[0].0, GUN);
    join(&mut engine, SQUAD);
    (engine, bots, now)
}

#[test]
fn the_crew_that_has_arrived_does_not_come_back_with_its_gunner() {
    for (domination, after, stays) in [
        (false, 1000, true),
        (false, 1000, false),
        (false, 20_000, true),
        (true, 20_000, false),
    ] {
        let what = format!("{domination} {after} {stays}");
        let (mut engine, bots, now) = gunner_stays(domination);
        run(&mut engine, now, now + after, |_, _| {});
        player_takes_wheel(&mut engine, OURS, now + after);
        let driven = drives_off(&mut engine, OURS, -100., now + after + 100);
        // The gunner rides along until the APC stands.
        assert!(has(1)(&engine), "{what}");
        let at = x(&engine, OURS);
        for (&bot, (_, from, z)) in bots.iter().zip(ROUND_IT) {
            if engine.bot_registry.bots[&bot].seat.is_none() {
                stand(&mut engine, bot, [at + from - START, FLOOR, z]);
            }
        }
        if stays {
            sit(&mut engine, BACK);
        } else {
            engine.active.as_mut().unwrap().ground_seat = None;
            walk_to(&mut engine, [at - 45., FLOOR, LINE_Z], driven);
        }
        let now = until(&mut engine, driven, 5000, |engine| {
            !over(engine, OURS).is_empty()
        });
        assert_eq!(over(&engine, OURS), ["arrived"], "{what}");
        assert!(has(0)(&engine));
        // From here on it is like any other that stands there.
        let now = until(&mut engine, now, 40_000, drives(OURS));
        assert_eq!(calls(&engine, OURS), 2, "{what}");
        if stays {
            assert!(now - driven >= 20_000, "{what}: {}", now - driven);
        }
        let now = until(&mut engine, now, 60_000, |engine| !drives(OURS)(engine));
        assert_eq!(states(&engine).last().unwrap(), "ended arrived");
        let now = until(&mut engine, now, 2000, has(1));
        // With a player aboard it leaves the gun to them and sits in the back.
        let (_, gunner) = seats(&engine, OURS)[0];
        run(&mut engine, now, now + 57_000, |engine, ms| {
            let [(seat, bot)] = seats(engine, OURS)[..] else {
                panic!("{what} {ms}: {:#?}", rows(engine))
            };
            assert!(bot == gunner && seat != WHEEL, "{what} {ms}: {seat}");
            assert!(stays || seat == GUN, "{what} {ms}: {seat}");
        });
        until(&mut engine, now + 57_000, 4000, has(0));
    }
}

#[test]
fn the_gunner_stays_while_the_player_only_halts() {
    for domination in [true, false] {
        let (mut engine, bots, now) = gunner_stays(domination);
        player_takes_wheel(&mut engine, OURS, now);
        let driven = drives_off(&mut engine, OURS, -100., now + 100);
        let at_wheel = driven + 10_000;
        run(&mut engine, driven, at_wheel, |engine, ms| {
            assert!(has(1)(engine), "{ms}: {:#?}", rows(engine));
            assert!(over(engine, OURS).is_empty() && walkers(engine).is_empty());
        });
        let key = engine.drivable(OURS).unwrap();
        assert!(engine.stands(key, at(at_wheel)) && calls(&engine, OURS) == 1);
        // Then they leave the wheel.
        let there = x(&engine, OURS);
        for (n, &bot) in bots.iter().enumerate() {
            if engine.bot_registry.bots[&bot].seat.is_none() {
                stand(&mut engine, bot, [there + 2. * n as f32, FLOOR, 104.]);
            }
        }
        sit(&mut engine, BACK);
        let now = until(&mut engine, at_wheel, 1000, |engine| {
            !over(engine, OURS).is_empty()
        });
        assert_eq!(over(&engine, OURS), ["arrived"]);
        assert!(has(0)(&engine));
        until(&mut engine, now, 40_000, |engine| calls(engine, OURS) == 2);
    }
}
