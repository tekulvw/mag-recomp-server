//! Escalation's rules as a pure state machine (docs/escalation-gameplay.md).
//!
//! [`Escalation`] owns the mode's objectives, the three teams' points and
//! bleeds, the phase and the outcome. It has no engine access: the caller
//! feeds it player requests, the clock and whether each holding character is
//! still current, and it answers with [`Event`]s: objective changes, absolute
//! score changes with their reason, bleed changes, phase changes and the end
//! of the round. Team numbers are the level's team slots (0–2); the match
//! profile maps each slot to its faction.
//!
//! The rules, in the order the spec gives them:
//!
//! - **Sub phase.** When A, B or C completes a capture the rules re-check the
//!   holds (the level binds the check to completion only; a defence or a
//!   capture in progress waits for the next one). A point is held by its
//!   owner while it is Completed or
//!   Deactivated. A team holding at least the escalation threshold (two)
//!   escalates; otherwise each team holding exactly one bleeds
//!   `single_hold_bleed_points` per interval and the others stop.
//! - **Escalation.** Every bleed stops; A, B and C lock with their owners
//!   kept; the marker completes; D (still locked) takes the escalating team
//!   as its controller. Of the four, only the point whose capture caused the
//!   lock keeps its actor: the client names a banner after the actor of any
//!   point that locks with one (docs/escalation-gameplay.md). After
//!   `primary_entry_delay_ms` D opens: owned by that team, Deactivated, and
//!   only that team bleeds `escalated_bleed_points`.
//! - **Primary captured.** When another team completes D, the reset applies a
//!   one-time `primary_reset_points` change (recipient:
//!   [`PRIMARY_RESET_RECIPIENT`]), A, B and C return to Neutral with no
//!   owner, the marker deactivates, D locks, and every bleed stops.
//!   Controllers are never reset.
//! - **Bleed timing.** A bleed tick comes one interval after its rate was set.
//!   With `restart_bleed_on_recheck` every re-check starts each bleeding
//!   team's interval again; without it an unchanged rate keeps its interval.
//! - **End.** The first team at 0 wins after the end-game delay (lowest team
//!   index on the same tick). At the clock's end the lowest points win
//!   (inferred; ties to the lowest index). The win is major when every loser
//!   keeps the major-victory share of its starting points; quick when it came
//!   within `quick_victory_ms`.
//! - **Helicopter forward spawns.** When a listed helicopter spawn objective
//!   enters Deactivated, every bound spawn objective completes. The level
//!   authors them Deactivated, so entering that initial state at level start
//!   already completes the bound ones: a match starts with them Completed,
//!   which is what opens their forward spawns on the 2.12 client.
//! - **Bunkers.** Each base's bunker (its demolition structure) stands
//!   (Deactivated, owned by the base's team) and keeps its forward spawn open.
//!   The server does not simulate demolition in Escalation yet;
//!   [`Escalation::destroy_bunker`] is the rule a destruction will drive.
#![cfg_attr(not(test), allow(dead_code))] // Driven by escalation_match_flow; see its notes.

use crate::{
    escalation_config::{Config, ForwardSpawn, Rules, Token},
    escalation_objectives::{Action, Actor, Entry, Point, PointState, Published},
    match_flow::OutcomeRule,
    protocol::ScoreChangeReason,
    teams::{PerTeam, TeamCount},
};
use std::collections::BTreeMap;

/// Who receives the one-time points change when D is captured from its holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetRecipient {
    /// The team that held D and lost it.
    Holder,
    /// The team that captured D.
    Capturer,
}
/// Open (spec Q4): the level's reset names D's owner as the rule runs, which
/// the client reading takes to be the team that lost D. Points count down, so
/// this is progress for that team. Flip here if a live test shows otherwise.
pub const PRIMARY_RESET_RECIPIENT: ResetRecipient = ResetRecipient::Holder;
impl ResetRecipient {
    fn team(self, holder: u8, capturer: u8) -> u8 {
        match self {
            Self::Holder => holder,
            Self::Capturer => capturer,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// A, B and C are open.
    Sub,
    /// `team` escalated; D opens for it at `at_ms`.
    Opening { team: u8, at_ms: u32 },
    /// D is open and `holder` owns it.
    Primary { holder: u8 },
}

/// A team's bleed: `points` lost every interval, the next tick at `next_ms`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bleed {
    pub points: i16,
    pub next_ms: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A team's points reached 0.
    Zero,
    /// The match clock ran out.
    Clock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub winner: u8,
    pub major: bool,
    pub quick: bool,
    pub cause: Cause,
    pub decided_ms: u32,
    /// The round ends (results) at this time.
    pub end_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// An objective changed; publish its StateActor.
    Objective {
        token: Token,
        entry: Entry,
    },
    /// `team`'s points are now `points`.
    Score {
        team: u8,
        points: i16,
        reason: ScoreChangeReason,
    },
    /// `team` now loses `points` every `interval_ms` (0: no bleed).
    Bleed {
        team: u8,
        points: i16,
        interval_ms: u32,
    },
    /// `team` holds enough sub-objectives; `by` completed the deciding capture.
    Escalated {
        team: u8,
        by: Option<Actor>,
    },
    /// D opened for `team`.
    PrimaryOpened {
        team: u8,
    },
    /// `by` captured D from `holder`; the sub phase starts again.
    PrimaryCaptured {
        holder: u8,
        by: Actor,
    },
    /// A helicopter spawn objective entered Deactivated and released the
    /// bound forward spawns.
    HelicopterSpawns {
        trigger: Token,
    },
    Ended(Outcome),
}

#[derive(Clone, Debug)]
pub struct Escalation {
    rules: Rules,
    subs: [Token; 3],
    primary: Token,
    marker: Token,
    helicopter: Vec<Token>,
    helicopter_completes: Vec<Token>,
    bunkers: Vec<Token>,
    points: BTreeMap<Token, Point>,
    scores: PerTeam<i16>,
    bleeds: PerTeam<Bleed>,
    phase: Phase,
    started_ms: Option<u32>,
    outcome: Option<Outcome>,
    /// Sub-objectives a team holds from the start of the round and again
    /// after each reset (the 2.12 test lever `MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD`).
    prehold: Vec<(u8, Token)>,
}

impl Escalation {
    pub fn new(config: &Config) -> Self {
        let o = &config.objectives;
        let mut points = BTreeMap::new();
        for capture in config.captures() {
            points.insert(
                capture.token,
                Point::new(
                    capture.initial_state(),
                    capture.initial_owner,
                    Some(capture.timings()),
                ),
            );
        }
        for rule in std::iter::once(&o.marker)
            .chain(&o.helicopter_spawns.objectives)
            .chain(&o.bunkers)
            .chain(&o.inert)
        {
            points.insert(
                rule.token,
                Point::new(rule.initial_state(), rule.initial_owner, None),
            );
        }
        // The helicopter spawns' authored Deactivated start is an entry into
        // Deactivated: the bound spawn objectives start Completed.
        if o.helicopter_spawns
            .objectives
            .iter()
            .any(|p| p.initial_state() == PointState::Deactivated)
        {
            for bound in &o.helicopter_spawns.completes {
                if let Some(point) = points.get_mut(bound) {
                    point.force(PointState::Completed, None, None, 0);
                }
            }
        }
        Self {
            rules: config.rules.clone(),
            subs: [o.a.token, o.b.token, o.c.token],
            primary: o.d.token,
            marker: o.marker.token,
            helicopter: o
                .helicopter_spawns
                .objectives
                .iter()
                .map(|p| p.token)
                .collect(),
            helicopter_completes: o.helicopter_spawns.completes.clone(),
            bunkers: o.bunkers.iter().map(|p| p.token).collect(),
            points,
            scores: config.rules.starting_points,
            bleeds: PerTeam::filled(TeamCount::THREE, Bleed::default()),
            phase: Phase::Sub,
            started_ms: None,
            outcome: None,
            prehold: Vec::new(),
        }
    }

