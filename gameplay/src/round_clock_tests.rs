//! The match clock on a 2.12 client's screen against the server's round.
//!
//! The client shows the last ClockEndGameTime (`020E`) it received: that end
//! less the server clock it keeps in step with. These tests join clients at
//! different times and compare it with the clock that ends the round.
use super::*;
use crate::protocol_v212::Message;

/// A client in the match, its update sequence and the clock ends it was sent.
struct Screen {
    player: u16,
    sequence: u32,
    ends: Vec<u32>,
}
impl Screen {
    /// The end its clock counts down to now.
    fn end(&self) -> u32 {
        *self.ends.last().expect("a clock end")
    }
}
/// The clock ends `response` carries for `player`, in order.
fn clock_ends(response: &Response, player: u16) -> Vec<u32> {
    response
        .messages
        .iter()
        .filter(|m| m.player_id == player)
        .map(|m| protocol::decode_hex(&m.payload_hex))
        .filter(|bytes| bytes[..2] == [0x02, 0x0e])
        .map(|bytes| u32::from_be_bytes(bytes[2..].try_into().unwrap()))
        .collect()
}
fn collect(screens: &mut [Screen], response: &Response) {
    for screen in screens {
        screen.ends.extend(clock_ends(response, screen.player));
    }
}
/// `player` joins at `now` (it takes 1.6 s).
fn enter(
    engine: &mut Engine<Vec<u8>>,
    screens: &mut Vec<Screen>,
    player: u16,
    faction: u8,
    now: u64,
) {
    screens.push(Screen {
        player,
        sequence: 0,
        ends: Vec::new(),
    });
    for response in join(engine, player, faction, now) {
        collect(screens, &response);
    }
}
/// Every client reports each half second from `from` until `until`.
fn run(engine: &mut Engine<Vec<u8>>, screens: &mut [Screen], from: u64, until: u64) {
    for now in (from..until).step_by(500) {
        for i in 0..screens.len() {
            screens[i].sequence += 1;
            let position = CharacterPosition {
                x: 2.,
                y: 0.,
                z: 2.,
            };
            let (player, sequence) = (screens[i].player, screens[i].sequence);
            let update = character_update(engine, player, sequence, at(now), position);
            let response = client(engine, player, &update, at(now));
            collect(screens, &response);
        }
        engine.tick_match_clock(at(now), 1).unwrap();
    }
}
/// `player` asks to spawn; the round starts with the first life.
fn spawn(engine: &mut Engine<Vec<u8>>, screens: &mut [Screen], player: u16, now: u64) {
    for (message, body) in [
        (Message::CharacterSpawnSelection, &0u16.to_be_bytes()[..]),
        (Message::ConfirmRespawn, &[]),
    ] {
        let response = client(engine, player, &renumbered(message, body), at(now));
        collect(screens, &response);
    }
}
fn escalation_start(engine: &Engine<Vec<u8>>) -> Option<u32> {
    engine.escalation.as_ref().unwrap().game().started_ms()
}

/// The synthetic map's rules with a 15-minute clock, unlike the default of
/// `MAG_GAMEPLAY_V212_ROUND_SECONDS` (20).
const CLOCK_MS: u32 = 900_000;
fn fifteen_minutes(world: &World) -> Engine<Vec<u8>> {
    let mut config = crate::escalation_config::tests::synthetic();
    config["rules"]["clock_ms"] = json!(CLOCK_MS);
    configure(world.engine_with(None, Some(config)))
}

