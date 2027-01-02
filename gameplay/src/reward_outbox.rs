//! Rewards waiting for Horizon to store them.
//!
//! Horizon confirms a reward once the character database has it. While the
//! database stalls nothing is confirmed, so the queue grows. That must never
//! reach the match: no action asks whether there is room, and a tick or a
//! player's event cannot fail here. When the database answers again, the queue
//! drains and every reward keeps its ID, so it is stored once.
//!
//! Horizon sees only a few rewards at a time and may be unable to store one of
//! them. Its character's later rewards of that match then wait too, because
//! their order counts. So the places of each list are shared out among the
//! characters and matches, and one that is stuck takes no more than its share.
use crate::progression::RewardEvent;
use crate::*;
use std::collections::{BTreeMap, VecDeque};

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
    // An admitted owner can have only one match. Horizon caps outstanding
    // owners at 4096. These never occupy XP slots or retain a results cohort.
    pub next_sheet_offer: Duration,
    pub last_sheet_polled: Option<(String, u32)>,
    pub sheets: BTreeMap<(String, u32), RewardEvent>,
    // Only until the last outstanding XP receipt for this character and round.
    pub detached: BTreeMap<(String, u32), (usize, progression::RoundParticipation)>,
    /// Rewards lost since the worker started: to a full queue, or with the
    /// Medius process whose players earned them.
    dropped: u64,
    reported: u64,
    announced: bool,
    next_notice: Duration,
    /// The last tick, to date what is queued.
    clock: Duration,
}

/// The IDs of the waiting rewards, oldest first, with the time each was queued.
/// Every change also updates the index by character and match.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Order {
    /// The position of the next reward. Positions only ever grow, except when
    /// an effect callback is taken back.
    next: u64,
    queue: BTreeMap<u64, (String, Duration)>,
    /// Positions of what each character still waits for in each match.
    lanes: BTreeMap<(u32, String), VecDeque<u64>>,
}
impl Order {
    pub(crate) fn len(&self) -> usize {
        self.queue.len()
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = &(String, Duration)> {
        self.queue.values()
    }
    pub(crate) fn front(&self) -> Option<&(String, Duration)> {
        self.queue.values().next()
    }
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
    fn push(&mut self, reward: &RewardEvent, since: Duration) {
        self.queue
            .insert(self.next, (reward.reward_id.clone(), since));
        let lane = (reward.character_id, reward.match_id.clone());
        self.lanes.entry(lane).or_default().push_back(self.next);
        self.next += 1;
    }
    /// Removes a stored reward. Horizon knows only listed ones, so it is near
    /// the front of its lane.
    pub(crate) fn remove(&mut self, reward: &RewardEvent) {
        let lane = (reward.character_id, reward.match_id.clone());
        let Some(waiting) = self.lanes.get_mut(&lane) else {
            debug_assert!(false, "{} has no lane", reward.reward_id);
            return;
        };
        let is_it = |position: &u64| {
            self.queue
                .get(position)
                .is_some_and(|(id, _)| *id == reward.reward_id)
        };
        let index = waiting.iter().position(is_it);
        debug_assert!(index.is_some(), "{} is not in its lane", reward.reward_id);
        if let Some(index) = index {
            let position = waiting.remove(index).expect("just found");
            if waiting.is_empty() {
                self.lanes.remove(&lane);
            }
            self.queue.remove(&position);
        }
    }
    /// Takes back the newest reward if its position is `base` or later.
    fn pop_since(&mut self, base: u64, rewards: &mut BTreeMap<String, RewardEvent>) -> bool {
        let Some((position, (id, since))) = self.queue.pop_last() else {
            return false;
        };
        if position < base {
            self.queue.insert(position, (id, since));
            return false;
        }
        let reward = rewards.remove(&id);
        debug_assert!(reward.is_some(), "{id} is queued but not waiting");
        debug_assert_eq!(rewards.len(), self.queue.len(), "rewards and queue");
        if let Some(reward) = reward {
            let lane = (reward.character_id, reward.match_id);
            let waiting = self.lanes.get_mut(&lane);
            debug_assert!(waiting.is_some(), "{id} has no lane");
            if let Some(waiting) = waiting {
                let newest = waiting.pop_back();
                debug_assert_eq!(newest, Some(position), "{id} is not the newest of its lane");
                if waiting.is_empty() {
                    self.lanes.remove(&lane);
                }
            }
        }
        self.next = position;
        true
    }
    /// Up to `most` IDs in queue order: the oldest of each character and match,
    /// then the second oldest of each, and so on. Where a round does not fit,
    /// its oldest go first. The cost depends on the number of characters and
    /// matches that wait, not on the length of the queue.
    pub(crate) fn list(&self, most: usize) -> impl Iterator<Item = &String> {
        let mut listed = Vec::with_capacity(most);
        for round in 0..most {
            let mut positions: Vec<_> = self
                .lanes
                .values()
                .filter_map(|lane| lane.get(round).copied())
                .collect();
            let room = most - listed.len();
            if positions.len() > room {
                positions.select_nth_unstable(room);
                positions.truncate(room);
            }
            if positions.is_empty() {
                break;
            }
            listed.extend(positions);
        }
        listed.sort_unstable();
        listed
            .into_iter()
            .filter_map(|position| self.queue.get(&position).map(|(id, _)| id))
    }
}

/// The queue as an effect callback changes it: a position to go back to and what
/// was added after it. Callbacks only append; acknowledgements never run inside
/// one. A copy of the whole queue would cost every explosion during a stall.
pub(crate) struct Stage {
    base: u64,
    added: Vec<RewardEvent>,
    dropped: u64,
}
impl Stage {
    pub(crate) fn capture<W: Write>(engine: &Engine<W>) -> Self {
        Self {
            base: engine.reward_order.next,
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
                .queue
                .range(self.base..)
                .filter_map(|(_, (id, _))| engine.pending_rewards.get(id).cloned())
                .collect(),
            dropped: engine.reward_backlog.dropped,
        }
    }
    pub(crate) fn install<W: Write>(self, engine: &mut Engine<W>) {
        while engine
            .reward_order
            .pop_since(self.base, &mut engine.pending_rewards)
        {}
        for reward in self.added {
            engine
                .reward_order
                .push(&reward, engine.reward_backlog.clock);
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
            self.reward_order.push(&reward, self.reward_backlog.clock);
            self.pending_rewards
                .insert(reward.reward_id.clone(), reward);
        }
    }

    /// Gives up everything that waits. The caller has journaled it.
    pub(crate) fn drop_pending_rewards(&mut self) {
        self.reward_backlog.dropped += self.pending_rewards.len() as u64;
        self.pending_rewards.clear();
        self.reward_backlog.detached.clear();
        self.reward_backlog.sheets.clear();
        self.reward_backlog.last_sheet_polled = None;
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
