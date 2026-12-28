//! SYNTHETIC: the client of a player aboard a 2.12 ground vehicle follows its
//! positions over the configured interval, and nobody else is told
//! (`protocol_v212::follow`). Every vehicle and number here is invented.
use super::*;
use crate::protocol_v212::{
    OptIn,
    live::{Dialect, LiveConfig, update_sequences},
    live_objects::BitIn,
};
use crate::replication::CharacterState;

/// Two APCs and their passenger seats.
const APC: u32 = 0x0100_0000;
const OTHER: u32 = 0x0100_0001;
/// 2.12 GroundVehicle field widths.
const WIDTHS: [usize; 21] = [
    1, 16, 16, 32, 8, 8, 16, 16, 16, 16, 120, 8, 16, 8, 8, 1, 49, 44, 1, 10, 1,
];

fn dialect_with(families: &str, follow: Option<&str>, fills: Option<&str>) -> Dialect {
    let crews = families.contains("ground").then_some("apcs");
    dialect_with_crews(families, crews, follow, fills)
}

fn dialect_with_crews(
    families: &str,
    crews: Option<&str>,
    follow: Option<&str>,
    fills: Option<&str>,
) -> Dialect {
    let config = LiveConfig::default()
        .with_vehicles(Some(families), None, None)
        .and_then(|config| config.with_bot_crews(crews))
        .and_then(|config| config.with_ground_create_fields(fills))
        .and_then(|config| config.with_vehicle_follow(follow));
    Dialect::new(OptIn::from_value(Some("1")).unwrap(), config.unwrap())
}

fn dialect(follow: Option<&str>) -> Dialect {
    dialect_with("ground", follow, None)
}

fn id(player: u16) -> String {
    format!("synthetic-reservation-{player:04}")
}

/// What the engine sends in 2.12 form.
fn sent(
    engine: &mut Engine<Vec<u8>>,
    to: Dialect,
    v1: Vec<OutboundMessage>,
) -> Vec<(u16, Vec<u8>)> {
    let mut response = Response::success("synthetic".into());
    response.messages = v1;
    engine.v212_outbound(to, &mut response, Duration::from_millis(900), 1);
    let messages = response.messages.iter();
    messages
        .map(|message| {
            (
                message.player_id,
                protocol::decode_hex(&message.payload_hex),
            )
        })
        .collect()
}

/// One v1.0 update for `player`, straight to the 2.12 layer.
fn tell(engine: &mut Engine<Vec<u8>>, to: Dialect, player: u16, v1: &[u8]) -> Vec<(u16, Vec<u8>)> {
    sent(engine, to, vec![message(player, v1)])
}

fn message(player: u16, wire: &[u8]) -> OutboundMessage {
    OutboundMessage {
        reservation_id: id(player),
        world_id: 1,
        player_id: player,
        plugin_id: 1,
        payload_hex: protocol::encode_hex(wire),
    }
}

const ON_FOOT: CharacterState = CharacterState {
    state: 1,
    stance: 0,
    user_data: [0; 3],
};

/// `count` updates for player 2 that share a reply with the one that matters.
fn others(engine: &Engine<Vec<u8>>, count: usize) -> Vec<OutboundMessage> {
    let updates = (9..).take(count);
    updates
        .map(|sequence| message(2, &state(engine, sequence, 1, ON_FOOT)))
        .collect()
}

/// A client packet through the whole request path; the engine's own replies.
fn reply(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    wire: &[u8],
    now_ms: u64,
) -> Vec<OutboundMessage> {
    let messages = client_packet(engine, player, wire, now_ms);
    // The bridge takes them before the next packet.
    focus(engine, player);
    messages
}

fn seat_wire(mount: bool, vehicle: u32, seat: u32, player: u16) -> Vec<u8> {
    let mut wire = if mount { 0x0216u16 } else { 0x0217 }
        .to_be_bytes()
        .to_vec();
    for word in [vehicle, seat, 0x0380_0000 | u32::from(player)] {
        wire.extend(word.to_be_bytes());
    }
    if !mount {
        wire.extend(90u32.to_be_bytes());
    }
    wire
}

