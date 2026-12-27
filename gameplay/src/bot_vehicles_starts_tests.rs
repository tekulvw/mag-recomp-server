//! SYNTHETIC first placements of a match: the bots of a squad start beside its
//! APC. Everything here goes through the tick that places the bots. Their
//! normal places are ahead of the APC, from where nobody would fetch it.
use super::*;
use crate::{
    bot_crews::tests::join as join_on_foot,
    protocol_v212::live::{Dialect, LiveConfig},
    vehicle_contacts::gap,
};

/// Six places of the APC's squad and two of another one on its side, 90 m and
/// more ahead of the APC: the world has room for eight of each side.
const PLACES: [(u16, f32, f32); 8] = [
    (SQUAD, 190., 110.),
    (SQUAD, 192., 110.),
    (SQUAD, 194., 110.),
    (SQUAD, 196., 110.),
    (SQUAD, 198., 110.),
    (SQUAD, 200., 110.),
    (1, 190., 114.),
    (1, 192., 114.),
];

const THEIR_PLACES: usize = 8;

/// The bots' first tick.
const FIRST_MS: u64 = START_MS;

fn set(engine: &mut World, crews: &str, starts: Option<&str>) {
    let config = LiveConfig::default()
        .with_vehicles(Some("emplacement,turret,ground"), None, None)
        .unwrap()
        .with_bot_crews(Some(crews))
        .unwrap()
        .with_bot_apc_starts(starts)
        .unwrap();
    let opt_in = protocol_v212::OptIn::from_value(Some("1")).unwrap();
    engine.v212 = Some(Dialect::new(opt_in, config));
}

/// A world of [`assault`] or [`landing`] before its bots are placed: `places`
/// are only where they normally start. The player defends, far away.
fn opening(domination: bool, places: &[(u16, f32, f32)]) -> World {
    let (engine, _) = if domination {
        assault(&[])
    } else {
        landing(&[])
    };
    let mut engine = walkable(engine);
    with_whole_hulls(&mut engine);
    populate_with(&mut engine, places);
    let own = if domination {
        let mut own = spawns(&engine, ENEMIES);
        own.set_game_type_for_test(2);
        own
    } else {
        spawns(&engine, ENEMIES)
    };
    engine.active.as_mut().unwrap().squad_catalog = Arc::new(own);
    work_on(&mut engine, POST);
    engine.writer.clear();
    engine
}

/// The bodies of the vehicles are as large as the hulls their roads are for.
fn with_whole_hulls(engine: &mut World) {
    let mut bodies = synthetic_dynamic_collision::fixture();
    let hull = &mut bodies["templates"][0]["roots"][0]["shape"];
    for corner in hull["vertices"].as_array_mut().unwrap() {
        for (axis, half) in [(0, HALF[0]), (2, HALF[1])] {
            // 0.1 m of it is the radius.
            corner[axis] = json!(corner[axis].as_f64().unwrap() * (half - 0.1));
        }
    }
    let resources = engine.dynamic_body_resources.as_mut().unwrap();
    let bodies = dynamic_collision::Catalog::from_json(&bodies.to_string());
    resources.catalog = bodies.unwrap();
}

/// The places bots start at normally: these of the attackers, and enough far
/// away for the other side.
fn populate_with(engine: &mut World, places: &[(u16, f32, f32)]) {
    let items = bot_registry::identity_tests::bootstrap_items()
        .with_retail_combat(crate::bot_teammate_healing_tests::medic_combat());
    engine.item_catalog = Arc::new(items);
    engine.bot_registry.bots.clear();
    let slot = |team: u8, squad: u16, x: f32, z: f32| json!({"team":team,"squad":squad,"position":{"x":x,"y":FLOOR + 0.01,"z":z}});
    let theirs = (0..THEIR_PLACES).map(|n| slot(1, ENEMIES, 45. + 1.5 * n as f32, 126.));
    let mut slots: Vec<_> = theirs.collect();
    slots.extend(places.iter().map(|&(squad, x, z)| slot(0, squad, x, z)));
    let mut config: bot_registry::BotPopulation = serde_json::from_value(json!({
        "format":"mag_bot_population_v1","map_name":engine.map_name(),"autonomous":false,
        "firearms":{"enabled":false},"slots":slots}))
    .unwrap();
    config.objective_policy = Some(crate::bot_objectives::ObjectivePolicy::bundled());
    engine.bot_registry.config = Some(config);
    engine.bot_registry.set_total_for_test(16);
}

/// The first tick of the bots, which places them all.
fn place_all(engine: &mut World) {
    live(engine, FIRST_MS - 50, 50, |_| true);
}

fn attackers(engine: &World) -> Vec<u16> {
    let bots = engine.bot_registry.bots.iter();
    bots.filter(|(_, bot)| bot.target.squad.team() == 0)
        .map(|(&index, _)| index)
        .collect()
}

fn members(engine: &World, squad: u16) -> Vec<u16> {
    engine.bot_registry.members(squad).collect()
}

