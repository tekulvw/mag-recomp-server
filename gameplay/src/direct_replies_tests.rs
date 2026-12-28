//! SYNTHETIC crowds: invented players and bots, no game files. Up to 32
//! connected players and many deaths in one tick.
use super::*;
use crate::acquisition_character_effects::{Request as Effect, Target};
use crate::bot_teammate_healing_tests::{records, world as bot_world};
use std::collections::BTreeMap;

/// One recipient's payloads, in the order sent.
pub(crate) type Inbox = BTreeMap<String, Vec<String>>;

/// Bots' first index: every index below belongs to a human.
const FIRST_BOT: u16 = 64;
const NOW: Duration = Duration::from_secs(1);

/// Adds living, ready copies of an admitted player until `humans` are in.
pub(crate) fn add_humans(engine: &mut Engine<Vec<u8>>, humans: usize) {
    engine.maximum_players = 64;
    let mut free = 0..64;
    while engine.active.iter().count() + engine.peers.len() < humans {
        let taken: Vec<_> = engine
            .active
            .iter()
            .chain(engine.peers.values())
            .map(|a| a.reservation.player)
            .collect();
        let player = free.find(|player| !taken.contains(player)).unwrap();
        let template = engine
            .active
            .take()
            .or_else(|| engine.peers.pop_first().map(|(_, actor)| actor))
            .unwrap();
        let prepared = admission::PreparedAdmission {
            candidate: Reservation {
                id: format!("synthetic-crowd-{player:04}"),
                world: template.reservation.world,
                player,
                account: u32::from(player) + 100,
                session_key: format!("synthetic-session-{player}"),
                access_key: format!("synthetic-access-{player}"),
                character: template.reservation.character.clone(),
            },
            modifiers: template.modifiers,
            squad_catalog: template.squad_catalog.as_ref().clone(),
            shared_spawn: template.squad_spawn,
            round_number: engine.round_number,
        };
        engine.install_reserved(prepared, Duration::ZERO);
        let mut extra = engine.active.take().unwrap();
        crate::spawn_progression::ready(&mut extra);
        extra.life = template.life;
        extra.owner_fields = template.owner_fields.clone();
        extra.current_inventory_handle = template.current_inventory_handle;
        extra.spawned_loadout = template.spawned_loadout.clone();
        engine.peers.insert(extra.reservation.id.clone(), extra);
        engine
            .peers
            .insert(template.reservation.id.clone(), template);
    }
}

