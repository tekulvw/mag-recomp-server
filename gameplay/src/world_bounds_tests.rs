//! SYNTHETIC checks for leaving the world. Invented players, positions and
//! timings; no game files.
use super::*;
use crate::bot_teammate_healing_tests::{records, world as bot_world};
use crate::dev_placement::tests::v212;
use crate::replication::CharacterPosition;
use crate::spawn_progression::{dispatch, engine, ready, reserve};

const PLAYER: &str = "synthetic-reservation-0000";
const FRIEND: &str = "synthetic-reservation-0001";
const OTHER_SQUAD: &str = "synthetic-reservation-0002";

fn at(ms: u64) -> Duration {
    Duration::from_millis(ms)
}
fn point(x: f32, y: f32, z: f32) -> CharacterPosition {
    CharacterPosition { x, y, z }
}
fn find<'a>(engine: &'a Engine<Vec<u8>>, id: &str) -> &'a Active {
    engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find(|actor| actor.reservation.id == id)
        .unwrap()
}
/// Three living humans in a 2.12 world: the player (whose events the engine
/// handles), one of its squad and one of another squad.
fn world() -> Engine<Vec<u8>> {
    let mut engine = engine();
    engine.item_catalog = human_kill_reward_tests::bot_firearm_items();
    engine.v212 = v212();
    engine.match_started = true;
    for (player, squad) in [(1, 0), (2, 1), (0, 0)] {
        reserve(&mut engine, player);
        let catalog = engine.spawn_catalog.as_ref().unwrap().for_squad(squad);
        let actor = engine.active.as_mut().unwrap();
        ready(actor);
        actor.squad_catalog = std::sync::Arc::new(catalog.unwrap());
        actor.life = CharacterLife::Alive {
            generation: 1,
            health_quarter_points: 400,
        };
    }
    engine
}
/// The player's client reports a position, through the owner event path.
fn report(engine: &mut Engine<Vec<u8>>, sequence: u32, position: CharacterPosition, ms: u64) {
    let wire = replication::multiplayer::CharacterOwnerDelta {
        sequence,
        timestamp_ms: ms as u32,
        player: 0,
        fields: &player_tracking::ClientCharacterFields {
            position: Some(position),
            ..Default::default()
        },
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    dispatch(engine, &wire, ms).unwrap();
}
fn tick(engine: &mut Engine<Vec<u8>>, ms: u64) -> Vec<OutboundMessage> {
    engine.tick_world_bounds(at(ms), ms / 1000).unwrap()
}
fn alive(engine: &Engine<Vec<u8>>, id: &str) -> bool {
    find(engine, id).life.is_alive()
}
fn notices(actor: &Active) -> Vec<String> {
    actor
        .pending_notifications
        .iter()
        .filter_map(|publication| match publication {
            match_flow::Publication::Application(wire) if wire.starts_with(&[1, 0xff]) => {
                Some(protocol::encode_hex(wire))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_kill_box_has_a_floor_and_four_sides_but_no_ceiling() {
    for inside in [
        [0., -300., 0.],
        [2048., -300., 2048.],
        [1000., 2000., 1000.],
        [1000., 0., 1000.],
    ] {
        assert!(!outside_kill_box(inside), "{inside:?}");
    }
    for outside in [
        [1000., -300.01, 1000.],
        [-0.01, 0., 1000.],
        [2048.01, 0., 1000.],
        [1000., 0., -0.01],
        [1000., 0., 2048.01],
        [f64::NAN, 0., 1000.],
    ] {
        assert!(outside_kill_box(outside), "{outside:?}");
    }
}

#[test]
fn a_player_who_falls_off_the_world_dies_once_by_its_own_hand() {
    let mut engine = world();
    report(&mut engine, 1, point(100., 3., 100.), 1000);
    assert!(tick(&mut engine, 1000).is_empty());
    report(&mut engine, 2, point(100., -299.5, 100.), 1100);
    tick(&mut engine, 1100);
    assert!(alive(&engine, PLAYER));

    report(&mut engine, 3, point(100., -301., 100.), 1200);
    let progression = find(&engine, PLAYER).reservation.character.progression;
    let messages = tick(&mut engine, 1200);
    let player = find(&engine, PLAYER);
    assert!(matches!(
        player.life,
        CharacterLife::AwaitingRespawn { generation: 1 }
    ));
    let damage = player.last_damage;
    assert_eq!(
        (
            damage.health_quarter_points,
            damage.last_location_and_type,
            damage.last_attacker
        ),
        (0, 0x10, 0x0380_0000)
    );
    // One death and one suicide, and nothing for anybody else.
    assert_eq!(player.reward_statistics.get(&12), Some(&1));
    assert_eq!(player.reward_statistics.get(&13), Some(&1));
    assert_eq!(player.reservation.character.progression, progression);
    assert!(engine.pending_reward_batch().is_empty());
    for id in [FRIEND, OTHER_SQUAD] {
        let other = find(&engine, id);
        assert!(other.life.is_alive() && other.reward_statistics.is_empty());
        // Everybody gets the body and the scoreboard row.
        assert_eq!(other.pending_shared.len(), 1);
        assert!(messages.iter().any(|m| m.reservation_id == id));
    }
    assert_eq!(find(&engine, PLAYER).pending_shared.len(), 1);
    // The squad reads Kill Self's death notice.
    let notice = ["01ff0000000000ffffffff00".to_owned()];
    assert_eq!(notices(find(&engine, PLAYER)), notice);
    assert_eq!(notices(find(&engine, FRIEND)), notice);
    assert!(notices(find(&engine, OTHER_SQUAD)).is_empty());

    assert!(tick(&mut engine, 1250).is_empty(), "a body dies once");
    let rows = records(&engine, "out_of_bounds_death");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["cause"], "kill_box");
    assert_eq!(rows[0]["reservation_id"], PLAYER);
    assert_eq!(rows[0]["position"], json!([100., -301., 100.]));
}

#[test]
fn a_whole_world_tick_sends_the_death_and_queues_the_respawn() {
    let mut engine = world();
    engine.enable_world_ticks();
    report(&mut engine, 1, point(100., 3., 100.), 1000);
    assert!(engine.tick_world(at(1000), 1, "synthetic-1".into()).ok);
    report(&mut engine, 2, point(100., -350., 100.), 1050);
    let response = engine.tick_world(at(1100), 1, "synthetic-2".into());
    assert!(response.ok, "{:?}", response.error);
    let player = find(&engine, PLAYER);
    assert!(matches!(
        player.life,
        CharacterLife::AwaitingRespawn { generation: 1 }
    ));
    assert!(player.pending_spawn_deadline.is_some_and(|d| d > at(1100)));
    for id in [PLAYER, FRIEND, OTHER_SQUAD] {
        assert!(response.messages.iter().any(|m| m.reservation_id == id));
    }
}

#[test]
fn states_the_player_does_not_control_are_never_judged() {
    type Change = fn(&mut Engine<Vec<u8>>);
    let below = point(100., -400., 100.);
    let cases: [(&str, Change); 11] = [
        ("server spawn", |e| {
            let position = point(100., -400., 100.);
            let origin = player_tracking::PositionOrigin::ServerSpawn;
            let tracking = &mut e.active.as_mut().unwrap().tracking;
            tracking.server_position(position, origin, 1);
        }),
        ("vehicle exit", |e| {
            let position = point(100., -400., 100.);
            let origin = player_tracking::PositionOrigin::ServerExit;
            let tracking = &mut e.active.as_mut().unwrap().tracking;
            tracking.server_position(position, origin, 1);
        }),
        ("server correction", |e| {
            let position = point(100., -400., 100.);
            let origin = player_tracking::PositionOrigin::ServerCorrection;
            let tracking = &mut e.active.as_mut().unwrap().tracking;
            tracking.server_position(position, origin, 1);
        }),
        ("vehicle seat", |e| {
            e.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
                vehicle_index: 1,
                seat: 1,
            });
        }),
        ("bunker seat", |e| {
            e.active.as_mut().unwrap().mounted_seat = Some(0);
        }),
        ("dead", |e| {
            e.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 1 };
        }),
        ("downed", |e| {
            e.active.as_mut().unwrap().life = CharacterLife::Incapacitated {
                generation: 1,
                downed: incapacitation::Downed {
                    deadline: at(60_000),
                    accumulated_damage_hp: 0.,
                },
            };
        }),
        ("first spawn", |e| {
            e.active.as_mut().unwrap().life = CharacterLife::AwaitingFirstSpawn;
        }),
        ("deploy screen", |e| {
            e.active.as_mut().unwrap().ready_for_updates = false;
        }),
        ("switched off", |e| {
            let config = protocol_v212::live::LiveConfig::default()
                .with_kill_box(Some("0"))
                .unwrap();
            e.v212 = Some(protocol_v212::live::Dialect::new(
                protocol_v212::OptIn::from_value(Some("1")).unwrap(),
                config,
            ));
        }),
        ("a v1.0 world", |e| e.v212 = None),
    ];
    for (name, change) in cases {
        let mut engine = world();
        report(&mut engine, 1, point(100., 3., 100.), 1000);
        tick(&mut engine, 1000);
        report(&mut engine, 2, below, 1100);
        change(&mut engine);
        let life = format!("{:?}", engine.active.as_ref().unwrap().life);
        for ms in [1100, 9000] {
            assert!(tick(&mut engine, ms).is_empty(), "{name}");
        }
        let after = format!("{:?}", engine.active.as_ref().unwrap().life);
        assert_eq!(after, life, "{name}");
        assert!(records(&engine, "out_of_bounds_death").is_empty(), "{name}");
    }
    // The same report does kill without any of those.
    let mut engine = world();
    report(&mut engine, 1, point(100., 3., 100.), 1000);
    tick(&mut engine, 1000);
    report(&mut engine, 2, below, 1100);
    tick(&mut engine, 1100);
    assert!(!alive(&engine, PLAYER));
}

/// The world's three humans are attackers inside a 50-200 m square.
fn bordered(rule: &str) -> Engine<Vec<u8>> {
    use crate::map_border::{Borders, tests::*};
    let mut engine = world();
    let document = document("synthetic", &[square(50., 200.), square(500., 900.)]);
    engine.map_border = Some(std::sync::Arc::new(
        Borders::from_json(&document.to_string()).unwrap(),
    ));
    set_border(&mut engine, rule);
    engine
}
fn set_border(engine: &mut Engine<Vec<u8>>, rule: &str) {
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_map_border(Some(rule))
            .unwrap(),
    ));
}

