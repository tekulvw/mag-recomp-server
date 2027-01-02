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
//! The index of a ground vehicle, helo or emplacement is the server's choice:
//! the 2.12 client takes any free one of its pool (32, 8 and 16) and binds the
//! object to its level spawn point by the spawn point field (12), not by the
//! index. It does not check the index, though: one past the pool makes it read
//! outside it. So this module is the last gate. A vehicle whose index is not in
//! its pool is not sent (`v212_vehicle_index_out_of_pool`), and a handle or a
//! seat naming one refuses the update (`v212_vehicle_handle_out_of_pool`).
//! Emplacement list indices and handles go through the emplacement index map
//! (`MAG_GAMEPLAY_V212_EMPLACEMENT_INDEX_MAP`, identity unless set). Client updates naming an
//! emplacement stay refused: every emplacement field is server-owned.
//!
//! **Turret (21).** With `turret` as well, each v1.0 turret block becomes a
//! Turret object:
//!
//! | 2.12 | from v1.0 (block 0 / block 1) | meaning |
//! |---|---|---|
//! | 0 | 0 (creation: 1; without a type token: the value, a wreck 0) | active |
//! | 1 | 0x105, on creation | owner: the server |
//! | 2 | 6 / 7 | `turret_owner`: the gunner's client index (0xffff: none) |
//! | 3 | 8 / 13 | yaw (11 bits in both builds) |
//! | 4 | 9 / 14 | pitch (10 bits in both builds) |
//! | 5 | 10 / 15 | inventory, re-encoded to the client's slot count |
//! | 6, 7 | 11, 12 / 16, 17 | primary and secondary items |
//! | 8 | 21 (block 0) | u8, sent with the parent's overheat byte |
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
//! **Ground vehicle (1) and helo (2).** The same 16 shared fields, then the
//! type's own: ground position, rotation, brake, throttle and smoke screen
//! (v1.0 25-29, the same widths in both builds); helo path time and flight
//! state (v1.0 25, 26). With APC ports the profile reserves 32..47 for
//! roofs and assigns three more slots per APC via `Vehicles::port_slot`.
//! Otherwise Ground turret blocks use slots `32 + g` (block 0) and
//! `64 + g` (block 1, first eight vehicles); helos have none. The engine never
//! writes a ground vehicle's block 1; should it, a vehicle at index 8 or above
//! goes out without that turret (`v212_turret_without_slot`), never with a slot
//! past the client's 72. A driver's 2.12
//! report goes back as v1.0 fields 25-29; its shared fields are server-owned
//! and stripped (`v212_vehicle_server_field_stripped`). Client helo updates
//! stay refused. GroundDrone (22) has no client pool and is never sent.
//!
//! A gunner's 2.12 Turret reports (yaw, pitch, items) go back to the engine as
//! emplacement or Ground turret fields. Their server-owned fields (active, owner,
//! `turret_owner`, inventory, u8) are stripped (`v212_turret_server_field_stripped`).
use std::collections::BTreeMap;

use super::live_objects::{
    BitIn, BitOut, Cx, Direction, IndexKind, News, skip_vehicle_list, transcode_payload,
    type_to_v1, v1_vehicle_codecs,
};

/// The vehicle-family objects sent to 1793 clients: `,`-separated names
/// (`emplacement`, `turret`, `ground`, `helo`). Unset or empty sends none.
pub const VEHICLES_ENV: &str = "MAG_GAMEPLAY_V212_VEHICLES";
/// `v1=v212` index pairs for defensive emplacements, both below 16. An
/// emplacement whose own index another pair sends elsewhere to is refused at
/// send: two would share one 2.12 index.
pub const EMPLACEMENT_INDEX_MAP_ENV: &str = "MAG_GAMEPLAY_V212_EMPLACEMENT_INDEX_MAP";
/// The client's NetTurretInventory slot count (0-8). Unset drops the field.
pub const TURRET_INVENTORY_SLOTS_ENV: &str = "MAG_GAMEPLAY_V212_TURRET_INVENTORY_SLOTS";
/// Test aid: `<v1 index>:<2.12 index>` sends that one emplacement, at that
/// 2.12 index, and drops every other (`v212_emplacement_filtered`).
pub const EMPLACEMENT_ONLY_ENV: &str = "MAG_GAMEPLAY_V212_EMPLACEMENT_ONLY";
/// `0`: a newly created Turret goes out in the same update as its parent
/// instead of in its own update ahead of it (the default with `turret`; see
/// [`Vehicles::with_turret_create_first`]).
pub const TURRET_CREATE_FIRST_ENV: &str = "MAG_GAMEPLAY_V212_TURRET_CREATE_FIRST";
/// Test aid: `<v1 index>` sends that one ground vehicle (and its Turrets) and
/// drops every other (`v212_ground_filtered`), to bisect a client hang on
/// the ground list.
pub const GROUND_ONLY_ENV: &str = "MAG_GAMEPLAY_V212_GROUND_ONLY";
/// Fallback: `0` strips the GroundVehicle throttle (2.12 f19, v1.0 28) in
/// both directions (`v212_ground_throttle_stripped`), in case its width is
/// not [`GROUND_THROTTLE_BITS`]. Unset or `1` relays it.
pub const GROUND_THROTTLE_ENV: &str = "MAG_GAMEPLAY_V212_GROUND_THROTTLE";
/// Test aid: `f<n>=<value>,...` fills 2.12 GroundVehicle fields the engine
/// leaves out of a creation (f2, f6-f9 and f11-f15 only, decimal or `0x`
/// hex, each within its width), for example
/// `f2=100,f7=0xffff,f13=0,f14=0,f15=0`. A field the engine sends keeps its
/// value. Unset fills nothing.
pub const GROUND_CREATE_FIELDS_ENV: &str = "MAG_GAMEPLAY_V212_GROUND_CREATE_FIELDS";
/// Test aid: `0` leaves the rotation (2.12 f17) out of every server-sent
/// GroundVehicle, in case its 2.12 width differs from v1.0's 44 bits
/// (`v212_ground_rotation_stripped`). Unset or `1` sends it.
pub const GROUND_ROTATION_ENV: &str = "MAG_GAMEPLAY_V212_GROUND_ROTATION";
/// The 2.12 GroundVehicle rotation field and its v1.0 counterpart.
const GROUND_ROTATION_V1: usize = 26;
/// The 2.12 GroundVehicle fields a creation may fill.
const GROUND_FILLABLE: [usize; 10] = [2, 6, 7, 8, 9, 11, 12, 13, 14, 15];

