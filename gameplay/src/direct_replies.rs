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
//! recipients' queues and leave as part of the ordinary reply budget. Until a
//! player has received its waiting messages it gets no newer direct message,
//! shared frame or match notice, so its order stays the one of a reply that
//! fitted. Only answers that are about the moment overtake them: time and ping
//! answers always, and on the results screen also the resends a client asks
//! for, which it has a sequence number to sort by.
//!
//! In a world with its own tick, waiting messages leave in world frames only.
//! World frames and event replies reach Horizon over different connections,
//! which route independently. A row has no sequence number, so an older one in
//! another player's event reply could arrive after a newer one in a frame, and
//! the scoreboard would stay wrong until the next change. What caused the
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

/// The client sets its clock by a time answer and its latency by a ping
/// answer. Either is wrong by as long as it waits, and neither depends on
/// anything sent before it.
fn overtakes(profile: crate::wire_profile::WireProfile, payload_hex: &str) -> bool {
    let wire = payload_hex
        .get(..4)
        .and_then(|digits| u16::from_str_radix(digits, 16).ok());
    wire == Some(profile.wire_message_type(0x000b)) || wire == Some(0x0209)
}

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
        // Converted messages that wait (`v212_surplus`) need their part too.
        let fits = self.reply_budget(&messages).is_ok_and(|(limit, total)| {
            let (count, bytes) = self.v212_surplus.size();
            self.per_recipient_reply_budget
                || messages.len() + count <= limit
                    && total + bytes <= reply_budget::LEGACY_PAYLOAD_BYTES
        });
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
        let mut unknown = BTreeSet::new();
        let profile = self.wire_profile;
        for message in messages {
            if overtakes(profile, &message.payload_hex) {
                now.push(message);
                continue;
            }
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
                None if !fits => {
                    unknown.insert(message.reservation_id);
                }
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
        if !unknown.is_empty() {
            self.record(
                json!({"op":"direct_replies_without_recipient","reservation_ids":unknown}),
                wall,
            )?;
        }
        Ok(now)
    }
}

#[cfg(test)]
#[path = "direct_replies_tests.rs"]
pub(crate) mod tests;
