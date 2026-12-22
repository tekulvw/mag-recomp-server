//! Vehicle-wave deadlines in GameState for 2.12 players, on synthetic worlds.
use super::*;
use crate::{
    acquisition_vehicle_waves::VehicleWaves,
    protocol_v212::{
        OptIn,
        live::{Dialect, LiveConfig},
    },
};

const DEADLINES: [u32; 2] = [20_000, 30_000];

fn dialect(families: &str) -> Dialect {
    Dialect::new(
        OptIn::from_value(Some("1")).unwrap(),
        LiveConfig::default()
            .with_vehicles(Some(families), None, None)
            .unwrap(),
    )
}

fn join(engine: &mut Engine<Vec<u8>>) {
    engine.match_started = true;
    let actor = engine.active.as_mut().unwrap();
    actor.ready_for_updates = true;
    actor.entered_game = true;
    actor.initial_objects = Some(Vec::new());
    actor.pending_shared.clear();
}

/// A Domination world with one player on `team` and both wave timers running.
fn domination(team: u8, families: Option<&str>) -> Engine<Vec<u8>> {
    let mut engine = crate::manual_ground_repair_domination_tests::fixture(0, team);
    engine.v212 = families.map(dialect);
    join(&mut engine);
    engine
        .domination_gameplay
        .as_mut()
        .unwrap()
        .state
        .vehicle_waves = Some(VehicleWaves::start(0, DEADLINES).unwrap());
    engine
}

/// Publish at `now` and return the (team, deadline) pairs recorded and the
/// packets queued by that call.
fn publish(engine: &mut Engine<Vec<u8>>, now: u64) -> (Vec<(u64, u64)>, Vec<Vec<u8>>) {
    engine.writer.clear();
    engine.active.as_mut().unwrap().pending_shared.clear();
    engine
        .queue_team_wave_deadlines(Duration::from_millis(now), now)
        .unwrap();
    let rows = engine
        .writer
        .split(|&byte| byte == b'\n')
        .filter_map(|row| serde_json::from_slice::<Value>(row).ok())
        .filter(|row| row["op"] == "team_vehicle_wave_deadlines_published")
        .flat_map(|row| row["recipients"].as_array().unwrap().clone())
        .map(|row| {
            (
                row["team"].as_u64().unwrap(),
                row["deadline_ms"].as_u64().unwrap(),
            )
        })
        .collect();
    let actor = engine.active.as_ref().unwrap();
    (rows, actor.pending_shared.iter().cloned().collect())
}

fn packet(engine: &Engine<Vec<u8>>, now: u32, team: u8, deadline_ms: u32) -> Vec<u8> {
    replication::TeamVehicleSpawnDeadline {
        timestamp_ms: now,
        object_index: 0,
        team,
        deadline_ms,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap()
}

#[test]
fn domination_sends_both_teams_vehicle_deadlines_once_per_change() {
    for team in [0, 1] {
        let mut engine = domination(team, Some("emplacement,turret,ground"));
        let (rows, packets) = publish(&mut engine, 1_000);
        assert_eq!(rows, [(0, 20_000), (1, 30_000)], "team {team}");
        for (of, deadline) in [(0, 20_000), (1, 30_000)] {
            assert!(packets.contains(&packet(&engine, 1_000, of, deadline)));
        }
        assert!(publish(&mut engine, 1_050).0.is_empty());
        // Only team 0's wave is due.
        let state = &mut engine.domination_gameplay.as_mut().unwrap().state;
        state.vehicle_waves.as_mut().unwrap().tick(20_000);
        assert_eq!(publish(&mut engine, 20_000).0, [(0, 40_000)]);
    }
}

#[test]
fn a_domination_player_who_enters_late_gets_the_current_vehicle_deadlines() {
    let mut engine = domination(1, Some("ground"));
    engine.active.as_mut().unwrap().entered_game = false;
    assert!(publish(&mut engine, 1_000).0.is_empty());
    let state = &mut engine.domination_gameplay.as_mut().unwrap().state;
    state.vehicle_waves.as_mut().unwrap().tick(30_000);
    engine.active.as_mut().unwrap().entered_game = true;
    assert_eq!(publish(&mut engine, 30_050).0, [(0, 50_000), (1, 60_000)]);
}

#[test]
fn domination_sends_no_vehicle_deadline_while_ground_vehicles_are_not_sent() {
    // The deployed families, no family, and v1.0.
    for families in [Some("emplacement,turret"), Some(""), None] {
        let mut engine = domination(0, families);
        assert_eq!(publish(&mut engine, 1_000).0, [], "{families:?}");
    }
    let mut engine = domination(0, Some("ground"));
    engine.v212 = Some(Dialect::new(
        OptIn::from_value(Some("1")).unwrap(),
        LiveConfig::default()
            .with_vehicles(Some("ground"), None, None)
            .unwrap()
            .with_vehicle_wave_deadlines(Some("0"))
            .unwrap(),
    ));
    assert_eq!(publish(&mut engine, 1_000).0, []);
}

/// An Acquisition world with one player and both wave timers running.
fn acquisition(families: Option<&str>) -> Engine<Vec<u8>> {
    let mut engine = crate::acquisition_structural::connected_tests::fixture();
    engine.v212 = families.map(dialect);
    join(&mut engine);
    engine.acquisition_gameplay.as_mut().unwrap().vehicle_waves =
        Some(VehicleWaves::start(0, DEADLINES).unwrap());
    engine
}

#[test]
fn acquisition_sends_both_teams_vehicle_deadlines_once_per_change() {
    // Whatever families are sent.
    for families in ["emplacement,turret,ground", ""] {
        let mut engine = acquisition(Some(families));
        let (rows, packets) = publish(&mut engine, 1_000);
        assert_eq!(rows, [(0, 20_000), (1, 30_000)], "{families:?}");
        for (of, deadline) in [(0, 20_000), (1, 30_000)] {
            assert!(packets.contains(&packet(&engine, 1_000, of, deadline)));
        }
        assert!(publish(&mut engine, 1_050).0.is_empty());
        // Only the other team's wave moves on: it is sent alone.
        let team = engine.active.as_ref().unwrap().team();
        let runtime = engine.acquisition_gameplay.as_mut().unwrap();
        runtime.vehicle_waves = Some(
            VehicleWaves::start(
                0,
                if team == 0 {
                    [20_000, 40_000]
                } else {
                    [40_000, 30_000]
                },
            )
            .unwrap(),
        );
        assert_eq!(
            publish(&mut engine, 1_100).0,
            [(u64::from(1 - team), 40_000)]
        );
    }
}

#[test]
fn acquisition_sends_no_vehicle_deadline_on_v1() {
    let mut engine = acquisition(None);
    let (rows, packets) = publish(&mut engine, 1_000);
    assert!(rows.is_empty());
    for (team, deadline) in [(0, 20_000), (1, 30_000)] {
        assert!(!packets.contains(&packet(&engine, 1_000, team, deadline)));
    }
}
