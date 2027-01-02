//! SYNTHETIC people in the way of a vehicle a bot drives.
use super::*;
use crate::{
    actor_collision::Bounds,
    character_seats::tests::{add_bot, sit},
    ground_seats::PassengerSeat,
    spawn_progression::tests::ground_vehicle_runtime::domination_ground_driver::vehicle_collision::{
        actor, last_event, report, scene,
    },
};

const APC: u16 = 0;
const APC_ID: u32 = 0x0100_0000;
/// The enemy player of the scene, and Characters this file adds.
const ENEMY: u16 = 1;
const MATE: u16 = 0;
const BOT: u16 = 40;
const NOW: Duration = Duration::from_millis(950);
/// Half the width and half the length of the outlines used here.
const HALF: [f64; 2] = [1.5, 4.0];
const FLOOR: f64 = 3.0;
const HEIGHT: f64 = 2.5;

/// The scene of the players' reports with a bot at the wheel: APC 0 of side 0
/// last went 10 m/s along +x, an enemy player with this much health is on
/// foot, and so is the player who drove it. Both are far away.
fn fixture(health: u16) -> (Engine<Vec<u8>>, Crew) {
    let mut engine = scene(2, health);
    actor(&mut engine, MATE).ground_seat = None;
    let squad = engine.active.as_ref().unwrap().squad_catalog.squad_index();
    let bot = add_bot(&mut engine, squad, 1);
    sit(&mut engine, bot, seat(APC, 0));
    engine.bot_registry.config = bot_registry::identity_tests::populated_engine("Synthetic Rules")
        .bot_registry
        .config;
    engine.bot_registry.config.as_mut().unwrap().map_name = engine.map_name().to_owned();
    for player in [MATE, ENEMY] {
        let player = actor(&mut engine, player);
        player.pending_notifications.clear();
        player.pending_shared.clear();
        // Its client has every vehicle, so shared updates flow.
        player.ground_vehicle_batch = usize::MAX;
    }
    // Out of the way of everything the tests place.
    place(&mut engine, MATE, [500., FLOOR, 500.]);
    place(&mut engine, ENEMY, [500., FLOOR, 500.]);
    assert_eq!(engine.ground_driver_owner(APC), Some(bot));
    let generation = bot_seats::living(&engine.bot_registry.bots[&bot]).unwrap();
    (engine, Crew { bot, generation })
}

fn seat(vehicle_index: u16, seat: u8) -> SeatIdentity {
    SeatIdentity::Ground(PassengerSeat {
        vehicle_index,
        seat,
    })
}

/// A living bot with 100 HP on foot.
fn walker(engine: &mut Engine<Vec<u8>>, driver: Crew, index: u16, squad: u16, at: [f64; 3]) {
    let mut bot = engine.bot_registry.bots[&driver.bot].clone();
    bot.seat = None;
    bot.target.object_index = index;
    bot.target.squad = replication::SquadAddress::from_index(squad).unwrap();
    bot.target.loadout = actor(engine, ENEMY).equipped_loadout().unwrap();
    bot.health = 400;
    bot.damage.health_quarter_points = 400;
    let runtime = bot.target.runtime.as_mut().unwrap();
    runtime.physics_motion = None;
    runtime.position = position(at);
    engine.bot_registry.bots.insert(index, bot);
}

fn position(at: [f64; 3]) -> replication::CharacterPosition {
    let [x, y, z] = at.map(|v| v as f32);
    replication::CharacterPosition { x, y, z }
}

fn place(engine: &mut Engine<Vec<u8>>, player: u16, at: [f64; 3]) {
    actor(engine, player).tracking.server_position(
        position(at),
        player_tracking::PositionOrigin::ServerSpawn,
        900,
    );
}

/// Front left, front right, rear right, rear left.
fn outline([x, z]: [f64; 2], degrees: f64) -> Outline {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [w, l] = HALF;
    [[l, w], [l, -w], [-l, -w], [-l, w]]
        .map(|[along, left]| [x + along * cos - left * sin, z + along * sin + left * cos])
}

fn hit(driver: Crew, victim: u16, speed_mps: f32) -> RunOver {
    RunOver {
        vehicle: APC,
        driver,
        victim,
        speed_mps,
    }
}

fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["op"] == op)
        .collect()
}

/// Everything a hit can change.
fn condition(engine: &Engine<Vec<u8>>) -> Vec<String> {
    let players = engine.active.iter().chain(engine.peers.values()).map(|a| {
        format!(
            "{} {:?} {:?} {:?} {:?} {}",
            a.reservation.id,
            a.life,
            a.last_damage,
            a.reward_statistics,
            a.pending_shared,
            a.pending_notifications.len(),
        )
    });
    let bots = engine.bot_registry.bots.iter().map(|(id, b)| {
        format!(
            "{id} {} {:?} {:?} {:?}",
            b.health, b.damage, b.firearm_kd, b.downed
        )
    });
    players.chain(bots).collect()
}

