//! Reviewed retail objective bindings and authored initial orders, loaded from disk.
use crate::{protocol, replication, spawn_catalog, wire_profile};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::{self, Read},
    path::Path,
};

const MAX_BYTES: usize = 512 * 1024;
/// Token/slot bindings joined from a lab pool census of the 2.12 client
/// (`tools/extraction/join-v212-pool-census.py`). Sabotage catalogs use it in
/// place of `bounded_concurrent_token_slot_capture`, Acquisition and
/// Domination catalogs in place of `native_source_gameplay`.
pub const V212_POOL_CENSUS: &str = "v212_pool_census";
/// The 2.12 retail engine: the only source image a census-bound catalog names.
pub const RETAIL_V212_ENGINE_SHA256: &str =
    "705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3";
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectiveSource {
    pub authored_catalog_sha256: String,
    /// Legacy field name: identifies token/slot evidence under capture_qualification.
    /// A native_initial_load receipt is source evidence, never a claimed capture.
    pub binding_capture_sha256: String,
    pub startup_proof_sha256: String,
    pub source_image_sha256: String,
    pub capture_qualification: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_load_scope: Option<String>,
    #[serde(default)]
    pub rules_catalog_sha256: Option<String>,
    #[serde(default)]
    pub game_rules_sha256: Option<String>,
    #[serde(default)]
    pub game_rules_json_pointer: Option<String>,
}
impl ObjectiveSource {
    fn valid_scope(&self, game_type: i8) -> bool {
        match self.capture_qualification.as_str() {
            "bounded_concurrent_token_slot_capture" => self.initial_load_scope.is_none(),
            "native_initial_load" => {
                matches!(game_type, 1 | 2)
                    && self.initial_load_scope.as_deref()
                        == Some("pre_mission_start_before_dynamic_creation")
            }
            "native_source_gameplay" => {
                matches!(game_type, 1 | 2) && self.initial_load_scope.is_none()
            }
            // Census bindings for gameplay (any of the three modes), or for an Acquisition or
            // Domination initial-load catalog (the census taken before mission start).
            V212_POOL_CENSUS => {
                self.source_image_sha256 == RETAIL_V212_ENGINE_SHA256
                    && match self.initial_load_scope.as_deref() {
                        None => matches!(game_type, 0..=2),
                        Some(scope) => {
                            matches!(game_type, 1 | 2)
                                && scope == "pre_mission_start_before_dynamic_creation"
                        }
                    }
            }
            _ => false,
        }
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Objective {
    token: String,
    pub(crate) object_index: u16,
    pub(crate) initial_state: u8,
    #[serde(default)]
    pub(crate) scoring: Option<ObjectiveScoring>,
    #[serde(default)]
    pub(crate) reward: Option<ObjectiveRewardRule>,
    #[serde(default)]
    pub(crate) interaction: Option<ObjectiveInteractionRule>,
    #[serde(default)]
    pub(crate) demolition: Option<ObjectiveDemolitionRule>,
    #[serde(default)]
    pub(crate) native_class: Option<NativeClass>,
    #[serde(default)]
    pub(crate) repair: Option<ObjectiveRepairRule>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NativeClass {
    SecureHold,
    Structural,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectiveRepairRule {
    pub(crate) owner_team: u8,
    pub(crate) can_repair: bool,
    pub(crate) repair_ms: u32,
    pub(crate) minimum_repair_ms: u32,
}

impl From<ObjectiveRepairRule> for crate::domination_repair_runtime::Rules {
    fn from(rule: ObjectiveRepairRule) -> Self {
        Self {
            owner_team: rule.owner_team,
            can_repair: rule.can_repair,
            repair_ms: rule.repair_ms,
            minimum_repair_ms: rule.minimum_repair_ms,
        }
    }
}
/// Authored classification, independent of XP values in the progression catalog.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectiveRewardRule {
    pub(crate) category: u8,
    pub(crate) subtype: u8,
    /// Verified ObjectiveDemolitionStructuralProperties native virtual type 1.
    pub(crate) demolition: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectiveScoring {
    pub(crate) owner_team: u8,
    pub(crate) activation_score: u32,
    pub(crate) deactivation_score: u32,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MatchRules {
    pub(crate) end_game_delay_ms: u32,
    #[serde(default)]
    pub(crate) local_end_game_delay_ms: Option<u32>,
    pub(crate) major_victory_percent: u8,
}
/// Authored timing/position and explicit development range policy, loaded from disk.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectiveInteractionRule {
    pub(crate) owner_team: u8,
    pub(crate) activate_ms: u32,
    pub(crate) complete_ms: u32,
    pub(crate) deactivate_ms: u32,
    pub(crate) can_deactivate: bool,
    pub(crate) position: [f32; 3],
    pub(crate) trigger_count: u8,
    pub(crate) maximum_distance_m: f32,
    pub(crate) distance_policy: String,
    /// Authored trigger boxes, one per linked trigger, for `authored_trigger_box`.
    #[serde(default)]
    pub(crate) trigger_volumes: Vec<crate::objective_range::TriggerBox>,
    /// Set from the mode's authored sequence data, never from the catalog file:
    /// a Completed point the owning side may not retake (it stays destroyed).
    #[serde(skip)]
    pub(crate) permanent_completion: bool,
}
/// Structural demolition timing and capability from authored retail properties.
/// Score values remain configuration; this type alone does not apply score effects.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectiveDemolitionRule {
    pub(crate) owner_team: u8,
    pub(crate) arm_ms: u32,
    pub(crate) detonate_ms: u32,
    pub(crate) defuse_ms: u32,
    pub(crate) can_defuse: bool,
    pub(crate) activation_score: u32,
    pub(crate) deactivation_score: u32,
    pub(crate) position: [f32; 3],
    pub(crate) trigger_count: u8,
    pub(crate) maximum_distance_m: f32,
    pub(crate) distance_policy: String,
    /// Authored trigger boxes, one per linked trigger, for `authored_trigger_box`.
    #[serde(default)]
    pub(crate) trigger_volumes: Vec<crate::objective_range::TriggerBox>,
}
impl ObjectiveInteractionRule {
    pub(crate) fn range(&self) -> crate::objective_range::ObjectiveRange<'_> {
        crate::objective_range::ObjectiveRange {
            position: self.position,
            maximum_distance_m: self.maximum_distance_m,
            volumes: &self.trigger_volumes,
        }
    }
}
impl ObjectiveDemolitionRule {
    pub(crate) fn range(&self) -> crate::objective_range::ObjectiveRange<'_> {
        crate::objective_range::ObjectiveRange {
            position: self.position,
            maximum_distance_m: self.maximum_distance_m,
            volumes: &self.trigger_volumes,
        }
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectiveProgressionRule {
    pub(crate) prerequisites: Vec<u16>,
    pub(crate) lock: Vec<u16>,
    pub(crate) complete: Vec<u16>,
    pub(crate) delayed_objective: u16,
    pub(crate) delay_ms: u32,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectiveScoreBleed {
    pub(crate) team: u8,
    pub(crate) interval_ms: u32,
    pub(crate) points: i16,
    pub(crate) pause_objective: u16,
    pub(crate) pause_state: u8,
    #[serde(default)]
    pub(crate) pause_states: Vec<u8>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoredObjective {
    object_index: u16,
    // Authored metadata only; the first available source-list entry determines the initial order.
    order: u32,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Squad {
    team: u8,
    squad_index: u16,
    initial_objective_index: u16,
    authored_objectives: Vec<AuthoredObjective>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectiveCatalog {
    schema_version: u8,
    format: String,
    application_id: u32,
    protocol: u32,
    game_type: i8,
    map_name: String,
    entity_family: u8,
    network_type: u8,
    source: ObjectiveSource,
    pub(crate) objects: Vec<Objective>,
    #[serde(default)]
    pub(crate) frago: Option<crate::frago::Rules>,
    squads: Vec<Squad>,
    #[serde(default)]
    pub(crate) progression: Option<ObjectiveProgressionRule>,
    #[serde(default)]
    pub(crate) score_bleed: Option<ObjectiveScoreBleed>,
    #[serde(default)]
    pub(crate) match_rules: Option<MatchRules>,
}
impl ObjectiveCatalog {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        Self::from_json(text)
    }
    pub fn from_json(text: &str) -> io::Result<Self> {
        if text.len() > MAX_BYTES {
            return Err(io::Error::other("objective_catalog_too_large"));
        }
        let value: Self = serde_json::from_str(text).map_err(io::Error::other)?;
        value.validate().map_err(io::Error::other)?;
        Ok(value)
    }
    /// Whether contextual FRAGO rewards can qualify: without geometry every
    /// reward keeps base XP.
    pub fn has_frago_geometry(&self) -> bool {
        self.frago.is_some()
    }
    pub(crate) fn is_sabotage(&self) -> bool {
        self.game_type == 0
    }

    pub fn is_domination_gameplay(&self) -> bool {
        self.game_type == 2 && self.is_source_gameplay()
    }

    /// Acquisition or Domination source gameplay: a v1.0 native source
    /// qualification, or 2.12 census bindings on an Acquisition or Domination
    /// catalog. A census-bound Sabotage catalog is not source gameplay.
    pub fn is_source_gameplay(&self) -> bool {
        match self.source.capture_qualification.as_str() {
            "native_source_gameplay" => true,
            V212_POOL_CENSUS => {
                matches!(self.game_type, 1 | 2) && self.source.initial_load_scope.is_none()
            }
            _ => false,
        }
    }

    /// An initial-load catalog: network state before mission start only, never
    /// gameplay (v1.0 `native_initial_load`, or 2.12 census bindings with the
    /// initial-load scope).
    fn is_initial_load(&self) -> bool {
        self.source.capture_qualification == "native_initial_load"
            || (self.source.capture_qualification == V212_POOL_CENSUS
                && self.source.initial_load_scope.is_some())
    }

    fn validate(&self) -> Result<(), &'static str> {
        if self.schema_version != 1
            || self.format != "mag_retail_objective_catalog"
            || self.application_id != 20231
            || self.protocol != protocol::ProtocolInfo::RETAIL_PROTOCOL
            || !matches!(self.game_type, 0..=2)
            || self.entity_family != 12
            || self.network_type != 12
            || self.map_name.is_empty()
            || self.map_name.len() > 128
            || !self
                .map_name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            || !self.source.valid_scope(self.game_type)
            || [
                &self.source.authored_catalog_sha256,
                &self.source.binding_capture_sha256,
                &self.source.startup_proof_sha256,
                &self.source.source_image_sha256,
            ]
            .iter()
            .any(|hash| hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("invalid_objective_catalog_identity");
        }
        // Initial-load network state is not post-script startup or interactive
        // gameplay. A distinct proof is required before applying those effects.
        if self.is_initial_load()
            && (self.objects.iter().any(|o| {
                o.initial_state != 0
                    || o.interaction.is_some()
                    || o.demolition.is_some()
                    || o.scoring.is_some()
                    || o.reward.is_some()
                    || o.native_class.is_some()
                    || o.repair.is_some()
            }) || self.progression.is_some()
                || self.score_bleed.is_some()
                || self.match_rules.is_some())
        {
            return Err("initial_objective_load_is_not_gameplay_qualification");
        }
        if self.game_type == 2
            && (self.progression.is_some()
                || self.score_bleed.is_some()
                || !self.is_domination_gameplay()
                    && self
                        .objects
                        .iter()
                        .any(|object| object.interaction.is_some() || object.demolition.is_some()))
        {
            return Err("invalid_domination_objective_progression");
        }
        if self.match_rules.as_ref().is_some_and(|r| {
            r.end_game_delay_ms > 60_000
                || r.major_victory_percent > 100
                || r.local_end_game_delay_ms
                    .is_some_and(|v| v == 0 || v > 60_000)
        }) || self
            .objects
            .iter()
            .filter_map(|o| o.scoring.as_ref())
            .any(|s| {
                s.owner_team > 1
                    || s.activation_score > i16::MAX as u32
                    || s.deactivation_score > i16::MAX as u32
            })
            || [
                &self.source.rules_catalog_sha256,
                &self.source.game_rules_sha256,
            ]
            .iter()
            .filter_map(|v| v.as_ref())
            .any(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("invalid_objective_match_rules");
        }
        let squads_per_team = match self.game_type {
            2 => 16,
            1 => 8,
            _ => 4,
        };
        if self.objects.is_empty()
            || self.objects.len() > 128
            || self.squads.len() != 2 * squads_per_team
        {
            return Err("invalid_objective_catalog_count");
        }
        let mut tokens = BTreeSet::new();
        let mut indices = BTreeSet::new();
        let mut previous = None;
        let domination = self.is_domination_gameplay();
        let acquisition = self.game_type == 1 && self.is_source_gameplay();
        for object in &self.objects {
            let token = object
                .token
                .strip_prefix("0x")
                .filter(|s| s.len() == 8)
                .and_then(|s| u32::from_str_radix(s, 16).ok())
                .ok_or("invalid_objective_token")?;
            if object.object_index >= 128
                || previous.is_some_and(|p| object.object_index <= p)
                || !tokens.insert(token)
                || !indices.insert(object.object_index)
                || native_state(object.initial_state).is_none()
            {
                return Err("invalid_objective_binding");
            }
            let structural = object.native_class == Some(NativeClass::Structural);
            let secure_hold = object.native_class == Some(NativeClass::SecureHold);
            if (secure_hold && !domination)
                || (structural && !(domination || acquisition))
                || (domination && object.interaction.is_some() && !secure_hold)
                || (domination && object.demolition.is_some() && !structural)
                || (acquisition
                    && structural
                    && (object.interaction.is_some() || object.repair.is_none()))
                || (object.native_class.is_some()
                    && !matches!(object.initial_state, 0 | 1 | 6 | 7 | 9))
                || (secure_hold && object.initial_state == 6)
                || object.repair.is_some_and(|rule| {
                    !structural
                        || rule.owner_team > 1
                        || rule.repair_ms > 3_600_000
                        || rule.minimum_repair_ms > 3_600_000
                        || object
                            .demolition
                            .as_ref()
                            .is_some_and(|d| d.owner_team != rule.owner_team)
                })
            {
                return Err("invalid_native_objective_binding");
            }
            if object.reward.as_ref().is_some_and(|rule| {
                rule.category > 4
                    || object
                        .native_class
                        .is_some_and(|class| rule.demolition != (class == NativeClass::Structural))
                    || (object.demolition.is_some() && !rule.demolition)
                    || (object.interaction.is_some() && rule.demolition)
            }) {
                return Err("invalid_objective_reward_rule");
            }
            if let Some(rule) = &object.interaction {
                if rule.owner_team > 1
                    || rule.activate_ms == 0
                    || (rule.complete_ms == 0 && !self.is_source_gameplay())
                    || rule.deactivate_ms == 0
                    || (self.is_domination_gameplay()
                        && rule.distance_policy != crate::objective_range::AUTHORED_TRIGGER_BOX)
                    || rule.trigger_count == 0
                    || rule.position.iter().any(|value| !value.is_finite())
                    || !crate::objective_range::ObjectiveRange::validate(
                        &rule.distance_policy,
                        rule.maximum_distance_m,
                        rule.trigger_count,
                        &rule.trigger_volumes,
                    )
                {
                    return Err("invalid_objective_interaction_rule");
                }
                // Retained authored capability; defender handling follows separately.
                let _can_deactivate = rule.can_deactivate;
            }
            if let Some(rule) = &object.demolition {
                if object.interaction.is_some()
                    || rule.owner_team > 1
                    || [rule.arm_ms, rule.detonate_ms, rule.defuse_ms]
                        .iter()
                        .any(|duration| *duration == 0 || *duration > 3_600_000)
                    || ((domination || structural)
                        && rule.distance_policy != crate::objective_range::AUTHORED_TRIGGER_BOX)
                    || rule.trigger_count == 0
                    || rule.position.iter().any(|value| !value.is_finite())
                    || !crate::objective_range::ObjectiveRange::validate(
                        &rule.distance_policy,
                        rule.maximum_distance_m,
                        rule.trigger_count,
                        &rule.trigger_volumes,
                    )
                {
                    return Err("invalid_objective_demolition_rule");
                }
                // Retain authored scores until their native application is proved.
                let _scores = (rule.activation_score, rule.deactivation_score);
            }
            previous = Some(object.object_index);
        }
        if let Some(rules) = &self.frago {
            // Acquisition/Domination source-gameplay and Sabotage token/slot
            // captures bind playable objectives; an initial-load receipt does not.
            if self.is_initial_load() {
                return Err("frago_source_gameplay_required");
            }
            rules.validate(&self.source, &indices, &self.map_name, self.game_type)?;
        }
        if let Some(rule) = &self.progression {
            let valid_refs = |refs: &[u16]| {
                !refs.is_empty()
                    && refs.len() <= self.objects.len()
                    && refs.iter().all(|index| indices.contains(index))
                    && refs.iter().copied().collect::<BTreeSet<_>>().len() == refs.len()
            };
            if !valid_refs(&rule.prerequisites)
                || !valid_refs(&rule.lock)
                || !valid_refs(&rule.complete)
                || !rule
                    .prerequisites
                    .iter()
                    .all(|index| rule.lock.contains(index))
                || rule.lock.iter().any(|index| rule.complete.contains(index))
                || !indices.contains(&rule.delayed_objective)
                || rule.lock.contains(&rule.delayed_objective)
                || rule.complete.contains(&rule.delayed_objective)
                || rule.delay_ms == 0
                || rule.delay_ms > 3_600_000
            {
                return Err("invalid_objective_progression_rule");
            }
        }
        if let Some(rule) = &self.score_bleed
            && (rule.team > 1
                || rule.interval_ms == 0
                || rule.interval_ms > 3_600_000
                || rule.points <= 0
                || !indices.contains(&rule.pause_objective)
                || native_state(rule.pause_state).is_none()
                || rule.pause_states.len() > 13
                || rule
                    .pause_states
                    .iter()
                    .any(|state| native_state(*state).is_none())
                || rule
                    .pause_states
                    .iter()
                    .copied()
                    .collect::<BTreeSet<_>>()
                    .len()
                    != rule.pause_states.len()
                || (!rule.pause_states.is_empty()
                    && !rule.pause_states.contains(&rule.pause_state))
                || self.progression.as_ref().is_some_and(|progression| {
                    progression.delayed_objective != rule.pause_objective
                }))
        {
            return Err("invalid_objective_score_bleed");
        }
        let mut squads = BTreeSet::new();
        for squad in &self.squads {
            if squad.squad_index / 16 > 1
                || usize::from(squad.squad_index % 16) >= squads_per_team
                || u16::from(squad.team) != squad.squad_index / 16
                || !squads.insert(squad.squad_index)
                || squad.authored_objectives.is_empty()
                || squad.authored_objectives.len() > 128
            {
                return Err("invalid_objective_squad");
            }
            for authored in &squad.authored_objectives {
                // Duplicate orders are intentional authored metadata, not sorting keys.
                let _order = authored.order;
                if !indices.contains(&authored.object_index) {
                    return Err("invalid_objective_reference");
                }
            }
            // Preserve every source-list entry, including repeated objects/orders.
            // A deactivated/activated objective is available for initial orders;
            // inactive/completed/locked startup states are not HUD targets.
            let first_available = squad
                .authored_objectives
                .iter()
                .find(|authored| {
                    self.objects.iter().any(|object| {
                        object.object_index == authored.object_index
                            && matches!(object.initial_state, 1 | 3)
                    })
                })
                .map(|authored| authored.object_index);
            let expected_assignment = match first_available {
                Some(index) => Some(index),
                None if matches!(self.game_type, 1 | 2) => Some(u16::MAX),
                None => None,
            };
            if expected_assignment != Some(squad.initial_objective_index) {
                return Err("invalid_initial_objective_assignment");
            }
        }
        Ok(())
    }
    /// Validate match policy before construction; wire identity is known at ConfigureMatch.
    pub fn validate_match(
        &self,
        map: &str,
        policy: spawn_catalog::MatchProfile,
    ) -> Result<(), &'static str> {
        self.validate()?;
        if self.map_name != map || self.game_type != policy.game_type || !policy.has_objectives {
            return Err("objective_catalog_match_mismatch");
        }
        Ok(())
    }
    pub fn validate_profile(&self, profile: wire_profile::WireProfile) -> Result<(), &'static str> {
        if profile.application_id() != self.application_id
            || profile.object_type_bits() != 20
            || self.protocol != protocol::ProtocolInfo::RETAIL_PROTOCOL
        {
            return Err("objective_catalog_wire_mismatch");
        }
        Ok(())
    }
    pub fn source(&self) -> &ObjectiveSource {
        &self.source
    }
    /// Rebind an invented catalog to another executable identity.
    #[cfg(test)]
    pub(crate) fn with_source_image(mut self, sha256: &str) -> Self {
        self.source.source_image_sha256 = sha256.into();
        self
    }
    pub fn object_count(&self) -> usize {
        self.objects.len()
    }
    /// Each objective's authored owning team, by object index.
    pub(crate) fn owner_teams(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        self.objects.iter().filter_map(|object| {
            object
                .scoring
                .as_ref()
                .map(|s| s.owner_team)
                .or_else(|| object.interaction.as_ref().map(|i| i.owner_team))
                .or_else(|| object.demolition.as_ref().map(|d| d.owner_team))
                .or_else(|| object.repair.map(|r| r.owner_team))
                .map(|team| (object.object_index, team))
        })
    }
    pub(crate) fn bound_objects(&self) -> impl Iterator<Item = (u32, u16)> + '_ {
        self.objects
            .iter()
            .map(|object| (validated_token(&object.token), object.object_index))
    }

    /// Mark the secure-and-hold points (by objective token) whose completion is
    /// permanent. Tokens of other classes are ignored; an unbound token is refused.
    /// Returns the object indices marked.
    pub(crate) fn mark_permanent_completions(
        &mut self,
        tokens: impl IntoIterator<Item = u32>,
    ) -> Result<Vec<u16>, &'static str> {
        let tokens: BTreeSet<u32> = tokens.into_iter().collect();
        let known: BTreeSet<u32> = self
            .objects
            .iter()
            .map(|object| validated_token(&object.token))
            .collect();
        if !tokens.is_subset(&known) {
            return Err("unbound_permanent_completion_objective");
        }
        let mut marked = Vec::new();
        for object in &mut self.objects {
            let permanent = object.native_class == Some(NativeClass::SecureHold)
                && tokens.contains(&validated_token(&object.token));
            if let Some(rule) = &mut object.interaction {
                rule.permanent_completion = permanent;
                if permanent {
                    marked.push(object.object_index);
                }
            }
        }
        Ok(marked)
    }

    /// Object indices currently marked as permanent once Completed.
    pub(crate) fn permanent_completions(&self) -> Vec<u16> {
        self.objects
            .iter()
            .filter(|object| {
                object
                    .interaction
                    .as_ref()
                    .is_some_and(|rule| rule.permanent_completion)
            })
            .map(|object| object.object_index)
            .collect()
    }

    pub(crate) fn binding(&self, token: u32) -> Option<(u16, u8)> {
        self.objects
            .iter()
            .find(|object| validated_token(&object.token) == token)
            .map(|object| (object.object_index, object.initial_state))
    }
    pub(crate) fn authored_orders(
        &self,
        squad_index: u16,
    ) -> Option<impl Iterator<Item = (u16, u32)> + '_> {
        self.squads
            .iter()
            .find(|s| s.squad_index == squad_index)
            .map(|s| {
                s.authored_objectives
                    .iter()
                    .map(|o| (o.object_index, o.order))
            })
    }
    pub fn initial_assignment(&self, squad_index: u16) -> Result<u16, &'static str> {
        self.squads
            .iter()
            .find(|s| s.squad_index == squad_index)
            .map(|s| s.initial_objective_index)
            .ok_or("objective_squad_not_configured")
    }
    /// Preserve the native per-squad objective vector's order and repetitions.
    /// Legacy catalogs without classification contribute no completion awards.
    pub(crate) fn end_reward_objectives(
        &self,
        squad_index: u16,
    ) -> Result<Vec<(u16, u8)>, &'static str> {
        let squad = self
            .squads
            .iter()
            .find(|s| s.squad_index == squad_index)
            .ok_or("objective_squad_not_configured")?;
        Ok(squad
            .authored_objectives
            .iter()
            .filter_map(|authored| {
                self.objects
                    .iter()
                    .find(|object| object.object_index == authored.object_index)
                    .and_then(|object| object.reward.as_ref())
                    .map(|rule| (authored.object_index, rule.category))
            })
            .collect())
    }
    /// Every squad index the catalog configures.
    pub(crate) fn squad_indices(&self) -> impl Iterator<Item = u16> + '_ {
        self.squads.iter().map(|s| s.squad_index)
    }
    /// The objectives a squad's authored list names, when the catalog has it.
    pub(crate) fn authored_objectives(&self, squad_index: u16) -> Option<Vec<u16>> {
        self.squads
            .iter()
            .find(|s| s.squad_index == squad_index)
            .map(|s| {
                s.authored_objectives
                    .iter()
                    .map(|o| o.object_index)
                    .collect()
            })
    }
    pub(crate) fn dynamic_assignment(
        &self,
        squad_index: u16,
        state: impl Fn(u16) -> Option<replication::ObjectiveState>,
    ) -> Result<u16, &'static str> {
        use replication::ObjectiveState::{Completed, Inactive, Locked};
        let squad = self
            .squads
            .iter()
            .find(|s| s.squad_index == squad_index)
            .ok_or("objective_squad_not_configured")?;
        Ok(squad
            .authored_objectives
            .iter()
            .find(|objective| {
                state(objective.object_index)
                    .is_some_and(|value| !matches!(value, Inactive | Completed | Locked))
            })
            .map_or(u16::MAX, |objective| objective.object_index))
    }
    pub fn snapshot(
        &self,
        sequence: u32,
        timestamp_ms: u32,
    ) -> replication::ObjectiveStateSnapshot {
        replication::ObjectiveStateSnapshot {
            sequence,
            timestamp_ms,
            objectives: self
                .objects
                .iter()
                .map(|object| replication::ObjectiveStateDelta {
                    object_index: object.object_index,
                    state_actor: replication::ObjectiveStateActor {
                        state: native_state(object.initial_state)
                            .expect("validated native objective state"),
                        change_time_ms: timestamp_ms,
                        actor_index: u16::MAX,
                    },
                })
                .collect(),
        }
    }
}
fn validated_token(token: &str) -> u32 {
    u32::from_str_radix(&token[2..], 16).expect("validated objective token")
}

