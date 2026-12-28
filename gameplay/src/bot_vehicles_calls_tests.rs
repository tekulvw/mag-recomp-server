//! SYNTHETIC calls: a player of the attackers' squad waits in its APC while the
//! squad's bots stand 105 m farther on. Nobody would fetch it by themselves.
use super::*;
use crate::{
    bot_crews::tests::join as join_on_foot,
    ground_turrets::tests::{equip_synthetic_ground_turret, report},
    ground_vehicles::TurretUpdate,
    hospital_turret_wire::Fields,
    replication::InventoryItem,
};

#[path = "bot_vehicles_back_first_tests.rs"]
mod back_first;
#[path = "bot_vehicles_boarding_tests.rs"]
mod boarding;
#[path = "bot_vehicles_driven_back_tests.rs"]
mod driven_back;
#[path = "bot_vehicles_nobody_comes_tests.rs"]
mod nobody;

/// 105 m and more from the APC, the nearest first, and 35 m and less from the
/// post, but none at it.
const AHEAD: [(u16, f32, f32); 3] = [(0, 205., 100.), (0, 207., 104.), (0, 209., 97.)];
const BACK: u8 = 5;
/// The squad's 60 s and the player's 10 s are over.
const CALLED_MS: u64 = START_MS + 70_000;

/// The player of the squad in this seat of the APC, whose road to the bunker
/// line is open, from the start.
fn aboard(seat: u8, bots: &[(u16, f32, f32)]) -> (World, Vec<u16>) {
    let (engine, bots) = assault(bots);
    let mut engine = walkable(engine);
    crate::bot_gunners::tests::vehicles::arm_apc(&mut engine, OURS);
    join(&mut engine, SQUAD);
    sit(&mut engine, seat);
    engine.writer.clear();
    (engine, bots)
}

fn sit(engine: &mut World, seat: u8) {
    if seat == GUN {
        equip_synthetic_ground_turret(engine, OURS);
    } else {
        engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, seat));
    }
}

fn nobody_comes(engine: &mut World, from: u64, to: u64) {
    run(engine, from, to, |engine, ms| {
        assert!(walkers(engine).is_empty(), "{ms}: {:#?}", rows(engine));
        assert!(has(0)(engine) && events(engine, "called").is_empty());
    });
}

fn has_driver(engine: &World) -> bool {
    engine.bot_driver(OURS).is_some()
}

/// Until the bot that was called sits at the wheel.
fn fetched(engine: &mut World) -> u64 {
    nobody_comes(engine, START_MS, CALLED_MS);
    live(engine, CALLED_MS, 60_000, has_driver)
}

fn when(row: &Value) -> u64 {
    row["timestamp_ms"].as_u64().unwrap()
}

/// The client of the player at the gun says that it has so many rounds left.
fn rounds(engine: &mut World, left: u8, now: u64) {
    let turret = engine.ground_turret(OURS).unwrap();
    let primary = InventoryItem {
        inventory_update_id: turret.version(),
        gear_slot: 0,
        ammo_pool: 0,
        ammo_count: left,
        reloading: false,
    };
    let row = TurretUpdate {
        index: OURS,
        fields: Fields {
            primary: Some(primary),
            ..Default::default()
        },
        ..Default::default()
    };
    let sequence = engine.active.as_ref().unwrap().latest_owner_sequence + 1;
    report(engine, sequence, row, None, now).unwrap();
    let shown = engine.ground_turret(OURS).unwrap().shown();
    assert_eq!(shown.primary, Some(primary));
    clear(engine);
}

