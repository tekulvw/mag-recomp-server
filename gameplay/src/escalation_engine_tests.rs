//! A synthetic three-team Escalation world on protocol 1793, driven through
//! the engine: a profile with an `escalation_config`, client objective
//! requests, round ticks, ScoreChange and EndOfGame publications and the
//! late-join objective bootstrap. Synthetic values only.
use crate::escalation_objectives::{NO_ACTOR, NO_TEAM};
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

pub(crate) struct World {
    dir: std::path::PathBuf,
}
impl World {
    pub(crate) fn new() -> Self {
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
        self.engine_with(None, None)
    }
    /// [`Self::engine`] with this Escalation spawn catalog and config.
    fn engine_with(&self, spawns: Option<Value>, config: Option<Value>) -> Engine<Vec<u8>> {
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
        let spawns = self.write("escalation-spawns.json", spawns.unwrap_or_else(|| json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC escalation",
            "active":{"map_name":"synthetic_escalation","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":4,"auto_assign_teams":true,"team_capacity":32,"squad_capacity":8,
                "factions":FACTIONS,"spawn_wave_ms":[20000,20000,20000],
                "initial_spawn_delay_ms":[15000,15000,15000],"maximum_points":POINTS,
                "has_bunkers":false,"has_objectives":false},
            "maps":[{"name":"synthetic_escalation","owner_faction":1,"spawn_count":1,
                "locations":location,"squads":squads}]
        })));
        let mut config = config.unwrap_or_else(crate::escalation_config::tests::synthetic);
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

#[path = "interdiction_ground_tests.rs"]
pub(crate) mod interdiction_ground;
#[path = "results_hold_tests.rs"]
mod results_hold;
#[path = "round_clock_tests.rs"]
mod round_clock;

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
    request_trigger(engine, player, target, kind, 0, now)
}
fn request_trigger(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    target: u32,
    kind: protocol::ObjectiveInteractionKind,
    trigger: u8,
    now: Duration,
) -> protocol::ObjectiveInteractionKind {
    let response = request_response(engine, player, target, kind, trigger, now);
    reply_kind(&response, player, target)
}
fn request_response(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    target: u32,
    kind: protocol::ObjectiveInteractionKind,
    trigger: u8,
    now: Duration,
) -> Response {
    let payload = protocol::ObjectiveInteraction {
        target_object_id: target,
        kind,
        actor_index: player,
        trigger_index: trigger,
    }
    .encode();
    ok(engine.handle(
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
    ))
}
/// The kind of the one objective reply `response` sent `player`.
fn reply_kind(response: &Response, player: u16, target: u32) -> protocol::ObjectiveInteractionKind {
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
    assert_eq!(replies.len(), 1, "{:?}", response.messages);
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

/// A 2.12 objective row: (index, state, actor, owner, controller).
type Row = (u16, u8, u16, u8, u8);
/// A [`Row`] with its field 6.
type RowF6 = (Row, Option<u8>);

/// (index, state, actor, owner, controller) of every row of the engine's
/// three-team objective control pages.
fn control_rows(engine: &Engine<Vec<u8>>, pages: &[Vec<u8>]) -> Vec<(u16, u8, u16, u8, u8)> {
    control_rows_at(pages, engine.wire_profile.header_bits())
}
fn control_rows_at(pages: &[Vec<u8>], header_bits: usize) -> Vec<(u16, u8, u16, u8, u8)> {
    control_rows_with_f6(pages, header_bits)
        .into_iter()
        .map(|(row, _)| row)
        .collect()
}
/// [`control_rows_at`] with each row's field 6 (`None` when absent).
fn control_rows_with_f6(pages: &[Vec<u8>], header_bits: usize) -> Vec<RowF6> {
    let mut rows = Vec::new();
    for page in pages {
        let mut bits = BitIn::new(page);
        let mut header = header_bits;
        while header > 0 {
            let width = header.min(32);
            bits.read(width).unwrap();
            header -= width;
        }
        while bits.read(1).unwrap() == 1 {
            let index = bits.read(16).unwrap() as u16;
            let mut row = (index, 0, 0, 0, 0);
            let mut f6 = None;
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
                        f6 = Some(bits.read(8).unwrap() as u8);
                    }
                    _ => panic!("unexpected objective field {field}"),
                }
            }
            rows.push((row, f6));
        }
    }
    rows
}

/// A late joiner's actual 2.12 StateActor for synthetic point A.
fn native_a(engine: &Engine<Vec<u8>>, now_ms: u32) -> (u16, u8, u16, u8, u8) {
    let (pages, _) = engine.escalation_bootstrap(1, now_ms).unwrap().unwrap();
    let native: Vec<_> = pages
        .iter()
        .flat_map(|page| engine.v212.unwrap().outbound(page).messages)
        .collect();
    control_rows_at(&native, 151)
        .into_iter()
        .find(|row| row.0 == 1)
        .unwrap()
}

