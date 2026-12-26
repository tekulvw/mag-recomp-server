//! SYNTHETIC seat changes that wait their turn behind a player's queued updates.
//! Every map, vehicle and number here is invented.
use super::*;

pub(super) const APC: u32 = 0x0100_0008;
pub(super) const CHARACTER: u32 = 1 << 3;

fn domination_engine() -> Engine<Vec<u8>> {
    domination_ground_driver::driver_engine(8)
}

/// Player `player` joins on foot at the vehicles, then takes `seat`.
pub(super) fn seated(engine: &mut Engine<Vec<u8>>, player: u16, seat: u32, now: u64) {
    domination_ground_driver::ready_on_foot(engine, player, now);
    seated_again(engine, seat, now);
}

/// The active player, back at the vehicles, in `seat` of the APC.
pub(super) fn seated_again(engine: &mut Engine<Vec<u8>>, seat: u32, now: u64) {
    let actor = engine.active.as_mut().unwrap();
    let player = actor.reservation.player;
    actor.tracking.server_position(
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        now,
    );
    assert!(!ground_seat_event(engine, true, APC, seat, player, now + 5).is_empty());
}

pub(super) fn own_seat(engine: &Engine<Vec<u8>>) -> Option<u8> {
    engine.active.as_ref().unwrap().ground_seat.map(|s| s.seat)
}

/// The last recorded player event.
pub(super) fn last_event(engine: &Engine<Vec<u8>>) -> Value {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["op"] == "event")
        .unwrap()
}

pub(super) fn mask(wire: &[u8], profile: wire_profile::WireProfile) -> u32 {
    ObjectUpdate::decode_with_profile(wire, profile)
        .unwrap()
        .header
        .object_type_mask
}

/// One seat request through the bridge, as Horizon sends it: relays go to the
/// other players' queues and the reply drains them.
pub(super) fn bridge(
    engine: &mut Engine<Vec<u8>>,
    kind: u16,
    words: &[u32],
    player: u16,
    now: u64,
) -> Vec<OutboundMessage> {
    let mut wire = kind.to_be_bytes().to_vec();
    for word in words {
        wire.extend(word.to_be_bytes());
    }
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
            payload_hex: protocol::encode_hex(&wire),
        },
        Duration::from_millis(now),
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    response.messages
}

fn board(engine: &mut Engine<Vec<u8>>, seat: u32, player: u16, now: u64) -> Vec<OutboundMessage> {
    let character = 0x0380_0000 | u32::from(player);
    bridge(engine, 0x0216, &[APC, seat, character], player, now)
}

/// A request refused for certain, whose reply carries out part of the queue.
fn refused(engine: &mut Engine<Vec<u8>>, player: u16, now: u64) -> Vec<OutboundMessage> {
    let character = 0x0380_0000 | u32::from(player);
    bridge(engine, 0x0217, &[APC + 1, 9, character, 90], player, now)
}

fn leave(engine: &mut Engine<Vec<u8>>, seat: u32, player: u16, now: u64) -> Vec<OutboundMessage> {
    let character = 0x0380_0000 | u32::from(player);
    bridge(engine, 0x0217, &[APC, seat, character, 90], player, now)
}

/// `player`'s object updates in order, as (sequence, bytes).
pub(super) fn frames_for(
    frames: &[OutboundMessage],
    player: u16,
    profile: wire_profile::WireProfile,
) -> Vec<(u32, Vec<u8>)> {
    frames
        .iter()
        .filter(|frame| frame.player_id == player)
        .map(|frame| protocol::decode_hex(&frame.payload_hex))
        .filter_map(|wire| {
            let update = ObjectUpdate::decode_with_profile(&wire, profile).ok()?;
            Some((update.header.sequence, wire))
        })
        .collect()
}

/// Whether `wire` is a seat update of `player` alone.
fn about(wire: &[u8], player: u16, profile: wire_profile::WireProfile) -> bool {
    mask(wire, profile) == CHARACTER && subject(wire, profile) == u32::from(player)
}

