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

/// A short clock, so a whole round can run in 50 ms steps.
const SHORT_CLOCK_MS: u32 = 60_000;

/// A world as the server runs it: one `tick_world` every 50 ms, whose
/// messages reach the clients beside the replies to their own events.
struct Live {
    engine: Engine<Vec<u8>>,
    now: u64,
    /// Between their claim and EnterGame: they get messages, report nothing.
    loading: Vec<Screen>,
    playing: Vec<Screen>,
    /// On the results screen of a finished match: they only ask for the time.
    finished: Vec<Screen>,
}
impl Live {
    fn new(world: &World) -> Self {
        let mut config = crate::escalation_config::tests::synthetic();
        config["rules"]["clock_ms"] = json!(SHORT_CLOCK_MS);
        config["rules"]["quick_victory_ms"] = json!(SHORT_CLOCK_MS);
        let mut engine = configure(world.engine_with(None, Some(config)));
        engine.enable_world_ticks();
        Self {
            engine,
            now: 1_000,
            loading: Vec::new(),
            playing: Vec::new(),
            finished: Vec::new(),
        }
    }
    fn receive(&mut self, response: &Response) {
        for screens in [&mut self.loading, &mut self.playing, &mut self.finished] {
            collect(screens, response);
        }
    }
    /// `player` sends `payload` now.
    fn send(&mut self, player: u16, payload: &[u8]) {
        let response = client(&mut self.engine, player, payload, at(self.now));
        self.receive(&response);
    }
    /// The world tick of this moment.
    fn tick(&mut self) {
        let response = self.engine.tick_world(at(self.now), 1, "world".into());
        self.receive(&ok(response));
    }
    /// 50 ms pass; clients send something every half second, then it ticks.
    fn step(&mut self) {
        self.now += 50;
        self.reports();
        self.tick();
    }
    fn reports(&mut self) {
        if !self.now.is_multiple_of(500) {
            return;
        }
        for i in 0..self.playing.len() {
            self.playing[i].sequence += 1;
            let (player, sequence) = (self.playing[i].player, self.playing[i].sequence);
            let position = CharacterPosition {
                x: 2.,
                y: 0.,
                z: 2.,
            };
            let update = character_update(&self.engine, player, sequence, at(self.now), position);
            self.send(player, &update);
        }
        for i in 0..self.finished.len() {
            self.send(self.finished[i].player, &[0x00, 0x0b, 0, 0, 0, 3]);
        }
    }
    fn run_until(&mut self, until: u64) {
        while self.now < until {
            self.step();
        }
    }
    /// Steps until `done`, for two minutes at most.
    fn step_until(&mut self, done: impl Fn(&Engine<Vec<u8>>) -> bool) {
        let limit = self.now + 120_000;
        while !done(&self.engine) {
            assert!(self.now < limit, "still waiting at {}", self.now);
            self.step();
        }
    }
    fn claim(&mut self, player: u16, faction: u8) {
        self.loading.push(Screen {
            player,
            sequence: 0,
            ends: Vec::new(),
        });
        let response = claim(&mut self.engine, player, faction, self.now);
        self.receive(&response);
    }
    /// Every loading client gets ready and enters the game (1.6 s).
    fn enter_game(&mut self) {
        let players: Vec<_> = self.loading.iter().map(|s| s.player).collect();
        for (message, wait) in [
            (&[0x00, 0x06, 0x80][..], 1_500),
            (&[0x00, 0x0b, 0, 0, 0, 2], 100),
            (&[0x00, 0x07], 0),
        ] {
            for player in &players {
                self.send(*player, message);
            }
            self.run_until(self.now + wait);
        }
        self.playing.append(&mut self.loading);
    }
    /// `players` join together, one per team; the first asks to spawn.
    fn first_players(&mut self, players: [u16; 3]) {
        for (player, faction) in players.into_iter().zip(FACTIONS) {
            self.claim(player, faction);
        }
        self.enter_game();
        self.run_until(self.now + 5_000);
        spawn(&mut self.engine, &mut self.playing, players[0], self.now);
    }
    /// Runs until the round starts; its end.
    fn round_start(&mut self) -> u32 {
        self.step_until(|engine| escalation_start(engine).is_some());
        escalation_start(&self.engine).unwrap() + SHORT_CLOCK_MS
    }
}

