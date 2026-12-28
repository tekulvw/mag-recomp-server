//! SYNTHETIC: a player waits in the squad's APC, their call is due, and no bot is
//! called. The records say why.
use super::*;

/// When it was told, and the reason.
fn told(engine: &World) -> Vec<(u64, String)> {
    let rows = events(engine, "nobody_comes");
    let one = |row: &Value| (when(row), row["reason"].as_str().unwrap().to_owned());
    rows.iter().map(one).collect()
}

/// For half a minute after the call is due this is all that is told.
fn only(engine: &mut World, reason: &str) -> Value {
    nobody_comes(engine, START_MS, CALLED_MS + 30_000);
    let told = told(engine);
    assert_eq!(told.len(), 1, "{:#?}", rows(engine));
    assert_eq!(told[0].1, reason);
    assert!((CALLED_MS..=CALLED_MS + 1000).contains(&told[0].0));
    events(engine, "nobody_comes")[0].clone()
}

fn down_the_road() -> [f32; 4] {
    turned([0., 1., 0.], 90.)
}

#[test]
fn a_squad_without_an_open_road_has_no_post() {
    let (mut engine, _) = aboard(GUN, &AHEAD);
    roads(&mut engine, vec![to_capture()]);
    let row = only(&mut engine, "no_post");
    assert_eq!((&row["for"], row.get("left_m")), (&Value::Null, None));
    assert_eq!(row["vehicle_index"], OURS);
    let waited = row["waited_ms"].as_u64().unwrap();
    assert!((10_000..11_000).contains(&waited), "{waited}");
}

#[test]
fn too_little_road_is_told_with_what_is_left() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    put_vehicle(
        &mut engine,
        OURS,
        [LINE_END - 55., 3., LINE_Z],
        down_the_road(),
    );
    let row = only(&mut engine, "at_the_end");
    let left = row["left_m"].as_f64().unwrap();
    // To where its middle would be with its front at the very end.
    assert!((55. ..60.).contains(&left), "{left}");
    assert_eq!(row["for"], "bunker_line");
}

#[test]
fn an_apc_that_has_taken_them_there_has_arrived() {
    let (mut engine, _, now) = to_the_line(LINE_END);
    let now = live(&mut engine, now, 30_000, |engine| {
        !over(engine, OURS).is_empty()
    });
    assert!(told(&engine).is_empty());
    run(&mut engine, now, now + 30_000, |_, _| {});
    let [(at, reason)] = &told(&engine)[..] else {
        panic!("{:#?}", rows(&engine))
    };
    assert_eq!(reason, "arrived");
    assert!((now + 9500..=now + 11_000).contains(at));
    let left = events(&engine, "nobody_comes")[0]["left_m"].as_f64();
    assert!(left.unwrap() < 10.);
}

#[test]
fn a_vehicle_across_the_road_is_named() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    // Far enough from the end not to count as one that is there.
    roads(&mut engine, vec![to_capture(), to_line(0, 215.)]);
    let across = turned([0., 1., 0.], 0.);
    bring(&mut engine, OTHER, [START + 40., 3., LINE_Z], across);
    let row = only(&mut engine, "parked_on");
    assert_eq!(row["parked"], OTHER);
}

/// A vehicle nobody drives across the road to the post, which goes on 78 m past
/// the end of the one to the bunker line.
fn parked_before_the_post(engine: &mut World, x: f32) {
    opens(engine);
    let across = turned([0., 1., 0.], 0.);
    bring(engine, OTHER, [x, 3., LINE_Z], across);
}

/// `left` is to the last point of the road. Its front may go on to there.
fn is_parked_before_the_post(row: &Value, left: f32) {
    assert_eq!(row["reason"], "parked_on", "{row:#?}");
    assert_eq!(
        (&row["parked"], &row["for"]),
        (&json!(OTHER), &json!("post"))
    );
    let more = row["left_m"].as_f64().unwrap() - f64::from(left);
    assert!((0. ..5.).contains(&more), "{more}");
}

#[test]
fn a_vehicle_across_the_only_road_to_the_post_is_named() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    roads(&mut engine, vec![to_capture()]);
    parked_before_the_post(&mut engine, START + 40.);
    let row = only(&mut engine, "parked_on");
    is_parked_before_the_post(&row, 220. - START);
}

