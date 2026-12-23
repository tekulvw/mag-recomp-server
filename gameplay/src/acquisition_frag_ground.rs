//! Source-bound retail Ground frag damage areas and overlap roots.
//!
//! `mag_<mode>_frag_ground_areas_v1` carries v1.0 thresholds and the v1.0
//! wheel overlap proof; `_v2` carries the 2.12 hit-area rule, each variant's
//! areas (`vehicle_hit_areas`) and the 2.12 overlap-roots proof.
use crate::{
    acquisition_volume_damage::{Target, TargetKey, TargetKind},
    dynamic_collision::{self, Geometry, Pose},
    dynamic_collision_runtime::RuntimeBindings,
    ground_vehicles::{self, Creation},
    vehicle_hit_areas::{
        self, AreaFields, Areas, Class, Exact, HitArea, Rule, RuleDocument, Zones,
    },
};
use serde::Deserialize;
use std::collections::BTreeSet;

const ROLES: [u8; 3] = [3, 7, 9];

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub(crate) enum Scope {
    #[serde(rename = "mag_acquisition_frag_ground_areas_v1")]
    Acquisition,
    #[serde(rename = "mag_domination_frag_ground_areas_v1")]
    Domination,
}

impl Scope {
    fn roles(self) -> &'static [u8] {
        match self {
            Self::Acquisition => &ROLES,
            Self::Domination => &[3, 7],
        }
    }

    fn placement_counts(self) -> [usize; 3] {
        match self {
            Self::Acquisition => [4, 8, 4],
            Self::Domination => [8, 8, 0],
        }
    }

    fn v212_schema(self) -> &'static str {
        match self {
            Self::Acquisition => "mag_acquisition_frag_ground_areas_v2",
            Self::Domination => "mag_domination_frag_ground_areas_v2",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Catalog {
    schema: Scope,
    rule: Rule,
    source: Source,
    variants: Vec<Variant>,
}

#[derive(Clone, Debug)]
struct Source {
    retail_elf_sha256: String,
    retail_main_sha256: String,
    dynamic_catalog_sha256: String,
}

#[derive(Clone, Debug)]
struct Variant {
    spawn_type: u8,
    vehicle_type_token: u32,
    faction: u8,
    template: String,
    chassis_root: String,
    wheel_root: String,
    zones: Zones,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Catalog {
    schema: Scope,
    source: V1Source,
    variants: Vec<V1Variant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Source {
    retail_elf_sha256: String,
    retail_main_sha256: String,
    dynamic_catalog_sha256: String,
    bounds_proof_sha256: String,
    wheel_overlap_proof_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Variant {
    spawn_type: u8,
    vehicle_type_token: u32,
    faction: u8,
    template: String,
    packfile_sha256: String,
    rear_threshold_z: f32,
    front_threshold_z: f32,
    chassis_root: String,
    wheel_root: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V2Catalog {
    #[serde(rename = "schema")]
    _schema: String,
    source_set: String,
    source: V2Source,
    hit_area_rule: RuleDocument,
    variants: Vec<V2Variant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V2Source {
    retail_elf_sha256: String,
    retail_main_sha256: String,
    retail_game_sha256: String,
    dynamic_catalog_sha256: String,
    dynamic_sources_sha256: String,
    chassis_bounds_sha256: String,
    native_witnesses_sha256: String,
    overlap_roots_proof_sha256: String,
}

#[derive(Deserialize)]
struct V2Variant {
    spawn_type: u8,
    vehicle_type_token: u32,
    faction: u8,
    template: String,
    packfile_sha256: String,
    chassis_root: String,
    wheel_root: String,
    #[serde(flatten)]
    areas: Exact<AreaFields>,
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Every role of the scope once per faction, in (role, faction) order, with
/// valid rows and one distinct token per role.
fn check_rows<'a>(
    scope: Scope,
    rows: impl Iterator<Item = (u8, u32, u8, &'a str, &'a str, &'a str, bool)> + Clone,
) -> Result<(), &'static str> {
    let mut templates = BTreeSet::new();
    if !rows.clone().map(|row| (row.0, row.2)).eq(scope
        .roles()
        .iter()
        .copied()
        .flat_map(|role| (0..3).map(move |faction| (role, faction))))
        || rows
            .clone()
            .any(|(_, token, _, template, chassis, wheel, valid)| {
                token == 0
                    || !templates.insert(template)
                    || !vehicle_hit_areas::valid_template(template)
                    || !valid
                    || chassis != "chassis"
                    || wheel != "wheel"
            })
    {
        return Err("invalid_acquisition_frag_ground_areas");
    }
    let tokens: Vec<u32> = rows.map(|row| row.1).collect();
    let mut seen = BTreeSet::new();
    for chunk in tokens.as_chunks::<3>().0 {
        if !seen.insert(chunk[0]) || chunk.iter().any(|token| *token != chunk[0]) {
            return Err("invalid_acquisition_frag_ground_role");
        }
    }
    Ok(())
}

impl Catalog {
    pub(crate) fn from_bytes(raw: &[u8]) -> Result<Self, &'static str> {
        Self::from_bytes_for(raw, Scope::Acquisition)
    }

    pub(crate) fn from_bytes_for(raw: &[u8], scope: Scope) -> Result<Self, &'static str> {
        if raw.len() > 16 * 1024 {
            return Err("acquisition_frag_ground_areas_limit");
        }
        let invalid = "invalid_acquisition_frag_ground_areas";
        let value: serde_json::Value = serde_json::from_slice(raw).map_err(|_| invalid)?;
        if [Scope::Acquisition, Scope::Domination]
            .iter()
            .any(|scope| value["schema"] == scope.v212_schema())
        {
            if value["schema"] != scope.v212_schema() {
                return Err(invalid);
            }
            return Self::from_v2(value, scope);
        }
        let mut catalog: V1Catalog = serde_json::from_value(value).map_err(|_| invalid)?;
        catalog
            .variants
            .sort_by_key(|row| (row.spawn_type, row.faction));
        let source = &catalog.source;
        if catalog.schema != scope
            || ![
                &source.retail_elf_sha256,
                &source.retail_main_sha256,
                &source.dynamic_catalog_sha256,
                &source.bounds_proof_sha256,
                &source.wheel_overlap_proof_sha256,
            ]
            .into_iter()
            .all(|value| digest(value))
        {
            return Err(invalid);
        }
        check_rows(
            scope,
            catalog.variants.iter().map(|row| {
                (
                    row.spawn_type,
                    row.vehicle_type_token,
                    row.faction,
                    row.template.as_str(),
                    row.chassis_root.as_str(),
                    row.wheel_root.as_str(),
                    digest(&row.packfile_sha256)
                        && Zones::v1(row.rear_threshold_z, row.front_threshold_z).is_ok(),
                )
            }),
        )?;
        let variants = catalog
            .variants
            .into_iter()
            .map(|row| {
                Ok(Variant {
                    spawn_type: row.spawn_type,
                    vehicle_type_token: row.vehicle_type_token,
                    faction: row.faction,
                    zones: Zones::v1(row.rear_threshold_z, row.front_threshold_z)
                        .map_err(|()| invalid)?,
                    template: row.template,
                    chassis_root: row.chassis_root,
                    wheel_root: row.wheel_root,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        let source = catalog.source;
        Ok(Self {
            schema: scope,
            rule: Rule::V1,
            source: Source {
                retail_elf_sha256: source.retail_elf_sha256,
                retail_main_sha256: source.retail_main_sha256,
                dynamic_catalog_sha256: source.dynamic_catalog_sha256,
            },
            variants,
        })
    }

    /// The 2.12 form: every variant is a Ground vehicle under the rule.
    fn from_v2(value: serde_json::Value, scope: Scope) -> Result<Self, &'static str> {
        let invalid = "invalid_acquisition_frag_ground_areas";
        let mut catalog: V2Catalog = serde_json::from_value(value).map_err(|_| invalid)?;
        let source = &catalog.source;
        vehicle_hit_areas::validate_v212_catalog(
            &catalog.source_set,
            &source.retail_elf_sha256,
            &source.retail_main_sha256,
            &source.retail_game_sha256,
            &[
                &source.dynamic_catalog_sha256,
                &source.dynamic_sources_sha256,
                &source.chassis_bounds_sha256,
                &source.native_witnesses_sha256,
                &source.overlap_roots_proof_sha256,
            ],
            &catalog.hit_area_rule,
        )?;
        catalog
            .variants
            .sort_by_key(|row| (row.spawn_type, row.faction));
        check_rows(
            scope,
            catalog.variants.iter().map(|row| {
                (
                    row.spawn_type,
                    row.vehicle_type_token,
                    row.faction,
                    row.template.as_str(),
                    row.chassis_root.as_str(),
                    row.wheel_root.as_str(),
                    digest(&row.packfile_sha256),
                )
            }),
        )?;
        let rule = &catalog.hit_area_rule;
        let variants = catalog
            .variants
            .iter()
            .map(|row| {
                Ok(Variant {
                    spawn_type: row.spawn_type,
                    vehicle_type_token: row.vehicle_type_token,
                    faction: row.faction,
                    template: row.template.clone(),
                    chassis_root: row.chassis_root.clone(),
                    wheel_root: row.wheel_root.clone(),
                    zones: Zones::V212(Areas::new(row.areas.exact()?, rule, Class::Ground)?),
                })
            })
            .collect::<Result<_, &'static str>>()?;
        let source = catalog.source;
        Ok(Self {
            schema: scope,
            rule: Rule::V212,
            source: Source {
                retail_elf_sha256: source.retail_elf_sha256,
                retail_main_sha256: source.retail_main_sha256,
                dynamic_catalog_sha256: source.dynamic_catalog_sha256,
            },
            variants,
        })
    }

    pub(crate) fn validate_main(&self, main: &str) -> Result<(), &'static str> {
        if self.source.retail_main_sha256 != main {
            return Err("acquisition_frag_ground_area_source_mismatch");
        }
        Ok(())
    }

    pub(crate) fn validate(
        &self,
        native_elf: &str,
        ground: &ground_vehicles::Catalog,
    ) -> Result<(), &'static str> {
        if self.source.retail_elf_sha256 != native_elf {
            return Err("acquisition_frag_ground_area_source_mismatch");
        }
        let mut counts = [0; 3];
        for creation in ground.creations() {
            let source = ground
                .vehicle_source(creation.index)
                .ok_or("acquisition_frag_ground_area_role_unbound")?;
            let row = self.variant(creation)?;
            if source.spawn_type != row.spawn_type
                || source.vehicle_type_token != row.vehicle_type_token
            {
                return Err("acquisition_frag_ground_area_role_unbound");
            }
            let role = ROLES
                .iter()
                .position(|&role| role == row.spawn_type)
                .ok_or("acquisition_frag_ground_area_role_unbound")?;
            counts[role] += 1;
        }
        // v1.0 places a fixed roster; 2.12 counts come from the census-bound
        // ground sources, so every vehicle only has to bind.
        if self.rule == Rule::V1 && counts != self.schema.placement_counts() {
            return Err("acquisition_frag_ground_area_role_unbound");
        }
        Ok(())
    }

    pub(crate) fn validate_dynamic_parts(
        &self,
        catalog: &dynamic_collision::Catalog,
        bindings: &RuntimeBindings,
        ground: &ground_vehicles::Catalog,
    ) -> Result<(), &'static str> {
        if self.source.dynamic_catalog_sha256 != catalog.fingerprint() {
            return Err("acquisition_frag_ground_dynamic_source_mismatch");
        }
        for creation in ground.creations() {
            self.variant(creation)?;
        }
        for row in &self.variants {
            let mut matching = bindings.vehicles.iter().filter(|source| {
                source.vehicle_type_token == row.vehicle_type_token && source.faction == row.faction
            });
            if matching
                .next()
                .is_none_or(|source| source.template != row.template)
                || matching.next().is_some()
            {
                return Err("acquisition_frag_ground_dynamic_template_mismatch");
            }
            let target = Target {
                key: TargetKey {
                    id: 1,
                    generation: 1,
                },
                kind: TargetKind::GroundVehicle,
                team: 0,
            };
            let template = catalog.instantiate(&row.template, target, Pose::at([0.; 3]), false)?;
            if template.bodies.len() != 2
                || !template.bodies.iter().any(|root| {
                    root.root == row.chassis_root
                        && root.layer == 22
                        && matches!(*root.shape, Geometry::Hull { .. })
                })
                || !template.bodies.iter().any(|root| {
                    root.root == row.wheel_root
                        && root.layer == 22
                        && matches!(*root.shape, Geometry::Box { .. })
                })
            {
                return Err("acquisition_frag_ground_dynamic_roots_mismatch");
            }
        }
        Ok(())
    }

    fn variant(&self, creation: &Creation) -> Result<&Variant, &'static str> {
        self.variants
            .iter()
            .find(|row| {
                row.vehicle_type_token == creation.vehicle_type_token
                    && row.faction == creation.faction
            })
            .ok_or("acquisition_frag_ground_variant_unbound")
    }

    pub(crate) fn accepts_root(
        &self,
        creation: &Creation,
        root: &str,
    ) -> Result<bool, &'static str> {
        let variant = self.variant(creation)?;
        Ok(root == variant.chassis_root || root == variant.wheel_root)
    }

    pub(crate) fn location(
        &self,
        creation: &Creation,
        pose: Pose,
        origin: [f64; 3],
    ) -> Result<HitArea, &'static str> {
        pose.validate()?;
        if !origin
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 100_000.)
        {
            return Err("invalid_acquisition_frag_ground_origin");
        }
        let row = self.variant(creation)?;
        Ok(row.zones.locate(pose, origin))
    }

    #[cfg(test)]
    pub(crate) fn synthetic_domination(apc_token: u32, truck_token: u32) -> Self {
        Self::from_bytes_for(
            &serde_json::to_vec(&tests::fixture_for(
                Scope::Domination,
                [apc_token, truck_token, 0],
            ))
            .unwrap(),
            Scope::Domination,
        )
        .unwrap()
    }

    /// The 2.12 Domination document for these APC and motor-pool tokens.
    #[cfg(test)]
    pub(crate) fn synthetic_v212_domination(tokens: [u32; 2]) -> serde_json::Value {
        tests::fixture_v212(Scope::Domination, [tokens[0], tokens[1], 0])
    }

    #[cfg(test)]
    pub(crate) fn synthetic(apc_token: u32, truck_token: u32, escort_token: u32) -> Self {
        Self::from_bytes(
            &serde_json::to_vec(&tests::fixture([apc_token, truck_token, escort_token])).unwrap(),
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    pub(super) fn fixture(tokens: [u32; 3]) -> Value {
        fixture_for(Scope::Acquisition, tokens)
    }

    pub(super) fn fixture_for(scope: Scope, tokens: [u32; 3]) -> Value {
        let hash = "a".repeat(64);
        let variants: Vec<_> =
            scope
                .roles()
                .iter()
                .copied()
                .zip(tokens)
                .flat_map(|(role, token)| {
                    (0..3).map({
                let hash = hash.clone();
                move |faction| json!({
                    "spawn_type":role,"vehicle_type_token":token,"faction":faction,
                    "template":format!("source-{role}-{faction}"),"packfile_sha256":hash,
                    "rear_threshold_z":-1.25,"front_threshold_z":1.,
                    "chassis_root":"chassis","wheel_root":"wheel",
                })
            })
                })
                .collect();
        json!({
            "schema":match scope {
                Scope::Acquisition => "mag_acquisition_frag_ground_areas_v1",
                Scope::Domination => "mag_domination_frag_ground_areas_v1",
            },
            "source":{"retail_elf_sha256":hash,"retail_main_sha256":hash,"dynamic_catalog_sha256":hash,
                "bounds_proof_sha256":hash,"wheel_overlap_proof_sha256":hash},
            "variants":variants,
        })
    }

    #[test]
    fn frag_ground_area_catalog_rejects_incomplete_roles_nonchassis_root_and_bad_proof() {
        let valid = fixture([3, 7, 9]);
        assert!(Catalog::from_bytes(&serde_json::to_vec(&valid).unwrap()).is_ok());
        for (path, value) in [
            ("/variants/8/faction", json!(1)),
            ("/variants/8/spawn_type", json!(7)),
            ("/variants/8/vehicle_type_token", json!(7)),
            ("/variants/0/wheel_root", json!("hulk")),
            ("/source/wheel_overlap_proof_sha256", json!("wrong")),
        ] {
            let mut changed = valid.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(Catalog::from_bytes(&serde_json::to_vec(&changed).unwrap()).is_err());
        }
    }

    #[test]
    fn frag_ground_area_catalog_requires_exact_mode_and_source() {
        let acquisition = fixture([3, 7, 9]);
        let mut domination = acquisition.clone();
        domination["schema"] = json!("mag_domination_frag_ground_areas_v1");
        domination["variants"].as_array_mut().unwrap().truncate(6);
        let read = |value: &Value, scope| {
            Catalog::from_bytes_for(&serde_json::to_vec(value).unwrap(), scope)
        };
        let catalog = read(&domination, Scope::Domination).unwrap();
        assert!(catalog.validate_main(&"a".repeat(64)).is_ok());
        assert!(catalog.validate_main(&"b".repeat(64)).is_err());
        assert!(read(&domination, Scope::Acquisition).is_err());
        assert!(read(&acquisition, Scope::Domination).is_err());
        domination["variants"][5]["spawn_type"] = json!(9);
        assert!(read(&domination, Scope::Domination).is_err());
    }

    #[test]
    fn frag_ground_area_catalog_admits_either_bound_root_and_uses_current_pose() {
        let catalog = Catalog::synthetic(3, 7, 9);
        let creation: Creation = serde_json::from_value(json!({
            "index":0,"spawn_point_index":1,"spawn_point_token":2,"vehicle_type_token":9,
            "faction":0,"team":0,"modifier":0,"position":{"x":0.,"y":0.,"z":0.},
            "rotation":[0.,0.,0.,1.],"health_quarter_points":600,
        }))
        .unwrap();
        assert_eq!(catalog.accepts_root(&creation, "chassis"), Ok(true));
        assert_eq!(catalog.accepts_root(&creation, "wheel"), Ok(true));
        assert_eq!(catalog.accepts_root(&creation, "hulk"), Ok(false));
        let pose = Pose {
            translation: [10., 2., 20.],
            rotation: [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]],
        };
        assert_eq!(
            catalog.location(&creation, pose, [11.1, 2., 19.]),
            Ok(HitArea::v1(1))
        );
        assert_eq!(
            catalog.location(&creation, pose, [11., 2., 19.]),
            Ok(HitArea::v1(2))
        );
        assert_eq!(
            catalog.location(&creation, pose, [8.5, 2., 21.]),
            Ok(HitArea::v1(6))
        );
    }

    /// A `_v2` catalog shaped like the 2.12 projector's output, with an
    /// invented Ground box x -1..1, y 0..2, z -4..4 (thresholds -3 and 3).
    pub(crate) fn fixture_v212(scope: Scope, tokens: [u32; 3]) -> Value {
        use crate::retail_build::V212;
        let hash = "a".repeat(64);
        let variants: Vec<_> = scope
            .roles()
            .iter()
            .copied()
            .zip(tokens)
            .flat_map(|(role, token)| {
                let hash = hash.clone();
                (0..3).map(move |faction| {
                    let mut row = crate::vehicle_hit_areas::tests::area_fields(
                        "ground",
                        [-1., 0., -4.],
                        [1., 2., 4.],
                    );
                    for (key, value) in [
                        ("spawn_type", json!(role)),
                        ("vehicle_type_token", json!(token)),
                        ("faction", json!(faction)),
                        ("template", json!(format!("source-{role}-{faction}"))),
                        ("packfile_sha256", json!(hash)),
                        ("chassis_root", json!("chassis")),
                        ("wheel_root", json!("wheel")),
                    ] {
                        row[key] = value;
                    }
                    row
                })
            })
            .collect();
        json!({
            "schema":scope.v212_schema(),"source_set":"retail-v2.12",
            "source":{"retail_elf_sha256":V212.engine,"retail_main_sha256":V212.main_archive,
                "retail_game_sha256":V212.game_archive,"dynamic_catalog_sha256":hash,
                "dynamic_sources_sha256":hash,"chassis_bounds_sha256":hash,
                "native_witnesses_sha256":hash,"overlap_roots_proof_sha256":hash},
            "hit_area_rule":crate::vehicle_hit_areas::tests::rule(),
            "variants":variants,
        })
    }

    #[test]
    fn v212_frag_ground_areas_classify_ground_areas_per_mode() {
        let read = |value: &Value, scope| {
            Catalog::from_bytes_for(&serde_json::to_vec(value).unwrap(), scope)
        };
        let acquisition = fixture_v212(Scope::Acquisition, [3, 7, 9]);
        let domination = fixture_v212(Scope::Domination, [3, 7, 0]);
        let catalog = read(&acquisition, Scope::Acquisition).unwrap();
        assert_eq!(catalog.rule, Rule::V212);
        assert!(read(&domination, Scope::Domination).is_ok());
        assert!(read(&acquisition, Scope::Domination).is_err());
        assert!(read(&domination, Scope::Acquisition).is_err());
        let creation: Creation = serde_json::from_value(json!({
            "index":0,"spawn_point_index":1,"spawn_point_token":2,"vehicle_type_token":9,
            "faction":1,"team":0,"modifier":0,"position":{"x":0.,"y":0.,"z":0.},
            "rotation":[0.,0.,0.,1.],"health_quarter_points":600,
        }))
        .unwrap();
        assert_eq!(catalog.accepts_root(&creation, "wheel"), Ok(true));
        let pose = Pose::at([0., 0., 0.]);
        for (point, area) in [
            ([0.5, 1., 3.5], 0),
            ([0.5, 1., 0.], 6),
            ([-0.5, 1., 0.], 2),
            ([-0.5, 1., -3.5], 4),
            ([0., 1., -4.5], 10),
        ] {
            assert_eq!(
                catalog.location(&creation, pose, point),
                Ok(HitArea::v212(area))
            );
        }
        for (path, value) in [
            ("/variants/0/class", json!("helo")),
            ("/variants/0/wheel_root", json!("hulk")),
            ("/variants/8/vehicle_type_token", json!(7)),
            ("/source/overlap_roots_proof_sha256", json!("wrong")),
            ("/source/retail_elf_sha256", json!("a".repeat(64))),
        ] {
            let mut changed = acquisition.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(read(&changed, Scope::Acquisition).is_err(), "{path}");
        }
        let mut v1_proof = acquisition.clone();
        v1_proof["source"]["wheel_overlap_proof_sha256"] = json!("a".repeat(64));
        assert!(read(&v1_proof, Scope::Acquisition).is_err());
    }
}
