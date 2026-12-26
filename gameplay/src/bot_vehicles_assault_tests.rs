//! SYNTHETIC Domination: the attackers' squad 0 and its APC on the crews' floor.
//! A straight road leads on to the post, a shorter one to the bunker line. The
//! lane, its bunker and its gate are invented.
use super::*;
use crate::{
    bot_breach::{Defence, Kind, Lane},
    replication::ObjectiveState::{self, *},
};

/// The bunker of the lane, whose capture is [`POST`].
const BUNKER: u16 = 7;
/// Each objective, where it is and whether it is a structure. The gate is on the
/// road to the post, past the end of the one to the bunker line.
const OBJECTIVES: [(u16, [f32; 3], bool); 4] = [
    (POST, PLACES[0], false),
    (BESIDE_ROAD, PLACES[1], false),
    (GATE, [195., 2., LINE_Z], true),
    (BUNKER, [150., 2., 125.], true),
];
/// Where the origin of an APC is to stand at the bunker line, by the route file.
const LINE_END: f32 = 172.;

/// All objectives stand and are open, except these.
fn now_are(engine: &mut World, states: &[(u16, ObjectiveState)]) {
    let objects = OBJECTIVES.map(|(index, position, structure)| {
        let state = states.iter().find(|(of, _)| *of == index);
        let state = state.map_or(Deactivated, |(_, state)| *state);
        let mut object = json!({"token":format!("0x{:08x}", 10 + index),
            "object_index":index,"initial_state":state as u8});
        if structure {
            object["demolition"] = json!({"owner_team":1,"arm_ms":100,"detonate_ms":1000,
                "defuse_ms":100,"can_defuse":true,"activation_score":0,"deactivation_score":0,
                "position":position,"trigger_count":1,"maximum_distance_m":3.,
                "distance_policy":"development_point_distance"});
        } else {
            object["interaction"] = json!({"owner_team":1,"activate_ms":100,
                "complete_ms":20_000,"deactivate_ms":100,"can_deactivate":true,
                "position":position,"trigger_count":1,"maximum_distance_m":3.,
                "distance_policy":"development_point_distance"});
        }
        object
    });
    let squads = [0, 1].map(|squad| {
        json!({"team":0,"squad_index":squad,"initial_objective_index":POST,
            "authored_objectives":[{"object_index":POST,"order":1}]})
    });
    let catalog: objective_catalog::ObjectiveCatalog = serde_json::from_value(json!({
        "schema_version":1,"format":"mag_retail_objective_catalog",
        "application_id":20231,"protocol":protocol::ProtocolInfo::RETAIL_PROTOCOL,
        "game_type":2,"map_name":engine.map_name(),"entity_family":12,"network_type":12,
        "source":{"authored_catalog_sha256":"0".repeat(64),
            "binding_capture_sha256":"1".repeat(64),"startup_proof_sha256":"2".repeat(64),
            "source_image_sha256":"3".repeat(64),
            "capture_qualification":"bounded_concurrent_token_slot_capture"},
        "objects":objects,"squads":squads}))
    .unwrap();
    engine.objective_world = Some(objective_control::ObjectiveWorld::new(&catalog));
    engine.objective_catalog = Some(catalog);
}

/// The lane has a gate and a bunker, and these squads are to break the gate.
fn lane(engine: &mut World, breaking: &[u16]) {
    let lanes = vec![Lane {
        captures: vec![POST],
        defender: 1,
        defences: vec![
            Defence {
                objective: GATE,
                kind: Kind::Obstacle,
            },
            Defence {
                objective: BUNKER,
                kind: Kind::Bunker,
            },
        ],
    }];
    let breaking: Vec<_> = breaking.iter().map(|squad| (*squad, POST, GATE)).collect();
    let book = &mut engine.bot_registry.director.breach;
    book.set_lanes_for_test(lanes, &breaking);
}

/// Straight on, a point every 4 m at most.
fn points(from: f32, to: f32, z: f32) -> Value {
    let parts = ((to - from) / 4.).ceil();
    let points = (0..=parts as u8).map(|n| [from + (to - from) * f32::from(n) / parts, FLOOR, z]);
    json!(points.collect::<Vec<_>>())
}