/// `player` asks for `seat` from right beside the vehicles.
fn board(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    vehicle: u32,
    seat: u32,
    now_ms: u64,
) -> Vec<OutboundMessage> {
    focus(engine, player);
    let position = CharacterPosition {
        x: 100.,
        y: 3.,
        z: 100.,
    };
    let origin = player_tracking::PositionOrigin::ServerSpawn;
    let actor = engine.active.as_mut().unwrap();
    actor.tracking.server_position(position, origin, now_ms);
    let messages = reply(
        engine,
        player,
        &seat_wire(true, vehicle, seat, player),
        now_ms,
    );
    let held = engine.active.as_ref().unwrap().ground_seat.unwrap();
    assert_eq!(
        (u32::from(held.vehicle_index), u32::from(held.seat)),
        (vehicle & 0xffff, seat)
    );
    messages
}

/// The (vehicle, field 2) rows of an update that carries nothing else; none for
/// any other message.
fn follow_of(wire: &[u8]) -> Vec<(u16, u64)> {
    let mut rows = Vec::new();
    for (vehicle, fields) in ground_rows(wire) {
        let present: Vec<_> = (0..21).filter(|n| fields[*n].is_some()).collect();
        if present != [2] {
            return Vec::new();
        }
        rows.push((vehicle, fields[2].unwrap()));
    }
    rows
}

/// The vehicles of an update with nothing but ground vehicles.
fn ground_rows(wire: &[u8]) -> Vec<(u16, Vec<Option<u64>>)> {
    let mut rows = Vec::new();
    if !wire.starts_with(&[0, 8]) {
        return rows;
    }
    let mut bits = BitIn::new(wire);
    for width in [16, 32, 32, 16] {
        bits.read(width).unwrap();
    }
    if bits.read(23).unwrap() != 1 << 1 {
        return rows;
    }
    bits.read(32).unwrap();
    while bits.read(1).unwrap() == 1 {
        let vehicle = bits.read(16).unwrap() as u16;
        let mut fields = Vec::new();
        for width in WIDTHS {
            fields.push((bits.read(1).unwrap() == 1).then(|| {
                let high = width.saturating_sub(64);
                bits.read(high).unwrap();
                bits.read(width - high).unwrap()
            }));
        }
        rows.push((vehicle, fields));
    }
    rows
}

/// What `player` is told about following, in order.
fn follows(sent: &[(u16, Vec<u8>)], player: u16) -> Vec<(u16, u64)> {
    sent.iter()
        .filter(|(to, _)| *to == player)
        .flat_map(|(_, wire)| follow_of(wire))
        .collect()
}

/// Everything else, without the update sequences.
fn rest(sent: &[(u16, Vec<u8>)]) -> Vec<(u16, Vec<u8>)> {
    let mut rest = sent.to_vec();
    rest.retain(|(_, wire)| follow_of(wire).is_empty());
    for (_, wire) in &mut rest {
        if wire.starts_with(&[0, 8]) {
            wire[2..6].fill(0);
        }
    }
    rest
}

/// Three players on foot whose clients hold the vehicles, and what each was
/// sent for that.
fn on_foot(engine: &mut Engine<Vec<u8>>, to: Dialect) -> Vec<(u16, Vec<u8>)> {
    let profile = engine.wire_profile;
    let mut all = Vec::new();
    for player in 0..3 {
        joining(engine, player);
        let now = 700 + u32::from(player) * 10;
        let v1 = reply(engine, player, &empty_update(profile, 1, now), now.into());
        assert_eq!(masks(&updates(&v1, &id(player)), profile), [1 << 1]);
        all.extend(sent(engine, to, v1));
    }
    all
}

/// Player 0 boards APC 0 and takes its wheel, 1 boards APC 1, 2 stays on foot;
/// then 0 drives a little and gets out. What each step sent, in v1.0 form.
fn ride() -> (Engine<Vec<u8>>, Vec<Vec<OutboundMessage>>) {
    let mut engine = driver_engine(0);
    let profile = engine.wire_profile;
    let mut steps = Vec::new();
    for player in 0..3 {
        joining(&mut engine, player);
        let now = 700 + u32::from(player) * 10;
        let hello = empty_update(profile, 1, now);
        steps.push(reply(&mut engine, player, &hello, now.into()));
    }
    steps.push(board(&mut engine, 0, APC, 4, 760));
    steps.push(board(&mut engine, 1, OTHER, 3, 770));
    steps.push(board(&mut engine, 0, APC, 0, 780));
    let report = ground_driver_relay(profile, 0, 40, 3232);
    steps.push(reply(&mut engine, 0, &report, 850));
    let out = seat_wire(false, APC, 0, 0);
    steps.push(reply(&mut engine, 0, &out, 860));
    (engine, steps)
}