#[test]
fn a_bot_comes_to_drive_a_player_who_waits_in_the_apc() {
    for seat in [GUN, BACK] {
        let (mut engine, bots) = aboard(seat, &AHEAD);
        nobody_comes(&mut engine, START_MS, CALLED_MS);
        let now = live(&mut engine, CALLED_MS, 500, |engine| {
            !walkers(engine).is_empty()
        });
        let now = live(&mut engine, now, 60_000, has_driver);
        assert_eq!(seats(&engine, OURS), [(WHEEL, bots[0])], "{seat}");
        let now = live(&mut engine, now, 1000, drives(OURS));
        let now = live(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
        assert_eq!(states(&engine).last().unwrap(), "ended arrived");
        // Only the nearest was called. It gets out, and doesn't drive the same
        // road again for a player who stays.
        assert_eq!(own_seat(&engine), Some(seat));
        let now = live(&mut engine, now, 1000, has(0));
        run(&mut engine, now, now + 60_000, |engine, _| {
            assert!(has(0)(engine) && walkers(engine).is_empty());
        });
        assert_eq!(events(&engine, "assigned").len(), 1, "{:#?}", rows(&engine));
        assert_eq!(calls(&engine, OURS), 1);
        assert_eq!(events(&engine, "called")[0]["for_player"], json!(true));
    }
}

#[test]
fn a_bot_comes_to_drive_a_waiting_player_in_interdiction_too() {
    let (engine, bots) = landing(&AHEAD);
    let mut engine = walkable(engine);
    join(&mut engine, SQUAD);
    sit(&mut engine, BACK);
    let now = fetched(&mut engine);
    assert_eq!(seats(&engine, OURS), [(WHEEL, bots[0])]);
    live(&mut engine, now, 1000, drives(OURS));
}

#[test]
fn without_a_waiting_player_of_the_squad_nobody_comes() {
    let to = CALLED_MS + 30_000;
    // None at all, one on foot, one of another squad aboard, and one who drives.
    let (engine, _) = assault(&AHEAD);
    nobody_comes(&mut walkable(engine), START_MS, to);
    let (engine, _) = assault(&AHEAD);
    let mut engine = walkable(engine);
    join(&mut engine, SQUAD);
    nobody_comes(&mut engine, START_MS, to);
    let (mut engine, _) = aboard(BACK, &AHEAD);
    join(&mut engine, 1);
    nobody_comes(&mut engine, START_MS, to);
    let (mut engine, _) = aboard(WHEEL, &AHEAD);
    nobody_comes(&mut engine, START_MS, to);
}

#[test]
fn the_player_has_to_wait_for_10_s_without_a_break() {
    let (mut engine, _) = aboard(GUN, &AHEAD);
    let out = CALLED_MS - 3000;
    nobody_comes(&mut engine, START_MS, out);
    engine.active.as_mut().unwrap().ground_seat = None;
    nobody_comes(&mut engine, out, out + 1000);
    sit(&mut engine, GUN);
    nobody_comes(&mut engine, out + 1000, out + 6000);
    // Another seat is no break.
    sit(&mut engine, BACK);
    nobody_comes(&mut engine, out + 6000, out + 11_000);
    until(&mut engine, out + 11_000, 500, |engine| {
        !walkers(engine).is_empty()
    });
}

#[test]
fn bots_with_something_to_do_do_not_come() {
    let nearest = |change: &dyn Fn(&mut World, u16)| {
        let (mut engine, bots) = aboard(GUN, &AHEAD);
        change(&mut engine, bots[0]);
        nobody_comes(&mut engine, START_MS, CALLED_MS);
        until(&mut engine, CALLED_MS, 500, |engine| {
            !walkers(engine).is_empty()
        });
        let came = walkers(&engine);
        bots.iter().position(|bot| came == [*bot])
    };
    assert_eq!(nearest(&|_, _| {}), Some(0));
    // It is threatened.
    let holds = |engine: &mut World, bot| {
        engine.bot_perception.hold_for_test(bot, at(START_MS));
    };
    assert_eq!(nearest(&holds), Some(1));
    // It heals somebody, or arms something.
    let busy = |engine: &mut World, bot| {
        let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
        held.dev_held = true;
    };
    assert_eq!(nearest(&busy), Some(1));
    // All of them are at their objective.
    let there = [(0, 215., 100.), (0, 216., 103.)];
    let (mut engine, _) = aboard(GUN, &there);
    nobody_comes(&mut engine, START_MS, CALLED_MS + 30_000);
}

#[test]
fn a_player_who_drives_ends_the_call() {
    let (mut engine, bots) = aboard(GUN, &AHEAD);
    nobody_comes(&mut engine, START_MS, CALLED_MS);
    let now = live(&mut engine, CALLED_MS, 500, |engine| {
        !walkers(engine).is_empty()
    });
    let now = live(&mut engine, now, 5000, |engine| {
        feet(engine, bots[0]).x < 195.
    });
    sit(&mut engine, WHEEL);
    let now = drives_off(&mut engine, OURS, 4., now);
    let now = until(&mut engine, now, 100, |engine| walkers(engine).is_empty());
    assert_eq!(events(&engine, "released")[0]["reason"], "player_drives");
    let now = until(&mut engine, now, 3000, |engine| {
        !over(engine, OURS).is_empty()
    });
    assert_eq!(over(&engine, OURS), ["player_drives"]);
    run(&mut engine, now, now + 30_000, |engine, _| {
        assert!(engine.bot_vehicles.crews.is_empty() && walkers(engine).is_empty());
    });

    // One that is aboard rides along.
    let (mut engine, bots) = aboard(GUN, &AHEAD);
    let now = fetched(&mut engine);
    let refused = ask(&mut engine, &mut Clients::default(), OURS, WHEEL, now + 10);
    assert_eq!((refused, own_seat(&engine)), (None, Some(WHEEL)));
    run(&mut engine, now + 10, now + 10_010, |engine, _| {
        let [(seat, bot)] = seats(engine, OURS)[..] else {
            panic!("{:#?}", rows(engine))
        };
        assert!(seat != WHEEL && bot == bots[0] && !drives(OURS)(engine));
    });
}

#[test]
fn a_player_who_gets_out_ends_the_call() {
    let (mut engine, _) = aboard(GUN, &AHEAD);
    nobody_comes(&mut engine, START_MS, CALLED_MS);
    let now = until(&mut engine, CALLED_MS, 500, |engine| {
        !walkers(engine).is_empty()
    });
    engine.active.as_mut().unwrap().ground_seat = None;
    let now = until(&mut engine, now, 500, |engine| walkers(engine).is_empty());
    let now = until(&mut engine, now, 500, |engine| engine.bot_vehicles.idle());
    run(&mut engine, now, now + 30_000, |engine, _| {
        assert!(engine.bot_vehicles.idle());
    });
}

#[test]
fn the_driver_waits_while_the_player_at_the_gun_fires() {
    let (mut engine, _) = aboard(GUN, &AHEAD);
    let mut left = 20;
    nobody_comes(&mut engine, START_MS, CALLED_MS);
    rounds(&mut engine, left, CALLED_MS + 10);
    // The first shots fall before the driver is there.
    let boarded = live(&mut engine, CALLED_MS, 60_000, has_driver) - 1000;
    let mut now = boarded + 1000;
    // However long it takes.
    for _ in 0..12 {
        left -= 1;
        rounds(&mut engine, left, now + 10);
        run(&mut engine, now, now + 9000, |engine, _| {
            assert!(has_driver(engine) && !drives(OURS)(engine));
        });
        now += 9000;
    }
    // The same count again, and a full gun, are no shots.
    for count in [left, 20] {
        rounds(&mut engine, count, now + 10);
        now = {
            run(&mut engine, now, now + 200, |_, _| {});
            now + 200
        };
    }
    let last_shot = now - 9400 + 10;
    let off = until(&mut engine, now, 2000, drives(OURS));
    let waited = off - last_shot;
    assert!((10_000..=10_500).contains(&waited), "{waited}");
}

#[test]
fn shots_count_where_bots_may_not_fire_themselves() {
    let (mut engine, _) = aboard(GUN, &AHEAD);
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.firearms.enabled = false;
    rounds(&mut engine, 20, START_MS + 10);
    let now = fetched(&mut engine);
    rounds(&mut engine, 19, now + 10);
    run(&mut engine, now, now + 9500, |engine, _| {
        assert!(has_driver(engine) && !drives(OURS)(engine));
    });
    until(&mut engine, now + 9500, 1500, drives(OURS));
}

/// The player at the gun fires while the squad's own bots, for whom the ride is
/// worth the walk, get in.
fn fires_as_they_board((engine, _): (World, Vec<u16>)) {
    let mut engine = walkable(engine);
    crate::bot_gunners::tests::vehicles::arm_apc(&mut engine, OURS);
    join(&mut engine, SQUAD);
    sit(&mut engine, GUN);
    let mut left = 20;
    rounds(&mut engine, left, START_MS + 10);
    let mut now = START_MS;
    let mut last_shot = now;
    for _ in 0..12 {
        left -= 1;
        last_shot = now + 10;
        rounds(&mut engine, left, last_shot);
        run(&mut engine, now, now + 9000, |engine, _| {
            assert!(!drives(OURS)(engine));
        });
        now += 9000;
    }
    let called = events(&engine, "called");
    assert!(called.len() == 1 && called[0].get("for_player").is_none());
    assert!(has_driver(&engine) && seats(&engine, OURS).len() > 1);
    let waited = until(&mut engine, now, 2000, drives(OURS)) - last_shot;
    assert!((10_000..=10_500).contains(&waited), "{waited}");
}

#[test]
fn a_crew_that_comes_by_itself_waits_for_the_players_fight_too() {
    fires_as_they_board(assault(&ROUND_IT));
    fires_as_they_board(landing(&ROUND_IT));
}

#[test]
fn the_fight_of_another_squads_player_holds_nobody() {
    let (engine, _) = assault(&ROUND_IT);
    let mut engine = walkable(engine);
    crate::bot_gunners::tests::vehicles::arm_apc(&mut engine, OURS);
    sit(&mut engine, GUN);
    rounds(&mut engine, 20, START_MS + 10);
    rounds(&mut engine, 19, START_MS + 20);
    until(&mut engine, START_MS, 9000, drives(OURS));
}

/// A wall at x = 140 beside the road, which hides who stands behind it at z = 112.
fn wall(engine: &mut World) {
    let floor = ([40., 1., 70.], [260., f64::from(FLOOR), 130.]);
    let wall = ([140., 2., 99.], [141., 12., 129.]);
    engine.collision_world = Some(mesh(engine.map_name(), &[floor, wall]));
}

/// When the APC sets off with a player in this seat and enemies at these places,
/// from when the driver has got in. The enemies die 20 s after that. `then` is
/// told how long the driver has been there.
fn sets_off_with(
    (mut engine, bots): (World, Vec<u16>),
    foes: &[(f32, f32)],
    stay: bool,
    mut then: impl FnMut(&mut World, u64),
) -> u64 {
    nobody_comes(&mut engine, START_MS, CALLED_MS);
    let foes: Vec<_> = foes
        .iter()
        .map(|&(x, z)| {
            let foe = enemy(&mut engine, bots[0], x);
            stand(&mut engine, foe, [x, FLOOR, z]);
            foe
        })
        .collect();
    // The match has as many bots now, who see as before.
    let sight = engine.bot_registry.config.as_ref().unwrap();
    let sight = sight.firearms.clone();
    populate(&mut engine);
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.firearms = sight;
    let taken = live(&mut engine, CALLED_MS, 60_000, has_driver);
    let mut off = None;
    run(&mut engine, taken, taken + 100_000, |engine, ms| {
        if off.is_some() {
            return;
        }
        if ms == taken + 20_000 && !stay {
            for foe in &foes {
                engine.bot_registry.bots.get_mut(foe).unwrap().health = 0;
            }
        }
        then(engine, ms - taken);
        if drives(OURS)(engine) {
            off = Some(ms - taken);
        }
    });
    off.expect("it never sets off")
}

fn sets_off_after(seat: u8, x: f32, walled: bool) -> u64 {
    let (mut engine, bots) = aboard(seat, &AHEAD);
    if walled {
        wall(&mut engine);
    }
    sets_off_with((engine, bots), &[(x, 112.)], false, |_, _| {})
}

#[test]
fn the_driver_waits_while_the_gun_has_somebody_to_shoot_at() {
    let waited = sets_off_after(GUN, 150., false);
    assert!((20_000..=20_500).contains(&waited), "{waited}");
    // Out of a gunner's range or sight, or without anybody at the gun, it goes.
    assert!(sets_off_after(GUN, 235., false) <= 500);
    assert!(sets_off_after(GUN, 150., true) <= 500);
    assert!(sets_off_after(BACK, 150., false) <= 500);
}

#[test]
fn the_driver_waits_until_everybody_near_has_been_looked_for() {
    // More are hidden near by than one look gets through; one farther off is not.
    let mut foes: Vec<_> = (0..6).map(|n| (145. + n as f32, 112.)).collect();
    foes.push((175., 88.));
    let (mut engine, bots) = aboard(GUN, &AHEAD);
    wall(&mut engine);
    let waited = sets_off_with((engine, bots), &foes, false, |_, _| {});
    assert!((20_000..=22_000).contains(&waited), "{waited}");
}

#[test]
fn somebody_to_shoot_at_holds_the_driver_for_60_s_at_most() {
    let stays = [(150., 112.)];
    // From when the driver got in, if the player has never fired.
    // Somebody else's shots don't count.
    let waited = sets_off_with(aboard(GUN, &AHEAD), &stays, true, |engine, ms| {
        if ms == 30_000 {
            let now = engine.active.as_ref().unwrap().last_event;
            engine.note_player_fired(OURS, 99, now);
        }
    });
    assert!((60_000..=60_500).contains(&waited), "{waited}");
    // Or else from a later shot.
    let mut shoots = aboard(GUN, &AHEAD);
    rounds(&mut shoots.0, 20, START_MS + 10);
    let waited = sets_off_with(shoots, &stays, true, |engine, ms| {
        if ms == 30_000 {
            let now = engine.active.as_ref().unwrap().last_event.as_millis() as u64;
            rounds(engine, 19, now + 10);
        }
    });
    assert!((90_000..=90_500).contains(&waited), "{waited}");
    // One long before the driver came doesn't shorten it.
    let (mut engine, bots) = aboard(GUN, &AHEAD);
    rounds(&mut engine, 20, START_MS + 10);
    let shot = CALLED_MS - 50_000;
    nobody_comes(&mut engine, START_MS, shot);
    rounds(&mut engine, 19, shot + 10);
    nobody_comes(&mut engine, shot, CALLED_MS);
    let foe = enemy(&mut engine, bots[0], 150.);
    stand(&mut engine, foe, [150., FLOOR, 112.]);
    let taken = live(&mut engine, CALLED_MS, 60_000, has_driver);
    assert!(taken - shot >= 70_000, "{}", taken - shot);
    let waited = until(&mut engine, taken, 61_000, drives(OURS)) - taken;
    assert!((60_000..=60_500).contains(&waited), "{waited}");
}

#[test]
fn nobody_is_called_without_a_road_to_drive() {
    let to = CALLED_MS + 30_000;
    // The only road leads through a gate that is shut.
    let (mut engine, _) = aboard(GUN, &AHEAD);
    roads(&mut engine, vec![to_capture()]);
    nobody_comes(&mut engine, START_MS, to);
    // It stands at the end of its road, and the bunker holds it there.
    let (mut engine, _) = aboard(GUN, &AHEAD);
    let ahead = turned([0., 1., 0.], 90.);
    put_vehicle(&mut engine, OURS, [LINE_END - 1., 3., LINE_Z], ahead);
    nobody_comes(&mut engine, START_MS, to);
    // Or less than 60 m before it.
    put_vehicle(&mut engine, OURS, [LINE_END - 55., 3., LINE_Z], ahead);
    nobody_comes(&mut engine, to, to + 100_000);
}

#[test]
fn another_bot_comes_20_s_after_the_first_has_died() {
    let (mut engine, bots) = aboard(GUN, &AHEAD);
    nobody_comes(&mut engine, START_MS, CALLED_MS);
    let now = live(&mut engine, CALLED_MS, 500, |engine| {
        !walkers(engine).is_empty()
    });
    let died = live(&mut engine, now, 5000, |engine| {
        feet(engine, bots[0]).x < 195.
    });
    engine.bot_registry.bots.get_mut(&bots[0]).unwrap().health = 0;
    let now = until(&mut engine, died, 300, |engine| {
        !over(engine, OURS).is_empty()
    });
    assert_eq!(events(&engine, "released")[0]["reason"], "died");
    let now = until(&mut engine, now, 25_000, |engine| {
        events(engine, "assigned").len() == 2
    });
    assert!((20_000..=21_000).contains(&(now - died)), "{}", now - died);
    let sent = events(&engine, "assigned");
    assert_eq!(sent[1]["object_index"], bots[1]);
    live(&mut engine, now, 60_000, drives(OURS));
}

#[test]
fn a_call_nobody_can_follow_is_made_every_20_s_at_most() {
    // A cut across the floor: no way leads to the APC.
    let (engine, _) = assault(&AHEAD);
    let mut engine = walkable_on(engine, &[41., 150., 154., 259.], &[71., 129.], &[(1, 0)]);
    join(&mut engine, SQUAD);
    sit(&mut engine, BACK);
    run(&mut engine, START_MS, CALLED_MS + 90_000, |engine, _| {
        assert!(walkers(engine).is_empty());
    });
    let calls: Vec<_> = events(&engine, "called").iter().map(when).collect();
    assert!((2..=5).contains(&calls.len()), "{calls:?}");
    assert!(calls.windows(2).all(|two| two[1] - two[0] >= 20_000));
    // Nobody takes it for one that is about to leave in between.
    assert!(events(&engine, "over").len() + 1 >= calls.len());
}

/// The bot that was called drives a player in the back to the bunker line, from
/// where a road goes on to the post past the gate.
fn to_the_line(end: f32) -> (World, Vec<u16>, u64) {
    let (mut engine, bots) = aboard(BACK, &AHEAD);
    let on = past_the_gate(straight(OURS, 0, json!({"objective":POST}), 250.));
    roads(&mut engine, vec![on, to_line(0, end)]);
    let now = fetched(&mut engine);
    let now = live(&mut engine, now, 1000, drives(OURS));
    (engine, bots, now)
}

fn opens(engine: &mut World) {
    now_are(engine, &[(GATE, Completed), (BUNKER, Completed)]);
}

#[test]
fn after_a_finished_ride_10_s_are_enough_for_the_next() {
    let (mut engine, bots, now) = to_the_line(165.);
    let now = live(&mut engine, now, 30_000, |engine| {
        !over(engine, OURS).is_empty()
    });
    assert_eq!(over(&engine, OURS), ["arrived"]);
    let arrived = when(&events(&engine, "over")[0]);
    // From here the road is worth it to nobody.
    stand(&mut engine, bots[0], [207., FLOOR, 108.]);
    opens(&mut engine);
    live(&mut engine, now, 25_000, |engine| calls(engine, OURS) == 2);
    let next = &events(&engine, "called")[1];
    assert_eq!(next["for_player"], true);
    let waited = when(next) - arrived;
    assert!((9500..=10_500).contains(&waited), "{waited}");
}

#[test]
fn after_a_driver_lost_on_the_way_the_next_comes_20_s_later() {
    let (mut engine, _, now) = to_the_line(LINE_END);
    let now = live(&mut engine, now, 10_000, |engine| x(engine, OURS) > 101.);
    let (_, driver) = seats(&engine, OURS)[0];
    engine.vacate_bot_seat(driver);
    engine.bot_registry.bots.get_mut(&driver).unwrap().health = 0;
    let now = until(&mut engine, now, 10_000, |engine| {
        !over(engine, OURS).is_empty()
    });
    let lost = when(&events(&engine, "over")[0]);
    live(&mut engine, now, 25_000, |engine| calls(engine, OURS) == 2);
    let waited = when(&events(&engine, "called")[1]) - lost;
    assert!((20_000..=20_500).contains(&waited), "{waited}");
}

/// Called, and the bot is on its way.
fn on_its_way(engine: &mut World) -> u64 {
    nobody_comes(engine, START_MS, CALLED_MS);
    live(engine, CALLED_MS, 500, |engine| !walkers(engine).is_empty())
}

fn nobody_is_left(engine: &mut World, now: u64) {
    let now = until(engine, now, 1000, |engine| {
        walkers(engine).is_empty() && engine.bot_vehicles.crews.is_empty()
    });
    run(engine, now, now + 30_000, |engine, _| {
        assert!(walkers(engine).is_empty() && engine.bot_vehicles.crews.is_empty());
    });
    assert_eq!(calls(engine, OURS), 1);
}

#[test]
fn a_player_who_dies_ends_the_call() {
    let (mut engine, _) = aboard(GUN, &AHEAD);
    let now = on_its_way(&mut engine);
    let player = engine.active.as_mut().unwrap();
    player.release_seat_on_death();
    player.life = CharacterLife::AwaitingRespawn { generation: 1 };
    nobody_is_left(&mut engine, now);
}

/// Another player, of this squad.
fn another(engine: &mut World, squad: u16) -> String {
    let id = join_on_foot(engine, 200);
    let catalog = Arc::new(spawns(engine, squad));
    engine.peers.get_mut(&id).unwrap().squad_catalog = catalog;
    id
}

#[test]
fn a_player_who_disconnects_ends_the_call() {
    let (mut engine, _) = aboard(GUN, &AHEAD);
    let other = another(&mut engine, 1);
    let now = on_its_way(&mut engine);
    let released = engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "synthetic-waiting-release".into(),
            reservation_id: engine.active.as_ref().unwrap().reservation.id.clone(),
        },
        at(now),
        1,
    );
    assert!(released.ok, "{:?}", released.error);
    engine.active = engine.peers.remove(&other);
    nobody_is_left(&mut engine, now);
}

