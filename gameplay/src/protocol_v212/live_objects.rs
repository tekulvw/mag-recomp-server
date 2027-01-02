//! Live 2.12 ObjectUpdate (`0x0008`) transcoding between the v1.0 retail body
//! the engine writes and reads and the 2.12 body a 1793 client expects.
//!
//! The frame is the same in both builds apart from the type mask (20 bits in
//! v1.0, 23 in 2.12): for each set type bit, in ascending order, a list of
//! {1-bit present, u16 index, per registered field (1-bit changed + payload)}
//! ended by a 0 bit. Each object is transcoded field by field from a table of
//! the field codecs the engine uses, so a field is copied, renumbered or
//! reordered, never guessed from a bit offset.
//!
//! - **Character (3):** 22 → 23 fields. 2.12 inserts an owner-only bool at 15;
//!   the CharacterInfo team member is 2 bits instead of 1.
//! - **GameState (7 → 8):** 10 → 12 fields; team 2's player and vehicle spawn
//!   times sit before the flags byte.
//! - **Squad (8 → 9):** a bool and a u32 are appended to the base (16, 17); 8
//!   ability slots instead of 6 (18..25); the two masks (26, 27); then
//!   the (signed char, u16) "spawnMembers" pair, exactly one in 2.12 (v1.0
//!   fields 24, 25), for 30 fields. [`super::live::LiveConfig`] can override
//!   the pair count.
//! - **Objective, Projectile, Mine, DynamicSupplyPoint, DmgVolume:** the same
//!   fields under the new type number.
//! - **Vehicles and emplacements** (v1.0 types 1, 2 and 13): the engine's
//!   lists are parsed with their v1.0 field lists and dropped
//!   (`v212_vehicle_dropped`), so the rest of the update still goes out.
//!   2.12 splits their turrets into Turret (21) objects.
//! - **Command abilities:** a worker with 2.12 ability rules writes the squad
//!   and platoon ability state in the 2.12 order under two carrier types
//!   (14, 15) no v1.0 client knows. They go out as Squad (9) fields 18 to 28
//!   and as the 15-field Platoon (11). A Company (11 → 12) keeps its fields.
//! - **Everything else** (v1.0-ordered platoons, AiSquad, Observer and the new
//!   2.12 types) is dropped from the update and noted. GroundDrone (22) has no
//!   2.12 client pool, so it is never sent.
//!
//! Packed handles inside fields (squad tagged object, damage attacker and
//! source, ability targets, projectile shooter) are renumbered too.
//!
//! A three-team world (Escalation, [`IndexMap::with_team_count`]) writes the
//! team-bearing members in their 2.12 form already: the CharacterInfo team in
//! 2 bits, a 12-field GameState and the 64-bit StateActor with the owner and
//! controller the Escalation rules chose. They are copied, not widened or
//! derived (`docs/three-team-design.md`).

use crate::active_ability_state::{V212_PLATOON_ABILITIES, V212_SQUAD_ABILITIES};

/// v1.0 retail and 2.12 type-mask widths.
pub(crate) const V1_TYPE_BITS: usize = 20;
pub(crate) const V212_TYPE_BITS: usize = 23;
const MESSAGE: u64 = 0x0008;
const MAX_BYTES: usize = 1397;
const HANDLE_FLAG: u32 = 0x0080_0000;
/// Retail inventory item IDs are 12 bits in both builds.
const ITEM_BITS: usize = 12;
const INVENTORY_SLOTS: usize = 22;
const INVENTORIES: usize = 5;
/// The Character state of a seated character (in a vehicle or emplacement).
const SEATED: u64 = 14;
/// Item slots the engine writes in a v1.0 NetTurretInventory.
const TURRET_INVENTORY_SLOTS: usize = 3;

/// MSB-first bit reader.
pub(crate) struct BitIn<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> BitIn<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    pub(crate) fn read(&mut self, width: usize) -> Result<u64, &'static str> {
        if width > 64 || self.pos + width > self.bytes.len() * 8 {
            return Err("v212_truncated_update");
        }
        let mut value = 0u64;
        for _ in 0..width {
            value = (value << 1) | u64::from((self.bytes[self.pos / 8] >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        Ok(value)
    }
    fn remaining(&self) -> usize {
        self.bytes.len() * 8 - self.pos
    }
}

/// MSB-first bit writer bounded by the unfragmented plugin-message limit.
#[derive(Default)]
pub(crate) struct BitOut {
    bytes: Vec<u8>,
    pos: usize,
}
impl BitOut {
    pub(crate) fn new() -> Self {
        Self::default()
    }
    pub(crate) fn write(&mut self, value: u64, width: usize) -> Result<(), &'static str> {
        if width > 64 || (width < 64 && value >> width != 0) {
            return Err("v212_value_out_of_range");
        }
        if (self.pos + width).div_ceil(8) > MAX_BYTES {
            return Err("v212_update_too_long");
        }
        for shift in (0..width).rev() {
            if self.pos.is_multiple_of(8) {
                self.bytes.push(0);
            }
            self.bytes[self.pos / 8] |= (((value >> shift) & 1) as u8) << (7 - self.pos % 8);
            self.pos += 1;
        }
        Ok(())
    }
    pub(crate) fn copy(
        &mut self,
        src: &mut BitIn<'_>,
        mut width: usize,
    ) -> Result<(), &'static str> {
        while width > 0 {
            let n = width.min(32);
            self.write(src.read(n)?, n)?;
            width -= n;
        }
        Ok(())
    }
    pub(super) fn append(&mut self, other: &BitOut) -> Result<(), &'static str> {
        let mut src = BitIn::new(&other.bytes);
        self.copy(&mut src, other.pos)
    }
    /// A reader over the bits written so far.
    pub(super) fn reader(&self) -> BitIn<'_> {
        BitIn::new(&self.bytes)
    }
    /// The number of bits written.
    pub(super) fn bits(&self) -> usize {
        self.pos
    }
    pub(crate) fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// Which way a body is transcoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    /// Engine (v1.0) to a 2.12 client.
    ToV212,
    /// 2.12 client to the engine (v1.0).
    ToV1,
}

/// A v1.0 replication type's 2.12 number.
pub(crate) fn type_to_v212(v1: u8) -> Option<u8> {
    match v1 {
        0..=6 => Some(v1),
        7..=13 | 16..=19 => Some(v1 + 1),
        _ => None,
    }
}
/// The 2.12 type an engine update's list goes out as: [`type_to_v212`], and
/// the two ability carriers as the objects they update.
fn update_type_to_v212(v1: u8) -> Option<u8> {
    match v1 {
        V212_SQUAD_ABILITIES => type_to_v212(8),
        V212_PLATOON_ABILITIES => type_to_v212(10),
        _ => type_to_v212(v1),
    }
}
/// The index kind of an engine update's objects.
fn update_index_kind(v1: u8) -> Option<IndexKind> {
    IndexKind::of_v1_type(if v1 == V212_SQUAD_ABILITIES { 8 } else { v1 })
}
/// The 2.12 types an engine update carries, as a mask.
pub(super) fn carried_types(v1_mask: u32) -> u32 {
    (0..V1_TYPE_BITS as u8)
        .filter(|t| v1_mask & (1 << t) != 0)
        .filter_map(update_type_to_v212)
        .fold(0, |mask, t| mask | 1 << t)
}
/// A 2.12 replication type's v1.0 number; `None` for types new in 2.12.
pub(crate) fn type_to_v1(v212: u8) -> Option<u8> {
    match v212 {
        0..=6 => Some(v212),
        8..=14 | 17..=20 => Some(v212 - 1),
        _ => None,
    }
}

/// Entity families past the replication types that 2.12 renumbered, as
/// `(v1.0, 2.12)` pairs: spawn points (35 → 39) and static supply providers
/// (42 → 45). They are never in an ObjectUpdate type mask, but their packed
/// IDs reach message bodies: a StaticResupply target, a tagged object. The
/// engine and its catalogs keep the v1.0 numbers; only the wire changes.
pub(crate) const RENUMBERED_FAMILIES: [(u8, u8); 2] = [(35, 39), (42, 45)];

/// A v1.0 entity family's 2.12 number: a replication type or one of
/// [`RENUMBERED_FAMILIES`]; `None` for any other family.
pub(crate) fn family_to_v212(v1: u8) -> Option<u8> {
    type_to_v212(v1).or_else(|| {
        RENUMBERED_FAMILIES
            .iter()
            .find(|(from, _)| *from == v1)
            .map(|(_, to)| *to)
    })
}
/// A 2.12 entity family's v1.0 number: a replication type or one of
/// [`RENUMBERED_FAMILIES`]; `None` for any other family.
pub(crate) fn family_to_v1(v212: u8) -> Option<u8> {
    type_to_v1(v212).or_else(|| {
        RENUMBERED_FAMILIES
            .iter()
            .find(|(_, to)| *to == v212)
            .map(|(from, _)| *from)
    })
}