fn downing(engine: Engine<Vec<u8>>) -> Engine<Vec<u8>> {
    engine
        .with_incapacitation_rules(incapacitation::Rules {
            schema_version: 1,
            incapacitated_damage_threshold_hp: 150.0,
            incapacitated_duration_seconds: 30.0,
            excluded_character_states: vec![],
            provenance: None,
        })
        .unwrap()
}

fn application(player: &Active) -> Vec<Vec<u8>> {
    let mut wires = Vec::new();
    for publication in &player.pending_notifications {
        if let match_flow::Publication::Application(wire) = publication {
            wires.push(wire.clone());
        }
    }
    wires
}

/// Who killed whom with which vehicle, as a client reads message `0x01ff`.
fn death_notice(wire: &[u8]) -> Option<(u16, u16, u8, u32)> {
    let word = |at: usize| u16::from_be_bytes([wire[at], wire[at + 1]]);
    (wire.len() > 11 && word(0) == 0x01ff).then(|| {
        let object = u32::from_be_bytes(wire[7..11].try_into().unwrap());
        (word(2), word(4), wire[6], object)
    })
}

#[test]
fn it_finds_people_in_the_swept_area_and_nobody_beside_above_or_seated() {
    let (mut engine, driver) = fixture(400);
    let (from, to) = (outline([100., 100.], 0.), outline([110., 100.], 0.));
    let mut add = |index, squad, at| walker(&mut engine, driver, index, squad, at);
    add(BOT, 16, [107., FLOOR, 100.]); // 3 m ahead of the front
    add(BOT + 1, 0, [103., FLOOR, 100.]); // a teammate already touched
    add(BOT + 2, 16, [105., FLOOR, 100. + HALF[0] + 0.4 + 0.1]); // just beside
    add(BOT + 3, 16, [105., FLOOR, 100. + HALF[0] + 0.4 - 0.1]); // a shoulder in
    add(BOT + 4, 16, [105., FLOOR + HEIGHT + 0.5, 100.]); // on a bridge above
    add(BOT + 5, 16, [105., FLOOR - 2.1, 100.]); // under the bridge it is on
    add(BOT + 6, 16, [105., FLOOR + HEIGHT, 100.]); // standing on its roof
    add(BOT + 7, 16, [105., FLOOR, 100.]); // seated in a turret
    add(BOT + 8, 16, [105., FLOOR, 100.]); // dead
    add(BOT + 9, 16, [106., FLOOR, 100.]); // downed
    add(BOT + 10, 16, [114.5, FLOOR, 100.]); // beyond the end
    add(BOT + 11, 16, [95.5, FLOOR, 100.]); // just behind the rear
    let bunker = SeatIdentity::Bunker {
        index: Some(5),
        seat: 0,
    };
    sit(&mut engine, BOT + 7, bunker);
    let state = incapacitation::Downed {
        deadline: Duration::from_secs(30),
        accumulated_damage_hp: 0.,
    };
    let bots = &mut engine.bot_registry.bots;
    bots.get_mut(&(BOT + 8)).unwrap().health = 0;
    let downed = bots.get_mut(&(BOT + 9)).unwrap();
    downed.health = 0;
    downed.downed = Some(bot_incapacitation::BotDowned::new(state, NOW, None, &None));
    // A player on foot counts, and one in a passenger seat does not.
    place(&mut engine, ENEMY, [108., FLOOR, 101.]);

    let found = engine.people_in_the_way(APC, from, to, FLOOR, HEIGHT);
    let who: Vec<_> = found.iter().map(|p| (p.character, p.teammate)).collect();
    assert_eq!(
        who,
        [
            (BOT + 1, true),
            (BOT + 3, false),
            (BOT + 9, false),
            (BOT, false),
            (ENEMY, false)
        ]
    );
    let ahead = |index: u16| found.iter().find(|p| p.character == index).unwrap().ahead_m;
    assert_eq!(ahead(BOT + 1), 0.);
    // Front at 104, body 0.4 m round.
    assert!((ahead(BOT) - 2.6).abs() < 0.01, "{}", ahead(BOT));
    assert!((ahead(ENEMY) - 3.6).abs() < 0.01, "{}", ahead(ENEMY));

    actor(&mut engine, ENEMY).ground_seat = Some(PassengerSeat {
        vehicle_index: APC,
        seat: 2,
    });
    let found = engine.people_in_the_way(APC, from, to, FLOOR, HEIGHT);
    assert!(found.iter().all(|p| p.character != ENEMY), "{found:?}");
    // The driver itself never is.
    assert!(found.iter().all(|p| p.character != driver.bot));
}