fn straight(vehicle: u16, alternative: u8, goal: Value, end: f32) -> Value {
    let mut road = to_post(vehicle, alternative);
    let name = match goal["objective"].as_u64() {
        Some(objective) => format!("post{objective}"),
        None => "line".to_owned(),
    };
    road["name"] = json!(format!("{name}-{vehicle}-{alternative}"));
    road["goal"] = goal;
    road["points"] = points(START, end, LINE_Z);
    road
}

fn to_line(alternative: u8, end: f32) -> Value {
    straight(OURS, alternative, json!("bunker_line"), end)
}

fn past_the_gate(mut road: Value) -> Value {
    road["needs"] = json!([{"objective":GATE,"destroyed":true}]);
    road
}

/// The road to the post, past the gate.
fn to_capture() -> Value {
    past_the_gate(straight(OURS, 0, json!({"objective":POST}), 220.))
}

fn dominate(engine: &mut World) {
    let mut spawns = spawns(engine, 1);
    spawns.set_game_type_for_test(2);
    engine.spawn_catalog = Some(spawns);
    engine.set_bot_escalation_board(None).unwrap();
    engine.interdiction_config = None;
}

/// `bots` as for [`landing`], all of the side that attacks.
fn assault(bots: &[(u16, f32, f32)]) -> (World, Vec<u16>) {
    let (mut engine, bots) = landing(bots);
    dominate(&mut engine);
    now_are(&mut engine, &[]);
    lane(&mut engine, &[]);
    roads(&mut engine, vec![to_capture(), to_line(0, LINE_END)]);
    engine.writer.clear();
    (engine, bots)
}

fn goes_to(engine: &World) -> Vec<Value> {
    let mut rows = events(engine, "called");
    rows.extend(events(engine, "new_post"));
    rows.iter().map(|row| row["for"].clone()).collect()
}

fn no_jobs(engine: &World) -> bool {
    let jobs = &engine.bot_registry.director.breach.jobs;
    jobs.asked().is_empty()
}

#[test]
fn attackers_stop_at_the_bunker_line_while_it_holds() {
    // Every road is open, but the bunker still stands.
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(GATE, Completed)]);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(goes_to(&engine), ["bunker_line"]);
    assert_eq!(route_of(&engine, OURS), "line-4-0");
    let now = until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    // One metre short of the end of the prepared road.
    let short = LINE_END - x(&engine, OURS);
    assert!((0.8..=1.2).contains(&short), "{short}");
    // The gunner stays, and nobody drives there again.
    let now = until(&mut engine, now, 1000, has(1));
    let now = until(&mut engine, now, 61_000, has(0));
    assert_eq!(over(&engine, OURS), ["arrived"]);
    run(&mut engine, now, now + 10_000, |engine, _| {
        assert!(engine.bot_vehicles.idle());
    });
}

/// The roads to the post and to the line are open, and `change` has happened to
/// the bunker, which stands in this state. Bots go no farther than the line.
fn holds_at_the_line(bunker: ObjectiveState, change: impl Fn(&mut World)) {
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(GATE, Completed), (BUNKER, bunker)]);
    change(&mut engine);
    until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(goes_to(&engine), ["bunker_line"]);
}

fn book(engine: &mut World) -> &mut bot_breach::Book {
    &mut engine.bot_registry.director.breach
}

#[test]
fn a_bunker_the_squads_have_given_up_still_holds_the_apc() {
    holds_at_the_line(Deactivated, |engine| {
        book(engine).count_as_broken_for_test(BUNKER, "gave_up");
    });
}

#[test]
fn a_repaired_bunker_holds_the_apc_again() {
    holds_at_the_line(Repaired, |engine| {
        book(engine).count_as_broken_for_test(BUNKER, "destroyed");
    });
}

#[test]
fn the_bunker_of_a_lane_that_has_left_the_plan_still_holds_the_apc() {
    holds_at_the_line(Deactivated, |engine| {
        book(engine).set_lanes_for_test(Vec::new(), &[]);
    });
    // Until the plans are forgotten.
    let (mut engine, _) = assault(&[]);
    book(&mut engine).set_lanes_for_test(Vec::new(), &[]);
    assert_eq!(book(&mut engine).first_bunker(POST), Some(BUNKER));
    assert!(book(&mut engine).is_defence(BUNKER));
    book(&mut engine).reset();
    assert_eq!(book(&mut engine).first_bunker(POST), None);
    assert!(!book(&mut engine).is_defence(BUNKER));
}

