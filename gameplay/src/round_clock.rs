//! The match clock of 2.12 clients in the modes that end on a clock.
//!
//! A 2.12 client counts down to the last ClockEndGameTime (`020E`) it received,
//! an absolute server time. Escalation and Interdiction end their round a fixed
//! time after it starts, and it starts with the first life, up to minutes after
//! the first client joined. So GameInfo's `020E` carries the running round's
//! end, or before the start the whole clock from now, and every admitted client
//! gets the real end once when the round starts. The other modes end on points
//! alone and keep the end [`Dialect::outbound`] makes from GameInfo.
//!
//! [`Dialect::outbound`]: crate::protocol_v212::live::Dialect::outbound
use super::*;
use match_flow::Publication;
use protocol_v212::live::{CLOCK_END_GAME_TIME, clock_end_game_time};

impl<W: Write> Engine<W> {
    /// When the round clock ends a round of the selected mode: the running
    /// round's end, or a whole clock from `now` before it starts. `None` in the
    /// modes without a round clock.
    fn round_clock_end_ms(&self, now: Duration) -> Option<u32> {
        let (end, clock_ms) = if let Some(game) = &self.escalation {
            (game.game().clock_end_ms(), game.game().rules().clock_ms)
        } else if let Some(game) = &self.interdiction {
            (game.clock_end_ms(), game.rules().clock_ms)
        } else {
            return None;
        };
        Some(end.unwrap_or_else(|| (now.as_millis() as u32).saturating_add(clock_ms)))
    }

    /// Puts the round clock's end into the ClockEndGameTime that follows a
    /// GameInfo in `messages`.
    pub(crate) fn correct_clock_end(&self, messages: &mut [Vec<u8>], now: Duration) {
        let Some(end) = self.round_clock_end_ms(now) else {
            return;
        };
        let id = CLOCK_END_GAME_TIME.to_be_bytes();
        for message in messages.iter_mut().filter(|m| m.starts_with(&id)) {
            *message = clock_end_game_time(end);
        }
    }

    /// The round started: every admitted 2.12 client's clock was counting from
    /// before it. Clients still loading take theirs once they are ready.
    pub(crate) fn queue_round_clock_end(&mut self) {
        let sends = self
            .v212
            .is_some_and(|dialect| dialect.config().round_seconds > 0);
        let end = self
            .escalation
            .as_ref()
            .and_then(|game| game.game().clock_end_ms())
            .or_else(|| self.interdiction.as_ref().and_then(|g| g.clock_end_ms()));
        let Some(end) = end.filter(|_| sends) else {
            return;
        };
        for actor in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|actor| actor.claimed.is_some())
        {
            actor.queue_round(Publication::Application(clock_end_game_time(end)));
        }
    }
}
