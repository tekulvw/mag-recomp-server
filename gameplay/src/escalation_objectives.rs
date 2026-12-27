//! Escalation's three-team capture points (docs/escalation-gameplay.md).
//!
//! One [`Point`] is one objective the Escalation rules publish: its 2.12 state,
//! owner team, controller team and the character acting on it. A point with
//! hold timings can be captured by any team that does not own it, and either
//! other team may stop the capture while it runs. A point without timings
//! (the primary-phase marker, the helicopter forward spawns and the unused
//! secure-and-hold) only moves when the rules move it.
//!
//! The hold follows the same contract as the two-team secure-and-hold
//! (`domination_objective_runtime`): a capturer must stay on the point (in
//! contact, alive, the same life) for the activation time; after that the
//! capture runs on its own until it completes, unless a member of another
//! team holds the point for the deactivation time. When that stop is done:
//!
//! - by the point's owner: the capture is over and the owner keeps the point;
//! - by any other team (every team, on a neutral point): the capture runs on
//!   as that team's, on its old clock. The first capturers may stop it in
//!   turn, and because the clock never starts again no exchange of stops can
//!   keep a point open.
//!
//! The owner stays the team from before the capture until a capture
//! completes. The two-team type is left untouched: its owner never changes,
//! here it changes on every capture.
#![cfg_attr(not(test), allow(dead_code))] // Driven by escalation_match_flow; see its notes.

/// No team: the owner of an unowned point, the controller of an untouched one.
pub const NO_TEAM: u8 = 0xFF;
/// No character: the actor of a point nobody has acted on yet.
pub const NO_ACTOR: u16 = u16::MAX;

/// The rules' states of a point, numbered as the 2.12 objective states.
/// The marker and helicopter spawns go out in these states; capture points
/// (A-D) go out through the engine's 2.12 mapping (`events/escalation.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PointState {
    Inactive = 0,
    Deactivated = 1,
    Activating = 2,
    Activated = 3,
    Deactivating = 4,
    Completed = 7,
    Locked = 9,
    Neutral = 13,
}
impl PointState {
    /// The state a level's authored `InitialActiveState` value names
    /// (0 Deactivated, 1 Completed, 2 Inactive, 3 Locked, 4 Neutral).
    pub fn from_initial_active_state(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Deactivated,
            1 => Self::Completed,
            2 => Self::Inactive,
            3 => Self::Locked,
            4 => Self::Neutral,
            _ => return None,
        })
    }
    pub fn wire(self) -> u8 {
        self as u8
    }
    /// Whether a point in this state counts for its owner: settled after a
    /// capture (Completed) or after a defence or an opening (Deactivated).
    pub fn holds(self) -> bool {
        matches!(self, Self::Completed | Self::Deactivated)
    }
}

/// A character acting on a point. `generation` names the character's current
/// life, so a hold ends when the character dies and spawns again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor {
    pub character: u16,
    pub generation: u64,
    pub team: u8,
}

/// How long each part of a capture takes, from the level data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timings {
    /// The capturer's hold before the capture runs on its own.
    pub activate_ms: u32,
    /// From the end of that hold until the capture completes.
    pub complete_ms: u32,
    /// The hold of another team's member that stops a running capture.
    pub deactivate_ms: u32,
    /// A running capture may be stopped.
    pub can_deactivate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Start capturing a point the actor's team does not own.
    Capture,
    /// Stop another team's running capture.
    Stop,
    /// End the actor's hold (left the trigger, or cancelled).
    Release,
}

/// What a client sees of a point: the 2.12 StateActor fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Published {
    pub state: PointState,
    pub change_time_ms: u32,
    pub actor: u16,
    pub owner: u8,
    pub controller: u8,
}

/// One committed change of a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub previous: PointState,
    pub published: Published,
    /// The character whose action this entry starts or finishes; `None` for a
    /// change the rules made.
    pub by: Option<Actor>,
}

