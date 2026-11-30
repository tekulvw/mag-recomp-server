use super::*;

// Synthetic protocol fixtures: invented reservations in the real shared engine.
fn event(engine: &mut Engine<Vec<u8>>, player: u16, payload: &[u8]) -> Response {
    event_at(engine, player, payload, Duration::ZERO)
}
fn event_at(engine: &mut Engine<Vec<u8>>, player: u16, payload: &[u8], now: Duration) -> Response {
    engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: format!("synthetic-protocol-{player}"),
            reservation_id: format!("synthetic-reservation-{player:04}"),
            world_id: 1,
            player_id: player,
            transport: Transport::Tcp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(payload),
        },
        now,
        1,
    )
}
fn protocol_info(protocol: u32) -> Vec<u8> {
    protocol::ProtocolInfo { protocol, build: 0 }.encode()
}
fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["op"] == op)
        .collect()
}
fn configure(engine: &mut Engine<Vec<u8>>, protocol: Option<u32>) -> Response {
    engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "synthetic-protocol-configure".into(),
            minimum_players: 1,
            minimum_players_per_team: [0; 2],
            maximum_players: 8,
            application_id: 20231,
            protocol,
        },
        Duration::ZERO,
        1,
    )
}

#[test]
fn configure_match_selects_the_profile_by_protocol_and_refuses_212() {
    let mut engine = engine();
    let refused = configure(&mut engine, Some(1793));
    assert_eq!(
        refused.error.as_deref(),
        Some("gameplay_protocol_1793_unsupported")
    );
    assert!(!engine.match_configured);
    let logged = records(&engine, "gameplay_protocol_refused");
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0]["protocol"], 1793);
    assert_eq!(logged[0]["reason"], "gameplay_protocol_1793_unsupported");
    assert_eq!(
        configure(&mut engine, Some(1725)).error.as_deref(),
        Some("unsupported_gameplay_protocol")
    );
    assert!(!engine.match_configured);
    // An explicit 1740 and an omitted protocol both select v1.0 retail.
    let explicit = configure(&mut engine, Some(1740));
    assert!(explicit.ok, "{:?}", explicit.error);
    assert_eq!(engine.wire_profile.protocol(), 1740);
    let mut legacy = super::engine();
    assert!(configure(&mut legacy, None).ok);
    assert_eq!(legacy.wire_profile, engine.wire_profile);
}

#[test]
fn configure_match_without_protocol_logs_exactly_as_before() {
    let mut engine = engine();
    assert!(configure(&mut engine, None).ok);
    let configured = records(&engine, "match_configured");
    assert_eq!(configured.len(), 1);
    assert!(configured[0].get("protocol").is_none());
    assert!(records(&engine, "gameplay_protocol_refused").is_empty());
}

#[test]
fn a_212_client_is_refused_at_protocol_info_and_never_decoded_after() {
    let mut engine = engine();
    reserve(&mut engine, 0);
    reserve(&mut engine, 1);
    let accepted = event(&mut engine, 0, &protocol_info(1740));
    assert!(accepted.ok, "{:?}", accepted.error);
    let refused = event(&mut engine, 1, &protocol_info(1793));
    assert_eq!(refused.error.as_deref(), Some("client_protocol_refused"));
    let logged = records(&engine, "client_protocol_refused");
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0]["reservation_id"], "synthetic-reservation-0001");
    assert_eq!(logged[0]["protocol"], 1793);
    assert_eq!(logged[0]["expected_protocol"], 1740);
    assert_eq!(logged[0]["reason"], "gameplay_protocol_1793_unsupported");
    let log_length = engine.writer.len();
    // v1.0 0x0217 is DisMountSeat, but 2.12 0x0217 is TaggedObject. The refused
    // client's bytes are not decoded with either table, and nothing is logged.
    let ambiguous = [0x02, 0x17, 0xff, 0xff, 0xff, 0xff];
    for payload in [
        &ambiguous[..],
        &protocol_info(1740)[..],
        &[0x00, 0x0b, 0, 0, 0, 1],
    ] {
        let response = event(&mut engine, 1, payload);
        assert_eq!(response.error.as_deref(), Some("client_protocol_refused"));
    }
    assert_eq!(engine.writer.len(), log_length);
    // The accepted v1.0 client is unaffected.
    let time = event(&mut engine, 0, &[0x00, 0x0b, 0, 0, 0, 1]);
    assert!(time.ok, "{:?}", time.error);
}