/// `humans` players and bots from [`FIRST_BOT`] on, all alive and armed.
pub(crate) fn crowd(humans: usize, bots: u16) -> Engine<Vec<u8>> {
    use crate::human_kill_reward_tests::{enable_incoming_base, fixture};
    let mut engine = enable_incoming_base(fixture(), 1.);
    add_humans(&mut engine, humans);
    let kit = people(&engine).next().unwrap().spawned_loadout.clone();
    let (template, medic) = bot_world(&[]);
    for index in FIRST_BOT..FIRST_BOT + bots {
        let mut bot = template.bot_registry.bots[&medic].clone();
        bot.target.object_index = index;
        bot.target.loadout = kit.clone().unwrap();
        engine.bot_registry.bots.insert(index, bot);
    }
    engine
}
pub(crate) fn people(engine: &Engine<Vec<u8>>) -> impl Iterator<Item = &Active> {
    engine.active.iter().chain(engine.peers.values())
}
fn person<'a>(engine: &'a Engine<Vec<u8>>, id: &str) -> &'a Active {
    people(engine).find(|a| a.reservation.id == id).unwrap()
}
fn waiting(engine: &Engine<Vec<u8>>) -> usize {
    people(engine).map(|a| a.pending_direct.len()).sum()
}
/// Player 0's blast kills all `victims` (character indices) in one callback,
/// as a rocket tick does. Returns the tick's direct messages.
fn blast(engine: &mut Engine<Vec<u8>>, victims: &[u16]) -> Vec<OutboundMessage> {
    let world = people(engine).next().unwrap().reservation.world;
    let effects: Vec<_> = victims
        .iter()
        .map(|&index| {
            let generation = people(engine)
                .find(|a| a.reservation.player == index)
                .map(|a| a.life.damage_health().unwrap().0)
                .unwrap_or_else(|| {
                    let bot = &engine.bot_registry.bots[&index];
                    bot.target.runtime.unwrap().generation
                });
            (
                Target {
                    character_id: 0x0380_0000 | u32::from(index),
                    generation,
                    world,
                },
                Effect::HospitalRocketExplosion {
                    raw_hp: 1000.,
                    from_direction: [1., 0., 0.],
                    attacker: 0x0380_0000,
                    projectile_id: 0x1380_0000,
                },
            )
        })
        .collect();
    let mut native = engine.owned_acquisition_characters();
    let candidate = engine
        .prepare_acquisition_character_effects(&effects, &native, NOW)
        .unwrap();
    engine
        .install_acquisition_character_effects(candidate, &mut native)
        .unwrap()
}
pub(crate) fn sort(messages: &[OutboundMessage]) -> Inbox {
    let mut inbox = Inbox::new();
    for m in messages {
        inbox
            .entry(m.reservation_id.clone())
            .or_default()
            .push(m.payload_hex.clone());
    }
    inbox
}
/// The direct messages of `sent`: the scoreboard rows.
fn rows(sent: &Inbox) -> Inbox {
    sent.iter()
        .map(|(id, all)| {
            let rows = all.iter().filter(|wire| wire.starts_with("0204"));
            (id.clone(), rows.cloned().collect())
        })
        .collect()
}
pub(crate) fn within_horizon(engine: &Engine<Vec<u8>>, reply: &[OutboundMessage]) {
    let budget = if engine.per_recipient_reply_budget {
        reply_budget::PER_RECIPIENT
    } else {
        reply_budget::Budget::legacy(engine.maximum_players)
    };
    let bytes: usize = reply.iter().map(|m| m.payload_hex.len() / 2).sum();
    assert!(reply.len() <= budget.messages && bytes <= budget.payload_bytes);
}
/// Drains like world ticks do until nobody waits; returns what was sent and
/// the number of replies it took.
fn deliver(engine: &mut Engine<Vec<u8>>, direct: Vec<OutboundMessage>) -> (Inbox, usize) {
    let mut reply = engine.drain_shared(direct, 1).unwrap();
    let (mut sent, mut replies) = (Vec::new(), 1);
    loop {
        within_horizon(engine, &reply);
        sent.extend(reply);
        if waiting(engine) == 0 {
            return (sort(&sent), replies);
        }
        reply = engine.drain_shared(Vec::new(), 1).unwrap();
        replies += 1;
        assert!(replies < 1000, "waiting messages do not drain");
    }
}

#[test]
fn deaths_that_fit_one_reply_go_out_at_once_as_before() {
    let mut engine = crowd(32, 4);
    let direct = blast(&mut engine, &[64, 65, 66, 67]);
    assert_eq!(direct.len(), 128);
    let expected: Vec<_> = direct.iter().map(|m| m.payload_hex.clone()).collect();
    let reply = engine.drain_shared(direct, 1).unwrap();
    let first: Vec<_> = reply[..128].iter().map(|m| m.payload_hex.clone()).collect();
    assert_eq!(first, expected);
    assert_eq!(waiting(&engine), 0);
    assert!(records(&engine, "direct_replies_deferred").is_empty());
}

#[test]
fn any_number_of_simultaneous_deaths_reaches_all_32_players_once_and_in_order() {
    // (human victims, bot victims, rows per player)
    for (humans, bots, expected) in [(3, 0, 6), (0, 5, 5), (20, 0, 40), (31, 69, 131)] {
        for per_recipient in [false, true] {
            let mut engine = crowd(32, bots);
            engine.per_recipient_reply_budget = per_recipient;
            let victims: Vec<_> = (1..=humans).chain(FIRST_BOT..FIRST_BOT + bots).collect();
            let direct = blast(&mut engine, &victims);
            assert_eq!(direct.len(), expected * 32, "{humans} + {bots}");
            assert!(engine.reply_budget(&direct).is_err());
            let owed = sort(&direct);
            let (sent, replies) = deliver(&mut engine, direct);
            assert_eq!(rows(&sent), owed, "{humans} + {bots}, {per_recipient}");
            // 16 a reply for each player, or its 32nd part of 128 messages.
            let per_reply = if per_recipient { 16 } else { 4 };
            assert_eq!(replies, expected.div_ceil(per_reply));
            // Applied once, however long the delivery took.
            for player in people(&engine) {
                let index = player.reservation.player;
                let died = i32::from((1..=humans).contains(&index));
                let deaths = player.reward_statistics.get(&12).copied().unwrap_or(0);
                assert_eq!(deaths, died, "player {index}");
            }
            assert_eq!(records(&engine, "direct_replies_deferred").len(), 1);
            assert!(records(&engine, "direct_replies_full").is_empty());
            assert!(people(&engine).all(|a| !a.replication_backlogged));
        }
    }
}

