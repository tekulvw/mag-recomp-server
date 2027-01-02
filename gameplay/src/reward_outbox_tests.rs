//! SYNTHETIC database stalls: invented players and bots, no game files, and a
//! model of Horizon's settlement that keeps its receipts by reward ID.
use super::*;
use crate::acquisition_character_effects::{Request as Effect, Target};
use crate::bot_teammate_healing_tests::world as bot_world;
use crate::direct_replies::tests::within_horizon;
use crate::human_kill_reward_tests::{enable_incoming_base, fixture, hit};
use crate::progression::{MAX_REWARD_BATCH, ProgressionSnapshot, RewardKind, RewardRecipient};
use std::collections::{BTreeMap, BTreeSet};

/// Bots' first index: every index below belongs to a human.
const FIRST_BOT: u16 = 64;
const BOTS: u16 = 5;
const XP: u32 = 5;

/// `count` rewards nobody confirms, as a stalled database leaves them.
pub(crate) fn stall(engine: &mut Engine<Vec<u8>>, count: usize) {
    let recipient = RewardRecipient::from_active(people(engine).next().expect("a player")).unwrap();
    queue(engine, &recipient, count);
    assert_eq!(engine.pending_rewards.len(), count);
}

fn queue(engine: &mut Engine<Vec<u8>>, recipient: &RewardRecipient, count: usize) {
    let mut reward = recipient.event("synthetic-stalled".into(), RewardKind::EnemyFinished, 1);
    for index in 0..count {
        reward.reward_id = format!("synthetic-stalled-{index:05}");
        engine.commit_rewards(vec![reward.clone()]);
    }
}

fn people(engine: &Engine<Vec<u8>>) -> impl Iterator<Item = &Active> {
    engine.active.iter().chain(engine.peers.values())
}

/// `character` as a living player in `template`'s situation, on the team of
/// its slot.
fn join(
    engine: &mut Engine<Vec<u8>>,
    template: &Active,
    id: String,
    player: u16,
    character: Character,
) {
    let spawns = engine.spawn_catalog.as_ref().unwrap();
    let prepared = admission::PreparedAdmission {
        squad_catalog: spawns.for_squad(16 * (player % 2)).unwrap(),
        candidate: Reservation {
            session_key: format!("session-{id}"),
            access_key: format!("access-{id}"),
            id,
            world: template.reservation.world,
            player,
            account: u32::from(player) + 100,
            character,
        },
        modifiers: template.modifiers,
        shared_spawn: template.squad_spawn,
        round_number: engine.round_number,
    };
    engine.install_reserved(prepared, Duration::ZERO);
    let mut joined = engine.active.take().unwrap();
    crate::spawn_progression::ready(&mut joined);
    joined.life = template.life;
    joined.owner_fields = template.owner_fields.clone();
    joined.current_inventory_handle = template.current_inventory_handle;
    joined.spawned_loadout = template.spawned_loadout.clone();
    engine.peers.insert(joined.reservation.id.clone(), joined);
}

/// `humans` living copies of an admitted player, each with its own account, on
/// alternating teams.
fn crowd(humans: u16) -> Engine<Vec<u8>> {
    let mut engine = enable_incoming_base(fixture(), 1.);
    engine.maximum_players = 64;
    for player in 2..humans {
        let template = engine.active.take().unwrap();
        let mut character = template.reservation.character.clone();
        character.character_id = Some(u32::from(player) + 1);
        character.account_id = Some(format!("synthetic-human-account-{player}"));
        let id = format!("synthetic-crowd-{player:04}");
        join(&mut engine, &template, id, player, character);
        engine.active = Some(template);
    }
    engine
}

/// Living bots on `team`; every call is a new life.
fn respawn_bots(
    engine: &mut Engine<Vec<u8>>,
    template: &bot_registry::WorldBot,
    team: u8,
    life: u32,
) {
    let kit = people(engine)
        .next()
        .unwrap()
        .spawned_loadout
        .clone()
        .unwrap();
    for index in FIRST_BOT..FIRST_BOT + BOTS {
        let mut bot = template.clone();
        bot.target.object_index = index;
        bot.target.loadout = kit.clone();
        bot.target.squad = replication::SquadAddress::from_index(16 * u16::from(team)).unwrap();
        bot.target.runtime.as_mut().unwrap().generation = life;
        engine.bot_registry.bots.insert(index, bot);
    }
}

