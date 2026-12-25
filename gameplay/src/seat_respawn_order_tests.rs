//! SYNTHETIC respawns into a seat that wait their turn behind a player's queued
//! updates. Every map, vehicle and number here is invented.
use super::seat_order::*;
use super::*;

/// The Domination driver fixture's APCs, with point 16 (115, 3, 115) as every
/// squad's alternate insertion.
fn domination_engine() -> Engine<Vec<u8>> {
    let (mut engine, mut value) = domination_ground_driver::driver_setup(8);
    let spawns = spawns_from_value(domination_spawns());
    value["source"]["spawn_catalog_sha256"] = json!(spawns.source_sha256().unwrap());
    let catalog = Catalog::from_json(&value.to_string(), &spawns).unwrap();
    engine.spawn_catalog = Some(spawns);
    let floor = ground_driver_test_floor(&engine);
    engine
        .with_ground_vehicles(catalog)
        .unwrap()
        .with_collision_world(floor)
}

fn domination_spawns() -> Value {
    let mut spawn = domination_apc_spawn_json(8);
    spawn["maps"][0]["spawn_count"] = json!(17);
    spawn["maps"][0]["locations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"index":16,"token":1016,"kind":"alternate",
            "position":{"x":115.,"y":3.,"z":115.}}));
    let available = json!([8, 9, 16]);
    spawn["active"]["available"] = available.clone();
    for squad in spawn["maps"][0]["squads"].as_array_mut().unwrap() {
        squad["available"] = available.clone();
    }
    spawn
}

/// Any request of `player`, through the bridge.
fn request(
    engine: &mut Engine<Vec<u8>>,
    wire: &[u8],
    player: u16,
    now: u64,
) -> Vec<OutboundMessage> {
    let response = engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: format!("synthetic-seat-{player}-{now}"),
            reservation_id: format!("synthetic-reservation-{player:04}"),
            world_id: 1,
            player_id: player,
            transport: Transport::Udp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(wire),
        },
        Duration::from_millis(now),
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    response.messages
}

/// Ends the active player's life; the next one is due at `point` from `now`.
fn wave_due(engine: &mut Engine<Vec<u8>>, point: u16, now: u64) {
    let actor = engine.active.as_mut().unwrap();
    actor.release_seat_on_death();
    actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
    acquisition_entry::claimed(actor);
    actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
        spawn_point_index: point,
    });
    actor.pending_spawn_deadline = Some(Duration::from_millis(now));
}

/// `player`'s client reports in, as it does about once a second while dead.
/// Returns what everyone was sent.
fn report(engine: &mut Engine<Vec<u8>>, player: u16, now: u64) -> Vec<OutboundMessage> {
    let mut actors = engine.active.iter().chain(engine.peers.values());
    let actor = actors.find(|a| a.reservation.player == player).unwrap();
    let header = UpdateHeader {
        sequence: actor.latest_owner_sequence + 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 0,
        timestamp_ms: now as u32,
    };
    let wire = ObjectUpdate { header, wire: &[] }
        .encode_empty_with_profile(engine.wire_profile)
        .unwrap();
    request(engine, &wire, player, now)
}

/// The character whose state `wire` changes first, and that state.
fn state_change(wire: &[u8], profile: wire_profile::WireProfile) -> Option<(u16, u8)> {
    if mask(wire, profile) & 0xf != CHARACTER {
        return None;
    }
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    let character = bits.read(16).unwrap() as u16;
    // Field 4, the first of a seat change, a death or a respawn.
    (bits.read(5) == Ok(1)).then(|| (character, bits.read(8).unwrap() as u8 & 63))
}

/// The states `wires` show of `character`, in order.
fn states_of(
    wires: &[(u32, Vec<u8>)],
    character: u16,
    profile: wire_profile::WireProfile,
) -> Vec<u8> {
    wires
        .iter()
        .filter_map(|(_, wire)| state_change(wire, profile))
        .filter(|change| change.0 == character)
        .map(|change| change.1)
        .collect()
}

/// A request that changes nothing: an exit from a vehicle `player` is not in.
fn refused(engine: &mut Engine<Vec<u8>>, player: u16, now: u64) -> Vec<OutboundMessage> {
    let words = [APC + 1, 9, 0x0380_0000 | u32::from(player), 90];
    bridge(engine, 0x0217, &words, player, now)
}