/// (vehicle, bot) of every bot that started beside one.
fn starters(engine: &World) -> Vec<(u16, u16)> {
    let of = |row: &Value, key: &str| row[key].as_u64().unwrap() as u16;
    events(engine, "starts")
        .iter()
        .map(|row| (of(row, "vehicle_index"), of(row, "object_index")))
        .collect()
}

/// What is said of the starts of the attackers.
fn summaries(engine: &World) -> Vec<Value> {
    let mut rows = records(engine, "bot_apc_starts");
    rows.retain(|row| row["team"] == 0);
    rows
}

/// Why nobody starts at an APC, by APC.
fn nobody_at(engine: &World) -> Vec<(u16, String)> {
    records(engine, "bot_apc_no_start")
        .iter()
        .map(|row| {
            let index = row["vehicle_index"].as_u64().unwrap() as u16;
            (index, row["reason"].as_str().unwrap().to_owned())
        })
        .collect()
}

fn here(engine: &World, bot: u16) -> CharacterPosition {
    let runtime = engine.bot_registry.bots[&bot].target.runtime;
    runtime.unwrap().position
}

fn normal_place(engine: &World, bot: u16) -> CharacterPosition {
    let registry = &engine.bot_registry;
    registry.config.as_ref().unwrap().slots[registry.bots[&bot].slot].position
}

fn starts_normally(engine: &World, bot: u16) -> bool {
    here(engine, bot) == normal_place(engine, bot)
}

/// How far from the hull of a vehicle a bot stands.
fn off_the_hull(engine: &World, bot: u16, vehicle: u16) -> f64 {
    let at = here(engine, bot);
    let hull = road::outline_of(pose(engine, vehicle), HALF);
    gap(&hull, [at.x.into(), at.z.into()])
}

/// Everybody starts at their normal place, and this is why.
fn everybody_starts_normally(engine: &World, why: Option<&str>) {
    assert_eq!(starters(engine), []);
    let bots = attackers(engine);
    assert!(bots.iter().all(|&bot| starts_normally(engine, bot)));
    assert!(
        bots.iter()
            .all(|bot| !engine.bot_registry.bots[bot].on_crew_duty())
    );
    let said = nobody_at(engine);
    let own = said.iter().find(|(vehicle, _)| *vehicle == OURS);
    assert_eq!(own.map(|(_, why)| why.as_str()), why);
}