    /// Hold each of `holds` (team, A, B or C) for that team at the start of
    /// the round and after each reset of the sub-objectives. A token other
    /// than A, B or C, a team above 2 or a second hold of one point is refused.
    pub fn set_prehold(&mut self, holds: Vec<(u8, Token)>) -> Result<(), &'static str> {
        for (i, (team, token)) in holds.iter().enumerate() {
            if *team > 2 || !self.subs.contains(token) || holds[..i].iter().any(|h| h.1 == *token) {
                return Err("escalation_prehold_invalid");
            }
        }
        self.prehold = holds;
        Ok(())
    }

    /// The held sub-objectives the prehold names, then a re-check of the
    /// holds (a bleed, or an escalation for a team holding enough).
    fn apply_prehold(&mut self, now_ms: u32, events: &mut Vec<Event>) {
        if self.prehold.is_empty() || !self.running() || self.phase != Phase::Sub {
            return;
        }
        for (team, token) in self.prehold.clone() {
            self.force(
                token,
                PointState::Completed,
                Some(Some(team)),
                Some(team),
                now_ms,
                events,
            );
        }
        self.recheck(None, now_ms, events);
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }
    pub fn scores(&self) -> PerTeam<i16> {
        self.scores
    }
    pub fn bleeds(&self) -> PerTeam<Bleed> {
        self.bleeds
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome
    }
    pub fn started_ms(&self) -> Option<u32> {
        self.started_ms
    }
    /// When the running round's clock ends it (`None` before the start).
    pub fn clock_end_ms(&self) -> Option<u32> {
        self.started_ms
            .map(|started| started.saturating_add(self.rules.clock_ms))
    }
    pub fn point(&self, token: Token) -> Option<&Point> {
        self.points.get(&token)
    }
    /// Every objective's current StateActor, in token order.
    pub fn published(&self) -> impl Iterator<Item = (Token, Published)> + '_ {
        self.points
            .iter()
            .map(|(token, point)| (*token, point.published()))
    }
    fn running(&self) -> bool {
        self.started_ms.is_some() && self.outcome.is_none()
    }

    /// Start the match clock. Objectives keep their initial states, except
    /// the prehold's ([`Self::set_prehold`]), which the returned events hold.
    pub fn start(&mut self, now_ms: u32) -> Result<Vec<Event>, &'static str> {
        if self.started_ms.is_some() {
            return Err("escalation_round_already_started");
        }
        self.started_ms = Some(now_ms);
        let mut events = Vec::new();
        self.apply_prehold(now_ms, &mut events);
        Ok(events)
    }

    /// A player's request on a capture point (A, B, C or D).
    pub fn request(
        &mut self,
        token: Token,
        action: Action,
        actor: Actor,
        in_range: bool,
        now_ms: u32,
    ) -> Result<Vec<Event>, &'static str> {
        if !self.running() {
            return Err("escalation_round_not_running");
        }
        if !self.subs.contains(&token) && token != self.primary {
            return Err("escalation_objective_not_capturable");
        }
        let entry = self
            .points
            .get_mut(&token)
            .ok_or("escalation_objective_unknown")?
            .request(action, actor, in_range, now_ms)?;
        let mut events = vec![Event::Objective { token, entry }];
        self.after_entry(token, entry, now_ms, &mut events);
        Ok(events)
    }

    /// The level (or the operator's spawn setting) moved a helicopter forward
    /// spawn objective. Entering Deactivated releases the bound spawns.
    pub fn set_helicopter_spawn(
        &mut self,
        token: Token,
        state: PointState,
        owner: Option<u8>,
        now_ms: u32,
    ) -> Result<Vec<Event>, &'static str> {
        if !self.running() {
            return Err("escalation_round_not_running");
        }
        if !self.helicopter.contains(&token) || owner.is_some_and(|team| team > 2) {
            return Err("escalation_objective_not_helicopter_spawn");
        }
        let mut events = Vec::new();
        self.force(token, state, Some(owner), None, now_ms, &mut events);
        Ok(events)
    }

    /// A base's bunker was destroyed: it completes (keeping its owner), which
    /// closes its forward spawn. Nothing in Escalation destroys one yet.
    pub fn destroy_bunker(
        &mut self,
        token: Token,
        now_ms: u32,
    ) -> Result<Vec<Event>, &'static str> {
        if !self.running() {
            return Err("escalation_round_not_running");
        }
        if !self.bunkers.contains(&token) {
            return Err("escalation_objective_not_bunker");
        }
        let mut events = Vec::new();
        self.force(
            token,
            PointState::Completed,
            None,
            None,
            now_ms,
            &mut events,
        );
        Ok(events)
    }

    /// Whether `spawn`'s objective opens its spawn point now.
    pub fn forward_spawn_open(&self, spawn: &ForwardSpawn) -> bool {
        self.points
            .get(&spawn.objective)
            .is_some_and(|point| spawn.rule.open(point.published().state))
    }

    /// Advance to `now_ms`: holds and captures due, D's opening, bleed ticks
    /// in time order, then the clock. `is_current` says whether a holding
    /// character is still alive, in the world and on the same life.
    pub fn tick(&mut self, now_ms: u32, is_current: impl Fn(Actor) -> bool) -> Vec<Event> {
        self.tick_with_contact(now_ms, |_, actor| is_current(actor))
    }

    /// Validate a holder against the specific point, including trigger contact.
    pub fn tick_with_contact(
        &mut self,
        now_ms: u32,
        is_current: impl Fn(Token, Actor) -> bool,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        let Some(clock_end) = self.clock_end_ms() else {
            return events;
        };
        let horizon = now_ms.min(clock_end);
        // Ticks due before this moment happened before anything it brings.
        self.bleed_until(horizon, &mut events);
        if now_ms >= clock_end {
            if self.running() {
                self.end_on_clock(clock_end, &mut events);
            }
            return events;
        }
        let captures = [self.subs[0], self.subs[1], self.subs[2], self.primary];
        for token in captures {
            // Activating, Activated and Completed may all be due at once.
            for _ in 0..4 {
                if !self.running() {
                    return events;
                }
                let Some(entry) = self
                    .points
                    .get_mut(&token)
                    .and_then(|p| p.poll(now_ms, |actor| is_current(token, actor)))
                else {
                    break;
                };
                events.push(Event::Objective { token, entry });
                self.after_entry(token, entry, now_ms, &mut events);
            }
        }
        if let Phase::Opening { team, at_ms } = self.phase
            && now_ms >= at_ms
            && self.running()
        {
            self.open_primary(team, at_ms, &mut events);
            // A late tick may already owe the holder's first interval.
            self.bleed_until(horizon, &mut events);
        }
        events
    }

    /// Every bleed tick due at or before `until`, in time order (team order
    /// on the same millisecond), stopping when a team reaches 0.
    fn bleed_until(&mut self, until: u32, events: &mut Vec<Event>) {
        while self.running() {
            let Some((team, at)) = self
                .bleeds
                .teams()
                .filter_map(|(team, bleed)| bleed.next_ms.map(|at| (team, at)))
                .filter(|(_, at)| *at <= until)
                .min_by_key(|(team, at)| (*at, *team))
            else {
                break;
            };
            let bleed = &mut self.bleeds[usize::from(team)];
            bleed.next_ms = Some(at.saturating_add(self.rules.bleed_interval_ms));
            let points = bleed.points;
            self.change_points(team, points, ScoreChangeReason::TimedBleed, at, events);
        }
    }

    fn after_entry(&mut self, token: Token, entry: Entry, now_ms: u32, events: &mut Vec<Event>) {
        let state = entry.published.state;
        if self.subs.contains(&token) && state == PointState::Completed {
            self.recheck(entry.by.map(|by| (token, by)), now_ms, events);
        } else if token == self.primary
            && state == PointState::Completed
            && let (Phase::Primary { holder }, Some(by)) = (self.phase, entry.by)
        {
            self.primary_captured(holder, by, now_ms, events);
        } else if self.helicopter.contains(&token)
            && state == PointState::Deactivated
            && entry.previous != PointState::Deactivated
        {
            events.push(Event::HelicopterSpawns { trigger: token });
            for bound in self.helicopter_completes.clone() {
                self.force(bound, PointState::Completed, None, None, now_ms, events);
            }
        }
    }

    fn force(
        &mut self,
        token: Token,
        state: PointState,
        owner: Option<Option<u8>>,
        controller: Option<u8>,
        now_ms: u32,
        events: &mut Vec<Event>,
    ) {
        let Some(entry) = self
            .points
            .get_mut(&token)
            .and_then(|p| p.force(state, owner, controller, now_ms))
        else {
            return;
        };
        events.push(Event::Objective { token, entry });
        if self.helicopter.contains(&token) {
            self.after_entry(token, entry, now_ms, events);
        }
    }

    /// How many of A, B and C each team holds.
    fn holds(&self) -> PerTeam<u8> {
        let mut holds = PerTeam::filled(TeamCount::THREE, 0_u8);
        for token in self.subs {
            if let Some(team) = self.points[&token].held_by() {
                holds[usize::from(team)] += 1;
            }
        }
        holds
    }

    /// Count the holds again. `cause` is the point just captured and its
    /// capturer.
    fn recheck(&mut self, cause: Option<(Token, Actor)>, now_ms: u32, events: &mut Vec<Event>) {
        if self.phase != Phase::Sub {
            return;
        }
        let holds = self.holds();
        if let Some((team, _)) = holds
            .teams()
            .find(|(_, held)| **held >= self.rules.escalation_threshold)
        {
            self.escalate(team, cause, now_ms, events);
            return;
        }
        for (team, held) in holds.teams() {
            let points = if *held == 1 {
                self.rules.single_hold_bleed_points
            } else {
                0
            };
            self.set_bleed(
                team,
                points,
                self.rules.restart_bleed_on_recheck,
                now_ms,
                events,
            );
        }
    }

    fn set_bleed(
        &mut self,
        team: u8,
        points: i16,
        restart: bool,
        now_ms: u32,
        events: &mut Vec<Event>,
    ) {
        let interval = self.rules.bleed_interval_ms;
        let old = self.bleeds[usize::from(team)];
        let next_ms = if points == 0 {
            None
        } else if restart || old.points != points || old.next_ms.is_none() {
            Some(now_ms.saturating_add(interval))
        } else {
            old.next_ms
        };
        self.bleeds[usize::from(team)] = Bleed { points, next_ms };
        if old.points != points {
            events.push(Event::Bleed {
                team,
                points,
                interval_ms: interval,
            });
        }
    }

    fn stop_bleeds(&mut self, now_ms: u32, events: &mut Vec<Event>) {
        for team in TeamCount::THREE.teams() {
            self.set_bleed(team, 0, true, now_ms, events);
        }
    }

    fn escalate(
        &mut self,
        team: u8,
        cause: Option<(Token, Actor)>,
        now_ms: u32,
        events: &mut Vec<Event>,
    ) {
        events.push(Event::Escalated {
            team,
            by: cause.map(|(_, by)| by),
        });
        self.stop_bleeds(now_ms, events);
        // D stays locked until it opens, so it opens without an actor too.
        for token in self.subs.into_iter().chain([self.primary]) {
            if cause.is_none_or(|(captured, _)| captured != token)
                && let Some(point) = self.points.get_mut(&token)
            {
                point.clear_actor();
            }
        }
        for token in self.subs {
            self.force(token, PointState::Locked, None, None, now_ms, events);
        }
        self.force(
            self.marker,
            PointState::Completed,
            None,
            None,
            now_ms,
            events,
        );
        self.force(
            self.primary,
            PointState::Locked,
            None,
            Some(team),
            now_ms,
            events,
        );
        let at_ms = now_ms.saturating_add(self.rules.primary_entry_delay_ms);
        self.phase = Phase::Opening { team, at_ms };
        if self.rules.primary_entry_delay_ms == 0 {
            self.open_primary(team, at_ms, events);
        }
    }

    fn open_primary(&mut self, team: u8, now_ms: u32, events: &mut Vec<Event>) {
        self.force(
            self.primary,
            PointState::Deactivated,
            Some(Some(team)),
            Some(team),
            now_ms,
            events,
        );
        self.phase = Phase::Primary { holder: team };
        events.push(Event::PrimaryOpened { team });
        self.stop_bleeds(now_ms, events);
        self.set_bleed(
            team,
            self.rules.escalated_bleed_points,
            true,
            now_ms,
            events,
        );
    }

    fn primary_captured(&mut self, holder: u8, by: Actor, now_ms: u32, events: &mut Vec<Event>) {
        events.push(Event::PrimaryCaptured { holder, by });
        let recipient = PRIMARY_RESET_RECIPIENT.team(holder, by.team);
        self.stop_bleeds(now_ms, events);
        for token in self.subs {
            self.force(token, PointState::Neutral, Some(None), None, now_ms, events);
        }
        self.force(
            self.marker,
            PointState::Deactivated,
            None,
            None,
            now_ms,
            events,
        );
        self.force(self.primary, PointState::Locked, None, None, now_ms, events);
        self.phase = Phase::Sub;
        self.change_points(
            recipient,
            self.rules.primary_reset_points,
            ScoreChangeReason::PrimaryObjective,
            now_ms,
            events,
        );
        self.apply_prehold(now_ms, events);
    }

    /// `team` loses `points` (never below 0); a team at 0 decides the round.
    fn change_points(
        &mut self,
        team: u8,
        points: i16,
        reason: ScoreChangeReason,
        now_ms: u32,
        events: &mut Vec<Event>,
    ) {
        let score = &mut self.scores[usize::from(team)];
        let next = score.saturating_sub(points).max(0);
        if next == *score {
            return;
        }
        *score = next;
        events.push(Event::Score {
            team,
            points: next,
            reason,
        });
        if let Some((winner, major)) = OutcomeRule::FirstToZero.decide(
            &self.scores,
            &self.rules.starting_points,
            self.rules.major_victory_percent,
        ) {
            let end_ms = now_ms.saturating_add(self.rules.end_game_delay_ms);
            self.finish(winner, major, Cause::Zero, now_ms, end_ms, events);
        }
    }

    /// Clock end (inferred): the lowest points win, ties to the lowest index.
    fn end_on_clock(&mut self, now_ms: u32, events: &mut Vec<Event>) {
        let (winner, _) = self
            .scores
            .teams()
            .min_by_key(|(team, points)| (**points, *team))
            .expect("three teams");
        let major = every_loser_keeps_share(
            &self.scores,
            &self.rules.starting_points,
            winner,
            self.rules.major_victory_percent,
        );
        self.finish(winner, major, Cause::Clock, now_ms, now_ms, events);
    }

    fn finish(
        &mut self,
        winner: u8,
        major: bool,
        cause: Cause,
        now_ms: u32,
        end_ms: u32,
        events: &mut Vec<Event>,
    ) {
        let elapsed = now_ms.saturating_sub(self.started_ms.unwrap_or(now_ms));
        let outcome = Outcome {
            winner,
            major,
            quick: elapsed <= self.rules.quick_victory_ms,
            cause,
            decided_ms: now_ms,
            end_ms,
        };
        // Scores freeze: no further bleed.
        self.bleeds = PerTeam::filled(TeamCount::THREE, Bleed::default());
        self.outcome = Some(outcome);
        events.push(Event::Ended(outcome));
    }
}

