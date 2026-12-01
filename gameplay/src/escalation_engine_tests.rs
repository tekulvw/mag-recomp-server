//! A synthetic three-team Escalation world on protocol 1793, driven through
//! the engine: a profile with an `escalation_config`, client objective
//! requests, round ticks, ScoreChange and EndOfGame publications and the
//! late-join objective bootstrap. Synthetic values only.
use crate::escalation_objectives::NO_TEAM;
use crate::match_flow::Publication;
use crate::protocol::{self, EndOfGame, ScoreChange, ScoreChangeReason};
use crate::protocol_v212::OptIn;
use crate::protocol_v212::live::LiveConfig;
use crate::protocol_v212::live_objects::BitIn;
use crate::replication::{CharacterPosition, ObjectiveState};
use crate::teams::TeamCount;
use crate::{BRIDGE_VERSION, CharacterLife, Engine, Request, Response, player_tracking};
use serde_json::{Value, json};
use std::time::Duration;

/// Slots 0, 1 and 2 play factions 2, 0 and 1. Team 2 starts with 45 points.
const FACTIONS: [u8; 3] = [2, 0, 1];
const POINTS: [i16; 3] = [800, 800, 45];
/// The 2.12 client's objective handles (type 13; the engine's 12).
const A: u32 = 0x0d80_0001;
const B: u32 = 0x0d80_0002;
const C: u32 = 0x0d80_0003;
const D: u32 = 0x0d80_0004;
const MARKER: u32 = 0x0d80_0005;

struct World {
    dir: std::path::PathBuf,
}
impl World {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mag-synthetic-escalation-engine-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        Self { dir }
    }
    fn write(&self, name: &str, value: Value) -> std::path::PathBuf {
        let path = self.dir.join(name);
        std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        path
    }
    fn engine(&self) -> Engine<Vec<u8>> {
        let location =
            json!([{"index":0,"token":7,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}]);
        let two = self.write("two.json", json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC two teams",
            "active":{"map_name":"synthetic_home_1","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":0,"auto_assign_teams":true,"team_capacity":1,"squad_capacity":1,
                "attacking_faction":0,"has_bunkers":false,"has_objectives":false},
            "maps":[{"name":"synthetic_home_1","owner_faction":1,"spawn_count":1,"locations":location,
                "squads":[{"index":0,"team":0,"platoon":0,"squad":0,"faction":null,"available":[0],"default_spawn":0},
                {"index":16,"team":1,"platoon":0,"squad":0,"faction":1,"available":[0],"default_spawn":0}]}]
        }));
        let squads: Vec<_> = (0..3_usize)
            .flat_map(|side| (0..4_usize).map(move |k| (side, k)))
            .map(|(side, k)| {
                json!({"index":side * 16 + k,"team":side,"platoon":0,"squad":k,
                "faction":FACTIONS[side],"available":[0],"default_spawn":0})
            })
            .collect();
        let spawns = self.write("escalation-spawns.json", json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC escalation",
            "active":{"map_name":"synthetic_escalation","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":4,"auto_assign_teams":true,"team_capacity":32,"squad_capacity":8,
                "factions":FACTIONS,"spawn_wave_ms":[20000,20000,20000],
                "initial_spawn_delay_ms":[15000,15000,15000],"maximum_points":POINTS,
                "has_bunkers":false,"has_objectives":false},
            "maps":[{"name":"synthetic_escalation","owner_faction":1,"spawn_count":1,
                "locations":location,"squads":squads}]
        }));
        let mut config = crate::escalation_config::tests::synthetic();
        config["rules"]["starting_points"] = json!(POINTS);
        let config = self.write("escalation-config.json", config);
        let registry = crate::match_profiles::Registry::load(self.write(
            "profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[
                {"profile_id":"escalation-synthetic","spawn_catalog":spawns,
                    "escalation_config":config},
                {"profile_id":"sabotage","spawn_catalog":two.clone()}
            ]}),
        ))
        .unwrap();
        let resources = crate::EngineResources::for_application(
            crate::resources::tests::retail_items(),
            crate::spawn_catalog::SpawnCatalog::load(two).unwrap(),
            None,
            crate::resources::tests::wire_profiles(),
            20231,
        )
        .unwrap();
        Engine::from_resources(Vec::new(), 1_000_000, resources)
            .with_match_profiles(registry)
            .unwrap()
    }
}
impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ok(response: Response) -> Response {
    assert!(response.ok, "{:?}", response.error);
    response
}
fn at(ms: u64) -> Duration {
    Duration::from_millis(ms)
}
fn reservation(player: u16) -> String {
    format!("synthetic-reservation-{player:04}")
}

