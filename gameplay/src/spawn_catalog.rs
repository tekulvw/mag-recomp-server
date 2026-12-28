//! Neutral authored spawn data loaded from disk; no native resources or compiled coordinates.
use crate::replication::CharacterPosition;
use crate::teams::{ESCALATION_GAME_TYPE, INTERDICTION_GAME_TYPE, PerTeam, TeamCount};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpawnKind {
    Insertion,
    Alternate,
    BunkerPassenger,
    VehiclePassenger,
    #[serde(skip_deserializing)]
    HeloPassenger,
    OnFoot,
    Parachute,
    Unsupported,
}
impl SpawnKind {
    /// Whether a map with this kind of point names a vehicle or bunker type in
    /// its spawn points. Drop zones (`Parachute`) count: one of each platoon's
    /// names the aircraft. `Unsupported` is not evidence either way: vehicle
    /// points and unused on-foot points both have it.
    fn is_vehicle(self) -> bool {
        match self {
            Self::BunkerPassenger
            | Self::VehiclePassenger
            | Self::HeloPassenger
            | Self::Parachute => true,
            Self::Insertion | Self::Alternate | Self::OnFoot | Self::Unsupported => false,
        }
    }
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnLocation {
    pub index: u16,
    pub token: u32,
    pub kind: SpawnKind,
    #[serde(default = "default_active")]
    pub active: bool,
    pub position: CharacterPosition,
    /// Authored facing in the wire's packed yaw: atan2(forward.x, forward.z) / 2pi * 1024,
    /// so 0 faces +z and 256 faces +x. Sent on an on-foot respawn at this point; absent
    /// keeps the previous fixed facing 0.
    #[serde(default)]
    pub yaw: Option<u16>,
    #[serde(default)]
    pub parachute: Option<ParachutePose>,
}
/// Reviewed world-space airborne pose. No terrain snapping or implicit launch height.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParachutePose {
    pub forward: [f64; 3],
    pub spacing_m: f64,
    pub yaw: u16,
}
impl SpawnLocation {
    pub(crate) fn parachute_position(
        &self,
        ordinal: usize,
    ) -> Result<CharacterPosition, &'static str> {
        let pose = self.parachute.ok_or("missing_parachute_pose")?;
        if ordinal >= 8 {
            return Err("parachute_wave_full");
        }
        let offset = pose.spacing_m * ordinal as f64;
        let position = CharacterPosition {
            x: (f64::from(self.position.x) + pose.forward[0] * offset) as f32,
            y: (f64::from(self.position.y) + pose.forward[1] * offset) as f32,
            z: (f64::from(self.position.z) + pose.forward[2] * offset) as f32,
        };
        position.validate()?;
        Ok(position)
    }
}
fn default_active() -> bool {
    true
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapSpawns {
    pub name: String,
    pub spawn_count: u8,
    pub locations: Vec<SpawnLocation>,
    #[serde(default)]
    pub owner_faction: Option<u8>,
    /// Verified initial-load pool order is distinct from live observation of every point.
    #[serde(default)]
    pub runtime_indices_verified: bool,
    #[serde(default)]
    pub runtime_indices_basis: Option<String>,
    #[serde(default)]
    pub squads: Vec<SquadSpawnBinding>,
    #[serde(default)]
    pub forward_spawns: Vec<ForwardSpawnBinding>,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardSpawnBinding {
    pub objective_index: u16,
    pub squad_index: u16,
    pub spawn_point_index: u16,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SquadSpawnBinding {
    pub index: u16,
    pub team: u8,
    pub platoon: u8,
    pub squad: u8,
    /// Defending squads use the map owner; attacking faction is match dependent.
    pub faction: Option<u8>,
    pub available: Vec<u16>,
    pub default_spawn: u16,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActiveSpawns {
    map_name: String,
    squad_index: u16,
    default_spawn: u16,
    available: Vec<u16>,
}
#[derive(Clone, Debug)]
struct RuntimeSquadSpawns {
    available: Vec<u16>,
    default_spawn: u16,
}
/// Match presentation and world-feature policy for the selected map.
/// Absent fields keep the original local Alyeska Domination policy.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchProfileFile {
    #[serde(default)]
    game_type: Option<i8>,
    #[serde(default)]
    auto_assign_teams: bool,
    #[serde(default)]
    team_capacity: Option<usize>,
    #[serde(default)]
    squad_capacity: Option<usize>,
    /// Per-team lists have one entry per team (`team_count`).
    #[serde(default)]
    spawn_wave_ms: Option<PerTeam<u32>>,
    #[serde(default)]
    initial_spawn_delay_ms: Option<PerTeam<u32>>,
    #[serde(default)]
    attacking_faction: Option<u8>,
    /// Three-faction profiles only (Escalation): the faction of each team, in
    /// team order. The team index is the level's team slot (its boundary,
    /// spawns and squads); the faction is the match's choice for that slot.
    /// Replaces `attacking_faction`; the team count is its length.
    #[serde(default)]
    factions: Option<PerTeam<u8>>,
    #[serde(default)]
    maximum_points: Option<PerTeam<i16>>,
    #[serde(default)]
    has_bunkers: Option<bool>,
    #[serde(default)]
    has_objectives: Option<bool>,
}
impl MatchProfileFile {
    fn team_count(&self) -> TeamCount {
        self.factions
            .as_ref()
            .map_or(TeamCount::TWO, PerTeam::team_count)
    }
}
/// Resolved disk-backed policy; match side is independent from faction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchProfile {
    pub game_type: i8,
    pub auto_assign_teams: bool,
    pub team_capacity: usize,
    pub squad_capacity: usize,
    pub spawn_wave_ms: PerTeam<u32>,
    pub initial_spawn_delay_ms: PerTeam<u32>,
    /// Team 0's faction. With three teams, still team 0's (see `faction_of`).
    pub attacking_faction: u8,
    /// Team 1's faction. With three teams, still team 1's (see `faction_of`).
    pub defending_faction: u8,
    pub maximum_points: PerTeam<i16>,
    pub has_bunkers: bool,
    pub has_objectives: bool,
    /// 2, or 3 for a three-faction (Escalation) profile.
    pub team_count: TeamCount,
    /// Each team's faction, in team order.
    pub factions: PerTeam<u8>,
    /// The map's home faction. Two-team worlds: the defending faction.
    pub owner_faction: u8,
}
impl MatchProfile {
    /// `team`'s faction; `None` for a team this match does not have. Replaces
    /// `if team == 0 { attacking_faction } else { defending_faction }`.
    pub fn faction_of(&self, team: u8) -> Option<u8> {
        self.factions.get(team).copied()
    }
    /// The teams `faction` plays, in team order (two-team profiles may give
    /// both sides one faction only in development worlds).
    pub fn teams_of(&self, faction: u8) -> impl Iterator<Item = u8> + '_ {
        self.factions
            .teams()
            .filter(move |(_, f)| **f == faction)
            .map(|(team, _)| team)
    }
}
impl Default for MatchProfile {
    /// The original single-player Alyeska Domination policy.
    fn default() -> Self {
        Self {
            game_type: 2,
            auto_assign_teams: false,
            team_capacity: 8,
            squad_capacity: 8,
            spawn_wave_ms: [10_000; 2].into(),
            initial_spawn_delay_ms: [10_000; 2].into(),
            attacking_faction: 1,
            defending_faction: 0,
            maximum_points: [1200, 1000].into(),
            has_bunkers: true,
            has_objectives: true,
            team_count: TeamCount::TWO,
            factions: [1, 0].into(),
            owner_faction: 0,
        }
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnCatalog {
    #[serde(skip)]
    source_sha256: Option<String>,
    format: String,
    schema_version: u32,
    source: String,
    active: ActiveSpawns,
    #[serde(default)]
    match_profile: Option<MatchProfileFile>,
    maps: Vec<MapSpawns>,
    // Authored bindings above remain immutable, including across round reset.
    #[serde(skip)]
    runtime_selection: Option<ActiveSpawns>,
    #[serde(skip)]
    activated: BTreeSet<u16>,
    #[serde(skip)]
    runtime_inactive: BTreeSet<u16>,
    #[serde(skip)]
    runtime_squads: BTreeMap<u16, RuntimeSquadSpawns>,
    /// Native defaults whose insertion route has no supported consumer.
    /// The local spawn choice uses the source-bound category-zero point.
    #[serde(skip)]
    unselectable_native_spawns: Option<(BTreeSet<u16>, [u16; 32])>,
}
impl SpawnCatalog {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(1_048_577)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 1_048_576 {
            return Err(io::Error::other("spawn_catalog_too_large"));
        }
        Self::from_bytes(&bytes)
    }
    pub fn from_json(text: &str) -> io::Result<Self> {
        if text.len() > 1_048_576 {
            return Err(io::Error::other("spawn_catalog_too_large"));
        }
        Self::from_bytes(text.as_bytes())
    }
    fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        let mut value: Self = serde_json::from_slice(bytes).map_err(io::Error::other)?;
        value.validate().map_err(io::Error::other)?;
        value.source_sha256 = Some(format!("{:x}", Sha256::digest(bytes)));
        Ok(value)
    }
    /// Operator override for each team's first spawn-wave delay, bounded like the
    /// authored policy. Every other match-profile field keeps its catalog value.
    /// It names two teams: a three-team catalog takes its delays from its
    /// profile only, and refuses the override.
    pub fn with_initial_spawn_delay_ms(mut self, delay_ms: [u32; 2]) -> Result<Self, &'static str> {
        if delay_ms.iter().any(|ms| !(1..=120_000).contains(ms)) {
            return Err("invalid_initial_spawn_delay_override");
        }
        let mut file = self.match_profile.take().unwrap_or_default();
        file.initial_spawn_delay_ms = Some(delay_ms.into());
        self.match_profile = Some(file);
        self.validate()?;
        Ok(self)
    }
    pub(crate) fn authored_source(&self) -> &str {
        &self.source
    }
    pub fn source_sha256(&self) -> Option<&str> {
        self.source_sha256.as_deref()
    }
    fn validate(&self) -> Result<(), &'static str> {
        let teams = self
            .match_profile
            .as_ref()
            .map_or(TeamCount::TWO, MatchProfileFile::team_count);
        if let Some(profile) = &self.match_profile {
            Self::validate_team_values(profile)?;
        }
        if self.format != "mag_spawn_catalog"
            || self.schema_version != 1
            || self.source.is_empty()
            || self.source.len() > 8192
            || self.maps.is_empty()
            || self.maps.len() > 32
        {
            return Err("invalid_spawn_catalog");
        }
        let mut names = BTreeSet::new();
        for map in &self.maps {
            if map.name.is_empty()
                || map.name.len() > 64
                || !names.insert(map.name.as_str())
                || map.spawn_count == 0
                || map.spawn_count > 128
                || map.locations.len() != usize::from(map.spawn_count)
            {
                return Err("invalid_spawn_map");
            }
            if map.owner_faction.is_some_and(|f| f > 2)
                || map.squads.len() > 16 * teams.len()
                || (!map.squads.is_empty() && map.owner_faction.is_none())
                || (teams == TeamCount::THREE && map.owner_faction.is_none())
            {
                return Err("invalid_spawn_faction");
            }
            if map
                .runtime_indices_basis
                .as_ref()
                .is_some_and(|b| b.is_empty() || b.len() > 128)
                || (map.runtime_indices_verified && map.runtime_indices_basis.is_none())
            {
                return Err("missing_spawn_pool_identity_basis");
            }
            let mut squad_ids = BTreeSet::new();
            for squad in &map.squads {
                let address = crate::replication::SquadAddress::new_for_teams(
                    teams,
                    squad.team,
                    squad.platoon,
                    squad.squad,
                )?;
                // Two teams: defending squads name the map owner, attacking
                // squads none. Three teams: a squad names its team's faction
                // or none.
                let faction_mismatch = match self.match_profile.as_ref().and_then(|p| p.factions) {
                    Some(factions) => squad
                        .faction
                        .is_some_and(|f| factions.get(squad.team) != Some(&f)),
                    None => {
                        (squad.team == 1 && squad.faction != map.owner_faction)
                            || (squad.team == 0 && squad.faction.is_some())
                    }
                };
                if address.squad_index() != squad.index
                    || !squad_ids.insert(squad.index)
                    || squad.faction.is_some_and(|f| f > 2)
                    || faction_mismatch
                {
                    return Err("invalid_squad_spawn_binding");
                }
                Self::validate_links(map, &squad.available, squad.default_spawn)?;
            }
            let mut ids = BTreeSet::new();
            let mut tokens = BTreeSet::new();
            for p in &map.locations {
                if p.index >= u16::from(map.spawn_count)
                    || !ids.insert(p.index)
                    || p.token == 0
                    || !tokens.insert(p.token)
                {
                    return Err("invalid_spawn_identity");
                }
                if [p.position.x, p.position.y, p.position.z]
                    .into_iter()
                    .any(|v| !v.is_finite() || v.abs() >= 2048.0)
                    || p.position.x < 0.0
                    || p.position.z < 0.0
                {
                    return Err("invalid_spawn_position");
                }
                if p.yaw.is_some_and(|yaw| yaw > 1023) {
                    return Err("invalid_spawn_yaw");
                }
                match (p.kind, p.parachute) {
                    (SpawnKind::Parachute, Some(pose)) => {
                        let norm = pose.forward.iter().map(|v| v * v).sum::<f64>();
                        if p.active
                            || pose.forward.iter().any(|v| !v.is_finite())
                            || (norm - 1.0).abs() > 0.001
                            || !pose.spacing_m.is_finite()
                            || !(0.0..=64.0).contains(&pose.spacing_m)
                            || pose.spacing_m == 0.0
                            || pose.yaw > 1023
                            || (0..8).any(|ordinal| p.parachute_position(ordinal).is_err())
                        {
                            return Err("invalid_parachute_pose");
                        }
                    }
                    (SpawnKind::Parachute, None) => return Err("missing_parachute_pose"),
                    (_, Some(_)) => return Err("unexpected_parachute_pose"),
                    (_, None) => (),
                }
            }
            if !map.forward_spawns.is_empty()
                && (!map.runtime_indices_verified || map.runtime_indices_basis.is_none())
            {
                return Err("forward_spawns_require_verified_pool_order");
            }
            let mut bindings = BTreeSet::new();
            let mut squad_points = BTreeSet::new();
            let mut point_sides = BTreeMap::new();
            for rule in &map.forward_spawns {
                let squad = map
                    .squads
                    .iter()
                    .find(|s| s.index == rule.squad_index)
                    .ok_or("unknown_forward_spawn_squad")?;
                let point = map
                    .locations
                    .iter()
                    .find(|p| p.index == rule.spawn_point_index)
                    .ok_or("unknown_forward_spawn_point")?;
                if rule.objective_index >= 128
                    || !bindings.insert((rule.objective_index, rule.squad_index))
                    || !squad_points.insert((rule.squad_index, rule.spawn_point_index))
                    || point.active
                    || matches!(point.kind, SpawnKind::Unsupported)
                    || map
                        .squads
                        .iter()
                        .any(|s| s.available.contains(&point.index))
                    || (matches!(point.kind, SpawnKind::BunkerPassenger) && squad.team != 1)
                {
                    return Err("invalid_forward_spawn_binding");
                }
                if point_sides
                    .insert(point.index, (squad.team, squad.faction))
                    .is_some_and(|side| side != (squad.team, squad.faction))
                {
                    return Err("incompatible_forward_spawn_factions");
                }
            }
            for squad in &map.squads {
                if squad.available.len()
                    + map
                        .forward_spawns
                        .iter()
                        .filter(|r| r.squad_index == squad.index)
                        .count()
                    > 8
                {
                    return Err("invalid_spawn_availability");
                }
            }
        }
        if let Some(profile) = &self.match_profile
            && (profile.attacking_faction.is_some_and(|f| f > 2)
                || profile
                    .game_type
                    .is_some_and(|t| !(0..=INTERDICTION_GAME_TYPE).contains(&t))
                || profile
                    .maximum_points
                    .is_some_and(|p| p.iter().any(|v| *v < 0)))
        {
            return Err("invalid_match_profile");
        }
        crate::replication::SquadAddress::from_index_for_teams(teams, self.active.squad_index)?;
        let map = self
            .maps
            .iter()
            .find(|m| m.name == self.active.map_name)
            .ok_or("missing_active_spawn_map")?;
        Self::validate_links(map, &self.active.available, self.active.default_spawn)?;
        if !map.squads.is_empty() {
            let squad = map
                .squads
                .iter()
                .find(|s| s.index == self.active.squad_index)
                .ok_or("missing_active_squad_binding")?;
            if squad.available != self.active.available
                || squad.default_spawn != self.active.default_spawn
            {
                return Err("inconsistent_active_squad_binding");
            }
        }
        let profile = self.match_profile();
        if profile.team_capacity == 0
            || profile.team_capacity > crate::world_capacity::MAX_WORLD_CHARACTERS / teams.len()
            || profile.squad_capacity == 0
            || profile.squad_capacity > 8
            || profile
                .spawn_wave_ms
                .iter()
                .chain(profile.initial_spawn_delay_ms.iter())
                .any(|ms| !(1..=120_000).contains(ms))
        {
            return Err("invalid_match_admission_policy");
        }
        if profile.auto_assign_teams {
            // Domination and Acquisition seat field-hospital lives in their
            // own indexed emplacements; other modes have no such points.
            if profile.has_bunkers && !matches!(profile.game_type, 1 | 2) {
                return Err("automatic_bunker_assignment_unsupported");
            }
            for team in teams.teams() {
                let slots =
                    map.squads.iter().filter(|s| s.team == team).count() * profile.squad_capacity;
                if slots < profile.team_capacity {
                    return Err("insufficient_configured_team_squads");
                }
            }
        }
        Ok(())
    }
    /// A three-faction profile is Escalation's: game type 4, a faction for
    /// each of three teams (each faction once), no attacking faction, and
    /// every per-team list with three entries. Two-team profiles keep two.
    fn validate_team_values(profile: &MatchProfileFile) -> Result<(), &'static str> {
        let teams = profile.team_count();
        if let Some(factions) = &profile.factions {
            let mut seen = [false; 3];
            for faction in factions {
                if *faction > 2 || std::mem::replace(&mut seen[usize::from(*faction)], true) {
                    return Err("invalid_three_faction_profile");
                }
            }
            if teams != TeamCount::THREE
                || profile.game_type != Some(ESCALATION_GAME_TYPE)
                || profile.attacking_faction.is_some()
                || profile.spawn_wave_ms.is_none()
                || profile.maximum_points.is_none()
            {
                return Err("invalid_three_faction_profile");
            }
        } else if profile.game_type == Some(ESCALATION_GAME_TYPE) {
            // Escalation always has three teams: a two-team catalog of game
            // type 4 would run the three-team rules and wire on two teams.
            return Err("invalid_three_faction_profile");
        }
        if [
            profile.spawn_wave_ms.map(|v| v.team_count()),
            profile.initial_spawn_delay_ms.map(|v| v.team_count()),
            profile.maximum_points.map(|v| v.team_count()),
        ]
        .into_iter()
        .flatten()
        .any(|count| count != teams)
        {
            return Err("match_profile_team_count_mismatch");
        }
        Ok(())
    }
    fn validate_links(
        map: &MapSpawns,
        available: &[u16],
        default: u16,
    ) -> Result<(), &'static str> {
        if available.is_empty() || available.len() > 8 {
            return Err("invalid_spawn_availability");
        }
        let mut ids = BTreeSet::new();
        for id in available {
            let p = map
                .locations
                .iter()
                .find(|p| p.index == *id)
                .ok_or("missing_spawn_link")?;
            if !ids.insert(*id) || !p.active || matches!(p.kind, SpawnKind::Unsupported) {
                return Err("unsupported_spawn_link");
            }
        }
        if !ids.contains(&default) {
            return Err("unavailable_default_spawn");
        }
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn set_game_type_for_test(&mut self, game_type: i8) {
        self.match_profile
            .get_or_insert_with(Default::default)
            .game_type = Some(game_type);
    }
    #[cfg(test)]
    pub(crate) fn set_team_capacity_for_test(&mut self, team_capacity: usize) {
        self.match_profile
            .get_or_insert_with(Default::default)
            .team_capacity = Some(team_capacity);
    }
    /// Resolved match policy for the active map.
    pub fn match_profile(&self) -> MatchProfile {
        let default = MatchProfile::default();
        let file = self.match_profile.clone().unwrap_or_default();
        let owner = self
            .map_pool()
            .owner_faction
            .unwrap_or(default.defending_faction);
        let (factions, owner_faction) = match file.factions {
            // Validated: three teams, each faction once.
            Some(factions) => (factions, owner),
            None => {
                let attacking =
                    file.attacking_faction
                        .unwrap_or(if default.attacking_faction == owner {
                            // Pick a distinct opposing faction so the local defender stays team 1.
                            (owner + 1) % 3
                        } else {
                            default.attacking_faction
                        });
                (PerTeam::from([attacking, owner]), owner)
            }
        };
        let (attacking, defending) = (factions[0], factions[1]);
        MatchProfile {
            game_type: file.game_type.unwrap_or(default.game_type),
            auto_assign_teams: file.auto_assign_teams,
            team_capacity: file.team_capacity.unwrap_or(default.team_capacity),
            squad_capacity: file.squad_capacity.unwrap_or(default.squad_capacity),
            spawn_wave_ms: file.spawn_wave_ms.unwrap_or(default.spawn_wave_ms),
            initial_spawn_delay_ms: file
                .initial_spawn_delay_ms
                .unwrap_or(file.spawn_wave_ms.unwrap_or(default.spawn_wave_ms)),
            attacking_faction: attacking,
            defending_faction: defending,
            maximum_points: file.maximum_points.unwrap_or(default.maximum_points),
            has_bunkers: file.has_bunkers.unwrap_or(default.has_bunkers),
            has_objectives: file.has_objectives.unwrap_or(default.has_objectives),
            team_count: factions.team_count(),
            factions,
            owner_faction,
        }
    }
    /// Selected map's entire pool, including points unavailable to the selected squad.
    pub fn map_pool(&self) -> &MapSpawns {
        self.maps
            .iter()
            .find(|m| m.name == self.active.map_name)
            .unwrap()
    }
    /// Whether the selected map has a vehicle or bunker spawn point, open or
    /// not, as the original server announces it to 2.12 clients.
    pub fn has_vehicle_spawns(&self) -> bool {
        self.map_pool()
            .locations
            .iter()
            .any(|point| point.kind.is_vehicle())
    }
    pub fn point(&self, index: u16) -> Option<&SpawnLocation> {
        self.map_pool().locations.iter().find(|p| p.index == index)
    }
    pub fn selected_squad(&self, index: u16) -> Option<&SquadSpawnBinding> {
        self.map_pool().squads.iter().find(|s| s.index == index)
    }
    pub fn available_for_squad(&self, index: u16) -> Option<&[u16]> {
        self.runtime_squads
            .get(&index)
            .map(|s| s.available.as_slice())
            .or_else(|| self.selected_squad(index).map(|s| s.available.as_slice()))
    }
    pub fn default_for_squad(&self, index: u16) -> Option<u16> {
        self.runtime_squads
            .get(&index)
            .map(|s| s.default_spawn)
            .or_else(|| self.selected_squad(index).map(|s| s.default_spawn))
    }
    pub(crate) fn qualify_domination_helo_points(
        &mut self,
        source: &crate::domination_helo::FleetSource,
    ) -> Result<(), &'static str> {
        if self.match_profile().game_type != 2
            || self.unselectable_native_spawns.is_some()
            || source.carriers.len() != 4
        {
            return Err("invalid_domination_helo_scope");
        }
        if source.carriers.iter().any(|carrier| {
            self.point(carrier.spawn_index).is_none_or(|point| {
                point.token != carrier.spawn_token
                    || point.active
                    || !matches!(point.kind, SpawnKind::Unsupported)
            })
        }) {
            return Err("unbound_domination_helo_point");
        }
        let map = self
            .maps
            .iter_mut()
            .find(|map| map.name == self.active.map_name)
            .ok_or("missing_active_spawn_map")?;
        for point in &mut map.locations {
            if source
                .carriers
                .iter()
                .any(|carrier| carrier.spawn_index == point.index)
            {
                point.kind = SpawnKind::HeloPassenger;
            }
        }
        Ok(())
    }

    pub(crate) fn configure_domination_helo_scope(
        &mut self,
        disabled: BTreeSet<u16>,
        fallbacks: [u16; 32],
    ) -> Result<(), &'static str> {
        if self.match_profile().game_type != 2
            || !self.map_pool().runtime_indices_verified
            || disabled.len() != 4
            || disabled.iter().any(|&index| {
                self.point(index).is_none_or(|point| {
                    point.active || !matches!(point.kind, SpawnKind::Unsupported)
                })
            })
            || fallbacks.iter().enumerate().any(|(squad, &index)| {
                self.available_for_squad(squad as u16)
                    .is_none_or(|points| !points.contains(&index))
                    || self.point(index).is_none_or(|point| {
                        matches!(point.kind, SpawnKind::Unsupported) || !point.active
                    })
            })
        {
            return Err("invalid_domination_core_helo_scope");
        }
        self.unselectable_native_spawns = Some((disabled, fallbacks));
        Ok(())
    }

    pub(crate) fn configure_acquisition_structural_spawn_scope(
        &mut self,
        points: BTreeSet<u16>,
        fallbacks: [u16; 32],
    ) -> Result<(), &'static str> {
        if self.match_profile().game_type != 1
            || !self.map_pool().runtime_indices_verified
            || points.is_empty()
            || points.iter().any(|&index| {
                self.point(index)
                    .is_none_or(|point| !matches!(point.kind, SpawnKind::Unsupported))
            })
            || fallbacks.iter().enumerate().any(|(squad, &index)| {
                self.selected_squad(squad as u16).is_some_and(|binding| {
                    !binding.available.contains(&index)
                        || self
                            .point(index)
                            .is_none_or(|point| matches!(point.kind, SpawnKind::Unsupported))
                })
            })
        {
            return Err("invalid_acquisition_structural_spawn_scope");
        }
        self.unselectable_native_spawns = Some((points, fallbacks));
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_unselectable_native_spawns_for_test(
        &mut self,
        points: BTreeSet<u16>,
        fallbacks: [u16; 32],
    ) {
        self.unselectable_native_spawns = Some((points, fallbacks));
    }

    fn locally_selectable_default(&self, squad: u16, raw: u16) -> u16 {
        let Some((disabled, fallbacks)) = &self.unselectable_native_spawns else {
            return raw;
        };
        if disabled.contains(&raw) {
            fallbacks.get(usize::from(squad)).copied().unwrap_or(raw)
        } else {
            raw
        }
    }

    /// Select an authored squad without changing or re-reading the source file.
    /// This infrequent copy is retained per participant, never made per tick.
    pub fn for_squad(&self, index: u16) -> Result<Self, &'static str> {
        self.selected_squad(index).ok_or("unknown_squad")?;
        let mut selected = self.clone();
        selected.runtime_selection = Some(ActiveSpawns {
            map_name: self.active.map_name.clone(),
            squad_index: index,
            available: self.available_for_squad(index).unwrap().to_vec(),
            default_spawn: self
                .locally_selectable_default(index, self.default_for_squad(index).unwrap()),
        });
        Ok(selected)
    }
    /// Runtime leader selection is constrained to the authored squad's choices.
    /// It is separate from the immutable file's default binding.
    pub(crate) fn set_runtime_default(&mut self, index: u16) -> Result<(), &'static str> {
        if self.alpha(index).is_none() {
            return Err("unavailable_squad_spawn");
        }
        self.runtime_selection
            .get_or_insert_with(|| self.active.clone())
            .default_spawn = index;
        Ok(())
    }
    /// Admission's squad spawn: `preferred` (the squad's shared spawn) when it
    /// is still available, otherwise the squad's first available spawn in
    /// authored order. A forward spawn its objective withdrew (a destroyed
    /// field hospital, a captured point) no longer refuses the join.
    pub(crate) fn set_runtime_default_or_available(
        &mut self,
        preferred: u16,
    ) -> Result<u16, &'static str> {
        let index = if self.alpha(preferred).is_some() {
            preferred
        } else {
            self.selection()
                .available
                .iter()
                .copied()
                .find(|index| self.alpha(*index).is_some())
                .ok_or("unavailable_squad_spawn")?
        };
        self.set_runtime_default(index)?;
        Ok(index)
    }
    fn selection(&self) -> &ActiveSpawns {
        self.runtime_selection.as_ref().unwrap_or(&self.active)
    }
    pub(crate) fn point_active(&self, index: u16) -> bool {
        self.point(index).is_some_and(|point| {
            !self.runtime_inactive.contains(&index)
                && (point.active || self.activated.contains(&index))
        })
    }
    pub(crate) fn set_runtime_point_active(
        &mut self,
        index: u16,
        token: u32,
        active: bool,
    ) -> Result<(), &'static str> {
        if self.point(index).is_none_or(|point| point.token != token) {
            return Err("spawn_runtime_identity_mismatch");
        }
        if active {
            self.runtime_inactive.remove(&index);
            self.activated.insert(index);
        } else {
            self.activated.remove(&index);
            self.runtime_inactive.insert(index);
        }
        Ok(())
    }

    pub(crate) fn set_runtime_squad_default(
        &mut self,
        squad: u16,
        index: u16,
    ) -> Result<(), &'static str> {
        let unselectable = self
            .unselectable_native_spawns
            .as_ref()
            .is_some_and(|(disabled, _)| disabled.contains(&index));
        if self
            .point(index)
            .is_none_or(|point| matches!(point.kind, SpawnKind::Unsupported) && !unselectable)
        {
            return Err("unsupported_runtime_squad_spawn");
        }
        let mut available = self
            .available_for_squad(squad)
            .ok_or("unknown_squad")?
            .to_vec();
        if !unselectable && !available.contains(&index) {
            if available.len() >= 8 {
                return Err("runtime_squad_spawn_capacity");
            }
            available.push(index);
        }
        self.runtime_squads.insert(
            squad,
            RuntimeSquadSpawns {
                available: available.clone(),
                default_spawn: index,
            },
        );
        if self.squad_index() == squad {
            let default = self.locally_selectable_default(squad, index);
            let selected = self
                .runtime_selection
                .get_or_insert_with(|| self.active.clone());
            selected.available = available;
            selected.default_spawn = default;
        }
        Ok(())
    }

    /// The point a squad's spawn currently resolves to, after the same local
    /// fallback a squad catalog applies to natively unselectable points.
    pub(crate) fn locally_selectable(&self, squad: u16, raw: u16) -> u16 {
        self.locally_selectable_default(squad, raw)
    }

    /// A point a server-simulated bot body may arrive at for `squad` now: in
    /// the squad's current runtime choices, currently active, and an on-foot
    /// or airborne arrival kind. Seat, vehicle and unsupported points are not.
    pub(crate) fn bot_arrival_point(&self, squad: u16, index: u16) -> Option<&SpawnLocation> {
        if !self
            .available_for_squad(squad)
            .is_some_and(|points| points.contains(&index))
            || !self.point_active(index)
        {
            return None;
        }
        self.point(index).filter(|point| {
            matches!(
                point.kind,
                SpawnKind::Insertion
                    | SpawnKind::Alternate
                    | SpawnKind::OnFoot
                    | SpawnKind::Parachute
            )
        })
    }

    /// The squad's runtime default when it is an active point this catalog
    /// leaves unsupported but the mode routes the squad to natively (an
    /// Acquisition field hospital while its structure stands). Players fall
    /// back locally to the squad's category-zero point; bots may arrive on
    /// foot beside it.
    pub(crate) fn native_unselectable_default(&self, squad: u16) -> Option<u16> {
        let (disabled, _) = self.unselectable_native_spawns.as_ref()?;
        let index = self.runtime_squads.get(&squad)?.default_spawn;
        (disabled.contains(&index)
            && self.point_active(index)
            && self
                .point(index)
                .is_some_and(|point| matches!(point.kind, SpawnKind::Unsupported)))
        .then_some(index)
    }

    /// Points a squad gained at runtime (objective progression, a Domination
    /// spawn effect), most recently added first.
    pub(crate) fn runtime_added_points(&self, squad: u16) -> Vec<u16> {
        let authored = self
            .selected_squad(squad)
            .map_or(&[][..], |binding| binding.available.as_slice());
        self.available_for_squad(squad)
            .unwrap_or_default()
            .iter()
            .rev()
            .copied()
            .filter(|index| !authored.contains(index))
            .collect()
    }

    pub(crate) fn forward_applied(&self, rule: ForwardSpawnBinding) -> bool {
        self.runtime_squads
            .get(&rule.squad_index)
            .is_some_and(|s| s.available.contains(&rule.spawn_point_index))
    }
    pub(crate) fn activate_forward(
        &mut self,
        rule: ForwardSpawnBinding,
    ) -> Result<(), &'static str> {
        if self.forward_applied(rule) {
            return Ok(());
        }
        let binding = self
            .selected_squad(rule.squad_index)
            .ok_or("unknown_forward_spawn_squad")?;
        let initial = RuntimeSquadSpawns {
            available: binding.available.clone(),
            default_spawn: binding.default_spawn,
        };
        let selected_squad = self.squad_index();
        let state = self
            .runtime_squads
            .entry(rule.squad_index)
            .or_insert(initial);
        state.available.push(rule.spawn_point_index);
        state.default_spawn = rule.spawn_point_index;
        self.activated.insert(rule.spawn_point_index);
        if selected_squad == rule.squad_index {
            let selected = self
                .runtime_selection
                .get_or_insert_with(|| self.active.clone());
            selected.available = state.available.clone();
            selected.default_spawn = rule.spawn_point_index;
        }
        Ok(())
    }
    /// Validate external objective references before admission/listeners.
    pub fn validate_objectives(
        &self,
        catalog: Option<&crate::objective_catalog::ObjectiveCatalog>,
    ) -> Result<(), &'static str> {
        for rule in &self.map_pool().forward_spawns {
            let catalog = catalog.ok_or("forward_spawns_require_objective_catalog")?;
            if !catalog
                .objects
                .iter()
                .any(|o| o.object_index == rule.objective_index)
            {
                return Err("unknown_forward_spawn_objective");
            }
            catalog.initial_assignment(rule.squad_index)?;
        }
        Ok(())
    }
    pub(crate) fn reset_runtime(&mut self) {
        let squad = self.squad_index();
        self.activated.clear();
        self.runtime_inactive.clear();
        self.runtime_squads.clear();
        self.runtime_selection = self.selected_squad(squad).map(|binding| ActiveSpawns {
            map_name: self.active.map_name.clone(),
            squad_index: squad,
            available: binding.available.clone(),
            default_spawn: binding.default_spawn,
        });
    }
    pub fn alpha(&self, index: u16) -> Option<&SpawnLocation> {
        (self.selection().available.contains(&index) && self.point_active(index))
            .then(|| {
                self.maps
                    .iter()
                    .find(|m| m.name == self.active.map_name)?
                    .locations
                    .iter()
                    .find(|p| p.index == index && !matches!(p.kind, SpawnKind::Unsupported))
            })
            .flatten()
    }
    pub fn default_spawn(&self) -> u16 {
        self.selection().default_spawn
    }
    pub fn spawn_count(&self) -> u8 {
        self.maps
            .iter()
            .find(|m| m.name == self.active.map_name)
            .unwrap()
            .spawn_count
    }
    pub fn squad_index(&self) -> u16 {
        self.selection().squad_index
    }
    pub fn map_name(&self) -> &str {
        &self.active.map_name
    }
    pub fn alternate_position(&self) -> Option<CharacterPosition> {
        self.maps
            .iter()
            .find(|m| m.name == self.active.map_name)?
            .locations
            .iter()
            .find(|p| {
                self.selection().available.contains(&p.index)
                    && matches!(p.kind, SpawnKind::Alternate)
            })
            .map(|p| p.position)
    }
}
/// Development/library fixture path; executable startup requires an explicit disk path.
pub fn default_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/prototype-spawns.json")
}
pub fn alpha(index: u16) -> Option<SpawnLocation> {
    SpawnCatalog::load(default_path())
        .ok()?
        .alpha(index)
        .copied()
}