/// Renumbers a packed handle (`family << 24 | 0x800000 | index`) for 2.12.
/// Values without the flag bit, the all-ones sentinel and families not known
/// to be renumbered are passed unchanged: these fields also carry "none"
/// values.
pub(crate) fn handle_to_v212(handle: u32) -> u32 {
    if handle & HANDLE_FLAG == 0 || handle == u32::MAX {
        return handle;
    }
    match family_to_v212((handle >> 24) as u8) {
        Some(t) => u32::from(t) << 24 | (handle & 0x00ff_ffff),
        None => handle,
    }
}
/// Renumbers a 2.12 packed handle for the engine. A handle to a type v1.0 does
/// not have (Deployable, Turret, GroundDrone) is refused, as is one whose
/// 2.12 family number is a renumbered v1.0 family's old number (35, 42): the
/// engine would read it as a spawn point or a supply provider.
pub(crate) fn handle_to_v1(handle: u32) -> Result<u32, &'static str> {
    if handle & HANDLE_FLAG == 0 || handle == u32::MAX {
        return Ok(handle);
    }
    let t = (handle >> 24) as u8;
    match family_to_v1(t) {
        Some(v1) => Ok(u32::from(v1) << 24 | (handle & 0x00ff_ffff)),
        None if matches!(t, 7 | 21 | 22) => Err("v212_handle_type_without_v1"),
        None if RENUMBERED_FAMILIES.iter().any(|(from, _)| *from == t) => {
            Err("v212_handle_family_without_v1")
        }
        None => Ok(handle),
    }
}
fn convert_handle(handle: u32, cx: Cx<'_>) -> Result<u32, &'static str> {
    if cx.direction == Direction::ToV212 && handle != u32::MAX {
        super::live_vehicles::check_pool((handle >> 24) as u8, handle & 0x007f_ffff)?;
    }
    let converted = match cx.direction {
        Direction::ToV212 => handle_to_v212(handle),
        Direction::ToV1 => handle_to_v1(handle)?,
    };
    if converted & HANDLE_FLAG == 0 || converted == u32::MAX {
        return Ok(converted);
    }
    // Remap the index of squad and objective handles (v1.0 types 8 and 12).
    let v1_type = match cx.direction {
        Direction::ToV212 => (handle >> 24) as u8,
        Direction::ToV1 => (converted >> 24) as u8,
    };
    let Some(kind) = IndexKind::of_v1_type(v1_type) else {
        return Ok(converted);
    };
    let index = (converted & 0xffff) as u16;
    Ok(converted & !0xffff | u32::from(cx.index(kind, index)))
}

/// Objects whose 2.12 indices come from level data rather than the v1.0 pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexKind {
    Squad,
    Objective,
    /// A defensive emplacement (v1.0 type 13, 2.12 type 14). Its index is the
    /// server's choice; both sides stay within the client's pool of 16.
    Emplacement,
}
impl IndexKind {
    pub(crate) fn of_v1_type(v1_type: u8) -> Option<Self> {
        match v1_type {
            8 => Some(Self::Squad),
            12 => Some(Self::Objective),
            13 => Some(Self::Emplacement),
            _ => None,
        }
    }
}