/// A configured 1793 Escalation world with one ready human per team:
/// player `t` plays team `t`.
fn started_world(world: &World) -> Engine<Vec<u8>> {
    started_world_with(world, LiveConfig::default())
}
/// [`started_world`] with these 2.12 settings.
fn started_world_with(world: &World, live: LiveConfig) -> Engine<Vec<u8>> {
    let mut engine = world.engine();
    engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), live);
    ok(engine.handle(
        Request::SelectMatchProfile {
            v: BRIDGE_VERSION,
            request_id: "select".into(),
            formation_id: "formation-escalation".into(),
            profile_id: "escalation-synthetic".into(),
        },
        Duration::ZERO,
        1,
    ));
    ok(engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "configure".into(),
            minimum_players: 3,
            minimum_players_per_team: [1, 1, 1].into(),
            maximum_players: 32,
            application_id: 20231,
            protocol: Some(1793),
        },
        Duration::ZERO,
        1,
    ));
    assert!(engine.escalation.is_some());
    // These clients never receive a GameState; release gameplay replies at
    // once instead of holding them for one.
    engine.v212_holds = None;
    assert_eq!(engine.wire_profile.team_count(), TeamCount::THREE);
    for (player, faction) in FACTIONS.into_iter().enumerate() {
        let player = player as u16;
        ok(engine.handle(
            Request::Reserve {
                v: BRIDGE_VERSION,
                request_id: format!("reserve-{player}"),
                reservation_id: reservation(player),
                world_id: 1,
                player_id: player,
                account_id: u32::from(player) + 1,
                session_key: "aaaaaaaaaaaaaaaa".into(),
                access_key: "bbbbbbbbbbbbbbbb".into(),
                character: serde_json::from_value(json!({"name":format!("Synthetic {player}"),
                    "faction":faction,"head":0,"voice":0,"universe_id":26}))
                .unwrap(),
            },
            Duration::ZERO,
            1,
        ));
    }
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        assert_eq!(actor.team(), actor.reservation.player as u8);
        actor.ready_for_updates = true;
        actor.entered_game = true;
        actor.initial_objects = Some(Vec::new());
        actor.objective_delta = Some(Vec::new());
        actor.life = CharacterLife::Alive {
            generation: 1,
            health_quarter_points: 400,
        };
    }
    engine.match_started = true;
    engine.match_epoch = Some(Duration::ZERO);
    engine
}

/// Put `player` on the ground at `x` (the synthetic points are 5 m spheres
/// at x = 100 × index).
fn stand(engine: &mut Engine<Vec<u8>>, player: u16, x: f32) {
    let actor = engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.player == player)
        .unwrap();
    actor.tracking.server_position(
        CharacterPosition { x, y: 0., z: 0. },
        player_tracking::PositionOrigin::ServerSpawn,
        0,
    );
}

/// `player` sends an objective request on `target`; the reply's kind.
fn request(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    target: u32,
    kind: protocol::ObjectiveInteractionKind,
    now: Duration,
) -> protocol::ObjectiveInteractionKind {
    let payload = protocol::ObjectiveInteraction {
        target_object_id: target,
        kind,
        actor_index: player,
        trigger_index: 0,
    }
    .encode();
    let response = ok(engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: "event".into(),
            reservation_id: reservation(player),
            world_id: 1,
            player_id: player,
            transport: crate::Transport::Tcp,
            direction: crate::Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(&payload),
        },
        now,
        1,
    ));
    let replies: Vec<_> = response
        .messages
        .iter()
        .filter(|m| m.player_id == player)
        .filter_map(|m| {
            match protocol::GameMessage::decode(&protocol::decode_hex(&m.payload_hex)).ok()? {
                protocol::GameMessage::ObjectiveInteraction(reply)
                    if reply.target_object_id == target =>
                {
                    Some(reply.kind)
                }
                _ => None,
            }
        })
        .collect();
    assert_eq!(
        replies.len(),
        1,
        "{:?} {:?}",
        response.messages,
        String::from_utf8(engine.writer.clone())
            .unwrap()
            .lines()
            .rev()
            .take(6)
            .map(|l| l.chars().take(600).collect::<String>())
            .collect::<Vec<_>>()
    );
    replies[0]
}

/// Every application notice queued for `player`, taken from its queue.
fn notices(engine: &mut Engine<Vec<u8>>, player: u16) -> Vec<Vec<u8>> {
    let actor = engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.player == player)
        .unwrap();
    actor
        .pending_notifications
        .drain(..)
        .filter_map(|p| match p {
            Publication::Application(bytes) => Some(bytes),
            Publication::Replication(_) => None,
        })
        .collect()
}
fn score(engine: &Engine<Vec<u8>>, team: u8, points: i16, reason: ScoreChangeReason) -> Vec<u8> {
    ScoreChange {
        team,
        points,
        reason,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap()
}
fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    String::from_utf8(engine.writer.clone())
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|record| record["op"] == op)
        .collect()
}

/// (index, state, actor, owner, controller) of every row of the engine's
/// three-team objective control pages.
fn control_rows(engine: &Engine<Vec<u8>>, pages: &[Vec<u8>]) -> Vec<(u16, u8, u16, u8, u8)> {
    let mut rows = Vec::new();
    for page in pages {
        let mut bits = BitIn::new(page);
        let mut header = engine.wire_profile.header_bits();
        while header > 0 {
            let width = header.min(32);
            bits.read(width).unwrap();
            header -= width;
        }
        while bits.read(1).unwrap() == 1 {
            let index = bits.read(16).unwrap() as u16;
            let mut row = (index, 0, 0, 0, 0);
            for field in 0..11 {
                if bits.read(1).unwrap() == 0 {
                    continue;
                }
                match field {
                    2 => {
                        row.1 = bits.read(8).unwrap() as u8;
                        bits.read(32).unwrap();
                        row.2 = bits.read(16).unwrap() as u16;
                        row.3 = bits.read(8).unwrap() as u8;
                        row.4 = bits.read(8).unwrap() as u8;
                    }
                    3 | 4 | 9 | 10 => {
                        bits.read(32).unwrap();
                    }
                    6 => {
                        bits.read(8).unwrap();
                    }
                    _ => panic!("unexpected objective field {field}"),
                }
            }
            rows.push(row);
        }
    }
    rows
}