/// The character a seat update names first.
fn subject(wire: &[u8], profile: wire_profile::WireProfile) -> u32 {
    assert_eq!(mask(wire, profile), CHARACTER);
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    bits.read(16).unwrap()
}

/// Fills the active player's queue to `depth` with updates of player 7.
pub(super) fn fill_queue(engine: &mut Engine<Vec<u8>>, depth: usize) {
    let filler = ground_seats::transition(
        2,
        30,
        7,
        replication::CharacterState {
            state: 1,
            stance: 0,
            user_data: [0; 3],
        },
        None,
        None,
        engine.wire_profile,
    )
    .unwrap();
    let actor = engine.active.as_mut().unwrap();
    while actor.ordinary_shared_len() < depth {
        actor.queue_shared(filler.clone());
        assert!(!actor.replication_backlogged);
    }
}

/// Ends the active player's life in its seat and starts the next one in the
/// APC, as a wave would. Returns the seat it gets.
pub(super) fn respawn_seated(engine: &mut Engine<Vec<u8>>, now: u64) -> u8 {
    let actor = engine.active.as_mut().unwrap();
    let player = actor.reservation.player;
    actor.release_seat_on_death();
    actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
    actor.claimed = Some(Claimed {
        wire: Vec::new(),
        np_identity: [player as u8; 36],
        game_info: protocol::GameInfo {
            client_index: player,
            level_name: "synthetic_arena".into(),
            start_time_ms: 0,
            attacking_faction: 1,
            defending_faction: 2,
            maximum_points: [100, 100],
            current_points: [100, 100],
            game_type: 2,
        },
    });
    actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
        spawn_point_index: 8,
    });
    actor.pending_spawn_deadline = Some(Duration::from_millis(now));
    owner_update(engine, now, 0);
    assert!(engine.active.as_ref().unwrap().life.is_alive());
    own_seat(engine).expect("a seat")
}

#[test]
fn a_seat_grant_follows_the_exit_that_freed_the_seat() {
    let mut engine = domination_engine();
    let profile = engine.wire_profile;
    seated(&mut engine, 0, 5, 10);
    domination_ground_driver::ready_on_foot(&mut engine, 1, 30);
    // Player 1 is sent nothing for a moment: its queue keeps the exit.
    let id = "synthetic-reservation-0001";
    engine.active.as_mut().unwrap().ready_for_updates = false;
    leave(&mut engine, 5, 0, 40);
    let waiting = &mut engine.peers.get_mut(id).unwrap();
    assert!(
        waiting
            .pending_shared
            .iter()
            .any(|wire| about(wire, 0, profile))
    );
    waiting.ready_for_updates = true;

    let frames = board(&mut engine, 5, 1, 50);
    assert_eq!(own_seat(&engine), Some(5));
    let own = frames_for(&frames, 1, profile);
    let at = |player| {
        own.iter()
            .position(|(_, wire)| about(wire, player, profile))
    };
    let (exit, grant) = (at(0).expect("the exit"), at(1).expect("the grant"));
    assert!(exit < grant, "{own:?}");
    assert!(own.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    // The other player hears of the grant once.
    let relayed = frames_for(&frames, 0, profile)
        .into_iter()
        .map(|(_, wire)| wire)
        .chain(
            engine.peers["synthetic-reservation-0000"]
                .pending_shared
                .iter()
                .cloned(),
        )
        .filter(|wire| about(wire, 1, profile))
        .count();
    assert_eq!(relayed, 1);
    // The delivered bytes are what a repeated request would get again.
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.last_seat_transition().as_ref(), Some(&own[grant].1));
}

#[test]
fn a_grant_with_an_empty_queue_is_the_direct_reply() {
    let mut engine = domination_engine();
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
    let frames = board(&mut engine, 5, 0, 20);
    let event = last_event(&engine);
    assert_eq!(event["ordered_seat"], json!(null));
    assert_eq!(event["messages"][0]["payload_hex"], frames[0].payload_hex);
}