const GROUND: u8 = 1;
/// The client's pool of a v1.0 vehicle type (ground, helo, emplacement; the
/// same sizes in both builds). `None` for any other type.
pub(super) fn vehicle_pool(v1_type: u8) -> Option<u16> {
    match v1_type {
        GROUND => Some(32),
        HELO => Some(8),
        EMPLACEMENT_V1 => Some(16),
        _ => None,
    }
}
/// Refuses a vehicle index the client's pool does not hold.
pub(super) fn check_pool(v1_type: u8, index: u32) -> Result<(), &'static str> {
    match vehicle_pool(v1_type) {
        Some(pool) if index >= u32::from(pool) => Err("v212_vehicle_handle_out_of_pool"),
        _ => Ok(()),
    }
}
/// The client's Turret pool.
const TURRET_POOL: u64 = 72;
/// The spawn points a level may hold (the client's family 39).
const SPAWN_POOL: u64 = 128;
/// GroundVehicle fields naming a pool entry: `turret_0..3` and the spawn point.
fn ground_fill_in_pool(field: usize, value: u64) -> bool {
    let pool = match field {
        6..=9 => TURRET_POOL,
        12 => SPAWN_POOL,
        _ => return true,
    };
    value < pool || value == NO_OWNER
}
/// The 2.12 GroundVehicle throttle width (f19): ThrottleFloatMarkup, a sign,
/// one integer and eight fraction bits, as v1.0 field 28. Client-confirmed
/// (2026-11-30); the only place the 2.12 width is set.
pub const GROUND_THROTTLE_BITS: usize = 10;
/// The 2.12 GroundVehicle throttle field and its v1.0 counterpart.
const GROUND_THROTTLE_212: usize = 19;
const GROUND_THROTTLE_V1: usize = 28;
const HELO: u8 = 2;
const EMPLACEMENT_V1: u8 = 13;
const EMPLACEMENT_V212: u8 = 14;
pub(super) const TURRET: u8 = 21;
/// The 2.12 fields every vehicle shares.
const BASE_FIELDS: usize = 16;
const TURRET_FIELDS: usize = 9;
const NO_OWNER: u64 = 0xffff;
/// The server's owner index.
const SERVER_OWNER: u64 = 0x105;
const ITEM_BITS: usize = 12;
/// Item slots the engine writes in a v1.0 NetTurretInventory.
const V1_INVENTORY_SLOTS: usize = 3;
const MAX_INVENTORY_SLOTS: u8 = 8;