#[test]
fn an_escalation_world_runs_captures_bleed_escalation_reset_and_a_win() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate, Nak};
    let world = World::new();
    let mut engine = started_world(&world);
    engine.tick_match_clock(at(0), 1).unwrap();
    assert_eq!(engine.round.scores, Some(POINTS.into()));
    let initial = notices(&mut engine, 0);
    for (team, points) in POINTS.into_iter().enumerate() {
        assert!(initial.contains(&score(
            &engine,
            team as u8,
            points,
            ScoreChangeReason::Initial
        )));
    }
    // The bots see the board: A, B, C open, D locked.
    let board = engine.bot_escalation_board().unwrap().clone();
    assert!(board.points[3].locked);
    assert_eq!(board.points[0].center, [100., 0., 0.]);

    // Out of A's trigger the request is refused; inside it, accepted.
    stand(&mut engine, 0, 90.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(500)), Nak);
    assert_eq!(
        engine.last_gameplay_denial,
        Some("escalation_point_out_of_range")
    );
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1_000)), Ack);
    // Not a capture point: refused.
    assert_eq!(request(&mut engine, 0, MARKER, Activate, at(1_100)), Nak);
    engine.tick_match_clock(at(4_000), 1).unwrap();
    engine.tick_match_clock(at(24_000), 1).unwrap();
    let a = records(&engine, "escalation_objectives")
        .into_iter()
        .flat_map(|r| r["objectives"].as_array().unwrap().clone())
        .rfind(|o| o["object_index"] == 1)
        .unwrap();
    assert_eq!(
        (
            a["state"].clone(),
            a["owner"].clone(),
            a["controller"].clone()
        ),
        (json!(ObjectiveState::Completed as u8), json!(0), json!(0))
    );
    notices(&mut engine, 0);
    // One hold: team 0 bleeds 15 after 15 s, with reason 4.
    engine.tick_match_clock(at(38_999), 1).unwrap();
    assert!(notices(&mut engine, 0).is_empty());
    engine.tick_match_clock(at(39_000), 1).unwrap();
    assert_eq!(
        notices(&mut engine, 1),
        [score(&engine, 0, 785, ScoreChangeReason::TimedBleed)]
    );

    // A second hold escalates: A to C lock, D opens for team 0 5 s later.
    stand(&mut engine, 0, 200.);
    assert_eq!(request(&mut engine, 0, B, Activate, at(40_000)), Ack);
    engine.tick_match_clock(at(43_000), 1).unwrap();
    engine.tick_match_clock(at(63_000), 1).unwrap();
    assert!(matches!(
        engine.escalation.as_ref().unwrap().game().phase(),
        crate::escalation_rules::Phase::Opening {
            team: 0,
            at_ms: 68_000
        }
    ));
    // During the delay the bots already head for D.
    assert_eq!(engine.bot_escalation_board().unwrap().holder(), Some(0));
    stand(&mut engine, 1, 400.);
    assert_eq!(request(&mut engine, 1, D, Activate, at(65_000)), Nak);
    engine.tick_match_clock(at(68_000), 1).unwrap();

    // A late joiner's bootstrap shows the owners: A and B team 0 (locked),
    // C locked unowned, D open and owned by team 0.
    let (pages, count) = engine.escalation_bootstrap(1, 68_000).unwrap().unwrap();
    assert_eq!(count, 10);
    let rows = control_rows(&engine, &pages);
    let row = |index: u16| *rows.iter().find(|r| r.0 == index).unwrap();
    let locked = ObjectiveState::Locked as u8;
    assert_eq!((row(1).1, row(1).3), (locked, 0));
    assert_eq!((row(2).1, row(2).3), (locked, 0));
    assert_eq!((row(3).1, row(3).3, row(3).4), (locked, NO_TEAM, NO_TEAM));
    assert_eq!(
        (row(4).1, row(4).3, row(4).4),
        (ObjectiveState::Deactivated as u8, 0, 0)
    );
    // The helicopter spawns start with team 2's owner; the marker completed.
    assert_eq!(row(6).3, 2);
    assert_eq!(row(5).1, ObjectiveState::Completed as u8);

    // Team 1 captures D: team 0 gets the one-time change (reason 3) and every
    // point returns to its start.
    notices(&mut engine, 1);
    assert_eq!(request(&mut engine, 1, D, Activate, at(70_000)), Ack);
    engine.tick_match_clock(at(73_000), 1).unwrap();
    engine.tick_match_clock(at(103_000), 1).unwrap();
    let team0 = engine.round.scores.unwrap()[0];
    let published = notices(&mut engine, 1);
    assert!(
        published.contains(&score(
            &engine,
            0,
            team0,
            ScoreChangeReason::PrimaryObjective
        )),
        "{published:?}"
    );
    let game = engine.escalation.as_ref().unwrap();
    assert_eq!(game.game().phase(), crate::escalation_rules::Phase::Sub);
    let reset = records(&engine, "escalation_event");
    assert!(
        reset
            .iter()
            .any(|r| r["event"] == "primary_captured" && r["holder"] == 0 && r["team"] == 1)
    );
    let (pages, _) = engine.escalation_bootstrap(1, 103_000).unwrap().unwrap();
    let rows = control_rows(&engine, &pages);
    let a = rows.iter().find(|r| r.0 == 1).unwrap();
    assert_eq!((a.1, a.3), (ObjectiveState::Neutral as u8, NO_TEAM));

    // Team 2 takes C and bleeds its 45 points to 0: it wins after the 2 s
    // end-game delay.
    stand(&mut engine, 2, 300.);
    assert_eq!(request(&mut engine, 2, C, Activate, at(104_000)), Ack);
    engine.tick_match_clock(at(107_000), 1).unwrap();
    engine.tick_match_clock(at(127_000), 1).unwrap();
    notices(&mut engine, 0);
    engine.tick_match_clock(at(172_000), 1).unwrap();
    assert_eq!(engine.round.scores.unwrap()[2], 0);
    let outcome = engine.round.outcome.clone().unwrap();
    assert_eq!((outcome.winner, outcome.deadline), (2, at(174_000)));
    assert!(!outcome.finalized);
    let end = EndOfGame {
        winning_team: 2,
        major_victory: outcome.major,
        end_time_ms: 174_000,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    let published = notices(&mut engine, 0);
    assert!(published.contains(&end), "{published:?}");
    assert_eq!(
        engine.match_terminal.as_ref().unwrap().reason,
        "team_2_victory"
    );
    // Requests after the end are refused; the round finalizes at its end.
    stand(&mut engine, 1, 100.);
    assert_eq!(request(&mut engine, 1, A, Activate, at(173_000)), Nak);
    engine.tick_match_clock(at(174_000), 1).unwrap();
    assert!(engine.round.outcome.as_ref().unwrap().finalized);
}