#[test]
fn any_protocol_other_than_the_profiles_is_refused_with_its_own_reason() {
    let mut engine = engine();
    reserve(&mut engine, 0);
    let refused = event(&mut engine, 0, &protocol_info(1741));
    assert_eq!(refused.error.as_deref(), Some("client_protocol_refused"));
    let logged = records(&engine, "client_protocol_refused");
    assert_eq!(logged[0]["reason"], "unsupported_gameplay_protocol");
}

#[test]
fn a_212_claim_reaching_a_v1_worker_never_logs_its_open_psid() {
    use crate::protocol_v212::{OptIn, first_match};
    let mut engine = engine();
    reserve(&mut engine, 0);
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    let identity = [0x42; 36];
    let psid = [
        0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x07, 0x18, 0x29, 0x3a, 0x4b, 0x5c, 0x6d, 0x7e, 0x8f,
        0x90,
    ];
    let claim = first_match::ClaimReservation {
        np_identity: &identity,
        clan: b"",
        public_key: b"pk",
        private_key: b"vk",
        symmetric_key: b"sk",
        voice_port_available: true,
        console_open_psid: first_match::ConsoleOpenPsid::from_bytes(psid),
    }
    .encode(opt_in)
    .unwrap();
    // Without a ProtocolInfo first, the claim reaches the v1.0 decoder.
    let response = event(&mut engine, 0, &claim);
    assert_eq!(response.error.as_deref(), Some("claim_refused"));
    let logged = records(&engine, "claim_refused");
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0]["payload_bytes"], claim.len());
    let log = std::str::from_utf8(&engine.writer).unwrap().to_lowercase();
    // Every byte-aligned and bit-shifted view of the identifier stays out.
    let wire = protocol::encode_hex(&claim);
    assert!(!log.contains(&wire));
    assert!(!log.contains(&protocol::encode_hex(&claim[claim.len() - 17..])));
    assert!(!log.contains(&protocol::encode_hex(&psid[..4])));
    assert!(records(&engine, "event").is_empty());
}

fn v212_engine() -> Engine<Vec<u8>> {
    use crate::protocol_v212::{OptIn, live::LiveConfig};
    let mut engine = engine();
    engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default());
    engine
}
fn payloads(response: &Response) -> Vec<Vec<u8>> {
    assert!(response.ok, "{:?}", response.error);
    response
        .messages
        .iter()
        .map(|m| protocol::decode_hex(&m.payload_hex))
        .collect()
}

#[test]
fn the_opt_in_alone_keeps_1740_worlds_byte_identical() {
    let mut plain = engine();
    let mut enabled = v212_engine();
    for engine in [&mut plain, &mut enabled] {
        assert!(configure(engine, Some(1740)).ok);
        reserve(engine, 0);
        assert!(event(engine, 0, &protocol_info(1740)).ok);
    }
    // A 1740 world on an opted-in worker still refuses a 1793 client.
    reserve(&mut enabled, 1);
    let refused = event(&mut enabled, 1, &protocol_info(1793));
    assert_eq!(refused.error.as_deref(), Some("client_protocol_refused"));
    assert!(records(&enabled, "v212_transcode_note").is_empty());
    let configured = records(&enabled, "match_configured");
    assert!(configured[0].get("protocol").is_none());
}

