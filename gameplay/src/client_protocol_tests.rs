use super::*;

// Synthetic protocol fixtures: invented reservations in the real shared engine.
fn event(engine: &mut Engine<Vec<u8>>, player: u16, payload: &[u8]) -> Response {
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
        Duration::ZERO,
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
