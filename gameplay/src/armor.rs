//! Prototype armor and unobstructed grenade radius scalar, before HP quantization.
//!
//! separate f32 arithmetic at 003d9650..003d9718), 008fdf48.c (inventory slot12,
//! 007692f0.asm.txt (f32 division followed by vmaddfp interpolation).
//! Authored resources under the prototype's scripts directory:
//! damagemodel.lua SHA256 5d876822c4866afb271022dd6fa3d4b6473b0d87266f26a16a28cb44d426eba9;
//! armor_items.lua SHA256 22e0f478cd5e03d254a9c817d05aafd121c87d77c025500f0921442a8a7f1040;
//! collision_info.lua SHA256 9189738c2a33267bd15a0848dc856b8b9a939efecd4e4cc07ad2da04b7005e5d.
//! Owned incoming resistance is applied before armor. Incapacitated body
//! multipliers require an explicitly configured retail combat catalog.
//! Radius distance is an input from an upstream hit resolver: this module does
//! not find targets, simulate bounce, or establish visibility/penetration.
//! Already-resolved development damage must not be sent through this module.
use crate::item_catalog::{self, ArmorParameters, BodyParameters, GrenadeParameters, ItemCatalog};
use crate::replication::CharacterLoadout;
use serde::{Deserialize, Serialize};

/// Authored armor and body rows copied from the configured startup catalog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmorProfile {
    parameters: ArmorParameters,
    body: [BodyParameters; 16],
    incoming_base: f32,
    damage_taken: f32,
    explosive_taken: f32,
    impact_taken: f32,
    chemical_taken: f32,
}

/// A raw source amount with the two native armor penetration inputs. Location
/// is a body index (0..15), not an armor-area index. Zero damage is a valid result.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RawCharacterDamage {
    pub amount_hp: f32,
    pub armor_rating_redux: f32,
    pub armor_prevention_redux: f32,
    pub hit_location: u8,
}

