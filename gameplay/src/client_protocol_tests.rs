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
            minimum_players_per_team: [0; 2].into(),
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

#[test]
fn career_discovery_precedes_protocol_selection() {
    let advertised = |e: &Engine<Vec<u8>>| {
        e.discovery_response("startup".into())
            .capabilities
            .iter()
            .any(|c| c == "career_statistics_v1")
    };
    assert!(!advertised(&engine()));
    let mut enabled = v212_engine();
    assert!(!advertised(&enabled));
    assert!(configure(&mut enabled, Some(1793)).ok);
    assert!(!advertised(&enabled));
    reserve(&mut enabled, 0);
    let mut character = enabled
        .active
        .as_ref()
        .unwrap()
        .reservation
        .character
        .clone();
    character.account_id = Some("synthetic".into());
    character.progression = Some(Default::default());
    character.career_statistics = Some(true);
    assert!(enabled.validate_admission_character(&character).is_err());
    assert!(engine().configure_career_statistics(Some("1")).is_err());
    let mut enabled = v212_engine();
    assert!(enabled.configure_career_statistics(Some("yes")).is_err());
    enabled.configure_career_statistics(Some("0")).unwrap();
    assert!(!advertised(&enabled));
    enabled.configure_career_statistics(Some("1")).unwrap();
    assert!(advertised(&enabled));
    assert!(configure(&mut enabled, Some(1793)).ok);
    assert!(advertised(&enabled));
    assert!(enabled.validate_admission_character(&character).is_ok());
    assert!(configure(&mut enabled, Some(1740)).ok);
    assert!(!advertised(&enabled));
    assert!(enabled.validate_admission_character(&character).is_err());
}

#[test]
fn career_single_worker_reconfiguration_before_rebind_keeps_the_legacy_schema() {
    let mut engine = v212_engine();
    engine.configure_career_statistics(Some("1")).unwrap();
    assert!(configure(&mut engine, Some(1793)).ok);
    reserve(&mut engine, 0);
    let actor = engine.active.as_mut().unwrap();
    actor.reservation.character.account_id = Some("synthetic".into());
    actor.reservation.character.character_id = Some(1);
    actor.reservation.character.career_statistics = Some(true);
    actor.reward_statistics.insert(10, 1);
    engine.checkpoint_statistics(Duration::ZERO);
    engine.checkpoint_statistics(Duration::from_secs(60));
    assert_eq!(engine.reward_backlog.sheets.len(), 1);
    let reply = configure(&mut engine, Some(1793));
    assert!(reply.ok, "{:?}", reply.error);
    assert!(
        reply.rewards.is_empty(),
        "{}",
        serde_json::to_string(&reply).unwrap()
    );
    assert_eq!(engine.reward_backlog.sheets.len(), 1);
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

#[test]
fn a_212_world_records_its_bot_crews_and_a_v1_world_has_none() {
    use crate::protocol_v212::{
        OptIn,
        live::{BotCrews, LiveConfig},
    };
    let turrets = BotCrews {
        turrets: true,
        ..Default::default()
    };
    let escorts = BotCrews {
        escorts: true,
        ..Default::default()
    };
    let both = BotCrews {
        turrets: true,
        escorts: true,
        ..Default::default()
    };
    let named = |crews: &[&str]| Some(json!(crews));
    let on = Some("turrets");
    let off = BotCrews::default();
    for (setting, starts, protocol, crews, recorded, told) in [
        (None, None, 1793, off, None, None),
        (None, Some("0"), 1793, off, None, None),
        (on, None, 1793, turrets, named(&["turrets"]), Some(true)),
        (
            on,
            Some("0"),
            1793,
            turrets,
            named(&["turrets"]),
            Some(false),
        ),
        // Nobody starts in a vehicle.
        (
            Some("escorts"),
            None,
            1793,
            escorts,
            named(&["escorts"]),
            None,
        ),
        (
            Some("turrets,escorts"),
            None,
            1793,
            both,
            named(&["turrets", "escorts"]),
            Some(true),
        ),
        (on, None, 1740, off, None, None),
    ] {
        let mut engine = engine();
        let config = LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap()
            .with_bot_crews(setting)
            .unwrap()
            .with_bot_crew_starts(starts)
            .unwrap();
        engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), config);
        assert_eq!(engine.v212_bot_crews(), BotCrews::default());
        assert!(configure(&mut engine, Some(protocol)).ok);
        assert_eq!(engine.v212_bot_crews(), crews, "{setting:?} {protocol}");
        let configured = records(&engine, "match_configured");
        assert_eq!(configured[0].get("v212_bot_crews"), recorded.as_ref());
        let told = told.map(|on| json!(on));
        assert_eq!(configured[0].get("v212_bot_crew_starts"), told.as_ref());
    }
}