/// The vehicle-family objects a 1793 world sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vehicles {
    gunports: u16,
    emplacements: bool,
    turrets: bool,
    ground: bool,
    helos: bool,
    turret_inventory_slots: Option<u8>,
    emplacement_only: Option<(u16, u16)>,
    turret_create_first: bool,
    ground_only: Option<u16>,
    strip_ground_throttle: bool,
    ground_create_fields: [Option<u64>; GROUND_212_FIELDS],
    strip_ground_rotation: bool,
}
impl Vehicles {
    pub const NONE: Self = Self {
        gunports: 0,
        emplacements: false,
        turrets: false,
        ground: false,
        helos: false,
        turret_inventory_slots: None,
        emplacement_only: None,
        turret_create_first: false,
        ground_only: None,
        strip_ground_throttle: false,
        ground_create_fields: [None; GROUND_212_FIELDS],
        strip_ground_rotation: false,
    };
    /// The 2.12 client decodes an update's lists in ascending type order, so
    /// a parent (emplacement 14, ground vehicle 1) created in the same update
    /// as its Turrets (21) names Turrets that do not exist yet, and the client
    /// attaches no turret kit to the seat. On by default with `turret`: the
    /// Turrets a parent creates go out first in their own update (active,
    /// owner, turret_owner, inventory), followed by the parent's update with
    /// its `turret_N`. Live (2026-11-30), only this order gave the gunner its
    /// tracers and hits and other clients the turret's rotation and fire.
    /// `0` restores the single update; unset keeps the default.
    pub fn with_turret_create_first(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.turret_create_first = match value.unwrap_or("").trim() {
            "" => self.turret_create_first,
            "0" => false,
            "1" => true,
            _ => return Err("invalid_v212_turret_create_first"),
        };
        Ok(self)
    }
    pub fn turret_create_first(self) -> bool {
        self.turret_create_first
    }
    /// Sends one emplacement only, `<v1 index>:<2.12 index>` (both below 16).
    pub fn with_emplacement_only(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.emplacement_only = match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(value) => {
                let parse = |v: &str| {
                    v.trim()
                        .parse::<u16>()
                        .ok()
                        .filter(|n| *n < 16)
                        .ok_or("invalid_v212_emplacement_only")
                };
                let (v1, v212) = value
                    .split_once(':')
                    .ok_or("invalid_v212_emplacement_only")?;
                Some((parse(v1)?, parse(v212)?))
            }
        };
        Ok(self)
    }
    pub fn emplacement_only(self) -> Option<(u16, u16)> {
        self.emplacement_only
    }
    /// Sends one ground vehicle only, `<v1 index>` (below 32, the client's
    /// pool). It keeps its index, so its seats, handles, driver reports and
    /// Turret slots need no remap.
    pub fn with_ground_only(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.ground_only = match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(value) => Some(
                value
                    .parse::<u16>()
                    .ok()
                    .filter(|n| *n < 32)
                    .ok_or("invalid_v212_ground_only")?,
            ),
        };
        Ok(self)
    }
    pub fn ground_only(self) -> Option<u16> {
        self.ground_only
    }
    /// Whether a 1793 client receives ground vehicle `index`.
    pub fn ground_sent(self, index: u16) -> bool {
        self.ground && self.ground_only.is_none_or(|only| only == index)
    }
    /// `MAG_GAMEPLAY_V212_GROUND_THROTTLE`: unset or `1` relays the
    /// throttle, `0` strips it both ways.
    pub fn with_ground_throttle(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.strip_ground_throttle = match value.unwrap_or("").trim() {
            "" | "1" => false,
            "0" => true,
            _ => return Err("invalid_v212_ground_throttle"),
        };
        Ok(self)
    }
    pub fn ground_throttle(self) -> bool {
        !self.strip_ground_throttle
    }
    /// `MAG_GAMEPLAY_V212_GROUND_CREATE_FIELDS`: `f<n>=<value>` pairs.
    pub fn with_ground_create_fields(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        let mut fields = [None; GROUND_212_FIELDS];
        for pair in value
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            let bad = "invalid_v212_ground_create_fields";
            let (field, number) = pair.split_once('=').ok_or(bad)?;
            let field: usize = field
                .trim()
                .strip_prefix('f')
                .ok_or(bad)?
                .parse()
                .map_err(|_| bad)?;
            let number = number.trim();
            let number = match number.strip_prefix("0x") {
                Some(hex) => u64::from_str_radix(hex, 16),
                None => number.parse(),
            }
            .map_err(|_| bad)?;
            if !GROUND_FILLABLE.contains(&field)
                || number >> GROUND_212_WIDTHS[field] != 0
                || !ground_fill_in_pool(field, number)
                || fields[field].replace(number).is_some()
            {
                return Err(bad);
            }
        }
        self.ground_create_fields = fields;
        Ok(self)
    }
    /// The configured fills, as `(field, value)` for records.
    pub fn ground_create_fields(self) -> Vec<(usize, u64)> {
        (0..GROUND_212_FIELDS)
            .filter_map(|f| self.ground_create_fields[f].map(|v| (f, v)))
            .collect()
    }
    /// Whether every creation carries a follow interval already.
    pub(super) fn creates_with_follow_interval(self) -> bool {
        self.ground_create_fields[UPDATE_RATE].is_some()
    }
    /// `MAG_GAMEPLAY_V212_GROUND_ROTATION`: unset or `1` sends the rotation,
    /// `0` leaves it out of server-sent ground vehicles.
    pub fn with_ground_rotation(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.strip_ground_rotation = match value.unwrap_or("").trim() {
            "" | "1" => false,
            "0" => true,
            _ => return Err("invalid_v212_ground_rotation"),
        };
        Ok(self)
    }
    pub fn ground_rotation(self) -> bool {
        !self.strip_ground_rotation
    }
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
                "ground" | "groundvehicle" | "groundvehicles" => vehicles.ground = true,
                "helo" | "helos" => vehicles.helos = true,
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
        vehicles.turret_create_first = vehicles.turrets;
        Ok(vehicles)
    }
    /// One bit per APC in the selected profile. Keep all 16 roof slots
    /// and both slots of every emplacement intact. Interdiction has no
    /// emplacements, so it can wrap into the first 24 slots.
    pub fn with_gunports(mut self, mask: u16) -> Result<Self, &'static str> {
        if mask != 0 {
            if !self.ground
                || !self.turrets
                || !self.turret_create_first
                || self.turret_inventory_slots != Some(3)
                || self.ground_only.is_some()
                || self.ground_create_fields[6..10].iter().any(Option::is_some)
            {
                return Err(
                    "gunports_require_ground_turret_create_first_and_three_inventory_slots",
                );
            }
            if self.emplacements && mask.count_ones() > 8 {
                return Err("gunports_exceed_turret_pool");
            }
        }
        self.gunports = mask;
        Ok(self)
    }

    fn port_slot(self, index: u16, block: u16) -> Option<u16> {
        if index >= 16 || self.gunports & (1 << index) == 0 || !(1..=3).contains(&block) {
            return None;
        }
        let rank = (self.gunports & ((1 << index) - 1)).count_ones() as u16;
        Some((48 + 3 * rank + block - 1) % 72)
    }

    fn parent(self, slot: u16) -> Option<(Parent, u16, u16)> {
        if self.gunports == 0 {
            return turret_parent(slot);
        }
        match slot {
            32..=47 => Some((Parent::Ground, slot - 32, 0)),
            0..=31 if self.emplacements => turret_parent(slot),
            0..=31 | 48..=71 => {
                let n = (slot + 24) % 72;
                let index = (0..16u16)
                    .filter(|i| self.gunports & (1 << i) != 0)
                    .nth(usize::from(n / 3))?;
                Some((Parent::Ground, index, 1 + n % 3))
            }
            _ => None,
        }
    }

    pub fn emplacements(self) -> bool {
        self.emplacements
    }
    pub fn turrets(self) -> bool {
        self.turrets
    }
    pub fn ground(self) -> bool {
        self.ground
    }
    pub fn helos(self) -> bool {
        self.helos
    }
    pub fn turret_inventory_slots(self) -> Option<u8> {
        self.turret_inventory_slots
    }
    /// The families switched on, for records.
    pub fn describe(self) -> Vec<&'static str> {
        [
            ("emplacement", self.emplacements),
            ("turret", self.turrets),
            ("ground", self.ground),
            ("helo", self.helos),
        ]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect()
    }
}

