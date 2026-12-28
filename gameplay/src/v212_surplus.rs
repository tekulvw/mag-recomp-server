//! Converted 2.12 messages that wait for room in a bridge reply.
//!
//! The engine fills a reply up to what Horizon accepts, and the 2.12 form can
//! be larger: `CharacterStatsComplete` brings the final sheet with it, a
//! GameInfo becomes several messages, and other messages may gain bytes. At
//! the end of a round with 32 players that made 160 messages of 128, and
//! Horizon ends the connection over one such reply.
//!
//! What exceeds the bound after the conversion waits here and goes first in
//! the next world frame (in the next reply, for a world without its own tick;
//! see `direct_replies` for why). Whatever a waiting player is sent meanwhile
//! follows behind it, except time and ping answers. The engine leaves room
//! for what waits, so it does not pile up.
use crate::reply_budget::Budget;
use crate::*;
use std::collections::{BTreeSet, VecDeque};

fn bytes(message: &OutboundMessage) -> usize {
    message.payload_hex.len() / 2
}
/// TimeResponse and PingResponse, by their 2.12 numbers.
fn overtakes(message: &OutboundMessage) -> bool {
    message.payload_hex.starts_with("000c") || message.payload_hex.starts_with("021b")
}

#[derive(Default)]
pub(crate) struct Surplus {
    waiting: VecDeque<OutboundMessage>,
    bytes: usize,
    oversized: usize,
}
impl Surplus {
    /// Messages and payload bytes that wait.
    pub(crate) fn size(&self) -> (usize, usize) {
        (self.waiting.len(), self.bytes)
    }
    /// Whether something waits for this reservation.
    pub(crate) fn waits_for(&self, reservation_id: &str) -> bool {
        self.waiting
            .iter()
            .any(|m| m.reservation_id == reservation_id)
    }
    pub(crate) fn forget(&mut self, reservation_id: &str) {
        self.waiting.retain(|m| m.reservation_id != reservation_id);
        self.bytes = self.waiting.iter().map(bytes).sum();
    }
    /// The messages of one reply within `budget`, in each recipient's order;
    /// the rest waits. `carries_waiting`: whether this reply may take what
    /// waited before.
    fn bound(
        &mut self,
        fresh: Vec<OutboundMessage>,
        budget: Budget,
        carries_waiting: bool,
    ) -> Vec<OutboundMessage> {
        let mut size: usize = fresh.iter().map(bytes).sum();
        if self.waiting.is_empty() && fresh.len() <= budget.messages && size <= budget.payload_bytes
        {
            return fresh;
        }
        let before = std::mem::take(&mut self.waiting);
        let mut behind = BTreeSet::new();
        let (mut out, fresh): (Vec<_>, Vec<_>) = fresh.into_iter().partition(overtakes);
        size = out.iter().map(bytes).sum();
        let waited = before.len();
        for (index, message) in before.into_iter().chain(fresh).enumerate() {
            if bytes(&message) > budget.payload_bytes {
                // No reply can carry it, and waiting would block its player.
                self.oversized += 1;
                continue;
            }
            let fits =
                out.len() < budget.messages && size + bytes(&message) <= budget.payload_bytes;
            if fits
                && (carries_waiting || index >= waited)
                && !behind.contains(&message.reservation_id)
            {
                size += bytes(&message);
                out.push(message);
            } else {
                behind.insert(message.reservation_id.clone());
                self.waiting.push_back(message);
            }
        }
        self.bytes = self.waiting.iter().map(bytes).sum();
        out
    }
}

impl<W: Write> Engine<W> {
    /// Keeps a converted reply within what Horizon accepts.
    pub(crate) fn bound_v212_reply(
        &mut self,
        response: &mut Response,
        carries_waiting: bool,
        wall: u64,
    ) {
        // An error reply carries nothing.
        if !response.ok {
            return;
        }
        let budget = if self.per_recipient_reply_budget {
            crate::reply_budget::PER_RECIPIENT
        } else {
            Budget::legacy(self.maximum_players)
        };
        let before = self.v212_surplus.size().0;
        let converted = std::mem::take(&mut response.messages);
        let count = converted.len();
        response.messages = self.v212_surplus.bound(converted, budget, carries_waiting);
        let (waiting, waiting_bytes) = self.v212_surplus.size();
        let oversized = std::mem::take(&mut self.v212_surplus.oversized);
        if oversized > 0 {
            let _ = self.record(
                json!({"op":"v212_message_oversized","dropped":oversized,
                    "payload_bound":budget.payload_bytes}),
                wall,
            );
        }
        if before == 0 && waiting > 0 {
            // A full log already stops the engine; the reply still goes out.
            let _ = self.record(
                json!({"op":"v212_reply_surplus","converted":count,"waiting":waiting,
                    "waiting_bytes":waiting_bytes}),
                wall,
            );
        }
    }
}

#[cfg(test)]
#[path = "v212_surplus_tests.rs"]
mod tests;