#[test]
fn a_squad_of_bots_starts_beside_its_apc_boards_and_drives_off() {
    for domination in [true, false] {
        let mut engine = opening(domination, &PLACES);
        place_all(&mut engine);
        let bots = members(&engine, SQUAD);
        assert_eq!(bots.len(), 6);
        let first = starters(&engine);
        assert_eq!(first.iter().filter(|(own, _)| *own == OURS).count(), 6);
        assert!(bots.iter().all(|&bot| first.contains(&(OURS, bot))));
        for (n, &bot) in bots.iter().enumerate() {
            let off = off_the_hull(&engine, bot, OURS);
            assert!((0.4..=2.).contains(&off), "{off}");
            let at = here(&engine, bot);
            assert!((0.0..0.1).contains(&(at.y - FLOOR)), "{at:?}");
            for &other in &bots[..n] {
                let other = here(&engine, other);
                assert!((at.x - other.x).hypot(at.z - other.z) >= 0.7);
            }
            let held = &engine.bot_registry.bots[&bot];
            assert!(held.seat.is_none() && held.crew_walk && held.health == 400);
        }
        let others = members(&engine, 1);
        assert_eq!(others.len(), 2);
        assert!(others.iter().all(|&bot| starts_normally(&engine, bot)));
        let summary = summaries(&engine);
        assert_eq!(summary.len(), 1);
        assert_eq!(
            (&summary[0]["apcs"], &summary[0]["bots"]),
            (&json!(if domination { 1 } else { 2 }), &json!(6))
        );
        // All are aboard a tick later, the first at the wheel, and it is off at
        // once: nobody else is to come.
        let now = live(&mut engine, FIRST_MS, 50, has(6));
        assert_eq!(seats(&engine, OURS)[0], (WHEEL, first[0].1));
        assert_eq!(events(&engine, "complete").len(), 1);
        let now = live(&mut engine, now, 500, drives(OURS));
        assert!(events(&engine, "assigned").is_empty());
        live(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
        assert_eq!(states(&engine).last().unwrap(), "ended arrived");
        assert_eq!(calls(&engine, OURS), 1);
    }
}

#[test]
fn in_interdiction_the_posts_are_known_before_the_mode_hands_them_out() {
    let mut engine = opening(false, &PLACES);
    let rules = crate::interdiction_rules::Interdiction::new(
        engine.interdiction_config.as_deref().unwrap(),
    );
    engine.interdiction = Some(rules);
    // As it is in the tick that places the first bots.
    engine.bot_registry.director.squad_orders.current.clear();
    engine.set_bot_escalation_board(None).unwrap();
    place_all(&mut engine);
    let started = starters(&engine);
    assert_eq!(started.iter().filter(|(own, _)| *own == OURS).count(), 6);
}

#[test]
fn as_many_start_there_as_it_has_seats() {
    let mut engine = opening(true, &PLACES);
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    for vehicle in vehicles.creations_mut() {
        vehicle.maximum_occupancy = Some(5);
    }
    place_all(&mut engine);
    let bots = members(&engine, SQUAD);
    let started = starters(&engine);
    assert_eq!(started.len(), 5);
    for &bot in &bots {
        let starts = started.contains(&(OURS, bot));
        assert_eq!(starts_normally(&engine, bot), !starts);
        assert_eq!(engine.bot_registry.bots[&bot].crew_walk, starts);
    }
    let now = live(&mut engine, FIRST_MS, 50, has(5));
    live(&mut engine, now, 500, drives(OURS));
}

#[test]
fn everybody_else_starts_exactly_as_without_it() {
    let placed = |starts| {
        let mut engine = opening(true, &PLACES);
        set(&mut engine, "apcs", starts);
        place_all(&mut engine);
        engine
    };
    let (on, off) = (placed(None), placed(Some("0")));
    let moved: Vec<_> = starters(&on).into_iter().map(|(_, bot)| bot).collect();
    assert_eq!(moved.len(), 6);
    assert!(off.bot_registry.bots.len() > 6);
    for (&id, bot) in &on.bot_registry.bots {
        let normal = &off.bot_registry.bots[&id];
        assert_eq!(
            (bot.slot, bot.role_slot, bot.life_spawn, bot.target.squad),
            (
                normal.slot,
                normal.role_slot,
                normal.life_spawn,
                normal.target.squad
            )
        );
        assert!(starts_normally(&off, id));
        assert_eq!(starts_normally(&on, id), !moved.contains(&id), "{id}");
    }
    let spawned = |engine: &World| records(engine, "bot_population_spawn");
    assert_eq!(spawned(&on), spawned(&off));
}

/// What was recorded and what the player's client was sent in 20 s.
fn played(domination: bool, crews: &str, starts: Option<&str>) -> (Vec<Value>, Vec<Vec<u8>>) {
    let mut engine = opening(domination, &PLACES);
    set(&mut engine, crews, starts);
    let mut sent = Vec::new();
    for ms in (FIRST_MS..FIRST_MS + 20_000).step_by(50) {
        engine.active.as_mut().unwrap().last_event = at(ms);
        engine.tick_bot_crews(at(ms), 1).unwrap();
        step(&mut engine, ms);
        engine.tick_bots(at(ms), 1).unwrap();
        let me = engine.active.as_mut().unwrap();
        let queue = std::mem::take(&mut me.pending_shared);
        me.shared_frames_drained += queue.len() as u64;
        sent.extend(queue.iter().map(|wire| wire.to_vec()));
    }
    let log = String::from_utf8_lossy(&engine.writer).into_owned();
    let rows = log.lines().map(|line| {
        let mut row: Value = serde_json::from_str(line).unwrap();
        // How long planning took on this machine.
        for clock in ["planning_us", "elapsed_us", "elapsed_ms"] {
            row.as_object_mut().unwrap().remove(clock);
        }
        row
    });
    (rows.collect(), sent)
}

#[test]
fn switched_off_or_without_apcs_nothing_is_different() {
    let says = |rows: &[Value], what: &str| rows.iter().any(|row| row.to_string().contains(what));
    for domination in [true, false] {
        let (rows, sent) = played(domination, "apcs", Some("0"));
        assert!(!says(&rows, "bot_apc") && !says(&rows, "bot_crew_starts"));
        assert!(!says(&rows, "\"starts\"") && !says(&rows, "\"called\""));
        // In a world whose bots drive nothing the setting does nothing.
        let without = played(domination, "turrets", Some("0"));
        assert_eq!(played(domination, "turrets", None), without);
        assert!(!says(&without.0, "bot_vehicle_crew"));
        // Nobody would have fetched the APC, so both matches are the same.
        assert_eq!(sent, without.1);
        let (rows, on) = played(domination, "apcs", None);
        assert!(says(&rows, "\"starts\"") && on != sent);
    }
}

/// In Domination, after `change`.
fn placed_with(change: impl Fn(&mut World)) -> World {
    let mut engine = opening(true, &PLACES);
    change(&mut engine);
    place_all(&mut engine);
    engine
}

#[test]
fn a_squad_with_a_player_starts_as_ever() {
    // Also while the player has yet to appear.
    for appears in [true, false] {
        let mut engine = placed_with(|engine| {
            join(engine, SQUAD);
            if !appears {
                let me = engine.active.as_mut().unwrap();
                me.life = CharacterLife::AwaitingRespawn { generation: 1 };
                me.entered_game = true;
                let wave = TeamWaveClock::starting(at(0), Duration::from_secs(20));
                engine.team_waves[0] = Some(wave);
            }
        });
        everybody_starts_normally(&engine, Some("player_in_squad"));
        assert!(!members(&engine, SQUAD).is_empty());
        run(&mut engine, FIRST_MS, FIRST_MS + 59_000, |engine, _| {
            assert!(events(engine, "called").is_empty());
        });
    }
}

#[test]
fn without_a_ride_everybody_starts_as_ever() {
    // Every road needs the gate gone that stands.
    let engine = placed_with(|engine| {
        let line = past_the_gate(to_line(0, LINE_END));
        roads(engine, vec![to_capture(), line]);
    });
    everybody_starts_normally(&engine, Some("no_open_road"));
    // The road is too short to get in for.
    let engine = placed_with(|engine| roads(engine, vec![to_line(0, START + 50.)]));
    everybody_starts_normally(&engine, Some("no_open_road"));
    // Nobody knows where the squad fights.
    let engine = placed_with(|engine| {
        let orders = &mut engine.bot_registry.director.squad_orders;
        orders.current.insert(SQUAD, None);
    });
    everybody_starts_normally(&engine, Some("no_open_road"));
    // One with no road at all is no APC of the bots.
    let engine = placed_with(|engine| roads(engine, vec![to_post(THEIRS, 0)]));
    everybody_starts_normally(&engine, None);
    let engine = placed_with(|engine| super::super::super::blocked::destroy(engine, OURS));
    everybody_starts_normally(&engine, Some("not_operational"));
    // Somebody of another squad sits in it.
    let engine = placed_with(sit_in_the_back);
    everybody_starts_normally(&engine, Some("somebody_aboard"));
}

fn sit_in_the_back(engine: &mut World) {
    join(engine, 1);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(OURS, 5));
    // Bots come once somebody is on foot.
    join_on_foot(engine, 90);
}