type Sent = Vec<Vec<RowF6>>;
/// The 2.12 rows (with field 6) of a 2.12 update that carries objectives
/// only (type 13); `None` for any other message.
fn objective_update_212(message: &[u8]) -> Option<Vec<RowF6>> {
    use crate::protocol_v212::live_objects::V212_TYPE_BITS;
    let mut bits = BitIn::new(message);
    if bits.read(16).ok()? != 0x0008 {
        return None;
    }
    for width in [32, 32, 16] {
        bits.read(width).ok()?;
    }
    (bits.read(V212_TYPE_BITS).ok()? == 1 << 13)
        .then(|| control_rows_with_f6(&[message.to_vec()], 151))
}
/// [`objective_update_212`] of a queued v1.0 update, as transcoded for 2.12.
fn objective_update(engine: &Engine<Vec<u8>>, packet: &[u8]) -> Option<Vec<RowF6>> {
    let messages = engine.v212.unwrap().outbound(packet).messages;
    let [message] = messages.as_slice() else {
        return None;
    };
    objective_update_212(message)
}
/// The objective updates `player` was sent since the last call, as the 2.12
/// client receives them, one list of rows (with field 6) per update: those
/// `response` (a reply that sent queued state) carried, then those queued.
fn sent_to_after(engine: &mut Engine<Vec<u8>>, response: Option<&Response>, player: u16) -> Sent {
    let mut updates: Sent = response
        .into_iter()
        .flat_map(|r| &r.messages)
        .filter(|m| m.player_id == player && m.plugin_id == 1)
        .filter_map(|m| objective_update_212(&protocol::decode_hex(&m.payload_hex)))
        .collect();
    loop {
        let actor = engine
            .active
            .iter_mut()
            .chain(engine.peers.values_mut())
            .find(|a| a.reservation.player == player)
            .unwrap();
        let Some(packet) = actor.pending_shared.front().cloned() else {
            break;
        };
        actor.pop_shared();
        updates.extend(objective_update(engine, &packet));
    }
    updates
}
fn sent_to(engine: &mut Engine<Vec<u8>>, player: u16) -> Sent {
    sent_to_after(engine, None, player)
}
/// The objective updates every player was sent since the last call (after
/// `response`), which are the same for every viewer; the rows without
/// field 6.
fn sent_after(engine: &mut Engine<Vec<u8>>, response: Option<&Response>) -> Vec<Vec<Row>> {
    let first = sent_to_after(engine, response, 0);
    for viewer in 1..3 {
        assert_eq!(
            sent_to_after(engine, response, viewer),
            first,
            "viewer {viewer}"
        );
    }
    first
        .into_iter()
        .map(|update| update.into_iter().map(|(row, _)| row).collect())
        .collect()
}
fn sent(engine: &mut Engine<Vec<u8>>) -> Vec<Vec<Row>> {
    sent_after(engine, None)
}
/// `player`'s objective request (which must be acknowledged), then the
/// objective updates every viewer was sent for it.
fn act(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    target: u32,
    kind: protocol::ObjectiveInteractionKind,
    now: Duration,
) -> Vec<Vec<Row>> {
    let response = request_response(engine, player, target, kind, 0, now);
    assert_eq!(
        reply_kind(&response, player, target),
        protocol::ObjectiveInteractionKind::Ack
    );
    sent_after(engine, Some(&response))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Minimap {
    Ally,
    Enemy,
    Contested,
    Neutral,
    Locked,
}
/// How the 2.12 minimap shows a point in `state` owned by `owner` to a
/// viewer of team `viewer` (docs/escalation-gameplay.md, "2.12 wire
/// mapping"): owner-relative for 0, 1, 6 and 8, the contested look for
/// 2-4 and 10-12, inverted for 5 and 7, neutral for 13; 9 takes a two-team
/// colour from field 6.
fn minimap(state: u8, owner: u8, viewer: u8) -> Minimap {
    let own = if owner == viewer {
        Minimap::Ally
    } else {
        Minimap::Enemy
    };
    match state {
        0 | 1 | 6 | 8 => own,
        2..=4 | 10..=12 => Minimap::Contested,
        5 | 7 if own == Minimap::Ally => Minimap::Enemy,
        5 | 7 => Minimap::Ally,
        9 => Minimap::Locked,
        13 => Minimap::Neutral,
        _ => panic!("state {state}"),
    }
}
/// What each of the three viewers' minimaps shows for `row`.
fn minimaps(row: (u16, u8, u16, u8, u8)) -> [Minimap; 3] {
    [0, 1, 2].map(|viewer| minimap(row.1, row.3, viewer))
}

/// Every capture point (A-D, objectives 1-4) row the engine published
/// avoids `states`, and every capture or stop in progress names its actor.
fn assert_capture_rows_avoid(engine: &Engine<Vec<u8>>, states: &[u8]) {
    let rows: Vec<Value> = records(engine, "escalation_objectives")
        .into_iter()
        .flat_map(|r| r["objectives"].as_array().unwrap().clone())
        .filter(|o| (1..=4).contains(&o["object_index"].as_u64().unwrap()))
        .collect();
    assert!(!rows.is_empty());
    for row in rows {
        let state = row["state"].as_u64().unwrap() as u8;
        assert!(!states.contains(&state), "{row}");
        if (2..=4).contains(&state) {
            assert_ne!(row["actor_index"], json!(NO_ACTOR), "{row}");
        }
    }
}

/// The `(expiration, deactivation)` times A's last update carried.
fn times_a(engine: &Engine<Vec<u8>>) -> (u64, u64) {
    let a = records(engine, "escalation_objectives")
        .into_iter()
        .flat_map(|r| r["objectives"].as_array().unwrap().clone())
        .rfind(|o| o["object_index"] == 1)
        .unwrap();
    (
        a["expiration_time_ms"].as_u64().unwrap(),
        a["deactivation_time_ms"].as_u64().unwrap(),
    )
}
/// Whether the 2.12 client offers a member of `team` "deactivate" on a point
/// sent as `row` whose actor is of team `actor`: on Activated (3) only, to a
/// team that is not attacking. With a controller set and an owner, every
/// team but the owner counts as attacking; with a controller and no owner,
/// the controller's; with none, the actor's (docs/escalation-gameplay.md).
fn offers_deactivate((_, state, _, owner, controller): Row, actor: u8, team: u8) -> bool {
    let attacking = match (controller, owner) {
        (NO_TEAM, _) => actor == team,
        (controller, NO_TEAM) => controller == team,
        (_, owner) => owner != team,
    };
    state == 3 && !attacking
}

/// SYNTHETIC: a capture from Neutral goes out as Activating (2) while its
/// capturer holds it and Activated (3) while it runs, with the capturer as
/// actor and neither owner nor controller, and with the end of each part; its
/// completion as two updates, 3 already owned and controlled by the capturer
/// and then held (1), so each team's minimap shows its own colour.
#[test]
fn neutral_capture_sends_a_named_capture_then_a_two_step_hold() {
    use crate::escalation_config::Token;
    use Minimap::*;
    use protocol::ObjectiveInteractionKind::{Activate, Deactivate, Nak};
    let world = World::new();
    let mut engine = started_world(&world);
    engine.tick_match_clock(at(0), 1).unwrap();
    sent(&mut engine);
    assert_eq!(native_a(&engine, 0), (1, 13, NO_ACTOR, NO_TEAM, NO_TEAM));
    stand(&mut engine, 2, 100.);
    let holding = (1, 2, 2, NO_TEAM, NO_TEAM);
    assert_eq!(act(&mut engine, 2, A, Activate, at(1_000)), [[holding]]);
    assert_eq!(times_a(&engine), (4_000, 0));
    assert_eq!(minimaps(holding), [Contested; 3]);
    assert_eq!(native_a(&engine, 1_000), holding);
    engine.tick_match_clock(at(4_000), 1).unwrap();
    let point = engine
        .escalation
        .as_ref()
        .unwrap()
        .game()
        .point(Token(0xa1))
        .unwrap();
    assert_eq!(point.owner(), None);
    assert_eq!(
        point.held_by(),
        None,
        "an unfinished capture is not a settled hold"
    );
    let capturing = (1, 3, 2, NO_TEAM, NO_TEAM);
    assert_eq!(sent(&mut engine), [[capturing]]);
    assert_eq!(times_a(&engine), (24_000, 0));
    assert_eq!(native_a(&engine, 4_000), capturing);
    assert_eq!(minimaps(capturing), [Contested; 3]);
    assert_eq!(
        [0, 1, 2].map(|team| offers_deactivate(capturing, 2, team)),
        [true, true, false]
    );
    // The capturing team cannot stop its own capture.
    assert_eq!(request(&mut engine, 2, A, Deactivate, at(4_100)), Nak);
    assert_eq!(
        engine.last_gameplay_denial,
        Some("escalation_point_own_capture")
    );
    engine.tick_match_clock(at(24_000), 1).unwrap();
    assert_eq!(sent(&mut engine), [[(1, 3, 2, 2, 2)], [(1, 1, 2, 2, 2)]]);
    assert_eq!(minimaps((1, 1, 2, 2, 2)), [Enemy, Enemy, Ally]);
    assert_eq!(native_a(&engine, 24_000), (1, 1, 2, 2, 2));
    assert_eq!(
        engine
            .escalation
            .as_ref()
            .unwrap()
            .game()
            .point(Token(0xa1))
            .unwrap()
            .held_by(),
        Some(2)
    );
    let stages: Vec<_> = records(&engine, "escalation_objectives")
        .into_iter()
        .rev()
        .take(2)
        .map(|r| (r["stage"].clone(), r["objectives"][0]["rule_state"].clone()))
        .collect();
    assert_eq!(
        stages,
        [
            (json!("current"), json!(ObjectiveState::Completed as u8)),
            (json!("settle"), json!(ObjectiveState::Completed as u8))
        ]
    );
    assert_capture_rows_avoid(&engine, &[5, 7]);
}

/// SYNTHETIC: team 2 contests team 0's held A. The capturer's hold goes out
/// as 2, the running capture as 3 and the holder's stop as 4 with the holder
/// as actor, all owned by team 0 with no controller; a late joiner gets the
/// same. A given-up capture and the holder's defence go straight to 1.
#[test]
fn a_contested_point_its_holder_defends_stays_the_holders() {
    use crate::escalation_config::Token;
    use Minimap::*;
    use protocol::ObjectiveInteractionKind::{Activate, Deactivate, Nak, Release};
    let world = World::new();
    let mut engine = started_world(&world);
    engine
        .escalation
        .as_mut()
        .unwrap()
        .set_prehold(vec![(0, Token(0xa1))])
        .unwrap();
    engine.tick_match_clock(at(0), 1).unwrap();
    let held = (1, 1, NO_ACTOR, 0, 0);
    assert_eq!(sent(&mut engine), [[held]]);
    assert_eq!(minimaps(held), [Ally, Enemy, Enemy]);
    stand(&mut engine, 2, 100.);
    stand(&mut engine, 0, 100.);
    let holding = (1, 2, 2, 0, NO_TEAM);
    assert_eq!(act(&mut engine, 2, A, Activate, at(1_000)), [[holding]]);
    assert_eq!(native_a(&engine, 1_000), holding);
    assert_eq!(minimaps(holding), [Contested; 3]);
    // Nobody stops a capture during the capturer's own hold.
    assert_eq!(request(&mut engine, 0, A, Deactivate, at(1_500)), Nak);
    // Given up during that hold: back to team 0's hold, with no banner.
    assert_eq!(
        act(&mut engine, 2, A, Release, at(2_000)),
        [[(1, 1, 2, 0, 0)]]
    );
    assert_eq!(act(&mut engine, 2, A, Activate, at(3_000)), [[holding]]);
    engine.tick_match_clock(at(6_000), 1).unwrap();
    let contested = (1, 3, 2, 0, NO_TEAM);
    assert_eq!(sent(&mut engine), [[contested]]);
    assert_eq!(native_a(&engine, 6_000), contested);
    assert_eq!(
        [0, 1, 2].map(|team| offers_deactivate(contested, 2, team)),
        [true, true, false]
    );
    assert_eq!(request(&mut engine, 2, A, Deactivate, at(6_100)), Nak);
    assert_eq!(
        engine.last_gameplay_denial,
        Some("escalation_point_own_capture")
    );
    let stopping = (1, 4, 0, 0, NO_TEAM);
    assert_eq!(act(&mut engine, 0, A, Deactivate, at(7_000)), [[stopping]]);
    assert_eq!(times_a(&engine), (26_000, 10_000));
    assert_eq!(native_a(&engine, 7_000), stopping);
    assert_eq!(minimaps(stopping), [Contested; 3]);
    // The stop let go: the capturer's again, on its old clock.
    assert_eq!(act(&mut engine, 0, A, Release, at(8_000)), [[contested]]);
    assert_eq!(times_a(&engine), (26_000, 0));
    assert_eq!(native_a(&engine, 8_000), contested);
    assert_eq!(act(&mut engine, 0, A, Deactivate, at(9_000)), [[stopping]]);
    engine.tick_match_clock(at(12_000), 1).unwrap();
    assert_eq!(sent(&mut engine), [[(1, 1, 0, 0, 0)]]);
    assert_eq!(times_a(&engine), (0, 0));
    assert_eq!(minimaps((1, 1, 0, 0, 0)), [Ally, Enemy, Enemy]);
    assert_eq!(native_a(&engine, 12_000), (1, 1, 0, 0, 0));
    assert_capture_rows_avoid(&engine, &[5, 7]);
}

/// SYNTHETIC: the case seen in the game on 2026-12-26. Team 0 captures the
/// neutral A and a player of team 1 presses "deactivate": refused during the
/// capturer's hold, accepted once the capture runs. The completed stop makes
/// the capture team 1's on its old clock, and A becomes team 1's.
#[test]
fn another_team_stops_a_neutral_capture_and_takes_it_over() {
    use protocol::ObjectiveInteractionKind::{Activate, Deactivate, Nak, Release};
    let world = World::new();
    let mut engine = started_world(&world);
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        rewarded(actor);
    }
    engine.tick_match_clock(at(0), 1).unwrap();
    sent(&mut engine);
    stand(&mut engine, 0, 100.);
    stand(&mut engine, 1, 100.);
    assert_eq!(
        act(&mut engine, 0, A, Activate, at(1_000)),
        [[(1, 2, 0, NO_TEAM, NO_TEAM)]]
    );
    assert_eq!(request(&mut engine, 1, A, Deactivate, at(2_000)), Nak);
    engine.tick_match_clock(at(4_000), 1).unwrap();
    let capturing = (1, 3, 0, NO_TEAM, NO_TEAM);
    assert_eq!(sent(&mut engine), [[capturing]]);
    let stopping = (1, 4, 1, NO_TEAM, NO_TEAM);
    assert_eq!(act(&mut engine, 1, A, Deactivate, at(5_000)), [[stopping]]);
    assert_eq!(times_a(&engine), (24_000, 8_000));
    assert_eq!(native_a(&engine, 5_000), stopping);
    assert_eq!(act(&mut engine, 1, A, Release, at(6_000)), [[capturing]]);
    assert_eq!(act(&mut engine, 1, A, Deactivate, at(7_000)), [[stopping]]);
    engine.tick_match_clock(at(10_000), 1).unwrap();
    let taken = (1, 3, 1, NO_TEAM, NO_TEAM);
    assert_eq!(sent(&mut engine), [[taken]]);
    assert_eq!(times_a(&engine), (24_000, 0));
    assert_eq!(native_a(&engine, 10_000), taken);
    assert_eq!(
        [0, 1, 2].map(|team| offers_deactivate(taken, 1, team)),
        [true, false, true]
    );
    engine.tick_match_clock(at(24_000), 1).unwrap();
    assert_eq!(sent(&mut engine), [[(1, 3, 1, 1, 1)], [(1, 1, 1, 1, 1)]]);
    assert_eq!(native_a(&engine, 24_000), (1, 1, 1, 1, 1));
    // The first capturer's activation counts; the point is the stopper's.
    use crate::progression::RewardKind::{PrimaryObjectiveActivated, PrimaryObjectiveSecured};
    assert_eq!(
        engine
            .pending_reward_batch()
            .iter()
            .map(|r| (r.player_id, r.kind))
            .collect::<Vec<_>>(),
        [(0, PrimaryObjectiveActivated), (1, PrimaryObjectiveSecured)]
    );
    assert_capture_rows_avoid(&engine, &[5, 7]);
}