#[test]
fn a_second_player_of_the_squad_gets_no_second_driver() {
    let (mut engine, bots) = aboard(GUN, &AHEAD);
    let mate = another(&mut engine, SQUAD);
    let sits = |engine: &mut World, seat: Option<u8>| {
        engine.peers.get_mut(&mate).unwrap().ground_seat = seat.map(|seat| in_seat(OURS, seat));
    };
    let boards = CALLED_MS - 5000;
    nobody_comes(&mut engine, START_MS, boards);
    sits(&mut engine, Some(BACK));
    nobody_comes(&mut engine, boards, CALLED_MS);
    let now = live(&mut engine, CALLED_MS, 500, |engine| {
        !walkers(engine).is_empty()
    });
    // The first one leaves. The bot still comes, for the other.
    engine.active.as_mut().unwrap().ground_seat = None;
    let now = live(&mut engine, now, 60_000, has_driver);
    assert_eq!(seats(&engine, OURS), [(WHEEL, bots[0])]);
    assert_eq!(events(&engine, "assigned").len(), 1);
    live(&mut engine, now, 1000, drives(OURS));

    // A second one who drives ends the call.
    let (mut engine, _) = aboard(GUN, &AHEAD);
    let mate = another(&mut engine, SQUAD);
    let now = on_its_way(&mut engine);
    engine.peers.get_mut(&mate).unwrap().ground_seat = Some(in_seat(OURS, WHEEL));
    let next = engine.peers.remove(&mate).unwrap();
    let first = engine.active.replace(next).unwrap();
    engine.peers.insert(first.reservation.id.clone(), first);
    let now = drives_off(&mut engine, OURS, 4., now);
    let now = until(&mut engine, now, 500, |engine| walkers(engine).is_empty());
    until(&mut engine, now, 3000, |engine| {
        !over(engine, OURS).is_empty()
    });
    assert_eq!(over(&engine, OURS), ["player_drives"]);
}

#[test]
fn a_driver_who_got_stuck_is_called_again_a_minute_later() {
    let (mut engine, bots) = aboard(BACK, &AHEAD[..1]);
    nobody_comes(&mut engine, START_MS, CALLED_MS);
    // Its legs do nothing, until it is given up.
    let stuck = until(&mut engine, CALLED_MS, 40_000, |engine| {
        !events(engine, "released").is_empty()
    });
    assert_eq!(events(&engine, "released")[0]["reason"], "no_progress");
    run(&mut engine, stuck, stuck + 59_000, |engine, _| {
        assert!(walkers(engine).is_empty());
    });
    let again = until(&mut engine, stuck + 59_000, 3000, |engine| {
        !walkers(engine).is_empty()
    });
    live(&mut engine, again, 60_000, has_driver);
    assert_eq!(seats(&engine, OURS), [(WHEEL, bots[0])]);
}