/// Explicit v1.0 → 2.12 index pairs for squads and objectives. Unlisted
/// indices are unchanged. Both sides of a list are unique.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexMap {
    squad: [(u16, u16); MAX_REMAPS],
    squads: usize,
    objective: [(u16, u16); MAX_REMAPS],
    objectives: usize,
    emplacement: [(u16, u16); MAX_REMAPS],
    emplacements: usize,
    /// The 2.12 vehicle-family objects sent (see [`super::live_vehicles`]).
    vehicles: super::live_vehicles::Vehicles,
    /// v1.0 objective state → 2.12 state (identity by default).
    states: [u8; 256],
    /// The two u8 members 2.12 appends to the StateActor, when overridden.
    state_extra: Option<[u8; 2]>,
    /// Each objective's owning (defending) team by v1.0 index; 0xff unknown.
    owners: [u8; MAX_OBJECTIVES],
    /// Objectives whose Locked state follows the attackers' completion
    /// (Acquisition captures and Arrivals): the attackers keep control.
    attacker_locked: [bool; MAX_OBJECTIVES],
    /// Acquisition Arrivals: enabled (Deactivated) only while their Escort is
    /// in transit, when the client shows them on the same badge as the
    /// captured point, so the attackers control them then too.
    arrivals: [bool; MAX_OBJECTIVES],
    /// Two-team Interdiction posts use a static owner and mode-specific controllers.
    interdiction: [bool; MAX_OBJECTIVES],
    /// Test aid: fixed values for objective fields, as (v1.0 objective
    /// index, field, value) (`MAG_GAMEPLAY_V212_OBJECTIVE_FIELD_OVERRIDE`).
    objective_fields: [(u16, u8, u32); MAX_FIELD_OVERRIDES],
    objective_field_count: usize,
    /// The world's team count. With three the engine writes the internal
    /// three-team format, which is copied.
    teams: crate::teams::TeamCount,
}
const MAX_FIELD_OVERRIDES: usize = 16;
const MAX_OBJECTIVES: usize = 128;
const MAX_REMAPS: usize = 64;
impl Default for IndexMap {
    fn default() -> Self {
        Self {
            squad: [(0, 0); MAX_REMAPS],
            squads: 0,
            objective: [(0, 0); MAX_REMAPS],
            objectives: 0,
            emplacement: [(0, 0); MAX_REMAPS],
            emplacements: 0,
            vehicles: super::live_vehicles::Vehicles::NONE,
            states: std::array::from_fn(|i| i as u8),
            state_extra: None,
            owners: [0xff; MAX_OBJECTIVES],
            attacker_locked: [false; MAX_OBJECTIVES],
            arrivals: [false; MAX_OBJECTIVES],
            interdiction: [false; MAX_OBJECTIVES],
            objective_fields: [(0, 0, 0); MAX_FIELD_OVERRIDES],
            objective_field_count: 0,
            teams: crate::teams::TeamCount::TWO,
        }
    }
}
impl IndexMap {
    /// `<v1.0 objective index>:f<field>=<value>`, `,`-separated (fields 0
    /// and 5, 6, 7 and 9 only: active, the bool, the two u8s and the s32
    /// sequence index).
    /// Every outbound update that carries the objective then carries the
    /// field with this value. A test aid.
    pub fn with_objective_field_overrides(mut self, list: &str) -> Result<Self, &'static str> {
        const ERROR: &str = "invalid_v212_objective_field_override";
        self.objective_field_count = 0;
        for entry in list.split([',', ' ']).filter(|e| !e.is_empty()) {
            let (index, rest) = entry.split_once(':').ok_or(ERROR)?;
            let (field, value) = rest
                .strip_prefix('f')
                .and_then(|r| r.split_once('='))
                .ok_or(ERROR)?;
            let index: u16 = index.trim().parse().map_err(|_| ERROR)?;
            let field: u8 = field.parse().map_err(|_| ERROR)?;
            let value: i64 = value.trim().parse().map_err(|_| ERROR)?;
            let value = match field {
                0 | 5 if (0..=1).contains(&value) => value as u32,
                6 | 7 if (0..=255).contains(&value) => value as u32,
                9 if (i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&value) => {
                    value as i32 as u32
                }
                _ => return Err(ERROR),
            };
            if usize::from(index) >= MAX_OBJECTIVES
                || self.objective_field_count == MAX_FIELD_OVERRIDES
                || self.objective_fields[..self.objective_field_count]
                    .iter()
                    .any(|&(i, f, _)| (i, f) == (index, field))
            {
                return Err(ERROR);
            }
            self.objective_fields[self.objective_field_count] = (index, field, value);
            self.objective_field_count += 1;
        }
        Ok(self)
    }
    pub fn describe_objective_field_overrides(&self) -> Vec<String> {
        self.objective_fields[..self.objective_field_count]
            .iter()
            .map(|(index, field, value)| format!("{index}:f{field}={}", *value as i32))
            .collect()
    }
    fn objective_field_override(&self, index: u16, field: usize) -> Option<u32> {
        self.objective_fields[..self.objective_field_count]
            .iter()
            .find(|&&(i, f, _)| i == index && usize::from(f) == field)
            .map(|&(_, _, value)| value)
    }
    /// Sets objective state renumbering from `v1=v212` pairs (u8 each).
    pub fn with_states(mut self, list: &str) -> Result<Self, &'static str> {
        self.states = std::array::from_fn(|i| i as u8);
        for pair in list.split([',', ' ']).filter(|p| !p.is_empty()) {
            let (from, to) = pair
                .split_once('=')
                .ok_or("invalid_v212_objective_states")?;
            let from = from
                .trim()
                .parse::<u8>()
                .map_err(|_| "invalid_v212_objective_states")?;
            let to = to
                .trim()
                .parse::<u8>()
                .map_err(|_| "invalid_v212_objective_states")?;
            self.states[usize::from(from)] = to;
        }
        Ok(self)
    }
    /// Sets the two u8 members 2.12 appends to an objective's StateActor.
    pub fn with_state_extra(mut self, extra: [u8; 2]) -> Self {
        self.state_extra = Some(extra);
        self
    }
    /// Selects the 2.12 vehicle-family objects sent (none by default).
    pub fn with_vehicles(mut self, vehicles: super::live_vehicles::Vehicles) -> Self {
        self.vehicles = vehicles;
        self
    }
    pub fn vehicles(&self) -> super::live_vehicles::Vehicles {
        self.vehicles
    }
    /// The override, if any.
    pub fn state_extra(&self) -> Option<[u8; 2]> {
        self.state_extra
    }
    /// The world's team count; with three the engine's team-bearing members
    /// are already in their 2.12 form (see the module notes).
    pub fn with_team_count(mut self, teams: crate::teams::TeamCount) -> Self {
        self.teams = teams;
        self
    }
    pub fn team_count(&self) -> crate::teams::TeamCount {
        self.teams
    }
    fn three_teams(&self) -> bool {
        self.teams == crate::teams::TeamCount::THREE
    }
    /// Sets each objective's owning team (v1.0 index, team).
    pub fn with_objective_owners(mut self, owners: impl IntoIterator<Item = (u16, u8)>) -> Self {
        for (index, team) in owners {
            if let Some(slot) = self.owners.get_mut(usize::from(index)) {
                *slot = team;
            }
        }
        self
    }
    /// Marks the two-team Interdiction posts by their engine object indices.
    pub fn with_interdiction_objectives(mut self, indices: impl IntoIterator<Item = u16>) -> Self {
        for index in indices {
            if let Some(post) = self.interdiction.get_mut(usize::from(index)) {
                *post = true;
            }
        }
        self
    }
    /// Acquisition captures and Arrivals (v1.0 index, owning team, Arrival):
    /// their owners, which the objective catalog does not name for Arrivals,
    /// their post-completion Locked state, which stays the attackers', and an
    /// Arrival's enabled (in-transit) state, which is the attackers' too.
    pub fn with_acquisition_objectives(
        mut self,
        objectives: impl IntoIterator<Item = (u16, u8, bool)>,
    ) -> Self {
        for (index, team, arrival) in objectives {
            let index = usize::from(index);
            if index < MAX_OBJECTIVES {
                self.owners[index] = team;
                self.attacker_locked[index] = true;
                self.arrivals[index] = arrival;
            }
        }
        self
    }
    /// The StateActor's 2.12 members for one objective in a v1.0 state:
    /// the owning team, then the controlling team. Attackers control an
    /// objective they activated, are holding, completed or are retaking from;
    /// otherwise its owner does. Unknown owners count as team 0.
    ///
    /// Domination uses this rule too. A capture-specific order (the acting
    /// team first, PRs #492/#503) flipped the sides on live 2.12 clients,
    /// while this one is client-verified in Sabotage.
    fn owner_and_controller(&self, object: Option<u16>, state: u8) -> [u8; 2] {
        if let Some(extra) = self.state_extra {
            return extra;
        }
        if object.is_some_and(|index| {
            self.interdiction
                .get(usize::from(index))
                .copied()
                .unwrap_or(false)
        }) {
            // Interdiction keeps owner team 1 even while neutral or held by
            // team 0. Its states describe both directions of capture.
            let controller = match state {
                13 => 0xff,          // Neutral.
                2 | 3 | 7 | 12 => 0, // Team 0 capture or cancelled retake.
                _ => 1,              // Team 1 capture and unused states.
            };
            return [1, controller];
        }
        let owner = object
            .and_then(|index| self.owners.get(usize::from(index)).copied())
            .filter(|team| *team <= 2)
            .unwrap_or(0);
        let attacker_locked = state == 9
            && object.is_some_and(|index| {
                self.attacker_locked
                    .get(usize::from(index))
                    .copied()
                    .unwrap_or(false)
            });
        let arrival_in_transit = state == 1
            && object.is_some_and(|index| {
                self.arrivals
                    .get(usize::from(index))
                    .copied()
                    .unwrap_or(false)
            });
        let attacker_holds =
            matches!(state, 3 | 4 | 7 | 10) || attacker_locked || arrival_in_transit;
        let controller = if attacker_holds && owner <= 1 {
            1 - owner
        } else {
            owner
        };
        [owner, controller]
    }
    fn state(&self, direction: Direction, state: u8) -> u8 {
        match direction {
            Direction::ToV212 => self.states[usize::from(state)],
            Direction::ToV1 => (0..=255u8)
                .find(|v1| self.states[usize::from(*v1)] == state)
                .unwrap_or(state),
        }
    }
    /// Renumbered objective states, for records.
    pub fn describe_states(&self) -> String {
        (0..=255u8)
            .filter(|v1| self.states[usize::from(*v1)] != *v1)
            .map(|v1| format!("{v1}={}", self.states[usize::from(v1)]))
            .collect::<Vec<_>>()
            .join(",")
    }
    /// Sets one kind from `v1=v212` pairs separated by `,` (empty for none).
    pub fn with(mut self, kind: IndexKind, list: &str) -> Result<Self, &'static str> {
        let mut pairs = Vec::new();
        for pair in list.split([',', ' ']).filter(|p| !p.is_empty()) {
            let (from, to) = pair.split_once('=').ok_or("invalid_v212_index_map")?;
            let from = from
                .trim()
                .parse::<u16>()
                .map_err(|_| "invalid_v212_index_map")?;
            let to = to
                .trim()
                .parse::<u16>()
                .map_err(|_| "invalid_v212_index_map")?;
            if from == u16::MAX || to == u16::MAX {
                return Err("invalid_v212_index_map");
            }
            if kind == IndexKind::Emplacement
                && [from, to]
                    .iter()
                    .any(|index| super::live_vehicles::vehicle_pool(13) <= Some(*index))
            {
                return Err("invalid_v212_index_map");
            }
            if pairs.iter().any(|(f, t)| *f == from || *t == to) {
                return Err("duplicate_v212_index_map");
            }
            pairs.push((from, to));
        }
        if pairs.len() > MAX_REMAPS {
            return Err("invalid_v212_index_map");
        }
        let (slots, count) = match kind {
            IndexKind::Squad => (&mut self.squad, &mut self.squads),
            IndexKind::Objective => (&mut self.objective, &mut self.objectives),
            IndexKind::Emplacement => (&mut self.emplacement, &mut self.emplacements),
        };
        *slots = [(0, 0); MAX_REMAPS];
        slots[..pairs.len()].copy_from_slice(&pairs);
        *count = pairs.len();
        Ok(self)
    }
    fn pairs(&self, kind: IndexKind) -> &[(u16, u16)] {
        match kind {
            IndexKind::Squad => &self.squad[..self.squads],
            IndexKind::Objective => &self.objective[..self.objectives],
            IndexKind::Emplacement => &self.emplacement[..self.emplacements],
        }
    }
    /// The 2.12 index of a v1.0 index.
    pub fn to_v212(&self, kind: IndexKind, index: u16) -> u16 {
        self.pairs(kind)
            .iter()
            .find(|(from, _)| *from == index)
            .map_or(index, |(_, to)| *to)
    }
    /// The v1.0 index of a 2.12 index.
    pub fn to_v1(&self, kind: IndexKind, index: u16) -> u16 {
        self.pairs(kind)
            .iter()
            .find(|(_, to)| *to == index)
            .map_or(index, |(from, _)| *from)
    }
    pub fn is_empty(&self) -> bool {
        self.squads == 0
            && self.objectives == 0
            && self.emplacements == 0
            && self.describe_states().is_empty()
            && self.state_extra.is_none()
    }
    /// `v1=v212` pairs per kind, for records.
    pub fn describe(&self, kind: IndexKind) -> String {
        self.pairs(kind)
            .iter()
            .map(|(from, to)| format!("{from}={to}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Bisecting aid: per 2.12 type, the field indices outbound updates may set.
/// Other changed fields are sent as unchanged and noted as
/// `v212_field_filtered`. Everything is allowed by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldFilter([u64; V212_TYPE_BITS]);
pub const ALL_FIELDS: FieldFilter = FieldFilter([u64::MAX; V212_TYPE_BITS]);
impl Default for FieldFilter {
    fn default() -> Self {
        ALL_FIELDS
    }
}
impl FieldFilter {
    /// `type:field,field;type:...`, with type names or 2.12 numbers (as for
    /// the snapshot types); unnamed types keep every field.
    pub fn parse(
        list: &str,
        types: impl Fn(&str) -> Result<u32, &'static str>,
    ) -> Result<Self, &'static str> {
        let mut filter = ALL_FIELDS;
        for entry in list.split(';').map(str::trim).filter(|e| !e.is_empty()) {
            let (names, fields) = entry.split_once(':').ok_or("invalid_v212_fields")?;
            let mut allowed = 0u64;
            for field in fields.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                let field = field.parse::<u8>().map_err(|_| "invalid_v212_fields")?;
                if field >= 64 {
                    return Err("invalid_v212_fields");
                }
                allowed |= 1 << field;
            }
            let mask = types(names.trim()).map_err(|_| "invalid_v212_fields")?;
            for t in 0..V212_TYPE_BITS {
                if mask & (1 << t) != 0 {
                    filter.0[t] = allowed;
                }
            }
        }
        Ok(filter)
    }
    pub(super) fn allowed(&self, v212_type: u8) -> u64 {
        self.0[usize::from(v212_type)]
    }
    /// The restricted types and their fields, for records.
    pub fn describe(&self) -> String {
        (0..V212_TYPE_BITS)
            .filter(|t| self.0[*t] != u64::MAX)
            .map(|t| {
                let fields: Vec<String> = (0..64)
                    .filter(|f| self.0[t] & (1 << f) != 0)
                    .map(|f| f.to_string())
                    .collect();
                format!("{t}:{}", fields.join(","))
            })
            .collect::<Vec<_>>()
            .join(";")
    }
}

/// The transcoding direction, its index remaps and outbound field filter.
#[derive(Clone, Copy)]
pub(crate) struct Cx<'a> {
    pub direction: Direction,
    pub map: &'a IndexMap,
    pub fields: &'a FieldFilter,
    /// The v1.0 index of the object being transcoded, when known.
    pub object: Option<u16>,
    /// Collects what an outbound update tells about seats and vehicles.
    pub news: Option<&'a std::cell::RefCell<Vec<News>>>,
}