impl ArmorProfile {
    pub fn from_retail_loadout(
        loadout: &CharacterLoadout,
        catalog: &crate::retail_combat::RetailCombatCatalog,
    ) -> Result<Self, &'static str> {
        let inventory = loadout
            .current_inventory()
            .ok_or("unsupported_inventory_index")?;
        // A single live character cannot invalidate a world damage batch.
        // Keep the configured body rows and resistances even without armor.
        let item = inventory.slots[12];
        let parameters = match item.and_then(|id| catalog.armor_for_reduction(id).ok()) {
            Some(armor) => ArmorParameters {
                armor_type: armor.armor_type,
                rating: armor.rating as f32,
                prevention: armor.prevention as f32,
                coverage: armor.coverage.map(|v| v as f32),
            },
            None => {
                static WARN: std::sync::Once = std::sync::Once::new();
                WARN.call_once(|| {
                    use std::io::Write;
                    let reason = if item.is_some() {
                        "unsupported_retail_armor"
                    } else {
                        "missing_armor_item"
                    };
                    let event = serde_json::json!({
                        "event":"character_unarmored","reason":reason,"slot":12,"item":item
                    });
                    let _ = writeln!(std::io::stderr(), "{event}");
                });
                ArmorParameters {
                    armor_type: 0,
                    rating: 0.,
                    prevention: 0.,
                    coverage: [0.; 4],
                }
            }
        };
        let mut body = [BodyParameters {
            armor_area: 0,
            multiplier: 0.0,
        }; 16];
        for row in catalog.body() {
            body[usize::from(row.location)] = BodyParameters {
                armor_area: usize::from(row.armor_area),
                multiplier: row.multiplier as f32,
            };
        }
        Ok(Self {
            parameters,
            body,
            incoming_base: 1.0,
            damage_taken: 0.0,
            explosive_taken: 0.0,
            impact_taken: 0.0,
            chemical_taken: 0.0,
        })
    }
    /// Retain this actor's armor and resistance modifiers while selecting the
    /// explicitly configured body multipliers for incapacitated damage.
    pub fn for_incapacitated(
        mut self,
        catalog: &crate::retail_combat::RetailCombatCatalog,
    ) -> Result<Self, &'static str> {
        for row in catalog.body() {
            let multiplier = row
                .incapacitated_multiplier
                .ok_or("missing_incapacitated_body_multiplier")?;
            let multiplier = multiplier as f32;
            if !multiplier.is_finite() || multiplier < 0.0 {
                return Err("invalid_incapacitated_body_multiplier");
            }
            self.body[usize::from(row.location)].multiplier = multiplier;
        }
        Ok(self)
    }

    pub fn from_item_id(item_id: u16) -> Result<Self, &'static str> {
        Self::from_item_id_with_catalog(item_id, item_catalog::bundled()?)
    }
    pub fn from_item_id_with_catalog(
        item_id: u16,
        catalog: &ItemCatalog,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            parameters: catalog.armor(item_id)?,
            body: catalog.body(),
            incoming_base: 1.0,
            damage_taken: 0.0,
            explosive_taken: 0.0,
            impact_taken: 0.0,
            chemical_taken: 0.0,
        })
    }
    pub fn from_loadout(loadout: &CharacterLoadout) -> Result<Self, &'static str> {
        Self::from_loadout_with_catalog(loadout, item_catalog::bundled()?)
    }
    pub fn from_loadout_with_catalog(
        loadout: &CharacterLoadout,
        catalog: &ItemCatalog,
    ) -> Result<Self, &'static str> {
        if let Ok(retail) = catalog.retail_combat() {
            return Self::from_retail_loadout(loadout, retail);
        }
        let inventory = loadout
            .current_inventory()
            .ok_or("unsupported_inventory_index")?;
        Self::from_item_id_with_catalog(inventory.slots[12].ok_or("missing_armor_item")?, catalog)
    }
    /// One-based authored item type, or zero for an unarmored character.
    pub fn armor_type(self) -> u8 {
        self.parameters.armor_type
    }

    pub fn with_modifiers(mut self, modifiers: &crate::skill_catalog::OwnedModifiers) -> Self {
        self.damage_taken = modifiers.value("kCharModDamageTaken");
        self.explosive_taken = modifiers.value("kCharModExplosiveDamageTaken");
        self.impact_taken = modifiers.value("kCharModImpactDamageTaken");
        self.chemical_taken = modifiers.value("kCharModChemicalDamageTaken");
        self
    }
    /// Native friendly damage replaces the ordinary base before owned additions.
    pub fn with_incoming_base(mut self, base: f32) -> Result<Self, &'static str> {
        if !base.is_finite() || !(0.0..=100.0).contains(&base) {
            return Err("invalid_incoming_damage_base");
        }
        self.incoming_base = base;
        Ok(self)
    }
    pub fn incoming_scale(self, kind: crate::damage::DamageKind) -> f32 {
        let resistance = match kind {
            crate::damage::DamageKind::Explosive => self.explosive_taken,
            crate::damage::DamageKind::ExternalKinetic => self.impact_taken,
            crate::damage::DamageKind::Poison => self.chemical_taken,
            _ => 0.0,
        };
        crate::damage::incoming_damage_scale(self.incoming_base, self.damage_taken, resistance)
    }
    /// Recorded arithmetic inputs; no damage is applied by this audit method.
    pub fn calculation(
        self,
        raw: RawCharacterDamage,
        kind: crate::damage::DamageKind,
    ) -> Result<serde_json::Value, &'static str> {
        let amount = self.adjust_for_kind(raw, kind)?;
        let body = self.body[usize::from(raw.hit_location)];
        let scale = self.incoming_scale(kind);
        Ok(
            serde_json::json!({"raw_amount_hp":raw.amount_hp,"incoming_damage_base":self.incoming_base,"incoming_damage_scale":scale,
            "after_owned_modifier_hp":raw.amount_hp*scale,"armor_type":self.armor_type(),
            "armor_rating":self.parameters.rating,"armor_rating_reduction":raw.armor_rating_redux,
            "armor_prevention":self.parameters.prevention,"armor_prevention_reduction":raw.armor_prevention_redux,
            "coverage":self.parameters.coverage[body.armor_area],"body_multiplier":body.multiplier,
            "after_armor_hp":amount}),
        )
    }
    pub fn adjust(self, raw: RawCharacterDamage) -> Result<f32, &'static str> {
        self.adjust_for_kind(raw, crate::damage::DamageKind::Bullet)
    }
    /// Native SimCharacter::ApplyDamage multiplies incoming raw damage before
    /// MagDamageModel::AdjustDamage, including before armor rating subtraction.
    pub fn adjust_for_kind(
        self,
        raw: RawCharacterDamage,
        kind: crate::damage::DamageKind,
    ) -> Result<f32, &'static str> {
        let body = self
            .body
            .get(usize::from(raw.hit_location))
            .ok_or("invalid_damage_location")?;
        if !raw.amount_hp.is_finite() || raw.amount_hp < 0.0 {
            return Err("invalid_raw_damage_amount");
        }
        if !raw.armor_rating_redux.is_finite()
            || !raw.armor_prevention_redux.is_finite()
            || raw.armor_rating_redux < 0.0
            || raw.armor_prevention_redux < 0.0
        {
            return Err("invalid_armor_reduction");
        }
        // Keep native operation order with the configured rating/prevention: each subtraction/product rounds as f32, with no FMA.
        let scale = self.incoming_scale(kind);
        let incoming = raw.amount_hp * scale;
        let rating = (self.parameters.rating - raw.armor_rating_redux).max(0.0);
        let after_rating = (incoming - rating).max(0.0);
        let prevention = (self.parameters.prevention - raw.armor_prevention_redux).max(0.0);
        let coverage = self.parameters.coverage[body.armor_area].max(0.0);
        let coverage_product = prevention * coverage;
        let armor_scale = 1.0_f32 - coverage_product;
        let body_scale = body.multiplier * armor_scale;
        let result = (after_rating * body_scale).max(0.0);
        if !result.is_finite() {
            return Err("invalid_adjusted_damage_amount");
        }
        Ok(result)
    }
}