/// SYNTHETIC: team 1, which never owned A, stops team 2's capture of team
/// 0's point and takes it over; A stays team 0's in every update until the
/// capture completes. Team 0 can still stop it, which earns the ordinary
/// defence reward and keeps the point.
#[test]
fn a_third_team_takes_over_a_capture_of_an_owned_point() {
    use crate::escalation_config::Token;
    use protocol::ObjectiveInteractionKind::{Activate, Deactivate};
    for owner_defends in [false, true] {
        let world = World::new();
        let mut engine = started_world(&world);
        for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
            rewarded(actor);
        }
        engine
            .escalation
            .as_mut()
            .unwrap()
            .set_prehold(vec![(0, Token(0xa1))])
            .unwrap();
        engine.tick_match_clock(at(0), 1).unwrap();
        sent(&mut engine);
        for player in 0..3 {
            stand(&mut engine, player, 100.);
        }
        act(&mut engine, 2, A, Activate, at(1_000));
        engine.tick_match_clock(at(4_000), 1).unwrap();
        assert_eq!(sent(&mut engine), [[(1, 3, 2, 0, NO_TEAM)]]);
        assert_eq!(
            act(&mut engine, 1, A, Deactivate, at(5_000)),
            [[(1, 4, 1, 0, NO_TEAM)]]
        );
        engine.tick_match_clock(at(8_000), 1).unwrap();
        assert_eq!(sent(&mut engine), [[(1, 3, 1, 0, NO_TEAM)]]);
        assert_eq!(times_a(&engine), (24_000, 0));
        let (end, last) = if owner_defends {
            assert_eq!(
                act(&mut engine, 0, A, Deactivate, at(9_000)),
                [[(1, 4, 0, 0, NO_TEAM)]]
            );
            (vec![vec![(1, 1, 0, 0, 0)]], (0, "activated"))
        } else {
            (
                vec![vec![(1, 3, 1, 1, 1)], vec![(1, 1, 1, 1, 1)]],
                (1, "secured"),
            )
        };
        engine.tick_match_clock(at(12_000), 1).unwrap();
        engine.tick_match_clock(at(24_000), 1).unwrap();
        assert_eq!(sent(&mut engine), end);
        use crate::progression::RewardKind::{PrimaryObjectiveActivated, PrimaryObjectiveSecured};
        let rewards: Vec<_> = engine
            .pending_reward_batch()
            .iter()
            .map(|r| {
                let kind = match r.kind {
                    PrimaryObjectiveActivated => "activated",
                    PrimaryObjectiveSecured => "secured",
                    _ => "other",
                };
                (r.player_id, kind)
            })
            .collect();
        assert_eq!(rewards, [(2, "activated"), last]);
    }
}

/// SYNTHETIC: a bot stops another team's capture of a neutral point the way
/// a player does, once the capture runs, and takes it over; the capturing
/// team's own bots leave it alone.
#[test]
fn a_bot_of_another_team_takes_over_a_neutral_capture() {
    use crate::bot_escalation_objectives::Board;
    use crate::escalation_config::Token;
    use crate::escalation_objectives::{Action, Actor, PointState};
    let mut engine = bots_on_a();
    engine.tick_match_clock(at(0), 1).unwrap();
    let game = engine.escalation.as_mut().unwrap();
    // A capturer of team 1 whose hold ended before the bots' next tick.
    let capturer = Actor {
        character: 900,
        generation: 1,
        team: 1,
    };
    game.request(Token(0xa1), Action::Capture, capturer, true, 100)
        .unwrap();
    game.tick(3_100, |_| true);
    let mut board: Board = engine.bot_escalation_board().unwrap().clone();
    board.points[0].capturing = Some(1);
    engine.set_bot_escalation_board(Some(board)).unwrap();
    engine.tick_match_clock(at(3_200), 1).unwrap();
    let point = |engine: &Engine<Vec<u8>>| {
        engine
            .escalation
            .as_ref()
            .unwrap()
            .game()
            .point(Token(0xa1))
            .unwrap()
            .clone()
    };
    assert_eq!(point(&engine).published().state, PointState::Deactivating);
    assert_eq!(point(&engine).holder().unwrap().team, 0);
    engine.tick_match_clock(at(6_200), 1).unwrap();
    assert_eq!(point(&engine).running_capture(), Some((None, 0)));
    engine.tick_match_clock(at(6_300), 1).unwrap();
    assert_eq!(point(&engine).published().state, PointState::Activated);
    engine.tick_match_clock(at(23_100), 1).unwrap();
    assert_eq!(point(&engine).held_by(), Some(0));
}

/// SYNTHETIC: team 2 takes team 0's held A. The capture goes out as 3 owned
/// by team 0 (2 during the capturer's hold) until it completes, then 3 and 1
/// owned by team 2.
#[test]
fn a_contested_point_the_contester_completes_flips_to_the_contester() {
    use crate::escalation_config::Token;
    use Minimap::*;
    use protocol::ObjectiveInteractionKind::Activate;
    let world = World::new();
    let mut engine = started_world(&world);
    engine
        .escalation
        .as_mut()
        .unwrap()
        .set_prehold(vec![(0, Token(0xa1))])
        .unwrap();
    engine.tick_match_clock(at(0), 1).unwrap();
    sent(&mut engine);
    stand(&mut engine, 2, 100.);
    assert_eq!(
        act(&mut engine, 2, A, Activate, at(1_000)),
        [[(1, 2, 2, 0, NO_TEAM)]]
    );
    engine.tick_match_clock(at(4_000), 1).unwrap();
    assert_eq!(sent(&mut engine), [[(1, 3, 2, 0, NO_TEAM)]]);
    engine.tick_match_clock(at(24_000), 1).unwrap();
    assert_eq!(sent(&mut engine), [[(1, 3, 2, 2, 2)], [(1, 1, 2, 2, 2)]]);
    assert_eq!(minimaps((1, 1, 2, 2, 2)), [Enemy, Enemy, Ally]);
    assert_eq!(native_a(&engine, 24_000), (1, 1, 2, 2, 2));
    assert_capture_rows_avoid(&engine, &[5, 7]);
}

