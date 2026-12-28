//! SYNTHETIC: a player who gets in at the wheel, because that is where a client
//! puts them, and moves on to another seat has not driven the vehicle. Neither
//! has one with whom it only rolls. Clients report the throttle when it is no
//! longer what they were told last.
use super::*;

/// So far in a tick of 50 ms: 1.25 m/s without a hand on the throttle, and 8.75.
const ROLLS_M: f32 = 1. / 16.;
const DRIVES_M: f32 = 7. / 16.;
const FORWARDS: Option<f32> = Some(-1.);
const RELEASED: Option<f32> = Some(0.);

fn changes_to(engine: &mut World, vehicle: u16, seat: u8, ms: u64) {
    let refused = ask(engine, &mut Clients::default(), vehicle, seat, ms);
    assert_eq!((refused, own_seat(engine)), (None, Some(seat)));
}

/// Tick for so long while the client of the player at the wheel reports. The
/// throttle is told once. Returns when that was over.
fn at_wheel(
    engine: &mut World,
    from: u64,
    lasts: u64,
    (metres, throttle): (f32, Option<f32>),
    look: impl Fn(&World),
) -> u64 {
    let vehicle = engine.active.as_ref().unwrap().ground_seat.unwrap();
    let mut told = throttle;
    for ms in (from..from + lasts).step_by(50) {
        live(engine, ms, 50, |_| true);
        report(engine, vehicle.vehicle_index, metres, told.take(), ms + 50);
        look(engine);
    }
    from + lasts
}

/// The player takes the wheel, stays there for so long and goes to the back.
fn passes(engine: &mut World, vehicle: u16, from: u64, lasts: u64, metres: f32) -> u64 {
    changes_to(engine, vehicle, WHEEL, from);
    let left = at_wheel(engine, from, lasts, (metres, None), |_| {});
    changes_to(engine, vehicle, BACK, left);
    left
}

fn driver_of(engine: &World, vehicle: u16) -> Option<u16> {
    engine.bot_driver(vehicle).map(|driver| driver.bot)
}

/// `bot` sets off with the APC so long after the bots' first tick, and nobody was
/// released before.
fn sets_off(engine: &mut World, bot: u16, from: u64, due: u64) {
    let off = live(engine, from, 90_000, drives(OURS)) - FIRST_MS;
    assert!((due - 250..due + 2500).contains(&off), "{off}, not {due}");
    assert_eq!(driver_of(engine, OURS), Some(bot));
    assert!(went(engine).is_empty(), "{:#?}", rows(engine));
}

// ---- The bot that stays by the APC ---------------------------------------

#[test]
fn passing_through_the_wheel_costs_no_ride() {
    // From when, how long, and when the 10 s off the wheel are over.
    let table = [
        (62_000, 300, 70_300),
        (62_000, 3000, 73_000),
        (50_000, 15_000, 75_000),
    ];
    for domination in [true, false] {
        for (from, lasts, due) in table {
            let (mut engine, bot) = placed_for_player(domination, Some(BACK));
            run_all(&mut engine, FIRST_MS, FIRST_MS + from, |_| {});
            let left = passes(&mut engine, OURS, FIRST_MS + from, lasts, 0.);
            sets_off(&mut engine, bot, left, due);
        }
    }
}

/// The last throttle the clients were told of a vehicle that stands.
fn last_told(engine: &mut World, throttle: f32, ms: u64) {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let (key, pose) = (
        runtime.get(OURS).unwrap().key,
        runtime.get(OURS).unwrap().pose,
    );
    runtime.drive(key, pose, throttle, false, ms).unwrap();
}

#[test]
fn the_bot_keeps_up_with_an_apc_that_rolls_away() {
    // 6 m, and as far as one rolled in the lab. A throttle left over from the last
    // driver is not the player's. The road to the bunker line is too short for more.
    for (lasts, stale) in [(5000, false), (12_000, false), (12_000, true)] {
        let (mut engine, bot) = placed_for_player(lasts < 6000, Some(BACK));
        let from = FIRST_MS + 30_000;
        run_all(&mut engine, FIRST_MS, from, |_| {});
        if stale {
            last_told(&mut engine, -1., from);
        }
        let start = x(&engine, OURS);
        changes_to(&mut engine, OURS, WHEEL, from);
        let left = at_wheel(&mut engine, from, lasts, (ROLLS_M, None), |engine| {
            assert!(on_duty(engine, bot) && has(0)(engine));
            assert!(off_the_hull(engine, bot, OURS) < 4.);
        });
        assert!(x(&engine, OURS) >= start + 5.);
        changes_to(&mut engine, OURS, BACK, left);
        run_all(&mut engine, left, left + 3000, |_| {});
        let off = off_the_hull(&engine, bot, OURS);
        assert!((0.4..=2.).contains(&off), "{off}");
        sets_off(&mut engine, bot, left + 3000, 70_000);
    }
}

#[test]
fn it_goes_to_fight_if_it_cannot_follow_the_apc() {
    let (mut engine, bot) = placed_for_player(true, None);
    let now = FIRST_MS + 5000;
    run_all(&mut engine, FIRST_MS, now, |_| {});
    // Nobody can walk there.
    let level = turned([0., 1., 0.], 90.);
    put_vehicle(&mut engine, OURS, [START, 3., 50.], level);
    run_all(&mut engine, now, now + 4000, |engine| {
        assert!(on_duty(engine, bot))
    });
    live(&mut engine, now + 4000, 3000, |engine| {
        !on_duty(engine, bot)
    });
    assert_eq!(went(&engine), ["no_way"]);
}