/// A plan gives a lane that is left the bunkers of one that has gone, and may
/// take its own away again.
#[test]
fn a_new_plan_does_not_change_the_bunker_that_holds_the_apc() {
    let replan = |engine: &mut World, defences: &[(u16, Kind)]| {
        let defences = defences.iter();
        let defences = defences.map(|&(objective, kind)| Defence { objective, kind });
        let lane = Lane {
            captures: vec![POST],
            defender: 1,
            defences: defences.collect(),
        };
        book(engine).set_lanes_for_test(vec![lane], &[]);
    };
    holds_at_the_line(Deactivated, |engine| {
        replan(engine, &[(GATE, Kind::Obstacle)]);
    });
    holds_at_the_line(Deactivated, |engine| {
        let anothers = (99, Kind::Bunker);
        replan(engine, &[anothers, (BUNKER, Kind::Bunker)]);
    });
}

/// The bunker before the post is gone, that before the point beside the road
/// stands: here it is what is the gate elsewhere. All roads are open.
fn a_bunker_beside_the_road(squad_works_on: u16) -> World {
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(BUNKER, Completed)]);
    let lanes = [(POST, BUNKER), (BESIDE_ROAD, GATE)].map(|(capture, bunker)| Lane {
        captures: vec![capture],
        defender: 1,
        defences: vec![Defence {
            objective: bunker,
            kind: Kind::Bunker,
        }],
    });
    book(&mut engine).set_lanes_for_test(lanes.into(), &[]);
    work_on(&mut engine, squad_works_on);
    let to = |objective: u16, end| straight(OURS, 0, json!({"objective":objective}), end);
    let there = vec![to(BESIDE_ROAD, 180.), to(POST, 220.), to_line(0, LINE_END)];
    roads(&mut engine, there);
    engine
}

#[test]
fn a_squad_sent_on_to_another_point_is_held_by_the_bunker_there() {
    // The mode still has them at the post.
    let mut engine = a_bunker_beside_the_road(BESIDE_ROAD);
    assert_eq!(engine.bot_mode_lane(SQUAD), Some(POST));
    until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(goes_to(&engine), ["bunker_line"]);
}

#[test]
fn a_nearer_point_behind_a_bunker_is_not_driven_to() {
    let mut engine = a_bunker_beside_the_road(NO_ROAD);
    until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(events(&engine, "called")[0]["objective"], POST);
}

/// A ride to the post, with all roads there open, until it is at `from`. Then the
/// bunker before the post is repaired. The bunker is at 150 m, the line at 172 m.
fn repaired_on_the_way(from: f32, line: Value, player_aboard: bool) -> (World, u64) {
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(GATE, Completed), (BUNKER, Completed)]);
    roads(&mut engine, vec![to_capture(), line]);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(goes_to(&engine), ["post"]);
    if player_aboard {
        join(&mut engine, SQUAD);
        engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, 12));
    }
    let now = until(&mut engine, now, 10_000, |engine| x(engine, OURS) > from);
    now_are(&mut engine, &[(GATE, Completed), (BUNKER, Repaired)]);
    (engine, now)
}

fn line_beside() -> Value {
    let mut road = to_line(0, LINE_END);
    road["points"] = points(START, LINE_END, LINE_Z + 40.);
    road
}

/// Everybody gets out before the bunker.
fn ends_before_the_bunker(engine: &mut World, now: u64) {
    until(engine, now, 6000, has(0));
    assert_eq!(over(engine, OURS), ["no_road_to_post"]);
    assert!(x(engine, OURS) < 150.);
}

fn ends_at(engine: &mut World, now: u64, end: f32) {
    // A player aboard is offered the wheel for 20 s before it turns.
    until(engine, now, 45_000, |engine| {
        states(engine).last().unwrap() == "ended arrived"
    });
    let short = end - x(engine, OURS);
    assert!((0.8..=1.2).contains(&short), "{short}");
}