#[test]
fn only_the_client_of_who_is_aboard_is_told_and_told_again_when_it_leaves() {
    let (mut engine, steps) = ride();
    let mut told = Vec::new();
    for v1 in &steps {
        let sent = sent(&mut engine, dialect(None), v1.clone());
        told.push([0, 1, 2].map(|player| follows(&sent, player)));
        // Everyone gets what it got without the setting, the bystander to the bit.
        let plain: Vec<_> = v1
            .iter()
            .flat_map(|message| {
                let wire = protocol::decode_hex(&message.payload_hex);
                let sent = dialect(Some("0")).outbound(&wire).messages;
                sent.into_iter().map(|wire| (message.player_id, wire))
            })
            .collect();
        assert_eq!(rest(&sent), rest(&plain));
        let bystander = |sent: &[(u16, Vec<u8>)]| -> Vec<_> {
            sent.iter().filter(|(to, _)| *to == 2).cloned().collect()
        };
        assert_eq!(bystander(&sent), bystander(&plain));
    }
    let nobody: [Vec<(u16, u64)>; 3] = Default::default();
    let mut expected = vec![nobody; 8];
    expected[3][0] = vec![(0, 150)];
    expected[4][1] = vec![(1, 150)];
    // Neither the change to the wheel nor the drive says it again.
    expected[7][0] = vec![(0, 0)];
    assert_eq!(told, expected);
}

/// It follows the grant in the same reply, with a number of its own, and every
/// later update moves up.
#[test]
fn it_follows_the_seat_at_once_and_takes_its_own_number() {
    let (mut engine, steps) = ride();
    let mut numbers = Vec::new();
    for (step, v1) in steps.into_iter().enumerate() {
        let sent = sent(&mut engine, dialect(None), v1);
        let own: Vec<_> = sent.iter().filter(|(to, _)| *to == 0).collect();
        if step == 3 {
            assert_eq!(own.len(), 2, "the seat, then the interval");
            assert!(follow_of(&own[0].1).is_empty());
            assert_eq!(follow_of(&own[1].1), [(0, 150)]);
            // The same server time as the seat.
            assert_eq!(own[0].1[6..12], own[1].1[6..12]);
        }
        numbers.extend(
            own.iter()
                .filter_map(|(_, wire)| update_sequences(wire))
                .map(|(sequence, _)| sequence),
        );
    }
    let first = numbers[0];
    let run: Vec<_> = (first..).take(numbers.len()).collect();
    assert_eq!(numbers, run);
}

#[test]
fn switched_off_every_message_is_what_it_was() {
    let (mut engine, steps) = ride();
    for v1 in steps {
        let plain: Vec<_> = v1
            .iter()
            .flat_map(|message| {
                let wire = protocol::decode_hex(&message.payload_hex);
                let sent = dialect(Some("0")).outbound(&wire).messages;
                sent.into_iter().map(|wire| (message.player_id, wire))
            })
            .collect();
        assert_eq!(sent(&mut engine, dialect(Some("0")), v1), plain);
    }
    assert!(engine.v212_sequences.values().all(|map| map.is_identity()));
}

/// Bots at the wheel are what the interval is for. A server without them sends
/// what it sent before there was one, whatever the interval is set to.
#[test]
fn without_bots_in_vehicles_every_message_is_what_it_was() {
    let families = "emplacement,turret,ground";
    let all = |crews, follow| -> Vec<_> {
        let to = dialect_with_crews(families, crews, follow, None);
        let (mut engine, steps) = ride();
        let sent: Vec<_> = steps
            .into_iter()
            .map(|v1| sent(&mut engine, to, v1))
            .collect();
        assert!(sent.iter().any(|sent| !sent.is_empty()));
        sent
    };
    for crews in [None, Some(""), Some("turrets")] {
        for follow in [None, Some("150"), Some("300")] {
            assert_eq!(all(crews, follow), all(crews, Some("0")), "{crews:?}");
        }
    }
    for crews in ["escorts", "apcs"] {
        assert_ne!(all(Some(crews), None), all(Some(crews), Some("0")));
    }
}

