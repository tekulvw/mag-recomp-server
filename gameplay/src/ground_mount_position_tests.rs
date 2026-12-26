//! Which owner updates keep a position current for a ground vehicle mount.
//! The timing follows the v1.0 client: 50 ms while moving, 1,000 ms at rest.
use super::domination_ground_driver::{driver_engine, ready_on_foot};
use super::*;
use crate::ground_turrets::tests::opt_in;
use crate::player_tracking::PositionOrigin;

const APC: u32 = 0x0100_0008;
const STALE: &str = "ground_mount_position_stale";

/// One player on foot, ready to walk.
fn arena() -> Engine<Vec<u8>> {
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    ready_on_foot(&mut engine, 0, 10);
    engine
}

fn latest(engine: &Engine<Vec<u8>>) -> u32 {
    engine.active.as_ref().unwrap().latest_owner_sequence
}

/// An owner update with a position and yaw, either of which may be absent.
fn report(engine: &mut Engine<Vec<u8>>, sequence: u32, x: Option<u32>, yaw: Option<u32>, now: u64) {
    let mut bits = replication::BitWriter::with_profile(engine.wire_profile);
    replication::UpdateHeader {
        sequence,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 3,
        timestamp_ms: now as u32,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(0, 16).unwrap();
    for field in 0..22 {
        match field {
            5 if x.is_some() => {
                for (value, width) in [(1, 1), (x.unwrap() * 32, 16), (3 * 32, 17), (100 * 32, 16)]
                {
                    bits.write(value, width).unwrap();
                }
            }
            7 if yaw.is_some() => {
                bits.write(1, 1).unwrap();
                bits.write(yaw.unwrap(), 10).unwrap();
            }
            _ => bits.write(0, 1).unwrap(),
        }
    }
    bits.write(0, 1).unwrap();
    dispatch(engine, &bits.finish(), now).unwrap();
}

/// Walks to x=103, three metres from the APC. The last position is at 1,000 ms.
fn walk(engine: &mut Engine<Vec<u8>>) {
    for step in 0..=5 {
        let sequence = latest(engine) + 1;
        report(
            engine,
            sequence,
            Some(98 + step),
            None,
            750 + u64::from(step) * 50,
        );
    }
    let sample = engine.active.as_ref().unwrap().tracking.sample.unwrap();
    assert!(matches!(sample.origin, PositionOrigin::ClientReported));
    assert_eq!((sample.position.x, sample.received_at_ms), (103., 1000));
}

/// Stands still: one update without a position every 1,000 ms.
fn stand(engine: &mut Engine<Vec<u8>>, from: u64, until: u64) -> u64 {
    let mut at = from;
    while at + 1000 <= until {
        at += 1000;
        owner_update(engine, at, 0);
    }
    at
}

fn mount(engine: &mut Engine<Vec<u8>>, seat: u32, now: u64) -> Result<(), String> {
    let logged = engine.writer.len();
    ground_seat_event(engine, true, APC, seat, 0, now);
    let seated = engine.active.as_ref().unwrap().ground_seat;
    if seated.is_some_and(|taken| u32::from(taken.seat) == seat) {
        return Ok(());
    }
    assert!(seated.is_none());
    let row = String::from_utf8(engine.writer[logged..].to_vec()).unwrap();
    let row: Value = serde_json::from_str(row.lines().next().unwrap()).unwrap();
    Err(row["gameplay_denial"].as_str().unwrap().into())
}

#[test]
fn a_player_who_stops_beside_an_apc_can_take_any_seat() {
    // Driver, gunner and passenger share one position rule.
    for seat in [0, 1, 2] {
        let mut engine = arena();
        walk(&mut engine);
        let last = stand(&mut engine, 1000, 11_000);
        assert_eq!(mount(&mut engine, seat, last + 1000), Ok(()), "{seat}");
    }
}

#[test]
fn a_mount_right_after_stopping_needs_no_idle_update_yet() {
    let mut engine = arena();
    walk(&mut engine);
    assert_eq!(mount(&mut engine, 0, 2_040), Ok(()));
}

#[test]
fn turning_on_the_spot_counts_as_standing_still() {
    let mut engine = arena();
    walk(&mut engine);
    for step in 1..=200 {
        let sequence = latest(&engine) + 1;
        report(
            &mut engine,
            sequence,
            None,
            Some(step),
            1000 + u64::from(step) * 50,
        );
    }
    assert_eq!(mount(&mut engine, 1, 11_020), Ok(()));
}

#[test]
fn a_silent_client_is_refused_after_the_limit() {
    let mut engine = arena();
    walk(&mut engine);
    assert_eq!(mount(&mut engine, 0, 11_000), Err(STALE.into()));
    // The same after a stand: the age counts from the last update.
    let mut engine = arena();
    walk(&mut engine);
    let last = stand(&mut engine, 1000, 11_000);
    let limit = last + ground_seats::MAXIMUM_MOUNT_UPDATE_AGE_MS;
    assert_eq!(mount(&mut engine, 0, limit + 1), Err(STALE.into()));
    assert_eq!(mount(&mut engine, 0, limit), Ok(()));
}

#[test]
fn a_player_the_server_moved_waits_for_the_clients_own_position() {
    for origin in [
        PositionOrigin::ServerSpawn,
        PositionOrigin::ServerExit,
        PositionOrigin::ServerMount,
        PositionOrigin::ServerCorrection,
    ] {
        let mut engine = arena();
        walk(&mut engine);
        let last = stand(&mut engine, 1000, 5_000);
        let at = CharacterPosition {
            x: 102.,
            y: 3.,
            z: 100.,
        };
        let actor = engine.active.as_mut().unwrap();
        actor.tracking.server_position(at, origin, last + 10);
        assert_eq!(mount(&mut engine, 0, last + 20), Err(STALE.into()));
        // Updates that name no position say nothing about the new place.
        let last = stand(&mut engine, last, last + 5_000);
        assert_eq!(mount(&mut engine, 0, last + 20), Err(STALE.into()));
        if matches!(origin, PositionOrigin::ServerCorrection) {
            // A report from before the acknowledgement stays queued.
            let sequence = latest(&engine) + 1;
            report(&mut engine, sequence, Some(102), None, last + 30);
            assert_eq!(mount(&mut engine, 0, last + 40), Err(STALE.into()));
            let tracking = &mut engine.active.as_mut().unwrap().tracking;
            let sent = crate::correction_ack::quantized(at).unwrap();
            assert!(tracking.bind_correction(7, sent));
            let acknowledged = crate::correction_ack::Item {
                object_type: 3,
                object_index: 0,
                field_index: 5,
                server_sequence: 7,
                client_sequence: sequence,
            };
            assert!(tracking.acknowledge_correction(acknowledged, 0, sequence));
        } else {
            let sequence = latest(&engine) + 1;
            report(&mut engine, sequence, Some(102), None, last + 30);
        }
        assert_eq!(mount(&mut engine, 0, last + 50), Ok(()));
    }
}

#[test]
fn old_and_unowned_updates_do_not_keep_a_position_current() {
    let mut engine = arena();
    walk(&mut engine);
    let newest = latest(&engine);
    for now in (2_000..=10_000).step_by(1000) {
        // A repeat of the newest update, then one that asks for a resend.
        report(&mut engine, newest, None, Some(1), now);
        owner_update(&mut engine, now + 1, 1);
    }
    assert_eq!(mount(&mut engine, 0, 10_010), Err(STALE.into()));
}

#[test]
fn a_position_lost_in_a_long_gap_needs_a_new_report() {
    let idle_after_gap = |missed: u32| {
        let mut engine = arena();
        walk(&mut engine);
        let sequence = latest(&engine) + 1 + missed;
        report(&mut engine, sequence, None, Some(1), 1_900);
        let last = stand(&mut engine, 1_900, 6_000);
        (engine, last)
    };
    let (mut engine, last) = idle_after_gap(15);
    assert_eq!(mount(&mut engine, 0, last + 10), Ok(()));
    let (mut engine, last) = idle_after_gap(16);
    assert_eq!(mount(&mut engine, 0, last + 10), Err(STALE.into()));
    let sequence = latest(&engine) + 1;
    report(&mut engine, sequence, Some(103), None, last + 20);
    assert_eq!(mount(&mut engine, 0, last + 30), Ok(()));
}

#[test]
fn a_standing_player_out_of_reach_is_still_refused() {
    let mut engine = arena();
    walk(&mut engine);
    let sequence = latest(&engine) + 1;
    report(&mut engine, sequence, Some(109), None, 1_050);
    let last = stand(&mut engine, 1_050, 11_000);
    assert_eq!(
        mount(&mut engine, 0, last + 10),
        Err("ground_mount_out_of_range".into())
    );
}

#[test]
fn a_player_who_stood_beside_an_apc_for_30_seconds_can_board() {
    // As logged on the test server: an update without a position every second,
    // and the button pressed just before the next one.
    let mut engine = arena();
    walk(&mut engine);
    let last = stand(&mut engine, 1_000, 31_000);
    assert_eq!(last, 31_000);
    assert_eq!(mount(&mut engine, 0, last + 990), Ok(()));
    // Changing seats in place never asks for a position, however long the ride.
    let last = stand(&mut engine, last + 990, 61_990);
    assert_eq!(mount(&mut engine, 2, last + 990), Ok(()));
}