/// Verified Valor frag item42 only. Retained valor-frag-ammo.lua authors raw200,
/// radius9/half-radius5, APierce0/ARedux.3. Native DoDamage109d748 supplies missing
/// half-scale.5; full-scale defaults0. No other grenade kind is implied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrenadeProfile {
    parameters: GrenadeParameters,
    character_blast_rules: crate::blast_rules::CharacterBlastRules,
}
impl GrenadeProfile {
    pub fn from_item_id(item_id: u16) -> Result<Self, &'static str> {
        Self::from_item_id_with_catalog(item_id, item_catalog::bundled()?)
    }
    pub fn from_item_id_with_catalog(
        item_id: u16,
        catalog: &ItemCatalog,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            parameters: catalog.grenade(item_id)?,
            character_blast_rules: catalog.character_blast_rules(),
        })
    }

    pub fn raw_amount(self, distance: f32) -> Result<f32, &'static str> {
        Ok(self.parameters.damage.character * self.radius_scale(distance)?)
    }

    pub(crate) fn radius_scale(self, distance: f32) -> Result<f32, &'static str> {
        native_radial_scale(
            distance,
            self.parameters.half_radius,
            self.parameters.full_radius,
        )
    }

    pub fn native_damage_type(self) -> u8 {
        self.character_blast_rules.damage_type
    }
    /// The original callback overrides authored armor penetration and body location.
    pub fn native_character_damage(
        self,
        distance: f32,
    ) -> Result<RawCharacterDamage, &'static str> {
        Ok(native_character_blast_damage(
            self.raw_amount(distance)?,
            self.character_blast_rules,
        ))
    }
    /// Low-level authored profile for comparisons; the live blast resolver uses
    /// native_character_damage, never these authored penetration parameters.
    pub fn raw_character_damage(
        self,
        distance: f32,
        hit_location: u8,
    ) -> Result<RawCharacterDamage, &'static str> {
        Ok(RawCharacterDamage {
            amount_hp: self.raw_amount(distance)?,
            armor_rating_redux: self.parameters.damage.armor_pierce,
            armor_prevention_redux: self.parameters.damage.armor_redux,
            hit_location,
        })
    }
    pub fn adjusted_amount(
        self,
        distance: f32,
        armor: ArmorProfile,
        hit_location: u8,
    ) -> Result<f32, &'static str> {
        armor.adjust_for_kind(
            RawCharacterDamage {
                amount_hp: self.raw_amount(distance)?,
                armor_rating_redux: self.parameters.damage.armor_pierce,
                armor_prevention_redux: self.parameters.damage.armor_redux,
                hit_location,
            },
            crate::damage::DamageKind::Explosive,
        )
    }
}

