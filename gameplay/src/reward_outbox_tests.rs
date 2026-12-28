//! SYNTHETIC database stalls: invented players and bots, no game files, and a
//! model of Horizon's settlement that keeps its receipts by reward ID.
use super::*;
use crate::acquisition_character_effects::{Request as Effect, Target};
use crate::bot_teammate_healing_tests::world as bot_world;
use crate::human_kill_reward_tests::{enable_incoming_base, fixture, hit};
use crate::progression::{MAX_REWARD_BATCH, ProgressionSnapshot, RewardKind, RewardRecipient};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Bots' first index: every index below belongs to a human.
const FIRST_BOT: u16 = 64;
const BOTS: u16 = 5;
const XP: u32 = 5;

/// `count` rewards nobody confirms, as a stalled database leaves them.
pub(crate) fn stall(engine: &mut Engine<Vec<u8>>, count: usize) {
    let recipient = RewardRecipient::from_active(people(engine).next().expect("a player")).unwrap();
    let mut reward = recipient.event("synthetic-stalled".into(), RewardKind::EnemyFinished, 1);
    for index in 0..count {
        reward.reward_id = format!("synthetic-stalled-{index:05}");
        engine.commit_rewards(vec![reward.clone()]);
    }
    assert_eq!(engine.pending_rewards.len(), count);
}

fn people(engine: &Engine<Vec<u8>>) -> impl Iterator<Item = &Active> {
    engine.active.iter().chain(engine.peers.values())
}

/// `humans` living copies of an admitted player, each with its own account, on
/// alternating teams.
fn crowd(humans: u16) -> Engine<Vec<u8>> {
    let mut engine = enable_incoming_base(fixture(), 1.);
    engine.maximum_players = 64;
    let squads = [0, 16].map(|squad| {
        Arc::new(
            engine
                .spawn_catalog
                .as_ref()
                .unwrap()
                .for_squad(squad)
                .unwrap(),
        )
    });
    for player in 2..humans {
        let template = engine.active.take().unwrap();
        let mut character = template.reservation.character.clone();
        character.character_id = Some(u32::from(player) + 1);
        character.account_id = Some(format!("synthetic-human-account-{player}"));
        let prepared = admission::PreparedAdmission {
            candidate: Reservation {
                id: format!("synthetic-crowd-{player:04}"),
                world: template.reservation.world,
                player,
                account: u32::from(player) + 100,
                session_key: format!("synthetic-session-{player}"),
                access_key: format!("synthetic-access-{player}"),
                character,
            },
            modifiers: template.modifiers,
            squad_catalog: squads[usize::from(player % 2)].as_ref().clone(),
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
fn rocket(engine: &mut Engine<Vec<u8>>, player: u16, life: u32, now: Duration) {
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
        .unwrap();
}

#[derive(Clone, Copy, PartialEq)]
enum Database {
    Working,
    Stalled,
}

/// Horizon: one poll a second, oldest reward first, stop at the first failure.
#[derive(Default)]
struct Horizon {
    /// Every stored reward ID in the order stored.
    stored: Vec<String>,
    receipts: BTreeMap<String, (String, ProgressionSnapshot, u32)>,
    experience: BTreeMap<String, u32>,
    match_experience: BTreeMap<(String, String), u32>,
    replayed: usize,
    uncertain: bool,
}
impl Horizon {
    fn poll(&mut self, engine: &mut Engine<Vec<u8>>, database: Database, now: Duration) {
        let hello = engine.handle(
            Request::Hello {
                v: BRIDGE_VERSION,
                request_id: "synthetic-poll".into(),
            },
            now,
            1,
        );
        assert!(hello.ok, "{:?}", hello.error);
        assert!(hello.rewards.len() <= MAX_REWARD_BATCH);
        for reward in hello.rewards {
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
            assert!(reply.ok, "{:?}", reply.error);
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
    /// Every reward ever queued, in order, and who earned it.
    earned: Vec<String>,
    owed: BTreeMap<String, u32>,
    seen: BTreeSet<String>,
    notices: Vec<Value>,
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
            owed: BTreeMap::new(),
            seen: BTreeSet::new(),
            notices: Vec::new(),
        }
    }
    fn now(&self) -> Duration {
        Duration::from_secs(self.second)
    }
    fn note(&mut self) {
        for id in &self.engine.reward_order {
            if self.seen.insert(id.clone()) {
                self.earned.push(id.clone());
                let reward = &self.engine.pending_rewards[id];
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
    /// Everything earned was stored exactly once and in order.
    fn assert_settled(&self) {
        assert_eq!(self.horizon.stored, self.earned);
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
            let reply = game.engine.handle(
                Request::Release {
                    v: BRIDGE_VERSION,
                    request_id: "synthetic-leave".into(),
                    reservation_id: leaver.into(),
                },
                game.now(),
                1,
            );
            assert!(reply.ok, "{:?}", reply.error);
        }
        game.second(true, Database::Stalled);
    }
    assert_eq!(people(&game.engine).count(), 31);
    assert!(game.owed["synthetic-human-account-9"] > 0);
    game.recover(false);
    game.assert_settled();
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
    let last: BTreeSet<_> = game.horizon.stored.iter().rev().take(32).collect();
    assert_eq!(last, results.iter().map(|r| &r.reward_id).collect());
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
    assert_eq!(engine.reward_order.back(), Some(&result.reward_id));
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
