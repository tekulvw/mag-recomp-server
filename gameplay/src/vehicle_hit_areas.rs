//! Vehicle hit areas of classified blasts, for the v1.0 and the 2.12 rule.
//!
//! A `_v1` area catalog carries two z thresholds per variant: the blast origin,
//! taken into the vehicle frame, falls in a front, middle or rear band and in a
//! left (local x above zero) or right column, giving areas 1 to 6 of the
//! 16-row v1.0 damage table.
//!
//! A `_v2` catalog carries the 2.12 rule as data (`hit_area_rule`, written by
//! `tools/extraction/v212_hit_areas.py`) and each variant's areas. The 2.12
//! behaviour, in our own words:
//!
//! - A variant's box is its cached chassis bounds, already widened by the
//!   bounds inflation on every axis.
//! - The origin's outside distance is the largest, over x, y and z, of how far
//!   it lies past the nearer face of the box (negative when inside). Above the
//!   rule's `max_impact_error_distance` the hit is the NonImpact area; this is
//!   decided before anything else.
//! - A Helo or Ground variant then picks a band: front when local z is above
//!   its front threshold (box maximum z times the class coefficient), else rear
//!   when below its rear threshold (box minimum z times the coefficient), else
//!   middle. Each band names a left and a right area, chosen by local x above
//!   zero (left) or not (right).
//! - Any other vehicle (the hospital emplacement) is a single area.
//! - Damage: v1.0 scales every classified hit by the blast's radius falloff.
//!   2.12 scales only a NonImpact hit by it; a direct hit (areas 0 to 7) takes
//!   the full damage. Both skip a vehicle whose falloff is not above zero
//!   before classifying it (2.12 engine, witness section
//!   `w4whit_debris_damage` of `native-targets/v212-wave4-whit.json`).
//!
//! The 2.12 areas are the authored `vehicle_collision_info.lua` names (Front 0,
//! FrontRight 1, Right 2, RearRight 3, Rear 4, RearLeft 5, Left 6, FrontLeft 7,
//! NonImpact 10) and index the 11-row 2.12 damage table directly. A hit area
//! remembers its rule, so a v1.0 area never indexes a 2.12 table or the reverse.
use crate::{dynamic_collision::Pose, retail_build};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Map, Value};

/// Damage-table rows of the v1.0 and the 2.12 vehicle hit areas.
pub(crate) const V1_ROWS: usize = 16;
pub(crate) const V212_ROWS: usize = 11;
/// The authored 2.12 area names and numbers.
const AUTHORED: [(&str, u8); 9] = [
    ("Front", 0),
    ("FrontRight", 1),
    ("Right", 2),
    ("RearRight", 3),
    ("Rear", 4),
    ("RearLeft", 5),
    ("Left", 6),
    ("FrontLeft", 7),
    ("NonImpact", 10),
];
const NON_IMPACT: u8 = 10;
const OTHER_AREA: u8 = 0;
/// [left, right] areas of the front, middle and rear bands.
const HELO_BANDS: Bands = Bands {
    front: [7, 1],
    middle: [6, 2],
    rear: [5, 3],
};
const GROUND_BANDS: Bands = Bands {
    front: [0, 0],
    middle: [6, 2],
    rear: [4, 4],
};
const V1_AREAS: [u8; 6] = [1, 2, 3, 4, 5, 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    V1,
    V212,
}

/// A classified vehicle hit area and the rule that produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HitArea {
    rule: Rule,
    area: u8,
}

impl HitArea {
    pub(crate) const fn v1(area: u8) -> Self {
        Self {
            rule: Rule::V1,
            area,
        }
    }

    #[cfg(test)]
    pub(crate) const fn v212(area: u8) -> Self {
        Self {
            rule: Rule::V212,
            area,
        }
    }

    pub(crate) fn area(self) -> u8 {
        self.area
    }

    /// The area, if its rule can produce it (the location the wire carries).
    pub(crate) fn wire(self) -> Option<u8> {
        produced(self.rule)
            .contains(&self.area)
            .then_some(self.area)
    }