#[test]
fn a_bunker_repaired_ahead_turns_the_apc_to_the_line() {
    let (mut engine, now) = repaired_on_the_way(120., to_line(0, LINE_END), false);
    ends_at(&mut engine, now, LINE_END);
    assert_eq!(goes_to(&engine), ["post", "bunker_line"]);
}

#[test]
fn a_bunker_repaired_ahead_ends_the_ride_if_the_line_is_out_of_reach() {
    let (mut engine, now) = repaired_on_the_way(120., line_beside(), false);
    ends_before_the_bunker(&mut engine, now);
}

#[test]
fn a_bunker_repaired_ahead_counts_with_a_player_aboard_too() {
    let (mut engine, now) = repaired_on_the_way(120., to_line(0, LINE_END), true);
    ends_at(&mut engine, now, LINE_END);
    let (mut engine, now) = repaired_on_the_way(120., line_beside(), true);
    ends_before_the_bunker(&mut engine, now);
    let own = engine.active.as_ref().unwrap();
    assert_eq!(own.ground_seat.map(|seat| seat.vehicle_index), Some(OURS));
}

#[test]
fn an_apc_that_has_passed_the_repaired_bunker_finishes_its_ride() {
    for player_aboard in [false, true] {
        let line = to_line(0, LINE_END);
        let (mut engine, now) = repaired_on_the_way(155., line, player_aboard);
        ends_at(&mut engine, now, 220.);
        assert_eq!(goes_to(&engine), ["post"]);
    }
}

#[test]
fn an_apc_that_rolls_past_the_line_does_not_go_on_to_a_repaired_bunker() {
    // Near enough to turn when the bunker is repaired, too far once it stands.
    let mut away = to_line(0, LINE_END);
    let points = (0..=18).map(|n| {
        let x = START + 4. * n as f32;
        [x, FLOOR, LINE_Z + 0.3 * (x - 87.)]
    });
    away["points"] = json!(points.collect::<Vec<_>>());
    // The same as if the gate had closed instead: after 30 s they get out.
    for gate in [false, true] {
        let (mut engine, now) = repaired_on_the_way(120., away.clone(), false);
        if gate {
            now_are(&mut engine, &[(BUNKER, Completed)]);
        }
        until(&mut engine, now, 35_000, has(0));
        assert_eq!(over(&engine, OURS), ["off_the_road"]);
        assert!(x(&engine, OURS) < 150.);
        assert_eq!(goes_to(&engine), ["post", "bunker_line"]);
    }
}

#[test]
fn an_order_past_a_bunker_that_is_withdrawn_ends_like_a_closed_road() {
    for (line, reached) in [(to_line(0, LINE_END), true), (line_beside(), false)] {
        let (mut engine, _) = assault(&ROUND_IT);
        now_are(&mut engine, &[(GATE, Completed)]);
        roads(&mut engine, vec![to_capture(), line]);
        let orders = &mut engine.bot_registry.director.squad_orders;
        orders.ordered.insert(SQUAD);
        let now = until(&mut engine, START_MS, 5000, drives(OURS));
        let now = until(&mut engine, now, 6000, |engine| x(engine, OURS) > 120.);
        assert_eq!(goes_to(&engine), ["post"]);
        let orders = &mut engine.bot_registry.director.squad_orders;
        orders.ordered.remove(&SQUAD);
        if reached {
            ends_at(&mut engine, now, LINE_END);
        } else {
            ends_before_the_bunker(&mut engine, now);
        }
    }
}

/// Our APC's road to this objective, 40 m beside where it stands. It has come
/// along all but the last 4 m of it.
fn out_of_reach(objective: u16) -> Value {
    let mut road = straight(OURS, 0, json!({"objective":objective}), 180.);
    road["points"] = points(START - 40., START + 4., LINE_Z + 40.);
    road
}

#[test]
fn a_road_out_of_reach_does_not_count_for_an_apc_that_stands() {
    // Neither objective is the squad's own. The one with the shorter road, or
    // the one with a road here if that is out of reach.
    let post = straight(OURS, 0, json!({"objective":POST}), 220.);
    let near = straight(OURS, 0, json!({"objective":BESIDE_ROAD}), 180.);
    for (beside, goal) in [(near, BESIDE_ROAD), (out_of_reach(BESIDE_ROAD), POST)] {
        let (mut engine, _) = assault(&ROUND_IT);
        now_are(&mut engine, &[(GATE, Completed), (BUNKER, Completed)]);
        work_on(&mut engine, BUNKER);
        roads(
            &mut engine,
            vec![post.clone(), beside, to_line(0, LINE_END)],
        );
        until(&mut engine, START_MS, 5000, drives(OURS));
        assert_eq!(events(&engine, "called")[0]["objective"], goal);
    }
}

