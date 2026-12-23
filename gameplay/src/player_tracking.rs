//! Restricted native owner-field decoder and client-reported position tracking.
//! Authority and sequence evidence: PLAYER-POSITION.md. No movement physics.
use crate::replication::{
    BitReader, CharacterPosition, CharacterState, InventoryItem, ObjectUpdate,
};
use serde::Serialize;
#[derive(Clone, Debug, Default)]
pub struct ClientCharacterFields {
    pub projectiles: Vec<crate::projectile::ProjectileOwnerUpdate>,
    pub state: Option<CharacterState>,
    pub position: Option<CharacterPosition>,
    pub pitch: Option<u8>,
    pub yaw: Option<u16>,
    pub primary: Option<InventoryItem>,
    pub secondary: Option<InventoryItem>,
    pub primary_equipped: Option<bool>,
}
pub(crate) fn inventory(bits: &mut BitReader<'_>) -> Result<InventoryItem, &'static str> {
    Ok(InventoryItem {
        inventory_update_id: bits.read(8)? as u8,
        gear_slot: bits.read(5)? as u8,
        ammo_pool: bits.read(2)? as u8,
        ammo_count: bits.read(8)? as u8,
        reloading: bits.read(1)? != 0,
    })
}
impl ClientCharacterFields {
    pub fn decode(update: &ObjectUpdate<'_>) -> Result<Self, &'static str> {
        Self::decode_for_owner(update, 0)
    }
    pub fn decode_for_owner(update: &ObjectUpdate<'_>, owner: u16) -> Result<Self, &'static str> {
        Self::decode_for_owner_with_profile(
            update,
            owner,
            crate::wire_profile::WireProfile::prototype(),
        )
    }
    pub fn decode_for_owner_with_profile(
        update: &ObjectUpdate<'_>,
        owner: u16,
        profile: crate::wire_profile::WireProfile,
    ) -> Result<Self, &'static str> {
        update.validate_profile(profile)?;
        let mut fields = Self::default();
        let mut bits = BitReader::with_profile(update.wire, profile);
        bits.position = bits.profile.header_bits();
        let mask = update.header.object_type_mask;
        if mask & !(8 | crate::projectile::projectile_type_mask(profile)) != 0 {
            return Err("unsupported_client_object_type");
        }
        // Native lists are ordered by increasing object type, with each object's
        // presence bits interleaved with its data. Decode the entire body before
        // exposing either the Character prefix or any projectile report.
        for object_type in
            std::iter::once(3).chain(16..16 + crate::projectile::projectile_slot_count(profile))
        {
            if mask & (1 << object_type) == 0 || bits.read(1)? == 0 {
                continue;
            }
            if object_type == 3 {
                fields = Self::decode_present_object(&mut bits, owner)?;
            } else {
                if bits.read(16)? != u32::from(owner) {
                    return Err("unowned_projectile_update");
                }
                fields
                    .projectiles
                    .push(crate::projectile::ProjectileOwnerUpdate {
                        slot: object_type - 16,
                        object_index: owner,
                        fields: crate::projectile::decode_owner_fields(&mut bits)?,
                    });
                if bits.read(1)? != 0 {
                    return Err("multiple_client_projectile_updates");
                }
            }
        }
        let remaining = update.wire.len() * 8 - bits.position;
        if remaining >= 8 || bits.read(remaining)? != 0 {
            return Err("trailing_client_update_bits");
        }
        Ok(fields)
    }
    /// Decode a present Character3 object. The shared body parser consumes the
    /// list-presence bit, preserving one codec for pure and mixed reports.
    pub(crate) fn decode_present_object(
        bits: &mut BitReader<'_>,
        owner: u16,
    ) -> Result<Self, &'static str> {
        if bits.read(16)? != u32::from(owner) {
            return Err("unowned_character_update");
        }
        let mut fields = Self::default();
        for field in 0..22 {
            if bits.read(1)? == 0 {
                continue;
            }
            match field {
                4 => {
                    let packed = bits.read(8)? as u8;
                    fields.state = Some(CharacterState {
                        state: packed & 63,
                        stance: packed >> 6,
                        user_data: [
                            bits.read(8)? as u8,
                            bits.read(8)? as u8,
                            bits.read(8)? as u8,
                        ],
                    });
                }
                5 => {
                    let x = bits.read(16)? as f32 / 32.0;
                    let negative = bits.read(1)? != 0;
                    let y = bits.read(16)? as f32 / 32.0;
                    let z = bits.read(16)? as f32 / 32.0;
                    fields.position = Some(CharacterPosition {
                        x,
                        y: if negative { -y } else { y },
                        z,
                    });
                }
                6 => fields.pitch = Some(bits.read(8)? as u8),
                7 => fields.yaw = Some(bits.read(10)? as u16),
                11 => fields.primary = Some(inventory(bits)?),
                12 => fields.secondary = Some(inventory(bits)?),
                13 => fields.primary_equipped = Some(bits.read(1)? != 0),
                _ => return Err("unsupported_client_character_field"),
            }
        }
        if bits.read(1)? != 0 {
            return Err("multiple_client_character_updates");
        }
        Ok(fields)
    }
}
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionOrigin {
    ServerSpawn,
    ServerExit,
    ServerMount,
    ServerCorrection,
    ClientReported,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct PositionSample {
    pub position: CharacterPosition,
    pub origin: PositionOrigin,
    pub received_at_ms: u64,
    pub client_sequence: Option<u32>,
}
#[derive(Clone, Debug)]
pub(crate) struct PositionCorrection {
    pub expected_position: CharacterPosition,
    pub server_sequence: Option<u32>,
    pub queued: Option<PositionSample>,
}
/// What the owner's later updates said about one client-reported position.
/// It names that position by its sequence, so any newer report, server
/// placement or new life leaves it without effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PositionFollowUp {
    position_sequence: u32,
    /// Arrival of the newest update that left the position unchanged. `None`
    /// once the client may have moved without the server learning where.
    unchanged_at_ms: Option<u64>,
}
#[derive(Clone, Default)]
pub struct PlayerTracking {
    pub sample: Option<PositionSample>,
    follow_up: Option<PositionFollowUp>,
    /// The client-reported sample `sample` replaced, while both are client
    /// reports. Any server placement clears it, so a teleport is never motion.
    pub(crate) previous_client_sample: Option<PositionSample>,
    pub accepted_position_sequence: u32,
    pub(crate) pending_correction: Option<PositionCorrection>,
}
impl PlayerTracking {
    pub fn server_position(
        &mut self,
        position: CharacterPosition,
        origin: PositionOrigin,
        received_at_ms: u64,
    ) {
        self.previous_client_sample = None;
        self.pending_correction = if matches!(origin, PositionOrigin::ServerCorrection) {
            Some(PositionCorrection {
                expected_position: position,
                server_sequence: None,
                queued: None,
            })
        } else {
            None
        };
        self.sample = Some(PositionSample {
            position,
            origin,
            received_at_ms,
            client_sequence: None,
        });
    }
    /// Records a fresh owner update that did not replace the tracked position.
    /// `unchanged` is false when the client may have moved since: it reported
    /// a position the server did not take, or too many updates were lost.
    /// That doubt stays until the client's next accepted position.
    pub(crate) fn follow_up(&mut self, unchanged: bool, received_at_ms: u64) {
        let Some(position_sequence) = self.sample.and_then(|sample| sample.client_sequence) else {
            return;
        };
        let doubted = self.follow_up.is_some_and(|last| {
            last.position_sequence == position_sequence && last.unchanged_at_ms.is_none()
        });
        self.follow_up = Some(PositionFollowUp {
            position_sequence,
            unchanged_at_ms: (unchanged && !doubted).then_some(received_at_ms),
        });
    }
    /// When the client last confirmed where it stands, by reporting the
    /// tracked position or by leaving it out of a later update. `None` when
    /// the server placed the player and has had no report since, while a
    /// correction is pending, and when the position is in doubt.
    pub(crate) fn client_confirmed_at_ms(&self) -> Option<u64> {
        if self.correction_pending() {
            return None;
        }
        let sample = self
            .sample
            .filter(|sample| matches!(sample.origin, PositionOrigin::ClientReported))?;
        match self
            .follow_up
            .filter(|last| Some(last.position_sequence) == sample.client_sequence)
        {
            Some(last) => last.unchanged_at_ms,
            None => Some(sample.received_at_ms),
        }
    }
    pub fn accepts(&self, sequence: u32) -> bool {
        self.pending_correction.is_none() && sequence > self.accepted_position_sequence
    }
    pub(crate) fn correction_pending(&self) -> bool {
        self.pending_correction.is_some()
    }
    pub(crate) fn queue_correction_report(
        &mut self,
        position: CharacterPosition,
        sequence: u32,
        received_at_ms: u64,
    ) -> bool {
        let Some(pending) = self.pending_correction.as_mut() else {
            return false;
        };
        if sequence <= self.accepted_position_sequence
            || pending
                .queued
                .is_some_and(|p| p.client_sequence.is_some_and(|old| old >= sequence))
        {
            return false;
        }
        pending.queued = Some(PositionSample {
            position,
            origin: PositionOrigin::ClientReported,
            received_at_ms,
            client_sequence: Some(sequence),
        });
        true
    }
    /// Called only after a recipient's rewritten packet has been recorded.
    /// A correction is bound once; unrelated later field5 packets cannot move
    /// the required ACK sequence, and superseding pushes create a new record.
    pub(crate) fn bind_correction(&mut self, sequence: u32, position: CharacterPosition) -> bool {
        let Some(pending) = self.pending_correction.as_mut() else {
            return false;
        };
        if sequence == 0
            || pending.server_sequence.is_some()
            || crate::correction_ack::quantized(pending.expected_position).ok() != Some(position)
        {
            return false;
        }
        pending.server_sequence = Some(sequence);
        true
    }
    pub(crate) fn acknowledge_correction(
        &mut self,
        item: crate::correction_ack::Item,
        owner: u16,
        latest_owner_sequence: u32,
    ) -> bool {
        if item.object_type != 3
            || item.object_index != owner
            || item.field_index != 5
            || !self.pending_correction.as_ref().is_some_and(|p| {
                p.server_sequence == Some(item.server_sequence) && item.server_sequence != 0
            })
        {
            return false;
        }
        let pending = self.pending_correction.take().unwrap();
        if item.client_sequence != 0
            && let Some(sample) = pending.queued
            && let Some(sequence) = sample.client_sequence
            && sequence >= item.client_sequence
            && sequence > self.accepted_position_sequence
        {
            self.accepted_position_sequence = sequence;
            self.previous_client_sample = None;
            self.sample = Some(sample);
        } else {
            // Native wraps zero-1. This server's sequence space is monotonic
            // and checked rather than wrapping, so zero ACK drops queued data
            // and keeps the authenticated owner counter as its acceptance floor.
            let floor = if item.client_sequence == 0 {
                latest_owner_sequence
            } else {
                item.client_sequence - 1
            };
            self.accepted_position_sequence = self.accepted_position_sequence.max(floor);
        }
        true
    }
    /// Drops a pending correction its owner never acknowledged. The newest
    /// queued owner report, if any is newer than the acceptance floor,
    /// becomes the tracked position and is returned.
    pub(crate) fn abandon_correction(&mut self) -> Option<PositionSample> {
        let pending = self.pending_correction.take()?;
        let sample = pending.queued?;
        let sequence = sample.client_sequence?;
        if sequence <= self.accepted_position_sequence {
            return None;
        }
        self.accepted_position_sequence = sequence;
        self.previous_client_sample = None;
        self.sample = Some(sample);
        Some(sample)
    }
    pub fn accept_client(
        &mut self,
        position: CharacterPosition,
        sequence: u32,
        received_at_ms: u64,
    ) {
        if self.correction_pending() {
            self.queue_correction_report(position, sequence, received_at_ms);
            return;
        }
        if !self.accepts(sequence) {
            return;
        }
        self.accepted_position_sequence = sequence;
        self.previous_client_sample = self
            .sample
            .filter(|sample| matches!(sample.origin, PositionOrigin::ClientReported));
        self.sample = Some(PositionSample {
            position,
            origin: PositionOrigin::ClientReported,
            received_at_ms,
            client_sequence: Some(sequence),
        });
    }
    /// The two latest client-reported positions, oldest first.
    pub(crate) fn client_motion(
        &self,
    ) -> (
        Option<crate::vehicle_collision::MotionSample>,
        Option<crate::vehicle_collision::MotionSample>,
    ) {
        let motion = |sample: PositionSample| crate::vehicle_collision::MotionSample {
            position: sample.position,
            at_ms: sample.received_at_ms,
        };
        let latest = self
            .sample
            .filter(|sample| matches!(sample.origin, PositionOrigin::ClientReported));
        (
            latest.and(self.previous_client_sample).map(motion),
            latest.map(motion),
        )
    }
}