/// SYNTHETIC: with `MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD` naming B (objective
/// 2 here) for team 2, B starts held by team 2 and its bleed runs; one human
/// of team 2 capturing A then makes two holds and D's opening is scheduled
/// 5 s later. An index that is not A, B or C refuses the world.
#[test]
fn a_dev_prehold_lets_one_human_escalate() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate};
    let world = World::new();
    let live = LiveConfig::default()
        .with_dev_escalation_prehold(Some("2:2"))
        .unwrap();
    let mut engine = started_world_with(&world, live);
    let configured = records(&engine, "match_configured");
    assert_eq!(
        configured.last().unwrap()["v212_dev_escalation_prehold"],
        "2:2"
    );
    engine.tick_match_clock(at(0), 1).unwrap();
    let b = records(&engine, "escalation_objectives")
        .into_iter()
        .flat_map(|r| r["objectives"].as_array().unwrap().clone())
        .rfind(|o| o["object_index"] == 2)
        .unwrap();
    assert_eq!(
        (
            b["state"].clone(),
            b["owner"].clone(),
            b["controller"].clone()
        ),
        (json!(ObjectiveState::Completed as u8), json!(2), json!(2))
    );
    assert_eq!(
        engine.bot_escalation_board().unwrap().points[1].owner,
        Some(2)
    );
    notices(&mut engine, 2);
    engine.tick_match_clock(at(15_000), 1).unwrap();
    assert!(notices(&mut engine, 2).contains(&score(
        &engine,
        2,
        30,
        ScoreChangeReason::TimedBleed
    )));

    stand(&mut engine, 2, 100.);
    assert_eq!(request(&mut engine, 2, A, Activate, at(16_000)), Ack);
    engine.tick_match_clock(at(19_000), 1).unwrap();
    engine.tick_match_clock(at(39_000), 1).unwrap();
    assert!(matches!(
        engine.escalation.as_ref().unwrap().game().phase(),
        crate::escalation_rules::Phase::Opening {
            team: 2,
            at_ms: 44_000
        }
    ));
    engine.tick_match_clock(at(44_000), 1).unwrap();
    assert_eq!(
        engine.escalation.as_ref().unwrap().game().phase(),
        crate::escalation_rules::Phase::Primary { holder: 2 }
    );

    // D (objective 4) cannot be preheld.
    let live = LiveConfig::default()
        .with_dev_escalation_prehold(Some("2:4"))
        .unwrap();
    assert_eq!(
        engine.fresh_escalation_with(live.dev).err(),
        Some("escalation_prehold_not_a_sub_objective")
    );
}

#[test]
fn kills_of_both_enemy_factions_earn_enemy_faction_killer() {
    use crate::escalation_match_flow::stat;
    let world = World::new();
    let mut engine = started_world(&world);
    engine.tick_match_clock(at(0), 1).unwrap();
    for victim_team in [1, 2] {
        for _ in 0..10 {
            engine.escalation_kill(0, 0, victim_team);
        }
    }
    let killer = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find(|a| a.reservation.player == 0)
        .unwrap();
    assert_eq!(
        killer.reward_statistics.get(&stat::ENEMY_FACTION_KILLER),
        Some(&1)
    );
    assert_eq!(killer.reward_statistics.get(&stat::EFK_RIBBONS), Some(&1));
}