#[test]
fn a_player_who_crosses_its_own_border_dies_by_explosion_at_its_own_hand() {
    let mut engine = bordered("1");
    report(&mut engine, 1, point(100., 3., 100.), 1000);
    assert!(tick(&mut engine, 1000).is_empty());
    report(&mut engine, 2, point(199.5, 3., 100.), 1100);
    tick(&mut engine, 1100);
    assert!(alive(&engine, PLAYER));
    // Height plays no part.
    report(&mut engine, 3, point(200.5, 90., 100.), 1200);
    assert!(!tick(&mut engine, 1200).is_empty());
    let player = find(&engine, PLAYER);
    assert!(matches!(
        player.life,
        CharacterLife::AwaitingRespawn { generation: 1 }
    ));
    let damage = player.last_damage;
    assert_eq!(
        (
            damage.health_quarter_points,
            damage.last_location_and_type,
            damage.last_attacker,
            damage.last_source_object
        ),
        (0, 0x20, 0x0380_0000, u32::MAX)
    );
    assert_eq!(player.reward_statistics.get(&12), Some(&1));
    assert_eq!(player.reward_statistics.get(&13), Some(&1));
    assert!(engine.pending_reward_batch().is_empty());
    for id in [FRIEND, OTHER_SQUAD] {
        assert!(alive(&engine, id));
        assert!(find(&engine, id).reward_statistics.is_empty());
    }
    let mine = notices(find(&engine, PLAYER));
    assert_eq!(mine.len(), 1);
    assert_eq!(notices(find(&engine, FRIEND)), mine);
    // The border names another source than the kill box.
    assert_ne!(mine[0], "01ff0000000000ffffffff00");
    let rows = records(&engine, "out_of_bounds_death");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["cause"], "map_border");
}

