//! SYNTHETIC: one bot of a squad with a player starts the match beside the
//! squad's APC and stays there for the player. The others start ahead, from
//! where nobody would fetch it.
use super::*;

#[path = "bot_vehicles_passing_tests.rs"]
mod passing;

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
    // A player at the wheel may still get out again until they drive.
    sit(&mut engine, WHEEL);
    run_all(&mut engine, now, now + 5000, |engine| {
        assert!(on_duty(engine, bot))
    });
    let now = drives_off(&mut engine, OURS, 7., now + 5000);
    let now = live(&mut engine, now, 500, |engine| !on_duty(engine, bot));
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
    // It has driven, but the APC still stands at its start.
    let now = drives_off(&mut engine, OURS, 4., FIRST_MS);
    run_all(&mut engine, now, AFTER_HEAD_START, |engine| {
        assert!(on_duty(engine, bot))
    });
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

/// The second APC stands 50 m behind, and its roads come past the first one, 45 m
/// on, this far beside it. That one's own road curves to the other side at once.
/// The bots of the second one's squad start with it.
fn passed_by(beside: &[f32]) -> World {
    let mut engine = two_apcs(8., 0.);
    let level = turned([0., 1., 0.], 90.);
    let z = LINE_Z + beside[0];
    bring(&mut engine, 20, [START - 50., 3., z], level);
    let mut all: Vec<_> = beside
        .iter()
        .enumerate()
        .map(|(n, over)| {
            let mut far = road_of_second(n as u8, 0., 0.);
            far["points"] = points(START - 50., LINE_END, LINE_Z + over);
            far
        })
        .collect();
    let mut own = to_line(0, LINE_END);
    own["points"] = json!(
        (0..=18)
            .map(|n| [START + 4. * n as f32, FLOOR, LINE_Z + 0.4 * n as f32])
            .collect::<Vec<_>>()
    );
    all.push(own);
    roads(&mut engine, all);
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
    engine
}

/// The least distance of a place from all that drives on a vehicle's roads from
/// here to there, in metres along them.
fn off_the_roads(engine: &World, at: CharacterPosition, vehicle: u16, part: [usize; 2]) -> f64 {
    let routes = engine.vehicle_routes.as_ref().unwrap();
    let mut least = f64::INFINITY;
    for road in routes.of(vehicle) {
        let track = engine.track(road).unwrap();
        for n in 2 * part[0]..2 * part[1].min(track.length() as usize) {
            let body =
                crate::bot_vehicles::crews::outline_on(&track, n as f64 / 2., road.half_extents);
            least = least.min(gap(&body, [at.x.into(), at.z.into()]));
        }
    }
    least
}

#[test]
fn it_stands_in_the_way_of_no_apc_however_far_that_has_driven() {
    let mut engine = passed_by(&[-4.]);
    place_all(&mut engine);
    let at = here(&engine, the_one(&engine));
    for vehicle in [OURS, 20] {
        let off = off_the_roads(&engine, at, vehicle, [0, 1000]);
        assert!(off >= 0.75, "{vehicle}: {off}");
    }
    let row = &events(&engine, "stays")[0];
    assert_eq!(row["clear_of"], "every_road");
}

/// Roads of the other APC on both sides of ours and over it leave no place clear.
const ALL_OVER: [f32; 3] = [-3.4, 3.4, 0.];

#[test]
fn without_a_place_off_every_road_it_keeps_clear_of_those_who_leave() {
    let mut engine = passed_by(&ALL_OVER);
    place_all(&mut engine);
    let at = here(&engine, the_one(&engine));
    assert!(off_the_roads(&engine, at, 20, [0, 1000]) < 0.5);
    assert!(off_the_roads(&engine, at, 20, [0, 38]) >= 0.75);
    assert!(off_the_roads(&engine, at, OURS, [0, 38]) >= 0.75);
    let row = &events(&engine, "stays")[0];
    assert_eq!(row["clear_of"], "first_metres");
}

