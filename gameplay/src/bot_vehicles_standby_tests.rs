//! SYNTHETIC: one bot of a squad with a player starts the match beside the
//! squad's APC and stays there for the player. The others start ahead, from
//! where nobody would fetch it.
use super::*;

const BACK: u8 = 5;
const HEAD_START_MS: u64 = 60_000;

/// A match of a squad with a player on foot, far from its APC.
fn with_player(domination: bool) -> World {
    let mut engine = opening(domination, &PLACES);
    join_squad(&mut engine, domination);
    engine
}

fn join_squad(engine: &mut World, domination: bool) {
    let mut own = spawns(engine, SQUAD);
    if domination {
        own.set_game_type_for_test(2);
    }
    engine.active.as_mut().unwrap().squad_catalog = Arc::new(own);
}

fn sit(engine: &mut World, seat: u8) {
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, seat));
}

/// The player is aboard from the first tick of the bots on. The one who stays,
/// if there is one.
fn placed_for_player(domination: bool, seat: Option<u8>) -> (World, u16) {
    let mut engine = with_player(domination);
    place_all(&mut engine);
    if let Some(seat) = seat {
        sit(&mut engine, seat);
    }
    let bot = the_one(&engine);
    (engine, bot)
}

fn stays(engine: &World) -> Vec<u16> {
    let rows = events(engine, "stays");
    let bot = |row: &Value| row["object_index"].as_u64().unwrap() as u16;
    rows.iter().map(bot).collect()
}

fn the_one(engine: &World) -> u16 {
    let [bot] = stays(engine)[..] else {
        panic!("{:#?}", rows(engine))
    };
    bot
}

fn on_duty(engine: &World, bot: u16) -> bool {
    engine.bot_registry.bots[&bot].crew_walk
}

/// Why the one who stayed went.
fn went(engine: &World) -> Vec<Value> {
    let rows = events(engine, "released");
    rows.iter().map(|row| row["reason"].clone()).collect()
}

/// It stands where it started for the whole head start, on foot.
fn waits_out_the_head_start(engine: &mut World, bot: u16) {
    let place = here(engine, bot);
    run_all(engine, FIRST_MS, FIRST_MS + HEAD_START_MS - 500, |engine| {
        let at = here(engine, bot);
        assert!((at.x - place.x).hypot(at.z - place.z) < 0.5, "{at:?}");
        assert!(on_duty(engine, bot) && has(0)(engine));
        assert!(events(engine, "called").is_empty());
    });
}

const AFTER_HEAD_START: u64 = FIRST_MS + HEAD_START_MS - 500;

#[test]
fn one_bot_stays_by_the_apc_of_a_squad_with_a_player() {
    for domination in [true, false] {
        let (mut engine, bot) = placed_for_player(domination, None);
        assert!(starters(&engine).is_empty());
        let others = members(&engine, SQUAD);
        assert!(others.len() >= 5 && others.contains(&bot));
        for &other in others.iter().filter(|other| **other != bot) {
            assert!(starts_normally(&engine, other) && !on_duty(&engine, other));
        }
        let off = off_the_hull(&engine, bot, OURS);
        assert!((0.8..=2.).contains(&off), "{off}");
        let held = &engine.bot_registry.bots[&bot];
        assert!(held.seat.is_none() && held.health == 400);
        assert_eq!(nobody_at(&engine).iter().find(|(v, _)| *v == OURS), None);
        assert_eq!(summaries(&engine)[0]["bots"], 1);
        waits_out_the_head_start(&mut engine, bot);
    }
}