    /// The radius falloff a classified blast applies in this area. v1.0
    /// applies it to every area. 2.12 applies it only to a NonImpact hit; a
    /// direct hit (areas 0 to 7) takes the full damage. Either way a blast
    /// whose falloff is not above zero is skipped before it is classified
    /// (2.12 engine, `w4whit_debris_damage`).
    pub(crate) fn falloff(self, radial_scale: f32) -> f32 {
        match self.rule {
            Rule::V212 if self.area != NON_IMPACT => 1.,
            _ => radial_scale,
        }
    }

    /// The area as a row of a damage table of `rows` rows: v1.0 areas need
    /// the v1.0 table and 2.12 areas the 2.12 table.
    pub(crate) fn row(self, rows: usize) -> Option<u8> {
        let table = match self.rule {
            Rule::V1 => V1_ROWS,
            Rule::V212 => V212_ROWS,
        };
        if rows == table { self.wire() } else { None }
    }
}

/// Every area a rule can produce.
pub(crate) fn produced(rule: Rule) -> &'static [u8] {
    const V212_AREAS: [u8; 9] = [0, 1, 2, 3, 4, 5, 6, 7, NON_IMPACT];
    match rule {
        Rule::V1 => &V1_AREAS,
        Rule::V212 => &V212_AREAS,
    }
}

/// A blast origin in a validated vehicle pose's own frame, in single
/// precision (the vehicle frame the thresholds were projected for).
fn local_point(pose: Pose, origin: [f64; 3]) -> [f32; 3] {
    let displacement: [f32; 3] =
        std::array::from_fn(|axis| origin[axis] as f32 - pose.translation[axis] as f32);
    std::array::from_fn(|axis| {
        (0..3).fold(0., |sum, world| {
            (pose.rotation[world][axis] as f32).mul_add(displacement[world], sum)
        })
    })
}

/// A variant's area classification under either rule.
#[derive(Clone, Debug)]
pub(crate) enum Zones {
    V1 {
        rear_threshold_z: f32,
        front_threshold_z: f32,
    },
    V212(Areas),
}

impl Zones {
    pub(crate) fn v1(rear_threshold_z: f32, front_threshold_z: f32) -> Result<Self, ()> {
        if !(-1000. ..=1000.).contains(&rear_threshold_z)
            || !(-1000. ..=1000.).contains(&front_threshold_z)
            || rear_threshold_z >= front_threshold_z
        {
            return Err(());
        }
        Ok(Self::V1 {
            rear_threshold_z,
            front_threshold_z,
        })
    }

    pub(crate) fn rule(&self) -> Rule {
        match self {
            Self::V1 { .. } => Rule::V1,
            Self::V212(_) => Rule::V212,
        }
    }