#[test]
fn another_value_is_sent_as_it_is() {
    let (mut engine, steps) = ride();
    let mut told = Vec::new();
    for v1 in steps {
        let sent = sent(&mut engine, dialect(Some("65535")), v1);
        told.extend(follows(&sent, 0));
    }
    assert_eq!(told, [(0, 65535), (0, 0)]);
}

/// Field 2 named in the creation aid holds for everyone, and nothing else is
/// sent.
#[test]
fn the_creation_aid_wins() {
    let (mut engine, steps) = ride();
    let aid = dialect_with("ground", None, Some("f2=70"));
    let mut created = 0;
    for v1 in steps {
        for (player, wire) in sent(&mut engine, aid, v1) {
            assert!(follow_of(&wire).is_empty());
            for (vehicle, fields) in ground_rows(&wire) {
                if fields[3].is_some() {
                    assert_eq!(fields[2], Some(70), "{player} {vehicle}");
                    created += 1;
                }
            }
        }
    }
    assert_eq!(created, 3 * 16);
    // Another field of the aid changes nothing about it.
    let (mut engine, steps) = ride();
    let aid = dialect_with("ground", None, Some("f13=0"));
    let mut told = Vec::new();
    for v1 in steps {
        told.extend(follows(&sent(&mut engine, aid, v1), 0));
    }
    assert_eq!(told, [(0, 150), (0, 0)]);
}

fn seated_in(kind: u8, index: u8, seat: u8) -> CharacterState {
    CharacterState {
        state: 14,
        stance: 0,
        user_data: [kind, index, seat],
    }
}

/// The update that puts `player` in `state`.
fn state(engine: &Engine<Vec<u8>>, sequence: u32, player: u16, state: CharacterState) -> Vec<u8> {
    ground_seats::transition(sequence, 5, player, state, None, None, engine.wire_profile).unwrap()
}

/// Every way out ends in one of these updates of the player's own Character.
#[test]
fn each_way_of_leaving_ends_it() {
    type Leave = Box<dyn Fn(&Engine<Vec<u8>>) -> Vec<u8>>;
    let to_state =
        |to: CharacterState| -> Leave { Box::new(move |engine| state(engine, 9, 0, to)) };
    type Told = Vec<(u16, u64)>;
    let ways: Vec<(&str, Leave, Told)> = vec![
        ("out or thrown out", to_state(ON_FOOT), vec![(0, 0)]),
        (
            "dead",
            Box::new(|engine| {
                let actor = engine.peers.get(&id(0)).unwrap();
                let damage = actor.last_damage;
                engine
                    .character_damage_update(9, 5, 0, damage, true)
                    .encode_with_profile(engine.wire_profile)
                    .unwrap()
            }),
            vec![(0, 0)],
        ),
        (
            "another vehicle",
            to_state(seated_in(1, 1, 3)),
            vec![(0, 0), (1, 150)],
        ),
        ("a helicopter", to_state(seated_in(2, 0, 3)), vec![(0, 0)]),
        ("a bunker", to_state(seated_in(13, 0, 3)), vec![(0, 0)]),
        // Still aboard: another seat, or somebody else getting out.
        ("another seat", to_state(seated_in(1, 0, 0)), vec![]),
        (
            "somebody else",
            Box::new(move |engine| state(engine, 9, 1, ON_FOOT)),
            vec![],
        ),
    ];
    for (way, leave, expected) in ways {
        let mut engine = driver_engine(0);
        let to = dialect_with("ground,helo,emplacement", None, None);
        on_foot(&mut engine, to);
        let seat = state(&engine, 8, 0, seated_in(1, 0, 4));
        assert_eq!(
            follows(&tell(&mut engine, to, 0, &seat), 0),
            [(0, 150)],
            "{way}"
        );
        let wire = leave(&engine);
        let told = tell(&mut engine, to, 0, &wire);
        assert_eq!(follows(&told, 0), expected, "{way}");
    }
}

#[test]
fn a_destroyed_vehicle_ends_it_with_the_death_of_who_was_aboard() {
    let mut engine = destructible_driver_engine();
    let to = dialect(None);
    let list = engine.current_ground_batch(0, 2, 5).unwrap();
    tell(&mut engine, to, 0, &list);
    let v1 = board(&mut engine, 0, APC, 0, 20);
    assert_eq!(follows(&sent(&mut engine, to, v1), 0), [(0, 150)]);
    let wreck = destroy_apc(&mut engine, 30);
    engine.broadcast_ground_packet(wreck);
    assert!(!engine.active.as_ref().unwrap().life.is_alive());
    let v1 = engine.drain_shared(Vec::new(), 1).unwrap();
    assert_eq!(follows(&sent(&mut engine, to, v1), 0), [(0, 0)]);
}