#[test]
fn a_squad_whose_own_road_is_out_of_reach_takes_another() {
    let near = straight(OURS, 0, json!({"objective":BESIDE_ROAD}), 180.);
    let to_own = || vec![out_of_reach(POST), to_line(0, LINE_END)];
    let gone = [(GATE, Completed), (BUNKER, Completed)];
    // To the other objective.
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &gone);
    let mut there = to_own();
    there.push(near.clone());
    roads(&mut engine, there);
    until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(events(&engine, "called")[0]["objective"], BESIDE_ROAD);
    // Without one to the line, also if a player leader has ordered it.
    for ordered in [false, true] {
        let (mut engine, _) = assault(&ROUND_IT);
        now_are(&mut engine, &gone);
        roads(&mut engine, to_own());
        if ordered {
            let orders = &mut engine.bot_registry.director.squad_orders;
            orders.ordered.insert(SQUAD);
        }
        until(&mut engine, START_MS, 5000, drives(OURS));
        assert_eq!(goes_to(&engine), ["bunker_line"]);
    }

    // Under way it still counts: they ride on to where they were going.
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(GATE, Completed)]);
    let mut there = to_own();
    there.push(near);
    roads(&mut engine, there);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    let now = until(&mut engine, now, 6000, |engine| x(engine, OURS) > 110.);
    now_are(&mut engine, &gone);
    until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    assert_eq!(goes_to(&engine), ["bunker_line"]);
}

#[test]
fn an_open_road_leads_to_the_objective() {
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(GATE, Completed), (BUNKER, Completed)]);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    let called = &events(&engine, "called")[0];
    assert_eq!(
        (&called["for"], &called["objective"]),
        (&json!("post"), &json!(POST))
    );
    until(&mut engine, now, 20_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    assert!((218. ..220.).contains(&x(&engine, OURS)));

    // Their own comes before a nearer one, that before the line.
    let near = straight(OURS, 0, json!({"objective":BESIDE_ROAD}), 180.);
    let roads_there = vec![to_capture(), near, to_line(0, LINE_END)];
    for (gate, goal) in [(Completed, POST), (Deactivated, BESIDE_ROAD)] {
        let (mut engine, _) = assault(&ROUND_IT);
        now_are(&mut engine, &[(BUNKER, Completed), (GATE, gate)]);
        roads(&mut engine, roads_there.clone());
        until(&mut engine, START_MS, 5000, drives(OURS));
        assert_eq!(events(&engine, "called")[0]["objective"], goal);
    }
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(
        &mut engine,
        &[(BUNKER, Completed), (BESIDE_ROAD, Completed)],
    );
    roads(&mut engine, roads_there);
    until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(goes_to(&engine), ["bunker_line"]);
}

#[test]
fn a_closed_road_falls_back_to_the_bunker_line() {
    for known in [true, false] {
        let (mut engine, _) = assault(&ROUND_IT);
        now_are(&mut engine, &[(BUNKER, Completed)]);
        if !known {
            // One nobody knows counts as closed.
            let mut road = to_capture();
            road["needs"] = json!([{"objective":99,"destroyed":true}]);
            roads(&mut engine, vec![road, to_line(0, LINE_END)]);
        }
        let now = until(&mut engine, START_MS, 5000, drives(OURS));
        assert_eq!(goes_to(&engine), ["bunker_line"]);
        run(&mut engine, now, now + 20_000, |engine, _| {
            // Nobody is asked to open it.
            assert!(no_jobs(engine));
        });
        assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    }
    // Without a road there it stays where it is.
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(BUNKER, Completed)]);
    roads(&mut engine, vec![to_capture()]);
    run(&mut engine, START_MS, START_MS + 10_000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && walkers(engine).is_empty() && no_jobs(engine));
    });
}

