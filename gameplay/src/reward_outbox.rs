//! Rewards waiting for Horizon to store them.
//!
//! Horizon confirms a reward once the character database has it. While the
//! database stalls nothing is confirmed, so the queue grows. That must never
//! reach the match: no action asks whether there is room, and a tick or a
//! player's event cannot fail here. When the database answers again, the queue
//! drains oldest first and every reward keeps its ID, so it is stored once.
use crate::progression::RewardEvent;
use crate::*;

/// Ten minutes for 32 players who all earn as fast as the busiest minute seen
/// on a public server (100 rewards). About 20 MB when full.
pub const MAX_PENDING_REWARDS: usize = 32_768;
/// Room that only terminal rewards may use, so match results outlast a full
/// queue: one terminal callback per bounded human, with up to 128 authored
/// objective vector rows (repetitions included) and one result.
const MAX_TERMINAL_REWARDS: usize = crate::world_capacity::MAX_ADMITTED_HUMANS * (128 + 1);
/// Above this the wait is worth a log line, below half of it it is over.
const BACKLOG: usize = 256;
const NOTICE_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(crate) struct Backlog {
    /// Rewards lost since the worker started: to a full queue, or with the
    /// Medius process whose players earned them.
    dropped: u64,
    reported: u64,
    announced: bool,
    next_notice: Duration,
    /// The last tick, to date what is queued.
    clock: Duration,
}

/// The queue as an effect callback changes it: a length to go back to and what
/// was added after it. Callbacks only append; acknowledgements never run inside
/// one. A copy of the whole queue would cost every explosion during a stall.
pub(crate) struct Stage {
    base: usize,
    added: Vec<RewardEvent>,
    dropped: u64,
}
impl Stage {
    pub(crate) fn capture<W: Write>(engine: &Engine<W>) -> Self {
        Self {
            base: engine.reward_order.len(),
            added: Vec::new(),
            dropped: engine.reward_backlog.dropped,
        }
    }
    /// The present queue, described from this earlier capture.
    pub(crate) fn advanced<W: Write>(&self, engine: &Engine<W>) -> Self {
        Self {
            base: self.base,
            added: engine
                .reward_order
                .iter()
                .skip(self.base)
                .filter_map(|(id, _)| engine.pending_rewards.get(id).cloned())
                .collect(),
            dropped: engine.reward_backlog.dropped,
        }
    }
    pub(crate) fn install<W: Write>(self, engine: &mut Engine<W>) {
        while engine.reward_order.len() > self.base {
            let (id, _) = engine.reward_order.pop_back().expect("longer than base");
            engine.pending_rewards.remove(&id);
        }
        for reward in self.added {
            engine
                .reward_order
                .push_back((reward.reward_id.clone(), engine.reward_backlog.clock));
            engine
                .pending_rewards
                .insert(reward.reward_id.clone(), reward);
        }
        engine.reward_backlog.dropped = self.dropped;
    }
}

impl<W: Write> Engine<W> {
    /// Queue rewards for an action that already happened. At the bound the new
    /// reward is lost, never an older one: Horizon may be storing that already.
    pub(crate) fn commit_rewards(&mut self, rewards: Vec<RewardEvent>) {
        for reward in rewards {
            if self.pending_rewards.contains_key(&reward.reward_id)
                || self.committed_rewards.contains_key(&reward.reward_id)
            {
                continue;
            }
            let room = if reward.kind.is_terminal() {
                MAX_PENDING_REWARDS + MAX_TERMINAL_REWARDS
            } else {
                MAX_PENDING_REWARDS
            };
            if self.pending_rewards.len() >= room {
                self.reward_backlog.dropped += 1;
                continue;
            }
            self.reward_order
                .push_back((reward.reward_id.clone(), self.reward_backlog.clock));
            self.pending_rewards
                .insert(reward.reward_id.clone(), reward);
        }
    }

    /// Gives up everything that waits. The caller has journaled it.
    pub(crate) fn drop_pending_rewards(&mut self) {
        self.reward_backlog.dropped += self.pending_rewards.len() as u64;
        self.pending_rewards.clear();
        self.reward_order.clear();
    }

    /// A process log line while many rewards wait or some were lost, at most
    /// every 30 seconds, and one when the wait is over. Call it every tick.
    /// The age of the oldest reward falls once the database answers again; if
    /// it keeps growing, Medius does not take that reward.
    pub fn reward_backlog_notice(&mut self, now: Duration) -> Option<Value> {
        let pending = self.pending_rewards.len();
        let oldest = self.reward_order.front().map(|(_, since)| *since);
        let state = &mut self.reward_backlog;
        state.clock = now;
        let lost = state.dropped - state.reported;
        if state.announced && pending <= BACKLOG / 2 && lost == 0 {
            state.announced = false;
            return Some(json!({"event":"reward_backlog_cleared","pending":pending,
                "dropped_total":state.dropped}));
        }
        if (pending <= BACKLOG && lost == 0) || now < state.next_notice {
            return None;
        }
        state.announced = true;
        state.reported = state.dropped;
        state.next_notice = now + NOTICE_INTERVAL;
        Some(json!({"event":"reward_backlog","pending":pending,
            "oldest_seconds":oldest.map_or(0, |since| now.saturating_sub(since).as_secs()),
            "limit":MAX_PENDING_REWARDS,
            "dropped":lost,"dropped_total":state.dropped}))
    }
}

#[cfg(test)]
#[path = "reward_outbox_tests.rs"]
pub(crate) mod tests;