/// Whether a bot stands where the vehicle comes if it rolls straight on.
fn in_its_line(engine: &World, bot: u16, vehicle: u16) -> bool {
    let beside = (feet(engine, bot).z - pose(engine, vehicle).position.z).abs();
    f64::from(beside) < HALF[0] + 0.4 && off_the_hull(engine, bot, vehicle) < 2.5
}

#[test]
fn it_is_not_sent_behind_an_apc_with_a_player_at_the_wheel() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let from = FIRST_MS + 10_000;
    run_all(&mut engine, FIRST_MS, from, |_| {});
    exits_only_behind(&mut engine);
    changes_to(&mut engine, OURS, WHEEL, from);
    let now = at_wheel(&mut engine, from, 4500, (-ROLLS_M, None), |engine| {
        assert!(on_duty(engine, bot) && !in_its_line(engine, bot, OURS));
    });
    at_wheel(&mut engine, now, 2500, (-ROLLS_M, None), |_| {});
    assert_eq!(events(&engine, "follows").len(), 0);
    assert_eq!(went(&engine), ["no_way"]);
}

#[test]
fn it_does_not_run_after_an_apc_a_player_drives_about() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let from = FIRST_MS + 10_000;
    run_all(&mut engine, FIRST_MS, from, |_| {});
    changes_to(&mut engine, OURS, WHEEL, from);
    let mut now = at_wheel(&mut engine, from, 500, (DRIVES_M, FORWARDS), |_| {});
    // One of the looks may have been before it was a drive.
    let before = events(&engine, "follows").len();
    assert!(before <= 1);
    for n in 0..4 {
        let by = if n % 2 == 0 { -ROLLS_M } else { ROLLS_M };
        let throttle = Some(-by.signum());
        now = at_wheel(&mut engine, now, 1000, (2. * by, throttle), |engine| {
            assert!(on_duty(engine, bot))
        });
    }
    assert_eq!(events(&engine, "follows").len(), before);
    // Once they are in the back it comes.
    changes_to(&mut engine, OURS, BACK, now);
    run_all(&mut engine, now, now + 4000, |_| {});
    assert_eq!(events(&engine, "follows").len(), before + 1);
    assert!(off_the_hull(&engine, bot, OURS) <= 2.);
}

#[test]
fn a_touch_of_the_throttle_is_not_a_drive() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let from = FIRST_MS + 62_000;
    run_all(&mut engine, FIRST_MS, from, |_| {});
    changes_to(&mut engine, OURS, WHEEL, from);
    // 1 m with it, and 3 m more without.
    let now = at_wheel(&mut engine, from, 200, (0.25, FORWARDS), |_| {});
    let left = at_wheel(&mut engine, now, 2400, (ROLLS_M, RELEASED), |_| {});
    changes_to(&mut engine, OURS, BACK, left);
    sets_off(&mut engine, bot, left, 72_600);
}

#[test]
fn it_goes_when_the_player_drives_after_rolling() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let from = FIRST_MS + 20_000;
    run_all(&mut engine, FIRST_MS, from, |_| {});
    changes_to(&mut engine, OURS, WHEEL, from);
    let now = at_wheel(&mut engine, from, 6000, (ROLLS_M, None), |engine| {
        assert!(on_duty(engine, bot))
    });
    let now = at_wheel(&mut engine, now, 1000, (DRIVES_M, FORWARDS), |_| {});
    assert_eq!(went(&engine), ["player_drives"]);
    assert!(!on_duty(&engine, bot));
    // Also if they are out again before anybody looks.
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    run_all(&mut engine, FIRST_MS, from, |_| {});
    changes_to(&mut engine, OURS, WHEEL, from);
    for n in 1..=20 {
        let throttle = FORWARDS.filter(|_| n == 1);
        report(&mut engine, OURS, DRIVES_M, throttle, from + 2 * 50 * n);
    }
    let left = from + 2000;
    changes_to(&mut engine, OURS, BACK, left);
    live(&mut engine, left.max(now), 500, |engine| {
        !on_duty(engine, bot)
    });
    assert_eq!(went(&engine), ["apc_left"]);
}

#[test]
fn it_does_not_wait_for_ever_for_a_player_who_only_sits_at_the_wheel() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let from = FIRST_MS + 40_000;
    run_all(&mut engine, FIRST_MS, from, |_| {});
    changes_to(&mut engine, OURS, WHEEL, from);
    // 20 s after the 60, and it has no seat before.
    let now = at_wheel(&mut engine, from, 39_500, (0., None), |engine| {
        assert!(on_duty(engine, bot) && has(0)(engine));
    });
    let now = at_wheel(&mut engine, now, 1000, (0., None), |_| {});
    assert_eq!(went(&engine), ["no_ride"]);
    at_wheel(&mut engine, now, 20_000, (0., None), |engine| {
        assert!(has(0)(engine) && walkers(engine).is_empty());
    });
}