#[test]
fn it_steps_aside_for_an_apc_of_bots_and_comes_back() {
    let mut engine = passed_by(&ALL_OVER);
    place_all(&mut engine);
    let bot = the_one(&engine);
    let place = here(&engine, bot);
    // The road it stands on is the only one the other APC has.
    let routes = engine.vehicle_routes.as_ref().unwrap();
    let mut kept: Vec<_> = routes.all().map(|road| road.name.clone()).collect();
    kept.sort();
    let off = |over: f32| f64::from((place.z - LINE_Z - over).abs());
    let over = ALL_OVER
        .into_iter()
        .min_by(|a, b| off(*a).total_cmp(&off(*b)));
    let mut far = road_of_second(0, 0., 0.);
    far["points"] = points(START - 50., LINE_END, LINE_Z + over.unwrap());
    roads(&mut engine, vec![to_line(0, LINE_END), far]);
    let aside = live(&mut engine, FIRST_MS, 20_000, |engine| {
        !events(engine, "steps_aside").is_empty()
    });
    assert_eq!(events(&engine, "steps_aside")[0]["object_index"], bot);
    assert!(engine.standby_is_away(OURS));
    let passed = live(&mut engine, aside, 20_000, |engine| {
        x(engine, 20) > START + 12.
    });
    let back = live(&mut engine, passed, 10_000, |engine| {
        let at = here(engine, bot);
        (at.x - place.x).hypot(at.z - place.z) < 0.6
    });
    assert!(!engine.standby_is_away(OURS));
    assert!(on_duty(&engine, bot) && went(&engine).is_empty());
    assert!(records(&engine, "bot_run_over").is_empty());
    let walked = String::from_utf8_lossy(&engine.writer).into_owned();
    let walked = walked
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    let walked: Vec<_> = walked
        .filter(|row| row["object_index"] == bot && row.get("movement_purpose").is_some())
        .filter(|row| row["timestamp_ms"].as_u64().is_none_or(|ms| ms > FIRST_MS))
        .collect();
    assert!(
        walked
            .iter()
            .all(|row| row["movement_purpose"] == "vehicle"),
        "{walked:#?}"
    );
    // It is still there for its player.
    sit(&mut engine, BACK);
    live(&mut engine, back, 75_000, |engine| {
        engine.bot_driver(OURS).is_some()
    });
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
}

#[test]
fn it_keeps_up_with_an_apc_that_nobody_has_driven_from_its_start() {
    let (mut engine, bot) = placed_for_player(true, None);
    let now = FIRST_MS + 5000;
    run_all(&mut engine, FIRST_MS, now, |_| {});
    let level = turned([0., 1., 0.], 90.);
    put_vehicle(&mut engine, OURS, [START + 7., 3., LINE_Z], level);
    run_all(&mut engine, now, now + 5000, |engine| {
        assert!(on_duty(engine, bot))
    });
    assert!(went(&engine).is_empty());
    assert_eq!(events(&engine, "follows").len(), 1);
    assert!(off_the_hull(&engine, bot, OURS) <= 2.);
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

/// This bot finds no place to step aside to, and rests until then.
fn rests(engine: &mut World, bot: u16, until: u64) {
    let generation = engine.bot_registry.bots[&bot].target.runtime.unwrap();
    let generation = generation.generation;
    let unfit = &mut engine.bot_vehicles.unfit;
    unfit.insert(Crew { bot, generation }, at(until));
}

const DUE: u64 = FIRST_MS + HEAD_START_MS + 10_000;

#[test]
fn a_rest_long_past_does_not_keep_it_from_its_player() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    // Nobody else of the squad could come.
    for other in members(&engine, SQUAD) {
        if other != bot {
            rests(&mut engine, other, FIRST_MS + 600_000);
        }
    }
    run_all(&mut engine, FIRST_MS, FIRST_MS + 5000, |_| {});
    rests(&mut engine, bot, FIRST_MS + 8000);
    let off = live(&mut engine, FIRST_MS + 5000, 70_000, drives(OURS));
    assert!((DUE - 250..DUE + 1500).contains(&off), "{off}");
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
}

#[test]
fn while_it_rests_the_call_waits_for_it() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    run_all(&mut engine, FIRST_MS, DUE - 1000, |_| {});
    rests(&mut engine, bot, DUE + 2000);
    run_all(&mut engine, DUE - 1000, DUE + 1900, |engine| {
        assert!(events(engine, "called").is_empty());
    });
    live(&mut engine, DUE + 1900, 1500, drives(OURS));
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
    assert_eq!(events(&engine, "assigned").len(), 1);
}

#[test]
fn a_call_just_made_waits_for_it_too() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let mut now = DUE - 500;
    run_all(&mut engine, FIRST_MS, now, |_| {});
    loop {
        assert!(now < DUE + 1000);
        engine.call_apc_crews(at(now + 50), 1).unwrap();
        if !events(&engine, "called").is_empty() {
            break;
        }
        run_all(&mut engine, now, now + 50, |_| {});
        now += 50;
    }
    // Before the crew has chosen it, the road has to be cleared.
    assert!(events(&engine, "assigned").is_empty());
    rests(&mut engine, bot, now + 3000);
    run_all(&mut engine, now, now + 2900, |engine| {
        assert!(events(engine, "assigned").is_empty() && events(engine, "over").is_empty());
    });
    live(&mut engine, now + 2900, 1500, drives(OURS));
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
}

