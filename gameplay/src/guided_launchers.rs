//! Optional source-qualified guided launcher rules; the stock schema is unchanged.
//!
//! v1.0 rules grant the launchers through Skill 25 and the actor must own it.
//! 2.12 rules (`acquisition: supply_depot`, the 2.12 engine) sell them in the
//! Supply Depot: 2.12 skills grant no equipment, and Horizon checks a kit's
//! items against the character's Depot ownership bits before the kit reaches
//! gameplay, so the equipped launcher and sight are the ownership evidence.
use crate::{
    guided_launcher_motion::Steering,
    hospital_rockets::ammo_crc32,
    infantry_rockets::{self, Blast, Flight, Weapon},
    item_catalog::ItemCatalog,
};
use serde::Deserialize;
use serde_json::Value;
#[derive(Clone, Debug)]
pub struct Catalog {
    variants: [Variant; 3],
    pub(crate) guidance: Guidance,
    acquisition: Acquisition,
}
/// How a character comes to carry the launcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Acquisition {
    /// v1.0: granted by Skill 25, which the actor must own.
    Skill25,
    /// 2.12: a Supply Depot purchase, checked by Horizon when the kit is saved.
    SupplyDepot,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: String,
    application_id: u32,
    source: Source,
    guidance: Guidance,
    variants: [Variant; 3],
    /// Absent for v1.0 rules; `supply_depot` for 2.12 rules.
    #[serde(default)]
    acquisition: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Guidance {
    pub guided_max_range_m: f32,
    anchor_policy: String,
    pub anchor_y_m: Anchors,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Anchors {
    pub ground: f32,
    pub helo: f32,
    pub hospital: f32,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub faction: u8,
    pub item_id: u16,
    pub stock_sight_item_id: u16,
    pub ammo_token: u32,
    pub weapon: Weapon,
    pub flight: Flight,
    pub blast: Blast,
    pub steering: Steering,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    retail_elf_sha256: String,
    retail_archive_sha256: String,
    item_catalog_sha256: String,
    item_bindings_sha256: String,
    bootstrap_sha256: String,
    native_proof_sha256: String,
    skill_catalog_sha256: String,
}

/// The v1.0 native guidance proof. A 2.12 projection's proof comes from the
/// 2.12 engine and is checked for syntax here, like the other launcher proofs.
const V1_NATIVE_PROOF_SHA256: &str =
    "bff49759c5901d4328b66f82657a02b050ca2467a60dca399c4b6b0b4f6c51cb";

/// Ground, Helo and Hospital aim anchors (world-Y metres above the target
/// root) per build. 2.12: the seeds the 2.12 Ground, Helo and hospital
/// definition constructors store in the field the 2.12 aim point reads
/// (`project-retail-guided-launchers.py`, `w4guided_*` witness sections).
const V1_ANCHORS: [f32; 3] = [0.8, -2., 1.];
const V212_ANCHORS: [f32; 3] = [-1., -2., 1.];

impl Source {
    /// v1.0: the skill catalog is the Armory's skill purchase source. 2.12:
    /// the field names the Supply Depot catalog, which gameplay does not load,
    /// so it is checked for syntax (as the underbarrel launchers' Depot is).
    fn matches(&self, items: &ItemCatalog, native_elf: &str, v212: bool) -> bool {
        let Ok(combat) = items.retail_combat() else {
            return false;
        };
        self.names_one_build(
            native_elf,
            items.raw()["build"]["source_archive_sha256"].as_str(),
            combat.provenance(),
        ) && digest(&self.skill_catalog_sha256)
            && (v212
                || items
                    .retail_armory()
                    .and_then(|armory| armory.skill_purchases_sha256())
                    == Some(self.skill_catalog_sha256.as_str()))
    }

    /// Every identity names one build: the v1.0 engine, game archive, native
    /// binding report and pinned proof, or the 2.12 engine, game archive and
    /// Armory.
    fn names_one_build(
        &self,
        native_elf: &str,
        items_archive: Option<&str>,
        provenance: &Value,
    ) -> bool {
        let Some(build) = crate::retail_build::by_engine(&self.retail_elf_sha256) else {
            return false;
        };
        native_elf == build.engine
            && self.retail_archive_sha256 == build.game_archive
            && items_archive == Some(build.game_archive)
            && if build.is_v212() {
                digest(&self.native_proof_sha256)
                    && self.native_proof_sha256 != V1_NATIVE_PROOF_SHA256
            } else {
                self.native_proof_sha256 == V1_NATIVE_PROOF_SHA256
            }
            && build.combat_binds(
                provenance,
                &self.retail_archive_sha256,
                &self.item_catalog_sha256,
                &self.item_bindings_sha256,
                &self.bootstrap_sha256,
            )
    }
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl Variant {
    pub(crate) fn base(self) -> infantry_rockets::Variant {
        infantry_rockets::Variant {
            faction: self.faction,
            item_id: self.item_id,
            stock_sight_item_id: self.stock_sight_item_id,
            ammo_token: self.ammo_token,
            weapon: self.weapon,
            flight: self.flight,
            blast: self.blast,
        }
    }
    fn sight(&self, items: &ItemCatalog, weapon: &Value) -> Result<(), &'static str> {
        let invalid_role = "infantry_rocket_role_mismatch";
        let namespace = format!("FactionItemList{}:", self.faction + 1);
        if !items
            .retail_authored_ref(self.item_id)
            .is_some_and(|item| item.starts_with(&namespace))
        {
            return Err(invalid_role);
        }
        let sight_ref = items
            .retail_authored_ref(self.stock_sight_item_id)
            .filter(|sight| sight.starts_with(&namespace))
            .ok_or(invalid_role)?;
        let sight = &items.raw()["items"][sight_ref];
        let sight_name = sight["name"].as_str().ok_or(invalid_role)?;
        let attachments = &weapon["attachment_list"];
        if sight["item_type"].as_str() != Some("kAttachmentItem")
            || sight["definition"]["group"].as_str() != Some("attachments")
            || sight["definition"]["name"].as_str() != Some(sight_name)
            || items.raw()["definitions"]["attachments"][sight_name]["parameters"]["id"].as_str()
                != Some(sight_name)
            || weapon["required_sight_attachment"].as_str() != Some(sight_name)
            || !attachments
                .as_object()
                .is_some_and(|slots| slots.len() == 1)
            || attachments["WeaponAttachment0"]["WeaponAttachment"]["name"].as_str()
                != Some(sight_name)
        {
            return Err(invalid_role);
        }
        Ok(())
    }
    /// `v212`: the rules name the 2.12 engine. 2.12 rockets author 200
    /// character and 1300 vehicle and objective damage (v1.0: 175 and 1200).
    fn matches(self, ammo: &Value, v212: bool) -> bool {
        let (character, vehicle) = if v212 { (200., 1300.) } else { (175., 1200.) };
        let numbers = [
            ("launch_velocity", self.flight.speed_mps),
            ("m_fArmedTime", self.flight.armed_time_seconds),
            ("m_fLifetimeMax", self.flight.lifetime_seconds),
            (
                "rocketAutoExplodeDistance",
                self.flight.auto_explode_distance_m,
            ),
            (
                "rocketGuidedMaxDirectionChange",
                self.steering.guided_max_direction_change,
            ),
            (
                "rocketDumbCruiseStraightRange",
                self.steering.dumb_cruise_range_m,
            ),
        ];
        ammo["propulsion_strategy"].as_str() == Some("kWepPropulsionStrategyRocketGuided")
            && ammo["collisionType"].as_str() == Some("kWepProjCollisionShapeCapsule")
            && ammo["detonation_strategy"].as_str() == Some("kWepDetonationStrategyImpact")
            && ammo["explosion_strategy"].as_str() == Some("kWepExplosionStrategyDebris")
            && ammo["detonation_timer"].as_f64() == Some(0.)
            && self.weapon.magazine_size == 1
            && self.weapon.initial_magazine_count == 3
            && self.flight.speed_mps == 60.
            && self.flight.armed_time_seconds == 0.1
            && self.flight.lifetime_seconds == 10.
            && self.flight.age_grace_seconds == 2.
            && self.flight.auto_explode_distance_m == 150.
            && self.flight.radius_m == 0.05
            && self.flight.capsule_spine_local_xyz == [0., 0., 0.05]
            && ammo["radius"].as_f64() == Some(self.flight.radius_m)
            && ammo["capsuleHeight"].as_array().is_some_and(|v| {
                v.len() == 3
                    && v.iter()
                        .zip(self.flight.capsule_spine_local_xyz)
                        .all(|(v, n)| v.as_f64() == Some(n))
            })
            && numbers
                .into_iter()
                .all(|(key, v)| ammo[key].as_f64().map(|n| n as f32) == Some(v))
            && [
                (
                    "rocketGuidedDecisionTimeRange",
                    [
                        self.steering.guided_decision_min_seconds,
                        self.steering.guided_decision_max_seconds,
                    ],
                ),
                (
                    "rocketDumbDecisionTimeRange",
                    [
                        self.steering.dumb_decision_min_seconds,
                        self.steering.dumb_decision_max_seconds,
                    ],
                ),
                (
                    "rocketDumbDirectionChangeRange",
                    [
                        self.steering.dumb_direction_change_min,
                        self.steering.dumb_direction_change_max,
                    ],
                ),
            ]
            .into_iter()
            .all(|(key, pair)| {
                ammo[key].as_array().is_some_and(|v| {
                    v.len() == 2
                        && v.iter()
                            .zip(pair)
                            .all(|(v, n)| v.as_f64().map(|n| n as f32) == Some(n))
                })
            })
            && self.steering
                == Steering {
                    guided_decision_min_seconds: 0.01,
                    guided_decision_max_seconds: 0.1,
                    guided_max_direction_change: 0.07,
                    dumb_decision_min_seconds: 0.01,
                    dumb_decision_max_seconds: 0.01,
                    dumb_direction_change_min: 0.005,
                    dumb_direction_change_max: 0.005,
                    dumb_cruise_range_m: 2.,
                    dumb_max_range_m: 150.,
                }
            && ammo["damage"]["objective"].as_f64() == Some(f64::from(vehicle))
            && self.blast.character_hp == character
            && self.blast.vehicle_hp == vehicle
            && self.blast.half_radius_m == 2.
            && self.blast.outer_radius_m == 5.
            && self.blast.material_penetration == 1.7
            && self.blast.matches(ammo)
    }
}
impl Guidance {
    /// The build's range, policy and anchors.
    fn matches(&self, v212: bool) -> bool {
        let anchors = if v212 { V212_ANCHORS } else { V1_ANCHORS };
        self.anchor_policy == "retail_constructor_seed"
            && self.guided_max_range_m == 150.
            && [
                self.anchor_y_m.ground,
                self.anchor_y_m.helo,
                self.anchor_y_m.hospital,
            ] == anchors
    }
}
impl Acquisition {
    /// v1.0 rules name no acquisition; 2.12 rules must name the Supply Depot.
    fn of(value: Option<&str>, v212: bool) -> Option<Self> {
        match (value, v212) {
            (None, false) => Some(Self::Skill25),
            (Some("supply_depot"), true) => Some(Self::SupplyDepot),
            _ => None,
        }
    }
}
impl Catalog {
    pub(crate) fn is_v212(&self) -> bool {
        self.acquisition == Acquisition::SupplyDepot
    }

    #[cfg(test)]
    pub(crate) fn synthetic(variants: [Variant; 3]) -> Self {
        Self {
            variants,
            guidance: Guidance {
                guided_max_range_m: 150.,
                anchor_policy: "retail_constructor_seed".into(),
                anchor_y_m: Anchors {
                    ground: 0.8,
                    helo: -2.,
                    hospital: 1.,
                },
            },
            acquisition: Acquisition::Skill25,
        }
    }
    /// The 2.12 form: Supply Depot launchers and the 2.12 anchors.
    #[cfg(test)]
    pub(crate) fn synthetic_v212(variants: [Variant; 3]) -> Self {
        let mut catalog = Self::synthetic(variants);
        catalog.acquisition = Acquisition::SupplyDepot;
        catalog.guidance.anchor_y_m = Anchors {
            ground: V212_ANCHORS[0],
            helo: V212_ANCHORS[1],
            hospital: V212_ANCHORS[2],
        };
        catalog
    }

    pub fn variant(&self, faction: u8, item: u16) -> Option<&Variant> {
        self.variants
            .get(usize::from(faction))
            .filter(|v| v.item_id == item)
    }
    pub fn from_bytes(raw: &[u8], items: &ItemCatalog, elf: &str) -> Result<Self, &'static str> {
        if raw.len() > 1 << 20 {
            return Err("invalid_guided_launcher_rules");
        }
        let doc: Document =
            serde_json::from_slice(raw).map_err(|_| "invalid_guided_launcher_rules")?;
        let v212 = crate::retail_build::by_engine(&doc.source.retail_elf_sha256)
            .is_some_and(crate::retail_build::Build::is_v212);
        let acquisition = Acquisition::of(doc.acquisition.as_deref(), v212);
        if doc.schema != "mag_retail_guided_launchers_v1"
            || doc.application_id != 20231
            || items.application_id() != 20231
            || acquisition.is_none()
            || !doc.source.matches(items, elf, v212)
            || !doc.guidance.matches(v212)
        {
            return Err("guided_launcher_source_mismatch");
        }
        for (f, v) in doc.variants.iter().enumerate() {
            if usize::from(v.faction) != f
                || v.item_id != [1089, 2111, 3137][f]
                || v.stock_sight_item_id != [1091, 2113, 3139][f]
            {
                return Err("guided_launcher_role_mismatch");
            }
            let weapon = items
                .weapon_parameters(v.item_id)
                .map_err(|_| "guided_launcher_role_mismatch")?;
            v.sight(items, weapon)?;
            if !v.weapon.matches(weapon) {
                return Err("guided_launcher_weapon_mismatch");
            }
            let name = weapon["ammo_name"]
                .as_str()
                .ok_or("guided_launcher_ammo_mismatch")?;
            let ammo = &items.raw()["definitions"]["projectile_ammo"][name]["parameters"];
            if ammo["id"].as_str() != Some(name)
                || name != ["rocket_green", "rocket_black", "rocket_red"][f]
                || ammo_crc32(name) != Some(v.ammo_token)
                || !v.matches(ammo, v212)
            {
                return Err("guided_launcher_ammo_mismatch");
            }
        }
        Ok(Self {
            variants: doc.variants,
            guidance: doc.guidance,
            acquisition: acquisition.ok_or("guided_launcher_source_mismatch")?,
        })
    }
}
pub(crate) fn equipped<'a>(actor: &crate::Active, catalog: &'a Catalog) -> Option<&'a Variant> {
    let kit = actor.equipped_loadout()?;
    let slots = &kit.current_inventory()?.slots;
    let v = catalog.variant(actor.reservation.character.faction, slots[3]?)?;
    (slots[21] == Some(v.stock_sight_item_id)).then_some(v)
}
/// Whether the actor may use the catalog's launchers: v1.0 needs owned Skill
/// 25; a 2.12 Supply Depot launcher in an accepted kit is owned.
pub(crate) fn owns(actor: &crate::Active, catalog: &Catalog) -> bool {
    match catalog.acquisition {
        Acquisition::Skill25 => actor
            .reservation
            .character
            .skills
            .is_some_and(|s| s[0] & (1 << 25) != 0),
        Acquisition::SupplyDepot => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retail_build::{V1, V212};
    use serde_json::json;

    fn source(build: &crate::retail_build::Build, proof: &str) -> (Source, Value) {
        let (items, bindings, bootstrap) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
        let source: Source = serde_json::from_value(json!({
            "retail_elf_sha256": build.engine, "retail_archive_sha256": build.game_archive,
            "item_catalog_sha256": items, "item_bindings_sha256": bindings,
            "bootstrap_sha256": bootstrap, "native_proof_sha256": proof,
            "skill_catalog_sha256": "d".repeat(64)}))
        .unwrap();
        let provenance = if build.is_v212() {
            json!({"source_set":"retail-v2.12","engine_sha256":build.engine,
                "source_archive_sha256":build.game_archive,"catalog_sha256":items,
                "armory_sha256":bindings})
        } else {
            json!({"original_retail_elf_sha256":build.engine,
                "source_archive_sha256":build.game_archive,"catalog_sha256":items,
                "binding_report_sha256":bindings,"bootstrap_sha256":bootstrap})
        };
        (source, provenance)
    }

    #[test]
    fn each_build_needs_its_own_complete_identity_set() {
        let (v1, v1_provenance) = source(&V1, V1_NATIVE_PROOF_SHA256);
        assert!(v1.names_one_build(V1.engine, Some(V1.game_archive), &v1_provenance));
        let (v212, v212_provenance) = source(&V212, &"e".repeat(64));
        assert!(v212.names_one_build(V212.engine, Some(V212.game_archive), &v212_provenance));
        // Crossed engine, item archive or combat metadata.
        assert!(!v212.names_one_build(V1.engine, Some(V212.game_archive), &v212_provenance));
        assert!(!v212.names_one_build(V212.engine, Some(V1.game_archive), &v212_provenance));
        assert!(!v212.names_one_build(V212.engine, Some(V212.game_archive), &v1_provenance));
        assert!(!v1.names_one_build(V1.engine, Some(V1.game_archive), &v212_provenance));
        let (mut mixed, _) = source(&V212, &"e".repeat(64));
        mixed.retail_archive_sha256 = V1.game_archive.into();
        assert!(!mixed.names_one_build(V212.engine, Some(V212.game_archive), &v212_provenance));
        // The v1.0 proof stays pinned for v1.0 and is never a 2.12 proof.
        let (other_proof, _) = source(&V1, &"e".repeat(64));
        assert!(!other_proof.names_one_build(V1.engine, Some(V1.game_archive), &v1_provenance));
        let (v1_proof, _) = source(&V212, V1_NATIVE_PROOF_SHA256);
        assert!(!v1_proof.names_one_build(V212.engine, Some(V212.game_archive), &v212_provenance));
    }

    #[test]
    fn acquisition_and_anchors_follow_the_build() {
        assert_eq!(Acquisition::of(None, false), Some(Acquisition::Skill25));
        assert_eq!(
            Acquisition::of(Some("supply_depot"), true),
            Some(Acquisition::SupplyDepot)
        );
        // A 2.12 rule must name the Depot; a v1.0 rule may not.
        assert_eq!(Acquisition::of(None, true), None);
        assert_eq!(Acquisition::of(Some("supply_depot"), false), None);
        assert_eq!(Acquisition::of(Some("skill"), true), None);
        let v1 = Catalog::synthetic(std::array::from_fn(|_| variant(175., 1200.)));
        let v212 = Catalog::synthetic_v212(std::array::from_fn(|_| variant(200., 1300.)));
        assert!(v1.guidance.matches(false) && !v1.guidance.matches(true));
        assert!(v212.guidance.matches(true) && !v212.guidance.matches(false));
        let mut other = v212.guidance.clone();
        other.guided_max_range_m = 140.;
        assert!(!other.matches(true));
        let mut policy = v212.guidance.clone();
        policy.anchor_policy = "authored_placement".into();
        assert!(!policy.matches(true));
    }

    fn variant(character: f32, vehicle: f32) -> Variant {
        Variant {
            faction: 0,
            item_id: 1089,
            stock_sight_item_id: 1091,
            ammo_token: 1,
            weapon: infantry_rockets::Weapon {
                magazine_size: 1,
                initial_magazine_count: 3,
                refire_seconds: 0.9,
                reload_seconds: 4.3,
            },
            flight: Flight {
                radius_m: 0.05,
                capsule_spine_local_xyz: [0., 0., 0.05],
                speed_mps: 60.,
                armed_time_seconds: 0.1,
                auto_explode_distance_m: 150.,
                lifetime_seconds: 10.,
                age_grace_seconds: 2.,
            },
            blast: Blast {
                half_radius_m: 2.,
                outer_radius_m: 5.,
                material_penetration: 1.7,
                character_hp: character,
                vehicle_hp: vehicle,
            },
            steering: Steering {
                guided_decision_min_seconds: 0.01,
                guided_decision_max_seconds: 0.1,
                guided_max_direction_change: 0.07,
                dumb_decision_min_seconds: 0.01,
                dumb_decision_max_seconds: 0.01,
                dumb_direction_change_min: 0.005,
                dumb_direction_change_max: 0.005,
                dumb_cruise_range_m: 2.,
                dumb_max_range_m: 150.,
            },
        }
    }

    #[test]
    fn rocket_damage_pins_follow_the_build() {
        let ammo = |character: f64, vehicle: f64| {
            json!({"propulsion_strategy":"kWepPropulsionStrategyRocketGuided",
                "collisionType":"kWepProjCollisionShapeCapsule",
                "detonation_strategy":"kWepDetonationStrategyImpact",
                "explosion_strategy":"kWepExplosionStrategyDebris","detonation_timer":0.0,
                "launch_velocity":60.0,"m_fArmedTime":0.1,"m_fLifetimeMax":10.0,
                "rocketAutoExplodeDistance":150.0,"rocketGuidedMaxDirectionChange":0.07,
                "rocketDumbCruiseStraightRange":2.0,"radius":0.05,"capsuleHeight":[0.0,0.0,0.05],
                "rocketGuidedDecisionTimeRange":[0.01,0.1],"rocketDumbDecisionTimeRange":[0.01,0.01],
                "rocketDumbDirectionChangeRange":[0.005,0.005],
                "half_damage_radius":2.0,"full_damage_radius":5.0,"MaterialPenetration":1.7,
                "damage":{"character":character,"vehicle":vehicle,"objective":vehicle,
                    "vehicleAPierce":0.0,"vehicleARedux":0.0}})
        };
        let variant = |character: f32, vehicle: f32| Variant {
            faction: 0,
            item_id: 1089,
            stock_sight_item_id: 1091,
            ammo_token: 1,
            weapon: infantry_rockets::Weapon {
                magazine_size: 1,
                initial_magazine_count: 3,
                refire_seconds: 0.9,
                reload_seconds: 4.3,
            },
            flight: Flight {
                radius_m: 0.05,
                capsule_spine_local_xyz: [0., 0., 0.05],
                speed_mps: 60.,
                armed_time_seconds: 0.1,
                auto_explode_distance_m: 150.,
                lifetime_seconds: 10.,
                age_grace_seconds: 2.,
            },
            blast: Blast {
                half_radius_m: 2.,
                outer_radius_m: 5.,
                material_penetration: 1.7,
                character_hp: character,
                vehicle_hp: vehicle,
            },
            steering: Steering {
                guided_decision_min_seconds: 0.01,
                guided_decision_max_seconds: 0.1,
                guided_max_direction_change: 0.07,
                dumb_decision_min_seconds: 0.01,
                dumb_decision_max_seconds: 0.01,
                dumb_direction_change_min: 0.005,
                dumb_direction_change_max: 0.005,
                dumb_cruise_range_m: 2.,
                dumb_max_range_m: 150.,
            },
        };
        assert!(variant(175., 1200.).matches(&ammo(175., 1200.), false));
        assert!(!variant(175., 1200.).matches(&ammo(175., 1200.), true));
        assert!(variant(200., 1300.).matches(&ammo(200., 1300.), true));
        assert!(!variant(200., 1300.).matches(&ammo(200., 1300.), false));
    }
}
