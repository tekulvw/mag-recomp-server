//! Owned character modifiers loaded from the authored disk skill table.
//! Native Reset/ChangeModifier (003bf8d0/003bf8f8) zero slots and add f32
//! values in ascending skill order. Faction type/value fallback is independent
//! (008742a0/00874304); zero selects the corresponding Default field.
//!
//! The 2.12 table lists each skill's effects as a `Modifiers` array on its
//! Default row (one skill may change several values). Those rows are summed
//! the same way; 2.12 modifier kinds this worker does not model are kept
//! visible through `unmodelled_modifiers` instead of failing or being guessed.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};
#[derive(Clone, Debug)]
struct Skill {
    available: [bool; 3],
    modifier: [Vec<(usize, f32)>; 3],
}
#[derive(Clone, Debug)]
pub struct SkillCatalog {
    application_id: u32,
    skills: BTreeMap<usize, Skill>,
    unmodelled_modifiers: BTreeSet<String>,
}
#[derive(Clone, Copy, Debug)]
pub struct OwnedModifiers {
    values: [f32; SLOT_COUNT],
}
impl Default for OwnedModifiers {
    fn default() -> Self {
        Self {
            values: [0.0; SLOT_COUNT],
        }
    }
}
// Recovered native enum names, not authored modifier amounts.
const MODIFIER_TYPES: &[&str] = &[
    "kCharModNone",
    "kCharModHealth",
    "kCharModSprintTime",
    "kCharModParachuteControl",
    "kCharModDamageTaken",
    "kCharModExplosiveDamageTaken",
    "kCharModImpactDamageTaken",
    "kCharModChemicalDamageTaken",
    "kCharModFlashBangTime",
    "kCharModResupplyRate",
    "kCharModAutoHeal",
    "kCharModAutoRepair",
    "kCharModMovementSpeed",
    "kCharModHoldBreathTime",
    "kCharModDetectionSpeed",
    "kCharModSecureAndHoldTime",
    "kCharModAcousticDetectionRange",
    "kCharModDemolitionTime",
    "kCharModIncapacitatedTime",
    "kCharModResuscitatePercent",
    "kCharModRepairAmount",
    "kCharModHealAmount",
    "kCharModStaminaRecovery",
    "kCharModReloadTime",
    "kCharModAssaultRifleReloadTime",
    "kCharModAssaultRifleBarrelWander",
    "kCharModAssaultRifleKnock",
    "kCharModGrenadeThrowPower",
    "kCharModGrenadeLauncherReloadTime",
    "kCharModKnifeReach",
    "kCharModKnifeSpeed",
    "kCharModMachineGunReloadTime",
    "kCharModMachineGunKnock",
    "kCharModRocketLauncherReloadTime",
    "kCharModSideArmRefireTime",
    "kCharModSideArmSwapTime",
    "kCharModSideArmReloadTime",
    "kCharModSniperRifleReloadTime",
    "kCharModSniperRifleBarrelWander",
    "kCharModCloseQuartersReloadTime",
    "kCharModCloseQuartersKnock",
];
// These slots exist only in the 2.12 Default.Modifiers lists. Keep the
// legacy single-modifier parser and its accepted names unchanged.
const V212_TYPES: &[&str] = &[
    "kCharModKnifeDamage",
    "kCharModHealRechargeRate",
    "kCharModVehicleMinDamageCausingVel",
    "kCharModVehicleImpactDamage",
];
const SLOT_COUNT: usize = MODIFIER_TYPES.len() + V212_TYPES.len();

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn modifier_type(row: &Value) -> io::Result<Option<usize>> {
    match row.get("Modifier") {
        None => Ok(None),
        Some(Value::String(value)) if value == "kCharModNone" => Ok(None),
        Some(Value::String(value)) => MODIFIER_TYPES
            .iter()
            .position(|v| *v == value)
            .map(Some)
            .ok_or_else(|| invalid("unknown skill modifier type")),
        _ => Err(invalid("invalid skill modifier type")),
    }
}
fn modifier_value(row: &Value) -> io::Result<f32> {
    let Some(value) = row.get("ModifierValue") else {
        return Ok(0.0);
    };
    let number = value
        .as_f64()
        .ok_or_else(|| invalid("invalid skill modifier value"))? as f32;
    if !number.is_finite() {
        return Err(invalid("nonfinite skill modifier value"));
    }
    Ok(number)
}
/// A Default row's `Modifiers` list. Kinds outside the supported tables are
/// recorded in `unmodelled` and contribute nothing.
fn modifier_list(
    list: &Value,
    v212: bool,
    skill_id: usize,
    unmodelled: &mut BTreeSet<String>,
) -> io::Result<Vec<(usize, f32)>> {
    let entries = list
        .as_array()
        .ok_or_else(|| invalid("invalid skill modifier list"))?;
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries {
        if !entry.is_object() || entry.get("Modifier").is_none() {
            return Err(invalid("invalid skill modifier list entry"));
        }
        if v212
            && let Some(name) = entry["Modifier"].as_str()
            && let Some(index) = V212_TYPES.iter().position(|kind| *kind == name)
        {
            if entry.get("ModifierValue").is_some()
                && let Ok(value) = modifier_value(entry)
                && match name {
                    "kCharModHealRechargeRate" | "kCharModVehicleMinDamageCausingVel" => {
                        value <= 0.
                    }
                    _ => value >= 0.,
                }
            {
                result.push((MODIFIER_TYPES.len() + index, value));
            } else {
                eprintln!("warning: ignoring invalid {name} for skill {skill_id}");
            }
            continue;
        }
        let value = modifier_value(entry)?;
        match entry.get("Modifier") {
            Some(Value::String(name))
                if name.len() > "kCharMod".len()
                    && name.starts_with("kCharMod")
                    && name[8..].bytes().all(|b| b.is_ascii_alphanumeric())
                    && !MODIFIER_TYPES.contains(&name.as_str()) =>
            {
                unmodelled.insert(name.clone());
            }
            _ => {
                if let Some(kind) = modifier_type(entry)? {
                    result.push((kind, value));
                }
            }
        }
    }
    Ok(result)
}
impl SkillCatalog {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let raw = serde_json::from_reader(io::BufReader::new(std::fs::File::open(path)?))
            .map_err(|e| invalid(&e.to_string()))?;
        Self::from_value(raw)
    }
    pub fn from_value(raw: Value) -> io::Result<Self> {
        if !matches!(
            (
                raw.get("schema_version").and_then(Value::as_u64),
                raw.get("application_id").and_then(Value::as_u64)
            ),
            (Some(1), Some(20230)) | (Some(2), Some(20231))
        ) {
            return Err(invalid("unsupported skill catalog schema or application"));
        }
        let rows = raw
            .pointer("/table/Skills")
            .and_then(Value::as_object)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| invalid("missing skill table"))?;
        let mut skills = BTreeMap::new();
        let mut unmodelled_modifiers = BTreeSet::new();
        for (key, row) in rows {
            let id = key
                .strip_prefix("MagCharacterSkill")
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|v| *v < 160)
                .ok_or_else(|| invalid("invalid skill ordinal"))?;
            if key != &format!("MagCharacterSkill{id}") {
                return Err(invalid("invalid skill ordinal spelling"));
            }
            let row = row
                .get("MagCharacterSkill")
                .and_then(Value::as_object)
                .ok_or_else(|| invalid("invalid skill row"))?;
            if ["Default", "Green", "Black", "Red"]
                .iter()
                .any(|name| row.get(*name).is_some_and(|value| !value.is_object()))
            {
                return Err(invalid("invalid skill faction/default row"));
            }
            let default = row.get("Default").unwrap_or(&Value::Null);
            if ["Green", "Black", "Red"]
                .iter()
                .any(|name| row.get(*name).is_some_and(|f| f.get("Modifiers").is_some()))
            {
                return Err(invalid("unsupported faction skill modifier list"));
            }
            let default_list = match default.get("Modifiers") {
                None => None,
                Some(_)
                    if default.get("Modifier").is_some()
                        || default.get("ModifierValue").is_some() =>
                {
                    return Err(invalid("mixed skill modifier forms"));
                }
                Some(list) => Some(modifier_list(
                    list,
                    raw["application_id"] == 20231,
                    id,
                    &mut unmodelled_modifiers,
                )?),
            };
            let default_type = modifier_type(default)?;
            let default_value = modifier_value(default)?;
            let mut skill = Skill {
                available: [false; 3],
                modifier: std::array::from_fn(|_| Vec::new()),
            };
            for (f, name) in ["Green", "Black", "Red"].into_iter().enumerate() {
                let faction = row.get(name).unwrap_or(&Value::Null);
                skill.available[f] = match faction.get("Available") {
                    None => false,
                    Some(Value::Bool(v)) => *v,
                    _ => return Err(invalid("invalid skill availability")),
                };
                if let Some(list) = &default_list {
                    if faction.get("Modifier").is_some() || faction.get("ModifierValue").is_some() {
                        return Err(invalid("mixed skill modifier forms"));
                    }
                    skill.modifier[f] = list.clone();
                    continue;
                }
                let kind = modifier_type(faction)?.or(default_type);
                let value = modifier_value(faction)?;
                let value = if value == 0.0 { default_value } else { value };
                skill.modifier[f] = kind.map(|kind| (kind, value)).into_iter().collect();
            }
            if skills.insert(id, skill).is_some() {
                return Err(invalid("duplicate skill ordinal"));
            }
        }
        // Check the largest possible stack in resolve order. Only discard the
        // offending entry, and warn once even when all factions share it.
        let mut warned = BTreeSet::new();
        for faction in 0..3 {
            let mut totals = [0_f32; V212_TYPES.len()];
            for (&id, skill) in skills.iter_mut().filter(|(_, s)| s.available[faction]) {
                skill.modifier[faction].retain(|&(kind, value)| {
                    let Some(index) = kind.checked_sub(MODIFIER_TYPES.len()) else {
                        return true;
                    };
                    let name = V212_TYPES[index];
                    let sum = totals[index] + value;
                    if !sum.is_finite()
                        || (name == "kCharModHealRechargeRate" && sum <= -1.)
                        || (name == "kCharModVehicleMinDamageCausingVel" && sum < -1.)
                    {
                        if warned.insert((id, name)) {
                            eprintln!("warning: ignoring invalid cumulative {name} at skill {id}");
                        }
                        return false;
                    }
                    totals[index] = sum;
                    true
                });
            }
        }
        Ok(Self {
            application_id: raw["application_id"].as_u64().unwrap() as u32,
            skills,
            unmodelled_modifiers,
        })
    }
    pub fn application_id(&self) -> u32 {
        self.application_id
    }
    /// Authored modifier kinds this worker loads but does not apply.
    pub fn unmodelled_modifiers(&self) -> impl Iterator<Item = &str> {
        self.unmodelled_modifiers.iter().map(String::as_str)
    }
    pub fn resolve(&self, faction: u8, owned: &[u32; 5]) -> Result<OwnedModifiers, &'static str> {
        let faction = usize::from(faction);
        if faction >= 3 {
            return Err("unsupported_skill_faction");
        }
        let mut result = OwnedModifiers::default();
        for id in 0..160 {
            if owned[id / 32] & (1u32 << (id % 32)) == 0 {
                continue;
            }
            let skill = self.skills.get(&id).ok_or("undefined_owned_skill")?;
            if !skill.available[faction] {
                return Err("unavailable_owned_skill");
            }
            for (kind, value) in &skill.modifier[faction] {
                let total = &mut result.values[*kind];
                *total += value;
                if !total.is_finite() {
                    return Err("nonfinite_owned_modifier");
                }
            }
        }
        result.max_health_quarter_points()?;
        Ok(result)
    }
}

