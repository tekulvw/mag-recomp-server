//! Escalation's per-map external configuration (docs/escalation-gameplay.md).
//!
//! One file per map names the objectives the rules drive (A, B, C, the
//! primary D, the primary-phase marker, the helicopter forward spawns and any
//! objective the rules keep still), their hold timings, and the rule numbers.
//! It is produced from private level data by the extraction tools and never
//! committed; tests build synthetic files. Schema (`schema_version` 1):
//!
//! ```json
//! {
//!   "format": "mag_escalation_config",
//!   "schema_version": 1,
//!   "map_name": "<level name>",
//!   "source": {"<input name>": "<sha256 of that input>"},
//!   "objectives": {
//!     "a": {"token": "0x…", "object_index": 1, "initial_active_state": 4,
//!           "activate_ms": 3000, "complete_ms": 20000, "deactivate_ms": 3000,
//!           "own_on_activation": true, "can_deactivate": true,
//!           "position": [x, y, z], "maximum_distance_m": 5.0,
//!           "distance_policy": "authored_trigger_box",
//!           "trigger_volumes": [{"centre": [x, y, z],
//!             "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
//!             "half_extents": [hx, hy, hz]}]},
//!     "b": {…}, "c": {…},
//!     "d": {"token": "0x…", "object_index": 4, "initial_active_state": 3,
//!           "activate_ms": 3000, "complete_ms": 30000, "deactivate_ms": 3000,
//!           "own_on_activation": false, "can_deactivate": true, "position": …,
//!           "maximum_distance_m": …, "distance_policy": …, "trigger_volumes": […]},
//!     "marker": {"token": "0x…", "object_index": 5, "initial_active_state": 0},
//!     "helicopter_spawns": {
//!       "objectives": [{"token": "0x…", "object_index": 6, "initial_active_state": 0,
//!                       "initial_owner": 2}, …],
//!       "completes": ["0x…", "0x…"]
//!     },
//!     "inert": [{"token": "0x…", "object_index": 9, "initial_active_state": 0}]
//!   },
//!   "rules": {
//!     "starting_points": [800, 800, 800], "clock_ms": 1200000,
//!     "end_game_delay_ms": 2000, "major_victory_percent": 50,
//!     "bleed_interval_ms": 15000, "single_hold_bleed_points": 15,
//!     "escalated_bleed_points": 30, "escalation_threshold": 2,
//!     "primary_entry_delay_ms": 5000, "primary_reset_points": 30,
//!     "restart_bleed_on_recheck": true, "quick_victory_ms": 720000,
//!     "enemy_faction_min_kills": 10
//!   }
//! }
//! ```
//!
//! `object_index` is the objective's index in the level's objective pool (the
//! low 16 bits of its network ID `0x0c80_0000 | index`, below 128): the
//! StateActor publications and the client's objective requests use it. A
//! capture point's range is the same shape as an objective catalog
//! interaction's: `distance_policy` `authored_trigger_box` with one
//! `trigger_volumes` box per trigger (the level's trigger volumes; `position`
//! and `maximum_distance_m` are kept for bots and records), or
//! `development_point_distance` (a sphere of `maximum_distance_m` around
//! `position`, no boxes) for synthetic worlds.
//!
//! `initial_active_state` is the level's authored enum (0 Deactivated,
//! 1 Completed, 2 Inactive, 3 Locked, 4 Neutral). `initial_owner` is a team
//! slot (0–2), never a faction; it is optional and absent means no owner.
//! A, B and C start Neutral and D starts Locked, which is what the rules
//! assume. Every team slot plays one faction through the match profile's
//! `factions`; nothing here names a faction.
use crate::{
    escalation_objectives::{PointState, Timings},
    objective_range::{ObjectiveRange, TriggerBox},
    spawn_catalog::MatchProfile,
    teams::{ESCALATION_GAME_TYPE, PerTeam, TeamCount},
};
use serde::{Deserialize, Deserializer, de::Error as _};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
    path::Path,
};