#[test]
fn newer_messages_frames_and_notices_stay_behind_the_waiting_ones() {
    let mut engine = crowd(32, 9);
    let first = blast(&mut engine, &(64..72).collect::<Vec<_>>());
    let mut owed = sort(&first);
    assert!(people(&engine).all(|a| !a.pending_shared.is_empty()));
    let mut sent = engine.drain_shared(first, 1).unwrap();
    assert!(waiting(&engine) > 0);
    // One more death fits a reply by itself, but not ahead of the others.
    let second = blast(&mut engine, &[72]);
    for (id, wires) in sort(&second) {
        owed.get_mut(&id).unwrap().extend(wires);
    }
    let shared = |engine: &Engine<Vec<u8>>| -> usize {
        people(engine).map(|a| a.pending_shared.len()).sum()
    };
    sent.extend(engine.drain_shared(second, 1).unwrap());
    while shared(&engine) > 0 || people(&engine).any(|a| !a.pending_notifications.is_empty()) {
        let before = sent.len();
        sent.extend(engine.drain_shared(Vec::new(), 1).unwrap());
        assert!(sent.len() > before);
    }
    for (id, wires) in sort(&sent) {
        assert_eq!(wires[..9], owed[&id][..], "{id}: the nine rows come first");
        // Reliable updates keep consecutive sequences.
        let sequences: Vec<_> = wires
            .iter()
            .filter(|wire| wire.starts_with("0008"))
            .map(|wire| {
                let wire = protocol::decode_hex(wire);
                replication::ObjectUpdate::decode_with_profile(&wire, engine.wire_profile)
                    .unwrap()
                    .header
                    .sequence
            })
            .collect();
        assert!(!sequences.is_empty());
        assert!(sequences.windows(2).all(|pair| pair[1] == pair[0] + 1));
    }
}

#[test]
fn a_player_who_leaves_takes_its_waiting_messages_and_a_newcomer_gets_none() {
    let mut engine = crowd(32, 20);
    let direct = blast(&mut engine, &(64..84).collect::<Vec<_>>());
    let mut owed = sort(&direct);
    let mut sent = engine.drain_shared(direct, 1).unwrap();
    let leaver = "synthetic-crowd-0009";
    let slot = person(&engine, leaver).reservation.player;
    assert!(!person(&engine, leaver).pending_direct.is_empty());
    let reply = engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "synthetic-leave".into(),
            reservation_id: leaver.into(),
        },
        NOW,
        1,
    );
    assert!(reply.ok, "{:?}", reply.error);
    sent.extend(reply.messages);
    // The next player takes the same slot while the others still wait.
    assert!(waiting(&engine) > 0);
    let before: Vec<_> = people(&engine).map(|a| a.reservation.id.clone()).collect();
    add_humans(&mut engine, 32);
    let newcomer = people(&engine)
        .map(|a| a.reservation.id.clone())
        .find(|id| !before.contains(id))
        .unwrap();
    assert_eq!(person(&engine, &newcomer).reservation.player, slot);
    assert_eq!(person(&engine, &newcomer).pending_direct.len(), 0);
    let (rest, _) = deliver(&mut engine, Vec::new());
    let mut all = rows(&sort(&sent));
    let gone = all.remove(leaver).unwrap();
    assert!(gone.len() < 20 && owed.remove(leaver).unwrap().starts_with(&gone));
    // Its reservation ID is new in play; here the crowd reuses the name.
    assert!(rows(&rest).remove(&newcomer).is_none_or(|r| r.is_empty()));
    for (id, wires) in rows(&rest) {
        if id != newcomer {
            all.get_mut(&id).unwrap().extend(wires);
        }
    }
    assert_eq!(all, owed);
}