#[test]
fn a_bot_under_its_parachute_is_neither_in_the_way_nor_hurt_until_it_lands() {
    for (squad, on_the_ground) in [(16, Ok(true)), (0, Err("run_over_teammate"))] {
        let (mut engine, driver) = fixture(400);
        walker(&mut engine, driver, BOT, squad, [102., FLOOR, 100.]);
        let bot = engine.bot_registry.bots.get_mut(&BOT).unwrap();
        let runtime = bot.target.runtime.as_mut().unwrap();
        let motion = bot_physics::Motion::new([102., FLOOR, 100.]);
        let top = FLOOR as f32 + 40.;
        let descent = bot_parachute::Descent::plan(runtime.position, top, NOW, motion).unwrap();
        // Its body is kept at the landing spot from the start.
        runtime.physics_motion = Some(descent.airborne_motion());
        bot.descent = Some(descent);
        let before = condition(&engine);
        let here = outline([100., 100.], 0.);
        let find = |engine: &Engine<Vec<u8>>| {
            let found = engine.people_in_the_way(APC, here, here, FLOOR, HEIGHT);
            found.iter().map(|p| p.character).collect::<Vec<_>>()
        };
        let just_above = descent.lands - Duration::from_millis(1);
        for now in [NOW, just_above] {
            assert!(find(&engine).is_empty(), "squad {squad}");
            assert_eq!(engine.run_over(hit(driver, BOT, 9.), now, 1), Ok(false));
        }
        assert_eq!(condition(&engine), before);
        assert!(records(&engine, "bot_run_over").is_empty());

        engine
            .tick_bot_descent(BOT, descent.lands, &mut Vec::new(), &mut Vec::new())
            .unwrap();
        assert_eq!(find(&engine), [BOT]);
        assert_eq!(
            engine.run_over(hit(driver, BOT, 9.), descent.lands, 1),
            on_the_ground
        );
    }
}

#[test]
fn a_player_under_a_parachute_is_where_their_height_says() {
    let (mut engine, _) = fixture(400);
    let here = outline([100., 100.], 0.);
    // The drop zone's own height, then what the client reports on the way.
    for (above, expected) in [(40., 0), (HEIGHT + 0.5, 0), (0., 1)] {
        place(&mut engine, ENEMY, [102., FLOOR + above, 100.]);
        let found = engine.people_in_the_way(APC, here, here, FLOOR, HEIGHT);
        assert_eq!(found.len(), expected, "{above}");
    }
}

#[test]
fn a_slow_tick_passes_over_nobody() {
    let (mut engine, driver) = fixture(400);
    // 60 m at once: the body is 8 m long, so both outlines are far away.
    for (n, x) in (0..12).map(|n| (n, 105. + 4.3 * f64::from(n))) {
        walker(&mut engine, driver, BOT + n, 16, [x, FLOOR, 101.]);
    }
    let found = engine.people_in_the_way(
        APC,
        outline([100., 100.], 0.),
        outline([160., 100.], 0.),
        FLOOR,
        HEIGHT,
    );
    let who: Vec<_> = found.iter().map(|p| p.character).collect();
    assert_eq!(who, (BOT..BOT + 12).collect::<Vec<_>>());
    for (n, person) in (0..12).zip(&found) {
        let expected = (0.6 + 4.3 * f64::from(n)).max(0.);
        assert!((person.ahead_m - expected).abs() < 0.01, "{person:?}");
    }
}

#[test]
fn a_turning_vehicle_sweeps_with_its_corners_and_along_its_bend() {
    let (mut engine, driver) = fixture(400);
    let mut stand = |index, x, z| walker(&mut engine, driver, index, 16, [x, FLOOR, z]);
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    // Round on the spot: touched only on the way, and just out of reach.
    stand(BOT, 4.4 * diagonal, 4.4 * diagonal);
    stand(BOT + 1, 4.8 * diagonal, 4.8 * diagonal);
    // A quarter circle of 10 m radius round (200, 10): the middle of the
    // bend, and inside it, where a straight line would pass.
    stand(BOT + 2, 200. + 10. * diagonal, 10. - 10. * diagonal);
    stand(BOT + 3, 204., 6.);
    let find = |from, to| {
        let found = engine.people_in_the_way(APC, from, to, FLOOR, HEIGHT);
        found.iter().map(|p| p.character).collect::<Vec<_>>()
    };
    let (ahead, across) = (outline([0., 0.], 0.), outline([0., 0.], 90.));
    assert!(find(ahead, ahead).is_empty());
    assert!(find(across, across).is_empty());
    assert_eq!(find(ahead, across), [BOT]);
    assert_eq!(find(across, ahead), [BOT]);
    let bend = [outline([200., 0.], 0.), outline([210., 10.], 90.)];
    assert_eq!(find(bend[0], bend[1]), [BOT + 2]);
    // The short way round, across the half turn.
    let back = [outline([0., 0.], 170.), outline([0., 0.], -170.)];
    assert!(find(back[0], back[1]).is_empty());
}

#[test]
fn a_standing_vehicle_sweeps_its_own_outline() {
    let (mut engine, driver) = fixture(400);
    walker(&mut engine, driver, BOT, 0, [104.3, FLOOR, 100.]);
    walker(&mut engine, driver, BOT + 1, 0, [104.5, FLOOR, 100.]);
    let here = outline([100., 100.], 0.);
    let found = engine.people_in_the_way(APC, here, here, FLOOR, HEIGHT);
    let touched = InTheWay {
        character: BOT,
        teammate: true,
        feet: [f64::from(104.3_f32), 100.],
        ahead_m: 0.,
    };
    assert_eq!(found, [touched]);
}

