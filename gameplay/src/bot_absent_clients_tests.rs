//! SYNTHETIC clients on their deploy screen while bots and players change seats
//! in a bunker. Each client is judged by the packets it reads, in order.
use super::*;
use crate::spawn_progression::tests::{from_deploy_screen, to_deploy_screen};
use crate::{
    bot_crews::tests::{board, join},
    bot_seats::tests::{arm, at, crewmate, fixture, life},
    replication::{BitReader, ObjectUpdate},
    seated_death::tests::decode,
};
use std::collections::BTreeMap;

const PLAYER: u16 = 0;
const WATCHER: u16 = 200;
const NOBODY: u16 = u16::MAX;

/// Who one client shows in which seat, and whose each gun is.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shown {
    /// State 14's user data (family, vehicle, seat), or None on foot or dead.
    pub(crate) seats: BTreeMap<u16, Option<[u8; 3]>>,
    pub(crate) guns: BTreeMap<u16, u16>,
}

impl Shown {
    /// Read one packet. Nobody is ever shown in a seat another is shown in.
    pub(crate) fn read(&mut self, wire: &[u8], profile: wire_profile::WireProfile) {
        if let Some((index, _, gunner)) = decode(wire, profile).and_then(|update| update.bunker) {
            self.guns.insert(index, gunner);
        }
        let Ok(update) = ObjectUpdate::decode_with_profile(wire, profile) else {
            return;
        };
        if update.header.object_type_mask & 0b1110 != 1 << 3 {
            return;
        }
        let mut bits = BitReader::with_profile(wire, profile);
        bits.position = profile.header_bits();
        assert_eq!(bits.read(1), Ok(1));
        let character = bits.read(16).unwrap() as u16;
        let active = bits.read(2).unwrap();
        match active {
            // Created: its owner and CharacterInfo come before its state.
            3 => {
                bits.position += 1 + 16;
                assert_eq!(bits.read(2), Ok(1));
                bits.position += profile.team_bits() + 16;
                let name = bits.read(16).unwrap() as usize;
                bits.position += 8 * name + 16 + 16 + 32 + 36 * 8;
            }
            2 => {
                self.seats.remove(&character);
                return;
            }
            _ => assert_eq!((active, bits.read(2)), (0, Ok(0))),
        }
        if bits.read(1) != Ok(1) {
            return;
        }
        let state = bits.read(8).unwrap() & 63;
        let data = std::array::from_fn(|_| bits.read(8).unwrap() as u8);
        let seat = (state == 14).then_some(data);
        if let Some(seat) = seat {
            let other = self
                .seats
                .iter()
                .find(|(id, s)| **id != character && **s == Some(seat));
            assert!(
                other.is_none(),
                "{character} in the seat of {other:?}: {self:?}"
            );
        }
        self.seats.insert(character, seat);
    }
}

fn actor(engine: &mut Engine<Vec<u8>>, player: u16) -> &mut Active {
    engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|actor| actor.reservation.player == player)
        .unwrap()
}

fn tick(engine: &mut Engine<Vec<u8>>, ms: u64) {
    engine.active.as_mut().unwrap().last_event = at(ms);
    engine.tick_bots(at(ms), 1).unwrap();
}

/// Make `player` the one whose messages the engine handles.
fn focus(engine: &mut Engine<Vec<u8>>, player: u16) {
    let id = actor(engine, player).reservation.id.clone();
    if let Some(next) = engine.peers.remove(&id) {
        let last = engine.active.replace(next).unwrap();
        engine.peers.insert(last.reservation.id.clone(), last);
    }
}

/// Everyone reads what waits for them, after `replies`.
fn deliver(
    engine: &mut Engine<Vec<u8>>,
    seen: &mut BTreeMap<u16, Shown>,
    mut replies: Vec<OutboundMessage>,
) {
    for _ in 0..200 {
        let frames = engine
            .drain_shared(std::mem::take(&mut replies), 1)
            .unwrap();
        if frames.is_empty() {
            return;
        }
        for frame in frames {
            let wire = protocol::decode_hex(&frame.payload_hex);
            seen.entry(frame.player_id)
                .or_default()
                .read(&wire, engine.wire_profile);
        }
    }
    panic!("the queues do not empty");
}