#[test]
fn every_escalation_client_counts_down_to_the_rounds_end() {
    let world = World::new();
    let mut engine = fifteen_minutes(&world);
    let mut screens = Vec::new();
    // Three clients join before the round; it starts long after the first.
    enter(&mut engine, &mut screens, 0, FACTIONS[0], 1_000);
    run(&mut engine, &mut screens, 3_000, 40_000);
    enter(&mut engine, &mut screens, 1, FACTIONS[1], 40_000);
    enter(&mut engine, &mut screens, 2, FACTIONS[2], 42_000);
    // Until the round starts, a joining client has the whole clock ahead.
    let ahead: Vec<_> = screens.iter().map(Screen::end).collect();
    assert_eq!(
        ahead,
        [1_000, 40_000, 42_000].map(|joined| joined + CLOCK_MS)
    );
    run(&mut engine, &mut screens, 44_000, 90_000);
    assert_eq!(escalation_start(&engine), None);
    spawn(&mut engine, &mut screens, 0, 90_000);
    run(&mut engine, &mut screens, 90_500, 120_000);
    let started = escalation_start(&engine).expect("the round runs");
    assert!(started >= 90_000);
    let end = started + CLOCK_MS;
    for screen in &screens {
        assert_eq!(screen.end(), end, "player {}", screen.player);
        // Once with GameInfo and once at the round's start.
        assert_eq!(screen.ends.len(), 2, "player {}", screen.player);
    }
    // A client joining the running round gets the same end with GameInfo.
    enter(&mut engine, &mut screens, 3, FACTIONS[0], 120_000);
    run(&mut engine, &mut screens, 122_000, 125_000);
    assert_eq!(screens[3].ends, [end]);
    // The server ends the round at that moment and not before.
    engine.tick_match_clock(at(u64::from(end) - 1), 1).unwrap();
    assert!(engine.round.outcome.is_none());
    engine.tick_match_clock(at(u64::from(end)), 1).unwrap();
    assert!(engine.round.outcome.is_some());
}

#[test]
fn a_client_loading_at_the_round_start_gets_its_end_once_ready() {
    let world = World::new();
    let mut engine = fifteen_minutes(&world);
    let mut screens = Vec::new();
    for player in 0..3 {
        let faction = FACTIONS[usize::from(player)];
        enter(&mut engine, &mut screens, player, faction, 1_000);
    }
    run(&mut engine, &mut screens, 3_000, 5_000);
    spawn(&mut engine, &mut screens, 0, 5_000);
    // It claims before the round starts and is ready after.
    let claimed = claim(&mut engine, 3, FACTIONS[0], 5_100);
    assert!(clock_ends(&claimed, 3).is_empty(), "held while it loads");
    run(&mut engine, &mut screens, 5_500, 25_000);
    let end = escalation_start(&engine).expect("the round runs") + CLOCK_MS;
    screens.push(Screen {
        player: 3,
        sequence: 0,
        ends: Vec::new(),
    });
    collect(&mut screens, &ready(&mut engine, 3, 25_000));
    run(&mut engine, &mut screens, 27_000, 30_000);
    assert_eq!(screens[3].ends, [5_100 + CLOCK_MS, end]);
}

#[test]
fn the_next_escalation_match_sends_its_own_clock_end() {
    let world = World::new();
    let mut engine = fifteen_minutes(&world);
    let mut screens = Vec::new();
    for player in 0..3 {
        enter(
            &mut engine,
            &mut screens,
            player,
            FACTIONS[usize::from(player)],
            1_000,
        );
    }
    run(&mut engine, &mut screens, 3_000, 5_000);
    spawn(&mut engine, &mut screens, 0, 5_000);
    run(&mut engine, &mut screens, 5_500, 40_000);
    let first = escalation_start(&engine).expect("the first round runs") + CLOCK_MS;
    assert!(screens.iter().all(|screen| screen.end() == first));
    for screen in screens.drain(..) {
        ok(engine.handle(
            Request::Release {
                v: BRIDGE_VERSION,
                request_id: "release".into(),
                reservation_id: reservation(screen.player),
            },
            at(40_000),
            1,
        ));
    }
    ok(engine.handle(
        Request::SelectMatchProfile {
            v: BRIDGE_VERSION,
            request_id: "select-next".into(),
            formation_id: "formation-escalation-next".into(),
            profile_id: "escalation-synthetic".into(),
        },
        at(41_000),
        1,
    ));
    ok(engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "configure-next".into(),
            minimum_players: 3,
            minimum_players_per_team: [1, 1, 1].into(),
            maximum_players: 32,
            application_id: 20231,
            protocol: Some(1793),
        },
        at(41_000),
        1,
    ));
    for player in 4..7 {
        let faction = FACTIONS[usize::from(player - 4)];
        enter(&mut engine, &mut screens, player, faction, 42_000);
    }
    // Nothing of the first round's end is left on the new screens.
    assert!(screens.iter().all(|s| s.ends == [42_000 + CLOCK_MS]));
    run(&mut engine, &mut screens, 44_000, 80_000);
    spawn(&mut engine, &mut screens, 4, 80_000);
    run(&mut engine, &mut screens, 80_500, 110_000);
    let second = escalation_start(&engine).expect("the second round runs") + CLOCK_MS;
    assert!(second > first);
    for screen in &screens {
        assert_eq!(screen.end(), second, "player {}", screen.player);
    }
}