#[test]
fn an_exit_does_not_overtake_a_waiting_respawn_into_the_vehicle() {
    let mut engine = domination_engine();
    let profile = engine.wire_profile;
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    let limit = engine.active.as_ref().unwrap().shared_queue_limit;
    fill_queue(&mut engine, 2);
    assert!(ground_seat_event(&mut engine, true, APC, 5, 0, 20).is_empty());
    fill_queue(&mut engine, limit - 4);
    // That first seat is delivered, with much still waiting behind it. The
    // player then dies in it and respawns seated, and the respawn waits.
    refused(&mut engine, 0, 30);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.seat_frames.is_empty() && !actor.pending_shared.is_empty());
    let seat = respawn_seated(&mut engine, 40);
    let respawn = last_event(&engine);
    assert!(respawn["ordered_health"].is_string(), "{respawn}");
    assert!(engine.active.as_ref().unwrap().seat_update_waiting());

    // The old life's exit is refused however long the respawn waits.
    let other = u32::from(seat) - 1;
    for now in [50, 3000, 6000] {
        assert!(ground_seat_event(&mut engine, false, APC, other, 0, now).is_empty());
        assert_eq!(
            last_event(&engine)["gameplay_denial"],
            json!("exit_names_earlier_seat")
        );
        assert_eq!(own_seat(&engine), Some(seat));
    }
    // One for the same seat is accepted, and waits behind the respawn.
    assert!(ground_seat_event(&mut engine, false, APC, seat.into(), 0, 6010).is_empty());
    assert_eq!(own_seat(&engine), None);
    assert!(last_event(&engine)["ordered_seat"].is_string());
    let mut own = Vec::new();
    let mut now = 6020;
    while !engine.active.as_ref().unwrap().pending_shared.is_empty() {
        own.extend(frames_for(&refused(&mut engine, 0, now), 0, profile));
        now += 10;
        assert!(now < 9000);
    }
    assert!(own.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    let seats: Vec<_> = own
        .iter()
        .filter(|(_, wire)| about(wire, 0, profile))
        .map(|(_, wire)| protocol::encode_hex(&wire[6..]))
        .collect();
    // Compared without the message type and sequence number.
    let body = |record: &Value, field: &str| record[field].as_str().unwrap()[12..].to_string();
    let exit = std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .rfind(|record| record["ordered_seat"].is_string())
        .unwrap();
    assert_eq!(
        seats[seats.len() - 2..],
        [
            body(&respawn, "ordered_health"),
            body(&exit, "ordered_seat")
        ]
    );
    assert!(!engine.active.as_ref().unwrap().seat_update_waiting());
}

#[test]
fn a_leftover_exit_is_refused_for_two_seconds_after_a_waiting_seat_is_sent() {
    let mut engine = domination_engine();
    domination_ground_driver::ready_on_foot(&mut engine, 0, 10);
    fill_queue(&mut engine, 2);
    assert!(ground_seat_event(&mut engine, true, APC, 5, 0, 20).is_empty());
    assert!(engine.active.as_ref().unwrap().seat_update_waiting());
    // The seat is held from 20 ms on, and sent with this reply.
    refused(&mut engine, 0, 3000);
    assert!(!engine.active.as_ref().unwrap().seat_update_waiting());
    for now in [3010, 4999] {
        leave(&mut engine, 4, 0, now);
        assert_eq!(
            last_event(&engine)["gameplay_denial"],
            json!("exit_names_earlier_seat")
        );
        assert_eq!(own_seat(&engine), Some(5));
    }
    leave(&mut engine, 4, 0, 5000);
    assert_eq!(own_seat(&engine), None);
}