#[test]
fn a_212_world_records_whether_bots_start_at_their_apc_only_with_apc_crews() {
    use crate::protocol_v212::{OptIn, live::LiveConfig};
    for (crews, starts, told) in [
        (None, Some("0"), None),
        (Some("turrets,escorts"), None, None),
        (Some("apcs"), None, Some(json!(true))),
        (Some("turrets,apcs"), Some("0"), Some(json!(false))),
    ] {
        let mut engine = engine();
        let config = LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap()
            .with_bot_crews(crews)
            .unwrap()
            .with_bot_apc_starts(starts)
            .unwrap();
        engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), config);
        engine.vehicle_collision_rules = crate::spawn_progression::tests::ground_vehicle_runtime::domination_ground_driver::vehicle_collision::scene(2, 400).vehicle_collision_rules;
        assert!(configure(&mut engine, Some(1793)).ok);
        let configured = records(&engine, "match_configured");
        assert_eq!(configured[0].get("v212_bot_apc_starts"), told.as_ref());
    }
}

#[test]
fn a_212_world_records_the_timings_of_bots_that_drive_only_with_them() {
    use crate::protocol_v212::{OptIn, live::LiveConfig};
    for (crews, told) in [
        (None, [None, None]),
        (Some("turrets"), [None, None]),
        (Some("escorts"), [Some(json!(150)), Some(json!(100))]),
        (Some("apcs"), [Some(json!(150)), Some(json!(100))]),
    ] {
        let mut engine = engine();
        let config = LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .and_then(|config| config.with_bot_crews(crews))
            .unwrap();
        engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), config);
        engine.vehicle_collision_rules = crate::spawn_progression::tests::ground_vehicle_runtime::domination_ground_driver::vehicle_collision::scene(2, 400).vehicle_collision_rules;
        assert!(configure(&mut engine, Some(1793)).ok);
        let configured = &records(&engine, "match_configured")[0];
        let named = ["v212_vehicle_follow_ms", "wheel_pause_ms"];
        assert_eq!(
            named.map(|name| configured.get(name).cloned()),
            told,
            "{crews:?}"
        );
    }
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
fn a_split_end_of_game_drain_still_sends_each_recipient_only_its_own_frago_sheet() {
    use crate::protocol_v212::live::LiveConfig;
    let mut engine = engine();
    let config = LiveConfig::default().with_hold(Some("off"), None).unwrap();
    engine.enable_protocol_1793(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config,
    );
    assert!(configure(&mut engine, Some(1793)).ok);
    let retail = engine.wire_profile;
    // Final rows as the engine queues them: TotalExperience, BattleExperience
    // (FRAGO bonus included) and the v1.0 FRAGO tally (3), per character.
    let row = |index: u16, battle: i32, frago: i32| {
        protocol::encode_hex(
            &protocol::StatUpdate {
                character_index: index,
                stats: vec![
                    protocol::StatValue {
                        stat: 1,
                        value: 100,
                    },
                    protocol::StatValue {
                        stat: 2,
                        value: battle,
                    },
                    protocol::StatValue {
                        stat: 3,
                        value: frago,
                    },
                ],
            }
            .encode_with_profile(retail)
            .unwrap(),
        )
    };
    let to = |player: u16, payload_hex: String| OutboundMessage {
        reservation_id: format!("synthetic-reservation-{player:04}"),
        world_id: 1,
        player_id: player,
        plugin_id: 1,
        payload_hex,
    };
    let send = |engine: &mut Engine<Vec<u8>>, messages: Vec<OutboundMessage>| {
        let mut response = Response::success("synthetic".into());
        response.messages = messages;
        engine.v212_outbound(engine.v212.unwrap(), &mut response, Duration::ZERO, 1);
        response
            .messages
            .iter()
            .map(|m| (m.player_id, protocol::decode_hex(&m.payload_hex)))
            .collect::<Vec<_>>()
    };
    // The bounded drain ends a reply after recipient 0's own row; recipient
    // 1's rows are interleaved, round-robin.
    let first = send(
        &mut engine,
        vec![
            to(0, row(0, 40, 12)),
            to(1, row(0, 40, 12)),
            to(0, row(1, 50, 20)),
        ],
    );
    assert!(first.iter().all(|(_, m)| *m.last().unwrap() == 0x00));
    // Recipient 0 already has its scoreboard row: index 0, FRAGO as 4.
    assert_eq!(
        first[0].1,
        [
            0x02, 0x15, 0x00, 0x00, 4, 0x01, 100, 0x02, 40, 0x04, 12, 0x03, 40, 0x00
        ]
    );
    let second = send(
        &mut engine,
        vec![
            to(1, row(1, 50, 20)),
            to(0, "0205".into()),
            to(1, row(2, 60, 30)),
            to(1, "0205".into()),
        ],
    );
    let sheets: Vec<_> = second
        .iter()
        .filter(|(_, m)| m.starts_with(&[0x02, 0x15]) && *m.last().unwrap() == 0x80)
        .collect();
    // Each recipient gets exactly one full sheet, its own, just before
    // Complete, though its own row went out in an earlier reply (recipient 0)
    // or a peer's row came after it (recipient 1).
    assert_eq!(
        second,
        [
            (
                1,
                vec![
                    0x02, 0x15, 0x00, 0x01, 4, 0x01, 100, 0x02, 50, 0x04, 20, 0x03, 50, 0x00
                ]
            ),
            (
                0,
                vec![
                    0x02, 0x15, 0x00, 0x00, 4, 0x01, 100, 0x02, 40, 0x04, 12, 0x03, 40, 0x80
                ]
            ),
            (0, vec![0x02, 0x16]),
            (
                1,
                vec![
                    0x02, 0x15, 0x00, 0x02, 4, 0x01, 100, 0x02, 60, 0x04, 30, 0x03, 60, 0x00
                ]
            ),
            (
                1,
                vec![
                    0x02, 0x15, 0x00, 0x01, 4, 0x01, 100, 0x02, 50, 0x04, 20, 0x03, 50, 0x80
                ]
            ),
            (1, vec![0x02, 0x16]),
        ]
    );
    assert!(
        sheets
            .iter()
            .all(|(player, m)| m[2..4] == player.to_be_bytes())
    );
    // The sheet is consumed: a repeated Complete carries no second sheet.
    assert_eq!(
        send(&mut engine, vec![to(0, "0205".into())]),
        [(0, vec![0x02, 0x16])]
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

// A real 1793 join paused after ReadyForReplication, before the GameState preview.
fn loading_v212_engine() -> Engine<Vec<u8>> {
    use crate::protocol_v212::{OptIn, first_match};
    let mut engine = v212_engine();
    assert!(configure(&mut engine, Some(1793)).ok);
    reserve(&mut engine, 0);
    assert!(event(&mut engine, 0, &protocol_info(1793)).ok);
    let identity = [0x42; 36];
    let claim = first_match::ClaimReservation {
        np_identity: &identity,
        clan: b"",
        public_key: b"pk",
        private_key: b"vk",
        symmetric_key: b"sk",
        voice_port_available: false,
        console_open_psid: first_match::ConsoleOpenPsid::from_bytes([0xa5; 16]),
    }
    .encode(OptIn::from_value(Some("1")).unwrap())
    .unwrap();
    assert!(event(&mut engine, 0, &claim).ok);
    assert!(payloads(&event(&mut engine, 0, &[0, 6, 0x80])).is_empty());
    engine
}

fn v212_reserve_request(engine: &Engine<Vec<u8>>, player: u16) -> Request {
    let original = &engine
        .reservation_actor("synthetic-reservation-0000")
        .unwrap()
        .reservation;
    Request::Reserve {
        v: BRIDGE_VERSION,
        request_id: format!("synthetic-replay-reserve-{player}"),
        reservation_id: format!("synthetic-reservation-{player:04}"),
        world_id: original.world,
        player_id: player,
        account_id: u32::from(player) + 1,
        session_key: original.session_key.clone(),
        access_key: original.access_key.clone(),
        character: original.character.clone(),
    }
}

fn assert_loading_preview_survives(engine: &mut Engine<Vec<u8>>) {
    let after = payloads(&event_at(
        engine,
        0,
        &[0, 0x0b, 0, 0, 0, 1],
        Duration::from_millis(1600),
    ));
    assert!(
        after.iter().any(|m| m.starts_with(&[0, 8])),
        "loading GameState must remain available for a valid event reply"
    );
}

#[test]
fn v212_reserve_control_reply_retains_another_clients_due_preview() {
    let mut engine = loading_v212_engine();
    let request = v212_reserve_request(&engine, 1);
    let reply = engine.handle(request, Duration::from_millis(1500), 1);
    assert!(reply.ok, "{:?}", reply.error);
    assert!(
        reply.messages.is_empty(),
        "Reserve control replies cannot carry gameplay"
    );
    assert_loading_preview_survives(&mut engine);
}

#[test]
fn v212_failed_event_reply_retains_due_preview() {
    let mut engine = loading_v212_engine();
    let reply = event_at(
        &mut engine,
        1,
        &[0, 0x0b, 0, 0, 0, 1],
        Duration::from_millis(1500),
    );
    assert!(!reply.ok);
    assert!(
        reply.messages.is_empty(),
        "error replies cannot carry gameplay"
    );
    assert_loading_preview_survives(&mut engine);
}

#[test]
fn v212_noop_and_rejected_reservations_preserve_loading_preview() {
    for rejected in [false, true] {
        let mut engine = loading_v212_engine();
        let mut request = v212_reserve_request(&engine, 0);
        if rejected && let Request::Reserve { access_key, .. } = &mut request {
            *access_key = "cccccccccccccccc".into();
        }
        let reply = engine.handle(request, Duration::from_millis(100), 1);
        assert_eq!(reply.ok, !rejected, "{:?}", reply.error);
        assert_loading_preview_survives(&mut engine);
    }
}

#[test]
fn v212_rejected_release_preserves_loading_preview() {
    let mut engine = loading_v212_engine();
    let reply = engine.handle(
        Request::Release {
            v: 0,
            request_id: "synthetic-invalid-release".into(),
            reservation_id: "synthetic-reservation-0000".into(),
        },
        Duration::from_millis(100),
        1,
    );
    assert!(!reply.ok);
    assert_loading_preview_survives(&mut engine);
}

#[test]
fn v212_post_entry_noop_and_rejected_lifecycle_preserve_sequence_and_delivery() {
    for operation in 0..3 {
        let mut engine = loading_v212_engine();
        assert!(event_at(&mut engine, 0, &[0, 7], Duration::from_millis(100)).ok);
        // Model one split update already delivered to this entered client.
        engine
            .v212_sequences
            .entry("synthetic-reservation-0000".into())
            .or_default()
            .outbound(100, 2);
        let mut request = v212_reserve_request(&engine, 0);
        if operation == 1
            && let Request::Reserve { access_key, .. } = &mut request
        {
            *access_key = "cccccccccccccccc".into();
        } else if operation == 2 {
            request = Request::Release {
                v: 0,
                request_id: "synthetic-invalid-release".into(),
                reservation_id: "synthetic-reservation-0000".into(),
            };
        }
        let reply = engine.handle(request, Duration::from_millis(200), 1);
        assert_eq!(reply.ok, operation == 0, "{:?}", reply.error);
        let map = engine
            .v212_sequences
            .get("synthetic-reservation-0000")
            .expect("live sequence mapping");
        assert_eq!(
            map.inbound(101),
            100,
            "split NAK must still name its engine update"
        );
        assert!(
            engine
                .v212_game_state
                .contains_key("synthetic-reservation-0000")
        );
        // A later gameplay publication must pass immediately, without a second EnterGame.
        let mut response = Response::success("synthetic-stats-publication".into());
        response.messages.push(OutboundMessage {
            reservation_id: "synthetic-reservation-0000".into(),
            world_id: 1,
            player_id: 0,
            plugin_id: 1,
            payload_hex: protocol::encode_hex(
                &protocol::StatUpdate {
                    character_index: 0,
                    stats: vec![protocol::StatValue { stat: 2, value: 30 }],
                }
                .encode_with_profile(engine.wire_profile)
                .unwrap(),
            ),
        });
        engine.v212_outbound(
            engine.v212.unwrap(),
            &mut response,
            Duration::from_millis(201),
            1,
        );
        assert!(
            payloads(&response)
                .iter()
                .any(|m| m.starts_with(&[2, 0x15])),
            "entered client must receive gameplay immediately"
        );
    }
}

#[test]
fn v212_successful_release_forgets_the_retired_transcoder_lifecycle() {
    let mut engine = loading_v212_engine();
    let reply = engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "synthetic-release".into(),
            reservation_id: "synthetic-reservation-0000".into(),
        },
        Duration::from_millis(100),
        1,
    );
    assert!(reply.ok, "{:?}", reply.error);
    assert!(
        !engine
            .v212_sequences
            .contains_key("synthetic-reservation-0000")
    );
    assert!(
        !engine
            .v212_game_state
            .contains_key("synthetic-reservation-0000")
    );
    let after = engine.handle(
        Request::Hello {
            career_statistics: false,
            v: BRIDGE_VERSION,
            request_id: "synthetic-after-release".into(),
        },
        Duration::from_millis(1500),
        1,
    );
    assert!(after.ok);
    assert!(
        after.messages.is_empty(),
        "retired client's preview must never be delivered"
    );
}