/// Hospital 5 with a bot at the gun and one in seat 2, the player beside it,
/// and another player whose client knows both bots and is on its deploy screen.
fn watched() -> (Engine<Vec<u8>>, [u16; 2], BTreeMap<u16, Shown>) {
    let (mut engine, gunner) = fixture(2);
    let mate = crewmate(&mut engine, gunner);
    engine.maximum_players = 8;
    join(&mut engine, WATCHER);
    // Four on this side: the two bots and the two players.
    bot_registry::identity_tests::adopt_population(&mut engine, 8);
    let mut seen = BTreeMap::new();
    for ms in [100, 150, 200] {
        tick(&mut engine, ms);
        deliver(&mut engine, &mut seen, Vec::new());
    }
    engine.seat_bot(gunner, 5, 0, "test", at(300), 1).unwrap();
    engine.seat_bot(mate, 5, 2, "test", at(300), 1).unwrap();
    deliver(&mut engine, &mut seen, Vec::new());
    for shown in seen.values() {
        assert_eq!(shown.seats[&gunner], Some([13, 5, 0]));
        assert_eq!(shown.seats[&mate], Some([13, 5, 2]));
    }
    assert_eq!(seen.len(), 2);
    to_deploy_screen(actor(&mut engine, WATCHER));
    (engine, [gunner, mate], seen)
}

/// The watcher's client is ready again, and is shown every bot anew.
fn back(engine: &mut Engine<Vec<u8>>, seen: &mut BTreeMap<u16, Shown>, ms: u64) {
    from_deploy_screen(actor(engine, WATCHER));
    // It reads what waited before the world's next tick, and after it.
    deliver(engine, seen, Vec::new());
    for step in 0..5 {
        tick(engine, ms + 50 * step);
        deliver(engine, seen, Vec::new());
    }
    assert!(!actor(engine, WATCHER).replication_backlogged);
}

fn dies(engine: &mut Engine<Vec<u8>>, bot: u16, ms: u64) {
    let generation = life(engine, bot);
    let dead = replication::CharacterDamage {
        health_quarter_points: 0,
        ..bot_registry::initial_damage()
    };
    engine
        .apply_bot_damage(bot, generation, dead, at(ms))
        .unwrap();
}

#[test]
fn a_seat_that_passes_from_a_bot_to_a_player_is_never_shown_twice() {
    type Change = fn(&mut Engine<Vec<u8>>, u16);
    type Seat = Option<[u8; 3]>;
    // How the bot goes, and what the client shows of it then, if it has it.
    let changes: [(&str, Change, Option<Seat>); 4] = [
        (
            "changes seat",
            |engine, bot| engine.seat_bot(bot, 5, 3, "test", at(400), 1).unwrap(),
            Some(Some([13, 5, 3])),
        ),
        (
            "gets out",
            |engine, bot| {
                engine.unseat_bot(bot, "test", at(400), 1).unwrap();
            },
            Some(None),
        ),
        ("dies", |engine, bot| dies(engine, bot, 400), Some(None)),
        (
            "is replaced",
            |engine, bot| engine.retire_bot_for_human(bot, at(400), 1).unwrap(),
            None,
        ),
    ];
    for (name, change, shown) in changes {
        for (which, seat) in [(0, 0), (1, 2)] {
            let (mut engine, bots, mut seen) = watched();
            let bot = bots[which];
            change(&mut engine, bot);
            let replies = board(&mut engine, 5, seat, 500);
            deliver(&mut engine, &mut seen, replies);
            assert_eq!(actor(&mut engine, PLAYER).mounted_seat, Some(seat as u8));
            back(&mut engine, &mut seen, 600);
            let client = &seen[&WATCHER];
            assert_eq!(client.seats.get(&bot).copied(), shown, "{name}");
            assert_eq!(client.seats[&PLAYER], Some([13, 5, seat as u8]));
            let gunner = if seat == 0 { PLAYER } else { bots[0] };
            assert_eq!(client.guns[&5], gunner, "{name}");
        }
    }
}