#[test]
fn a_full_waiting_queue_releases_only_that_player_and_says_so() {
    let mut engine = crowd(32, 0);
    let slow = "synthetic-crowd-0005";
    let row = |id: &str| {
        let actor = person(&engine, id);
        reward_row(actor)
    };
    let (extra, other) = (row(slow), row("synthetic-crowd-0006"));
    let actor = engine.peers.get_mut(slow).unwrap();
    actor.pending_direct = vec![vec![2, 4]; MAX_WAITING].into();
    let now = engine.admit_direct(vec![extra, other], 1).unwrap();
    assert_eq!(now.len(), 1);
    assert!(person(&engine, slow).replication_backlogged);
    assert_eq!(person(&engine, slow).pending_direct.len(), MAX_WAITING);
    let full = records(&engine, "direct_replies_full");
    assert_eq!(full.len(), 1);
    assert_eq!(full[0]["reservation_ids"], json!([slow]));
    engine.enable_world_ticks();
    let reply = engine.tick_world(NOW, 1, "synthetic-tick".into());
    assert!(reply.ok, "{:?}", reply.error);
    assert_eq!(people(&engine).count(), 31);
    let released = records(&engine, "replication_backlog_released");
    assert_eq!(released[0]["pending_direct"], MAX_WAITING);
}
fn reward_row(actor: &Active) -> OutboundMessage {
    OutboundMessage {
        reservation_id: actor.reservation.id.clone(),
        world_id: actor.reservation.world,
        player_id: actor.reservation.player,
        plugin_id: 1,
        payload_hex: "0204".into(),
    }
}

#[test]
fn one_large_message_still_leaves_a_waiting_queue() {
    let mut engine = crowd(2, 0);
    engine.per_recipient_reply_budget = true;
    let id = engine.active.as_ref().or(engine.peers.values().next());
    let mut large = reward_row(id.unwrap());
    // Larger than one player's allowance, but not than a reply.
    large.payload_hex = "02".repeat(20_000);
    let direct = vec![large.clone(), large.clone()];
    let (sent, replies) = deliver(&mut engine, direct);
    assert_eq!(replies, 2);
    assert_eq!(sent[&large.reservation_id].len(), 2);
    large.payload_hex = "02".repeat(24_001);
    assert_eq!(
        engine.drain_shared(vec![large], 1).unwrap_err(),
        "shared_reply_budget_exceeded"
    );
}

/// `id` sends `wire` through the bridge, as Horizon passes it on.
fn send(engine: &mut Engine<Vec<u8>>, id: &str, wire: &[u8], now: Duration) -> Response {
    let actor = person(engine, id);
    let (world_id, player_id) = (actor.reservation.world, actor.reservation.player);
    let reply = engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: "synthetic-event".into(),
            reservation_id: id.into(),
            world_id,
            player_id,
            transport: Transport::Udp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(wire),
        },
        now,
        1,
    );
    assert!(reply.ok, "{:?}", reply.error);
    reply
}
fn time_request(engine: &Engine<Vec<u8>>) -> Vec<u8> {
    let mut wire = engine
        .wire_profile
        .wire_message_type(0x000a)
        .to_be_bytes()
        .to_vec();
    wire.extend(77u32.to_be_bytes());
    wire
}
const PING: [u8; 6] = [0x02, 0x08, 0, 0, 0, 77];
/// An owner update that moves nothing and asks for `nak` again (0: nothing).
fn owner_update(engine: &Engine<Vec<u8>>, id: &str, nak: u32, now: Duration) -> Vec<u8> {
    replication::ObjectUpdate {
        header: replication::UpdateHeader {
            sequence: person(engine, id).latest_owner_sequence + 1,
            nak_sequence: nak,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: now.as_millis() as u32,
        },
        wire: &[],
    }
    .encode_empty_with_profile(engine.wire_profile)
    .unwrap()
}
#[test]
fn time_and_ping_answers_go_out_at_once_while_rows_wait() {
    for ticking in [false, true] {
        let mut engine = crowd(32, 30);
        engine.world_tick_enabled = ticking;
        let direct = blast(&mut engine, &(64..94).collect::<Vec<_>>());
        engine.drain_world_frame(direct, 1).unwrap();
        let id = "synthetic-crowd-0009";
        assert!(person(&engine, id).pending_direct.len() > 20);
        for (request, answer) in [
            (
                time_request(&engine),
                engine.wire_profile.wire_message_type(0x000b),
            ),
            (PING.to_vec(), 0x0209),
        ] {
            let reply = send(&mut engine, id, &request, NOW);
            let answer = protocol::encode_hex(&answer.to_be_bytes());
            assert_eq!(reply.messages[0].reservation_id, id);
            assert!(reply.messages[0].payload_hex.starts_with(&answer));
            let own: Vec<_> = reply
                .messages
                .iter()
                .filter(|m| m.reservation_id == id && !m.payload_hex.starts_with("0204"))
                .collect();
            assert_eq!(own.len(), 1, "nothing else goes ahead");
        }
        assert!(person(&engine, id).pending_direct.iter().all(|wire| {
            wire.starts_with(&[2, 4]) // rows only: no answer was queued
        }));
    }
}

