//! Domination aircraft source points: which spawn points carry a Helo and
//! which LALO drop zones are known to create no server vehicle.
//!
//! Two documents are accepted, chosen by the document itself:
//! - v1.0 `mag_private_retail_domination_aircraft_links_v1`: four Helo and
//!   eight LALO points per map, spawn points named by their v1.0 family-35
//!   packed ID, LALO points carrying the v1.0 factory proof.
//! - 2.12 `mag_v212_domination_aircraft_links`
//!   (`project-retail-domination-helo.py --mode aircraft-links`): Helo links on
//!   a census-bound 2.12 spawn catalog: the spawn index is the client's
//!   family-39 slot, the Helo index (family 2) our server's own number. The point counts are the catalog's
//!   authored Helo (spawn type 4) and LALO (spawn type 5) points. A LALO
//!   point needs a 2.12 server-link verdict backed by the 2.12 engine; the
//!   v1.0 proof strings are never 2.12 evidence.
use crate::{objective_catalog::V212_POOL_CENSUS, retail_build::V212, spawn_catalog::SpawnCatalog};
use serde::Deserialize;
use std::{collections::BTreeSet, io};

/// The spawn indices of a map's aircraft points.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AircraftPoints {
    pub(crate) helos: BTreeSet<u16>,
    /// LALO drop zones whose vehicle request creates nothing on the server.
    pub(crate) lalos: BTreeSet<u16>,
}

pub(crate) const V212_FORMAT: &str = "mag_v212_domination_aircraft_links";
/// The 2.12 client's Helo and spawn families.
const V212_HELO_FAMILY: u32 = 2;
const V212_SPAWN_FAMILY: u32 = 39;
/// The 2.12 client's Helo pool; it does not check an index against it.
const V212_HELO_CAPACITY: u32 = 8;
/// Authored spawn types (both builds).
const HELO_SPAWN_TYPE: u8 = 4;
const LALO_SPAWN_TYPE: u8 = 5;
/// The v1.0 engine's LALO factory proof; never accepted for 2.12.
const V1_LALO_SERVER_LINKS: [&str; 2] = [
    "class3_factory_returns_null",
    "absent_registry_returns_null",
];
/// 2.12 LALO verdicts a 2.12 links document may carry, each read from the
/// 2.12 engine (`engine_verified`).
const V212_LALO_SERVER_LINKS: [&str; 2] = [
    "v212_factory_class_returns_null",
    "v212_absent_registry_returns_null",
];

/// Load the aircraft points of `spawns`' map and hand back the document's
/// bytes. `raw` is the configured links document; a read error surfaces
/// where the v1.0 path always reported it.
pub(crate) fn load(
    raw: io::Result<Vec<u8>>,
    spawns: &SpawnCatalog,
    native_elf: &str,
) -> io::Result<(AircraftPoints, Vec<u8>)> {
    if let Ok(bytes) = &raw
        && serde_json::from_slice::<serde_json::Value>(bytes)
            .is_ok_and(|value| value["format"] == V212_FORMAT)
    {
        let points = load_v212(bytes, spawns, native_elf)?;
        return Ok((points, raw?));
    }
    load_v1(raw, spawns, native_elf)
}

#[derive(Deserialize)]
struct AircraftLinks {
    schema: String,
    retail_elf_sha256: String,
    initial_spawn_bindings_sha256: String,
    maps: Vec<AircraftMap>,
}

#[derive(Deserialize)]
struct AircraftMap {
    map: String,
    helo_points: Vec<AircraftPoint>,
    lalo_points: Vec<AircraftPoint>,
}

#[derive(Deserialize)]
struct AircraftPoint {
    point_token: u32,
    packed_family35_id: u32,
    spawn_type: u8,
    server_link: Option<String>,
}

#[derive(Deserialize)]
struct SpawnBindings {
    native_spawn_bindings_sha256: String,
}

