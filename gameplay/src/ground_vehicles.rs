//! Retail type1 ground-vehicle creation from explicit external bindings.
use crate::hospital_turret_wire::{Fields, InventoryDefinition};
use crate::replication::{
    BitReader, BitWriter, CharacterPosition, ObjectUpdate, UpdateHeader, VehicleDamage,
};
use crate::retail_build::SERVER_RULE;
use crate::wire_profile::WireProfile;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

#[path = "acquisition_arrival_static.rs"]
pub mod arrival_static;

#[cfg(test)]
#[path = "ground_turret_wire_tests.rs"]
mod gunner_wire_tests;

pub(crate) const SERVER_OWNER: u16 = 0x105;
const VEHICLE_FIELDS: usize = 25;
const GROUND_FIELDS: usize = 30;

/// Sparse dynamics from a retail type1 owner report. Rotation components are
/// decoded at their wire precision. The authority layer must validate and
/// normalize a rotation before applying it to the simulation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnerDynamics {
    pub index: u16,
    pub position: Option<CharacterPosition>,
    pub rotation_xyzw: Option<[f32; 4]>,
    pub brake: Option<bool>,
    pub throttle: Option<f32>,
    pub smoke_screen: Option<bool>,
}

impl OwnerDynamics {
    pub(crate) fn has_changes(self) -> bool {
        self.position.is_some()
            || self.rotation_xyzw.is_some()
            || self.brake.is_some()
            || self.throttle.is_some()
            || self.smoke_screen.is_some()
    }

    pub(crate) fn encode_relay(
        self,
        profile: crate::wire_profile::WireProfile,
        timestamp_ms: u32,
    ) -> Result<Vec<u8>, &'static str> {
        let mut bits = BitWriter::with_profile(profile);
        UpdateHeader {
            sequence: 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 1 << 1,
            timestamp_ms,
        }
        .encode(&mut bits)?;
        bits.write(1, 1)?;
        bits.write(self.index.into(), 16)?;
        bits.write(0, 25)?;
        bits.write(u32::from(self.position.is_some()), 1)?;
        if let Some(position) = self.position {
            position.encode(&mut bits)?;
        }
        bits.write(u32::from(self.rotation_xyzw.is_some()), 1)?;
        if let Some(quaternion) = self.rotation_xyzw {
            for value in quaternion {
                write_signed_fixed(&mut bits, value, 10)?;
            }
        }
        write_optional_bool(&mut bits, self.brake)?;
        bits.write(u32::from(self.throttle.is_some()), 1)?;
        if let Some(throttle) = self.throttle {
            write_signed_fixed(&mut bits, throttle, 9)?;
        }
        write_optional_bool(&mut bits, self.smoke_screen)?;
        bits.write(0, 1)?;
        Ok(bits.finish())
    }

    /// Decode a standalone type1 report for offline qualification.
    pub fn decode(
        update: &ObjectUpdate<'_>,
        profile: crate::wire_profile::WireProfile,
    ) -> Result<Vec<Self>, &'static str> {
        update.validate_profile(profile)?;
        if update.header.object_type_mask != 1 << 1 {
            return Err("expected_ground_vehicle_owner_list");
        }
        let mut bits = BitReader::with_profile(update.wire, profile);
        bits.position = profile.header_bits();
        let reports = Self::decode_list(&mut bits)?;
        let remaining = update.wire.len() * 8 - bits.position;
        if remaining >= 8 || bits.read(remaining)? != 0 {
            return Err("trailing_client_update_bits");
        }
        Ok(reports)
    }

    pub(crate) fn decode_list(bits: &mut BitReader<'_>) -> Result<Vec<Self>, &'static str> {
        Ok(decode_owner_list(bits, false, false)?
            .into_iter()
            .map(|report| report.dynamics)
            .collect())
    }

    fn read_fields(index: u16, bits: &mut BitReader<'_>) -> Result<Self, &'static str> {
        let mut report = Self {
            index,
            ..Self::default()
        };
        if bits.read(1)? != 0 {
            let x = bits.read(16)? as f32 / 32.;
            let y = read_signed_fixed(bits, 16, 32.)?;
            let z = bits.read(16)? as f32 / 32.;
            report.position = Some(CharacterPosition { x, y, z });
        }
        if bits.read(1)? != 0 {
            let mut rotation = [0.; 4];
            for value in &mut rotation {
                *value = read_signed_fixed(bits, 10, 256.)?;
            }
            report.rotation_xyzw = Some(rotation);
        }
        if bits.read(1)? != 0 {
            report.brake = Some(bits.read(1)? != 0);
        }
        if bits.read(1)? != 0 {
            report.throttle = Some(read_signed_fixed(bits, 9, 256.)?);
        }
        if bits.read(1)? != 0 {
            report.smoke_screen = Some(bits.read(1)? != 0);
        }
        Ok(report)
    }
}

/// The relayed driver's update `wire` without where `vehicle` is and how it is
/// turned; `None` if it says neither.
pub(crate) fn without_pose(wire: &[u8], vehicle: u16, profile: WireProfile) -> Option<Vec<u8>> {
    let update = ObjectUpdate::decode_with_profile(wire, profile).ok()?;
    let [row] = OwnerDynamics::decode(&update, profile).ok()?[..] else {
        return None;
    };
    if row.index != vehicle || row.position.is_none() && row.rotation_xyzw.is_none() {
        return None;
    }
    let rest = OwnerDynamics {
        position: None,
        rotation_xyzw: None,
        ..row
    };
    let UpdateHeader {
        sequence,
        timestamp_ms,
        ..
    } = update.header;
    let rest = rest.encode_relay(profile, timestamp_ms).ok()?;
    crate::replication::multiplayer::for_recipient_with_profile(&rest, sequence, profile).ok()
}

/// One Ground object and its independent driver and turret components.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OwnerUpdate {
    pub dynamics: OwnerDynamics,
    pub turret: Fields,
}

pub(crate) fn decode_owner_updates(
    bits: &mut BitReader<'_>,
) -> Result<Vec<OwnerUpdate>, &'static str> {
    decode_owner_list(bits, true, false)
}

pub(crate) fn decode_owner_list(
    bits: &mut BitReader<'_>,
    allow_turret: bool,
    ports: bool,
) -> Result<Vec<OwnerUpdate>, &'static str> {
    if bits.profile.application_id() != 20231 {
        return Err("unsupported_client_object_type");
    }
    let mut reports = Vec::new();
    let mut seen = 0;
    while bits.read(1)? != 0 {
        let index = bits.read(16)? as u16;
        if index >= 32 && !ports {
            return Err("ground_vehicle_owner_index_out_of_range");
        }
        claim_owner_index(index, &mut seen)?;
        let mut turret = Fields::default();
        if allow_turret {
            for field in 0..VEHICLE_FIELDS {
                if bits.read(1)? != 0 && !turret.read_present(field, bits)? {
                    return Err("unsupported_client_ground_vehicle_field");
                }
            }
        } else if bits.read(VEHICLE_FIELDS)? != 0 {
            return Err("unsupported_client_ground_vehicle_field");
        }
        let dynamics = OwnerDynamics::read_fields(index, bits)?;
        if index >= 32 && dynamics.has_changes() {
            return Err("unsupported_client_ground_vehicle_field");
        }
        reports.push(OwnerUpdate { dynamics, turret });
    }
    Ok(reports)
}

fn claim_owner_index(index: u16, seen: &mut u128) -> Result<(), &'static str> {
    let id = 1u128
        .checked_shl(index.into())
        .ok_or("ground_vehicle_owner_index_out_of_range")?;
    if *seen & id != 0 {
        return Err("duplicate_ground_vehicle_owner_update");
    }
    *seen |= id;
    Ok(())
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TurretUpdate {
    pub index: u16,
    pub driver_owner: Option<u16>,
    pub turret_owner: Option<u16>,
    pub definition: Option<InventoryDefinition>,
    pub fields: Fields,
}