#[test]
fn a_squad_without_an_apc_starts_as_ever() {
    let places = [(1, 190., 110.), (1, 192., 110.), (1, 194., 110.)];
    let mut engine = opening(true, &places);
    engine.bot_registry.set_total_for_test(6);
    place_all(&mut engine);
    everybody_starts_normally(&engine, Some("no_bot"));
}

#[test]
fn only_the_first_life_of_a_match_starts_there() {
    let mut engine = opening(true, &PLACES);
    place_all(&mut engine);
    let bots = members(&engine, SQUAD);
    let now = live(&mut engine, FIRST_MS, 1000, drives(OURS));
    // One is killed after the ride, and one replaced.
    let now = live(&mut engine, now, 40_000, has(1));
    let life = |engine: &World, bot: u16| {
        let runtime = engine.bot_registry.bots[&bot].target.runtime;
        runtime.unwrap().generation
    };
    let on_foot = |engine: &World, bot: &&u16| engine.bot_registry.bots[*bot].seat.is_none();
    let first = *bots.iter().find(|bot| on_foot(&engine, bot)).unwrap();
    let before = life(&engine, first);
    let dead = replication::CharacterDamage {
        health_quarter_points: 0,
        ..bot_registry::initial_damage()
    };
    engine
        .apply_bot_damage(first, before, dead, at(now))
        .unwrap();
    let now = live(&mut engine, now, 60_000, |engine| {
        engine.bot_registry.bots[&first].health > 0
    });
    assert_ne!(life(&engine, first), before);
    let row = &records(&engine, "bot_respawn")[0];
    let place: CharacterPosition = serde_json::from_value(row["position"].clone()).unwrap();
    assert_eq!(place, normal_place(&engine, first));
    engine.retire_bot_for_human(first, at(now), 1).unwrap();
    live(&mut engine, now, 1000, |engine| {
        engine.bot_registry.bots.contains_key(&first)
    });
    assert_eq!(starters(&engine).len(), 6);
    assert_eq!(summaries(&engine).len(), 1);
}

#[test]
fn a_new_match_or_map_starts_there_again() {
    let mut engine = opening(true, &PLACES);
    place_all(&mut engine);
    let now = live(&mut engine, FIRST_MS, 1000, drives(OURS));
    let now = live(&mut engine, now, 8000, |engine| x(engine, OURS) > 120.);
    // As every way to a new match does it, with the vehicles at their starts.
    engine.clear_bot_world();
    let level = turned([0., 1., 0.], 90.);
    put_vehicle(&mut engine, OURS, [START, 3., LINE_Z], level);
    work_on(&mut engine, POST);
    lane(&mut engine, &[]);
    live(&mut engine, now, 100, |engine| starters(engine).len() == 12);
    live(&mut engine, now + 50, 100, has(6));
    assert_eq!(summaries(&engine).len(), 2);
}

/// The ground, and a wall along each side of the APC that leaves only what is
/// before and behind it. The far one begins at `from`.
fn walled(engine: &mut World, from: f64, more: &[([f64; 3], [f64; 3])]) {
    let floor = ([40., 1., 70.], [260., f64::from(FLOOR), 130.]);
    let wall = |x: f64, z: f64| ([x, 2., z - 0.1], [110., 5., z + 0.3]);
    let mut all = vec![floor, wall(90., 97.8), wall(from, 102.)];
    all.extend(more);
    engine.collision_world = Some(mesh(engine.map_name(), &all));
}