/// A client asks again for an update it missed. Whichever part was lost, it
/// gets the whole update again to the bit, and nothing else changes by it.
#[test]
fn a_lost_or_repeated_update_comes_again_unchanged() {
    let (mut engine, steps) = ride();
    let to = dialect(None);
    let profile = engine.wire_profile;
    let mut grant = Vec::new();
    for (step, v1) in steps.into_iter().enumerate() {
        let sent = sent(&mut engine, to, v1);
        if step == 3 {
            grant = sent.into_iter().filter(|(to, _)| *to == 0).collect();
        }
    }
    assert_eq!(follows(&grant, 0), [(0, 150)]);
    // It got out meanwhile. It asks for the numbers it knows.
    let map = engine.v212_sequences[&id(0)].clone();
    for (_, lost) in &grant {
        let named = update_sequences(lost).unwrap().0;
        let mut ask = empty_update(profile, 90 + named, 900);
        crate::protocol_v212::live::set_update_nak(&mut ask, map.inbound(named));
        let v1 = reply(&mut engine, 0, &ask, 900 + u64::from(named));
        let again: Vec<_> = sent(&mut engine, to, v1)
            .into_iter()
            .filter(|(to, _)| *to == 0)
            .collect();
        assert_eq!(again, grant);
    }
    // The next boarding is told as usual.
    let v1 = board(&mut engine, 0, APC, 4, 1000);
    assert_eq!(follows(&sent(&mut engine, to, v1), 0), [(0, 150)]);
}

/// A seat can be known before the vehicle: a client that joins again, or whose
/// player starts its life aboard. The interval waits for the vehicle, and a
/// vehicle sent anew gets it anew.
#[test]
fn it_waits_for_the_vehicle_and_follows_each_creation_of_it() {
    let mut engine = driver_engine(0);
    let to = dialect(None);
    let seat = state(&engine, 2, 0, seated_in(1, 0, 4));
    assert!(follows(&tell(&mut engine, to, 0, &seat), 0).is_empty());
    for sequence in [3, 4] {
        let list = engine.current_ground_batch(0, sequence, 5).unwrap();
        let sent = tell(&mut engine, to, 0, &list);
        assert_eq!(follows(&sent, 0), [(0, 150)]);
        assert!(!follow_of(&sent.last().unwrap().1).is_empty(), "comes last");
    }
    // On foot, a new vehicle needs nothing.
    let mut engine = driver_engine(0);
    on_foot(&mut engine, to);
    let list = engine.current_ground_batch(0, 9, 5).unwrap();
    assert!(follows(&tell(&mut engine, to, 0, &list), 0).is_empty());
}

#[test]
fn who_joins_again_starts_afresh() {
    let mut engine = driver_engine(0);
    let to = dialect(None);
    on_foot(&mut engine, to);
    let v1 = board(&mut engine, 0, APC, 4, 760);
    assert_eq!(follows(&sent(&mut engine, to, v1), 0), [(0, 150)]);
    let release = Request::Release {
        v: BRIDGE_VERSION,
        request_id: "synthetic-release".into(),
        reservation_id: id(0),
    };
    let response = engine.handle(release, Duration::from_millis(770), 1);
    assert!(response.ok, "{:?}", response.error);
    // Its next client is sent low numbers again: its seat, then the vehicles.
    let seat = state(&engine, 2, 0, seated_in(1, 0, 4));
    assert!(follows(&tell(&mut engine, to, 0, &seat), 0).is_empty());
    let list = engine.current_ground_batch(0, 3, 5).unwrap();
    assert_eq!(follows(&tell(&mut engine, to, 0, &list), 0), [(0, 150)]);
}

