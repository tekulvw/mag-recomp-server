//! Opt-in distance rings for Character movement replication.
//!
//! With `--replication-rings`, each recipient receives another Character's
//! movement at a rate set by the distance between that Character and the
//! recipient's own living, unmounted body:
//!
//! | Ring | Distance       | Movement rate                         |
//! |------|----------------|---------------------------------------|
//! | R1   | up to 150 m    | every update the source produces      |
//! | R2   | 150 m to 250 m | at most one update per 200 ms (5 Hz)  |
//! | R3   | beyond 250 m   | at most one update per 300 ms (~3.3 Hz) |
//!
//! R1 never holds anything: a near Character reaches the recipient at the rate
//! it is simulated (a human at its client's report rate, a bot at its movement
//! step). R2 and R3 only cap far movement.
//!
//! Only a *movement-only* delta can be held: a server update whose one object
//! type is Character, holding exactly one row whose present fields are a
//! subset of position, pitch and yaw, followed by the list terminator and zero
//! padding. Every other frame (state, damage, inventory, creation, removal,
//! anything this module cannot measure) is queued at once, exactly as without
//! the flag.
//!
//! A held delta is never dropped:
//!
//! - a newer movement delta of the same Character merges into it, newest value
//!   per field, so a held yaw survives a later position-only delta;
//! - any later frame that names the Character (or that this module cannot
//!   attribute) first releases the held delta into the queue, so the recipient
//!   still applies that Character's fields in the order they were produced;
//! - each world tick releases a delta held for a full ring interval, so a
//!   Character that stops moving still arrives at its final pose.
use super::*;
use crate::replication::CharacterPosition;
use crate::replication::{BitReader, BitWriter, ObjectUpdate, UpdateHeader};
use crate::wire_profile::WireProfile;
use std::collections::BTreeMap;

pub(crate) const CHARACTER_MASK: u32 = 1 << 3;
pub(crate) const GROUND_MASK: u32 = 1 << 1;
pub(crate) const HELO_MASK: u32 = 1 << 2;
pub(crate) const HOSPITAL_MASK: u32 = 1 << 13;

/// Upper bound of R1, in metres.
pub(crate) const R1_MAX_M: f32 = 150.;
/// Upper bound of R2, in metres; beyond it is R3.
pub(crate) const R2_MAX_M: f32 = 250.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ring {
    R1,
    R2,
    R3,
}

impl Ring {
    /// The ring of a source at `source` seen from `viewpoint`. Without either
    /// position the source is treated as near: nothing is held.
    pub(crate) fn between(
        viewpoint: Option<CharacterPosition>,
        source: Option<CharacterPosition>,
    ) -> Self {
        let (Some(a), Some(b)) = (viewpoint, source) else {
            return Ring::R1;
        };
        let squared = (a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2);
        if !squared.is_finite() || squared <= R1_MAX_M * R1_MAX_M {
            Ring::R1
        } else if squared <= R2_MAX_M * R2_MAX_M {
            Ring::R2
        } else {
            Ring::R3
        }
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// One object type whose movement can be paced: its mask bit, how many
/// fields its rows have, and the fields (with their data widths) a pose may
/// hold. A row with any other field present is not a pose.
struct Shape {
    mask: u32,
    fields: usize,
    pose: &'static [(usize, usize)],
    /// Only for the retail 2.12 wire profile (the prototype's family 13
    /// turret uses other widths, and it has no ground or helicopter rows).
    retail_only: bool,
}

const SHAPES: [Shape; 4] = [
    // Character: position, pitch, yaw.
    Shape {
        mask: CHARACTER_MASK,
        fields: 22,
        pose: &[(5, 49), (6, 8), (7, 10)],
        retail_only: false,
    },
    // Ground vehicle: gunner yaw and pitch; driver position, rotation, brake,
    // throttle and smoke screen.
    Shape {
        mask: GROUND_MASK,
        fields: 30,
        pose: &[
            (8, 11),
            (9, 10),
            (25, 49),
            (26, 44),
            (27, 1),
            (28, 10),
            (29, 1),
        ],
        retail_only: true,
    },
    // Helicopter: elapsed path time only; a flight state change always goes
    // at once.
    Shape {
        mask: HELO_MASK,
        fields: 27,
        pose: &[(25, 8)],
        retail_only: true,
    },
    // Hospital turret: gunner yaw and pitch.
    Shape {
        mask: HOSPITAL_MASK,
        fields: 25,
        pose: &[(8, 11), (9, 10)],
        retail_only: true,
    },
];

fn shape(mask: u32, profile: WireProfile) -> Option<&'static Shape> {
    SHAPES
        .iter()
        .find(|s| s.mask == mask && (!s.retail_only || profile.application_id() == 20231))
}

const MAX_FIELDS: usize = 30;

/// One single-row update of a paced type whose present fields are all pose
/// fields, as raw field bits in wire order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pose {
    mask: u32,
    pub object: u16,
    pub sequence: u32,
    pub timestamp_ms: u32,
    values: [Option<u64>; MAX_FIELDS],
}

