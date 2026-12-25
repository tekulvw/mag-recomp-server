//! Synthetic checks for `--development-spawn-correction`: invented positions,
//! identities and timings only.
use super::*;
use crate::human_kill_reward_tests::fixture;
use crate::protocol_v212::live_objects::BitIn;

const OWNER: &str = "synthetic-reservation-0001";
const PEER: &str = "synthetic-reservation-0000";

fn point(x: f32, y: f32, z: f32) -> replication::CharacterPosition {
    replication::CharacterPosition { x, y, z }
}
fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["op"] == op)
        .collect()
}
fn phases(engine: &Engine<Vec<u8>>) -> Vec<String> {
    records(engine, "development_spawn_correction")
        .iter()
        .map(|r| r["phase"].as_str().unwrap().to_owned())
        .collect()
}
fn tick(engine: &mut Engine<Vec<u8>>, ms: u64) -> Response {
    let response = engine.tick_world(Duration::from_millis(ms), ms / 1000, format!("tick-{ms}"));
    assert!(response.ok, "{:?}", response.error);
    response
}
fn actor<'a>(engine: &'a Engine<Vec<u8>>, id: &str) -> &'a Active {
    engine.spawn_correction_actor(id).unwrap()
}
/// The fixture's active owner as an SVER player; the peer stays Raven.
fn sver_owner(config: Option<Config>) -> Engine<Vec<u8>> {
    let mut engine = fixture();
    engine
        .active
        .as_mut()
        .unwrap()
        .reservation
        .character
        .faction = 2;
    if let Some(config) = config {
        engine = engine.with_development_spawn_correction(config);
    }
    engine.enable_world_ticks();
    engine
}
fn sver_config() -> Config {
    Config::default()
        .with_point(2, point(150.25, 120.5, 300.75))
        .unwrap()
}
/// The owner's Character update among `response`, as (sequence, position).
fn owner_updates(
    engine: &Engine<Vec<u8>>,
    response: &Response,
    id: &str,
) -> Vec<(u32, replication::CharacterPosition)> {
    let owner = engine.active.as_ref().unwrap().reservation.player;
    response
        .messages
        .iter()
        .filter(|m| m.reservation_id == id)
        .filter_map(|m| {
            correction_ack::owner_position_packet(
                &protocol::decode_hex(&m.payload_hex),
                owner,
                engine.wire_profile,
            )
        })
        .collect()
}

#[test]
fn points_parse_by_number_or_name_and_refuse_bad_values() {
    assert_eq!(
        Config::parse_point("0:10,120.5,20").unwrap(),
        (0, point(10., 120.5, 20.))
    );
    assert_eq!(Config::parse_point("SVER: 1, 2, 3").unwrap().0, 2);
    assert_eq!(Config::parse_point("raven:1,2,3").unwrap().0, 1);
    // Positions are quantized to the wire's 1/32 m on parse.
    assert_eq!(
        Config::parse_point("valor:10.01,1,1").unwrap().1,
        point(10., 1., 1.)
    );
    for bad in [
        "",
        "3:1,2,3",
        "x:1,2,3",
        "0:1,2",
        "0:1,2,3,4",
        "0:1,a,3",
        "0:-1,2,3",
        "0:4000,2,3",
        "0:nan,2,3",
        "1,2,3",
    ] {
        assert!(Config::parse_point(bad).is_err(), "{bad}");
    }
    let config = Config::default().with_point(0, point(1., 2., 3.)).unwrap();
    // One point: every life goes there.
    for life in 0..4 {
        assert_eq!(config.point(0, life), Some(point(1., 2., 3.)));
    }
    assert_eq!(config.point(1, 0), None);
    // Repeating a faction appends, up to the bound.
    let mut full = config;
    for i in 1..MAX_POINTS_PER_FACTION {
        full = full.with_point(0, point(i as f32, 2., 3.)).unwrap();
    }
    assert_eq!(full.points(0).len(), MAX_POINTS_PER_FACTION);
    assert_eq!(
        full.with_point(0, point(9., 9., 9.)),
        Err("too_many_development_spawn_correction_points")
    );
    assert_eq!(config.delay(), DEFAULT_DELAY);
    assert!(
        config
            .with_delay(MAX_DELAY + Duration::from_millis(1))
            .is_err()
    );
    assert!(Config::default().is_empty());
    assert!(!config.is_empty());
    // An empty configuration leaves the engine without the hook.
    assert!(
        fixture()
            .with_development_spawn_correction(Config::default())
            .development_spawn_correction
            .is_none()
    );
}