/// Horizon refuses a reply past its bounds. In a full one the interval waits for
/// the client's next update in a reply with room, and is then sent once.
#[test]
fn it_waits_when_the_reply_is_full() {
    let mut engine = driver_engine(0);
    let to = dialect(None);
    on_foot(&mut engine, to);
    let limit = engine.shared_reply_limits().messages;
    let mut full = vec![message(0, &state(&engine, 8, 0, seated_in(1, 0, 4)))];
    full.extend(others(&engine, limit - 1));
    assert_eq!(full.len(), limit);
    let reply = sent(&mut engine, to, full.clone());
    assert_eq!(reply.len(), limit);
    assert!(follows(&reply, 0).is_empty());
    // An update that says nothing about seats or vehicles will do.
    let wire = state(&engine, 9, 1, ON_FOOT);
    assert_eq!(follows(&tell(&mut engine, to, 0, &wire), 0), [(0, 150)]);
    let wire = state(&engine, 10, 1, ON_FOOT);
    assert!(follows(&tell(&mut engine, to, 0, &wire), 0).is_empty());
    // One message fewer, and there is room at once.
    let mut engine = driver_engine(0);
    on_foot(&mut engine, to);
    full.pop();
    let reply = sent(&mut engine, to, full);
    assert_eq!(reply.len(), limit);
    assert_eq!(follows(&reply, 0), [(0, 150)]);
}

/// So does an update sent again. What it leaves out keeps its number: no other
/// update gets that one, and asking for it brings both again.
#[test]
fn a_repeat_leaves_it_out_when_the_reply_is_full() {
    let mut engine = driver_engine(0);
    let to = dialect(None);
    on_foot(&mut engine, to);
    let limit = engine.shared_reply_limits().messages;
    let seat = state(&engine, 8, 0, seated_in(1, 0, 4));
    let grant = tell(&mut engine, to, 0, &seat);
    assert_eq!(follows(&grant, 0), [(0, 150)]);
    let mut full = vec![message(0, &seat)];
    full.extend(others(&engine, limit - 1));
    let reply = sent(&mut engine, to, full.clone());
    assert_eq!(reply.len(), limit);
    let own: Vec<_> = reply.into_iter().filter(|(to, _)| *to == 0).collect();
    assert_eq!(own, grant[..1], "the seat alone, as it was");

    // The next update leaves that number free, and says nothing about it.
    let left_out = update_sequences(&grant[1].1).unwrap().0;
    let next = state(&engine, 9, 1, ON_FOOT);
    let next = tell(&mut engine, to, 0, &next);
    assert_eq!(next.len(), 1);
    assert_eq!(update_sequences(&next[0].1).unwrap().0, left_out + 1);
    // Whoever misses it asks for it by that number.
    assert_eq!(engine.v212_sequences[&id(0)].inbound(left_out), 8);
    assert_eq!(tell(&mut engine, to, 0, &seat), grant);
    // With room for one more, a repeat is whole.
    full.pop();
    let reply = sent(&mut engine, to, full);
    assert_eq!(reply.len(), limit);
    assert_eq!(follows(&reply, 0), [(0, 150)]);
}

/// What found no room in an earlier reply goes out ahead of it.
#[test]
fn room_counts_what_waits_from_an_earlier_reply() {
    let to = dialect(None);
    // The seat and what follows it are two more.
    for (room, told) in [(1, &[][..]), (2, &[(0, 150)][..])] {
        let mut engine = driver_engine(0);
        on_foot(&mut engine, to);
        let limit = engine.shared_reply_limits().messages;
        let mut earlier = Response::success("synthetic".into());
        earlier.messages = others(&engine, 2 * limit - room);
        engine.bound_v212_reply(&mut earlier, true, 1);
        assert_eq!(engine.v212_surplus.size().0, limit - room);
        let seat = state(&engine, 8, 0, seated_in(1, 0, 4));
        assert_eq!(follows(&tell(&mut engine, to, 0, &seat), 0), told);
    }
}

/// The rest of a reply can grow on its way to 2.12: here a joiner's vehicles,
/// whose Turrets go out ahead in an update of their own.
#[test]
fn room_counts_what_the_rest_of_the_reply_becomes() {
    let mut engine = driver_engine(0);
    let to = dialect_with("ground,turret", None, None);
    on_foot(&mut engine, to);
    let limit = engine.shared_reply_limits().messages;
    let seat = message(0, &state(&engine, 8, 0, seated_in(1, 0, 4)));
    let list = engine.current_ground_batch(0, 200, 5).unwrap();
    let mut reply = vec![seat];
    reply.extend(others(&engine, limit - 3));
    reply.push(message(1, &list));
    let reply = sent(&mut engine, to, reply);
    assert_eq!(reply.len(), limit);
    assert!(follows(&reply, 0).is_empty());
}

