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
//!     "bunkers": [{"token": "0x…", "object_index": 11, "initial_active_state": 0,
//!                  "initial_owner": 1,
//!                  "forward_spawn": {"index": 8, "token": "0x…"}}, …],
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
//!
//! **Forward spawns.** A helicopter spawn objective or a base bunker may name
//! the spawn point it controls (`forward_spawn`: the point's index in the
//! spawn catalog and its authored token). The 2.12 client enables such a point
//! from the objective's state alone: a bunker's (the base's demolition
//! structure, which starts standing) unless it is Completed (destroyed), a
//! helicopter spawn's only while it is Completed. The server applies the same
//! rule to the catalog, so a player of the owning team may pick the point
//! exactly while the client offers it. `bunkers` and `forward_spawn` are
//! optional; a file without them publishes and accepts what it did before.
use crate::{
    escalation_objectives::{PointState, Timings},
    objective_range::{ObjectiveRange, TriggerBox},
    spawn_catalog::{MatchProfile, SpawnCatalog, SpawnKind},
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
    /// Each base's bunker (its demolition structure): published in its
    /// initial state with the base's team slot as owner. Each names the
    /// forward spawn it keeps open while it stands.
    #[serde(default)]
    pub bunkers: Vec<RulePoint>,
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
    /// The level's flag (true for A to C, which start unowned; false for D).
    /// It does not move the owner: that happens when a capture completes.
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
    /// The spawn point this objective enables (bunkers and helicopter spawns).
    #[serde(default)]
    pub forward_spawn: Option<SpawnRef>,
}

/// A spawn catalog point: its index and authored token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnRef {
    pub index: u16,
    pub token: Token,
}

/// How an objective's state opens its forward spawn (the level's FSP type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForwardSpawnRule {
    /// A bunker: open unless the objective is Completed (destroyed).
    WhileStanding,
    /// A helicopter spawn: open only while the objective is Completed.
    WhileCompleted,
}
impl ForwardSpawnRule {
    /// Whether the spawn is open with its objective in `state`.
    pub fn open(self, state: PointState) -> bool {
        match self {
            Self::WhileStanding => state != PointState::Completed,
            Self::WhileCompleted => state == PointState::Completed,
        }
    }
}