pub const FORMAT: &str = "mag_escalation_config";
pub const SCHEMA_VERSION: u32 = 1;
const MAX_CONFIG_BYTES: usize = 64 * 1024;
/// Longest hold or timer any objective may name (10 minutes).
const MAX_HOLD_MS: u32 = 600_000;
const MAX_LISTED_OBJECTIVES: usize = 32;
/// The level's objective pool has 128 slots (`ObjectiveControlSnapshot`).
const MAX_OBJECT_INDEX: u16 = 127;

/// An objective's authored name token, written `"0x"` and eight hex digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Token(pub u32);
impl<'de> Deserialize<'de> for Token {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.strip_prefix("0x")
            .filter(|hex| hex.len() == 8)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .map(Token)
            .ok_or_else(|| D::Error::custom("invalid_escalation_token"))
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub format: String,
    pub schema_version: u32,
    pub map_name: String,
    /// Identities of the private inputs this file was made from.
    pub source: BTreeMap<String, String>,
    pub objectives: Objectives,
    pub rules: Rules,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Objectives {
    pub a: CapturePoint,
    pub b: CapturePoint,
    pub c: CapturePoint,
    pub d: CapturePoint,
    pub marker: RulePoint,
    #[serde(default)]
    pub helicopter_spawns: HelicopterSpawns,
    /// Objectives the rules publish in their initial state and never move.
    #[serde(default)]
    pub inert: Vec<RulePoint>,
}

/// A capture point: A, B, C or D.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapturePoint {
    pub token: Token,
    pub object_index: u16,
    pub initial_active_state: u8,
    #[serde(default)]
    pub initial_owner: Option<u8>,
    pub activate_ms: u32,
    pub complete_ms: u32,
    pub deactivate_ms: u32,
    pub own_on_activation: bool,
    pub can_deactivate: bool,
    /// Where a player stands to act on the point (see the module notes).
    pub position: [f32; 3],
    pub maximum_distance_m: f32,
    pub distance_policy: String,
    #[serde(default)]
    pub trigger_volumes: Vec<TriggerBox>,
}
impl CapturePoint {
    /// The trigger a capture, stop or hold must be in.
    pub(crate) fn range(&self) -> ObjectiveRange<'_> {
        ObjectiveRange {
            position: self.position,
            maximum_distance_m: self.maximum_distance_m,
            volumes: &self.trigger_volumes,
        }
    }
    fn valid_range(&self) -> bool {
        self.position.iter().all(|v| v.is_finite())
            && (self.distance_policy != crate::objective_range::AUTHORED_TRIGGER_BOX
                || !self.trigger_volumes.is_empty())
            && u8::try_from(self.trigger_volumes.len()).is_ok_and(|count| {
                ObjectiveRange::validate(
                    &self.distance_policy,
                    self.maximum_distance_m,
                    count,
                    &self.trigger_volumes,
                )
            })
    }
    pub fn timings(&self) -> Timings {
        Timings {
            activate_ms: self.activate_ms,
            complete_ms: self.complete_ms,
            deactivate_ms: self.deactivate_ms,
            own_on_activation: self.own_on_activation,
            can_deactivate: self.can_deactivate,
        }
    }
    pub fn initial_state(&self) -> PointState {
        PointState::from_initial_active_state(self.initial_active_state)
            .expect("validated initial state")
    }
}

/// An objective only the rules move.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulePoint {
    pub token: Token,
    pub object_index: u16,
    pub initial_active_state: u8,
    #[serde(default)]
    pub initial_owner: Option<u8>,
}
impl RulePoint {
    pub fn initial_state(&self) -> PointState {
        PointState::from_initial_active_state(self.initial_active_state)
            .expect("validated initial state")
    }
}