/// A vehicle whose turret blocks become Turret objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parent {
    /// v1.0 type 13; the client pool holds 16.
    Emplacement,
    /// v1.0 type 1; the client pool holds 32.
    Ground,
}
impl Parent {
    fn v1_type(self) -> u8 {
        match self {
            Self::Emplacement => EMPLACEMENT_V1,
            Self::Ground => GROUND,
        }
    }
}

/// The fixed Turret slot of a v1.0 vehicle's turret block, within the
/// client's 72: emplacements `2e + b` (0-31), ground block 0 `32 + g` (32-63),
/// ground block 1 `64 + g` for the first eight (64-71). Any other block has no
/// slot: it is not sent, whatever index the server numbered the vehicle with.
pub fn turret_slot(parent: Parent, index: u16, block: u16) -> Option<u16> {
    match (parent, block) {
        (Parent::Emplacement, 0 | 1) if index < 16 => Some(index * 2 + block),
        (Parent::Ground, 0) if index < 32 => Some(32 + index),
        (Parent::Ground, 1) if index < 8 => Some(64 + index),
        _ => None,
    }
}
/// The v1.0 vehicle and turret block of a Turret slot.
pub fn turret_parent(slot: u16) -> Option<(Parent, u16, u16)> {
    match slot {
        0..=31 => Some((Parent::Emplacement, slot / 2, slot % 2)),
        32..=63 => Some((Parent::Ground, slot - 32, 0)),
        64..=71 => Some((Parent::Ground, slot - 64, 1)),
        _ => None,
    }
}