#[test]
fn bots_already_in_the_fight_do_not_walk_back_for_an_apc() {
    // They stand nearer to the bunker than the road ends.
    let there = [(0, 140., 118.), (0, 142., 118.), (0, 144., 120.)];
    let (engine, _) = assault(&there);
    let mut engine = walkable(engine);
    work_on(&mut engine, BUNKER);
    run(&mut engine, START_MS, START_MS + 10_000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && walkers(engine).is_empty());
    });
    // Those of their squad who are farther away are called, not they.
    let mut both = there.to_vec();
    both.extend([(0, 53., 100.), (0, 53., 97.)]);
    let (engine, bots) = assault(&both);
    let mut engine = walkable(engine);
    work_on(&mut engine, BUNKER);
    let mut called = Vec::new();
    run(&mut engine, START_MS, START_MS + 10_000, |engine, _| {
        called.extend(walkers(engine));
    });
    called.sort();
    called.dedup();
    assert_eq!(called, bots[3..], "{:#?}", rows(&engine));
}

/// Eight APCs in two columns, one bot of its own squad beside each. The first to
/// leave has the highest number.
#[test]
fn eight_apcs_leave_their_park_in_order() {
    const GAP: f32 = 11.;
    let lanes = [94_f32, 108.];
    let place = |n: u16| {
        let (column, row) = (usize::from(n % 2), f32::from(n / 2));
        (START - 44. + GAP * row, lanes[column])
    };
    let beside: Vec<_> = (0..8)
        .map(|n| {
            let (x, z) = place(n);
            (n, x, z + 2.5)
        })
        .collect();
    let (mut engine, bots) = assault(&beside);
    let vehicles: Vec<u16> = (20..28).collect();
    let catalog = engine.ground_vehicles.as_mut().unwrap();
    for (n, &vehicle) in vehicles.iter().enumerate() {
        catalog.add_like(OURS, vehicle, 50 + n as u16);
        let (x, z) = place(n as u16);
        let mut all = catalog.creations_mut();
        let own = all.find(|own| own.index == vehicle).unwrap();
        own.position = position([x, 3., z]);
    }
    let runtime = ground::Runtime::from_catalog(catalog).unwrap();
    engine.ground_runtime = Some(runtime);
    let ahead = turned([0., 1., 0.], 90.);
    let mut there = Vec::new();
    for (n, &vehicle) in vehicles.iter().enumerate() {
        let (from, z) = place(n as u16);
        bring(&mut engine, vehicle, [from, 3., z], ahead);
        let mut road = to_line(0, LINE_END);
        road["name"] = json!(format!("line-{vehicle}"));
        road["points"] = points(from, 230., z);
        road["vehicle"] = json!(vehicle);
        there.push(road);
    }
    roads(&mut engine, there);
    let squads: Vec<_> = (0..8).map(|n| (n, 0, 1, 50 + n)).collect();
    engine.spawn_catalog = Some(spawns_of(&engine, 1, 2, &squads));
    let mut left = Vec::new();
    run(&mut engine, START_MS, START_MS + 90_000, |engine, _| {
        for &vehicle in &vehicles {
            if drives(vehicle)(engine) && !left.contains(&vehicle) {
                left.push(vehicle);
            }
        }
        let outlines = vehicles
            .iter()
            .map(|&vehicle| road::outline_of(pose(engine, vehicle), HALF));
        let outlines: Vec<_> = outlines.collect();
        for (n, one) in outlines.iter().enumerate() {
            assert!(!outlines[..n].iter().any(|other| road::overlap(one, other)));
        }
    });
    // In each column the front one first.
    for column in 0..2 {
        let own = left.iter().filter(|vehicle| **vehicle % 2 == column);
        let own: Vec<_> = own.copied().collect();
        assert_eq!(own, [26, 24, 22, 20].map(|n| n + column), "{left:?}");
    }
    let mut ends = records(&engine, "bot_drive");
    ends.retain(|row| row["state"] == "ended");
    assert_eq!(ends.len(), 8, "{:#?}", rows(&engine));
    assert!(ends.iter().all(|row| row["reason"] == "arrived"));
    assert!(events(&engine, "gives_up").is_empty());
    assert!(
        bots.iter()
            .all(|bot| engine.bot_registry.bots[bot].health > 0)
    );
}