/// What an outbound update tells its recipient about seats and vehicles, in the
/// order it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    Seated(Seat),
    /// The character's state is another one than seated.
    NotSeated(u16),
    /// The update creates this ground vehicle.
    GroundCreated(u16),
}

/// A character seated in a vehicle, in 2.12 numbering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub character: u16,
    pub object_type: u8,
    pub object_index: u8,
    pub seat: u8,
}
impl Seat {
    /// The index of the vehicle, if that is a ground vehicle.
    pub fn ground_vehicle(&self) -> Option<u16> {
        const GROUND: u8 = 1;
        (self.object_type == GROUND).then_some(self.object_index.into())
    }
}
impl Cx<'_> {
    /// Notes `news` when the update goes to a client and someone collects it.
    pub(super) fn note(&self, news: News) {
        if self.direction == Direction::ToV212
            && let Some(sink) = self.news
        {
            sink.borrow_mut().push(news);
        }
    }
    pub(super) fn index(&self, kind: IndexKind, index: u16) -> u16 {
        if index == u16::MAX {
            return index;
        }
        match self.direction {
            Direction::ToV212 => self.map.to_v212(kind, index),
            Direction::ToV1 => self.map.to_v1(kind, index),
        }
    }
    fn remap16(
        &self,
        kind: IndexKind,
        src: &mut BitIn<'_>,
        dst: &mut BitOut,
    ) -> Result<(), &'static str> {
        let index = src.read(16)? as u16;
        dst.write(self.index(kind, index).into(), 16)
    }
    /// Converts a packed handle in a message body.
    pub(crate) fn handle(&self, handle: u32) -> Result<u32, &'static str> {
        convert_handle(handle, *self)
    }
    /// Converts an object ID in a message body: a packed handle, or the same
    /// `type << 24 | index` without the 0x800000 flag, as the seat messages
    /// carry their vehicle. A flagless type the builds number differently
    /// (7 and up) is renumbered and its index remapped like a handle's.
    pub(crate) fn object_id(&self, id: u32) -> Result<u32, &'static str> {
        if id & HANDLE_FLAG != 0 || id == u32::MAX || !(7..=22).contains(&(id >> 24)) {
            return self.handle(id);
        }
        Ok(self.handle(id | HANDLE_FLAG)? & !HANDLE_FLAG)
    }
    /// Converts a bare squad pool index in a message body.
    pub(crate) fn squad(&self, index: u16) -> u16 {
        self.index(IndexKind::Squad, index)
    }
}

/// How one field's payload is written (after its changed bit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Codec {
    /// A plain payload of this many bits (0 for NullFieldData).
    Bits(u16),
    /// A u32 packed object handle.
    Handle,
    /// NetDataCharacterInfo: team (1 bit in v1.0, 2 in 2.12), faction u8,
    /// class u8, name (u16 length + bytes), client u16, squad u16, account u32
    /// and the 36-byte NP identity.
    CharacterInfo,
    /// NetDataMAGDamageModel: u8, u16, attacker handle, source handle, u32.
    Damage,
    /// NetInventory: update u8, then 22 × (presence bit + 12-bit item).
    Inventory,
    /// NetCharacterInventoryArray: five inventories.
    InventoryArray,
    /// MagNetAbilityData: 3×f32, squad u16, u32, bool, target handle (177 bits).
    Ability,
    /// A u16 objective index (0xffff for none).
    ObjectiveIndex,
    /// NetFieldStateActor: state u8 (renumbered by configuration), change
    /// time u32, actor u16; 2.12 appends two u8 members, the owner and
    /// controller teams (derived for two teams, copied for three).
    StateActor,
    /// NetCharacterStateData: stance (2 bits) and state (6 bits), then three
    /// user-data bytes. A seated character (state 14) names its vehicle in
    /// them: object type, index, seat. The type is renumbered and an
    /// emplacement's index remapped.
    CharacterState,
    /// NetTurretInventory: version u8, then per slot a presence bit and, when
    /// present, a 12-bit item. The slot count is not sent; the engine writes
    /// three.
    TurretInventory,
    /// The engine never writes this field and its width is not recorded; a
    /// changed one cannot be transcoded.
    Unknown,
}