#[test]
fn who_waits_in_the_back_waits_no_longer_because_another_passes_through() {
    // Until when the other one sits at the wheel, and when the APC sets off.
    for (until, due) in [(67_000, 70_000), (75_000, 75_000)] {
        let mut engine = with_player(true);
        let mate = join_on_foot(&mut engine, 90);
        let own = engine.active.as_ref().unwrap().squad_catalog.clone();
        engine.peers.get_mut(&mate).unwrap().squad_catalog = own;
        place_all(&mut engine);
        let bot = the_one(&engine);
        engine.peers.get_mut(&mate).unwrap().ground_seat = Some(in_seat(OURS, BACK));
        sit(&mut engine, 3);
        let from = FIRST_MS + 64_000;
        run_all(&mut engine, FIRST_MS, from, |_| {});
        changes_to(&mut engine, OURS, WHEEL, from);
        let left = FIRST_MS + until;
        at_wheel(&mut engine, from, left - from, (0., None), |_| {});
        let refused = get_out(&mut engine, &mut Clients::default(), OURS, WHEEL, left);
        assert_eq!((refused, own_seat(&engine)), (None, None));
        sets_off(&mut engine, bot, left, due);
    }
}

// ---- At the wheel when the first bots come in ----------------------------

/// A player of the squad has got in at the wheel before that.
fn seated_at_the_wheel(domination: bool) -> World {
    let mut engine = with_player(domination);
    // Nobody is on foot: the bots come in with the first wave.
    let wave = TeamWaveClock::starting(at(0), Duration::from_secs(20));
    engine.team_waves[0] = Some(wave);
    sit(&mut engine, WHEEL);
    let runtime = engine.ground_runtime.as_mut().unwrap();
    runtime.begin_driver(OURS, FIRST_MS - 3500).unwrap();
    engine
}

#[test]
fn one_stays_for_a_player_the_game_has_put_at_the_wheel() {
    for domination in [true, false] {
        for lasts in [300, 3000, 15_000] {
            let mut engine = seated_at_the_wheel(domination);
            place_all(&mut engine);
            let bot = the_one(&engine);
            let off = off_the_hull(&engine, bot, OURS);
            assert!((0.4..=2.).contains(&off), "{off}");
            let left = at_wheel(&mut engine, FIRST_MS, lasts, (0., None), |engine| {
                assert!(on_duty(engine, bot) && has(0)(engine));
            });
            changes_to(&mut engine, OURS, BACK, left);
            sets_off(&mut engine, bot, left, 70_000);
        }
    }
}

#[test]
fn one_who_stays_for_a_player_at_the_wheel_goes_when_they_drive_off() {
    // Forwards and backwards.
    for (metres, throttle) in [(DRIVES_M, -1.), (-DRIVES_M, 1.)] {
        let mut engine = seated_at_the_wheel(true);
        place_all(&mut engine);
        let bot = the_one(&engine);
        let now = at_wheel(&mut engine, FIRST_MS, 5000, (0., None), |engine| {
            assert!(on_duty(engine, bot))
        });
        at_wheel(&mut engine, now, 2000, (metres, Some(throttle)), |_| {});
        assert_eq!(went(&engine), ["player_drives"]);
        assert!(!on_duty(&engine, bot));
        assert!(records(&engine, "bot_run_over").is_empty());
    }
}

#[test]
fn one_who_stays_for_a_player_who_never_leaves_the_wheel_goes_after_80_s() {
    let mut engine = seated_at_the_wheel(true);
    place_all(&mut engine);
    let bot = the_one(&engine);
    let now = at_wheel(&mut engine, FIRST_MS, 79_500, (0., None), |engine| {
        assert!(on_duty(engine, bot) && has(0)(engine));
    });
    let left = at_wheel(&mut engine, now, 3000, (0., None), |_| {});
    assert_eq!(went(&engine), ["no_ride"]);
    // In the back they still get a driver.
    changes_to(&mut engine, OURS, BACK, left);
    live(&mut engine, left, 30_000, drives(OURS));
    assert_eq!(own_seat(&engine), Some(BACK));
}

#[test]
fn one_who_stays_is_not_in_the_way_of_an_apc_that_rolls_at_the_opening() {
    for metres in [ROLLS_M, -ROLLS_M] {
        let mut engine = seated_at_the_wheel(true);
        // It rolls already when they come in, and goes on.
        for ms in (FIRST_MS - 1000..FIRST_MS).step_by(50) {
            report(&mut engine, OURS, metres, None, ms);
        }
        place_all(&mut engine);
        let bot = the_one(&engine);
        let left = at_wheel(&mut engine, FIRST_MS, 5000, (metres, None), |engine| {
            assert!(on_duty(engine, bot));
            let off = off_the_hull(engine, bot, OURS);
            assert!((0.3..4.).contains(&off), "{off}");
        });
        assert!(records(&engine, "bot_run_over").is_empty());
        changes_to(&mut engine, OURS, BACK, left);
        // Off its start it has the time that counts from when it was placed.
        sets_off(&mut engine, bot, left, 70_000);
    }
}

/// People get out 1.7 m behind the vehicles and nowhere else.
fn exits_only_behind(engine: &mut World) {
    let all = engine.ground_vehicles.as_mut().unwrap().creations_mut();
    for vehicle in all {
        let exits = &mut vehicle.passenger_exit_candidates;
        exits.truncate(1);
        for at in exits {
            for offset in [&mut at.position_offset, &mut at.ranking_offset] {
                (offset[0], offset[2]) = (0., -5.2);
            }
        }
    }
}