#[test]
fn with_too_few_places_fewer_start_there_and_drive_off_without_the_others() {
    // The far wall leaves a row of five places beside the rear half of the APC.
    // The nose of another vehicle stands on two of them, or it is not there.
    let started = |other: bool| {
        let mut engine = opening(true, &PLACES);
        walled(&mut engine, 100.4, &[]);
        if other {
            let level = turned([0., 1., 0.], 90.);
            bring(&mut engine, THEIRS, [START - 5.5, 3., LINE_Z + 4.2], level);
        }
        place_all(&mut engine);
        let started: Vec<_> = starters(&engine).into_iter().map(|(_, bot)| bot).collect();
        (engine, started)
    };
    let (_, alone) = started(false);
    let (mut engine, started) = started(true);
    assert_eq!((alone.len(), started.len()), (5, 3));
    for &bot in &members(&engine, SQUAD) {
        assert_eq!(starts_normally(&engine, bot), !started.contains(&bot));
        for vehicle in [OURS, THEIRS] {
            let off = off_the_hull(&engine, bot, vehicle);
            assert!(off >= 0.35, "{off} from {vehicle}");
        }
    }
    let near = |bot: &u16| off_the_hull(&engine, *bot, THEIRS) < 1.;
    assert!(started.iter().any(near));
    let crew = started.len();
    let now = live(&mut engine, FIRST_MS, 50, has(crew));
    assert_eq!(seats(&engine, OURS)[0], (WHEEL, started[0]));
    let now = live(&mut engine, now, 500, drives(OURS));
    live(&mut engine, now, 30_000, |engine| !drives(OURS)(engine));
    assert_eq!(states(&engine).last().unwrap(), "ended arrived");
    assert!(records(&engine, "bot_run_over").is_empty());
}

#[test]
fn shut_in_on_all_sides_nobody_starts_there() {
    let mut engine = opening(true, &PLACES);
    let ends = [95.8, 104.].map(|x| ([x, 2., 95.], [x + 0.3, 5., 105.]));
    walled(&mut engine, 90., &ends);
    place_all(&mut engine);
    everybody_starts_normally(&engine, Some("no_room"));
}

/// How far beside the line of its neighbour the second APC stands: 3.2 m between
/// their hulls.
const BESIDE_Z: f32 = 6.2;

/// A road of the second APC, which begins `back` metres behind the first one and
/// comes over to that one's by `over`.
fn road_of_second(alternative: u8, back: f32, over: f32) -> Value {
    let mut road = to_line(alternative, LINE_END);
    road["name"] = json!(format!("line-20-{alternative}"));
    road["vehicle"] = json!(20);
    let points = (0..=30).map(|n| {
        let x = START - back + 4. * n as f32;
        [x, FLOOR, LINE_Z + BESIDE_Z - (0.8 * n as f32).min(over)]
    });
    road["points"] = json!(points.collect::<Vec<_>>());
    road
}

/// Two APCs of one side, each with a squad of four and its own road. The second
/// one stands `back` metres farther back, and its road comes over by `over`.
fn two_apcs(back: f32, over: f32) -> World {
    two_apcs_in(true, back, over)
}

fn two_apcs_in(domination: bool, back: f32, over: f32) -> World {
    let mut places = PLACES[..4].to_vec();
    places.extend((0..4).map(|n| (1, 190. + 2. * n as f32, 114.)));
    let mut engine = opening(domination, &places);
    let catalog = engine.ground_vehicles.as_mut().unwrap();
    catalog.add_like(OURS, 20, 51);
    let mut all = catalog.creations_mut();
    let own = all.find(|own| own.index == 20).unwrap();
    own.position = position([START - back, 3., LINE_Z + BESIDE_Z]);
    drop(all);
    let runtime = ground::Runtime::from_catalog(catalog).unwrap();
    engine.ground_runtime = Some(runtime);
    let level = turned([0., 1., 0.], 90.);
    bring(&mut engine, OURS, [START, 3., LINE_Z], level);
    bring(
        &mut engine,
        20,
        [START - back, 3., LINE_Z + BESIDE_Z],
        level,
    );
    let there = vec![to_line(0, LINE_END), road_of_second(0, back, over)];
    roads(&mut engine, there);
    let point = |index: u16| {
        let vehicles = engine.ground_vehicles.as_ref().unwrap();
        vehicles.vehicle(index).unwrap().spawn_point_index
    };
    let squads = [
        (SQUAD, 0, 1, point(OURS)),
        (1, 0, 1, 51),
        (ENEMIES, 1, 2, point(THEIRS)),
    ];
    let mode = if domination {
        teams::DOMINATION_GAME_TYPE
    } else {
        teams::INTERDICTION_GAME_TYPE
    };
    engine.spawn_catalog = Some(spawns_of(&engine, 1, mode, &squads));
    engine
}