#[test]
fn within_a_tick_everyone_is_looked_up_once_and_afterwards_afresh() {
    let (mut engine, driver) = fixture(400);
    walker(&mut engine, driver, BOT, 16, [100., FLOOR, 100.]);
    let here = outline([100., 100.], 0.);
    let count = |engine: &Engine<Vec<u8>>| {
        engine
            .people_in_the_way(APC, here, here, FLOOR, HEIGHT)
            .len()
    };
    engine.vehicle_contacts.begin_tick();
    assert_eq!(count(&engine), 1);
    engine.bot_registry.bots.remove(&BOT);
    assert_eq!(count(&engine), 1, "the same tick asks the same list");
    engine.vehicle_contacts.end_tick();
    assert_eq!(count(&engine), 0);
    engine.vehicle_contacts.begin_tick();
    assert_eq!(count(&engine), 0, "the next tick has its own");
    // The world tick leaves nothing behind.
    engine.enable_world_ticks();
    let response = engine.tick_world(Duration::from_millis(1000), 1, "synthetic-tick".into());
    assert!(response.ok, "{:?}", response.error);
    assert!(engine.vehicle_contacts.people.is_none());
}

#[test]
fn the_grid_names_only_bodies_near_the_area() {
    let mut grid = ActorGrid::default();
    let body = bot_physics::Body::default();
    for n in 0..200u16 {
        let at = [f64::from(n) * 3., 0., 0.];
        grid.insert_body(n, at, body).unwrap();
    }
    let area = |x: [f64; 2], y: f64| Bounds {
        min: [x[0], y, -1.],
        max: [x[1], y + 1., 1.],
    };
    assert_eq!(grid.near(area([29., 34.], 0.)), [10, 11]);
    assert_eq!(grid.near(area([29., 34.], 5.)), [0u16; 0]);
    // Wider than a query's cells: still everyone in it, and nobody else.
    assert_eq!(grid.near(area([-1., 595.], 0.)).len(), 199);
}

#[test]
fn an_enemy_player_hit_at_9_mps_dies_and_the_bot_is_named_and_credited() {
    let (mut engine, driver) = fixture(400);
    assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(true));
    let victim = actor(&mut engine, ENEMY);
    assert!(matches!(
        victim.life,
        CharacterLife::AwaitingRespawn { generation: 1 }
    ));
    let driver_id = 0x0380_0000 | u32::from(driver.bot);
    assert_eq!(victim.last_damage.last_attacker, driver_id);
    assert_eq!(victim.last_damage.last_source_object, APC_ID);
    assert_eq!(victim.last_damage.last_location_and_type, 0x50);
    assert_eq!(victim.reward_statistics.get(&12), Some(&1), "one death");
    assert_eq!(victim.reward_statistics.get(&13), None, "no suicide");
    let kills = engine.bot_registry.bots[&driver.bot].firearm_kd;
    assert_eq!((kills.kills, kills.deaths), (1, 0));
    // No player is credited.
    assert!(engine.pending_reward_batch().is_empty());
    let mate = &actor(&mut engine, MATE).reward_statistics;
    assert!(mate.is_empty(), "{mate:?}");

    let record = &records(&engine, "bot_run_over")[0];
    assert_eq!(record["driver"], driver.bot);
    assert_eq!(record["target_id"], 0x0380_0000 | u32::from(ENEMY));
    assert_eq!(record["raw_damage_hp"], 100.0);
    assert_eq!(record["killed"], true);

    // Each client: the damage, then who did it, then the new death count.
    for player in [MATE, ENEMY] {
        let player = actor(&mut engine, player);
        assert_eq!(player.pending_shared.len(), 1);
        let wires = application(player);
        assert_eq!(wires.len(), 2);
        assert_eq!(
            death_notice(&wires[0]),
            Some((driver.bot, ENEMY, 3, APC_ID))
        );
        assert_eq!(wires[1][..4], [2, 4, 0, ENEMY as u8]);
    }
    let sent = engine.drain_shared(Vec::new(), 1).unwrap();
    for player in [MATE, ENEMY] {
        let wires: Vec<_> = sent
            .iter()
            .filter(|m| m.player_id == player)
            .map(|m| protocol::decode_hex(&m.payload_hex))
            .collect();
        let notice = wires.iter().position(|w| death_notice(w).is_some());
        assert!(notice.is_some_and(|at| at > 0), "{wires:?}");
        assert_eq!(wires.len(), 3, "{wires:?}");
    }
}