#[test]
fn an_apc_that_has_rolled_off_its_start_before_the_opening_is_the_players_for_60_s_too() {
    // How far, in 3 s.
    for metres in [2.5, 7.5] {
        let mut engine = seated_at_the_wheel(false);
        for n in 1..=60 {
            let ms = FIRST_MS - 3100 + 50 * n;
            report(&mut engine, OURS, metres / 60., None, ms);
        }
        let rolled = x(&engine, OURS) - START;
        assert!((rolled - metres).abs() < 1.5, "{rolled}");
        place_all(&mut engine);
        let bot = the_one(&engine);
        let left = at_wheel(&mut engine, FIRST_MS, 300, (0., None), |_| {});
        changes_to(&mut engine, OURS, BACK, left);
        sets_off(&mut engine, bot, left, 70_000);
    }
}

#[test]
fn nobody_stays_where_an_apc_with_a_player_at_the_wheel_would_roll_over_them() {
    let start = |seat| {
        let mut engine = seated_at_the_wheel(true);
        sit(&mut engine, seat);
        walled(&mut engine, 90., &[]);
        exits_only_behind(&mut engine);
        place_all(&mut engine);
        engine
    };
    // One stands behind it if nobody is at the wheel.
    assert_eq!(stays(&start(BACK)).len(), 1);
    everybody_starts_normally(&start(WHEEL), Some("no_room"));
}

#[test]
fn nobody_stays_if_the_player_has_driven_before_the_bots_come_in() {
    let mut engine = seated_at_the_wheel(true);
    drives_off(&mut engine, OURS, 4., FIRST_MS - 900);
    place_all(&mut engine);
    everybody_starts_normally(&engine, Some("player_drives"));
}

// ---- A bot that is on its way --------------------------------------------

/// The one that stood by the APC is dead, and another one is called for the
/// player. It has walked for 2 s.
fn on_its_way() -> (World, u16, u64) {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    run_all(&mut engine, FIRST_MS, FIRST_MS + 5000, |_| {});
    kill(&mut engine, bot, FIRST_MS + 5000);
    let now = live(&mut engine, FIRST_MS + 5000, 70_000, |engine| {
        !events(engine, "assigned").is_empty()
    });
    let [walker] = walkers(&engine)[..] else {
        panic!("{:#?}", rows(&engine))
    };
    assert_eq!(went(&engine), ["died"]);
    engine.writer.clear();
    run_all(&mut engine, now, now + 2000, |_| {});
    (engine, walker, now + 2000)
}

#[test]
fn a_bot_on_its_way_comes_for_a_player_who_passes_through_the_wheel() {
    let table = [(300, 0.), (3000, 0.), (15_000, 0.), (12_000, ROLLS_M)];
    for (lasts, metres) in table {
        let (mut engine, walker, now) = on_its_way();
        let left = passes(&mut engine, OURS, now, lasts, metres);
        assert!(went(&engine).is_empty() && walkers(&engine) == [walker]);
        let there = live(&mut engine, left - 50, 30_000, |engine| {
            off_the_hull(engine, walker, OURS) <= 2. || drives(OURS)(engine)
        });
        // It walks up for 2 s at most.
        let off = live(&mut engine, there - 50, 4000, drives(OURS));
        assert_eq!(driver_of(&engine, OURS), Some(walker), "{off}");
        assert!(went(&engine).is_empty(), "{:#?}", rows(&engine));
    }
}

#[test]
fn a_bot_that_waits_outside_gets_in_when_the_player_makes_room() {
    let (mut engine, walker, now) = on_its_way();
    let near = live(&mut engine, now, 30_000, |engine| {
        off_the_hull(engine, walker, OURS) <= 4.
    });
    changes_to(&mut engine, OURS, WHEEL, near);
    let left = at_wheel(&mut engine, near, 15_000, (0., None), |engine| {
        assert!(has(0)(engine) && walkers(engine) == [walker]);
    });
    changes_to(&mut engine, OURS, BACK, left);
    live(&mut engine, left, 1500, drives(OURS));
    assert_eq!(seats(&engine, OURS), [(WHEEL, walker)]);
}

#[test]
fn a_bot_that_waits_outside_keeps_up_with_an_apc_that_rolls_away() {
    let (mut engine, walker, now) = on_its_way();
    let near = live(&mut engine, now, 30_000, |engine| {
        off_the_hull(engine, walker, OURS) <= 2.
    });
    changes_to(&mut engine, OURS, WHEEL, near);
    let left = at_wheel(&mut engine, near, 8000, (-ROLLS_M, None), |engine| {
        assert!(walkers(engine) == [walker] && has(0)(engine));
        assert!(off_the_hull(engine, walker, OURS) < 4.);
    });
    changes_to(&mut engine, OURS, BACK, left);
    live(&mut engine, left, 5000, drives(OURS));
    assert_eq!(driver_of(&engine, OURS), Some(walker));
}

