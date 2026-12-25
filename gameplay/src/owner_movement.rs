//! Flags a 2.12 player whose own client never moves its character.
//!
//! The 2.12 client moves its own character only when the level's collision
//! data loaded. When it did not, the match still starts: the player can look
//! around, fire and enter the jump state, but gravity, landing and walking do
//! nothing, and no position ever reaches the server. The client says nothing
//! about it, so the server records it here.
//!
//! A healthy client reports a position within about a second of every spawn, as
//! the character settles on the ground, even without input. Three rules look
//! for its absence:
//!
//! - `no_position_since_spawn`: owner updates keep arriving and show somebody
//!   playing, but none since the spawn carried a position.
//! - `stuck_in_jumpfall`: the client reported the jump/fall state and since
//!   then neither another state nor a position. This one also covers a life
//!   that moved, or sat in a vehicle, before.
//! - `no_position_while_idle`: no position since the spawn either, but no sign
//!   of input. Weaker evidence, because nobody tried to move: it takes longer,
//!   and one of the other two may still follow it in the same life.
//!
//! Apart from that upgrade a life has at most one record.
//!
//! An owner update carries no movement input (sticks or keys), so activity is
//! read from what it does carry: see [`Activity`].
//!
//! Only a living player on foot in a running match is watched, and only while
//! updates arrive: a client that went silent is a network matter, so its clocks start again.
//! Nothing here changes gameplay, and v1.0 worlds are not watched.
use crate::*;

/// How long a player may go without the expected report.
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);
/// The same for a player who shows no input at all.
pub(crate) const IDLE_PATIENCE: Duration = Duration::from_secs(30);
/// Updates needed after the spawn. An idle client sends one every 1,050 ms.
pub(crate) const MINIMUM_UPDATES: u32 = 3;
/// A longer pause between two updates is silence, not standing still.
pub(crate) const MAXIMUM_UPDATE_GAP: Duration = Duration::from_millis(2500);
/// `kPlayerStateJumpfall`: in the air after a jump or a drop.
const JUMPFALL_STATE: u8 = 11;

/// What one fresh owner update says about movement and input.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Report {
    /// It carried a position, accepted or not, or a body the server could not
    /// read, which may have carried one.
    pub may_have_moved: bool,
    /// The character state, when it changed.
    pub state: Option<u8>,
    /// Pitch, yaw, primary weapon, secondary weapon and the weapon in hand,
    /// each only when it changed. The meaning of a value does not matter here.
    pub controls: [Option<u32>; 5],
    /// It carried a grenade or another projectile of the player.
    pub launched: bool,
}
impl Report {
    pub(crate) fn new(fields: &player_tracking::ClientCharacterFields) -> Self {
        let weapon = |item: replication::InventoryItem| {
            u32::from(item.gear_slot) << 16
                | u32::from(item.ammo_count) << 1
                | u32::from(item.reloading)
        };
        Self {
            may_have_moved: fields.position.is_some(),
            state: fields.state.map(|state| state.state),
            controls: [
                fields.pitch.map(u32::from),
                fields.yaw.map(u32::from),
                fields.primary.map(weapon),
                fields.secondary.map(weapon),
                fields.primary_equipped.map(u32::from),
            ],
            launched: !fields.projectiles.is_empty(),
        }
    }
}

/// Whether somebody is playing this life.
///
/// The client reports some values by itself after a spawn, such as the yaw it
/// rounded, so a control's first report in a life only sets what later ones
/// are compared with. A jump or a projectile takes input. Other states do not
/// count: an unattended client reports some of them, for example at the end of
/// a match.
#[derive(Clone, Copy, Debug, Default)]
struct Activity {
    controls: [Option<u32>; 5],
    seen: bool,
}
impl Activity {
    fn note(&mut self, report: &Report) {
        self.seen |= report.launched || report.state == Some(JUMPFALL_STATE);
        for (known, new) in self.controls.iter_mut().zip(report.controls) {
            if let Some(new) = new {
                self.seen |= known.replace(new).is_some_and(|old| old != new);
            }
        }
    }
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
    NoPositionWhileIdle,
}
impl Rule {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::NoPositionSinceSpawn => "no_position_since_spawn",
            Self::StuckInJumpfall => "stuck_in_jumpfall",
            Self::NoPositionWhileIdle => "no_position_while_idle",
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
        let patience = match rule {
            Rule::NoPositionWhileIdle => IDLE_PATIENCE,
            _ => PATIENCE,
        };
        (held >= patience && self.updates >= MINIMUM_UPDATES).then_some(Finding {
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
    activity: Activity,
    reported: Option<Rule>,
}
impl Watch {
    fn new(life: Life, now: Duration) -> Self {
        Self {
            life,
            last_update: now,
            no_position: Some(Held::from(now)),
            jumpfall: None,
            activity: Activity::default(),
            reported: None,
        }
    }
    /// Takes one fresh owner update. `life` is `None` while the player is
    /// dead, downed or on the deploy screen, and after the match ended.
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
                watch.activity = Activity::default();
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
        watch.activity.note(&report);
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
        if !matches!(watch.reported, None | Some(Rule::NoPositionWhileIdle)) {
            return None;
        }
        let spawn_rule = if watch.activity.seen {
            Rule::NoPositionSinceSpawn
        } else {
            Rule::NoPositionWhileIdle
        };
        let finding = [
            (watch.no_position, spawn_rule),
            (watch.jumpfall, Rule::StuckInJumpfall),
        ]
        .into_iter()
        .find_map(|(held, rule)| held?.finding(rule, now))
        .filter(|finding| watch.reported != Some(finding.rule));
        watch.reported = finding.map(|finding| finding.rule).or(watch.reported);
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
        // After the end clients stop their characters and pose them themselves.
        let playing = self.match_terminal.is_none();
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let life = match active.life {
            CharacterLife::Alive { generation, .. } if playing => Some(Life { round, generation }),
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