/// A rocket of `player` kills every bot in one callback, as a world tick does.
/// Returns the tick's direct messages.
fn rocket(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    life: u32,
    now: Duration,
) -> Vec<OutboundMessage> {
    let attacker = 0x0380_0000 | u32::from(player);
    let effects: Vec<_> = (FIRST_BOT..FIRST_BOT + BOTS)
        .map(|index| {
            (
                Target {
                    character_id: 0x0380_0000 | u32::from(index),
                    generation: life,
                    world: 1,
                },
                Effect::HospitalRocketExplosion {
                    raw_hp: 1000.,
                    from_direction: [1., 0., 0.],
                    attacker,
                    projectile_id: 0x1380_0000 | u32::from(player),
                },
            )
        })
        .collect();
    let mut native = engine.owned_acquisition_characters();
    let candidate = engine
        .prepare_acquisition_character_effects(&effects, &native, now)
        .unwrap();
    engine
        .install_acquisition_character_effects(candidate, &mut native)
        .unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum Database {
    Working,
    Stalled,
}

/// Horizon before it asked for the next full list at once: one poll a second,
/// in the order of the list, and a failure stops it.
#[derive(Default)]
struct Horizon {
    /// An account whose rewards it cannot store, and whether that stops the
    /// whole list, as it did before only the player's match was held back.
    refused: Option<String>,
    refusal_stops_the_list: bool,
    /// Every stored reward ID in the order stored.
    stored: Vec<String>,
    receipts: BTreeMap<String, (String, ProgressionSnapshot, u32)>,
    experience: BTreeMap<String, u32>,
    match_experience: BTreeMap<(String, String), u32>,
    replayed: usize,
    deferred: usize,
    uncertain: bool,
    /// What the worker sent with its answers to the acknowledgements.
    messages: Vec<OutboundMessage>,
}
impl Horizon {
    fn poll(&mut self, engine: &mut Engine<Vec<u8>>, database: Database, now: Duration) {
        let hello = engine.handle(
            Request::Hello {
                career_statistics: false,
                v: BRIDGE_VERSION,
                request_id: "synthetic-poll".into(),
            },
            now,
            1,
        );
        assert!(hello.ok, "{:?}", hello.error);
        assert!(hello.rewards.len() <= MAX_REWARD_BATCH);
        for reward in hello.rewards {
            if self.refused.as_ref() == Some(&reward.account_id) {
                if self.refusal_stops_the_list {
                    return;
                }
                continue;
            }
            if database == Database::Stalled && self.uncertain {
                return;
            }
            let (_, progression, match_experience) = self.store(&reward);
            if database == Database::Stalled {
                // The first commit of a stall is saved, but nobody hears of it.
                self.uncertain = true;
                return;
            }
            let reply = engine.handle(
                Request::ProgressionCommitted {
                    v: BRIDGE_VERSION,
                    request_id: "synthetic-ack".into(),
                    reservation_id: reward.reservation_id,
                    world_id: reward.world_id,
                    player_id: reward.player_id,
                    reward_id: reward.reward_id,
                    progression,
                    match_experience,
                    leadership: None,
                    match_leadership_points: None,
                    match_frago_points: None,
                },
                now,
                1,
            );
            // The results stream may have no room yet. The worker offers the
            // reward again, and Horizon goes on with the next one.
            if reply.error.as_deref() == Some("reward_notifications_full") {
                self.deferred += 1;
                continue;
            }
            assert!(reply.ok, "{:?}", reply.error);
            within_horizon(engine, &reply.messages);
            self.messages.extend(reply.messages);
        }
        self.uncertain = false;
    }
    fn store(&mut self, reward: &RewardEvent) -> (String, ProgressionSnapshot, u32) {
        if let Some(receipt) = self.receipts.get(&reward.reward_id) {
            self.replayed += 1;
            return receipt.clone();
        }
        let account = reward.account_id.clone();
        let total = self.experience.entry(account.clone()).or_default();
        *total += XP;
        let progression = ProgressionSnapshot {
            experience: *total,
            level: (*total / 20 + 1).min(60) as u8,
            ..Default::default()
        };
        let round = self
            .match_experience
            .entry((account.clone(), reward.match_id.clone()))
            .or_default();
        *round += XP;
        let receipt = (account, progression, *round);
        self.receipts
            .insert(reward.reward_id.clone(), receipt.clone());
        self.stored.push(reward.reward_id.clone());
        receipt
    }
}

/// One second of a busy match: two rockets of five kills each by two different
/// players, a world tick and a poll.
struct Match {
    engine: Engine<Vec<u8>>,
    horizon: Horizon,
    bot: bot_registry::WorldBot,
    life: u32,
    second: u64,
    /// Every reward ever queued, in order, whose it is and what each is owed.
    earned: Vec<String>,
    lanes: BTreeMap<String, (String, String)>,
    owed: BTreeMap<String, u32>,
    seen: BTreeSet<String>,
    notices: Vec<Value>,
    frames: Vec<OutboundMessage>,
}
impl Match {
    fn new(humans: u16) -> Self {
        let (template, medic) = bot_world(&[]);
        let mut engine = crowd(humans);
        engine.enable_world_ticks();
        Self {
            engine,
            horizon: Horizon::default(),
            bot: template.bot_registry.bots[&medic].clone(),
            life: 1,
            second: 0,
            earned: Vec::new(),
            lanes: BTreeMap::new(),
            owed: BTreeMap::new(),
            seen: BTreeSet::new(),
            notices: Vec::new(),
            frames: Vec::new(),
        }
    }
    fn release(&mut self, id: &str) {
        let reply = self.engine.handle(
            Request::Release {
                v: BRIDGE_VERSION,
                request_id: "synthetic-leave".into(),
                reservation_id: id.into(),
            },
            self.now(),
            1,
        );
        assert!(reply.ok, "{:?}", reply.error);
    }
    fn now(&self) -> Duration {
        Duration::from_secs(self.second)
    }
    fn note(&mut self) {
        for (id, _) in self.engine.reward_order.iter() {
            if self.seen.insert(id.clone()) {
                self.earned.push(id.clone());
                let reward = &self.engine.pending_rewards[id];
                let lane = (reward.account_id.clone(), reward.match_id.clone());
                self.lanes.insert(id.clone(), lane);
                *self.owed.entry(reward.account_id.clone()).or_default() += XP;
            }
        }
    }
    fn second(&mut self, fight: bool, database: Database) {
        self.second += 1;
        let now = self.now();
        for actor in self
            .engine
            .active
            .iter_mut()
            .chain(self.engine.peers.values_mut())
            .chain(
                self.engine
                    .results_cohorts
                    .values_mut()
                    .flat_map(|c| c.actors.values_mut()),
            )
        {
            actor.last_event = now;
            actor.pending_shared.clear();
        }
        let players: Vec<_> = people(&self.engine)
            .map(|a| (a.reservation.player, a.team()))
            .collect();
        for shot in 0..if fight { 2 } else { 0 } {
            let (player, team) = players[(self.second as usize * 2 + shot) % players.len()];
            self.life += 1;
            respawn_bots(&mut self.engine, &self.bot, 1 - team, self.life);
            let before = self.engine.pending_rewards.len();
            rocket(&mut self.engine, player, self.life, now);
            assert_eq!(
                self.engine.pending_rewards.len(),
                before + usize::from(BOTS),
                "five kills, five rewards"
            );
        }
        self.engine.bot_registry.bots.clear();
        let reply = self.engine.tick_world(now, 1, "synthetic-tick".into());
        assert!(reply.ok, "second {}: {:?}", self.second, reply.error);
        within_horizon(&self.engine, &reply.messages);
        self.frames.extend(reply.messages);
        self.notices.extend(self.engine.reward_backlog_notice(now));
        self.note();
        self.horizon.poll(&mut self.engine, database, now);
    }
    /// Polls until nothing waits; returns the seconds it took.
    fn recover(&mut self, fight: bool) -> usize {
        let mut seconds = 0;
        while !self.engine.pending_rewards.is_empty() || (fight && seconds == 0) {
            self.second(
                fight && self.engine.pending_rewards.len() > 64,
                Database::Working,
            );
            seconds += 1;
            assert!(seconds < 3600, "the backlog does not shrink");
        }
        seconds
    }
    /// `ids` in their order, for each player and match on its own.
    fn by_match<'a>(&'a self, ids: &'a [String]) -> BTreeMap<&'a (String, String), Vec<&'a str>> {
        let mut lanes: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for id in ids {
            lanes.entry(&self.lanes[id]).or_default().push(id.as_str());
        }
        lanes
    }
    /// Everything earned was stored exactly once, and each player's rewards of
    /// a match in order.
    fn assert_settled(&self) {
        assert_eq!(
            self.by_match(&self.horizon.stored),
            self.by_match(&self.earned)
        );
        assert_eq!(self.horizon.experience, self.owed);
        assert_eq!(self.engine.reward_backlog.dropped, 0);
    }
}