impl OwnedModifiers {
    /// Compose from immutable owned base slots. Calling this on an already
    /// combined value would double leadership; Engine keeps its base unchanged.
    pub fn with_leadership(
        self,
        passives: &crate::leadership_passives::PassiveModifiers,
    ) -> Result<Self, &'static str> {
        let mut result = self;
        for (kind, amount) in passives.iter() {
            let index = MODIFIER_TYPES
                .iter()
                .position(|name| *name == kind.as_str())
                .ok_or("unsupported_leadership_modifier")?;
            result.values[index] += amount;
            if !result.values[index].is_finite() {
                return Err("nonfinite_combined_modifier");
            }
        }
        result.max_health_quarter_points()?;
        Ok(result)
    }

    pub fn value(&self, name: &str) -> f32 {
        MODIFIER_TYPES
            .iter()
            .chain(V212_TYPES)
            .position(|kind| *kind == name)
            .map_or(0.0, |id| self.values[id])
    }
    /// Native ApplyModifiers 0078b3c0 uses fmadds, then a 1HP lower bound.
    pub fn max_health_hp(&self) -> f32 {
        100.0_f32
            .mul_add(self.value("kCharModHealth"), 100.0)
            .max(1.0)
    }
    pub fn max_health_quarter_points(&self) -> Result<u16, &'static str> {
        let hp = self.max_health_hp();
        let points = (hp * 4.0).trunc();
        if !hp.is_finite() || points >= 4096.0 {
            return Err("skill_health_exceeds_wire_bounds");
        }
        Ok(points as u16)
    }
}