fn read_wide(bits: &mut BitReader<'_>, width: usize) -> Option<u64> {
    let mut value = 0_u64;
    let mut left = width;
    while left > 0 {
        let step = left.min(32);
        value = (value << step) | u64::from(bits.read(step).ok()?);
        left -= step;
    }
    Some(value)
}

fn write_wide(out: &mut BitWriter, value: u64, width: usize) -> Result<(), &'static str> {
    let mut left = width;
    while left > 0 {
        let step = left.min(32);
        left -= step;
        out.write(((value >> left) & ((1_u64 << step) - 1)) as u32, step)?;
    }
    Ok(())
}

impl Pose {
    /// `wire` as a pose, or `None` for any other shape.
    pub(crate) fn measure(wire: &[u8], profile: WireProfile) -> Option<Self> {
        let header = ObjectUpdate::decode_with_profile(wire, profile)
            .ok()?
            .header;
        let shape = shape(header.object_type_mask, profile)?;
        if header.nak_sequence != 0 || header.client_index != 0 {
            return None;
        }
        let mut bits = BitReader::with_profile(wire, profile);
        bits.position = profile.header_bits();
        if bits.read(1).ok()? != 1 {
            return None;
        }
        let mut pose = Self {
            mask: shape.mask,
            object: bits.read(16).ok()? as u16,
            sequence: header.sequence,
            timestamp_ms: header.timestamp_ms,
            values: [None; MAX_FIELDS],
        };
        for field in 0..shape.fields {
            if bits.read(1).ok()? == 0 {
                continue;
            }
            let (_, width) = shape.pose.iter().find(|(f, _)| *f == field)?;
            pose.values[field] = Some(read_wide(&mut bits, *width)?);
        }
        if bits.read(1).ok()? != 0 {
            return None;
        }
        let padding = wire.len() * 8 - bits.position;
        if padding >= 8 || bits.read(padding).ok()? != 0 {
            return None;
        }
        pose.values.iter().any(Option::is_some).then_some(pose)
    }

    pub(crate) fn key(&self) -> Key {
        (self.mask, self.object)
    }

    /// `newer` over `self`: newer header, newest value of each field.
    pub(crate) fn merge(self, newer: Self) -> Self {
        debug_assert_eq!(self.key(), newer.key());
        let mut merged = newer;
        for (value, old) in merged.values.iter_mut().zip(self.values) {
            *value = value.or(old);
        }
        merged
    }

    /// The pose as the server encodes such a row.
    pub(crate) fn encode(&self, profile: WireProfile) -> Result<Vec<u8>, &'static str> {
        let shape = shape(self.mask, profile).ok_or("unpaced_object_type")?;
        let mut out = BitWriter::with_profile(profile);
        UpdateHeader {
            sequence: self.sequence,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: self.mask,
            timestamp_ms: self.timestamp_ms,
        }
        .encode(&mut out)?;
        out.write(1, 1)?;
        out.write(self.object.into(), 16)?;
        for field in 0..shape.fields {
            match (
                self.values[field],
                shape.pose.iter().find(|(f, _)| *f == field),
            ) {
                (Some(value), Some((_, width))) => {
                    out.write(1, 1)?;
                    write_wide(&mut out, value, *width)?;
                }
                _ => out.write(0, 1)?,
            }
        }
        out.write(0, 1)?;
        Ok(out.finish())
    }
}