#[test]
fn two_apcs_side_by_side_share_no_place() {
    let mut engine = two_apcs(0., 0.);
    place_all(&mut engine);
    let started = starters(&engine);
    assert_eq!(started.len(), 8);
    for (n, (_, bot)) in started.iter().enumerate() {
        let at = here(&engine, *bot);
        for (_, other) in &started[..n] {
            let other = here(&engine, *other);
            assert!((at.x - other.x).hypot(at.z - other.z) >= 0.7);
        }
    }
}

#[test]
fn two_apcs_that_leave_at_once_hit_nobody_of_their_own_side() {
    // The second one passes where people get out of the other one.
    let mut engine = two_apcs(8., 1.6);
    place_all(&mut engine);
    let started = starters(&engine);
    assert_eq!(started.iter().filter(|(own, _)| *own == OURS).count(), 4);
    assert_eq!(started.iter().filter(|(own, _)| *own == 20).count(), 4);
    // Nobody stands where the other one drives.
    let line = |vehicle: u16| {
        let routes = engine.vehicle_routes.as_ref().unwrap();
        let road = routes.of(vehicle).next().unwrap().clone();
        engine.plan_road(vehicle, &road).unwrap().1
    };
    for (own, other) in [(OURS, 20), (20, OURS)] {
        let drive = line(other);
        for (_, bot) in started.iter().filter(|(apc, _)| *apc == own) {
            let at = here(&engine, *bot);
            for n in 0..60 {
                let body = drive.outline(drive.along() + f64::from(n) / 2.);
                let off = gap(&body, [at.x.into(), at.z.into()]);
                assert!(off >= 0.5, "{bot} of {own}: {off}");
            }
        }
    }
    let mut now = FIRST_MS;
    let mut off = std::collections::BTreeSet::new();
    while now < FIRST_MS + 30_000 {
        now = live(&mut engine, now, 50, |_| true);
        off.extend(engine.bot_vehicles.trips.keys().copied());
    }
    assert_eq!(off.into_iter().collect::<Vec<_>>(), [OURS, 20]);
    assert!(records(&engine, "bot_run_over").is_empty());
    let bots = attackers(&engine);
    assert!(
        bots.iter()
            .all(|bot| engine.bot_registry.bots[bot].health == 400)
    );
}

#[test]
fn a_player_who_joins_the_squad_has_the_apc() {
    // While they stand beside it, and when they have just got in.
    for aboard in [false, true] {
        let mut engine = opening(true, &PLACES);
        place_all(&mut engine);
        let bots = members(&engine, SQUAD);
        let mut now = FIRST_MS;
        if aboard {
            now = live(&mut engine, now, 50, has(6));
        }
        join(&mut engine, SQUAD);
        let last = *bots.last().unwrap();
        engine.retire_bot_for_human(last, at(now), 1).unwrap();
        let total = engine.bot_registry.bots.len() + 1;
        engine.bot_registry.set_total_for_test(total);
        let now = live(&mut engine, now, 1000, |engine| {
            has(0)(engine) && walkers(engine).is_empty()
        });
        assert_eq!(over(&engine, OURS), ["left_to_players"]);
        run(&mut engine, now, now + 50_000, |engine, _| {
            assert!(has(0)(engine) && walkers(engine).is_empty());
        });
        assert_eq!(calls(&engine, OURS), 1);
    }
}

#[test]
fn an_apc_behind_another_one_starts_with_it_whichever_is_looked_at_first() {
    for (ours, other) in [(90., 105.), (105., 90.)] {
        let mut engine = two_apcs(0., 0.);
        // One behind the other on the same road: the one behind may go only once
        // the other one has a crew.
        let level = turned([0., 1., 0.], 90.);
        bring(&mut engine, OURS, [ours, 3., LINE_Z], level);
        bring(&mut engine, 20, [other, 3., LINE_Z], level);
        let mut first = to_line(0, LINE_END);
        let mut second = first.clone();
        second["name"] = json!("line-20");
        second["vehicle"] = json!(20);
        for road in [&mut first, &mut second] {
            road["points"] = json!(
                (0..=41)
                    .map(|n| [90. + 2. * n as f32, FLOOR, LINE_Z])
                    .collect::<Vec<_>>()
            );
        }
        roads(&mut engine, vec![first, second]);
        place_all(&mut engine);
        assert_eq!(nobody_at(&engine), []);
        assert_eq!(summaries(&engine)[0]["placed"], 2);
    }
}

/// Nobody who started at `own` stands where `other` drives on any of its roads.
fn stand_clear(engine: &World, own: u16, other: u16) {
    let routes = engine.vehicle_routes.as_ref().unwrap();
    for road in routes.of(other) {
        let drive = engine.plan_road(other, road).unwrap().1;
        for (_, bot) in starters(engine).iter().filter(|(apc, _)| *apc == own) {
            let at = here(engine, *bot);
            for n in 0..60 {
                let body = drive.outline(drive.along() + f64::from(n) / 2.);
                let off = gap(&body, [at.x.into(), at.z.into()]);
                assert!(off >= 0.5, "{bot} of {own} on {}: {off}", road.name);
            }
        }
    }
}