/// The helicopter forward spawns: when any listed objective enters
/// Deactivated, every `completes` objective becomes Completed. (inferred)
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelicopterSpawns {
    pub objectives: Vec<RulePoint>,
    pub completes: Vec<Token>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// Each team slot's points at the start; points count down to 0.
    pub starting_points: PerTeam<i16>,
    pub clock_ms: u32,
    /// From a team reaching 0 to the end of the round.
    pub end_game_delay_ms: u32,
    pub major_victory_percent: u8,
    pub bleed_interval_ms: u32,
    /// Each interval, a team holding exactly one of A/B/C loses this many.
    pub single_hold_bleed_points: i16,
    /// Each interval, the team holding D loses this many.
    pub escalated_bleed_points: i16,
    /// How many of A/B/C a team must hold to escalate.
    pub escalation_threshold: u8,
    /// From an escalation until D opens for the escalating team.
    pub primary_entry_delay_ms: u32,
    /// The one-time points change when D is captured from its holder.
    pub primary_reset_points: i16,
    /// Every re-check starts each bleeding team's interval again.
    pub restart_bleed_on_recheck: bool,
    /// A win this soon after the start is a quick victory.
    pub quick_victory_ms: u32,
    /// Kills of each enemy faction that earn Enemy Faction Killer.
    pub enemy_faction_min_kills: u32,
}