pub(super) fn transcode_payload(
    codec: Codec,
    src: &mut BitIn<'_>,
    dst: &mut BitOut,
    cx: Cx<'_>,
) -> Result<(), &'static str> {
    let direction = cx.direction;
    match codec {
        Codec::Bits(width) => dst.copy(src, width.into()),
        Codec::Handle => {
            let handle = src.read(32)? as u32;
            dst.write(convert_handle(handle, cx)?.into(), 32)
        }
        Codec::ObjectiveIndex => cx.remap16(IndexKind::Objective, src, dst),
        Codec::CharacterState => {
            let state = src.read(8)?;
            let [kind, index, seat] = [src.read(8)?, src.read(8)?, src.read(8)?];
            dst.write(state, 8)?;
            if state & 0x3f != SEATED {
                for byte in [kind, index, seat] {
                    dst.write(byte, 8)?;
                }
                if let Some(character) = cx.object {
                    cx.note(News::NotSeated(character));
                }
                return Ok(());
            }
            let (to, v1_kind) = match direction {
                Direction::ToV212 => (type_to_v212(kind as u8), kind as u8),
                Direction::ToV1 => {
                    let v1 = type_to_v1(kind as u8);
                    (v1, v1.unwrap_or(kind as u8))
                }
            };
            let to = to.ok_or("v212_seat_object_type_without_counterpart")?;
            if direction == Direction::ToV212 {
                super::live_vehicles::check_pool(v1_kind, index as u32)?;
            }
            let index = match IndexKind::of_v1_type(v1_kind) {
                Some(remap) => u8::try_from(cx.index(remap, index as u16))
                    .map_err(|_| "v212_seat_object_index_out_of_range")?,
                None => index as u8,
            };
            if let Some(character) = cx.object {
                cx.note(News::Seated(Seat {
                    character,
                    object_type: to,
                    object_index: index,
                    seat: seat as u8,
                }));
            }
            dst.write(to.into(), 8)?;
            dst.write(index.into(), 8)?;
            dst.write(seat, 8)
        }
        Codec::StateActor => {
            let state = src.read(8)? as u8;
            dst.write(cx.map.state(direction, state).into(), 8)?;
            dst.copy(src, 32 + 16)?;
            // A three-team engine writes the two u8 members itself.
            if cx.map.three_teams() {
                let teams = src.read(16)?;
                return dst.write(
                    match cx.map.state_extra {
                        Some([owner, controller]) if direction == Direction::ToV212 => {
                            u64::from(owner) << 8 | u64::from(controller)
                        }
                        _ => teams,
                    },
                    16,
                );
            }
            // 2.12 appends two u8 members (64 bits in all); v1.0 has neither.
            match direction {
                Direction::ToV212 => {
                    let [owner, controller] = cx.map.owner_and_controller(cx.object, state);
                    dst.write(u64::from(owner), 8)?;
                    dst.write(u64::from(controller), 8)
                }
                Direction::ToV1 => src.read(16).map(|_| ()),
            }
        }
        Codec::CharacterInfo => {
            let (from, to) = match direction {
                // A three-team engine writes the 2.12 width.
                _ if cx.map.three_teams() => (2, 2),
                Direction::ToV212 => (1, 2),
                Direction::ToV1 => (2, 1),
            };
            let team = src.read(from)?;
            if to == 1 && team > 1 {
                return Err("v212_team_without_v1");
            }
            if !cx.map.teams.contains(team as u8) {
                return Err("v212_team_out_of_range");
            }
            dst.write(team, to)?;
            dst.copy(src, 16)?; // faction, class
            let name = src.read(16)?;
            dst.write(name, 16)?;
            dst.copy(src, name as usize * 8)?;
            dst.copy(src, 16)?; // client index
            cx.remap16(IndexKind::Squad, src, dst)?;
            dst.copy(src, 32 + 36 * 8)
        }
        Codec::Damage => {
            dst.copy(src, 24)?;
            transcode_payload(Codec::Handle, src, dst, cx)?;
            transcode_payload(Codec::Handle, src, dst, cx)?;
            dst.copy(src, 32)
        }
        Codec::Inventory => {
            dst.copy(src, 8)?;
            for _ in 0..INVENTORY_SLOTS {
                let present = src.read(1)?;
                dst.write(present, 1)?;
                if present == 1 {
                    dst.copy(src, ITEM_BITS)?;
                }
            }
            Ok(())
        }
        Codec::InventoryArray => {
            for _ in 0..INVENTORIES {
                transcode_payload(Codec::Inventory, src, dst, cx)?;
            }
            Ok(())
        }
        Codec::Ability => {
            dst.copy(src, 96)?;
            cx.remap16(IndexKind::Squad, src, dst)?;
            dst.copy(src, 32 + 1)?;
            transcode_payload(Codec::Handle, src, dst, cx)
        }
        Codec::TurretInventory => {
            dst.copy(src, 8)?;
            for _ in 0..TURRET_INVENTORY_SLOTS {
                let present = src.read(1)?;
                dst.write(present, 1)?;
                if present == 1 {
                    dst.copy(src, ITEM_BITS)?;
                }
            }
            Ok(())
        }
        Codec::Unknown => Err("v212_unknown_field_codec"),
    }
}

/// A 2.12 field: a v1.0 field moved here, or a field new in 2.12 whose
/// constructor value is kept (sent unchanged).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    V1(u8),
    New(Codec),
}

pub(super) struct Layout {
    pub(super) v1: Vec<Codec>,
    pub(super) v212: Vec<Slot>,
}
impl Layout {
    fn same(v1: Vec<Codec>) -> Self {
        let v212 = (0..v1.len() as u8).map(Slot::V1).collect();
        Self { v1, v212 }
    }
    /// The 2.12 index of a v1.0 field, or `None` when 2.12 has no slot for it.
    fn v212_index(&self, v1: u8) -> Option<u8> {
        self.v212
            .iter()
            .position(|slot| *slot == Slot::V1(v1))
            .map(|i| i as u8)
    }
    fn v1_index(&self, v212: u8) -> Option<u8> {
        match self.v212.get(usize::from(v212))? {
            Slot::V1(i) => Some(*i),
            Slot::New(_) => None,
        }
    }
}

use Codec::{Ability, Bits, CharacterInfo, Damage, Handle, Inventory, InventoryArray, Unknown};

fn v1_range(range: std::ops::RangeInclusive<u8>) -> impl Iterator<Item = Slot> {
    range.map(Slot::V1)
}

/// The field layout of a v1.0 type, or why the type is dropped. A three-team
/// world's GameState is already the 12-field 2.12 one.
fn layout(
    v1_type: u8,
    squad_entries: u8,
    teams: crate::teams::TeamCount,
) -> Result<Layout, &'static str> {
    Ok(match v1_type {
        7 if teams == crate::teams::TeamCount::THREE => {
            Layout::same(GAME_STATE_WIDTHS.map(|width| Bits(width as u16)).to_vec())
        }
        3 => {
            let v1 = vec![
                Bits(1),
                Bits(16),
                Unknown,
                CharacterInfo,
                Codec::CharacterState,
                Bits(49), // position
                Bits(8),  // pitch
                Bits(10), // yaw
                Damage,
                Bits(0), // NullFieldData placement trigger
                Bits(1), // globally detected
                Bits(24),
                Bits(24),
                Bits(1),
                Bits(7), // ranged_int<0,127>
                InventoryArray,
                Inventory,
                Bits(16), // inventory handle
                Bits(64), // MagInfo with the retail 0x0A/0x0B bytes
                Bits(8),
                Bits(160), // owned-skill record
                Bits(1),
            ];
            let v212 = v1_range(0..=14)
                .chain([Slot::New(Bits(1))])
                .chain(v1_range(15..=21))
                .collect();
            Layout { v1, v212 }
        }
        7 => {
            let v1 = vec![
                Bits(1),
                Bits(16),
                Bits(8),
                Bits(128),
                Bits(16),
                Bits(32),
                Bits(32),
                Bits(32),
                Bits(32),
                Bits(8),
            ];
            let v212 = v1_range(0..=8)
                .chain([Slot::New(Bits(32)), Slot::New(Bits(32)), Slot::V1(9)])
                .collect();
            Layout { v1, v212 }
        }
        8 => {
            let mut v1 = vec![Bits(1)];
            v1.extend([Bits(16); 11]); // owner, 8 members, leader, spawn
            v1.push(Codec::ObjectiveIndex);
            v1.extend([Handle, Bits(49), Bits(1)]);
            v1.extend([Ability; 6]);
            v1.extend([Bits(16), Bits(16), Bits(8), Bits(16)]);
            let mut v212: Vec<Slot> = v1_range(0..=15)
                .chain([Slot::New(Bits(1)), Slot::New(Bits(32))])
                .chain(v1_range(16..=21))
                .chain([Slot::New(Ability), Slot::New(Ability)])
                .chain(v1_range(22..=23))
                .collect();
            for entry in 0..squad_entries {
                if entry == 0 {
                    v212.extend(v1_range(24..=25));
                } else {
                    v212.extend([Slot::New(Bits(8)), Slot::New(Bits(16))]);
                }
            }
            Layout { v1, v212 }
        }
        V212_SQUAD_ABILITIES => {
            let mut v1 = vec![Ability; 8];
            v1.extend([Bits(16), Bits(16), Bits(8)]);
            // The roster fields, the objective, the tag, the position and the
            // spawn members are the ordinary Squad update's.
            let mut v212 = vec![Slot::New(Unknown); 18];
            v212.extend(v1_range(0..=9));
            // The shadow byte is the first spawnMembers entry's.
            for entry in 0..squad_entries {
                let shadow = if entry == 0 {
                    Slot::V1(10)
                } else {
                    Slot::New(Unknown)
                };
                v212.extend([shadow, Slot::New(Unknown)]);
            }
            Layout { v1, v212 }
        }
        V212_PLATOON_ABILITIES => {
            let mut fields = vec![Bits(1), Bits(16)];
            fields.extend([Ability; 8]);
            fields.extend([Bits(16), Bits(16), Bits(16), Bits(16), Bits(8)]);
            Layout::same(fields)
        }
        11 => {
            let mut fields = vec![Bits(1), Bits(16)];
            fields.extend([Ability; crate::strategic_abilities::STRATEGIC_SLOTS]);
            fields.extend([Bits(16), Bits(16), Bits(16), Bits(8)]);
            Layout::same(fields)
        }
        12 => Layout::same(vec![
            Bits(1),
            Bits(16),
            Codec::StateActor,
            Bits(32),
            Bits(32),
            Bits(1),
            Bits(8),
            Bits(8),
            Bits(32),
            Bits(32),
            Bits(32),
        ]),
        16..=19 => Layout::same(vec![
            Bits(1),
            Bits(16),
            Bits(16),
            Bits(8),
            Bits(32), // ammo token
            Bits(49),
            Bits(44), // rotation
            Handle,   // shooter
        ]),
        4 => Layout::same(vec![
            Bits(1),
            Bits(16),
            Unknown,
            Unknown,
            Unknown,
            Unknown,
            Unknown,
            Unknown,
        ]),
        // DmgVolume: active, owner and packed XYZ. Parse the row to
        // regenerate padding after widening the type mask to 23 bits.
        5 => Layout::same(vec![Bits(1), Bits(16), Bits(49)]),
        // 2.12 builds no client pool for DynamicSupplyPoint (or 0, 7, 15, 16, 22).
        6 => return Err("v212_no_client_pool"),
        0 | 9 => return Err("v212_object_schema_unverified"),
        1 | 2 | 13 => return Err("v212_vehicle_schema_changed"),
        // Its ability fields are in the v1.0 order; see the carriers above.
        10 => return Err("v212_platoon_abilities_unordered"),
        _ => return Err("v212_unknown_object_type"),
    })
}