#[test]
fn between_ticks_event_replies_never_carry_what_waits_for_a_frame() {
    for per_recipient in [false, true] {
        let mut engine = crowd(32, 30);
        engine.per_recipient_reply_budget = per_recipient;
        engine.enable_world_ticks();
        let direct = blast(&mut engine, &(64..84).collect::<Vec<_>>());
        let mut owed = sort(&direct);
        let mut frames = engine.drain_world_frame(direct, 1).unwrap();
        // Five players send events, among them a hit that makes new rows.
        let mut late = Vec::new();
        for (step, player) in [0, 2, 3, 4, 5].into_iter().enumerate() {
            let id = people(&engine)
                .find(|a| a.reservation.player == player)
                .map(|a| a.reservation.id.clone())
                .unwrap();
            let now = NOW + Duration::from_millis(step as u64);
            let wire = owner_update(&engine, &id, 0, now);
            let before = waiting(&engine);
            let reply = send(&mut engine, &id, &wire, now);
            within_horizon(&engine, &reply.messages);
            assert!(rows(&sort(&reply.messages)).values().all(Vec::is_empty));
            assert_eq!(waiting(&engine), before);
            // One more death, made by an event: its rows join the queue.
            let more = blast(&mut engine, &[84 + step as u16]);
            late.extend(more.clone());
            let reply = engine.drain_shared(more, 1).unwrap();
            within_horizon(&engine, &reply);
            assert!(rows(&sort(&reply)).values().all(Vec::is_empty));
        }
        for (id, wires) in sort(&late) {
            owed.get_mut(&id).unwrap().extend(wires);
        }
        let mut now = NOW;
        while waiting(&engine) > 0 {
            now += world_tick::WORLD_TICK_INTERVAL;
            let frame = engine.tick_world(now, 1, "synthetic-tick".into());
            assert!(frame.ok, "{:?}", frame.error);
            within_horizon(&engine, &frame.messages);
            frames.extend(frame.messages);
        }
        // The bots' own scoreboard rows may follow; the waiting ones come first.
        for (id, sent) in rows(&sort(&frames)) {
            assert_eq!(sent[..25], owed[&id][..], "{id}");
        }
    }
}

/// A grenade kill that `victim`'s next owner update applies.
fn queue_kill(engine: &mut Engine<Vec<u8>>, victim: &str, attacker: u16) {
    let actor = engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.id == victim)
        .unwrap();
    let damage = PendingDamage {
        target_character_id: 0x0380_0000 | u32::from(actor.reservation.player),
        target_reservation_id: Some(victim.into()),
        id: format!("synthetic-grenade-{victim}"),
        generation: actor.life.damage_health().unwrap().0,
        source: PendingDamageSource::Other,
        damage: damage::ResolvedDamage {
            amount_hp: 1000.,
            kind: damage::DamageKind::Explosive,
            kinetic_response: true,
            location: 3,
            attacker_id: 0x0380_0000 | u32::from(attacker),
            source_object_id: 0x1080_0001,
            user_data: 1,
        },
    };
    actor.grenade_damage.push_back(damage);
}

#[test]
fn deaths_that_overflow_the_victims_own_event_replies_reach_everyone_once_in_order() {
    // One death makes 41 direct messages; a small world's reply takes 32.
    let mut engine = crowd(40, 0);
    engine.maximum_players = 8;
    engine.enable_world_ticks();
    let mut now = NOW;
    for player in 10..16u16 {
        now += Duration::from_millis(5);
        let victim = people(&engine)
            .find(|a| a.reservation.player == player)
            .map(|a| a.reservation.id.clone())
            .unwrap();
        queue_kill(&mut engine, &victim, 0);
        let wire = owner_update(&engine, &victim, 0, now);
        let before = waiting(&engine);
        let reply = send(&mut engine, &victim, &wire, now);
        within_horizon(&engine, &reply.messages);
        assert!(waiting(&engine) >= before + 41);
        assert!(rows(&sort(&reply.messages)).values().all(Vec::is_empty));
    }
    let owed: BTreeMap<_, Vec<_>> = people(&engine)
        .map(|a| {
            let wires = a.pending_direct.iter().map(|w| protocol::encode_hex(w));
            (a.reservation.id.clone(), wires.collect())
        })
        .collect();
    let mut frames = Vec::new();
    while waiting(&engine) > 0 {
        now += world_tick::WORLD_TICK_INTERVAL;
        let frame = engine.tick_world(now, 1, "synthetic-tick".into());
        assert!(frame.ok, "{:?}", frame.error);
        within_horizon(&engine, &frame.messages);
        frames.extend(frame.messages);
    }
    let sent = sort(&frames);
    assert_eq!(owed.len(), 40);
    for (id, owed) in owed {
        assert!(owed.len() >= 6, "{id}");
        assert_eq!(sent[&id][..owed.len()], owed[..], "{id}");
    }
}