#[test]
fn every_interdiction_client_counts_down_to_the_rounds_end() {
    let world = World::new();
    let mut engine = interdiction_world(&world);
    // The fixture's own clients are already in a round; start afresh.
    for player in 0..2 {
        ok(engine.handle(
            Request::Release {
                v: BRIDGE_VERSION,
                request_id: "release".into(),
                reservation_id: reservation(player),
            },
            at(0),
            1,
        ));
    }
    configure_interdiction(&mut engine, "interdiction-synthetic", "formation-next");
    let clock = engine.interdiction_config.as_ref().unwrap().rules.clock_ms;
    let mut screens = Vec::new();
    enter(&mut engine, &mut screens, 2, 0, 1_000);
    run(&mut engine, &mut screens, 3_000, 40_000);
    enter(&mut engine, &mut screens, 3, 1, 40_000);
    run(&mut engine, &mut screens, 42_000, 90_000);
    spawn(&mut engine, &mut screens, 2, 90_000);
    run(&mut engine, &mut screens, 90_500, 125_000);
    let started = engine.match_epoch.expect("the round runs").as_millis() as u32;
    assert!(started >= 90_000);
    for screen in &screens {
        assert_eq!(screen.end(), started + clock, "player {}", screen.player);
    }
    enter(&mut engine, &mut screens, 4, 0, 125_000);
    assert_eq!(screens[2].ends, [started + clock]);
    let end = u64::from(started + clock);
    engine.tick_match_clock(at(end - 1), 1).unwrap();
    assert!(engine.round.outcome.is_none());
    engine.tick_match_clock(at(end), 1).unwrap();
    assert!(engine.round.outcome.is_some());
}

/// Modes that end on points alone (Sabotage, Acquisition, Domination) keep
/// what they always sent: one end with GameInfo, counted from the first
/// claim, and nothing at the round's start.
#[test]
fn modes_without_a_round_clock_send_the_same_clock_end_as_before() {
    let world = World::new();
    let mut engine = world.engine();
    engine.max_log = 1 << 30;
    engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default());
    ok(engine.handle(
        Request::SelectMatchProfile {
            v: BRIDGE_VERSION,
            request_id: "select".into(),
            formation_id: "formation-sabotage".into(),
            profile_id: "sabotage".into(),
        },
        at(0),
        1,
    ));
    ok(engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "configure".into(),
            minimum_players: 2,
            minimum_players_per_team: [1, 1].into(),
            maximum_players: 2,
            application_id: 20231,
            protocol: Some(1793),
        },
        at(0),
        1,
    ));
    let mut screens = Vec::new();
    enter(&mut engine, &mut screens, 0, 0, 1_000);
    run(&mut engine, &mut screens, 3_000, 30_000);
    enter(&mut engine, &mut screens, 1, 1, 30_000);
    spawn(&mut engine, &mut screens, 0, 32_000);
    run(&mut engine, &mut screens, 32_500, 70_000);
    assert!(engine.match_epoch.is_some(), "the round runs");
    for screen in &screens {
        assert_eq!(screen.ends, [1_201_000], "player {}", screen.player);
    }
}

#[test]
fn a_zero_round_length_still_sends_no_clock_end() {
    let world = World::new();
    let mut engine = world.engine();
    engine.max_log = 1 << 30;
    let live = LiveConfig::default().with_round_seconds(Some("0")).unwrap();
    engine = configure_with(engine, live);
    let mut screens = Vec::new();
    for player in 0..3 {
        let faction = FACTIONS[usize::from(player)];
        enter(&mut engine, &mut screens, player, faction, 1_000);
    }
    run(&mut engine, &mut screens, 3_000, 5_000);
    spawn(&mut engine, &mut screens, 0, 5_000);
    run(&mut engine, &mut screens, 5_500, 40_000);
    assert!(escalation_start(&engine).is_some());
    assert!(screens.iter().all(|screen| screen.ends.is_empty()));
}