/// The v1.0 field lists the engine writes for the vehicle family: ground
/// vehicles (1), helos (2) and defensive emplacements (13). Their 2.12 lists
/// are different (turret blocks become Turret objects), so these lists are
/// only parsed, to drop them without losing the rest of the update.
///
/// Every vehicle starts with the same 25 fields: active, owner, u16, type
/// token, faction/modifier u8, state u8, two turret owners (u16), two turret
/// blocks {yaw 11, pitch 10, inventory, primary, secondary}, damage model,
/// team u8, spawn point u16, overheat u8 and three fields the engine never
/// writes. Ground vehicles add position, rotation, brake, throttle and smoke;
/// helos add path time and flight state.
pub(super) fn v1_vehicle_codecs(v1_type: u8) -> Option<Vec<Codec>> {
    let turret = [
        Bits(11),
        Bits(10),
        Codec::TurretInventory,
        Bits(24),
        Bits(24),
    ];
    let mut codecs = vec![
        Bits(1),
        Bits(16),
        Bits(16),
        Bits(32),
        Bits(8),
        Bits(8),
        Bits(16),
        Bits(16),
    ];
    codecs.extend(turret);
    codecs.extend(turret);
    codecs.extend([
        Damage,
        Bits(8),
        Bits(16),
        Bits(8),
        Unknown,
        Unknown,
        Unknown,
    ]);
    match v1_type {
        1 => codecs.extend([Bits(49), Bits(44), Bits(1), Bits(10), Bits(1)]),
        2 => codecs.extend([Bits(8), Bits(8)]),
        13 => {}
        _ => return None,
    }
    Some(codecs)
}

/// Parses one v1.0 vehicle-family list to its end bit and discards it.
pub(super) fn skip_vehicle_list(
    codecs: &[Codec],
    src: &mut BitIn<'_>,
    cx: Cx<'_>,
) -> Result<(), &'static str> {
    while src.read(1)? == 1 {
        src.read(16)?;
        for codec in codecs {
            if src.read(1)? == 1 {
                transcode_payload(*codec, src, &mut BitOut::new(), cx)?;
            }
        }
    }
    Ok(())
}

/// The types whose fields are identical in both builds.
fn same_layout(v1_type: u8) -> bool {
    matches!(v1_type, 4 | 5 | 12 | 16..=19)
}
/// Same-layout types whose field widths the engine does not record. Their
/// lists are copied as raw bits when nothing after them needs a change.
fn copies_verbatim(v1_type: u8) -> bool {
    v1_type == 4
}

/// The 2.12 field index of a v1.0 field, for CorrectionAck items.
pub(crate) fn field_to_v212(
    v1_type: u8,
    v1_field: u8,
    squad_entries: u8,
    teams: crate::teams::TeamCount,
) -> Option<u8> {
    layout(v1_type, squad_entries, teams)
        .ok()?
        .v212_index(v1_field)
}
/// The v1.0 field index of a 2.12 field (`v212_type` is the 2.12 number).
pub(crate) fn field_to_v1(
    v212_type: u8,
    v212_field: u8,
    squad_entries: u8,
    teams: crate::teams::TeamCount,
) -> Option<u8> {
    layout(type_to_v1(v212_type)?, squad_entries, teams)
        .ok()?
        .v1_index(v212_field)
}

/// A transcoded update and what was dropped on the way.
#[derive(Debug, Default)]
pub(crate) struct Transcoded {
    pub bytes: Vec<u8>,
    pub notes: Vec<&'static str>,
    /// An update to send before `bytes`: the Turrets this update creates,
    /// with `MAG_GAMEPLAY_V212_TURRET_CREATE_FIRST` (same sequence header;
    /// the caller numbers each part).
    pub ahead: Option<Vec<u8>>,
    /// What `bytes` tells a client about seats and ground vehicles.
    pub news: Vec<News>,
}

/// v1.0 server update → 2.12. An update that cannot be transcoded still yields
/// its header (same sequence, empty mask), so the client sees no sequence gap.
/// `allowed` is a mask of 2.12 type numbers; lists of other types are dropped
/// and noted as `v212_type_filtered` (a bisecting aid, everything by default).
pub(crate) fn to_v212(v1: &[u8], squad_entries: u8, allowed: u32, map: &IndexMap) -> Transcoded {
    to_v212_with(v1, squad_entries, allowed, map, &ALL_FIELDS)
}
/// [`to_v212`] with a field filter.
pub(crate) fn to_v212_with(
    v1: &[u8],
    squad_entries: u8,
    allowed: u32,
    map: &IndexMap,
    fields: &FieldFilter,
) -> Transcoded {
    let news = std::cell::RefCell::default();
    let cx = Cx {
        direction: Direction::ToV212,
        map,
        fields,
        object: None,
        news: Some(&news),
    };
    match transcode(v1, cx, squad_entries, allowed) {
        Ok(done) => Transcoded {
            news: news.take(),
            ..done
        },
        Err(reason) => Transcoded {
            bytes: header_only(v1).unwrap_or_default(),
            notes: vec![reason],
            ..Transcoded::default()
        },
    }
}
/// The characters a v1.0 server update seats, in 2.12 numbering (for the
/// optional MountSeat messages). Empty when nothing is seated or the update
/// cannot be parsed.
pub(crate) fn seated_v212(v1: &[u8], squad_entries: u8, map: &IndexMap) -> Vec<Seat> {
    let sink = std::cell::RefCell::new(Vec::new());
    let cx = Cx {
        direction: Direction::ToV212,
        map,
        fields: &ALL_FIELDS,
        object: None,
        news: Some(&sink),
    };
    let _ = transcode(v1, cx, squad_entries, 1 << 3);
    sink.into_inner()
        .into_iter()
        .filter_map(|news| match news {
            News::Seated(seat) => Some(seat),
            _ => None,
        })
        .collect()
}
/// Splits a v1.0 server update in two at an object boundary, for a 2.12
/// encoding that outgrows the unfragmented message limit (2.12 objects are
/// wider). Both halves keep the header (sequence, timestamp); each names only
/// the types it carries, and a vehicle list moves whole. None when the update
/// has fewer than two parts to split or a list cannot be parsed.
pub(crate) fn split_v1(v1: &[u8], squad_entries: u8, map: &IndexMap) -> Option<[Vec<u8>; 2]> {
    let cx = Cx {
        direction: Direction::ToV212,
        map,
        fields: &ALL_FIELDS,
        object: None,
        news: None,
    };
    let mut src = BitIn::new(v1);
    if src.read(16).ok()? != MESSAGE {
        return None;
    }
    let header = (src.read(32).ok()?, src.read(32).ok()?, src.read(16).ok()?);
    let mask = src.read(V1_TYPE_BITS).ok()? as u32;
    let timestamp = src.read(32).ok()?;
    // (type, start bit, end bit, a whole list with its terminator)
    let mut chunks: Vec<(u8, usize, usize, bool)> = Vec::new();
    let mut empty_types = 0u32;
    for t in (0..V1_TYPE_BITS as u8).filter(|t| mask & (1 << t) != 0) {
        if let Some(codecs) = v1_vehicle_codecs(t) {
            let start = src.pos;
            skip_vehicle_list(&codecs, &mut src, cx).ok()?;
            chunks.push((t, start, src.pos, true));
            continue;
        }
        let Ok(layout) = layout(t, squad_entries, map.teams) else {
            // Another dropped type: only an empty list can be carried over.
            if src.read(1).ok()? != 0 {
                return None;
            }
            empty_types |= 1 << t;
            continue;
        };
        let mut objects = 0;
        loop {
            let start = src.pos;
            if src.read(1).ok()? == 0 {
                break;
            }
            let index = src.read(16).ok()? as u16;
            let object_cx = Cx {
                object: Some(index),
                ..cx
            };
            transcode_object(
                &layout,
                &mut src,
                &mut BitOut::new(),
                object_cx,
                u64::MAX,
                &mut Vec::new(),
            )
            .ok()?;
            chunks.push((t, start, src.pos, false));
            objects += 1;
        }
        if objects == 0 {
            empty_types |= 1 << t;
        }
    }
    if chunks.len() < 2 {
        return None;
    }
    let half = chunks.len() / 2;
    let build = |part: &[(u8, usize, usize, bool)], extra_mask: u32| -> Option<Vec<u8>> {
        let mut out = BitOut::new();
        out.write(MESSAGE, 16).ok()?;
        out.write(header.0, 32).ok()?;
        out.write(header.1, 32).ok()?;
        out.write(header.2, 16).ok()?;
        let types = part.iter().fold(extra_mask, |m, c| m | 1 << c.0);
        out.write(types.into(), V1_TYPE_BITS).ok()?;
        out.write(timestamp, 32).ok()?;
        for t in (0..V1_TYPE_BITS as u8).filter(|t| types & (1 << t) != 0) {
            let mut whole = false;
            for &(_, start, end, list) in part.iter().filter(|c| c.0 == t) {
                let mut from = BitIn::new(v1);
                from.pos = start;
                out.copy(&mut from, end - start).ok()?;
                whole |= list;
            }
            if !whole {
                out.write(0, 1).ok()?;
            }
        }
        Some(out.finish())
    };
    Some([
        build(&chunks[..half], empty_types)?,
        build(&chunks[half..], 0)?,
    ])
}