pub(crate) fn native_state(state: u8) -> Option<replication::ObjectiveState> {
    use replication::ObjectiveState::*;
    Some(match state {
        0 => Inactive,
        1 => Deactivated,
        2 => Activating,
        3 => Activated,
        4 => Deactivating,
        5 => Repairing,
        6 => Repaired,
        7 => Completed,
        8 => Failed,
        9 => Locked,
        10 => Retaking,
        11 => Retaken,
        12 => CancelRetaken,
        _ => return None,
    })
}

/// Objective-enabled matches require explicit operator-supplied bindings for every
/// wire profile. A missing catalog never selects a built-in map or objective ID.
pub(crate) fn validate_configuration(
    catalog: Option<&ObjectiveCatalog>,
    map: &str,
    policy: spawn_catalog::MatchProfile,
    profile: wire_profile::WireProfile,
) -> Result<(), &'static str> {
    if let Some(catalog) = catalog {
        catalog.validate_match(map, policy)?;
        catalog.validate_profile(profile)?;
    } else if policy.has_objectives {
        return Err("retail_objective_catalog_required");
    }
    Ok(())
}

#[cfg(test)]
mod configuration_tests {
    use super::*;

    #[test]
    fn synthetic_catalog_drives_initial_states_and_assignments() {
        // Schema-authored values; placeholder hashes are not provenance claims.
        let squads: Vec<_> = (0..2).flat_map(|team| (0..4).map(move |slot| {
            serde_json::json!({
                "team": team, "squad_index": team * 16 + slot,
                "initial_objective_index": 117,
                "authored_objectives": [{"object_index": 61, "order": 1}, {"object_index": 117, "order": 2}]
            })
        })).collect();
        let input = serde_json::json!({
            "schema_version": 1, "format": "mag_retail_objective_catalog",
            "application_id": 20231, "protocol": protocol::ProtocolInfo::RETAIL_PROTOCOL,
            "game_type": 0, "map_name": "synthetic_arena", "entity_family": 12, "network_type": 12,
            "source": {
                "authored_catalog_sha256": "0".repeat(64), "binding_capture_sha256": "1".repeat(64),
                "startup_proof_sha256": "2".repeat(64), "source_image_sha256": "3".repeat(64),
                "capture_qualification": "bounded_concurrent_token_slot_capture"
            },
            "objects": [
                {"token": "0x01234567", "object_index": 61, "initial_state": 9},
                {"token": "0x76543210", "object_index": 117, "initial_state": 1}
            ],
            "squads": squads
        });
        let catalog = ObjectiveCatalog::from_json(&input.to_string()).unwrap();
        let policy = spawn_catalog::MatchProfile {
            game_type: 0,
            has_objectives: true,
            ..Default::default()
        };
        let profile = wire_profile::WireProfileCatalog::embedded()
            .profile(20231)
            .unwrap();
        assert_eq!(
            validate_configuration(Some(&catalog), "synthetic_arena", policy, profile),
            Ok(())
        );
        let snapshot = catalog.snapshot(37, 900);
        assert_eq!(snapshot.objectives.len(), 2);
        for (objective, (index, state)) in snapshot.objectives.iter().zip([
            (61, replication::ObjectiveState::Locked),
            (117, replication::ObjectiveState::Deactivated),
        ]) {
            assert_eq!(objective.object_index, index);
            assert_eq!(objective.state_actor.state, state);
            assert_eq!(objective.state_actor.change_time_ms, 900);
        }
        assert_eq!(catalog.initial_assignment(0), Ok(117));
        assert_eq!(catalog.initial_assignment(19), Ok(117));
        assert!(snapshot.encode_with_profile(profile).is_ok());
    }

