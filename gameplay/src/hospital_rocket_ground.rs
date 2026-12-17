//! External Domination Ground rocket damage areas and exact source role binding.
//!
//! v1.0 reads `mag_domination_hospital_rocket_ground_v1` (thresholds bound to
//! the dynamic catalog and the ground damage policy). 2.12 reads the Ground
//! rows of the 2.12 chassis bounds document with hit areas
//! (`mag_v212_vehicle_chassis_bounds` schema 2), the one source every 2.12
//! area catalog is projected from; it binds the engine and archives, and the
//! templates are checked against the dynamic runtime bindings by name.
use crate::{
    dynamic_collision::{self, Pose},
    dynamic_collision_runtime::{Resources, RuntimeBindings},
    ground_vehicles,
    vehicle_hit_areas::{CHASSIS_BOUNDS_FORMAT, ChassisBounds, Class, HitArea, Rule, Zones},
};

use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub(crate) struct Catalog {
    source: Source,
    variants: Vec<Variant>,
    rule: Rule,
}

#[derive(Clone, Debug)]
struct Source {
    retail_elf_sha256: String,
    retail_main_sha256: String,
    /// v1.0 only: the 2.12 chassis bounds name neither.
    dynamic_catalog_sha256: Option<String>,
    ground_damage_policy_sha256: Option<String>,
}