#[test]
fn the_border_spares_seats_and_maps_without_one_and_can_be_switched_off() {
    type Change = fn(&mut Engine<Vec<u8>>);
    let cases: [(&str, Change); 5] = [
        ("vehicle seat", |e| {
            e.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
                vehicle_index: 1,
                seat: 1,
            });
        }),
        ("bunker seat", |e| {
            e.active.as_mut().unwrap().mounted_seat = Some(0);
        }),
        ("no border data", |e| e.map_border = None),
        ("switched off", |e| set_border(e, "0")),
        ("a v1.0 world", |e| e.v212 = None),
    ];
    for (name, change) in cases {
        let mut engine = bordered("1");
        report(&mut engine, 1, point(100., 3., 100.), 1000);
        tick(&mut engine, 1000);
        report(&mut engine, 2, point(300., 3., 100.), 1100);
        change(&mut engine);
        for ms in [1100, 9000] {
            assert!(tick(&mut engine, ms).is_empty(), "{name}");
        }
        assert!(alive(&engine, PLAYER), "{name}");
    }
    // The border works without the kill box, and the kill box comes first.
    let mut engine = bordered("1");
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_kill_box(Some("0"))
            .unwrap(),
    ));
    report(&mut engine, 1, point(100., 3., 100.), 1000);
    tick(&mut engine, 1000);
    report(&mut engine, 2, point(100., -400., 100.), 1100);
    tick(&mut engine, 1100);
    assert!(alive(&engine, PLAYER));
    report(&mut engine, 3, point(300., -400., 100.), 1200);
    let mut boxed = bordered("1");
    report(&mut boxed, 1, point(100., 3., 100.), 1000);
    tick(&mut boxed, 1000);
    report(&mut boxed, 2, point(300., -400., 100.), 1200);
    for (engine, cause) in [(&mut engine, "map_border"), (&mut boxed, "kill_box")] {
        tick(engine, 1200);
        assert_eq!(records(engine, "out_of_bounds_death")[0]["cause"], cause);
    }
}

