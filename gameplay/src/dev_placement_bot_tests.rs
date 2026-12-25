//! `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE` bot holds, on the synthetic cover
//! arena: one armed human, one armed bot of the other team, generated walls.
//! Invented positions, timings and damage only.
use super::*;
use crate::bot_crews::{self, Duty, tests as crews};
use crate::bot_seats::tests as seats;
use crate::dev_placement::bot::in_front;
use crate::dev_placement::tests::{request_path, v212, write};
use crate::dev_placement::{Request, parse};

/// The cover fixture as a 2.12 world watching a fresh request file, with
/// the bot already known to the human (its snapshot queued at t = 0).
fn held_world(name: &str, at: [f64; 2]) -> (Engine<Vec<u8>>, u16, std::path::PathBuf) {
    let (mut engine, bot) = fixture(name, at, false);
    engine.v212 = v212();
    let path = request_path(name);
    let mut engine = engine.with_dev_placement_file(path.clone());
    tick(&mut engine, 0);
    engine.active.as_mut().unwrap().pending_shared.clear();
    (engine, bot, path)
}
/// One world tick in the order the world tick runs them.
fn step(engine: &mut Engine<Vec<u8>>, ms: u64) {
    engine
        .tick_dev_placement(Duration::from_millis(ms), ms / 1000)
        .unwrap();
    tick(engine, ms);
}
fn last(engine: &Engine<Vec<u8>>) -> Value {
    records(engine, "dev_placement").pop().unwrap()
}
fn ended(engine: &Engine<Vec<u8>>) -> Vec<Value> {
    records(engine, "dev_bot_hold_ended")
}
fn generation(engine: &Engine<Vec<u8>>, bot: u16) -> u32 {
    engine.bot_registry.bots[&bot]
        .target
        .runtime
        .unwrap()
        .generation
}
fn face_human(engine: &mut Engine<Vec<u8>>, x: f32, z: f32, packed_yaw: Option<u16>) {
    place_human(engine, x, z);
    engine.active.as_mut().unwrap().owner_fields.yaw = packed_yaw;
}
/// Bot positions queued for the human.
fn queued_bot_positions(engine: &Engine<Vec<u8>>, bot: u16) -> Vec<replication::CharacterPosition> {
    engine
        .active
        .as_ref()
        .unwrap()
        .pending_shared
        .iter()
        .filter_map(|wire| correction_ack::owner_position_packet(wire, bot, engine.wire_profile))
        .map(|(_, position)| position)
        .collect()
}
fn hit(engine: &mut Engine<Vec<u8>>, bot: u16, health: u16, ms: u64) {
    let damage = replication::CharacterDamage {
        last_location_and_type: 0x83,
        health_quarter_points: health,
        conditions: 0,
        last_attacker: 0x0380_0000,
        last_source_object: 0x0680_0002,
        last_user_data: 19,
    };
    let generation = generation(engine, bot);
    engine
        .apply_bot_damage(bot, generation, damage, Duration::from_millis(ms))
        .unwrap();
}