#[test]
fn profiles_bind_their_escalation_config_to_three_team_worlds() {
    let world = World::new();
    let engine = started_world(&world);
    let configured = records(&engine, "match_configured").pop().unwrap();
    assert_eq!(configured["escalation_rules"], json!(true));
    // A two-team profile may not name an Escalation config.
    let config = world.dir.join("escalation-config.json");
    let two = world.dir.join("two.json");
    let refused = crate::match_profiles::Registry::load(world.write(
        "refused.json",
        json!({"format":"mag_match_profiles_v1","profiles":[
            {"profile_id":"sabotage","spawn_catalog":two,"escalation_config":config}]}),
    ));
    assert!(
        refused
            .err()
            .unwrap()
            .to_string()
            .contains("escalation_config_requires_three_faction_profile")
    );
    // A config for another map is refused at load.
    let mut other = crate::escalation_config::tests::synthetic();
    other["map_name"] = json!("another_map");
    other["rules"]["starting_points"] = json!(POINTS);
    let other = world.write("other-config.json", other);
    let spawns = world.dir.join("escalation-spawns.json");
    let refused = crate::match_profiles::Registry::load(world.write(
        "mismatch.json",
        json!({"format":"mag_match_profiles_v1","profiles":[
            {"profile_id":"escalation","spawn_catalog":spawns,"escalation_config":other}]}),
    ));
    assert!(
        refused
            .err()
            .unwrap()
            .to_string()
            .contains("escalation_config_profile_mismatch")
    );
}

#[test]
fn bots_standing_on_a_point_capture_it_through_the_rules() {
    let mut engine = crate::bot_registry::three_team_tests::engine("Escalation Bots");
    engine
        .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
        .unwrap();
    // Team 0's first bot stands at (2, 0, 2): put A there, 1 m wide, and the
    // other points far away.
    let mut config = crate::escalation_config::tests::synthetic();
    config["map_name"] = json!("synthetic_arena");
    config["objectives"]["a"]["position"] = json!([2.0, 0.0, 2.0]);
    config["objectives"]["a"]["maximum_distance_m"] = json!(1.0);
    engine.escalation_config = Some(std::sync::Arc::new(
        crate::escalation_config::Config::from_json(&config.to_string()).unwrap(),
    ));
    engine.escalation = engine.fresh_escalation().unwrap();
    engine.wire_profile = engine
        .wire_profile
        .with_team_count(TeamCount::THREE)
        .unwrap();
    {
        let config = engine.bot_registry.config.as_mut().unwrap();
        config.autonomous = true;
        let mut policy = crate::bot_objectives::ObjectivePolicy::bundled();
        policy.interactions_enabled = true;
        config.objective_policy = Some(policy);
    }
    for bot in engine.bot_registry.bots.values_mut() {
        let runtime = bot.target.runtime.as_mut().unwrap();
        let p = runtime.position;
        runtime.physics_motion = Some(crate::bot_physics::Motion {
            position: [p.x, p.y, p.z].map(f64::from),
            vertical_velocity: 0.0,
            slide_velocity: [0.0; 2],
            grounded: true,
            blocked: false,
        });
    }
    engine.match_started = true;
    engine.match_epoch = Some(Duration::ZERO);
    // The first tick starts the match and hands the bots its board; the next
    // one has the bot on A capture it.
    engine.tick_match_clock(at(0), 1).unwrap();
    assert!(engine.bot_escalation_board().is_some());
    engine.tick_match_clock(at(100), 1).unwrap();
    let a = crate::escalation_config::Token(0xa1);
    let point = engine.escalation.as_ref().unwrap().game().point(a).unwrap();
    let holder = point.holder().unwrap();
    assert_eq!(holder.team, 0);
    let actions = records(&engine, "bot_objective_action");
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0]["objective"], 1);
    // The board shows team 0 capturing A, so team 0 has nothing more to ask.
    engine.tick_match_clock(at(200), 1).unwrap();
    assert_eq!(records(&engine, "bot_objective_action").len(), 1);
    // The hold runs on its own after 3 s and A completes for team 0.
    engine.tick_match_clock(at(3_100), 1).unwrap();
    engine.tick_match_clock(at(23_100), 1).unwrap();
    let point = engine.escalation.as_ref().unwrap().game().point(a).unwrap();
    assert_eq!(point.held_by(), Some(0));
    assert_eq!(
        engine.bot_escalation_board().unwrap().points[0].owner,
        Some(0)
    );
}

/// One 2.12 client message from `player`, as the bridge forwards it.
fn client(engine: &mut Engine<Vec<u8>>, player: u16, payload: &[u8], now: Duration) -> Response {
    let response = engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: "event".into(),
            reservation_id: reservation(player),
            world_id: 1,
            player_id: player,
            transport: crate::Transport::Tcp,
            direction: crate::Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(payload),
        },
        now,
        1,
    );
    assert!(
        response.ok,
        "player {player} {:02x?}: {:?}",
        &payload[..2],
        response.error
    );
    response
}