#[test]
fn nobody_stands_where_an_apc_goes_by_another_road_than_its_main_one() {
    // The second one's main road is straight, the other comes over.
    let mut engine = two_apcs(8., 0.);
    let both = [road_of_second(0, 8., 0.), road_of_second(1, 8., 1.6)];
    roads(
        &mut engine,
        [vec![to_line(0, LINE_END)], both.to_vec()].concat(),
    );
    place_all(&mut engine);
    assert_eq!(starters(&engine).len(), 8);
    stand_clear(&engine, OURS, 20);
}

#[test]
fn in_interdiction_only_the_roads_to_the_squads_post_count() {
    let places = |other: u16| {
        let mut engine = two_apcs_in(false, 8., 0.);
        let to = |vehicle: u16| straight(vehicle, 0, json!({"objective":POST}), LINE_END);
        let mut its = to(20);
        its["points"] = road_of_second(0, 8., 0.)["points"].clone();
        let mut comes_over = straight(20, 1, json!({"objective":other}), LINE_END);
        comes_over["points"] = road_of_second(0, 8., 1.6)["points"].clone();
        roads(&mut engine, vec![to(OURS), its, comes_over]);
        place_all(&mut engine);
        let started = starters(&engine);
        assert_eq!(started.len(), 8);
        let ours = started.iter().filter(|(own, _)| *own == OURS);
        let far_side = ours.filter(|(_, bot)| here(&engine, *bot).z > LINE_Z);
        far_side.count()
    };
    // It comes past close to them only on the way to another post, or to theirs.
    assert_eq!((places(BESIDE_ROAD), places(POST)), (2, 0));
}

#[test]
fn nobody_stands_where_an_apc_goes_once_the_one_ahead_has_a_crew() {
    // Until then it has no open road, and no goal.
    let mut engine = two_apcs(9., 0.);
    let level = turned([0., 1., 0.], 90.);
    // Its road passes the other one's hull by 1.2 m to the side.
    let z = LINE_Z + 1.2;
    bring(&mut engine, 20, [START - 9., 3., z], level);
    let mut behind = straight(20, 0, json!({"objective":POST}), LINE_END);
    behind["points"] = points(START - 9., LINE_END, z);
    roads(&mut engine, vec![to_line(0, LINE_END), behind]);
    now_are(&mut engine, &[(BUNKER, Completed)]);
    assert_eq!(engine.apc_goal(20), None);
    place_all(&mut engine);
    assert_eq!(summaries(&engine)[0]["placed"], 2);
    stand_clear(&engine, OURS, 20);
}

#[test]
fn nobody_stands_where_an_apc_goes_back() {
    // The second one stands at the end of its road to the bunker line, which
    // passes close to the other APC. The one it wants parts from it behind that.
    let mut engine = two_apcs(0., 0.);
    let z = LINE_Z + 4.6;
    let level = turned([0., 1., 0.], 90.);
    bring(&mut engine, 20, [START + 24., 3., z], level);
    let mut line = road_of_second(0, 0., 0.);
    line["points"] = points(START - 30., START + 27., z);
    let mut wanted = straight(20, 0, json!({"objective":POST}), LINE_END);
    wanted["points"] = json!(
        (0..=50)
            .map(|n| {
                let x = START - 30. + 3. * n as f32;
                [x, FLOOR, z + (x - START + 12.).clamp(0., 18.)]
            })
            .collect::<Vec<_>>()
    );
    roads(&mut engine, vec![to_line(0, LINE_END), line, wanted]);
    now_are(&mut engine, &[(BUNKER, Completed)]);
    place_all(&mut engine);
    let goes = engine.apc_goal(20).unwrap();
    assert_eq!(goes, vehicle_routes::Goal::Objective(POST));
    let ours: Vec<_> = starters(&engine);
    let ours: Vec<_> = ours.iter().filter(|(own, _)| *own == OURS).collect();
    assert_eq!(ours.len(), 4);
    for (_, bot) in ours {
        // Its hull is 1.5 m to each side of the line.
        let at = here(&engine, *bot);
        assert!((at.z - z).abs() >= 1.5 + 0.5, "{at:?}");
    }
}

#[test]
fn nobody_starts_at_an_apc_that_can_be_laid_on_no_road() {
    // The road passes far above it.
    let engine = placed_with(|engine| {
        let mut road = to_line(0, LINE_END);
        for point in road["points"].as_array_mut().unwrap() {
            point[1] = json!(FLOOR + 8.);
        }
        roads(engine, vec![road]);
    });
    everybody_starts_normally(&engine, Some("vehicle_too_far_from_route"));
}

#[test]
fn an_apc_with_no_seat_left_waits_for_nobody() {
    let mut engine = opening(true, &PLACES);
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    for vehicle in vehicles.creations_mut() {
        vehicle.maximum_occupancy = Some(3);
    }
    block(&mut engine, 4);
    place_all(&mut engine);
    assert_eq!(starters(&engine).len(), 3);
    // More of the squad may come in for 5 s, but it has no room for them.
    assert!(summaries(&engine).is_empty());
    let now = live(&mut engine, FIRST_MS, 50, has(3));
    live(&mut engine, now, 500, drives(OURS));
}

