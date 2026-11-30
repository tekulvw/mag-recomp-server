//! 2.12 vehicle-family objects: which ones a 1793 world sends, and how the
//! engine's v1.0 lists become them.
//!
//! 2.12 changed every vehicle. The v1.0 engine writes 25 shared fields per
//! vehicle, with two turret blocks inline. 2.12 has 16 shared fields; four of
//! them (`turret_0..3`) hold the slot index of a separate Turret (21) object.
//! Each family is off by default and switched on separately ([`VEHICLES_ENV`]),
//! so a client hang can be bisected to one of them. A family that is off is
//! parsed with its v1.0 fields and dropped (`v212_vehicle_dropped`).
//!
//! **Defensive emplacement (v1.0 13, 2.12 14).** Field names come from the
//! 2.12 client's registrations:
//!
//! | 2.12 | from v1.0 | meaning |
//! |---|---|---|
//! | 0-5 | 0-5 | active, owner, update rate, type token, faction and modifier, state |
//! | 6-9 | none | `turret_0..3`: Turret slot indices (sent only with `turret`) |
//! | 10 | 18 | damage model |
//! | 11 | 19 | team |
//! | 12 | 20 | spawn point |
//! | 13 | 21 | overheat |
//! | 14, 15 | 22, 23 | scramble info, rocket lock (the engine writes neither) |
//!
//! The 2.12 client binds an emplacement to its level entity by index, so list
//! indices and handles go through the emplacement index map
//! (`MAG_GAMEPLAY_V212_EMPLACEMENT_INDEX_MAP`). Client updates naming an
//! emplacement stay refused: every emplacement field is server-owned.
//!
//! **Turret (21).** With `turret` as well, each v1.0 turret block becomes a
//! Turret object:
//!
//! | 2.12 | from v1.0 (block 0 / block 1) | meaning |
//! |---|---|---|
//! | 0 | 0, on creation | active |
//! | 1 | 6 / 7 | owner: the gunner's client index |
//! | 2 | the parent's 2.12 index, on creation | `turret_owner` |
//! | 3 | 8 / 13 | yaw (11 bits in both builds) |
//! | 4 | 9 / 14 | pitch (10 bits in both builds) |
//! | 5 | 10 / 15 | inventory, re-encoded to the client's slot count |
//! | 6, 7 | 11, 12 / 16, 17 | primary and secondary items |
//! | 8 | none | u8, never sent |
//!
//! The real 2.12 server allocates turret slots from a free list; the client only
//! follows the parent's `turret_N`. Slots here are fixed instead, so the
//! transcoder keeps no state: emplacement `e` (v1.0 index, 0..15) turret block
//! `b` is slot `2e + b`. Block 0 is created with its parent; block 1 only when
//! the engine gives it an owner or turret fields (the engine's emplacements use
//! block 0 only).
//!
//! The NetTurretInventory slot count is not on the wire: the client takes it
//! from its own turret data. The engine writes three, so the field is sent only
//! when `MAG_GAMEPLAY_V212_TURRET_INVENTORY_SLOTS` names the client's count;
//! otherwise it is dropped (`v212_turret_inventory_dropped`).
//!
//! A gunner's 2.12 Turret reports (yaw, pitch, items) go back to the engine as
//! v1.0 emplacement turret fields. Their server-owned fields (active, owner,
//! `turret_owner`, inventory, u8) are stripped (`v212_turret_server_field_stripped`).
use std::collections::BTreeMap;

use super::live_objects::{
    BitIn, BitOut, Codec, Cx, Direction, IndexKind, skip_vehicle_list, transcode_payload,
    type_to_v1, v1_vehicle_codecs,
};