#[test]
fn an_enemy_bot_is_hurt_by_the_same_sum_as_a_player_report_gives() {
    // 10 m/s, as the relays of the scene say, against a bot of 100 HP.
    let (mut engine, driver) = fixture(400);
    walker(&mut engine, driver, BOT, 16, [102., FLOOR, 100.]);
    // The driver's bot as the donor of a player's scene without it.
    let victim = engine.bot_registry.bots[&BOT].clone();
    let mut reported = scene(2, 400);
    reported.bot_registry.config = engine.bot_registry.config.clone();
    reported.bot_registry.bots.insert(BOT, victim);
    let target = 0x0380_0000 | u32::from(BOT);
    report(&mut reported, 1, APC_ID, target, 950);
    let decoded = last_event(&reported)["decoded"].clone();

    // The clients that know this bot see it hit; the others get it dead later.
    let mate = actor(&mut engine, MATE).reservation.id.clone();
    engine.bot_registry.known_for_test(&mate).insert(BOT);
    assert_eq!(engine.run_over(hit(driver, BOT, 10.), NOW, 1), Ok(true));
    assert_eq!(actor(&mut engine, MATE).pending_shared.len(), 1);
    assert!(actor(&mut engine, ENEMY).pending_shared.is_empty());
    let record = &records(&engine, "bot_run_over")[0];
    for field in [
        "closing_speed_mps",
        "vehicle_velocity",
        "target_velocity",
        "raw_damage_hp",
        "damage_calculation",
    ] {
        assert!(!decoded[field].is_null() || field == "target_velocity");
        assert_eq!(record[field], decoded[field], "{field}");
    }
    assert_eq!(
        record["applied_damage"]["amount_hp"],
        decoded["applied_damage"]["amount_hp"]
    );
    let (by_bot, by_player) = (
        &engine.bot_registry.bots[&BOT],
        &reported.bot_registry.bots[&BOT],
    );
    assert_eq!(by_bot.health, by_player.health);
    assert_eq!(by_bot.damage.last_source_object, APC_ID);
    assert_eq!(
        by_bot.damage.last_attacker,
        0x0380_0000 | u32::from(driver.bot)
    );
    assert_eq!(by_bot.firearm_kd.deaths, 1);
    assert_eq!(engine.bot_registry.bots[&driver.bot].firearm_kd.kills, 1);
    // The player's squad and the bot's own are told.
    let notices = application(actor(&mut engine, MATE));
    assert_eq!(
        death_notice(&notices[0]),
        Some((driver.bot, BOT, 3, APC_ID))
    );
}

#[test]
fn a_runner_counts_with_their_speed_along_the_vehicles_way() {
    for (step, expected) in [(-0.2, 11.), (0.2, 7.)] {
        let (mut engine, driver) = fixture(2000);
        let victim = actor(&mut engine, ENEMY);
        for (x, at) in [(110., 850), (110. + step, 950)] {
            victim.tracking.accept_client(
                position([x, FLOOR, 100.]),
                victim.tracking.accepted_position_sequence + 1,
                at,
            );
        }
        assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(true));
        let speed = &records(&engine, "bot_run_over")[0]["closing_speed_mps"];
        let speed = speed.as_f64().unwrap();
        assert!((speed - expected).abs() < 1e-3, "{speed} {expected}");
    }
}

#[test]
fn a_runner_counts_as_standing_when_the_vehicles_way_is_unknown() {
    let (mut engine, driver) = fixture(2000);
    // The vehicle's last positions are too old by now, the runner's are not.
    let victim = actor(&mut engine, ENEMY);
    for (x, at) in [(110., 3900), (109.8, 4000)] {
        victim.tracking.accept_client(
            position([x, FLOOR, 100.]),
            victim.tracking.accepted_position_sequence + 1,
            at,
        );
    }
    let now = Duration::from_millis(4000);
    assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), now, 1), Ok(true));
    let record = &records(&engine, "bot_run_over")[0];
    assert!(!record["target_velocity"].is_null());
    assert_eq!(record["closing_speed_mps"], 9.0);
}

#[test]
fn a_teammate_is_never_hurt_at_any_speed_or_friendly_fire_setting() {
    for multiplier in [None, Some(0.), Some(0.5), Some(1.)] {
        let (mut engine, driver) = fixture(400);
        engine.character_damage_rules = multiplier.map(|multiplier| {
            character_damage_rules::Rules::from_json(
                &json!({"schema_version":1,"application_id":20231,"map_name":"synthetic",
                    "game_type":0,"friendly_fire_multiplier":multiplier,
                    "provenance":{"spawn_catalog_sha256":"a".repeat(64),"source":"synthetic"}})
                .to_string(),
            )
            .unwrap()
        });
        // Another squad of the same side.
        walker(&mut engine, driver, BOT, 1, [102., FLOOR, 100.]);
        let before = condition(&engine);
        for speed in [0., 1., 9., 40., f32::NAN] {
            for victim in [MATE, BOT] {
                assert_eq!(
                    engine.run_over(hit(driver, victim, speed), NOW, 1),
                    Err("run_over_teammate"),
                    "{multiplier:?} {speed} {victim}"
                );
            }
        }
        assert_eq!(condition(&engine), before);
    }
}