#[test]
fn an_exit_does_not_overtake_the_players_own_waiting_grant() {
    let mut engine = domination_engine();
    let profile = engine.wire_profile;
    seated(&mut engine, 0, 6, 10);
    domination_ground_driver::ready_on_foot(&mut engine, 1, 30);
    // More waiting updates than one reply may carry.
    let limit = engine.active.as_ref().unwrap().shared_queue_limit;
    fill_queue(&mut engine, limit);
    let mut own = frames_for(&board(&mut engine, 5, 1, 40), 1, profile);
    assert_eq!(own_seat(&engine), Some(5));
    let actor = engine.active.as_ref().unwrap();
    assert!(!actor.seat_frames.is_empty(), "still waiting");
    // A full queue does not evict the player that takes a seat.
    assert!(!actor.replication_backlogged);
    assert_eq!(actor.last_seat_transition(), None);

    own.extend(frames_for(&leave(&mut engine, 5, 1, 50), 1, profile));
    assert_eq!(own_seat(&engine), None);
    // Refused requests of the player carry the rest of the queue out.
    let mut now = 60;
    while !engine.active.as_ref().unwrap().pending_shared.is_empty() {
        own.extend(frames_for(&refused(&mut engine, 1, now), 1, profile));
        now += 10;
        assert!(now < 5000);
    }
    assert!(own.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    let seats: Vec<_> = own
        .iter()
        .filter(|(_, wire)| about(wire, 1, profile))
        .collect();
    // The grant (no position), then the exit.
    assert_eq!(seats.len(), 2);
    assert!(seats[0].1.len() < seats[1].1.len());
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.seat_frames.is_empty() && actor.state_frames.is_empty());
    assert_eq!(actor.last_seat_transition().as_ref(), Some(&seats[1].1));
}

/// A waiting seat makes the player's later health and life updates wait too.
/// They must not evict it when its queue is full: without the seat they would
/// have been the direct reply.
#[test]
fn a_death_after_a_queued_grant_does_not_evict_a_player_whose_queue_is_full() {
    // The grant still waits when the player dies, or has just been sent.
    for sent in [false, true] {
        let mut engine = domination_engine();
        let profile = engine.wire_profile;
        seated(&mut engine, 0, 6, 10);
        domination_ground_driver::ready_on_foot(&mut engine, 1, 30);
        let limit = engine.active.as_ref().unwrap().shared_queue_limit;
        fill_queue(&mut engine, if sent { 2 } else { limit });
        let mut own = if sent {
            // Without a reply to carry it out yet.
            assert!(ground_seat_event(&mut engine, true, APC, 5, 1, 40).is_empty());
            fill_queue(&mut engine, limit);
            frames_for(&refused(&mut engine, 1, 45), 1, profile)
        } else {
            frames_for(&board(&mut engine, 5, 1, 40), 1, profile)
        };
        fill_queue(&mut engine, limit);
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(actor.seat_update_waiting(), !sent);
        // The player ends its own life.
        own.extend(frames_for(
            &bridge(&mut engine, 0x0215, &[0x0380_0001], 1, 50),
            1,
            profile,
        ));
        let actor = engine.active.as_ref().unwrap();
        assert!(!actor.life.is_alive());
        assert!(!actor.replication_backlogged, "grant sent: {sent}");
        assert!(last_event(&engine)["ordered_health"].is_string());
        let mut now = 60;
        while !engine.active.as_ref().unwrap().pending_shared.is_empty() {
            own.extend(frames_for(&refused(&mut engine, 1, now), 1, profile));
            now += 10;
            assert!(now < 9000);
        }
        let states: Vec<_> = own
            .iter()
            .filter_map(|(_, wire)| crate::seated_death::tests::decode(wire, profile))
            .filter(|update| update.character == 1)
            .map(|update| update.state.unwrap().state)
            .collect();
        assert_eq!(states[..2], [14, 7], "{states:?}");
        let actor = engine.active.as_ref().unwrap();
        assert!(actor.seat_frames.is_empty() && actor.state_frames.is_empty());
    }
}