/// Major victory (inferred): every team but the winner keeps at least
/// `percent` of its starting points.
pub fn every_loser_keeps_share(
    scores: &PerTeam<i16>,
    starting: &PerTeam<i16>,
    winner: u8,
    percent: u8,
) -> bool {
    scores.others(winner).all(|(team, points)| {
        i32::from(*points) * 100 >= i32::from(starting[usize::from(team)]) * i32::from(percent)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        escalation_config::tests::{config, synthetic},
        escalation_objectives::{NO_ACTOR, NO_TEAM, PointState::*},
    };

    pub(crate) const A: Token = Token(0xa1);
    pub(crate) const B: Token = Token(0xb1);
    pub(crate) const C: Token = Token(0xc1);
    pub(crate) const D: Token = Token(0xd1);
    pub(crate) const MARKER: Token = Token(0xe1);
    pub(crate) fn actor(character: u16, team: u8) -> Actor {
        Actor {
            character,
            generation: 1,
            team,
        }
    }
    fn always(_: Actor) -> bool {
        true
    }
    fn started() -> Escalation {
        let mut game = Escalation::new(&config());
        game.start(0).unwrap();
        game
    }
    /// Capture `token` for `by`'s team: 3 s hold, then the completion.
    pub(crate) fn capture(game: &mut Escalation, token: Token, by: Actor, at: u32) -> Vec<Event> {
        game.request(token, Action::Capture, by, true, at).unwrap();
        let complete = if token == D { 30_000 } else { 20_000 };
        let mut events = game.tick(at + 3_000, always);
        events.extend(game.tick(at + 3_000 + complete, always));
        events
    }
    fn state(game: &Escalation, token: Token) -> (PointState, u8, u8) {
        let p = game.point(token).unwrap().published();
        (p.state, p.owner, p.controller)
    }
    fn scores(events: &[Event]) -> Vec<(u8, i16, ScoreChangeReason)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Score {
                    team,
                    points,
                    reason,
                } => Some((*team, *points, *reason)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_initial_states_follow_the_level_data() {
        let game = started();
        assert_eq!(state(&game, A), (Neutral, NO_TEAM, NO_TEAM));
        assert_eq!(state(&game, D), (Locked, NO_TEAM, NO_TEAM));
        assert_eq!(state(&game, MARKER), (Deactivated, NO_TEAM, NO_TEAM));
        assert_eq!(state(&game, Token(0xaa)), (Deactivated, NO_TEAM, NO_TEAM));
        // F1 and F3 are bound to the helicopter spawns' level-start entry.
        assert_eq!(state(&game, Token(0xf1)), (Completed, 2, 2));
        assert_eq!(state(&game, Token(0xf2)), (Deactivated, 2, 2));
        assert_eq!(game.scores(), [800, 800, 800]);
        assert_eq!(game.published().count(), 10);
        // Only A-D take requests; nothing before the start.
        let mut game = Escalation::new(&config());
        assert_eq!(
            game.request(A, Action::Capture, actor(1, 0), true, 0),
            Err("escalation_round_not_running")
        );
        game.start(0).unwrap();
        assert_eq!(game.start(1), Err("escalation_round_already_started"));
        for token in [MARKER, Token(0xaa), Token(0xf1)] {
            assert_eq!(
                game.request(token, Action::Capture, actor(1, 0), true, 0),
                Err("escalation_objective_not_capturable")
            );
        }
        assert_eq!(
            game.request(D, Action::Capture, actor(1, 0), true, 0),
            Err("escalation_point_action_disallowed")
        );
    }

    #[test]
    fn one_hold_bleeds_15_every_15_seconds() {
        let mut game = started();
        let events = capture(&mut game, A, actor(5, 1), 1_000);
        // Completed at 24 s; the re-check sets team 1's bleed.
        assert_eq!(state(&game, A), (Completed, 1, 1));
        assert!(events.contains(&Event::Bleed {
            team: 1,
            points: 15,
            interval_ms: 15_000
        }));
        assert_eq!(game.bleeds()[1].next_ms, Some(39_000));
        assert!(game.tick(38_999, always).is_empty());
        let events = game.tick(39_000, always);
        assert_eq!(scores(&events), [(1, 785, ScoreChangeReason::TimedBleed)]);
        // A late tick catches up every missed interval in order.
        let events = game.tick(69_000, always);
        assert_eq!(
            scores(&events),
            [
                (1, 770, ScoreChangeReason::TimedBleed),
                (1, 755, ScoreChangeReason::TimedBleed)
            ]
        );
        assert_eq!(game.scores(), [800, 755, 800]);
        // Two teams holding one each both bleed.
        capture(&mut game, B, actor(9, 2), 70_000);
        assert_eq!(game.bleeds()[2].points, 15);
        assert_eq!(game.bleeds()[1].points, 15);
        assert_eq!(game.bleeds()[0].points, 0);
    }

    #[test]
    fn a_running_capture_of_a_held_point_does_not_count_at_the_next_recheck() {
        let mut game = started();
        capture(&mut game, A, actor(5, 1), 0);
        // Team 0 is taking B; team 2 starts taking A before B completes.
        game.request(B, Action::Capture, actor(3, 0), true, 30_000)
            .unwrap();
        game.tick(33_000, always);
        game.request(A, Action::Capture, actor(9, 2), true, 40_000)
            .unwrap();
        game.tick(43_000, always);
        // Team 1 still owns A, but does not hold it.
        assert_eq!(state(&game, A), (Activated, 1, 2));
        // B completes: A, mid-capture, is held by nobody.
        game.tick(53_000, always);
        assert_eq!(game.bleeds()[1].points, 0);
        assert_eq!(game.bleeds()[2].points, 0);
        assert_eq!(game.bleeds()[0].points, 15);
    }

    #[test]
    fn bleed_intervals_restart_on_every_recheck() {
        let mut game = started();
        capture(&mut game, A, actor(5, 1), 0);
        assert_eq!(game.bleeds()[1].next_ms, Some(38_000));
        // Team 2's capture of B completes at 33 s: team 1 starts again.
        capture(&mut game, B, actor(9, 2), 10_000);
        assert_eq!(game.bleeds()[1].next_ms, Some(48_000));
        assert_eq!(game.bleeds()[2].next_ms, Some(48_000));
        assert!(scores(&game.tick(47_999, always)).is_empty());
        assert_eq!(
            scores(&game.tick(48_000, always)),
            [
                (1, 785, ScoreChangeReason::TimedBleed),
                (2, 785, ScoreChangeReason::TimedBleed)
            ]
        );

        // Without the restart, an unchanged rate keeps its interval.
        let mut value = synthetic();
        value["rules"]["restart_bleed_on_recheck"] = serde_json::json!(false);
        let mut game = Escalation::new(&Config::from_json(&value.to_string()).unwrap());
        game.start(0).unwrap();
        capture(&mut game, A, actor(5, 1), 0);
        capture(&mut game, B, actor(9, 2), 10_000);
        assert_eq!(game.bleeds()[1].next_ms, Some(38_000));
        assert_eq!(game.bleeds()[2].next_ms, Some(48_000));
    }

    #[test]
    fn two_holds_lock_the_subs_and_open_d_five_seconds_later() {
        let mut game = started();
        capture(&mut game, A, actor(5, 1), 0);
        let valor = actor(6, 1);
        game.request(B, Action::Capture, valor, true, 30_000)
            .unwrap();
        game.tick(33_000, always);
        // Team 2 is part-way through C when B completes.
        game.request(C, Action::Capture, actor(9, 2), true, 40_000)
            .unwrap();
        let events = game.tick(53_000, always);
        assert!(events.contains(&Event::Escalated {
            team: 1,
            by: Some(valor)
        }));
        assert_eq!(state(&game, A), (Locked, 1, 1));
        assert_eq!(state(&game, B), (Locked, 1, 1));
        assert_eq!(state(&game, C), (Locked, NO_TEAM, 2));
        assert_eq!(state(&game, MARKER), (Completed, NO_TEAM, NO_TEAM));
        assert_eq!(state(&game, D), (Locked, NO_TEAM, 1));
        assert_eq!(
            game.phase(),
            Phase::Opening {
                team: 1,
                at_ms: 58_000
            }
        );
        assert!(game.bleeds().iter().all(|b| *b == Bleed::default()));
        // Locked points take no requests.
        assert!(
            game.request(C, Action::Capture, actor(9, 2), true, 54_000)
                .is_err()
        );
        assert!(game.tick(57_999, always).is_empty());
        let events = game.tick(58_000, always);
        assert!(events.contains(&Event::PrimaryOpened { team: 1 }));
        assert_eq!(state(&game, D), (Deactivated, 1, 1));
        assert_eq!(game.phase(), Phase::Primary { holder: 1 });
        assert_eq!(
            game.bleeds()[1],
            Bleed {
                points: 30,
                next_ms: Some(73_000)
            }
        );
        // Two 15-point ticks came before the escalation.
        assert_eq!(
            scores(&game.tick(73_000, always)),
            [(1, 740, ScoreChangeReason::TimedBleed)]
        );
        // The holder cannot capture its own D.
        assert_eq!(
            game.request(D, Action::Capture, actor(6, 1), true, 74_000),
            Err("escalation_point_already_owned")
        );
    }

    /// The actor and owner each of `tokens` was last published with.
    fn sent(events: &[Event], tokens: [Token; 4]) -> [(PointState, u16, u8); 4] {
        tokens.map(|token| {
            events
                .iter()
                .rev()
                .find_map(|e| match e {
                    Event::Objective { token: t, entry } if *t == token => Some((
                        entry.published.state,
                        entry.published.actor,
                        entry.published.owner,
                    )),
                    _ => None,
                })
                .unwrap()
        })
    }

    /// SYNTHETIC: the client runs a locking point through the states of a
    /// capture and names a banner after the actor, so only the point whose
    /// capture caused the lock may name one.
    #[test]
    fn the_lock_names_only_the_character_whose_capture_caused_it() {
        let mut game = started();
        // A stays neutral, last touched by a team-1 player who let go.
        let quitter = actor(7, 1);
        game.request(A, Action::Capture, quitter, true, 0).unwrap();
        game.request(A, Action::Release, quitter, true, 1_000)
            .unwrap();
        capture(&mut game, B, actor(5, 1), 2_000);
        let events = capture(&mut game, C, actor(6, 1), 30_000);
        assert_eq!(
            sent(&events, [A, B, C, D]),
            [
                (Locked, NO_ACTOR, NO_TEAM),
                (Locked, NO_ACTOR, 1),
                (Locked, 6, 1),
                (Locked, NO_ACTOR, NO_TEAM),
            ]
        );
        game.tick(58_000, always);
        assert_eq!(game.phase(), Phase::Primary { holder: 1 });

        // D's capture locks it with its capturer: it just changed hands.
        let events = capture(&mut game, D, actor(9, 2), 60_000);
        assert_eq!(sent(&events, [A, B, C, D])[3], (Locked, 9, 2));

        // Team 0 escalates next, while team 2 is capturing A: nobody but C's
        // capturer is named, and D opens without its last capturer.
        capture(&mut game, B, actor(3, 0), 100_000);
        game.request(C, Action::Capture, actor(4, 0), true, 130_000)
            .unwrap();
        game.tick(133_000, always);
        game.request(A, Action::Capture, actor(9, 2), true, 140_000)
            .unwrap();
        game.tick(143_000, always);
        let events = game.tick(153_000, always);
        assert_eq!(
            sent(&events, [A, B, C, D]),
            [
                (Locked, NO_ACTOR, NO_TEAM),
                (Locked, NO_ACTOR, 0),
                (Locked, 4, 0),
                (Locked, NO_ACTOR, 2),
            ]
        );
        game.tick(158_000, always);
        assert_eq!(state(&game, D), (Deactivated, 0, 0));
        assert_eq!(game.point(D).unwrap().published().actor, NO_ACTOR);
    }

    /// SYNTHETIC: the team that captured D also escalates next, so D's lock
    /// changes nothing and is not published; it still opens without an actor.
    #[test]
    fn d_opens_without_an_actor_for_the_team_that_last_captured_it() {
        let mut game = escalated_for_team_1();
        capture(&mut game, D, actor(9, 2), 60_000);
        capture(&mut game, A, actor(9, 2), 100_000);
        capture(&mut game, B, actor(9, 2), 130_000);
        game.tick(158_000, always);
        assert_eq!(game.phase(), Phase::Primary { holder: 2 });
        assert_eq!(state(&game, D), (Deactivated, 2, 2));
        assert_eq!(game.point(D).unwrap().published().actor, NO_ACTOR);
    }

    /// SYNTHETIC: the prehold test lever holds B for team 2 from the start
    /// (its bleed runs), a team-2 capture of A then escalates, and after D's
    /// reset B is held again.
    #[test]
    fn a_prehold_holds_its_points_at_the_start_and_after_each_reset() {
        let mut game = Escalation::new(&config());
        assert_eq!(
            game.set_prehold(vec![(2, D)]),
            Err("escalation_prehold_invalid")
        );
        assert_eq!(
            game.set_prehold(vec![(3, B)]),
            Err("escalation_prehold_invalid")
        );
        assert_eq!(
            game.set_prehold(vec![(2, B), (1, B)]),
            Err("escalation_prehold_invalid")
        );
        game.set_prehold(vec![(2, B)]).unwrap();
        let events = game.start(0).unwrap();
        assert!(events.contains(&Event::Bleed {
            team: 2,
            points: 15,
            interval_ms: 15_000
        }));
        assert_eq!(state(&game, B), (Completed, 2, 2));
        assert_eq!(
            scores(&game.tick(15_000, always)),
            [(2, 785, ScoreChangeReason::TimedBleed)]
        );
        // A second hold escalates; D opens 5 s later.
        let events = capture(&mut game, A, actor(9, 2), 16_000);
        assert!(events.contains(&Event::Escalated {
            team: 2,
            by: Some(actor(9, 2))
        }));
        assert_eq!(
            game.phase(),
            Phase::Opening {
                team: 2,
                at_ms: 44_000
            }
        );
        game.tick(44_000, always);
        assert_eq!(game.phase(), Phase::Primary { holder: 2 });
        // Team 0 takes D: the reset frees A and C, and B is held again.
        capture(&mut game, D, actor(5, 0), 45_000);
        assert_eq!(game.phase(), Phase::Sub);
        assert_eq!(state(&game, A).0, Neutral);
        assert_eq!(state(&game, B), (Completed, 2, 2));
        assert_eq!(game.bleeds()[2].points, 15);
        // Without a prehold nothing is held at the start.
        let mut plain = Escalation::new(&config());
        assert!(plain.start(0).unwrap().is_empty());
    }

    fn escalated_for_team_1() -> Escalation {
        let mut game = started();
        capture(&mut game, A, actor(5, 1), 0);
        capture(&mut game, B, actor(6, 1), 30_000);
        game.tick(58_000, always);
        assert_eq!(game.phase(), Phase::Primary { holder: 1 });
        game
    }

    #[test]
    fn capturing_d_gives_its_holder_30_and_resets_the_objectives() {
        let mut game = escalated_for_team_1();
        let svr = actor(9, 2);
        game.request(D, Action::Capture, svr, true, 60_000).unwrap();
        game.tick(63_000, always);
        // Owner stays the holder until D completes.
        assert_eq!(state(&game, D), (Activated, 1, 2));
        // The holder's 30-point ticks at 73 s and 88 s come first.
        let events = game.tick(93_000, always);
        assert!(events.contains(&Event::PrimaryCaptured { holder: 1, by: svr }));
        assert_eq!(
            scores(&events),
            [
                (1, 740, ScoreChangeReason::TimedBleed),
                (1, 710, ScoreChangeReason::TimedBleed),
                (1, 680, ScoreChangeReason::PrimaryObjective)
            ]
        );
        assert_eq!(PRIMARY_RESET_RECIPIENT, ResetRecipient::Holder);
        assert_eq!(ResetRecipient::Holder.team(1, 2), 1);
        assert_eq!(ResetRecipient::Capturer.team(1, 2), 2);
        for sub in [A, B, C] {
            let (state_now, owner, _) = state(&game, sub);
            assert_eq!((state_now, owner), (Neutral, NO_TEAM));
        }
        // Controllers are not reset.
        assert_eq!(state(&game, A).2, 1);
        assert_eq!(state(&game, C).2, NO_TEAM);
        assert_eq!(state(&game, MARKER).0, Deactivated);
        assert_eq!(state(&game, D), (Locked, 2, 2));
        assert_eq!(game.phase(), Phase::Sub);
        assert!(game.bleeds().iter().all(|b| *b == Bleed::default()));
        // The sub phase runs again from neutral points.
        capture(&mut game, A, actor(9, 2), 100_000);
        assert_eq!(game.bleeds()[2].points, 15);
    }

    #[test]
    fn the_holder_may_stop_a_capture_of_d() {
        let mut game = escalated_for_team_1();
        game.request(D, Action::Capture, actor(9, 2), true, 60_000)
            .unwrap();
        game.tick(63_000, always);
        game.request(D, Action::Stop, actor(6, 1), true, 64_000)
            .unwrap();
        game.tick(67_000, always);
        assert_eq!(state(&game, D), (Deactivated, 1, 1));
        assert_eq!(game.phase(), Phase::Primary { holder: 1 });
        assert_eq!(game.bleeds()[1].points, 30);
    }

    #[test]
    fn the_first_team_to_zero_wins_after_the_end_game_delay() {
        let mut value = synthetic();
        value["rules"]["starting_points"] = serde_json::json!([800, 60, 800]);
        let mut game = Escalation::new(&Config::from_json(&value.to_string()).unwrap());
        game.start(0).unwrap();
        capture(&mut game, A, actor(5, 1), 0);
        capture(&mut game, B, actor(6, 1), 30_000);
        game.tick(58_000, always);
        // 60 - 15 - 15 = 30 at the opening; the first 30-point tick ends it.
        let events = game.tick(88_000, always);
        let outcome = Outcome {
            winner: 1,
            major: true,
            quick: true,
            cause: Cause::Zero,
            decided_ms: 73_000,
            end_ms: 75_000,
        };
        assert_eq!(events.last(), Some(&Event::Ended(outcome)));
        assert_eq!(game.scores(), [800, 0, 800]);
        assert_eq!(game.outcome(), Some(outcome));
        // Everything freezes.
        assert!(game.tick(200_000, always).is_empty());
        assert!(
            game.request(C, Action::Capture, actor(9, 2), true, 200_000)
                .is_err()
        );
    }

    #[test]
    fn the_reset_points_can_end_the_round() {
        let mut value = synthetic();
        value["rules"]["starting_points"] = serde_json::json!([800, 110, 800]);
        let mut game = Escalation::new(&Config::from_json(&value.to_string()).unwrap());
        game.start(0).unwrap();
        capture(&mut game, A, actor(5, 1), 0);
        capture(&mut game, B, actor(6, 1), 30_000);
        game.tick(58_000, always);
        assert_eq!(game.scores()[1], 80);
        game.request(D, Action::Capture, actor(9, 2), true, 60_000)
            .unwrap();
        game.tick(63_000, always);
        let events = game.tick(93_000, always);
        assert_eq!(
            scores(&events),
            [
                (1, 50, ScoreChangeReason::TimedBleed),
                (1, 20, ScoreChangeReason::TimedBleed),
                (1, 0, ScoreChangeReason::PrimaryObjective)
            ]
        );
        let Some(Event::Ended(outcome)) = events.last() else {
            panic!("{events:?}");
        };
        assert_eq!(
            (outcome.winner, outcome.cause, outcome.decided_ms),
            (1, Cause::Zero, 93_000)
        );
        assert!(outcome.quick && outcome.major);
    }

    #[test]
    fn at_the_clock_end_the_lowest_points_win() {
        let mut value = synthetic();
        value["rules"]["clock_ms"] = serde_json::json!(300_000);
        value["rules"]["quick_victory_ms"] = serde_json::json!(200_000);
        let mut game = Escalation::new(&Config::from_json(&value.to_string()).unwrap());
        game.start(0).unwrap();
        // A and B complete on the same tick: both bleed from 38 s.
        game.request(A, Action::Capture, actor(5, 1), true, 0)
            .unwrap();
        game.request(B, Action::Capture, actor(9, 2), true, 0)
            .unwrap();
        game.tick(3_000, always);
        game.tick(23_000, always);
        assert!(
            game.tick(299_999, always)
                .iter()
                .all(|e| !matches!(e, Event::Ended(_)))
        );
        let events = game.tick(300_000, always);
        let Some(Event::Ended(outcome)) = events.last() else {
            panic!("{events:?}");
        };
        // 18 ticks each; equal points go to the lower team index.
        assert_eq!(game.scores(), [800, 530, 530]);
        assert_eq!(
            *outcome,
            Outcome {
                winner: 1,
                major: true,
                quick: false,
                cause: Cause::Clock,
                decided_ms: 300_000,
                end_ms: 300_000,
            }
        );

        // With the 20:00 clock a lone holder reaches 0 first: 54 ticks.
        let mut game = started();
        capture(&mut game, A, actor(5, 1), 0);
        let events = game.tick(1_200_000, always);
        let Some(Event::Ended(outcome)) = events.last() else {
            panic!("{events:?}");
        };
        assert_eq!(
            (
                outcome.winner,
                outcome.cause,
                outcome.decided_ms,
                outcome.quick
            ),
            (1, Cause::Zero, 833_000, false)
        );
    }

    #[test]
    fn the_clock_end_picks_the_most_progress_and_a_major_needs_every_loser_at_half() {
        let mut value = synthetic();
        value["rules"]["clock_ms"] = serde_json::json!(300_000);
        value["rules"]["quick_victory_ms"] = serde_json::json!(300_000);
        let mut game = Escalation::new(&Config::from_json(&value.to_string()).unwrap());
        game.start(0).unwrap();
        capture(&mut game, A, actor(5, 2), 0);
        let events = game.tick(300_000, always);
        let Some(Event::Ended(outcome)) = events.last() else {
            panic!("{events:?}");
        };
        assert_eq!(game.scores(), [800, 800, 530]);
        assert_eq!(
            (outcome.winner, outcome.major, outcome.quick),
            (2, true, true)
        );

        let start = PerTeam::from([800_i16, 800, 800]);
        assert!(every_loser_keeps_share(
            &[400, 0, 450].into(),
            &start,
            1,
            50
        ));
        assert!(!every_loser_keeps_share(
            &[399, 0, 800].into(),
            &start,
            1,
            50
        ));
        // The winner's own points do not matter.
        assert!(every_loser_keeps_share(
            &[800, 799, 10].into(),
            &start,
            2,
            50
        ));
    }

    #[test]
    fn helicopter_spawns_release_their_bound_spawns_when_one_deactivates() {
        let mut game = started();
        // The authored Deactivated start already released the bound spawns.
        assert_eq!(state(&game, Token(0xf1)), (Completed, 2, 2));
        assert_eq!(state(&game, Token(0xf3)), (Completed, 2, 2));
        assert_eq!(state(&game, Token(0xf2)), (Deactivated, 2, 2));
        assert_eq!(state(&game, Token(0xf4)), (Deactivated, 2, 2));
        // The level moving a bound spawn back to Deactivated completes it again.
        let events = game
            .set_helicopter_spawn(Token(0xf3), Deactivated, Some(2), 5)
            .unwrap();
        assert_eq!(state(&game, Token(0xf3)), (Completed, 2, 2));
        assert!(events.contains(&Event::HelicopterSpawns {
            trigger: Token(0xf3)
        }));
        assert_eq!(
            game.set_helicopter_spawn(A, Completed, None, 10),
            Err("escalation_objective_not_helicopter_spawn")
        );
        let events = game
            .set_helicopter_spawn(Token(0xf2), Completed, Some(2), 10)
            .unwrap();
        assert_eq!(events.len(), 1);
        let events = game
            .set_helicopter_spawn(Token(0xf2), Deactivated, Some(2), 20)
            .unwrap();
        assert!(events.contains(&Event::HelicopterSpawns {
            trigger: Token(0xf2)
        }));
        assert_eq!(state(&game, Token(0xf1)).0, Completed);
        assert_eq!(state(&game, Token(0xf3)).0, Completed);
        assert_eq!(state(&game, Token(0xf4)).0, Deactivated);
        // A bound spawn completing does not trigger again.
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::HelicopterSpawns { .. }))
                .count(),
            1
        );
    }

    #[test]
    fn bunkers_stand_for_their_base_until_destroyed() {
        let config = crate::escalation_config::tests::config_with_bunkers();
        let mut game = Escalation::new(&config);
        let bunker = Token(0xb0_01);
        assert_eq!(state(&game, bunker), (Deactivated, 1, 1));
        let spawns: Vec<_> = config.forward_spawns().collect();
        let fsp = spawns.iter().find(|f| f.objective == bunker).unwrap();
        assert!(game.forward_spawn_open(fsp));
        // The helicopter spawn opens because its objective starts Completed.
        let helo = spawns.iter().find(|f| f.objective == Token(0xf1)).unwrap();
        assert!(game.forward_spawn_open(helo));
        let closed = spawns.iter().find(|f| f.objective == Token(0xf2)).unwrap();
        assert!(!game.forward_spawn_open(closed));
        assert_eq!(
            game.destroy_bunker(bunker, 5),
            Err("escalation_round_not_running")
        );
        game.start(0).unwrap();
        assert_eq!(
            game.destroy_bunker(A, 5),
            Err("escalation_objective_not_bunker")
        );
        let events = game.destroy_bunker(bunker, 5).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(state(&game, bunker), (Completed, 1, 1));
        assert!(!game.forward_spawn_open(fsp));
        // The other base's bunker still stands.
        let other = spawns
            .iter()
            .find(|f| f.objective == Token(0xb0_00))
            .unwrap();
        assert!(game.forward_spawn_open(other));
    }
}
