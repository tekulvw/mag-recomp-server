//! Source-bound rocket damage areas for the operational Helo variants.
//!
//! `mag_domination_hospital_rocket_helo_areas_v1` carries v1.0 thresholds;
//! `_v2` carries the 2.12 hit-area rule and each Helo's areas
//! (`vehicle_hit_areas`).
use crate::{
    domination_structural_world::HeloCollisionAssets,
    dynamic_collision::Pose,
    vehicle_hit_areas::{
        self, AreaFields, Areas, Class, Exact, HitArea, RuleDocument, Zones, produced,
    },
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug)]
pub(crate) struct Catalog {
    source: Source,
    variants: Vec<Variant>,
}

#[derive(Clone, Debug)]
struct Source {
    retail_elf_sha256: String,
    retail_main_sha256: String,
    helo_models_sha256: String,
    helo_damage_sha256: String,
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
    helo_models_sha256: String,
    helo_damage_sha256: String,
    area_proof_sha256: String,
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
    helo_models_sha256: String,
    helo_damage_sha256: String,
    chassis_bounds_sha256: String,
    native_witnesses_sha256: String,
    area_proof_sha256: String,
}

#[derive(Deserialize)]
struct V2Variant {
    faction: u8,
    packfile_sha256: String,
    #[serde(flatten)]
    areas: Exact<AreaFields>,
}