/// The other bound of a reply is its payload bytes, a repeat's too.
#[test]
fn it_waits_when_the_reply_has_no_bytes_left() {
    let mut engine = driver_engine(0);
    let to = dialect(None);
    on_foot(&mut engine, to);
    let limits = engine.shared_reply_limits();
    let seat = state(&engine, 8, 0, seated_in(1, 0, 4));
    let size = |wire: &[u8]| -> usize { to.outbound(wire).messages.iter().map(Vec::len).sum() };
    let mut full = vec![message(0, &seat)];
    let mut bytes = size(&seat);
    let fillers = [
        engine.current_ground_batch(0, 200, 5).unwrap(),
        state(&engine, 201, 1, ON_FOOT),
    ];
    for wire in fillers {
        while bytes + size(&wire) <= limits.payload_bytes {
            full.push(message(1, &wire));
            bytes += size(&wire);
        }
    }
    assert!(full.len() + 1 < limits.messages);
    for repeat in [false, true] {
        let reply = sent(&mut engine, to, full.clone());
        let carried: usize = reply.iter().map(|(_, wire)| wire.len()).sum();
        assert_eq!(carried, bytes, "{repeat}");
        assert!(carried <= limits.payload_bytes);
        assert!(follows(&reply, 0).is_empty());
        if !repeat {
            // Told now, so that the next one is a repeat of what it was told.
            engine.v212_followers.clear();
            engine.v212_sequences.clear();
            let list = engine.current_ground_batch(0, 7, 5).unwrap();
            tell(&mut engine, to, 0, &list);
            assert_eq!(follows(&tell(&mut engine, to, 0, &seat), 0), [(0, 150)]);
        }
    }
}

/// As vehicles are normally served: the Turrets a list creates go ahead of it,
/// and the interval comes behind both.
#[test]
fn it_comes_behind_the_turrets_and_their_vehicles() {
    let mut engine = driver_engine(0);
    let to = dialect_with("ground,turret", None, None);
    let seat = state(&engine, 2, 0, seated_in(1, 0, 4));
    assert!(follows(&tell(&mut engine, to, 0, &seat), 0).is_empty());
    let list = engine.current_ground_batch(0, 3, 5).unwrap();
    let created = tell(&mut engine, to, 0, &list);
    let mask = |wire: &[u8]| u32::from_be_bytes([0, wire[12], wire[13], wire[14]]) >> 1;
    let masks: Vec<_> = created.iter().map(|(_, wire)| mask(wire)).collect();
    assert_eq!(masks, [1 << 21, 1 << 1, 1 << 1]);
    assert_eq!(follow_of(&created[2].1), [(0, 150)]);
    let numbers = |sent: &[(u16, Vec<u8>)]| -> Vec<_> {
        let numbers = sent.iter().map(|(_, wire)| update_sequences(wire));
        numbers.map(|numbers| numbers.unwrap().0).collect()
    };
    assert_eq!(numbers(&created), [3, 4, 5]);
    let next = state(&engine, 4, 1, ON_FOOT);
    assert_eq!(numbers(&tell(&mut engine, to, 0, &next)), [6]);
    // Whichever of the three it asks for, all come again.
    for number in 3..6 {
        assert_eq!(engine.v212_sequences[&id(0)].inbound(number), 3);
    }
    assert_eq!(tell(&mut engine, to, 0, &list), created);
}

/// A delivery lets everyone out: the engine's own update of that ends it.
#[test]
fn a_delivery_that_throws_the_player_out_ends_it() {
    use crate::spawn_progression::tests::dynamic_bodies::acquisition_gameplay_tests::delivery;
    let mut engine = delivery::delivery_fixture();
    let to = dialect_with("ground,turret", None, None);
    let reservation = &engine.active.as_ref().unwrap().reservation;
    let (reservation, player) = (reservation.id.clone(), reservation.player);
    let tell = |engine: &mut Engine<Vec<u8>>, wire: &[u8]| {
        let mut message = message(player, wire);
        message.reservation_id = reservation.clone();
        sent(engine, to, vec![message])
    };
    let list = engine.current_ground_batch(0, 2, 5).unwrap();
    tell(&mut engine, &list);
    let seat = state(&engine, 3, player, seated_in(1, 4, 0));
    let told = tell(&mut engine, &seat);
    assert_eq!(follows(&told, player), [(4, 150)]);
    engine.active.as_mut().unwrap().outbound_sequence = 3;
    delivery::position(&mut engine, 1000., 1040.);
    engine
        .tick_acquisition_objectives(Duration::from_millis(3300), 3)
        .unwrap();
    assert!(engine.active.as_ref().unwrap().ground_seat.is_none());
    let v1 = engine.drain_shared(Vec::new(), 3).unwrap();
    assert_eq!(follows(&sent(&mut engine, to, v1), player), [(4, 0)]);
}