/// The vehicle-family objects sent to 1793 clients: `,`-separated names
/// (`emplacement`, `turret`). Unset or empty sends none.
pub const VEHICLES_ENV: &str = "MAG_GAMEPLAY_V212_VEHICLES";
/// `v1=v212` index pairs for defensive emplacements.
pub const EMPLACEMENT_INDEX_MAP_ENV: &str = "MAG_GAMEPLAY_V212_EMPLACEMENT_INDEX_MAP";
/// The client's NetTurretInventory slot count (0-8). Unset drops the field.
pub const TURRET_INVENTORY_SLOTS_ENV: &str = "MAG_GAMEPLAY_V212_TURRET_INVENTORY_SLOTS";

const EMPLACEMENT_V1: u8 = 13;
const EMPLACEMENT_V212: u8 = 14;
const TURRET: u8 = 21;
const EMPLACEMENT_FIELDS: usize = 16;
const TURRET_FIELDS: usize = 9;
/// v1.0 emplacements the fixed turret slots cover (the client pool holds 16).
const EMPLACEMENTS: u16 = 16;
const NO_OWNER: u64 = 0xffff;
const ITEM_BITS: usize = 12;
/// Item slots the engine writes in a v1.0 NetTurretInventory.
const V1_INVENTORY_SLOTS: usize = 3;
const MAX_INVENTORY_SLOTS: u8 = 8;

/// The vehicle-family objects a 1793 world sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vehicles {
    emplacements: bool,
    turrets: bool,
    turret_inventory_slots: Option<u8>,
}
impl Vehicles {
    pub const NONE: Self = Self {
        emplacements: false,
        turrets: false,
        turret_inventory_slots: None,
    };
    pub fn parse(list: Option<&str>, inventory_slots: Option<&str>) -> Result<Self, &'static str> {
        let mut vehicles = Self::NONE;
        for name in list
            .unwrap_or("")
            .split([',', '+', ' '])
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            match name.to_ascii_lowercase().as_str() {
                "emplacement" | "emplacements" => vehicles.emplacements = true,
                "turret" | "turrets" => vehicles.turrets = true,
                _ => return Err("invalid_v212_vehicles"),
            }
        }
        if let Some(slots) = inventory_slots.map(str::trim).filter(|v| !v.is_empty()) {
            vehicles.turret_inventory_slots = Some(
                slots
                    .parse::<u8>()
                    .ok()
                    .filter(|n| *n <= MAX_INVENTORY_SLOTS)
                    .ok_or("invalid_v212_turret_inventory_slots")?,
            );
        }
        Ok(vehicles)
    }
    pub fn emplacements(self) -> bool {
        self.emplacements
    }
    pub fn turrets(self) -> bool {
        self.turrets
    }
    pub fn turret_inventory_slots(self) -> Option<u8> {
        self.turret_inventory_slots
    }
    /// The families switched on, for records.
    pub fn describe(self) -> Vec<&'static str> {
        [("emplacement", self.emplacements), ("turret", self.turrets)]
            .into_iter()
            .filter_map(|(name, on)| on.then_some(name))
            .collect()
    }
}

/// The fixed Turret slot of a v1.0 emplacement's turret block.
pub fn turret_slot(emplacement: u16, block: u16) -> Option<u16> {
    (emplacement < EMPLACEMENTS && block < 2).then_some(emplacement * 2 + block)
}
/// The v1.0 emplacement and turret block of a Turret slot.
pub fn turret_parent(slot: u16) -> Option<(u16, u16)> {
    (slot < EMPLACEMENTS * 2).then_some((slot / 2, slot % 2))
}

/// v1.0 emplacement fields of each turret block: owner, yaw, pitch,
/// inventory, primary, secondary.
const BLOCK_FIELDS: [[usize; 6]; 2] = [[6, 8, 9, 10, 11, 12], [7, 13, 14, 15, 16, 17]];