#[test]
fn a_busy_match_survives_10_60_and_300_second_stalls_and_every_reward_arrives_once() {
    for stall in [10, 60, 300] {
        let mut game = Match::new(32);
        for _ in 0..5 {
            game.second(true, Database::Working);
        }
        assert!(game.engine.pending_rewards.is_empty());
        for _ in 0..stall {
            game.second(true, Database::Stalled);
        }
        let waiting = game.engine.pending_rewards.len();
        assert_eq!(waiting, stall * 2 * usize::from(BOTS));
        assert_eq!(people(&game.engine).count(), 32, "nobody was released");
        // The fight goes on while the backlog drains.
        let seconds = game.recover(true);
        assert!(seconds > 0);
        game.assert_settled();
        assert_eq!(
            game.horizon.replayed, 1,
            "the uncertain commit was offered again"
        );
        for actor in people(&game.engine) {
            let account = actor.reservation.character.account_id.as_ref().unwrap();
            let owed = game.owed.get(account).copied().unwrap_or(0);
            assert_eq!(actor.match_experience, owed, "{account}");
        }
        // Visible while it lasts, every 30 seconds, and once when it is over.
        let events: Vec<_> = game.notices.iter().map(|n| n["event"].clone()).collect();
        if stall == 10 {
            assert!(events.is_empty());
        } else {
            assert_eq!(events.last().unwrap(), "reward_backlog_cleared");
            assert_eq!(game.notices[0]["dropped_total"], 0);
            // The oldest reward is as old as the stall while it lasts.
            let ages = game
                .notices
                .iter()
                .filter_map(|n| n["oldest_seconds"].as_u64());
            assert!(ages.max().unwrap() >= stall as u64 - 30);
            assert!(events.len() <= 2 + (stall + seconds) / 30);
        }
    }
}

#[test]
fn a_player_who_leaves_during_the_stall_still_gets_everything_earned() {
    let mut game = Match::new(32);
    let leaver = "synthetic-crowd-0009";
    for second in 0..60 {
        if second == 40 {
            game.release(leaver);
        }
        game.second(true, Database::Stalled);
    }
    assert_eq!(people(&game.engine).count(), 31);
    assert!(game.owed["synthetic-human-account-9"] > 0);
    game.recover(false);
    game.assert_settled();
}

#[test]
fn a_player_who_leaves_and_comes_back_during_the_stall_keeps_one_account_of_the_match() {
    let mut game = Match::new(32);
    let leaver = "synthetic-crowd-0009";
    for second in 0..120 {
        if second == 40 {
            game.release(leaver);
        }
        if second == 60 {
            let engine = &mut game.engine;
            let template = engine
                .active
                .take()
                .or_else(|| engine.peers.pop_first().map(|(_, actor)| actor))
                .unwrap();
            let mut character = template.reservation.character.clone();
            character.character_id = Some(10);
            character.account_id = Some("synthetic-human-account-9".into());
            join(
                &mut game.engine,
                &template,
                "synthetic-returned-0009".into(),
                9,
                character,
            );
            game.engine.active = Some(template);
        }
        game.second(true, Database::Stalled);
    }
    let earned_by = |engine: &Engine<Vec<u8>>, id: &str| {
        let rewards = engine.pending_rewards.values();
        rewards.filter(|r| r.reservation_id == id).count() as u32
    };
    let before = earned_by(&game.engine, leaver);
    let after = earned_by(&game.engine, "synthetic-returned-0009");
    assert!(before > 0 && after > 0, "{before} before, {after} after");
    game.recover(false);
    game.assert_settled();
    let back = &game.engine.peers["synthetic-returned-0009"];
    assert_eq!(back.match_experience, (before + after) * XP);
    assert_eq!(
        back.reservation.character.progression.unwrap().experience,
        (before + after) * XP
    );
}

