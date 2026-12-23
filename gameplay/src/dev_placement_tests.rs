//! Synthetic checks for `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE`: invented
//! positions, identities, files and timings only.
use super::*;
use crate::human_kill_reward_tests::fixture;

const OWNER: &str = "synthetic-reservation-0001";
const PEER: &str = "synthetic-reservation-0000";

fn point(x: f32, y: f32, z: f32) -> replication::CharacterPosition {
    replication::CharacterPosition { x, y, z }
}
pub(crate) fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["op"] == op)
        .collect()
}
/// A fresh request file path in the temporary directory.
pub(crate) fn request_path(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "dev-placement-{name}-{}-{n}.json",
        std::process::id()
    ))
}
/// Writes the file so its size or time differs from the last write.
pub(crate) fn write(path: &std::path::Path, value: &Value) {
    let before = std::fs::metadata(path).ok();
    let mut text = value.to_string();
    loop {
        std::fs::write(path, &text).unwrap();
        let after = std::fs::metadata(path).unwrap();
        let same = before.as_ref().is_some_and(|before| {
            before.len() == after.len() && before.modified().ok() == after.modified().ok()
        });
        if !same {
            return;
        }
        text.push(' ');
    }
}
pub(crate) fn v212() -> Option<protocol_v212::live::Dialect> {
    Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default(),
    ))
}
/// The two-human fixture as a 2.12 world, watching `path` if given.
fn world(path: Option<&std::path::Path>) -> Engine<Vec<u8>> {
    let mut engine = fixture();
    engine.v212 = v212();
    if let Some(path) = path {
        engine = engine.with_dev_placement_file(path.to_owned());
    }
    engine
}
fn place(engine: &mut Engine<Vec<u8>>, ms: u64) {
    engine
        .tick_dev_placement(Duration::from_millis(ms), ms / 1000)
        .unwrap();
}
fn actor<'a>(engine: &'a Engine<Vec<u8>>, id: &str) -> &'a Active {
    engine.dev_placement_actor(id).unwrap()
}
fn owner_player(engine: &Engine<Vec<u8>>) -> u16 {
    actor(engine, OWNER).reservation.player
}
/// The owner's Character position updates queued for `id`.
fn queued_positions(engine: &Engine<Vec<u8>>, id: &str) -> Vec<replication::CharacterPosition> {
    let owner = owner_player(engine);
    actor(engine, id)
        .pending_shared
        .iter()
        .filter_map(|wire| correction_ack::owner_position_packet(wire, owner, engine.wire_profile))
        .map(|(_, position)| position)
        .collect()
}

#[test]
fn the_setting_is_off_unless_set_and_takes_an_absolute_path() {
    for off in [None, Some(""), Some("  ")] {
        assert_eq!(setting(off), Ok(None));
    }
    assert_eq!(
        setting(Some(" /logs/dev-placement.json ")),
        Ok(Some(PathBuf::from("/logs/dev-placement.json")))
    );
    assert_eq!(
        setting(Some("dev-placement.json")),
        Err("invalid_v212_dev_placement_file")
    );
}