/// The engine's name for the parent vehicle of a 2.12 Turret handle (type 21,
/// flagged or not): an emplacement as its packed v1.0 handle
/// (`0x0d80_0000 | index`), a ground vehicle as `0x0100_0000 | index`, the
/// flagless form the engine's repair, collision and seat checks match (its hit
/// check reads the type and index only). `None` for any other ID.
pub fn turret_parent_id(id: u32) -> Option<u32> {
    Vehicles::NONE.parent_id(id)
}
impl Vehicles {
    pub(super) fn parent_id(self, id: u32) -> Option<u32> {
        if id >> 24 != u32::from(TURRET) || id == u32::MAX || id & 0x007f_0000 != 0 {
            return None;
        }
        let (parent, index, _) = self.parent(id as u16)?;
        Some(match parent {
            Parent::Emplacement => 0x0d80_0000 | u32::from(index),
            Parent::Ground => 0x0100_0000 | u32::from(index),
        })
    }
}
/// v1.0 emplacement fields of each turret block: owner, yaw, pitch,
/// inventory, primary, secondary.
const BLOCK_FIELDS: [[usize; 6]; 2] = [[6, 8, 9, 10, 11, 12], [7, 13, 14, 15, 16, 17]];
/// The v1.0 vehicle overheat byte; in 2.12 also the first Turret's u8 (f8).
const V1_OVERHEAT: usize = 21;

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
    /// To 2.12: the slots of Turrets created by this update.
    created: Vec<u16>,
    /// To v1.0: vehicle fields from client reports, by v1.0 type and index.
    v1_objects: BTreeMap<(u8, u16), Vec<Option<BitOut>>>,
    /// To v1.0: where each written list starts in the body, by v1.0 type.
    starts: Vec<(u8, usize)>,
}
impl Pending {
    /// Notes where a source list starts in the body.
    pub(super) fn list_starts(&mut self, src_type: u8, direction: Direction, bits: usize) {
        if direction == Direction::ToV1
            && let Some(v1_type) = type_to_v1(src_type)
        {
            self.starts.push((v1_type, bits));
        }
    }
    pub(super) fn is_empty(&self) -> bool {
        self.turrets.is_empty() && self.v1_objects.is_empty()
    }
    /// With `turret_create_first`, removes the Turrets this update creates
    /// and returns them as a Turret list (with its end bit) for an update of
    /// their own, sent ahead.
    pub(super) fn take_created_turrets(
        &mut self,
        cx: Cx<'_>,
        notes: &mut Vec<&'static str>,
    ) -> Result<Option<BitOut>, &'static str> {
        if cx.direction != Direction::ToV212
            || !cx.map.vehicles().turret_create_first
            || self.created.is_empty()
        {
            return Ok(None);
        }
        let allowed = cx.fields.allowed(TURRET);
        let mut list = BitOut::new();
        for slot in std::mem::take(&mut self.created) {
            let Some(mut fields) = self.turrets.remove(&slot) else {
                continue;
            };
            write_object(&mut list, slot, &mut fields, allowed, notes)?;
        }
        list.write(0, 1)?;
        notes.push("v212_turret_created_first");
        Ok(Some(list))
    }
    fn v1_object(&mut self, v1_type: u8, index: u16) -> &mut Vec<Option<BitOut>> {
        let fields = v1_vehicle_codecs(v1_type).map_or(0, |codecs| codecs.len());
        self.v1_objects
            .entry((v1_type, index))
            .or_insert_with(|| (0..fields).map(|_| None).collect())
    }
    /// Adds the pending lists to a finished body: the Turret list goes last
    /// (21 is the highest 2.12 type); each v1.0 list goes in front of the
    /// first list of a higher v1.0 type.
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
        let mut inserts: Vec<(usize, BitOut)> = Vec::new();
        match cx.direction {
            Direction::ToV212 => {
                *out_mask |= 1 << TURRET;
                let allowed = cx.fields.allowed(TURRET);
                let mut list = BitOut::new();
                // The engine releases the old gun first. Slot order alone
                // would grant a lower-numbered gun before that release.
                if self.turrets.len() == 2
                    && cx.map.vehicles().gunports != 0
                    && self.turrets.last_key_value().is_some_and(|(_, fields)| {
                        fields[2]
                            .as_ref()
                            .is_some_and(|owner| owner.reader().read(16) == Ok(NO_OWNER))
                    })
                    && let Some((slot, mut release)) = self.turrets.pop_last()
                {
                    write_object(&mut list, slot, &mut release, allowed, notes)?;
                }
                for (slot, fields) in &mut self.turrets {
                    write_object(&mut list, *slot, fields, allowed, notes)?;
                }
                list.write(0, 1)?;
                inserts.push((body.bits(), list));
            }
            Direction::ToV1 => {
                let types: Vec<u8> = self.v1_objects.keys().map(|(t, _)| *t).collect();
                let mut types = types;
                types.dedup();
                for v1_type in types {
                    *out_mask |= 1 << v1_type;
                    let mut list = BitOut::new();
                    for ((_, index), fields) in self
                        .v1_objects
                        .iter_mut()
                        .filter(|((t, _), _)| *t == v1_type)
                    {
                        write_object(&mut list, *index, fields, u64::MAX, notes)?;
                    }
                    list.write(0, 1)?;
                    let at = self
                        .starts
                        .iter()
                        .find(|(t, _)| *t > v1_type)
                        .map_or(body.bits(), |(_, at)| *at);
                    inserts.push((at, list));
                }
            }
        }
        let mut out = BitOut::new();
        let mut src = body.reader();
        let mut copied = 0;
        for (at, list) in inserts {
            out.copy(&mut src, at - copied)?;
            out.append(&list)?;
            copied = at;
        }
        out.copy(&mut src, body.bits() - copied)?;
        Ok(out)
    }
}