#[test]
fn v212_world_stream_can_deliver_a_due_loading_preview() {
    let mut engine = loading_v212_engine();
    engine.enable_world_ticks();
    let reply = engine.tick_world(Duration::from_millis(1500), 1, "synthetic-frame".into());
    assert!(payloads(&reply).iter().any(|m| m.starts_with(&[0, 8])));
}

#[test]
fn interdiction_configuration_requires_opted_in_1793_and_never_legacy_protocol() {
    let mut spawn = spawn_json();
    spawn["match_profile"]["game_type"] = json!(5);
    spawn["match_profile"]["has_objectives"] = json!(false);
    spawn["maps"][0]
        .as_object_mut()
        .unwrap()
        .remove("forward_spawns");
    let catalog = SpawnCatalog::from_json(&spawn.to_string()).unwrap();
    for protocol in [None, Some(1740)] {
        let mut engine = v212_engine().with_spawn_catalog(catalog.clone());
        engine.objective_catalog = None;
        engine.objective_world = None;
        let reply = configure(&mut engine, protocol);
        assert_eq!(
            reply.error.as_deref(),
            Some("interdiction_requires_protocol_1793")
        );
        assert!(!engine.match_configured);
        assert!(engine.v212.is_none());
    }
    let mut plain = engine().with_spawn_catalog(catalog);
    assert_eq!(
        configure(&mut plain, Some(1793)).error.as_deref(),
        Some("gameplay_protocol_1793_unsupported")
    );
    assert!(!plain.match_configured);
}