impl TurretUpdate {
    /// Write one Ground row. The containing update terminates its family list.
    pub(crate) fn write_row(self, bits: &mut BitWriter) -> Result<(), &'static str> {
        if bits.profile.application_id() != 20231 {
            return Err("unsupported_ground_turret_wire_profile");
        }
        // Private port rows cannot carry vehicle ownership, even during a
        // direct change between the wheel and a port.
        if self.index >= 32 && (self.driver_owner.is_some() || self.index % 32 >= 16) {
            return Err("ground_vehicle_owner_index_out_of_range");
        }
        claim_owner_index(self.index, &mut 0)?;
        bits.write(1, 1)?;
        bits.write(self.index.into(), 16)?;
        for field in 0..GROUND_FIELDS {
            if !self.write_field(field, bits)? {
                bits.write(0, 1)?;
            }
        }
        Ok(())
    }

    /// Write only a turret or owner field when assembling a complete Ground row.
    pub(crate) fn write_field(
        self,
        field: usize,
        bits: &mut BitWriter,
    ) -> Result<bool, &'static str> {
        let owner = match field {
            1 => self.driver_owner,
            6 => self.turret_owner,
            _ => return self.fields.write_field(field, self.definition, bits),
        };
        bits.write(u32::from(owner.is_some()), 1)?;
        if let Some(owner) = owner {
            bits.write(owner.into(), 16)?;
        }
        Ok(true)
    }

    /// At most 32 complete sparse rows fit into one retail replication packet.
    pub(crate) fn encode_rows(
        sequence: u32,
        timestamp_ms: u32,
        rows: &[Self],
        profile: WireProfile,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        Self::encode_gun_rows(sequence, timestamp_ms, rows, profile, 0)
    }

    pub(crate) fn encode_gun_rows(
        sequence: u32,
        timestamp_ms: u32,
        rows: &[Self],
        profile: WireProfile,
        port_mask: u16,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        if profile.application_id() != 20231 {
            return Err("unsupported_ground_turret_wire_profile");
        }
        if sequence == 0 {
            return Err("invalid_ground_turret_sequence");
        }
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let mut bits = BitWriter::with_profile(profile);
        UpdateHeader {
            sequence,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 1 << 1,
            timestamp_ms,
        }
        .encode(&mut bits)?;
        let mut seen = 0;
        for row in rows {
            if row.index >= 32
                && (rows.len() != 1 || u32::from(port_mask) & (1 << (row.index % 32)) == 0)
            {
                return Err("ground_vehicle_owner_index_out_of_range");
            }
            claim_owner_index(row.index, &mut seen)?;
            row.write_row(&mut bits)?;
        }
        bits.write(0, 1)?;
        Ok(vec![bits.finish()])
    }
}

pub(crate) fn write_owner_field(
    bits: &mut BitWriter,
    index: u16,
    owner: u16,
) -> Result<(), &'static str> {
    bits.write(1, 1)?;
    bits.write(index.into(), 16)?;
    bits.write(1, 2)?; // Active field absent, owner field present.
    bits.write(owner.into(), 16)?;
    bits.write(0, 29) // Remaining 28 fields and end of type1 list.
}

pub(crate) fn encode_owner_field(
    profile: crate::wire_profile::WireProfile,
    timestamp_ms: u32,
    index: u16,
    owner: u16,
) -> Result<Vec<u8>, &'static str> {
    let mut bits = BitWriter::with_profile(profile);
    UpdateHeader {
        sequence: 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 1,
        timestamp_ms,
    }
    .encode(&mut bits)?;
    write_owner_field(&mut bits, index, owner)?;
    Ok(bits.finish())
}

fn write_signed_fixed(
    bits: &mut BitWriter,
    value: f32,
    magnitude_bits: usize,
) -> Result<(), &'static str> {
    bits.write(u32::from(value.is_sign_negative()), 1)?;
    bits.write((value.abs() * 256.) as u32, magnitude_bits)
}

fn write_optional_bool(bits: &mut BitWriter, value: Option<bool>) -> Result<(), &'static str> {
    bits.write(u32::from(value.is_some()), 1)?;
    if let Some(value) = value {
        bits.write(u32::from(value), 1)?;
    }
    Ok(())
}

fn read_signed_fixed(
    bits: &mut BitReader<'_>,
    magnitude_bits: usize,
    scale: f32,
) -> Result<f32, &'static str> {
    let negative = bits.read(1)? != 0;
    let magnitude = bits.read(magnitude_bits)? as f32 / scale;
    Ok(if negative { -magnitude } else { magnitude })
}

/// A source-qualified world transform and two distinct native pool identities.
/// No authored row ordinal is implicitly converted to either index.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Creation {
    pub index: u16,
    pub spawn_point_index: u16,
    pub spawn_point_token: u32,
    pub vehicle_type_token: u32,
    pub faction: u8,
    pub team: u8,
    pub modifier: u8,
    pub position: CharacterPosition,
    /// Native shared Object::Rotation order is X,Y,Z,W.
    pub rotation: [f32; 4],
    pub health_quarter_points: u16,
    /// State0 is an explicitly qualified hidden dynamic creation; state2 is the
    /// existing operational static foundation. This is not a respawn timer.
    #[serde(default = "operational_state")]
    pub initial_state: u8,
    #[serde(default)]
    pub passenger_seats: Vec<u8>,
    #[serde(default)]
    pub maximum_occupancy: Option<u8>,
    #[serde(default)]
    pub maximum_mount_distance_m: Option<f32>,
    #[serde(default)]
    pub maximum_mount_position_age_ms: Option<u64>,
    #[serde(default)]
    pub passenger_exit_candidates: Vec<crate::vehicle_exit::ExitCandidate>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    spawn_catalog_sha256: String,
    native_elf_sha256: String,
    native_binding_sha256: String,
    vehicle_properties_sha256: String,
    #[serde(default)]
    creation_scope: Option<String>,
    /// 2.12 producers may name their source set; it must then be 2.12's.
    #[serde(default)]
    source_set: Option<String>,
    /// How the vehicle indices were chosen. Absent: the v1.0 native
    /// allocation, whose first four Acquisition indices are the APCs.
    /// [`SERVER_RULE`]: our server's own numbering (every 2.12 catalog).
    #[serde(default)]
    index_basis: Option<String>,
}
fn operational_state() -> u8 {
    2
}

const V212_SOURCE_SET: &str = "retail-v2.12";

/// Interdiction's creation scope: every vehicle is one side's APC insertion
/// (spawn type 3), and both sides have some. Only 2.12 has the mode.
const INSERTION_SCOPE: &str = "native_interdiction_vehicle_source_points";

/// The population and seat shapes a catalog's build fixes.
///
/// v1.0 shapes are engine facts proven for that build: sixteen Domination
/// vehicles in native first-free load order (eight APCs), four APC and four
/// Escort crews in Acquisition, and APC passenger seats 2..=9 behind the
/// driver (0) and turret (1) with capacity 8. A 2.12 catalog takes its counts
/// from its own sources instead (`None` below), and its APC seats
/// from the 2.12 authored properties (stryker, mrav and btr_80 alike, see
/// `project-retail-v212-ground-sources.py`): seats 2..=4 are
/// optional gunports and passengers sit in 5..=15. The catalog caps occupancy
/// at 11 until the gunport rules qualify all 16 places for the seat planner.
/// A 2.12 catalog may also crew its motor-pool trucks (all or none): driver 0,
/// roof gun 1, passengers 2..=9 and four occupants in all, as fennek_hmg,
/// panhard_vbr_hmg and m1114_hmmwv_hmg author it.
#[derive(Clone, Copy, Debug)]
struct Shape {
    domination: Option<DominationPopulation>,
    /// [APC crews, Escort crews].
    acquisition_crew: Option<[usize; 2]>,
    apc_passenger_seats: (u8, u8),
    /// Seats the client offers as gunports, even without gunport rules.
    apc_gunports: Option<(u8, u8)>,
    apc_maximum_occupancy: u8,
    /// First and last passenger seat and capacity of a crewed motor-pool truck.
    truck_crew: Option<(u8, u8, u8)>,
}

#[derive(Clone, Copy, Debug)]
struct DominationPopulation {
    vehicles: usize,
    apcs: usize,
}

impl Shape {
    const V1: Self = Self {
        domination: Some(DominationPopulation {
            vehicles: 16,
            apcs: 8,
        }),
        acquisition_crew: Some([4, 4]),
        apc_passenger_seats: (2, 9),
        apc_gunports: None,
        apc_maximum_occupancy: 8,
        truck_crew: None,
    };
    const V212: Self = Self {
        domination: None,
        acquisition_crew: None,
        apc_passenger_seats: (5, 15),
        apc_gunports: Some((2, 4)),
        apc_maximum_occupancy: 11,
        truck_crew: Some((2, 9, 4)),
    };

    fn of(v212: bool) -> Self {
        if v212 { Self::V212 } else { Self::V1 }
    }

    /// The creation carries exactly this build's APC passenger layout.
    fn apc_passengers(self, vehicle: &Creation) -> bool {
        let (first, last) = self.apc_passenger_seats;
        vehicle.maximum_occupancy == Some(self.apc_maximum_occupancy)
            && vehicle.passenger_seats.iter().copied().eq(first..=last)
    }

    /// The creation carries exactly this build's truck passenger layout.
    fn truck_passengers(self, vehicle: &Creation) -> bool {
        self.truck_crew
            .is_some_and(|(first, last, maximum_occupancy)| {
                vehicle.maximum_occupancy == Some(maximum_occupancy)
                    && vehicle.passenger_seats.iter().copied().eq(first..=last)
            })
    }
}

