//! The `owner_never_moved` record from real owner updates.
use super::domination_ground_driver::{driver_engine, ready_on_foot};
use super::*;
use crate::ground_turrets::tests::opt_in;

fn arena(v212: bool) -> Engine<Vec<u8>> {
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    if v212 {
        engine.v212 = Some(crate::protocol_v212::live::Dialect::new(
            crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            crate::protocol_v212::live::LiveConfig::default(),
        ));
    }
    ready_on_foot(&mut engine, 0, 10);
    engine
}
fn report(
    engine: &mut Engine<Vec<u8>>,
    position: Option<replication::CharacterPosition>,
    state: Option<u8>,
    now: u64,
) {
    let fields = player_tracking::ClientCharacterFields {
        position,
        state: state.map(|state| replication::CharacterState {
            state,
            stance: 0,
            user_data: [0; 3],
        }),
        yaw: Some((now % 1024) as u16),
        ..Default::default()
    };
    send(engine, &fields, now);
}
/// The same aim every time: nobody is at the controls.
fn idle(engine: &mut Engine<Vec<u8>>, now: u64) {
    let fields = player_tracking::ClientCharacterFields {
        yaw: Some(620),
        ..Default::default()
    };
    send(engine, &fields, now);
}
fn send(engine: &mut Engine<Vec<u8>>, fields: &player_tracking::ClientCharacterFields, now: u64) {
    let active = engine.active.as_ref().unwrap();
    let wire = replication::multiplayer::CharacterOwnerDelta {
        sequence: active.latest_owner_sequence + 1,
        timestamp_ms: now as u32,
        player: active.reservation.player,
        fields,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    dispatch(engine, &wire, now).unwrap();
}
/// Looks around for ten seconds without a position.
fn look_around(engine: &mut Engine<Vec<u8>>, from: u64) {
    for step in 0..100 {
        report(engine, None, None, from + step * 100);
    }
}
fn findings(engine: &Engine<Vec<u8>>) -> Vec<Value> {
    String::from_utf8(engine.writer.clone())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["op"] == "owner_never_moved")
        .collect()
}
const SOMEWHERE: replication::CharacterPosition = replication::CharacterPosition {
    x: 98.,
    y: 3.,
    z: 100.,
};

#[test]
fn a_player_whose_client_never_moves_is_recorded_once() {
    let mut engine = arena(true);
    look_around(&mut engine, 100);
    let rows = findings(&engine);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let active = engine.active.as_ref().unwrap();
    assert_eq!(rows[0]["rule"], "no_position_since_spawn");
    assert_eq!(rows[0]["reservation_id"], json!(active.reservation.id));
    assert_eq!(rows[0]["world_id"], json!(active.reservation.world));
    assert_eq!(rows[0]["generation"], 1);
    assert!(rows[0].get("profile_id").is_some());
    assert!(rows[0].get("account_id").is_none());
}

#[test]
fn an_unattended_player_is_recorded_as_idle_until_input_arrives() {
    let mut engine = arena(true);
    for step in 0..40 {
        idle(&mut engine, 100 + step * 1000);
    }
    let rows = findings(&engine);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["rule"], "no_position_while_idle");
    look_around(&mut engine, 41_000);
    let rows = findings(&engine);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[1]["rule"], "no_position_since_spawn");
}

#[test]
fn a_jump_without_an_end_is_recorded() {
    let mut engine = arena(true);
    report(&mut engine, Some(SOMEWHERE), None, 100);
    report(&mut engine, None, Some(11), 200);
    look_around(&mut engine, 300);
    let rows = findings(&engine);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["rule"], "stuck_in_jumpfall");
}

#[test]
fn healthy_players_and_v1_worlds_are_not_recorded() {
    let mut engine = arena(true);
    report(&mut engine, Some(SOMEWHERE), None, 100);
    look_around(&mut engine, 200);
    assert!(findings(&engine).is_empty());

    let mut engine = arena(false);
    look_around(&mut engine, 100);
    assert!(findings(&engine).is_empty());
    assert!(engine.active.as_ref().unwrap().movement_watch.is_none());
}

#[test]
fn the_results_screen_is_not_watched() {
    let mut engine = arena(true);
    report(&mut engine, None, None, 100);
    engine.match_terminal = Some(match_flow::MatchTerminal {
        match_id: "synthetic".into(),
        world_id: 0,
        reason: "synthetic".into(),
        reservation_ids: Vec::new(),
    });
    // The final pose looks like input, and no position follows.
    report(&mut engine, None, Some(27), 200);
    look_around(&mut engine, 300);
    assert!(findings(&engine).is_empty());
}