#[test]
fn a_bot_on_its_way_is_not_sent_behind_an_apc_with_a_player_at_the_wheel() {
    // While it is still far away, and once it is there.
    for within in [40., 2.] {
        let (mut engine, walker, now) = on_its_way();
        let near = live(&mut engine, now, 30_000, |engine| {
            off_the_hull(engine, walker, OURS) <= within
        });
        exits_only_behind(&mut engine);
        changes_to(&mut engine, OURS, WHEEL, near);
        let left = at_wheel(&mut engine, near, 8000, (-ROLLS_M, None), |engine| {
            assert!(walkers(engine) == [walker] && has(0)(engine));
            assert!(!in_its_line(engine, walker, OURS));
        });
        // With nobody at the wheel it goes there and gets in.
        changes_to(&mut engine, OURS, BACK, left);
        live(&mut engine, left, 30_000, drives(OURS));
        assert_eq!(driver_of(&engine, OURS), Some(walker));
    }
}

#[test]
fn a_bot_on_its_way_goes_back_if_the_player_drives_or_stays_at_the_wheel() {
    let (mut engine, _, now) = on_its_way();
    changes_to(&mut engine, OURS, WHEEL, now);
    let now = at_wheel(&mut engine, now, 1000, (DRIVES_M, FORWARDS), |_| {});
    assert_eq!(went(&engine), ["player_drives"]);
    // The crew is over when it stands.
    at_wheel(&mut engine, now, 500, (0., RELEASED), |_| {});
    assert_eq!(over(&engine, OURS), ["player_drives"]);

    let (mut engine, _, now) = on_its_way();
    changes_to(&mut engine, OURS, WHEEL, now);
    let now = at_wheel(&mut engine, now, 19_500, (0., None), |engine| {
        assert!(went(engine).is_empty())
    });
    at_wheel(&mut engine, now, 1000, (0., None), |_| {});
    assert_eq!(went(&engine), ["player_at_wheel"]);
    assert_eq!(over(&engine, OURS), ["player_at_wheel"]);
}

// ---- A bot at the wheel --------------------------------------------------

/// The bot drives its player at full speed.
fn driven() -> (World, u16, u64) {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let config = engine.v212.unwrap().config();
    engine.v212 = Some(Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config.with_wheel_pause(Some("0")).unwrap(),
    ));
    let off = live(&mut engine, FIRST_MS, 80_000, drives(OURS));
    let now = live(&mut engine, off, 6000, |engine| speed(engine, OURS) > 8.5);
    (engine, bot, now)
}

#[test]
fn who_takes_over_a_moving_apc_and_drives_on_has_driven_it() {
    // The client has nothing to say of a throttle that is as the bot's was.
    let (mut engine, bot, now) = driven();
    changes_to(&mut engine, OURS, WHEEL, now);
    let left = at_wheel(&mut engine, now, 2000, (DRIVES_M, None), |_| {});
    changes_to(&mut engine, OURS, BACK, left);
    let took = live(&mut engine, left, 30_000, |engine| {
        driver_of(engine, OURS).is_some()
    });
    assert!((20_000..23_000).contains(&(took - left)), "{}", took - left);
    assert_eq!(driver_of(&engine, OURS), Some(bot));
}

#[test]
fn who_only_passes_through_the_wheel_of_a_moving_apc_is_driven_on() {
    let (mut engine, bot, now) = driven();
    changes_to(&mut engine, OURS, WHEEL, now);
    // It rolls on fast, but the first thing the client says is that nobody has a
    // hand on the throttle.
    let left = at_wheel(&mut engine, now, 1000, (0.3125, RELEASED), |_| {});
    changes_to(&mut engine, OURS, BACK, left);
    // 10 s after it has set off before, and not 20 after the player was there.
    let on = live(&mut engine, left, 15_000, drives(OURS)) - left;
    assert!(on < 8000, "{on}");
    assert_eq!(driver_of(&engine, OURS), Some(bot));
}

// ---- Escorts -------------------------------------------------------------

/// A player stands beside an Escort when it is captured. The bots wait beside it
/// too. The time 4 s later.
fn at_an_escort() -> (World, u64) {
    let (engine, _) = camp(&BESIDE);
    beside_the_escort(engine)
}

fn beside_the_escort(engine: World) -> (World, u64) {
    let mut engine = walkable(engine);
    let beside = [START + 1., FLOOR, LINE_Z + 4.];
    walk_to(&mut engine, beside, START_MS);
    let now = START_MS + 4000;
    run_all(&mut engine, START_MS, now, |_| {});
    walk_to(&mut engine, beside, now);
    (engine, now)
}

fn someone_aboard(engine: &World) -> bool {
    engine.bots_aboard(ESCORT).next().is_some()
}

#[test]
fn the_20_s_with_an_escort_go_on_while_a_player_passes_through() {
    for lasts in [300, 3000, 15_000] {
        let (mut engine, from) = at_an_escort();
        let left = passes(&mut engine, ESCORT, from, lasts, 0.);
        let took = live(&mut engine, left, 30_000, someone_aboard) - START_MS;
        assert!((20_000..21_500).contains(&took), "{lasts}: {took}");
        // One of them because the player has a seat of theirs in the end.
        assert_eq!(went(&engine), ["place_taken"]);
    }
}

#[test]
fn a_bot_that_waits_behind_a_vehicle_goes_when_a_player_takes_the_wheel() {
    let (mut engine, bots) = camp(&[(1, START - 9., LINE_Z)]);
    exits_only_behind(&mut engine);
    let (mut engine, from) = beside_the_escort(engine);
    assert_eq!(walkers(&engine), bots);
    assert!(in_its_line(&engine, bots[0], ESCORT));
    changes_to(&mut engine, ESCORT, WHEEL, from);
    // It has 5 s to find another place, if there is one.
    let now = at_wheel(&mut engine, from, 4500, (0., None), |engine| {
        assert_eq!(walkers(engine), bots);
    });
    at_wheel(&mut engine, now, 1000, (0., None), |_| {});
    assert_eq!(went(&engine), ["no_way"]);
}