/// A 2.12 owner Character update: the engine's client form, in 2.12 numbering.
fn character_update(
    engine: &Engine<Vec<u8>>,
    player: u16,
    sequence: u32,
    now: Duration,
    position: CharacterPosition,
) -> Vec<u8> {
    let fields = player_tracking::ClientCharacterFields {
        state: Some(crate::replication::CharacterState {
            state: 0,
            stance: 0,
            user_data: [0; 3],
        }),
        position: Some(position),
        ..Default::default()
    };
    let v1 = crate::replication::multiplayer::CharacterOwnerDelta {
        sequence,
        timestamp_ms: now.as_millis() as u32,
        player,
        fields: &fields,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    let config = engine.v212.unwrap().config();
    let done = crate::protocol_v212::live_objects::to_v212(
        &v1,
        config.squad_entries,
        u32::MAX,
        &config.indices,
    );
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    done.bytes
}

/// A configured 1793 Escalation world, nobody admitted yet, with the live
/// GameState hold.
fn configured_world(world: &World) -> Engine<Vec<u8>> {
    let mut engine = world.engine();
    // Room for the events log of a minute of play.
    engine.max_log = 1 << 30;
    engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default());
    ok(engine.handle(
        Request::SelectMatchProfile {
            v: BRIDGE_VERSION,
            request_id: "select".into(),
            formation_id: "formation-escalation".into(),
            profile_id: "escalation-synthetic".into(),
        },
        Duration::ZERO,
        1,
    ));
    ok(engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "configure".into(),
            minimum_players: 3,
            minimum_players_per_team: [1, 1, 1].into(),
            maximum_players: 32,
            application_id: 20231,
            protocol: Some(1793),
        },
        Duration::ZERO,
        1,
    ));
    engine
}

/// Reserve `player` with `faction` and walk the 2.12 join: ProtocolInfo, a
/// time request, the claim, ClientReady, the GameState delay and EnterGame.
/// The claim's and EnterGame's responses.
fn join(engine: &mut Engine<Vec<u8>>, player: u16, faction: u8, start: u64) -> [Response; 2] {
    use crate::protocol_v212::first_match;
    ok(engine.handle(
        Request::Reserve {
            v: BRIDGE_VERSION,
            request_id: format!("reserve-{player}"),
            reservation_id: reservation(player),
            world_id: 1,
            player_id: player,
            account_id: u32::from(player) + 1,
            session_key: "aaaaaaaaaaaaaaaa".into(),
            access_key: "bbbbbbbbbbbbbbbb".into(),
            character: serde_json::from_value(json!({"name":format!("Synthetic {player}"),
                "faction":faction,"head":0,"voice":0,"universe_id":26}))
            .unwrap(),
        },
        at(start),
        1,
    ));
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    let info = protocol::ProtocolInfo {
        protocol: 1793,
        build: 0,
    }
    .encode();
    client(engine, player, &info, at(start));
    client(engine, player, &[0x00, 0x0b, 0, 0, 0, 1], at(start));
    let identity = [0x42; 36];
    let claim = first_match::ClaimReservation {
        np_identity: &identity,
        clan: b"",
        public_key: b"pk",
        private_key: b"vk",
        symmetric_key: b"sk",
        voice_port_available: false,
        console_open_psid: first_match::ConsoleOpenPsid::from_bytes([7; 16]),
    }
    .encode(opt_in)
    .unwrap();
    let claimed = client(engine, player, &claim, at(start));
    client(engine, player, &[0x00, 0x06, 0x80], at(start + 10));
    client(engine, player, &[0x00, 0x0b, 0, 0, 0, 2], at(start + 1_500));
    let entered = client(engine, player, &[0x00, 0x07], at(start + 1_600));
    [claimed, entered]
}

#[test]
fn a_2_12_client_joins_an_escalation_world_and_reports_its_character() {
    let world = World::new();
    let mut engine = configured_world(&world);
    join(&mut engine, 0, FACTIONS[0], 0);
    // The client's own Character reports, as live sends them after EnterGame.
    for (k, now) in (1_700..4_000).step_by(100).enumerate() {
        let update = character_update(
            &engine,
            0,
            k as u32 + 1,
            at(now),
            CharacterPosition {
                x: 2. + k as f32 * 0.1,
                y: 0.,
                z: 2.,
            },
        );
        client(&mut engine, 0, &update, at(now));
        engine.tick_match_clock(at(now), 1).unwrap();
    }
    assert!(records(&engine, "gameplay_event_refused").is_empty());
}

/// One v1.0 client message body under its 2.12 number.
fn renumbered(message: crate::protocol_v212::Message, body: &[u8]) -> Vec<u8> {
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    let mut bytes = message.v212_id(opt_in).to_be_bytes().to_vec();
    bytes.extend(body);
    bytes
}

