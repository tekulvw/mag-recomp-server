//! Escalation's rules wired toward the engine (docs/escalation-gameplay.md).
//!
//! [`EscalationMatch`] is what an Escalation world runs: the per-map
//! [`Config`], the rules machine ([`Escalation`]) and the per-character
//! tallies its statistics need. Each call returns a [`Step`] in engine terms:
//! the objectives to publish (2.12 StateActor fields), absolute score changes
//! with their ScoreChange reason, statistic credits (0x84–0x89), the outcome
//! and the bridge records.
//!
//! Engine hooks this uses: `OutcomeRule::FirstToZero` (the zero outcome and
//! the terminal reason) and `match_flow::Outcome` (the round outcome the
//! shared round publication sends). `events/escalation.rs` runs it in the
//! engine: the match is built when a three-team world configures (from the
//! profile's `escalation_config`), ticks with the round clock, takes client
//! and bot objective requests and kills, and publishes its steps.
#![cfg_attr(not(test), allow(dead_code))] // `helicopter_spawn` and `destroy_bunker` wait for their level triggers.

use crate::{
    escalation_config::{Config, Token},
    escalation_objectives::{Action, Actor, PointState, Published},
    escalation_rules::{Escalation, Event, Outcome},
    match_flow::{self, OutcomeRule},
    protocol::ScoreChangeReason,
    spawn_catalog::MatchProfile,
    teams::{PerTeam, TeamCount},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

/// The 2.12 Escalation character statistics.
pub mod stat {
    /// +1 to the character whose capture made their team escalate.
    pub const PRIMARY_OBJECTIVE_SECURED: u8 = 0x84;
    /// +1 to the character who completed a capture of D from its holder.
    pub const PRIMARY_OBJECTIVE_DESECURED: u8 = 0x85;
    /// +1 once a match, when the character has killed the threshold of each
    /// enemy faction. (inferred: a count, not a running kill total; Q9)
    pub const ENEMY_FACTION_KILLER: u8 = 0x86;
    /// +1 to each member of a team that won within the quick-victory time.
    pub const QUICK_VICTORY: u8 = 0x87;
    /// +1 to the match's MVP. (inferred: see [`super::EscalationMatch::results`])
    pub const MVP: u8 = 0x88;
    /// +1 each time a character earns Enemy Faction Killer. (inferred)
    pub const EFK_RIBBONS: u8 = 0x89;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatCredit {
    pub character: u16,
    pub stat: u8,
    pub amount: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScoreUpdate {
    pub team: u8,
    pub points: i16,
    pub reason: ScoreChangeReason,
}

/// What one call changed, in the order it happened.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub objectives: Vec<(Token, Published)>,
    /// Attributed entry callbacks, including intermediate transitions in one tick.
    pub objective_entries: Vec<(Token, crate::escalation_objectives::Entry)>,
    pub scores: Vec<ScoreUpdate>,
    pub stats: Vec<StatCredit>,
    pub outcome: Option<Outcome>,
    pub records: Vec<Value>,
}

#[derive(Clone, Copy, Debug)]
struct Tally {
    enemy_kills: PerTeam<u32>,
    secured: u32,
    desecured: u32,
    enemy_faction_killer: bool,
}
impl Default for Tally {
    fn default() -> Self {
        Self {
            enemy_kills: PerTeam::filled(TeamCount::THREE, 0),
            secured: 0,
            desecured: 0,
            enemy_faction_killer: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct EscalationMatch {
    game: Escalation,
    tallies: BTreeMap<u16, Tally>,
    results_given: bool,
}

impl EscalationMatch {
    /// The match for the selected world; the file must belong to its map and
    /// profile (an Escalation profile with three teams).
    pub fn new(
        config: &Config,
        map_name: &str,
        profile: &MatchProfile,
    ) -> Result<Self, &'static str> {
        config.validate_match(map_name, profile)?;
        Ok(Self {
            game: Escalation::new(config),
            tallies: BTreeMap::new(),
            results_given: false,
        })
    }

    pub fn game(&self) -> &Escalation {
        &self.game
    }
    /// The round scores the shared round publication carries.
    pub fn round_scores(&self) -> PerTeam<i16> {
        self.game.scores()
    }
    /// Every objective's StateActor, for a joining client's initial objects.
    pub fn snapshot(&self) -> Vec<(Token, Published)> {
        self.game.published().collect()
    }

    /// Hold A, B or C for a team from the round's start and after each reset
    /// (the 2.12 test lever); see [`Escalation::set_prehold`].
    pub fn set_prehold(&mut self, holds: Vec<(u8, Token)>) -> Result<(), &'static str> {
        self.game.set_prehold(holds)
    }

    pub fn start(&mut self, now_ms: u32) -> Result<Step, &'static str> {
        let events = self.game.start(now_ms)?;
        // The prehold's holds (a test lever) follow the start.
        let mut step = self.step(events, now_ms);
        step.records.insert(
            0,
            json!({"op":"escalation_started","timestamp_ms":now_ms,
                "scores":self.game.scores(),"clock_ms":self.game.rules().clock_ms}),
        );
        Ok(step)
    }

    /// A player's capture, stop or release of A, B, C or D.
    pub fn request(
        &mut self,
        token: Token,
        action: Action,
        actor: Actor,
        in_range: bool,
        now_ms: u32,
    ) -> Result<Step, &'static str> {
        let events = self.game.request(token, action, actor, in_range, now_ms)?;
        Ok(self.step(events, now_ms))
    }

    pub fn tick(&mut self, now_ms: u32, is_current: impl Fn(Actor) -> bool) -> Step {
        let events = self.game.tick(now_ms, is_current);
        self.step(events, now_ms)
    }

    /// Advance with a contact check for the particular held point.
    pub fn tick_with_contact(
        &mut self,
        now_ms: u32,
        is_current: impl Fn(Token, Actor) -> bool,
    ) -> Step {
        let events = self.game.tick_with_contact(now_ms, is_current);
        self.step(events, now_ms)
    }

    /// The level (or an operator setting) moved a helicopter forward spawn.
    pub fn helicopter_spawn(
        &mut self,
        token: Token,
        state: PointState,
        owner: Option<u8>,
        now_ms: u32,
    ) -> Result<Step, &'static str> {
        let events = self
            .game
            .set_helicopter_spawn(token, state, owner, now_ms)?;
        Ok(self.step(events, now_ms))
    }

    /// A base's bunker was destroyed; its forward spawn closes. Nothing in
    /// Escalation destroys one yet (see [`Escalation::destroy_bunker`]).
    pub fn destroy_bunker(&mut self, token: Token, now_ms: u32) -> Result<Step, &'static str> {
        let events = self.game.destroy_bunker(token, now_ms)?;
        Ok(self.step(events, now_ms))
    }

    /// `killer` (of `killer_team`) killed a member of `victim_team`. Kills of
    /// teammates and kills after the round is decided do not count.
    pub fn kill(&mut self, killer: u16, killer_team: u8, victim_team: u8) -> Step {
        let mut step = Step::default();
        if self.game.outcome().is_some()
            || self.game.started_ms().is_none()
            || killer_team == victim_team
            || !TeamCount::THREE.contains(killer_team)
            || !TeamCount::THREE.contains(victim_team)
        {
            return step;
        }
        let threshold = self.game.rules().enemy_faction_min_kills;
        let tally = self.tallies.entry(killer).or_default();
        tally.enemy_kills[usize::from(victim_team)] += 1;
        if !tally.enemy_faction_killer
            && tally
                .enemy_kills
                .others(killer_team)
                .all(|(_, kills)| *kills >= threshold)
        {
            tally.enemy_faction_killer = true;
            for stat in [stat::ENEMY_FACTION_KILLER, stat::EFK_RIBBONS] {
                step.stats.push(StatCredit {
                    character: killer,
                    stat,
                    amount: 1,
                });
            }
        }
        step
    }

    /// End-of-round statistics, once, after the outcome: Quick Victory for
    /// every member of the winning team when the win was quick, and the MVP.
    ///
    /// MVP (inferred, Q9): the winning team's member with the most primary
    /// objective credits (secured plus desecured), then the most enemy kills,
    /// then the lowest character index; nobody without a credit or a kill.
    pub fn results(&mut self, members: impl IntoIterator<Item = (u16, u8)>) -> Vec<StatCredit> {
        let Some(outcome) = self.game.outcome() else {
            return Vec::new();
        };
        if self.results_given {
            return Vec::new();
        }
        self.results_given = true;
        let winners: Vec<u16> = members
            .into_iter()
            .filter(|(_, team)| *team == outcome.winner)
            .map(|(character, _)| character)
            .collect();
        let mut credits: Vec<_> = winners
            .iter()
            .filter(|_| outcome.quick)
            .map(|character| StatCredit {
                character: *character,
                stat: stat::QUICK_VICTORY,
                amount: 1,
            })
            .collect();
        let mvp = winners
            .iter()
            .filter_map(|character| {
                let tally = self.tallies.get(character)?;
                let objectives = tally.secured + tally.desecured;
                let kills: u32 = tally.enemy_kills.iter().sum();
                (objectives + kills > 0).then_some((objectives, kills, *character))
            })
            .max_by_key(|(objectives, kills, character)| {
                (*objectives, *kills, std::cmp::Reverse(*character))
            });
        if let Some((_, _, character)) = mvp {
            credits.push(StatCredit {
                character,
                stat: stat::MVP,
                amount: 1,
            });
        }
        credits
    }

    /// The shared round outcome for `outcome`, relative to the engine's clock.
    pub fn round_outcome(outcome: &Outcome, now: Duration, now_ms: u32) -> match_flow::Outcome {
        let delay = outcome.end_ms.saturating_sub(now_ms);
        match_flow::Outcome {
            winner: outcome.winner,
            major: outcome.major,
            deadline: now.saturating_add(Duration::from_millis(delay.into())),
            finalized: false,
        }
    }
    /// `MatchTerminal::reason` for the winner.
    pub fn terminal_reason(outcome: &Outcome) -> String {
        OutcomeRule::FirstToZero.terminal_reason(outcome.winner)
    }

    fn step(&mut self, events: Vec<Event>, now_ms: u32) -> Step {
        let mut step = Step::default();
        for event in events {
            match event {
                Event::Objective { token, entry } => {
                    step.objectives.push((token, entry.published));
                    step.objective_entries.push((token, entry));
                    continue;
                }
                Event::Score {
                    team,
                    points,
                    reason,
                } => step.scores.push(ScoreUpdate {
                    team,
                    points,
                    reason,
                }),
                Event::Escalated { by: Some(by), .. } => {
                    self.tallies.entry(by.character).or_default().secured += 1;
                    step.stats.push(StatCredit {
                        character: by.character,
                        stat: stat::PRIMARY_OBJECTIVE_SECURED,
                        amount: 1,
                    });
                }
                Event::PrimaryCaptured { by, .. } => {
                    self.tallies.entry(by.character).or_default().desecured += 1;
                    step.stats.push(StatCredit {
                        character: by.character,
                        stat: stat::PRIMARY_OBJECTIVE_DESECURED,
                        amount: 1,
                    });
                }
                Event::Ended(outcome) => step.outcome = Some(outcome),
                _ => {}
            }
            step.records.push(record(&event, now_ms));
        }
        step
    }
}