/// Ends the round, archives it and lets everyone join the next match, as
/// Medius does while the results are still on screen.
fn next_match(game: &mut Match, winner: u8, round: u32) -> String {
    let now = game.now();
    for actor in game
        .engine
        .active
        .iter_mut()
        .chain(game.engine.peers.values_mut())
    {
        // Final statistics list the players who claimed their slot.
        actor.claimed = Some(Claimed {
            wire: vec![],
            np_identity: [0; 36],
            game_info: protocol::GameInfo {
                client_index: actor.reservation.player,
                level_name: "synthetic_arena".into(),
                start_time_ms: 0,
                attacking_faction: 1,
                defending_faction: 0,
                maximum_points: [1000, 1000],
                current_points: [0, 1000],
                game_type: 0,
            },
        });
    }
    let mut next = game.engine.round.clone();
    next.scores = Some([0, 1000].into());
    next.outcome = Some(match_flow::Outcome {
        winner,
        major: true,
        deadline: now + Duration::from_secs(5),
        finalized: false,
    });
    let results = people(&game.engine)
        .map(|actor| {
            let recipient = RewardRecipient::from_active(actor).unwrap();
            let kind = if actor.team() == winner {
                RewardKind::MatchMajorVictory
            } else {
                RewardKind::MatchMajorDefeat
            };
            recipient.event(format!("result-{}", actor.reservation.id), kind, 1)
        })
        .collect();
    let engine = &mut game.engine;
    engine
        .commit_round_update(next, results, vec![], now, 1)
        .unwrap();
    game.note();
    let engine = &mut game.engine;
    let key = engine.reward_match_id.clone().unwrap();
    engine.check_cohort_rollover().unwrap();
    engine.archive_terminal_cohort();
    engine.round_number += 1;
    let old = std::mem::take(&mut engine.results_cohorts.get_mut(&key).unwrap().actors);
    for actor in old.values() {
        let reservation = &actor.reservation;
        let id = format!("synthetic-round-{round}-{:04}", reservation.player);
        join(
            engine,
            actor,
            id,
            reservation.player,
            reservation.character.clone(),
        );
    }
    engine.active = engine.peers.pop_first().map(|(_, actor)| actor);
    engine.results_cohorts.get_mut(&key).unwrap().actors = old;
    key
}

#[test]
fn two_matches_that_end_during_a_stall_both_reach_their_final_statistics_and_results() {
    let mut game = Match::new(8);
    let mut matches = Vec::new();
    for round in 1..=2 {
        for _ in 0..60 {
            game.second(true, Database::Stalled);
        }
        let of_match = game.engine.reward_match_id.clone().unwrap();
        let mut owed = BTreeMap::<u16, u32>::new();
        let key = next_match(&mut game, 1, round);
        assert_eq!(key, of_match);
        for reward in game.engine.pending_rewards.values() {
            if reward.match_id == key {
                *owed.entry(reward.player_id).or_default() += XP;
            }
        }
        assert_eq!(owed.len(), 8, "everyone earned at least the result");
        matches.push((key, owed));
    }
    assert_ne!(matches[0].0, matches[1].0);
    // Neither shows results before its own rewards are stored.
    for _ in 0..10 {
        game.second(false, Database::Stalled);
    }
    for (key, _) in &matches {
        let cohort = &game.engine.results_cohorts[key];
        assert_eq!(cohort.actors.len(), 8);
        assert!(
            cohort
                .actors
                .values()
                .all(|a| a.end_announced && !a.results_announced)
        );
    }
    game.frames.clear();
    let mut done = [false; 2];
    for _ in 0..200 {
        game.second(false, Database::Working);
        for (index, (key, _)) in matches.iter().enumerate() {
            let waits = game
                .engine
                .pending_rewards
                .values()
                .any(|r| r.match_id == *key);
            let actors = &game.engine.results_cohorts[key].actors;
            let shown = actors.values().all(|a| a.postgame_announced);
            assert!(!(waits && actors.values().any(|a| a.results_announced)));
            // The first match does not wait for the second one's rewards.
            assert!(!shown || !waits);
            if shown && !done[index] {
                done[index] = true;
                assert!(index == 0 || done[0]);
            }
        }
    }
    assert_eq!(done, [true; 2]);
    assert!(
        game.horizon.deferred > 0,
        "a full results stream was covered"
    );
    game.assert_settled();
    for (key, owed) in &matches {
        let cohort = &game.engine.results_cohorts[key];
        for actor in cohort.actors.values() {
            let owed = owed[&actor.reservation.player];
            assert_eq!(actor.match_experience, owed);
            assert!(actor.pending_notifications.is_empty());
            // Their own final row, with the match's total, then the end mark.
            let wires: Vec<_> = game
                .frames
                .iter()
                .filter(|m| m.reservation_id == actor.reservation.id)
                .map(|m| protocol::decode_hex(&m.payload_hex))
                .collect();
            let complete = protocol::CharacterStatsComplete.encode();
            let end = wires.iter().position(|wire| *wire == complete).unwrap();
            let mut client = BTreeMap::new();
            for wire in &wires[..end] {
                read_rows(&game.engine, wire, |row, value| {
                    client.insert(row, value);
                });
            }
            let player = actor.reservation.player;
            assert_eq!(client[&(player, 2)], owed as i32, "{player}");
        }
    }
}