#[test]
fn it_drives_the_player_who_waits_aboard_after_the_head_start() {
    for domination in [true, false] {
        let (mut engine, bot) = placed_for_player(domination, Some(BACK));
        waits_out_the_head_start(&mut engine, bot);
        let off = live(&mut engine, AFTER_HEAD_START, 15_500, drives(OURS));
        // The 60 s and the player's 10 s, and hardly any more.
        let after = off - FIRST_MS;
        assert!((70_000..72_000).contains(&after), "{after}");
        assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
        assert_eq!(events(&engine, "called")[0]["for_player"], json!(true));
        let sent = events(&engine, "assigned");
        assert_eq!((sent.len(), &sent[0]["route_m"]), (1, &json!(0.0)));
        live(&mut engine, off, 30_000, |engine| !drives(OURS)(engine));
        assert_eq!(states(&engine).last().unwrap(), "ended arrived");
        assert_eq!(own_seat(&engine), Some(BACK));
    }
}

#[test]
fn it_takes_the_wheel_even_while_somebody_shoots_at_it() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    waits_out_the_head_start(&mut engine, bot);
    run_all(&mut engine, AFTER_HEAD_START, FIRST_MS + 69_500, |_| {});
    let now = FIRST_MS + 69_500;
    engine.bot_perception.hold_for_test(bot, at(now));
    live(&mut engine, now, 3000, drives(OURS));
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
}

#[test]
fn with_nobody_aboard_the_rules_for_the_apc_decide() {
    // The ride is worth it for the one beside it, who takes it alone.
    let (mut engine, bot) = placed_for_player(true, None);
    waits_out_the_head_start(&mut engine, bot);
    let off = live(&mut engine, AFTER_HEAD_START, 3000, drives(OURS));
    assert_eq!(seats(&engine, OURS), [(WHEEL, bot)]);
    assert!(events(&engine, "called")[0].get("for_player").is_none());
    live(&mut engine, off, 30_000, |engine| !drives(OURS)(engine));
    // No road leads on any more: it goes to fight as soon as the 60 s are over.
    let (mut engine, bot) = placed_for_player(true, None);
    let line = past_the_gate(to_line(0, LINE_END));
    roads(&mut engine, vec![to_capture(), line]);
    waits_out_the_head_start(&mut engine, bot);
    live(&mut engine, AFTER_HEAD_START, 2000, |engine| {
        !on_duty(engine, bot)
    });
    assert_eq!(went(&engine), ["not_needed"]);
    assert!(events(&engine, "called").is_empty());
}

#[test]
fn without_a_ride_it_waits_20_s_longer_at_most() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let line = past_the_gate(to_line(0, LINE_END));
    roads(&mut engine, vec![to_capture(), line]);
    waits_out_the_head_start(&mut engine, bot);
    let gone = live(&mut engine, AFTER_HEAD_START, 21_500, |engine| {
        !on_duty(engine, bot)
    });
    let after = gone - FIRST_MS;
    assert!((79_500..=80_500).contains(&after), "{after}");
    assert_eq!(went(&engine), ["no_ride"]);
}

#[test]
fn it_goes_as_soon_as_a_player_drives_off() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let now = FIRST_MS + 10_000;
    run_all(&mut engine, FIRST_MS, now, |_| {});
    // A player at the wheel of an APC that stands may still get out again.
    sit(&mut engine, WHEEL);
    run_all(&mut engine, now, now + 5000, |engine| {
        assert!(on_duty(engine, bot))
    });
    let level = turned([0., 1., 0.], 90.);
    put_vehicle(&mut engine, OURS, [START + 7., 3., LINE_Z], level);
    let now = live(&mut engine, now + 5000, 500, |engine| !on_duty(engine, bot));
    assert_eq!(went(&engine), ["player_drives"]);
    // It is free, and nobody else is held back.
    run_all(&mut engine, now, now + 5000, |engine| {
        assert!(walkers(engine).is_empty())
    });
    assert_eq!(stays(&engine).len(), 1);
}

#[test]
fn a_player_who_keeps_the_wheel_needs_no_driver_once_the_head_start_is_over() {
    let (mut engine, bot) = placed_for_player(true, Some(WHEEL));
    waits_out_the_head_start(&mut engine, bot);
    live(&mut engine, AFTER_HEAD_START, 2000, |engine| {
        !on_duty(engine, bot)
    });
    assert_eq!(went(&engine), ["player_drives"]);
}