/// SYNTHETIC: `MAG_GAMEPLAY_V212_ESC_HELD_STATE=7` sends a hold after a
/// capture (and the dev prehold) as Completed (7), the earlier behaviour; a
/// defence still ends in 1. Captures still go out as 2 and 3.
#[test]
fn the_held_state_lever_restores_completed_holds() {
    use crate::escalation_config::Token;
    use crate::protocol_v212::live::EscHeldState;
    use protocol::ObjectiveInteractionKind::Activate;
    assert_eq!(EscHeldState::parse(None), Ok(EscHeldState::Deactivated));
    assert_eq!(
        EscHeldState::parse(Some(" 1 ")),
        Ok(EscHeldState::Deactivated)
    );
    assert_eq!(EscHeldState::parse(Some("7")), Ok(EscHeldState::Completed));
    for bad in ["7then1", "2", "3", "x"] {
        assert_eq!(
            EscHeldState::parse(Some(bad)),
            Err("invalid_v212_esc_held_state")
        );
    }
    let world = World::new();
    let default = started_world(&world);
    assert_eq!(
        records(&default, "match_configured").last().unwrap()["v212_esc_held_state"],
        "1"
    );
    let live = LiveConfig::default()
        .with_esc_held_state(Some("7"))
        .unwrap();
    let mut engine = started_world_with(&world, live);
    assert_eq!(
        records(&engine, "match_configured").last().unwrap()["v212_esc_held_state"],
        "7"
    );
    engine
        .escalation
        .as_mut()
        .unwrap()
        .set_prehold(vec![(0, Token(0xb1))])
        .unwrap();
    engine.tick_match_clock(at(0), 1).unwrap();
    assert_eq!(sent(&mut engine), [[(2, 7, NO_ACTOR, 0, 0)]]);
    stand(&mut engine, 2, 100.);
    assert_eq!(
        act(&mut engine, 2, A, Activate, at(1_000)),
        [[(1, 2, 2, NO_TEAM, NO_TEAM)]]
    );
    engine.tick_match_clock(at(4_000), 1).unwrap();
    engine.tick_match_clock(at(24_000), 1).unwrap();
    assert_eq!(
        sent(&mut engine),
        [
            [(1, 3, 2, NO_TEAM, NO_TEAM)],
            [(1, 3, 2, 2, 2)],
            [(1, 7, 2, 2, 2)]
        ]
    );
    assert_eq!(native_a(&engine, 24_000), (1, 7, 2, 2, 2));
    assert_capture_rows_avoid(&engine, &[5]);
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
        (json!(ObjectiveState::Deactivated as u8), json!(0), json!(0))
    );
    assert_eq!(a["rule_state"], json!(ObjectiveState::Completed as u8));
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
    for viewer in 0..3 {
        sent_to(&mut engine, viewer);
    }
    engine.tick_match_clock(at(63_000), 1).unwrap();
    // The escalating capture still shows its hold, 3 then 1, before the
    // rules lock A to C (9, field 6 = 0) and D (9) in the same step.
    let updates = sent_to(&mut engine, 1);
    assert_eq!(updates.len(), 3, "{updates:?}");
    assert_eq!(updates[0], [((2, 3, 0, 0, 0), Some(100))]);
    assert_eq!(updates[1], [((2, 1, 0, 0, 0), Some(100))]);
    let locked = ObjectiveState::Locked as u8;
    for index in 1..=4 {
        let (row, f6) = *updates[2].iter().find(|(r, _)| r.0 == index).unwrap();
        assert_eq!((row.1, f6), (locked, Some(0)), "{row:?}");
    }
    // Only B, whose capture caused the lock, names its capturer: a client
    // shows no banner for a point locked without an actor.
    let actor = |index| updates[2].iter().find(|(r, _)| r.0 == index).unwrap().0.2;
    assert_eq!([1, 2, 3, 4].map(actor), [NO_ACTOR, 0, NO_ACTOR, NO_ACTOR]);
    assert_eq!(
        updates[2].iter().find(|(r, _)| r.0 == 1).unwrap().0,
        (1, locked, NO_ACTOR, 0, 0)
    );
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
    for viewer in 0..3 {
        sent_to(&mut engine, viewer);
    }
    engine.tick_match_clock(at(68_000), 1).unwrap();
    // D opens held by team 0.
    assert_eq!(sent(&mut engine), [[(4, 1, NO_ACTOR, 0, 0)]]);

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
    assert_eq!(
        act(&mut engine, 1, D, Activate, at(70_000)),
        [[(4, 2, 1, 0, NO_TEAM)]]
    );
    engine.tick_match_clock(at(73_000), 1).unwrap();
    assert_eq!(sent(&mut engine), [[(4, 3, 1, 0, NO_TEAM)]]);
    engine.tick_match_clock(at(103_000), 1).unwrap();
    // D's capture shows team 1's hold, 3 then 1, before the reset locks D
    // and returns A to C to Neutral.
    let updates = sent(&mut engine);
    assert_eq!(updates.len(), 3, "{updates:?}");
    assert_eq!(updates[0], [(4, 3, 1, 1, 1)]);
    assert_eq!(updates[1], [(4, 1, 1, 1, 1)]);
    let row = |index: u16| *updates[2].iter().find(|r| r.0 == index).unwrap();
    assert_eq!(row(4).1, ObjectiveState::Locked as u8);
    for index in 1..=3 {
        let r = row(index);
        assert_eq!((r.1, r.3, r.4), (13, NO_TEAM, NO_TEAM), "{r:?}");
    }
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
    assert_capture_rows_avoid(&engine, &[5, 7]);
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
        (json!(ObjectiveState::Deactivated as u8), json!(2), json!(2))
    );
    assert_eq!(b["rule_state"], json!(ObjectiveState::Completed as u8));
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

/// A world of bots, one of team 0 standing on A (1 m wide), the other points
/// far away.
fn bots_on_a() -> Engine<Vec<u8>> {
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
    engine
}
#[test]
fn bots_standing_on_a_point_capture_it_through_the_rules() {
    let mut engine = bots_on_a();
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
    configure(world.engine())
}
/// Select the Escalation profile of `engine` and configure a 1793 world.
fn configure(engine: Engine<Vec<u8>>) -> Engine<Vec<u8>> {
    configure_with(engine, LiveConfig::default())
}
/// [`configure`] with these 2.12 settings.
fn configure_with(mut engine: Engine<Vec<u8>>, live: LiveConfig) -> Engine<Vec<u8>> {
    // Room for the events log of a minute of play.
    engine.max_log = 1 << 30;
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
    engine
}

/// Reserve `player` with `faction` and walk the 2.12 join: ProtocolInfo, a
/// time request, the claim, ClientReady, the GameState delay and EnterGame.
/// The claim's and EnterGame's responses.
fn join(engine: &mut Engine<Vec<u8>>, player: u16, faction: u8, start: u64) -> [Response; 2] {
    [
        claim(engine, player, faction, start),
        ready(engine, player, start + 10),
    ]
}
/// [`join`] up to the claim: the client then loads the map.
fn claim(engine: &mut Engine<Vec<u8>>, player: u16, faction: u8, start: u64) -> Response {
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
    client(engine, player, &claim, at(start))
}
/// The rest of [`join`], from ClientReady to EnterGame.
fn ready(engine: &mut Engine<Vec<u8>>, player: u16, start: u64) -> Response {
    client(engine, player, &[0x00, 0x06, 0x80], at(start));
    client(engine, player, &[0x00, 0x0b, 0, 0, 0, 2], at(start + 1_490));
    client(engine, player, &[0x00, 0x07], at(start + 1_590))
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

#[test]
fn human_leave_trigger_cancels_activation_hold() {
    use crate::escalation_config::Token;
    use crate::escalation_objectives::PointState;
    use protocol::ObjectiveInteractionKind::{Ack, Activate};
    let world = World::new();
    let mut engine = started_world(&world);
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1_000)), Ack);
    // Leave A's 5m sphere during its 3s activation hold, without Release.
    stand(&mut engine, 0, 150.);
    engine.tick_match_clock(at(2_000), 1).unwrap();
    engine.tick_match_clock(at(4_000), 1).unwrap();
    engine.tick_match_clock(at(24_000), 1).unwrap();
    let state = engine
        .escalation
        .as_ref()
        .unwrap()
        .game()
        .point(Token(0xa1))
        .unwrap()
        .published();
    assert_eq!(
        state.state,
        PointState::Neutral,
        "leaving trigger should cancel pending activation: {state:?}"
    );
}
/// SYNTHETIC: a loaded rules file wins over `MAG_GAMEPLAY_V212_TEAM_DAMAGE_SCALE`.
#[test]
fn escalation_accepts_matching_character_damage_rules() {
    let world = World::new();
    let engine = started_world_with(
        &world,
        LiveConfig::default()
            .with_team_damage_scale(Some("0.75"))
            .unwrap(),
    );
    let spawns = engine.spawn_catalog.as_ref().unwrap();
    let v = json!({"schema_version":1,"application_id":20231,
        "map_name":spawns.map_name(),"game_type":spawns.match_profile().game_type,
        "friendly_fire_multiplier":0.5,
        "provenance":{"source":"synthetic","spawn_catalog_sha256":spawns.source_sha256().unwrap()}});
    let loaded = crate::character_damage_rules::Rules::from_json(&v.to_string());
    let rules = loaded.expect("matching mode-4 rules must load");
    rules.validate_match(20231, spawns).unwrap();
    let mut explicit = v;
    explicit["friendly_fire_multiplier"] = json!(0.25);
    let mut engine = engine
        .with_character_damage_rules(
            crate::character_damage_rules::Rules::from_json(&explicit.to_string()).unwrap(),
        )
        .unwrap();
    let squad = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find(|a| a.reservation.player == 0)
        .unwrap()
        .squad_catalog
        .clone();
    engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.player == 1)
        .unwrap()
        .squad_catalog = squad;
    assert_eq!(
        engine.character_incoming_base(0x03800000, 0x03800001, 1),
        0.25
    );
}

