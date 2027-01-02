//! Source-bound blast damage areas for operational hospitals.
//!
//! `mag_domination_hospital_blast_areas_v1` carries v1.0 thresholds; `_v2`
//! carries the 2.12 hit-area rule and each hospital's areas
//! (`vehicle_hit_areas`).
use crate::{
    domination_structural_world::HospitalHulkAssets,
    dynamic_collision::Pose,
    vehicle_hit_areas::{self, AreaFields, Areas, Class, Exact, HitArea, RuleDocument, Zones},
};
use serde::Deserialize;

#[derive(Clone, Debug)]
pub(crate) struct Catalog {
    source: Source,
    variants: Vec<Variant>,
}

#[derive(Clone, Debug)]
struct Source {
    retail_elf_sha256: String,
    retail_main_sha256: String,
    hospital_collision_sha256: String,
}

#[derive(Clone, Debug)]
struct Variant {
    faction: u8,
    packfile_sha256: String,
    zones: Zones,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Catalog {
    schema: String,
    source: V1Source,
    variants: [V1Variant; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Source {
    retail_elf_sha256: String,
    retail_main_sha256: String,
    hospital_collision_sha256: String,
    bounds_proof_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Variant {
    faction: u8,
    packfile_sha256: String,
    rear_threshold_z: f32,
    front_threshold_z: f32,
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
    hospital_collision_sha256: String,
    chassis_bounds_sha256: String,
    native_witnesses_sha256: String,
    bounds_proof_sha256: String,
}

#[derive(Deserialize)]
struct V2Variant {
    faction: u8,
    packfile_sha256: String,
    #[serde(flatten)]
    areas: Exact<AreaFields>,
}

const V2_SCHEMA: &str = "mag_domination_hospital_blast_areas_v2";

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Catalog {
    pub(crate) fn from_bytes(raw: &[u8]) -> Result<Self, &'static str> {
        if raw.len() > 16 * 1024 {
            return Err("hospital_blast_areas_limit");
        }
        let value: serde_json::Value =
            serde_json::from_slice(raw).map_err(|_| "invalid_hospital_blast_areas")?;
        if value["schema"] == V2_SCHEMA {
            return Self::from_v2(value);
        }
        let mut catalog: V1Catalog =
            serde_json::from_value(value).map_err(|_| "invalid_hospital_blast_areas")?;
        let source = &catalog.source;
        catalog.variants.sort_by_key(|row| row.faction);
        if catalog.schema != "mag_domination_hospital_blast_areas_v1"
            || source.retail_elf_sha256 == crate::retail_build::V212.engine
            || ![
                &source.retail_elf_sha256,
                &source.retail_main_sha256,
                &source.hospital_collision_sha256,
                &source.bounds_proof_sha256,
            ]
            .into_iter()
            .all(|value| digest(value))
            || !catalog.variants.iter().map(|row| row.faction).eq(0..3)
            || catalog
                .variants
                .iter()
                .any(|row| !digest(&row.packfile_sha256))
        {
            return Err("invalid_hospital_blast_areas");
        }
        let variants = catalog
            .variants
            .into_iter()
            .map(|row| {
                Ok(Variant {
                    faction: row.faction,
                    zones: Zones::v1(row.rear_threshold_z, row.front_threshold_z)
                        .map_err(|()| "invalid_hospital_blast_areas")?,
                    packfile_sha256: row.packfile_sha256,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        let source = catalog.source;
        Ok(Self {
            source: Source {
                retail_elf_sha256: source.retail_elf_sha256,
                retail_main_sha256: source.retail_main_sha256,
                hospital_collision_sha256: source.hospital_collision_sha256,
            },
            variants,
        })
    }

    /// The 2.12 form: every hospital is an `other` vehicle under the rule.
    fn from_v2(value: serde_json::Value) -> Result<Self, &'static str> {
        let invalid = "invalid_hospital_blast_areas";
        let mut catalog: V2Catalog = serde_json::from_value(value).map_err(|_| invalid)?;
        let source = &catalog.source;
        vehicle_hit_areas::validate_v212_catalog(
            &catalog.source_set,
            &source.retail_elf_sha256,
            &source.retail_main_sha256,
            &source.retail_game_sha256,
            &[
                &source.hospital_collision_sha256,
                &source.chassis_bounds_sha256,
                &source.native_witnesses_sha256,
                &source.bounds_proof_sha256,
            ],
            &catalog.hit_area_rule,
        )?;
        catalog.variants.sort_by_key(|row| row.faction);
        if !catalog.variants.iter().map(|row| row.faction).eq(0..3)
            || catalog
                .variants
                .iter()
                .any(|row| !digest(&row.packfile_sha256))
        {
            return Err(invalid);
        }
        let rule = &catalog.hit_area_rule;
        let variants = catalog
            .variants
            .iter()
            .map(|row| {
                Ok(Variant {
                    faction: row.faction,
                    packfile_sha256: row.packfile_sha256.clone(),
                    zones: Zones::V212(Areas::new(row.areas.exact()?, rule, Class::Other)?),
                })
            })
            .collect::<Result<_, &'static str>>()?;
        let source = catalog.source;
        Ok(Self {
            source: Source {
                retail_elf_sha256: source.retail_elf_sha256,
                retail_main_sha256: source.retail_main_sha256,
                hospital_collision_sha256: source.hospital_collision_sha256,
            },
            variants,
        })
    }

    pub(crate) fn validate(
        &self,
        native_elf: &str,
        retail_main: &str,
        assets: &HospitalHulkAssets,
    ) -> Result<(), &'static str> {
        self.validate_sources(native_elf, retail_main, assets.projectile_bindings().iter())
    }

    fn validate_sources<'a>(
        &self,
        native_elf: &str,
        retail_main: &str,
        bodies: impl Iterator<Item = &'a crate::domination_projectile_collision::BodyBinding>,
    ) -> Result<(), &'static str> {
        if self.source.retail_elf_sha256 != native_elf
            || self.source.retail_main_sha256 != retail_main
            || !bodies
                .map(|body| {
                    (
                        body.faction,
                        body.packfile_sha256.as_str(),
                        body.asset_sha256.as_str(),
                        !body.part_ids.is_empty(),
                    )
                })
                .eq(self.variants.iter().map(|row| {
                    (
                        row.faction,
                        row.packfile_sha256.as_str(),
                        self.source.hospital_collision_sha256.as_str(),
                        true,
                    )
                }))
        {
            return Err("hospital_blast_area_source_mismatch");
        }
        Ok(())
    }

    pub(crate) fn location(
        &self,
        faction: u8,
        pose: Pose,
        blast_origin: [f64; 3],
    ) -> Result<HitArea, &'static str> {
        pose.validate()?;
        if !blast_origin
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 100_000.)
        {
            return Err("invalid_hospital_blast_origin");
        }
        let row = self
            .variants
            .get(usize::from(faction))
            .ok_or("hospital_blast_area_unbound")?;
        Ok(row.zones.locate(pose, blast_origin))
    }

    #[cfg(test)]
    pub(crate) fn synthetic() -> Self {
        Self::from_bytes(&serde_json::to_vec(&tests::fixture()).unwrap()).unwrap()
    }

    #[cfg(test)]
    pub(crate) fn synthetic_v212() -> Self {
        Self::from_bytes(&serde_json::to_vec(&tests::fixture_v212()).unwrap()).unwrap()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::domination_projectile_collision::BodyBinding;
    use crate::retail_build::V212;
    use crate::vehicle_hit_areas::tests::{area_fields, rule};
    use serde_json::{Value, json};

    pub(crate) fn fixture() -> Value {
        let hash = "a".repeat(64);
        json!({
            "schema":"mag_domination_hospital_blast_areas_v1",
            "source":{"retail_elf_sha256":hash, "retail_main_sha256":hash,
                "hospital_collision_sha256":hash, "bounds_proof_sha256":hash},
            "variants":(0..3).map(|faction| json!({
                "faction":faction,"packfile_sha256":hash,
                "rear_threshold_z":-1.,"front_threshold_z":1.,
            })).collect::<Vec<_>>(),
        })
    }

    /// A `_v2` catalog shaped like the 2.12 projector's output, with an
    /// invented hospital box x -1..1, y 0..2, z -1..1.
    pub(crate) fn fixture_v212() -> Value {
        let hash = "a".repeat(64);
        json!({
            "schema":V2_SCHEMA,"source_set":"retail-v2.12",
            "source":{"retail_elf_sha256":V212.engine,"retail_main_sha256":V212.main_archive,
                "retail_game_sha256":V212.game_archive,"hospital_collision_sha256":hash,
                "chassis_bounds_sha256":hash,"native_witnesses_sha256":hash,"bounds_proof_sha256":hash},
            "hit_area_rule":rule(),
            "variants":(0..3).map(|faction| {
                let mut row = area_fields("other", [-1., 0., -1.], [1., 2., 1.]);
                row["faction"] = json!(faction);
                row["packfile_sha256"] = json!(hash);
                row
            }).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn hospital_blast_areas_check_source_and_complete_operational_packs() {
        let catalog = Catalog::synthetic();
        let hash = "a".repeat(64);
        let mut bodies: Vec<_> = (0..3)
            .map(|faction| BodyBinding {
                faction,
                asset_sha256: hash.clone(),
                packfile_sha256: hash.clone(),
                part_ids: vec!["body".into()],
            })
            .collect();
        assert_eq!(
            catalog.validate_sources(&hash, &hash, bodies.iter()),
            Ok(())
        );
        assert!(
            catalog
                .validate_sources(&hash, "wrong", bodies.iter())
                .is_err()
        );
        bodies[1].part_ids.clear();
        assert!(
            catalog
                .validate_sources(&hash, &hash, bodies.iter())
                .is_err()
        );
        bodies[1].part_ids.push("body".into());
        bodies[1].packfile_sha256 = "b".repeat(64);
        assert!(
            catalog
                .validate_sources(&hash, &hash, bodies.iter())
                .is_err()
        );
    }

    #[test]
    fn hospital_blast_areas_reject_duplicate_faction_and_use_current_pose() {
        let mut value = fixture();
        value["variants"][2]["faction"] = json!(1);
        assert!(Catalog::from_bytes(&serde_json::to_vec(&value).unwrap()).is_err());
        let catalog = Catalog::synthetic();
        let pose = Pose {
            translation: [10., 2., 20.],
            rotation: [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]],
        };
        assert_eq!(
            catalog.location(0, pose, [11.1, 2., 19.]),
            Ok(HitArea::v1(1))
        );
        assert_eq!(
            catalog.location(1, pose, [11., 2., 19.]),
            Ok(HitArea::v1(2))
        );
        assert_eq!(
            catalog.location(2, pose, [8.5, 2., 21.]),
            Ok(HitArea::v1(6))
        );
        assert!(catalog.location(3, pose, [8.5, 2., 21.]).is_err());
    }

    #[test]
    fn v212_hospital_blast_areas_are_front_or_non_impact() {
        let catalog = Catalog::synthetic_v212();
        let hash = "a".repeat(64);
        let bodies: Vec<_> = (0..3)
            .map(|faction| BodyBinding {
                faction,
                asset_sha256: hash.clone(),
                packfile_sha256: hash.clone(),
                part_ids: vec!["body".into()],
            })
            .collect();
        assert_eq!(
            catalog.validate_sources(V212.engine, V212.main_archive, bodies.iter()),
            Ok(())
        );
        let pose = Pose::at([10., 0., 20.]);
        for (origin, area) in [
            ([10.5, 1., 20.9], 0),
            ([9.5, 0.5, 19.1], 0),
            ([11.15, 1., 20.], 0),
            ([11.5, 1., 20.], 10),
            ([10., 2.5, 20.], 10),
        ] {
            assert_eq!(catalog.location(1, pose, origin), Ok(HitArea::v212(area)));
        }
    }

    #[test]
    fn v212_hospital_blast_areas_refuse_v1_sources_and_other_classes() {
        let parse = |value: &Value| Catalog::from_bytes(&serde_json::to_vec(value).unwrap());
        assert!(parse(&fixture_v212()).is_ok());
        for (path, value) in [
            ("/source/retail_elf_sha256", json!("a".repeat(64))),
            ("/source/retail_game_sha256", json!("a".repeat(64))),
            ("/source_set", json!("retail-v1.0")),
            ("/variants/0/class", json!("helo")),
            ("/variants/2/faction", json!(1)),
            ("/hit_area_rule/classes/other/area", json!(4)),
        ] {
            let mut changed = fixture_v212();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(parse(&changed).is_err(), "{path}");
        }
        let mut extra = fixture_v212();
        extra["variants"][0]["thresholds"] = json!(null);
        assert!(parse(&extra).is_err());
        // A v1 document never takes the 2.12 path, and the reverse.
        let mut v1 = fixture();
        v1["source"]["retail_elf_sha256"] = json!(crate::retail_build::V212.engine);
        assert!(parse(&v1).is_err());
        v1["schema"] = json!(V2_SCHEMA);
        assert!(parse(&v1).is_err());
        let mut v2 = fixture_v212();
        v2["schema"] = json!("mag_domination_hospital_blast_areas_v1");
        assert!(parse(&v2).is_err());
    }
}
