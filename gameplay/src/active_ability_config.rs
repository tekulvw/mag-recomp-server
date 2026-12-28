//! Explicit external inputs for the retail command effect runtime.

use crate::{
    active_abilities::{Ability, CommandTable, Rules, Side},
    active_ability_effects::EffectRules,
    active_ability_engine::{AntiAir, Boundary, SensorObjective, Setup},
    active_ability_precision::PrecisionTarget,
    collision::CollisionWorld,
    objective_catalog::{NativeClass, Objective, ObjectiveCatalog},
    spawn_catalog::SpawnCatalog,
    structure_damage_world::Rule,
};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

const MAX_CONFIG_SIZE: u64 = 256 * 1024;
const MATERIAL_PROJECTION_PROVENANCE: &str =
    "Retail resource subpart material slots and original terrain roots";

/// Resolve the required map sidecar for a source gameplay provider. The
/// manifest can be relocated through an explicit absolute path.
pub fn manifest_path(
    explicit: Option<PathBuf>,
    provider: Option<&Path>,
    map_name: &str,
) -> io::Result<Option<PathBuf>> {
    if explicit.is_some() {
        return Ok(explicit);
    }
    let Some(provider) = provider else {
        return Ok(None);
    };
    if map_name.is_empty()
        || !map_name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(invalid("invalid_active_ability_sidecar_map_name"));
    }
    Ok(Some(provider.with_file_name(format!(
        "{map_name}--active-abilities.json"
    ))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    rules: PathBuf,
    effects: PathBuf,
    map_bindings: PathBuf,
    static_ray_receipt: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceMember {
    member: String,
    sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EffectMembers {
    cluster: SourceMember,
    sensor: SourceMember,
    #[serde(default)]
    precision_strike: Option<SourceMember>,
    #[serde(default)]
    guided_artillery: Option<SourceMember>,
    #[serde(default)]
    gas_bombardment: Option<SourceMember>,
    #[serde(default)]
    strafing_run: Option<SourceMember>,
    #[serde(default)]
    mortar_barrage: Option<SourceMember>,
    #[serde(default)]
    recon_uav: Option<SourceMember>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Faction {
    Green,
    Black,
    Red,
}

impl Faction {
    fn wire_id(self) -> u8 {
        match self {
            Self::Green => 0,
            Self::Black => 1,
            Self::Red => 2,
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct EffectRow {
    /// Left out by schema 3: a 2.12 table has one row per faction, which both
    /// sides use.
    #[serde(default)]
    side: Option<Side>,
    faction: Faction,
    rules: EffectRules,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Effects {
    schema_version: u32,
    application_id: u32,
    source_archive_sha256: String,
    source_members: EffectMembers,
    rows: Vec<EffectRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapSource {
    retail_elf_sha256: String,
    level_archive_sha256: String,
    level_clv_sha256: String,
    terrain_resource_bank_sha256: String,
    gameplay_objectives_sha256: String,
    qualified_objective_poses_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapBindings {
    schema_version: u32,
    application_id: u32,
    map_name: String,
    source: MapSource,
    boundary: Boundary,
    vertical_bounds: [f32; 2],
    aaa: Vec<AntiAir>,
    objectives: Vec<SensorObjective>,
    damage_triggers: Vec<Rule>,
    #[serde(default)]
    precision_targets: Vec<PrecisionTarget>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilterCount {
    root_filter_info: u32,
    child_filter_info: u32,
    mesh_count: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StaticRayReceipt {
    schema_version: u32,
    map_name: String,
    source_archive_sha256: String,
    source_clv_sha256: String,
    source_elf_sha256: String,
    source_world_sha256: String,
    source_assembly_sha256: String,
    source_root_inventory_sha256: String,
    world_sha256: String,
    world_y_bounds: [f32; 2],
    root_count: usize,
    source_mesh_count: usize,
    output_mesh_count: usize,
    reference_parent_root_count: usize,
    source_mesh_filter_counts: Vec<FilterCount>,
    #[serde(default)]
    material_projection: Option<StaticRayMaterialProjection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StaticRayMaterialProjection {
    provenance: String,
    compiled_slot_mesh_counts: BTreeMap<u8, usize>,
    terrain_mesh_count: usize,
}

impl StaticRayReceipt {
    fn validate_material_projection(&self) -> io::Result<()> {
        let Some(projection) = &self.material_projection else {
            return Ok(());
        };
        let output = projection.compiled_slot_mesh_counts.iter().try_fold(
            projection.terrain_mesh_count,
            |total, (&slot, &count)| {
                if (slot <= 26 || slot == 255) && count != 0 {
                    total.checked_add(count)
                } else {
                    None
                }
            },
        );
        if projection.provenance != MATERIAL_PROJECTION_PROVENANCE
            || projection.compiled_slot_mesh_counts.is_empty()
            || output != Some(self.output_mesh_count)
        {
            return Err(invalid(
                "active_ability_static_ray_material_projection_invalid",
            ));
        }
        Ok(())
    }
}

fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "active ability configuration requires an absolute path",
        ));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?
        .take(MAX_CONFIG_SIZE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CONFIG_SIZE {
        return Err(invalid("active_ability_input_too_large"));
    }
    Ok(bytes)
}

fn read<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    serde_json::from_slice(&read_bounded(path)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn decode_map_bindings(bytes: &[u8]) -> io::Result<MapBindings> {
    const REPROJECT: &str =
        "active_ability_map_bindings_require_reprojection (schema 2 with damage_triggers required)";
    let map: MapBindings = serde_json::from_slice(bytes).map_err(|error| {
        io::Error::new(io::ErrorKind::InvalidData, format!("{REPROJECT}: {error}"))
    })?;
    if !matches!(map.schema_version, 2 | 3) {
        return Err(invalid(REPROJECT));
    }
    if map.schema_version == 3
        && !serde_json::from_slice::<serde_json::Value>(bytes)
            .map_err(|_| invalid(REPROJECT))?["precision_targets"].is_array() {
        return Err(invalid("active_ability_map_bindings_require_precision_targets"));
    }
    Ok(map)
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn hash_ok(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The map bindings name the v1.0 engine, or the 2.12 engine together with
/// the map's pinned 2.12 level overlay and CLV.
fn map_names_one_build(map_name: &str, source: &MapSource) -> bool {
    use crate::retail_build::{V1, V212};
    source.retail_elf_sha256 == V1.engine
        || (source.retail_elf_sha256 == V212.engine
            && V212.names_level(
                map_name,
                &source.level_archive_sha256,
                &source.level_clv_sha256,
            ))
}

fn validate_sources(
    rules: &Rules,
    effects: &Effects,
    map: &MapBindings,
    scene: &StaticRayReceipt,
) -> io::Result<()> {
    // Schema 3 is the 2.12 table: its rules, its effects and its map bindings
    // go together, never with a v1.0 document.
    let v212 = effects.schema_version == 3;
    if v212 != (rules.command_table() == CommandTable::V212)
        || v212 != (map.source.retail_elf_sha256 == crate::retail_build::V212.engine)
        || (v212 && effects.source_archive_sha256 != crate::retail_build::V212.game_archive)
    {
        return Err(invalid("active_ability_inputs_mix_builds"));
    }
    if effects.rows.iter().any(|row| row.side.is_none() != v212) {
        return Err(invalid("active_ability_effect_side_invalid"));
    }
    if !matches!(effects.schema_version, 1..=3)
        || effects.application_id != 20231
        || effects.source_archive_sha256 != rules.source_archive_sha256
    {
        return Err(invalid("active_ability_effect_source_mismatch"));
    }
    if (effects.schema_version == 1 && effects.rows.len() != 12)
        || (effects.schema_version == 2 && (effects.rows.len() != 33 || map.schema_version != 3))
        || (v212 && (effects.rows.len() != 24 || map.schema_version != 3))
    {
        return Err(invalid("active_ability_effects_require_reprojection"));
    }
    for (ability, source) in [
        (Ability::ClusterBomb, Some(&effects.source_members.cluster)),
        (Ability::Sensor, Some(&effects.source_members.sensor)),
        (
            Ability::PrecisionStrike,
            effects.source_members.precision_strike.as_ref(),
        ),
        (
            Ability::GuidedArtillery,
            effects.source_members.guided_artillery.as_ref(),
        ),
        (
            Ability::GasBombardment,
            effects.source_members.gas_bombardment.as_ref(),
        ),
        (
            Ability::StrafingRun,
            effects.source_members.strafing_run.as_ref(),
        ),
        (
            Ability::MortarBarrage,
            effects.source_members.mortar_barrage.as_ref(),
        ),
        (Ability::ReconUav, effects.source_members.recon_uav.as_ref()),
    ] {
        let known = rules.command_table().abilities().contains(&ability);
        let Some(source) = source else {
            if effects.schema_version >= 2 && known {
                return Err(invalid("active_ability_platoon_effect_member_missing"));
            }
            continue;
        };
        let rule = rules
            .property(ability)
            .ok_or_else(|| invalid("active_ability_command_rule_missing"))?;
        if source.member.strip_prefix("/run/mag/ps3/") != Some(&rule.source_member)
            || source.sha256 != rule.source_sha256
        {
            return Err(invalid("active_ability_effect_member_mismatch"));
        }
    }
    if v212 {
        if effects.rows.iter().any(
            |row| matches!(&row.rules, EffectRules::Sensor(rules) if rules.detection_seconds.is_none()),
        ) {
            return Err(invalid("active_ability_detection_seconds_missing"));
        }
        if map
            .precision_targets
            .iter()
            .any(|row| row.position.is_none())
        {
            return Err(invalid(
                "active_ability_precision_target_positions_require_reprojection",
            ));
        }
    }
    if effects.schema_version == 2 && map.schema_version != 3 {
        return Err(invalid(
            "active_ability_platoon_map_bindings_require_reprojection",
        ));
    }
    if map.application_id != 20231
        || scene.schema_version != 1
        || !map_names_one_build(&map.map_name, &map.source)
        || scene.source_elf_sha256 != map.source.retail_elf_sha256
        || scene.map_name != map.map_name
        || scene.source_archive_sha256 != map.source.level_archive_sha256
        || scene.source_clv_sha256 != map.source.level_clv_sha256
        || scene.world_y_bounds != map.vertical_bounds
        || ![
            &map.source.level_archive_sha256,
            &map.source.level_clv_sha256,
            &map.source.terrain_resource_bank_sha256,
            &map.source.gameplay_objectives_sha256,
            &map.source.qualified_objective_poses_sha256,
            &scene.source_world_sha256,
            &scene.source_assembly_sha256,
            &scene.source_root_inventory_sha256,
            &scene.world_sha256,
        ]
        .into_iter()
        .all(|hash| hash_ok(hash))
    {
        return Err(invalid("active_ability_map_source_mismatch"));
    }
    let mut seen = BTreeSet::new();
    let meshes = scene
        .source_mesh_filter_counts
        .iter()
        .try_fold(0_usize, |count, row| {
            if row.root_filter_info >= 32
                || row.child_filter_info >= 32
                || row.mesh_count == 0
                || !seen.insert((row.root_filter_info, row.child_filter_info))
            {
                return None;
            }
            count.checked_add(row.mesh_count)
        });
    if meshes != Some(scene.source_mesh_count)
        || scene.root_count == 0
        || scene.root_count > scene.source_mesh_count
        || scene.output_mesh_count == 0
        || scene.output_mesh_count > scene.source_mesh_count
        || scene.reference_parent_root_count > scene.root_count
    {
        return Err(invalid("active_ability_static_ray_coverage_invalid"));
    }
    scene.validate_material_projection()
}

struct Loaded {
    setup: Setup,
    world_sha256: String,
    scene_mesh_count: usize,
    gameplay_objectives_sha256: String,
}

fn load_verified(path: &Path) -> io::Result<Loaded> {
    let mut manifest: Manifest = read(path)?;
    if manifest.format != "mag_active_abilities_v1" {
        return Err(invalid("invalid_active_ability_manifest"));
    }
    let directory = path
        .parent()
        .ok_or_else(|| invalid("active_ability_manifest_directory_missing"))?;
    for child in [
        &mut manifest.rules,
        &mut manifest.effects,
        &mut manifest.map_bindings,
        &mut manifest.static_ray_receipt,
    ] {
        crate::resources::resolve_manifest_path(directory, child)?;
    }
    let rules: Rules = read(&manifest.rules)?;
    rules.validate().map_err(invalid)?;
    let effects: Effects = read(&manifest.effects)?;
    let map = decode_map_bindings(&read_bounded(&manifest.map_bindings)?).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("{}: {error}", manifest.map_bindings.display()),
        )
    })?;
    let scene: StaticRayReceipt = read(&manifest.static_ray_receipt)?;
    validate_sources(&rules, &effects, &map, &scene)?;
    let effect_schema = effects.schema_version;
    let rows = effects
        .rows
        .into_iter()
        .flat_map(|row| match row.side {
            Some(side) => vec![(side, row)],
            None => vec![(Side::Attacker, row.clone()), (Side::Defender, row)],
        })
        .map(|(side, row)| {
            let (ability, delay) = (row.rules.ability(), row.rules.delay_ms());
            if rules.property(ability).map(|rule| rule.delay_ms) != Some(u64::from(delay)) {
                return Err(invalid("active_ability_effect_delay_mismatch"));
            }
            Ok((side, row.faction.wire_id(), ability, row.rules))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let setup = Setup {
        rules,
        map_name: map.map_name,
        boundary: map.boundary,
        vertical_bounds: scene.world_y_bounds,
        aaa: map.aaa,
        objectives: map.objectives,
        damage_triggers: map.damage_triggers,
        precision_targets: map.precision_targets,
        effects: rows,
    };
    setup.validate().map_err(invalid)?;
    if effect_schema == 2 && setup.effects.len() != 33 {
        return Err(invalid("incomplete_active_ability_platoon_effects"));
    }
    require_precision_targets(&setup.precision_targets, effect_schema >= 2)?;
    Ok(Loaded {
        setup,
        world_sha256: scene.world_sha256,
        scene_mesh_count: scene.output_mesh_count,
        gameplay_objectives_sha256: map.source.gameplay_objectives_sha256,
    })
}

/// Load and validate the explicit manifest and its source-bound inputs.
pub fn load(path: impl AsRef<Path>) -> io::Result<Setup> {
    Ok(load_verified(path.as_ref())?.setup)
}

/// Validate against the specific preloaded collision and objective catalogs. No
/// file reads are needed to install the setup during formation selection.
pub fn load_for_catalogs(
    path: &Path,
    spawns: &SpawnCatalog,
    collision: &CollisionWorld,
    objectives: &ObjectiveCatalog,
    objective_path: &Path,
) -> io::Result<Setup> {
    let loaded = load_verified(path)?;
    let setup = loaded.setup;
    if !setup.damage_triggers.is_empty() && spawns.match_profile().game_type != 2 {
        return Err(invalid(
            "structure_damage_requires_native_domination_objective_lifecycle",
        ));
    }
    if setup.map_name != spawns.map_name()
        || !matches!(spawns.match_profile().game_type, 1 | 2)
        || collision.metadata().map_name != setup.map_name
        || collision.stats().triangles == 0
        || collision.stats().instances != loaded.scene_mesh_count
        || collision.source_sha256() != loaded.world_sha256
    {
        return Err(invalid("active_ability_world_binding_mismatch"));
    }
    if format!("{:x}", Sha256::digest(read_bounded(objective_path)?))
        != loaded.gameplay_objectives_sha256
    {
        return Err(invalid("active_ability_objective_source_mismatch"));
    }
    let indices: BTreeSet<_> = objectives.bound_objects().map(|(_, index)| index).collect();
    let mut seen = BTreeSet::new();
    if setup.aaa.is_empty()
        || setup
            .aaa
            .iter()
            .any(|row| !indices.contains(&row.object_index))
        || setup
            .objectives
            .iter()
            .any(|row| !indices.contains(&row.object_index) || !seen.insert(row.object_index))
    {
        return Err(invalid("active_ability_objective_binding_mismatch"));
    }
    validate_precision_bindings(
        &setup.precision_targets,
        &objectives.objects,
        spawns.match_profile().game_type,
        setup.has_platoon_effects(),
    )?;
    validate_damage_trigger_bindings(&setup.damage_triggers, &objectives.objects)?;
    Ok(setup)
}

fn require_precision_targets(targets: &[PrecisionTarget], required: bool) -> io::Result<()> {
    if required && targets.is_empty() {
        return Err(invalid(
            "active_ability_precision_target_inventory_required",
        ));
    }
    Ok(())
}

fn validate_precision_bindings(
    targets: &[PrecisionTarget],
    objectives: &[Objective],
    game_type: i8,
    required: bool,
) -> io::Result<()> {
    require_precision_targets(targets, required)?;
    if targets.is_empty() {
        return Ok(());
    }

    let supplied: BTreeMap<_, _> = targets
        .iter()
        .map(|row| (row.object_index, row.team))
        .collect();
    let mut checked = 0;
    for objective in objectives {
        let row = supplied.get(&objective.object_index);
        let eligible = objective.native_class == Some(NativeClass::Structural)
            && objective
                .reward
                .as_ref()
                .is_none_or(|reward| reward.category != 0);
        // The current typed Domination catalogs include every Structural slot.
        // Where they omit category metadata, nonzero membership comes from the
        // authored projection. Acquisition's minimal catalogs can confirm slot
        // identity but leave the classification inventory to the projection.
        if game_type == 2 && eligible != row.is_some() {
            return Err(invalid("active_ability_precision_target_binding_mismatch"));
        }
        let Some(&team) = row else {
            continue;
        };
        let teams = [
            objective.scoring.as_ref().map(|rule| rule.owner_team),
            objective.demolition.as_ref().map(|rule| rule.owner_team),
            objective.repair.as_ref().map(|rule| rule.owner_team),
        ];
        if team > 1
            || (objective.native_class.is_some() && !eligible)
            || (game_type == 2 && teams.iter().all(Option::is_none))
            || teams.into_iter().flatten().any(|owner| owner != team)
        {
            return Err(invalid("active_ability_precision_target_binding_mismatch"));
        }
        checked += 1;
    }
    if checked != targets.len() {
        return Err(invalid("active_ability_precision_target_binding_mismatch"));
    }
    Ok(())
}

fn validate_damage_trigger_bindings(rules: &[Rule], objectives: &[Objective]) -> io::Result<()> {
    for rule in rules {
        if !objectives.iter().any(|objective| {
            objective.object_index == rule.object_index
                && objective.native_class == Some(NativeClass::Structural)
                && objective
                    .demolition
                    .as_ref()
                    .is_some_and(|demolition| rule.trigger_index < demolition.trigger_count)
        }) {
            return Err(invalid("active_ability_damage_trigger_binding_mismatch"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn portable_ability_manifest_reaches_relative_child_file() {
        let dir = std::env::temp_dir().join(format!("mag-portable-ability-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("resources")).unwrap();
        std::fs::write(dir.join("resources/rules.json"), b"not a JSON document").unwrap();
        let path = dir.join("manifest.json");
        let mut manifest = json!({"format":"mag_active_abilities_v1", "rules":"resources/rules.json",
            "effects":"resources/effects.json", "map_bindings":"resources/bindings.json",
            "static_ray_receipt":"resources/scene.json"});
        std::fs::write(&path, manifest.to_string()).unwrap();
        let reached = load(&path).err().unwrap().kind();
        manifest["rules"] = json!("resources/missing.json");
        std::fs::write(&path, manifest.to_string()).unwrap();
        let missing = load(&path).err().unwrap().kind();
        for rejected in ["", "../rules.json"] {
            manifest["rules"] = json!(rejected);
            std::fs::write(&path, manifest.to_string()).unwrap();
            assert_eq!(
                load(&path).err().unwrap().kind(),
                io::ErrorKind::InvalidInput
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(reached, io::ErrorKind::InvalidData);
        assert_eq!(missing, io::ErrorKind::NotFound);
    }

    #[test]
    fn static_ray_receipt_checks_optional_native_material_inventory() {
        let digest = "a".repeat(64);
        let mut receipt = json!({
            "schema_version":1, "map_name":"synthetic",
            "source_archive_sha256":digest, "source_clv_sha256":digest,
            "source_elf_sha256":digest, "source_world_sha256":digest,
            "source_assembly_sha256":digest, "source_root_inventory_sha256":digest,
            "world_sha256":digest, "world_y_bounds":[0.,100.],
            "root_count":1, "source_mesh_count":4, "output_mesh_count":3,
            "reference_parent_root_count":0, "source_mesh_filter_counts":[],
        });
        let validate = |receipt| {
            serde_json::from_value::<StaticRayReceipt>(receipt)
                .unwrap()
                .validate_material_projection()
        };
        assert!(validate(receipt.clone()).is_ok());

        let valid = json!({
            "provenance":MATERIAL_PROJECTION_PROVENANCE,
            "compiled_slot_mesh_counts":{"1":1,"255":1},
            "terrain_mesh_count":1,
        });
        receipt["material_projection"] = valid.clone();
        assert!(validate(receipt.clone()).is_ok());
        for (field, value) in [
            ("provenance", json!("unknown receipt")),
            ("compiled_slot_mesh_counts", json!({"27":2})),
            ("compiled_slot_mesh_counts", json!({"1":2,"255":0})),
            ("terrain_mesh_count", json!(2)),
        ] {
            let mut invalid = valid.clone();
            invalid[field] = value;
            receipt["material_projection"] = invalid;
            assert!(validate(receipt.clone()).is_err());
        }
    }

    fn map_bindings_fixture(version: u32) -> serde_json::Value {
        json!({
            "schema_version": version,
            "application_id": 20231,
            "map_name": "synthetic",
            "source": {
                "retail_elf_sha256": "synthetic",
                "level_archive_sha256": "synthetic",
                "level_clv_sha256": "synthetic",
                "terrain_resource_bank_sha256": "synthetic",
                "gameplay_objectives_sha256": "synthetic",
                "qualified_objective_poses_sha256": "synthetic"
            },
            "boundary": {"min_x": 0.0, "max_x": 1.0, "min_z": 0.0, "max_z": 1.0},
            "vertical_bounds": [0.0, 1.0],
            "aaa": [],
            "objectives": []
        })
    }

    #[test]
    fn legacy_map_bindings_require_reprojection() {
        for version in [1, 2] {
            let error =
                decode_map_bindings(&map_bindings_fixture(version).to_string().into_bytes())
                    .err()
                    .expect("missing damage triggers must require reprojection");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(error.to_string().contains("require_reprojection"));
        }
        let mut map = map_bindings_fixture(1);
        map["damage_triggers"] = json!([]);
        let error = decode_map_bindings(&map.to_string().into_bytes())
            .err()
            .unwrap();
        assert!(error.to_string().contains("require_reprojection"));
    }

    #[test]
    fn schema_two_allows_an_explicit_empty_trigger_list() {
        let mut map = map_bindings_fixture(2);
        map["damage_triggers"] = json!([]);
        let decoded = decode_map_bindings(&map.to_string().into_bytes()).unwrap();
        assert!(decoded.damage_triggers.is_empty());
    }

    #[test]
    fn precision_inventory_matches_typed_domination_roster_and_teams() {
        let mut catalog = crate::objective_control::trigger_box_tests::native_catalog();
        let first = catalog["objects"][1].clone();
        let mut second = first.clone();
        second["object_index"] = json!(12);
        second["token"] = json!("0x000000fe");
        second["scoring"] = json!({"owner_team":1,"activation_score":0,"deactivation_score":0});
        second.as_object_mut().unwrap().remove("demolition");
        let mut category_zero = first.clone();
        category_zero["object_index"] = json!(13);
        category_zero["token"] = json!("0x000000ff");
        category_zero["reward"] = json!({"category":0,"subtype":1,"demolition":true});
        let objects = catalog["objects"].as_array_mut().unwrap();
        objects.extend([second, category_zero]);
        let objectives: Vec<Objective> =
            serde_json::from_value(catalog["objects"].clone()).unwrap();

        let first = PrecisionTarget {
            object_index: 11,
            team: 1,
            position: None,
        };
        let second = PrecisionTarget {
            object_index: 12,
            team: 1,
            position: None,
        };
        let complete = [first, second];
        assert!(validate_precision_bindings(&complete, &objectives, 2, true).is_ok());
        assert!(validate_precision_bindings(&[], &objectives, 2, false).is_ok());
        for wrong in [
            vec![],
            vec![first],
            vec![first, PrecisionTarget { team: 0, ..second }],
            vec![
                first,
                second,
                PrecisionTarget {
                    object_index: 10,
                    team: 1,
                    position: None,
                },
            ],
            vec![
                first,
                second,
                PrecisionTarget {
                    object_index: 13,
                    team: 1,
                    position: None,
                },
            ],
            vec![
                first,
                second,
                PrecisionTarget {
                    object_index: 14,
                    team: 1,
                    position: None,
                },
            ],
        ] {
            assert!(validate_precision_bindings(&wrong, &objectives, 2, true).is_err());
        }
    }

    #[test]
    fn precision_acquisition_requires_a_nonempty_bound_inventory() {
        let objects: Vec<Objective> = serde_json::from_value(json!([
            {"token":"0x00000001","object_index":1,"initial_state":0},
            {"token":"0x00000002","object_index":2,"initial_state":0}
        ]))
        .unwrap();
        let target = PrecisionTarget {
            object_index: 2,
            team: 1,
            position: None,
        };
        assert!(validate_precision_bindings(&[target], &objects, 1, true).is_ok());
        assert!(validate_precision_bindings(&[], &objects, 1, false).is_ok());
        assert!(validate_precision_bindings(&[], &objects, 1, true).is_err());
        assert!(
            validate_precision_bindings(
                &[PrecisionTarget {
                    object_index: 3,
                    ..target
                }],
                &objects,
                1,
                true
            )
            .is_err()
        );
    }

    #[test]
    fn triggers_bind_only_to_structural_demolition_slots() {
        let mut map = map_bindings_fixture(2);
        map["damage_triggers"] = json!([{
            "object_index": 11, "trigger_index": 0, "trigger_type": 4,
            "start_active": true, "damage_threshold": 60.0, "position": [1.0, 2.0, 3.0],
            "box": {"centre": [1.0, 2.0, 3.0], "half_extents": [1.0, 1.0, 1.0],
                    "axes": [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]}
        }]);
        let map = decode_map_bindings(&map.to_string().into_bytes()).unwrap();
        let mut objective: Objective = serde_json::from_value(json!({
            "token": "0x00000001", "object_index": 11, "initial_state": 0, "native_class": "structural",
            "demolition": {"trigger_count": 1, "owner_team": 0, "arm_ms": 1, "detonate_ms": 1,
                "defuse_ms": 1, "can_defuse": true, "activation_score": 0, "deactivation_score": 0,
                "position": [1.0, 2.0, 3.0], "maximum_distance_m": 1.0, "distance_policy": "synthetic"}
        })).unwrap();
        let rules = &map.damage_triggers;
        assert!(validate_damage_trigger_bindings(rules, std::slice::from_ref(&objective)).is_ok());
        assert!(validate_damage_trigger_bindings(rules, &[]).is_err());
        objective.native_class = Some(NativeClass::SecureHold);
        assert!(validate_damage_trigger_bindings(rules, std::slice::from_ref(&objective)).is_err());
        objective.native_class = Some(NativeClass::Structural);
        objective.demolition.as_mut().unwrap().trigger_count = 0;
        assert!(validate_damage_trigger_bindings(rules, std::slice::from_ref(&objective)).is_err());
    }
}

#[cfg(test)]
mod build_tests {
    use super::*;
    use crate::retail_build::{V1, V212};

    #[test]
    fn map_bindings_name_the_v1_engine_or_a_v212_level_on_the_v212_engine() {
        let source = |engine: &str, archive: &str, clv: &str| MapSource {
            retail_elf_sha256: engine.into(),
            level_archive_sha256: archive.into(),
            level_clv_sha256: clv.into(),
            terrain_resource_bank_sha256: String::new(),
            gameplay_objectives_sha256: String::new(),
            qualified_objective_poses_sha256: String::new(),
        };
        let (voz, level, clv) = (
            "mag_voz_final",
            "4fb4c866e0597849baa086aa34edcfb864d5072630d82237f6bfc537fadac72e",
            "7c881beb633167fff39caef4a5dc968e4f9f822313f73ec35838c5b22a347b88",
        );
        let other = "a".repeat(64);
        assert!(map_names_one_build(voz, &source(V1.engine, &other, &other)));
        assert!(map_names_one_build(voz, &source(V212.engine, level, clv)));
        assert!(!map_names_one_build(voz, &source(V212.engine, &other, clv)));
        assert!(!map_names_one_build(
            voz,
            &source(V212.engine, level, &other)
        ));
        assert!(!map_names_one_build(
            "mag_baku_final",
            &source(V212.engine, level, clv)
        ));
        assert!(!map_names_one_build(voz, &source(&other, level, clv)));
    }

    /// Invented tuning under the 2.12 identities, one document per role.
    fn v212_documents() -> [serde_json::Value; 4] {
        use serde_json::json;
        let digest = "a".repeat(64);
        let (level, clv) = (
            "4fb4c866e0597849baa086aa34edcfb864d5072630d82237f6bfc537fadac72e",
            "7c881beb633167fff39caef4a5dc968e4f9f822313f73ec35838c5b22a347b88",
        );
        let shells = json!({"delay_ms":12,"damage_delay_ms":1,"interval_ms":2,"count":2,
            "scatter_radius":1.,"damage":3.,"inner_radius":1.,"inner_scale":0.5,
            "outer_radius":2.,"outer_scale":0.});
        let falloff =
            json!({"outer_radius":2.,"outer_scale":0.,"inner_radius":1.,"inner_scale":0.5});
        let tables = [
            ("ClusterBomb", "cluster", json!({"cluster":shells})),
            (
                "MortarBarrage",
                "mortar_barrage",
                json!({"mortar_barrage":shells}),
            ),
            (
                "PrecisionStrike",
                "precision_strike",
                json!({"precision_strike":{"delay_ms":12}}),
            ),
            (
                "Sensor",
                "sensor",
                json!({"sensor":{"delay_ms":12,"duration_ms":9,"attacker_radius":3.,
                "defender_radius":4.,"speed_threshold":0.,"detection_seconds":2.}}),
            ),
            (
                "ReconUav",
                "recon_uav",
                json!({"recon_uav":{"delay_ms":12,"duration_ms":9,"radius":3.,
                "speed_threshold":0.,"detection_seconds":2.}}),
            ),
            (
                "GasBombardment",
                "gas_bombardment",
                json!({"gas_bombardment":{"delay_ms":12,"damage_delay_ms":1,
                "duration_ms":9,"interval_ms":2,"num_bomblets":2,"bomblet_damage":1.,"bomblet":falloff,
                "gas_damage_per_second":1.,"gas":falloff}}),
            ),
            (
                "StrafingRun",
                "strafing_run",
                json!({"strafing_run":{"delay_ms":12,"damage_delay_ms":1,"duration_ms":9,
                "interval_ms":2,"strafe_length":4.,"deviation_radius":1.,"bomblet_damage":1.,
                "bomblet":falloff}}),
            ),
            (
                "GuidedArtillery",
                "guided_artillery",
                json!({"guided_artillery":{"delay_ms":12,"damage_delay_ms":1,"effective_radius":4.}}),
            ),
        ];
        let modes: Vec<_> = [64, 128, 256]
            .iter()
            .flat_map(|players| {
                ["attacker", "defender"].map(|side| {
                    json!({"players":players,"side":side,"squad":["MortarBarrage"],
                        "platoon":["Sensor"],"strategic":[]})
                })
            })
            .collect();
        let commands: Vec<_> = tables
            .iter()
            .map(|(ability, member, _)| {
                json!({"ability":ability,"source_member":member,"source_sha256":digest,
                    "cooldown_ms":100,"delay_ms":12})
            })
            .collect();
        let members: serde_json::Map<_, _> = tables
            .iter()
            .map(|(_, member, _)| {
                let source = json!({"member":format!("/run/mag/ps3/{member}"),"sha256":digest});
                ((*member).to_owned(), source)
            })
            .collect();
        let rows: Vec<_> = tables
            .iter()
            .flat_map(|(_, _, rules)| {
                ["green", "black", "red"].map(|faction| json!({"faction":faction,"rules":rules}))
            })
            .collect();
        [
            json!({"schema_version":2,"application_id":20231,"rules_sha256":digest,
                "source_archive_sha256":V212.game_archive,"global_source_member":"synthetic",
                "global_source_sha256":digest,"command_global_cooldown_ms":10,
                "strategic_global_cooldown_ms":10,"authority":{"effects":false,
                "target_validation":false,"ability_replication":false},"modes":modes,
                "commands":commands,"strategic":[]}),
            json!({"schema_version":3,"application_id":20231,
                "source_archive_sha256":V212.game_archive,"source_members":members,"rows":rows}),
            json!({"schema_version":3,"application_id":20231,"map_name":"mag_voz_final",
                "source":{"retail_elf_sha256":V212.engine,"level_archive_sha256":level,
                    "level_clv_sha256":clv,"terrain_resource_bank_sha256":digest,
                    "gameplay_objectives_sha256":digest,"qualified_objective_poses_sha256":digest},
                "boundary":{"min_x":0.,"max_x":1.,"min_z":0.,"max_z":1.},"vertical_bounds":[0.,1.],
                "aaa":[],"objectives":[],"damage_triggers":[],
                "precision_targets":[{"object_index":1,"team":1,"position":[0.5,0.5,0.5]}]}),
            json!({"schema_version":1,"map_name":"mag_voz_final","source_archive_sha256":level,
                "source_clv_sha256":clv,"source_elf_sha256":V212.engine,
                "source_world_sha256":digest,"source_assembly_sha256":digest,
                "source_root_inventory_sha256":digest,"world_sha256":digest,
                "world_y_bounds":[0.,1.],"root_count":1,"source_mesh_count":1,
                "output_mesh_count":1,"reference_parent_root_count":0,
                "source_mesh_filter_counts":[{"root_filter_info":1,"child_filter_info":1,
                    "mesh_count":1}]}),
        ]
    }

    fn load_documents(name: &str, documents: &[serde_json::Value; 4]) -> io::Result<Setup> {
        let dir =
            std::env::temp_dir().join(format!("mag-v212-ability-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut manifest = serde_json::json!({"format":"mag_active_abilities_v1"});
        for (role, document) in ["rules", "effects", "map_bindings", "static_ray_receipt"]
            .iter()
            .zip(documents)
        {
            std::fs::write(dir.join(format!("{role}.json")), document.to_string()).unwrap();
            manifest[*role] = serde_json::json!(format!("{role}.json"));
        }
        let path = dir.join("manifest.json");
        std::fs::write(&path, manifest.to_string()).unwrap();
        let loaded = load(&path);
        std::fs::remove_dir_all(dir).unwrap();
        loaded
    }

    #[test]
    fn a_212_faction_row_serves_both_sides() {
        let setup = load_documents("whole", &v212_documents()).unwrap();
        assert_eq!(setup.effects.len(), 48);
        for side in [Side::Attacker, Side::Defender] {
            assert!(setup.effects.iter().any(|(s, faction, ability, _)| {
                *s == side && *faction == 2 && *ability == Ability::MortarBarrage
            }));
        }
    }

    #[test]
    fn a_212_ability_setup_takes_nothing_from_v1() {
        let refused = |name: &str, change: fn(&mut [serde_json::Value; 4])| {
            let mut documents = v212_documents();
            change(&mut documents);
            load_documents(name, &documents).unwrap_err().to_string()
        };
        const MIXED: &str = "active_ability_inputs_mix_builds";
        assert_eq!(
            refused("archive", |d| {
                for document in &mut d[..2] {
                    document["source_archive_sha256"] = V1.game_archive.into();
                }
            }),
            MIXED
        );
        assert_eq!(
            refused("engine", |d| d[2]["source"]["retail_elf_sha256"] =
                V1.engine.into()),
            MIXED
        );
        assert_eq!(
            refused("effects", |d| d[1]["schema_version"] = 2.into()),
            MIXED
        );
        // What v1.0 leaves to its program, the 2.12 documents must say.
        assert_eq!(
            refused("hold", |d| {
                for row in d[1]["rows"].as_array_mut().unwrap() {
                    if let Some(sensor) = row["rules"].get_mut("sensor") {
                        sensor.as_object_mut().unwrap().remove("detection_seconds");
                    }
                }
            }),
            "active_ability_detection_seconds_missing"
        );
        assert_eq!(
            refused("position", |d| {
                let target = &mut d[2]["precision_targets"][0];
                target.as_object_mut().unwrap().remove("position");
            }),
            "active_ability_precision_target_positions_require_reprojection"
        );
        assert_eq!(
            refused("side", |d| d[1]["rows"][0]["side"] = "attacker".into()),
            "active_ability_effect_side_invalid"
        );
        assert_eq!(
            refused("row", |d| {
                d[1]["rows"].as_array_mut().unwrap().pop();
            }),
            "active_ability_effects_require_reprojection"
        );
        assert_eq!(
            refused("member", |d| {
                d[1]["source_members"]
                    .as_object_mut()
                    .unwrap()
                    .remove("recon_uav");
            }),
            "active_ability_platoon_effect_member_missing"
        );
    }
}