/// Which holds a frame about to be queued must follow.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Touches {
    /// Not an object update, or one with no rows.
    Nothing,
    /// A single-row update of this object.
    One(Key),
    /// Rows this module cannot attribute, of every type in this mask.
    Types(u32),
}

/// The objects `wire` refers to, cheaply: its header, and its row when it
/// is a single row this module can measure.
pub(crate) fn touches(wire: &[u8], profile: WireProfile) -> Touches {
    let Ok(update) = ObjectUpdate::decode_with_profile(wire, profile) else {
        // Not a native object update: it carries no object row.
        return Touches::Nothing;
    };
    let mask = update.header.object_type_mask;
    if mask == 0 {
        return Touches::Nothing;
    }
    if let Some(pose) = Pose::measure(wire, profile) {
        return Touches::One(pose.key());
    }
    if mask == CHARACTER_MASK
        && let Some(row) = crate::character_coalescing::CharacterRow::measure(wire, profile)
    {
        return Touches::One((CHARACTER_MASK, row.object));
    }
    Touches::Types(mask)
}

/// What kind of object a pose belongs to, for its rates and release checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Bot,
    Human,
    Vehicle,
}

impl Source {
    /// Least average time between two poses of one object to one recipient,
    /// in microseconds; zero for no limit.
    pub(crate) fn interval_us(self, ring: Ring) -> u64 {
        match (ring, self) {
            // A near human is capped at 120 Hz; near bots and vehicles go at
            // the rate the server simulates them.
            (Ring::R1, Source::Human) => HUMAN_R1_INTERVAL_US,
            (Ring::R1, _) => 0,
            (Ring::R2, _) => 200_000,
            (Ring::R3, _) => 300_000,
        }
    }
}

/// 120 Hz, rounded up so the cap is never exceeded.
pub(crate) const HUMAN_R1_INTERVAL_US: u64 = 8_334;

/// An object's replication identity: its type mask bit and object index.
pub(crate) type Key = (u32, u16);

#[derive(Clone, Debug)]
struct Held {
    pose: Pose,
    /// When the first pose merged into this hold was offered.
    since_us: u64,
    interval_us: u64,
    source: Source,
    /// Released only by the world tick, on the tick's wire time.
    aligned: bool,
}

#[derive(Clone, Debug, Default)]
struct Pace {
    /// Earliest time the next pose may go; `None` sends at once.
    due_us: Option<u64>,
    held: Option<Held>,
}

impl Pace {
    fn ready(&self, now_us: u64, interval_us: u64) -> bool {
        interval_us == 0 || self.due_us.is_none_or(|due| now_us >= due)
    }

    /// Record a send at `now_us`. The schedule advances by one interval from
    /// its last due time, but never lags `now_us` by more than half an
    /// interval: arrivals slightly faster than the cap keep close to the cap
    /// instead of halving, and the long-run average never exceeds it.
    fn sent(&mut self, now_us: u64, interval_us: u64) {
        self.due_us = (interval_us > 0).then(|| {
            self.due_us
                .unwrap_or(0)
                .max(now_us.saturating_sub(interval_us / 2))
                + interval_us
        });
    }
}

/// What [`Pacing::offer`] decided for one pose.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Offer {
    /// Queue this frame now (the pose itself, or merged with a held one).
    Send(Vec<u8>),
    /// Held; nothing to queue.
    Held,
}

/// One recipient's ring state: per object, when its next pose may go and the
/// pose waiting to go.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pacing {
    paces: BTreeMap<Key, Pace>,
    held: usize,
    /// Latest time a pose was offered or released here, in microseconds:
    /// the send time of a hold released ahead of another frame.
    pub clock_us: u64,
    /// Holds released ahead of a frame that names their object (or that could
    /// not be attributed), and frames that could not be attributed.
    pub ordered: u64,
    pub unattributed: u64,
}

impl Pacing {
    pub(crate) fn holds(&self) -> usize {
        self.held
    }

