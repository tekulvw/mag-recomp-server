//! 2.12 players on their results screen while the next match is set up.
//!
//! Horizon may configure the next match as soon as a round has its outcome,
//! before the finished match's rewards settle. Its players still wait for
//! their final stats and PostGame then.
use super::*;
use crate::progression::RewardEvent;
use crate::protocol_v212::hold::{Hold, passes};

const CLOCK_MS: u32 = 20_000;

/// Server messages by their 2.12 numbers.
const OBJECT_UPDATE: u16 = 0x0008;
const CHARACTER_STATS: u16 = 0x0215;
const STATS_COMPLETE: u16 = 0x0216;
const PING_RESPONSE: u16 = 0x021b;

/// The world as the server runs it: one `tick_world` every 50 ms, clients
/// that send something every half second, and every message they are sent.
struct Live {
    engine: Engine<Vec<u8>>,
    now: u64,
    playing: Vec<(u16, u32)>,
    finished: Vec<u16>,
    sent: Vec<(String, Vec<u8>)>,
}
impl Live {
    /// Three players in a running round.
    fn new(world: &World, live: LiveConfig) -> Self {
        let mut config = crate::escalation_config::tests::synthetic();
        config["rules"]["clock_ms"] = json!(CLOCK_MS);
        config["rules"]["quick_victory_ms"] = json!(CLOCK_MS);
        let mut engine = world.engine_with(None, Some(config));
        engine.max_log = 1 << 30;
        engine.enable_protocol_1793(OptIn::from_value(Some("1")).unwrap(), live);
        engine.enable_world_ticks();
        let mut live = Self {
            engine,
            now: 1_000,
            playing: Vec::new(),
            finished: Vec::new(),
            sent: Vec::new(),
        };
        live.configure("formation-first");
        for (player, faction) in FACTIONS.into_iter().enumerate() {
            live.join(player as u16, faction);
        }
        live.now += 1_650;
        live.run(3_000);
        for (message, body) in [
            (
                crate::protocol_v212::Message::CharacterSpawnSelection,
                &0u16.to_be_bytes()[..],
            ),
            (crate::protocol_v212::Message::ConfirmRespawn, &[]),
        ] {
            live.send(0, &renumbered(message, body));
        }
        live
    }
    fn configure(&mut self, formation: &str) {
        for request in [
            Request::SelectMatchProfile {
                v: BRIDGE_VERSION,
                request_id: "select".into(),
                formation_id: formation.into(),
                profile_id: "escalation-synthetic".into(),
            },
            Request::ConfigureMatch {
                v: BRIDGE_VERSION,
                request_id: "configure".into(),
                minimum_players: 3,
                minimum_players_per_team: [1, 1, 1].into(),
                maximum_players: 32,
                application_id: 20231,
                protocol: Some(1793),
            },
        ] {
            let response = self.engine.handle(request, at(self.now), 1);
            self.receive(response);
        }
    }
    /// `player` joins (1.6 s of its own events) with a stored character.
    /// The claim's reply.
    fn join(&mut self, player: u16, faction: u8) -> Response {
        let [claimed, entered] = join(&mut self.engine, player, faction, self.now);
        let character = &mut actor_mut(&mut self.engine, player).reservation.character;
        character.account_id = Some(format!("synthetic-account-{player}"));
        character.character_id = Some(u32::from(player) + 1);
        self.playing.push((player, 0));
        self.receive(entered);
        claimed
    }
    fn receive(&mut self, response: Response) {
        for message in ok(response).messages {
            self.sent.push((
                message.reservation_id,
                protocol::decode_hex(&message.payload_hex),
            ));
        }
    }
    fn send(&mut self, player: u16, payload: &[u8]) {
        let response = client(&mut self.engine, player, payload, at(self.now));
        self.receive(response);
    }
    fn step(&mut self) {
        self.now += 50;
        if self.now.is_multiple_of(500) {
            for i in 0..self.playing.len() {
                self.playing[i].1 += 1;
                let (player, sequence) = self.playing[i];
                let position = CharacterPosition {
                    x: 2.,
                    y: 0.,
                    z: 2.,
                };
                let update =
                    character_update(&self.engine, player, sequence, at(self.now), position);
                self.send(player, &update);
            }
            for player in self.finished.clone() {
                self.send(player, &[0x00, 0x0b, 0, 0, 0, 3]);
            }
        }
        let response = self.engine.tick_world(at(self.now), 1, "world".into());
        self.receive(response);
    }
    fn run(&mut self, ms: u64) {
        let until = self.now + ms;
        while self.now < until {
            self.step();
        }
    }
    /// Runs until the round has its outcome; everyone is on results then.
    fn finish_round(&mut self) {
        let limit = self.now + 60_000;
        while self.engine.match_terminal.is_none() {
            assert!(self.now < limit, "the round did not end");
            self.step();
        }
        self.finished = self.playing.drain(..).map(|(player, _)| player).collect();
    }
    fn release(&mut self, player: u16) {
        let response = self.engine.handle(
            Request::Release {
                v: BRIDGE_VERSION,
                request_id: "release".into(),
                reservation_id: reservation(player),
            },
            at(self.now),
            1,
        );
        self.receive(response);
        self.playing.retain(|(playing, _)| *playing != player);
        self.finished.retain(|finished| *finished != player);
    }
    fn holds(&self) -> Vec<String> {
        let holds = self.engine.v212_holds.as_ref().unwrap();
        holds.reservations().into_iter().map(Into::into).collect()
    }
    /// Horizon stored `reward` and says so.
    fn settle(&mut self, reward: &RewardEvent) {
        let response = self.engine.handle(
            Request::ProgressionCommitted {
                v: BRIDGE_VERSION,
                request_id: "committed".into(),
                reservation_id: reward.reservation_id.clone(),
                world_id: reward.world_id,
                player_id: reward.player_id,
                reward_id: reward.reward_id.clone(),
                progression: crate::progression::ProgressionSnapshot {
                    experience: 100,
                    level: 1,
                    skill_points: 0,
                },
                match_experience: 100,
                leadership: None,
                match_leadership_points: None,
                match_frago_points: None,
            },
            at(self.now),
            1,
        );
        self.receive(response);
    }
    /// The numbers of what `player` was sent, in order, repeats once.
    fn numbers(&self, player: u16) -> Vec<u16> {
        let mut numbers: Vec<_> = self
            .sent
            .iter()
            .filter(|(id, _)| *id == reservation(player))
            .map(|(_, wire)| u16::from_be_bytes([wire[0], wire[1]]))
            .filter(|number| *number != 0x000c)
            .collect();
        numbers.dedup();
        numbers
    }
}