impl Config {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut text = String::new();
        std::fs::File::open(path)?
            .take((MAX_CONFIG_BYTES + 1) as u64)
            .read_to_string(&mut text)?;
        Self::from_json(&text)
    }

    pub fn from_json(text: &str) -> io::Result<Self> {
        if text.len() > MAX_CONFIG_BYTES {
            return Err(io::Error::other("escalation_config_too_large"));
        }
        let config: Self = serde_json::from_str(text).map_err(io::Error::other)?;
        config.validate().map_err(io::Error::other)?;
        Ok(config)
    }

    /// Every objective token with its initial state and owner, the capture
    /// points first (A, B, C, D), then the marker, the helicopter spawns and
    /// the inert objectives.
    #[cfg(test)]
    pub fn listed(&self) -> impl Iterator<Item = (Token, u8, Option<u8>)> + '_ {
        self.indexed()
            .map(|(token, _, state, owner)| (token, state, owner))
    }
    /// [`Self::listed`] with each objective's index in the level's pool.
    fn indexed(&self) -> impl Iterator<Item = (Token, u16, u8, Option<u8>)> + '_ {
        let o = &self.objectives;
        self.captures()
            .map(|p| {
                (
                    p.token,
                    p.object_index,
                    p.initial_active_state,
                    p.initial_owner,
                )
            })
            .chain(
                std::iter::once(&o.marker)
                    .chain(&o.helicopter_spawns.objectives)
                    .chain(&o.inert)
                    .map(|p| {
                        (
                            p.token,
                            p.object_index,
                            p.initial_active_state,
                            p.initial_owner,
                        )
                    }),
            )
    }
    /// A, B, C and D.
    pub fn captures(&self) -> impl Iterator<Item = &CapturePoint> + '_ {
        let o = &self.objectives;
        [&o.a, &o.b, &o.c, &o.d].into_iter()
    }
    /// The capture point (A, B, C or D) at `object_index`.
    pub fn capture_at(&self, object_index: u16) -> Option<&CapturePoint> {
        self.captures().find(|p| p.object_index == object_index)
    }
    /// The objective index of `token`, for its StateActor.
    pub fn object_index(&self, token: Token) -> Option<u16> {
        self.indexed()
            .find(|(listed, ..)| *listed == token)
            .map(|(_, index, ..)| index)
    }

    fn validate(&self) -> Result<(), &'static str> {
        const INVALID: &str = "invalid_escalation_config";
        if self.format != FORMAT
            || self.schema_version != SCHEMA_VERSION
            || self.map_name.is_empty()
            || self.map_name.len() > 128
            || self.source.len() > 16
            || !self.source.iter().all(|(name, hash)| {
                !name.is_empty()
                    && name.len() <= 64
                    && hash.len() == 64
                    && hash.bytes().all(|digit| digit.is_ascii_hexdigit())
            })
        {
            return Err(INVALID);
        }
        let o = &self.objectives;
        if o.helicopter_spawns.objectives.len() + o.inert.len() > MAX_LISTED_OBJECTIVES {
            return Err(INVALID);
        }
        let mut tokens = BTreeSet::new();
        let mut indices = BTreeSet::new();
        for (token, index, state, owner) in self.indexed() {
            let state = PointState::from_initial_active_state(state).ok_or(INVALID)?;
            if !tokens.insert(token)
                || index > MAX_OBJECT_INDEX
                || !indices.insert(index)
                || owner.is_some_and(|team| team > 2)
                || (state == PointState::Neutral && owner.is_some())
            {
                return Err(INVALID);
            }
        }
        let helicopter: BTreeSet<_> = o
            .helicopter_spawns
            .objectives
            .iter()
            .map(|p| p.token)
            .collect();
        if o.helicopter_spawns.completes.is_empty() != helicopter.is_empty()
            || !o
                .helicopter_spawns
                .completes
                .iter()
                .all(|token| helicopter.contains(token))
        {
            return Err(INVALID);
        }
        if self.captures().any(|p| {
            [p.activate_ms, p.complete_ms, p.deactivate_ms]
                .iter()
                .any(|ms| !(1..=MAX_HOLD_MS).contains(ms))
                || !p.valid_range()
        }) || [&o.a, &o.b, &o.c]
            .iter()
            .any(|p| p.initial_state() != PointState::Neutral)
            || o.d.initial_state() != PointState::Locked
            || !matches!(
                o.marker.initial_state(),
                PointState::Deactivated | PointState::Inactive
            )
        {
            return Err(INVALID);
        }
        let r = &self.rules;
        if r.starting_points.team_count() != TeamCount::THREE
            || r.starting_points.iter().any(|points| *points <= 0)
            || !(1..=7_200_000).contains(&r.clock_ms)
            || r.end_game_delay_ms > 60_000
            || r.major_victory_percent > 100
            || !(1..=MAX_HOLD_MS).contains(&r.bleed_interval_ms)
            || r.single_hold_bleed_points < 0
            || r.escalated_bleed_points < 0
            || !(2..=3).contains(&r.escalation_threshold)
            || r.primary_entry_delay_ms > MAX_HOLD_MS
            || r.primary_reset_points < 0
            || r.quick_victory_ms > r.clock_ms
            || r.enemy_faction_min_kills == 0
        {
            return Err(INVALID);
        }
        Ok(())
    }

    /// Whether this file belongs to the selected world: the same map, an
    /// Escalation profile with three teams and the same starting points.
    pub fn validate_match(
        &self,
        map_name: &str,
        profile: &MatchProfile,
    ) -> Result<(), &'static str> {
        if profile.game_type != ESCALATION_GAME_TYPE || profile.team_count != TeamCount::THREE {
            return Err("escalation_config_requires_three_team_profile");
        }
        if map_name != self.map_name || profile.maximum_points != self.rules.starting_points {
            return Err("escalation_config_profile_mismatch");
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// A synthetic map: the shape of a real file with made-up tokens.
    pub(crate) fn synthetic() -> Value {
        // Each capture point is a 5 m sphere around a point on the x axis.
        let capture = |token: &str, index: u16, state: u8, complete: u32, own: bool| {
            json!({"token":token,"object_index":index,"initial_active_state":state,
                "activate_ms":3000,"complete_ms":complete,"deactivate_ms":3000,
                "own_on_activation":own,"can_deactivate":true,
                "position":[f32::from(index) * 100.0, 0.0, 0.0],"maximum_distance_m":5.0,
                "distance_policy":"development_point_distance"})
        };
        json!({
            "format":"mag_escalation_config","schema_version":1,"map_name":"synthetic_escalation",
            "source":{"rules":"0".repeat(64)},
            "objectives":{
                "a":capture("0x000000a1",1,4,20000,true),
                "b":capture("0x000000b1",2,4,20000,true),
                "c":capture("0x000000c1",3,4,20000,true),
                "d":capture("0x000000d1",4,3,30000,false),
                "marker":{"token":"0x000000e1","object_index":5,"initial_active_state":0},
                "helicopter_spawns":{
                    "objectives":[
                        {"token":"0x000000f1","object_index":6,"initial_active_state":0,"initial_owner":2},
                        {"token":"0x000000f2","object_index":7,"initial_active_state":0,"initial_owner":2},
                        {"token":"0x000000f3","object_index":8,"initial_active_state":0,"initial_owner":2},
                        {"token":"0x000000f4","object_index":9,"initial_active_state":0,"initial_owner":2}],
                    "completes":["0x000000f1","0x000000f3"]},
                "inert":[{"token":"0x000000aa","object_index":10,"initial_active_state":0}]
            },
            "rules":{"starting_points":[800,800,800],"clock_ms":1200000,"end_game_delay_ms":2000,
                "major_victory_percent":50,"bleed_interval_ms":15000,"single_hold_bleed_points":15,
                "escalated_bleed_points":30,"escalation_threshold":2,"primary_entry_delay_ms":5000,
                "primary_reset_points":30,"restart_bleed_on_recheck":true,
                "quick_victory_ms":720000,"enemy_faction_min_kills":10}
        })
    }
    pub(crate) fn config() -> Config {
        Config::from_json(&synthetic().to_string()).unwrap()
    }
    pub(crate) fn escalation_profile() -> MatchProfile {
        MatchProfile {
            game_type: ESCALATION_GAME_TYPE,
            team_count: TeamCount::THREE,
            factions: [2, 0, 1].into(),
            maximum_points: [800, 800, 800].into(),
            ..MatchProfile::default()
        }
    }

    #[test]
    fn a_synthetic_map_loads_with_its_roles_and_timings() {
        let config = config();
        assert_eq!(config.objectives.a.token, Token(0xa1));
        assert_eq!(config.objectives.a.initial_state(), PointState::Neutral);
        assert_eq!(config.objectives.d.initial_state(), PointState::Locked);
        assert_eq!(config.objectives.d.timings().complete_ms, 30_000);
        assert!(!config.objectives.d.timings().own_on_activation);
        assert_eq!(
            config.objectives.marker.initial_state(),
            PointState::Deactivated
        );
        assert_eq!(config.listed().count(), 10);
        assert_eq!(config.object_index(Token(0xd1)), Some(4));
        assert_eq!(config.object_index(Token(0xaa)), Some(10));
        assert_eq!(config.capture_at(2).map(|p| p.token), Some(Token(0xb1)));
        assert!(config.capture_at(5).is_none());
        let a = config.objectives.a.range();
        let at = |x: f32| crate::replication::CharacterPosition { x, y: 0.0, z: 0.0 };
        assert!(a.contains(at(104.0)));
        assert!(!a.contains(at(106.0)));
        assert_eq!(config.rules.starting_points, [800, 800, 800]);
        assert_eq!(
            config.validate_match("synthetic_escalation", &escalation_profile()),
            Ok(())
        );
    }

    #[test]
    fn files_load_from_disk() {
        let dir = std::env::temp_dir().join(format!(
            "mag-escalation-config-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("synthetic.json");
        std::fs::write(&path, synthetic().to_string()).unwrap();
        assert_eq!(
            Config::load(&path).unwrap().map_name,
            "synthetic_escalation"
        );
        assert!(Config::load(dir.join("missing.json")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_team_and_mismatched_profiles_are_refused() {
        let config = config();
        let two = MatchProfile::default();
        assert_eq!(
            config.validate_match("synthetic_escalation", &two),
            Err("escalation_config_requires_three_team_profile")
        );
        let sabotage_three = MatchProfile {
            game_type: 0,
            ..escalation_profile()
        };
        assert!(
            config
                .validate_match("synthetic_escalation", &sabotage_three)
                .is_err()
        );
        assert_eq!(
            config.validate_match("another_map", &escalation_profile()),
            Err("escalation_config_profile_mismatch")
        );
        let points = MatchProfile {
            maximum_points: [800, 800, 700].into(),
            ..escalation_profile()
        };
        assert_eq!(
            config.validate_match("synthetic_escalation", &points),
            Err("escalation_config_profile_mismatch")
        );
    }

    #[test]
    fn malformed_files_are_refused() {
        let refuse = |edit: &dyn Fn(&mut Value)| {
            let mut value = synthetic();
            edit(&mut value);
            assert!(Config::from_json(&value.to_string()).is_err(), "{value}");
        };
        refuse(&|v| v["format"] = json!("mag_domination_round_v1"));
        refuse(&|v| v["schema_version"] = json!(2));
        refuse(&|v| v["source"]["rules"] = json!("not a hash"));
        refuse(&|v| v["unknown"] = json!(1));
        refuse(&|v| v["objectives"]["a"]["token"] = json!("0xa1"));
        refuse(&|v| v["objectives"]["a"]["token"] = json!("0x000000b1"));
        refuse(&|v| v["objectives"]["a"]["initial_active_state"] = json!(3));
        refuse(&|v| v["objectives"]["a"]["initial_owner"] = json!(0));
        refuse(&|v| v["objectives"]["a"]["activate_ms"] = json!(0));
        refuse(&|v| v["objectives"]["d"]["initial_active_state"] = json!(4));
        refuse(&|v| v["objectives"]["marker"]["initial_active_state"] = json!(5));
        refuse(&|v| v["objectives"]["inert"][0]["initial_owner"] = json!(3));
        refuse(&|v| v["objectives"]["b"]["object_index"] = json!(1));
        refuse(&|v| v["objectives"]["inert"][0]["object_index"] = json!(128));
        refuse(&|v| {
            v["objectives"]["marker"]
                .as_object_mut()
                .unwrap()
                .remove("object_index");
        });
        refuse(&|v| v["objectives"]["a"]["distance_policy"] = json!("authored_trigger_box"));
        refuse(&|v| v["objectives"]["a"]["maximum_distance_m"] = json!(0.0));
        refuse(&|v| v["objectives"]["a"]["distance_policy"] = json!("anywhere"));
        refuse(&|v| v["objectives"]["helicopter_spawns"]["completes"] = json!(["0x000000a1"]));
        refuse(&|v| v["objectives"]["helicopter_spawns"]["completes"] = json!([]));
        refuse(&|v| v["rules"]["starting_points"] = json!([800, 800]));
        refuse(&|v| v["rules"]["starting_points"] = json!([800, 0, 800]));
        refuse(&|v| v["rules"]["escalation_threshold"] = json!(1));
        refuse(&|v| v["rules"]["bleed_interval_ms"] = json!(0));
        refuse(&|v| v["rules"]["major_victory_percent"] = json!(101));
        refuse(&|v| v["rules"]["quick_victory_ms"] = json!(1_300_000));
        refuse(&|v| v["rules"]["enemy_faction_min_kills"] = json!(0));
        refuse(&|v| {
            v["rules"]
                .as_object_mut()
                .unwrap()
                .remove("restart_bleed_on_recheck");
        });
        assert_eq!(
            Config::from_json(&" ".repeat(MAX_CONFIG_BYTES + 1))
                .unwrap_err()
                .to_string(),
            "escalation_config_too_large"
        );
        // Authored trigger boxes, one per trigger, are the live form.
        let mut value = synthetic();
        value["objectives"]["a"]["distance_policy"] = json!("authored_trigger_box");
        value["objectives"]["a"]["trigger_volumes"] = json!([{"centre":[100.0,0.0,0.0],
            "axes":[[1.0,0.0,0.0],[0.0,1.0,0.0],[0.0,0.0,1.0]],"half_extents":[4.0,2.0,4.0]}]);
        let boxed = Config::from_json(&value.to_string()).unwrap();
        assert_eq!(boxed.objectives.a.range().policy(), "authored_trigger_box");
        // A map without helicopter spawns is valid.
        let mut value = synthetic();
        value["objectives"]
            .as_object_mut()
            .unwrap()
            .remove("helicopter_spawns");
        assert!(Config::from_json(&value.to_string()).is_ok());
    }
}