/// The player who was away asks for the seat itself, in its first message.
#[test]
fn a_client_back_from_its_deploy_screen_takes_the_seat_a_bot_has_left() {
    let (mut engine, [gunner, _], mut seen) = watched();
    engine.unseat_bot(gunner, "test", at(400), 1).unwrap();
    from_deploy_screen(actor(&mut engine, WATCHER));
    focus(&mut engine, WATCHER);
    let replies = board(&mut engine, 5, 0, 500);
    deliver(&mut engine, &mut seen, replies);
    assert_eq!(seen[&WATCHER].seats[&WATCHER], Some([13, 5, 0]));
    assert_eq!(seen[&WATCHER].seats[&gunner], None);
    assert_eq!(seen[&WATCHER].guns[&5], WATCHER);
}

#[test]
fn a_client_that_stays_away_is_not_disconnected_and_is_shown_everything_anew() {
    let (mut engine, [gunner, mate], mut seen) = watched();
    engine.unseat_bot(mate, "test", at(310), 1).unwrap();
    let replies = board(&mut engine, 5, 5, 350);
    deliver(&mut engine, &mut seen, replies);
    for step in 0..2 * WAITING as u64 {
        let seat = 3 + (step % 2) as u8;
        engine
            .seat_bot(gunner, 5, seat, "test", at(400 + step), 1)
            .unwrap();
        deliver(&mut engine, &mut seen, Vec::new());
    }
    // The gun is given back at the end, which the client is not told of yet.
    engine.unseat_bot(gunner, "test", at(5000), 1).unwrap();
    engine.seat_bot(mate, 5, 0, "test", at(5000), 1).unwrap();
    let watcher = actor(&mut engine, WATCHER);
    assert!(!watcher.replication_backlogged);
    // The player's own change of seat.
    assert_eq!(watcher.ordinary_shared_len(), 1);
    // Both bots are gone for it, once each. Whose the gun is waits until it
    // is back.
    assert_eq!(watcher.absent_frames.len(), WAITING + 2);
    back(&mut engine, &mut seen, 5200);
    let client = &seen[&WATCHER];
    assert_eq!(client.seats[&gunner], None);
    assert_eq!(client.seats[&mate], Some([13, 5, 0]));
    assert_eq!(client.seats[&PLAYER], Some([13, 5, 5]));
    assert_eq!(client.guns[&5], mate);
    assert!(actor(&mut engine, WATCHER).absent_frames.is_empty());
}

/// Its bounded queue is nearly full of other things.
#[test]
fn a_bots_change_of_seat_does_not_fill_the_queue_of_a_client_that_is_away() {
    let (mut engine, [gunner, mate], _) = watched();
    let watcher = actor(&mut engine, WATCHER);
    while watcher.ordinary_shared_len() < watcher.shared_queue_limit - 2 {
        watcher.queue_shared(vec![0]);
    }
    while watcher.state_frames.len() < watcher.shared_queue_limit {
        watcher.queue_state_shared(vec![0]);
    }
    engine.unseat_bot(gunner, "test", at(400), 1).unwrap();
    engine.retire_bot_for_human(gunner, at(400), 1).unwrap();
    dies(&mut engine, mate, 400);
    let watcher = actor(&mut engine, WATCHER);
    assert!(!watcher.replication_backlogged);
    // Only the new list of who is in the match.
    assert_eq!(
        watcher.ordinary_shared_len(),
        watcher.shared_queue_limit - 1
    );
}