/// The default hold, the one that opens after a delay alone, and none.
fn hold_modes() -> [LiveConfig; 3] {
    [
        Hold::GameStateThenEnter(at(1_500)),
        Hold::DelayAll(at(3_000)),
        Hold::Off,
    ]
    .map(|hold| LiveConfig {
        hold,
        ..LiveConfig::default()
    })
}

#[test]
fn finished_players_get_their_results_after_the_next_match_is_configured() {
    for config in hold_modes() {
        let hold = config.hold;
        let world = World::new();
        let mut live = Live::new(&world, config);
        live.finish_round();
        let rewards: Vec<_> = live.engine.pending_rewards.values().cloned().collect();
        assert_eq!(rewards.len(), 3, "one match result each");
        // Others were waiting: Horizon sets up the next match at once.
        live.sent.clear();
        live.configure("formation-next");
        assert_eq!(live.engine.results_cohorts.len(), 1);
        live.run(500);
        for reward in &rewards {
            live.settle(reward);
        }
        // Everything goes out with the next tick, not after a new delay.
        live.step();
        let results = [CHARACTER_STATS, STATS_COMPLETE, OBJECT_UPDATE];
        for player in 0..3 {
            assert_eq!(live.numbers(player), results, "{hold:?}, player {player}");
        }
        // A ping gets its answer at once.
        for player in 0..3 {
            live.sent.clear();
            live.send(player, &[0x02, 0x1a, 0, 0, 0, 9]);
            assert_eq!(live.numbers(player), [PING_RESPONSE], "{hold:?}");
        }
    }
}

#[test]
fn the_next_match_starts_new_holds_and_a_release_ends_them() {
    let world = World::new();
    let mut live = Live::new(&world, LiveConfig::default());
    live.finish_round();
    live.run(3_000);
    // Player 0 left its results; 1 and 2 are still there.
    live.release(0);
    live.configure("formation-next");
    assert_eq!(live.holds(), [reservation(1), reservation(2)]);
    // Player 0's person joins the next match: a new reservation, which gets
    // nothing of the game before its EnterGame.
    let claimed = live.join(3, FACTIONS[0]);
    assert!(!claimed.messages.is_empty());
    for message in &claimed.messages {
        assert_eq!(message.reservation_id, reservation(3));
        let wire = protocol::decode_hex(&message.payload_hex);
        assert!(passes(&wire), "{:02x?} before EnterGame", &wire[..2]);
    }
    assert_eq!(live.holds().len(), 3);
    live.now += 1_650;
    live.run(1_000);
    for player in [1, 2, 3] {
        live.release(player);
    }
    assert!(live.holds().is_empty(), "{:?}", live.holds());
}