#[test]
fn bot_requests_parse_and_refuse_bad_combinations() {
    let one = parse(
        r#"{"id":"b1","bot":{"index":205,"hold_seconds":30},"in_front_of_player":{"player":0,"distance_m":5.5}}"#,
    )
    .unwrap();
    let request: &Request = one[0].as_ref().unwrap();
    let bot = request.bot.unwrap();
    assert_eq!((bot.index, bot.release), (205, false));
    assert_eq!(bot.hold(), Duration::from_secs(30));
    assert_eq!(request.in_front_of_player.unwrap().distance_m, 5.5);
    assert!(request.position.is_none());
    // No length means a minute; a hold in place needs no position.
    let plain = parse(r#"{"id":"b2","bot":{"index":7}}"#).unwrap();
    assert_eq!(
        plain[0].as_ref().unwrap().bot.unwrap().hold(),
        Duration::from_secs(60)
    );
    for (text, reason) in [
        (
            r#"{"id":"x","player":0,"bot":{"index":1}}"#,
            "bot_takes_no_other_target",
        ),
        (
            r#"{"id":"x","bot":{"index":1},"vehicle":{"mode":"empty","index":0}}"#,
            "bot_takes_no_other_target",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"release":true,"hold_seconds":5}}"#,
            "release_takes_nothing_else",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"release":true},"position":[1,2,3]}"#,
            "release_takes_nothing_else",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"hold_seconds":301}}"#,
            "invalid_hold_seconds",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"hold_seconds":0}}"#,
            "invalid_hold_seconds",
        ),
        (
            r#"{"id":"x","bot":{"index":1},"position":[1,2,3],"in_front_of_player":{"player":0,"distance_m":5}}"#,
            "position_or_in_front_of_player",
        ),
        (
            r#"{"id":"x","bot":{"index":1},"in_front_of_player":{"player":0,"distance_m":0.1}}"#,
            "invalid_distance",
        ),
        (
            r#"{"id":"x","player":0,"position":[1,2,3],"in_front_of_player":{"player":0,"distance_m":5}}"#,
            "in_front_of_player_needs_bot",
        ),
        (r#"{"id":"x","player":0}"#, "position_required"),
        (
            r#"{"id":"x","bot":{"index":1,"gun":5,"hold_seconds":5}}"#,
            "gun_takes_no_hold",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"gun":5},"position":[1,2,3]}"#,
            "gun_takes_no_position",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"gun":5},"in_front_of_player":{"player":0,"distance_m":5}}"#,
            "gun_takes_no_position",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"gun":5},"yaw_deg":90}"#,
            "gun_takes_no_position",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"gun":5},"snap_to_ground":true}"#,
            "gun_takes_no_position",
        ),
        (
            r#"{"id":"x","bot":{"index":1,"gun":5,"release":true}}"#,
            "release_takes_nothing_else",
        ),
        (
            r#"{"id":"x","player":0,"bot":{"index":1,"gun":5}}"#,
            "bot_takes_no_other_target",
        ),
    ] {
        let parsed = parse(text).unwrap();
        assert_eq!(parsed[0].as_ref().unwrap_err().1, reason, "{text}");
    }
    let bad = parse(r#"{"id":"x","bot":{"index":1,"hold":5}}"#).unwrap();
    assert!(
        bad[0]
            .as_ref()
            .unwrap_err()
            .1
            .starts_with("request_invalid")
    );
}

#[test]
fn in_front_follows_the_packed_facing() {
    let feet = replication::CharacterPosition {
        x: 100.,
        y: 7.,
        z: 200.,
    };
    let near = |got: [f32; 3], want: [f32; 3]| {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-3),
            "{got:?} != {want:?}"
        );
    };
    // 0 north (+z), 256 west (+x), 512 south, 768 east.
    near(in_front(feet, 0, 5.5), [100., 7., 205.5]);
    near(in_front(feet, 256, 5.5), [105.5, 7., 200.]);
    near(in_front(feet, 512, 5.5), [100., 7., 194.5]);
    near(in_front(feet, 768, 5.5), [94.5, 7., 200.]);
    near(in_front(feet, 1024 + 128, 2f32.sqrt()), [101., 7., 201.]);
}