#[test]
fn the_call_waits_for_it_even_past_its_own_time() {
    // It would go 10 s after the call is due. It is still away then.
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    run_all(&mut engine, FIRST_MS, DUE - 1000, |_| {});
    rests(&mut engine, bot, DUE + 15_000);
    run_all(&mut engine, DUE - 1000, DUE + 14_900, |engine| {
        assert!(events(engine, "called").is_empty() && on_duty(engine, bot));
    });
    let told = events(&engine, "nobody_comes");
    assert_eq!((told.len(), &told[0]["reason"]), (1, &json!("held")));
    live(&mut engine, DUE + 14_900, 1500, drives(OURS));
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
    assert!(went(&engine).is_empty());
}

#[test]
fn the_call_waits_for_it_20_s_at_most() {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    run_all(&mut engine, FIRST_MS, DUE - 1000, |_| {});
    rests(&mut engine, bot, DUE + 60_000);
    let now = live(&mut engine, DUE - 1000, 30_000, |engine| {
        !events(engine, "assigned").is_empty()
    });
    assert!((DUE + 19_500..=DUE + 20_500).contains(&now), "{now}");
    assert_ne!(events(&engine, "assigned")[0]["object_index"], bot);
    // There is nothing left for it to wait for.
    live(&mut engine, now, 500, |engine| !on_duty(engine, bot));
    assert_eq!(went(&engine), ["no_ride"]);
}

/// The bot stands by, and the call has just been made. The time then.
fn just_called() -> (World, u16, u64) {
    let (mut engine, bot) = placed_for_player(true, Some(BACK));
    let mut now = DUE - 500;
    run_all(&mut engine, FIRST_MS, now, |_| {});
    loop {
        assert!(now < DUE + 1000);
        engine.call_apc_crews(at(now + 50), 1).unwrap();
        if !events(&engine, "called").is_empty() {
            break;
        }
        run_all(&mut engine, now, now + 50, |_| {});
        now += 50;
    }
    assert!(events(&engine, "assigned").is_empty());
    (engine, bot, now)
}

#[test]
fn a_call_just_made_is_not_lost_when_nobody_else_could_come() {
    let (mut engine, bot, now) = just_called();
    for other in members(&engine, SQUAD) {
        rests(&mut engine, other, now + 600_000);
    }
    rests(&mut engine, bot, now + 3000);
    run_all(&mut engine, now, now + 2900, |engine| {
        assert!(events(engine, "over").is_empty(), "{:#?}", rows(engine));
    });
    live(&mut engine, now + 2900, 1500, drives(OURS));
    assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
    assert_eq!(events(&engine, "called").len(), 1);
}

#[test]
fn a_call_just_made_waits_20_s_for_it_at_most() {
    let (mut engine, bot, now) = just_called();
    rests(&mut engine, bot, now + 60_000);
    let next = live(&mut engine, now, 60_000, |engine| {
        !events(engine, "assigned").is_empty()
    });
    assert!((DUE + 19_500..=DUE + 21_000).contains(&next), "{next}");
    assert_ne!(events(&engine, "assigned")[0]["object_index"], bot);
    assert_eq!(events(&engine, "called").len(), 1);
}

/// The first wave of both sides, when the first bots come in.
const OPENS: u64 = FIRST_MS + 100_000;
const LOADS: CharacterLife = CharacterLife::AwaitingFirstSpawn;

/// One match, which opens at `opens`. The squad's player is in its world for
/// `there` before that. Their client loads until it shows the deploy screen, 35 s
/// before the opening if there is time, and their first life begins `appears`
/// after it, in the back of the APC. Returns how long after the opening a bot is
/// called for them.
fn called_after(engine: &mut World, opens: u64, there: u64, appears: u64) -> u64 {
    engine.writer.clear();
    engine.team_waves = engine.empty_team_waves();
    let me = engine.active.as_mut().unwrap();
    let alive = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    (me.life, me.entered_game, me.ground_seat) = (LOADS, false, None);
    let screen = opens - there.min(35_000);
    run_all(engine, opens - there, screen, |_| {});
    engine.active.as_mut().unwrap().entered_game = true;
    let wave = TeamWaveClock::starting(at(opens), Duration::from_secs(20));
    engine.team_waves[0] = Some(wave);
    run_all(engine, screen, opens - 50, |engine| {
        assert!(engine.bot_registry.bots.is_empty());
    });
    let nobody = |engine: &World| assert!(events(engine, "called").is_empty(), "{there}");
    run_all(engine, opens - 50, opens + appears, nobody);
    assert!(!members(engine, SQUAD).is_empty());
    engine.active.as_mut().unwrap().life = alive;
    sit(engine, BACK);
    let now = live(engine, opens + appears, 90_000, |engine| {
        !events(engine, "called").is_empty()
    });
    assert_eq!(events(engine, "called")[0]["for_player"], json!(true));
    now - opens
}