/// A v1.0 vehicle type's 2.12 form.
#[derive(Clone, Copy)]
struct Kind {
    v1_type: u8,
    v212_type: u8,
    /// Whose turret blocks become Turret objects.
    parent: Option<Parent>,
    /// The remap applied to its index.
    index: Option<IndexKind>,
    /// The v1.0 fields of the type's own 2.12 fields after the shared 16.
    tail: &'static [usize],
}
const EMPLACEMENT: Kind = Kind {
    v1_type: EMPLACEMENT_V1,
    v212_type: EMPLACEMENT_V212,
    parent: Some(Parent::Emplacement),
    index: Some(IndexKind::Emplacement),
    tail: &[],
};
/// Position, rotation, brake, throttle and smoke screen: the same widths in
/// both builds (49, 44, 1, 10 and 1 bits).
const GROUND_VEHICLE: Kind = Kind {
    v1_type: GROUND,
    v212_type: GROUND,
    parent: Some(Parent::Ground),
    index: None,
    tail: &[25, 26, 27, 28, 29],
};
/// Path time and flight state (u8 each).
const HELO_VEHICLE: Kind = Kind {
    v1_type: HELO,
    v212_type: HELO,
    parent: None,
    index: None,
    tail: &[25, 26],
};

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
    let kind = match (cx.direction, src_type) {
        (Direction::ToV212, EMPLACEMENT_V1) if vehicles.emplacements => EMPLACEMENT,
        (Direction::ToV212, GROUND) if vehicles.ground => GROUND_VEHICLE,
        (Direction::ToV212, HELO) if vehicles.helos => HELO_VEHICLE,
        (Direction::ToV1, TURRET) if vehicles.turrets => {
            while src.read(1)? == 1 {
                client_turret(src, cx, pending, notes)?;
            }
            return Ok(true);
        }
        (Direction::ToV1, GROUND) if vehicles.ground => {
            while src.read(1)? == 1 {
                client_ground(src, cx, pending, notes)?;
            }
            return Ok(true);
        }
        _ => return Ok(false),
    };
    if !sent {
        let codecs = v1_vehicle_codecs(kind.v1_type).expect("vehicle fields");
        skip_vehicle_list(&codecs, src, cx)?;
        notes.push("v212_type_filtered");
        return Ok(true);
    }
    *out_mask |= 1 << kind.v212_type;
    while src.read(1)? == 1 {
        vehicle(kind, src, body, cx, pending, notes)?;
    }
    body.write(0, 1)?;
    Ok(true)
}

/// Reads past one v1.0 vehicle's fields (after its index).
fn skip_vehicle(kind: Kind, src: &mut BitIn<'_>, cx: Cx<'_>) -> Result<(), &'static str> {
    for codec in v1_vehicle_codecs(kind.v1_type).expect("vehicle fields") {
        if src.read(1)? == 1 {
            transcode_payload(codec, src, &mut BitOut::new(), cx)?;
        }
    }
    Ok(())
}