#[derive(Clone, Debug)]
struct Variant {
    spawn_type: u8,
    vehicle_type_token: u32,
    faction: u8,
    template: String,
    zones: Zones,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Catalog {
    schema: String,
    source: V1Source,
    variants: Vec<V1Variant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Source {
    retail_elf_sha256: String,
    retail_main_sha256: String,
    dynamic_catalog_sha256: String,
    ground_damage_policy_sha256: String,
    bounds_proof_sha256: String,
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
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Each Domination Ground role (APC 3, Truck 7) once per faction with one
/// token per role, distinct roles and distinct templates; `valid` is the
/// row's own remaining checks.
fn check_roles<'a>(
    rows: impl Iterator<Item = (u8, u32, u8, &'a str, bool)>,
) -> Result<(), &'static str> {
    let mut roles = [None; 2];
    let mut keys = BTreeSet::new();
    let mut templates = BTreeSet::new();
    for (spawn_type, vehicle_type_token, faction, template, valid) in rows {
        let role = match spawn_type {
            3 => 0,
            7 => 1,
            _ => return Err("invalid_hospital_rocket_ground_role"),
        };
        let token = roles[role].get_or_insert(vehicle_type_token);
        if faction > 2
            || vehicle_type_token == 0
            || *token != vehicle_type_token
            || !keys.insert((spawn_type, faction))
            || !templates.insert(template)
            || !crate::vehicle_hit_areas::valid_template(template)
            || !valid
        {
            return Err("invalid_hospital_rocket_ground_variant");
        }
    }
    if roles[0] == roles[1] {
        return Err("invalid_hospital_rocket_ground_role");
    }
    Ok(())
}

impl Catalog {
    pub(crate) fn from_bytes(raw: &[u8]) -> Result<Self, &'static str> {
        if raw.len() > 128 * 1024 {
            return Err("hospital_rocket_ground_rules_limit");
        }
        let value = serde_json::from_slice::<serde_json::Value>(raw).ok();
        if let Some(value) = value.as_ref()
            && value["format"] == CHASSIS_BOUNDS_FORMAT
        {
            return Self::from_chassis_bounds(value.clone());
        }
        if raw.len() > 16 * 1024 {
            return Err("hospital_rocket_ground_rules_limit");
        }
        let catalog: V1Catalog = value
            .and_then(|value| serde_json::from_value(value).ok())
            .ok_or("invalid_hospital_rocket_ground_rules")?;
        let source = &catalog.source;
        if catalog.schema != "mag_domination_hospital_rocket_ground_v1"
            || ![
                &source.retail_elf_sha256,
                &source.retail_main_sha256,
                &source.dynamic_catalog_sha256,
                &source.ground_damage_policy_sha256,
                &source.bounds_proof_sha256,
            ]
            .into_iter()
            .all(|value| digest(value))
            || catalog.variants.len() != 6
        {
            return Err("invalid_hospital_rocket_ground_rules");
        }
        check_roles(catalog.variants.iter().map(|row| {
            (
                row.spawn_type,
                row.vehicle_type_token,
                row.faction,
                row.template.as_str(),
                digest(&row.packfile_sha256)
                    && Zones::v1(row.rear_threshold_z, row.front_threshold_z).is_ok(),
            )
        }))?;
        let variants = catalog
            .variants
            .into_iter()
            .map(|row| {
                Ok(Variant {
                    spawn_type: row.spawn_type,
                    vehicle_type_token: row.vehicle_type_token,
                    faction: row.faction,
                    zones: Zones::v1(row.rear_threshold_z, row.front_threshold_z)
                        .map_err(|()| "invalid_hospital_rocket_ground_variant")?,
                    template: row.template,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        let source = catalog.source;
        Ok(Self {
            source: Source {
                retail_elf_sha256: source.retail_elf_sha256,
                retail_main_sha256: source.retail_main_sha256,
                dynamic_catalog_sha256: Some(source.dynamic_catalog_sha256),
                ground_damage_policy_sha256: Some(source.ground_damage_policy_sha256),
            },
            variants,
            rule: Rule::V1,
        })
    }

    /// The 2.12 form: the APC and Truck rows of the chassis bounds document.
    fn from_chassis_bounds(value: serde_json::Value) -> Result<Self, &'static str> {
        let bounds = ChassisBounds::from_value(value)?;
        let variants: Vec<_> = bounds
            .variants
            .into_iter()
            .filter(|row| row.class == Class::Ground && matches!(row.spawn_type, Some(3 | 7)))
            .map(|row| Variant {
                spawn_type: row.spawn_type.unwrap_or_default(),
                vehicle_type_token: row.vehicle_type_token,
                faction: row.faction,
                template: row.template,
                zones: Zones::V212(row.areas),
            })
            .collect();
        if variants.len() != 6 {
            return Err("invalid_hospital_rocket_ground_rules");
        }
        check_roles(variants.iter().map(|row| {
            (
                row.spawn_type,
                row.vehicle_type_token,
                row.faction,
                row.template.as_str(),
                true,
            )
        }))?;
        Ok(Self {
            source: Source {
                retail_elf_sha256: bounds.retail_elf_sha256,
                retail_main_sha256: bounds.retail_main_sha256,
                dynamic_catalog_sha256: None,
                ground_damage_policy_sha256: None,
            },
            variants,
            rule: Rule::V212,
        })
    }

    pub(crate) fn validate(
        &self,
        retail_elf_sha256: &str,
        retail_main_sha256: &str,
        ground_damage_policy_sha256: &str,
        ground: &ground_vehicles::Catalog,
    ) -> Result<(), &'static str> {
        if self.source.retail_elf_sha256 != retail_elf_sha256
            || self.source.retail_main_sha256 != retail_main_sha256
            || self
                .source
                .ground_damage_policy_sha256
                .as_ref()
                .is_some_and(|policy| policy != ground_damage_policy_sha256)
        {
            return Err("hospital_rocket_ground_source_mismatch");
        }
        let mut counts = [0; 2];
        for creation in ground.creations() {
            let source = ground
                .vehicle_source(creation.index)
                .ok_or("hospital_rocket_ground_role_unbound")?;
            let row = self.variant(creation)?;
            if row.spawn_type != source.spawn_type
                || source.vehicle_type_token != creation.vehicle_type_token
            {
                return Err("hospital_rocket_ground_role_unbound");
            }
            counts[usize::from(row.spawn_type == 7)] += 1;
        }
        // v1.0 Domination places 8 APCs and 8 Trucks; 2.12 counts come from
        // the census-bound ground sources, so every vehicle only has to bind.
        if self.rule == Rule::V1 && counts != [8, 8] {
            return Err("hospital_rocket_ground_role_unbound");
        }
        Ok(())
    }

    pub(crate) fn validate_dynamic(
        &self,
        resources: &Resources,
        ground: &ground_vehicles::Catalog,
    ) -> Result<(), &'static str> {
        self.validate_dynamic_templates(&resources.catalog, ground, |creation| {
            resources.vehicle_template(creation)
        })
    }

    pub(crate) fn validate_dynamic_parts(
        &self,
        catalog: &dynamic_collision::Catalog,
        bindings: &RuntimeBindings,
        ground: &ground_vehicles::Catalog,
    ) -> Result<(), &'static str> {
        self.validate_dynamic_templates(catalog, ground, |creation| {
            let mut matching = bindings.vehicles.iter().filter(|row| {
                row.vehicle_type_token == creation.vehicle_type_token
                    && row.faction == creation.faction
            });
            let row = matching
                .next()
                .ok_or("hospital_rocket_ground_dynamic_template_mismatch")?;
            if matching.next().is_some() {
                return Err("hospital_rocket_ground_dynamic_template_mismatch");
            }
            Ok(row.template.as_str())
        })
    }

    fn validate_dynamic_templates<'a>(
        &self,
        catalog: &dynamic_collision::Catalog,
        ground: &ground_vehicles::Catalog,
        template: impl Fn(&ground_vehicles::Creation) -> Result<&'a str, &'static str>,
    ) -> Result<(), &'static str> {
        if self
            .source
            .dynamic_catalog_sha256
            .as_ref()
            .is_some_and(|digest| *digest != catalog.fingerprint())
        {
            return Err("hospital_rocket_ground_dynamic_source_mismatch");
        }
        for creation in ground.creations() {
            if self.variant(creation)?.template != template(creation)? {
                return Err("hospital_rocket_ground_dynamic_template_mismatch");
            }
        }
        Ok(())
    }

    fn variant(&self, creation: &ground_vehicles::Creation) -> Result<&Variant, &'static str> {
        self.variants
            .iter()
            .find(|row| {
                row.vehicle_type_token == creation.vehicle_type_token
                    && row.faction == creation.faction
            })
            .ok_or("hospital_rocket_ground_variant_unbound")
    }

    pub(crate) fn location(
        &self,
        creation: &ground_vehicles::Creation,
        pose: Pose,
        blast_origin: [f64; 3],
    ) -> Result<HitArea, &'static str> {
        pose.validate()?;
        if !blast_origin
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 100_000.)
        {
            return Err("invalid_hospital_rocket_ground_origin");
        }
        let row = self.variant(creation)?;
        Ok(row.zones.locate(pose, blast_origin))
    }

    #[cfg(test)]
    pub(crate) fn synthetic(apc_token: u32, motor_pool_token: u32) -> Self {
        Self::from_bytes(&serde_json::to_vec(&tests::rules(apc_token, motor_pool_token)).unwrap())
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    pub(super) fn rules(apc_token: u32, motor_pool_token: u32) -> Value {
        let sha = "a".repeat(64);
        let variants: Vec<_> = [(3, apc_token), (7, motor_pool_token)]
            .into_iter()
            .flat_map(|(spawn_type, vehicle_type_token)| {
                (0..3).map({
                    let sha = sha.clone();
                    move |faction| json!({
                        "spawn_type":spawn_type,"vehicle_type_token":vehicle_type_token,"faction":faction,
                        "template":format!("synthetic-{spawn_type}-{faction}"),"packfile_sha256":sha,
                        "rear_threshold_z":-1.25,"front_threshold_z":1.0,
                    })
                })
            })
            .collect();
        json!({
            "schema":"mag_domination_hospital_rocket_ground_v1",
            "source":{"retail_elf_sha256":sha,"retail_main_sha256":sha,"dynamic_catalog_sha256":sha,
                "ground_damage_policy_sha256":sha,"bounds_proof_sha256":sha},
            "variants":variants,
        })
    }

    #[test]
    fn rocket_ground_location_uses_current_asymmetric_model_axes_and_inclusive_middle() {
        let catalog = Catalog::synthetic(123, 456);
        let creation: ground_vehicles::Creation = serde_json::from_value(json!({
            "index":0,"spawn_point_index":1,"spawn_point_token":2,"vehicle_type_token":123,
            "faction":0,"team":0,"modifier":0,"position":{"x":0.,"y":0.,"z":0.},
            "rotation":[0.,0.,0.,1.],"health_quarter_points":600,
        }))
        .unwrap();
        let pose = Pose {
            translation: [10., 2., 20.],
            rotation: [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]],
        };
        let hit = |x, z| {
            catalog
                .location(&creation, pose, [10. + z, 2., 20. - x])
                .unwrap()
        };
        assert_eq!(
            [hit(1., 1.01), hit(1., 1.), hit(1., -1.26)],
            [1, 2, 3].map(HitArea::v1)
        );
        assert_eq!(
            [hit(0., 1.01), hit(-1., -1.25), hit(-1., -1.26)],
            [4, 5, 6].map(HitArea::v1)
        );
    }

    #[test]
    fn rocket_ground_rules_reject_role_duplicates_foreign_rows_and_missing_sources() {
        let parse = |value| Catalog::from_bytes(&serde_json::to_vec(&value).unwrap()).is_ok();
        let original = rules(123, 456);
        assert!(parse(original.clone()));
        for (path, value) in [
            ("/variants/0/spawn_type", json!(9)),
            ("/variants/0/vehicle_type_token", json!(456)),
            ("/variants/1/faction", json!(0)),
            ("/variants/0/rear_threshold_z", json!(2.0)),
            ("/source/dynamic_catalog_sha256", json!("absent")),
        ] {
            let mut changed = original.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(!parse(changed), "{path}");
        }
    }

    #[test]
    fn v212_rocket_ground_reads_the_chassis_bounds_and_classifies_ground_areas() {
        use crate::retail_build::V212;
        let raw = serde_json::to_vec(&crate::vehicle_hit_areas::tests::chassis_bounds([
            123, 456, 789,
        ]))
        .unwrap();
        let catalog = Catalog::from_bytes(&raw).unwrap();
        assert_eq!(catalog.rule, Rule::V212);
        assert_eq!(catalog.variants.len(), 6);
        assert!(catalog.source.dynamic_catalog_sha256.is_none());
        assert_eq!(catalog.source.retail_elf_sha256, V212.engine);
        let creation: ground_vehicles::Creation = serde_json::from_value(json!({
            "index":0,"spawn_point_index":1,"spawn_point_token":2,"vehicle_type_token":456,
            "faction":2,"team":0,"modifier":0,"position":{"x":0.,"y":0.,"z":0.},
            "rotation":[0.,0.,0.,1.],"health_quarter_points":600,
        }))
        .unwrap();
        // Box x about -1..1, y -0.5..1.5, z -4..4; Ground thresholds about -3 and 3.
        let pose = Pose::at([10., 0., 20.]);
        for (x, y, z, area) in [
            (0.5, 0.5, 3.5, 0),
            (-0.5, 0.5, 3.5, 0),
            (0.5, 0.5, 0., 6),
            (-0.5, 0.5, 0., 2),
            (0.5, 0.5, -3.5, 4),
            (-0.5, 0.5, -3.5, 4),
            (0., 0.5, 4.5, 10),
            (0., -1., 0., 10),
        ] {
            assert_eq!(
                catalog.location(&creation, pose, [10. + x, y, 20. + z]),
                Ok(HitArea::v212(area)),
                "{x} {y} {z}"
            );
        }
        // Escort rows are not hospital rocket roles; crossed tokens fail.
        let mut crossed = crate::vehicle_hit_areas::tests::chassis_bounds([123, 123, 789]);
        assert!(Catalog::from_bytes(&serde_json::to_vec(&crossed).unwrap()).is_err());
        crossed = crate::vehicle_hit_areas::tests::chassis_bounds([123, 456, 789]);
        crossed["variants"][3]["template"] = json!("synthetic-ground-3-0");
        assert!(Catalog::from_bytes(&serde_json::to_vec(&crossed).unwrap()).is_err());
        // The v1.0 form keeps its 16 KiB limit; the bounds document may be larger.
        let mut large = rules(123, 456);
        large["padding"] = json!("x".repeat(17 * 1024));
        assert_eq!(
            Catalog::from_bytes(&serde_json::to_vec(&large).unwrap()).unwrap_err(),
            "hospital_rocket_ground_rules_limit"
        );
    }
}