/// With `MAG_GAMEPLAY_V212_UPDATE_CLIENT_INDEX=1`, each ObjectUpdate header's
/// client field names its recipient (the index its ClientReservationResponse
/// gave it), not the engine's 0.
#[test]
fn a_212_update_header_can_name_its_recipient() {
    use crate::protocol_v212::{OptIn, first_match, live::LiveConfig};
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    let mut engine = engine();
    engine.enable_protocol_1793(
        opt_in,
        LiveConfig::default()
            .with_update_client_index(Some("1"))
            .unwrap(),
    );
    assert!(configure(&mut engine, Some(1793)).ok);
    assert_eq!(
        records(&engine, "match_configured")[0]["v212_update_client_index"],
        "recipient"
    );
    reserve(&mut engine, 0);
    reserve(&mut engine, 1);
    assert!(event(&mut engine, 1, &protocol_info(1793)).ok);
    let claim = first_match::ClaimReservation {
        np_identity: &[0x42; 36],
        clan: b"",
        public_key: b"pk",
        private_key: b"vk",
        symmetric_key: b"sk",
        voice_port_available: false,
        console_open_psid: first_match::ConsoleOpenPsid::from_bytes([0x11; 16]),
    }
    .encode(opt_in)
    .unwrap();
    let reply = payloads(&event(&mut engine, 1, &claim));
    assert_eq!(
        first_match::ClientReservationResponse::decode(opt_in, &reply[1]).unwrap(),
        first_match::ClientReservationResponse { client_index: 1 }
    );
    assert!(event(&mut engine, 1, &[0x00, 0x06, 0x80]).ok);
    let _ = event_at(
        &mut engine,
        1,
        &[0x00, 0x0b, 0, 0, 0, 2],
        Duration::from_millis(1500),
    );
    let entered = payloads(&event_at(
        &mut engine,
        1,
        &[0x00, 0x07],
        Duration::from_millis(1600),
    ));
    let updates: Vec<_> = entered.iter().filter(|m| m[..2] == [0x00, 0x08]).collect();
    assert!(!updates.is_empty(), "{entered:02x?}");
    for update in updates {
        assert_eq!(&update[10..12], &[0, 1], "client field");
    }
    assert!(
        LiveConfig::default()
            .with_update_client_index(Some("2"))
            .is_err()
    );
}