#[test]
fn a_map_border_needs_a_1793_world_and_the_match_names_the_rule() {
    use crate::map_border::{Borders, tests::*};
    let border = || {
        let document = document("synthetic", &[square(1., 9.), square(1., 9.)]);
        Some(std::sync::Arc::new(
            Borders::from_json(&document.to_string()).unwrap(),
        ))
    };
    for (border, rule) in [(border(), "humans"), (None, "no_data")] {
        let mut engine = v212_engine();
        engine.map_border = border;
        assert!(configure(&mut engine, Some(1793)).ok);
        let configured = crate::bot_teammate_healing_tests::records(&engine, "match_configured");
        assert_eq!(configured.len(), 1);
        assert_eq!(configured[0]["v212_map_border"], rule);
        assert_eq!(configured[0]["v212_kill_box"], true);
    }
    let mut engine = v212_engine();
    engine.map_border = border();
    assert_eq!(
        configure(&mut engine, Some(1740)).error.as_deref(),
        Some("map_border_requires_protocol_1793")
    );
    assert!(!engine.match_configured);
}

fn rejected_or_ignored_enter_keeps_v212_snapshot_held(route: u8) {
    let mut engine = loading_v212_engine();
    engine.enable_world_ticks();
    let reply = engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: format!("synthetic-rejected-enter-{route}"),
            reservation_id: "synthetic-reservation-0000".into(),
            world_id: 1,
            player_id: if route == 0 { 1 } else { 0 },
            transport: Transport::Tcp,
            direction: Direction::ClientToServer,
            rt_type: if route == 1 { 0x40 } else { 0x3d },
            plugin_id: Some(if route == 2 { 2 } else { 1 }),
            payload_hex: "0007".into(),
        },
        Duration::from_millis(100),
        1,
    );
    if route == 0 {
        assert_eq!(reply.error.as_deref(), Some("identity_mismatch"));
    } else {
        assert!(reply.ok, "ignored route: {:?}", reply.error);
    }
    assert!(
        !engine
            .reservation_actor("synthetic-reservation-0000")
            .unwrap()
            .entered_game
    );
    assert!(
        reply.messages.is_empty(),
        "an ignored entry must not release gameplay"
    );
    let frame = engine.tick_world(
        Duration::from_millis(1500),
        1,
        "synthetic-after-rejected-enter".into(),
    );
    let updates = payloads(&frame);
    assert_eq!(
        updates.len(),
        1,
        "only the loading preview may be released: {updates:02x?}"
    );
    let mask = |update: &[u8]| {
        let mut bits = crate::protocol_v212::live_objects::BitIn::new(update);
        bits.read(16 + 32).unwrap();
        bits.read(32 + 16).unwrap();
        bits.read(crate::protocol_v212::first_match::OBJECT_TYPE_BITS)
            .unwrap()
    };
    assert_eq!(
        mask(&updates[0]),
        1 << 8,
        "world tick must retain the full initial snapshot"
    );
    let accepted = payloads(&event_at(
        &mut engine,
        0,
        &[0, 7],
        Duration::from_millis(1600),
    ));
    assert!(
        accepted
            .iter()
            .any(|message| message.starts_with(&[0, 8]) && mask(message) & (1 << 3) != 0),
        "genuine entry must release the character snapshot"
    );
    assert!(
        engine
            .reservation_actor("synthetic-reservation-0000")
            .unwrap()
            .entered_game
    );
}