/// Falloff shared by original grenade and rocket debris callbacks.
pub(crate) fn native_radial_scale(
    distance: f32,
    half_radius: f32,
    outer_radius: f32,
) -> Result<f32, &'static str> {
    if !distance.is_finite() || distance < 0.0 {
        return Err("invalid_explosion_distance");
    }
    let scale = if distance <= half_radius {
        // Native lerp(1,.5,d/5) uses vmaddfp after fdivs.
        (-0.5_f32).mul_add(distance / half_radius, 1.0)
    } else if distance < outer_radius {
        (-0.5_f32).mul_add((distance - half_radius) / (outer_radius - half_radius), 0.5)
    } else {
        0.0
    };
    Ok(scale)
}

/// Apply the native Character callback's armor and location fields to a
/// qualified dose from its own ammo-specific Character channel.
pub(crate) fn native_character_blast_damage(
    amount_hp: f32,
    rules: crate::blast_rules::CharacterBlastRules,
) -> RawCharacterDamage {
    RawCharacterDamage {
        amount_hp,
        armor_rating_redux: rules.armor_rating_reduction,
        armor_prevention_redux: rules.armor_prevention_reduction,
        hit_location: rules.hit_location,
    }
}

#[cfg(test)]
mod incapacitated_tests {
    use super::*;
    use crate::retail_combat::RetailCombatCatalog;
    use serde_json::{Value, json};

    // Independently authored synthetic rows; no extracted game parameters.
    fn metadata() -> Value {
        json!({
            "schema_version":2,"application_id":20231,"status":"synthetic",
            "authority":{"bullet_damage":true,"armor_reduction":true,"body_damage":true,
                "grenade_damage":false,"grenade_physics":false,"healing_schedule":false,"ammo_tokens":false},
            "provenance":{},"bullets":{},"armor":{},"grenades":{},"healing":{},"unsupported":{},
            "body":(0..16).map(|location| json!({"location":location,"armor_area":location%4,
                "multiplier":3.0,"incapacitated_multiplier":0.5+f64::from(location)/8.0,"source":{}})).collect::<Vec<_>>(),
            "limitations":[]
        })
    }
    fn profile() -> ArmorProfile {
        ArmorProfile {
            parameters: ArmorParameters {
                armor_type: 1,
                rating: 3.0,
                prevention: 0.25,
                coverage: [0.5; 4],
            },
            body: std::array::from_fn(|location| BodyParameters {
                armor_area: location % 4,
                multiplier: 3.0,
            }),
            incoming_base: 1.0,
            damage_taken: 0.25,
            explosive_taken: 0.0,
            impact_taken: 0.0,
            chemical_taken: 0.0,
        }
    }
    fn hit(location: u8) -> RawCharacterDamage {
        RawCharacterDamage {
            amount_hp: 28.0,
            armor_rating_redux: 0.0,
            armor_prevention_redux: 0.0,
            hit_location: location,
        }
    }

    #[test]
    fn incoming_base_is_validated_and_composed_additively_before_rating() {
        let mut armor = profile();
        armor.parameters.prevention = 0.0;
        armor.body[0].multiplier = 1.0;
        armor.explosive_taken = 0.25;
        armor.impact_taken = -0.25;
        armor.chemical_taken = 0.5;
        let raw = RawCharacterDamage {
            amount_hp: 20.0,
            ..hit(0)
        };
        let armor = armor.with_incoming_base(0.25).unwrap();
        use crate::damage::DamageKind;
        for (kind, amount) in [
            (DamageKind::Bullet, 7.0),
            (DamageKind::Swipe, 7.0),
            (DamageKind::Explosive, 12.0),
            (DamageKind::ExternalKinetic, 2.0),
            (DamageKind::Poison, 17.0),
        ] {
            assert_eq!(armor.adjust_for_kind(raw, kind), Ok(amount));
        }
        // Zero base still admits positive owned modifiers; it is not an early deny.
        assert_eq!(armor.with_incoming_base(0.0).unwrap().adjust(raw), Ok(2.0));
        let audit = armor.calculation(raw, DamageKind::Bullet).unwrap();
        assert_eq!(audit["incoming_damage_base"], 0.25);
        assert_eq!(audit["after_owned_modifier_hp"], 10.0);
        assert_eq!(audit["after_armor_hp"], 7.0);
        for invalid in [f32::NAN, f32::INFINITY, -0.01, 100.01] {
            assert_eq!(
                armor.with_incoming_base(invalid),
                Err("invalid_incoming_damage_base")
            );
        }
        assert!(armor.with_incoming_base(100.0).is_ok());
    }