/// One v1.0 vehicle (after its present bit) → 2.12, plus its turrets.
fn vehicle(
    kind: Kind,
    src: &mut BitIn<'_>,
    body: &mut BitOut,
    cx: Cx<'_>,
    pending: &mut Pending,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    let index = src.read(16)? as u16;
    let vehicles = cx.map.vehicles();
    // Only the engine may produce these extra sparse rows. They never
    // become Ground objects on the client's wire.
    let port = if kind.v1_type == GROUND && index >= 32 {
        vehicles.port_slot(index % 32, index / 32)
    } else {
        None
    };
    let index = if port.is_some() { index % 32 } else { index };
    let mut out_index = kind.index.map_or(index, |remap| cx.index(remap, index));
    let cx = Cx {
        object: Some(index),
        ..cx
    };
    if kind.v1_type == EMPLACEMENT_V1
        && let Some((only, at)) = cx.map.vehicles().emplacement_only
    {
        if index != only {
            skip_vehicle(kind, src, cx)?;
            notes.push("v212_emplacement_filtered");
            return Ok(());
        }
        out_index = at;
    } else if kind
        .index
        .is_some_and(|remap| cx.map.to_v1(remap, out_index) != index)
    {
        // Another emplacement is mapped to this one's index.
        skip_vehicle(kind, src, cx)?;
        notes.push("v212_vehicle_index_taken");
        return Ok(());
    }
    // The client does not check an index against its pool.
    let pool = vehicle_pool(kind.v1_type).expect("a vehicle type");
    if index >= pool || out_index >= pool {
        skip_vehicle(kind, src, cx)?;
        notes.push("v212_vehicle_index_out_of_pool");
        return Ok(());
    }
    if kind.v1_type == GROUND && !cx.map.vehicles().ground_sent(index) {
        skip_vehicle(kind, src, cx)?;
        notes.push("v212_ground_filtered");
        return Ok(());
    }
    let mut v1: Vec<Option<BitOut>> = Vec::new();
    for codec in v1_vehicle_codecs(kind.v1_type).expect("vehicle fields") {
        v1.push(if src.read(1)? == 1 {
            let mut payload = BitOut::new();
            transcode_payload(codec, src, &mut payload, cx)?;
            Some(payload)
        } else {
            None
        });
    }
    if kind.v1_type == GROUND
        && cx.map.vehicles().strip_ground_throttle
        && v1[GROUND_THROTTLE_V1].take().is_some()
    {
        notes.push("v212_ground_throttle_stripped");
    }
    if kind.v1_type == GROUND
        && cx.map.vehicles().strip_ground_rotation
        && v1[GROUND_ROTATION_V1].take().is_some()
    {
        notes.push("v212_ground_rotation_stripped");
    }
    let turrets = cx.map.vehicles().turrets;
    // A v1.0 active field without the vehicle type token is no creation: on a
    // parent with Turrets it carries its first Turret's active flag (a 2.12
    // turret wreck sends 0, its rebuild 1).
    let turret_active = if turrets && kind.parent.is_some() && v1[0].is_some() && v1[3].is_none() {
        v1[0]
            .take()
            .map(|active| active.reader().read(1))
            .transpose()?
    } else {
        None
    };
    let creation = v1[0].is_some() || (port.is_some() && pending.created.contains(&(32 + index)));
    if kind.v1_type == GROUND && creation && v1[3].is_some() {
        cx.note(News::GroundCreated(index));
    }
    // The overheat byte also goes to the first Turret's u8 (f8).
    let overheat = (turrets && kind.parent.is_some())
        .then(|| v1[V1_OVERHEAT].as_ref().map(|byte| byte.reader().read(8)))
        .flatten()
        .transpose()?;
    let mut turret_refs = [None; 4];
    for (block, fields) in BLOCK_FIELDS.iter().enumerate() {
        let owner = v1[fields[0]]
            .as_ref()
            .map(|owner| owner.reader().read(16))
            .transpose()?;
        let turret_fields = fields[1..].iter().any(|f| v1[*f].is_some())
            || (block == 0 && (turret_active.is_some() || overheat.is_some()));
        let owned = owner.is_some_and(|owner| owner != NO_OWNER);
        let created_with_parent = creation && block == 0 && kind.parent.is_some();
        // Block 0 of a parent always exists: a gunner leaving it (owner back to
        // 0xffff) must clear the Turret's owner, or the client keeps treating
        // the old gunner as its authority.
        let released = turrets && kind.parent.is_some() && block == 0 && owner.is_some();
        if !(turret_fields || owned || released || (turrets && created_with_parent)) {
            // An unoccupied block: nothing to send.
            v1[fields[0]] = None;
            continue;
        }
        if !turrets {
            continue;
        }
        let Some(slot) = port.or_else(|| {
            kind.parent
                .and_then(|parent| turret_slot(parent, index, block as u16))
        }) else {
            notes.push("v212_turret_without_slot");
            continue;
        };
        let mut turret = no_fields::<TURRET_FIELDS>();
        // The parent's turret_N goes with the creation only: re-sending it
        // resets the client's turret kit. The Turret itself is server-owned
        // (f1); its gunner is `turret_owner` (f2), the client index that
        // authors its aim and items, sent whenever the engine's turret owner
        // changes (mount, seat change, exit) and 0xffff when empty.
        if creation {
            turret[0] = Some(value(1, 1)?);
            turret[1] = Some(value(SERVER_OWNER, 16)?);
            turret_refs[block] = Some(slot);
            pending.created.push(slot);
        }
        turret[2] = v1[fields[0]].take();
        turret[3] = v1[fields[1]].take();
        turret[4] = v1[fields[2]].take();
        turret[5] = v1[fields[3]]
            .take()
            .map(|inventory| reencode_inventory(&inventory, cx, notes))
            .transpose()?
            .flatten();
        turret[6] = v1[fields[4]].take();
        turret[7] = v1[fields[5]].take();
        if block == 0 {
            if let Some(active) = turret_active {
                turret[0] = Some(value(active, 1)?);
            }
            turret[8] = overheat.map(|byte| value(byte, 8)).transpose()?;
        }
        pending.turrets.insert(slot, turret);
    }
    if port.is_some() {
        return Ok(());
    }
    // A lifecycle delta clears the roof owner along with the vehicle state.
    // Clear every port in that same update, including tick-driven destruction.
    if kind.v1_type == GROUND
        && vehicles.gunports != 0
        && !creation
        && v1[5].is_some()
        && pending
            .turrets
            .get(&(32 + index))
            .and_then(|fields| fields[2].as_ref())
            .is_some_and(|owner| owner.reader().read(16) == Ok(NO_OWNER))
    {
        for block in 1..=3 {
            if let Some(slot) = vehicles.port_slot(index, block) {
                pending.turrets.entry(slot).or_insert_with(no_fields)[2] =
                    Some(value(NO_OWNER, 16)?);
            }
        }
    }
    if kind.v1_type == GROUND && creation && vehicles.gunports != 0 {
        for block in 1..=3 {
            turret_refs[block as usize] = vehicles.port_slot(index, block);
        }
    }
    let mut fields: Vec<Option<BitOut>> = Vec::new();
    for position in 0..BASE_FIELDS + kind.tail.len() {
        fields.push(match position {
            0..=5 => v1[position].take(),
            6..=9 => turret_refs[position - 6]
                .map(|slot| value(slot.into(), 16))
                .transpose()?,
            10..=15 => v1[position + 8].take(),
            _ => v1[kind.tail[position - BASE_FIELDS]].take(),
        });
    }
    if kind.v1_type == GROUND && creation {
        let fills = cx.map.vehicles().ground_create_fields;
        for field in GROUND_FILLABLE {
            if let (Some(fill), None) = (fills[field], &fields[field]) {
                fields[field] = Some(value(fill, GROUND_212_WIDTHS[field])?);
            }
        }
    }
    if v1.iter().any(Option::is_some) {
        notes.push("v212_field_without_212_slot");
    }
    body.write(1, 1)?;
    body.write(out_index.into(), 16)?;
    write_fields(body, &mut fields, cx.fields.allowed(kind.v212_type), notes)
}