fn record(event: &Event, now_ms: u32) -> Value {
    let body = match *event {
        Event::Objective { .. } => Value::Null,
        Event::Score {
            team,
            points,
            reason,
        } => json!({"event":"score","team":team,"points":points,"reason":reason as u8}),
        Event::Bleed {
            team,
            points,
            interval_ms,
        } => json!({"event":"bleed","team":team,"points":points,"interval_ms":interval_ms}),
        Event::Escalated { team, by } => {
            json!({"event":"escalated","team":team,"character":by.map(|a|a.character)})
        }
        Event::PrimaryOpened { team } => json!({"event":"primary_opened","team":team}),
        Event::PrimaryCaptured { holder, by } => json!({"event":"primary_captured",
            "holder":holder,"team":by.team,"character":by.character}),
        Event::HelicopterSpawns { trigger } => {
            json!({"event":"helicopter_spawns","trigger":format!("0x{:08x}", trigger.0)})
        }
        Event::Ended(outcome) => json!({"event":"ended","winner":outcome.winner,
            "major":outcome.major,"quick":outcome.quick,
            "cause":format!("{:?}", outcome.cause).to_lowercase(),
            "decided_ms":outcome.decided_ms,"end_ms":outcome.end_ms}),
    };
    let mut record = json!({"op":"escalation_event","timestamp_ms":now_ms});
    if let (Value::Object(record), Value::Object(body)) = (&mut record, body) {
        record.extend(body);
    }
    record
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        escalation_config::tests::{config, escalation_profile, synthetic},
        escalation_objectives::NO_TEAM,
        escalation_rules::{
            Cause,
            tests::{A, B, D, actor},
        },
        teams::ESCALATION_GAME_TYPE,
    };

    const MAP: &str = "synthetic_escalation";
    fn always(_: Actor) -> bool {
        true
    }
    fn started_with(config: &Config) -> EscalationMatch {
        let profile = MatchProfile {
            maximum_points: config.rules.starting_points,
            ..escalation_profile()
        };
        let mut game = EscalationMatch::new(config, MAP, &profile).unwrap();
        game.start(0).unwrap();
        game
    }
    fn capture(game: &mut EscalationMatch, token: Token, by: Actor, at: u32) -> Step {
        let mut step = game.request(token, Action::Capture, by, true, at).unwrap();
        let complete = if token == D { 30_000 } else { 20_000 };
        for later in [at + 3_000, at + 3_000 + complete] {
            let next = game.tick(later, always);
            step.objectives.extend(next.objectives);
            step.scores.extend(next.scores);
            step.stats.extend(next.stats);
            step.outcome = step.outcome.or(next.outcome);
            step.records.extend(next.records);
        }
        step
    }

    #[test]
    fn two_team_worlds_never_build_an_escalation_match() {
        let config = config();
        for game_type in 0..=3 {
            let profile = MatchProfile {
                game_type,
                ..MatchProfile::default()
            };
            assert!(EscalationMatch::new(&config, MAP, &profile).is_err());
            assert_eq!(OutcomeRule::for_game_type(game_type), OutcomeRule::TwoTeam);
        }
        assert_eq!(
            OutcomeRule::for_game_type(ESCALATION_GAME_TYPE),
            OutcomeRule::FirstToZero
        );
        assert!(EscalationMatch::new(&config, MAP, &escalation_profile()).is_ok());
    }

    #[test]
    fn a_full_cycle_publishes_objectives_scores_and_objective_credits() {
        let mut game = started_with(&config());
        assert_eq!(game.snapshot().len(), 10);
        let step = capture(&mut game, A, actor(5, 1), 0);
        assert_eq!(
            step.objectives.last(),
            Some(&(
                A,
                Published {
                    state: PointState::Completed,
                    change_time_ms: 23_000,
                    actor: 5,
                    owner: 1,
                    controller: 1
                }
            ))
        );
        assert!(
            step.records
                .iter()
                .any(|r| r["event"] == "bleed" && r["team"] == 1 && r["points"] == 15)
        );
        let securer = actor(6, 1);
        let step = capture(&mut game, B, securer, 30_000);
        assert_eq!(
            step.stats,
            [StatCredit {
                character: 6,
                stat: stat::PRIMARY_OBJECTIVE_SECURED,
                amount: 1
            }]
        );
        assert_eq!(
            step.scores,
            [
                ScoreUpdate {
                    team: 1,
                    points: 785,
                    reason: ScoreChangeReason::TimedBleed
                },
                ScoreUpdate {
                    team: 1,
                    points: 770,
                    reason: ScoreChangeReason::TimedBleed
                }
            ]
        );
        assert_eq!(
            game.game().phase(),
            crate::escalation_rules::Phase::Opening {
                team: 1,
                at_ms: 58_000
            }
        );
        let opened = game.tick(58_000, always);
        assert_eq!(
            opened.objectives,
            [(
                D,
                Published {
                    state: PointState::Deactivated,
                    change_time_ms: 58_000,
                    actor: crate::escalation_objectives::NO_ACTOR,
                    owner: 1,
                    controller: 1
                }
            )]
        );
        let breaker = actor(9, 2);
        let step = capture(&mut game, D, breaker, 60_000);
        assert!(step.stats.contains(&StatCredit {
            character: 9,
            stat: stat::PRIMARY_OBJECTIVE_DESECURED,
            amount: 1
        }));
        assert_eq!(
            step.scores.last(),
            Some(&ScoreUpdate {
                team: 1,
                points: 680,
                reason: ScoreChangeReason::PrimaryObjective
            })
        );
        let a = step
            .objectives
            .iter()
            .rev()
            .find(|(t, _)| *t == A)
            .unwrap()
            .1;
        assert_eq!((a.state, a.owner), (PointState::Neutral, NO_TEAM));
        assert!(
            step.records.iter().any(|r| r["event"] == "primary_captured"
                && r["holder"] == 1
                && r["character"] == 9)
        );
        assert_eq!(game.round_scores(), [800, 680, 800]);
    }

    #[test]
    fn helicopter_spawn_changes_reach_the_rules() {
        let mut game = started_with(&config());
        let step = game
            .helicopter_spawn(Token(0xf4), PointState::Completed, Some(2), 5)
            .unwrap();
        assert_eq!(step.objectives.len(), 1);
        let step = game
            .helicopter_spawn(Token(0xf4), PointState::Deactivated, Some(2), 6)
            .unwrap();
        // The bound spawns completed when the level started.
        assert_eq!(step.objectives.len(), 1);
        assert!(
            step.records
                .iter()
                .any(|r| r["event"] == "helicopter_spawns" && r["trigger"] == "0x000000f4")
        );
        assert!(
            game.helicopter_spawn(A, PointState::Completed, None, 7)
                .is_err()
        );
    }

    #[test]
    fn enemy_faction_killer_needs_the_threshold_of_each_enemy_once() {
        let mut game = started_with(&config());
        for _ in 0..10 {
            assert!(game.kill(4, 0, 1).stats.is_empty());
        }
        // Teammates never count.
        for _ in 0..20 {
            assert!(game.kill(4, 0, 0).stats.is_empty());
        }
        for _ in 0..9 {
            assert!(game.kill(4, 0, 2).stats.is_empty());
        }
        let step = game.kill(4, 0, 2);
        assert_eq!(
            step.stats,
            [
                StatCredit {
                    character: 4,
                    stat: stat::ENEMY_FACTION_KILLER,
                    amount: 1
                },
                StatCredit {
                    character: 4,
                    stat: stat::EFK_RIBBONS,
                    amount: 1
                }
            ]
        );
        assert!(game.kill(4, 0, 2).stats.is_empty());
        assert!(game.kill(4, 0, 3).stats.is_empty());
    }

    #[test]
    fn a_quick_win_credits_every_winner_and_the_mvp_is_inferred_from_objectives() {
        let mut value = synthetic();
        value["rules"]["starting_points"] = serde_json::json!([800, 60, 800]);
        let mut game = started_with(&Config::from_json(&value.to_string()).unwrap());
        assert!(game.results([(5, 1)]).is_empty());
        capture(&mut game, A, actor(5, 1), 0);
        capture(&mut game, B, actor(6, 1), 30_000);
        game.kill(7, 1, 0);
        game.kill(7, 1, 2);
        let step = game.tick(88_000, always);
        let outcome = step.outcome.unwrap();
        assert_eq!((outcome.winner, outcome.cause), (1, Cause::Zero));
        assert_eq!(
            step.records.last().unwrap()["event"],
            serde_json::json!("ended")
        );
        let members = [(5, 1), (6, 1), (7, 1), (8, 0), (9, 2)];
        let credits = game.results(members);
        let quick: Vec<_> = credits
            .iter()
            .filter(|c| c.stat == stat::QUICK_VICTORY)
            .map(|c| c.character)
            .collect();
        assert_eq!(quick, [5, 6, 7]);
        // 6 secured the escalation; 7 only has kills.
        assert!(credits.contains(&StatCredit {
            character: 6,
            stat: stat::MVP,
            amount: 1
        }));
        assert!(game.results(members).is_empty());
        // Kills after the end do not count.
        for _ in 0..20 {
            assert!(game.kill(9, 2, 0).stats.is_empty());
            assert!(game.kill(9, 2, 1).stats.is_empty());
        }

        assert_eq!(EscalationMatch::terminal_reason(&outcome), "team_1_victory");
        let round = EscalationMatch::round_outcome(&outcome, Duration::from_millis(73_500), 73_500);
        assert_eq!(
            (round.winner, round.major, round.deadline),
            (1, true, Duration::from_millis(75_000))
        );
    }

    #[test]
    fn a_slow_win_gives_no_quick_victory() {
        let mut game = started_with(&config());
        capture(&mut game, A, actor(5, 1), 0);
        let step = game.tick(1_200_000, always);
        let outcome = step.outcome.unwrap();
        assert!(!outcome.quick);
        // No escalation credit or kill: no MVP either.
        assert!(game.results([(5, 1), (6, 1)]).is_empty());
    }
}