#[test]
fn in_front_of_player_places_the_bot_ahead_on_the_ground_facing_away() {
    let (mut engine, bot, path) = held_world("DP Front", [10., 10.]);
    // The human faces west (+x).
    face_human(&mut engine, 20., 40., Some(256));
    write(
        &path,
        &json!({"id":"f1","bot":{"index":bot,"hold_seconds":30},
            "in_front_of_player":{"player":0,"distance_m":5.5}}),
    );
    step(&mut engine, 1000);
    let row = last(&engine);
    assert_eq!(row["outcome"], "applied", "{row}");
    assert_eq!(row["object_index"], bot);
    assert_eq!(row["action"], "hold");
    // A hold's record knows nothing of guns.
    assert_eq!(
        row["bot"],
        json!({"index":bot,"hold_seconds":30.0,"release":false})
    );
    assert_eq!(row["player_packed_yaw"], 256);
    assert_eq!(row["requested_position"], json!([25.5, 0.0, 40.0]));
    assert_eq!(row["ground_snap"]["surface_y"], 0.0);
    let placed = replication::CharacterPosition {
        x: 25.5,
        y: 0.25,
        z: 40.,
    };
    assert_eq!(row["final_position"], json!(placed));
    // Facing the way the player faces: its back to them.
    assert_eq!(row["packed_yaw"], 256);
    assert_eq!(row["hold_ms"], 30_000);
    assert_eq!(row["mechanism"], "bot_character_position_correction");
    let b = &engine.bot_registry.bots[&bot];
    assert!(b.dev_held && engine.dev_bot_held(bot));
    assert_eq!(b.yaw, 256);
    assert_eq!(b.target.runtime.unwrap().position, placed);
    assert!(b.target.pending_move.is_none());
    // The human, who holds the bot, is sent the new position.
    assert_eq!(queued_bot_positions(&engine, bot)[0], placed);
    // It settles onto the floor where it was put and stays there.
    for ms in (1050..4000).step_by(50) {
        step(&mut engine, ms);
    }
    let at = position(&engine, bot);
    assert!(
        (at[0] - 25.5).abs() < 1e-3 && (at[2] - 40.).abs() < 1e-3 && at[1].abs() < 0.3,
        "{at:?}"
    );
    // Facing north instead puts it 5.5 m north of the player.
    face_human(&mut engine, 20., 40., Some(0));
    write(
        &path,
        &json!({"id":"f2","bot":{"index":bot},"in_front_of_player":{"player":0,"distance_m":5.5}}),
    );
    step(&mut engine, 4000);
    let row = last(&engine);
    assert_eq!(row["outcome"], "applied", "{row}");
    assert_eq!(row["final_position"], json!({"x":20.0,"y":0.25,"z":45.5}));
    assert_eq!(row["packed_yaw"], 0);
    // The earlier hold was replaced.
    let ends = ended(&engine);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0]["reason"], "replaced");
    assert_eq!(ends[0]["request_id"], "f1");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_held_bot_neither_moves_nor_fires_until_released() {
    // The bot stands in the open east of the high wall, facing the human
    // south-west of it; shot, it would take cover and fire (see the cover
    // tests).
    let (mut engine, bot, path) = held_world("DP Still", [34.5, 33.]);
    face_human(&mut engine, 28., 14., Some(0));
    write(
        &path,
        &json!({"id":"s1","bot":{"index":bot,"hold_seconds":60},"position":[34.5,0,33],
            "yaw_deg":200,"snap_to_ground":true}),
    );
    step(&mut engine, 50);
    assert_eq!(last(&engine)["outcome"], "applied", "{}", last(&engine));
    shoot_bot(&mut engine, bot);
    let start = position(&engine, bot);
    let mut t = 50;
    while t < 8000 {
        t += 50;
        step(&mut engine, t);
        let at = position(&engine, bot);
        assert!(
            (at[0] - start[0]).hypot(at[2] - start[2]) < 1e-3,
            "moved at {t}: {at:?}"
        );
    }
    assert!(records(&engine, "bot_firearm_shot").is_empty());
    assert!(records(&engine, "bot_cover_start").is_empty());
    let b = &engine.bot_registry.bots[&bot];
    assert!(b.dev_held && b.target.pending_move.is_none());
    assert!(!crate::bot_firearms::safe(b));
    assert!(!crate::bot_objectives::operator_safe(b));
    // Released, the same bot is free to fight again.
    write(
        &path,
        &json!({"id":"s2","bot":{"index":bot,"release":true}}),
    );
    t += 50;
    step(&mut engine, t);
    assert_eq!(last(&engine)["action"], "release");
    let ends = ended(&engine);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0]["reason"], "released");
    assert!(!engine.bot_registry.bots[&bot].dev_held);
    shoot_bot(&mut engine, bot);
    while t < 30_000
        && records(&engine, "bot_firearm_shot").is_empty()
        && records(&engine, "bot_cover_start").is_empty()
    {
        t += 50;
        step(&mut engine, t);
    }
    assert!(
        !records(&engine, "bot_firearm_shot").is_empty()
            || !records(&engine, "bot_cover_start").is_empty(),
        "the released bot reacts"
    );
    // A second release finds no hold.
    write(
        &path,
        &json!({"id":"s3","bot":{"index":bot,"release":true}}),
    );
    t += 50;
    step(&mut engine, t);
    assert_eq!(last(&engine)["reason"], "bot_not_held");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn damage_still_applies_and_a_kill_ends_the_hold() {
    let (mut engine, bot, path) = held_world("DP Kill", [10., 10.]);
    write(&path, &json!({"id":"k1","bot":{"index":bot}}));
    step(&mut engine, 1000);
    assert_eq!(last(&engine)["outcome"], "applied", "{}", last(&engine));
    // Held in place: no position asked, none moved.
    assert_eq!(last(&engine)["final_position"], last(&engine)["from"]);
    hit(&mut engine, bot, 200, 1100);
    step(&mut engine, 1150);
    assert_eq!(engine.bot_registry.bots[&bot].health, 200);
    assert!(engine.bot_registry.bots[&bot].dev_held);
    assert!(ended(&engine).is_empty());
    hit(&mut engine, bot, 0, 1200);
    step(&mut engine, 1250);
    let ends = ended(&engine);
    assert_eq!(ends.len(), 1, "{ends:?}");
    assert_eq!(ends[0]["reason"], "killed");
    assert_eq!(ends[0]["health_quarter_points"], 0);
    assert!(!engine.bot_registry.bots[&bot].dev_held);
    assert!(!engine.dev_bot_held(bot));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_downed_bot_leaves_its_hold() {
    let (engine, bot, path) = held_world("DP Down", [10., 10.]);
    let mut engine = engine
        .with_incapacitation_rules(incapacitation::Rules {
            schema_version: 1,
            incapacitated_damage_threshold_hp: 83.0,
            incapacitated_duration_seconds: 30.0,
            excluded_character_states: vec![],
            provenance: None,
        })
        .unwrap();
    write(&path, &json!({"id":"d1","bot":{"index":bot}}));
    step(&mut engine, 1000);
    let now = Duration::from_millis(1100);
    for amount in [80., 40.] {
        let damage = replication::CharacterDamage {
            last_location_and_type: 0x13,
            health_quarter_points: 0,
            conditions: 0,
            last_attacker: 0x0380_0000,
            last_source_object: 0x0680_0002,
            last_user_data: 19,
        };
        let (model, downed) = engine.plan_bot_damage(bot, amount, damage, now).unwrap();
        let generation = generation(&engine, bot);
        engine
            .commit_planned_bot_damage(bot, generation, model, downed, now)
            .unwrap();
    }
    assert!(engine.bot_registry.bots[&bot].downed.is_some());
    step(&mut engine, 1150);
    let ends = ended(&engine);
    assert_eq!(ends.len(), 1, "{ends:?}");
    assert_eq!(ends[0]["reason"], "downed");
    assert!(!engine.bot_registry.bots[&bot].dev_held);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_hold_expires_on_time() {
    let (mut engine, bot, path) = held_world("DP Expire", [10., 10.]);
    write(
        &path,
        &json!({"id":"e1","bot":{"index":bot,"hold_seconds":1.5}}),
    );
    step(&mut engine, 1000);
    for ms in (1050..2500).step_by(50) {
        step(&mut engine, ms);
    }
    assert!(ended(&engine).is_empty());
    assert!(engine.bot_registry.bots[&bot].dev_held);
    step(&mut engine, 2500);
    let ends = ended(&engine);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0]["reason"], "expired");
    assert_eq!(ends[0]["held_ms"], 1500);
    assert!(!engine.bot_registry.bots[&bot].dev_held);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn bot_refusals_name_their_reason_and_change_nothing() {
    let (mut engine, bot, path) = held_world("DP Refuse", [10., 10.]);
    face_human(&mut engine, 20., 40., None);
    let mut ms = 1000;
    let mut refuse = |engine: &mut Engine<Vec<u8>>, request: Value, reason: &str| {
        let before = position(engine, bot);
        write(&path, &request);
        step(engine, ms);
        ms += 50;
        let row = last(engine);
        assert_eq!(row["outcome"], "refused", "{row}");
        assert_eq!(row["reason"], reason, "{row}");
        assert!(!engine.dev_bot_held(bot));
        assert!(!engine.bot_registry.bots[&bot].dev_held);
        assert_eq!(position(engine, bot), before);
        row
    };
    refuse(
        &mut engine,
        json!({"id":"r1","bot":{"index":999}}),
        "bot_not_found",
    );
    refuse(
        &mut engine,
        json!({"id":"r2","bot":{"index":bot,"release":true}}),
        "bot_not_held",
    );
    refuse(
        &mut engine,
        json!({"id":"r3","bot":{"index":bot},"in_front_of_player":{"player":9,"distance_m":5}}),
        "player_not_found",
    );
    refuse(
        &mut engine,
        json!({"id":"r4","bot":{"index":bot},"in_front_of_player":{"player":0,"distance_m":5}}),
        "player_yaw_unknown",
    );
    refuse(
        &mut engine,
        json!({"id":"r5","bot":{"index":bot},"position":[10,-5,10],"snap_to_ground":true}),
        "no_ground_below",
    );
    refuse(
        &mut engine,
        json!({"id":"r6","bot":{"index":bot},"position":[28,0.5,30.3]}),
        "position_blocked",
    );
    refuse(
        &mut engine,
        json!({"id":"r7","bot":{"index":bot},"position":[80,1,10]}),
        "outside_collision_world",
    );
    engine.bot_registry.bots.get_mut(&bot).unwrap().drop_waiting = Some(3);
    let row = refuse(
        &mut engine,
        json!({"id":"r8","bot":{"index":bot}}),
        "bot_busy",
    );
    assert_eq!(row["busy_with"], "passage");
    let b = engine.bot_registry.bots.get_mut(&bot).unwrap();
    b.drop_waiting = None;
    b.health = 0;
    refuse(
        &mut engine,
        json!({"id":"r9","bot":{"index":bot}}),
        "bot_not_alive",
    );
    std::fs::remove_file(path).unwrap();
}

/// The bunkers of the bot seat tests with crews on, watching a fresh request
/// file: a bot on foot near bunker 5, and the player 20 m from its gun.
fn bunkers(name: &str) -> (Engine<Vec<u8>>, u16, std::path::PathBuf) {
    let (mut engine, bot) = seats::fixture(2);
    crews::walk(&mut engine, 20.);
    let path = request_path(name);
    (engine.with_dev_placement_file(path.clone()), bot, path)
}

fn place(engine: &mut Engine<Vec<u8>>, path: &std::path::Path, request: &Value, ms: u64) {
    write(path, request);
    engine.tick_dev_placement(seats::at(ms), 1).unwrap();
}

#[test]
fn a_gun_request_seats_the_bot_and_it_yields_like_any_gunner() {
    let (mut engine, bot, path) = bunkers("gun");
    let generation = generation(&engine, bot);
    place(
        &mut engine,
        &path,
        &json!({"id":"g1","bot":{"index":bot,"gun":5}}),
        1000,
    );
    let row = last(&engine);
    assert_eq!(
        row,
        json!({"op":"dev_placement","request_id":"g1","timestamp_ms":1000,
            "target":{"player":null,"reservation_prefix":null},"requested_position":null,
            "yaw_deg":null,"snap_to_ground":false,"vehicle":null,"in_front_of_player":null,
            "bot":{"index":bot,"hold_seconds":null,"release":false,"gun":5},
            "object_index":bot,"generation":generation,"action":"gun","bunker_index":5,
            "from_seat":null,"outcome":"applied",
            "sequence":row["sequence"],"unix_seconds":1})
    );
    let boarded = records(&engine, "bot_seat").pop().unwrap();
    assert_eq!(
        (&boarded["to_seat"], &boarded["reason"]),
        (&json!(0), &json!("dev_placement"))
    );
    assert!(row["sequence"].as_u64() < boarded["sequence"].as_u64());
    assert_eq!(crews::bot_seat(&engine, bot), Some(0));
    assert!(seats::turret(&engine, 5).bot_grant(bot, generation));
    let crew = bot_crews::Crew { bot, generation };
    assert_eq!(crews::duty(&engine), Duty::Manned(crew));
    // It is no hold: nothing ends it but the rules of the post.
    assert!(!engine.dev_bot_held(bot) && !engine.bot_registry.bots[&bot].dev_held);
    crews::tick(&mut engine, 400_000);
    assert_eq!(crews::bot_seat(&engine, bot), Some(0));

    // A player boards: the bot makes way, and keeps off while they are aboard.
    crews::board(&mut engine, 5, 12, 401_000);
    crews::tick(&mut engine, 401_050);
    assert_eq!(crews::bot_seat(&engine, bot), Some(1));
    crews::tick(&mut engine, 411_050);
    assert_eq!(crews::bot_seat(&engine, bot), Some(1));
    // Sent back by another request, it makes way again on the next tick.
    let again = json!({"id":"g2","bot":{"index":bot,"gun":5}});
    place(&mut engine, &path, &again, 411_100);
    assert_eq!(crews::bot_seat(&engine, bot), Some(0));
    for ms in [411_150, 421_150, 431_150] {
        crews::tick(&mut engine, ms);
        assert_eq!(crews::bot_seat(&engine, bot), Some(1));
    }
    // The player asks for the gun, has it, and the bot is back at work.
    crews::board(&mut engine, 5, 0, 432_000);
    assert_eq!(crews::player_seat(&engine), Some((5, 0)));
    crews::tick(&mut engine, 432_050);
    assert_eq!(crews::bot_seat(&engine, bot), None);
    assert!(!engine.bot_registry.bots[&bot].held_still());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_gun_request_is_refused_as_the_seat_itself_would_be() {
    type Prepare = fn(&mut Engine<Vec<u8>>, u16);
    fn held(engine: &mut Engine<Vec<u8>>, bot: u16) -> &mut bot_registry::WorldBot {
        engine.bot_registry.bots.get_mut(&bot).unwrap()
    }
    fn player_in(engine: &mut Engine<Vec<u8>>, seat: u8) {
        let actor = engine.active.as_mut().unwrap();
        (actor.mounted_bunker, actor.mounted_seat) = (Some(5), Some(seat));
    }
    fn turrets(
        engine: &mut Engine<Vec<u8>>,
    ) -> &mut std::collections::BTreeMap<u16, hospital_turrets::Runtime> {
        &mut engine.bunker_world.as_mut().unwrap().hospital_turrets
    }
    let cases: &[(&str, u16, Prepare, &str, Option<&str>)] = &[
        (
            "the switch is unset",
            5,
            |engine, _| engine.v212 = v212(),
            "bot_crews_off",
            None,
        ),
        (
            "a dead bot",
            5,
            |engine, bot| held(engine, bot).health = 0,
            "bot_not_alive",
            None,
        ),
        (
            "a bot at work",
            5,
            |engine, bot| held(engine, bot).drop_waiting = Some(3),
            "bot_busy",
            Some("passage"),
        ),
        (
            "a held bot",
            5,
            |engine, bot| held(engine, bot).dev_held = true,
            "bot_busy",
            Some("dev_hold"),
        ),
        (
            "a bot in another bunker",
            5,
            |engine, bot| {
                engine
                    .seat_bot(bot, 6, 2, "test", seats::at(900), 1)
                    .unwrap()
            },
            "bot_mounted",
            None,
        ),
        ("no such bunker", 7, |_, _| {}, "bot_gun_not_found", None),
        (
            "a bunker with no gun",
            6,
            |engine, _| {
                turrets(engine).remove(&6).unwrap();
            },
            "bot_gun_not_found",
            None,
        ),
        (
            "a wrecked turret",
            5,
            |engine, _| crews::wreck(engine),
            "bot_gun_not_operational",
            None,
        ),
        (
            "a destroyed bunker",
            5,
            |engine, _| structures::domination_bunker_seat_tests::destroy_hospital(engine, 5),
            "bot_gun_not_operational",
            None,
        ),
        (
            "the other side's bunker",
            5,
            |engine, bot| held(engine, bot).target.faction += 1,
            "bot_gun_side_mismatch",
            None,
        ),
        (
            "a player has the gun",
            5,
            |engine, _| player_in(engine, 0),
            "bot_gun_taken",
            None,
        ),
        (
            "another bot has the gun",
            5,
            |engine, bot| {
                let mate = seats::crewmate(engine, bot);
                engine
                    .seat_bot(mate, 5, 0, "test", seats::at(900), 1)
                    .unwrap();
            },
            "bot_gun_taken",
            None,
        ),
        (
            "it is at the gun",
            5,
            |engine, bot| {
                engine
                    .seat_bot(bot, 5, 0, "test", seats::at(900), 1)
                    .unwrap()
            },
            "bot_already_at_gun",
            None,
        ),
        (
            "bots had the gun too often",
            5,
            |engine, _| {
                let turret = turrets(engine).get_mut(&5).unwrap();
                while let Ok((mut next, _)) = turret.mount_bot(1, 1) {
                    next.revoke();
                    *turret = next;
                }
            },
            "hospital_turret_bot_grants_exhausted",
            None,
        ),
        (
            "a client is too far behind",
            5,
            |engine, _| engine.active.as_mut().unwrap().replication_backlogged = true,
            "hospital_turret_publication_budget_exceeded",
            None,
        ),
    ];
    for &(why, gun, prepare, reason, busy) in cases {
        let (mut engine, bot, path) = bunkers("gun-refused");
        prepare(&mut engine, bot);
        let before = crews::look(&engine);
        let moves = records(&engine, "bot_seat").len();
        place(
            &mut engine,
            &path,
            &json!({"id":"r","bot":{"index":bot,"gun":gun}}),
            1000,
        );
        let row = last(&engine);
        assert_eq!(row["outcome"], "refused", "{why}: {row}");
        assert_eq!(row["reason"], reason, "{why}: {row}");
        assert_eq!(row["busy_with"].as_str(), busy, "{why}: {row}");
        assert_eq!(crews::look(&engine), before, "{why}");
        assert_eq!(records(&engine, "bot_seat").len(), moves, "{why}");
        std::fs::remove_file(path).unwrap();
    }
    let (mut engine, bot, path) = bunkers("gun-refused");
    place(
        &mut engine,
        &path,
        &json!({"id":"r","bot":{"index":999,"gun":5}}),
        1000,
    );
    assert_eq!(last(&engine)["reason"], "bot_not_found");
    // Twelve people aboard, and nobody at the gun.
    for seat in 1..=12 {
        let id = crews::join(&mut engine, 200 + u16::from(seat));
        let actor = engine.peers.get_mut(&id).unwrap();
        (actor.mounted_bunker, actor.mounted_seat) = (Some(5), Some(seat));
    }
    place(
        &mut engine,
        &path,
        &json!({"id":"full","bot":{"index":bot,"gun":5}}),
        1050,
    );
    assert_eq!(last(&engine)["reason"], "bot_gun_bunker_full");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_gunner_making_way_keeps_its_post_and_may_be_sent_back() {
    let (mut engine, bot, path) = bunkers("gun-yield");
    let mate = seats::crewmate(&mut engine, bot);
    let ask = |engine: &mut Engine<Vec<u8>>, id: &str, bot: u16, ms| {
        place(
            engine,
            &path,
            &json!({"id":id,"bot":{"index":bot,"gun":5}}),
            ms,
        );
        last(engine)
    };
    assert_eq!(ask(&mut engine, "y1", bot, 1000)["outcome"], "applied");
    crews::walk(&mut engine, 4.);
    crews::tick(&mut engine, 1050);
    assert_eq!(crews::bot_seat(&engine, bot), Some(1));
    // Another bot would leave this one in its passenger seat for good.
    assert_eq!(
        ask(&mut engine, "y2", mate, 1100)["reason"],
        "bot_gun_taken"
    );
    let row = ask(&mut engine, "y3", bot, 1150);
    assert_eq!(
        (&row["outcome"], &row["from_seat"]),
        (&json!("applied"), &json!(1))
    );
    assert_eq!(crews::bot_seat(&engine, bot), Some(0));
    // The player is still there, and is asked anew.
    crews::tick(&mut engine, 1200);
    assert_eq!(crews::bot_seat(&engine, bot), Some(1));
    assert!(crews::yielding(&engine));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_release_takes_the_bot_out_of_the_bunker() {
    for yields in [false, true] {
        let (mut engine, bot, path) = bunkers("gun-release");
        place(
            &mut engine,
            &path,
            &json!({"id":"s","bot":{"index":bot,"gun":5}}),
            1000,
        );
        if yields {
            crews::walk(&mut engine, 4.);
        }
        crews::tick(&mut engine, 1050);
        let from = u8::from(yields);
        assert_eq!(crews::bot_seat(&engine, bot), Some(from));
        let release = |id: &str| json!({"id":id,"bot":{"index":bot,"release":true}});
        // A refused record leaves it there.
        let before = crews::look(&engine);
        let limit = std::mem::replace(&mut engine.max_log, 0);
        write(&path, &release("e1"));
        assert_eq!(
            engine.tick_dev_placement(seats::at(1100), 1),
            Err("log_limit_reached")
        );
        assert_eq!(crews::look(&engine), before);
        (engine.max_log, engine.failed) = (limit, false);

        place(&mut engine, &path, &release("e2"), 1150);
        let row = last(&engine);
        assert_eq!(row["outcome"], "applied", "{row}");
        assert_eq!(
            (&row["action"], &row["bunker_index"], &row["from_seat"]),
            (&json!("release"), &json!(5), &json!(from))
        );
        let left = records(&engine, "bot_seat").pop().unwrap();
        assert_eq!(left["reason"], "dev_placement");
        assert_eq!(left["exit"]["outcome"], "on_foot");
        assert_eq!(crews::bot_seat(&engine, bot), None);
        assert!(engine.bot_registry.bots[&bot].health > 0);
        assert!(!seats::turret(&engine, 5).has_grant());
        // The post is open, once a yield it was in is over.
        crews::tick(&mut engine, if yields { 11_050 } else { 1200 });
        assert!(matches!(crews::duty(&engine), Duty::Open { .. }));
        // It is in no seat now, and nothing holds it.
        place(&mut engine, &path, &release("e3"), 11_100);
        assert_eq!(last(&engine)["reason"], "bot_not_held");
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn a_gun_request_that_cannot_be_recorded_changes_nothing() {
    let (mut engine, bot, path) = bunkers("gun-log");
    let request = json!({"id":"l","bot":{"index":bot,"gun":5}});
    place(&mut engine, &path, &request, 1000);
    let own = serde_json::to_vec(&last(&engine)).unwrap().len() as u64 + 1;
    std::fs::remove_file(path).unwrap();
    // No room for the request's record, then none for the bot's after it.
    for room in [0, own] {
        let (mut engine, bot, path) = bunkers("gun-log");
        let before = crews::look(&engine);
        engine.max_log = engine.written + room;
        write(&path, &json!({"id":"l","bot":{"index":bot,"gun":5}}));
        assert_eq!(
            engine.tick_dev_placement(seats::at(1000), 1),
            Err("log_limit_reached")
        );
        assert_eq!(
            records(&engine, "dev_placement").len(),
            usize::from(room > 0)
        );
        assert_eq!(crews::look(&engine), before);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn a_gun_request_ends_the_walks_it_makes_pointless() {
    // Another bot is on its way to the gun, or the bot itself is, to this gun
    // or the other one.
    let asked = |engine: &Engine<Vec<u8>>, case: usize| match case {
        0 => 25,
        1 => crews::walker(engine, 5).unwrap(),
        _ => crews::walker(engine, 6).unwrap(),
    };
    for case in 0..3 {
        let mut engine = crews::staffed(2, &crews::DEFENDERS);
        let path = request_path(&format!("gun-walk-{case}"));
        engine = engine.with_dev_placement_file(path.clone());
        crews::tick(&mut engine, 1000);
        let bot = asked(&engine, case);
        let mut stopped = vec![crews::walker(&engine, 5).unwrap()];
        if case == 2 {
            stopped.push(bot);
        }
        let request = json!({"id":"g1","bot":{"index":bot,"gun":5}});
        place(&mut engine, &path, &request, 1050);
        assert_eq!(last(&engine)["outcome"], "applied");
        crews::tick(&mut engine, 1050);
        assert_eq!(crews::gunner(&engine, 5), Some(bot));
        let released: Vec<_> = crews::crew_rows(&engine, "bot_crew_released")
            .into_iter()
            .map(|(_, bot, reason)| (bot, reason))
            .collect();
        let expected: Vec<_> = stopped
            .iter()
            .map(|&bot| (bot, "dev_placement".to_owned()))
            .collect();
        assert_eq!(released, expected, "case {case}");
        assert!(!engine.bot_registry.bots[&bot].crew_walk);
        // Nobody else is sent to that gun, and the other gets another bot.
        for ms in (1100..5000).step_by(50) {
            crews::tick(&mut engine, ms);
        }
        assert_eq!(crews::gunner(&engine, 5), Some(bot));
        assert!(crews::walker(&engine, 6).is_some_and(|other| other != bot));
        std::fs::remove_file(path).unwrap();
    }
}
