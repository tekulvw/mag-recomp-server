//! SYNTHETIC round ends behind the live 2.12 transcoder: invented players, no
//! game files.
use super::*;
use crate::direct_replies::tests::{Inbox, crowd, people, sort, within_horizon};
use crate::match_flow::Publication;
use crate::protocol_v212::{OptIn, hold::Holds, live};

fn row(engine: &Engine<Vec<u8>>, character: u16, value: i32, stats: u8) -> Vec<u8> {
    let stats = (10..10 + stats)
        .map(|stat| protocol::StatValue {
            stat,
            value: 100_000 + value,
        })
        .collect();
    protocol::StatUpdate {
        character_index: character,
        stats,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap()
}
/// `players` in a 2.12 world whose round ended with `waiting` scoreboard rows
/// for each of them, then their own final row and CharacterStatsComplete.
fn round_end(players: usize, waiting: usize, stats: u8) -> Engine<Vec<u8>> {
    let mut engine = crowd(players, 0);
    engine.enable_world_ticks();
    engine.max_log = 1 << 30;
    let config = live::LiveConfig::default()
        .with_hold(Some("off"), None)
        .unwrap();
    engine.v212_holds = Some(Holds::new(config.hold));
    engine.v212 = Some(live::Dialect::new(
        OptIn::from_value(Some("1")).unwrap(),
        config,
    ));
    let ids: Vec<_> = people(&engine)
        .map(|a| (a.reservation.id.clone(), a.reservation.player))
        .collect();
    for (id, player) in ids {
        let rows: Vec<_> = (0..waiting)
            .map(|n| row(&engine, 100, n as i32, stats))
            .collect();
        let own = row(&engine, player, 7, stats);
        let actor = engine
            .active
            .iter_mut()
            .chain(engine.peers.values_mut())
            .find(|a| a.reservation.id == id)
            .unwrap();
        actor.pending_shared.clear();
        actor.pending_direct = rows.into();
        actor.pending_notifications = [own, vec![0x02, 0x05]].map(Publication::Application).into();
    }
    engine
}
/// Ticks until nothing is left; checks every frame against Horizon's bounds.
fn frames(engine: &mut Engine<Vec<u8>>) -> (Inbox, usize) {
    let mut sent = Vec::new();
    let mut now = Duration::from_secs(2);
    for frame in 1..=400 {
        now += world_tick::WORLD_TICK_INTERVAL;
        for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
            actor.last_event = now;
        }
        let reply = engine.tick_world(now, 1, "synthetic-tick".into());
        assert!(reply.ok, "{:?}", reply.error);
        within_horizon(engine, &reply.messages);
        sent.extend(reply.messages);
        let idle = |a: &Active| a.pending_direct.is_empty() && a.pending_notifications.is_empty();
        if people(engine).all(idle) && engine.v212_surplus.size() == (0, 0) {
            return (sort(&sent), frame);
        }
    }
    panic!("the round end was not delivered");
}

#[test]
fn a_round_end_stays_within_horizons_bounds_for_any_number_of_players_and_rows() {
    let mut exceeded = 0;
    for per_recipient in [false, true] {
        for players in [2, 16, 31, 32, 48, 64] {
            for waiting in [0, 1, 2, 3, 4, 20] {
                for stats in [3, 40] {
                    let mut engine = round_end(players, waiting, stats);
                    engine.per_recipient_reply_budget = per_recipient;
                    let (sent, _) = frames(&mut engine);
                    let case = format!("{players} players, {waiting} rows of {stats}");
                    assert_eq!(sent.len(), players, "{case}");
                    for (id, wires) in &sent {
                        // The rows in order, the own row, its sheet, Complete.
                        assert_eq!(wires.len(), waiting + 3, "{case}: {id}");
                        assert_eq!(wires[waiting + 2], "0216", "{case}");
                        assert!(wires[waiting + 1].ends_with("80"), "{case}");
                        assert!(wires[..=waiting].iter().all(|w| w.ends_with("00")));
                        let first = &sent.values().next().unwrap()[..waiting];
                        assert_eq!(&wires[..waiting], first, "{case}");
                        let distinct: BTreeSet<_> = wires.iter().collect();
                        assert_eq!(distinct.len(), wires.len(), "{case}");
                    }
                    let log = String::from_utf8_lossy(&engine.writer).into_owned();
                    exceeded += usize::from(log.contains("v212_reply_surplus"));
                    assert!(!log.contains("v212_message_oversized"));
                }
            }
        }
    }
    assert!(exceeded > 5, "only {exceeded} cases exceeded a reply");
}

fn message(player: u16, payload_hex: &str) -> OutboundMessage {
    OutboundMessage {
        reservation_id: format!("synthetic-{player}"),
        world_id: 1,
        player_id: player,
        plugin_id: 1,
        payload_hex: payload_hex.into(),
    }
}
fn hex(messages: &[OutboundMessage]) -> Vec<&str> {
    messages.iter().map(|m| m.payload_hex.as_str()).collect()
}

#[test]
fn event_replies_queue_behind_what_waits_and_only_the_clock_overtakes_it() {
    let budget = Budget {
        messages: 3,
        payload_bytes: 100,
        recipient: None,
    };
    let mut surplus = Surplus::default();
    let frame = ["0201", "0202", "0203", "0204", "0205"].map(|m| message(1, m));
    let out = surplus.bound(frame.into(), budget, true);
    assert_eq!(hex(&out), ["0201", "0202", "0203"]);
    assert_eq!(surplus.size(), (2, 4));
    // Player 1's event: only its time and ping answers go out. Player 2's
    // messages do not wait for player 1.
    let event = [
        message(1, "0206"),
        message(1, "000c01"),
        message(1, "021b01"),
        message(2, "0207"),
    ];
    let out = surplus.bound(event.into(), budget, false);
    assert_eq!(hex(&out), ["000c01", "021b01", "0207"]);
    let out = surplus.bound(vec![message(1, "0208")], budget, true);
    assert_eq!(hex(&out), ["0204", "0205", "0206"]);
    let out = surplus.bound(Vec::new(), budget, true);
    assert_eq!(hex(&out), ["0208"]);
    assert_eq!(surplus.size(), (0, 0));
}

#[test]
fn the_byte_bound_holds_and_a_message_no_reply_can_carry_is_dropped() {
    let budget = Budget {
        messages: 128,
        payload_bytes: 10,
        recipient: None,
    };
    let mut surplus = Surplus::default();
    let (six, eleven) = ("02".repeat(6), "02".repeat(11));
    let fresh = vec![
        message(1, &six),
        message(1, &six),
        message(1, "0201"),
        message(2, &eleven),
        message(2, "0202"),
    ];
    let out = surplus.bound(fresh, budget, true);
    // Player 1's small message keeps its place; player 2 is not blocked.
    assert_eq!(hex(&out), [six.as_str(), "0202"]);
    assert_eq!((surplus.size(), surplus.oversized), ((2, 8), 1));
    surplus.forget("synthetic-1");
    assert_eq!(surplus.size(), (0, 0));
}