#[test]
fn bots_cross_the_border_freely_unless_the_switch_includes_them() {
    use crate::map_border::{Borders, tests::*};
    for (rule, deaths) in [("1", 0), ("all", 1), ("0", 0)] {
        // An attacker inside its own outline, a defender outside its own.
        let (mut engine, medic) =
            bot_world(&[(1, 0, [5., 0., 5.], 400), (2, 1, [5., 0., 5.], 400)]);
        let teams = [1, 2].map(|offset| {
            let bot = &engine.bot_registry.bots[&(medic + offset)];
            usize::from(bot.target.squad.team())
        });
        assert_ne!(teams[0], teams[1]);
        let mut outlines = [square(1., 9.), square(1., 9.)];
        outlines[teams[1]] = square(500., 900.);
        let document = document("synthetic", &outlines);
        engine.map_border = Some(std::sync::Arc::new(
            Borders::from_json(&document.to_string()).unwrap(),
        ));
        set_border(&mut engine, rule);
        tick(&mut engine, 1000);
        let bot = |offset| &engine.bot_registry.bots[&(medic + offset)];
        assert_eq!(bot(1).firearm_kd.deaths, 0, "{rule}");
        assert_eq!(bot(2).firearm_kd.deaths, deaths, "{rule}");
        assert_eq!(bot(2).health, if deaths == 1 { 0 } else { 400 }, "{rule}");
    }
}