    fn sabotage_with_frago(qualification: &str, game_type: i8) -> serde_json::Value {
        // Schema-authored values; placeholder hashes are not provenance claims.
        let per_team = if game_type == 0 { 4 } else { 8 };
        let squads: Vec<_> = (0..2)
            .flat_map(|team| {
                (0..per_team).map(move |slot| {
                    serde_json::json!({
                        "team": team, "squad_index": team * 16 + slot, "initial_objective_index": 1,
                        "authored_objectives": [{"object_index": 1, "order": 1}]
                    })
                })
            })
            .collect();
        let mut source = serde_json::json!({
            "authored_catalog_sha256": "0".repeat(64), "binding_capture_sha256": "1".repeat(64),
            "startup_proof_sha256": "2".repeat(64), "source_image_sha256": "3".repeat(64),
            "capture_qualification": qualification
        });
        let initial_load = qualification == "native_initial_load";
        if initial_load {
            source["initial_load_scope"] = "pre_mission_start_before_dynamic_creation".into();
        }
        let state = if initial_load { 0 } else { 1 };
        serde_json::json!({
            "schema_version": 1, "format": "mag_retail_objective_catalog",
            "application_id": 20231, "protocol": protocol::ProtocolInfo::RETAIL_PROTOCOL,
            "game_type": game_type, "map_name": "synthetic_arena", "entity_family": 12,
            "network_type": 12, "source": source,
            "objects": [
                {"token": "0x01234567", "object_index": 0, "initial_state": state},
                {"token": "0x76543210", "object_index": 1, "initial_state": state}
            ],
            "squads": squads,
            "frago": {
                "schema_version": 1, "map_name": "synthetic_arena", "game_type": game_type,
                "source": {"authored_catalog_sha256": "0".repeat(64),
                    "progression_catalog_sha256": "4".repeat(64),
                    "source_image_sha256": "3".repeat(64)},
                "vehicle_range": 30.0,
                "objectives": [
                    {"object_index": 0, "position": [1.0, 2.0, 3.0], "radius": 20.0},
                    {"object_index": 1, "position": [4.0, 5.0, 6.0], "radius": 0.0}
                ]
            }
        })
    }