/// Explicit player spawn pool identity to ground vehicle network identity.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PassengerSpawn {
    pub spawn_point_index: u16,
    pub spawn_point_token: u32,
    pub vehicle_index: u16,
}
/// Source-bound native vehicle source; independent of human spawn availability.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleSource {
    pub vehicle_index: u16,
    pub spawn_point_index: u16,
    pub spawn_point_token: u32,
    pub vehicle_type_token: u32,
    pub spawn_type: u8,
    pub user_class: u8,
    pub source_family: u8,
    pub authored_active: bool,
    pub team: u8,
}
/// Operator seat and movement budget for a source-qualified Ground vehicle.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DriverSeat {
    pub vehicle_index: u16,
    pub seat: u8,
    pub maximum_speed_mps: f32,
}

/// Full visibility inventory for the seats this profile admits.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeatVisibility {
    archive_sha256: String,
    registry_member_sha256: String,
    vehicles: Vec<VehicleSeatVisibility>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VehicleSeatVisibility {
    vehicle_index: u16,
    properties_member_sha256: String,
    seats: Vec<OccupantVisibility>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OccupantVisibility {
    seat: u8,
    occupant_visible: bool,
}

/// Explicit qualified external bindings. No default vehicles or native IDs.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(skip)]
    raw_sha256: String,
    /// The catalog names the 2.12 engine: its shapes are the 2.12 ones
    /// ([`Shape`]), never the v1.0 constants.
    #[serde(skip)]
    v212: bool,
    #[serde(skip)]
    turret_policies: std::collections::BTreeMap<u16, crate::ground_turrets::Policy>,
    format: String,
    schema_version: u32,
    source: Source,
    vehicles: Vec<Creation>,
    #[serde(default)]
    passenger_spawns: Vec<PassengerSpawn>,
    #[serde(default)]
    vehicle_sources: Vec<VehicleSource>,
    #[serde(default)]
    driver_seats: Vec<DriverSeat>,
    #[serde(default)]
    seat_visibility: Option<SeatVisibility>,
}
impl Catalog {
    pub fn load(
        path: impl AsRef<Path>,
        spawns: &crate::spawn_catalog::SpawnCatalog,
    ) -> io::Result<Self> {
        let mut text = String::new();
        fs::File::open(path)?
            .take(1_048_577)
            .read_to_string(&mut text)?;
        Self::from_json(&text, spawns)
    }
    pub fn from_json(text: &str, spawns: &crate::spawn_catalog::SpawnCatalog) -> io::Result<Self> {
        if text.len() > 1_048_576 {
            return Err(io::Error::other("ground_vehicle_catalog_too_large"));
        }
        let mut value: Self = serde_json::from_str(text).map_err(io::Error::other)?;
        value.v212 = crate::retail_build::by_engine(&value.source.native_elf_sha256)
            .is_some_and(crate::retail_build::Build::is_v212);
        value.validate_for(spawns).map_err(io::Error::other)?;
        use sha2::Digest;
        value.raw_sha256 = format!("{:x}", sha2::Sha256::digest(text.as_bytes()));
        value.vehicles.sort_by_key(|v| v.index);
        Ok(value)
    }
    /// Interdiction's two-sided APC insertions ([`INSERTION_SCOPE`]).
    pub(crate) fn has_interdiction_insertions(&self) -> bool {
        self.source.creation_scope.as_deref() == Some(INSERTION_SCOPE)
    }

    pub(crate) fn has_turrets(&self) -> bool {
        !self.turret_policies.is_empty()
    }

    pub(crate) fn turret_policy(&self, index: u16) -> Option<crate::ground_turrets::Policy> {
        self.turret_policies.get(&index).copied()
    }

    pub(crate) fn seat_gun(&self, index: u16, seat: u32) -> Option<crate::ground_turrets::Policy> {
        self.turret_policy(crate::ground_turrets::gun_key(index, seat)?)
    }

    pub fn gunport_mask(&self) -> u16 {
        self.turret_policies
            .range(32..48)
            .fold(0, |mask, (&key, _)| mask | (1 << (key - 32)))
    }

    pub(crate) fn set_turret_policies(
        &mut self,
        policies: std::collections::BTreeMap<u16, crate::ground_turrets::Policy>,
    ) {
        self.turret_policies = policies;
    }

    pub fn has_acquisition_apc_crew(&self) -> bool {
        self.schema_version == 2
    }

    fn truck_crews(&self) -> usize {
        self.driver_seats
            .iter()
            .filter(|driver| {
                self.vehicle_source(driver.vehicle_index)
                    .is_some_and(|source| source.spawn_type == 7)
            })
            .count()
    }

    /// The motor-pool trucks have seats. False of every v1.0 catalog and of
    /// 2.12 catalogs projected without truck crews.
    pub(crate) fn has_truck_crews(&self) -> bool {
        self.truck_crews() > 0
    }