/// SYNTHETIC: without a rules file, Escalation keeps its authored half
/// teammate damage unless `MAG_GAMEPLAY_V212_TEAM_DAMAGE_SCALE` sets another
/// scale; enemies and self-damage always keep base one.
#[test]
fn escalation_default_damage_distinguishes_teammates_and_enemies() {
    let world = World::new();
    for (lever, teammate) in [(None, 0.5), (Some("1"), 1.0), (Some("0.25"), 0.25)] {
        let live = LiveConfig::default().with_team_damage_scale(lever).unwrap();
        let mut engine = started_world_with(&world, live);
        share_first_squad(&mut engine);
        assert_eq!(
            engine.character_incoming_base(0x03800000, 0x03800001, 1),
            teammate,
            "{lever:?}"
        );
        assert_eq!(
            engine.character_incoming_base(0x03800000, 0x03800002, 1),
            1.0
        );
        assert_eq!(
            engine.character_incoming_base(0x03800000, 0x03800000, 1),
            1.0
        );
    }
}
/// Puts player 1 in player 0's squad (same team).
fn share_first_squad(engine: &mut Engine<Vec<u8>>) {
    let squad = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find(|a| a.reservation.player == 0)
        .unwrap()
        .squad_catalog
        .clone();
    engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.player == 1)
        .unwrap()
        .squad_catalog = squad;
}
/// Make `actor` a claimed human whose objective rewards are kept.
fn rewarded(actor: &mut crate::Active) {
    actor
        .reservation
        .character
        .extended_objective_rewards_enabled = Some(true);
    actor.reservation.character.character_id = Some(u32::from(actor.reservation.player) + 1);
    actor.reservation.character.account_id =
        Some(format!("synthetic-account-{}", actor.reservation.player));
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
#[test]
fn escalation_capture_issues_ordinary_objective_rewards() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate};
    let world = World::new();
    let mut engine = started_world(&world);
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        rewarded(actor);
    }
    let human = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find(|a| a.reservation.player == 0)
        .unwrap();
    assert!(crate::progression::RewardRecipient::from_active(human).is_some());
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1_000)), Ack);
    engine.tick_match_clock(at(4_000), 1).unwrap();
    engine.tick_match_clock(at(24_000), 1).unwrap();
    let rewards = engine.pending_reward_batch();
    assert_eq!(rewards.len(), 2);
    assert_eq!(
        rewards[0].kind,
        crate::progression::RewardKind::PrimaryObjectiveActivated
    );
    assert_eq!(
        rewards[1].kind,
        crate::progression::RewardKind::PrimaryObjectiveSecured
    );
    assert!(rewards.iter().all(|r| r.player_id == 0 && r.units == 1));
    assert_ne!(rewards[0].reward_id, rewards[1].reward_id);
    engine.tick_match_clock(at(24_001), 1).unwrap();
    assert_eq!(
        engine.pending_reward_batch(),
        rewards,
        "a repeated poll cannot duplicate capture credit"
    );
}

#[test]
fn activated_escalation_capture_continues_after_leaving_the_trigger() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate};
    let world = World::new();
    let mut engine = started_world(&world);
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1_000)), Ack);
    engine.tick_match_clock(at(4_000), 1).unwrap();
    stand(&mut engine, 0, 150.);
    engine.tick_match_clock(at(24_000), 1).unwrap();
    let point = engine
        .escalation
        .as_ref()
        .unwrap()
        .game()
        .point(crate::escalation_config::Token(0xa1))
        .unwrap();
    assert_eq!(
        point.published().state,
        crate::escalation_objectives::PointState::Completed
    );
}

/// Invented Interdiction resources; none of the runtime inputs are bundled game data.
fn interdiction_world(world: &World) -> Engine<Vec<u8>> {
    interdiction_world_with_points(world, [1000, 1000])
}
/// One Interdiction profile's spawn catalog, post configuration and floor.
fn interdiction_files(world: &World, map: &str, points: [i16; 2]) -> [std::path::PathBuf; 3] {
    let mut spawns: Value =
        serde_json::from_slice(&std::fs::read(world.dir.join("escalation-spawns.json")).unwrap())
            .unwrap();
    spawns["active"]["map_name"] = json!(map);
    spawns["maps"][0]["name"] = json!(map);
    let squads = spawns["maps"][0]["squads"].as_array_mut().unwrap();
    squads.retain(|row| row["team"].as_u64().unwrap() < 2);
    for squad in squads {
        squad["faction"] = if squad["team"] == 0 {
            Value::Null
        } else {
            json!(1)
        };
    }
    spawns["match_profile"] = json!({"game_type":5,"auto_assign_teams":true,"team_capacity":32,
        "squad_capacity":8,"attacking_faction":0,"spawn_wave_ms":[20000,20000],
        "initial_spawn_delay_ms":[20000,20000],"maximum_points":points,
        "has_bunkers":false,"has_objectives":false});
    let spawns = world.write("interdiction-spawns.json", spawns);
    let source = crate::escalation_config::tests::synthetic();
    let posts: Vec<_> = ["a", "b", "c"]
        .into_iter()
        .map(|key| {
            let mut post = source["objectives"][key].clone();
            post["own_on_activation"] = json!(false);
            post
        })
        .collect();
    let config = world.write(
        "interdiction-config.json",
        json!({
        "format":"mag_interdiction_config","schema_version":1,"map_name":map,
        "source":{"native_image":"a".repeat(64)},"objectives":posts,
        "rules":{"starting_points":points,"clock_ms":1200000,"end_game_delay_ms":2000,
            "major_victory_percent":50,"bleed_interval_ms":15000,"bleed_by_hold_count":[0,14,19,24],
            "restart_bleed_on_recheck":true,"clock_tie_winner":1}}),
    );
    let collision=world.write("interdiction-floor.json",json!({
        "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":map,"build":"synthetic","coverage":"provisional",
            "provenance":["Invented test floor"],"unknowns":[]},
        "instances":[{"id":"floor","vertices_xyz":[[-1000.,0.,-1000.],[-1000.,0.,1000.],[1000.,0.,1000.],[1000.,0.,-1000.]],"triangles":[[0,1,2],[0,2,3]]}]}));
    [spawns, config, collision]
}
fn interdiction_world_with_points(world: &World, points: [i16; 2]) -> Engine<Vec<u8>> {
    let mut engine = world.engine();
    // Reuse only the base resource fixture, then install this mode's registry.
    engine.match_profiles = None;
    let [spawns, config, collision] = interdiction_files(world, "synthetic_interdiction", points);
    let registry = crate::match_profiles::Registry::load(world.write(
        "interdiction-profiles.json",
        json!({
        "format":"mag_match_profiles_v1","profiles":[{"profile_id":"interdiction-synthetic",
        "spawn_catalog":spawns,"interdiction_config":config,"collision_world":collision}]}),
    ))
    .unwrap();
    let mut engine = engine.with_match_profiles(registry).unwrap();
    engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default());
    start_interdiction(&mut engine, "interdiction-synthetic");
    engine
}
/// Select the Interdiction `profile` for `formation` and configure a 1793
/// world, nobody admitted yet.
fn configure_interdiction(engine: &mut Engine<Vec<u8>>, profile: &str, formation: &str) {
    ok(engine.handle(
        Request::SelectMatchProfile {
            v: BRIDGE_VERSION,
            request_id: "select-int".into(),
            formation_id: formation.into(),
            profile_id: profile.into(),
        },
        at(0),
        1,
    ));
    ok(engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "configure-int".into(),
            minimum_players: 2,
            minimum_players_per_team: [1, 1].into(),
            maximum_players: 32,
            application_id: 20231,
            protocol: Some(1793),
        },
        at(0),
        1,
    ));
}
/// Select `profile` and start its match with one ready human per team.
fn start_interdiction(engine: &mut Engine<Vec<u8>>, profile: &str) {
    configure_interdiction(engine, profile, "formation-interdiction");
    engine.v212_holds = None;
    for player in 0..2u16 {
        ok(engine.handle(
            Request::Reserve {
                v: BRIDGE_VERSION,
                request_id: format!("reserve-int-{player}"),
                reservation_id: reservation(player),
                world_id: 1,
                player_id: player,
                account_id: u32::from(player) + 1,
                session_key: format!("{player:016x}"),
                access_key: format!("{:016x}", player + 16),
                character: serde_json::from_value(
                    json!({"name":format!("Synthetic {player}"),"faction":player,
                "head":0,"voice":0,"universe_id":26}),
                )
                .unwrap(),
            },
            at(0),
            1,
        ));
    }
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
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
    engine.match_epoch = Some(at(0));
}