#[test]
fn the_20_s_after_a_drive_go_on_while_a_player_passes_through() {
    let (mut engine, from) = at_an_escort();
    changes_to(&mut engine, ESCORT, WHEEL, from);
    let left = at_wheel(&mut engine, from, 1000, (DRIVES_M, FORWARDS), |_| {});
    changes_to(&mut engine, ESCORT, BACK, left);
    run_all(&mut engine, left, left + 8000, |_| {});
    let again = passes(&mut engine, ESCORT, left + 8000, 1000, 0.);
    let took = live(&mut engine, again, 30_000, someone_aboard) - left;
    assert!((20_000..22_500).contains(&took), "{took}");
}

/// A player gets in at the wheel, does this and goes to the back: whether they
/// have driven it.
fn has_driven(engine: &mut World, metres: f32, throttle: Option<f32>) -> bool {
    changes_to(engine, OURS, WHEEL, FIRST_MS);
    let left = at_wheel(engine, FIRST_MS, 1000, (metres, throttle), |_| {});
    changes_to(engine, OURS, BACK, left);
    let runtime = engine.ground_runtime.as_ref().unwrap();
    runtime.get(OURS).unwrap().was_driven()
}

#[test]
fn it_is_driving_only_with_the_throttle_pressed() {
    let table = [
        (DRIVES_M, FORWARDS, true),
        (-DRIVES_M, Some(1.), true),
        // Slowly up a slope too.
        (6. / 32., FORWARDS, true),
        (DRIVES_M, RELEASED, false),
        (DRIVES_M, None, false),
        (0., FORWARDS, false),
    ];
    for (metres, throttle, drives) in table {
        let (mut engine, _) = placed_for_player(true, Some(BACK));
        let driven = has_driven(&mut engine, metres, throttle);
        assert_eq!(driven, drives, "{metres} {throttle:?}");
    }
}

#[test]
fn a_refused_place_does_not_cost_the_throttle_reported_with_it() {
    // What the clients were told last, what the refused report says, and whether
    // 9 m/s without another word is driving then.
    for (told, throttle, drives) in [(0., FORWARDS, true), (-1., RELEASED, false)] {
        let (mut engine, _) = placed_for_player(true, Some(BACK));
        last_told(&mut engine, told, FIRST_MS);
        changes_to(&mut engine, OURS, WHEEL, FIRST_MS);
        let before = engine.ground_runtime.as_ref().unwrap().get(OURS).unwrap();
        let (place, controls) = (before.pose, before.driver_controls);
        let mut far = place.position;
        far.x += 100.;
        send_report(&mut engine, OURS, far, throttle, FIRST_MS + 50);
        let after = engine.ground_runtime.as_ref().unwrap().get(OURS).unwrap();
        assert_eq!((after.pose, after.driver_controls), (place, controls));
        assert!(!after.was_driven());
        at_wheel(&mut engine, FIRST_MS + 50, 1000, (DRIVES_M, None), |_| {});
        let runtime = engine.ground_runtime.as_ref().unwrap();
        assert_eq!(runtime.get(OURS).unwrap().was_driven(), drives);
    }
}

#[test]
fn without_a_throttle_in_the_reports_the_speed_decides() {
    for (metres, drives) in [(DRIVES_M, true), (ROLLS_M, false)] {
        let (mut engine, _) = placed_for_player(true, Some(BACK));
        let mut config = engine.v212.unwrap().config();
        let vehicles = config.indices.vehicles().with_ground_throttle(Some("0"));
        config.indices = config.indices.with_vehicles(vehicles.unwrap());
        engine.v212 = Some(Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            config,
        ));
        assert_eq!(has_driven(&mut engine, metres, None), drives);
    }
}

// ---- Beside its road -----------------------------------------------------

/// Where the players leave the APC, with something before its nose: 9 m to the
/// left of the road, a little farther on than its start.
const LEFT_AT: [f32; 3] = [START + 6., 3., LINE_Z + 9.];

/// The bots can walk round that thing, which is there from the start.
fn with_something_beside(engine: World) -> World {
    let mut engine = engine;
    let [x, _, z] = LEFT_AT.map(f64::from);
    let nose = x + HALF[1] + 0.3;
    let floor = ([40., 1., 70.], [260., f64::from(FLOOR), 130.]);
    let thing = ([nose, 2., z - 1.5], [nose + 1., 2.9, z + 1.5]);
    engine.collision_world = Some(mesh(engine.map_name(), &[floor, thing]));
    walkable(engine)
}

fn beside_its_road(engine: &mut World) {
    put_vehicle(engine, OURS, LEFT_AT, turned([0., 1., 0.], 90.));
}