/// The client of a player who is there at the opening says so a moment later.
const AT_ONCE: u64 = 300;

#[test]
fn the_players_time_begins_with_the_battle_or_with_them_if_they_come_later() {
    // How long before the opening the player is there, when they appear after it,
    // and from when their 60 s count.
    let table = [
        (5000, AT_ONCE, 0),
        (35_000, AT_ONCE, 0),
        (60_000, AT_ONCE, 0),
        (90_000, AT_ONCE, 0),
        (90_000, 10_000, 10_000),
        (90_000, 30_000, 30_000),
    ];
    for domination in [true, false] {
        for (there, appears, from) in table {
            let mut engine = with_player(domination);
            let called = called_after(&mut engine, OPENS, there, appears);
            let what = format!("{domination} {there} {appears}: {called}");
            // Their 60 s and the 10 s aboard.
            assert!(called >= from + 70_000, "{what}");
            assert!(called <= from + 71_000, "{what}");
            let bot = the_one(&engine);
            let now = live(&mut engine, OPENS + called, 1500, drives(OURS));
            assert!(now <= OPENS + from + 72_000);
            assert_eq!(engine.bot_driver(OURS).unwrap().bot, bot);
        }
    }
}

/// The player waits on the deploy screen from 90 s before the opening on. The
/// first bots that take the APC, for which the ride is worth it, drive off when
/// the 60 s are over.
fn stays_on_the_deploy_screen(mut engine: World) -> World {
    let me = engine.active.as_mut().unwrap();
    (me.life, me.entered_game) = (LOADS, true);
    let wave = TeamWaveClock::starting(at(OPENS), Duration::from_secs(20));
    engine.team_waves[0] = Some(wave);
    run_all(&mut engine, OPENS - 90_000, OPENS + 59_500, |engine| {
        assert!(events(engine, "called").is_empty());
    });
    live(&mut engine, OPENS + 59_500, 1000, |engine| {
        !events(engine, "called").is_empty()
    });
    engine
}

#[test]
fn a_player_on_the_deploy_screen_since_before_the_battle_has_60_s_of_it() {
    for domination in [true, false] {
        let engine = stays_on_the_deploy_screen(with_player(domination));
        assert_eq!(stays(&engine).len(), 1);
    }
}

#[test]
fn without_starts_at_the_apc_the_players_time_begins_with_the_battle_too() {
    for domination in [true, false] {
        // The bots start round it by themselves.
        let mut engine = opening(domination, &ROUND_IT);
        join_squad(&mut engine, domination);
        set(&mut engine, "apcs", Some("0"));
        let engine = stays_on_the_deploy_screen(engine);
        assert!(stays(&engine).is_empty() && summaries(&engine).is_empty());
    }
}

#[test]
fn a_second_match_in_the_same_world_begins_anew() {
    for domination in [true, false] {
        let mut engine = with_player(domination);
        let first = called_after(&mut engine, OPENS, 5000, AT_ONCE);
        // It ends before the bot has driven off, and its APC is in place for the
        // next one, which opens much later.
        engine.active.as_mut().unwrap().ground_seat = None;
        engine.clear_bot_world();
        work_on(&mut engine, POST);
        if domination {
            lane(&mut engine, &[]);
        }
        let second = called_after(&mut engine, OPENS + 200_000, 90_000, AT_ONCE);
        for called in [first, second] {
            assert!((70_000..=71_000).contains(&called), "{first} {second}");
        }
    }
}

#[test]
fn a_squad_of_bots_waits_for_the_battle_only() {
    for domination in [true, false] {
        let mut engine = opening(domination, &PLACES);
        // The only player has another squad on the same side, and loads.
        join_squad(&mut engine, domination);
        let mut own = spawns(&engine, 1);
        if domination {
            own.set_game_type_for_test(2);
        }
        let me = engine.active.as_mut().unwrap();
        me.squad_catalog = Arc::new(own);
        (me.life, me.entered_game) = (LOADS, true);
        let wave = TeamWaveClock::starting(at(OPENS), Duration::from_secs(20));
        engine.team_waves[0] = Some(wave);
        run_all(&mut engine, OPENS - 90_000, OPENS - 50, |engine| {
            assert!(engine.bot_registry.bots.is_empty());
        });
        let now = live(&mut engine, OPENS - 50, 1000, drives(OURS));
        assert!(now <= OPENS + 500, "{now}");
        let bots = members(&engine, SQUAD);
        assert!(bots.len() >= 5 && has(bots.len())(&engine));
    }
}