#[test]
fn it_goes_when_the_apc_is_lost() {
    let (mut engine, bot) = placed_for_player(true, None);
    run_all(&mut engine, FIRST_MS, FIRST_MS + 5000, |_| {});
    super::super::super::super::blocked::destroy(&mut engine, OURS);
    live(&mut engine, FIRST_MS + 5000, 500, |engine| {
        !engine
            .bot_registry
            .bots
            .get(&bot)
            .is_some_and(|b| b.crew_walk)
    });
    assert_eq!(went(&engine), ["vehicle_gone"]);
}

fn kill(engine: &mut World, bot: u16, now: u64) {
    let runtime = engine.bot_registry.bots[&bot].target.runtime.unwrap();
    let dead = replication::CharacterDamage {
        health_quarter_points: 0,
        ..bot_registry::initial_damage()
    };
    let died = engine.apply_bot_damage(bot, runtime.generation, dead, at(now));
    died.unwrap();
}

#[test]
fn if_it_dies_the_next_one_is_called_like_any_driver() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let died = FIRST_MS + 65_000;
    run_all(&mut engine, FIRST_MS, died, |_| {});
    kill(&mut engine, bot, died);
    let noted = live(&mut engine, died, 300, |engine| !went(engine).is_empty());
    // Not before 20 s have passed, and nobody takes its place.
    run_all(&mut engine, noted, died + 19_500, |engine| {
        assert!(events(engine, "called").is_empty());
        let bots = members(engine, SQUAD);
        assert!(bots.iter().all(|bot| !on_duty(engine, *bot)));
    });
    assert_eq!(went(&engine), ["died"]);
    let now = live(&mut engine, died + 19_500, 2000, |engine| {
        !walkers(engine).is_empty()
    });
    assert_eq!(stays(&engine).len(), 1);
    assert_eq!(events(&engine, "called")[0]["for_player"], json!(true));
    let sent = &events(&engine, "assigned")[0];
    assert!(sent["route_m"].as_f64().unwrap() > 80.);
    live(&mut engine, now, 60_000, drives(OURS));
    // One who dies early costs nothing: the 20 s are over by then.
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    run_all(&mut engine, FIRST_MS, FIRST_MS + 5000, |_| {});
    kill(&mut engine, bot, FIRST_MS + 5000);
    let now = live(&mut engine, FIRST_MS + 5000, 70_000, |engine| {
        !events(engine, "called").is_empty()
    });
    assert!(now - FIRST_MS < 72_000);
}

#[test]
fn two_players_have_one_bot_between_them() {
    let mut engine = with_player(true);
    join_on_foot(&mut engine, 90);
    let own = engine.active.as_ref().unwrap().squad_catalog.clone();
    engine.peers.values_mut().next().unwrap().squad_catalog = own;
    assert_eq!(engine.squad_reservation_count(SQUAD), 2);
    place_all(&mut engine);
    let bot = the_one(&engine);
    sit(&mut engine, BACK);
    let off = live(&mut engine, FIRST_MS, 75_000, drives(OURS));
    assert!(off - FIRST_MS >= 70_000);
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
}

#[test]
fn a_player_who_has_yet_to_appear_counts_too() {
    let mut engine = with_player(true);
    let me = engine.active.as_mut().unwrap();
    me.life = CharacterLife::AwaitingRespawn { generation: 1 };
    me.entered_game = true;
    let wave = TeamWaveClock::starting(at(0), Duration::from_secs(20));
    engine.team_waves[0] = Some(wave);
    place_all(&mut engine);
    let bot = the_one(&engine);
    waits_out_the_head_start(&mut engine, bot);
}

#[test]
fn if_the_player_leaves_the_apc_is_the_bots() {
    let (mut engine, bot) = placed_for_player(true, None);
    run_all(&mut engine, FIRST_MS, FIRST_MS + 3000, |_| {});
    join(&mut engine, ENEMIES);
    live(&mut engine, FIRST_MS + 3000, 2000, drives(OURS));
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
}