#[test]
fn below_the_minimum_speed_and_just_after_getting_out_nothing_happens() {
    let (mut engine, driver) = fixture(400);
    let before = condition(&engine);
    for speed in [-9., 0., 1., 4., f32::NAN, f32::INFINITY] {
        assert_eq!(
            engine.run_over(hit(driver, ENEMY, speed), NOW, 1),
            Ok(false),
            "{speed}"
        );
    }
    let out = Duration::from_millis(900);
    actor(&mut engine, ENEMY).ground_exit = Some((APC, out));
    let at = |ms| Duration::from_millis(ms);
    assert_eq!(
        engine.run_over(hit(driver, ENEMY, 9.), at(2399), 1),
        Ok(false)
    );
    assert_eq!(condition(&engine), before);
    assert!(records(&engine, "bot_run_over").is_empty());
    // The synthetic grace is 1.5 s, and only for the vehicle they left.
    assert_eq!(
        engine.run_over(hit(driver, ENEMY, 9.), at(2400), 1),
        Ok(true)
    );
    let (mut engine, driver) = fixture(400);
    actor(&mut engine, ENEMY).ground_exit = Some((APC + 1, out));
    assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(true));
}

#[test]
fn a_contact_too_slow_to_hurt_looks_at_nobody_else() {
    let (mut engine, driver) = fixture(400);
    walker(&mut engine, driver, BOT, 16, [102., FLOOR, 100.]);
    // Listing every bot stops at this one, which has no body.
    walker(&mut engine, driver, BOT + 1, 16, [300., FLOOR, 300.]);
    let other = engine.bot_registry.bots.get_mut(&(BOT + 1)).unwrap();
    other.target.runtime = None;
    let before = condition(&engine);
    // The synthetic minimum is 4 m/s.
    for speed in [0.5, 4.] {
        for victim in [BOT, ENEMY] {
            let slow = engine.run_over(hit(driver, victim, speed), NOW, 1);
            assert_eq!(slow, Ok(false), "{speed} {victim}");
        }
    }
    assert_eq!(condition(&engine), before);
}

#[test]
fn a_slow_vehicle_hurts_whoever_runs_into_it_fast_enough() {
    // 3 m/s each, towards each other: 6 m/s, above the minimum of 4.
    let (mut engine, driver) = fixture(400);
    let victim = actor(&mut engine, ENEMY);
    for (x, at) in [(110., 850), (109.7, 950)] {
        victim.tracking.accept_client(
            position([x, FLOOR, 100.]),
            victim.tracking.accepted_position_sequence + 1,
            at,
        );
    }
    assert_eq!(engine.run_over(hit(driver, ENEMY, 3.), NOW, 1), Ok(true));
}

#[test]
fn a_third_faction_is_an_enemy_too() {
    let (mut engine, driver) = fixture(400);
    walker(&mut engine, driver, BOT, 16, [102., FLOOR, 100.]);
    let bot = engine.bot_registry.bots.get_mut(&BOT).unwrap();
    bot.target.squad =
        replication::SquadAddress::new_for_teams(teams::TeamCount::THREE, 2, 0, 0).unwrap();
    let here = outline([100., 100.], 0.);
    let found = engine.people_in_the_way(APC, here, here, FLOOR, HEIGHT);
    let who: Vec<_> = found.iter().map(|p| (p.character, p.teammate)).collect();
    assert_eq!(who, [(BOT, false)]);
    assert_eq!(engine.run_over(hit(driver, BOT, 9.), NOW, 1), Ok(true));
    assert_eq!(engine.bot_registry.bots[&BOT].health, 0);
    assert_eq!(engine.bot_registry.bots[&BOT].firearm_kd.deaths, 1);
    assert_eq!(engine.bot_registry.bots[&driver.bot].firearm_kd.kills, 1);
}

#[test]
fn whoever_walks_into_a_standing_vehicle_is_not_hurt() {
    let (mut engine, driver) = fixture(400);
    let victim = actor(&mut engine, ENEMY);
    for (x, at) in [(110., 850), (109.3, 950)] {
        victim.tracking.accept_client(
            position([x, FLOOR, 100.]),
            victim.tracking.accepted_position_sequence + 1,
            at,
        );
    }
    assert_eq!(engine.run_over(hit(driver, ENEMY, 0.), NOW, 1), Ok(false));
}

