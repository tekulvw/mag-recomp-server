//! Explicit per-map Interdiction resources; see docs/interdiction-gameplay.md.
pub use crate::escalation_config::{CapturePoint, Token};
use crate::{spawn_catalog::MatchProfile, teams::TeamCount};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
    path::Path,
};

pub const FORMAT: &str = "mag_interdiction_config";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub format: String,
    pub schema_version: u32,
    pub map_name: String,
    pub source: BTreeMap<String, String>,
    pub objectives: [CapturePoint; 3],
    pub rules: Rules,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub starting_points: [i16; 2],
    pub clock_ms: u32,
    pub end_game_delay_ms: u32,
    pub major_victory_percent: u8,
    pub bleed_interval_ms: u32,
    pub bleed_by_hold_count: [i16; 4],
    pub restart_bleed_on_recheck: bool,
    /// Explicit replacement policy pending native tie qualification.
    pub clock_tie_winner: u8,
}

impl Config {
    pub fn from_json(text: &str) -> io::Result<Self> {
        if text.len() > 65536 {
            return Err(io::Error::other("interdiction_config_too_large"));
        }
        let config: Self = serde_json::from_str(text).map_err(io::Error::other)?;
        config.validate().map_err(io::Error::other)?;
        Ok(config)
    }
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut text = String::new();
        std::fs::File::open(path)?
            .take(65537)
            .read_to_string(&mut text)?;
        Self::from_json(&text)
    }
    pub fn captures(&self) -> impl Iterator<Item = &CapturePoint> {
        self.objectives.iter()
    }
    pub fn capture_at(&self, index: u16) -> Option<&CapturePoint> {
        self.captures().find(|point| point.object_index == index)
    }
    pub fn object_index(&self, token: Token) -> Option<u16> {
        self.captures()
            .find(|point| point.token == token)
            .map(|point| point.object_index)
    }
    fn validate(&self) -> Result<(), &'static str> {
        const INVALID: &str = "invalid_interdiction_config";
        if self.format != FORMAT
            || self.schema_version != 1
            || self.map_name.is_empty()
            || self.map_name.len() > 128
            || self.source.is_empty()
            || self.source.len() > 16
            || self.source.iter().any(|(name, hash)| {
                name.is_empty()
                    || name.len() > 64
                    || hash.len() != 64
                    || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            })
        {
            return Err(INVALID);
        }
        let mut tokens = BTreeSet::new();
        let mut indices = BTreeSet::new();
        for point in self.captures() {
            let trigger_count = u8::try_from(point.trigger_volumes.len()).map_err(|_| INVALID)?;
            if point.token.0 == 0
                || !tokens.insert(point.token)
                || point.object_index > 127
                || !indices.insert(point.object_index)
                || point.initial_active_state != 4
                || point.initial_owner.is_some()
                || point.own_on_activation
                || !point.position.iter().all(|v| v.is_finite())
                || [point.activate_ms, point.complete_ms, point.deactivate_ms]
                    .iter()
                    .any(|v| !(1..=600000).contains(v))
                || (point.distance_policy == crate::objective_range::AUTHORED_TRIGGER_BOX
                    && trigger_count != 1)
                || !crate::objective_range::ObjectiveRange::validate(
                    &point.distance_policy,
                    point.maximum_distance_m,
                    trigger_count,
                    &point.trigger_volumes,
                )
            {
                return Err(INVALID);
            }
        }
        let rules = &self.rules;
        if rules.starting_points.iter().any(|v| *v <= 0)
            || !(1..=7200000).contains(&rules.clock_ms)
            || rules.end_game_delay_ms > 60000
            || rules.major_victory_percent > 100
            || !(1..=600000).contains(&rules.bleed_interval_ms)
            || rules.bleed_by_hold_count[0] != 0
            || rules.bleed_by_hold_count.iter().any(|v| *v < 0)
            || rules
                .bleed_by_hold_count
                .windows(2)
                .any(|pair| pair[0] > pair[1])
            || rules.clock_tie_winner > 1
        {
            return Err(INVALID);
        }
        Ok(())
    }
    pub fn validate_match(&self, map: &str, profile: &MatchProfile) -> Result<(), &'static str> {
        self.validate()?;
        if profile.game_type != crate::teams::INTERDICTION_GAME_TYPE
            || profile.team_count != TeamCount::TWO
            || !(1..=64).contains(&profile.team_capacity)
        {
            return Err("interdiction_config_requires_two_team_profile");
        }
        if map != self.map_name
            || profile.maximum_points.iter().copied().collect::<Vec<_>>()
                != self.rules.starting_points
        {
            return Err("interdiction_config_profile_mismatch");
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};

    pub(crate) fn synthetic() -> Value {
        let point = |index: u16| {
            json!({
                "token":format!("0x{:08x}",index+1),"object_index":index,
                "initial_active_state":4,"activate_ms":30,"complete_ms":200,"deactivate_ms":30,
                "own_on_activation":false,"can_deactivate":true,
                "position":[f32::from(index)*10.0,0.0,0.0],"maximum_distance_m":3.0,
                "distance_policy":"development_point_distance"
            })
        };
        json!({"format":FORMAT,"schema_version":1,"map_name":"synthetic_interdiction",
            "source":{"rules":"0".repeat(64)},"objectives":[point(0),point(1),point(2)],
            "rules":{"starting_points":[100,100],"clock_ms":120000,"end_game_delay_ms":20,
                "major_victory_percent":50,"bleed_interval_ms":150,"bleed_by_hold_count":[0,14,19,24],
                "restart_bleed_on_recheck":true,"clock_tie_winner":1}})
    }
    pub(crate) fn config() -> Config {
        Config::from_json(&synthetic().to_string()).unwrap()
    }

    #[test]
    fn external_config_indexes_exactly_three_posts_and_matches_only_its_world() {
        let config = config();
        assert_eq!(config.object_index(Token(2)), Some(1));
        assert!(config.capture_at(3).is_none());
        let mut profile = MatchProfile {
            game_type: crate::teams::INTERDICTION_GAME_TYPE,
            maximum_points: [100, 100].into(),
            ..Default::default()
        };
        assert!(
            config
                .validate_match("synthetic_interdiction", &profile)
                .is_ok()
        );
        assert!(config.validate_match("wrong_map", &profile).is_err());
        profile.game_type = 0;
        assert!(
            config
                .validate_match("synthetic_interdiction", &profile)
                .is_err()
        );
        profile.game_type = crate::teams::INTERDICTION_GAME_TYPE;
        profile.team_count = TeamCount::THREE;
        assert!(
            config
                .validate_match("synthetic_interdiction", &profile)
                .is_err()
        );
    }

    #[test]
    fn refuses_ambiguous_slots_unsafe_ranges_and_malformed_rules() {
        for (pointer, value) in [
            ("/objectives/1/token", json!("0x00000001")),
            ("/objectives/1/object_index", json!(0)),
            ("/objectives/1/object_index", json!(128)),
            ("/objectives/0/initial_active_state", json!(0)),
            ("/objectives/0/own_on_activation", json!(true)),
            ("/objectives/0/initial_owner", json!(0)),
            ("/objectives/0/activate_ms", json!(0)),
            (
                "/objectives/0/distance_policy",
                json!("authored_trigger_box"),
            ),
            ("/rules/bleed_by_hold_count", json!([0, 14, 13, 24])),
            ("/rules/bleed_by_hold_count", json!([1, 14, 19, 24])),
            ("/rules/starting_points", json!([0, 100])),
            ("/rules/clock_tie_winner", json!(2)),
            ("/source/rules", json!("missing_digest")),
        ] {
            let mut value_json = synthetic();
            if pointer.ends_with("initial_owner") {
                value_json["objectives"][0]["initial_owner"] = value;
            } else {
                *value_json.pointer_mut(pointer).unwrap() = value;
            }
            assert!(
                Config::from_json(&value_json.to_string()).is_err(),
                "{pointer}"
            );
        }
        let mut value = synthetic();
        value["objectives"].as_array_mut().unwrap().pop();
        assert!(Config::from_json(&value.to_string()).is_err());
        assert!(Config::from_json(&" ".repeat(65537)).is_err());
    }
    #[test]
    fn advertised_interdiction_capacity_matches_the_lobby_contract() {
        let cfg = config();
        let mut profile = MatchProfile {
            game_type: crate::teams::INTERDICTION_GAME_TYPE,
            maximum_points: [100, 100].into(),
            team_capacity: 64,
            ..Default::default()
        };
        assert!(
            cfg.validate_match("synthetic_interdiction", &profile)
                .is_ok()
        );
        profile.team_capacity = 65;
        assert!(
            cfg.validate_match("synthetic_interdiction", &profile)
                .is_err()
        );
    }
}
