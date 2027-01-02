//! Qualified authority for the mounted guns of movable Ground vehicles.
use crate::{
    Active, Engine, Write, bullet_hit,
    character_seats::Count,
    ground_vehicles::{Catalog, OwnerUpdate, TurretUpdate},
    hospital_rockets::{Muzzle, MuzzleNode},
    hospital_turret_wire::InventoryDefinition,
    hospital_turrets::Runtime as Turret,
    item_catalog::ItemCatalog,
    replication::{CharacterPosition, InventoryItem},
    spawn_catalog::SpawnCatalog,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

/// Private Ground row keys. The low five bits are always the vehicle.
/// Keys above 31 exist only between the engine and the 1793 transcoder.
/// Roof guns keep their vehicle index, including on the legacy path.
pub(crate) fn gun_key(vehicle: u16, seat: u32) -> Option<u16> {
    if vehicle >= 32 || !(1..=4).contains(&seat) {
        return None;
    }
    Some(vehicle + 32 * (seat as u16 - 1))
}

pub(crate) fn vehicle_of(key: u16) -> u16 {
    key % 32
}

impl crate::ground_seats::PassengerSeat {
    pub(crate) fn gun_key(self) -> Option<u16> {
        gun_key(self.vehicle_index, self.seat.into())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    schema: String,
    source: Source,
    variants: Vec<Variant>,
    #[serde(default, deserialize_with = "read_ports")]
    gunports: Vec<Ports>,
    profiles: Vec<Profile>,
}

// Omitting the capability keeps the legacy seat policy. A present table must
// describe all factions, even when the profile only has two teams.
fn read_ports<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Ports>, D::Error> {
    <[Ports; 3]>::deserialize(d).map(Vec::from)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    item_catalog_sha256: String,
    retail_elf_sha256: String,
    retail_archive_sha256: String,
    retail_main_sha256: String,
    pose_proof_sha256: String,
    wire_proof_sha256: String,
    vehicle_type_token: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Variant {
    faction: u8,
    primary_item_id: u16,
    seat_node: String,
    seat_index: u8,
    turret_index: u8,
    occupant_visible: bool,
    local_position_xyz: [f32; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ports {
    faction: u8,
    maximum_occupancy: u8,
    primary_item_id: u16,
    seats: [Port; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Port {
    seat_index: u8,
    seat_node: String,
    turret_index: u8,
    occupant_visible: bool,
    local_position_xyz: [f32; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    map_name: String,
    spawn_catalog_sha256: String,
    ground_catalog_sha256: String,
    vehicles: Vec<Placement>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    vehicle_index: u16,
    spawn_point_index: u16,
    spawn_point_token: u32,
    faction: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PolicyKind {
    Apc,
    Escort,
    /// The roof gun of a 2.12 motor-pool truck. It is the Escort's gun, so its
    /// damage comes from the `ground_escort_primary` rows of the combat catalog.
    Truck,
}

impl PolicyKind {
    fn for_schema(schema: &str, game_type: i8) -> Result<Self, &'static str> {
        match (schema, game_type) {
            ("mag_domination_apc_turrets_v1", 2)
            | ("mag_acquisition_apc_turrets_v1", 1)
            | ("mag_interdiction_apc_turrets_v1", crate::teams::INTERDICTION_GAME_TYPE) => {
                Ok(Self::Apc)
            }
            ("mag_acquisition_escort_turrets_v1", 1) => Ok(Self::Escort),
            ("mag_domination_truck_turrets_v1", 2) | ("mag_acquisition_truck_turrets_v1", 1) => {
                Ok(Self::Truck)
            }
            _ => Err("ground_turret_source_mismatch"),
        }
    }

    fn spawn_type(self) -> u8 {
        match self {
            Self::Apc => 3,
            Self::Escort => 9,
            Self::Truck => 7,
        }
    }

    /// v1.0 placements per profile (engine-proven rosters: eight Domination
    /// APCs, four Acquisition APCs and four Escorts). 2.12 rules have no fixed
    /// count: each profile names its map's vehicles, and the active profile
    /// must cover every source of its kind in the loaded Ground catalog.
    fn placements(self, game_type: i8, v212: bool) -> Option<usize> {
        if v212 {
            return None;
        }
        Some(match self {
            Self::Apc if game_type == 2 => 8,
            Self::Apc => 4,
            Self::Escort => 4,
            // No v1.0 rules name a truck gunner: `Rules::bind` refuses them.
            Self::Truck => 0,
        })
    }
}

/// The last place on X and Z a position can name, and how far up or down Y goes.
const LAST_INSIDE_M: f32 = 2048. - 1. / 32.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Policy {
    pub(crate) kind: PolicyKind,
    pub(crate) primary: u16,
    local_position_xyz: [f32; 3],
}

impl Policy {
    pub(crate) fn initial_turret(self) -> Turret {
        Turret::new(self.primary, None)
    }

    /// Where a shot leaves the gun, in the vehicle's frame. The loaded rules know
    /// no muzzle of the gun itself, only where the gunner is: the middle the gun
    /// turns about.
    pub(crate) fn muzzle(self) -> Muzzle {
        let at = |position_xyz| MuzzleNode {
            position_xyz,
            rotation_xyzw: [0., 0., 0., 1.],
        };
        Muzzle {
            root: at(self.local_position_xyz.map(f64::from)),
            yaw: at([0.; 3]),
            pitch: at([0.; 3]),
            firepoint: at([0.; 3]),
        }
    }

    pub(crate) fn position(
        self,
        vehicle: &crate::ground_vehicles::Creation,
    ) -> Result<CharacterPosition, &'static str> {
        let transform = crate::vehicle_exit::BunkerTransform {
            position: vehicle.position,
            rotation_xyzw: vehicle.rotation,
        };
        let [x, y, z] = transform.rotate(self.local_position_xyz);
        // The vehicle is inside the world; its gun can reach over the edge, where
        // nobody can be.
        let position = CharacterPosition {
            x: (vehicle.position.x + x).clamp(0., LAST_INSIDE_M),
            y: (vehicle.position.y + y).clamp(-LAST_INSIDE_M, LAST_INSIDE_M),
            z: (vehicle.position.z + z).clamp(0., LAST_INSIDE_M),
        };
        position.validate()?;
        Ok(position)
    }
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn qualify(
    bytes: &[u8],
    grounds: &Catalog,
    spawns: &SpawnCatalog,
    items: &ItemCatalog,
    native_elf: &str,
) -> std::io::Result<BTreeMap<u16, Policy>> {
    let rules: Rules = serde_json::from_slice(bytes).map_err(std::io::Error::other)?;
    rules
        .bind(grounds, spawns, items, native_elf)
        .map_err(std::io::Error::other)
}

fn bind_truck_rules(
    combined: &mut BTreeMap<u16, Policy>,
    grounds: &Catalog,
    spawns: &SpawnCatalog,
    items: &ItemCatalog,
    native_elf: &str,
    source: Option<&[u8]>,
) -> std::io::Result<()> {
    use std::io::Error;
    if grounds.has_truck_crews() != source.is_some() {
        return Err(Error::other("ground_truck_crew_source_mismatch"));
    }
    let Some(raw) = source else {
        return Ok(());
    };
    let rules: Rules = serde_json::from_slice(raw).map_err(Error::other)?;
    if PolicyKind::for_schema(&rules.schema, spawns.match_profile().game_type)
        .map_err(Error::other)?
        != PolicyKind::Truck
    {
        return Err(Error::other("ground_turret_source_mismatch"));
    }
    let trucks = rules
        .bind(grounds, spawns, items, native_elf)
        .map_err(Error::other)?;
    // Each kind covers other vehicles: its own spawn type.
    combined.extend(trucks);
    Ok(())
}

/// Prepare the Domination APC and truck bindings before installing either one.
pub(crate) fn bind_domination(
    grounds: &mut Catalog,
    spawns: &SpawnCatalog,
    items: &ItemCatalog,
    native_elf: &str,
    apc_source: Option<&[u8]>,
    truck_source: Option<&[u8]>,
) -> std::io::Result<()> {
    let mut combined = match apc_source {
        Some(raw) => {
            let rules: Rules = serde_json::from_slice(raw).map_err(std::io::Error::other)?;
            if rules.schema != "mag_domination_apc_turrets_v1" {
                return Err(std::io::Error::other("ground_turret_source_mismatch"));
            }
            rules
                .bind(grounds, spawns, items, native_elf)
                .map_err(std::io::Error::other)?
        }
        None => BTreeMap::new(),
    };
    bind_truck_rules(
        &mut combined,
        grounds,
        spawns,
        items,
        native_elf,
        truck_source,
    )?;
    grounds.set_turret_policies(combined);
    Ok(())
}

/// Prepare every Acquisition binding before installing any of them.
pub(crate) fn bind_acquisition(
    grounds: &mut Catalog,
    spawns: &SpawnCatalog,
    items: &ItemCatalog,
    native_elf: &str,
    escort_source: Option<&[u8]>,
    apc_source: Option<&[u8]>,
    truck_source: Option<&[u8]>,
) -> std::io::Result<()> {
    use std::io::Error;
    if grounds.has_acquisition_apc_crew() != apc_source.is_some() {
        return Err(Error::other("acquisition_apc_crew_source_mismatch"));
    }
    if grounds.has_acquisition_apc_crew() && grounds.native_elf_sha256() != native_elf {
        return Err(Error::other("acquisition_apc_crew_source_mismatch"));
    }
    if grounds.has_acquisition_apc_crew() && escort_source.is_none() {
        return Err(Error::other("acquisition_apc_crew_requires_escort_turrets"));
    }
    let mut combined = BTreeMap::new();
    for (source, expected_schema) in [
        (escort_source, "mag_acquisition_escort_turrets_v1"),
        (apc_source, "mag_acquisition_apc_turrets_v1"),
    ] {
        let Some(raw) = source else {
            continue;
        };
        let rules: Rules = serde_json::from_slice(raw).map_err(Error::other)?;
        if rules.schema != expected_schema {
            return Err(Error::other("ground_turret_source_mismatch"));
        }
        for (index, policy) in rules
            .bind(grounds, spawns, items, native_elf)
            .map_err(Error::other)?
        {
            if combined.insert(index, policy).is_some() {
                return Err(Error::other("duplicate_acquisition_ground_turret_policy"));
            }
        }
    }
    bind_truck_rules(
        &mut combined,
        grounds,
        spawns,
        items,
        native_elf,
        truck_source,
    )?;
    grounds.set_turret_policies(combined);
    Ok(())
}

impl Rules {
    fn bind(
        &self,
        grounds: &Catalog,
        spawns: &SpawnCatalog,
        items: &ItemCatalog,
        native_elf: &str,
    ) -> Result<BTreeMap<u16, Policy>, &'static str> {
        let combat = items.retail_combat()?;
        let source = &self.source;
        let game_type = spawns.match_profile().game_type;
        let kind = PolicyKind::for_schema(&self.schema, game_type)?;
        if game_type == 1 && kind == PolicyKind::Apc && !grounds.has_acquisition_apc_crew() {
            return Err("acquisition_apc_crew_catalog_required");
        }
        let v212 = source.retail_elf_sha256 == crate::retail_build::V212.engine;
        if kind == PolicyKind::Truck && !(v212 && grounds.has_truck_crews()) {
            return Err("ground_truck_crew_source_mismatch");
        }
        let expected_placements = kind.placements(game_type, v212);
        if [
            &source.item_catalog_sha256,
            &source.retail_elf_sha256,
            &source.retail_archive_sha256,
            &source.retail_main_sha256,
            &source.pose_proof_sha256,
            &source.wire_proof_sha256,
        ]
        .into_iter()
        .any(|digest| !valid_hash(digest))
            || native_elf != source.retail_elf_sha256
            || source.vehicle_type_token == 0
            || combat.provenance()["catalog_sha256"].as_str()
                != Some(source.item_catalog_sha256.as_str())
            || combat.provenance()["source_archive_sha256"].as_str()
                != Some(source.retail_archive_sha256.as_str())
        {
            return Err("ground_turret_source_mismatch");
        }
        let mut variants = BTreeMap::new();
        for variant in &self.variants {
            let primary = match kind {
                PolicyKind::Apc => combat.ground_apc_primary_for_damage(variant.primary_item_id),
                PolicyKind::Escort | PolicyKind::Truck => {
                    combat.ground_escort_primary_for_damage(variant.primary_item_id)
                }
            }
            .map_err(|_| "ground_turret_primary_missing")?;
            let namespace = format!("FactionItemList{}:", u16::from(variant.faction) + 1);
            if variant.faction >= 3
                || variant.seat_index != 1
                || variant.turret_index != 0
                || variant.seat_node != "turret_01"
                || variant.occupant_visible
                || variant.local_position_xyz == [0.; 3]
                || !variant
                    .local_position_xyz
                    .iter()
                    .all(|position| position.is_finite())
                || !primary.authored_ref.starts_with(&namespace)
                || items.retail_authored_ref(variant.primary_item_id)
                    != Some(primary.authored_ref.as_str())
                || variant.primary_item_id == 0
                || variant.primary_item_id >= 4096
                || variants.insert(variant.faction, variant).is_some()
            {
                return Err("invalid_ground_turret_variant");
            }
        }
        if variants.len() != 3 {
            return Err("invalid_ground_turret_variant");
        }

        if !self.gunports.is_empty() {
            let build = crate::retail_build::V212;
            if !v212
                || kind != PolicyKind::Apc
                || grounds.native_elf_sha256() != build.engine
                || source.retail_archive_sha256 != build.game_archive
                || source.retail_main_sha256 != build.main_archive
                || grounds.creations().any(|v| v.index >= 16)
                || (game_type != crate::teams::INTERDICTION_GAME_TYPE
                    && grounds
                        .creations()
                        .filter(|v| grounds.source_spawn_type(v) == Some(3))
                        .count()
                        > 8)
            {
                return Err("invalid_apc_gunport_scope");
            }
            for (faction, ports) in self.gunports.iter().enumerate() {
                let item = ports.primary_item_id;
                let primary = combat
                    .ground_apc_primary_for_damage(item)
                    .map_err(|_| "ground_gunport_primary_missing")?;
                if usize::from(ports.faction) != faction
                    || ports.maximum_occupancy != 16
                    || !(1..4096).contains(&item)
                    || variants[&ports.faction].primary_item_id == item
                    || items.retail_authored_ref(item) != Some(primary.authored_ref.as_str())
                    || !primary
                        .authored_ref
                        .starts_with(&format!("FactionItemList{}:", faction + 1))
                    || combat.provenance()["apc_gunports"][faction]["primary_item_id"].as_u64()
                        != Some(item.into())
                {
                    return Err("invalid_apc_gunport_weapon");
                }
                for (i, port) in ports.seats.iter().enumerate() {
                    if port.seat_index as usize != i + 2
                        || port.seat_node != format!("gunport_0{}", i + 1)
                        || port.turret_index != 1
                        || port.occupant_visible
                        || port.local_position_xyz == [0.; 3]
                        || !port.local_position_xyz.iter().all(|x| x.is_finite())
                    {
                        return Err("invalid_apc_gunport_seat");
                    }
                }
            }
        }
        let mut spawn_hashes = BTreeSet::new();
        let mut ground_hashes = BTreeSet::new();
        let mut active = None;
        for profile in &self.profiles {
            let mut vehicles = BTreeSet::new();
            let mut points = BTreeSet::new();
            if profile.map_name.is_empty()
                || !valid_hash(&profile.spawn_catalog_sha256)
                || !valid_hash(&profile.ground_catalog_sha256)
                || !spawn_hashes.insert(&profile.spawn_catalog_sha256)
                || !ground_hashes.insert(&profile.ground_catalog_sha256)
                || expected_placements.map_or(profile.vehicles.is_empty(), |expected| {
                    profile.vehicles.len() != expected
                })
                || profile.vehicles.iter().any(|vehicle| {
                    vehicle.vehicle_index >= 32
                        || vehicle.spawn_point_index >= 128
                        || vehicle.spawn_point_token == 0
                        || vehicle.faction >= 3
                        || !vehicles.insert(vehicle.vehicle_index)
                        || !points.insert(vehicle.spawn_point_index)
                })
            {
                return Err("invalid_ground_turret_profile");
            }
            if spawns.source_sha256() == Some(profile.spawn_catalog_sha256.as_str())
                && grounds.raw_sha256() == profile.ground_catalog_sha256
                && spawns.map_name() == profile.map_name
            {
                active = Some(profile);
            }
        }
        if self.profiles.len() != 6 {
            return Err("invalid_ground_turret_profile");
        }
        let active = active.ok_or("ground_turret_profile_required")?;
        if (game_type == 1 || v212)
            && grounds
                .creations()
                .filter(|vehicle| grounds.source_spawn_type(vehicle) == Some(kind.spawn_type()))
                .count()
                != expected_placements.unwrap_or(active.vehicles.len())
        {
            return Err("ground_turret_placement_mismatch");
        }
        let mut policies = BTreeMap::new();
        for row in &active.vehicles {
            let vehicle = grounds
                .vehicle(row.vehicle_index)
                .ok_or("ground_turret_placement_mismatch")?;
            // 2.12 Escorts author the v1.0 layout too (MaxOccupancy 8,
            // passenger seats 2..=9 on cougar, maultier and bushmaster).
            if grounds.source_spawn_type(vehicle) != Some(kind.spawn_type())
                || (kind == PolicyKind::Escort
                    && (vehicle.maximum_occupancy != Some(8)
                        || !vehicle.passenger_seats.iter().copied().eq(2..=9)))
                || grounds
                    .driver_seat(row.vehicle_index)
                    .is_none_or(|driver| driver.seat != 0)
                || grounds
                    .seat_occupant_visible(row.vehicle_index, 0)
                    .is_none()
                || (
                    vehicle.spawn_point_index,
                    vehicle.spawn_point_token,
                    vehicle.faction,
                    vehicle.vehicle_type_token,
                ) != (
                    row.spawn_point_index,
                    row.spawn_point_token,
                    row.faction,
                    source.vehicle_type_token,
                )
            {
                return Err("ground_turret_placement_mismatch");
            }
            let variant = variants[&row.faction];
            let policy = Policy {
                kind,
                primary: variant.primary_item_id,
                local_position_xyz: variant.local_position_xyz,
            };
            policy.position(vehicle)?;
            policies.insert(row.vehicle_index, policy);
            if let Some(ports) = self.gunports.get(row.faction as usize) {
                if !vehicle.passenger_seats.iter().copied().eq(5..=15) {
                    return Err("invalid_apc_gunport_seat");
                }
                for port in &ports.seats {
                    let key = gun_key(row.vehicle_index, port.seat_index.into())
                        .ok_or("invalid_apc_gunport_seat")?;
                    let policy = Policy {
                        kind,
                        primary: ports.primary_item_id,
                        local_position_xyz: port.local_position_xyz,
                    };
                    policy.position(vehicle)?;
                    policies.insert(key, policy);
                }
            }
        }
        Ok(policies)
    }
}

pub(crate) struct GroundQualifiedPrimary {
    pub(crate) kind: PolicyKind,
    pub(crate) item_id: u16,
    pub(crate) equipped: InventoryItem,
    pub(crate) definition_version: u8,
}

impl<W: Write> Engine<W> {
    pub(crate) fn has_ground_turrets(&self) -> bool {
        self.ground_vehicles
            .as_ref()
            .is_some_and(Catalog::has_turrets)
    }

    pub(crate) fn ground_turret_policy(&self, index: u16) -> Option<Policy> {
        self.ground_vehicles.as_ref()?.turret_policy(index)
    }

    pub(crate) fn is_ground_gunner(&self, actor: &Active) -> bool {
        self.ground_gunner_kind(actor).is_some()
    }

    pub(crate) fn ground_gunner_kind(&self, actor: &Active) -> Option<PolicyKind> {
        Some(
            self.ground_turret_policy(actor.ground_seat?.gun_key()?)?
                .kind,
        )
    }

    pub(crate) fn current_ground_gunner_kind(&self, actor: &Active) -> Option<PolicyKind> {
        let seat = actor.ground_seat?;
        let kind = self.ground_gunner_kind(actor)?;
        (actor
            .owner_fields
            .state
            .is_some_and(|state| state.state == 14)
            && self.ground_turret(seat.gun_key()?)?.grant_matches(actor))
        .then_some(kind)
    }

    pub(crate) fn ground_turret(&self, index: u16) -> Option<&Turret> {
        self.ground_runtime
            .as_ref()?
            .get(vehicle_of(index))?
            .gun(index)
    }

    pub(crate) fn ground_gunner_authority(&self, actor: &Active, index: u16) -> bool {
        let Some(key) = actor.ground_seat.and_then(|s| s.gun_key()) else {
            return false;
        };
        self.is_ground_gunner(actor)
            && actor
                .ground_seat
                .is_some_and(|seat| seat.vehicle_index == index)
            && actor.entered_game
            && actor.ready_for_updates
            && actor.life.is_alive()
            && self.current_ground_vehicle(index).is_some_and(|vehicle| {
                vehicle.team == actor.team()
                    && vehicle.faction == actor.reservation.character.faction
            })
            && self.ground_vehicle_is_operational(index)
            && self.ground_vehicle_creation_complete(actor.ground_vehicle_batch)
            && self
                .ground_turret(key)
                .is_some_and(|turret| turret.grant_matches(actor))
            && self
                .ground_occupants(index, Count::Everyone)
                .filter(|holder| u16::from(holder.seat.number()) == 1 + key / 32)
                .count()
                == 1
    }

    pub(crate) fn ground_primary_for_actor(
        &self,
        actor: &Active,
        hit: &bullet_hit::NetMessageHit,
    ) -> Result<GroundQualifiedPrimary, &'static str> {
        let index = actor
            .ground_seat
            .and_then(|seat| seat.gun_key())
            .ok_or("ground_turret_seat_required")?;
        if !self.ground_gunner_authority(actor, vehicle_of(index)) {
            return Err("ground_turret_requires_living_exclusive_gunner");
        }
        if hit.gear_index != 0 || hit.fire_mode != 0 {
            return Err("unsupported_ground_turret_fire_mode");
        }
        let (item_id, equipped, definition_version) = self
            .ground_turret(index)
            .and_then(|turret| turret.primary_for(actor))
            .ok_or("ground_turret_primary_not_initialized")?;
        let kind = self
            .ground_gunner_kind(actor)
            .ok_or("ground_turret_seat_required")?;
        Ok(GroundQualifiedPrimary {
            kind,
            item_id,
            equipped,
            definition_version,
        })
    }

    pub(crate) fn ground_turret_seat_change(
        &self,
        actor: &Active,
        index: u16,
        entering: bool,
    ) -> Result<(Turret, Option<InventoryDefinition>), &'static str> {
        let mut turret = self
            .ground_turret(index)
            .ok_or("ground_turret_seat_required")?
            .clone();
        if entering {
            let (next, definition) = turret.mount(actor, self.v212.is_some())?;
            return Ok((next, Some(definition)));
        }
        turret.revoke();
        Ok((turret, None))
    }

    pub(crate) fn ground_turret_snapshot(&self, index: u16) -> Option<TurretUpdate> {
        let turret = self.ground_turret(index)?;
        let gunner = self.active.iter().chain(self.peers.values()).find(|actor| {
            actor.ground_seat.and_then(|s| s.gun_key()) == Some(index)
                && self.ground_gunner_authority(actor, vehicle_of(index))
        });
        let owner = gunner.map(|actor| actor.reservation.player).or_else(|| {
            if index < 32 {
                self.ground_bot_gunner(index)
            } else {
                None
            }
        });
        let operational = self.ground_vehicle_is_operational(vehicle_of(index));
        Some(TurretUpdate {
            index,
            driver_owner: None,
            turret_owner: Some(owner.unwrap_or(u16::MAX)),
            definition: Some(turret.definition(owner.is_some())),
            // A join during the wreck needs the same baseline as a witness.
            fields: if self.v212.is_some() && !operational {
                turret.release_fields()
            } else {
                turret.snapshot(gunner, operational)
            },
        })
    }

    /// The living bot at the gun of vehicle `index`, while it alone holds it.
    pub(crate) fn ground_bot_gunner(&self, index: u16) -> Option<u16> {
        let turret = self
            .ground_turret(index)
            .filter(|turret| turret.held_by_bot())?;
        let mut gunners = self
            .ground_occupants(index, Count::Everyone)
            .filter(|holder| holder.seat.number() == 1);
        let gunner = gunners.next().filter(|holder| holder.bot)?.character;
        let bot = &self.bot_registry.bots[&gunner];
        let life = bot.target.runtime?.generation;
        let vehicle = self.ground_vehicles.as_ref()?.vehicle(index)?;
        (gunners.next().is_none()
            && bot.health > 0
            && turret.bot_grant(gunner, life)
            && bot.target.squad.team() == vehicle.team
            && bot.target.faction == vehicle.faction
            && self.ground_vehicle_is_operational(index))
        .then_some(gunner)
    }

    /// The guns of vehicles bots hold now: the vehicle, the bot and its life.
    pub(crate) fn bot_held_ground_guns(&self) -> Vec<(u16, u16, u32)> {
        self.ground_runtime
            .iter()
            .flat_map(|runtime| runtime.vehicles())
            .filter(|vehicle| vehicle.turret.as_ref().is_some_and(Turret::held_by_bot))
            .filter_map(|vehicle| {
                let index = vehicle.key.index;
                let bot = self.ground_bot_gunner(index)?;
                let life = self.bot_registry.bots[&bot].target.runtime?.generation;
                Some((index, bot, life))
            })
            .collect()
    }

    pub(crate) fn prepare_ground_turret_report(
        &self,
        actor: &Active,
        row: OwnerUpdate,
        now: Duration,
    ) -> Result<(Turret, Vec<Vec<u8>>), &'static str> {
        let index = row.dynamics.index;
        if !self.ground_gunner_authority(actor, vehicle_of(index))
            || actor.ground_seat.and_then(|s| s.gun_key()) != Some(index)
        {
            return Err("ground_turret_requires_living_exclusive_gunner");
        }
        let turret = self.ground_turret(index).unwrap();
        if row
            .turret
            .secondary
            .is_some_and(|item| !turret.is_empty_secondary(item))
        {
            return Err("unsupported_ground_turret_secondary");
        }
        let (next, fields) = turret.report(row.turret)?;
        let packets = TurretUpdate::encode_gun_rows(
            1,
            now.as_millis() as u32,
            &[TurretUpdate {
                index,
                fields,
                driver_owner: None,
                turret_owner: None,
                definition: None,
            }],
            self.wire_profile,
            self.ground_vehicles
                .as_ref()
                .map_or(0, Catalog::gunport_mask),
        )?;
        Ok((next, packets))
    }

    /// The players at a gun. A bot gives its gun up with its seat
    /// (`Engine::vacate_bot_seat`).
    pub(crate) fn active_ground_gunners(&self) -> Vec<(u16, u16)> {
        if !self.has_ground_turrets() {
            return Vec::new();
        }
        self.active
            .iter()
            .chain(self.peers.values())
            .filter_map(|actor| {
                let index = actor.ground_seat?.gun_key()?;
                self.ground_gunner_authority(actor, vehicle_of(index))
                    .then_some((index, actor.reservation.player))
            })
            .collect()
    }

    pub(crate) fn revoke_ground_gunner(&mut self, index: u16) {
        if let Some(runtime) = &mut self.ground_runtime {
            runtime.revoke_turret(index);
        }
    }

    /// Takes the gun from a gunner who is gone and tells everybody left.
    pub(crate) fn queue_ground_gunner_revocation(
        &mut self,
        index: u16,
        now: Duration,
    ) -> Result<(), &'static str> {
        let packets = self.ground_turret_revocation_packet(index, now)?;
        self.revoke_ground_gunner(index);
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|actor| actor.initial_objects.is_some())
        {
            for packet in &packets {
                recipient.queue_shared(packet.clone());
            }
        }
        Ok(())
    }

    pub(crate) fn ground_gun_release(&self, index: u16) -> TurretUpdate {
        TurretUpdate {
            index,
            turret_owner: Some(u16::MAX),
            fields: self
                .ground_turret(index)
                .map(Turret::release_fields)
                .unwrap_or_default(),
            ..Default::default()
        }
    }

    pub(crate) fn ground_turret_revocation_packet(
        &self,
        index: u16,
        now: Duration,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        TurretUpdate::encode_gun_rows(
            1,
            now.as_millis() as u32,
            &[self.ground_gun_release(index)],
            self.wire_profile,
            self.ground_vehicles
                .as_ref()
                .map_or(0, Catalog::gunport_mask),
        )
    }
}

#[cfg(test)]
#[path = "ground_turret_runtime_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
mod crew_scope_tests {
    use super::*;

    #[test]
    fn acquisition_apc_binding_is_distinct_from_escort_and_domination() {
        let schema = "mag_acquisition_apc_turrets_v1";
        assert_eq!(
            PolicyKind::for_schema(schema, 2),
            Err("ground_turret_source_mismatch")
        );
        assert_eq!(
            PolicyKind::for_schema("mag_domination_apc_turrets_v1", 1),
            Err("ground_turret_source_mismatch")
        );
        assert_eq!(PolicyKind::for_schema(schema, 1), Ok(PolicyKind::Apc));
    }

    #[test]
    fn v1_rosters_stay_fixed_and_2_12_profiles_name_their_own() {
        assert_eq!(PolicyKind::Apc.placements(2, false), Some(8));
        assert_eq!(PolicyKind::Apc.placements(1, false), Some(4));
        assert_eq!(PolicyKind::Escort.placements(1, false), Some(4));
        for game_type in [1, 2] {
            for kind in [PolicyKind::Apc, PolicyKind::Escort, PolicyKind::Truck] {
                assert_eq!(kind.placements(game_type, true), None);
            }
        }
    }
}