#[test]
fn a_downed_enemy_is_finished_off_as_a_player_driver_would() {
    let (engine, driver) = fixture(400);
    let mut engine = downing(engine);
    walker(&mut engine, driver, BOT, 16, [102., FLOOR, 100.]);
    let at = |ms| Duration::from_millis(ms);
    // 100 HP is below the threshold of 150 HP: down, not dead.
    for victim in [ENEMY, BOT] {
        assert_eq!(engine.run_over(hit(driver, victim, 9.), NOW, 1), Ok(true));
    }
    assert!(matches!(
        actor(&mut engine, ENEMY).life,
        CharacterLife::Incapacitated { generation: 1, .. }
    ));
    assert!(engine.bot_registry.bots[&BOT].downed.is_some());
    let kills = |engine: &Engine<Vec<u8>>| engine.bot_registry.bots[&driver.bot].firearm_kd.kills;
    assert_eq!(kills(&engine), 2, "the kill is the down");
    let notices = |engine: &mut Engine<Vec<u8>>| {
        let wires = application(actor(engine, MATE));
        wires.iter().filter_map(|w| death_notice(w)).count()
    };
    assert_eq!(notices(&mut engine), 2);

    for victim in [ENEMY, BOT] {
        assert_eq!(
            engine.run_over(hit(driver, victim, 9.), at(2000), 1),
            Ok(true)
        );
        assert_eq!(
            engine.run_over(hit(driver, victim, 9.), at(3000), 1),
            Ok(true)
        );
    }
    assert!(matches!(
        actor(&mut engine, ENEMY).life,
        CharacterLife::AwaitingRespawn { generation: 1 }
    ));
    assert_eq!(engine.bot_registry.bots[&BOT].health, 0);
    assert!(engine.bot_registry.bots[&BOT].downed.is_none());
    assert_eq!(kills(&engine), 2, "no second kill");
    assert_eq!(engine.bot_registry.bots[&BOT].firearm_kd.deaths, 1);
    let stats = &actor(&mut engine, ENEMY).reward_statistics;
    assert_eq!(stats.get(&12), Some(&1), "no second death");
    assert_eq!(notices(&mut engine), 2, "no second notice");
}

#[test]
fn one_contact_hurts_once() {
    // 500 HP, so the first hit of 100 HP leaves them standing.
    let (mut engine, driver) = fixture(2000);
    let second = Crew {
        bot: BOT + 1,
        ..driver
    };
    walker(&mut engine, driver, BOT + 1, 0, [0., FLOOR, 0.]);
    sit(&mut engine, BOT + 1, seat(APC + 1, 0));
    let at = |ms| Duration::from_millis(ms);
    let health = |engine: &mut Engine<Vec<u8>>| actor(engine, ENEMY).life.damage_health();
    assert_eq!(
        engine.run_over(hit(driver, ENEMY, 9.), at(950), 1),
        Ok(true)
    );
    assert_eq!(health(&mut engine), Some((1, 1600)));
    let before = condition(&engine);
    for ms in (950..1950).step_by(50) {
        assert_eq!(
            engine.run_over(hit(driver, ENEMY, 9.), at(ms), 1),
            Ok(false)
        );
        // A second vehicle in the same place adds nothing.
        let other = RunOver {
            vehicle: APC + 1,
            ..hit(second, ENEMY, 9.)
        };
        assert_eq!(engine.run_over(other, at(ms), 1), Ok(false));
    }
    assert_eq!(condition(&engine), before);
    assert_eq!(records(&engine, "bot_run_over").len(), 1);
    assert_eq!(
        engine.run_over(hit(driver, ENEMY, 9.), at(1950), 1),
        Ok(true)
    );
    assert_eq!(health(&mut engine), Some((1, 1200)));

    // A life that begins in the tick of the last one's death is left alone.
    let (mut engine, driver) = fixture(400);
    assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(true));
    assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(false));
    actor(&mut engine, ENEMY).life = CharacterLife::Alive {
        generation: 2,
        health_quarter_points: 400,
    };
    assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(false));
    assert!(actor(&mut engine, ENEMY).life.is_alive());
}

#[test]
fn a_failed_record_changes_nobody() {
    let (mut engine, driver) = fixture(400);
    walker(&mut engine, driver, BOT, 16, [102., FLOOR, 100.]);
    let before = condition(&engine);
    engine.failed = true;
    for victim in [ENEMY, BOT] {
        assert_eq!(
            engine.run_over(hit(driver, victim, 9.), NOW, 1),
            Err("recorder_unavailable")
        );
    }
    assert_eq!(condition(&engine), before);
    // Nor does it count as a hit.
    engine.failed = false;
    for victim in [ENEMY, BOT] {
        assert_eq!(engine.run_over(hit(driver, victim, 9.), NOW, 1), Ok(true));
    }
}