#[test]
fn off_or_for_another_faction_the_log_and_messages_are_unchanged() {
    let run = |config: Option<Config>| {
        let mut engine = sver_owner(None);
        // Everyone in this run is Raven, so an SVER point names nobody.
        engine
            .active
            .as_mut()
            .unwrap()
            .reservation
            .character
            .faction = 1;
        if let Some(config) = config {
            engine = engine.with_development_spawn_correction(config);
        }
        let mut sent = Vec::new();
        for ms in (0..=12_000).step_by(50) {
            sent.push(tick(&mut engine, ms).messages);
        }
        let tracked = format!("{:?}", engine.active.as_ref().unwrap().tracking.sample);
        (engine.writer, format!("{sent:?}"), tracked)
    };
    let plain = run(None);
    assert_eq!(run(Some(Config::default())), plain);
    assert_eq!(run(Some(sver_config())), plain);
}

#[test]
fn one_correction_per_life_after_the_delay_reaches_owner_and_peers() {
    let config = sver_config()
        .with_delay(Duration::from_millis(3000))
        .unwrap();
    let target = config.point(2, 0).unwrap();
    let mut engine = sver_owner(Some(config));
    let owner = engine.active.as_ref().unwrap().reservation.player;
    let before = actor(&engine, OWNER).tracking.sample.unwrap().position;
    assert_ne!(before, target);
    // The life is noticed at 1000 ms; nothing is sent before 4000 ms.
    let mut queued_at = None;
    let mut owner_seen = Vec::new();
    let mut peer_seen = Vec::new();
    // Before the 5 s ACK timeout.
    for ms in (1000..=8000).step_by(50) {
        let response = tick(&mut engine, ms);
        let mine = owner_updates(&engine, &response, OWNER);
        if !mine.is_empty() && queued_at.is_none() {
            queued_at = Some(ms);
        }
        owner_seen.extend(mine);
        peer_seen.extend(owner_updates(&engine, &response, PEER));
    }
    assert_eq!(queued_at, Some(4000));
    assert_eq!(owner_seen.len(), 1, "{owner_seen:?}");
    assert_eq!(peer_seen.len(), 1, "{peer_seen:?}");
    let (sequence, position) = owner_seen[0];
    assert_eq!(position, target);
    assert_eq!(peer_seen[0].1, target);
    // The server tracks the push at once and waits for the owner's ACK.
    let tracking = &actor(&engine, OWNER).tracking;
    assert_eq!(tracking.sample.unwrap().position, target);
    assert!(matches!(
        tracking.sample.unwrap().origin,
        player_tracking::PositionOrigin::ServerCorrection
    ));
    assert_eq!(
        tracking
            .pending_correction
            .as_ref()
            .unwrap()
            .server_sequence,
        Some(sequence)
    );
    assert_eq!(
        actor(&engine, OWNER).owner_fields.position,
        Some(target),
        "late joiners see the corrected position"
    );
    // Nothing happens to the Raven peer, who has no point.
    assert!(actor(&engine, PEER).spawn_correction.is_none());
    assert_eq!(phases(&engine), ["queued", "sent"]);
    let logged = records(&engine, "development_spawn_correction");
    assert_eq!(logged[0]["player_id"], owner);
    assert_eq!(logged[0]["faction"], 2);
    assert_eq!(logged[0]["generation"], 4);
    assert_eq!(logged[0]["position"], json!(target));
    assert_eq!(logged[0]["from"], json!(before));
    assert_eq!(logged[1]["update_sequence"], sequence);

    // The owner acknowledges field 5 of its own Character at that sequence.
    let mut ack = engine
        .wire_profile
        .wire_message_type(8)
        .to_be_bytes()
        .to_vec();
    ack.push(1);
    ack.extend(sequence.to_be_bytes());
    ack.extend(40u32.to_be_bytes());
    ack.extend([3]);
    ack.extend(owner.to_be_bytes());
    ack.push(5);
    crate::spawn_progression::dispatch(&mut engine, &ack, 8100).unwrap();
    let event = records(&engine, "event").pop().unwrap();
    assert_eq!(event["decoded"]["type"], "correction_ack");
    assert_eq!(event["decoded"]["accepted"], true);
    assert!(!actor(&engine, OWNER).tracking.correction_pending());
    tick(&mut engine, 8150);
    assert_eq!(phases(&engine), ["queued", "sent", "resolved"]);
    for ms in (8200..=20_000).step_by(50) {
        let response = tick(&mut engine, ms);
        assert!(owner_updates(&engine, &response, OWNER).is_empty());
    }
    assert_eq!(phases(&engine).len(), 3);

    // The next life gets its own correction, the delay after it starts.
    engine.active.as_mut().unwrap().life = CharacterLife::Alive {
        generation: 5,
        health_quarter_points: 120,
    };
    let mut again = Vec::new();
    for ms in (20_050..=23_100).step_by(50) {
        let response = tick(&mut engine, ms);
        if !owner_updates(&engine, &response, OWNER).is_empty() {
            again.push(ms);
        }
    }
    assert_eq!(again, [23_050]);
    let logged = records(&engine, "development_spawn_correction");
    assert_eq!(logged[3]["phase"], "queued");
    assert_eq!(logged[3]["generation"], 5);
}