#[test]
fn at_the_bunker_line_a_vehicle_across_the_road_on_to_the_post_is_named() {
    // The player has driven it there.
    let on = || past_the_gate(straight(OURS, 0, json!({"objective":POST}), 250.));
    let (mut engine, _) = aboard(BACK, &AHEAD);
    roads(&mut engine, vec![on(), to_line(0, LINE_END)]);
    let there = [LINE_END - 1., 3., LINE_Z];
    put_vehicle(&mut engine, OURS, there, down_the_road());
    parked_before_the_post(&mut engine, LINE_END + 33.);
    let row = only(&mut engine, "parked_on");
    is_parked_before_the_post(&row, 79.);
    // Bots have.
    let (mut engine, _, now) = to_the_line(LINE_END);
    let now = live(&mut engine, now, 30_000, |engine| {
        !over(engine, OURS).is_empty()
    });
    parked_before_the_post(&mut engine, LINE_END + 33.);
    run(&mut engine, now, now + 30_000, |_, _| {});
    let rows = events(&engine, "nobody_comes");
    assert_eq!(rows.len(), 1, "{rows:#?}");
    is_parked_before_the_post(&rows[0], 79.);
}

#[test]
fn one_that_bots_have_given_up_is_told_with_their_reason() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    let ours = engine.drivable(OURS).unwrap();
    engine
        .give_up(ours, "gives_turn", at(CALLED_MS - 1000), 1)
        .unwrap();
    let row = only(&mut engine, "given_up");
    assert_eq!(row["given_up_for"], "gives_turn");
}

#[test]
fn one_on_another_road_of_its_own_is_off_the_road_it_needs() {
    // Something is before its nose, so there is no way over. It doesn't go back
    // from a road of its own, so `no_way_back` says nothing.
    let (mut engine, _) = aboard(BACK, &AHEAD);
    let mut post = to_capture();
    let z = LINE_Z + 9.;
    post["points"] = points(START, 220., z);
    roads(&mut engine, vec![post, to_line(0, LINE_END)]);
    let floor = ([40., 1., 70.], [260., f64::from(FLOOR), 130.]);
    let nose = f64::from(START) + HALF[1] + 0.3;
    let z = f64::from(z);
    let thing = ([nose, 2., z - 1.5], [nose + 1., 2.9, z + 1.5]);
    engine.collision_world = Some(mesh(engine.map_name(), &[floor, thing]));
    let mut engine = walkable(engine);
    put_vehicle(&mut engine, OURS, [START, 3., z as f32], down_the_road());
    only(&mut engine, "off_the_road");
    assert!(events(&engine, "no_way_back").is_empty());
}

/// Nobody is free once `change` has been made, and the nearest bot is so far away.
fn nearest(places: &[(u16, f32, f32)], change: &dyn Fn(&mut World, &[u16]), why: &str, far: f64) {
    let (mut engine, bots) = aboard(BACK, places);
    nobody_comes(&mut engine, START_MS, CALLED_MS - 500);
    change(&mut engine, &bots);
    nobody_comes(&mut engine, CALLED_MS - 500, CALLED_MS + 500);
    let rows = events(&engine, "nobody_comes");
    assert_eq!(rows.len(), 1, "{why}");
    assert_eq!(rows[0]["reason"], "no_bot");
    assert_eq!(rows[0]["nearest_bot"], why);
    let m = rows[0]["nearest_bot_m"].as_f64().unwrap();
    assert!((m - far).abs() < 2., "{why}: {m}");
}

#[test]
fn without_a_free_bot_the_nearest_one_is_told() {
    let there = [(0, 215., 100.), (0, 216., 103.)];
    nearest(&there, &|_, _| {}, "at_the_post", 115.);
    // One is dead and the other fights.
    let fights = |engine: &mut World, bots: &[u16]| {
        engine.bot_registry.bots.get_mut(&bots[0]).unwrap().health = 0;
        let since = at(CALLED_MS - 500);
        engine.bot_perception.hold_for_test(bots[1], since);
    };
    nearest(&AHEAD[..2], &fights, "threatened", 107.);
    let works = |engine: &mut World, bots: &[u16]| {
        let held = engine.bot_registry.bots.get_mut(&bots[0]).unwrap();
        held.dev_held = true;
    };
    nearest(&AHEAD[..1], &works, "other_work", 105.);
}

#[test]
fn after_a_driver_lost_it_is_told_when_the_next_may_come() {
    let (mut engine, bots) = aboard(BACK, &AHEAD);
    let now = on_its_way(&mut engine);
    engine.bot_registry.bots.get_mut(&bots[0]).unwrap().health = 0;
    live(&mut engine, now, 25_000, |engine| calls(engine, OURS) == 2);
    let rows = events(&engine, "nobody_comes");
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert_eq!(rows[0]["reason"], "again_later");
    let again = when(&rows[0]) + rows[0]["again_in_ms"].as_u64().unwrap();
    let next = when(&events(&engine, "called")[1]);
    assert!((again..=again + 500).contains(&next), "{again} {next}");
}