    /// Armor tiers that author no flat rating and full prevention differ only
    /// by per-area coverage; penetrating ammo lowers prevention before the
    /// coverage product, and owned damage-taken modifiers scale first.
    #[test]
    fn coverage_only_armor_tiers_reduce_by_coverage_and_penetration() {
        let tier = |coverage: f32| {
            let mut armor = profile();
            armor.parameters.rating = 0.0;
            armor.parameters.prevention = 1.0;
            armor.parameters.coverage = [coverage; 4];
            armor.damage_taken = 0.0;
            armor.body = std::array::from_fn(|location| BodyParameters {
                armor_area: location % 4,
                multiplier: if location == 9 { 2.0 } else { 1.0 },
            });
            armor
        };
        let shot = |pierce: f32, location: u8| RawCharacterDamage {
            amount_hp: 40.0,
            armor_rating_redux: 0.0,
            armor_prevention_redux: pierce,
            hit_location: location,
        };
        let (unarmored, light, heavy) = (tier(0.0), tier(0.25), tier(0.5));
        assert_eq!(unarmored.adjust(shot(0.0, 0)), Ok(40.0));
        assert_eq!(light.adjust(shot(0.0, 0)), Ok(30.0));
        assert_eq!(heavy.adjust(shot(0.0, 0)), Ok(20.0));
        // Prevention 1.0-0.5 halves what coverage stops.
        assert_eq!(heavy.adjust(shot(0.5, 0)), Ok(30.0));
        assert_eq!(unarmored.adjust(shot(0.5, 0)), Ok(40.0));
        // Penetration beyond prevention clamps to no protection, never extra damage.
        assert_eq!(heavy.adjust(shot(2.0, 0)), Ok(40.0));
        // Location multipliers compose with, and do not bypass, the armor factor.
        assert_eq!(heavy.adjust(shot(0.0, 9)), Ok(40.0));
        // An owned damage-taken reduction applies before armor.
        let mut resistant = heavy;
        resistant.damage_taken = -0.25;
        assert_eq!(resistant.adjust(shot(0.0, 0)), Ok(15.0));
        let audit = heavy
            .calculation(shot(0.5, 0), crate::damage::DamageKind::Bullet)
            .unwrap();
        assert_eq!(audit["armor_rating"], 0.0);
        assert_eq!(audit["coverage"], 0.5);
        assert_eq!(audit["after_armor_hp"], 30.0);
    }

    #[test]
    fn incapacitated_damage_uses_all_explicit_body_rows_and_preserves_actor_armor_and_modifiers() {
        let catalog = RetailCombatCatalog::from_json(&metadata().to_string()).unwrap();
        let living = profile();
        let downed = living.for_incapacitated(&catalog).unwrap();
        for location in 0..16 {
            // 28*1.25-3=32; armor factor=1-0.25*0.5=0.875.
            assert_eq!(
                downed.adjust(hit(location)),
                Ok(14.0 + 3.5 * f32::from(location))
            );
            assert_eq!(living.adjust(hit(location)), Ok(84.0));
        }
        assert_eq!(downed.parameters, living.parameters);
        assert_eq!(downed.damage_taken, living.damage_taken);
    }

    #[test]
    fn incapacitated_profile_requires_every_explicit_row_without_changing_legacy_living_damage() {
        let mut value = metadata();
        for row in value["body"].as_array_mut().unwrap() {
            row.as_object_mut()
                .unwrap()
                .remove("incapacitated_multiplier");
        }
        let legacy = RetailCombatCatalog::from_json(&value.to_string()).unwrap();
        assert_eq!(profile().adjust(hit(2)), Ok(84.0));
        assert_eq!(
            profile().for_incapacitated(&legacy),
            Err("missing_incapacitated_body_multiplier")
        );
        let mut value = metadata();
        value["body"][15]
            .as_object_mut()
            .unwrap()
            .remove("incapacitated_multiplier");
        let incomplete = RetailCombatCatalog::from_json(&value.to_string()).unwrap();
        assert_eq!(
            profile().for_incapacitated(&incomplete),
            Err("missing_incapacitated_body_multiplier")
        );
    }
}