/// One that has not met the bot is told only whose gun it is, also there.
#[test]
fn a_client_that_is_away_is_told_nothing_of_a_bot_it_has_not_met() {
    let (mut engine, [gunner, mate], mut seen) = watched();
    let watcher = actor(&mut engine, WATCHER);
    watcher.created_bots = Default::default();
    engine.unseat_bot(mate, "test", at(400), 1).unwrap();
    engine.seat_bot(gunner, 5, 3, "test", at(400), 1).unwrap();
    seen.insert(WATCHER, Shown::default());
    from_deploy_screen(actor(&mut engine, WATCHER));
    deliver(&mut engine, &mut seen, Vec::new());
    assert!(seen[&WATCHER].seats.is_empty());
    assert_eq!(seen[&WATCHER].guns[&5], NOBODY);
}

/// A bot dies in its seat in work that is then dropped.
#[test]
fn a_death_that_is_rolled_back_is_not_told() {
    let (mut engine, [gunner, _], _) = watched();
    let before = engine.character_effect_savepoint();
    dies(&mut engine, gunner, 400);
    assert_eq!(actor(&mut engine, WATCHER).pending_shared.len(), 2);
    engine.restore_character_effect_savepoint(before).unwrap();
    let watcher = actor(&mut engine, WATCHER);
    assert!(watcher.pending_shared.is_empty() && watcher.absent_frames.is_empty());
}

/// It may have missed that the bot died on foot and came back.
#[test]
fn a_bot_that_boards_is_shown_whole_to_a_client_that_is_away() {
    let (mut engine, [_, mate], _) = watched();
    engine.unseat_bot(mate, "test", at(400), 1).unwrap();
    engine.seat_bot(mate, 5, 2, "test", at(410), 1).unwrap();
    let snapshot = engine.bot_registry.bots[&mate]
        .snapshot(at(410), engine.wire_profile, false)
        .unwrap();
    let watcher = actor(&mut engine, WATCHER);
    assert_eq!(watcher.pending_shared.len(), 3);
    assert_eq!(watcher.pending_shared[1], snapshot);
}

/// The watcher is sent the player's own last update too, as `apply_shared` does.
fn relay(engine: &mut Engine<Vec<u8>>) {
    let last = actor(engine, PLAYER).replication_history.last().cloned();
    actor(engine, WATCHER).queue_shared(last.unwrap());
}

/// A client that is still being sent the hospital creates it as it is then, and
/// reads what waited for it afterwards: a player's change of seat, and so a
/// bot's after it. Whoever is in it owns the hospital, not only the gunner.
#[test]
fn a_client_still_loading_the_hospital_ends_with_its_owner() {
    for seat in [0, 2] {
        let (mut engine, [gunner, mate], mut seen) = watched();
        engine.unseat_bot(gunner, "test", at(310), 1).unwrap();
        engine.unseat_bot(mate, "test", at(310), 1).unwrap();
        let watcher = actor(&mut engine, WATCHER);
        from_deploy_screen(watcher);
        deliver(&mut engine, &mut seen, Vec::new());
        let watcher = actor(&mut engine, WATCHER);
        watcher.created_bots = Default::default();
        let creation = watcher.emplacement_creation.take();
        assert!(creation.is_some());
        board(&mut engine, 5, 0, 350);
        relay(&mut engine);
        let mut leave = 0x0217_u16.to_be_bytes().to_vec();
        for word in [0x0d00_0005, 0, 0x0380_0000 | u32::from(PLAYER), 90] {
            leave.extend(word.to_be_bytes());
        }
        crate::spawn_progression::dispatch(&mut engine, &leave, 1500).unwrap();
        assert_eq!(actor(&mut engine, PLAYER).mounted_seat, None);
        relay(&mut engine);
        engine
            .seat_bot(gunner, 5, seat, "test", at(1600), 1)
            .unwrap();
        // It creates the hospital, and is told of its gun as every late join.
        let now = engine.bunker_ownership_after(5, u16::MAX, None);
        let late = engine.hospital_turret_late_join(at(1700)).unwrap();
        let profile = engine.wire_profile;
        let watcher = actor(&mut engine, WATCHER);
        watcher.emplacement_creation = creation;
        watcher.queue_hospital_bootstrap(late);
        let mut owner = (now.owner, now.turret_owner);
        for frame in &watcher.pending_shared {
            if let Some((5, hull, gun)) = decode(frame, profile).and_then(|update| update.bunker) {
                owner = (hull, gun);
            }
        }
        assert_eq!(owner, (now.owner, now.turret_owner), "seat {seat}");
    }
}