#[test]
fn a_starter_who_loses_the_seat_to_somebody_else_is_let_go() {
    let mut engine = opening(true, &PLACES);
    let vehicles = engine.ground_vehicles.as_mut().unwrap();
    for vehicle in vehicles.creations_mut() {
        vehicle.maximum_occupancy = Some(3);
    }
    let all = block(&mut engine, 3);
    place_all(&mut engine);
    let first: Vec<_> = starters(&engine).into_iter().map(|(_, bot)| bot).collect();
    assert_eq!(first.len(), 3);
    // Before they get in somebody of another squad does, and then more come in.
    sit_in_the_back(&mut engine);
    engine.bot_registry.config.as_mut().unwrap().slots = all;
    engine.tick_bots(at(FIRST_MS), 1).unwrap();
    assert!(members(&engine, SQUAD).len() > 3);
    assert_eq!(starters(&engine).len(), 3);
    let released = events(&engine, "released");
    assert_eq!(released.len(), 1);
    assert_eq!(released[0]["object_index"], first[2]);
    let duty = |bot: &u16| engine.bot_registry.bots[bot].on_crew_duty();
    assert_eq!(first.iter().filter(|bot| duty(bot)).count(), 2);
}

/// Leave the attackers `places` to start at; all are given back.
fn block(engine: &mut World, places: usize) -> Vec<bot_registry::BotSlot> {
    let slots = &mut engine.bot_registry.config.as_mut().unwrap().slots;
    let all = slots.clone();
    slots.truncate(THEIR_PLACES + places);
    all
}

#[test]
fn an_apc_waits_for_those_of_its_squad_who_come_in_a_little_later() {
    let mut engine = opening(true, &PLACES);
    let all = block(&mut engine, 3);
    place_all(&mut engine);
    assert_eq!(starters(&engine).len(), 3);
    assert!(summaries(&engine).is_empty());
    let now = live(&mut engine, FIRST_MS, 50, has(3));
    run_all(&mut engine, now, now + 2000, |engine| {
        assert!(!drives(OURS)(engine));
    });
    engine.bot_registry.config.as_mut().unwrap().slots = all.clone();
    let now = live(&mut engine, now + 2000, 100, has(6));
    assert_eq!(starters(&engine).len(), 6);
    live(&mut engine, now, 500, drives(OURS));
    // Five seconds after the first it is over: the three drive off, and those
    // who come later start as ever.
    let mut engine = opening(true, &PLACES);
    block(&mut engine, 3);
    place_all(&mut engine);
    let now = live(&mut engine, FIRST_MS, 5500, drives(OURS));
    assert!(now >= FIRST_MS + 5000, "{now}");
    engine.bot_registry.config.as_mut().unwrap().slots = all;
    live(&mut engine, now, 100, |engine| {
        members(engine, SQUAD).len() == 6
    });
    assert_eq!(starters(&engine).len(), 3);
    assert_eq!(summaries(&engine).len(), 1);
}

fn run_all(engine: &mut World, from: u64, to: u64, look: impl Fn(&World)) {
    for ms in (from..to).step_by(50) {
        live(engine, ms, 50, |_| true);
        look(engine);
    }
}

#[test]
fn the_first_bots_wait_until_the_match_has_started() {
    let mut engine = opening(false, &PLACES);
    engine.match_started = false;
    live(&mut engine, FIRST_MS - 50, 50, |_| true);
    run_all(&mut engine, FIRST_MS, FIRST_MS + 1000, |engine| {
        assert!(engine.bot_registry.bots.is_empty());
    });
    engine.match_started = true;
    live(&mut engine, FIRST_MS + 1000, 50, |_| true);
    assert_eq!(starters(&engine).len(), 6);
    // Switched off nobody waits.
    let mut engine = opening(false, &PLACES);
    set(&mut engine, "apcs", Some("0"));
    engine.match_started = false;
    place_all(&mut engine);
    assert!(!engine.bot_registry.bots.is_empty());
}

#[test]
fn a_start_that_cannot_be_recorded_moves_nobody() {
    let mut engine = opening(true, &PLACES);
    place_all(&mut engine);
    let log = engine.writer.clone();
    let first = log.windows(8).position(|text| text == b"\"starts\"");
    let row = log[..first.expect("a record")]
        .iter()
        .rposition(|&c| c == b'\n');
    let full = engine.written - (log.len() - row.unwrap() - 1) as u64;
    let mut engine = opening(true, &PLACES);
    engine.max_log = full;
    engine.active.as_mut().unwrap().last_event = at(FIRST_MS);
    step(&mut engine, FIRST_MS);
    let refused = engine.tick_bots(at(FIRST_MS), 1);
    assert_eq!(refused.err(), Some("log_limit_reached"));
    for bot in attackers(&engine) {
        assert!(starts_normally(&engine, bot));
        assert!(!engine.bot_registry.bots[&bot].on_crew_duty());
    }
}