#[test]
fn requests_parse_and_refuse_bad_values() {
    let one = parse(
        r#"{"id":"a1","player":3,"position":[10,2.5,20],"yaw_deg":90,"snap_to_ground":true}"#,
    )
    .unwrap();
    let request = one[0].as_ref().unwrap();
    assert_eq!(request.player, Some(3));
    assert_eq!(request.position, Some([10., 2.5, 20.]));
    assert!(request.snap_to_ground && request.vehicle.is_none());
    // 0 faces +z (north), 90 faces +x (west).
    assert_eq!(request.packed_yaw(), Some(256));
    let [x, y, z, w] = request.rotation().unwrap();
    assert!(x == 0. && z == 0. && (y - w).abs() < 1e-6 && (y * y + w * w - 1.).abs() < 1e-6);
    let yaw = |deg: f32| Request {
        yaw_deg: Some(deg),
        ..request.clone()
    };
    assert_eq!(yaw(0.).packed_yaw(), Some(0));
    assert_eq!(yaw(-90.).packed_yaw(), Some(768));
    assert_eq!(yaw(359.9).packed_yaw(), Some(0));
    assert_eq!(yaw(180.).packed_yaw(), Some(512));

    let many = parse(
        r#"[{"id":"v1","reservation_prefix":"abc","position":[1,2,3],"vehicle":{"mode":"driven"}},
            {"id":"v2","position":[1,2,3],"vehicle":{"mode":"empty","index":4}}]"#,
    )
    .unwrap();
    assert_eq!(
        many[0].as_ref().unwrap().vehicle.unwrap().mode,
        VehicleMode::Driven
    );
    assert_eq!(many[1].as_ref().unwrap().vehicle.unwrap().index, Some(4));

    for (text, id, reason) in [
        (
            r#"{"id":"b","position":[1,2,3]}"#,
            Some("b"),
            "target_required",
        ),
        (
            r#"{"id":"","player":1,"position":[1,2,3]}"#,
            Some(""),
            "invalid_request_id",
        ),
        (
            r#"{"id":"b","player":1,"reservation_prefix":"","position":[1,2,3]}"#,
            Some("b"),
            "invalid_reservation_prefix",
        ),
        (
            r#"{"id":"b","position":[1,2,3],"vehicle":{"mode":"empty"}}"#,
            Some("b"),
            "empty_vehicle_index_required",
        ),
        (
            r#"{"id":"b","player":1,"position":[1,2,3],"vehicle":{"mode":"empty","index":1}}"#,
            Some("b"),
            "empty_vehicle_takes_no_target",
        ),
        (
            r#"{"id":"b","position":[1,2,3],"vehicle":{"mode":"driven"}}"#,
            Some("b"),
            "target_required",
        ),
    ] {
        let parsed = parse(text).unwrap();
        let (got_id, got) = parsed[0].as_ref().unwrap_err();
        assert_eq!(got_id.as_deref(), id, "{text}");
        assert_eq!(got, reason, "{text}");
    }
    for text in [
        r#"{"id":"b","player":1,"position":[1,2]}"#,
        r#"{"id":"b","player":1,"position":[1,2,3],"teleport":true}"#,
        r#"{"id":"b","player":1,"position":[1,2,3],"vehicle":{"mode":"flying"}}"#,
        r#"{"player":1,"position":[1,2,3]}"#,
    ] {
        let parsed = parse(text).unwrap();
        let (_, reason) = parsed[0].as_ref().unwrap_err();
        assert!(reason.starts_with("request_invalid"), "{text}: {reason}");
    }
    assert!(parse("not json").unwrap_err().starts_with("file_invalid"));
    assert!(parse("3").unwrap_err().starts_with("file_invalid"));
    let nine = Value::Array(vec![json!({"id":"x","player":1,"position":[1,2,3]}); 9]);
    assert_eq!(
        parse(&nine.to_string()).unwrap_err(),
        "file_too_many_requests"
    );
}

