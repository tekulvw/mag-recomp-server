//! Direct messages that wait for room in a bridge reply.
//!
//! Direct messages are the ones a tick or an event makes for named players
//! itself, instead of queueing shared frames: event answers, scoreboard rows,
//! revive notices. A scoreboard row goes to every connected player, so their
//! number is the rows of one tick times the players. One reply carries at
//! most 128 (32 in a world of at most 8 players) and 24,000 bytes of them:
//! four rows with 32 players. A rocket among bots or a few players dying in
//! the same tick makes more.
//!
//! When a reply's direct messages do not fit, all of them wait in their
//! recipients' queues, and `drain_shared` sends them, from the same reply on,
//! as part of the ordinary reply budget. Until a player has received its
//! waiting messages it gets no newer direct message, shared frame or match
//! notice, so its order stays the one of a reply that fitted. What caused the
//! messages is committed once, in the tick that made them; only the delivery
//! takes longer. A queue leaves with its player and never reaches the next
//! occupant of the slot. A finished match's players keep theirs
//! (`match_cohorts`).
use super::*;
use std::collections::BTreeSet;

/// The most direct messages that wait for one player. A tick can kill each of
/// a world's 256 characters once, which makes at most a row for the victim
/// and one for the killer per death, so deaths alone stay far below it. A
/// player who reaches it is released as `replication_backlogged`, like one
/// whose shared queue is full.
pub(crate) const MAX_WAITING: usize = 2048;

/// Refuses a message that no reply can ever carry.
pub(crate) fn check_sizes(messages: &[OutboundMessage]) -> Result<(), &'static str> {
    let largest = messages.iter().map(|m| m.payload_hex.len() / 2).max();
    if largest.is_some_and(|bytes| bytes > reply_budget::LEGACY_PAYLOAD_BYTES) {
        return Err("shared_reply_budget_exceeded");
    }
    Ok(())
}

impl<W: Write> Engine<W> {
    fn direct_recipient(&mut self, id: &str) -> Option<&mut Active> {
        if self.active.as_ref().is_some_and(|a| a.reservation.id == id) {
            return self.active.as_mut();
        }
        self.peers.get_mut(id).or_else(|| {
            self.results_cohorts
                .values_mut()
                .find_map(|cohort| cohort.actors.get_mut(id))
        })
    }

    /// Returns the direct messages this reply carries at once: all of them if
    /// they fit and nobody waits. The rest join their recipients' queues.
    pub(crate) fn admit_direct(
        &mut self,
        messages: Vec<OutboundMessage>,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        check_sizes(&messages)?;
        let fits = self.reply_budget(&messages).is_ok();
        let waiting: usize = self
            .active
            .iter()
            .chain(self.peers.values())
            .chain(
                self.results_cohorts
                    .values()
                    .flat_map(|c| c.actors.values()),
            )
            .map(|actor| actor.pending_direct.len())
            .sum();
        if fits && waiting == 0 {
            return Ok(messages);
        }
        if !fits {
            let recipients: BTreeSet<_> = messages.iter().map(|m| &m.reservation_id).collect();
            self.record(
                json!({"op":"direct_replies_deferred","messages":messages.len(),
                    "recipients":recipients.len(),"already_waiting":waiting,
                    "queue_bound":MAX_WAITING}),
                wall,
            )?;
        }
        let mut now = Vec::new();
        let mut full = BTreeSet::new();
        for message in messages {
            match self.direct_recipient(&message.reservation_id) {
                Some(actor) if !fits || !actor.pending_direct.is_empty() => {
                    if actor.pending_direct.len() < MAX_WAITING {
                        actor
                            .pending_direct
                            .push_back(protocol::decode_hex(&message.payload_hex));
                    } else {
                        actor.replication_backlogged = true;
                        full.insert(message.reservation_id);
                    }
                }
                // Nobody by that name any more: Horizon has no recipient either.
                None if !fits => {}
                _ => now.push(message),
            }
        }
        if !full.is_empty() {
            self.record(
                json!({"op":"direct_replies_full","reservation_ids":full,
                    "queue_bound":MAX_WAITING}),
                wall,
            )?;
        }
        Ok(now)
    }
}

#[cfg(test)]
#[path = "direct_replies_tests.rs"]
pub(crate) mod tests;