    /// Crewed trucks need the rules of their roof guns.
    pub(crate) fn validate_truck_turrets(&self) -> Result<(), &'static str> {
        if self.has_truck_crews()
            && self.vehicles.iter().any(|vehicle| {
                self.source_spawn_type(vehicle) == Some(7)
                    && self.turret_policy(vehicle.index).is_none()
            })
        {
            return Err("ground_truck_turret_source_required");
        }
        Ok(())
    }

    pub(crate) fn validate_acquisition_apc_turrets(&self) -> Result<(), &'static str> {
        if self.has_acquisition_apc_crew()
            && self.vehicles.iter().any(|vehicle| {
                self.source_spawn_type(vehicle) == Some(3)
                    && self.turret_policy(vehicle.index).is_none()
            })
        {
            return Err("acquisition_apc_turret_source_required");
        }
        Ok(())
    }

    pub(crate) fn raw_sha256(&self) -> &str {
        &self.raw_sha256
    }

    pub(crate) fn native_elf_sha256(&self) -> &str {
        &self.source.native_elf_sha256
    }

    pub(crate) fn validate_for(
        &self,
        spawns: &crate::spawn_catalog::SpawnCatalog,
    ) -> Result<(), &'static str> {
        if self.format != "mag_ground_vehicles"
            || !matches!(self.schema_version, 1 | 2)
            || self.vehicles.is_empty()
            || self.vehicles.len() > 32
        {
            return Err("invalid_ground_vehicle_catalog");
        }
        if !spawns.map_pool().runtime_indices_verified {
            return Err("ground_vehicles_require_verified_spawn_pool");
        }
        for hash in [
            &self.source.spawn_catalog_sha256,
            &self.source.native_elf_sha256,
            &self.source.native_binding_sha256,
            &self.source.vehicle_properties_sha256,
        ] {
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("invalid_ground_vehicle_provenance");
            }
        }
        if spawns.source_sha256() != Some(self.source.spawn_catalog_sha256.as_str()) {
            return Err("ground_vehicle_spawn_catalog_mismatch");
        }
        let shape = Shape::of(self.v212);
        if self
            .source
            .source_set
            .as_deref()
            .is_some_and(|set| !self.v212 || set != V212_SOURCE_SET)
            || self
                .source
                .index_basis
                .as_deref()
                .is_some_and(|basis| basis != SERVER_RULE)
        {
            return Err("invalid_ground_vehicle_provenance");
        }
        if self.v212 && !self.server_numbered() {
            return Err("ground_vehicles_require_v212_server_numbering");
        }
        if self.v212 {
            self.validate_v212_spawn_basis(spawns)?;
        }
        let policy = spawns.match_profile();
        let domination = policy.game_type == 2;
        let scope = self.source.creation_scope.as_deref();
        let domination_scope = scope == Some("native_domination_vehicle_source_points");
        let interdiction = policy.game_type == crate::teams::INTERDICTION_GAME_TYPE;
        if domination != domination_scope
            || interdiction != self.has_interdiction_insertions()
            || (!domination && !interdiction && policy.game_type != 1)
        {
            return Err("ground_vehicles_require_matching_profile_scope");
        }
        let acquisition_apc_crew = self.has_acquisition_apc_crew();
        let crew_roles = |role: u8| {
            self.vehicle_sources
                .iter()
                .filter(|source| source.spawn_type == role)
                .count()
        };
        // v1.0 trucks have no crew; their driver seats fail the driver policy.
        let trucks = shape.truck_crew.map_or(0, |_| self.truck_crews());
        if trucks > 0
            && (!(domination || acquisition_apc_crew)
                || trucks != crew_roles(7)
                || self.seat_visibility.is_none())
        {
            return Err("invalid_ground_truck_crews");
        }
        if acquisition_apc_crew
            && (policy.game_type != 1
                || scope != Some("native_vehicle_source_points")
                || self.driver_seats.len()
                    != trucks
                        + shape
                            .acquisition_crew
                            .map_or(crew_roles(3) + crew_roles(9), |[apcs, escorts]| {
                                apcs + escorts
                            })
                || self.seat_visibility.is_none())
        {
            return Err("invalid_acquisition_apc_crew_scope");
        }
        if interdiction {
            let apcs = crew_roles(3);
            if !self.v212
                || self.schema_version != 1
                || self.vehicles.len() != apcs
                || self.vehicle_sources.len() != apcs
                || self.passenger_spawns.len() != apcs
                || !matches!(self.driver_seats.len(), n if n == 0 || n == apcs)
                || (0..2).any(|team| self.vehicles.iter().all(|vehicle| vehicle.team != team))
            {
                return Err("incomplete_interdiction_ground_vehicle_population");
            }
        }
        let domination_drivers = domination && !self.driver_seats.is_empty();
        if domination
            && !match shape.domination {
                Some(population) => {
                    self.vehicles.len() == population.vehicles
                        && self.vehicle_sources.len() == population.vehicles
                        && self.passenger_spawns.len() == population.apcs
                        && (!domination_drivers || self.driver_seats.len() == population.apcs)
                }
                // 2.12: the server-numbered source names every vehicle once;
                // each APC source is a passenger spawn and, when driven, a
                // driver seat. Crewed trucks have driver seats beside them.
                None => {
                    let apcs = crew_roles(3);
                    apcs > 0
                        && self.vehicles.len() == self.vehicle_sources.len()
                        && self.passenger_spawns.len() == apcs
                        && (!domination_drivers || self.driver_seats.len() == apcs + trucks)
                }
            }
        {
            return Err("incomplete_domination_ground_vehicle_population");
        }
        if scope.is_some_and(|v| {
            !matches!(
                v,
                "native_requested_free_slot_hidden_state0"
                    | "native_vehicle_source_points"
                    | "native_domination_vehicle_source_points"
                    | INSERTION_SCOPE
            )
        }) {
            return Err("invalid_ground_vehicle_creation_scope");
        }
        let mut source_points = std::collections::BTreeMap::new();
        if !self.vehicle_sources.is_empty()
            && !matches!(
                scope,
                Some(
                    "native_vehicle_source_points"
                        | "native_domination_vehicle_source_points"
                        | INSERTION_SCOPE
                )
            )
        {
            return Err("vehicle_source_qualification_required");
        }
        for source in &self.vehicle_sources {
            let vehicle = self
                .vehicle(source.vehicle_index)
                .ok_or("unknown_vehicle_source_identity")?;
            let source_kind_valid = if interdiction {
                source.authored_active
                    && (source.spawn_type, source.user_class) == (3, 0)
                    && self.has_passenger_spawn_binding(vehicle)
                    && spawns.point(source.spawn_point_index).is_some_and(|point| {
                        point.active
                            && matches!(
                                point.kind,
                                crate::spawn_catalog::SpawnKind::VehiclePassenger
                            )
                    })
            } else if domination {
                source.authored_active
                    && match (source.spawn_type, source.user_class, source.team) {
                        (3, 0, 0) => {
                            self.has_passenger_spawn_binding(vehicle)
                                && spawns.point(source.spawn_point_index).is_some_and(|point| {
                                    point.active
                                        && matches!(
                                            point.kind,
                                            crate::spawn_catalog::SpawnKind::VehiclePassenger
                                        )
                                })
                        }
                        (7, 1, 1) => spawns.point(source.spawn_point_index).is_some_and(|point| {
                            point.active
                                && matches!(
                                    point.kind,
                                    crate::spawn_catalog::SpawnKind::Unsupported
                                )
                        }),
                        _ => false,
                    }
            } else {
                match (
                    // v1.0: the four initial APC slots; server numbering: an
                    // APC is its source row, at whatever index it holds.
                    if self.server_numbered() {
                        source.spawn_type == 3
                    } else {
                        source.vehicle_index < 4
                    },
                    source.spawn_type,
                    source.user_class,
                ) {
                    (true, 3, 0) => {
                        source.team == 0
                            && source.authored_active
                            && self.is_existing_apc_source(vehicle)
                            && spawns.point(source.spawn_point_index).is_some_and(|point| {
                                point.active
                                    && matches!(
                                        point.kind,
                                        crate::spawn_catalog::SpawnKind::VehiclePassenger
                                    )
                            })
                    }
                    (false, 7 | 9, 1) => true,
                    _ => false,
                }
            };
            if !source_kind_valid
                || source.source_family != 35
                || source.spawn_point_index != vehicle.spawn_point_index
                || source.spawn_point_token != vehicle.spawn_point_token
                || source.vehicle_type_token != vehicle.vehicle_type_token
                || source.team != vehicle.team
                || source.authored_active != (vehicle.initial_state == 2)
                || source_points.insert(source.vehicle_index, source).is_some()
            {
                return Err("invalid_native_vehicle_source");
            }
        }
        // v1.0 proves the native first-free load order: sixteen slots in
        // spawn order. Server-numbered indices follow our own rule instead.
        if domination
            && shape.domination.is_some_and(|population| {
                source_points
                    .values()
                    .filter(|source| source.spawn_type == 3)
                    .count()
                    != population.apcs
                    || (!self.server_numbered()
                        && (source_points
                            .keys()
                            .copied()
                            .ne(0..population.vehicles as u16)
                            || source_points
                                .values()
                                .zip(source_points.values().skip(1))
                                .any(|(before, after)| {
                                    before.spawn_point_index >= after.spawn_point_index
                                })))
            })
        {
            return Err("invalid_domination_ground_vehicle_load_order");
        }
        let mut drivers = BTreeSet::new();
        let driver_spawn_type = if domination || interdiction { 3 } else { 9 };
        for driver in &self.driver_seats {
            let vehicle = self
                .vehicle(driver.vehicle_index)
                .ok_or("unknown_ground_driver_vehicle")?;
            if !drivers.insert(driver.vehicle_index)
                || driver.seat >= 16
                || ((domination || interdiction || acquisition_apc_crew) && driver.seat != 0)
                || !driver.maximum_speed_mps.is_finite()
                || driver.maximum_speed_mps <= 0.
                || vehicle.passenger_seats.contains(&driver.seat)
                || vehicle.maximum_mount_distance_m.is_none()
                || vehicle.maximum_mount_position_age_ms.is_none()
                || vehicle.exit_policy().is_none()
                || source_points.get(&driver.vehicle_index).is_none_or(|s| {
                    s.spawn_type != driver_spawn_type
                        && !(acquisition_apc_crew && s.spawn_type == 3)
                        && !(trucks > 0 && s.spawn_type == 7)
                })
            {
                return Err("invalid_ground_driver_policy");
            }
        }
        if acquisition_apc_crew {
            for (role, expected) in [3, 9].into_iter().zip(
                shape
                    .acquisition_crew
                    .unwrap_or([crew_roles(3), crew_roles(9)]),
            ) {
                if expected == 0
                    || source_points
                        .values()
                        .filter(|source| source.spawn_type == role)
                        .count()
                        != expected
                    || drivers
                        .iter()
                        .filter(|index| source_points[*index].spawn_type == role)
                        .count()
                        != expected
                {
                    return Err("invalid_acquisition_apc_crew_roster");
                }
            }
            for index in &drivers {
                let source = source_points[index];
                if source.spawn_type == 3 {
                    let vehicle = self
                        .vehicle(*index)
                        .ok_or("unknown_ground_driver_vehicle")?;
                    if !source.authored_active
                        || source.team != 0
                        || !shape.apc_passengers(vehicle)
                        || self.seat_occupant_visible(*index, 0) != Some(false)
                        || !self.passenger_spawns.iter().any(|spawn| {
                            (
                                spawn.vehicle_index,
                                spawn.spawn_point_index,
                                spawn.spawn_point_token,
                            ) == (*index, source.spawn_point_index, source.spawn_point_token)
                        })
                    {
                        return Err("invalid_acquisition_apc_crew_seats");
                    }
                }
            }
        }
        let mut ids = BTreeSet::new();
        let mut points = BTreeSet::new();
        for v in &self.vehicles {
            v.validate_with(drivers.contains(&v.index), self.is_apc_slot(v))?;
            let point = spawns
                .point(v.spawn_point_index)
                .ok_or("unknown_ground_vehicle_spawn")?;
            let faction = if v.team == 0 {
                policy.attacking_faction
            } else {
                policy.defending_faction
            };
            let source = source_points.get(&v.index);
            if interdiction && !shape.apc_passengers(v) {
                return Err("invalid_interdiction_apc_seats");
            }
            let truck = source.is_some_and(|source| source.spawn_type == 7);
            let crewed_truck = truck && trucks > 0;
            if crewed_truck && !shape.truck_passengers(v) {
                return Err("invalid_ground_truck_seats");
            }
            if domination_drivers && !crewed_truck {
                let invalid_seats = if drivers.contains(&v.index) {
                    !shape.apc_passengers(v)
                } else {
                    !v.passenger_seats.is_empty()
                };
                if invalid_seats {
                    return Err("invalid_domination_ground_driver_passenger_policy");
                }
            }
            if truck && !crewed_truck && !v.passenger_seats.is_empty() {
                return Err("ground_truck_passengers_need_crews");
            }
            if self.source.creation_scope.as_deref() == Some("native_vehicle_source_points")
                && !self.is_apc_slot(v)
                && source.is_none()
            {
                return Err("missing_native_vehicle_source");
            }
            let source_active = source.map_or(point.active, |s| s.authored_active);
            if !ids.insert(v.index)
                || !points.insert(v.spawn_point_index)
                || point.token != v.spawn_point_token
                || (source_active != (v.initial_state == 2))
                || v.faction != faction
            {
                return Err("invalid_ground_vehicle_spawn_binding");
            }
        }
        if self.vehicles.iter().any(|v| v.initial_state == 0)
            && !matches!(
                self.source.creation_scope.as_deref(),
                Some("native_requested_free_slot_hidden_state0" | "native_vehicle_source_points")
            )
        {
            return Err("hidden_vehicle_requires_creation_qualification");
        }
        let mut passengers = BTreeSet::new();
        for binding in &self.passenger_spawns {
            let point = spawns
                .point(binding.spawn_point_index)
                .ok_or("unknown_passenger_spawn")?;
            if !passengers.insert(binding.spawn_point_index)
                || point.token != binding.spawn_point_token
                || !point.active
                || !matches!(
                    point.kind,
                    crate::spawn_catalog::SpawnKind::VehiclePassenger
                )
                || !self.vehicle(binding.vehicle_index).is_some_and(|v| {
                    !v.passenger_seats.is_empty()
                        && v.maximum_occupancy.is_some()
                        && v.exit_policy().is_some()
                })
            {
                return Err("invalid_passenger_spawn_binding");
            }
        }
        // Every advertised APC insertion point must resolve to a configured creation.
        for index in 0..128 {
            if spawns.point(index).is_some_and(|point| {
                point.active
                    && matches!(
                        point.kind,
                        crate::spawn_catalog::SpawnKind::VehiclePassenger
                    )
            }) && self.passenger_vehicle(index).is_none()
            {
                return Err("missing_passenger_spawn_binding");
            }
        }
        if let Some(visibility) = &self.seat_visibility {
            self.validate_seat_visibility(visibility)?;
        }
        Ok(())
    }
    /// A 2.12 catalog stands on a spawn catalog bound to a 2.12 pool census
    /// (`pool_census`, written by `build-retail-spawn-catalog.py`) for the
    /// map's pinned 2.12 level, and names that binding: the census spawn layer
    /// itself (APC insertion) or, in Domination, the 2.12 ground source
    /// document the spawn catalog records (`domination_ground_sources_sha256`).
    fn validate_v212_spawn_basis(
        &self,
        spawns: &crate::spawn_catalog::SpawnCatalog,
    ) -> Result<(), &'static str> {
        #[derive(Deserialize)]
        struct Census {
            qualification: String,
            engine_sha256: String,
            layer_sha256: String,
        }
        #[derive(Deserialize)]
        struct Provenance {
            pool_census: Option<Census>,
            #[serde(default)]
            level_archive_sha256: String,
            #[serde(default)]
            level_clv_sha256: String,
            domination_ground_sources_sha256: Option<String>,
        }
        const ERROR: &str = "ground_vehicles_require_v212_census_spawn_catalog";
        let provenance: Provenance =
            serde_json::from_str(spawns.authored_source()).map_err(|_| ERROR)?;
        let census = provenance.pool_census.ok_or(ERROR)?;
        let v212 = &crate::retail_build::V212;
        let binding = &self.source.native_binding_sha256;
        let bound = if spawns.match_profile().game_type == 2 {
            provenance.domination_ground_sources_sha256.as_ref() == Some(binding)
        } else {
            &census.layer_sha256 == binding
        };
        if census.qualification != crate::objective_catalog::V212_POOL_CENSUS
            || census.engine_sha256 != v212.engine
            || !crate::retail_build::digest(&census.layer_sha256)
            || !v212.names_level(
                spawns.map_name(),
                &provenance.level_archive_sha256,
                &provenance.level_clv_sha256,
            )
            || !bound
        {
            return Err(ERROR);
        }
        Ok(())
    }

    fn validate_seat_visibility(&self, visibility: &SeatVisibility) -> Result<(), &'static str> {
        let valid_hash =
            |hash: &str| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        if !matches!(
            self.source.creation_scope.as_deref(),
            Some(
                "native_vehicle_source_points"
                    | "native_domination_vehicle_source_points"
                    | INSERTION_SCOPE
            )
        ) || !valid_hash(&visibility.archive_sha256)
            || !valid_hash(&visibility.registry_member_sha256)
        {
            return Err("invalid_ground_seat_visibility_source");
        }
        let expected: BTreeSet<_> = self
            .vehicles
            .iter()
            .flat_map(|vehicle| {
                vehicle
                    .passenger_seats
                    .iter()
                    .copied()
                    .chain(self.driver_seat(vehicle.index).map(|driver| driver.seat))
                    .map(|seat| (vehicle.index, seat))
            })
            .collect();
        let mut vehicles = BTreeSet::new();
        let mut seats = BTreeSet::new();
        for row in &visibility.vehicles {
            if !vehicles.insert(row.vehicle_index)
                || !valid_hash(&row.properties_member_sha256)
                || row.seats.is_empty()
                || row
                    .seats
                    .iter()
                    .any(|seat| !seats.insert((row.vehicle_index, seat.seat)))
            {
                return Err("invalid_ground_seat_visibility_inventory");
            }
        }
        if expected.is_empty() || seats != expected {
            return Err("invalid_ground_seat_visibility_inventory");
        }
        Ok(())
    }

    pub(crate) fn has_qualified_mount_visibility(&self) -> bool {
        // When present, the validated inventory covers every admitted seat.
        self.seat_visibility.is_some()
            || (self.driver_seats.is_empty()
                && self
                    .vehicles
                    .iter()
                    .all(|vehicle| vehicle.passenger_seats.is_empty()))
    }

    pub(crate) fn seat_occupant_visible(&self, vehicle_index: u16, seat: u8) -> Option<bool> {
        if self.seat_gun(vehicle_index, seat.into()).is_some() {
            return Some(false);
        }
        self.seat_visibility
            .as_ref()?
            .vehicles
            .iter()
            .find(|row| row.vehicle_index == vehicle_index)?
            .seats
            .iter()
            .find(|row| row.seat == seat)
            .map(|row| row.occupant_visible)
    }

    #[cfg(test)]
    pub(crate) fn creations_mut(&mut self) -> impl Iterator<Item = &mut Creation> {
        self.vehicles.iter_mut()
    }

    #[cfg(test)]
    pub(crate) fn set_spawn_type(&mut self, index: u16, kind: u8) {
        let mut sources = self.vehicle_sources.iter_mut();
        let source = sources.find(|source| source.vehicle_index == index);
        source.unwrap().spawn_type = kind;
    }

    /// Another vehicle with the seats of `like`, the spawn point `point`.
    #[cfg(test)]
    pub(crate) fn add_like(&mut self, like: u16, index: u16, point: u16) {
        let mut vehicle = self.vehicle(like).unwrap().clone();
        (vehicle.index, vehicle.spawn_point_index) = (index, point);
        self.vehicles.push(vehicle);
        let mut sources = self.vehicle_sources.iter();
        let mut source = sources
            .find(|source| source.vehicle_index == like)
            .unwrap()
            .clone();
        (source.vehicle_index, source.spawn_point_index) = (index, point);
        self.vehicle_sources.push(source);
        let mut wheel = self.driver_seat(like).unwrap();
        wheel.vehicle_index = index;
        self.driver_seats.push(wheel);
        if let Some(turret) = self.turret_policy(like) {
            self.turret_policies.insert(index, turret);
        }
    }

    #[cfg(test)]
    pub(crate) fn remove_driver_seats(&mut self) {
        self.driver_seats.clear();
    }

    pub(crate) fn driver_seat(&self, index: u16) -> Option<DriverSeat> {
        self.driver_seats
            .iter()
            .copied()
            .find(|seat| seat.vehicle_index == index)
    }

    /// `seat` is a 2.12 APC gunport: a seat the client can ask for that the
    /// worker does not serve. Never true of a v1.0 APC or of an Escort, whose
    /// seats 2..=4 are ordinary passenger seats.
    pub(crate) fn is_unserved_gunport(&self, index: u16, seat: u32) -> bool {
        let shape = Shape::of(self.v212);
        self.seat_gun(index, seat).is_none()
            && shape
                .apc_gunports
                .is_some_and(|(first, last)| (first.into()..=last.into()).contains(&seat))
            && self
                .vehicle(index)
                .is_some_and(|vehicle| shape.apc_passengers(vehicle))
    }

    /// Gives every APC of a synthetic v1.0 catalog the 2.12 seats.
    #[cfg(test)]
    pub(crate) fn use_v212_apc_seats(&mut self) {
        self.v212 = true;
        for vehicle in &mut self.vehicles {
            if Shape::V1.apc_passengers(vehicle) {
                let (first, last) = Shape::V212.apc_passenger_seats;
                vehicle.passenger_seats = (first..=last).collect();
                vehicle.maximum_occupancy = Some(Shape::V212.apc_maximum_occupancy);
            }
        }
    }

    /// Makes a synthetic vehicle a motor-pool truck, with or without its driver.
    #[cfg(test)]
    pub(crate) fn make_truck(&mut self, index: u16, crewed: bool) {
        let mut sources = self.vehicle_sources.iter_mut();
        let source = sources.find(|source| source.vehicle_index == index);
        source.unwrap().spawn_type = 7;
        self.driver_seats
            .retain(|driver| driver.vehicle_index != index);
        if crewed {
            self.driver_seats.push(DriverSeat {
                vehicle_index: index,
                seat: 0,
                maximum_speed_mps: 25.,
            });
        }
    }

    pub(crate) fn vehicle_source(&self, index: u16) -> Option<&VehicleSource> {
        self.vehicle_sources
            .iter()
            .find(|source| source.vehicle_index == index)
    }
    /// The vehicle indices are our server's own ([`SERVER_RULE`]).
    fn server_numbered(&self) -> bool {
        self.source.index_basis.as_deref() == Some(SERVER_RULE)
    }

    /// v1.0 reserves the four initial slots for APCs; a server-numbered APC is
    /// any creation with a passenger spawn binding, whatever its index.
    fn is_apc_slot(&self, creation: &Creation) -> bool {
        if self.server_numbered() {
            self.has_passenger_spawn_binding(creation)
        } else {
            creation.index < 4
        }
    }

    fn is_existing_apc_source(&self, creation: &Creation) -> bool {
        self.is_apc_slot(creation)
            && creation.team == 0
            && creation.initial_state == 2
            && self.has_passenger_spawn_binding(creation)
    }

    fn has_passenger_spawn_binding(&self, creation: &Creation) -> bool {
        self.passenger_spawns.iter().any(|binding| {
            binding.vehicle_index == creation.index
                && binding.spawn_point_index == creation.spawn_point_index
                && binding.spawn_point_token == creation.spawn_point_token
        })
    }
    pub(crate) fn source_spawn_type(&self, creation: &Creation) -> Option<u8> {
        self.vehicle_source(creation.index)
            .map(|source| source.spawn_type)
            // A legacy source catalog may qualify the exact APC point through
            // its validated passenger binding without a vehicle_sources row.
            .or_else(|| self.is_existing_apc_source(creation).then_some(3))
    }
    pub(crate) fn creations(&self) -> impl Iterator<Item = &Creation> {
        self.vehicles.iter()
    }
    pub(crate) fn vehicle(&self, index: u16) -> Option<&Creation> {
        self.vehicles.iter().find(|vehicle| vehicle.index == index)
    }
    pub(crate) fn passenger_vehicle(&self, point: u16) -> Option<&Creation> {
        self.passenger_spawns
            .iter()
            .find(|binding| binding.spawn_point_index == point)
            .and_then(|binding| self.vehicle(binding.vehicle_index))
    }
    fn batch_size(&self) -> usize {
        if self.gunport_mask() != 0 { 8 } else { 16 }
    }
    pub(crate) fn batch_count(&self) -> usize {
        self.vehicles.len().div_ceil(self.batch_size())
    }
    #[cfg(test)]
    pub(crate) fn batch(
        &self,
        index: usize,
        sequence: u32,
        timestamp: u32,
    ) -> Result<Vec<u8>, &'static str> {
        let first = index
            .checked_mul(self.batch_size())
            .ok_or("invalid_ground_vehicle_batch")?;
        let vehicles = self
            .vehicles
            .get(
                first
                    ..self
                        .vehicles
                        .len()
                        .min(first.saturating_add(self.batch_size())),
            )
            .ok_or("invalid_ground_vehicle_batch")?;
        encode(sequence, timestamp, vehicles)
    }
}

