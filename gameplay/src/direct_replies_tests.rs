//! SYNTHETIC crowds: invented players and bots, no game files. Up to 32
//! connected players and many deaths in one tick.
use super::*;
use crate::acquisition_character_effects::{Request as Effect, Target};
use crate::bot_teammate_healing_tests::{records, world as bot_world};
use std::collections::BTreeMap;

/// One recipient's payloads, in the order sent.
type Inbox = BTreeMap<String, Vec<String>>;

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
fn crowd(humans: usize, bots: u16) -> Engine<Vec<u8>> {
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
fn people(engine: &Engine<Vec<u8>>) -> impl Iterator<Item = &Active> {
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
fn sort(messages: &[OutboundMessage]) -> Inbox {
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
fn within_horizon(engine: &Engine<Vec<u8>>, reply: &[OutboundMessage]) {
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