type Fields<const N: usize> = [Option<BitOut>; N];
fn no_fields<const N: usize>() -> Fields<N> {
    std::array::from_fn(|_| None)
}
fn value(value: u64, width: usize) -> Result<BitOut, &'static str> {
    let mut out = BitOut::new();
    out.write(value, width)?;
    Ok(out)
}
fn write_fields(
    dst: &mut BitOut,
    fields: &mut [Option<BitOut>],
    allowed: u64,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    for (position, field) in fields.iter_mut().enumerate() {
        match field.take() {
            Some(payload) if allowed & (1 << position) != 0 => {
                dst.write(1, 1)?;
                dst.append(&payload)?;
            }
            Some(_) => {
                notes.push("v212_field_filtered");
                dst.write(0, 1)?;
            }
            None => dst.write(0, 1)?,
        }
    }
    Ok(())
}

fn write_object(
    dst: &mut BitOut,
    index: u16,
    fields: &mut [Option<BitOut>],
    allowed: u64,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    dst.write(1, 1)?;
    dst.write(index.into(), 16)?;
    write_fields(dst, fields, allowed, notes)
}

/// Objects produced while transcoding one update that belong to another list.
#[derive(Default)]
pub(super) struct Pending {
    /// To 2.12: Turret objects by slot.
    turrets: BTreeMap<u16, Fields<TURRET_FIELDS>>,
    /// To v1.0: emplacement turret fields from client Turret reports, by
    /// v1.0 emplacement index.
    emplacements: BTreeMap<u16, Fields<25>>,
    /// To v1.0: where the first list after type 13 starts in the body.
    insert_at: Option<usize>,
}
impl Pending {
    /// Notes where a source list starts in the body.
    pub(super) fn list_starts(&mut self, src_type: u8, direction: Direction, bits: usize) {
        if direction == Direction::ToV1
            && self.insert_at.is_none()
            && type_to_v1(src_type).is_some_and(|t| t > EMPLACEMENT_V1)
        {
            self.insert_at = Some(bits);
        }
    }
    pub(super) fn is_empty(&self) -> bool {
        self.turrets.is_empty() && self.emplacements.is_empty()
    }
    /// Adds the pending lists to a finished body: the Turret list goes last
    /// (21 is the highest 2.12 type), the v1.0 emplacement list before any
    /// v1.0 projectile list.
    pub(super) fn finish(
        mut self,
        body: BitOut,
        cx: Cx<'_>,
        out_mask: &mut u32,
        notes: &mut Vec<&'static str>,
    ) -> Result<BitOut, &'static str> {
        if self.is_empty() {
            return Ok(body);
        }
        let mut list = BitOut::new();
        match cx.direction {
            Direction::ToV212 => {
                *out_mask |= 1 << TURRET;
                let allowed = cx.fields.allowed(TURRET);
                for (slot, fields) in &mut self.turrets {
                    write_object(&mut list, *slot, fields, allowed, notes)?;
                }
            }
            Direction::ToV1 => {
                *out_mask |= 1 << EMPLACEMENT_V1;
                for (index, fields) in &mut self.emplacements {
                    write_object(&mut list, *index, fields, u64::MAX, notes)?;
                }
            }
        }
        list.write(0, 1)?;
        let split = match cx.direction {
            Direction::ToV212 => body.bits(),
            Direction::ToV1 => self.insert_at.unwrap_or(body.bits()),
        };
        let mut out = BitOut::new();
        let mut src = body.reader();
        out.copy(&mut src, split)?;
        out.append(&list)?;
        out.copy(&mut src, body.bits() - split)?;
        Ok(out)
    }
}