impl<W: io::Write> crate::Engine<W> {
    /// Current owned authority layered on immutable creation resources.
    pub(crate) fn ground_driver_enabled(&self) -> bool {
        self.ground_vehicles
            .as_ref()
            .is_some_and(|catalog| !catalog.driver_seats.is_empty())
    }

    pub(crate) fn ground_driver_seat(&self, index: u16) -> Option<DriverSeat> {
        self.ground_vehicles.as_ref()?.driver_seat(index)
    }

    pub(crate) fn ground_driver_seat_index(&self, actor: &crate::Active) -> Option<u16> {
        let seat = actor.ground_seat?;
        (self.ground_driver_seat(seat.vehicle_index)?.seat == seat.seat)
            .then_some(seat.vehicle_index)
    }

    pub(crate) fn active_ground_drivers(&self) -> Vec<(u16, u16)> {
        self.peers
            .values()
            .chain(self.active.iter())
            .filter_map(|actor| {
                let index = self.ground_driver_seat_index(actor)?;
                self.ground_driver_authority(actor, index)
                    .then_some((index, actor.reservation.player))
            })
            .collect()
    }

    pub(crate) fn queue_ground_driver_revocation(
        &mut self,
        index: u16,
        now: std::time::Duration,
    ) -> Result<(), &'static str> {
        let packet = encode_owner_field(
            self.wire_profile,
            now.as_millis() as u32,
            index,
            SERVER_OWNER,
        )?;
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|actor| actor.initial_objects.is_some())
        {
            recipient.queue_shared(packet.clone());
        }
        Ok(())
    }

    pub(crate) fn ground_driver_authority(&self, actor: &crate::Active, index: u16) -> bool {
        actor.life.is_alive()
            && actor.entered_game
            && actor.ready_for_updates
            && self.ground_driver_seat_index(actor) == Some(index)
            && self.ground_vehicle_is_operational(index)
    }

    /// Who drives vehicle `index`, player or bot. For the owner that clients
    /// are sent, see [`Self::ground_shown_owner`].
    pub(crate) fn ground_driver_owner(&self, index: u16) -> Option<u16> {
        self.ground_player_driver(index)
            .or_else(|| self.ground_bot_driver(index))
    }

    /// The owner clients are sent for vehicle `index`. The server moves a
    /// vehicle a bot drives, so it stays the owner of that one.
    pub(crate) fn ground_shown_owner(&self, index: u16) -> u16 {
        self.ground_player_driver(index).unwrap_or(SERVER_OWNER)
    }

    fn ground_player_driver(&self, index: u16) -> Option<u16> {
        self.peers
            .values()
            .chain(self.active.iter())
            .find(|actor| self.ground_driver_authority(actor, index))
            .map(|actor| actor.reservation.player)
    }

    /// The living bot at the wheel of a working vehicle, wherever it is shown.
    fn ground_bot_driver(&self, index: u16) -> Option<u16> {
        let driver = self.bot_driver(index)?;
        self.ground_vehicle_is_operational(index)
            .then_some(driver.bot)
    }

    pub(crate) fn current_ground_vehicle(&self, index: u16) -> Option<Creation> {
        self.current_ground_vehicle_in(index, self.ground_runtime.as_ref()?)
    }

    pub(crate) fn current_ground_vehicle_in(
        &self,
        index: u16,
        runtime: &crate::acquisition_ground_runtime::Runtime,
    ) -> Option<Creation> {
        let mut creation = self.ground_vehicles.as_ref()?.vehicle(index)?.clone();
        let current = runtime.get(index)?;
        creation.position = current.pose.position;
        creation.rotation = current.pose.rotation;
        creation.initial_state = current.state;
        creation.health_quarter_points = current.health_quarter_points;
        Some(creation)
    }
    pub(crate) fn ground_vehicle_is_operational(&self, index: u16) -> bool {
        self.ground_runtime
            .as_ref()
            .and_then(|runtime| runtime.get(index))
            .is_some_and(|current| {
                current.state == 2
                    && !current.is_dead()
                    && current.body == crate::acquisition_ground_runtime::Body::Operational
            })
    }
    pub(crate) fn ground_vehicle_creation_complete(&self, completed_batches: usize) -> bool {
        self.ground_vehicles.as_ref().is_none_or(|catalog| {
            self.ground_runtime.is_some() && completed_batches >= catalog.batch_count()
        })
    }

    /// Keep each parent and its port clears together. With both items, aim
    /// and heat, each port costs 140 bits. The parent with all allowed
    /// fields costs 377 more. Eight such APCs fit in 816 bytes with header.
    /// BitWriter rejects a whole tick if one update exceeds 1397 bytes.
    pub(crate) fn encode_ground_lifecycle(
        &self,
        runtime: &crate::acquisition_ground_runtime::Runtime,
        changes: &std::collections::BTreeMap<u16, u32>,
        now: std::time::Duration,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        let catalog = self
            .ground_vehicles
            .as_ref()
            .ok_or("ground_vehicle_catalog_required")?;
        let batch = if self.v212.is_some()
            && catalog.gunport_mask() != 0
            && changes.values().any(|fields| fields & (1 << 6) != 0)
        {
            catalog.batch_size()
        } else {
            changes.len()
        };
        let timestamp =
            u32::try_from(now.as_millis()).map_err(|_| "acquisition_time_out_of_range")?;
        changes
            .iter()
            .map(|(&index, &mask)| (index, mask))
            .collect::<Vec<_>>()
            .chunks(batch)
            .map(|rows| encode_runtime_delta(catalog, runtime, rows, 2, timestamp))
            .collect()
    }

    /// Creation replay for this recipient uses current authority, while the
    /// external catalog still admits only source-qualified initial states0/2.
    pub(crate) fn current_ground_batch(
        &self,
        index: usize,
        sequence: u32,
        timestamp_ms: u32,
    ) -> Result<Vec<u8>, &'static str> {
        let catalog = self
            .ground_vehicles
            .as_ref()
            .ok_or("ground_vehicle_catalog_required")?;
        let runtime = self
            .ground_runtime
            .as_ref()
            .ok_or("ground_vehicle_runtime_required")?;
        let first = index
            .checked_mul(catalog.batch_size())
            .ok_or("invalid_ground_vehicle_batch")?;
        let resources = catalog
            .vehicles
            .get(
                first
                    ..catalog
                        .vehicles
                        .len()
                        .min(first.saturating_add(catalog.batch_size())),
            )
            .ok_or("invalid_ground_vehicle_batch")?;
        let vehicles = resources
            .iter()
            .map(|source| {
                self.current_ground_vehicle(source.index)
                    .ok_or("ground_vehicle_runtime_required")
            })
            .collect::<Result<Vec<_>, _>>()?;
        let packet = encode_list(sequence, timestamp_ms, &vehicles, |vehicle, bits| {
            vehicle.validate_runtime()?;
            let current = runtime
                .get(vehicle.index)
                .ok_or("ground_vehicle_runtime_required")?;
            vehicle.encode_fields_with_damage(
                bits,
                current.damage_wire(),
                self.ground_shown_owner(vehicle.index),
                current.driver_controls,
                self.ground_turret_snapshot(vehicle.index),
            )?;
            if catalog.seat_gun(vehicle.index, 2).is_some() {
                for block in 1..=3 {
                    self.ground_turret_snapshot(vehicle.index + 32 * block)
                        .ok_or("missing_apc_gunport")?
                        .write_row(bits)?;
                }
            }
            Ok(())
        })?;
        if packet.len() > 1397 {
            return Err("ground_creation_packet_exceeds_budget");
        }
        Ok(packet)
    }
    pub fn with_ground_vehicles(mut self, catalog: Catalog) -> Result<Self, &'static str> {
        if self.wire_profile.application_id() != 20231
            || self.active.is_some()
            || !self.peers.is_empty()
        {
            return Err("ground_vehicle_configuration_requires_idle_retail_engine");
        }
        catalog.validate_for(
            self.spawn_catalog
                .as_ref()
                .ok_or("spawn_catalog_unavailable")?,
        )?;
        catalog.validate_acquisition_apc_turrets()?;
        if let Some(resources) = &self.dynamic_body_resources {
            resources.validate_vehicles(&catalog)?;
        }
        let runtime = crate::acquisition_ground_runtime::Runtime::from_catalog(&catalog)?;
        self.ground_runtime = Some(runtime);
        self.ground_vehicles = Some(catalog);
        Ok(self)
    }
}
impl Creation {
    pub fn object_id(&self) -> u32 {
        0x01000000 | u32::from(self.index)
    }
    pub(crate) fn exit_policy(&self) -> Option<crate::vehicle_exit::BunkerExitPolicy> {
        (!self.passenger_exit_candidates.is_empty()).then(|| {
            crate::vehicle_exit::BunkerExitPolicy {
                transform: crate::vehicle_exit::BunkerTransform {
                    position: self.position,
                    rotation_xyzw: self.rotation,
                },
                candidates: self.passenger_exit_candidates.clone(),
            }
        })
    }
    fn validate(&self, driver_bound: bool) -> Result<(), &'static str> {
        // Four initial static slots stay reserved (v1.0 native allocation).
        self.validate_with(driver_bound, self.index < 4)
    }
    /// `apc_slot`: this creation holds an APC slot, which is never hidden.
    fn validate_with(&self, driver_bound: bool, apc_slot: bool) -> Result<(), &'static str> {
        self.validate_common()?;
        // Later, near the edge of the world, a door may be beyond it.
        if let Some(policy) = self.exit_policy() {
            policy.validate()?;
        }
        if !matches!(self.initial_state, 0 | 2)
            || (self.initial_state == 0
                && (apc_slot || (!driver_bound && !self.passenger_seats.is_empty())))
            || self.health_quarter_points == 0
        {
            return Err("invalid_ground_vehicle_creation");
        }
        Ok(())
    }
    fn validate_runtime(&self) -> Result<(), &'static str> {
        self.validate_common()?;
        if !matches!(self.initial_state, 0 | 2 | 3 | 4 | 5 | 6 | 7 | 8) {
            return Err("invalid_ground_vehicle_runtime_state");
        }
        Ok(())
    }
    fn validate_common(&self) -> Result<(), &'static str> {
        let norm = self
            .rotation
            .iter()
            .map(|v| f64::from(*v).powi(2))
            .sum::<f64>();
        if self.index >= 32
            || self.spawn_point_index >= 128
            || self.vehicle_type_token == 0
            || self.faction > 2
            || self.team > 1
            || self.modifier >= 64
            || self.health_quarter_points >= 4096
            || self.rotation.iter().any(|v| !v.is_finite())
            || (norm - 1.).abs() > 0.002
        {
            return Err("invalid_ground_vehicle_creation");
        }
        if self
            .maximum_mount_distance_m
            .is_some_and(|distance| !distance.is_finite() || distance <= 0.)
            || self.maximum_mount_position_age_ms == Some(0)
            || self.maximum_mount_distance_m.is_some()
                != self.maximum_mount_position_age_ms.is_some()
        {
            return Err("invalid_ground_mount_policy");
        }
        let seats: BTreeSet<_> = self.passenger_seats.iter().copied().collect();
        if seats.len() != self.passenger_seats.len()
            || seats.iter().any(|seat| *seat >= 16)
            || self
                .maximum_occupancy
                .is_some_and(|count| count == 0 || usize::from(count) > seats.len())
            || (self.passenger_seats.is_empty() != self.maximum_occupancy.is_none())
        {
            return Err("invalid_ground_vehicle_passenger_policy");
        }
        self.position.validate()?;
        Ok(())
    }
    fn encode_fields(&self, bits: &mut BitWriter) -> Result<(), &'static str> {
        self.validate(false)?;
        self.encode_fields_with_damage(
            bits,
            self.damage(u32::MAX),
            SERVER_OWNER,
            Default::default(),
            None,
        )
    }
    fn damage(&self, last_attacker: u32) -> VehicleDamage {
        VehicleDamage {
            last_location_and_type: 0,
            health_quarter_points: self.health_quarter_points,
            conditions: 0,
            last_attacker,
            last_source_object: u32::MAX,
            last_user_data: 0,
        }
    }
    fn encode_fields_with_damage(
        &self,
        bits: &mut BitWriter,
        damage: VehicleDamage,
        owner: u16,
        controls: crate::acquisition_ground_runtime::DriverControls,
        turret: Option<TurretUpdate>,
    ) -> Result<(), &'static str> {
        let fields = [0, 1, 3, 4, 5, 6, 7, 18, 19, 20, 25, 26]
            .into_iter()
            .fold(0, |mask, field| mask | (1 << field));
        let fields = fields
            | (u32::from(controls.brake.is_some()) << 27)
            | (u32::from(controls.throttle.is_some()) << 28)
            | (u32::from(controls.smoke_screen.is_some()) << 29);
        self.encode_masked_fields(bits, damage, fields, owner, controls, turret)
    }
    fn encode_masked_fields(
        &self,
        bits: &mut BitWriter,
        damage: VehicleDamage,
        mask: u32,
        owner: u16,
        controls: crate::acquisition_ground_runtime::DriverControls,
        turret: Option<TurretUpdate>,
    ) -> Result<(), &'static str> {
        bits.write(1, 1)?;
        bits.write(self.index.into(), 16)?;
        for field in 0..30 {
            if field != 1
                && let Some(turret) = turret
                && turret.write_field(field, bits)?
            {
                continue;
            }
            let present = mask & (1 << field) != 0;
            bits.write(u32::from(present), 1)?;
            if !present {
                continue;
            }
            match field {
                0 => bits.write(1, 1)?,
                1 => bits.write(owner.into(), 16)?,
                3 => bits.write(self.vehicle_type_token, 32)?,
                4 => bits.write(u32::from((self.modifier << 2) | self.faction), 8)?,
                5 => bits.write(u32::from(self.initial_state), 8)?,
                6 | 7 => bits.write(u16::MAX.into(), 16)?,
                18 => damage.encode(bits)?,
                19 => bits.write(self.team.into(), 8)?,
                20 => bits.write(self.spawn_point_index.into(), 16)?,
                25 => self.position.encode(bits)?,
                26 => {
                    for value in self.rotation {
                        bits.write(u32::from(value < 0.), 1)?;
                        let magnitude = value.abs();
                        let integer = magnitude as u32;
                        bits.write(integer, 2)?;
                        bits.write(((magnitude - integer as f32) * 256.) as u32, 8)?;
                    }
                }
                27 => bits.write(u32::from(controls.brake.ok_or("missing_ground_brake")?), 1)?,
                28 => write_signed_fixed(
                    bits,
                    controls.throttle.ok_or("missing_ground_throttle")?,
                    9,
                )?,
                29 => bits.write(
                    u32::from(controls.smoke_screen.ok_or("missing_ground_smoke")?),
                    1,
                )?,
                _ => (),
            }
        }
        Ok(())
    }
}