/// `MAG_GAMEPLAY_V212_RESEND_CLIENT_INDEX=ready,release` sends client 1 its
/// ClientReservationResponse again after its Ready and just ahead of the
/// held snapshot; `MAG_GAMEPLAY_V212_UPDATE_CLIENT_INDEX=server` puts 0x105
/// in every update header.
#[test]
fn a_212_client_can_get_its_index_again_after_loading() {
    use crate::protocol_v212::{OptIn, first_match, live::LiveConfig};
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    let mut engine = engine();
    engine.enable_protocol_1793(
        opt_in,
        LiveConfig::default()
            .with_resend_client_index(Some("ready, release,enter"))
            .unwrap()
            .with_update_client_index(Some("server"))
            .unwrap(),
    );
    assert!(configure(&mut engine, Some(1793)).ok);
    let configured = &records(&engine, "match_configured")[0];
    assert_eq!(
        configured["v212_resend_client_index"],
        json!(["ready", "release", "enter"])
    );
    assert_eq!(configured["v212_update_client_index"], "fixed:0x0105");
    reserve(&mut engine, 0);
    reserve(&mut engine, 1);
    assert!(event(&mut engine, 1, &protocol_info(1793)).ok);
    let claim = first_match::ClaimReservation {
        np_identity: &[0x42; 36],
        clan: b"",
        public_key: b"pk",
        private_key: b"vk",
        symmetric_key: b"sk",
        voice_port_available: false,
        console_open_psid: first_match::ConsoleOpenPsid::from_bytes([0x11; 16]),
    }
    .encode(opt_in)
    .unwrap();
    let index = first_match::ClientReservationResponse { client_index: 1 }.encode(opt_in);
    let reply = payloads(&event(&mut engine, 1, &claim));
    assert_eq!(reply.iter().filter(|m| **m == index).count(), 1);
    // Ready: answered with the index (with the first reply message it gets).
    let mut seen = payloads(&event(&mut engine, 1, &[0x00, 0x06, 0x80]));
    seen.extend(payloads(&event_at(
        &mut engine,
        1,
        &[0x00, 0x0b, 0, 0, 0, 1],
        Duration::from_millis(1000),
    )));
    assert_eq!(
        seen.iter().filter(|m| **m == index).count(),
        1,
        "{seen:02x?}"
    );
    // The release: the index first, then the snapshot.
    let _ = event_at(
        &mut engine,
        1,
        &[0x00, 0x0b, 0, 0, 0, 2],
        Duration::from_millis(1500),
    );
    let entered = payloads(&event_at(
        &mut engine,
        1,
        &[0x00, 0x07],
        Duration::from_millis(1600),
    ));
    let at = entered
        .iter()
        .position(|m| *m == index)
        .expect("index before the snapshot");
    let first_update = entered
        .iter()
        .position(|m| m[..2] == [0x00, 0x08])
        .expect("snapshot");
    assert!(at < first_update, "{entered:02x?}");
    for update in entered.iter().filter(|m| m[..2] == [0x00, 0x08]) {
        assert_eq!(&update[10..12], &[0x01, 0x05]);
    }
    // EnterGame asks again; the next reply carries it.
    let time = payloads(&event_at(
        &mut engine,
        1,
        &[0x00, 0x0b, 0, 0, 0, 3],
        Duration::from_millis(1700),
    ));
    let entered_index = entered.iter().filter(|m| **m == index).count();
    let time_index = time.iter().filter(|m| **m == index).count();
    assert_eq!(entered_index + time_index, 2, "{entered:02x?} {time:02x?}");
    let resent = records(&engine, "v212_client_index_resent");
    let triggers: Vec<_> = resent.iter().map(|r| r["trigger"].clone()).collect();
    assert_eq!(
        triggers,
        [json!("client"), json!("release"), json!("client")]
    );
    assert!(
        LiveConfig::default()
            .with_resend_client_index(Some("load"))
            .is_err()
    );
}