    #[test]
    fn sabotage_catalogs_accept_frago_geometry() {
        let input = sabotage_with_frago("bounded_concurrent_token_slot_capture", 0);
        let catalog = ObjectiveCatalog::from_json(&input.to_string()).unwrap();
        assert!(catalog.has_frago_geometry());
        // The geometry still binds this map, mode and slot inventory.
        let mut wrong_mode = input.clone();
        wrong_mode["frago"]["game_type"] = 1.into();
        let mut missing_slot = input;
        missing_slot["frago"]["objectives"]
            .as_array_mut()
            .unwrap()
            .pop();
        for input in [wrong_mode, missing_slot] {
            assert_eq!(
                ObjectiveCatalog::from_json(&input.to_string())
                    .unwrap_err()
                    .to_string(),
                "invalid_frago_geometry"
            );
        }
    }

    #[test]
    fn census_bound_catalogs_name_the_v212_engine_and_keep_their_mode() {
        // Domination (mode 2) is covered by the match-flow tests.
        for game_type in [0_i8, 1] {
            let mut input = sabotage_with_frago(V212_POOL_CENSUS, game_type);
            input["source"]["source_image_sha256"] = RETAIL_V212_ENGINE_SHA256.into();
            input["frago"]["source"]["source_image_sha256"] = RETAIL_V212_ENGINE_SHA256.into();
            let catalog = ObjectiveCatalog::from_json(&input.to_string()).unwrap();
            // A census-bound Sabotage catalog is token/slot bound, not source gameplay;
            // Acquisition and Domination census catalogs are source gameplay.
            assert_eq!(
                catalog.is_source_gameplay(),
                game_type != 0,
                "mode {game_type}"
            );
            assert!(!catalog.is_domination_gameplay());
            assert!(catalog.has_frago_geometry());
        }
        // Any other source image (the v1.0 engine included) is refused.
        for image in [
            "0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c",
            &"3".repeat(64),
        ] {
            let mut input = sabotage_with_frago(V212_POOL_CENSUS, 0);
            input["source"]["source_image_sha256"] = image.into();
            assert_eq!(
                ObjectiveCatalog::from_json(&input.to_string())
                    .unwrap_err()
                    .to_string(),
                "invalid_objective_catalog_identity"
            );
        }
        // Census bindings with the initial-load scope are an Acquisition or Domination
        // initial-load catalog: never gameplay, and refused for Sabotage.
        let mut input = sabotage_with_frago(V212_POOL_CENSUS, 1);
        input["source"]["source_image_sha256"] = RETAIL_V212_ENGINE_SHA256.into();
        input["source"]["initial_load_scope"] = "pre_mission_start_before_dynamic_creation".into();
        assert_eq!(
            ObjectiveCatalog::from_json(&input.to_string())
                .unwrap_err()
                .to_string(),
            "initial_objective_load_is_not_gameplay_qualification"
        );
        for object in input["objects"].as_array_mut().unwrap() {
            object["initial_state"] = 0.into();
        }
        // Past the identity checks it is held to the initial-load rules, like v1.0's receipt.
        assert_eq!(
            ObjectiveCatalog::from_json(&input.to_string())
                .unwrap_err()
                .to_string(),
            "frago_source_gameplay_required"
        );
        input["game_type"] = 0.into();
        assert_eq!(
            ObjectiveCatalog::from_json(&input.to_string())
                .unwrap_err()
                .to_string(),
            "invalid_objective_catalog_identity"
        );
        input["game_type"] = 1.into();
        input["source"]["initial_load_scope"] = "some_other_scope".into();
        assert_eq!(
            ObjectiveCatalog::from_json(&input.to_string())
                .unwrap_err()
                .to_string(),
            "invalid_objective_catalog_identity"
        );
    }