#[test]
fn a_squads_player_has_the_apc_for_60_s_here_too() {
    let (mut engine, _) = assault(&ROUND_IT);
    join(&mut engine, SQUAD);
    run(&mut engine, START_MS, START_MS + 60_000, |engine, _| {
        assert!(has(0)(engine) && walkers(engine).is_empty());
        assert_eq!(x(engine, OURS), START);
    });
    until(&mut engine, START_MS + 60_000, 10_000, drives(OURS));
}

#[test]
fn a_squad_that_breaks_a_defence_goes_no_farther_than_the_line() {
    // The bunker is gone, and they are to break something else.
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(BUNKER, Completed)]);
    lane(&mut engine, &[SQUAD]);
    let open = straight(OURS, 0, json!({"objective":POST}), 220.);
    roads(&mut engine, vec![open, to_line(0, LINE_END)]);
    until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(goes_to(&engine), ["bunker_line"]);
}

/// An open road that ends short of the line, and the one through the breach.
#[test]
fn the_breach_road_is_taken_once_the_breach_is_made() {
    for (gate, road, end) in [
        (Deactivated, "line-4-1", 165.),
        (Completed, "line-4-0", 172.),
    ] {
        let (mut engine, _) = assault(&ROUND_IT);
        now_are(&mut engine, &[(GATE, gate)]);
        let there = vec![past_the_gate(to_line(0, LINE_END)), to_line(1, 165.)];
        roads(&mut engine, there);
        // Nobody waits for the breach, or is asked for it before they leave.
        let now = until(&mut engine, START_MS, 2000, |engine| {
            assert!(no_jobs(engine));
            drives(OURS)(engine)
        });
        assert_eq!(route_of(&engine, OURS), road);
        until(&mut engine, now, 20_000, |engine| {
            assert!(no_jobs(engine));
            !drives(OURS)(engine)
        });
        let short = end - x(&engine, OURS);
        assert!((0.8..=1.2).contains(&short), "{short}");
    }
}

#[test]
fn a_road_that_closes_on_the_way_is_waited_for_by_nobody() {
    // The other goal is on the same way.
    for line in [true, false] {
        let (mut engine, _) = assault(&ROUND_IT);
        now_are(&mut engine, &[(GATE, Completed), (BUNKER, Completed)]);
        let mut there = vec![to_capture()];
        there.extend(line.then(|| to_line(0, LINE_END)));
        roads(&mut engine, there);
        let now = until(&mut engine, START_MS, 5000, drives(OURS));
        let now = until(&mut engine, now, 6000, |engine| x(engine, OURS) > 125.);
        now_are(&mut engine, &[(BUNKER, Completed)]);
        if line {
            until(&mut engine, now, 25_000, |engine| {
                assert!(no_jobs(engine));
                states(engine).last().unwrap() == "ended arrived"
            });
            assert_eq!(goes_to(&engine), ["post", "bunker_line"]);
            assert!((170. ..172.).contains(&x(&engine, OURS)));
        } else {
            until(&mut engine, now, 6000, |engine| {
                assert!(no_jobs(engine));
                has(0)(engine)
            });
            assert_eq!(over(&engine, OURS), ["no_road_to_post"]);
        }
    }
}

#[test]
fn a_road_that_closes_ends_the_ride_of_a_player_too() {
    for line in [true, false] {
        let (mut engine, _) = assault(&ROUND_IT);
        now_are(&mut engine, &[(GATE, Completed), (BUNKER, Completed)]);
        let mut there = vec![to_capture()];
        there.extend(line.then(|| to_line(0, LINE_END)));
        roads(&mut engine, there);
        let now = until(&mut engine, START_MS, 5000, drives(OURS));
        join(&mut engine, SQUAD);
        engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, 12));
        let now = until(&mut engine, now, 6000, |engine| x(engine, OURS) > 125.);
        now_are(&mut engine, &[(BUNKER, Completed)]);
        if line {
            // The player is offered the wheel for 20 s, then taken along.
            until(&mut engine, now, 45_000, |engine| {
                states(engine).last().unwrap() == "ended arrived"
            });
            assert_eq!(goes_to(&engine), ["post", "bunker_line"]);
        } else {
            until(&mut engine, now, 6000, has(0));
            assert_eq!(over(&engine, OURS), ["no_road_to_post"]);
        }
        let own = engine.active.as_ref().unwrap();
        assert_eq!(own.ground_seat.map(|seat| seat.vehicle_index), Some(OURS));
    }
}

