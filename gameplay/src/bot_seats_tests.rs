//! SYNTHETIC bots boarding, changing and leaving a hospital seat. Nothing
//! else seats a bot, so each test calls the seat operations itself.
use super::*;
use crate::{
    character_seats::{BotSeat, tests::fixture as seats_fixture},
    human_kill_reward_tests,
    replication::{BitReader, CharacterPosition, ObjectUpdate},
    seated_death::{
        SeatIdentity,
        tests::{Terminal, decode, inventory_version},
    },
    spawn_progression::dispatch,
    structures::domination_bunker_seat_tests::place_hospital,
};

/// Above the floor, so a bot that moved there would fall.
const HOSPITAL: [f32; 3] = [20., 1.5, 20.];
/// The fixture's one authored exit, 2 m along +x of the hospital, with the
/// feet just above the floor there (rounded to the wire's 1/32 m).
const EXIT: CharacterPosition = CharacterPosition {
    x: 22.,
    y: 0.03125,
    z: 20.,
};

/// The hospitals of the shared seat fixture at (20, 20) and (40, 40) on a
/// floor, with character bodies, bot settings, a bot on foot 5 m from hospital
/// 5, a bot of the other side far away, and a player who has met the first.
fn fixture(game_type: u8) -> (Engine<Vec<u8>>, u16) {
    let (mut engine, bot) = seats_fixture(game_type);
    place_hospital(&mut engine, 5, HOSPITAL);
    place_hospital(&mut engine, 6, [40., 0., 40.]);
    engine.collision_world = Some(world(engine.map_name(), &[]));
    engine.dynamic_body_resources = hospital_rocket_runtime::tests::tick_fixture()
        .dynamic_body_resources
        .take();
    stand(&mut engine, bot, [15., 0., 20.]);
    let mut other = engine.bot_registry.bots[&bot].clone();
    let index = other_side(bot);
    other.target.object_index = index;
    other.target.squad = replication::SquadAddress::from_index(0).unwrap();
    other.slot = 0;
    assert!(engine.bot_registry.bots.insert(index, other).is_none());
    stand(&mut engine, index, [55., 0., 55.]);
    bot_registry::identity_tests::adopt_population(&mut engine, 3);
    let actor = engine.active.as_mut().unwrap();
    actor.pending_shared.clear();
    actor.tracking.server_position(
        position([10., 0., 10.]),
        player_tracking::PositionOrigin::ServerSpawn,
        1,
    );
    let id = actor.reservation.id.clone();
    engine.bot_registry.known_for_test(&id).insert(bot);
    (engine, bot)
}