/// An interval that cannot be written is noted, and not taken as sent.
#[test]
fn one_that_cannot_be_written_is_noted_and_still_owed() {
    let mut engine = driver_engine(0);
    let to = dialect(None);
    on_foot(&mut engine, to);
    let limit = engine.shared_reply_limits().messages;
    // Owed since a full reply.
    let mut full = vec![message(0, &state(&engine, 8, 0, seated_in(1, 0, 4)))];
    full.extend(others(&engine, limit - 1));
    assert!(follows(&sent(&mut engine, to, full), 0).is_empty());
    // An update cut off behind its numbers has no time to send it with.
    let cut = state(&engine, 9, 1, ON_FOOT)[..10].to_vec();
    assert!(follows(&tell(&mut engine, to, 0, &cut), 0).is_empty());
    let notes = crate::bot_seats::tests::records(&engine, "v212_transcode_note");
    let noted = |note: &Value| note["reason"] == "v212_vehicle_follow_not_encoded";
    assert_eq!(notes.iter().filter(|note| noted(note)).count(), 1);
    let wire = state(&engine, 10, 1, ON_FOOT);
    assert_eq!(follows(&tell(&mut engine, to, 0, &wire), 0), [(0, 150)]);
}

/// With ground vehicles held back until the client enters
/// (`MAG_GAMEPLAY_V212_DEFER_TYPES`), the interval waits behind them.
#[test]
fn it_waits_with_vehicles_that_are_held_back() {
    use crate::protocol_v212::hold::{Hold, Holds};
    let mut engine = driver_engine(0);
    let config = dialect(None).config().with_defer_types(Some("ground"));
    let to = Dialect::new(OptIn::from_value(Some("1")).unwrap(), config.unwrap());
    engine.v212_holds = Some(Holds::new(Hold::Off));
    let list = engine.current_ground_batch(0, 2, 5).unwrap();
    assert!(tell(&mut engine, to, 0, &list).is_empty());
    let seat = state(&engine, 3, 0, seated_in(1, 0, 4));
    assert_eq!(tell(&mut engine, to, 0, &seat).len(), 1, "the seat alone");
    engine.v212_holds.as_mut().unwrap().entered(&id(0));
    let held = sent(&mut engine, to, Vec::new());
    let rows: Vec<_> = held
        .iter()
        .map(|(_, wire)| ground_rows(wire).len())
        .collect();
    assert_eq!(rows, [16, 1]);
    assert_eq!(follows(&held, 0), [(0, 150)]);
}

/// Helicopters keep the client's own interval, for who is aboard too.
#[test]
fn helicopters_are_left_alone() {
    let helo = crate::domination_helo::HeloCreation {
        base: replication::DefensiveEmplacementCreation {
            sequence: 8,
            timestamp_ms: 5,
            object_index: 0,
            owner_index: 0x105,
            vehicle_type_token: 12345,
            faction: 1,
            modifier: 0,
            state: replication::VehicleState::Operational,
            turret_owners: [u16::MAX; 2],
            damage: replication::VehicleDamage {
                last_location_and_type: 0,
                health_quarter_points: 800,
                conditions: 0,
                last_attacker: u32::MAX,
                last_source_object: u32::MAX,
                last_user_data: 0,
            },
            team: 0,
            spawn_point_index: 0,
        },
        flight_state: crate::domination_helo::FlightState::Inbound,
        path_elapsed: 17,
    };
    let mut engine = driver_engine(0);
    let v1 = helo.encode(engine.wire_profile).unwrap();
    let seat = state(&engine, 9, 0, seated_in(2, 0, 3));
    for wire in [&v1, &seat] {
        let [on, off] = [None, Some("0")].map(|follow| {
            let to = dialect_with("ground,helo", follow, None);
            tell(&mut engine, to, 0, wire)
        });
        assert_eq!(on.len(), 1);
        assert_eq!(on, off);
    }
}