#[test]
fn a_round_that_ends_during_the_stall_pays_its_results_last_and_once() {
    let mut game = Match::new(32);
    for _ in 0..60 {
        game.second(true, Database::Stalled);
    }
    let mut next = game.engine.round.clone();
    next.scores = Some([0, 1000].into());
    next.outcome = Some(match_flow::Outcome {
        winner: 1,
        major: true,
        deadline: game.now() + Duration::from_secs(5),
        finalized: false,
    });
    let results: Vec<_> = people(&game.engine)
        .map(|actor| {
            let recipient = RewardRecipient::from_active(actor).unwrap();
            let kind = if actor.team() == 1 {
                RewardKind::MatchMajorVictory
            } else {
                RewardKind::MatchMajorDefeat
            };
            recipient.event(format!("result-{}", actor.reservation.id), kind, 1)
        })
        .collect();
    let now = game.now();
    game.engine
        .commit_round_update(next, results.clone(), vec![], now, 1)
        .unwrap();
    game.note();
    // Medius closes a match's ledger with the result, so it must come last.
    for _ in 0..30 {
        game.second(false, Database::Stalled);
    }
    game.recover(false);
    game.assert_settled();
    let last: BTreeSet<_> = game
        .by_match(&game.horizon.stored)
        .into_values()
        .map(|stored| *stored.last().unwrap())
        .collect();
    assert_eq!(last, results.iter().map(|r| r.reward_id.as_str()).collect());
}

/// What one client's scoreboard shows, and the last update it applied.
#[derive(Default)]
struct Client {
    rows: BTreeMap<(u16, u8), i32>,
    sequence: Option<u32>,
    updates: usize,
}
/// Every ((character, statistic), total) of a scoreboard row.
fn read_rows(engine: &Engine<Vec<u8>>, wire: &[u8], mut row: impl FnMut((u16, u8), i32)) {
    if !wire.starts_with(&[0x02, 0x04]) {
        return;
    }
    // Index, count, then a number and a total for each statistic.
    let index = u16::from_be_bytes([wire[2], wire[3]]);
    let mut bytes = wire[5..].iter();
    while let Some(&stat) = bytes.next() {
        let value = match engine.wire_profile.stat_encoding() {
            wire_profile::StatEncoding::FixedBeI32 => bytes
                .by_ref()
                .take(4)
                .fold(0, |value, byte| value << 8 | u32::from(*byte)),
            wire_profile::StatEncoding::UnsignedContinuationU32 => {
                let (mut value, mut shift) = (0, 0);
                for byte in bytes.by_ref() {
                    value |= u32::from(byte & 127) << shift;
                    shift += 7;
                    if byte & 128 == 0 {
                        break;
                    }
                }
                value
            }
        };
        row((index, stat), value as i32);
    }
}
fn receive(engine: &Engine<Vec<u8>>, clients: &mut BTreeMap<u16, Client>, m: &OutboundMessage) {
    let client = clients.entry(m.player_id).or_default();
    let wire = protocol::decode_hex(&m.payload_hex);
    read_rows(engine, &wire, |row, value| {
        let old = client.rows.insert(row, value);
        assert!(old.is_none_or(|old| old <= value), "an older row came last");
    });
    if let Ok(update) = replication::ObjectUpdate::decode_with_profile(&wire, engine.wire_profile) {
        let sequence = update.header.sequence;
        let old = client.sequence.replace(sequence);
        assert!(
            old.is_none_or(|old| sequence == old + 1),
            "{sequence} after {old:?} for {}: {}",
            m.player_id,
            m.payload_hex
        );
        client.updates += 1;
    }
}

#[test]
fn rewards_confirmed_while_death_messages_wait_never_overtake_them() {
    let mut game = Match::new(32);
    let mut clients = BTreeMap::new();
    let waiting = |engine: &Engine<Vec<u8>>| -> usize {
        people(engine).map(|a| a.pending_direct.len()).sum()
    };
    let (mut together, mut held) = (0, 0);
    let mut step = |game: &mut Match, database: Database, fight: bool| {
        game.second += 1;
        let now = game.now();
        let mut direct = Vec::new();
        if fight {
            let players: Vec<_> = people(&game.engine)
                .map(|a| (a.reservation.player, a.team()))
                .collect();
            let (player, team) = players[game.second as usize % players.len()];
            game.life += 1;
            respawn_bots(&mut game.engine, &game.bot, 1 - team, game.life);
            direct = rocket(&mut game.engine, player, game.life, now);
            assert!(direct.len() > 128, "more than one frame takes");
            game.engine.bot_registry.bots.clear();
        }
        game.note();
        let frame = game.engine.drain_world_frame(direct, 1).unwrap();
        within_horizon(&game.engine, &frame);
        for message in &frame {
            receive(&game.engine, &mut clients, message);
        }
        let behind: BTreeSet<_> = people(&game.engine)
            .filter(|a| !a.pending_direct.is_empty())
            .map(|a| a.reservation.id.clone())
            .collect();
        let before = waiting(&game.engine);
        game.horizon.poll(&mut game.engine, database, now);
        together += usize::from(!behind.is_empty() && database == Database::Working);
        held += waiting(&game.engine) - before;
        for message in std::mem::take(&mut game.horizon.messages) {
            assert!(!behind.contains(&message.reservation_id));
            receive(&game.engine, &mut clients, &message);
        }
        // The rest of the second's frames.
        for _ in 1..20 {
            let frame = game.engine.drain_world_frame(Vec::new(), 1).unwrap();
            within_horizon(&game.engine, &frame);
            for message in &frame {
                receive(&game.engine, &mut clients, message);
            }
        }
    };
    for _ in 0..60 {
        step(&mut game, Database::Stalled, true);
    }
    for _ in 0..20 {
        step(&mut game, Database::Working, true);
    }
    while !game.engine.pending_rewards.is_empty()
        || people(&game.engine)
            .any(|a| !a.pending_direct.is_empty() || !a.pending_shared.is_empty())
    {
        step(&mut game, Database::Working, false);
    }
    assert!(together >= 10 && held > 0, "{together} polls, {held} held");
    game.assert_settled();
    // Every scoreboard ends at the truth: kills and match experience.
    for (reader, client) in &clients {
        assert!(client.updates > 0, "{reader}");
        for actor in people(&game.engine) {
            let player = actor.reservation.player;
            let kills = actor.reward_statistics.get(&10).copied();
            assert_eq!(client.rows.get(&(player, 10)).copied(), kills, "{reader}");
        }
        let own = people(&game.engine)
            .find(|a| a.reservation.player == *reader)
            .unwrap();
        let experience = client.rows.get(&(*reader, 2)).copied().unwrap_or(0);
        assert_eq!(experience as u32, own.match_experience, "{reader}");
    }
    assert_eq!(clients.len(), 32);
}