#[test]
fn a_212_world_joins_through_the_live_transcoder() {
    use crate::protocol_v212::{OptIn, first_match};
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    let mut engine = v212_engine();
    let configured = configure(&mut engine, Some(1793));
    assert!(configured.ok, "{:?}", configured.error);
    // The synthetic catalog's owners reach the StateActor members.
    assert!(engine.v212.unwrap().config().indices != Default::default());
    let logged = records(&engine, "match_configured");
    assert_eq!(logged[0]["protocol"], 1793);
    assert_eq!(logged[0]["v212_squad_entries"], 1);
    reserve(&mut engine, 0);
    reserve(&mut engine, 1);
    // The world now expects 1793 and refuses 1740.
    assert!(event(&mut engine, 0, &protocol_info(1793)).ok);
    let refused = event(&mut engine, 1, &protocol_info(1740));
    assert_eq!(refused.error.as_deref(), Some("client_protocol_refused"));
    assert_eq!(
        records(&engine, "client_protocol_refused")[0]["expected_protocol"],
        1793
    );

    let identity = [0x42; 36];
    let psid = [
        0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x07, 0x18, 0x29, 0x3a, 0x4b, 0x5c, 0x6d, 0x7e, 0x8f,
        0x90,
    ];
    let claim = first_match::ClaimReservation {
        np_identity: &identity,
        clan: b"",
        public_key: b"pk",
        private_key: b"vk",
        symmetric_key: b"sk",
        voice_port_available: false,
        console_open_psid: first_match::ConsoleOpenPsid::from_bytes(psid),
    }
    .encode(opt_in)
    .unwrap();
    let reply = payloads(&event(&mut engine, 0, &claim));
    assert_eq!(reply.len(), 2, "{reply:02x?}");
    let info = first_match::GameInfo::decode(opt_in, &reply[0]).unwrap();
    assert_eq!(info.team_factions[2], first_match::NO_FACTION);
    assert_eq!(
        first_match::ClientReservationResponse::decode(opt_in, &reply[1]).unwrap(),
        first_match::ClientReservationResponse { client_index: 0 }
    );

    let mask_of = |update: &[u8]| {
        let mut bits = crate::protocol_v212::live_objects::BitIn::new(update);
        bits.read(16 + 32).unwrap();
        bits.read(32 + 16).unwrap();
        bits.read(first_match::OBJECT_TYPE_BITS).unwrap()
    };
    // Ready: the engine's initial objects are held, not sent.
    let ready = payloads(&event(&mut engine, 0, &[0x00, 0x06, 0x80]));
    assert!(ready.iter().all(|m| m[..2] != [0x00, 0x08]), "{ready:02x?}");
    // Before the delay only DME-level replies go out.
    let early = payloads(&event_at(
        &mut engine,
        0,
        &[0x00, 0x0b, 0, 0, 0, 1],
        Duration::from_millis(1499),
    ));
    assert!(
        early.iter().all(|m| crate::protocol_v212::hold::passes(m)),
        "{early:02x?}"
    );
    assert!(early.iter().any(|m| m[..2] == [0x00, 0x0c]));
    // After it, one update with GameState #0 alone (2.12 type 8).
    let later = payloads(&event_at(
        &mut engine,
        0,
        &[0x00, 0x0b, 0, 0, 0, 2],
        Duration::from_millis(1500),
    ));
    let updates: Vec<_> = later.iter().filter(|m| m[..2] == [0x00, 0x08]).collect();
    assert_eq!(updates.len(), 1, "{later:02x?}");
    assert_eq!(mask_of(updates[0]), 1 << 8);
    // Every GameState field is present in it.
    let fields: usize = crate::protocol_v212::live_objects::GAME_STATE_WIDTHS
        .iter()
        .map(|w| w + 1)
        .sum();
    assert_eq!(updates[0].len(), (151 + 17 + fields + 1).div_ceil(8));
    assert_eq!(
        records(&engine, "v212_snapshot_stage")[0]["game_state_fields"][4],
        "0x2"
    );
    assert_eq!(
        records(&engine, "v212_snapshot_stage")[0]["stage"],
        "gamestate_sent"
    );
    // EnterGame releases everything held, the full snapshot first.
    let entered = payloads(&event_at(
        &mut engine,
        0,
        &[0x00, 0x07],
        Duration::from_millis(1600),
    ));
    let snapshot = entered
        .iter()
        .find(|m| m[..2] == [0x00, 0x08])
        .expect("initial objects");
    // By default the header's client field stays the engine's 0.
    assert_eq!(&snapshot[10..12], &[0, 0]);
    // Character, GameState 8 and Squad 9 in 2.12 numbering.
    assert_eq!(
        mask_of(snapshot) & (1 << 3 | 1 << 8 | 1 << 9),
        1 << 3 | 1 << 8 | 1 << 9
    );
    assert!(entered.iter().any(|m| m[..2] == [0x02, 0x15]));
    // ClockEndGameTime was held with the rest and goes out first.
    assert_eq!(&entered[0][..2], &[0x02, 0x0e]);
    let stages = records(&engine, "v212_snapshot_stage");
    assert_eq!(stages[1]["stage"], "released");
    assert_eq!(stages[1]["trigger"], "enter");
    let time = payloads(&event_at(
        &mut engine,
        0,
        &[0x00, 0x0b, 0, 0, 0, 3],
        Duration::from_millis(1700),
    ));
    assert!(time.iter().any(|m| m[..2] == [0x00, 0x0c]));

    // Nothing the engine recorded holds the OpenPSID, the 2.12 claim or v1.0
    // numbers that 2.12 reuses for other messages.
    let log = std::str::from_utf8(&engine.writer).unwrap().to_lowercase();
    assert!(!log.contains(&protocol::encode_hex(&claim)));
    for window in psid.windows(3) {
        assert!(!log.contains(&protocol::encode_hex(window)));
    }
    let notes = records(&engine, "v212_transcode_note");
    // The join path needs nothing dropped.
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn a_212_world_ignores_unmapped_client_messages_once() {
    let mut engine = v212_engine();
    assert!(configure(&mut engine, Some(1793)).ok);
    reserve(&mut engine, 0);
    for _ in 0..3 {
        let response = event(&mut engine, 0, &[0x02, 0x57, 0x01]);
        assert!(response.ok, "{:?}", response.error);
        assert!(response.messages.is_empty());
    }
    let notes = records(&engine, "v212_transcode_note");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["message"], "0x0257");
    assert_eq!(notes[0]["reason"], "v212_unmapped_client_message");
    assert_eq!(notes[0]["payload_bytes"], 3);
    assert_eq!(
        engine
            .v212_notes()
            .get(&(true, 0x0257, "v212_unmapped_client_message")),
        Some(&3)
    );
    // Another client's identical note is recorded too: once per player.
    reserve(&mut engine, 1);
    for _ in 0..2 {
        assert!(event(&mut engine, 1, &[0x02, 0x57, 0x01]).ok);
    }
    let notes = records(&engine, "v212_transcode_note");
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1]["player_id"], 1);
    // An invalid 2.12 body is refused.
    let refused = event(&mut engine, 0, &[0x02, 0x17, 0x07, 0x80, 0x00, 0x02]);
    assert_eq!(
        refused.error.as_deref(),
        Some("v212_handle_type_without_v1")
    );
}

