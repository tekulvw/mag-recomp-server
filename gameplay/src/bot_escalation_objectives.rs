//! Bot objective goals for Escalation's three teams (docs/three-team-design.md,
//! "Bots"; the rules are docs/escalation-gameplay.md).
//!
//! The Escalation rules own the capture points: who holds A, B, C and D, who
//! is capturing one and which are locked. Bots never work that out
//! themselves. After every committed change (and at the start of a round) the
//! world builds a [`Board`] from the rules ([`Board::from_escalation`]) and
//! hands it to the bots ([`Engine::set_bot_escalation_board`]); the bots read
//! it when they choose where each squad goes and what its operator does on a
//! point.
//!
//! A team's goals, most urgent first:
//!
//! - **Primary phase** (D is open for the team that escalated, its *holder*):
//!   the holder defends D; every other team attacks D.
//! - **Sub phase** (D locked):
//!   1. defend each of its own sub-objectives another team is capturing;
//!   2. capture each neutral, unlocked sub-objective, in A, B, C order;
//!   3. capture each unlocked sub-objective another team holds, the holder
//!      closest to escalating first (most sub-objectives held, then fewest
//!      points left, then A, B, C order);
//!   4. guard its own sub-objectives.
//!
//! When D is captured the rules lock D, return A, B and C to neutral and
//! publish a new board; the goals above then send every team back to A, B
//! and C without anything else to reset.
//!
//! A team's squads spread over its goals in squad order: the squad in slot
//! `k` of its team (platoon × 4 + squad) takes goal `k mod n`. "Enemy" is
//! every other team.
use super::*;
use crate::teams::{PerTeam, TeamCount};

pub(crate) mod ladders;

/// Index of D in [`Board::points`] (A, B, C come first).
const D: usize = 3;
/// The defending team bots see at a point no team owns: nobody defends it,
/// every team attacks it.
pub(crate) const NO_OWNER: u8 = u8::MAX;

/// One Escalation capture point as the rules last committed it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Point {
    /// The objective's index (the object bots route to and interact with).
    pub(crate) objective: u16,
    /// Where bots go to work on it.
    pub(crate) center: [f32; 3],
    /// The team that owns it; `None` for a neutral point.
    pub(crate) owner: Option<u8>,
    /// The team whose capture of it is in progress, if any.
    pub(crate) capturing: Option<u8>,
    /// Nobody may interact with it.
    pub(crate) locked: bool,
    /// The running capture started on a neutral point although the board
    /// names another team its owner (an Interdiction post, whose other team
    /// may still stop it): the capturing team keeps it among its neutral
    /// goals. Always `false` in Escalation.
    pub(crate) neutral_capture: bool,
}

/// What the Escalation rules tell the bots: the input bots consume from
/// the rules (`escalation_rules.rs` / `escalation_match_flow.rs`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Board {
    /// A, B, C, then D.
    pub(crate) points: [Point; 4],
    /// Each team's points left; a team wins at 0. Its length is the team count.
    pub(crate) points_left: PerTeam<i16>,
}

/// What a team's squad does at an objective.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goal {
    Capture(u16),
    Defend(u16),
}
impl Goal {
    pub(crate) fn objective(self) -> u16 {
        match self {
            Self::Capture(objective) | Self::Defend(objective) => objective,
        }
    }
}