#[test]
fn v212_wrong_player_enter_does_not_release_snapshot_on_a_later_world_tick() {
    rejected_or_ignored_enter_keeps_v212_snapshot_held(0);
}

#[test]
fn v212_ignored_rt_type_enter_does_not_release_snapshot_on_a_later_world_tick() {
    rejected_or_ignored_enter_keeps_v212_snapshot_held(1);
}

#[test]
fn v212_ignored_plugin_enter_does_not_release_snapshot_on_a_later_world_tick() {
    rejected_or_ignored_enter_keeps_v212_snapshot_held(2);
}

#[test]
fn v212_world_tick_retirement_drops_held_packets_without_affecting_a_live_peer() {
    let mut engine = loading_v212_engine();
    // A later control admission keeps one peer live without delivering the
    // loading client's due preview before its idle deadline.
    let request = v212_reserve_request(&engine, 1);
    let reply = engine.handle(request, Duration::from_secs(119), 1);
    assert!(reply.ok, "{:?}", reply.error);
    assert!(reply.messages.is_empty());
    engine.enable_world_ticks();
    let first = engine.tick_world(Duration::from_secs(120), 1, "synthetic-retire-frame".into());
    assert!(first.ok, "{:?}", first.error);
    assert!(
        engine
            .reservation_actor("synthetic-reservation-0000")
            .is_none()
    );
    assert!(
        engine
            .reservation_actor("synthetic-reservation-0001")
            .is_some()
    );
    assert!(
        first
            .messages
            .iter()
            .all(|message| message.reservation_id != "synthetic-reservation-0000"),
        "expiry must discard the retired client's queued preview"
    );
    assert!(
        !engine
            .v212_sequences
            .contains_key("synthetic-reservation-0000")
    );
    assert!(
        !engine
            .v212_game_state
            .contains_key("synthetic-reservation-0000")
    );
    let later = engine.tick_world(
        Duration::from_millis(120050),
        1,
        "synthetic-after-retirement".into(),
    );
    assert!(later.ok, "{:?}", later.error);
    assert!(
        later
            .messages
            .iter()
            .all(|message| message.reservation_id != "synthetic-reservation-0000")
    );
    let live = event_at(
        &mut engine,
        1,
        &[0, 0x0b, 0, 0, 0, 1],
        Duration::from_millis(120100),
    );
    assert!(
        payloads(&live)
            .iter()
            .any(|message| message.starts_with(&[0, 0x0c]))
    );
}