/// A frag blast against the static map in a three-team match: the thrower, a
/// teammate and both other factions, each at the same distance.
#[test]
fn escalation_frags_hurt_every_team_and_halve_only_teammates() {
    use crate::projectile::{ProjectileTerminal, ProjectileTerminalReason};
    let world = World::new();
    let mut engine = started_world(&world);
    let map = engine.map_name().to_owned();
    engine.item_catalog = crate::match_profiles::static_world::tests::frag_items();
    engine.collision_world = Some(
        crate::collision::CollisionWorld::from_bytes(
            &serde_json::to_vec(&json!({"format":"mag_collision_world","schema_version":1,
                "coordinate_space":"world","metadata":{"map_name":map,"build":"synthetic",
                    "coverage":"provisional","provenance":["synthetic"],"unknowns":["Not a game map"]},
                "instances":[{"id":"floor","vertices_xyz":[[0.,-1.,0.],[200.,-1.,0.],[200.,-1.,200.]],
                    "triangles":[[0,2,1]]}]}))
            .unwrap(),
            Default::default(),
        )
        .unwrap(),
    );
    let armed = crate::human_kill_reward_tests::fixture();
    let armed = crate::human_kill_reward_tests::victim(&armed);
    let set = |engine: &mut Engine<Vec<u8>>, player: u16, x: f32| {
        stand(engine, player, x);
        for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
            actor.spawned_loadout.clone_from(&armed.spawned_loadout);
            actor.current_inventory_handle = armed.current_inventory_handle;
        }
    };
    set(&mut engine, 0, 98.);
    set(&mut engine, 1, 102.);
    set(&mut engine, 2, 102.);
    let blast = |engine: &Engine<Vec<u8>>| {
        let source = engine
            .active
            .iter()
            .chain(engine.peers.values())
            .find(|actor| actor.reservation.player == 0)
            .unwrap();
        let leadership = engine.plan_leadership(at(1000)).unwrap();
        let plan = engine
            .prepare_frag_character_damage(
                source,
                &[ProjectileTerminal {
                    item_id: 4,
                    slot: 1,
                    generation: 1,
                    position: Some(CharacterPosition {
                        x: 100.,
                        y: 0.,
                        z: 0.,
                    }),
                    reason: ProjectileTerminalReason::ReportedDetonation,
                }],
                crate::character_frag_damage::FragFrame {
                    pose: Default::default(),
                    ground: None,
                    leadership: &leadership,
                },
            )
            .unwrap();
        let mut doses: Vec<_> = plan
            .doses
            .iter()
            .map(|dose| (dose.target_character_id & 0xffff, dose.damage.amount_hp))
            .collect();
        doses.sort_by_key(|dose| dose.0);
        doses
    };
    // Off until the profile qualifies; then the blast reaches all three.
    assert!(!engine.frag_character_blast_enabled());
    engine.static_world_frag_blast = true;
    assert!(engine.frag_character_blast_enabled());
    let doses = blast(&engine);
    let full = doses[0].1;
    assert!(full > 0.);
    assert_eq!(doses, [(0, full), (1, full), (2, full)]);
    // Player 1 joins the thrower's team: the authored half applies to it alone.
    let squads = std::sync::Arc::clone(
        &engine
            .active
            .iter()
            .chain(engine.peers.values())
            .find(|actor| actor.reservation.player == 0)
            .unwrap()
            .squad_catalog,
    );
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        if actor.reservation.player == 1 {
            actor.squad_catalog = std::sync::Arc::clone(&squads);
        }
    }
    assert_eq!(blast(&engine), [(0, full), (1, full / 2.), (2, full)]);
}

#[test]
fn escalation_profile_serves_the_supply_points_of_its_own_level() {
    let world = World::new();
    drop(world.engine());
    let map = "mag_3fsabotage_valor_final";
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(world.dir.join(name)).unwrap()).unwrap()
    };
    let mut spawns = read("escalation-spawns.json");
    spawns["active"]["map_name"] = json!(map);
    spawns["maps"][0]["name"] = json!(map);
    let spawns = world.write("supply-spawns.json", spawns);
    let collision = json!({"format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":map,"build":"synthetic","coverage":"provisional",
            "provenance":["synthetic"],"unknowns":["Not a game map"]},
        "instances":[{"id":"floor","vertices_xyz":[[0.,0.,0.],[9.,0.,0.],[9.,0.,9.]],"triangles":[[0,2,1]]}]});
    let collision_sha256 = crate::navmesh::sha256(&serde_json::to_vec(&collision).unwrap());
    let collision = world.write("supply-floor.json", collision);
    let spawn_sha256 = crate::spawn_catalog::SpawnCatalog::load(&spawns)
        .unwrap()
        .source_sha256()
        .unwrap()
        .to_owned();
    let mut supply =
        crate::human_static_resupply::tests::level_document(map, &spawn_sha256, &collision_sha256);
    // The first team's faction, as a two-team catalog names the attacker's.
    supply["attacking_faction"] = json!(FACTIONS[0]);
    let level = [
        supply["source"]["level_archive_sha256"].clone(),
        supply["source"]["clv_sha256"].clone(),
    ];
    let supply = world.write("supply.json", supply);
    let damage = world.write(
        "supply-damage.json",
        json!({"schema_version":1,"application_id":20231,"map_name":map,"game_type":4,
            "friendly_fire_multiplier":0.5,
            "provenance":{"spawn_catalog_sha256":spawn_sha256,"source":"synthetic"}}),
    );
    let worker = |archive: &Value| {
        let mut config = read("escalation-config.json");
        config["map_name"] = json!(map);
        config["source"] = json!({"level_archive":archive,"level_clv":level[1]});
        let config = world.write("supply-config.json", config);
        let registry = crate::match_profiles::Registry::load(world.write(
            "supply-profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[{"profile_id":"escalation-supply",
                "spawn_catalog":spawns,"escalation_config":config,"collision_world":collision,
                "character_damage_rules":damage,"human_static_resupply":supply}]}),
        ))
        .unwrap();
        let mut engine = world.engine();
        engine.match_profiles = None;
        engine.item_catalog = crate::match_profiles::static_world::tests::frag_items();
        engine.with_match_profiles(registry)
    };
    assert_eq!(
        worker(&json!("b".repeat(64))).err(),
        Some("static_resupply_profile_source_mismatch")
    );
    let mut engine = worker(&level[0]).unwrap();
    engine
        .select_match_profile("formation-supply".into(), "escalation-supply".into(), 1)
        .unwrap();
    assert!(engine.profile_static_resupply.is_some());
    assert!(engine.static_frag_world().is_some());
    assert!(engine.static_rocket_world().is_some());
}

/// A profile with its own static supply points and friendly-fire rules. The
/// post configuration names `engine_image` as its original engine.
fn interdiction_supply_registry(
    world: &World,
    engine_image: &str,
) -> crate::match_profiles::Registry {
    let map = "mag_interdiction_raven_final";
    // The base fixture writes the spawn catalog this one is derived from.
    drop(world.engine());
    let [spawns, config, collision] = interdiction_files(world, map, [1000, 1000]);
    let read = |path: &std::path::Path| std::fs::read(path).unwrap();
    let mut posts: Value = serde_json::from_slice(&read(&config)).unwrap();
    posts["source"] = json!({ "native_image": engine_image });
    let config = world.write("interdiction-supply-config.json", posts);
    let spawn_sha256 = crate::spawn_catalog::SpawnCatalog::load(&spawns)
        .unwrap()
        .source_sha256()
        .unwrap()
        .to_owned();
    let supply = crate::human_static_resupply::tests::level_document(
        map,
        &spawn_sha256,
        &crate::navmesh::sha256(&read(&collision)),
    );
    let supply = world.write("interdiction-supply.json", supply);
    let damage = world.write(
        "interdiction-damage.json",
        json!({"schema_version":1,"application_id":20231,"map_name":map,
            "game_type":crate::teams::INTERDICTION_GAME_TYPE,"friendly_fire_multiplier":0.5,
            "provenance":{"spawn_catalog_sha256":spawn_sha256,"source":"synthetic"}}),
    );
    crate::match_profiles::Registry::load(world.write(
        "interdiction-supply-profiles.json",
        json!({"format":"mag_match_profiles_v1","profiles":[{"profile_id":"interdiction-supply",
            "spawn_catalog":spawns,"interdiction_config":config,"collision_world":collision,
            "character_damage_rules":damage,"human_static_resupply":supply}]}),
    ))
    .unwrap()
}

#[test]
fn interdiction_profile_serves_static_supply_and_static_world_frags() {
    let world = World::new();
    let items = crate::match_profiles::static_world::tests::frag_items();
    let engine_image = crate::human_static_resupply::V212_ENGINE_SHA256;
    let worker = |registry| {
        let mut engine = world.engine();
        engine.match_profiles = None;
        engine.item_catalog = std::sync::Arc::clone(&items);
        engine.with_match_profiles(registry)
    };
    // The supply points must come from the engine the posts were read for.
    assert_eq!(
        worker(interdiction_supply_registry(&world, &"b".repeat(64))).err(),
        Some("static_resupply_profile_source_mismatch")
    );
    let registry = interdiction_supply_registry(&world, engine_image);
    assert!(registry.has_human_static_resupply());
    let mut engine = worker(registry).unwrap();
    engine
        .select_match_profile("formation-supply".into(), "interdiction-supply".into(), 1)
        .unwrap();
    assert!(engine.profile_static_resupply.is_some());
    assert!(engine.static_frag_world().is_some());
    assert!(engine.static_rocket_world().is_some());
}