#[test]
fn one_blocked_player_with_200_rewards_does_not_slow_down_63_others() {
    let blocked = "synthetic-human-account-9";
    for older_horizon in [false, true] {
        let mut game = Match::new(64);
        let player = &game.engine.peers["synthetic-crowd-0009"];
        let recipient = RewardRecipient::from_active(player).unwrap();
        queue(&mut game.engine, &recipient, 200);
        game.note();
        game.horizon.refused = Some(blocked.into());
        game.horizon.refusal_stops_the_list = older_horizon;
        let waiting = |game: &Match| {
            let rewards = game.engine.pending_rewards.values();
            rewards.filter(|r| r.account_id != blocked).count()
        };
        // Everyone fights for longer than Horizon would need to fill its list
        // with the blocked player's rewards alone.
        for _ in 0..64 {
            game.second(true, Database::Working);
            if !older_horizon {
                assert_eq!(waiting(&game), 0, "stored in the second it was earned");
            }
        }
        if older_horizon {
            // It stops at the refused reward wherever that stands in the list.
            // The worker alone cannot help there, and nothing is lost.
            assert!(waiting(&game) > 0);
        } else {
            // A backlog drains with all places but the blocked player's one.
            for _ in 0..60 {
                game.second(true, Database::Stalled);
            }
            let (backlog, mut seconds) = (waiting(&game), 0);
            while waiting(&game) > 0 {
                game.second(false, Database::Working);
                seconds += 1;
            }
            assert_eq!(seconds, backlog.div_ceil(MAX_REWARD_BATCH - 1));
        }
        let kept = game.engine.pending_rewards.values();
        assert!(kept.filter(|r| r.account_id == blocked).count() > 200);
        game.horizon.refused = None;
        game.recover(false);
        game.assert_settled();
    }
}

/// The list as its definition says, worked out from the whole queue.
fn fair_list(engine: &Engine<Vec<u8>>) -> Vec<RewardEvent> {
    let mut depths = BTreeMap::new();
    let mut waiting: Vec<_> = engine
        .reward_order
        .iter()
        .enumerate()
        .map(|(position, (id, _))| {
            let reward = &engine.pending_rewards[id];
            let depth: &mut usize = depths
                .entry((&reward.account_id, &reward.match_id))
                .or_default();
            *depth += 1;
            (*depth, position, reward.clone())
        })
        .collect();
    waiting.sort_by_key(|(depth, position, _)| (*depth, *position));
    waiting.truncate(MAX_REWARD_BATCH);
    waiting.sort_by_key(|(_, position, _)| *position);
    waiting.into_iter().map(|(_, _, reward)| reward).collect()
}

#[test]
fn every_list_shares_its_places_among_the_players_and_matches_that_wait() {
    // From one player alone to more players and matches than places.
    for (players, matches) in [(1, 1), (3, 1), (20, 2), (50, 3)] {
        let mut engine = crowd(2);
        let recipient = RewardRecipient::from_active(engine.active.as_ref().unwrap()).unwrap();
        // A fixed sequence of numbers that looks random.
        let mut state = 7u32;
        let mut pick = move |below: usize| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as usize % below
        };
        let mut reward = recipient.event(String::new(), RewardKind::EnemyKilled, 1);
        let mut add =
            |engine: &mut Engine<Vec<u8>>, id: String, pick: &mut dyn FnMut(usize) -> usize| {
                // Low numbers earn more.
                let player = pick(players).min(pick(players));
                reward.reward_id = id;
                reward.character_id = player as u32 + 1;
                reward.account_id = format!("synthetic-human-account-{player}");
                reward.match_id = format!("synthetic-match-{:04}", pick(matches));
                engine.commit_rewards(vec![reward.clone()]);
            };
        for step in 0..600 {
            add(&mut engine, format!("reward-{step}"), &mut pick);
            // A callback that is taken back, and one that is put back again.
            let before = engine.reward_order.clone();
            let stage = Stage::capture(&engine);
            for index in 0..pick(4) {
                add(&mut engine, format!("staged-{step}-{index}"), &mut pick);
            }
            let after = engine.reward_order.clone();
            let staged = stage.advanced(&engine);
            stage.install(&mut engine);
            assert_eq!(engine.reward_order, before);
            if step % 2 == 0 {
                staged.install(&mut engine);
                assert_eq!(engine.reward_order, after);
            }
            let list = engine.pending_reward_batch();
            assert_eq!(list, fair_list(&engine), "step {step}");
            assert_eq!(list.len(), engine.reward_order.len().min(MAX_REWARD_BATCH));
            // Horizon stores any of them.
            for _ in 0..pick(4).min(list.len()) {
                let stored = &list[pick(list.len())];
                // The same one may be picked twice.
                if engine.pending_rewards.remove(&stored.reward_id).is_some() {
                    engine.reward_order.remove(stored);
                }
            }
        }
        while let Some(stored) = engine.pending_reward_batch().first() {
            engine.pending_rewards.remove(&stored.reward_id);
            engine.reward_order.remove(stored);
        }
        assert!(engine.pending_rewards.is_empty());
        let empty = Order {
            next: engine.reward_order.next,
            ..Default::default()
        };
        assert_eq!(engine.reward_order, empty, "the index keeps nothing");
    }
}