/// The fields an aborted capture restores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Settled {
    state: PointState,
    owner: Option<u8>,
    controller: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Capture {
    /// The capturer; after a takeover, the character that stopped the last one.
    by: Actor,
    /// What the point was before the capture began.
    before: Settled,
    /// While Activating, the end of the capturer's hold; then the completion.
    deadline_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stop {
    by: Actor,
    deadline_ms: u32,
}

#[derive(Clone, Debug)]
pub struct Point {
    timings: Option<Timings>,
    state: PointState,
    owner: Option<u8>,
    controller: Option<u8>,
    actor: u16,
    change_time_ms: u32,
    capture: Option<Capture>,
    stop: Option<Stop>,
}

impl Point {
    /// A point in its authored initial state. `timings` is `None` for a point
    /// only the rules move.
    pub fn new(state: PointState, owner: Option<u8>, timings: Option<Timings>) -> Self {
        Self {
            timings,
            state,
            owner,
            controller: owner,
            actor: NO_ACTOR,
            change_time_ms: 0,
            capture: None,
            stop: None,
        }
    }

    pub fn owner(&self) -> Option<u8> {
        self.owner
    }
    /// The team counting this point as held, if any.
    pub fn held_by(&self) -> Option<u8> {
        self.owner.filter(|_| self.state.holds())
    }
    pub fn published(&self) -> Published {
        Published {
            state: self.state,
            change_time_ms: self.change_time_ms,
            actor: self.actor,
            owner: self.owner.unwrap_or(NO_TEAM),
            controller: self.controller.unwrap_or(NO_TEAM),
        }
    }
    /// The running timers a client counts down, as `(expiration, deactivation)`
    /// times: the end of the capturer's hold while Activating, the capture's
    /// completion while Activated, and the stop's end while Deactivating
    /// (the completion stays). Zero when nothing runs.
    pub fn timers(&self) -> (u32, u32) {
        let capture = self.capture.map_or(0, |c| c.deadline_ms);
        match self.state {
            PointState::Activating | PointState::Activated => (capture, 0),
            PointState::Deactivating => (capture, self.stop.map_or(0, |s| s.deadline_ms)),
            _ => (0, 0),
        }
    }
    /// While a capture runs (Activating, Activated, or Deactivating while
    /// another team stops it): the team that owns the point, if any, and the
    /// capturing team.
    pub fn running_capture(&self) -> Option<(Option<u8>, u8)> {
        self.capture.map(|c| (c.before.owner, c.by.team))
    }
    /// The character whose capture is running, while one runs (also while
    /// another team stops it).
    pub fn capturer(&self) -> Option<Actor> {
        self.capture.map(|c| c.by)
    }
    /// The character holding the point right now (capturing or stopping).
    pub fn holder(&self) -> Option<Actor> {
        match self.state {
            PointState::Activating => self.capture.map(|c| c.by),
            PointState::Deactivating => self.stop.map(|s| s.by),
            _ => None,
        }
    }

    fn enter(&mut self, state: PointState, by: Option<Actor>, now_ms: u32) -> Entry {
        let previous = self.state;
        self.state = state;
        self.change_time_ms = now_ms;
        if let Some(actor) = by {
            self.actor = actor.character;
        }
        Entry {
            previous,
            published: self.published(),
            by,
        }
    }

    fn settled(&self) -> Settled {
        Settled {
            state: self.state,
            owner: self.owner,
            controller: self.controller,
        }
    }

    /// Apply one player request. `in_range` is the caller's contact check
    /// (trigger, on foot); a release needs no contact.
    pub fn request(
        &mut self,
        action: Action,
        actor: Actor,
        in_range: bool,
        now_ms: u32,
    ) -> Result<Entry, &'static str> {
        let timings = self.timings.ok_or("escalation_point_not_interactive")?;
        if actor.team > 2 {
            return Err("escalation_point_invalid_team");
        }
        if action == Action::Release {
            if self.holder() != Some(actor) {
                return Err("escalation_point_not_holding");
            }
            return Ok(self.release(now_ms));
        }
        if !in_range {
            return Err("escalation_point_out_of_range");
        }
        match (action, self.state) {
            (
                Action::Capture,
                PointState::Neutral | PointState::Deactivated | PointState::Completed,
            ) => {
                if self.owner == Some(actor.team) {
                    return Err("escalation_point_already_owned");
                }
                self.capture = Some(Capture {
                    by: actor,
                    before: self.settled(),
                    deadline_ms: now_ms.wrapping_add(timings.activate_ms),
                });
                self.controller = Some(actor.team);
                Ok(self.enter(PointState::Activating, Some(actor), now_ms))
            }
            (Action::Stop, PointState::Activated) => {
                let capture = self.capture.ok_or("escalation_point_no_capture")?;
                if !timings.can_deactivate {
                    return Err("escalation_point_stop_disabled");
                }
                if capture.by.team == actor.team {
                    return Err("escalation_point_own_capture");
                }
                // Due, though not polled yet: a stop now would hold it open.
                if now_ms >= capture.deadline_ms {
                    return Err("escalation_point_capture_over");
                }
                self.stop = Some(Stop {
                    by: actor,
                    deadline_ms: now_ms.wrapping_add(timings.deactivate_ms),
                });
                self.controller = Some(actor.team);
                Ok(self.enter(PointState::Deactivating, Some(actor), now_ms))
            }
            _ => Err("escalation_point_action_disallowed"),
        }
    }

    /// Back to the running capture and its capturer. `by` ended a stop.
    fn resume(&mut self, by: Actor, now_ms: u32) -> Entry {
        let capturer = self.capture.expect("a stop has a running capture").by;
        self.stop = None;
        self.controller = Some(capturer.team);
        self.actor = capturer.character;
        Entry {
            by: Some(by),
            ..self.enter(PointState::Activated, None, now_ms)
        }
    }

    /// An ended hold: an aborted capture leaves the point as it was; an
    /// aborted stop lets the capture run on.
    fn release(&mut self, now_ms: u32) -> Entry {
        match self.state {
            PointState::Activating => {
                let capture = self.capture.take().expect("activating point has a capture");
                self.owner = capture.before.owner;
                self.controller = capture.before.controller;
                self.enter(capture.before.state, Some(capture.by), now_ms)
            }
            PointState::Deactivating => {
                let stop = self.stop.expect("deactivating point has a stop");
                self.resume(stop.by, now_ms)
            }
            _ => unreachable!("release without a holder"),
        }
    }

    /// The next due change: a holder that is no longer current (dead, left,
    /// a new life) releases; an expired timer advances the capture. A stop's
    /// end keeps the point for its owner and hands the capture to any other
    /// team (see the module documentation).
    pub fn poll(&mut self, now_ms: u32, is_current: impl Fn(Actor) -> bool) -> Option<Entry> {
        if let Some(holder) = self.holder()
            && !is_current(holder)
        {
            return Some(self.release(now_ms));
        }
        let timings = self.timings?;
        match self.state {
            PointState::Activating => {
                let capture = self.capture.as_mut()?;
                if now_ms < capture.deadline_ms {
                    return None;
                }
                capture.deadline_ms = now_ms.wrapping_add(timings.complete_ms);
                let by = capture.by;
                Some(self.enter(PointState::Activated, Some(by), now_ms))
            }
            PointState::Activated => {
                let capture = self.capture?;
                if now_ms < capture.deadline_ms {
                    return None;
                }
                self.capture = None;
                self.owner = Some(capture.by.team);
                self.controller = Some(capture.by.team);
                Some(self.enter(PointState::Completed, Some(capture.by), now_ms))
            }
            PointState::Deactivating => {
                let stop = self.stop?;
                if now_ms < stop.deadline_ms {
                    return None;
                }
                if self.owner != Some(stop.by.team) {
                    self.capture.as_mut()?.by = stop.by;
                    return Some(self.resume(stop.by, now_ms));
                }
                self.stop = None;
                self.capture = None;
                self.controller = self.owner;
                Some(self.enter(PointState::Deactivated, Some(stop.by), now_ms))
            }
            _ => None,
        }
    }

    /// Forget the last actor, for a change the rules make that no character
    /// caused. The next entry carries it; nothing is published for this alone.
    pub fn clear_actor(&mut self) {
        self.actor = NO_ACTOR;
    }

    /// A change the rules make. Any running hold ends without completing.
    /// `owner` replaces the owner when given and `controller` the controller;
    /// otherwise both, and the last actor, are kept.
    pub fn force(
        &mut self,
        state: PointState,
        owner: Option<Option<u8>>,
        controller: Option<u8>,
        now_ms: u32,
    ) -> Option<Entry> {
        let owner = owner.unwrap_or(self.owner);
        let controller = controller.or(self.controller);
        if self.state == state && self.owner == owner && self.controller == controller {
            return None;
        }
        self.capture = None;
        self.stop = None;
        self.owner = owner;
        self.controller = controller;
        Some(self.enter(state, None, now_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMINGS: Timings = Timings {
        activate_ms: 3_000,
        complete_ms: 20_000,
        deactivate_ms: 3_000,
        can_deactivate: true,
    };
    fn actor(character: u16, team: u8) -> Actor {
        Actor {
            character,
            generation: 1,
            team,
        }
    }
    fn neutral() -> Point {
        Point::new(PointState::Neutral, None, Some(TIMINGS))
    }
    fn always(_: Actor) -> bool {
        true
    }

    #[test]
    fn initial_active_states_map_to_their_wire_states() {
        let mapped: Vec<_> = (0..=5)
            .map(|v| PointState::from_initial_active_state(v).map(PointState::wire))
            .collect();
        assert_eq!(mapped, [Some(1), Some(7), Some(0), Some(9), Some(13), None]);
    }

    #[test]
    fn timers_follow_the_running_hold_capture_and_stop() {
        let mut point = Point::new(PointState::Completed, Some(1), Some(TIMINGS));
        assert_eq!(point.timers(), (0, 0));
        point
            .request(Action::Capture, actor(5, 0), true, 100)
            .unwrap();
        assert_eq!(point.timers(), (3_100, 0));
        point.poll(3_100, always).unwrap();
        assert_eq!(point.timers(), (23_100, 0));
        point
            .request(Action::Stop, actor(6, 1), true, 4_000)
            .unwrap();
        assert_eq!(point.timers(), (23_100, 7_000));
        point.poll(7_000, always).unwrap();
        assert_eq!(point.timers(), (0, 0));
    }

    #[test]
    fn a_neutral_capture_stays_unowned_until_it_completes() {
        let mut point = neutral();
        assert_eq!(point.published().owner, NO_TEAM);
        assert_eq!(point.published().controller, NO_TEAM);
        assert_eq!(point.published().actor, NO_ACTOR);
        let svr = actor(40, 2);
        let entry = point.request(Action::Capture, svr, true, 100).unwrap();
        assert_eq!(entry.previous, PointState::Neutral);
        assert_eq!(
            entry.published,
            Published {
                state: PointState::Activating,
                change_time_ms: 100,
                actor: 40,
                owner: NO_TEAM,
                controller: 2,
            }
        );
        assert_eq!(point.poll(3_099, always), None);
        let activated = point.poll(3_100, always).unwrap();
        assert_eq!(activated.published.state, PointState::Activated);
        assert_eq!(activated.published.owner, NO_TEAM);
        // The capture runs on its own: the capturer may leave.
        assert_eq!(point.poll(23_099, |_| false), None);
        let done = point.poll(23_100, |_| false).unwrap();
        assert_eq!(done.published.state, PointState::Completed);
        assert_eq!((done.published.owner, done.published.controller), (2, 2));
        assert_eq!(done.by, Some(svr));
        assert_eq!(point.held_by(), Some(2));
    }

    #[test]
    fn leaving_or_dying_during_the_hold_restores_the_point() {
        let mut point = Point::new(PointState::Completed, Some(0), Some(TIMINGS));
        let capturer = actor(7, 1);
        point.request(Action::Capture, capturer, true, 0).unwrap();
        assert_eq!(point.held_by(), None);
        assert_eq!(
            point.request(Action::Release, actor(8, 1), true, 5),
            Err("escalation_point_not_holding")
        );
        let back = point.request(Action::Release, capturer, false, 10).unwrap();
        assert_eq!(back.published.state, PointState::Completed);
        assert_eq!((back.published.owner, back.published.controller), (0, 0));
        // A new life is not the same holder.
        point.request(Action::Capture, capturer, true, 20).unwrap();
        let back = point
            .poll(21, |a| a.generation == capturer.generation + 1)
            .unwrap();
        assert_eq!(back.published.state, PointState::Completed);
        assert_eq!(point.held_by(), Some(0));
    }

    /// A point `owner` held (or a neutral one), captured by character 30 of
    /// team 2 from 0 ms; its hold ended at 3 s, so it completes at 23 s.
    fn captured_by_team_2(owner: Option<u8>) -> Point {
        let state = owner.map_or(PointState::Neutral, |_| PointState::Completed);
        let mut point = Point::new(state, owner, Some(TIMINGS));
        point
            .request(Action::Capture, actor(30, 2), true, 0)
            .unwrap();
        point.poll(3_000, always).unwrap();
        point
    }

    #[test]
    fn the_owner_keeps_its_point_when_it_stops_a_capture() {
        let mut point = captured_by_team_2(Some(0));
        let valor = actor(10, 0);
        let stopping = point.request(Action::Stop, valor, true, 4_000).unwrap();
        assert_eq!(stopping.published.state, PointState::Deactivating);
        assert_eq!(
            (stopping.published.owner, stopping.published.actor),
            (0, 10)
        );
        // Letting go gives the capture back to its capturer, on its old clock.
        let resumed = point.request(Action::Release, valor, true, 5_000).unwrap();
        assert_eq!(resumed.published.state, PointState::Activated);
        assert_eq!((resumed.published.owner, resumed.published.actor), (0, 30));
        assert_eq!(point.capturer(), Some(actor(30, 2)));
        assert_eq!(point.timers(), (23_000, 0));
        point.request(Action::Stop, valor, true, 6_000).unwrap();
        let defended = point.poll(9_000, always).unwrap();
        assert_eq!(
            defended.published,
            Published {
                state: PointState::Deactivated,
                change_time_ms: 9_000,
                actor: 10,
                owner: 0,
                controller: 0,
            }
        );
        assert_eq!(defended.by, Some(valor));
        assert_eq!(point.held_by(), Some(0));
        assert_eq!(point.running_capture(), None);
    }

    #[test]
    fn a_team_that_does_not_own_the_point_takes_the_capture_over() {
        for owner in [None, Some(0)] {
            let mut point = captured_by_team_2(owner);
            let raven = actor(20, 1);
            let stopping = point.request(Action::Stop, raven, true, 4_000).unwrap();
            assert_eq!(stopping.published.state, PointState::Deactivating);
            assert_eq!(point.timers(), (23_000, 7_000));
            assert_eq!(point.poll(6_999, always), None);
            // The capture runs on, now the stopper's, and still ends at 23 s.
            let taken = point.poll(7_000, always).unwrap();
            assert_eq!(taken.previous, PointState::Deactivating);
            assert_eq!(taken.published.state, PointState::Activated);
            assert_eq!(taken.published.owner, owner.unwrap_or(NO_TEAM));
            assert_eq!(taken.published.actor, 20);
            assert_eq!(point.running_capture(), Some((owner, 1)));
            assert_eq!(point.timers(), (23_000, 0));
            assert_eq!(point.held_by(), None);
            // Nobody has to stay at the point.
            assert_eq!(point.poll(22_999, |_| false), None);
            let done = point.poll(23_000, |_| false).unwrap();
            assert_eq!(done.published.state, PointState::Completed);
            assert_eq!(done.by, Some(raven));
            assert_eq!(point.held_by(), Some(1));
        }
    }

    #[test]
    fn a_taken_over_capture_can_be_stopped_by_either_other_team() {
        // The first capturers win it back.
        let mut point = captured_by_team_2(Some(0));
        point
            .request(Action::Stop, actor(20, 1), true, 4_000)
            .unwrap();
        point.poll(7_000, always).unwrap();
        assert_eq!(
            point.request(Action::Stop, actor(21, 1), true, 7_500),
            Err("escalation_point_own_capture")
        );
        let mut again = point.clone();
        again
            .request(Action::Stop, actor(31, 2), true, 8_000)
            .unwrap();
        again.poll(11_000, always).unwrap();
        assert_eq!(again.running_capture(), Some((Some(0), 2)));
        assert_eq!(again.capturer(), Some(actor(31, 2)));
        assert_eq!(again.timers(), (23_000, 0));
        // The owner ends it.
        point
            .request(Action::Stop, actor(10, 0), true, 8_000)
            .unwrap();
        let defended = point.poll(11_000, always).unwrap();
        assert_eq!(defended.published.state, PointState::Deactivated);
        assert_eq!(point.held_by(), Some(0));
    }

    #[test]
    fn stops_are_refused_for_the_capturers_and_outside_a_running_capture() {
        let mut point = captured_by_team_2(None);
        for character in [30, 31] {
            assert_eq!(
                point.request(Action::Stop, actor(character, 2), true, 4_000),
                Err("escalation_point_own_capture")
            );
        }
        assert_eq!(
            point.request(Action::Stop, actor(10, 0), false, 4_000),
            Err("escalation_point_out_of_range")
        );
        // A capture whose time is up is over, even before it is polled.
        assert_eq!(
            point.request(Action::Stop, actor(10, 0), true, 23_000),
            Err("escalation_point_capture_over")
        );
        // Not during the capturer's own hold, nor while another stop runs.
        let mut holding = neutral();
        holding
            .request(Action::Capture, actor(30, 2), true, 0)
            .unwrap();
        assert_eq!(
            holding.request(Action::Stop, actor(10, 0), true, 1_000),
            Err("escalation_point_action_disallowed")
        );
        point
            .request(Action::Stop, actor(10, 0), true, 4_000)
            .unwrap();
        assert_eq!(
            point.request(Action::Stop, actor(20, 1), true, 4_500),
            Err("escalation_point_action_disallowed")
        );
        let mut fixed = Point::new(
            PointState::Neutral,
            None,
            Some(Timings {
                can_deactivate: false,
                ..TIMINGS
            }),
        );
        fixed
            .request(Action::Capture, actor(30, 2), true, 0)
            .unwrap();
        fixed.poll(3_000, always).unwrap();
        assert_eq!(
            fixed.request(Action::Stop, actor(10, 0), true, 4_000),
            Err("escalation_point_stop_disabled")
        );
    }

    /// Teams 0 and 1 stop each other without pause: the capture still ends
    /// when its own clock runs out, or with the stop running at that moment.
    #[test]
    fn teams_stopping_each_other_cannot_keep_a_neutral_point_open() {
        let mut point = captured_by_team_2(None);
        let mut now = 3_000;
        let mut turn = 0;
        let done = loop {
            now += 100;
            assert!(now <= 26_000, "still contested at {now}");
            if let Some(entry) = point.poll(now, always)
                && entry.published.state == PointState::Completed
            {
                break entry;
            }
            let stopper = actor(10 + turn, turn as u8);
            if point.request(Action::Stop, stopper, true, now).is_ok() {
                turn = 1 - turn;
            }
        };
        assert_eq!(point.held_by(), Some(done.by.unwrap().team));
    }

    #[test]
    fn the_owner_changes_only_when_a_capture_completes() {
        let mut point = Point::new(PointState::Deactivated, Some(1), Some(TIMINGS));
        point
            .request(Action::Capture, actor(3, 0), true, 0)
            .unwrap();
        let activated = point.poll(3_000, always).unwrap();
        assert_eq!(
            (activated.published.owner, activated.published.controller),
            (1, 0)
        );
        assert_eq!(point.poll(22_999, always), None);
        let done = point.poll(23_000, always).unwrap();
        assert_eq!(done.published.owner, 0);
    }

    #[test]
    fn owners_cannot_capture_and_locked_or_rule_points_refuse_requests() {
        let mut point = Point::new(PointState::Completed, Some(2), Some(TIMINGS));
        assert_eq!(
            point.request(Action::Capture, actor(1, 2), true, 0),
            Err("escalation_point_already_owned")
        );
        assert_eq!(
            point.request(Action::Capture, actor(1, 0), false, 0),
            Err("escalation_point_out_of_range")
        );
        assert_eq!(
            point.request(Action::Capture, actor(1, 3), true, 0),
            Err("escalation_point_invalid_team")
        );
        point.force(PointState::Locked, None, None, 5).unwrap();
        assert_eq!(
            point.request(Action::Capture, actor(1, 0), true, 6),
            Err("escalation_point_action_disallowed")
        );
        assert_eq!(point.held_by(), None);
        assert_eq!(point.owner(), Some(2));
        let mut marker = Point::new(PointState::Deactivated, None, None);
        assert_eq!(
            marker.request(Action::Capture, actor(1, 0), true, 0),
            Err("escalation_point_not_interactive")
        );
    }

    #[test]
    fn forcing_ends_a_running_hold_and_keeps_controller_and_actor() {
        let mut point = neutral();
        point
            .request(Action::Capture, actor(9, 1), true, 0)
            .unwrap();
        let locked = point.force(PointState::Locked, None, None, 10).unwrap();
        assert_eq!(locked.by, None);
        assert_eq!(
            (locked.published.controller, locked.published.actor),
            (1, 9)
        );
        assert_eq!(point.poll(10_000, always), None);
        let reset = point
            .force(PointState::Neutral, Some(None), None, 20)
            .unwrap();
        assert_eq!(
            (reset.published.owner, reset.published.controller),
            (NO_TEAM, 1)
        );
        assert_eq!(point.force(PointState::Neutral, Some(None), None, 30), None);
    }
}