/// A single bounded retail type1 list. Equipment/angles retain native defaults;
/// this foundation does not fabricate armed inventory, driving or seat state.
pub fn encode(
    sequence: u32,
    timestamp_ms: u32,
    vehicles: &[Creation],
) -> Result<Vec<u8>, &'static str> {
    encode_list(sequence, timestamp_ms, vehicles, |vehicle, bits| {
        vehicle.encode_fields(bits)
    })
}
/// Preserve the original single-packet audit field for existing readers.
pub(crate) fn audit_lifecycle(audit: &mut serde_json::Value, packets: &[Vec<u8>]) {
    audit["ground_update"] =
        serde_json::json!(packets.first().map(|p| crate::protocol::encode_hex(p)));
    if packets.len() > 1 {
        audit["ground_updates"] = serde_json::json!(
            packets
                .iter()
                .map(|p| crate::protocol::encode_hex(p))
                .collect::<Vec<_>>()
        );
    }
}

/// Updates existing type1 objects only. No creation, active, model or source
/// relationship fields are emitted. Change order is retained; duplicate IDs and
/// unsupported/empty field masks reject the whole packet before publication.
pub(crate) fn encode_runtime_delta(
    catalog: &Catalog,
    runtime: &crate::acquisition_ground_runtime::Runtime,
    changes: &[(u16, u32)],
    sequence: u32,
    timestamp_ms: u32,
) -> Result<Vec<u8>, &'static str> {
    let allowed = (1 << 1) | (1 << 5) | (1 << 6) | (1 << 18) | (1 << 25) | (1 << 26);
    if changes.is_empty() || changes.len() > 32 {
        return Err("invalid_ground_vehicle_delta");
    }
    let mut masks = std::collections::BTreeMap::new();
    let mut vehicles = Vec::with_capacity(changes.len());
    for &(index, mask) in changes {
        if mask == 0
            || mask & !allowed != 0
            || (mask & (1 << 6) != 0 && catalog.turret_policy(index).is_none())
            || (mask & (1 << 1) != 0
                && !catalog
                    .driver_seats
                    .iter()
                    .any(|driver| driver.vehicle_index == index))
        {
            return Err("unsupported_ground_vehicle_delta_fields");
        }
        if masks.insert(index, mask).is_some() {
            return Err("duplicate_ground_vehicle_delta");
        }
        let mut vehicle = catalog
            .vehicle(index)
            .ok_or("unknown_ground_vehicle")?
            .clone();
        let current = runtime
            .get(index)
            .ok_or("ground_vehicle_runtime_required")?;
        if current.key.index != index {
            return Err("ground_vehicle_runtime_identity_mismatch");
        }
        vehicle.position = current.pose.position;
        vehicle.rotation = current.pose.rotation;
        vehicle.initial_state = current.state;
        vehicle.health_quarter_points = current.health_quarter_points;
        vehicle.validate_runtime()?;
        vehicles.push(vehicle);
    }
    encode_list(sequence, timestamp_ms, &vehicles, |vehicle, bits| {
        let current = runtime
            .get(vehicle.index)
            .ok_or("ground_vehicle_runtime_required")?;
        // A tick can revoke the guns before killing the occupants. Publish
        // their retained reports with that same ownership change.
        let mask = masks[&vehicle.index];
        let release = |index| {
            let fields = current.gun(index)?.release_fields();
            fields.has_changes().then_some(TurretUpdate {
                index,
                turret_owner: Some(u16::MAX),
                fields,
                ..Default::default()
            })
        };
        let clears_guns = mask & (1 << 6) != 0;
        vehicle.encode_masked_fields(
            bits,
            current.damage_wire(),
            mask,
            SERVER_OWNER,
            Default::default(),
            if clears_guns {
                release(vehicle.index)
            } else {
                None
            },
        )?;
        if clears_guns && catalog.seat_gun(vehicle.index, 2).is_some() {
            for block in 1..=3 {
                if let Some(port) = release(vehicle.index + 32 * block) {
                    port.write_row(bits)?;
                }
            }
        }
        Ok(())
    })
}
/// The vehicles a ground or helicopter delta names, when it carries nothing but
/// their damage (field 18); None for any other update.
pub(crate) fn damage_only_vehicles(
    packet: &[u8],
    profile: crate::wire_profile::WireProfile,
) -> Option<Vec<u16>> {
    const GROUND: u32 = 1 << 1;
    const HELO: u32 = 1 << 2;
    let update = crate::replication::ObjectUpdate::decode_with_profile(packet, profile).ok()?;
    let fields = match update.header.object_type_mask {
        GROUND => 30,
        HELO => 27,
        _ => return None,
    };
    let mut bits = BitReader::with_profile(packet, profile);
    bits.position = profile.header_bits();
    let mut vehicles = Vec::new();
    while bits.read(1).ok()? != 0 {
        vehicles.push(bits.read(16).ok()? as u16);
        // Fields 0 to 17 are absent and 18 is present.
        if bits.read(19).ok()? != 1 {
            return None;
        }
        for width in VehicleDamage::WIDTHS {
            bits.read(width).ok()?;
        }
        if bits.read(fields - 19).ok()? != 0 {
            return None;
        }
    }
    (!vehicles.is_empty()).then_some(vehicles)
}
fn encode_list(
    sequence: u32,
    timestamp_ms: u32,
    vehicles: &[Creation],
    mut fields: impl FnMut(&Creation, &mut BitWriter) -> Result<(), &'static str>,
) -> Result<Vec<u8>, &'static str> {
    if sequence <= 1 || vehicles.is_empty() || vehicles.len() > 32 {
        return Err("invalid_ground_vehicle_list");
    }
    let profile = crate::wire_profile::WireProfileCatalog::embedded().profile(20231)?;
    let mut bits = BitWriter::with_profile(profile);
    UpdateHeader {
        sequence,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 1,
        timestamp_ms,
    }
    .encode(&mut bits)?;
    let mut ids = BTreeSet::new();
    for vehicle in vehicles {
        if !ids.insert(vehicle.index) {
            return Err("duplicate_ground_vehicle");
        }
        fields(vehicle, &mut bits)?;
    }
    bits.write(0, 1)?;
    Ok(bits.finish())
}

#[cfg(test)]
#[path = "ground_vehicle_tests.rs"]
mod tests;