/// The field that holds a vehicle's follow interval ([`super::follow`]).
const UPDATE_RATE: usize = 2;

/// A 2.12 update that sets the follow interval of these ground vehicles and
/// nothing else, with the header of the v1.0 update it goes out behind.
pub(super) fn follow_update(
    v1: &[u8],
    changes: &[super::follow::Change],
) -> Result<Vec<u8>, &'static str> {
    let mut out = super::live_objects::update_start(v1, 1 << GROUND)?;
    for &(vehicle, interval) in changes {
        let mut fields = no_fields::<GROUND_212_FIELDS>();
        fields[UPDATE_RATE] = Some(value(interval.into(), GROUND_212_WIDTHS[UPDATE_RATE])?);
        write_object(&mut out, vehicle, &mut fields, u64::MAX, &mut Vec::new())?;
    }
    out.write(0, 1)?;
    Ok(out.finish())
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
/// fields of its vehicle.
fn client_turret(
    src: &mut BitIn<'_>,
    cx: Cx<'_>,
    pending: &mut Pending,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    let slot = src.read(16)? as u16;
    let vehicles = cx.map.vehicles();
    let (parent, index, block) = vehicles.parent(slot).ok_or("v212_turret_slot_without_v1")?;
    let (index, block) = if vehicles.gunports != 0 && parent == Parent::Ground {
        (index + block * 32, 0)
    } else {
        (index, block)
    };
    let inventory_slots = cx.map.vehicles().turret_inventory_slots;
    let mut mapped = Vec::new();
    for field in 0..TURRET_FIELDS {
        if src.read(1)? == 0 {
            continue;
        }
        let width = match field {
            0 => 1,
            1 | 2 => 16,
            3 => 11,
            4 => 10,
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
            6 | 7 => 24,
            _ => 8,
        };
        let mut payload = BitOut::new();
        payload.copy(src, width)?;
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
    if !mapped.is_empty() {
        let fields = pending.v1_object(parent.v1_type(), index);
        for (field, payload) in mapped {
            fields[field] = Some(payload);
        }
    }
    Ok(())
}

/// 2.12 GroundVehicle field widths (21 fields): the 16 shared ones, then
/// position (49: x u16, y s17, z u16), rotation (4 x s11), a bool, the
/// throttle and a bool (client-confirmed, 2026-11-30).
const GROUND_212_FIELDS: usize = 21;
const GROUND_212_WIDTHS: [usize; GROUND_212_FIELDS] = [
    1,
    16,
    16,
    32,
    8,
    8,
    16,
    16,
    16,
    16,
    120,
    8,
    16,
    8,
    8,
    1,
    49,
    44,
    1,
    GROUND_THROTTLE_BITS,
    1,
];

/// One 2.12 driver report (after its present bit) → v1.0 ground vehicle
/// fields 25-29. The shared fields are server-owned and stripped.
fn client_ground(
    src: &mut BitIn<'_>,
    cx: Cx<'_>,
    pending: &mut Pending,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    let index = src.read(16)? as u16;
    if cx.map.vehicles().gunports != 0 && index >= 32 {
        return Err("v212_vehicle_handle_out_of_pool");
    }
    let mut mapped = Vec::new();
    for (field, width) in GROUND_212_WIDTHS.into_iter().enumerate() {
        if src.read(1)? == 0 {
            continue;
        }
        let mut payload = BitOut::new();
        payload.copy(src, width)?;
        if field == GROUND_THROTTLE_212 && cx.map.vehicles().strip_ground_throttle {
            notes.push("v212_ground_throttle_stripped");
            continue;
        }
        match GROUND_VEHICLE.tail.get(field.wrapping_sub(BASE_FIELDS)) {
            Some(v1_field) if field >= BASE_FIELDS => mapped.push((*v1_field, payload)),
            _ => notes.push("v212_vehicle_server_field_stripped"),
        }
    }
    if !mapped.is_empty() {
        let fields = pending.v1_object(GROUND, index);
        for (field, payload) in mapped {
            fields[field] = Some(payload);
        }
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
    fn turret_slots_are_fixed_per_vehicle_block() {
        use Parent::*;
        assert_eq!(turret_slot(Emplacement, 0, 0), Some(0));
        assert_eq!(turret_slot(Emplacement, 4, 1), Some(9));
        assert_eq!(turret_slot(Emplacement, 15, 1), Some(31));
        assert_eq!(turret_slot(Emplacement, 16, 0), None);
        assert_eq!(turret_slot(Ground, 0, 0), Some(32));
        assert_eq!(turret_slot(Ground, 31, 0), Some(63));
        assert_eq!(turret_slot(Ground, 7, 1), Some(71));
        assert_eq!(turret_slot(Ground, 8, 1), None);
        for slot in 0..72 {
            let (parent, index, block) = turret_parent(slot).unwrap();
            assert_eq!(turret_slot(parent, index, block), Some(slot));
        }
        assert_eq!(turret_parent(72), None);
    }
}