    /// Decide one pose `wire` (measured as `pose`) of `source` in `ring`,
    /// offered at `now_us`.
    #[allow(clippy::too_many_arguments)]
    ///
    /// With `aligned` (a far human with coalescing on), the pose is always
    /// held and goes out only with a world tick, on the tick's wire time, so
    /// the coalescing drain joins it with that tick's other Character rows
    /// instead of sending it as a message of its own.
    pub(crate) fn offer(
        &mut self,
        wire: &[u8],
        pose: Pose,
        source: Source,
        ring: Ring,
        aligned: bool,
        now_us: u64,
        profile: WireProfile,
        stats: &mut Stats,
    ) -> Result<Offer, &'static str> {
        stats.offered[ring.index()] += 1;
        let pace = self.paces.entry(pose.key()).or_default();
        let previous = pace.held.take();
        if previous.is_some() {
            self.held -= 1;
        }
        let interval = source.interval_us(ring);
        let aligned = aligned && interval > 0;
        if !aligned && pace.ready(now_us, interval) {
            pace.sent(now_us, interval);
            return Ok(Offer::Send(match previous {
                // Byte for byte what the flag-off path queues.
                None => wire.to_vec(),
                Some(held) => {
                    stats.merged += 1;
                    held.pose.merge(pose).encode(profile)?
                }
            }));
        }
        let (merged, since_us) = match previous {
            None => (pose, now_us),
            Some(held) => (held.pose.merge(pose), held.since_us),
        };
        pace.held = Some(Held {
            pose: merged,
            since_us,
            interval_us: interval,
            source,
            aligned,
        });
        self.held += 1;
        stats.held += 1;
        Ok(Offer::Held)
    }

    /// Take `key`'s held pose, encoded, to queue now (before a frame naming
    /// it, or on release). Counts as a send. With `restamp`, the pose carries
    /// that wire time instead of its own: a pose released by the world tick
    /// is its object's state as of that tick (nothing newer was produced),
    /// and on the tick's time the coalescing drain joins it with the tick's
    /// other rows instead of sending it alone.
    pub(crate) fn take(
        &mut self,
        key: Key,
        now_us: u64,
        restamp: Option<u32>,
        profile: WireProfile,
    ) -> Result<Option<Vec<u8>>, &'static str> {
        let Some(pace) = self.paces.get_mut(&key) else {
            return Ok(None);
        };
        let Some(held) = pace.held.take() else {
            return Ok(None);
        };
        self.held -= 1;
        pace.sent(now_us, held.interval_us);
        let mut pose = held.pose;
        if let Some(timestamp_ms) = restamp {
            pose.timestamp_ms = timestamp_ms;
        }
        pose.encode(profile).map(Some)
    }

    /// Every held object with its source, in key order.
    pub(crate) fn held_keys(&self) -> Vec<(Key, Source)> {
        self.paces
            .iter()
            .filter_map(|(key, pace)| Some((*key, pace.held.as_ref()?.source)))
            .collect()
    }

    /// Held poses to release at `now_us`: allowed by their schedule, and
    /// either tick-aligned or held a full ring interval with no newer pose
    /// to carry them.
    pub(crate) fn due(&self, now_us: u64) -> Vec<(Key, Source)> {
        self.paces
            .iter()
            .filter_map(|(key, pace)| {
                let held = pace.held.as_ref()?;
                let waited =
                    held.aligned || now_us.saturating_sub(held.since_us) >= held.interval_us;
                (waited && pace.ready(now_us, held.interval_us)).then_some((*key, held.source))
            })
            .collect()
    }

    /// Forget `key`'s held pose without sending it.
    pub(crate) fn discard(&mut self, key: Key) -> bool {
        let discarded = self
            .paces
            .get_mut(&key)
            .and_then(|pace| pace.held.take())
            .is_some();
        if discarded {
            self.held -= 1;
        }
        discarded
    }
}

/// Running counts for the `replication_rings` receipt.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stats {
    /// Movement deltas offered per ring.
    pub offered: [u64; 3],
    /// Offered deltas that were held.
    pub held: u64,
    /// Queued deltas that carried at least one held delta merged in.
    pub merged: u64,
    /// Held deltas released by the world tick after their full interval.
    pub expired: u64,
    /// Held bot deltas dropped because the recipient no longer holds the bot.
    pub discarded: u64,
    pub last_report: Option<u64>,
}

/// How often the `replication_rings` receipt may be written, in wall seconds.
const REPORT_EVERY_S: u64 = 10;