#[test]
fn a_leaders_order_sets_the_goal() {
    let ordered = |engine: &mut World, objective: u16| {
        let orders = &mut engine.bot_registry.director.squad_orders;
        orders.ordered.insert(SQUAD);
        orders.current.insert(SQUAD, Some(objective));
    };
    // To the other post although the lane's bunker stands.
    let near = straight(OURS, 0, json!({"objective":BESIDE_ROAD}), 180.);
    let (mut engine, _) = assault(&ROUND_IT);
    roads(&mut engine, vec![near.clone(), to_line(0, LINE_END)]);
    ordered(&mut engine, BESIDE_ROAD);
    until(&mut engine, START_MS, 5000, drives(OURS));
    assert_eq!(events(&engine, "called")[0]["objective"], BESIDE_ROAD);
    // Its road is closed, or it is one of the lane's defences.
    for (objective, near) in [(BESIDE_ROAD, past_the_gate(near)), (BUNKER, to_capture())] {
        let (mut engine, _) = assault(&ROUND_IT);
        roads(&mut engine, vec![near, to_line(0, LINE_END)]);
        ordered(&mut engine, objective);
        until(&mut engine, START_MS, 5000, drives(OURS));
        assert_eq!(goes_to(&engine), ["bunker_line"]);
    }
    // No road leads there: they walk.
    let (mut engine, _) = assault(&ROUND_IT);
    ordered(&mut engine, BESIDE_ROAD);
    run(&mut engine, START_MS, START_MS + 5000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && walkers(engine).is_empty());
    });
}

#[test]
fn without_the_setting_a_domination_apc_stands_still() {
    let (mut engine, _) = assault(&ROUND_IT);
    engine.v212 = Some(dialect("turrets,escorts"));
    let before = engine.ground_runtime.clone();
    run(&mut engine, START_MS, START_MS + 5000, |engine, _| {
        assert!(engine.bot_vehicles.idle() && walkers(engine).is_empty());
    });
    assert_eq!(engine.ground_runtime, before);
}

#[test]
fn match_configured_names_the_apcs_without_a_bunker_road_in_domination() {
    let (mut engine, _) = assault(&[]);
    let said = |engine: &World| {
        let mut configured = json!({});
        engine.describe_bot_apcs(dialect("apcs").config().bot_crews, &mut configured);
        configured
            .as_object_mut()
            .unwrap()
            .remove("vehicle_guns_unusable");
        configured
    };
    // The other one has none at all.
    assert_eq!(
        said(&engine),
        json!({"v212_bot_apcs":"on","apcs_without_route":[THEIRS],
            "apcs_without_bunker_route":[THEIRS]})
    );
    roads(&mut engine, vec![to_capture(), to_post(THEIRS, 0)]);
    assert_eq!(
        said(&engine),
        json!({"v212_bot_apcs":"on","apcs_without_route":[],
            "apcs_without_bunker_route":[OURS, THEIRS]})
    );
}

#[test]
fn a_crew_that_stands_on_a_road_that_has_closed_gets_out() {
    let (mut engine, _) = assault(&ROUND_IT);
    now_are(&mut engine, &[(GATE, Completed), (BUNKER, Completed)]);
    let now = until(&mut engine, START_MS, 5000, drives(OURS));
    let now = until(&mut engine, now, 6000, |engine| x(engine, OURS) > 125.);
    // It stops to turn onto the other road, which closes just then.
    now_are(&mut engine, &[(BUNKER, Completed)]);
    let now = until(&mut engine, now, 6000, |engine| !drives(OURS)(engine));
    assert_eq!(goes_to(&engine), ["post", "bunker_line"]);
    let closed = vec![to_capture(), past_the_gate(to_line(0, LINE_END))];
    roads(&mut engine, closed);
    until(&mut engine, now, 1000, has(0));
    assert_eq!(over(&engine, OURS), ["no_road_to_post"]);
}