#[test]
fn a_driver_that_is_gone_and_a_match_that_is_over_are_no_errors() {
    type Change = fn(&mut Engine<Vec<u8>>, Crew);
    let changes: [(&str, Change); 10] = [
        ("dead", |e, d| {
            e.bot_registry.bots.get_mut(&d.bot).unwrap().health = 0;
        }),
        ("a new life", |e, d| {
            let bot = e.bot_registry.bots.get_mut(&d.bot).unwrap();
            bot.target.runtime.as_mut().unwrap().generation += 1;
        }),
        ("replaced by a player", |e, d| {
            e.retire_bot_for_human(d.bot, NOW, 1).unwrap();
        }),
        ("out", |e, d| {
            e.bot_registry.bots.get_mut(&d.bot).unwrap().seat = None;
        }),
        ("in the back", |e, d| sit(e, d.bot, seat(APC, 2))),
        ("at another wheel", |e, d| sit(e, d.bot, seat(APC + 1, 0))),
        ("the victim is seated", |e, _| {
            actor(e, ENEMY).ground_seat = Some(PassengerSeat {
                vehicle_index: APC + 9,
                seat: 2,
            });
        }),
        ("the victim is gone", |e, _| {
            let id = actor(e, ENEMY).reservation.id.clone();
            e.peers.remove(&id);
        }),
        ("the match is over", |e, _| {
            e.match_terminal = Some(match_flow::MatchTerminal {
                world_id: 1,
                match_id: "synthetic-match".into(),
                reason: "synthetic".into(),
                reservation_ids: Vec::new(),
            });
        }),
        ("the match has not begun", |e, _| e.match_started = false),
    ];
    // Nothing else in the scene stands in the way of a hit.
    let (mut engine, driver) = fixture(400);
    assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(true));
    for (name, change) in changes {
        let (mut engine, driver) = fixture(400);
        change(&mut engine, driver);
        let before = condition(&engine);
        assert_eq!(
            engine.run_over(hit(driver, ENEMY, 9.), NOW, 1),
            Ok(false),
            "{name}"
        );
        assert_eq!(condition(&engine), before, "{name}");
    }
}

#[test]
fn a_victim_that_cannot_be_resolved_is_on_record_and_stops_nothing() {
    let (mut engine, driver) = fixture(400);
    let victim = actor(&mut engine, ENEMY);
    victim.spawned_loadout.as_mut().unwrap().inventories[0].slots = Default::default();
    victim.current_inventory_handle = Some(replication::InventoryHandle {
        update_id: 9,
        inventory_index: 4,
    });
    victim.spawned_loadout = None;
    for _ in 0..3 {
        assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(false));
    }
    let refused = records(&engine, "bot_run_over_refused");
    assert_eq!(refused.len(), 1, "once a second");
    assert_eq!(refused[0]["reason"], "missing_target_loadout");
    assert!(actor(&mut engine, ENEMY).life.is_alive());
}

#[test]
fn without_collision_rules_it_says_so() {
    let (mut engine, driver) = fixture(400);
    engine.vehicle_collision_rules = None;
    for victim in [ENEMY, MATE] {
        assert_eq!(
            engine.run_over(hit(driver, victim, 9.), NOW, 1),
            Err("vehicle_collision_rules_missing")
        );
    }
}

#[test]
fn v212_assist_bot_driver_commits_only_with_the_impact() {
    for refuse in [false, true] {
        let (engine, driver) = fixture(400);
        let mut engine = engine
            .with_firearm_assist_rules(firearm_assists::Rules::synthetic_1793())
            .unwrap();
        engine.v212 = Some(protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            Default::default(),
        ));
        let mate = engine.active.as_ref().unwrap();
        let victim = engine
            .peers
            .values()
            .find(|a| a.reservation.player == ENEMY)
            .unwrap();
        let plan = firearm_assists::Plan::prepare(
            &engine,
            mate.reservation.world,
            Duration::from_millis(900),
            firearm_assists::Fighter::human(mate),
            firearm_assists::Fighter::human(victim),
            false,
        )
        .unwrap();
        plan.install(&mut engine).unwrap();
        if refuse {
            engine.max_log = engine.written;
            assert!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1).is_err());
            assert_eq!(actor(&mut engine, MATE).reward_statistics.get(&11), None);
        } else {
            assert_eq!(engine.run_over(hit(driver, ENEMY, 9.), NOW, 1), Ok(true));
            assert_eq!(
                actor(&mut engine, MATE).reward_statistics.get(&11),
                Some(&1)
            );
        }
    }
}

#[test]
fn v212_assist_human_driver_settles_the_previous_shooter() {
    let mut engine = scene(2, 40)
        .with_firearm_assist_rules(firearm_assists::Rules::synthetic_1793())
        .unwrap();
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        Default::default(),
    ));
    let mut shooter = crate::human_kill_reward_tests::fixture()
        .active
        .take()
        .unwrap();
    let driver = engine.active.as_ref().unwrap();
    let world = driver.reservation.world;
    shooter.reservation.world = world;
    shooter.squad_catalog = driver.squad_catalog.clone();
    shooter.reservation.player = 9;
    shooter.reservation.id = "synthetic-helper".into();
    engine.peers.insert(shooter.reservation.id.clone(), shooter);
    let victim = engine
        .peers
        .values()
        .find(|a| a.reservation.player == ENEMY)
        .unwrap();
    let plan = firearm_assists::Plan::prepare(
        &engine,
        world,
        Duration::from_millis(940),
        firearm_assists::Fighter::human(&engine.peers["synthetic-helper"]),
        firearm_assists::Fighter::human(victim),
        false,
    )
    .unwrap();
    plan.install(&mut engine).unwrap();
    report(&mut engine, 1, APC_ID, 0x0380_0001, 950);
    assert_eq!(
        engine.peers["synthetic-helper"].reward_statistics.get(&11),
        Some(&1)
    );
}