#[test]
fn the_hexdump_records_only_outbound_object_updates() {
    use crate::protocol_v212::{OptIn, live::LiveConfig};
    let mut engine = engine();
    let config = LiveConfig::default()
        .with_diagnostics(Some("character,gamestate"), Some("1"))
        .unwrap()
        .with_hold(Some("off"), None)
        .unwrap();
    engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), config);
    assert!(configure(&mut engine, Some(1793)).ok);
    assert_eq!(
        records(&engine, "match_configured")[0]["v212_snapshot_types"],
        json!([3, 8])
    );
    reserve(&mut engine, 0);
    assert!(event(&mut engine, 0, &protocol_info(1793)).ok);
    let time = payloads(&event(&mut engine, 0, &[0x00, 0x0b, 0, 0, 0, 1]));
    assert_eq!(&time[0][..2], &[0x00, 0x0c]);
    assert!(records(&engine, "v212_update_hex").is_empty());
    // An outbound update is recorded as sent, after the type filter.
    let mut bits = crate::replication::BitWriter::with_profile(engine.wire_profile);
    crate::replication::UpdateHeader {
        sequence: 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 0,
        timestamp_ms: 0,
    }
    .encode(&mut bits)
    .unwrap();
    let mut response = Response::success("synthetic".into());
    response.messages.push(OutboundMessage {
        reservation_id: "synthetic-reservation-0000".into(),
        world_id: 1,
        player_id: 0,
        plugin_id: 1,
        payload_hex: protocol::encode_hex(&bits.finish()),
    });
    let dialect = engine.v212.unwrap();
    engine.v212_outbound(dialect, &mut response, Duration::ZERO, 1);
    let dumped = records(&engine, "v212_update_hex");
    assert_eq!(dumped.len(), 1);
    assert_eq!(dumped[0]["hex"], response.messages[0].payload_hex);
}