#[test]
fn where_there_is_no_way_back_only_that_is_told() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    let round = turned([0., 1., 0.], 270.);
    put_vehicle(&mut engine, OURS, [START + 9., 3., LINE_Z], round);
    nobody_comes(&mut engine, START_MS, CALLED_MS + 60_000);
    assert_eq!(events(&engine, "no_way_back").len(), 1);
    assert!(told(&engine).is_empty(), "{:#?}", rows(&engine));
}

#[test]
fn a_later_wait_where_there_is_no_way_back_is_told_too() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    let round = turned([0., 1., 0.], 270.);
    put_vehicle(&mut engine, OURS, [START + 9., 3., LINE_Z], round);
    let now = CALLED_MS + 5000;
    nobody_comes(&mut engine, START_MS, now);
    assert_eq!(events(&engine, "no_way_back").len(), 1);
    engine.active.as_mut().unwrap().ground_seat = None;
    let later = now + 300_000;
    nobody_comes(&mut engine, now, later);
    sit(&mut engine, BACK);
    nobody_comes(&mut engine, later, later + 60_000);
    let [(at, reason)] = &told(&engine)[..] else {
        panic!("{:#?}", rows(&engine))
    };
    assert_eq!(reason, "off_the_road");
    assert!((later + 10_000..later + 11_000).contains(at));
    assert_eq!(events(&engine, "no_way_back").len(), 1);
}

#[test]
fn nothing_is_told_without_a_player_of_the_squad_who_waits() {
    let short = [LINE_END - 55., 3., LINE_Z];
    // Bots only, a player of another squad, and one at the wheel.
    for (own, seat) in [
        (None, None),
        (Some(1), Some(BACK)),
        (Some(SQUAD), Some(WHEEL)),
    ] {
        let (engine, _) = assault(&ROUND_IT);
        let mut engine = walkable(engine);
        put_vehicle(&mut engine, OURS, short, down_the_road());
        if let Some(squad) = own {
            join(&mut engine, squad);
        }
        if let Some(seat) = seat {
            sit(&mut engine, seat);
        }
        run(&mut engine, START_MS, CALLED_MS + 40_000, |_, _| {});
        assert!(told(&engine).is_empty(), "{own:?}");
    }
    // A player is told of no sooner than their call is due.
    let (mut engine, _) = aboard(BACK, &AHEAD);
    put_vehicle(&mut engine, OURS, short, down_the_road());
    nobody_comes(&mut engine, START_MS, CALLED_MS - 100);
    assert!(told(&engine).is_empty());
}

#[test]
fn a_new_reason_is_told_and_one_that_flickers_every_10_s_at_most() {
    let short = |engine: &mut World| {
        put_vehicle(engine, OURS, [LINE_END - 55., 3., LINE_Z], down_the_road());
    };
    let shut = |engine: &mut World| roads(engine, vec![to_capture()]);
    let open = |engine: &mut World| roads(engine, vec![to_capture(), to_line(0, LINE_END)]);
    let (mut engine, _) = aboard(BACK, &AHEAD);
    short(&mut engine);
    nobody_comes(&mut engine, START_MS, CALLED_MS + 20_000);
    shut(&mut engine);
    nobody_comes(&mut engine, CALLED_MS + 20_000, CALLED_MS + 21_000);
    let reasons: Vec<_> = told(&engine).into_iter().map(|(_, why)| why).collect();
    assert_eq!(reasons, ["at_the_end", "no_post"]);
    // The other one every second from here on.
    for n in 0..60 {
        if n % 2 == 0 {
            open(&mut engine);
        } else {
            shut(&mut engine);
        }
        let from = CALLED_MS + 21_000 + 1000 * n;
        nobody_comes(&mut engine, from, from + 1000);
    }
    let told = told(&engine);
    assert!((5..=8).contains(&told.len()), "{told:?}");
    for two in told.windows(2) {
        assert!(
            two[1].0 >= two[0].0 + 10_000 && two[0].1 != two[1].1,
            "{told:?}"
        );
    }
}

#[test]
fn the_same_reason_is_told_again_for_the_next_call() {
    let (mut engine, _) = aboard(BACK, &AHEAD);
    put_vehicle(
        &mut engine,
        OURS,
        [LINE_END - 55., 3., LINE_Z],
        down_the_road(),
    );
    let now = CALLED_MS + 5000;
    nobody_comes(&mut engine, START_MS, now);
    engine.active.as_mut().unwrap().ground_seat = None;
    nobody_comes(&mut engine, now, now + 1000);
    sit(&mut engine, BACK);
    nobody_comes(&mut engine, now + 1000, now + 20_000);
    let times: Vec<_> = told(&engine).into_iter().map(|(at, _)| at).collect();
    assert_eq!(times.len(), 2);
    assert!(times[1] >= now + 11_000);
}