#[test]
fn off_absent_or_outside_a_2_12_world_the_log_and_messages_are_unchanged() {
    let request = json!({"id":"r1","player":1,"position":[150,120,300]});
    let run = |mode: u8| {
        let path = request_path("inert");
        let mut engine = fixture();
        if mode != 3 {
            engine.v212 = v212();
        }
        match mode {
            // On, but no file yet.
            1 => engine = engine.with_dev_placement_file(path.clone()),
            // On in a 2.12 world (mode 2) or a v1.0 world (mode 3), with a
            // request waiting.
            2 | 3 => engine = engine.with_dev_placement_file(path.clone()),
            _ => (),
        }
        if mode >= 2 {
            write(&path, &request);
        }
        engine.enable_world_ticks();
        let mut sent = Vec::new();
        for ms in (0..=3_000).step_by(50) {
            sent.push(
                engine
                    .tick_world(Duration::from_millis(ms), ms / 1000, format!("tick-{ms}"))
                    .messages,
            );
        }
        let tracked = format!("{:?}", engine.active.as_ref().unwrap().tracking.sample);
        let _ = std::fs::remove_file(&path);
        (engine.writer, format!("{sent:?}"), tracked)
    };
    let plain = run(0);
    assert_eq!(run(1), plain);
    // The world tick runs the watcher: the same request moves a 2.12 player.
    let (log, _, tracked) = run(2);
    assert!(
        String::from_utf8(log)
            .unwrap()
            .contains(r#""op":"dev_placement""#)
    );
    assert_ne!(tracked, plain.2);
    let (plain_v1_log, plain_v1_sent, plain_v1_tracked) = {
        let mut engine = fixture();
        engine.enable_world_ticks();
        let mut sent = Vec::new();
        for ms in (0..=3_000).step_by(50) {
            sent.push(
                engine
                    .tick_world(Duration::from_millis(ms), ms / 1000, format!("tick-{ms}"))
                    .messages,
            );
        }
        let tracked = format!("{:?}", engine.active.as_ref().unwrap().tracking.sample);
        (engine.writer, format!("{sent:?}"), tracked)
    };
    assert_eq!(run(3), (plain_v1_log, plain_v1_sent, plain_v1_tracked));
    // Without the setting the engine holds no watcher at all.
    assert!(fixture().dev_placement.is_none());
}

#[test]
fn a_request_left_in_the_file_at_startup_is_not_applied() {
    let path = request_path("baseline");
    write(
        &path,
        &json!({"id":"old","player":1,"position":[150,120,300]}),
    );
    let mut engine = world(Some(&path));
    assert_eq!(
        engine.dev_placement_describe().unwrap()["seen_ids"],
        json!(["old"])
    );
    let before = actor(&engine, OWNER).tracking.sample;
    for ms in (0..1000).step_by(50) {
        place(&mut engine, ms);
    }
    assert!(records(&engine, "dev_placement").is_empty());
    assert_eq!(
        format!("{:?}", actor(&engine, OWNER).tracking.sample),
        format!("{before:?}")
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_on_foot_placement_is_a_server_correction_applied_once_per_id() {
    let path = request_path("onfoot");
    let mut engine = world(Some(&path));
    let owner = owner_player(&engine);
    let target = point(150.25, 120.5, 300.75);
    let before = actor(&engine, OWNER).tracking.sample.unwrap().position;
    assert_ne!(before, target);
    engine
        .active
        .as_mut()
        .unwrap()
        .tracking
        .previous_client_sample = engine.active.as_ref().unwrap().tracking.sample;
    write(
        &path,
        &json!({"id":"p1","player":owner,"position":[150.25,120.5,300.75],"yaw_deg":90}),
    );
    place(&mut engine, 1000);
    let rows = records(&engine, "dev_placement");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row["outcome"], "applied", "{row}");
    assert_eq!(row["request_id"], "p1");
    assert_eq!(row["reservation_id"], OWNER);
    assert_eq!(row["player_id"], owner);
    assert_eq!(row["final_position"], json!(target));
    assert_eq!(row["from"], json!(before));
    assert_eq!(row["packed_yaw"], 256);
    assert_eq!(row["mechanism"], "character_position_correction");
    assert!(row.get("ground_snap").is_none());

    // The server holds the new position until the owner acknowledges it.
    let placed = actor(&engine, OWNER);
    let sample = placed.tracking.sample.unwrap();
    assert_eq!(sample.position, target);
    assert!(matches!(
        sample.origin,
        player_tracking::PositionOrigin::ServerCorrection
    ));
    assert!(placed.tracking.previous_client_sample.is_none());
    assert!(placed.tracking.correction_pending());
    assert_eq!(placed.owner_fields.position, Some(target));
    assert_eq!(placed.owner_fields.yaw, Some(256));
    // The fall tracker restarts from the new height, so the jump is no fall.
    assert!(
        format!("{:?}", placed.fall_tracker).contains("position_y: Some(120.5)"),
        "{:?}",
        placed.fall_tracker
    );
    // The owner and the peer each get the update.
    assert_eq!(queued_positions(&engine, OWNER), [target]);
    assert_eq!(queued_positions(&engine, PEER), [target]);

    // The same id again, or an unchanged file, does nothing more.
    place(&mut engine, 1050);
    write(
        &path,
        &json!({"id":"p1","player":owner,"position":[10,1,10]}),
    );
    place(&mut engine, 1100);
    assert_eq!(records(&engine, "dev_placement").len(), 1);
    assert_eq!(queued_positions(&engine, OWNER), [target]);

    // An owner that never acknowledges loses the lock after the timeout.
    for ms in (1150..6000).step_by(50) {
        place(&mut engine, ms);
    }
    assert!(records(&engine, "dev_placement_ack").is_empty());
    place(&mut engine, 6000);
    let acks = records(&engine, "dev_placement_ack");
    assert_eq!(acks.len(), 1);
    assert_eq!(acks[0]["phase"], "abandoned");
    assert_eq!(acks[0]["request_id"], "p1");
    assert!(!actor(&engine, OWNER).tracking.correction_pending());

    // A new id applies again.
    write(
        &path,
        &json!({"id":"p2","reservation_prefix":"synthetic-reservation-0001","position":[20,3,30]}),
    );
    place(&mut engine, 6100);
    let rows = records(&engine, "dev_placement");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["outcome"], "applied", "{}", rows[1]);
    assert_eq!(
        actor(&engine, OWNER).tracking.sample.unwrap().position,
        point(20., 3., 30.)
    );
    // An acknowledged placement resolves on the next tick.
    engine.active.as_mut().unwrap().tracking.pending_correction = None;
    place(&mut engine, 6150);
    let acks = records(&engine, "dev_placement_ack");
    assert_eq!(acks.len(), 2);
    assert_eq!(acks[1]["phase"], "resolved");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn refusals_name_their_reason_and_change_nothing() {
    let path = request_path("refuse");
    let mut engine = world(Some(&path));
    let owner = owner_player(&engine);
    let mut ms = 1000;
    let mut refuse = |engine: &mut Engine<Vec<u8>>, request: Value, reason: &str| {
        let before = format!("{:?}", actor(engine, OWNER).tracking.sample);
        write(&path, &request);
        place(engine, ms);
        ms += 50;
        let row = records(engine, "dev_placement").pop().unwrap();
        assert_eq!(row["outcome"], "refused", "{row}");
        assert_eq!(row["reason"], reason, "{row}");
        assert_eq!(
            format!("{:?}", actor(engine, OWNER).tracking.sample),
            before
        );
        assert!(queued_positions(engine, OWNER).is_empty());
    };
    refuse(
        &mut engine,
        json!({"id":"r1","player":999,"position":[1,2,3]}),
        "target_not_found",
    );
    refuse(
        &mut engine,
        json!({"id":"r2","reservation_prefix":"synthetic-reservation-000","position":[1,2,3]}),
        "target_ambiguous",
    );
    refuse(
        &mut engine,
        json!({"id":"r3","player":owner,"position":[-1,2,3]}),
        "position_invalid",
    );
    refuse(
        &mut engine,
        json!({"id":"r4","player":owner,"position":[1,2,3],"snap_to_ground":true}),
        "no_collision_world",
    );
    refuse(
        &mut engine,
        json!({"id":"r5","position":[1,2,3]}),
        "target_required",
    );
    refuse(
        &mut engine,
        json!({"id":"r6","player":owner,"position":[1,2,3],"vehicle":{"mode":"driven"}}),
        "not_mounted",
    );
    refuse(
        &mut engine,
        json!({"id":"r7","position":[1,2,3],"vehicle":{"mode":"empty","index":0}}),
        "no_ground_vehicles",
    );
    engine.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: 0,
        seat: 2,
    });
    refuse(
        &mut engine,
        json!({"id":"r8","player":owner,"position":[1,2,3]}),
        "mounted",
    );
    refuse(
        &mut engine,
        json!({"id":"r9","player":owner,"position":[1,2,3],"vehicle":{"mode":"driven"}}),
        "mounted_but_not_driver",
    );
    engine.active.as_mut().unwrap().ground_seat = None;
    engine.active.as_mut().unwrap().life = CharacterLife::AwaitingFirstSpawn;
    refuse(
        &mut engine,
        json!({"id":"r10","player":owner,"position":[1,2,3]}),
        "not_alive",
    );
    // A file that is not JSON is one refusal, once.
    std::fs::write(&path, "{not json").unwrap();
    place(&mut engine, 5000);
    place(&mut engine, 5050);
    let rows = records(&engine, "dev_placement");
    let last = rows.last().unwrap();
    assert_eq!(last["request_id"], Value::Null);
    assert!(last["reason"].as_str().unwrap().starts_with("file_invalid"));
    assert_eq!(rows.len(), 11);
    std::fs::remove_file(path).unwrap();
}