    /// Classify a blast origin with a validated vehicle pose.
    pub(crate) fn locate(&self, pose: Pose, origin: [f64; 3]) -> HitArea {
        let local = local_point(pose, origin);
        match self {
            Self::V1 {
                rear_threshold_z,
                front_threshold_z,
            } => {
                let band = if local[2] > *front_threshold_z {
                    1
                } else if local[2] < *rear_threshold_z {
                    3
                } else {
                    2
                };
                HitArea::v1(band + if local[0] > 0. { 0 } else { 3 })
            }
            Self::V212(areas) => HitArea {
                rule: Rule::V212,
                area: areas.classify(local),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Class {
    Helo,
    Ground,
    Other,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bands {
    front: [u8; 2],
    middle: [u8; 2],
    rear: [u8; 2],
}

/// The 2.12 rule a `_v2` document carries (`hit_area_rule`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuleDocument {
    format: String,
    schema_version: u8,
    engine_verified: bool,
    max_impact_error_distance: f32,
    non_impact_area: u8,
    column: String,
    bands: String,
    outside_distance: String,
    authored_area_names: std::collections::BTreeMap<String, u8>,
    classes: Classes,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Classes {
    helo: BandedClass,
    ground: BandedClass,
    other: SingleClass,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct BandedClass {
    coefficient: f32,
    bands: Bands,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct SingleClass {
    area: u8,
}

impl RuleDocument {
    /// Check the rule against the 2.12 specification above.
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        let coefficient = |class: &BandedClass| {
            class.coefficient.is_finite() && class.coefficient > 0. && class.coefficient <= 1.
        };
        if self.format != "mag_v212_vehicle_hit_area_rule"
            || self.schema_version != 1
            || !self.engine_verified
            || !self.max_impact_error_distance.is_finite()
            || !(0. ..=100.).contains(&self.max_impact_error_distance)
            || self.non_impact_area != NON_IMPACT
            || !self
                .authored_area_names
                .iter()
                .map(|(name, area)| (name.as_str(), *area))
                .eq({
                    let mut names = AUTHORED;
                    names.sort_unstable();
                    names
                })
            || !coefficient(&self.classes.helo)
            || !coefficient(&self.classes.ground)
            || self.classes.helo.bands != HELO_BANDS
            || self.classes.ground.bands != GROUND_BANDS
            || self.classes.other.area != OTHER_AREA
        {
            return Err("invalid_vehicle_hit_area_rule");
        }
        Ok(())
    }

    fn coefficient(&self, class: Class) -> Option<f32> {
        match class {
            Class::Helo => Some(self.classes.helo.coefficient),
            Class::Ground => Some(self.classes.ground.coefficient),
            Class::Other => None,
        }
    }

    fn bands(&self, class: Class) -> Bands {
        match class {
            Class::Helo => self.classes.helo.bands,
            Class::Ground => self.classes.ground.bands,
            Class::Other => {
                let area = [self.classes.other.area; 2];
                Bands {
                    front: area,
                    middle: area,
                    rear: area,
                }
            }
        }
    }
}

/// A variant's 2.12 area fields as a `_v2` document writes them.
#[derive(Clone, Copy, Debug, Deserialize)]
pub(crate) struct AreaFields {
    class: Class,
    bounds_min_xyz: [f32; 3],
    bounds_max_xyz: [f32; 3],
    max_impact_error_distance: f32,
    non_impact_area: u8,
    rear_threshold_z: Option<f32>,
    front_threshold_z: Option<f32>,
    bands: Bands,
}

/// Fields `T` names and nothing else: `T` flattened next to a catch-all that
/// must stay empty (serde cannot deny unknown fields through a flatten).
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Exact<T> {
    #[serde(flatten)]
    pub(crate) fields: T,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

impl<T> Exact<T> {
    pub(crate) fn exact(&self) -> Result<&T, &'static str> {
        if self.rest.is_empty() {
            Ok(&self.fields)
        } else {
            Err("unknown_vehicle_hit_area_field")
        }
    }
}

/// One 2.12 variant's validated areas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Areas {
    class: Class,
    min: [f32; 3],
    max: [f32; 3],
    max_impact_error_distance: f32,
    non_impact_area: u8,
    thresholds: Option<(f32, f32)>,
    bands: Bands,
}

impl Areas {
    /// Validate a variant's areas against the rule and the class the catalog
    /// expects. Thresholds must be the box's z extent times the class
    /// coefficient (single precision), and the bands the class's bands.
    pub(crate) fn new(
        fields: &AreaFields,
        rule: &RuleDocument,
        class: Class,
    ) -> Result<Self, &'static str> {
        let invalid = Err("invalid_vehicle_hit_areas");
        if fields.class != class
            || fields.max_impact_error_distance != rule.max_impact_error_distance
            || fields.non_impact_area != rule.non_impact_area
            || fields.bands != rule.bands(class)
            || (0..3).any(|axis| {
                let (lo, hi) = (fields.bounds_min_xyz[axis], fields.bounds_max_xyz[axis]);
                !(-1000. ..=1000.).contains(&lo) || !(-1000. ..=1000.).contains(&hi) || lo >= hi
            })
        {
            return invalid;
        }
        let thresholds = match (
            rule.coefficient(class),
            fields.rear_threshold_z,
            fields.front_threshold_z,
        ) {
            (None, None, None) => None,
            (Some(coefficient), Some(rear), Some(front))
                if rear == fields.bounds_min_xyz[2] * coefficient
                    && front == fields.bounds_max_xyz[2] * coefficient
                    && rear < front =>
            {
                Some((rear, front))
            }
            _ => return invalid,
        };
        Ok(Self {
            class,
            min: fields.bounds_min_xyz,
            max: fields.bounds_max_xyz,
            max_impact_error_distance: fields.max_impact_error_distance,
            non_impact_area: fields.non_impact_area,
            thresholds,
            bands: fields.bands,
        })
    }

    /// The 2.12 area of a point in the vehicle frame.
    pub(crate) fn classify(&self, local: [f32; 3]) -> u8 {
        let outside = (0..3)
            .map(|axis| (self.min[axis] - local[axis]).max(local[axis] - self.max[axis]))
            .fold(f32::NEG_INFINITY, f32::max);
        if outside > self.max_impact_error_distance {
            return self.non_impact_area;
        }
        let band = match self.thresholds {
            Some((_, front)) if local[2] > front => self.bands.front,
            Some((rear, _)) if local[2] < rear => self.bands.rear,
            _ => self.bands.middle,
        };
        band[usize::from(local[0] <= 0.)]
    }
}

/// The 2.12 chassis bounds document with hit areas
/// (`project-retail-hospital-rocket-ground-bounds.py --hit-areas`).
#[derive(Clone, Debug)]
pub(crate) struct ChassisBounds {
    pub(crate) retail_elf_sha256: String,
    pub(crate) retail_main_sha256: String,
    pub(crate) variants: Vec<ChassisVariant>,
}

#[derive(Clone, Debug)]
pub(crate) struct ChassisVariant {
    pub(crate) class: Class,
    pub(crate) spawn_type: Option<u8>,
    pub(crate) faction: u8,
    pub(crate) vehicle_type_token: u32,
    pub(crate) template: String,
    pub(crate) areas: Areas,
}

pub(crate) const CHASSIS_BOUNDS_FORMAT: &str = "mag_v212_vehicle_chassis_bounds";

impl ChassisBounds {
    pub(crate) fn from_value(value: Value) -> Result<Self, &'static str> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            format: String,
            schema_version: u8,
            source_set: String,
            sources: Sources,
            bounds_inflation: f32,
            #[serde(rename = "native")]
            _native: IgnoredAny,
            #[serde(rename = "classifier")]
            _classifier: IgnoredAny,
            hit_area_rule: RuleDocument,
            variants: Vec<Variant>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Sources {
            retail_elf_sha256: String,
            retail_game_sha256: String,
            retail_main_sha256: String,
            ground_sources_sha256: String,
            vehicle_registry_sha256: String,
            native_witnesses_sha256: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Variant {
            kind: String,
            spawn_type: Option<u8>,
            #[serde(rename = "registered_type")]
            _registered_type: String,
            faction: u8,
            vehicle_type_token: Value,
            template: String,
            #[serde(rename = "physics_file")]
            _physics_file: String,
            #[serde(rename = "resource_token")]
            _resource_token: String,
            #[serde(rename = "member")]
            _member: String,
            member_sha256: String,
            #[serde(rename = "packfile_offset")]
            _packfile_offset: u64,
            packfile_sha256: String,
            cached_shape_center_xyz: [f32; 3],
            cached_shape_half_extents_xyz: [f32; 3],
            hit_areas: Exact<AreaFields>,
        }
        let invalid = "invalid_vehicle_chassis_bounds";
        let doc: Document = serde_json::from_value(value).map_err(|_| invalid)?;
        let sources = &doc.sources;
        let build = &retail_build::V212;
        if doc.format != CHASSIS_BOUNDS_FORMAT
            || doc.schema_version != 2
            || doc.source_set != "retail-v2.12"
            || sources.retail_elf_sha256 != build.engine
            || sources.retail_game_sha256 != build.game_archive
            || sources.retail_main_sha256 != build.main_archive
            || ![
                &sources.ground_sources_sha256,
                &sources.vehicle_registry_sha256,
                &sources.native_witnesses_sha256,
            ]
            .into_iter()
            .all(|value| retail_build::digest(value))
            || !doc.bounds_inflation.is_finite()
            || !(0. ..=1.).contains(&doc.bounds_inflation)
        {
            return Err(invalid);
        }
        doc.hit_area_rule.validate()?;
        let variants = doc
            .variants
            .iter()
            .map(|row| {
                let class = match row.kind.as_str() {
                    "helo" => Class::Helo,
                    "ground" => Class::Ground,
                    "defensiveemplacement" => Class::Other,
                    _ => return Err(invalid),
                };
                let fields = row.hit_areas.exact()?;
                let areas = Areas::new(fields, &doc.hit_area_rule, class)?;
                // The box is the cached chassis extent widened by the
                // inflation, re-centred, all in single precision.
                for axis in 0..3 {
                    let (center, half) = (
                        row.cached_shape_center_xyz[axis],
                        row.cached_shape_half_extents_xyz[axis],
                    );
                    if !(-1000. ..=1000.).contains(&center) || !(half > 0. && half <= 1000.) {
                        return Err(invalid);
                    }
                    let inflated = half + doc.bounds_inflation;
                    let (lo, hi) = (center - inflated, center + inflated);
                    let (middle, radius) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
                    if fields.bounds_min_xyz[axis] != middle - radius
                        || fields.bounds_max_xyz[axis] != middle + radius
                    {
                        return Err("vehicle_chassis_bounds_areas_mismatch");
                    }
                }
                let token = match &row.vehicle_type_token {
                    Value::Number(number) => number.as_u64().and_then(|v| u32::try_from(v).ok()),
                    Value::String(text) => text
                        .strip_prefix("0x")
                        .filter(|hex| hex.len() == 8)
                        .and_then(|hex| u32::from_str_radix(hex, 16).ok()),
                    _ => None,
                }
                .filter(|&token| token != 0)
                .ok_or(invalid)?;
                if row.faction > 2
                    || (class == Class::Ground) != row.spawn_type.is_some()
                    || !valid_template(&row.template)
                    || !retail_build::digest(&row.member_sha256)
                    || !retail_build::digest(&row.packfile_sha256)
                {
                    return Err(invalid);
                }
                Ok(ChassisVariant {
                    class,
                    spawn_type: row.spawn_type,
                    faction: row.faction,
                    vehicle_type_token: token,
                    template: row.template.clone(),
                    areas,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            retail_elf_sha256: sources.retail_elf_sha256.clone(),
            retail_main_sha256: sources.retail_main_sha256.clone(),
            variants,
        })
    }
}

pub(crate) fn valid_template(template: &str) -> bool {
    !template.is_empty()
        && template.len() <= 128
        && template
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// Check the shared top of a `_v2` area catalog: the 2.12 source set, the
/// 2.12 engine and archives, and a valid rule.
pub(crate) fn validate_v212_catalog(
    source_set: &str,
    retail_elf_sha256: &str,
    retail_main_sha256: &str,
    retail_game_sha256: &str,
    digests: &[&String],
    rule: &RuleDocument,
) -> Result<(), &'static str> {
    let build = &retail_build::V212;
    if source_set != "retail-v2.12"
        || retail_elf_sha256 != build.engine
        || retail_main_sha256 != build.main_archive
        || retail_game_sha256 != build.game_archive
        || !digests.iter().all(|value| retail_build::digest(value))
    {
        return Err("invalid_vehicle_hit_area_catalog_source");
    }
    rule.validate()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn rule() -> Value {
        json!({
            "format":"mag_v212_vehicle_hit_area_rule","schema_version":1,"engine_verified":true,
            "max_impact_error_distance":0.2,"non_impact_area":10,
            "column":"synthetic","bands":"synthetic","outside_distance":"synthetic",
            "authored_area_names":{"Front":0,"FrontRight":1,"Right":2,"RearRight":3,"Rear":4,
                "RearLeft":5,"Left":6,"FrontLeft":7,"NonImpact":10},
            "classes":{
                "helo":{"coefficient":0.5,"bands":{"front":[7,1],"middle":[6,2],"rear":[5,3]}},
                "ground":{"coefficient":0.75,"bands":{"front":[0,0],"middle":[6,2],"rear":[4,4]}},
                "other":{"area":0}
            }
        })
    }

    /// Area fields of an invented box (min, max) of one class, with the
    /// thresholds the synthetic rule's coefficient gives.
    pub(crate) fn area_fields(class: &str, min: [f32; 3], max: [f32; 3]) -> Value {
        let rule = rule();
        let (rear, front, bands) = match class {
            "other" => (
                Value::Null,
                Value::Null,
                json!({"front":[0,0],"middle":[0,0],"rear":[0,0]}),
            ),
            _ => {
                let coefficient = rule["classes"][class]["coefficient"].as_f64().unwrap() as f32;
                (
                    json!(min[2] * coefficient),
                    json!(max[2] * coefficient),
                    rule["classes"][class]["bands"].clone(),
                )
            }
        };
        json!({
            "class":class,"bounds_min_xyz":min,"bounds_max_xyz":max,
            "max_impact_error_distance":0.2,"non_impact_area":10,
            "rear_threshold_z":rear,"front_threshold_z":front,"bands":bands,
        })
    }

    /// A chassis bounds document shaped like the 2.12 projector's output
    /// (`--hit-areas`): APC, Truck and Escort rows per faction with the given
    /// role tokens, three Helo and three emplacement rows, all with invented
    /// boxes.
    pub(crate) fn chassis_bounds(tokens: [u32; 3]) -> Value {
        let hash = "a".repeat(64);
        let inflation = 0.01_f32;
        let row = |kind: &str,
                   class: &str,
                   spawn: Option<u8>,
                   faction: u8,
                   token: u32,
                   center: [f32; 3],
                   half: [f32; 3]| {
            let (mut min, mut max) = ([0_f32; 3], [0_f32; 3]);
            for axis in 0..3 {
                let inflated = half[axis] + inflation;
                let (lo, hi) = (center[axis] - inflated, center[axis] + inflated);
                let (middle, radius) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
                (min[axis], max[axis]) = (middle - radius, middle + radius);
            }
            json!({
                "kind":kind,"spawn_type":spawn,"registered_type":"synthetic","faction":faction,
                "vehicle_type_token":format!("0x{token:08x}"),
                "template":format!("synthetic-{kind}-{}-{faction}", spawn.unwrap_or(0)),
                "physics_file":"synthetic.hsx","resource_token":"00000000","member":"synthetic",
                "member_sha256":hash,"packfile_offset":0,"packfile_sha256":hash,
                "cached_shape_center_xyz":center,"cached_shape_half_extents_xyz":half,
                "hit_areas":area_fields(class, min, max),
            })
        };
        let mut variants = Vec::new();
        for (spawn, token) in [3, 7, 9].into_iter().zip(tokens) {
            for faction in 0..3 {
                variants.push(row(
                    "ground",
                    "ground",
                    Some(spawn),
                    faction,
                    token,
                    [0., 0.5, 0.],
                    [1., 1., 4.],
                ));
            }
        }
        for faction in 0..3 {
            variants.push(row(
                "helo",
                "helo",
                None,
                faction,
                0x51,
                [0., 0., 0.],
                [1.5, 1.5, 6.],
            ));
            variants.push(row(
                "defensiveemplacement",
                "other",
                None,
                faction,
                0x52,
                [0., 1., 0.],
                [1., 1., 1.],
            ));
        }
        let build = &retail_build::V212;
        json!({
            "format":CHASSIS_BOUNDS_FORMAT,"schema_version":2,"source_set":"retail-v2.12",
            "sources":{"retail_elf_sha256":build.engine,"retail_game_sha256":build.game_archive,
                "retail_main_sha256":build.main_archive,"ground_sources_sha256":hash,
                "vehicle_registry_sha256":hash,"native_witnesses_sha256":hash},
            "bounds_inflation":inflation,"native":{"values":{}},"classifier":{"values":{}},
            "hit_area_rule":rule(),"variants":variants,
        })
    }

    #[test]
    fn chassis_bounds_rederive_boxes_and_refuse_crossed_sources() {
        let parse = |value: Value| ChassisBounds::from_value(value).map(|doc| doc.variants.len());
        assert_eq!(parse(chassis_bounds([3, 7, 9])), Ok(15));
        for (path, value) in [
            ("/sources/retail_elf_sha256", json!("a".repeat(64))),
            (
                "/sources/retail_main_sha256",
                json!(retail_build::V1.main_archive),
            ),
            ("/schema_version", json!(1)),
            ("/bounds_inflation", json!(0.02)),
            ("/variants/0/cached_shape_half_extents_xyz/0", json!(1.5)),
            ("/variants/0/kind", json!("helo")),
            ("/variants/0/vehicle_type_token", json!("0x0")),
            ("/variants/9/spawn_type", json!(3)),
            ("/variants/0/hit_areas/bands/middle", json!([2, 6])),
            ("/hit_area_rule/classes/ground/bands/rear", json!([5, 3])),
        ] {
            let mut changed = chassis_bounds([3, 7, 9]);
            *changed.pointer_mut(path).unwrap() = value;
            assert!(parse(changed).is_err(), "{path}");
        }
        let mut extra = chassis_bounds([3, 7, 9]);
        extra["variants"][4]["hit_areas"]["extra"] = json!(0);
        assert!(parse(extra).is_err());
    }

    fn rule_document() -> RuleDocument {
        serde_json::from_value(rule()).unwrap()
    }

    fn areas(class: Class, name: &str) -> Areas {
        let fields: AreaFields =
            serde_json::from_value(area_fields(name, [-1., -1., -4.], [1., 2., 4.])).unwrap();
        Areas::new(&fields, &rule_document(), class).unwrap()
    }

    #[test]
    fn helo_areas_cover_every_band_column_and_non_impact() {
        // Box x -1..1, y -1..2, z -4..4; Helo thresholds -2 and 2.
        let helo = areas(Class::Helo, "helo");
        for (point, area) in [
            ([0.5, 0., 3.], 7),    // FrontLeft
            ([-0.5, 0., 3.], 1),   // FrontRight
            ([0.5, 0., 0.], 6),    // Left
            ([-0.5, 0., 0.], 2),   // Right
            ([0.5, 0., -3.], 5),   // RearLeft
            ([-0.5, 0., -3.], 3),  // RearRight
            ([0., 0., 0.], 2),     // x = 0 is the right column
            ([0.5, 0., 2.], 6),    // on the front threshold: middle
            ([0.5, 0., -2.], 6),   // on the rear threshold: middle
            ([1.15, 0., 3.], 7),   // within the error distance: classified
            ([1.21, 0., 3.], 10),  // past MaxImpactErrorDistance on x
            ([0., -1.3, 0.], 10),  // past it on y
            ([0., 0., -4.25], 10), // past it on z
            ([-9., 0., 0.], 10),
        ] {
            assert_eq!(helo.classify(point), area, "{point:?}");
        }
    }

    #[test]
    fn ground_and_other_areas_follow_their_class() {
        // Ground thresholds -3 and 3.
        let ground = areas(Class::Ground, "ground");
        for (point, area) in [
            ([0.5, 0., 3.5], 0),
            ([-0.5, 0., 3.5], 0),
            ([0.5, 0., 0.], 6),
            ([-0.5, 0., 0.], 2),
            ([0.5, 0., -3.5], 4),
            ([-0.5, 0., -3.5], 4),
            ([0., 0., 4.3], 10),
        ] {
            assert_eq!(ground.classify(point), area, "{point:?}");
        }
        let other = areas(Class::Other, "other");
        for point in [[0.5, 0., 3.5], [-0.5, 0., 0.], [0., 0., -4.]] {
            assert_eq!(other.classify(point), 0);
        }
        assert_eq!(other.classify([0., 2.5, 0.]), 10);
    }

    #[test]
    fn areas_refuse_other_class_thresholds_bands_and_rules() {
        let rule = rule_document();
        let parse = |value: Value, class| {
            let fields: AreaFields = serde_json::from_value(value).unwrap();
            Areas::new(&fields, &rule, class)
        };
        let base = area_fields("helo", [-1., -1., -4.], [1., 2., 4.]);
        assert!(parse(base.clone(), Class::Helo).is_ok());
        assert!(parse(base.clone(), Class::Ground).is_err());
        for (path, value) in [
            ("/front_threshold_z", json!(2.5)),
            ("/rear_threshold_z", Value::Null),
            ("/bands/front", json!([1, 7])),
            ("/max_impact_error_distance", json!(0.3)),
            ("/non_impact_area", json!(9)),
            ("/bounds_min_xyz/0", json!(1.0)),
        ] {
            let mut changed = base.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(parse(changed, Class::Helo).is_err(), "{path}");
        }
        let mut other = area_fields("other", [-1., -1., -4.], [1., 2., 4.]);
        assert!(parse(other.clone(), Class::Other).is_ok());
        other["front_threshold_z"] = json!(1.);
        assert!(parse(other, Class::Other).is_err());
        for (path, value) in [
            ("/classes/helo/bands/middle", json!([2, 6])),
            ("/classes/ground/coefficient", json!(0.)),
            ("/classes/other/area", json!(4)),
            ("/authored_area_names/NonImpact", json!(9)),
            ("/non_impact_area", json!(9)),
            ("/engine_verified", json!(false)),
        ] {
            let mut changed = super::tests::rule();
            *changed.pointer_mut(path).unwrap() = value;
            let document: RuleDocument = serde_json::from_value(changed).unwrap();
            assert!(document.validate().is_err(), "{path}");
        }
    }

    #[test]
    fn hit_areas_index_only_their_own_table() {
        assert_eq!(HitArea::v1(3).row(V1_ROWS), Some(3));
        assert_eq!(HitArea::v1(3).row(V212_ROWS), None);
        assert_eq!(HitArea::v1(0).row(V1_ROWS), None);
        assert_eq!(HitArea::v1(7).wire(), None);
        for area in [0, 1, 2, 3, 4, 5, 6, 7, 10] {
            assert_eq!(HitArea::v212(area).row(V212_ROWS), Some(area));
            assert_eq!(HitArea::v212(area).row(V1_ROWS), None);
        }
        for area in [8, 9, 11] {
            assert_eq!(HitArea::v212(area).wire(), None);
        }
        for area in 1..=6 {
            assert_eq!(HitArea::v1(area).falloff(0.25), 0.25);
        }
        for area in 0..=7 {
            assert_eq!(HitArea::v212(area).falloff(0.25), 1.);
        }
        assert_eq!(HitArea::v212(10).falloff(0.25), 0.25);
    }

    #[test]
    fn v212_zones_use_the_current_pose() {
        let zones = Zones::V212(areas(Class::Helo, "helo"));
        // The vehicle's local z points along world x; local x along world -z.
        let pose = Pose {
            translation: [10., 2., 20.],
            rotation: [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]],
        };
        let at = |x: f64, z: f64| zones.locate(pose, [10. + z, 2., 20. - x]);
        assert_eq!(at(0.5, 3.), HitArea::v212(7));
        assert_eq!(at(-0.5, -3.), HitArea::v212(3));
        assert_eq!(at(0., 5.), HitArea::v212(10));
        let v1 = Zones::v1(-1., 1.).unwrap();
        assert_eq!(v1.locate(pose, [11.1, 2., 19.]), HitArea::v1(1));
        assert_eq!(v1.rule(), Rule::V1);
        assert!(Zones::v1(1., 1.).is_err());
    }

    #[test]
    fn exact_fields_refuse_unknown_keys() {
        let mut value = area_fields("other", [-1., -1., -1.], [1., 1., 1.]);
        let exact: Exact<AreaFields> = serde_json::from_value(value.clone()).unwrap();
        assert!(exact.exact().is_ok());
        value["extra"] = json!(1);
        let exact: Exact<AreaFields> = serde_json::from_value(value).unwrap();
        assert!(exact.exact().is_err());
    }
}