/// The other way round: a player dies in a seat while the client is away, and
/// a bot takes it.
#[test]
fn a_seat_that_passes_from_a_dead_player_to_a_bot_is_never_shown_twice() {
    for (which, seat) in [(0, 0), (1, 2)] {
        let (mut engine, bots, mut seen) = watched();
        let bot = bots[which];
        engine.unseat_bot(bot, "test", at(400), 1).unwrap();
        let replies = board(&mut engine, 5, seat, 500);
        deliver(&mut engine, &mut seen, replies);
        // Dressed so that it can be hurt.
        arm(&mut engine);
        let armed = human_kill_reward_tests::fixture().active.take().unwrap();
        let victim = actor(&mut engine, PLAYER);
        victim.spawned_loadout = armed.spawned_loadout;
        victim.current_inventory_handle = armed.current_inventory_handle;
        assert_eq!(victim.mounted_seat, Some(seat as u8));
        let CharacterLife::Alive { generation, .. } = victim.life else {
            panic!("the player lives");
        };
        let target = acquisition_character_effects::Target {
            character_id: 0x0380_0000 | u32::from(PLAYER),
            generation,
            world: victim.reservation.world,
        };
        let lethal = acquisition_character_effects::Request::VolumeLethal {
            victim_vector: [0., 1., 0.],
        };
        let mut native = engine.owned_acquisition_characters();
        let death = engine
            .prepare_acquisition_character_effects(&[(target, lethal)], &native, at(9000))
            .unwrap();
        engine
            .install_acquisition_character_effects(death, &mut native)
            .unwrap();
        assert_eq!(actor(&mut engine, PLAYER).mounted_seat, None);
        engine
            .seat_bot(bot, 5, seat as u8, "test", at(9100), 1)
            .unwrap();
        back(&mut engine, &mut seen, 9200);
        let client = &seen[&WATCHER];
        assert_eq!(client.seats[&PLAYER], None);
        assert_eq!(client.seats[&bot], Some([13, 5, seat as u8]));
        assert_eq!(client.guns[&5], bots[0]);
    }
}

/// Everyone is at hospital 5: the watcher's client is ready too.
fn all_ready() -> (Engine<Vec<u8>>, [u16; 2], BTreeMap<u16, Shown>) {
    let (mut engine, bots, seen) = watched();
    from_deploy_screen(actor(&mut engine, WATCHER));
    (engine, bots, seen)
}

fn leave(engine: &mut Engine<Vec<u8>>, ms: u64) -> Vec<OutboundMessage> {
    let mut wire = 0x0217_u16.to_be_bytes().to_vec();
    for word in [0x0d00_0005, 1, 0x0380_0000 | u32::from(PLAYER), 90] {
        wire.extend(word.to_be_bytes());
    }
    crate::spawn_progression::dispatch(engine, &wire, ms).unwrap()
}