impl Board {
    pub(crate) fn team_count(&self) -> TeamCount {
        self.points_left.team_count()
    }
    /// A board the rules could have committed: distinct objectives, teams of
    /// this match, a capture only by a team other than the owner and never on
    /// a locked point.
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        let teams = self.team_count();
        for (i, point) in self.points.iter().enumerate() {
            if self.points[..i]
                .iter()
                .any(|other| other.objective == point.objective)
                || point.center.iter().any(|v| !v.is_finite())
                || point.owner.is_some_and(|team| !teams.contains(team))
                || point.capturing.is_some_and(|team| !teams.contains(team))
                || (point.capturing.is_some() && point.capturing == point.owner)
                || (point.locked && point.capturing.is_some())
            {
                return Err("invalid_bot_escalation_board");
            }
        }
        Ok(())
    }
    /// The team D is open for (the primary phase), if any.
    pub(crate) fn holder(&self) -> Option<u8> {
        let d = &self.points[D];
        d.owner.filter(|_| !d.locked)
    }
    pub(crate) fn point(&self, objective: u16) -> Option<&Point> {
        self.points.iter().find(|p| p.objective == objective)
    }
    /// Sub-objectives `team` holds.
    fn held(&self, team: u8) -> usize {
        self.points[..D]
            .iter()
            .filter(|p| p.owner == Some(team))
            .count()
    }
    /// `team`'s goals, most urgent first (see the module documentation).
    pub(crate) fn goals(&self, team: u8) -> Vec<Goal> {
        if !self.team_count().contains(team) {
            return Vec::new();
        }
        if let Some(holder) = self.holder() {
            let d = self.points[D].objective;
            return vec![if holder == team {
                Goal::Defend(d)
            } else {
                Goal::Capture(d)
            }];
        }
        let open: Vec<(usize, &Point)> = self.points[..D]
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.locked)
            .collect();
        let mut goals: Vec<Goal> = open
            .iter()
            .filter(|(_, p)| p.owner == Some(team) && p.capturing.is_some())
            .map(|(_, p)| Goal::Defend(p.objective))
            .collect();
        let neutral =
            |p: &Point| p.owner.is_none() || p.neutral_capture && p.capturing == Some(team);
        goals.extend(
            open.iter()
                .filter(|(_, p)| neutral(p))
                .map(|(_, p)| Goal::Capture(p.objective)),
        );
        let mut enemy: Vec<&(usize, &Point)> = open
            .iter()
            .filter(|(_, p)| !neutral(p) && p.owner.is_some_and(|owner| owner != team))
            .collect();
        enemy.sort_by_key(|(role, p)| {
            let owner = p.owner.unwrap_or(NO_OWNER);
            (
                std::cmp::Reverse(self.held(owner)),
                self.points_left.get(owner).copied().unwrap_or(i16::MAX),
                *role,
            )
        });
        goals.extend(enemy.into_iter().map(|(_, p)| Goal::Capture(p.objective)));
        goals.extend(
            open.iter()
                .filter(|(_, p)| p.owner == Some(team) && p.capturing.is_none())
                .map(|(_, p)| Goal::Defend(p.objective)),
        );
        goals
    }
    /// The goal of the squad with index `squad` (team × 16 + platoon × 4 +
    /// squad); `None` while its team has no goal.
    pub(crate) fn squad_goal(&self, squad: u16) -> Option<Goal> {
        let team = u8::try_from(squad / 16).ok()?;
        let goals = self.goals(team);
        if goals.is_empty() {
            return None;
        }
        Some(goals[usize::from(squad % 16) % goals.len()])
    }
    /// What a member of `team` does at `objective`: capture a point it does
    /// not own while no other team is capturing it, or stop another team's
    /// capture of its own. Nothing on a locked point.
    pub(crate) fn interaction(
        &self,
        objective: u16,
        team: u8,
    ) -> Option<protocol::ObjectiveInteractionKind> {
        use protocol::ObjectiveInteractionKind::{Activate, Deactivate};
        let point = self.point(objective).filter(|p| !p.locked)?;
        if !self.team_count().contains(team) {
            return None;
        }
        if point.owner == Some(team) {
            point.capturing.filter(|c| *c != team).map(|_| Deactivate)
        } else {
            point
                .capturing
                .is_none_or(|c| c == team)
                .then_some(Activate)
        }
    }
}

impl Board {
    /// The board of an Escalation game as its rules stand now
    /// (`escalation_rules`). `place` names each capture point's objective
    /// index and centre (the world's objective catalog); a point it cannot
    /// place is refused.
    ///
    /// While a capture runs (Activating, Activated, and Deactivating while
    /// it is being stopped) the board shows the point owned by the team it is
    /// being taken from and captured by the capturing team, even on a point
    /// that changes owner on activation: that owner may still stop the
    /// capture, so its bots must see their point under attack, and the
    /// capturers keep working it until it completes.
    pub(crate) fn from_escalation(
        game: &crate::escalation_rules::Escalation,
        config: &crate::escalation_config::Config,
        place: impl Fn(crate::escalation_config::Token) -> Option<(u16, [f32; 3])>,
    ) -> Result<Self, &'static str> {
        use crate::escalation_objectives::PointState;
        let o = &config.objectives;
        let mut points = Vec::with_capacity(4);
        for capture in [&o.a, &o.b, &o.c, &o.d] {
            let point = game
                .point(capture.token)
                .ok_or("invalid_bot_escalation_board")?;
            let (objective, center) =
                place(capture.token).ok_or("bot_escalation_point_unplaced")?;
            let published = point.published();
            let (owner, capturing) = match point.running_capture() {
                Some((from, by))
                    if matches!(
                        published.state,
                        PointState::Activating | PointState::Activated | PointState::Deactivating
                    ) =>
                {
                    (from, Some(by).filter(|&team| Some(team) != from))
                }
                _ => (point.owner(), None),
            };
            points.push(Point {
                objective,
                center,
                owner,
                capturing,
                locked: matches!(published.state, PointState::Locked | PointState::Inactive),
                neutral_capture: false,
            });
        }
        let board = Self {
            points: points
                .try_into()
                .map_err(|_| "invalid_bot_escalation_board")?,
            points_left: game.scores(),
        };
        board.validate()?;
        Ok(board)
    }
}

impl<W: Write> Engine<W> {
    /// Hand the bots the Escalation points as the rules committed them now,
    /// or `None` to stop. A round reset clears the board with the rest of the
    /// bot world; the rules publish the next round's board when it starts. A
    /// board for another team count than the world's is refused.
    pub(crate) fn set_bot_escalation_board(
        &mut self,
        board: Option<Board>,
    ) -> Result<(), &'static str> {
        if let Some(board) = &board {
            board.validate()?;
            if board.team_count() != self.team_count() {
                return Err("bot_escalation_board_team_count");
            }
        }
        self.bot_registry.director.escalation = board;
        Ok(())
    }
    pub(crate) fn bot_escalation_board(&self) -> Option<&Board> {
        self.bot_registry.director.escalation.as_ref()
    }
    /// The Escalation goal of `squad`, while the rules have published a board.
    pub(crate) fn bot_escalation_goal(&self, squad: u16) -> Option<Goal> {
        self.bot_escalation_board()?.squad_goal(squad)
    }
}

#[cfg(test)]
#[path = "bot_escalation_capture_tests.rs"]
mod capture_tests;
#[cfg(test)]
#[path = "bot_escalation_objectives_tests.rs"]
mod tests;