fn load_v1(
    raw: io::Result<Vec<u8>>,
    spawns: &SpawnCatalog,
    native_elf: &str,
) -> io::Result<(AircraftPoints, Vec<u8>)> {
    let spawn_proof: SpawnBindings =
        serde_json::from_str(spawns.authored_source()).map_err(io::Error::other)?;
    let aircraft_links_raw = raw?;
    let planes: AircraftLinks =
        serde_json::from_slice(&aircraft_links_raw).map_err(io::Error::other)?;
    if planes.schema != "mag_private_retail_domination_aircraft_links_v1"
        || planes.retail_elf_sha256 != native_elf
        || planes.initial_spawn_bindings_sha256 != spawn_proof.native_spawn_bindings_sha256
    {
        return Err(io::Error::other("domination_aircraft_source_mismatch"));
    }
    let mut maps = planes
        .maps
        .into_iter()
        .filter(|map| map.map == spawns.map_name());
    let map = maps
        .next()
        .ok_or_else(|| io::Error::other("missing_domination_aircraft_source_map"))?;
    if maps.next().is_some() || map.helo_points.len() != 4 || map.lalo_points.len() != 8 {
        return Err(io::Error::other(
            "invalid_domination_aircraft_source_coverage",
        ));
    }
    let verify = |row: AircraftPoint, spawn_type: u8| -> io::Result<u16> {
        let slot = row.packed_family35_id as u16;
        if row.spawn_type != spawn_type
            || row.packed_family35_id & 0xffff_0000 != 0x2380_0000
            || spawns
                .point(slot)
                .is_none_or(|point| point.token != row.point_token)
        {
            return Err(io::Error::other("domination_aircraft_spawn_mismatch"));
        }
        if spawn_type == 5
            && !V1_LALO_SERVER_LINKS.contains(&row.server_link.as_deref().unwrap_or_default())
        {
            return Err(io::Error::other(
                "domination_lalo_missing_null_server_link_proof",
            ));
        }
        Ok(slot)
    };
    let helos = map
        .helo_points
        .into_iter()
        .map(|row| verify(row, 4))
        .collect::<io::Result<BTreeSet<_>>>()?;
    let lalos = map
        .lalo_points
        .into_iter()
        .map(|row| verify(row, 5))
        .collect::<io::Result<BTreeSet<_>>>()?;
    if helos.len() != 4 || lalos.len() != 8 || !helos.is_disjoint(&lalos) {
        return Err(io::Error::other("duplicate_domination_aircraft_source"));
    }
    Ok((AircraftPoints { helos, lalos }, aircraft_links_raw))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V212Links {
    format: String,
    schema_version: u8,
    source_set: String,
    retail_elf_sha256: String,
    map: String,
    level_clv_sha256: String,
    qualification: String,
    index_basis: String,
    vehicle_slots_sha256: String,
    spawn_pool_bindings_sha256: String,
    census_sha256: Vec<String>,
    spawn_client_entity_family: u32,
    helo: V212Helo,
    #[serde(default)]
    lalo: Option<V212Lalo>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V212Helo {
    client_entity_family: u32,
    points: Vec<V212HeloPoint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V212HeloPoint {
    point_token: u32,
    spawn_point_index: u16,
    spawn_packed_id: String,
    slot: u32,
    object_id: String,
    vehicle_type_token: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V212Lalo {
    /// SHA-256 of the 2.12 native witness document the verdicts read.
    native_witnesses_sha256: String,
    /// The 2.12 `vehicles.zpr` and authored spawn extraction the types come from.
    registry_sha256: String,
    authored_spawns_sha256: String,
    /// The vehicle class the 2.12 factory refuses (its 2.12 enum value).
    factory_class_gate: u32,
    points: Vec<V212LaloPoint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V212LaloPoint {
    point_token: u32,
    spawn_point_index: u16,
    vehicle_type_token: u32,
    /// The variant classes the 2.12 registry gives the type; null when the
    /// registry does not define it.
    registered_classes: Option<Vec<String>>,
    server_link: Option<String>,
    engine_verified: bool,
}

/// The census-bound 2.12 spawn catalog's provenance.
#[derive(Deserialize)]
struct V212SpawnSource {
    level_archive_sha256: String,
    level_clv_sha256: String,
    pool_census: PoolCensus,
    unsupported_spawn_links: Vec<AuthoredLink>,
}

#[derive(Deserialize)]
struct PoolCensus {
    layer_sha256: String,
    engine_sha256: String,
    census_sha256: Vec<String>,
    qualification: String,
}

#[derive(Deserialize)]
struct AuthoredLink {
    index: u16,
    spawn_type: u8,
}

fn mismatch() -> io::Error {
    io::Error::other("domination_v212_aircraft_source_mismatch")
}

fn packed(text: &str) -> Option<u32> {
    let digits = text.strip_prefix("0x")?;
    (digits.len() == 8
        && digits
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then(|| u32::from_str_radix(digits, 16).ok())
    .flatten()
}

fn load_v212(raw: &[u8], spawns: &SpawnCatalog, native_elf: &str) -> io::Result<AircraftPoints> {
    let links: V212Links = serde_json::from_slice(raw).map_err(|_| mismatch())?;
    let source: V212SpawnSource =
        serde_json::from_str(spawns.authored_source()).map_err(|_| mismatch())?;
    let sorted = |values: &[String]| {
        let mut values = values.to_vec();
        values.sort();
        values
    };
    let census = &source.pool_census;
    if links.format != V212_FORMAT
        || links.schema_version != 1
        || links.source_set != "retail-v2.12"
        || links.retail_elf_sha256 != V212.engine
        || native_elf != V212.engine
        || links.map != spawns.map_name()
        || links.qualification != V212_POOL_CENSUS
        || links.index_basis != crate::retail_build::SERVER_RULE
        || !crate::retail_build::digest(&links.vehicle_slots_sha256)
        || links.spawn_client_entity_family != V212_SPAWN_FAMILY
        || links.helo.client_entity_family != V212_HELO_FAMILY
        || census.qualification != V212_POOL_CENSUS
        || census.engine_sha256 != V212.engine
        || census.layer_sha256 != links.spawn_pool_bindings_sha256
        || links.census_sha256.is_empty()
        || sorted(&census.census_sha256) != sorted(&links.census_sha256)
        || source.level_clv_sha256 != links.level_clv_sha256
        || !V212.names_level(
            spawns.map_name(),
            &source.level_archive_sha256,
            &source.level_clv_sha256,
        )
        || !spawns.map_pool().runtime_indices_verified
    {
        return Err(mismatch());
    }
    let authored = |spawn_type: u8| -> BTreeSet<u16> {
        source
            .unsupported_spawn_links
            .iter()
            .filter(|link| link.spawn_type == spawn_type)
            .map(|link| link.index)
            .collect()
    };
    let (helo_points, lalo_points) = (authored(HELO_SPAWN_TYPE), authored(LALO_SPAWN_TYPE));
    let token_at = |index: u16, token: u32| spawns.point(index).is_some_and(|p| p.token == token);
    let mut helos = BTreeSet::new();
    let mut slots = BTreeSet::new();
    for row in &links.helo.points {
        let spawn_family = packed(&row.spawn_packed_id).map(|id| id >> 23);
        if !token_at(row.spawn_point_index, row.point_token)
            || row.slot >= V212_HELO_CAPACITY
            || !slots.insert(row.slot)
            // Server-created: no 0x800000 local flag.
            || packed(&row.object_id) != Some(V212_HELO_FAMILY << 24 | row.slot)
            || spawn_family != Some(V212_SPAWN_FAMILY << 1 | 1)
            || row.vehicle_type_token == 0
            || !helos.insert(row.spawn_point_index)
        {
            return Err(io::Error::other("domination_v212_helo_link_mismatch"));
        }
    }
    if helos.is_empty() || helos != helo_points {
        return Err(io::Error::other(
            "invalid_domination_v212_aircraft_coverage",
        ));
    }
    let mut lalos = BTreeSet::new();
    if !lalo_points.is_empty() {
        let lalo = links
            .lalo
            .as_ref()
            .ok_or_else(|| io::Error::other("domination_v212_lalo_server_link_unmapped"))?;
        if ![
            &lalo.native_witnesses_sha256,
            &lalo.registry_sha256,
            &lalo.authored_spawns_sha256,
        ]
        .into_iter()
        .all(|value| crate::retail_build::digest(value))
            || lalo.factory_class_gate == 0
        {
            return Err(mismatch());
        }
        for row in &lalo.points {
            let link = row.server_link.as_deref();
            if link.is_some_and(|link| V1_LALO_SERVER_LINKS.contains(&link)) {
                return Err(io::Error::other(
                    "domination_v212_lalo_v1_server_link_proof",
                ));
            }
            if !row.engine_verified || !link.is_some_and(|l| V212_LALO_SERVER_LINKS.contains(&l)) {
                return Err(io::Error::other(
                    "domination_v212_lalo_server_link_unmapped",
                ));
            }
            // The verdict must agree with the registry facts it names.
            let consistent = match link {
                Some("v212_absent_registry_returns_null") => row.registered_classes.is_none(),
                _ => row
                    .registered_classes
                    .as_ref()
                    .is_some_and(|classes| classes.len() == 1),
            };
            if !consistent
                || !token_at(row.spawn_point_index, row.point_token)
                || row.vehicle_type_token == 0
                || !lalos.insert(row.spawn_point_index)
            {
                return Err(io::Error::other("domination_v212_lalo_link_mismatch"));
            }
        }
    } else if links
        .lalo
        .as_ref()
        .is_some_and(|lalo| !lalo.points.is_empty())
    {
        return Err(io::Error::other(
            "invalid_domination_v212_aircraft_coverage",
        ));
    }
    if lalos != lalo_points || !helos.is_disjoint(&lalos) {
        return Err(io::Error::other(
            "invalid_domination_v212_aircraft_coverage",
        ));
    }
    Ok(AircraftPoints { helos, lalos })
}

#[cfg(test)]
#[path = "domination_aircraft_links_tests.rs"]
mod tests;