/// Transcodes one list of a switched-on vehicle family. Returns `false` when
/// the type is left to the general table.
#[allow(clippy::too_many_arguments)]
pub(super) fn transcode_list(
    src_type: u8,
    src: &mut BitIn<'_>,
    body: &mut BitOut,
    cx: Cx<'_>,
    sent: bool,
    out_mask: &mut u32,
    pending: &mut Pending,
    notes: &mut Vec<&'static str>,
) -> Result<bool, &'static str> {
    let vehicles = cx.map.vehicles();
    match (cx.direction, src_type) {
        (Direction::ToV212, EMPLACEMENT_V1) if vehicles.emplacements => {
            if !sent {
                let codecs = v1_vehicle_codecs(EMPLACEMENT_V1).expect("emplacement fields");
                skip_vehicle_list(&codecs, src, cx)?;
                notes.push("v212_type_filtered");
                return Ok(true);
            }
            *out_mask |= 1 << EMPLACEMENT_V212;
            while src.read(1)? == 1 {
                emplacement(src, body, cx, pending, notes)?;
            }
            body.write(0, 1)?;
            Ok(true)
        }
        (Direction::ToV1, TURRET) if vehicles.turrets => {
            while src.read(1)? == 1 {
                client_turret(src, cx, pending, notes)?;
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// One v1.0 emplacement (after its present bit) → 2.12, plus its turrets.
fn emplacement(
    src: &mut BitIn<'_>,
    body: &mut BitOut,
    cx: Cx<'_>,
    pending: &mut Pending,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    let index = src.read(16)? as u16;
    let out_index = cx.index(IndexKind::Emplacement, index);
    let cx = Cx {
        object: Some(index),
        ..cx
    };
    let mut v1: Vec<Option<BitOut>> = Vec::new();
    for codec in v1_vehicle_codecs(EMPLACEMENT_V1).expect("emplacement fields") {
        v1.push(if src.read(1)? == 1 {
            let mut payload = BitOut::new();
            transcode_payload(codec, src, &mut payload, cx)?;
            Some(payload)
        } else {
            None
        });
    }
    let creation = v1[0].is_some();
    let mut turret_refs = [None; 4];
    if cx.map.vehicles().turrets {
        for (block, fields) in BLOCK_FIELDS.iter().enumerate() {
            let owner = v1[fields[0]]
                .as_ref()
                .map(|owner| owner.reader().read(16))
                .transpose()?;
            let turret_fields = fields[1..].iter().any(|f| v1[*f].is_some());
            let owned = owner.is_some_and(|owner| owner != NO_OWNER);
            if !(turret_fields || owned || (creation && block == 0)) {
                // An unoccupied block the engine never uses.
                v1[fields[0]] = None;
                continue;
            }
            let Some(slot) = turret_slot(index, block as u16) else {
                notes.push("v212_turret_without_slot");
                continue;
            };
            let mut turret = no_fields::<TURRET_FIELDS>();
            if creation {
                turret[0] = Some(value(1, 1)?);
                turret[2] = Some(value(out_index.into(), 16)?);
                turret_refs[block] = Some(slot);
            }
            turret[1] = v1[fields[0]].take();
            turret[3] = v1[fields[1]].take();
            turret[4] = v1[fields[2]].take();
            turret[5] = v1[fields[3]]
                .take()
                .map(|inventory| reencode_inventory(&inventory, cx, notes))
                .transpose()?
                .flatten();
            turret[6] = v1[fields[4]].take();
            turret[7] = v1[fields[5]].take();
            pending.turrets.insert(slot, turret);
        }
    }
    let mut fields = no_fields::<EMPLACEMENT_FIELDS>();
    for (position, field) in fields.iter_mut().enumerate() {
        *field = match position {
            0..=5 => v1[position].take(),
            6..=9 => turret_refs[position - 6]
                .map(|slot| value(slot.into(), 16))
                .transpose()?,
            _ => v1[position + 8].take(),
        };
    }
    if v1.iter().any(Option::is_some) {
        notes.push("v212_field_without_212_slot");
    }
    body.write(1, 1)?;
    body.write(out_index.into(), 16)?;
    write_fields(
        body,
        &mut fields,
        cx.fields.allowed(EMPLACEMENT_V212),
        notes,
    )
}

/// The engine's three-slot inventory in the client's slot count, or `None`
/// when that count is not configured.
fn reencode_inventory(
    v1: &BitOut,
    cx: Cx<'_>,
    notes: &mut Vec<&'static str>,
) -> Result<Option<BitOut>, &'static str> {
    let Some(slots) = cx.map.vehicles().turret_inventory_slots else {
        notes.push("v212_turret_inventory_dropped");
        return Ok(None);
    };
    let mut src = v1.reader();
    let mut out = BitOut::new();
    out.write(src.read(8)?, 8)?;
    let mut items = [None; V1_INVENTORY_SLOTS];
    for item in &mut items {
        if src.read(1)? == 1 {
            *item = Some(src.read(ITEM_BITS)?);
        }
    }
    for slot in 0..usize::from(slots) {
        match items.get(slot).copied().flatten() {
            Some(item) => {
                out.write(1, 1)?;
                out.write(item, ITEM_BITS)?;
            }
            None => out.write(0, 1)?,
        }
    }
    if items[usize::from(slots).min(V1_INVENTORY_SLOTS)..]
        .iter()
        .any(Option::is_some)
    {
        notes.push("v212_turret_item_dropped");
    }
    Ok(Some(out))
}

/// One 2.12 client Turret report (after its present bit) → the v1.0 turret
/// fields of its emplacement.
fn client_turret(
    src: &mut BitIn<'_>,
    cx: Cx<'_>,
    pending: &mut Pending,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    let slot = src.read(16)? as u16;
    let (emplacement, block) = turret_parent(slot).ok_or("v212_turret_slot_without_v1")?;
    let inventory_slots = cx.map.vehicles().turret_inventory_slots;
    let mut mapped = Vec::new();
    for field in 0..TURRET_FIELDS {
        if src.read(1)? == 0 {
            continue;
        }
        let codec = match field {
            0 => Codec::Bits(1),
            1 | 2 => Codec::Bits(16),
            3 => Codec::Bits(11),
            4 => Codec::Bits(10),
            5 => {
                let slots = inventory_slots.ok_or("v212_turret_inventory_unknown")?;
                src.read(8)?;
                for _ in 0..slots {
                    if src.read(1)? == 1 {
                        src.read(ITEM_BITS)?;
                    }
                }
                notes.push("v212_turret_server_field_stripped");
                continue;
            }
            6 | 7 => Codec::Bits(24),
            _ => Codec::Bits(8),
        };
        let mut payload = BitOut::new();
        transcode_payload(codec, src, &mut payload, cx)?;
        let v1_field = match field {
            3 => 1,
            4 => 2,
            6 => 4,
            7 => 5,
            _ => {
                notes.push("v212_turret_server_field_stripped");
                continue;
            }
        };
        mapped.push((BLOCK_FIELDS[usize::from(block)][v1_field], payload));
    }
    if mapped.is_empty() {
        return Ok(());
    }
    let fields = pending
        .emplacements
        .entry(emplacement)
        .or_insert_with(no_fields);
    for (field, payload) in mapped {
        fields[field] = Some(payload);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_are_off_unless_named() {
        assert_eq!(Vehicles::parse(None, None), Ok(Vehicles::NONE));
        assert_eq!(Vehicles::parse(Some(" "), Some("")), Ok(Vehicles::NONE));
        let on = Vehicles::parse(Some("emplacement+turret"), Some("2")).unwrap();
        assert!(on.emplacements() && on.turrets());
        assert_eq!(on.turret_inventory_slots(), Some(2));
        assert_eq!(on.describe(), ["emplacement", "turret"]);
        assert_eq!(
            Vehicles::parse(Some("emplacement,drone"), None),
            Err("invalid_v212_vehicles")
        );
        assert_eq!(
            Vehicles::parse(None, Some("9")),
            Err("invalid_v212_turret_inventory_slots")
        );
    }

    #[test]
    fn turret_slots_are_fixed_per_emplacement_block() {
        assert_eq!(turret_slot(0, 0), Some(0));
        assert_eq!(turret_slot(4, 1), Some(9));
        assert_eq!(turret_slot(15, 1), Some(31));
        assert_eq!(turret_slot(16, 0), None);
        for slot in 0..32 {
            let (e, b) = turret_parent(slot).unwrap();
            assert_eq!(turret_slot(e, b), Some(slot));
        }
        assert_eq!(turret_parent(32), None);
    }
}