#[test]
fn interdiction_connected_capture_bleeds_the_opposing_team() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate};
    let world = World::new();
    let mut engine = interdiction_world(&world);
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1000)), Ack);
    engine.tick_match_clock(at(4000), 1).unwrap();
    engine.tick_match_clock(at(24000), 1).unwrap();
    engine.tick_match_clock(at(39000), 1).unwrap();
    assert_eq!(engine.round.scores.unwrap().as_slice(), &[1000, 986]);
    // Team 1 can secure another initially neutral post and drain team 0 as well.
    stand(&mut engine, 1, 200.);
    assert_eq!(request(&mut engine, 1, B, Activate, at(40000)), Ack);
    engine.tick_match_clock(at(43000), 1).unwrap();
    engine.tick_match_clock(at(63000), 1).unwrap();
    engine.tick_match_clock(at(78000), 1).unwrap();
    assert_eq!(engine.round.scores.unwrap()[0], 986);
    assert!(engine.round.scores.unwrap()[1] < 986);
}

#[test]
fn interdiction_bootstrap_uses_configured_native_post_teams() {
    let world = World::new();
    let engine = interdiction_world(&world);
    let pages = engine.interdiction_bootstrap(1, 0).unwrap().unwrap();
    let dialect = engine.v212.unwrap();
    let native: Vec<_> = pages
        .iter()
        .flat_map(|p| dialect.outbound(p).messages)
        .collect();
    // Native ObjectUpdate header: id16, sequence32, NAK32, client16, types23, time32.
    assert_eq!(
        control_rows_at(&native, 151),
        vec![
            (1, 13, u16::MAX, 1, 255),
            (2, 13, u16::MAX, 1, 255),
            (3, 13, u16::MAX, 1, 255)
        ]
    );
}

#[test]
fn interdiction_ticket_depletion_ends_the_connected_round() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate};
    let world = World::new();
    let mut engine = interdiction_world_with_points(&world, [30, 30]);
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1000)), Ack);
    for time in [4000, 24000, 39000, 54000, 69000] {
        engine.tick_match_clock(at(time), 1).unwrap();
    }
    assert_eq!(engine.round.scores.unwrap().as_slice(), &[30, 0]);
    let end = engine.round.outcome.as_ref().unwrap();
    assert_eq!(end.winner, 0);
    assert!(end.major);
    assert_eq!(end.deadline, at(71000));
    assert!(!end.finalized);
    assert!(engine.match_terminal.is_some());
    engine.tick_match_clock(at(71000), 1).unwrap();
    assert!(engine.round.outcome.as_ref().unwrap().finalized);
}

#[test]
fn interdiction_bootstrap_orders_pool_indices_independently_of_tokens() {
    let world = World::new();
    let mut engine = interdiction_world(&world);
    let mut config = engine
        .interdiction_config
        .as_ref()
        .unwrap()
        .as_ref()
        .clone();
    for (post, index) in config.objectives.iter_mut().zip([3, 1, 2]) {
        post.object_index = index;
    }
    engine.interdiction = Some(crate::interdiction_rules::Interdiction::new(&config));
    engine.interdiction_config = Some(std::sync::Arc::new(config));
    let pages = engine.interdiction_bootstrap(1, 0).unwrap().unwrap();
    let native: Vec<_> = pages
        .iter()
        .flat_map(|p| engine.v212.unwrap().outbound(p).messages)
        .collect();
    assert_eq!(
        control_rows_at(&native, 151)
            .iter()
            .map(|r| r.0)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
}

#[test]
fn interdiction_round_reset_discards_old_posts_and_starts_fresh() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate};
    let world = World::new();
    let mut engine = interdiction_world(&world);
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1000)), Ack);
    engine.tick_match_clock(at(4000), 1).unwrap();
    engine.tick_match_clock(at(24000), 1).unwrap();
    engine.reset_objective_world();
    assert!(
        engine
            .interdiction
            .as_ref()
            .unwrap()
            .snapshot()
            .iter()
            .all(|(_, p)| p.state == ObjectiveState::Neutral)
    );
    engine.match_epoch = Some(at(30000));
    engine.tick_match_clock(at(30000), 1).unwrap();
    assert_eq!(engine.round.scores.unwrap().as_slice(), &[1000, 1000]);
}

#[test]
fn interdiction_regular_profile_requires_collision() {
    let world = World::new();
    let _ = interdiction_world(&world);
    let path = world.dir.join("interdiction-profiles.json");
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["profiles"][0]
        .as_object_mut()
        .unwrap()
        .remove("collision_world");
    world.write("interdiction-profiles.json", manifest);
    assert!(crate::match_profiles::Registry::load(path).is_err());
}
#[test]
fn interdiction_non_neutral_actions_keep_native_direction() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate, Deactivate, Nak};
    let world = World::new();
    let mut engine = interdiction_world(&world);
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Activate, at(1000)), Ack);
    engine.tick_match_clock(at(4000), 1).unwrap();
    engine.tick_match_clock(at(24000), 1).unwrap();
    stand(&mut engine, 1, 100.);
    assert_eq!(request(&mut engine, 1, A, Activate, at(25000)), Nak);
    assert_eq!(request(&mut engine, 1, A, Deactivate, at(25001)), Ack);
    engine.tick_match_clock(at(28001), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(request(&mut engine, 0, A, Deactivate, at(28002)), Nak);
    assert_eq!(request(&mut engine, 0, A, Activate, at(28003)), Ack);
}
#[test]
fn interdiction_authored_interaction_checks_the_named_trigger() {
    use protocol::ObjectiveInteractionKind::{Activate, Nak};
    let world = World::new();
    let mut engine = interdiction_world(&world);
    let mut cfg = engine
        .interdiction_config
        .as_ref()
        .unwrap()
        .as_ref()
        .clone();
    cfg.objectives[0].distance_policy = "authored_trigger_box".into();
    cfg.objectives[0].trigger_volumes=serde_json::from_value(json!([{
        "centre":[100.,0.,0.],"axes":[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],"half_extents":[3.5,1.,2.]}])).unwrap();
    engine.interdiction = Some(crate::interdiction_rules::Interdiction::new(&cfg));
    engine.interdiction_config = Some(std::sync::Arc::new(cfg));
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 0, 100.);
    assert_eq!(
        request_trigger(&mut engine, 0, A, Activate, 1, at(1000)),
        Nak
    );
}

#[test]
fn interdiction_team_one_capture_uses_ordinary_deduplicated_rewards() {
    use protocol::ObjectiveInteractionKind::{Ack, Deactivate};
    let world = World::new();
    let mut engine = interdiction_world(&world);
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.reservation.character.character_id = Some(u32::from(actor.reservation.player) + 1);
        actor.reservation.character.account_id =
            Some(format!("synthetic-account-{}", actor.reservation.player));
        actor
            .reservation
            .character
            .extended_objective_rewards_enabled = Some(true);
        actor.claimed = Some(crate::Claimed {
            wire: Vec::new(),
            np_identity: [0; 36],
            game_info: protocol::GameInfo {
                client_index: actor.reservation.player,
                level_name: "synthetic_interdiction".into(),
                start_time_ms: 0,
                attacking_faction: 0,
                defending_faction: 1,
                maximum_points: [1000, 1000],
                current_points: [1000, 1000],
                game_type: 5,
            },
        });
    }
    engine.tick_match_clock(at(0), 1).unwrap();
    stand(&mut engine, 1, 100.);
    assert_eq!(request(&mut engine, 1, A, Deactivate, at(1000)), Ack);
    engine.tick_match_clock(at(4000), 1).unwrap();
    engine.tick_match_clock(at(24000), 1).unwrap();
    let rewards = engine.pending_reward_batch();
    assert_eq!(rewards.len(), 2);
    assert_eq!(
        rewards[0].kind,
        crate::progression::RewardKind::PrimaryObjectiveActivated
    );
    assert_eq!(
        rewards[1].kind,
        crate::progression::RewardKind::PrimaryObjectiveSecured
    );
    assert!(
        rewards
            .iter()
            .all(|r| r.player_id == 1 && r.character_id == 2 && r.units == 1)
    );
    engine.tick_match_clock(at(24001), 1).unwrap();
    assert_eq!(engine.pending_reward_batch(), rewards);
}

/// A configured world whose map has a bunker for team 0 (spawn 1) and team 1
/// (spawn 2) and two helicopter spawns for team 2: spawn 3, whose objective
/// the level completes, and spawn 4, whose objective stays Deactivated.
fn bunker_world(world: &World) -> Engine<Vec<u8>> {
    let mut spawns = crate::escalation_config::tests::bunker_catalog_json("insertion");
    spawns["match_profile"]["maximum_points"] = json!(POINTS);
    let config = crate::escalation_config::tests::synthetic_with_bunkers();
    configure(world.engine_with(Some(spawns), Some(config)))
}

/// `player` picks `index` for its next life; whether the server accepted it.
fn select_spawn(engine: &mut Engine<Vec<u8>>, player: u16, index: u16, now: u64) -> bool {
    use crate::protocol_v212::Message;
    engine.last_gameplay_denial = None;
    client(
        engine,
        player,
        &renumbered(Message::CharacterSpawnSelection, &index.to_be_bytes()),
        at(now),
    );
    match engine.last_gameplay_denial {
        None => true,
        Some("character_spawn_unavailable") => false,
        Some(other) => panic!("player {player}: {other}"),
    }
}