#[test]
fn an_unacknowledged_correction_is_abandoned_and_owner_reports_resume() {
    let mut engine = sver_owner(Some(
        sver_config().with_delay(Duration::from_millis(0)).unwrap(),
    ));
    tick(&mut engine, 1000);
    tick(&mut engine, 1050);
    assert_eq!(phases(&engine), ["queued", "sent"]);
    assert!(actor(&engine, OWNER).tracking.correction_pending());
    // A report from the owner, still at its old place, is only queued.
    let player = engine.active.as_ref().unwrap().reservation.player;
    let fields = player_tracking::ClientCharacterFields {
        position: Some(point(101., 3., 101.)),
        ..Default::default()
    };
    let report = replication::multiplayer::CharacterOwnerDelta {
        sequence: 30,
        timestamp_ms: 1100,
        player,
        fields: &fields,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    crate::spawn_progression::dispatch(&mut engine, &report, 1100).unwrap();
    assert_eq!(
        actor(&engine, OWNER).tracking.sample.unwrap().position,
        point(150.25, 120.5, 300.75)
    );
    for ms in (1100..6050).step_by(50) {
        tick(&mut engine, ms);
    }
    assert_eq!(phases(&engine), ["queued", "sent"]);
    let response = tick(&mut engine, 6050);
    assert_eq!(phases(&engine), ["queued", "sent", "abandoned"]);
    let tracking = &actor(&engine, OWNER).tracking;
    assert!(!tracking.correction_pending());
    assert_eq!(tracking.sample.unwrap().position, point(101., 3., 101.));
    assert_eq!(tracking.accepted_position_sequence, 30);
    // Peers get the owner's own position back; the owner is not pushed again.
    assert_eq!(
        owner_updates(&engine, &response, PEER),
        vec![(
            owner_updates(&engine, &response, PEER)[0].0,
            point(101., 3., 101.)
        )]
    );
    assert!(owner_updates(&engine, &response, OWNER).is_empty());
}

#[test]
fn a_seated_player_is_left_alone_for_that_life() {
    let mut engine = sver_owner(Some(
        sver_config()
            .with_delay(Duration::from_millis(100))
            .unwrap(),
    ));
    engine.active.as_mut().unwrap().mounted_seat = Some(1);
    for ms in (1000..=2000).step_by(50) {
        let response = tick(&mut engine, ms);
        assert!(owner_updates(&engine, &response, OWNER).is_empty());
    }
    assert_eq!(phases(&engine), ["skipped"]);
}

/// Reads one 2.12 position-only Character update: the header, a 23-bit type
/// mask with only Character (3), one object, and 23 field bits with only
/// field 5 set, its 49-bit position, then the list end.
fn read_v212_position(bytes: &[u8]) -> (u32, u16, replication::CharacterPosition) {
    let mut bits = BitIn::new(bytes);
    assert_eq!(bits.read(16).unwrap(), 0x0008);
    let sequence = bits.read(32).unwrap() as u32;
    assert_eq!(bits.read(32).unwrap(), 0, "nak");
    assert_eq!(bits.read(16).unwrap(), 0, "client index");
    assert_eq!(
        bits.read(crate::protocol_v212::first_match::OBJECT_TYPE_BITS)
            .unwrap(),
        1 << 3
    );
    bits.read(32).unwrap();
    assert_eq!(bits.read(1).unwrap(), 1);
    let index = bits.read(16).unwrap() as u16;
    let mut position = None;
    for field in 0..23 {
        let present = bits.read(1).unwrap();
        assert_eq!(present == 1, field == 5, "field {field}");
        if field == 5 {
            let mut axis = |signed: bool| {
                let negative = signed && bits.read(1).unwrap() == 1;
                let value = bits.read(11).unwrap() as f32 + bits.read(5).unwrap() as f32 / 32.;
                if negative { -value } else { value }
            };
            position = Some(point(axis(false), axis(true), axis(false)));
        }
    }
    assert_eq!(bits.read(1).unwrap(), 0, "one Character only");
    (sequence, index, position.unwrap())
}

#[test]
fn on_the_1793_path_the_push_is_a_position_only_character_update_and_its_ack_binds() {
    use crate::protocol_v212::{
        OptIn,
        live::{Dialect, Inbound, LiveConfig},
    };
    let dialect = Dialect::new(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default());
    let mut engine = sver_owner(Some(
        sver_config().with_delay(Duration::from_millis(0)).unwrap(),
    ));
    let owner = engine.active.as_ref().unwrap().reservation.player;
    tick(&mut engine, 1000);
    let mut response = tick(&mut engine, 1050);
    let v1 = owner_updates(&engine, &response, OWNER);
    assert_eq!(v1.len(), 1);
    engine.v212_outbound(dialect, &mut response, Duration::from_millis(1050), 1);
    let pushed: Vec<_> = response
        .messages
        .iter()
        .filter(|m| m.reservation_id == OWNER && m.payload_hex.starts_with("0008"))
        .map(|m| protocol::decode_hex(&m.payload_hex))
        .collect();
    assert_eq!(pushed.len(), 1, "{pushed:02x?}");
    assert!(records(&engine, "v212_transcode_note").is_empty());
    let (sequence, index, position) = read_v212_position(&pushed[0]);
    assert_eq!((sequence, index), (v1[0].0, owner));
    assert_eq!(position, point(150.25, 120.5, 300.75));
    // The 2.12 client's 0009 ACK {u32, u32, u8 3, u16 index, u8 field 5}
    // comes back as the v1.0 ACK that releases the correction.
    let mut ack = vec![0x00, 0x09, 1];
    ack.extend(sequence.to_be_bytes());
    ack.extend(12u32.to_be_bytes());
    ack.push(3);
    ack.extend(owner.to_be_bytes());
    ack.push(5);
    let Inbound::Forward(v1_ack) = dialect.inbound(&ack).unwrap() else {
        panic!("the ACK has a v1.0 form");
    };
    crate::spawn_progression::dispatch(&mut engine, &v1_ack, 1100).unwrap();
    assert_eq!(
        records(&engine, "event").pop().unwrap()["decoded"]["accepted"],
        true
    );
    tick(&mut engine, 1150);
    assert_eq!(phases(&engine), ["queued", "sent", "resolved"]);
}

/// Three SVER points in life order.
fn sver_cycle() -> Config {
    [
        point(10., 120., 20.),
        point(30., 121., 40.),
        point(50., 122., 60.),
    ]
    .into_iter()
    .fold(Config::default(), |config, p| {
        config.with_point(2, p).unwrap()
    })
    .with_delay(Duration::from_millis(0))
    .unwrap()
}
/// Starts life `generation`, ticks until its correction is queued, and
/// returns the queued position.
fn next_life(
    engine: &mut Engine<Vec<u8>>,
    generation: u32,
    start_ms: u64,
) -> replication::CharacterPosition {
    engine.active.as_mut().unwrap().life = CharacterLife::Alive {
        generation,
        health_quarter_points: 120,
    };
    let mut seen = Vec::new();
    for ms in (start_ms..start_ms + 500).step_by(50) {
        let response = tick(engine, ms);
        seen.extend(owner_updates(engine, &response, OWNER));
    }
    assert_eq!(seen.len(), 1, "one correction per life: {seen:?}");
    seen[0].1
}

#[test]
fn a_list_of_points_cycles_per_life_and_wraps() {
    let mut engine = sver_owner(Some(sver_cycle()));
    let order: Vec<_> = (0..7)
        .map(|life| next_life(&mut engine, 4 + life, 1000 + u64::from(life) * 1000))
        .collect();
    let [a, b, c] = [
        point(10., 120., 20.),
        point(30., 121., 40.),
        point(50., 122., 60.),
    ];
    assert_eq!(order, [a, b, c, a, b, c, a]);
    let queued: Vec<_> = records(&engine, "development_spawn_correction")
        .into_iter()
        .filter(|r| r["phase"] == "queued")
        .collect();
    assert_eq!(queued.len(), 7);
    for (life, record) in queued.iter().enumerate() {
        assert_eq!(record["life_index"], life);
        assert_eq!(record["point_index"], life % 3);
        assert_eq!(record["point_count"], 3);
    }
}

#[test]
fn a_new_round_starts_the_list_again() {
    let mut engine = sver_owner(Some(sver_cycle()));
    assert_eq!(next_life(&mut engine, 4, 1000), point(10., 120., 20.));
    assert_eq!(next_life(&mut engine, 5, 2000), point(30., 121., 40.));
    engine.round_number += 1;
    // Even the same life generation counts as the first life of the new round.
    assert_eq!(next_life(&mut engine, 5, 3000), point(10., 120., 20.));
    assert_eq!(next_life(&mut engine, 6, 4000), point(30., 121., 40.));
}

#[test]
fn a_single_point_names_no_place_in_its_records() {
    let mut engine = sver_owner(Some(
        sver_config().with_delay(Duration::from_millis(0)).unwrap(),
    ));
    let target = point(150.25, 120.5, 300.75);
    assert_eq!(next_life(&mut engine, 4, 1000), target);
    assert_eq!(next_life(&mut engine, 5, 2000), target);
    for record in records(&engine, "development_spawn_correction") {
        assert!(record.get("life_index").is_none(), "{record}");
        assert!(record.get("point_index").is_none(), "{record}");
    }
}