#[test]
fn three_2_12_clients_spawn_capture_shoot_die_and_respawn_in_escalation() {
    use crate::protocol_v212::Message;
    let world = World::new();
    let mut engine = configured_world(&world);
    for (player, faction) in FACTIONS.into_iter().enumerate() {
        join(&mut engine, player as u16, faction, 0);
    }
    let mut sequence = [0u32; 3];
    let mut report = |engine: &mut Engine<Vec<u8>>, player: u16, now: u64, x: f32| {
        sequence[usize::from(player)] += 1;
        let update = character_update(
            engine,
            player,
            sequence[usize::from(player)],
            at(now),
            CharacterPosition { x, y: 0., z: 0. },
        );
        client(engine, player, &update, at(now));
    };
    for now in (1_700..2_000).step_by(100) {
        for player in 0..3 {
            report(&mut engine, player, now, 2.);
        }
        engine.tick_match_clock(at(now), 1).unwrap();
    }
    // Every client picks the spawn point and confirms its respawn.
    for player in 0..3 {
        client(
            &mut engine,
            player,
            &renumbered(Message::CharacterSpawnSelection, &0u16.to_be_bytes()),
            at(2_000),
        );
        client(
            &mut engine,
            player,
            &renumbered(Message::ConfirmRespawn, &[]),
            at(2_000),
        );
    }
    for now in (2_100..20_000).step_by(100) {
        for player in 0..3 {
            report(&mut engine, player, now, 2.);
        }
        engine.tick_match_clock(at(now), 1).unwrap();
    }
    let alive: Vec<_> = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .map(|a| (a.reservation.player, a.life.is_alive()))
        .collect();
    assert!(alive.iter().all(|(_, alive)| *alive), "{alive:?}");
    // Player 0 walks onto A and activates it.
    for (k, now) in (20_000..20_500).step_by(100).enumerate() {
        stand(&mut engine, 0, 100.);
        report(&mut engine, 0, now, 100. + k as f32 * 0.01);
        engine.tick_match_clock(at(now), 1).unwrap();
    }
    let activate = protocol::ObjectiveInteraction {
        target_object_id: A,
        kind: protocol::ObjectiveInteractionKind::Activate,
        actor_index: 0,
        trigger_index: 0,
    }
    .encode();
    client(&mut engine, 0, &activate, at(20_500));
    for now in (20_600..45_000).step_by(100) {
        report(&mut engine, 0, now, 100.);
        for player in 1..3 {
            report(&mut engine, player, now, 2.);
        }
        engine.tick_match_clock(at(now), 1).unwrap();
    }
    let a = crate::escalation_config::Token(0xa1);
    let point = engine.escalation.as_ref().unwrap().game().point(a).unwrap();
    assert_eq!(point.held_by(), Some(0));

    // Player 0 shoots player 1 (team 1) at a metre until it dies.
    engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
    for player in 0..3 {
        arm(&mut engine, player);
    }
    stand(&mut engine, 1, 101.);
    let mut now = 45_000;
    while actor(&engine, 1).life.is_alive() {
        assert!(now < 47_000, "{:?}", engine.last_gameplay_denial);
        report(&mut engine, 0, now, 100.);
        report(&mut engine, 1, now, 101.);
        let shot = renumbered(Message::Hit, &hit_body(0x0380_0001, now as u32));
        client(&mut engine, 0, &shot, at(now));
        engine.tick_match_clock(at(now), 1).unwrap();
        now += 100;
    }
    assert_eq!(engine.last_gameplay_denial, None);
    assert!(
        actor(&engine, 0)
            .reward_statistics
            .values()
            .any(|&count| count > 0),
        "{:?}",
        actor(&engine, 0).reward_statistics
    );
    // Player 2 kills itself.
    client(
        &mut engine,
        2,
        &renumbered(Message::KillSelf, &0x0380_0002u32.to_be_bytes()),
        at(now),
    );
    assert!(!actor(&engine, 2).life.is_alive());
    // Both come back on the next waves and play on.
    for player in 1..3 {
        client(
            &mut engine,
            player,
            &renumbered(Message::CharacterSpawnSelection, &0u16.to_be_bytes()),
            at(now + 100),
        );
        client(
            &mut engine,
            player,
            &renumbered(Message::ConfirmRespawn, &[]),
            at(now + 100),
        );
    }
    for t in (now + 200..now + 45_000).step_by(100) {
        for player in 0..3 {
            report(&mut engine, player, t, 2.);
        }
        engine.tick_match_clock(at(t), 1).unwrap();
    }
    for player in 0..3 {
        assert!(actor(&engine, player).life.is_alive(), "player {player}");
    }
}

fn actor(engine: &Engine<Vec<u8>>, player: u16) -> &crate::Active {
    engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find(|a| a.reservation.player == player)
        .unwrap()
}

/// A NetMessageHit body: a primary-gear torso hit on `defender` from a
/// metre away.
fn hit_body(defender: u32, client_data: u32) -> Vec<u8> {
    let mut bytes = vec![0, 0, 3];
    bytes.extend(client_data.to_be_bytes());
    bytes.extend(defender.to_be_bytes());
    for number in [100.0_f32, 1.5, 0.0, 101.0, 1.5, 0.0] {
        bytes.extend(number.to_be_bytes());
    }
    bytes.extend(1000u16.to_be_bytes());
    bytes
}

/// Give `player` the synthetic rifle, loaded and equipped, as the combat
/// fixtures do.
fn arm(engine: &mut Engine<Vec<u8>>, player: u16) {
    let catalog = engine.item_catalog.clone();
    let actor = engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.player == player)
        .unwrap();
    let mut saved = crate::loadouts::SavedLoadouts {
        layout_revision: 0,
        selected_index: 0,
        update_ids: [1; 5],
        inventories: [[None; 22]; 5],
    };
    saved.inventories[0][0] = Some(2);
    saved.inventories[0][12] = Some(3);
    actor.reservation.character.loadouts = Some(Box::new(saved));
    actor.current_inventory_handle = Some(crate::replication::InventoryHandle {
        update_id: 1,
        inventory_index: 0,
    });
    actor.spawned_loadout = Some(
        actor
            .reservation
            .character
            .replication_loadout(&catalog, 0, actor.wire_profile)
            .unwrap(),
    );
    actor.observed_primary = Some(crate::replication::InventoryItem {
        inventory_update_id: 1,
        gear_slot: 0,
        ammo_pool: 0,
        ammo_count: 9,
        reloading: false,
    });
    actor.primary_equipped = true;
}

