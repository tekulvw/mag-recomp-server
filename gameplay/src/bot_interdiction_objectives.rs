//! Bot objective goals for Interdiction's three posts
//! (docs/interdiction-gameplay.md, "Bots").
//!
//! Interdiction bots read the same [`Board`] Escalation bots read, so the
//! squad goals, operators, assault waves and squad orders apply unchanged.
//! The rules (`interdiction_rules`) own the posts; after every committed
//! change the world builds a board from them ([`Board::from_interdiction`])
//! and hands it to the bots.
//!
//! The board's three sub-objectives are the posts, in the config's order. Its
//! fourth (primary) entry has no Interdiction counterpart: it is a placeholder
//! that is always locked, at no objective any squad or bot can reach, so the
//! board stays in its sub phase for the whole round.
//!
//! A post's owner on the board is the team that holds it settled (team 0
//! after Completed, team 1 after Deactivated); a neutral post has none. While
//! a capture is under way (its activation hold, its completion timer, and a
//! stop of it), the capturing team is shown capturing the post and the other
//! team is shown owning it, whoever held it before: that team can still stop
//! the capture, and wins the post by doing so, so its bots must see the post
//! under attack and its operator keeps its place while its stop runs. A
//! capture of a neutral post stays among the capturing team's neutral goals
//! (`Point::neutral_capture`), so its squads keep working it.
use super::*;
use crate::bot_escalation_objectives::{Board, Point};
use crate::interdiction_config::Config;
use crate::interdiction_rules::Interdiction;
use crate::replication::ObjectiveState;

/// The placeholder primary entry's objective index: no post, catalog object
/// or squad lane uses it.
pub(crate) const NO_PRIMARY: u16 = u16::MAX;

impl Board {
    /// The board of an Interdiction match as its rules stand now.
    pub(crate) fn from_interdiction(
        game: &Interdiction,
        config: &Config,
    ) -> Result<Self, &'static str> {
        let mut points = Vec::with_capacity(4);
        for post in config.captures() {
            let rules_point = game
                .point(post.token)
                .ok_or("invalid_bot_interdiction_board")?;
            let published = rules_point.published();
            let (owner, capturing) = match published.state {
                ObjectiveState::Completed => (Some(0), None),
                ObjectiveState::Deactivated => (Some(1), None),
                // Team 0's capture, and team 1 stopping it.
                ObjectiveState::Activating
                | ObjectiveState::Activated
                | ObjectiveState::Deactivating => (Some(1), Some(0)),
                // Team 1's capture, and team 0 stopping it.
                ObjectiveState::Retaking
                | ObjectiveState::Retaken
                | ObjectiveState::CancelRetaken => (Some(0), Some(1)),
                _ => (None, None),
            };
            points.push(Point {
                objective: post.object_index,
                center: post.position,
                owner,
                capturing,
                locked: false,
                neutral_capture: capturing.is_some()
                    && rules_point.capture_started_from() == Some(ObjectiveState::Neutral),
            });
        }
        let first = points
            .first()
            .ok_or("invalid_bot_interdiction_board")?
            .center;
        points.push(Point {
            objective: NO_PRIMARY,
            center: first,
            owner: None,
            capturing: None,
            locked: true,
            neutral_capture: false,
        });
        let board = Self {
            points: points
                .try_into()
                .map_err(|_| "invalid_bot_interdiction_board")?,
            points_left: game.scores().into(),
        };
        board.validate()?;
        Ok(board)
    }
}

impl<W: Write> Engine<W> {
    /// The teams the Interdiction rules would take a new capture or stop
    /// from at a post now (a neutral post: both; a settled post: the team
    /// not holding it; a running capture past its activation hold: the team
    /// that may stop it; during any hold: neither). `None` outside
    /// Interdiction.
    pub(crate) fn interdiction_post_teams(
        &self,
        token: crate::interdiction_config::Token,
    ) -> Option<Vec<u8>> {
        use ObjectiveState::*;
        let state = self.interdiction.as_ref()?.point(token)?.published().state;
        Some(match state {
            Neutral => vec![0, 1],
            Deactivated | Retaken => vec![0],
            Completed | Activated => vec![1],
            _ => Vec::new(),
        })
    }
    /// The capture points bots operate on, with the actor holding each: an
    /// Escalation match's A-D or an Interdiction match's posts, in their
    /// config's order. Empty in every other mode.
    pub(crate) fn bot_capture_points(
        &self,
    ) -> Vec<(
        &crate::escalation_config::CapturePoint,
        Option<crate::escalation_objectives::Actor>,
    )> {
        if let (Some(config), Some(game)) = (self.escalation_config.as_deref(), &self.escalation) {
            return config
                .captures()
                .map(|point| {
                    let holder = game.game().point(point.token).and_then(|p| p.holder());
                    (point, holder)
                })
                .collect();
        }
        if let (Some(config), Some(game)) =
            (self.interdiction_config.as_deref(), &self.interdiction)
        {
            return config
                .captures()
                .map(|point| (point, game.point(point.token).and_then(|p| p.holder())))
                .collect();
        }
        Vec::new()
    }
    /// Hand the bots the posts of a match whose rules have not done so yet:
    /// they do for the first time late in its first tick.
    pub(crate) fn publish_first_bot_interdiction_board(&mut self) -> Result<(), &'static str> {
        if self.bot_escalation_board().is_some() {
            return Ok(());
        }
        let Some(config) = self.interdiction_config.clone() else {
            return Ok(());
        };
        let Some(game) = self.interdiction.take() else {
            return Ok(());
        };
        let published = self.publish_bot_interdiction_board(&game, &config);
        self.interdiction = Some(game);
        published
    }
    /// Hand the bots the posts as the Interdiction rules hold them now.
    pub(crate) fn publish_bot_interdiction_board(
        &mut self,
        game: &Interdiction,
        config: &Config,
    ) -> Result<(), &'static str> {
        let board = Board::from_interdiction(game, config).ok();
        self.set_bot_escalation_board(board)
    }
}

#[cfg(test)]
#[path = "bot_interdiction_objectives_tests.rs"]
mod tests;