/// The seat places a bot, as a vehicle places a player: only on foot is it
/// judged.
#[test]
fn a_seated_bot_is_judged_only_once_it_is_on_foot() {
    use crate::map_border::{Borders, tests::*};
    // Outside its own outline, and below the kill box.
    for (feet, cause) in [([5., 0., 5.], "map_border"), ([5., -301., 5.], "kill_box")] {
        let (mut engine, medic) = bot_world(&[(1, 0, feet, 400)]);
        let bot = medic + 1;
        let document = document("synthetic", &[square(500., 900.), square(500., 900.)]);
        engine.map_border = Some(std::sync::Arc::new(
            Borders::from_json(&document.to_string()).unwrap(),
        ));
        set_border(&mut engine, "all");
        // Only the bot under test is out there.
        engine.bot_registry.bots.retain(|&index, _| index == bot);
        let seat = seated_death::SeatIdentity::Bunker {
            index: Some(5),
            seat: 0,
        };
        character_seats::tests::sit(&mut engine, bot, seat);
        for ms in [1000, 9000] {
            assert!(tick(&mut engine, ms).is_empty(), "{cause}");
        }
        let seated = &engine.bot_registry.bots[&bot];
        assert_eq!((seated.health, seated.firearm_kd.deaths), (400, 0));
        assert!(seated.seated(), "{cause}");
        assert!(records(&engine, "out_of_bounds_death").is_empty());

        engine.bot_registry.bots.get_mut(&bot).unwrap().seat = None;
        tick(&mut engine, 9050);
        let on_foot = &engine.bot_registry.bots[&bot];
        assert_eq!((on_foot.health, on_foot.firearm_kd.deaths), (0, 1));
        let rows = records(&engine, "out_of_bounds_death");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["cause"], cause);
    }
}

#[test]
fn nobody_dies_after_the_match_ended() {
    let mut engine = world();
    report(&mut engine, 1, point(100., 3., 100.), 1000);
    tick(&mut engine, 1000);
    engine.match_terminal = Some(match_flow::MatchTerminal {
        world_id: 1,
        match_id: "synthetic-ending".into(),
        reason: "synthetic".into(),
        reservation_ids: vec![PLAYER.into()],
    });
    report(&mut engine, 2, point(100., -400., 100.), 1100);
    assert!(tick(&mut engine, 1100).is_empty());
    assert!(alive(&engine, PLAYER));
}

#[test]
fn a_new_life_is_not_killed_by_reports_of_the_old_body() {
    let mut engine = world();
    report(&mut engine, 1, point(100., 3., 100.), 1000);
    tick(&mut engine, 1000);
    report(&mut engine, 2, point(100., -301., 100.), 1100);
    tick(&mut engine, 1100);
    assert!(!alive(&engine, PLAYER));

    // The next life starts; two reports sent before the client saw it follow.
    let actor = engine.active.as_mut().unwrap();
    actor.life = CharacterLife::Alive {
        generation: 2,
        health_quarter_points: 400,
    };
    let origin = player_tracking::PositionOrigin::ServerSpawn;
    actor
        .tracking
        .server_position(point(100., 3., 100.), origin, 5000);
    tick(&mut engine, 5000);
    for (sequence, ms) in [(3, 5050), (4, 5100)] {
        report(&mut engine, sequence, point(100., -330., 100.), ms);
        tick(&mut engine, ms);
        assert!(alive(&engine, PLAYER));
    }
    // Once it has been inside, leaving again kills at once.
    report(&mut engine, 5, point(100., 3., 100.), 5150);
    tick(&mut engine, 5150);
    report(&mut engine, 6, point(100., -330., 100.), 5200);
    tick(&mut engine, 5200);
    assert!(!alive(&engine, PLAYER));
    let actor = find(&engine, PLAYER);
    assert_eq!(actor.reward_statistics.get(&12), Some(&2));
}

#[test]
fn a_life_never_seen_inside_dies_after_the_grace() {
    let mut watch = Watch::default();
    assert!(!watch.observe(1, 4, None, at(1000)));
    assert!(!watch.observe(1, 4, Some(true), at(3999)));
    assert!(watch.observe(1, 4, Some(true), at(4000)));
    // Another life, or the same one in the next round, starts again.
    assert!(!watch.observe(1, 5, Some(true), at(4050)));
    assert!(!watch.observe(1, 5, Some(false), at(4100)));
    assert!(watch.observe(1, 5, Some(true), at(4150)));
    assert!(!watch.observe(2, 5, Some(true), at(4200)));
}