#[test]
fn a_full_queue_loses_only_new_ordinary_rewards_and_says_so() {
    let mut engine = crowd(2);
    stall(&mut engine, MAX_PENDING_REWARDS);
    let oldest = engine.pending_reward_batch();
    // The kill happens, for the player and for a rocket in a world tick.
    hit(&mut engine, 10, 1000).unwrap();
    assert!(matches!(
        engine.peers["synthetic-reservation-0000"].life,
        CharacterLife::Incapacitated { .. }
    ));
    let shooter = engine.active.as_ref().unwrap();
    assert_eq!(shooter.reward_statistics.get(&10), Some(&1));
    let (player, team) = (shooter.reservation.player, shooter.team());
    let (template, medic) = bot_world(&[]);
    let bot = template.bot_registry.bots[&medic].clone();
    respawn_bots(&mut engine, &bot, 1 - team, 7);
    rocket(&mut engine, player, 7, Duration::from_secs(2));
    assert!((FIRST_BOT..FIRST_BOT + BOTS).all(|i| engine.bot_registry.bots[&i].health == 0));
    assert_eq!(engine.pending_rewards.len(), MAX_PENDING_REWARDS);
    assert_eq!(engine.reward_order.len(), MAX_PENDING_REWARDS);
    assert_eq!(engine.pending_reward_batch(), oldest);
    let notice = engine
        .reward_backlog_notice(Duration::from_secs(2))
        .unwrap();
    assert_eq!(notice["event"], "reward_backlog");
    assert_eq!(notice["dropped"], 1 + u64::from(BOTS));
    // Losses in between are added up in the next line.
    let recipient = RewardRecipient::from_active(engine.active.as_ref().unwrap()).unwrap();
    engine.commit_rewards(vec![recipient.event(
        "late".into(),
        RewardKind::EnemyKilled,
        1,
    )]);
    assert_eq!(engine.reward_backlog_notice(Duration::from_secs(31)), None);
    let notice = engine
        .reward_backlog_notice(Duration::from_secs(32))
        .unwrap();
    assert_eq!(
        (&notice["dropped"], &notice["dropped_total"]),
        (&json!(1), &json!(7))
    );
    // Match results have their own room.
    let result = recipient.event("result".into(), RewardKind::MatchMajorVictory, 1);
    engine.commit_rewards(vec![result.clone()]);
    assert_eq!(
        engine.reward_order.iter().last().unwrap().0,
        result.reward_id
    );
}

#[test]
fn a_kill_rolled_back_inside_an_effect_takes_only_its_own_reward_with_it() {
    // With room to spare, with room for one more, and with none.
    for (waiting, stored) in [
        (3, 1),
        (MAX_PENDING_REWARDS - 1, 1),
        (MAX_PENDING_REWARDS, 0),
    ] {
        let mut engine = crowd(2);
        stall(&mut engine, waiting);
        let shooter = engine.active.as_ref().unwrap();
        let (player, team) = (shooter.reservation.player, shooter.team());
        let (template, medic) = bot_world(&[]);
        let bot = template.bot_registry.bots[&medic].clone();
        respawn_bots(&mut engine, &bot, 1 - team, 1);
        let kill = |engine: &mut Engine<Vec<u8>>, states: &mut BTreeMap<u32, _>, index: u16| {
            let id = 0x0380_0000 | u32::from(index);
            let target = Target {
                character_id: id,
                generation: 1,
                world: 1,
            };
            let effect = Effect::HospitalRocketExplosion {
                raw_hp: 1000.,
                from_direction: [1., 0., 0.],
                attacker: 0x0380_0000 | u32::from(player),
                projectile_id: 0x1380_0000 | u32::from(player),
            };
            let state = states.get_mut(&id).unwrap();
            let plan = engine
                .plan_acquisition_character_effect(target, effect, *state, Duration::from_secs(1))
                .unwrap();
            let audit = plan.audit().clone();
            let messages = engine
                .commit_acquisition_character_effect(plan, state)
                .unwrap();
            (audit, messages)
        };
        let mut native = engine.owned_acquisition_characters();
        let candidate = engine
            .prepare_acquisition_character_callback(
                &native,
                Duration::from_secs(1),
                |engine, native| {
                    let (audit, messages) = kill(engine, native, FIRST_BOT);
                    let kept = engine.reward_order.clone();
                    let lost = engine.reward_backlog.dropped;
                    let savepoint = engine.character_effect_savepoint();
                    kill(engine, &mut native.clone(), FIRST_BOT + 1);
                    assert!(
                        engine.reward_order.len() + engine.reward_backlog.dropped as usize
                            > kept.len() + lost as usize
                    );
                    engine.restore_character_effect_savepoint(savepoint)?;
                    assert_eq!(engine.reward_order, kept);
                    assert_eq!(engine.reward_backlog.dropped, lost);
                    Ok((vec![audit], messages))
                },
            )
            .unwrap();
        assert_eq!(engine.pending_rewards.len(), waiting, "only prepared");
        engine
            .install_acquisition_character_effects(candidate, &mut native)
            .unwrap();
        assert_eq!(engine.bot_registry.bots[&FIRST_BOT].health, 0);
        assert!(engine.bot_registry.bots[&(FIRST_BOT + 1)].health > 0);
        assert_eq!(engine.reward_order.len(), waiting + stored);
        assert_eq!(engine.pending_rewards.len(), waiting + stored);
        assert_eq!(engine.reward_backlog.dropped as usize, 1 - stored);
        let shooter = engine.active.as_ref().unwrap();
        assert_eq!(shooter.reward_statistics.get(&10), Some(&1));
    }
}

