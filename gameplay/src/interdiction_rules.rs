//! Two-team Interdiction tickets and post state changes, with no engine access.
pub use crate::escalation_objectives::{Action, Actor};
use crate::replication::ObjectiveState::*;
use crate::{
    interdiction_config::{Config, Rules, Token},
    protocol::ScoreChangeReason,
    replication::ObjectiveState,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Published {
    pub state: ObjectiveState,
    pub change_time_ms: u32,
    pub actor: u16,
    pub owner: u8,
    pub controller: u8,
    pub expiration_time_ms: Option<u32>,
    pub deactivation_time_ms: Option<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub previous: ObjectiveState,
    pub published: Published,
    pub by: Option<Actor>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Zero,
    Clock,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub winner: u8,
    pub major: bool,
    pub cause: Cause,
    pub decided_ms: u32,
    pub end_ms: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScoreUpdate {
    pub team: u8,
    pub points: i16,
    pub reason: ScoreChangeReason,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub objective_entries: Vec<(Token, Entry)>,
    pub scores: Vec<ScoreUpdate>,
    pub outcome: Option<Outcome>,
}
#[derive(Clone, Copy, Debug)]
struct Capture {
    by: Actor,
    before: Published,
    deadline: u32,
}
#[derive(Clone, Copy, Debug)]
struct Stop {
    by: Actor,
    deadline: u32,
}
#[derive(Clone, Debug)]
pub struct Point {
    published: Published,
    timings: crate::escalation_objectives::Timings,
    capture: Option<Capture>,
    stop: Option<Stop>,
}
impl Point {
    pub fn published(&self) -> Published {
        self.published
    }
    /// The state the post had when its running capture started, if one runs.
    pub fn capture_started_from(&self) -> Option<ObjectiveState> {
        self.capture.map(|capture| capture.before.state)
    }
    /// The actor whose hold is in progress (an activation or a stop), if any.
    pub fn holder(&self) -> Option<Actor> {
        match self.published.state {
            Activating | Retaking => self.capture.map(|capture| capture.by),
            Deactivating | CancelRetaken => self.stop.map(|stop| stop.by),
            _ => None,
        }
    }
    fn enter(&mut self, state: ObjectiveState, by: Actor, now_ms: u32) -> Entry {
        let previous = self.published.state;
        self.published.state = state;
        self.published.change_time_ms = now_ms;
        self.published.actor = by.character;
        self.published.controller = by.team;
        self.published.expiration_time_ms = self.capture.map(|c| c.deadline);
        self.published.deactivation_time_ms = self.stop.map(|s| s.deadline);
        Entry {
            previous,
            published: self.published,
            by: Some(by),
        }
    }
    fn release(&mut self, now_ms: u32) -> Entry {
        if let Some(stop) = self.stop.take() {
            let by = self.capture.expect("a stop has a running capture").by;
            let state = if by.team == 0 { Activated } else { Retaken };
            return self.enter(state, by, now_ms).with_actor(stop.by);
        }
        let capture = self.capture.take().expect("a holder has a capture");
        let mut entry = self.enter(capture.before.state, capture.by, now_ms);
        self.published.controller = capture.before.controller;
        entry.published = self.published;
        entry
    }
    fn request(
        &mut self,
        action: Action,
        actor: Actor,
        in_range: bool,
        now_ms: u32,
    ) -> Result<Entry, &'static str> {
        if actor.team > 1 {
            return Err("interdiction_invalid_team");
        }
        if action == Action::Release {
            if self.holder() != Some(actor) {
                return Err("interdiction_not_holding");
            }
            return Ok(self.release(now_ms));
        }
        if !in_range {
            return Err("interdiction_out_of_range");
        }
        match (action, self.published.state, actor.team) {
            (Action::Capture, Neutral, _)
            | (Action::Capture, Deactivated, 0)
            | (Action::Capture, Completed, 1) => {
                self.capture = Some(Capture {
                    by: actor,
                    before: self.published,
                    deadline: now_ms.saturating_add(self.timings.activate_ms),
                });
                Ok(self.enter(
                    if actor.team == 0 {
                        Activating
                    } else {
                        Retaking
                    },
                    actor,
                    now_ms,
                ))
            }
            (Action::Stop, Activated, 1) | (Action::Stop, Retaken, 0) => {
                if !self.timings.can_deactivate {
                    return Err("interdiction_stop_disabled");
                }
                self.stop = Some(Stop {
                    by: actor,
                    deadline: now_ms.saturating_add(self.timings.deactivate_ms),
                });
                Ok(self.enter(
                    if actor.team == 0 {
                        CancelRetaken
                    } else {
                        Deactivating
                    },
                    actor,
                    now_ms,
                ))
            }
            _ => Err("interdiction_action_disallowed"),
        }
    }
    fn poll(&mut self, now_ms: u32, is_current: impl Fn(Actor) -> bool) -> Option<Entry> {
        if self.holder().is_some_and(|actor| !is_current(actor)) {
            return Some(self.release(now_ms));
        }
        match self.published.state {
            Activating | Retaking => {
                let capture = self.capture.as_mut()?;
                if now_ms < capture.deadline {
                    return None;
                }
                capture.deadline = now_ms.saturating_add(self.timings.complete_ms);
                let by = capture.by;
                Some(self.enter(if by.team == 0 { Activated } else { Retaken }, by, now_ms))
            }
            Activated | Retaken => {
                let capture = self.capture?;
                if now_ms < capture.deadline {
                    return None;
                }
                self.capture = None;
                Some(self.enter(
                    if capture.by.team == 0 {
                        Completed
                    } else {
                        Deactivated
                    },
                    capture.by,
                    now_ms,
                ))
            }
            Deactivating | CancelRetaken => {
                let stop = self.stop?;
                if now_ms < stop.deadline {
                    return None;
                }
                self.capture = None;
                self.stop = None;
                Some(self.enter(
                    if stop.by.team == 0 {
                        Completed
                    } else {
                        Deactivated
                    },
                    stop.by,
                    now_ms,
                ))
            }
            _ => None,
        }
    }
}
impl Entry {
    fn with_actor(mut self, by: Actor) -> Self {
        self.by = Some(by);
        self
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Bleed {
    points: i16,
    next_ms: Option<u32>,
}
#[derive(Clone, Debug)]
pub struct Interdiction {
    rules: Rules,
    points: BTreeMap<Token, Point>,
    scores: [i16; 2],
    bleeds: [Bleed; 2],
    started_ms: Option<u32>,
    outcome: Option<Outcome>,
}
impl Interdiction {
    pub fn new(config: &Config) -> Self {
        let points = config
            .captures()
            .map(|point| {
                (
                    point.token,
                    Point {
                        published: Published {
                            state: Neutral,
                            change_time_ms: 0,
                            actor: u16::MAX,
                            owner: 1,
                            controller: u8::MAX,
                            expiration_time_ms: None,
                            deactivation_time_ms: None,
                        },
                        timings: point.timings(),
                        capture: None,
                        stop: None,
                    },
                )
            })
            .collect();
        Self {
            rules: config.rules.clone(),
            points,
            scores: config.rules.starting_points,
            bleeds: [Bleed::default(); 2],
            started_ms: None,
            outcome: None,
        }
    }
    pub fn rules(&self) -> &Rules {
        &self.rules
    }
    /// When the running round's clock ends it (`None` before the start).
    pub fn clock_end_ms(&self) -> Option<u32> {
        self.started_ms
            .map(|started| started.saturating_add(self.rules.clock_ms))
    }
    pub fn start(&mut self, now_ms: u32) -> Result<Step, &'static str> {
        if self.started_ms.is_some() {
            return Err("interdiction_already_started");
        }
        self.started_ms = Some(now_ms);
        Ok(Step {
            scores: self
                .scores
                .iter()
                .enumerate()
                .map(|(team, points)| ScoreUpdate {
                    team: team as u8,
                    points: *points,
                    reason: ScoreChangeReason::Initial,
                })
                .collect(),
            ..Step::default()
        })
    }
    pub fn request(
        &mut self,
        token: Token,
        action: Action,
        actor: Actor,
        in_range: bool,
        now_ms: u32,
    ) -> Result<Step, &'static str> {
        if self.started_ms.is_none() || self.outcome().is_some() {
            return Err("interdiction_not_running");
        }
        if self.clock_end_ms().is_some_and(|end| now_ms >= end) {
            return Err("interdiction_clock_expired");
        }
        let entry = self
            .points
            .get_mut(&token)
            .ok_or("interdiction_unknown_objective")?
            .request(action, actor, in_range, now_ms)?;
        self.after_entry(entry, now_ms);
        Ok(Step {
            objective_entries: vec![(token, entry)],
            ..Step::default()
        })
    }
    pub fn tick_with_contact(
        &mut self,
        now_ms: u32,
        is_current: impl Fn(Token, Actor) -> bool,
    ) -> Step {
        let mut step = Step::default();
        let Some(clock_end) = self.clock_end_ms() else {
            return step;
        };
        if self.outcome.is_some() {
            return step;
        }
        self.bleed_until(now_ms.min(clock_end), &mut step);
        if self.outcome.is_some() {
            return step;
        }
        if now_ms >= clock_end {
            self.end(Cause::Clock, clock_end, &mut step);
            return step;
        }
        let tokens: Vec<_> = self.points.keys().copied().collect();
        for token in tokens {
            // A released stop can expose an already expired capture timer.
            for _ in 0..3 {
                let Some(entry) = self
                    .points
                    .get_mut(&token)
                    .and_then(|point| point.poll(now_ms, |actor| is_current(token, actor)))
                else {
                    break;
                };
                self.after_entry(entry, now_ms);
                step.objective_entries.push((token, entry));
            }
        }
        step
    }
    pub fn snapshot(&self) -> Vec<(Token, Published)> {
        self.points
            .iter()
            .map(|(token, point)| (*token, point.published()))
            .collect()
    }
    pub fn scores(&self) -> [i16; 2] {
        self.scores
    }
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome
    }
    pub fn point(&self, token: Token) -> Option<&Point> {
        self.points.get(&token)
    }
    fn after_entry(&mut self, entry: Entry, now_ms: u32) {
        if !matches!(entry.published.state, Completed | Deactivated) {
            return;
        }
        let mut held = [0usize; 2];
        for point in self.points.values() {
            match point.published.state {
                Completed => held[0] += 1,
                Deactivated => held[1] += 1,
                _ => {}
            }
        }
        for team in 0..2 {
            let points = self.rules.bleed_by_hold_count[held[1 - team]];
            let bleed = &mut self.bleeds[team];
            if points == 0 {
                bleed.next_ms = None;
            } else if bleed.next_ms.is_none() || self.rules.restart_bleed_on_recheck {
                bleed.next_ms = now_ms.checked_add(self.rules.bleed_interval_ms);
            }
            bleed.points = points;
        }
    }
    fn bleed_until(&mut self, until: u32, step: &mut Step) {
        while let Some(at) = self
            .bleeds
            .iter()
            .filter_map(|bleed| bleed.next_ms)
            .filter(|at| *at <= until)
            .min()
        {
            // Deduct both teams on the same deadline before deciding a winner.
            for team in 0..2 {
                let bleed = &mut self.bleeds[team];
                if bleed.next_ms != Some(at) {
                    continue;
                }
                bleed.next_ms = at.checked_add(self.rules.bleed_interval_ms);
                self.scores[team] = self.scores[team].saturating_sub(bleed.points).max(0);
                step.scores.push(ScoreUpdate {
                    team: team as u8,
                    points: self.scores[team],
                    reason: ScoreChangeReason::TimedBleed,
                });
            }
            if self.scores.contains(&0) {
                self.end(Cause::Zero, at, step);
                break;
            }
        }
    }
    fn end(&mut self, cause: Cause, now_ms: u32, step: &mut Step) {
        let winner = match (cause, self.scores) {
            (Cause::Zero, [0, 0]) => self.rules.clock_tie_winner,
            (Cause::Zero, [0, _]) => 1,
            (Cause::Zero, [_, 0]) => 0,
            (_, [a, b]) if a > b => 0,
            (_, [a, b]) if b > a => 1,
            _ => self.rules.clock_tie_winner,
        };
        let team = usize::from(winner);
        let major = i32::from(self.scores[team]) * 100
            >= i32::from(self.rules.starting_points[team])
                * i32::from(self.rules.major_victory_percent);
        let outcome = Outcome {
            winner,
            major,
            cause,
            decided_ms: now_ms,
            end_ms: now_ms.saturating_add(self.rules.end_game_delay_ms),
        };
        self.outcome = Some(outcome);
        step.outcome = Some(outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interdiction_config::tests::config;
    fn actor(team: u8) -> Actor {
        Actor {
            character: u16::from(team) + 10,
            generation: 1,
            team,
        }
    }
    fn game() -> Interdiction {
        let mut game = Interdiction::new(&config());
        game.start(0).unwrap();
        game
    }
    fn state(game: &Interdiction, token: u32) -> ObjectiveState {
        game.point(Token(token)).unwrap().published().state
    }
    fn capture(game: &mut Interdiction, token: u32, team: u8, at: u32) {
        game.request(Token(token), Action::Capture, actor(team), true, at)
            .unwrap();
        game.tick_with_contact(at + 30, |_, _| true);
        game.tick_with_contact(at + 230, |_, _| true);
    }

    #[test]
    fn each_team_captures_neutral_without_changing_static_owner_and_bleeds_enemy() {
        let mut game = game();
        assert!(
            game.snapshot()
                .iter()
                .all(|(_, p)| p.state == Neutral && p.owner == 1)
        );
        capture(&mut game, 1, 0, 0);
        assert_eq!(state(&game, 1), Completed);
        capture(&mut game, 2, 1, 231);
        assert_eq!(state(&game, 2), Deactivated);
        assert_eq!(game.point(Token(2)).unwrap().published().owner, 1);
        game.tick_with_contact(610, |_, _| true);
        assert_eq!(game.scores(), [100, 86]);
        game.tick_with_contact(611, |_, _| true);
        assert_eq!(game.scores(), [86, 72]);
    }

    #[test]
    fn death_or_lost_contact_aborts_hold_without_granting_a_post() {
        for team in [0, 1] {
            let mut game = game();
            assert!(
                game.request(Token(1), Action::Capture, actor(team), false, 0)
                    .is_err()
            );
            game.request(Token(1), Action::Capture, actor(team), true, 0)
                .unwrap();
            let step = game.tick_with_contact(30, |_, _| false);
            assert_eq!(state(&game, 1), Neutral);
            assert_eq!(step.objective_entries.len(), 1);
            game.tick_with_contact(2000, |_, _| true);
            assert_eq!(game.scores(), [100, 100]);
        }
    }

    #[test]
    fn opponent_retakes_a_settled_post_and_attacker_can_cancel_the_retake() {
        let mut game = game();
        capture(&mut game, 1, 0, 0);
        game.request(Token(1), Action::Capture, actor(1), true, 231)
            .unwrap();
        assert_eq!(state(&game, 1), Retaking);
        game.tick_with_contact(261, |_, _| true);
        assert_eq!(state(&game, 1), Retaken);
        game.request(Token(1), Action::Stop, actor(0), true, 262)
            .unwrap();
        assert_eq!(state(&game, 1), CancelRetaken);
        game.tick_with_contact(292, |_, _| true);
        assert_eq!(state(&game, 1), Completed);
        capture(&mut game, 1, 1, 293);
        assert_eq!(state(&game, 1), Deactivated);
        capture(&mut game, 1, 0, 524);
        assert_eq!(state(&game, 1), Completed);
    }

    #[test]
    fn holding_two_or_three_posts_uses_hold_table_and_finishes_with_major_victory() {
        let mut cfg = config();
        cfg.rules.starting_points = [50, 50];
        let mut game = Interdiction::new(&cfg);
        game.start(0).unwrap();
        for token in [1, 2, 3] {
            game.request(Token(token), Action::Capture, actor(0), true, 0)
                .unwrap();
        }
        game.tick_with_contact(30, |_, _| true);
        game.tick_with_contact(230, |_, _| true);
        game.tick_with_contact(380, |_, _| true);
        assert_eq!(game.scores(), [50, 26]);
        game.tick_with_contact(530, |_, _| true);
        assert_eq!(game.scores(), [50, 2]);
        let step = game.tick_with_contact(680, |_, _| true);
        assert_eq!(game.scores(), [50, 0]);
        assert_eq!(
            step.outcome,
            Some(Outcome {
                winner: 0,
                major: true,
                cause: Cause::Zero,
                decided_ms: 680,
                end_ms: 700
            })
        );
        assert!(
            game.request(Token(2), Action::Capture, actor(1), true, 681)
                .is_err()
        );
        assert!(game.tick_with_contact(900, |_, _| true).scores.is_empty());
        assert_eq!(game.scores(), [50, 0]);
    }

    #[test]
    fn clock_tie_is_explicit_and_start_is_once_only() {
        let mut game = game();
        assert!(game.start(1).is_err());
        let step = game.tick_with_contact(120000, |_, _| true);
        assert_eq!(step.outcome.unwrap().winner, 1);
        assert_eq!(step.outcome.unwrap().cause, Cause::Clock);
        assert!(
            game.tick_with_contact(120001, |_, _| true)
                .outcome
                .is_none()
        );
    }

    #[test]
    fn a_stop_that_loses_contact_exposes_the_expired_capture_and_original_actor() {
        let mut game = game();
        game.request(Token(1), Action::Capture, actor(0), true, 0)
            .unwrap();
        game.tick_with_contact(30, |_, _| true);
        game.request(Token(1), Action::Stop, actor(1), true, 220)
            .unwrap();
        game.tick_with_contact(235, |_, _| true);
        assert_eq!(state(&game, 1), Deactivating);
        let step = game.tick_with_contact(240, |_, _| false);
        assert_eq!(
            step.objective_entries
                .iter()
                .map(|(_, entry)| entry.published.state)
                .collect::<Vec<_>>(),
            [Activated, Completed]
        );
        assert_eq!(step.objective_entries[1].1.by, Some(actor(0)));
        assert_eq!(
            game.point(Token(1)).unwrap().published().expiration_time_ms,
            None
        );
    }

    #[test]
    fn two_posts_bleed_nineteen_while_one_bleeds_fourteen_and_can_win_a_minor_result() {
        let mut game = game();
        for (token, team) in [(1, 0), (2, 0), (3, 1)] {
            game.request(Token(token), Action::Capture, actor(team), true, 0)
                .unwrap();
        }
        game.tick_with_contact(30, |_, _| true);
        game.tick_with_contact(230, |_, _| true);
        game.tick_with_contact(380, |_, _| true);
        assert_eq!(game.scores(), [86, 81]);
        let step = game.tick_with_contact(1130, |_, _| true);
        assert_eq!(game.scores(), [16, 0]);
        assert_eq!(step.outcome.unwrap().winner, 0);
        assert!(!step.outcome.unwrap().major);
        assert_eq!(game.outcome(), step.outcome);
    }

    #[test]
    fn simultaneous_depletion_applies_both_deductions_before_the_explicit_tie_policy() {
        let mut cfg = config();
        cfg.rules.starting_points = [14, 14];
        let mut game = Interdiction::new(&cfg);
        game.start(0).unwrap();
        game.request(Token(1), Action::Capture, actor(0), true, 0)
            .unwrap();
        game.request(Token(2), Action::Capture, actor(1), true, 0)
            .unwrap();
        game.tick_with_contact(30, |_, _| true);
        game.tick_with_contact(230, |_, _| true);
        let step = game.tick_with_contact(380, |_, _| true);
        assert_eq!(game.scores(), [0, 0]);
        assert_eq!(step.scores.len(), 2);
        assert_eq!(step.outcome.unwrap().winner, 1);
        assert!(!step.outcome.unwrap().major);
    }

    #[test]
    fn capture_start_keeps_previous_bleed_and_only_settled_recheck_may_restart_it() {
        for (restart, want) in [(false, [100, 86]), (true, [100, 100])] {
            let mut cfg = config();
            cfg.rules.restart_bleed_on_recheck = restart;
            let mut game = Interdiction::new(&cfg);
            game.start(0).unwrap();
            capture(&mut game, 1, 0, 0);
            game.request(Token(1), Action::Capture, actor(1), true, 240)
                .unwrap();
            game.tick_with_contact(250, |_, _| false);
            game.tick_with_contact(380, |_, _| true);
            assert_eq!(game.scores(), want);
        }
        let mut game = game();
        capture(&mut game, 1, 0, 0);
        game.request(Token(1), Action::Capture, actor(1), true, 370)
            .unwrap();
        game.tick_with_contact(380, |_, _| true);
        assert_eq!(game.scores(), [100, 86]);
    }
    #[test]
    fn positive_rate_change_preserves_the_due_deadline_when_restarts_are_disabled() {
        let mut cfg = config();
        cfg.rules.restart_bleed_on_recheck = false;
        let mut game = Interdiction::new(&cfg);
        game.start(0).unwrap();
        capture(&mut game, 1, 0, 0); // 14 first due at380
        game.request(Token(2), Action::Capture, actor(0), true, 140)
            .unwrap();
        game.tick_with_contact(170, |_, _| true);
        game.tick_with_contact(370, |_, _| true); // second post =>19, ten ms before due
        game.tick_with_contact(380, |_, _| true);
        assert_eq!(game.scores(), [100, 81]);
    }
}