/// Every player reports where it stands, and the world ticks, every 100 ms
/// from `from` until `until`.
fn play(engine: &mut Engine<Vec<u8>>, sequence: &mut [u32; 3], from: u64, until: u64) {
    for now in (from..until).step_by(100) {
        for player in 0..3_u16 {
            let position = actor(engine, player).tracking.sample.map_or(
                CharacterPosition {
                    x: 2.,
                    y: 0.,
                    z: 2.,
                },
                |s| s.position,
            );
            sequence[usize::from(player)] += 1;
            let update = character_update(
                engine,
                player,
                sequence[usize::from(player)],
                at(now),
                position,
            );
            client(engine, player, &update, at(now));
        }
        engine.tick_match_clock(at(now), 1).unwrap();
    }
}

/// The spawn point each of `player`'s lives started at, in order.
fn spawned_points(engine: &Engine<Vec<u8>>, player: u16) -> Vec<u64> {
    records(engine, "event")
        .iter()
        .filter(|r| r["player_id"] == player && !r["decoded"]["life_generation"].is_null())
        .filter_map(|r| r["decoded"]["spawn_point_index"].as_u64())
        .collect()
}

#[test]
fn bunker_and_helicopter_forward_spawns_follow_their_objectives() {
    use crate::protocol_v212::Message;
    let world = World::new();
    let mut engine = bunker_world(&world);
    for (player, faction) in FACTIONS.into_iter().enumerate() {
        join(&mut engine, player as u16, faction, 0);
    }
    for player in 0..3 {
        assert_eq!(
            actor(&engine, player).squad_catalog.squad_index(),
            player * 16
        );
    }
    // Each bunker is published standing (Deactivated) for its base's team;
    // the level-completed helicopter spawn is Completed for team 2.
    let (pages, count) = engine.escalation_bootstrap(1, 0).unwrap().unwrap();
    assert_eq!(count, 12);
    let rows = control_rows(&engine, &pages);
    let row = |index: u16| {
        let r = *rows.iter().find(|r| r.0 == index).unwrap();
        (r.1, r.3, r.4)
    };
    let deactivated = ObjectiveState::Deactivated as u8;
    let completed = ObjectiveState::Completed as u8;
    assert_eq!(row(11), (deactivated, 0, 0));
    assert_eq!(row(12), (deactivated, 1, 1));
    assert_eq!(row(6), (completed, 2, 2));
    assert_eq!(row(7), (deactivated, 2, 2));

    let mut sequence = [0u32; 3];
    play(&mut engine, &mut sequence, 1_700, 2_000);
    // Team 1 picks its bunker's spawn; team 0 and team 2 cannot.
    assert!(select_spawn(&mut engine, 1, 2, 2_000));
    assert!(!select_spawn(&mut engine, 0, 2, 2_000));
    assert!(!select_spawn(&mut engine, 2, 2, 2_000));
    // Team 0 picks its own bunker's spawn.
    assert!(select_spawn(&mut engine, 0, 1, 2_000));
    // Team 2 picks the open helicopter spawn, not the closed one.
    assert!(!select_spawn(&mut engine, 2, 4, 2_000));
    assert!(select_spawn(&mut engine, 2, 3, 2_000));
    for player in 0..3 {
        client(
            &mut engine,
            player,
            &renumbered(Message::ConfirmRespawn, &[]),
            at(2_000),
        );
    }
    play(&mut engine, &mut sequence, 2_100, 20_000);
    for (player, point, x) in [(0, 1, 1000.), (1, 2, 1100.), (2, 3, 1200.)] {
        let me = actor(&engine, player);
        assert!(me.life.is_alive(), "player {player}");
        assert_eq!(spawned_points(&engine, player), [point], "player {player}");
        assert_eq!(me.tracking.sample.unwrap().position.x, x, "player {player}");
    }

    // Team 1's bunker is destroyed: its spawn closes for team 1 (and the
    // client is told), team 0's stays open.
    actor_mut(&mut engine, 1).pending_shared.clear();
    let bunker = crate::escalation_config::Token(0xb001);
    engine
        .destroy_escalation_bunker(bunker, at(20_000), 1)
        .unwrap();
    assert!(actor(&engine, 1).squad_catalog.alpha(2).is_none());
    assert!(actor(&engine, 0).squad_catalog.alpha(1).is_some());
    let (pages, _) = engine.escalation_bootstrap(1, 20_000).unwrap().unwrap();
    let rows = control_rows(&engine, &pages);
    let destroyed = rows.iter().find(|r| r.0 == 12).unwrap();
    assert_eq!((destroyed.1, destroyed.3), (completed, 1));
    let availability = crate::replication::SpawnAvailability::encode_update_with_profile(
        1,
        20_000,
        &actor(&engine, 1).squad_catalog,
        engine.wire_profile,
    )
    .unwrap();
    assert!(actor(&engine, 1).pending_shared.contains(&availability));
    assert!(!select_spawn(&mut engine, 1, 2, 20_100));

    // Player 1 dies: its next life starts at the squad's own point.
    client(
        &mut engine,
        1,
        &renumbered(Message::KillSelf, &0x0380_0001u32.to_be_bytes()),
        at(20_200),
    );
    client(
        &mut engine,
        1,
        &renumbered(Message::ConfirmRespawn, &[]),
        at(20_300),
    );
    play(&mut engine, &mut sequence, 20_400, 45_000);
    assert!(actor(&engine, 1).life.is_alive());
    assert_eq!(spawned_points(&engine, 1), [2, 0]);
}

#[test]
fn escalation_maps_without_bunkers_keep_their_spawns_and_helicopter_rows() {
    // The previous projection: no bunkers, no forward spawns. Spawn
    // selection is unchanged and no catalog point is touched.
    let world = World::new();
    let mut engine = configured_world(&world);
    join(&mut engine, 1, FACTIONS[1], 0);
    assert!(select_spawn(&mut engine, 1, 0, 1_700));
    assert!(!select_spawn(&mut engine, 1, 1, 1_700));
    let (_, count) = engine.escalation_bootstrap(1, 0).unwrap().unwrap();
    assert_eq!(count, 10);
}

fn actor_mut(engine: &mut Engine<Vec<u8>>, player: u16) -> &mut crate::Active {
    engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.player == player)
        .unwrap()
}

#[test]
fn interaction_reach_dlc_holds_follow_the_player_to_the_edge() {
    use protocol::ObjectiveInteractionKind::{Ack, Activate, Nak};
    let world = World::new();
    let volumes = vec![crate::objective_range::TriggerBox {
        centre: [100., 0., 0.],
        axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        half_extents: [1., 1., 2.],
    }];
    let mut esc = started_world(&world);
    let a = &mut std::sync::Arc::make_mut(esc.escalation_config.as_mut().unwrap())
        .objectives
        .a;
    a.distance_policy = "authored_trigger_box".into();
    a.trigger_volumes = volumes.clone();
    let mut inter = interdiction_world(&world);
    let post =
        &mut std::sync::Arc::make_mut(inter.interdiction_config.as_mut().unwrap()).objectives[0];
    post.distance_policy = "authored_trigger_box".into();
    post.trigger_volumes = volumes;
    let token = post.token;
    for engine in [&mut esc, &mut inter] {
        engine.tick_match_clock(at(0), 1).unwrap();
        stand(engine, 0, 101.60);
        assert_eq!(request(engine, 0, A, Activate, at(900)), Nak);
        stand(engine, 0, 101.52);
        assert_eq!(request(engine, 0, A, Activate, at(1000)), Ack);
        stand(engine, 0, 101.53125);
        engine.tick_match_clock(at(4000), 1).unwrap();
    }
    assert_eq!(native_a(&esc, 4000).1, ObjectiveState::Activated as u8);
    assert_eq!(
        inter
            .interdiction
            .as_ref()
            .unwrap()
            .point(token)
            .unwrap()
            .published()
            .state,
        ObjectiveState::Activated
    );
}

#[test]
fn interaction_reach_escalation_bot_starts_holds_and_releases_at_its_own_limit() {
    let mut engine = bots_on_a();
    crate::objective_control::trigger_box_tests::enable_v212(&mut engine);
    let a = &mut std::sync::Arc::make_mut(engine.escalation_config.as_mut().unwrap())
        .objectives
        .a;
    a.distance_policy = "authored_trigger_box".into();
    a.trigger_volumes = vec![crate::objective_range::TriggerBox {
        centre: [3.4, 0., 2.],
        axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        half_extents: [1.; 3],
    }];
    let token = a.token;
    engine.tick_match_clock(at(0), 1).unwrap();
    engine.tick_match_clock(at(100), 1).unwrap();
    let holder = |e: &Engine<Vec<u8>>| {
        e.escalation
            .as_ref()
            .unwrap()
            .game()
            .point(token)
            .unwrap()
            .holder()
    };
    let bot = holder(&engine).unwrap();
    for (ms, x, held) in [(200, 1.91, true), (300, 1.88, false)] {
        engine
            .bot_registry
            .bots
            .get_mut(&bot.character)
            .unwrap()
            .target
            .runtime
            .as_mut()
            .unwrap()
            .position
            .x = x;
        engine.tick_match_clock(at(ms), 1).unwrap();
        assert_eq!(holder(&engine).is_some(), held);
    }
}