/// A second key press, or a repeated packet, is answered with the update the
/// player had before. It may name a gunner who has left since.
#[test]
fn a_repeated_request_to_board_does_not_bring_the_last_gunner_back() {
    let (mut engine, [gunner, _], mut seen) = all_ready();
    let replies = board(&mut engine, 5, 1, 400);
    deliver(&mut engine, &mut seen, replies);
    assert_eq!(seen[&PLAYER].guns[&5], gunner);
    engine.seat_bot(gunner, 5, 3, "test", at(450), 1).unwrap();
    deliver(&mut engine, &mut seen, Vec::new());
    let replies = board(&mut engine, 5, 1, 500);
    assert!(!replies.is_empty(), "the answer is sent again");
    deliver(&mut engine, &mut seen, replies);
    assert_eq!(seen[&PLAYER].guns[&5], NOBODY);
    assert_eq!(seen[&PLAYER].seats[&PLAYER], Some([13, 5, 1]));
}

#[test]
fn a_repeated_request_to_get_out_does_not_take_the_gun_from_a_bot() {
    let (mut engine, [gunner, _], mut seen) = all_ready();
    let replies = board(&mut engine, 5, 1, 400);
    deliver(&mut engine, &mut seen, replies);
    engine.seat_bot(gunner, 5, 3, "test", at(450), 1).unwrap();
    let replies = leave(&mut engine, 1500);
    deliver(&mut engine, &mut seen, replies);
    assert_eq!(seen[&PLAYER].guns[&5], NOBODY);
    engine.seat_bot(gunner, 5, 0, "test", at(1600), 1).unwrap();
    deliver(&mut engine, &mut seen, Vec::new());
    let replies = leave(&mut engine, 1700);
    assert!(!replies.is_empty(), "the answer is sent again");
    deliver(&mut engine, &mut seen, replies);
    assert_eq!(seen[&PLAYER].guns[&5], gunner);
    assert_eq!(seen[&PLAYER].seats[&PLAYER], None);
}

/// With the setting off, the answer is the stored update and nothing else.
#[test]
fn a_repeated_request_is_answered_as_ever_without_bot_crews() {
    let (mut engine, bots, _) = all_ready();
    for bot in bots {
        engine.unseat_bot(bot, "test", at(350), 1).unwrap();
    }
    let config = engine.v212.unwrap().config().with_bot_crews(None).unwrap();
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config,
    ));
    for request in [
        |engine: &mut Engine<Vec<u8>>, ms| board(engine, 5, 1, ms),
        leave,
    ] {
        let first = 400 + 1100 * u64::from(actor(&mut engine, PLAYER).is_mounted());
        request(&mut engine, first);
        engine.drain_shared(Vec::new(), 1).unwrap();
        let stored = actor(&mut engine, PLAYER).last_seat_transition().unwrap();
        let replies = request(&mut engine, first + 100);
        let sent: Vec<_> = replies.iter().map(|m| &m.payload_hex).collect();
        assert_eq!(sent, [&protocol::encode_hex(&stored)]);
        assert!(actor(&mut engine, PLAYER).pending_shared.is_empty());
        assert!(engine.drain_shared(Vec::new(), 1).unwrap().is_empty());
    }
}

/// Every Domination tick captures each client's state twice, bot crews or not.
#[test]
fn staged_effects_do_not_copy_which_bots_the_clients_have() {
    let (mut engine, [gunner, _], _) = watched();
    let shared = |engine: &Engine<Vec<u8>>| {
        let people = engine.active.iter().chain(engine.peers.values());
        people
            .map(|actor| std::sync::Arc::as_ptr(&actor.created_bots))
            .collect::<Vec<_>>()
    };
    let before = shared(&engine);
    let nothing = engine
        .prepare_acquisition_character_effects(&[], &BTreeMap::new(), at(400))
        .unwrap();
    let mut native = BTreeMap::new();
    engine
        .install_acquisition_character_effects(nothing, &mut native)
        .unwrap();
    assert_eq!(shared(&engine), before);
    // What the staged work changes is its own.
    let point = engine.character_effect_savepoint();
    assert!(actor(&mut engine, WATCHER).forget_bot(gunner));
    engine.restore_character_effect_savepoint(point).unwrap();
    assert!(actor(&mut engine, WATCHER).created_bots.contains(&gunner));
    assert_eq!(shared(&engine), before);
}