/// The player at the wheel takes the APC there from its start, in 24 ticks.
fn goes_beside_its_road(engine: &mut World, from: u64, throttle: Option<f32>) -> u64 {
    let start = pose(engine, OURS).position;
    let on = |a: f32, b: f32, n: u64| a + (b - a) * n as f32 / 24.;
    for n in 1..=24 {
        let ms = from + 50 * n;
        live(engine, ms - 50, 50, |_| true);
        let place = CharacterPosition {
            x: on(start.x, LEFT_AT[0], n),
            z: on(start.z, LEFT_AT[2], n),
            ..start
        };
        send_report(engine, OURS, place, throttle.filter(|_| n == 1), ms);
    }
    from + 24 * 50
}

/// A bot takes the wheel, backs up straight and goes back to the road.
fn backs_up_and_drives_on(engine: &mut World, from: u64) -> u64 {
    let took = live(engine, from, 80_000, |engine| {
        driver_of(engine, OURS).is_some()
    });
    let off = live(engine, took, 5000, drives(OURS));
    let back = |engine: &World| {
        let rows = records(engine, "bot_drive");
        rows.iter().any(|row| row["straight_back_m"].is_number())
    };
    live(engine, off, 60_000, |engine| {
        let at = pose(engine, OURS).position;
        back(engine) && at.x > LEFT_AT[0] + 8. && (at.z - LINE_Z).abs() < 1.
    });
    assert!(events(engine, "no_way_back").is_empty());
    took
}

#[test]
fn after_a_drive_beside_the_road_a_bot_backs_up_and_drives_on_20_s_later() {
    for domination in [true, false] {
        // In the 60 s, and after them: then a crew is there first.
        for (from, due) in [(50_000, 20_000), (65_000, 20_000)] {
            let (engine, _) = placed_for_player(domination, Some(BACK));
            let mut engine = with_something_beside(engine);
            let from = FIRST_MS + from;
            run_all(&mut engine, FIRST_MS, from, |_| {});
            changes_to(&mut engine, OURS, WHEEL, from);
            let left = goes_beside_its_road(&mut engine, from, FORWARDS);
            assert_eq!(went(&engine), ["player_drives"]);
            changes_to(&mut engine, OURS, BACK, left);
            let took = backs_up_and_drives_on(&mut engine, left) - left;
            assert!((due..due + 3500).contains(&took), "{took}");
        }
    }
}

#[test]
fn sitting_at_the_wheel_beside_the_road_starts_no_20_s() {
    // As on the road: from when, how long, and when the 10 s off the wheel are
    // over. It is looked where it can go only then, in the last row across the
    // end of the time a bot stays without a ride.
    let table = [
        (62_000, 300, 70_300),
        (62_000, 3000, 73_000),
        (50_000, 15_000, 75_000),
        (60_500, 9000, 79_000),
    ];
    for domination in [true, false] {
        for (from, lasts, due) in table {
            let (engine, bot) = placed_for_player(domination, Some(BACK));
            let mut engine = with_something_beside(engine);
            beside_its_road(&mut engine);
            run_all(&mut engine, FIRST_MS, FIRST_MS + from, |_| {});
            let left = passes(&mut engine, OURS, FIRST_MS + from, lasts, 0.);
            let took = backs_up_and_drives_on(&mut engine, left) - FIRST_MS;
            assert!((due..due + 2500).contains(&took), "{took}, not {due}");
            assert_eq!(driver_of(&engine, OURS), Some(bot));
            assert!(went(&engine).is_empty(), "{:?}", went(&engine));
        }
    }
}

#[test]
fn one_stays_by_an_apc_beside_its_road_too() {
    // Where it can go is not known when the bots come in.
    for domination in [true, false] {
        for seat in [WHEEL, BACK] {
            let mut engine = with_something_beside(seated_at_the_wheel(domination));
            sit(&mut engine, seat);
            beside_its_road(&mut engine);
            place_all(&mut engine);
            let bot = the_one(&engine);
            if seat == WHEEL {
                at_wheel(&mut engine, FIRST_MS, 3000, (0., None), |_| {});
                changes_to(&mut engine, OURS, BACK, FIRST_MS + 3000);
            } else {
                run_all(&mut engine, FIRST_MS, FIRST_MS + 3000, |_| {});
            }
            let took = backs_up_and_drives_on(&mut engine, FIRST_MS + 3000);
            assert!(took >= FIRST_MS + 70_000, "{took}");
            assert_eq!(driver_of(&engine, OURS), Some(bot));
        }
    }
}

#[test]
fn a_left_apc_that_a_player_has_moved_is_looked_at_anew_once_it_stands() {
    // Driven there and rolled there. It rolls on for a second without anybody.
    for (throttle, due) in [(FORWARDS, 20_000), (None, 10_000)] {
        let (engine, _) = placed_for_player(true, Some(BACK));
        let mut engine = with_something_beside(engine);
        let from = FIRST_MS + 61_000;
        run_all(&mut engine, FIRST_MS, from, |_| {});
        let ours = engine.drivable(OURS).unwrap();
        engine.give_up(ours, "blocked", at(from), 1).unwrap();
        changes_to(&mut engine, OURS, WHEEL, from);
        let left = goes_beside_its_road(&mut engine, from, throttle);
        changes_to(&mut engine, OURS, BACK, left);
        for ms in (left..left + 1000).step_by(50) {
            live(&mut engine, ms, 50, |_| true);
            let runtime = engine.ground_runtime.as_mut().unwrap();
            let mut place = runtime.get(OURS).unwrap().pose;
            place.position.x -= ROLLS_M;
            runtime.drive(ours, place, 0., false, ms + 50).unwrap();
            assert_eq!(engine.bot_vehicles.ways.looks(), 0);
        }
        let took = backs_up_and_drives_on(&mut engine, left + 1000) - left;
        assert!((due..due + 4500).contains(&took), "{took}, not {due}");
    }
}