#[test]
fn the_own_stats_before_stats_complete_carry_the_final_sheet_bit() {
    use crate::protocol_v212::live::LiveConfig;
    let mut engine = engine();
    let config = LiveConfig::default().with_hold(Some("off"), None).unwrap();
    engine.enable_protocol_1793(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config,
    );
    assert!(configure(&mut engine, Some(1793)).ok);
    let retail = engine.wire_profile;
    let stats = |index| {
        protocol::encode_hex(
            &protocol::StatUpdate {
                character_index: index,
                stats: vec![protocol::StatValue { stat: 2, value: 30 }],
            }
            .encode_with_profile(retail)
            .unwrap(),
        )
    };
    let message = |payload_hex: String| OutboundMessage {
        reservation_id: "synthetic-reservation-0000".into(),
        world_id: 1,
        player_id: 0,
        plugin_id: 1,
        payload_hex,
    };
    let mut response = Response::success("synthetic".into());
    // A peer's row, then the recipient's own row twice, then Complete.
    for payload in [stats(1), stats(0), stats(0), "0205".into()] {
        response.messages.push(message(payload));
    }
    let dialect = engine.v212.unwrap();
    engine.v212_outbound(dialect, &mut response, Duration::ZERO, 1);
    let bits: Vec<_> = response
        .messages
        .iter()
        .map(|m| protocol::decode_hex(&m.payload_hex))
        .collect();
    // The own final row is sent as the scoreboard row and the full sheet.
    assert_eq!(bits.len(), 5);
    assert_eq!(*bits[0].last().unwrap(), 0x00);
    assert_eq!(*bits[1].last().unwrap(), 0x00);
    assert_eq!(*bits[2].last().unwrap(), 0x00);
    assert_eq!(*bits[3].last().unwrap(), 0x80);
    assert_eq!(bits[4], [0x02, 0x16]);
    // A peer's row carries the match XP for the squad and MVP views.
    assert_eq!(
        bits[0],
        [0x02, 0x15, 0x00, 0x01, 2, 0x02, 0x1e, 0x03, 0x1e, 0x00]
    );
}

#[test]
fn a_level_70_final_sheet_carries_the_career_total_and_the_match_xp() {
    use crate::protocol_v212::live::LiveConfig;
    let mut engine = engine();
    let config = LiveConfig::default().with_hold(Some("off"), None).unwrap();
    engine.enable_protocol_1793(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config,
    );
    assert!(configure(&mut engine, Some(1793)).ok);
    // The engine's end-of-round row for a level-70 character: the post-award
    // career total 111739 + 30, then the match XP.
    let row = protocol::StatUpdate {
        character_index: 0,
        stats: vec![
            protocol::StatValue {
                stat: 1,
                value: 111_769,
            },
            protocol::StatValue { stat: 2, value: 30 },
            protocol::StatValue {
                stat: 0x0c,
                value: 1,
            },
        ],
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    let mut response = Response::success("synthetic".into());
    for payload in [protocol::encode_hex(&row), "0205".into()] {
        response.messages.push(OutboundMessage {
            reservation_id: "synthetic-reservation-0000".into(),
            world_id: 1,
            player_id: 0,
            plugin_id: 1,
            payload_hex: payload,
        });
    }
    let dialect = engine.v212.unwrap();
    engine.v212_outbound(dialect, &mut response, Duration::ZERO, 1);
    let row = protocol::decode_hex(&response.messages[0].payload_hex);
    assert_eq!(*row.last().unwrap(), 0x00);
    let sheet = protocol::decode_hex(&response.messages[1].payload_hex);
    // 0215, index 0, four entries: TotalExperience 111769 (LEB128 99 E9 06),
    // BattleExperience 30, Deaths 1 (0x10), BattleExperienceRaw 30; bit set.
    assert_eq!(
        sheet,
        [
            0x02, 0x15, 0x00, 0x00, 4, 0x01, 0x99, 0xe9, 0x06, 0x02, 0x1e, 0x10, 0x01, 0x03, 0x1e,
            0x80
        ]
    );
}