/// 2.12 client update → v1.0. Client updates confer authority, so anything
/// that cannot be transcoded exactly refuses the whole update.
pub(crate) fn to_v1(
    v212: &[u8],
    squad_entries: u8,
    map: &IndexMap,
) -> Result<Transcoded, &'static str> {
    let cx = Cx {
        direction: Direction::ToV1,
        map,
        fields: &ALL_FIELDS,
        object: None,
        news: None,
    };
    transcode(v212, cx, squad_entries, u32::MAX)
}

/// The v1.0 type mask of an ObjectUpdate.
pub(crate) fn v1_mask(v1: &[u8]) -> Option<u32> {
    let mut src = BitIn::new(v1);
    (src.read(16).ok()? == MESSAGE).then_some(())?;
    src.read(32 + 32).ok()?;
    src.read(16).ok()?;
    src.read(V1_TYPE_BITS).ok().map(|m| m as u32)
}

/// 2.12 GameState field widths (12 fields, three teams).
pub const GAME_STATE_WIDTHS: [usize; 12] = [1, 16, 8, 128, 16, 32, 32, 32, 32, 32, 32, 8];
/// The 2.12 index of the GameState flags byte.
pub const GAME_STATE_FLAGS: usize = 11;

/// GameState #0's 2.12 field values as the engine last set them, with the
/// header of the update that last carried it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameStateFields {
    pub values: [Option<u128>; 12],
    pub sequence: u32,
    pub timestamp_ms: u32,
}
impl GameStateFields {
    /// Records the GameState #0 fields a v1.0 update changes. Returns whether
    /// it carried GameState #0.
    pub fn observe(&mut self, v1: &[u8], squad_entries: u8, map: &IndexMap) -> bool {
        if v1.get(..2) != Some(&[0x00, 0x08]) {
            return false;
        }
        let done = to_v212(v1, squad_entries, 1 << 8, map);
        if done.notes.iter().any(|note| *note != "v212_type_filtered") {
            return false;
        }
        let mut src = BitIn::new(&done.bytes);
        let parsed = (|| {
            src.read(16)?;
            let sequence = src.read(32)? as u32;
            src.read(32 + 16)?;
            if src.read(V212_TYPE_BITS)? != 1 << 8 {
                return Ok(None);
            }
            let timestamp_ms = src.read(32)? as u32;
            if src.read(1)? != 1 || src.read(16)? != 0 {
                return Ok(None);
            }
            let mut values = [None; 12];
            for (value, width) in values.iter_mut().zip(GAME_STATE_WIDTHS) {
                if src.read(1)? == 1 {
                    let high = if width > 64 { src.read(width - 64)? } else { 0 };
                    let low = src.read(width.min(64))?;
                    *value = Some(u128::from(high) << 64 | u128::from(low));
                }
            }
            Ok::<_, &'static str>(Some((sequence, timestamp_ms, values)))
        })();
        let Ok(Some((sequence, timestamp_ms, values))) = parsed else {
            return false;
        };
        self.sequence = sequence;
        self.timestamp_ms = timestamp_ms;
        for (stored, value) in self.values.iter_mut().zip(values) {
            if value.is_some() {
                *stored = value;
            }
        }
        true
    }
    /// One 2.12 update with every GameState #0 field present: the recorded
    /// value, else active 1 and zero, and `flags` over index 11 when given.
    pub fn full_update(&self, flags: Option<u8>) -> Vec<u8> {
        let mut out = BitOut::new();
        let mut write = || -> Result<(), &'static str> {
            out.write(MESSAGE, 16)?;
            out.write(self.sequence.into(), 32)?;
            out.write(0, 32 + 16)?;
            out.write(1 << 8, V212_TYPE_BITS)?;
            out.write(self.timestamp_ms.into(), 32)?;
            out.write(1, 1)?;
            out.write(0, 16)?;
            for (index, width) in GAME_STATE_WIDTHS.into_iter().enumerate() {
                let value = match index {
                    GAME_STATE_FLAGS if flags.is_some() => flags.map(u128::from),
                    _ => self.values[index],
                }
                .unwrap_or(u128::from(index == 0));
                out.write(1, 1)?;
                if width > 64 {
                    out.write((value >> 64) as u64, width - 64)?;
                }
                out.write(
                    value as u64 & u64::MAX >> (64 - width.min(64)),
                    width.min(64),
                )?;
            }
            out.write(0, 1)
        };
        write().expect("a GameState update fits");
        out.finish()
    }
    /// Field values for records, as hex (absent fields `null`).
    pub fn describe(&self) -> Vec<Option<String>> {
        self.values
            .iter()
            .map(|v| v.map(|v| format!("{v:#x}")))
            .collect()
    }
}

fn header_only(v1: &[u8]) -> Result<Vec<u8>, &'static str> {
    update_start(v1, 0).map(BitOut::finish)
}
/// The start of a 2.12 update up to its object lists: the header of a v1.0
/// server update, naming the 2.12 types in `mask` instead.
pub(super) fn update_start(v1: &[u8], mask: u32) -> Result<BitOut, &'static str> {
    let mut src = BitIn::new(v1);
    if src.read(16)? != MESSAGE {
        return Err("v212_wrong_update_message");
    }
    let mut dst = BitOut::new();
    dst.write(MESSAGE, 16)?;
    dst.copy(&mut src, 32 + 32 + 16)?;
    src.read(V1_TYPE_BITS)?;
    dst.write(mask.into(), V212_TYPE_BITS)?;
    dst.copy(&mut src, 32)?;
    Ok(dst)
}