    #[test]
    fn initial_load_catalogs_cannot_carry_frago_geometry() {
        let input = sabotage_with_frago("native_initial_load", 1);
        assert_eq!(
            ObjectiveCatalog::from_json(&input.to_string())
                .unwrap_err()
                .to_string(),
            "frago_source_gameplay_required"
        );
    }

    #[test]
    fn missing_catalog_denies_objective_matches_for_both_profiles() {
        let profiles = wire_profile::WireProfileCatalog::embedded();
        let policy = spawn_catalog::MatchProfile {
            has_objectives: true,
            ..Default::default()
        };
        for id in [20230, 20231] {
            assert_eq!(
                validate_configuration(
                    None,
                    "synthetic_arena",
                    policy,
                    profiles.profile(id).unwrap()
                ),
                Err("retail_objective_catalog_required")
            );
        }
    }

    #[test]
    fn missing_catalog_allows_matches_without_objectives() {
        let profiles = wire_profile::WireProfileCatalog::embedded();
        let policy = spawn_catalog::MatchProfile {
            has_objectives: false,
            ..Default::default()
        };
        for id in [20230, 20231] {
            assert_eq!(
                validate_configuration(
                    None,
                    "synthetic_arena",
                    policy,
                    profiles.profile(id).unwrap()
                ),
                Ok(())
            );
        }
    }
}