#[test]
fn waiting_updates_keep_their_sequences_before_frames_and_resends() {
    for hold in [None, Some("off"), Some("gamestate-then-enter")] {
        let mut engine = crowd(32, 9);
        engine.enable_world_ticks();
        let id = "synthetic-crowd-0009";
        // Three updates for one player, numbered and kept for resends when
        // they are made, like a seat, a respawn and a correction.
        let mut direct = blast(&mut engine, &(64..73).collect::<Vec<_>>());
        let profile = engine.wire_profile;
        let first = person(&engine, id).next_sequence().unwrap();
        for _ in 0..3 {
            let actor = engine.peers.get_mut(id).unwrap();
            let wire = replication::ObjectUpdate {
                header: replication::UpdateHeader {
                    sequence: actor.next_sequence().unwrap(),
                    nak_sequence: 0,
                    client_index: 0,
                    object_type_mask: 0,
                    timestamp_ms: 1000,
                },
                wire: &[],
            }
            .encode_empty_with_profile(profile)
            .unwrap();
            actor.remember(wire.clone()).unwrap();
            let mut message = reward_row(actor);
            message.payload_hex = protocol::encode_hex(&wire);
            direct.push(message);
        }
        let frame = engine.drain_world_frame(direct, 1).unwrap();
        assert!(person(&engine, id).pending_direct.len() >= 3);
        assert!(!person(&engine, id).pending_shared.is_empty());
        // The client asks for the first of them, which it cannot have yet.
        let nak = owner_update(&engine, id, first, NOW);
        let asked = send(&mut engine, id, &nak, NOW);
        assert!(!sort(&asked.messages).contains_key(id), "the resend waits");
        if let Some(mode) = hold {
            use crate::protocol_v212::{OptIn, hold::Holds, live};
            let config = live::LiveConfig::default()
                .with_hold(Some(mode), None)
                .unwrap();
            engine.v212_holds = Some(Holds::new(config.hold));
            engine.v212 = Some(live::Dialect::new(
                OptIn::from_value(Some("1")).unwrap(),
                config,
            ));
        }
        let mut sent = sort(&frame).remove(id).unwrap_or_default();
        let mut now = NOW;
        for step in 0..60 {
            now += world_tick::WORLD_TICK_INTERVAL;
            let frame = engine.tick_world(now, 1, "synthetic-tick".into());
            assert!(frame.ok, "{:?}", frame.error);
            if hold == Some("gamestate-then-enter") && step < 20 {
                assert!(frame.messages.is_empty(), "held until the client entered");
            }
            sent.extend(sort(&frame.messages).remove(id).unwrap_or_default());
            if step == 20
                && let Some(holds) = engine.v212_holds.as_mut()
            {
                holds.entered(id);
            }
        }
        let sequences: Vec<_> = sent
            .iter()
            .filter(|wire| wire.starts_with("0008"))
            .map(|wire| {
                crate::protocol_v212::live::update_sequences(&protocol::decode_hex(wire))
                    .expect("an update")
                    .0
            })
            .collect();
        // The three, the resend, then the frames.
        assert_eq!(sequences[..4], [first, first + 1, first + 2, first]);
        assert!(sequences.len() > 5, "{hold:?}: {sequences:?}");
        assert!(sequences[4..].iter().zip(first + 3..).all(|(a, b)| *a == b));
    }
}

#[test]
fn messages_for_nobody_are_dropped_with_a_record() {
    let mut engine = crowd(32, 5);
    let mut direct = blast(&mut engine, &[64, 65, 66, 67, 68]);
    let mut lost = direct[0].clone();
    lost.reservation_id = "synthetic-nobody".into();
    direct.push(lost);
    let (sent, _) = deliver(&mut engine, direct);
    assert!(!sent.contains_key("synthetic-nobody"));
    let dropped = records(&engine, "direct_replies_without_recipient");
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0]["reservation_ids"], json!(["synthetic-nobody"]));
}