fn transcode(
    bytes: &[u8],
    cx: Cx<'_>,
    squad_entries: u8,
    allowed: u32,
) -> Result<Transcoded, &'static str> {
    let direction = cx.direction;
    let sent = |v1_type: u8| {
        direction == Direction::ToV1
            || update_type_to_v212(v1_type).is_some_and(|t| allowed & (1 << t) != 0)
    };
    let (src_bits, dst_bits) = match direction {
        Direction::ToV212 => (V1_TYPE_BITS, V212_TYPE_BITS),
        Direction::ToV1 => (V212_TYPE_BITS, V1_TYPE_BITS),
    };
    let mut src = BitIn::new(bytes);
    if src.read(16)? != MESSAGE {
        return Err("v212_wrong_update_message");
    }
    let mut head = BitOut::new();
    head.write(MESSAGE, 16)?;
    head.copy(&mut src, 32 + 32 + 16)?;
    let mask = src.read(src_bits)? as u32;
    let timestamp = src.read(32)?;
    // Source type numbers in ascending order, paired with their v1.0 numbers.
    let types: Vec<(u8, Option<u8>)> = (0..src_bits as u8)
        .filter(|bit| mask & (1 << bit) != 0)
        .map(|t| {
            (
                t,
                match direction {
                    Direction::ToV212 => Some(t),
                    Direction::ToV1 => type_to_v1(t),
                },
            )
        })
        .collect();
    let mut body = BitOut::new();
    let mut out_mask = 0u32;
    let mut notes = Vec::new();
    let mut exact_end = true;
    let mut vehicles = super::live_vehicles::Pending::default();
    for (position, &(src_type, v1_type)) in types.iter().enumerate() {
        let later = &types[position..];
        vehicles.list_starts(src_type, direction, body.bits());
        // Once only identical layouts remain, the rest is copied as raw bits.
        if direction == Direction::ToV212
            && vehicles.is_empty()
            && copies_verbatim(src_type)
            && later.iter().all(|(t, _)| same_layout(*t) && sent(*t))
        {
            for (t, _) in later {
                out_mask |= 1 << type_to_v212(*t).expect("verbatim types have 2.12 numbers");
            }
            let rest = src.remaining();
            body.copy(&mut src, rest)?;
            exact_end = false;
            break;
        }
        // Switched-on vehicle families have their own transcoding.
        if super::live_vehicles::transcode_list(
            src_type,
            &mut src,
            &mut body,
            cx,
            sent(src_type),
            &mut out_mask,
            &mut vehicles,
            &mut notes,
        )? {
            continue;
        }
        let layout = match v1_type
            .ok_or("v212_object_type_new")
            .and_then(|t| layout(t, squad_entries, cx.map.teams))
        {
            Ok(layout) => layout,
            Err(reason) => {
                // The engine's vehicle lists are parsed past, so the types
                // after them still go out.
                if direction == Direction::ToV212
                    && let Some(codecs) = v1_type.and_then(v1_vehicle_codecs)
                {
                    let start = src.pos;
                    skip_vehicle_list(&codecs, &mut src, cx)?;
                    if src.pos > start + 1 {
                        notes.push("v212_vehicle_dropped");
                    }
                    continue;
                }
                // Another dropped type is safe to skip only when its list is
                // empty or nothing follows it.
                if src.read(1)? == 0 {
                    continue;
                }
                if direction == Direction::ToV212 && position + 1 == types.len() {
                    notes.push(reason);
                    exact_end = false;
                    break;
                }
                return Err(reason);
            }
        };
        if !sent(src_type) {
            // Parsed to find where the next list starts, then discarded.
            while src.read(1)? == 1 {
                src.read(16)?;
                transcode_object(
                    &layout,
                    &mut src,
                    &mut BitOut::new(),
                    cx,
                    u64::MAX,
                    &mut notes,
                )?;
            }
            notes.push("v212_type_filtered");
            continue;
        }
        let dst_type = match direction {
            Direction::ToV212 => update_type_to_v212(src_type),
            Direction::ToV1 => v1_type,
        }
        .ok_or("v212_unknown_object_type")?;
        // A carrier's list goes out as a lower type, so it travels alone.
        if direction == Direction::ToV212
            && matches!(src_type, V212_SQUAD_ABILITIES | V212_PLATOON_ABILITIES)
            && out_mask >> dst_type != 0
        {
            return Err("v212_update_out_of_type_order");
        }
        out_mask |= 1 << dst_type;
        loop {
            let present = src.read(1)?;
            body.write(present, 1)?;
            if present == 0 {
                break;
            }
            let index = src.read(16)? as u16;
            let (out_index, v1_index) = match v1_type.and_then(update_index_kind) {
                Some(kind) => {
                    let other = cx.index(kind, index);
                    match direction {
                        Direction::ToV212 => (other, index),
                        Direction::ToV1 => (other, other),
                    }
                }
                None => (index, index),
            };
            body.write(out_index.into(), 16)?;
            let fields = cx.fields.allowed(dst_type);
            let object_cx = Cx {
                object: Some(v1_index),
                ..cx
            };
            if direction == Direction::ToV212 && v1_type == Some(12) {
                transcode_objective(&layout, &mut src, &mut body, object_cx, fields, &mut notes)?;
            } else {
                transcode_object(&layout, &mut src, &mut body, object_cx, fields, &mut notes)?;
            }
        }
    }
    if exact_end {
        let rest = src.remaining();
        if rest >= 8 || src.read(rest)? != 0 {
            return Err("v212_trailing_update_bits");
        }
    }
    let ahead = match vehicles.take_created_turrets(cx, &mut notes)? {
        Some(list) => {
            let mut again = BitIn::new(bytes);
            again.read(16)?;
            let mut ahead = BitOut::new();
            ahead.write(MESSAGE, 16)?;
            ahead.copy(&mut again, 32 + 32 + 16)?;
            ahead.write(1 << super::live_vehicles::TURRET, dst_bits)?;
            ahead.write(timestamp, 32)?;
            ahead.append(&list)?;
            Some(ahead.finish())
        }
        None => None,
    };
    let body = vehicles.finish(body, cx, &mut out_mask, &mut notes)?;
    head.write(out_mask.into(), dst_bits)?;
    head.write(timestamp, 32)?;
    head.append(&body)?;
    notes.sort_unstable();
    notes.dedup();
    Ok(Transcoded {
        bytes: head.finish(),
        notes,
        ahead,
        news: Vec::new(),
    })
}

/// An objective (v1.0 type 12, 2.12 type 13; same field list in both
/// builds), with any configured field overrides applied.
fn transcode_objective(
    layout: &Layout,
    src: &mut BitIn<'_>,
    dst: &mut BitOut,
    cx: Cx<'_>,
    allowed_fields: u64,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    let index = cx.object.unwrap_or(u16::MAX);
    if cx.map.objective_field_count == 0
        || !cx.map.objective_fields[..cx.map.objective_field_count]
            .iter()
            .any(|&(i, ..)| i == index)
    {
        return transcode_object(layout, src, dst, cx, allowed_fields, notes);
    }
    for (field, codec) in layout.v1.iter().enumerate() {
        let present = src.read(1)? == 1;
        let mut payload = BitOut::new();
        if present {
            transcode_payload(*codec, src, &mut payload, cx)?;
        }
        match (cx.map.objective_field_override(index, field), codec) {
            (Some(value), Codec::Bits(width)) => {
                dst.write(1, 1)?;
                dst.write(u64::from(value), usize::from(*width))?;
                notes.push("v212_objective_field_overridden");
            }
            _ if present => {
                dst.write(1, 1)?;
                dst.append(&payload)?;
            }
            _ => dst.write(0, 1)?,
        }
    }
    Ok(())
}

fn transcode_object(
    layout: &Layout,
    src: &mut BitIn<'_>,
    dst: &mut BitOut,
    cx: Cx<'_>,
    allowed_fields: u64,
    notes: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    let direction = cx.direction;
    let mut payloads: Vec<Option<BitOut>> = (0..layout.v1.len()).map(|_| None).collect();
    match direction {
        Direction::ToV212 => {
            for (index, codec) in layout.v1.iter().enumerate() {
                if src.read(1)? == 1 {
                    let mut payload = BitOut::new();
                    transcode_payload(*codec, src, &mut payload, cx)?;
                    payloads[index] = Some(payload);
                }
            }
            for (position, slot) in layout.v212.iter().enumerate() {
                let allowed = position >= 64 || allowed_fields & (1 << position) != 0;
                match slot {
                    Slot::V1(index) => match payloads[usize::from(*index)].take() {
                        Some(payload) if allowed => {
                            dst.write(1, 1)?;
                            dst.append(&payload)?;
                        }
                        Some(_) => {
                            notes.push("v212_field_filtered");
                            dst.write(0, 1)?;
                        }
                        None => dst.write(0, 1)?,
                    },
                    Slot::New(_) => dst.write(0, 1)?,
                }
            }
            if payloads.iter().any(Option::is_some) {
                notes.push("v212_field_without_212_slot");
            }
        }
        Direction::ToV1 => {
            for slot in &layout.v212 {
                if src.read(1)? == 0 {
                    continue;
                }
                match slot {
                    Slot::V1(index) => {
                        let mut payload = BitOut::new();
                        let codec = layout.v1[usize::from(*index)];
                        transcode_payload(codec, src, &mut payload, cx)?;
                        payloads[usize::from(*index)] = Some(payload);
                    }
                    Slot::New(codec) => {
                        // A 2.12-only field has no v1.0 meaning: skip its payload.
                        transcode_payload(*codec, src, &mut BitOut::new(), cx)?;
                        notes.push("v212_new_field_stripped");
                    }
                }
            }
            for payload in payloads {
                match payload {
                    Some(payload) => {
                        dst.write(1, 1)?;
                        dst.append(&payload)?;
                    }
                    None => dst.write(0, 1)?,
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "live_objects_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "live_vehicles_tests.rs"]
mod vehicle_tests;