/// Replies to the player's refused requests until its queue is empty.
fn drain(engine: &mut Engine<Vec<u8>>, player: u16, mut now: u64) -> Vec<(u32, Vec<u8>)> {
    let profile = engine.wire_profile;
    let mut own = Vec::new();
    while !engine.active.as_ref().unwrap().pending_shared.is_empty() {
        own.extend(frames_for(&refused(engine, player, now), player, profile));
        now += 10;
        assert!(now < 60_000);
    }
    own
}

const VEHICLE_POINT: u16 = 8;
const ON_FOOT_POINT: u16 = 16;

#[test]
fn a_respawn_into_the_vehicle_follows_the_last_occupants_exit_or_death() {
    for kind in [0x0217, 0x0215] {
        let mut engine = domination_engine();
        let profile = engine.wire_profile;
        // Player 0 has the seat a wave gives first.
        domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
        let seat = respawn_seated(&mut engine, 20);
        domination_ground_driver::ready_on_foot(&mut engine, 1, 30);
        wave_due(&mut engine, VEHICLE_POINT, 50);
        // Player 1 is sent nothing for a moment: its queue keeps the exit.
        engine.active.as_mut().unwrap().ready_for_updates = false;
        let words: &[u32] = match kind {
            0x0217 => &[APC, seat.into(), 0x0380_0000, 90],
            _ => &[0x0380_0000],
        };
        bridge(&mut engine, kind, words, 0, 40);
        assert_eq!(own_seat(&engine), None);
        let next = engine.peers.get_mut("synthetic-reservation-0001").unwrap();
        next.ready_for_updates = true;

        let frames = report(&mut engine, 1, 60);
        assert_eq!(own_seat(&engine), Some(seat));
        let own = frames_for(&frames, 1, profile);
        assert!(own.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
        let seen: Vec<_> = own
            .iter()
            .filter_map(|(_, wire)| state_change(wire, profile))
            .collect();
        let left = if kind == 0x0217 { 1 } else { 7 };
        assert_eq!(seen, [(0, left), (1, 14)], "request {kind:#x}");
        // The other player hears of the respawn once.
        let relayed: Vec<_> = frames_for(&frames, 0, profile)
            .into_iter()
            .chain(
                engine.peers["synthetic-reservation-0000"]
                    .pending_shared
                    .iter()
                    .map(|wire| (0, wire.clone())),
            )
            .collect();
        assert_eq!(states_of(&relayed, 1, profile), [14]);
    }
}

#[test]
fn a_respawn_that_need_not_wait_stays_the_direct_reply() {
    // On foot, whatever is queued; and into a seat with nothing queued.
    let reply = |point, queued| {
        let mut engine = domination_engine();
        domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
        fill_queue(&mut engine, queued);
        wave_due(&mut engine, point, 20);
        let frames = report(&mut engine, 0, 20);
        assert!(engine.active.as_ref().unwrap().life.is_alive());
        let event = last_event(&engine);
        assert_eq!(event["ordered_health"], json!(null));
        assert!(!engine.active.as_ref().unwrap().ordered_health_pending);
        let first = frames[0].payload_hex.clone();
        assert_eq!(event["messages"][0]["payload_hex"], json!(first));
        assert_eq!(frames.len(), 1 + queued);
        let own = frames_for(&frames[..1], 0, engine.wire_profile);
        (first, states_of(&own, 0, engine.wire_profile))
    };
    let on_foot = reply(ON_FOOT_POINT, 0);
    assert_eq!(on_foot.1, [1]);
    assert_eq!(reply(ON_FOOT_POINT, 3), on_foot);
    assert_eq!(reply(VEHICLE_POINT, 0).1, [14]);
}

#[test]
fn a_respawn_that_waits_happens_once_and_evicts_nobody() {
    let mut engine = domination_engine();
    // 32 updates a reply.
    engine.maximum_players = 8;
    let profile = engine.wire_profile;
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    let limit = engine.active.as_ref().unwrap().shared_queue_limit;
    fill_queue(&mut engine, limit);
    wave_due(&mut engine, VEHICLE_POINT, 20);
    let mut own = frames_for(&report(&mut engine, 0, 20), 0, profile);
    let seat = own_seat(&engine).expect("a seat");
    let waits = |engine: &Engine<Vec<u8>>| {
        let actor = engine.active.as_ref().unwrap();
        assert!(!actor.replication_backlogged);
        assert_eq!(actor.pending_spawn_deadline, None);
        assert!(matches!(
            actor.life,
            CharacterLife::Alive { generation: 2, .. }
        ));
        actor.seat_update_waiting()
    };
    assert!(waits(&engine));
    // The client still shows its deploy screen: it chooses a point, confirms,
    // cancels and reports again, and repeats the exit of its last life.
    let choose = [0x02, 0x19, 0, ON_FOOT_POINT as u8];
    own.extend(frames_for(
        &request(&mut engine, &choose, 0, 25),
        0,
        profile,
    ));
    assert!(waits(&engine));
    let old_seat = u32::from(seat) - 1;
    let again: [(u16, &[u32]); 4] = [
        (0x0211, &[]),
        (0x0213, &[]),
        (0x0217, &[APC, old_seat, 0x0380_0000, 90]),
        (0x0211, &[]),
    ];
    for (at, (kind, words)) in again.into_iter().enumerate() {
        fill_queue(&mut engine, limit);
        let now = 30 + 10 * at as u64;
        own.extend(frames_for(
            &bridge(&mut engine, kind, words, 0, now),
            0,
            profile,
        ));
        assert_eq!(own_seat(&engine), Some(seat), "after {kind:#x}");
        assert!(waits(&engine));
        own.extend(frames_for(&report(&mut engine, 0, now + 5), 0, profile));
        assert!(waits(&engine));
    }
    own.extend(drain(&mut engine, 0, 100));
    assert!(!waits(&engine));
    assert_eq!(states_of(&own, 0, profile), [14]);
}

#[test]
fn a_new_lifes_orders_follow_a_respawn_that_waits() {
    // Without orders to clear, the squad's assignment comes first. This world
    // has none to give, so asking for it too early fails the report.
    for (point, clear) in [
        (VEHICLE_POINT, true),
        (VEHICLE_POINT, false),
        (ON_FOOT_POINT, true),
        (ON_FOOT_POINT, false),
    ] {
        let mut engine = domination_engine();
        let profile = engine.wire_profile;
        domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
        let limit = engine.active.as_ref().unwrap().shared_queue_limit;
        fill_queue(&mut engine, limit);
        let mut spawns = domination_spawns();
        spawns["match_profile"]["has_objectives"] = json!(clear);
        engine.spawn_catalog = Some(spawns_from_value(spawns));
        // A respawn on foot waits only behind an earlier health update.
        engine.active.as_mut().unwrap().ordered_health_pending = point == ON_FOOT_POINT;
        wave_due(&mut engine, point, 20);
        let mut own = frames_for(&report(&mut engine, 0, 20), 0, profile);
        let mut now = 30;
        while engine.active.as_ref().unwrap().respawn_waiting() {
            own.extend(frames_for(&report(&mut engine, 0, now), 0, profile));
            assert_eq!(last_event(&engine)["messages"], json!([]), "at {now}");
            now += 10;
            assert!(now < 9000);
        }
        assert!(now > 40, "the respawn waited");
        assert_eq!(states_of(&own, 0, profile).len(), 1);
        if clear {
            // The orders are the next direct reply.
            let sent = report(&mut engine, 0, now);
            let first = &last_event(&engine)["messages"][0]["payload_hex"];
            assert_eq!(first, &json!(sent[0].payload_hex));
            assert!(!engine.active.as_ref().unwrap().objective_needs_clear);
        }
    }
}

#[test]
fn a_death_after_a_queued_respawn_into_a_seat_evicts_nobody() {
    // The respawn still waits when the player dies, or has just been sent.
    for sent in [false, true] {
        let mut engine = domination_engine();
        let profile = engine.wire_profile;
        domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
        let limit = engine.active.as_ref().unwrap().shared_queue_limit;
        fill_queue(&mut engine, if sent { 2 } else { limit });
        // Without a reply to carry it out yet.
        respawn_seated(&mut engine, 40);
        fill_queue(&mut engine, limit);
        let mut own = frames_for(&refused(&mut engine, 0, 45), 0, profile);
        fill_queue(&mut engine, limit);
        assert_eq!(engine.active.as_ref().unwrap().seat_update_waiting(), !sent);
        // The player ends its own life.
        let frames = bridge(&mut engine, 0x0215, &[0x0380_0000], 0, 50);
        own.extend(frames_for(&frames, 0, profile));
        let actor = engine.active.as_ref().unwrap();
        assert!(!actor.life.is_alive());
        let case = format!("respawn sent: {sent}");
        assert!(!actor.replication_backlogged, "{case}");
        assert!(last_event(&engine)["ordered_health"].is_string(), "{case}");
        own.extend(drain(&mut engine, 0, 60));
        assert_eq!(states_of(&own, 0, profile)[..2], [14, 7], "{case}");
        let actor = engine.active.as_ref().unwrap();
        assert!(actor.seat_frames.is_empty() && actor.state_frames.is_empty());
    }
}