#[cfg(test)]
pub(crate) fn synthetic_owned(modifiers: Value) -> OwnedModifiers {
    SkillCatalog::from_value(serde_json::json!({
        "schema_version":2, "application_id":20231,
        "table":{"Skills":{"MagCharacterSkill1":{"MagCharacterSkill":{
            "Default":{"Modifiers":modifiers}, "Green":{"Available":true}
        }}}}
    }))
    .unwrap()
    .resolve(0, &[2, 0, 0, 0, 0])
    .unwrap()
}

#[cfg(test)]
mod application_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn catalog_identity_tracks_the_schema_used_for_owned_modifiers() {
        for (schema, application) in [(1, 20230), (2, 20231)] {
            let mut raw = json!({"schema_version":schema,"application_id":application,
            "table":{"Skills":{"MagCharacterSkill1":{"MagCharacterSkill":{
                "Default":{"Modifier":"kCharModHealth","ModifierValue":0.5},
                "Green":{"Available":true}
            }}}}});
            let catalog = SkillCatalog::from_value(raw.clone()).unwrap();
            assert_eq!(catalog.application_id(), application);
            assert_eq!(
                catalog
                    .resolve(0, &[2, 0, 0, 0, 0])
                    .unwrap()
                    .max_health_quarter_points(),
                Ok(600)
            );
            raw["application_id"] = json!(if application == 20230 { 20231 } else { 20230 });
            assert!(SkillCatalog::from_value(raw).is_err());
        }
    }

    // SYNTHETIC: shaped like the 2.12 table, where a Default row lists its
    // effects in a `Modifiers` array. Ordinals and amounts are invented.
    fn listed(rows: serde_json::Value) -> io::Result<SkillCatalog> {
        SkillCatalog::from_value(json!({"schema_version":2,"application_id":20231,
            "table":{"Skills":rows}}))
    }
    fn listed_row(modifiers: serde_json::Value) -> serde_json::Value {
        json!({"MagCharacterSkill":{"Default":{"Name":"synthetic","Modifiers":modifiers},
            "Green":{"Available":true},"Black":{"Available":true},"Red":{"Available":true}}})
    }

    #[test]
    fn invalid_v212_entries_leave_other_effects_and_owned_skills_intact() {
        for name in V212_TYPES {
            let wrong_sign = if matches!(
                *name,
                "kCharModHealRechargeRate" | "kCharModVehicleMinDamageCausingVel"
            ) {
                0.25
            } else {
                -0.25
            };
            for bad in [
                json!({"Modifier":name}),
                json!({"Modifier":name,"ModifierValue":wrong_sign}),
                json!({"Modifier":name,"ModifierValue":"bad"}),
                json!({"Modifier":name,"ModifierValue":1e80}),
            ] {
                let owned = synthetic_owned(json!([bad,
                    {"Modifier":"kCharModHealth","ModifierValue":0.25}
                ]));
                assert_eq!(owned.value(name), 0.);
                assert_eq!(owned.max_health_hp(), 125.);
            }
        }
    }

    #[test]
    fn invalid_v212_rank_is_skipped_without_erasing_earlier_ranks() {
        let rank = |value| {
            listed_row(json!([
                {"Modifier":"kCharModHealRechargeRate","ModifierValue":value},
                {"Modifier":"kCharModVehicleMinDamageCausingVel","ModifierValue":value},
                {"Modifier":"kCharModKnifeDamage","ModifierValue":0.125}
            ]))
        };
        let catalog = listed(json!({"MagCharacterSkill1":rank(-0.5),
            "MagCharacterSkill2":rank(-0.5), "MagCharacterSkill3":rank(-0.25)}))
        .unwrap();
        for faction in 0..3 {
            let owned = catalog.resolve(faction, &[14, 0, 0, 0, 0]).unwrap();
            assert_eq!(owned.value("kCharModHealRechargeRate"), -0.75);
            assert_eq!(owned.value("kCharModVehicleMinDamageCausingVel"), -1.);
            assert_eq!(owned.value("kCharModKnifeDamage"), 0.375);
        }
    }

    #[test]
    fn modifier_lists_sum_every_entry_in_ascending_skill_order() {
        let catalog = listed(json!({
            "MagCharacterSkill40":listed_row(json!([
                {"Modifier":"kCharModHealth","ModifierValue":0.0625}])),
            "MagCharacterSkill41":listed_row(json!([
                {"Modifier":"kCharModHealth","ModifierValue":0.0625}])),
            "MagCharacterSkill42":listed_row(json!([
                {"Modifier":"kCharModHealth","ModifierValue":0.125},
                {"Modifier":"kCharModRepairAmount","ModifierValue":0.25},
                {"Modifier":"kCharModNone","ModifierValue":9.0}]))
        }))
        .unwrap();
        assert_eq!(catalog.unmodelled_modifiers().count(), 0);
        let none = catalog.resolve(2, &[0; 5]).unwrap();
        assert_eq!(none.max_health_quarter_points(), Ok(400));
        let first = catalog.resolve(2, &[0, 1 << 8, 0, 0, 0]).unwrap();
        assert_eq!(first.max_health_quarter_points(), Ok(425));
        let all = catalog.resolve(2, &[0, 7 << 8, 0, 0, 0]).unwrap();
        let sum = 0.0625_f32 + 0.0625 + 0.125;
        assert_eq!(all.value("kCharModHealth"), sum);
        assert_eq!(all.max_health_hp(), 100.0_f32.mul_add(sum, 100.0));
        assert_eq!(all.max_health_quarter_points(), Ok(500));
        assert_eq!(all.value("kCharModRepairAmount"), 0.25);
        for faction in 0..3 {
            assert_eq!(
                catalog
                    .resolve(faction, &[0, 7 << 8, 0, 0, 0])
                    .unwrap()
                    .max_health_hp(),
                all.max_health_hp()
            );
        }
    }

    #[test]
    fn listed_kinds_the_worker_does_not_model_are_reported_not_applied() {
        let catalog = listed(json!({
            "MagCharacterSkill3":listed_row(json!([
                {"Modifier":"kCharModSyntheticSwapTime","ModifierValue":-0.5},
                {"Modifier":"kCharModHealth","ModifierValue":0.125}])),
            "MagCharacterSkill4":listed_row(json!([
                {"Modifier":"kCharModSyntheticSwapTime","ModifierValue":-0.5}]))
        }))
        .unwrap();
        assert_eq!(
            catalog.unmodelled_modifiers().collect::<Vec<_>>(),
            ["kCharModSyntheticSwapTime"]
        );
        let owned = catalog.resolve(0, &[0b11000, 0, 0, 0, 0]).unwrap();
        assert_eq!(owned.max_health_quarter_points(), Ok(450));
        assert_eq!(owned.value("kCharModSyntheticSwapTime"), 0.0);
    }

    #[test]
    fn malformed_or_ambiguous_modifier_lists_are_rejected() {
        for rows in [
            json!({"MagCharacterSkill1":listed_row(json!({"Modifier":"kCharModHealth"}))}),
            json!({"MagCharacterSkill1":listed_row(json!([7]))}),
            json!({"MagCharacterSkill1":listed_row(json!([{"ModifierValue":0.1}]))}),
            json!({"MagCharacterSkill1":listed_row(json!([{"Modifier":"Health","ModifierValue":0.1}]))}),
            json!({"MagCharacterSkill1":listed_row(json!([{"Modifier":"kCharMod","ModifierValue":0.1}]))}),
            json!({"MagCharacterSkill1":listed_row(json!([{"Modifier":"kCharModHealth","ModifierValue":"0.1"}]))}),
            json!({"MagCharacterSkill1":{"MagCharacterSkill":{"Default":{
                "Modifier":"kCharModHealth","ModifierValue":0.1,
                "Modifiers":[{"Modifier":"kCharModHealth","ModifierValue":0.1}]},
                "Green":{"Available":true}}}}),
            json!({"MagCharacterSkill1":{"MagCharacterSkill":{"Default":{
                "Modifiers":[{"Modifier":"kCharModHealth","ModifierValue":0.1}]},
                "Green":{"Available":true,"ModifierValue":0.2}}}}),
            json!({"MagCharacterSkill1":{"MagCharacterSkill":{"Default":{},
                "Green":{"Available":true,
                    "Modifiers":[{"Modifier":"kCharModHealth","ModifierValue":0.1}]}}}}),
        ] {
            assert!(listed(rows.clone()).is_err(), "{rows}");
        }
    }

    #[test]
    fn single_modifier_rows_keep_their_faction_fallback_and_strict_kinds() {
        let catalog = listed(json!({"MagCharacterSkill0":{"MagCharacterSkill":{
            "Default":{"Modifier":"kCharModHealth","ModifierValue":0.5},
            "Green":{"Available":true},
            "Black":{"Available":true,"ModifierValue":0.25},
            "Red":{"Available":true,"Modifier":"kCharModRepairAmount"}}}}))
        .unwrap();
        let hp = |faction| {
            catalog
                .resolve(faction, &[1, 0, 0, 0, 0])
                .unwrap()
                .max_health_quarter_points()
        };
        assert_eq!((hp(0), hp(1), hp(2)), (Ok(600), Ok(500), Ok(400)));
        assert_eq!(
            catalog
                .resolve(2, &[1, 0, 0, 0, 0])
                .unwrap()
                .value("kCharModRepairAmount"),
            0.5
        );
        assert!(
            listed(json!({"MagCharacterSkill0":{"MagCharacterSkill":{
            "Default":{"Modifier":"kCharModSyntheticSwapTime","ModifierValue":0.5},
            "Green":{"Available":true}}}}))
            .is_err()
        );
    }
}