/// A player gets in at the wheel when so many ways forward have been looked at:
/// one, or all three and a place behind the APC. That begins with the bots' first
/// tick, or when the player's call is due. The bot that stays, and the time.
fn at_the_wheel_during_the_search(
    domination: bool,
    at_the_call: bool,
    ways: u64,
) -> (World, u16, u64) {
    let mut engine = with_something_beside(seated_at_the_wheel(domination));
    sit(&mut engine, BACK);
    if !at_the_call {
        beside_its_road(&mut engine);
    }
    place_all(&mut engine);
    let bot = the_one(&engine);
    let mut now = FIRST_MS;
    if at_the_call {
        beside_its_road(&mut engine);
        now = live(&mut engine, now, 71_000, |engine| engine.is_looked_at(OURS));
        assert!(now >= FIRST_MS + 70_000);
    }
    let taken = now + 50 * ways;
    run_all(&mut engine, now, taken, |_| {});
    changes_to(&mut engine, OURS, WHEEL, taken);
    let now = at_wheel(&mut engine, taken, 1000, (0., None), |_| {});
    // Nobody looks on, and the search behind it is still open.
    assert_eq!(engine.is_looked_at(OURS), ways == 3);
    assert!(!engine.bot_vehicles.ways.has_looked());
    (engine, bot, now)
}

#[test]
fn a_search_a_player_at_the_wheel_has_stopped_keeps_no_bot_by_the_apc() {
    for domination in [true, false] {
        for (at_the_call, ways) in [(false, 1), (false, 3), (true, 3)] {
            let (mut engine, bot, now) =
                at_the_wheel_during_the_search(domination, at_the_call, ways);
            let until = FIRST_MS + 79_500;
            let now = at_wheel(&mut engine, now, until - now, (0., None), |engine| {
                assert!(on_duty(engine, bot) && has(0)(engine));
            });
            at_wheel(&mut engine, now, 1500, (0., None), |_| {});
            assert_eq!(went(&engine), ["no_ride"], "{at_the_call} {ways}");
        }
    }
}

#[test]
fn who_leaves_the_wheel_after_such_a_search_still_gets_a_bot() {
    for domination in [true, false] {
        // The call is due at once after 75 s. One who sat there from the opening
        // has waited for nobody yet.
        for (at_the_call, ways) in [(false, 1), (false, 3), (true, 3)] {
            let (mut engine, bot, now) =
                at_the_wheel_during_the_search(domination, at_the_call, ways);
            let left = FIRST_MS + 75_000;
            at_wheel(&mut engine, now, left - now, (0., None), |_| {});
            changes_to(&mut engine, OURS, BACK, left);
            let took = backs_up_and_drives_on(&mut engine, left) - left;
            let at_most = if at_the_call { 2500 } else { 27_500 };
            assert!(took < at_most, "{took}");
            assert_eq!(driver_of(&engine, OURS), Some(bot));
            assert_eq!(went(&engine).is_empty(), at_the_call);
        }
    }
}

/// The player waits in the second APC, whose turn comes after ours. That one
/// stands beside its road, and bots leave it alone until `looked_at`.
fn with_another_beside_its_road(looked_at: u64) -> (World, u16) {
    let mut engine = two_apcs(20., 0.);
    let squads = [
        (SQUAD, 0, 1, 40 + 11),
        (1, 0, 1, 51),
        (ENEMIES, 1, 2, ON_FOOT),
    ];
    let own = spawns_of(&engine, 1, 2, &squads);
    engine.active.as_mut().unwrap().squad_catalog = Arc::new(own);
    place_all(&mut engine);
    let bot = the_one(&engine);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(20, BACK));
    let ours = engine.drivable(OURS).unwrap();
    // It lasts for 60 s.
    engine.give_up(ours, "blocked", at(FIRST_MS), 1).unwrap();
    run_all(&mut engine, FIRST_MS, FIRST_MS + 25_000, |_| {});
    let level = turned([0., 1., 0.], 90.);
    put_vehicle(&mut engine, OURS, [START, 3., LINE_Z - 9.], level);
    let since = at(looked_at - 60_000);
    engine.give_up(ours, "blocked", since, 1).unwrap();
    (engine, bot)
}

#[test]
fn a_call_that_waits_for_a_look_at_another_apc_keeps_its_bot() {
    // The call is due in the last look before the bot would go.
    let due = FIRST_MS + 80_000;
    for (looked_at, off) in [(due + 60_000, due), (due, due + 250)] {
        let (mut engine, bot) = with_another_beside_its_road(looked_at);
        let from = FIRST_MS + 60_500;
        run_all(&mut engine, FIRST_MS + 25_000, from, |_| {});
        let left = passes(&mut engine, 20, from, 9750, 0.);
        let called = live(&mut engine, left, 60_000, |engine| calls(engine, 20) == 1);
        assert_eq!(called, off);
        assert!(!went(&engine).contains(&json!("no_ride")));
        live(&mut engine, called, 1000, drives(20));
        assert_eq!(driver_of(&engine, 20), Some(bot));
    }
}