/// A floor with `slabs`: horizontal surfaces of (min x, min z, max x, max z)
/// at 1.3 m and 2.7 m, between which nobody can stand.
fn world(map: &str, slabs: &[[f64; 4]]) -> collision::CollisionWorld {
    let mut vertices = vec![[0., 0., 0.], [0., 0., 60.], [60., 0., 60.], [60., 0., 0.]];
    for [min_x, min_z, max_x, max_z] in slabs {
        for y in [1.3, 2.7] {
            vertices.extend([
                [*min_x, y, *min_z],
                [*min_x, y, *max_z],
                [*max_x, y, *max_z],
                [*max_x, y, *min_z],
            ]);
        }
    }
    let triangles: Vec<_> = (0..vertices.len())
        .step_by(4)
        .flat_map(|i| [[i, i + 1, i + 2], [i, i + 2, i + 3]])
        .collect();
    collision::CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":map,"build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[],
                "physics_regions":[{"min":[-1.,-5.,-1.],"max":[61.,8.,61.],"ground_verified":true,
                    "obstacles_verified":true,"provenance":["synthetic floor"]}]},
            "instances":[{"id":"floor","triangles":triangles,"vertices_xyz":vertices}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

/// The index of the fixture's bot of the other side.
fn other_side(bot: u16) -> u16 {
    bot + 1
}

fn position([x, y, z]: [f32; 3]) -> CharacterPosition {
    CharacterPosition { x, y, z }
}

/// Put `bot` on the floor at `at`, at rest.
fn stand(engine: &mut Engine<Vec<u8>>, bot: u16, at: [f32; 3]) {
    let mut motion = bot_physics::Motion::new(at.map(f64::from));
    motion.grounded = true;
    let bot = engine.bot_registry.bots.get_mut(&bot).unwrap();
    bot.target.position = position(at);
    let runtime = bot.target.runtime.as_mut().unwrap();
    runtime.position = position(at);
    runtime.physics_motion = Some(motion);
    runtime.phase = development_target::BotPhase::Complete;
}

fn at(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn life(engine: &Engine<Vec<u8>>, bot: u16) -> u32 {
    let runtime = engine.bot_registry.bots[&bot].target.runtime;
    runtime.unwrap().generation
}

fn turret(engine: &Engine<Vec<u8>>, index: u16) -> &hospital_turrets::Runtime {
    &engine.bunker_world.as_ref().unwrap().hospital_turrets[&index]
}

fn turret_version(engine: &Engine<Vec<u8>>, index: u16) -> u8 {
    turret(engine, index).definition(true).version
}

fn feet(engine: &Engine<Vec<u8>>, bot: u16) -> CharacterPosition {
    let target = &engine.bot_registry.bots[&bot].target;
    let runtime = target.runtime.unwrap();
    assert_eq!(runtime.position, target.position);
    assert_eq!(
        runtime.physical_position().map(|axis| axis as f32),
        [runtime.position.x, runtime.position.y, runtime.position.z]
    );
    runtime.position
}

/// The state in the bot's own snapshot, which a client that meets it reads.
fn shown_state(engine: &Engine<Vec<u8>>, bot: u16) -> (u8, [u8; 3]) {
    let profile = engine.wire_profile;
    let wire = engine.bot_registry.bots[&bot]
        .snapshot(at(2000), profile)
        .unwrap();
    let mut bits = BitReader::with_profile(&wire, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    assert_eq!(bits.read(16), Ok(u32::from(bot)));
    assert_eq!(bits.read(2), Ok(3)); // Active.
    assert_eq!(bits.read(1), Ok(1)); // Owner.
    bits.read(16).unwrap();
    assert_eq!(bits.read(2), Ok(1)); // CharacterInfo.
    bits.position += profile.team_bits() + 16;
    let name = bits.read(16).unwrap() as usize;
    bits.position += 8 * name + 16 + 16 + 32 + 36 * 8;
    assert_eq!(bits.read(1), Ok(1)); // State.
    let state = bits.read(8).unwrap() as u8 & 63;
    (state, std::array::from_fn(|_| bits.read(8).unwrap() as u8))
}

/// The active player's queued packets.
fn queued(engine: &Engine<Vec<u8>>) -> Vec<Terminal> {
    engine
        .active
        .as_ref()
        .unwrap()
        .pending_shared
        .iter()
        .map(|wire| decode(wire, engine.wire_profile).expect("a seat packet"))
        .collect()
}

fn clear_queue(engine: &mut Engine<Vec<u8>>) {
    engine.active.as_mut().unwrap().pending_shared.clear();
}

/// (character, state 14's user data, bunker, owner, turret owner).
fn seated_update(update: &Terminal) -> (u16, [u8; 3], u16, u16, u16) {
    let state = update.state.unwrap();
    assert_eq!((state.state, state.stance), (14, 0));
    let (index, owner, turret) = update.bunker.unwrap();
    (update.character, state.user_data, index, owner, turret)
}

fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    String::from_utf8_lossy(&engine.writer)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|row| row["op"] == op)
        .collect()
}

fn tick(engine: &mut Engine<Vec<u8>>, ms: u64) {
    // A player that keeps sending is not idle.
    engine.active.as_mut().unwrap().last_event = at(ms);
    engine.tick_bot_perception(at(ms), 1).unwrap();
    engine.tick_bot_cover(at(ms), 1).unwrap();
    engine.tick_bots(at(ms), 1).unwrap();
    engine.tick_bot_firearms(at(ms), 1).unwrap();
}

#[test]
fn a_bot_at_the_gun_is_shown_there_and_owns_the_turret() {
    for game_type in [1, 2] {
        let (mut engine, bot) = fixture(game_type);
        let generation = life(&engine, bot);
        engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
        assert_eq!(shown_state(&engine, bot), (14, [13, 5, 0]));
        assert!(turret(&engine, 5).bot_grant(bot, generation));
        assert!(!turret(&engine, 5).bot_grant(bot, generation + 1));
        assert!(!turret(&engine, 5).bot_grant(bot + 1, generation));
        assert!(!turret(&engine, 6).has_grant());
        let [update] = &queued(&engine)[..] else {
            panic!("one update")
        };
        assert_eq!(seated_update(update), (bot, [13, 5, 0], 5, bot, bot));
        assert_eq!(update.inventory, Some(turret_version(&engine, 5)));
        assert_eq!(
            feet(&engine, bot),
            engine.hospital_seat_position(5, 0).unwrap()
        );
        let held = &engine.bot_registry.bots[&bot];
        assert!(held.seated() && held.held_still());
        assert_eq!(held.seat.unwrap().since, at(1000));
        assert_eq!(
            records(&engine, "bot_seat")
                .iter()
                .map(|row| (
                    row["object_index"].clone(),
                    row["generation"].clone(),
                    row["bunker_index"].clone(),
                    row["from_seat"].clone(),
                    row["to_seat"].clone(),
                    row["reason"].clone(),
                    row["exit"].clone(),
                ))
                .collect::<Vec<_>>(),
            [(
                json!(bot),
                json!(generation),
                json!(5),
                Value::Null,
                json!(0),
                json!("test"),
                Value::Null,
            )]
        );
    }
}

#[test]
fn a_client_that_has_not_met_the_bot_is_told_only_who_owns_the_gun() {
    let (mut engine, bot) = fixture(2);
    let id = engine.active.as_ref().unwrap().reservation.id.clone();
    engine.bot_registry.known_for_test(&id).clear();
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    engine.seat_bot(bot, 5, 2, "test", at(1010), 1).unwrap();
    engine.unseat_bot(bot, "test", at(1020), 1).unwrap();
    let version = turret_version(&engine, 5);
    let told: Vec<_> = queued(&engine)
        .iter()
        .map(|update| {
            assert!(update.state.is_none());
            (update.character, update.bunker.unwrap(), update.inventory)
        })
        .collect();
    assert_eq!(
        told,
        [
            (u16::MAX, (5, bot, bot), Some(version)),
            (u16::MAX, (5, bot, u16::MAX), None),
            (u16::MAX, (5, 0x105, u16::MAX), None),
        ]
    );
    // One that has not created the hospital yet is told nothing: its creation
    // and the late join describe the seat as it is then.
    let (mut engine, bot) = fixture(2);
    engine.bot_registry.known_for_test(&id).clear();
    engine.active.as_mut().unwrap().emplacement_creation = None;
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    assert!(queued(&engine).is_empty());
}

#[test]
fn changing_seat_releases_the_turret_in_one_update() {
    let (mut engine, bot) = fixture(2);
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    clear_queue(&mut engine);
    let seat = engine.free_bunker_passenger_seat(5).unwrap();
    assert_eq!(seat, 1);
    engine.seat_bot(bot, 5, seat, "test", at(1100), 1).unwrap();
    assert!(!turret(&engine, 5).has_grant());
    let [update] = &queued(&engine)[..] else {
        panic!("one update")
    };
    assert_eq!(seated_update(update), (bot, [13, 5, 1], 5, bot, u16::MAX));
    assert_eq!(update.inventory, None);
    assert_eq!(shown_state(&engine, bot), (14, [13, 5, 1]));
    assert_eq!(engine.free_bunker_passenger_seat(5), Some(2));
    assert_eq!(engine.free_bunker_passenger_seat(6), Some(1));
    assert_eq!(engine.free_bunker_passenger_seat(7), None);
    let row = records(&engine, "bot_seat").pop().unwrap();
    assert_eq!((&row["from_seat"], &row["to_seat"]), (&json!(0), &json!(1)));
}

#[test]
fn a_seat_a_bot_may_not_have_is_refused_and_nothing_changes() {
    let (mut engine, bot) = fixture(2);
    let refused = |engine: &mut Engine<Vec<u8>>, index, seat, reason| {
        let before = engine.bot_registry.bots[&bot].seat;
        let (version, written) = (turret_version(engine, 5), engine.writer.len());
        let queue = engine.active.as_ref().unwrap().pending_shared.len();
        assert_eq!(
            engine.seat_bot(bot, index, seat, "test", at(1000), 1),
            Err(reason)
        );
        assert_eq!(engine.bot_registry.bots[&bot].seat, before);
        assert_eq!(turret_version(engine, 5), version);
        assert_eq!(engine.writer.len(), written, "{reason}");
        let after = engine.active.as_ref().unwrap().pending_shared.len();
        assert_eq!(after, queue, "{reason}");
    };
    refused(&mut engine, 7, 0, "bot_seat_unknown_bunker");
    refused(&mut engine, 5, 13, "bot_seat_invalid");
    engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .target
        .faction += 1;
    refused(&mut engine, 5, 0, "bot_seat_side_mismatch");
    engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .target
        .faction -= 1;
    let actor = engine.active.as_mut().unwrap();
    (actor.mounted_bunker, actor.mounted_seat) = (Some(5), Some(0));
    refused(&mut engine, 5, 0, "bot_seat_occupied");
    engine.seat_bot(bot, 5, 1, "test", at(1000), 1).unwrap();
    refused(&mut engine, 5, 0, "bot_seat_occupied");
    refused(&mut engine, 5, 1, "bot_seat_already_held");
    refused(&mut engine, 6, 0, "bot_seat_in_another_vehicle");
    let bot = engine.bot_registry.bots.get_mut(&bot).unwrap();
    bot.seat = None;
    bot.task.operator = true;
    refused(&mut engine, 6, 0, "bot_seat_bot_busy");
}

#[test]
fn leaving_stands_the_bot_at_a_clear_exit_and_it_works_again() {
    let (mut engine, bot) = fixture(2);
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    clear_queue(&mut engine);
    assert_eq!(
        engine.unseat_bot(bot, "test", at(1100), 1),
        Ok(BotExit::OnFoot)
    );
    let left = &engine.bot_registry.bots[&bot];
    assert_eq!(left.seat, None);
    assert!(!left.held_still() && left.health > 0);
    assert!(!turret(&engine, 5).has_grant());
    assert_eq!(shown_state(&engine, bot), (1, [0; 3]));
    assert_eq!(feet(&engine, bot), EXIT);
    let [update] = &queued(&engine)[..] else {
        panic!("one update")
    };
    assert_eq!(update.character, bot);
    assert_eq!(update.state.unwrap().state, 1);
    assert_eq!(update.position, Some(EXIT));
    assert_eq!(update.yaw, Some(engine.bot_registry.bots[&bot].yaw));
    assert_eq!(update.bunker, Some((5, 0x105, u16::MAX)));
    let row = records(&engine, "bot_seat").pop().unwrap();
    assert_eq!(
        (&row["from_seat"], &row["to_seat"]),
        (&json!(0), &json!(null))
    );
    assert_eq!(row["exit"]["outcome"], "on_foot");
    assert_eq!(row["exit"]["fallback"], Value::Null);
    for step in 0..20 {
        tick(&mut engine, 1150 + 50 * step);
    }
    let bot = &engine.bot_registry.bots[&bot];
    assert!(bot.target.runtime.unwrap().physics_motion.unwrap().grounded);
    assert!(bot_objectives::operator_safe(bot) && bot_firearms::safe(bot));
    assert_eq!(
        engine.unseat_bot(200, "test", at(3000), 1),
        Err("bot_not_found")
    );
}

#[test]
fn a_blocked_exit_point_sends_the_bot_to_a_clear_place_near_it() {
    let (mut engine, bot) = fixture(2);
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    stand(&mut engine, other_side(bot), [22., 0., 20.]);
    assert_eq!(
        engine.unseat_bot(bot, "test", at(1100), 1),
        Ok(BotExit::OnFoot)
    );
    assert_ne!(feet(&engine, bot), EXIT);
    let row = records(&engine, "bot_seat").pop().unwrap();
    assert_eq!(row["exit"]["fallback"], "nearby_search");
}

fn deaths_credited(engine: &Engine<Vec<u8>>) -> Vec<String> {
    let bots = engine.bot_registry.bots.iter().filter_map(|(id, bot)| {
        let kd = &bot.firearm_kd;
        (kd.kills != 0 || kd.assists != 0 || kd.deaths != 0).then(|| format!("bot {id}"))
    });
    let people = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .filter(|actor| {
            !actor.reward_statistics.is_empty() || !actor.pending_notifications.is_empty()
        })
        .map(|actor| format!("player {}", actor.reservation.player));
    let rewards = engine.pending_reward_batch();
    bots.chain(people)
        .chain(rewards.iter().map(|event| format!("{:?}", event.kind)))
        .collect()
}

#[test]
fn with_no_clear_place_the_bot_is_removed_and_respawns_normally() {
    // Nowhere to stand at all, then an exit point and the one other place to
    // stand both with a body on them.
    let everywhere = [[10., 10., 34., 34.]].to_vec();
    let around_two_places = [
        [10., 10., 21.6, 34.],
        [23.2, 10., 34., 34.],
        [21.6, 10., 23.2, 19.6],
        [21.6, 20.4, 23.2, 34.],
    ]
    .to_vec();
    for (slabs, fallback) in [
        (everywhere, "unqualified_authored_point"),
        (around_two_places, "occupied_point"),
    ] {
        let (mut engine, bot) = fixture(2);
        engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
        clear_queue(&mut engine);
        engine.collision_world = Some(world(engine.map_name(), &slabs));
        if fallback == "occupied_point" {
            stand(&mut engine, other_side(bot), [22.9, 0., 20.]);
            engine.active.as_mut().unwrap().tracking.server_position(
                position([21.9, 0., 20.]),
                player_tracking::PositionOrigin::ServerSpawn,
                2,
            );
        }
        assert!(matches!(
            engine.unseat_bot(bot, "test", at(1000), 1),
            Ok(BotExit::Removed)
        ));
        let removed = &engine.bot_registry.bots[&bot];
        assert_eq!((removed.health, removed.seat), (0, None));
        assert!(removed.downed.is_none());
        assert!(!turret(&engine, 5).has_grant());
        assert_eq!(shown_state(&engine, bot).0, 7);
        let [update] = &queued(&engine)[..] else {
            panic!("one update")
        };
        assert_eq!(update.character, bot);
        assert_eq!(update.state.unwrap().state, 7);
        assert_eq!(update.health, Some(0));
        assert!(update.position.is_some());
        assert_eq!(update.bunker, Some((5, 0x105, u16::MAX)));
        let row = records(&engine, "bot_seat").pop().unwrap();
        assert_eq!(row["exit"]["outcome"], "removed");
        assert_eq!(row["exit"]["fallback"], fallback);
        assert_eq!(
            engine.due_bot_respawn(bot, at(1500), [1000, 1000]).unwrap(),
            None
        );
        assert!(
            engine
                .due_bot_respawn(bot, at(60_000), [1000, 1000])
                .unwrap()
                .is_some()
        );
        // No killer, no kill, no death statistic.
        assert_eq!(deaths_credited(&engine), Vec::<String>::new());
    }
}

#[test]
fn a_new_life_starts_out_of_the_seat() {
    let (mut engine, bot) = fixture(2);
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    // A death that did not go through `unseat_bot`.
    let generation = life(&engine, bot);
    let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
    let damage = replication::CharacterDamage {
        health_quarter_points: 0,
        ..held.damage
    };
    engine
        .commit_bot_damage(bot, generation, damage, at(1100))
        .unwrap();
    for ms in (1200..90_000).step_by(1000) {
        tick(&mut engine, ms);
    }
    let bot_now = &engine.bot_registry.bots[&bot];
    assert!(bot_now.health > 0 && life(&engine, bot) != generation);
    assert_eq!(bot_now.seat, None);
    assert!(!turret(&engine, 5).has_grant());
}

/// What a refused or unrecorded seat change must leave as it was.
fn look(engine: &Engine<Vec<u8>>, bot: u16) -> impl PartialEq + std::fmt::Debug + use<> {
    let bot_now = &engine.bot_registry.bots[&bot];
    (
        (bot_now.seat, bot_now.health, bot_now.stance),
        bot_now.target.runtime.unwrap().physical_position(),
        turret(engine, 5).clone(),
        engine.active.as_ref().unwrap().pending_shared.len(),
        engine.writer.len(),
        engine.bot_cover.episode(bot).map(|cover| cover.state()),
        bot_now.medic_approach.is_some(),
    )
}

#[test]
fn a_failed_record_changes_nothing() {
    // Boarding, changing seat, leaving on foot and being removed.
    for case in ["board", "change", "leave", "remove"] {
        let (mut engine, bot) = fixture(2);
        if case != "board" {
            engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
            clear_queue(&mut engine);
        }
        if case == "remove" {
            engine.collision_world = Some(world(engine.map_name(), &[[10., 10., 34., 34.]]));
        }
        let before = look(&engine, bot);
        engine.max_log = 0;
        let failed = match case {
            "board" => engine.seat_bot(bot, 5, 0, "test", at(1100), 1),
            "change" => engine.seat_bot(bot, 5, 1, "test", at(1100), 1),
            _ => engine.unseat_bot(bot, "test", at(1100), 1).map(|_| ()),
        };
        assert_eq!(failed, Err("log_limit_reached"), "{case}");
        assert_eq!(look(&engine, bot), before, "{case}");
    }
}

/// Arm the bots, and let them fire at once, always missing.
fn arm(engine: &mut Engine<Vec<u8>>) {
    let armed = human_kill_reward_tests::fixture().active.take().unwrap();
    for bot in engine.bot_registry.bots.values_mut() {
        bot.target.loadout = armed.equipped_loadout().unwrap();
    }
    engine.item_catalog = human_kill_reward_tests::bot_firearm_items();
    engine.match_started = true;
    engine.bot_registry.config.as_mut().unwrap().firearms = bot_firearms::Policy {
        reaction_ms: 1,
        turn_degrees_per_second: 720.,
        aim_tolerance_degrees: 15.,
        accuracy_per_mille: 0,
        far_accuracy_per_mille: 0,
        ..Default::default()
    };
}

#[test]
fn a_seated_bot_is_neither_moved_nor_shot_nor_targeted() {
    let (mut engine, bot) = fixture(2);
    let shooter = other_side(bot);
    stand(&mut engine, shooter, [20., 0., 23.]);
    // Facing -Z, toward the hospital.
    engine.bot_registry.bots.get_mut(&shooter).unwrap().yaw = 512;
    arm(&mut engine);
    // The only other person is out of the shooter's fight.
    let actor = engine.active.as_mut().unwrap();
    (actor.mounted_bunker, actor.mounted_seat) = (Some(6), Some(1));
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    let seat = engine.hospital_seat_position(5, 0).unwrap();
    // It still fills its Character slot, which detection visits.
    assert_eq!(engine.bot_combat_snapshot_count(), 2);
    assert_eq!(engine.bot_combat_snapshots().len(), 1);
    let listed = |engine: &Engine<Vec<u8>>, now| {
        let grid = engine.actor_grid(at(now)).unwrap();
        [
            grid.diagnostic_entries().iter().any(|(id, ..)| *id == bot),
            engine
                .bot_combat_snapshots()
                .iter()
                .any(|b| b.object_index == bot),
            engine.cover_bodies().contains_key(&bot),
        ]
    };
    for step in 0..40 {
        let now = 1050 + 50 * step;
        tick(&mut engine, now);
        assert_eq!(feet(&engine, bot), seat);
        assert_eq!(listed(&engine, now), [false; 3]);
        let view = engine.bot_perception.threat_view(shooter, at(now));
        assert_eq!(view.and_then(|view| view.enemy), None);
    }
    assert!(records(&engine, "bot_firearm_shot").is_empty());
    let held = &engine.bot_registry.bots[&bot];
    assert!(!bot_firearms::safe(held) && !bot_objectives::operator_safe(held));
    let actor = engine.active.as_mut().unwrap();
    (actor.mounted_bunker, actor.mounted_seat) = (None, None);
    let hit = human_kill_reward_tests::native_hit(0x0380_0000 | u32::from(bot), 1);
    let health = engine.bot_registry.bots[&bot].health;
    dispatch(&mut engine, &hit, 3100).unwrap();
    assert_eq!(
        records(&engine, "event").pop().unwrap()["gameplay_denial"],
        "unsupported_bullet_target"
    );
    assert_eq!(engine.bot_registry.bots[&bot].health, health);
    // Out of the seat the same bot is in every list, and shot at.
    engine.unseat_bot(bot, "test", at(3200), 1).unwrap();
    assert_eq!(listed(&engine, 3200), [true; 3]);
    for step in 0..80 {
        tick(&mut engine, 3250 + 50 * step);
    }
    assert!(records(&engine, "bot_firearm_shot").iter().any(|shot| (
        &shot["object_index"],
        &shot["target"]
    ) == (
        &json!(shooter),
        &json!(bot)
    )));
}

#[test]
fn a_seated_bot_does_no_work_and_is_told_apart_from_one_on_foot() {
    let (mut engine, bot) = fixture(2);
    let id = 0x0380_0000 | u32::from(bot);
    let association =
        |engine: &Engine<Vec<u8>>| engine.owned_acquisition_characters()[&id].associated_vehicle;
    let objective = |engine: &Engine<Vec<u8>>| {
        acquisition_gameplay_engine::objective_actors(engine).contains_key(&bot)
            || engine
                .domination_bot_actors()
                .iter()
                .any(|(id, _)| *id == bot)
    };
    assert_eq!(
        association(&engine),
        Some(protocol::VictimWasMounted::NoAssociatedVehicle)
    );
    assert!(objective(&engine));
    engine.seat_bot(bot, 5, 3, "test", at(1000), 1).unwrap();
    assert_eq!(
        association(&engine),
        Some(protocol::VictimWasMounted::AssociatedVehicle)
    );
    assert!(!objective(&engine));
}

/// A bot crouched behind a low wall from the bot that shot it, then sent to a
/// downed player. Returns the time too.
fn in_cover_and_sent_to_a_patient() -> (Engine<Vec<u8>>, u16, u64) {
    let (mut engine, bot) = fixture(2);
    arm(&mut engine);
    engine.bot_registry.config.as_mut().unwrap().cover = bot_cover::Policy {
        enabled: true,
        crouch: true,
        ..Default::default()
    };
    let arena = bot_cover_tests::world(engine.map_name());
    let mesh = bot_cover_tests::mesh_for(&arena, engine.map_name());
    engine.collision_world = Some(arena);
    let mut engine = engine.with_navmesh_world(mesh);
    let shooter = other_side(bot);
    // At the height the terrain holds a body, so it can walk at once.
    stand(&mut engine, bot, [48., 0.005, 33.]);
    stand(&mut engine, shooter, [48., 0.005, 14.]);
    for bot in engine.bot_registry.bots.values_mut() {
        bot.move_attempted = true;
    }
    let mut now = 1000;
    tick(&mut engine, now);
    bot_cover_tests::hit_from(&mut engine, bot, shooter);
    let hidden = |engine: &Engine<Vec<u8>>| {
        engine
            .bot_cover
            .episode(bot)
            .is_some_and(|cover| cover.state() == bot_cover::State::Hidden)
            && engine.bot_registry.bots[&bot].stance == 1
    };
    while !hidden(&engine) {
        now += 50;
        assert!(now < 9000, "the bot takes cover");
        tick(&mut engine, now);
    }
    engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .medic_approach = Some(bot_medic_approach::Approach {
        patient: bot_medic_approach::Patient::Human(0),
        generation: 1,
        since: at(now - 100),
        best_distance_m: 5.,
        progress_at: at(now - 100),
        arrived: false,
        deadline: at(now + 9000),
    });
    clear_queue(&mut engine);
    (engine, bot, now)
}

#[test]
fn boarding_ends_the_bots_cover_and_its_medic_approach() {
    let (mut engine, bot, now) = in_cover_and_sent_to_a_patient();
    let written = engine.writer.len();
    engine.seat_bot(bot, 5, 0, "test", at(now), 1).unwrap();
    assert!(engine.bot_cover.episode(bot).is_none());
    let held = &engine.bot_registry.bots[&bot];
    assert!(held.medic_approach.is_none() && held.target.pending_move.is_none());
    assert_eq!(held.stance, 0);
    assert!(matches!(
        held.target.runtime.unwrap().phase,
        development_target::BotPhase::Complete
    ));
    // One update, and one record that holds everything the boarding ended.
    let [update] = &queued(&engine)[..] else {
        panic!("one update")
    };
    assert_eq!(seated_update(update), (bot, [13, 5, 0], 5, bot, bot));
    let rows = String::from_utf8_lossy(&engine.writer[written..]).into_owned();
    assert_eq!(rows.lines().count(), 1, "{rows}");
    let row = records(&engine, "bot_seat").pop().unwrap();
    let [cover, medic] = &row["ended"].as_array().unwrap()[..] else {
        panic!("{row}")
    };
    assert_eq!(
        (&cover["op"], &cover["reason"], &cover["state"]),
        (
            &json!("bot_cover_end"),
            &json!("objective_changed"),
            &json!(bot_cover::State::Hidden)
        )
    );
    assert_eq!(
        (&medic["op"], &medic["reason"], &medic["approach_ms"]),
        (
            &json!("bot_medic_approach_ended"),
            &json!("seated"),
            &json!(100)
        )
    );
}

#[test]
fn a_log_with_no_room_for_what_boarding_ends_leaves_the_bot_as_it_was() {
    let (mut engine, bot, now) = in_cover_and_sent_to_a_patient();
    engine.seat_bot(bot, 5, 0, "test", at(now), 1).unwrap();
    let mut row = records(&engine, "bot_seat").pop().unwrap();
    row.as_object_mut().unwrap().remove("ended");
    let seat_change_alone = serde_json::to_vec(&row).unwrap().len() as u64 + 1;

    let (mut engine, bot, now) = in_cover_and_sent_to_a_patient();
    let before = look(&engine, bot);
    engine.max_log = engine.written + seat_change_alone;
    assert_eq!(
        engine.seat_bot(bot, 5, 0, "test", at(now), 1),
        Err("log_limit_reached")
    );
    assert_eq!(look(&engine, bot), before);
}

/// (owner, turret owner) of hospital `index` in the late join.
fn late_join_owner(engine: &Engine<Vec<u8>>, packets: &[Vec<u8>], index: u16) -> (u16, u16) {
    packets
        .iter()
        .filter_map(|wire| decode(wire, engine.wire_profile))
        .filter_map(|update| update.bunker)
        .find(|(own, ..)| *own == index)
        .map(|(_, owner, turret)| (owner, turret))
        .unwrap()
}

/// The inventory version of turret `index` in the late join's first packet.
fn late_join_inventory_version(engine: &Engine<Vec<u8>>, packets: &[Vec<u8>], index: u16) -> u8 {
    let update = ObjectUpdate::decode_with_profile(&packets[0], engine.wire_profile).unwrap();
    assert_eq!(update.header.object_type_mask, 1 << 13);
    let mut bits = BitReader::with_profile(&packets[0], engine.wire_profile);
    bits.position = engine.wire_profile.header_bits();
    while bits.read(1).unwrap() != 0 {
        let row = bits.read(16).unwrap() as u16;
        let mut version = None;
        for field in 0..25 {
            if bits.read(1).unwrap() == 0 {
                continue;
            }
            if field == 10 {
                version = inventory_version(&mut bits);
            } else {
                assert!(
                    hospital_turret_wire::Fields::default()
                        .read_present(field, &mut bits)
                        .unwrap()
                );
            }
        }
        if row == index {
            return version.unwrap();
        }
    }
    panic!("no turret {index}")
}

/// Review Focus 3
#[test]
fn a_client_that_becomes_ready_later_is_told_who_holds_the_gun() {
    let (mut engine, bot) = fixture(2);
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    let packets = engine.hospital_turret_late_join(at(2000)).unwrap();
    assert!(packets.len() <= hospital_turrets::MAX_LATE_JOIN_PACKETS);
    assert_eq!(packets.len(), 2);
    assert_eq!(late_join_owner(&engine, &packets, 5), (bot, bot));
    assert_eq!(turret_version(&engine, 5), 3);
    assert_eq!(late_join_inventory_version(&engine, &packets, 5), 3);
    assert_eq!(late_join_inventory_version(&engine, &packets, 6), 2);
    assert_eq!(shown_state(&engine, bot), (14, [13, 5, 0]));
}

#[test]
fn the_turret_sweep_keeps_a_living_bots_grant_and_drops_a_stale_one() {
    let seated = || {
        let (mut engine, bot) = fixture(2);
        engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
        engine.revoke_inactive_hospital_turrets();
        assert!(turret(&engine, 5).bot_grant(bot, life(&engine, bot)));
        (engine, bot)
    };
    type Change = fn(&mut bot_registry::WorldBot);
    let stale: [(&str, Change); 5] = [
        ("dead", |bot| bot.health = 0),
        ("new life", |bot| {
            bot.target.runtime.as_mut().unwrap().generation += 1
        }),
        ("on foot", |bot| bot.seat = None),
        ("another seat", |bot| {
            bot.seat = Some(BotSeat {
                seat: SeatIdentity::Bunker {
                    index: Some(5),
                    seat: 1,
                },
                since: Duration::ZERO,
            })
        }),
        ("another side", |bot| bot.target.faction += 1),
    ];
    for (why, change) in stale {
        let (mut engine, bot) = seated();
        change(engine.bot_registry.bots.get_mut(&bot).unwrap());
        engine.revoke_inactive_hospital_turrets();
        assert!(!turret(&engine, 5).has_grant(), "{why}");
    }
    let (mut engine, bot) = seated();
    engine.bot_registry.bots.remove(&bot);
    engine.revoke_inactive_hospital_turrets();
    assert!(!turret(&engine, 5).has_grant());
}