impl Active {
    /// The position rings measure from: this recipient's own body while it
    /// is in the game, ready and alive or downed, or while mounted the
    /// vehicle it rides (refreshed each world tick). Anything else (loading,
    /// on the deploy screen, dead, a mount without a known position) has
    /// none, and then nothing is held for it.
    pub(crate) fn ring_viewpoint(&self) -> Option<CharacterPosition> {
        if let Some(viewpoint) = self.sim_viewpoint {
            return Some(viewpoint);
        }
        let standing = matches!(
            self.life,
            CharacterLife::Alive { .. } | CharacterLife::Incapacitated { .. }
        );
        (self.entered_game && self.ready_for_updates && standing).then_some(())?;
        if self.is_mounted() {
            return self.ring_mount_viewpoint;
        }
        self.tracking.sample.map(|sample| sample.position)
    }
}

impl<W: Write> Engine<W> {
    /// Whether fan-outs pace poses now: the flag is on and the world clock
    /// runs, so a held pose is always released by a later world tick.
    pub(crate) fn rings_active(&self) -> bool {
        self.replication_rings && self.world_tick_enabled
    }

    /// Fan one pose `packet` of `source`, standing at `position`, out to
    /// `recipients` (filtered by the caller as without rings).
    /// With `align_far`, poses outside R1 go out only with world ticks (see
    /// [`Pacing::offer`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn queue_ringed<'a>(
        mut recipients: impl Iterator<Item = &'a mut Active>,
        stats: &mut Stats,
        packet: &[u8],
        source: Source,
        position: Option<CharacterPosition>,
        align_far: bool,
        now: Duration,
    ) {
        let pose = recipients
            .next()
            .map(|first| (first.wire_profile, first))
            .map(|(profile, first)| (Pose::measure(packet, profile), first));
        let Some((pose, first)) = pose else {
            return;
        };
        for recipient in std::iter::once(first).chain(recipients) {
            let ring = Ring::between(recipient.ring_viewpoint(), position);
            let aligned = align_far && ring != Ring::R1;
            recipient.queue_measured(packet.to_vec(), pose, source, ring, aligned, now, stats);
        }
    }

    /// Queue vehicle frames `packets` for every peer `filter` admits, as the
    /// caller did before rings; with `--replication-rings`, poses are paced
    /// by the distance from each peer to the vehicle.
    pub(crate) fn queue_vehicle_frames(
        &mut self,
        packets: &[Vec<u8>],
        now: Duration,
        filter: impl Fn(&Active) -> bool,
    ) {
        for packet in packets {
            let pose = self
                .rings_active()
                .then(|| Pose::measure(packet, self.wire_profile))
                .flatten();
            let peers = self.peers.values_mut().filter(|peer| filter(peer));
            match pose {
                Some(pose) => {
                    let position = match pose.key() {
                        (GROUND_MASK, index) => self
                            .ground_runtime
                            .as_ref()
                            .and_then(|runtime| runtime.get(index))
                            .map(|vehicle| vehicle.pose.position),
                        (HOSPITAL_MASK, index) => self
                            .bunker_world
                            .as_ref()
                            .and_then(|world| world.hospital(index))
                            .map(|hospital| hospital.position),
                        _ => None,
                    };
                    Self::queue_ringed(
                        peers,
                        &mut self.ring_stats,
                        packet,
                        Source::Vehicle,
                        position,
                        false,
                        now,
                    );
                }
                None => {
                    for peer in peers {
                        peer.queue_shared(packet.clone());
                    }
                }
            }
        }
    }

    /// End of a world tick, before the drain: release poses held a full ring
    /// interval (their object stopped producing newer ones), and drop bot
    /// poses a recipient can no longer apply because it no longer holds that
    /// bot's snapshot (it will be sent a fresh one).
    pub(crate) fn tick_replication_rings(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if !self.replication_rings {
            return Ok(());
        }
        let now_us = now.as_micros() as u64;
        let gate = self.shared_drain_gate();
        let registry = &self.bot_registry;
        let stats = &mut self.ring_stats;
        let mut held = 0;
        let ground = self.ground_runtime.as_ref();
        let bunkers = self.bunker_world.as_ref();
        for recipient in self.peers.values_mut().chain(self.active.iter_mut()) {
            recipient.ring_pacing.clock_us = recipient.ring_pacing.clock_us.max(now_us);
            recipient.ring_mount_viewpoint = if let Some(seat) = recipient.ground_seat {
                ground
                    .and_then(|runtime| runtime.get(seat.vehicle_index))
                    .map(|vehicle| vehicle.pose.position)
            } else if recipient.helo_seat.is_some() {
                // A rider's tracked position follows its helicopter.
                recipient.tracking.sample.map(|sample| sample.position)
            } else if let Some(index) = recipient.mounted_bunker {
                bunkers
                    .and_then(|world| world.hospital(index))
                    .map(|hospital| hospital.position)
            } else {
                None
            };
            if recipient.ring_pacing.holds() == 0 {
                continue;
            }
            let admitted = recipient.initial_objects.is_some() && gate.admits(recipient);
            let id = recipient.reservation.id.clone();
            let holds_bot = |object: u16| admitted && registry.knows(&id, object);
            for ((mask, object), source) in recipient.ring_pacing.held_keys() {
                if source == Source::Bot && !holds_bot(object) {
                    recipient.ring_pacing.discard((mask, object));
                    stats.discarded += 1;
                }
            }
            for (key, _) in recipient.ring_pacing.due(now_us) {
                // The filter the pose's own fan-out applies.
                let eligible = if key.0 == HELO_MASK {
                    recipient.helo_creation_sent
                } else {
                    recipient.initial_objects.is_some()
                };
                if eligible && recipient.release_ring_hold(key, Some(now.as_millis() as u32)) {
                    stats.expired += 1;
                } else if recipient.ring_pacing.discard(key) {
                    stats.discarded += 1;
                }
            }
            held += recipient.ring_pacing.holds();
        }
        self.report_replication_rings(held, wall)
    }

    /// At most once per [`REPORT_EVERY_S`] wall seconds: running counts and
    /// how many objects each recipient currently sees in each ring.
    fn report_replication_rings(&mut self, held: usize, wall: u64) -> Result<(), &'static str> {
        if self
            .ring_stats
            .last_report
            .is_some_and(|last| wall < last.saturating_add(REPORT_EVERY_S))
        {
            return Ok(());
        }
        self.ring_stats.last_report = Some(wall);
        let (ordered, unattributed) = self
            .peers
            .values()
            .chain(self.active.iter())
            .fold((0, 0), |(o, u), a| {
                (o + a.ring_pacing.ordered, u + a.ring_pacing.unattributed)
            });
        let population = self.ring_population();
        let s = &self.ring_stats;
        let record = json!({"op":"replication_rings",
            "offered":{"r1":s.offered[0],"r2":s.offered[1],"r3":s.offered[2]},
            "held":s.held,"merged":s.merged,"released_ahead":ordered,
            "unattributed_frames":unattributed,"expired":s.expired,
            "discarded":s.discarded,"holding_now":held,
            "population":population});
        self.record(record, wall)
    }

    /// Per recipient with a viewpoint: how many bots and other humans stand
    /// in each ring, as `{reservation_id: [r1, r2, r3]}`.
    pub(crate) fn ring_population(&self) -> Value {
        let mut sources: Vec<(u16, CharacterPosition)> = self
            .bot_registry
            .bots
            .iter()
            .filter_map(|(index, bot)| Some((*index, bot.target.runtime?.position)))
            .collect();
        sources.extend(
            self.peers
                .values()
                .chain(self.active.iter())
                .filter_map(|a| Some((a.reservation.player, a.ring_viewpoint()?))),
        );
        let mut out = serde_json::Map::new();
        for recipient in self.peers.values().chain(self.active.iter()) {
            let Some(viewpoint) = recipient.ring_viewpoint() else {
                continue;
            };
            let mut counts = [0_u32; 3];
            for (index, position) in &sources {
                if *index != recipient.reservation.player {
                    counts[Ring::between(Some(viewpoint), Some(*position)).index()] += 1;
                }
            }
            out.insert(recipient.reservation.id.clone(), json!(counts));
        }
        Value::Object(out)
    }
}

#[cfg(test)]
#[path = "replication_rings_tests.rs"]
mod tests;