#[test]
fn live_ticks_keep_each_matchs_clock_end_on_its_own_players_screens() {
    let world = World::new();
    let mut live = Live::new(&world);
    live.first_players([0, 1, 2]);
    let first = live.round_start();
    // One more client claims 4 s before the end and plays its last seconds.
    live.run_until(u64::from(first) - 4_000);
    live.claim(3, FACTIONS[0]);
    live.enter_game();
    assert!(live.engine.round.outcome.is_none(), "still running");
    assert_eq!(live.playing[3].ends, [first]);
    // The round ends in the tick at the end every screen shows.
    live.step_until(|engine| engine.round.outcome.is_some());
    assert_eq!(live.now, u64::from(first).next_multiple_of(50));
    for screen in &live.playing {
        assert_eq!(screen.end(), first, "player {}", screen.player);
    }
    // The next match is set up while all four stay on their results screens.
    live.step_until(|engine| engine.match_terminal.is_some());
    live.run_until(live.now + 5_000);
    live.finished = std::mem::take(&mut live.playing);
    let shown: Vec<_> = live.finished.iter().map(|s| s.ends.clone()).collect();
    ok(live.engine.handle(
        Request::SelectMatchProfile {
            v: BRIDGE_VERSION,
            request_id: "select-next".into(),
            formation_id: "formation-escalation-next".into(),
            profile_id: "escalation-synthetic".into(),
        },
        at(live.now),
        1,
    ));
    ok(live.engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "configure-next".into(),
            minimum_players: 3,
            minimum_players_per_team: [1, 1, 1].into(),
            maximum_players: 32,
            application_id: 20231,
            protocol: Some(1793),
        },
        at(live.now),
        1,
    ));
    live.first_players([4, 5, 6]);
    let second = live.round_start();
    assert!(second > first);
    live.run_until(live.now + 5_000);
    let retained: usize = live
        .engine
        .results_cohorts
        .values()
        .map(|cohort| cohort.actors.len())
        .sum();
    assert_eq!(retained, 4, "the finished players are still connected");
    for screen in &live.playing {
        assert_eq!(screen.end(), second, "player {}", screen.player);
    }
    let still: Vec<_> = live.finished.iter().map(|s| s.ends.clone()).collect();
    assert_eq!(still, shown, "a finished player's clock moved");
    // Nor did the world publish one to them: ConfigureMatch starts new snapshot
    // holds, which could keep it from these screens and hide the mistake.
    let published = records(&live.engine, "results_publications");
    let clock_end = |message: &Value| message["payload_hex"].as_str().unwrap().starts_with("020e");
    assert!(
        !published
            .iter()
            .flat_map(|record| record["messages"].as_array().unwrap())
            .any(clock_end),
        "a clock end went to a finished player"
    );
}

#[test]
fn a_claim_in_the_tick_that_starts_the_round_gets_its_end() {
    // The same steps start the round at the same moment in every run.
    let start = {
        let world = World::new();
        let mut live = Live::new(&world);
        live.first_players([0, 1, 2]);
        live.round_start();
        live.now
    };
    for before_the_tick in [true, false] {
        let world = World::new();
        let mut live = Live::new(&world);
        live.first_players([0, 1, 2]);
        live.run_until(start - 50);
        assert_eq!(escalation_start(&live.engine), None);
        live.now = start;
        live.reports();
        if before_the_tick {
            live.claim(3, FACTIONS[0]);
        }
        live.tick();
        let end = escalation_start(&live.engine).expect("this tick starts it") + SHORT_CLOCK_MS;
        if !before_the_tick {
            live.claim(3, FACTIONS[0]);
        }
        live.enter_game();
        live.run_until(live.now + 2_000);
        for screen in &live.playing {
            assert_eq!(
                screen.end(),
                end,
                "player {}, claim before the tick: {before_the_tick}",
                screen.player
            );
        }
    }
}