#[test]
fn a_bot_outside_the_world_dies_and_one_inside_does_not() {
    let (mut engine, medic) = bot_world(&[
        (1, 0, [5., -301., 5.], 400),
        (2, 1, [-1., 0., 5.], 120),
        (3, 1, [5., 0., 5.], 400),
        (4, 0, [5., -301., 5.], 400),
    ]);
    engine.v212 = v212();
    // A downed bot stays with the medics.
    let downed = incapacitation::Downed {
        deadline: at(60_000),
        accumulated_damage_hp: 0.,
    };
    let bot = engine.bot_registry.bots.get_mut(&(medic + 4)).unwrap();
    bot.health = 0;
    bot.downed = Some(bot_incapacitation::BotDowned::new(
        downed,
        at(0),
        None,
        &None,
    ));
    // The human holds the snapshots of all of them.
    let human = engine.active.as_ref().unwrap().reservation.id.clone();
    let known = engine.bot_registry.known_for_test(&human);
    known.extend((1..=4).map(|offset| medic + offset));
    let shared = engine.active.as_ref().unwrap().pending_shared.len();
    tick(&mut engine, 1000);
    for (offset, health, deaths) in [(1, 0, 1), (2, 0, 1), (3, 400, 0), (4, 0, 0)] {
        let bot = &engine.bot_registry.bots[&(medic + offset)];
        assert_eq!((bot.health, bot.firearm_kd.deaths), (health, deaths));
        assert_eq!(bot.firearm_kd.kills, 0);
    }
    let fallen = &engine.bot_registry.bots[&(medic + 1)];
    assert_eq!(
        fallen.damage.last_attacker,
        0x0380_0000 | u32::from(medic + 1)
    );
    assert!(matches!(
        fallen.target.runtime.unwrap().phase,
        development_target::BotPhase::Dead
    ));
    assert!(fallen.downed.is_none(), "final, not a down");
    assert!(engine.bot_registry.bots[&(medic + 4)].downed.is_some());
    assert_eq!(
        engine.active.as_ref().unwrap().pending_shared.len(),
        shared + 2
    );
    assert!(engine.active.as_ref().unwrap().reward_statistics.is_empty());
    assert!(engine.pending_reward_batch().is_empty());
    tick(&mut engine, 1050);
    assert_eq!(records(&engine, "out_of_bounds_death").len(), 2);
}

/// Every player's client reports a position outside in the same tick.
fn all_outside(engine: &mut Engine<Vec<u8>>, dying: usize, position: CharacterPosition) {
    let mut left = dying;
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        let life = Some((engine.round_number, 1));
        actor.bounds_watch = Watch {
            life,
            since: at(0),
            entered: true,
        };
        if left > 0 {
            left -= 1;
            actor.tracking.server_position(
                position,
                player_tracking::PositionOrigin::ClientReported,
                1000,
            );
        }
    }
}

#[test]
fn many_players_outside_in_one_tick_all_die_without_failing_it() {
    // The kill box, then the map border. 12 of 12 is what a headless harness
    // hit; 5 of 32 is the fewest a full large world needs.
    for (humans, dying) in [(12, 12), (32, 5), (32, 32)] {
        for (mut engine, position, cause) in [
            (world(), point(100., -301., 100.), "kill_box"),
            (bordered("1"), point(250., 3., 100.), "map_border"),
        ] {
            crate::direct_replies::tests::add_humans(&mut engine, humans);
            all_outside(&mut engine, dying, position);
            engine.enable_world_ticks();
            let mut messages = Vec::new();
            for ms in (1000..2500).step_by(50) {
                let reply = engine.tick_world(at(ms), 1, format!("synthetic-{ms}"));
                assert!(reply.ok, "{cause} {dying}/{humans}: {:?}", reply.error);
                assert!(reply.messages.len() <= 128);
                messages.extend(reply.messages);
            }
            // Each death once, and its 2.12 scoreboard row once per player.
            let deaths = records(&engine, "out_of_bounds_death");
            assert_eq!(deaths.len(), dying);
            assert!(deaths.iter().all(|row| row["cause"] == cause));
            for actor in engine.active.iter().chain(engine.peers.values()) {
                let rows = messages
                    .iter()
                    .filter(|m| m.reservation_id == actor.reservation.id)
                    .filter(|m| m.payload_hex.starts_with("0215"));
                assert_eq!(rows.count(), dying, "{cause} {dying}/{humans}");
            }
        }
    }
}