#[test]
fn without_room_or_a_road_the_squad_starts_as_ever() {
    let mut engine = with_player(true);
    let ends = [95.8, 104.].map(|x| ([x, 2., 95.], [x + 0.3, 5., 105.]));
    walled(&mut engine, 90., &ends);
    place_all(&mut engine);
    assert!(stays(&engine).is_empty());
    everybody_starts_normally(&engine, Some("no_room"));
    let mut engine = with_player(true);
    let line = past_the_gate(to_line(0, LINE_END));
    roads(&mut engine, vec![to_capture(), line]);
    place_all(&mut engine);
    assert!(stays(&engine).is_empty());
    everybody_starts_normally(&engine, Some("no_open_road"));
    let mut engine = with_player(true);
    super::super::super::super::blocked::destroy(&mut engine, OURS);
    place_all(&mut engine);
    everybody_starts_normally(&engine, Some("not_operational"));
}

#[test]
fn it_stands_in_the_way_of_no_apc_however_far_that_has_driven() {
    // The second one stands 50 m behind. Its road comes past close to the first
    // one, 45 m on, on the side where people are put first.
    let mut engine = two_apcs(8., 0.);
    let z = LINE_Z - 4.;
    let level = turned([0., 1., 0.], 90.);
    bring(&mut engine, 20, [START - 50., 3., z], level);
    let mut far = road_of_second(0, 0., 0.);
    far["points"] = points(START - 50., LINE_END, z);
    // And its own curves to the other side at once.
    let mut own = to_line(0, LINE_END);
    own["points"] = json!(
        (0..=18)
            .map(|n| [START + 4. * n as f32, FLOOR, LINE_Z + 0.4 * n as f32])
            .collect::<Vec<_>>()
    );
    roads(&mut engine, vec![own, far]);
    let mine = spawns_of(
        &engine,
        SQUAD,
        2,
        &[
            (SQUAD, 0, 1, 40 + 11),
            (1, 0, 1, 51),
            (ENEMIES, 1, 2, ON_FOOT),
        ],
    );
    engine.active.as_mut().unwrap().squad_catalog = Arc::new(mine);
    place_all(&mut engine);
    let bot = the_one(&engine);
    let at = here(&engine, bot);
    let routes = engine.vehicle_routes.as_ref().unwrap();
    for road in routes.all() {
        let track = engine.track(road).unwrap();
        for n in 0..(2. * track.length()) as usize {
            let body =
                crate::bot_vehicles::crews::outline_on(&track, n as f64 / 2., road.half_extents);
            let off = gap(&body, [at.x.into(), at.z.into()]);
            assert!(off >= 0.75, "{} at {n}: {off}", road.name);
        }
    }
}

#[test]
fn it_is_let_go_when_the_match_ends() {
    let (mut engine, bot) = placed_for_player(true, None);
    run_all(&mut engine, FIRST_MS, FIRST_MS + 1000, |_| {});
    engine.match_terminal = Some(terminal());
    step(&mut engine, FIRST_MS + 1100);
    assert!(!on_duty(&engine, bot));
    assert_eq!(went(&engine), ["match_ended"]);
    assert!(engine.bot_vehicles.idle());
}

#[test]
fn a_player_who_joins_a_squad_of_bots_changes_nothing_about_the_start() {
    let mut engine = opening(true, &PLACES);
    let all = block(&mut engine, 3);
    place_all(&mut engine);
    assert_eq!(starters(&engine).len(), 3);
    join(&mut engine, SQUAD);
    engine.bot_registry.config.as_mut().unwrap().slots = all;
    run_all(&mut engine, FIRST_MS, FIRST_MS + 6000, |_| {});
    assert!(stays(&engine).is_empty());
    assert_eq!(over(&engine, OURS), ["left_to_players"]);
}

#[test]
fn switched_off_a_squad_with_a_player_is_as_ever() {
    let mut engine = with_player(true);
    set(&mut engine, "apcs", Some("0"));
    place_all(&mut engine);
    everybody_starts_normally(&engine, None);
    assert!(stays(&engine).is_empty());
}