const V2_SCHEMA: &str = "mag_domination_hospital_rocket_helo_areas_v2";

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Catalog {
    pub(crate) fn from_bytes(raw: &[u8]) -> Result<Self, &'static str> {
        if raw.len() > 16 * 1024 {
            return Err("hospital_rocket_helo_areas_limit");
        }
        let invalid = "invalid_hospital_rocket_helo_areas";
        let value: serde_json::Value = serde_json::from_slice(raw).map_err(|_| invalid)?;
        if value["schema"] == V2_SCHEMA {
            return Self::from_v2(value);
        }
        let mut catalog: V1Catalog = serde_json::from_value(value).map_err(|_| invalid)?;
        let source = &catalog.source;
        catalog.variants.sort_by_key(|row| row.faction);
        if catalog.schema != "mag_domination_hospital_rocket_helo_areas_v1"
            || ![
                &source.retail_elf_sha256,
                &source.retail_main_sha256,
                &source.helo_models_sha256,
                &source.helo_damage_sha256,
                &source.area_proof_sha256,
            ]
            .into_iter()
            .all(|value| digest(value))
            || !catalog.variants.iter().map(|row| row.faction).eq(0..3)
            || catalog
                .variants
                .iter()
                .any(|row| !digest(&row.packfile_sha256))
        {
            return Err(invalid);
        }
        let variants = catalog
            .variants
            .into_iter()
            .map(|row| {
                Ok(Variant {
                    faction: row.faction,
                    zones: Zones::v1(row.rear_threshold_z, row.front_threshold_z)
                        .map_err(|()| invalid)?,
                    packfile_sha256: row.packfile_sha256,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        let source = catalog.source;
        Ok(Self {
            source: Source {
                retail_elf_sha256: source.retail_elf_sha256,
                retail_main_sha256: source.retail_main_sha256,
                helo_models_sha256: source.helo_models_sha256,
                helo_damage_sha256: source.helo_damage_sha256,
            },
            variants,
        })
    }

    /// The 2.12 form: every variant is a Helo under the rule.
    fn from_v2(value: serde_json::Value) -> Result<Self, &'static str> {
        let invalid = "invalid_hospital_rocket_helo_areas";
        let mut catalog: V2Catalog = serde_json::from_value(value).map_err(|_| invalid)?;
        let source = &catalog.source;
        vehicle_hit_areas::validate_v212_catalog(
            &catalog.source_set,
            &source.retail_elf_sha256,
            &source.retail_main_sha256,
            &source.retail_game_sha256,
            &[
                &source.helo_models_sha256,
                &source.helo_damage_sha256,
                &source.chassis_bounds_sha256,
                &source.native_witnesses_sha256,
                &source.area_proof_sha256,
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
                    zones: Zones::V212(Areas::new(row.areas.exact()?, rule, Class::Helo)?),
                })
            })
            .collect::<Result<_, &'static str>>()?;
        let source = catalog.source;
        Ok(Self {
            source: Source {
                retail_elf_sha256: source.retail_elf_sha256,
                retail_main_sha256: source.retail_main_sha256,
                helo_models_sha256: source.helo_models_sha256,
                helo_damage_sha256: source.helo_damage_sha256,
            },
            variants,
        })
    }

    /// Every area this catalog's rule can produce (the armor body rows it
    /// needs).
    pub(crate) fn classified_areas(&self) -> &'static [u8] {
        produced(self.variants[0].zones.rule())
    }

    pub(crate) fn validate(
        &self,
        native_elf: &str,
        retail_main: &str,
        damage_raw: &[u8],
        assets: &HeloCollisionAssets,
    ) -> Result<(), &'static str> {
        self.validate_sources(
            native_elf,
            retail_main,
            damage_raw,
            assets.projectile_bindings(),
        )
    }

    fn validate_sources<'a>(
        &self,
        native_elf: &str,
        retail_main: &str,
        damage_raw: &[u8],
        bodies: impl Iterator<Item = &'a crate::domination_projectile_collision::BodyBinding>,
    ) -> Result<(), &'static str> {
        if self.source.retail_elf_sha256 != native_elf
            || self.source.retail_main_sha256 != retail_main
            || self.source.helo_damage_sha256 != format!("{:x}", Sha256::digest(damage_raw))
            || !bodies
                .map(|row| {
                    (
                        row.faction,
                        row.packfile_sha256.as_str(),
                        row.asset_sha256.as_str(),
                    )
                })
                .eq(self.variants.iter().map(|row| {
                    (
                        row.faction,
                        row.packfile_sha256.as_str(),
                        self.source.helo_models_sha256.as_str(),
                    )
                }))
        {
            return Err("hospital_rocket_helo_area_source_mismatch");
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
            return Err("invalid_hospital_rocket_helo_origin");
        }
        let row = self
            .variants
            .get(usize::from(faction))
            .ok_or("hospital_rocket_helo_area_unbound")?;
        Ok(row.zones.locate(pose, blast_origin))
    }

    #[cfg(test)]
    pub(crate) fn synthetic() -> Self {
        Self::from_bytes(&serde_json::to_vec(&tests::fixture()).unwrap()).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domination_projectile_collision::BodyBinding;
    use serde_json::{Value, json};

    pub(super) fn fixture() -> Value {
        let digest = "a".repeat(64);
        json!({
            "schema":"mag_domination_hospital_rocket_helo_areas_v1",
            "source":{"retail_elf_sha256":digest,"retail_main_sha256":digest,
                "helo_models_sha256":digest,"area_proof_sha256":digest,
                "helo_damage_sha256":format!("{:x}",Sha256::digest(b"synthetic"))},
            "variants": (0..3).map(|faction| json!({
                "faction":faction,"packfile_sha256":digest,
                "rear_threshold_z":-2.25,"front_threshold_z":1.,
            })).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn helo_rocket_areas_bind_all_sources_and_compute_rotated_area() {
        let catalog = Catalog::synthetic();
        let digest = "a".repeat(64);
        let mut bodies: Vec<_> = (0..3)
            .map(|faction| BodyBinding {
                asset_sha256: digest.clone(),
                faction,
                packfile_sha256: digest.clone(),
                part_ids: vec!["synthetic-panel".to_owned()],
            })
            .collect();
        assert!(
            catalog
                .validate_sources(&digest, &digest, b"synthetic", bodies.iter())
                .is_ok()
        );
        assert!(
            catalog
                .validate_sources(&digest, &digest, b"other", bodies.iter())
                .is_err()
        );
        bodies[1].packfile_sha256 = "b".repeat(64);
        assert!(
            catalog
                .validate_sources(&digest, &digest, b"synthetic", bodies.iter())
                .is_err()
        );
        let pose = Pose {
            translation: [10., 2., 20.],
            rotation: [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]],
        };
        for (origin, expected) in [
            ([11.2, 2., 19.], 1),
            ([11., 2., 19.], 2),
            ([7.5, 2., 19.], 3),
            ([11.2, 2., 20.], 4),
            ([7.75, 2., 21.], 5),
            ([7.5, 2., 21.], 6),
        ] {
            assert_eq!(catalog.location(2, pose, origin), Ok(HitArea::v1(expected)));
        }
    }

    #[test]
    fn helo_rocket_areas_reject_duplicate_factions_and_inverted_thresholds() {
        let base = fixture();
        for (path, value) in [
            ("/variants/2/faction", json!(1)),
            ("/variants/0/front_threshold_z", json!(-3.)),
        ] {
            let mut input = base.clone();
            *input.pointer_mut(path).unwrap() = value;
            assert!(Catalog::from_bytes(&serde_json::to_vec(&input).unwrap()).is_err());
        }
    }

    /// A `_v2` catalog shaped like the 2.12 projector's output, with an
    /// invented Helo box x -1..1, y -1..2, z -4..4 (thresholds -2 and 2).
    pub(crate) fn fixture_v212() -> Value {
        use crate::retail_build::V212;
        let digest = "a".repeat(64);
        json!({
            "schema":V2_SCHEMA,"source_set":"retail-v2.12",
            "source":{"retail_elf_sha256":V212.engine,"retail_main_sha256":V212.main_archive,
                "retail_game_sha256":V212.game_archive,"helo_models_sha256":digest,
                "helo_damage_sha256":format!("{:x}",Sha256::digest(b"synthetic")),
                "chassis_bounds_sha256":digest,"native_witnesses_sha256":digest,"area_proof_sha256":digest},
            "hit_area_rule":crate::vehicle_hit_areas::tests::rule(),
            "variants":(0..3).map(|faction| {
                let mut row = crate::vehicle_hit_areas::tests::area_fields(
                    "helo", [-1., -1., -4.], [1., 2., 4.]);
                row["faction"] = json!(faction);
                row["packfile_sha256"] = json!(digest);
                row
            }).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn v212_helo_areas_cover_diagonals_sides_and_non_impact() {
        let catalog = Catalog::from_bytes(&serde_json::to_vec(&fixture_v212()).unwrap()).unwrap();
        assert_eq!(catalog.classified_areas(), &[0, 1, 2, 3, 4, 5, 6, 7, 10]);
        assert_eq!(Catalog::synthetic().classified_areas(), &[1, 2, 3, 4, 5, 6]);
        // Local z along world x, local x along world -z.
        let pose = Pose {
            translation: [10., 2., 20.],
            rotation: [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]],
        };
        let at = |x: f64, z: f64| catalog.location(1, pose, [10. + z, 2., 20. - x]);
        for (x, z, area) in [
            (0.5, 3., 7),
            (-0.5, 3., 1),
            (0.5, 0., 6),
            (-0.5, 0., 2),
            (0.5, -3., 5),
            (-0.5, -3., 3),
            (0.5, 4.5, 10),
            (1.5, 0., 10),
        ] {
            assert_eq!(at(x, z), Ok(HitArea::v212(area)), "{x} {z}");
        }
        for (path, value) in [
            ("/variants/0/class", json!("ground")),
            ("/variants/0/front_threshold_z", json!(1.5)),
            ("/source/helo_damage_sha256", json!("absent")),
            ("/source/retail_main_sha256", json!("a".repeat(64))),
        ] {
            let mut changed = fixture_v212();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(
                Catalog::from_bytes(&serde_json::to_vec(&changed).unwrap()).is_err(),
                "{path}"
            );
        }
    }
}