/// One objective-controlled spawn: the objective, the point, the rule and the
/// team slot whose squads may use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForwardSpawn {
    pub objective: Token,
    pub spawn: SpawnRef,
    pub rule: ForwardSpawnRule,
    pub team: u8,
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
                    .chain(&o.bunkers)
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
    /// Every objective-controlled spawn: the bunkers', then the helicopter
    /// spawns'. Validated: each names its owner team.
    pub fn forward_spawns(&self) -> impl Iterator<Item = ForwardSpawn> + '_ {
        let o = &self.objectives;
        let rule = |rule| {
            move |p: &RulePoint| {
                Some(ForwardSpawn {
                    objective: p.token,
                    spawn: p.forward_spawn?,
                    rule,
                    team: p.initial_owner?,
                })
            }
        };
        o.bunkers
            .iter()
            .filter_map(rule(ForwardSpawnRule::WhileStanding))
            .chain(
                o.helicopter_spawns
                    .objectives
                    .iter()
                    .filter_map(rule(ForwardSpawnRule::WhileCompleted)),
            )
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
        if o.helicopter_spawns.objectives.len() + o.bunkers.len() + o.inert.len()
            > MAX_LISTED_OBJECTIVES
        {
            return Err(INVALID);
        }
        // Only bunkers and helicopter spawns open a spawn. A bunker belongs
        // to a base (an owner team), starts standing and names its spawn; a
        // helicopter spawn with a spawn names the team that uses it.
        let mut spawns = BTreeSet::new();
        if o.marker.forward_spawn.is_some()
            || o.inert.iter().any(|p| p.forward_spawn.is_some())
            || o.bunkers.iter().any(|b| {
                b.forward_spawn.is_none()
                    || b.initial_owner.is_none()
                    || PointState::from_initial_active_state(b.initial_active_state)
                        != Some(PointState::Deactivated)
            })
            || o.helicopter_spawns
                .objectives
                .iter()
                .any(|p| p.forward_spawn.is_some() && p.initial_owner.is_none())
            || !self.forward_spawns().all(|fsp| {
                fsp.spawn.token.0 != 0 && fsp.spawn.index < 128 && spawns.insert(fsp.spawn.index)
            })
        {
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

    /// Whether the forward spawns belong to the selected spawn catalog: each
    /// names a point with its token, where a life starts on foot, that
    /// some squad lists and only squads of the objective's team list (so no
    /// other team can pick it).
    pub fn validate_spawns(&self, spawns: &SpawnCatalog) -> Result<(), &'static str> {
        const MISMATCH: &str = "escalation_forward_spawn_catalog_mismatch";
        for fsp in self.forward_spawns() {
            let point = spawns.point(fsp.spawn.index).ok_or(MISMATCH)?;
            let listed: Vec<_> = spawns
                .map_pool()
                .squads
                .iter()
                .filter(|squad| squad.available.contains(&fsp.spawn.index))
                .collect();
            if point.token != fsp.spawn.token.0
                || !matches!(
                    point.kind,
                    SpawnKind::Insertion | SpawnKind::Alternate | SpawnKind::OnFoot
                )
                || listed.is_empty()
                || listed.iter().any(|squad| squad.team != fsp.team)
            {
                return Err(MISMATCH);
            }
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
    /// [`synthetic`] with a bunker for team 0 and team 1, and forward spawns
    /// on two helicopter spawns: F1 (bound, so it opens) and F2 (not bound).
    /// Spawn points 1–4 are the bunkers' and the helicopters', in that order.
    pub(crate) fn synthetic_with_bunkers() -> Value {
        let mut value = synthetic();
        let spawn = |index: u16| json!({"index":index,"token":format!("0x{:08x}", 0x5b00 + index)});
        value["objectives"]["bunkers"] = json!([
            {"token":"0x0000b000","object_index":11,"initial_active_state":0,"initial_owner":0,
                "forward_spawn":spawn(1)},
            {"token":"0x0000b001","object_index":12,"initial_active_state":0,"initial_owner":1,
                "forward_spawn":spawn(2)}]);
        value["objectives"]["helicopter_spawns"]["objectives"][0]["forward_spawn"] = spawn(3);
        value["objectives"]["helicopter_spawns"]["objectives"][1]["forward_spawn"] = spawn(4);
        value
    }
    pub(crate) fn config_with_bunkers() -> Config {
        Config::from_json(&synthetic_with_bunkers().to_string()).unwrap()
    }
    /// A synthetic three-team catalog for [`synthetic_with_bunkers`]: point 0
    /// is every squad's base; 1 and 2 are listed by team 0's and team 1's
    /// first squad, 3 and 4 by team 2's.
    pub(crate) fn bunker_catalog_json(kind: &str) -> Value {
        let location = |index: u16, x: f32, kind: &str| {
            json!({"index":index,"token":if index == 0 { 7 } else { 0x5b00 + u32::from(index) },
                "kind":kind,"position":{"x":x,"y":0.,"z":2.}})
        };
        let squads: Vec<_> = (0..3_u16)
            .flat_map(|team| (0..4_u16).map(move |k| (team, k)))
            .map(|(team, k)| {
                let mut available = vec![0];
                match (team, k) {
                    (0, 0) => available.push(1),
                    (1, 0) => available.push(2),
                    (2, 0) | (2, 1) => available.extend([3, 4]),
                    _ => (),
                }
                json!({"index":team * 16 + k,"team":team,"platoon":0,"squad":k,"faction":null,
                    "available":available,"default_spawn":0})
            })
            .collect();
        json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC escalation bunkers",
            "active":{"map_name":"synthetic_escalation","squad_index":0,"default_spawn":0,"available":[0,1]},
            "match_profile":{"game_type":4,"auto_assign_teams":true,"team_capacity":32,"squad_capacity":8,
                "factions":[2,0,1],"spawn_wave_ms":[20000,20000,20000],
                "initial_spawn_delay_ms":[15000,15000,15000],"maximum_points":[800,800,800],
                "has_bunkers":false,"has_objectives":false},
            "maps":[{"name":"synthetic_escalation","owner_faction":1,"spawn_count":5,
                "locations":[location(0, 2., "on_foot"), location(1, 1000., kind),
                    location(2, 1100., kind), location(3, 1200., kind), location(4, 1300., kind)],
                "squads":squads}]
        })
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
        assert!(!config.objectives.d.own_on_activation);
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

    #[test]
    fn bunkers_and_helicopter_spawns_name_their_forward_spawns() {
        let config = config_with_bunkers();
        assert_eq!(config.listed().count(), 12);
        assert_eq!(config.object_index(Token(0xb001)), Some(12));
        let spawns: Vec<_> = config
            .forward_spawns()
            .map(|f| {
                (
                    f.objective.0,
                    f.spawn.index,
                    f.spawn.token.0,
                    f.rule,
                    f.team,
                )
            })
            .collect();
        use ForwardSpawnRule::*;
        assert_eq!(
            spawns,
            [
                (0xb000, 1, 0x5b01, WhileStanding, 0),
                (0xb001, 2, 0x5b02, WhileStanding, 1),
                (0xf1, 3, 0x5b03, WhileCompleted, 2),
                (0xf2, 4, 0x5b04, WhileCompleted, 2),
            ]
        );
        assert!(WhileStanding.open(PointState::Deactivated));
        assert!(!WhileStanding.open(PointState::Completed));
        assert!(WhileCompleted.open(PointState::Completed));
        assert!(!WhileCompleted.open(PointState::Deactivated));
        // A file without bunkers or forward spawns names none.
        assert_eq!(super::tests::config().forward_spawns().count(), 0);

        let refuse = |edit: &dyn Fn(&mut Value)| {
            let mut value = synthetic_with_bunkers();
            edit(&mut value);
            assert!(Config::from_json(&value.to_string()).is_err(), "{value}");
        };
        refuse(&|v| {
            v["objectives"]["bunkers"][0]
                .as_object_mut()
                .unwrap()
                .remove("initial_owner");
        });
        refuse(&|v| {
            v["objectives"]["bunkers"][0]
                .as_object_mut()
                .unwrap()
                .remove("forward_spawn");
        });
        refuse(&|v| v["objectives"]["bunkers"][0]["initial_active_state"] = json!(1));
        refuse(&|v| v["objectives"]["bunkers"][0]["object_index"] = json!(1));
        refuse(&|v| v["objectives"]["bunkers"][1]["forward_spawn"]["index"] = json!(1));
        refuse(&|v| v["objectives"]["bunkers"][1]["forward_spawn"]["index"] = json!(128));
        refuse(&|v| v["objectives"]["bunkers"][1]["forward_spawn"]["token"] = json!("0x00000000"));
        refuse(&|v| {
            v["objectives"]["marker"]["forward_spawn"] = json!({"index":9,"token":"0x00000009"})
        });
        refuse(&|v| {
            v["objectives"]["helicopter_spawns"]["objectives"][0]
                .as_object_mut()
                .unwrap()
                .remove("initial_owner");
        });
    }

    #[test]
    fn forward_spawns_must_match_the_spawn_catalog() {
        let config = config_with_bunkers();
        let catalog = |value: Value| SpawnCatalog::from_json(&value.to_string()).unwrap();
        assert_eq!(
            config.validate_spawns(&catalog(bunker_catalog_json("insertion"))),
            Ok(())
        );
        const MISMATCH: Result<(), &str> = Err("escalation_forward_spawn_catalog_mismatch");
        // An unsupported point (the catalog before bunkers were projected).
        let mut unsupported = bunker_catalog_json("insertion");
        unsupported["maps"][0]["locations"][1]["kind"] = json!("unsupported");
        unsupported["maps"][0]["squads"][0]["available"] = json!([0]);
        unsupported["active"]["available"] = json!([0]);
        assert_eq!(config.validate_spawns(&catalog(unsupported)), MISMATCH);
        // Another token at the index.
        let mut token = bunker_catalog_json("insertion");
        token["maps"][0]["locations"][2]["token"] = json!(0x9999);
        assert_eq!(config.validate_spawns(&catalog(token)), MISMATCH);
        // Another team's squad lists team 1's bunker spawn.
        let mut shared = bunker_catalog_json("insertion");
        shared["maps"][0]["squads"][1]["available"] = json!([0, 2]);
        assert_eq!(config.validate_spawns(&catalog(shared)), MISMATCH);
        // No squad lists it.
        let mut unlisted = bunker_catalog_json("insertion");
        unlisted["maps"][0]["squads"][4]["available"] = json!([0]);
        assert_eq!(config.validate_spawns(&catalog(unlisted)), MISMATCH);
    }
}