/// The 2.12 ScoreChanges (team, points, reason) among `response`'s messages
/// for `player`.
fn sent_scores(response: &Response, player: u16) -> Vec<(u8, i16, u8)> {
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    let id = crate::protocol_v212::Message::ScoreChange
        .v212_id(opt_in)
        .to_be_bytes();
    response
        .messages
        .iter()
        .filter(|m| m.player_id == player)
        .map(|m| protocol::decode_hex(&m.payload_hex))
        .filter(|bytes| bytes.len() == 5 && bytes[..2] == id)
        .map(|bytes| {
            let mut bits = BitIn::new(&bytes);
            bits.read(16).unwrap();
            let team = bits.read(2).unwrap() as u8;
            let points = bits.read(16).unwrap() as u16 as i16;
            (team, points, bits.read(3).unwrap() as u8)
        })
        .collect()
}

/// Every team's points as Initial ScoreChanges, in team order.
fn initial_scores(points: [i16; 3]) -> Vec<(u8, i16, u8)> {
    (0..3)
        .map(|team| {
            (
                team,
                points[usize::from(team)],
                ScoreChangeReason::Initial as u8,
            )
        })
        .collect()
}

#[test]
fn escalation_game_info_and_round_start_give_2_12_clients_every_teams_points() {
    use crate::protocol_v212::{Message, first_match};
    let world = World::new();
    let mut engine = configured_world(&world);
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    for (player, faction) in FACTIONS.into_iter().enumerate() {
        let [claimed, entered] = join(&mut engine, player as u16, faction, 0);
        // GameInfo carries the three maximum and current points in team order
        // (the client's GameInfo members +0x40 and +0x46), as big-endian i16s
        // after the level name, the two u32s and the four team bytes.
        let wire = protocol::decode_hex(&claimed.messages[0].payload_hex);
        let info = first_match::GameInfo::decode(opt_in, &wire).unwrap();
        assert_eq!((info.maximum_points, info.current_points), (POINTS, POINTS));
        let block = 2 + 2 + info.level_name.len() + 4 + 4 + 4;
        let expected: Vec<u8> = POINTS
            .into_iter()
            .chain(POINTS)
            .flat_map(i16::to_be_bytes)
            .collect();
        assert_eq!(wire[block..block + 12], expected[..]);
        // Before the round starts there are no scores to send.
        assert!(sent_scores(&entered, player as u16).is_empty());
    }
    // The round starts with the first life; each client then gets every
    // team's points with reason Initial.
    let mut sequence = [0u32; 3];
    let mut sent: [Vec<_>; 3] = Default::default();
    for now in (1_700..20_000).step_by(100) {
        for player in 0..3_u16 {
            if now == 2_000 {
                client(
                    &mut engine,
                    player,
                    &renumbered(Message::CharacterSpawnSelection, &0u16.to_be_bytes()),
                    at(now),
                );
                client(
                    &mut engine,
                    player,
                    &renumbered(Message::ConfirmRespawn, &[]),
                    at(now),
                );
            }
            sequence[usize::from(player)] += 1;
            let update = character_update(
                &engine,
                player,
                sequence[usize::from(player)],
                at(now),
                CharacterPosition {
                    x: 2.,
                    y: 0.,
                    z: 0.,
                },
            );
            let response = client(&mut engine, player, &update, at(now));
            for (recipient, sent) in (0..3).zip(&mut sent) {
                sent.extend(sent_scores(&response, recipient));
            }
        }
        engine.tick_match_clock(at(now), 1).unwrap();
    }
    assert!(
        engine
            .escalation
            .as_ref()
            .unwrap()
            .game()
            .started_ms()
            .is_some()
    );
    for scores in sent {
        assert_eq!(scores, initial_scores(POINTS));
    }
}

#[test]
fn a_client_entering_a_running_escalation_round_gets_the_current_scores() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate};
    let world = World::new();
    let mut engine = started_world(&world);
    // A joining client's snapshot names the others: give them claims.
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.claimed = Some(crate::Claimed {
            wire: Vec::new(),
            np_identity: [0; 36],
            game_info: protocol::GameInfo {
                client_index: actor.reservation.player,
                level_name: "synthetic_escalation".into(),
                start_time_ms: 0,
                attacking_faction: FACTIONS[0],
                defending_faction: FACTIONS[1],
                maximum_points: [POINTS[0], POINTS[1]],
                current_points: [POINTS[0], POINTS[1]],
                game_type: 4,
            },
        });
    }
    engine.tick_match_clock(at(0), 1).unwrap();
    // Team 0 holds A and bleeds 15.
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1_000)), Ack);
    for now in [4_000, 24_000, 39_000] {
        engine.tick_match_clock(at(now), 1).unwrap();
    }
    let current = [785, POINTS[1], POINTS[2]];
    assert_eq!(engine.round.scores, Some(current.into()));
    // A fourth client joins team 0 mid-round: entering the game sends it
    // every team's current points.
    let [_, entered] = join(&mut engine, 3, FACTIONS[0], 40_000);
    assert_eq!(sent_scores(&entered, 3), initial_scores(current));
    // The next round update has nothing new for it.
    engine.tick_match_clock(at(41_700), 1).unwrap();
    let score_change = 0x0207u16.to_be_bytes();
    assert!(
        notices(&mut engine, 3)
            .iter()
            .all(|n| n[..2] != score_change)
    );
}
