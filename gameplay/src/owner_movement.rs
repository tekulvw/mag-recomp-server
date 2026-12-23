//! Flags a 2.12 player whose own client never moves its character.
//!
//! The 2.12 client moves its own character only when the level's collision
//! data loaded. When it did not, the match still starts: the player can look
//! around, fire and enter the jump state, but gravity, landing and walking do
//! nothing, and no position ever reaches the server. The client says nothing
//! about it, so the server records it here.
//!
//! A healthy client reports a position within a fraction of a second of every
//! spawn, as the character settles on the ground, even without input. Two
//! rules look for its absence, at most one record per life:
//!
//! - `no_position_since_spawn`: owner updates keep arriving, but none since
//!   the spawn carried a position.
//! - `stuck_in_jumpfall`: the client reported the jump/fall state and since
//!   then neither another state nor a position. This one also covers a life
//!   that moved, or sat in a vehicle, before.
//!
//! Only a living player on foot is watched, and only while updates arrive: a
//! client that went silent is a network matter, so its clocks start again.
//! Nothing here changes gameplay, and v1.0 worlds are not watched.
use crate::*;

/// How long a player may go without the expected report.
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);
/// Updates needed after the spawn. An idle client sends one every 1,050 ms.
pub(crate) const MINIMUM_UPDATES: u32 = 3;
/// A longer pause between two updates is silence, not standing still.
pub(crate) const MAXIMUM_UPDATE_GAP: Duration = Duration::from_millis(2500);
/// `kPlayerStateJumpfall`: in the air after a jump or a drop.
const JUMPFALL_STATE: u8 = 11;

/// What one fresh owner update says about movement.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Report {
    /// It carried a position, accepted or not, or a body the server could not
    /// read, which may have carried one.
    pub may_have_moved: bool,
    /// The character state, when it changed.
    pub state: Option<u8>,
}

/// The living character an update belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Life {
    pub round: u64,
    pub generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    NoPositionSinceSpawn,
    StuckInJumpfall,
}
impl Rule {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::NoPositionSinceSpawn => "no_position_since_spawn",
            Self::StuckInJumpfall => "stuck_in_jumpfall",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub rule: Rule,
    /// How long the rule's condition has held.
    pub held: Duration,
    /// Owner updates received in that time.
    pub updates: u32,
}

/// A condition that has held without a break since `since`.
#[derive(Clone, Copy, Debug)]
struct Held {
    since: Duration,
    updates: u32,
}
impl Held {
    fn from(now: Duration) -> Self {
        Self {
            since: now,
            updates: 0,
        }
    }
    fn finding(self, rule: Rule, now: Duration) -> Option<Finding> {
        let held = now.saturating_sub(self.since);
        (held >= PATIENCE && self.updates >= MINIMUM_UPDATES).then_some(Finding {
            rule,
            held,
            updates: self.updates,
        })
    }
}

/// One player's current life.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Watch {
    life: Life,
    last_update: Duration,
    /// Ends for good at the life's first position or seat.
    no_position: Option<Held>,
    jumpfall: Option<Held>,
    reported: bool,
}
impl Watch {
    fn new(life: Life, now: Duration) -> Self {
        Self {
            life,
            last_update: now,
            no_position: Some(Held::from(now)),
            jumpfall: None,
            reported: false,
        }
    }
    /// Takes one fresh owner update. `life` is `None` while the player is
    /// dead, downed or on the deploy screen.
    pub(crate) fn observe(
        slot: &mut Option<Self>,
        life: Option<Life>,
        mounted: bool,
        report: Report,
        now: Duration,
    ) -> Option<Finding> {
        let Some(life) = life else {
            // A revived player continues the same life with fresh clocks.
            if let Some(watch) = slot {
                watch.jumpfall = None;
                watch.no_position = watch.no_position.map(|_| Held::from(now));
                watch.last_update = now;
            }
            return None;
        };
        let watch = match slot {
            Some(watch) if watch.life == life => watch,
            // This update arrived before its sender knew about the spawn.
            _ => {
                *slot = Some(Self::new(life, now));
                return None;
            }
        };
        let silent = now.saturating_sub(watch.last_update) > MAXIMUM_UPDATE_GAP;
        watch.last_update = now;
        if mounted {
            watch.no_position = None;
            watch.jumpfall = None;
            return None;
        }
        if silent {
            watch.no_position = watch.no_position.map(|_| Held::from(now));
            watch.jumpfall = watch.jumpfall.map(|_| Held::from(now));
        }
        if report.may_have_moved {
            watch.no_position = None;
            watch.jumpfall = watch.jumpfall.map(|_| Held::from(now));
        }
        match report.state {
            Some(JUMPFALL_STATE) => {
                watch.jumpfall.get_or_insert(Held::from(now));
            }
            Some(_) => watch.jumpfall = None,
            None => (),
        }
        for held in [&mut watch.no_position, &mut watch.jumpfall]
            .into_iter()
            .flatten()
        {
            held.updates = held.updates.saturating_add(1);
        }
        if watch.reported {
            return None;
        }
        let finding = watch
            .no_position
            .and_then(|held| held.finding(Rule::NoPositionSinceSpawn, now))
            .or_else(|| {
                watch
                    .jumpfall
                    .and_then(|held| held.finding(Rule::StuckInJumpfall, now))
            });
        watch.reported = finding.is_some();
        finding
    }
}

impl<W: Write> Engine<W> {
    /// Runs after an owner update committed. It never fails the event: a
    /// recorder that cannot take this record refuses the next event anyway.
    pub(crate) fn watch_owner_movement(&mut self, report: Report, now: Duration, wall: u64) {
        if self.v212.is_none() {
            return;
        }
        let round = self.round_number;
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let life = match active.life {
            CharacterLife::Alive { generation, .. } => Some(Life { round, generation }),
            _ => None,
        };
        let mounted = active.is_mounted();
        let Some(finding) = Watch::observe(&mut active.movement_watch, life, mounted, report, now)
        else {
            return;
        };
        let record = json!({"op":"owner_never_moved","rule":finding.rule.name(),
            "reservation_id":active.reservation.id,"player_id":active.reservation.player,
            "world_id":active.reservation.world,
            "profile_id":self.selected_match.as_ref().map(|selected| &selected.profile_id),
            "round":round,"generation":life.map(|life| life.generation),
            "held_ms":finding.held.as_millis() as u64,"updates":finding.updates,
            "timestamp_ms":now.as_millis() as u64});
        let _ = self.record(record, wall);
    }
}

#[cfg(test)]
#[path = "owner_movement_tests.rs"]
mod tests;