#[test]
fn an_abandoned_effect_callback_leaves_the_queue_and_its_losses_as_they_were() {
    for (waiting, kept) in [(3, 5), (MAX_PENDING_REWARDS - 2, 2)] {
        let mut engine = crowd(2);
        stall(&mut engine, waiting);
        let recipient = RewardRecipient::from_active(engine.active.as_ref().unwrap()).unwrap();
        let outer = Stage::capture(&engine);
        for index in 0..5 {
            let id = format!("staged-{index}");
            engine.commit_rewards(vec![recipient.event(id, RewardKind::EnemyKilled, 1)]);
        }
        let staged: Vec<_> = engine.reward_order.iter().skip(waiting).cloned().collect();
        let after = outer.advanced(&engine);
        outer.install(&mut engine);
        assert_eq!(engine.reward_order.len(), waiting);
        assert_eq!(engine.pending_rewards.len(), waiting);
        assert_eq!(engine.reward_backlog.dropped, 0);
        after.install(&mut engine);
        assert_eq!(staged.len(), kept);
        assert!(engine.reward_order.iter().skip(waiting).eq(&staged));
        assert_eq!(engine.pending_rewards.len(), waiting + kept);
        assert_eq!(engine.reward_backlog.dropped, 5 - kept as u64);
    }
}

/// Not a check, a measurement: `cargo test --release -- --ignored --nocapture`.
#[test]
#[ignore = "prints timings"]
fn cost_of_a_list() {
    for (waiting, players, matches) in [
        (32, 32, 1),
        (MAX_PENDING_REWARDS, 1, 1),
        (MAX_PENDING_REWARDS, 64, 1),
        (MAX_PENDING_REWARDS, 256, 1),
        (MAX_PENDING_REWARDS, 256, 4),
    ] {
        let mut engine = crowd(2);
        let recipient = RewardRecipient::from_active(engine.active.as_ref().unwrap()).unwrap();
        let mut reward = recipient.event(String::new(), RewardKind::EnemyKilled, 1);
        for index in 0..waiting {
            reward.reward_id = format!("synthetic-stalled-{index:05}");
            reward.character_id = (index % players) as u32 + 1;
            reward.match_id = format!("synthetic-match-{:04}", index * matches / waiting);
            engine.commit_rewards(vec![reward.clone()]);
        }
        let rounds = 200;
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            std::hint::black_box(engine.pending_reward_batch());
        }
        let list = start.elapsed() / rounds;
        let (mut removal, mut removed) = (Duration::ZERO, 0);
        while removed < 1000 && !engine.pending_rewards.is_empty() {
            for stored in engine.pending_reward_batch() {
                let start = std::time::Instant::now();
                engine.reward_order.remove(&stored);
                removal += start.elapsed();
                engine.pending_rewards.remove(&stored.reward_id);
                removed += 1;
            }
        }
        println!(
            "{waiting} waiting for {players} players in {matches} matches: list {list:?}, removal {:?}",
            removal / removed
        );
    }
}

/// Not a check, a measurement: `cargo test --release -- --ignored --nocapture`.
#[test]
#[ignore = "prints timings"]
fn cost_of_a_long_queue() {
    for waiting in [0, 256, MAX_PENDING_REWARDS] {
        let mut game = Match::new(32);
        stall(&mut game.engine, waiting);
        let (team, rounds) = (people(&game.engine).next().unwrap().team(), 100);
        let player = people(&game.engine).next().unwrap().reservation.player;
        let (mut rockets, mut ticks) = (Duration::ZERO, Duration::ZERO);
        for life in 1..=rounds {
            respawn_bots(&mut game.engine, &game.bot, 1 - team, life);
            let start = std::time::Instant::now();
            rocket(&mut game.engine, player, life, Duration::from_secs(1));
            rockets += start.elapsed();
            game.engine.bot_registry.bots.clear();
            for actor in game
                .engine
                .active
                .iter_mut()
                .chain(game.engine.peers.values_mut())
            {
                actor.pending_shared.clear();
            }
            let start = std::time::Instant::now();
            let reply = game
                .engine
                .tick_world(Duration::from_secs(1), 1, "synthetic-tick".into());
            ticks += start.elapsed();
            assert!(reply.ok, "{:?}", reply.error);
        }
        println!(
            "{waiting} waiting: rocket {:?}, tick {:?}",
            rockets / rounds,
            ticks / rounds
        );
    }
}
