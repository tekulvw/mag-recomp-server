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
        live.play([0, 1, 2]);
        live
    }
    /// Horizon selects the next match, which archives a finished one.
    fn select(&mut self, formation: &str) {
        self.control(Request::SelectMatchProfile {
            v: BRIDGE_VERSION,
            request_id: "select".into(),
            formation_id: formation.into(),
            profile_id: "escalation-synthetic".into(),
        });
    }
    fn configure(&mut self, formation: &str) {
        self.select(formation);
        self.control(Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "configure".into(),
            minimum_players: 3,
            minimum_players_per_team: [1, 1, 1].into(),
            maximum_players: 32,
            application_id: 20231,
            protocol: Some(1793),
        });
    }
    fn control(&mut self, request: Request) {
        let response = self.engine.handle(request, at(self.now), 1);
        self.receive(response);
    }
    /// Three players join together and the first asks to spawn.
    fn play(&mut self, players: [u16; 3]) {
        for (player, faction) in players.into_iter().zip(FACTIONS) {
            self.join(player, faction);
        }
        self.now += 1_650;
        self.run(3_000);
        for (message, body) in [
            (
                crate::protocol_v212::Message::CharacterSpawnSelection,
                &0u16.to_be_bytes()[..],
            ),
            (crate::protocol_v212::Message::ConfirmRespawn, &[]),
        ] {
            self.send(players[0], &renumbered(message, body));
        }
    }
    /// The round starts, and `ms` of its clock are left.
    fn run_to_last(&mut self, ms: u32) {
        let limit = self.now + 60_000;
        let started = |live: &Self| live.engine.escalation.as_ref().unwrap().game().started_ms();
        while started(self).is_none() {
            assert!(self.now < limit, "the round did not start");
            self.step();
        }
        let end = started(self).unwrap() + CLOCK_MS;
        self.run(u64::from(end - ms) - self.now);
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

#[test]
fn an_expired_players_hold_ends_alone() {
    let world = World::new();
    let mut live = Live::new(&world, LiveConfig::default());
    live.finish_round();
    live.configure("formation-next");
    assert_eq!(live.holds().len(), 3);
    // Player 1 goes silent; the others still ask for the time.
    live.finished.retain(|player| *player != 1);
    live.run(121_000);
    assert_eq!(live.holds(), [reservation(0), reservation(2)]);
}

/// A player was loading when its match ended: ready for updates, but its
/// EnterGame comes after Horizon selected (and perhaps configured) the next.
#[test]
fn a_player_entering_after_its_match_was_archived_gets_the_results() {
    for config in hold_modes() {
        for configured in [false, true] {
            let case = format!("{:?}, next match configured: {configured}", config.hold);
            let world = World::new();
            let hold = config.hold;
            let mut live = Live::new(
                &world,
                LiveConfig {
                    hold,
                    ..LiveConfig::default()
                },
            );
            live.run_to_last(1_000);
            let claimed = claim(&mut live.engine, 3, FACTIONS[0], live.now);
            live.receive(claimed);
            live.send(3, &[0x00, 0x06, 0x80]);
            live.finish_round();
            live.finished.push(3);
            let rewards: Vec<_> = live.engine.pending_rewards.values().cloned().collect();
            if configured {
                live.configure("formation-next");
            } else {
                live.select("formation-next");
            }
            for reward in &rewards {
                live.settle(reward);
            }
            live.run(500);
            if matches!(hold, Hold::GameStateThenEnter(_)) {
                assert!(!live.numbers(3).contains(&CHARACTER_STATS), "{case}");
            }
            live.send(3, &[0x00, 0x07]);
            live.run(3_000);
            let numbers = live.numbers(3);
            let results = [CHARACTER_STATS, STATS_COMPLETE, OBJECT_UPDATE];
            assert!(numbers.ends_with(&results), "{case}: {numbers:04x?}");
            live.sent.clear();
            live.send(3, &[0x02, 0x1a, 0, 0, 0, 9]);
            assert_eq!(live.numbers(3), [PING_RESPONSE], "{case}");
            if !configured {
                continue;
            }
            // It is no part of the next match and gets nothing of it.
            live.sent.clear();
            live.play([4, 5, 6]);
            live.run_to_last(5_000);
            assert!(live.numbers(4).contains(&OBJECT_UPDATE), "{case}");
            assert!(
                live.numbers(3).is_empty(),
                "{case}: {:04x?}",
                live.numbers(3)
            );
            let playing = live.engine.peers.len() + usize::from(live.engine.active.is_some());
            assert_eq!(playing, 3, "{case}");
        }
    }
}

/// EnterGame alone opens nothing: as in a running match, the player must have
/// reported ready first.
#[test]
fn entering_unready_after_the_match_was_archived_opens_no_hold() {
    let world = World::new();
    let mut live = Live::new(&world, LiveConfig::default());
    live.run_to_last(1_000);
    let claimed = claim(&mut live.engine, 3, FACTIONS[0], live.now);
    live.receive(claimed);
    live.finish_round();
    live.finished.push(3);
    live.configure("formation-next");
    live.sent.clear();
    live.send(3, &[0x00, 0x07]);
    live.send(3, &[0x02, 0x1a, 0, 0, 0, 9]);
    live.run(3_000);
    assert!(live.numbers(3).is_empty(), "{:04x?}", live.numbers(3));
}

#[test]
fn unacknowledged_final_award_cannot_hold_other_players_results() {
    for archive in [false, true] {
        let world = World::new();
        let mut live = Live::new(&world, LiveConfig::default());
        live.engine.award_catalog = Some(
            serde_json::from_value(json!([
                {"id":1,"scope":"match","stat":89,"threshold":1,"cash":55,"xp":5,"mode":"any"}
            ]))
            .unwrap(),
        );
        for player in 0..3 {
            actor_mut(&mut live.engine, player).award_career = Some(Default::default());
        }
        live.finish_round();
        let rewards = live.engine.pending_reward_batch();
        assert_eq!(rewards.len(), 3);
        if archive {
            live.configure("formation-next");
        }
        live.sent.clear();
        // Horizon never ACKs a refused award. Keep the same pending row for retry.
        for reward in rewards.iter().filter(|r| r.player_id != 0) {
            live.settle(reward);
        }
        live.run(500);
        assert_eq!(live.engine.pending_reward_batch().len(), 1);
        for player in [1, 2] {
            let numbers = live.numbers(player);
            assert!(
                numbers.contains(&STATS_COMPLETE),
                "{archive} {numbers:04x?}"
            );
            assert!(numbers.contains(&0x025d));
        }
        assert!(!live.numbers(0).contains(&0x025d));
        live.sent.clear();
        live.settle(rewards.iter().find(|r| r.player_id == 0).unwrap());
        live.run(500);
        assert!(live.numbers(0).contains(&STATS_COMPLETE));
        assert!(live.numbers(0).contains(&0x025d));
        assert!(!live.numbers(1).contains(&STATS_COMPLETE));
    }
}
