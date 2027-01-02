//! Explicit preloaded worlds for one idle, formation-selected retail worker.
//! Catalogs stay external; selecting never performs disk I/O.
use crate::teams::{ESCALATION_GAME_TYPE, PerTeam, TeamCount};
use crate::*;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const CAPABILITY: &str = "match_profiles_v1";
/// Advertised when at least one profile fills its world with bots, so one
/// human can start that profile (see `Summary::bot_fill_total`).
pub const BOT_FILL_CAPABILITY: &str = "bot_fill_v1";
const MAX_MANIFEST: u64 = 1_048_576;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub profile_id: String,
    pub game_type: i8,
    /// A two-faction row names its pair; a three-faction row its `factions`
    /// and `owner_faction` instead (never both; see [`Sides`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attacking_faction: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defending_faction: Option<u8>,
    /// Each team's faction in team order (three-faction rows only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factions: Option<PerTeam<u8>>,
    /// The map's home faction (three-faction rows only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_faction: Option<u8>,
    pub maximum_players: usize,
    pub team_capacity: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub squad_capacity: Option<usize>,
    /// One entry per team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub squad_counts: Option<PerTeam<usize>>,
    /// Total world population (humans plus bots) this profile fills to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_fill_total: Option<usize>,
    /// Humans the world admits, when it is larger than a legacy world; see
    /// `world_capacity`. Legacy rows omit it: every seat may be human.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_capacity: Option<usize>,
    /// Humans one side admits, present with `human_capacity`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_team_capacity: Option<usize>,
}
impl Summary {
    /// Humans this profile's world admits.
    pub fn admitted_humans(&self) -> usize {
        self.human_capacity.unwrap_or(self.maximum_players)
    }
    /// Each team's faction; `None` for a row with neither or both forms.
    pub fn team_factions(&self) -> Option<PerTeam<u8>> {
        Sides::of(
            self.attacking_faction,
            self.defending_faction,
            self.factions,
            self.owner_faction,
        )
        .map(|sides| sides.factions())
    }
}
/// How a profile row or selection names its factions: the two-team pair, or
/// a three-team faction list (team order) with the map's home faction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    Pair { attacking: u8, defending: u8 },
    Factions { factions: PerTeam<u8>, owner: u8 },
}
impl Sides {
    pub fn from_policy(policy: &spawn_catalog::MatchProfile) -> Self {
        if policy.team_count == TeamCount::TWO {
            Self::Pair {
                attacking: policy.attacking_faction,
                defending: policy.defending_faction,
            }
        } else {
            Self::Factions {
                factions: policy.factions,
                owner: policy.owner_faction,
            }
        }
    }
    /// The one consistent form of the four optional fields.
    pub fn of(
        attacking: Option<u8>,
        defending: Option<u8>,
        factions: Option<PerTeam<u8>>,
        owner: Option<u8>,
    ) -> Option<Self> {
        match (attacking, defending, factions, owner) {
            (Some(attacking), Some(defending), None, None) => Some(Self::Pair {
                attacking,
                defending,
            }),
            (None, None, Some(factions), Some(owner))
                if factions.team_count() == TeamCount::THREE =>
            {
                Some(Self::Factions { factions, owner })
            }
            _ => None,
        }
    }
    /// `(attacking_faction, defending_faction, factions, owner_faction)`.
    pub fn fields(self) -> (Option<u8>, Option<u8>, Option<PerTeam<u8>>, Option<u8>) {
        match self {
            Self::Pair {
                attacking,
                defending,
            } => (Some(attacking), Some(defending), None, None),
            Self::Factions { factions, owner } => (None, None, Some(factions), Some(owner)),
        }
    }
    pub fn factions(self) -> PerTeam<u8> {
        match self {
            Self::Pair {
                attacking,
                defending,
            } => [attacking, defending].into(),
            Self::Factions { factions, .. } => factions,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SelectedMatch {
    pub formation_id: String,
    pub profile_id: String,
    pub game_type: i8,
    /// The same choice as the profile row: the pair or `factions` + `owner_faction`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attacking_faction: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defending_faction: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factions: Option<PerTeam<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_faction: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission_epoch: Option<u64>,
}
/// What a loaded mesh depends on: profiles agreeing on all of it can share
/// one `NavMesh` (its structure gates are keyed by a process-wide revision,
/// so one world's gates are never taken for another's).
#[derive(PartialEq)]
struct NavmeshKey {
    path: PathBuf,
    world_sha256: String,
    map_name: String,
    movement_profile_sha256: Option<String>,
    body: navmesh::BodyShape,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    profiles: Vec<Source>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    profile_id: String,
    spawn_catalog: PathBuf,
    objective_catalog: Option<PathBuf>,
    active_abilities: Option<PathBuf>,
    /// Serve this profile without leadership abilities, even where its
    /// gameplay configuration has an ability sidecar beside it. For worlds
    /// whose ability inputs are not qualified for their build (2.12 Domination
    /// carried from v1.0). The selection records it; false keeps the sidecar.
    #[serde(default)]
    active_abilities_disabled: bool,
    collision_world: Option<PathBuf>,
    collision_coverage: Option<PathBuf>,
    /// Retail collision filter rows; static rays then skip layers their
    /// query row passes through (see `collision::CollisionWorld::query_row`).
    #[serde(default)]
    collision_filter_rows: Option<PathBuf>,
    navmesh_world: Option<PathBuf>,
    movement_profile: Option<PathBuf>,
    /// Bot body profile (`bot_physics::BodyShape`); the box when absent.
    #[serde(default)]
    bot_body_profile: Option<PathBuf>,
    ground_vehicles: Option<PathBuf>,
    character_damage_rules: Option<PathBuf>,
    /// Static-world 2.12 modes only. Represented worlds use their gameplay config.
    underbarrel_launchers: Option<PathBuf>,
    guided_launchers: Option<PathBuf>,
    acquisition_gameplay: Option<PathBuf>,
    domination_round: Option<PathBuf>,
    domination_gameplay: Option<PathBuf>,
    /// Escalation's per-map objectives and rules (`escalation_config`,
    /// format `mag_escalation_config`); three-faction profiles only.
    #[serde(default)]
    escalation_config: Option<PathBuf>,
    /// Explicit two-team Interdiction posts and ticket rules (1793 only).
    interdiction_config: Option<PathBuf>,
    /// Interdiction's vehicle rules (`mag_interdiction_ground_v1`), required
    /// by and only valid with this row's `ground_vehicles`.
    #[serde(default)]
    interdiction_ground: Option<PathBuf>,
    bunker_placement: Option<PathBuf>,
    bunker_structure: Option<PathBuf>,
    bunker_allocation: Option<PathBuf>,
    bot_population: Option<PathBuf>,
    bot_fill_total: Option<usize>,
    bot_names: Option<PathBuf>,
    /// Varied bot kits and appearance (`bot_kits::FORMAT`); bots keep the
    /// faction bootstrap kit when absent.
    #[serde(default)]
    bot_kits: Option<PathBuf>,
    bot_resupply_catalog: Option<PathBuf>,
    bot_resupply_approach_policy: Option<PathBuf>,
    /// Sabotage objectives' own collision per state (`sabotage_structures::SCHEMA`).
    #[serde(default)]
    sabotage_structures: Option<PathBuf>,
    /// Sabotage, Escalation and Interdiction static supply points
    /// (`human_static_resupply::Catalog`).
    /// Acquisition and Domination name theirs in their gameplay configuration.
    #[serde(default)]
    human_static_resupply: Option<PathBuf>,
    /// Each team's map border (`map_border::FORMAT`, 1793 only); without it
    /// nobody dies for crossing one.
    #[serde(default)]
    map_border: Option<PathBuf>,
    /// Prepared roads for the map's vehicles (`vehicle_routes::FORMAT`), bound
    /// to this row's `ground_vehicles`; without it no bot drives one.
    #[serde(default)]
    vehicle_routes: Option<PathBuf>,
}
impl Source {
    /// Every file this row names, to resolve against the manifest's directory.
    /// The pattern lists each field, so a new one cannot be left out: a member
    /// that is not resolved opens relative to the process's working directory.
    fn paths_mut(&mut self) -> impl Iterator<Item = &mut PathBuf> {
        let Self {
            profile_id: _,
            active_abilities_disabled: _,
            bot_fill_total: _,
            spawn_catalog,
            objective_catalog,
            active_abilities,
            collision_world,
            collision_coverage,
            collision_filter_rows,
            navmesh_world,
            movement_profile,
            bot_body_profile,
            ground_vehicles,
            character_damage_rules,
            underbarrel_launchers,
            guided_launchers,
            acquisition_gameplay,
            domination_round,
            domination_gameplay,
            escalation_config,
            interdiction_config,
            interdiction_ground,
            bunker_placement,
            bunker_structure,
            bunker_allocation,
            bot_population,
            bot_names,
            bot_kits,
            bot_resupply_catalog,
            bot_resupply_approach_policy,
            sabotage_structures,
            human_static_resupply,
            map_border,
            vehicle_routes,
        } = self;
        std::iter::once(spawn_catalog).chain(
            [
                objective_catalog,
                active_abilities,
                collision_world,
                collision_coverage,
                collision_filter_rows,
                navmesh_world,
                movement_profile,
                bot_body_profile,
                ground_vehicles,
                character_damage_rules,
                underbarrel_launchers,
                guided_launchers,
                acquisition_gameplay,
                domination_round,
                domination_gameplay,
                escalation_config,
                interdiction_config,
                interdiction_ground,
                bunker_placement,
                bunker_structure,
                bunker_allocation,
                bot_population,
                bot_names,
                bot_kits,
                bot_resupply_catalog,
                bot_resupply_approach_policy,
                sabotage_structures,
                human_static_resupply,
                map_border,
                vehicle_routes,
            ]
            .into_iter()
            .flatten(),
        )
    }
}
/// One profile's bot inputs. A population is map-bound, so startup validates
/// it against this profile's own world before the worker advertises it.
#[derive(Clone)]
struct ProfileBots {
    population: bot_registry::BotPopulation,
    total: Option<usize>,
    names: Option<bot_names::Catalog>,
    kits: Option<Arc<bot_kits::Catalog>>,
    resupply: Option<bot_resupply_catalog::Catalog>,
    approach: Option<bot_resupply_approach_policy::Policy>,
    validated: bool,
}
impl ProfileBots {
    fn load(source: &Source) -> io::Result<Option<Self>> {
        let Some(path) = &source.bot_population else {
            if source.bot_fill_total.is_some()
                || source.bot_names.is_some()
                || source.bot_kits.is_some()
                || source.bot_resupply_catalog.is_some()
                || source.bot_resupply_approach_policy.is_some()
            {
                return Err(profile_error(
                    &source.profile_id,
                    &"match_profile_bot_settings_require_population",
                ));
            }
            return Ok(None);
        };
        let named = |code: &dyn std::fmt::Display| profile_error(&source.profile_id, code);
        if source.bot_resupply_approach_policy.is_some() && source.bot_resupply_catalog.is_none() {
            return Err(named(&"bot_resupply_approach_requires_provider_catalog"));
        }
        let population = bot_registry::BotPopulation::load(path).map_err(|e| named(&e))?;
        // Regional walking binds a coverage-qualified navmesh and live
        // Acquisition structure state that profile rows cannot supply.
        if population.regional_collision.is_some() || population.regional_team.is_some() {
            return Err(named(&"match_profile_bot_regional_collision_unsupported"));
        }
        Ok(Some(Self {
            population,
            total: source.bot_fill_total,
            names: source
                .bot_names
                .as_ref()
                .map(|path| bot_names::Catalog::load(path))
                .transpose()
                .map_err(|e| named(&e))?,
            kits: source
                .bot_kits
                .as_ref()
                .map(|path| bot_kits::Catalog::load(path).map(Arc::new))
                .transpose()
                .map_err(|e| named(&e))?,
            resupply: source
                .bot_resupply_catalog
                .as_ref()
                .map(bot_resupply_catalog::Catalog::load)
                .transpose()
                .map_err(|e| named(&e))?,
            approach: source
                .bot_resupply_approach_policy
                .as_ref()
                .map(bot_resupply_approach_policy::Policy::load)
                .transpose()
                .map_err(|e| named(&e))?,
            validated: false,
        }))
    }
}
fn profile_error(profile_id: &str, code: &dyn std::fmt::Display) -> io::Error {
    io::Error::other(format!("match profile {profile_id}: {code}"))
}
/// Worker-wide inputs that bot validation shares with the served engine.
pub struct BotValidationInputs<'a> {
    pub items: &'a Arc<item_catalog::ItemCatalog>,
    pub wire_profiles: &'a wire_profile::WireProfileCatalog,
    pub names: &'a bot_names::Catalog,
    pub fall_damage_rules: Option<&'a fall_damage::Rules>,
}
/// A profile whose bot configuration does not fit its own world.
#[derive(Debug)]
pub struct BotValidationError {
    pub profile_id: String,
    pub code: &'static str,
}
impl std::fmt::Display for BotValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "match profile {}: {}", self.profile_id, self.code)
    }
}
impl std::error::Error for BotValidationError {}
#[derive(Clone)]
struct Loaded {
    summary: Summary,
    spawns: spawn_catalog::SpawnCatalog,
    objectives: Option<objective_catalog::ObjectiveCatalog>,
    active_abilities: Option<Arc<active_ability_engine::Setup>>,
    collision: Option<collision::CollisionWorld>,
    navmesh: Option<Arc<navmesh::NavMesh>>,
    vehicles: Option<ground_vehicles::Catalog>,
    damage: Option<character_damage_rules::Rules>,
    acquisition: Option<Arc<acquisition_gameplay_engine::Setup>>,
    domination_round: Option<acquisition_round::Round>,
    domination: Option<domination_gameplay_provider::World>,
    escalation: Option<Arc<escalation_config::Config>>,
    interdiction: Option<Arc<interdiction_config::Config>>,
    interdiction_ground: Option<Arc<interdiction_ground::Setup>>,
    bunkers: Option<structures::BunkerWorld>,
    hospital_turret_source: Option<Arc<[u8]>>,
    hospital_rocket_source: Option<Arc<[u8]>>,
    hospital_rockets: Option<Arc<crate::hospital_rockets::Catalog>>,
    infantry_rocket_source: Option<Arc<[u8]>>,
    guided_launcher_source: Option<Arc<[u8]>>,
    infantry_rockets: Option<Arc<crate::infantry_rockets::Catalog>>,
    guided_launchers: Option<Arc<crate::guided_launchers::Catalog>>,
    gas_grenade_source: Option<Arc<[u8]>>,
    flash_grenade_source: Option<Arc<[u8]>>,
    smoke_grenades: Option<Arc<crate::smoke_grenades::Catalog>>,
    gas_grenades: Option<Arc<crate::gas_grenades::Catalog>>,
    flash_grenades: Option<Arc<crate::flash_grenades::Catalog>>,
    underbarrel_launcher_source: Option<Arc<[u8]>>,
    underbarrel_launchers: Option<Arc<crate::underbarrel_launchers::Catalog>>,
    ground_turret_source: Option<Arc<[u8]>>,
    acquisition_apc_turret_source: Option<Arc<[u8]>>,
    truck_turret_source: Option<Arc<[u8]>>,
    bots: Option<ProfileBots>,
    sabotage_structures: Option<Arc<sabotage_structures::Assets>>,
    /// Sabotage, Escalation or Interdiction static supply points; the gameplay
    /// providers own the others.
    profile_static_resupply: Option<Arc<crate::human_static_resupply::Catalog>>,
    map_border: Option<Arc<crate::map_border::Borders>>,
    vehicle_routes: Option<Arc<crate::vehicle_routes::Routes>>,
}
impl Loaded {
    /// The original engine image this profile's supply points must name: its
    /// objective catalog's, or the `native_image` its Interdiction posts name.
    /// An Escalation configuration names no engine, only its level, so there
    /// the supply catalog must be of that level (which pins its engine).
    fn supply_engine_sha256<'a>(
        &'a self,
        supply: &'a crate::human_static_resupply::Catalog,
    ) -> Result<&'a str, &'static str> {
        if let Some(config) = &self.escalation {
            return config
                .source
                .get("level_archive")
                .zip(config.source.get("level_clv"))
                .and_then(|(archive, clv)| supply.engine_of_level(archive, clv))
                .ok_or("static_resupply_profile_source_mismatch");
        }
        if let Some(config) = &self.interdiction {
            return config
                .source
                .get("native_image")
                .map(String::as_str)
                .ok_or("interdiction_static_resupply_requires_native_image");
        }
        self.objectives
            .as_ref()
            .map(|catalog| catalog.source().source_image_sha256.as_str())
            .ok_or("sabotage_static_resupply_requires_objective_catalog")
    }
}
pub struct Registry {
    profiles: BTreeMap<String, Loaded>,
    default_bot_fill_total: Option<usize>,
    /// The worker's `--smoke-grenade-rules`, bound to every profile.
    smoke_grenade_rules: Option<Arc<[u8]>>,
    /// Sabotage launcher and frag doses against each profile's static world.
    static_world: BTreeMap<String, static_world::Weapons>,
}
impl Registry {
    pub fn validate_dynamic_bodies(
        &self,
        catalog: &crate::dynamic_collision::Catalog,
        bindings: &crate::dynamic_collision_runtime::RuntimeBindings,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values() {
            bindings.validate_for(catalog, profile.vehicles.as_ref())?;
            if let Some(vehicles) = profile.vehicles.as_ref() {
                if let Some(setup) = &profile.acquisition {
                    bindings.validate_ground_hulks(vehicles, &setup.ground_capabilities)?;
                }
                if let Some(world) = &profile.domination {
                    bindings.validate_ground_hulks(vehicles, &world.state.ground_capabilities)?;
                }
                if let Some(setup) = &profile.interdiction_ground {
                    setup.validate_bodies(catalog, bindings, vehicles)?;
                }
            }
            if let Some(world) = &profile.domination
                && world.has_frag_ground_areas()
            {
                world.validate_frag_ground_dynamic(
                    catalog,
                    bindings,
                    profile
                        .vehicles
                        .as_ref()
                        .ok_or("domination_frag_ground_requires_vehicles")?,
                )?;
            }
            if let Some(rules) = profile
                .domination
                .as_ref()
                .and_then(|world| world.state.hospital_rocket_ground.as_ref())
            {
                rules.validate_dynamic_parts(
                    catalog,
                    bindings,
                    profile
                        .vehicles
                        .as_ref()
                        .ok_or("hospital_rocket_ground_requires_vehicles")?,
                )?;
            }
            if let Some(contacts) = profile
                .domination
                .as_ref()
                .and_then(|world| world.state.projectile_contacts.as_ref())
            {
                contacts.validate_dynamic(catalog)?;
            }
            if let Some(setup) = &profile.acquisition {
                if let Some(contacts) = &setup.projectile_contacts {
                    contacts.validate_dynamic(catalog)?;
                }
                setup.validate_ground_hulk_templates(catalog)?;
                if setup.has_frag_ground_areas() {
                    setup.validate_frag_ground_dynamic(
                        catalog,
                        bindings,
                        profile
                            .vehicles
                            .as_ref()
                            .ok_or("acquisition_frag_ground_requires_vehicles")?,
                    )?;
                }
            }
        }
        Ok(())
    }
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        absolute(path)?;
        let directory = path
            .parent()
            .ok_or_else(|| io::Error::other("match_profiles_manifest_directory_missing"))?;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_MANIFEST + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MANIFEST {
            return Err(io::Error::other("match_profiles_manifest_too_large"));
        }
        let manifest: Manifest = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if manifest.format != "mag_match_profiles_v1"
            || manifest.profiles.is_empty()
            || manifest.profiles.len() > 64
        {
            return Err(io::Error::other("invalid_match_profiles_manifest"));
        }
        let mut profiles = BTreeMap::new();
        let mut collision_cache: BTreeMap<PathBuf, collision::CollisionWorld> = BTreeMap::new();
        // Profiles that name the same mesh file for the same world, movement
        // profile and body share one loaded mesh (two sides of a map do).
        let mut navmesh_cache: Vec<(NavmeshKey, Arc<navmesh::NavMesh>)> = Vec::new();
        for mut source in manifest.profiles {
            if !identifier(&source.profile_id, 1) || profiles.contains_key(&source.profile_id) {
                return Err(io::Error::other("invalid_or_duplicate_match_profile_id"));
            }
            let profile_id = source.profile_id.clone();
            for path in source.paths_mut() {
                crate::resources::resolve_manifest_path(directory, path)?;
                if !path.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!(
                            "match profile {profile_id}: no such file: {}",
                            path.display()
                        ),
                    ));
                }
            }
            let bots = ProfileBots::load(&source)?;
            let mut spawns = spawn_catalog::SpawnCatalog::load(&source.spawn_catalog)?;
            if source.acquisition_gameplay.is_some() && source.domination_gameplay.is_some() {
                return Err(io::Error::other("conflicting_match_gameplay_configuration"));
            }
            let policy = spawns.match_profile();
            let teams = policy.team_count;
            // Escalation (internal game type 4) is the one three-team mode, and
            // it always has three teams; the existing modes keep two.
            let three_faction = policy.game_type == ESCALATION_GAME_TYPE;
            if !(matches!(
                policy.game_type,
                0..=2 | crate::teams::INTERDICTION_GAME_TYPE
            ) && teams == TeamCount::TWO
                || three_faction && teams == TeamCount::THREE)
                || !policy.auto_assign_teams
                || (policy.has_bunkers && !matches!(policy.game_type, 1 | 2))
                || (policy.game_type == 2 && spawns.map_pool().squads.len() != 32)
                || (!three_faction && policy.attacking_faction == policy.defending_faction)
                || spawns.map_pool().owner_faction != Some(policy.owner_faction)
            {
                return Err(io::Error::other("unsupported_match_profile_policy"));
            }
            let is_interdiction = policy.game_type == crate::teams::INTERDICTION_GAME_TYPE;
            if is_interdiction != source.interdiction_config.is_some() {
                return Err(io::Error::other(
                    "interdiction_configuration_required_for_mode",
                ));
            }
            if is_interdiction
                && (source.objective_catalog.is_some()
                    || source.escalation_config.is_some()
                    || source.acquisition_gameplay.is_some()
                    || source.domination_gameplay.is_some()
                    || source.domination_round.is_some()
                    || source.sabotage_structures.is_some()
                    || (source.active_abilities.is_some() && !source.active_abilities_disabled))
            {
                return Err(io::Error::other("interdiction_profile_unsupported_input"));
            }
            if source.interdiction_ground.is_some()
                != (is_interdiction && source.ground_vehicles.is_some())
            {
                return Err(io::Error::other(
                    "interdiction_ground_requires_interdiction_ground_vehicles",
                ));
            }
            let interdiction = source
                .interdiction_config
                .as_ref()
                .map(|path| {
                    let config = interdiction_config::Config::load(path)?;
                    config
                        .validate_match(spawns.map_name(), &policy)
                        .map_err(io::Error::other)?;
                    Ok::<_, io::Error>(Arc::new(config))
                })
                .transpose()?;
            if three_faction
                && (source.objective_catalog.is_some()
                    || source.acquisition_gameplay.is_some()
                    || source.domination_round.is_some()
                    || source.domination_gameplay.is_some()
                    || source.ground_vehicles.is_some()
                    || source.sabotage_structures.is_some()
                    || (source.active_abilities.is_some() && !source.active_abilities_disabled))
            {
                // Escalation brings its own objectives (escalation_config) and
                // grants no leadership abilities; the two-team modules these
                // inputs load refuse a third team.
                return Err(io::Error::other("three_faction_profile_unsupported_input"));
            }
            if !three_faction && source.escalation_config.is_some() {
                return Err(io::Error::other(
                    "escalation_config_requires_three_faction_profile",
                ));
            }
            // The file must name this profile's map and starting points.
            let escalation = source
                .escalation_config
                .as_ref()
                .map(|path| {
                    let config = escalation_config::Config::load(path)?;
                    config
                        .validate_match(spawns.map_name(), &policy)
                        .and_then(|()| config.validate_spawns(&spawns))
                        .map_err(io::Error::other)?;
                    Ok::<_, io::Error>(Arc::new(config))
                })
                .transpose()?;
            if policy.game_type == 1 && policy.has_bunkers && source.acquisition_gameplay.is_none()
            {
                // Field hospitals follow their Structural objectives' forward spawns.
                return Err(io::Error::other("acquisition_hospitals_require_gameplay"));
            }
            let bunkers = match (
                policy.has_bunkers,
                source.bunker_placement.as_ref(),
                source.bunker_structure.as_ref(),
                source.bunker_allocation.as_ref(),
            ) {
                (true, Some(placement), Some(structure), Some(allocation)) => {
                    Some(structures::BunkerWorld::load_hospitals(
                        placement, structure, allocation, &spawns,
                    )?)
                }
                (false, None, None, None) => None,
                (true, ..) => return Err(io::Error::other("incomplete_match_profile_bunkers")),
                (false, ..) => return Err(io::Error::other("unexpected_match_profile_bunkers")),
            };
            // Every advertised seat must have an authored squad binding on every team.
            let capacities = PerTeam::from_fn(teams, |team| {
                (spawns
                    .map_pool()
                    .squads
                    .iter()
                    .filter(|s| s.team == team)
                    .count()
                    * policy.squad_capacity)
                    .min(policy.team_capacity)
            });
            if capacities != PerTeam::filled(teams, policy.team_capacity)
                || policy.team_capacity * teams.len() > world_capacity::MAX_WORLD_CHARACTERS
            {
                return Err(io::Error::other("match_profile_capacity_mismatch"));
            }
            let mut objectives = source
                .objective_catalog
                .as_ref()
                .map(objective_catalog::ObjectiveCatalog::load)
                .transpose()?;
            spawns
                .validate_objectives(objectives.as_ref())
                .map_err(io::Error::other)?;
            if let Some(catalog) = &objectives {
                catalog
                    .validate_match(spawns.map_name(), policy)
                    .map_err(io::Error::other)?;
                for squad in &spawns.map_pool().squads {
                    catalog
                        .initial_assignment(squad.index)
                        .map_err(io::Error::other)?;
                }
            }
            if policy.has_objectives && objectives.is_none() {
                return Err(io::Error::other("retail_objective_catalog_required"));
            }
            let domination_round = source
                .domination_round
                .map(domination_match_flow::Setup::load)
                .transpose()?
                .map(|setup| {
                    setup
                        .round_for(&spawns, objectives.as_ref())
                        .map_err(io::Error::other)
                })
                .transpose()?;
            if source.movement_profile.is_some() && source.navmesh_world.is_none() {
                return Err(io::Error::other(
                    "match_profile_movement_profile_requires_navmesh",
                ));
            }
            if source.bot_body_profile.is_some() && source.navmesh_world.is_none() {
                return Err(io::Error::other(
                    "match_profile_bot_body_profile_requires_navmesh",
                ));
            }
            let rules = source
                .movement_profile
                .as_ref()
                .map(navmesh::MovementProfile::load)
                .transpose()?;
            let body = source
                .bot_body_profile
                .as_ref()
                .map(navmesh::BodyShape::load_profile)
                .transpose()?
                .unwrap_or_default();
            // A mesh records the SHA-256 of the collision file it was baked
            // from, so read it first: the world is then read against that
            // digest (`CollisionWorld::load_expecting`). A mesh file another
            // profile already loaded records the same digest.
            let mut pending_mesh = None;
            let expected_world = match (&source.navmesh_world, &source.collision_world) {
                (Some(path), Some(_)) => Some(
                    match navmesh_cache.iter().find(|(key, _)| key.path == *path) {
                        Some((_, mesh)) => mesh.artifact().world_sha256.clone(),
                        None => {
                            let artifact = navmesh::VerifiedArtifact::read(path)?;
                            let world = artifact.artifact().world_sha256.clone();
                            pending_mesh = Some(artifact);
                            world
                        }
                    },
                ),
                _ => None,
            };
            let collision = source
                .collision_world
                .as_ref()
                .map(|p| {
                    if let Some(world) = collision_cache.get(p) {
                        return Ok(world.clone());
                    }
                    let limits = collision::CollisionLimits::default();
                    let world = match &expected_world {
                        Some(expected) => {
                            collision::CollisionWorld::load_expecting(p, limits, expected)
                        }
                        None => collision::CollisionWorld::load(p, limits),
                    }
                    .map_err(io::Error::other)?;
                    collision_cache.insert(p.clone(), world.clone());
                    Ok::<_, io::Error>(world)
                })
                .transpose()?;
            if is_interdiction
                && collision
                    .as_ref()
                    .is_none_or(|world| world.stats().triangles == 0)
            {
                return Err(io::Error::other("interdiction_requires_collision_world"));
            }
            // A world another profile loaded was checked against its own mesh.
            if let (Some(world), Some(expected)) = (&collision, &expected_world)
                && world.source_sha256() != expected
            {
                return Err(io::Error::other(format!(
                    "match_profile_navmesh_world_mismatch: {} records collision sha256 \
                     {expected}; {} has sha256 {}",
                    source
                        .navmesh_world
                        .as_deref()
                        .unwrap_or(Path::new(""))
                        .display(),
                    source
                        .collision_world
                        .as_deref()
                        .unwrap_or(Path::new(""))
                        .display(),
                    world.source_sha256()
                )));
            }
            if collision
                .as_ref()
                .is_some_and(|w| w.metadata().map_name != spawns.map_name())
            {
                return Err(io::Error::other("match_profile_collision_map_mismatch"));
            }
            // The sidecar binds to the world's exact hash; the cached world stays unchanged.
            let collision = match (source.collision_coverage.as_ref(), collision) {
                (Some(_), None) => {
                    return Err(io::Error::other(
                        "match_profile_collision_coverage_requires_collision",
                    ));
                }
                (Some(path), Some(world)) => Some(
                    world
                        .with_coverage_sidecar(crate::collision_coverage::CoverageSidecar::load(
                            path,
                        )?)
                        .map_err(io::Error::other)?,
                ),
                (None, world) => world,
            };
            let collision = match (source.collision_filter_rows.as_ref(), collision) {
                (Some(_), None) => {
                    return Err(io::Error::other(
                        "match_profile_collision_filter_rows_require_collision",
                    ));
                }
                (Some(path), Some(world)) => Some(
                    world
                        .with_filter_rows(Some(collision::CollisionWorld::load_filter_rows(path)?)),
                ),
                (None, world) => world,
            };
            let navmesh = source
                .navmesh_world
                .as_ref()
                .map(|path| {
                    let world = collision.as_ref().ok_or_else(|| {
                        io::Error::other("match_profile_navmesh_requires_collision")
                    })?;
                    let key = NavmeshKey {
                        path: path.clone(),
                        world_sha256: world.source_sha256().to_string(),
                        map_name: spawns.map_name().to_string(),
                        movement_profile_sha256: rules
                            .as_ref()
                            .map(|r| r.source_sha256().to_string()),
                        body,
                    };
                    let mesh = match navmesh_cache.iter().find(|(k, _)| *k == key) {
                        Some((_, mesh)) => Arc::clone(mesh),
                        None => {
                            let artifact = match pending_mesh.take() {
                                Some(artifact) => artifact,
                                None => navmesh::VerifiedArtifact::read(path)?,
                            };
                            let mesh = Arc::new(
                                navmesh::NavMesh::load_verified(
                                    artifact,
                                    &key.world_sha256,
                                    &key.map_name,
                                    rules.as_ref(),
                                    body,
                                )
                                .map_err(io::Error::other)?,
                            );
                            navmesh_cache.push((key, Arc::clone(&mesh)));
                            mesh
                        }
                    };
                    mesh.validate_coverage(world).map_err(io::Error::other)?;
                    Ok::<_, io::Error>(mesh)
                })
                .transpose()?;
            // Bots move against the same collision layers the mesh was baked from.
            let collision = match (collision, &navmesh) {
                (Some(world), Some(mesh)) => Some(
                    world.with_character_movement_layers(mesh.artifact().character_movement_layers),
                ),
                (world, _) => world,
            };
            let vehicles = source
                .ground_vehicles
                .as_ref()
                .map(|p| ground_vehicles::Catalog::load(p, &spawns))
                .transpose()?;
            let interdiction_ground = source
                .interdiction_ground
                .as_ref()
                .zip(vehicles.as_ref())
                .map(|(path, grounds)| {
                    let world = collision.as_ref().ok_or_else(|| {
                        io::Error::other("interdiction_ground_requires_static_world")
                    })?;
                    interdiction_ground::Setup::load(path, &spawns, grounds, world).map(Arc::new)
                })
                .transpose()?;
            let mut truck_turret_source = None;
            let (
                acquisition,
                acquisition_hospital_turrets,
                acquisition_hospital_rockets,
                acquisition_ground_turrets,
                acquisition_apc_turret_source,
                acquisition_rocket_source,
                acquisition_guided_source,
                acquisition_gas_source,
                acquisition_flash_source,
                acquisition_underbarrel_source,
            ) = if let Some(path) = &source.acquisition_gameplay {
                let world = collision.as_ref().ok_or_else(|| {
                    io::Error::other("acquisition_gameplay_requires_collision_world")
                })?;
                if world.stats().triangles == 0 {
                    return Err(io::Error::other(
                        "acquisition_gameplay_requires_nonempty_collision_world",
                    ));
                }
                let catalog = objectives
                    .as_ref()
                    .ok_or_else(|| io::Error::other("acquisition_gameplay_requires_objectives"))?;
                let ground = vehicles.as_ref().ok_or_else(|| {
                    io::Error::other("acquisition_gameplay_requires_ground_vehicles")
                })?;
                let runtime = acquisition_ground_runtime::Runtime::from_catalog(ground)
                    .map_err(io::Error::other)?;
                let config = acquisition_gameplay_config::Configuration::load(path)?;
                let setup =
                    config.build_with_bunkers(&spawns, catalog, &runtime, bunkers.as_ref())?;
                setup
                    .validate_projectile_contact_static(Some(world))
                    .map_err(io::Error::other)?;
                if let Some(hospitals) = &bunkers {
                    setup
                        .structural
                        .as_ref()
                        .ok_or_else(|| {
                            io::Error::other("acquisition_hospitals_require_structural_objectives")
                        })?
                        .validate_hospitals(hospitals)
                        .map_err(io::Error::other)?;
                }
                setup
                    .validate_ground_drivers(ground)
                    .map_err(io::Error::other)?;
                if let Some(policy) = &setup.ground_damage {
                    for creation in ground.creations() {
                        policy
                            .validate_vehicle(creation)
                            .map_err(io::Error::other)?;
                    }
                }
                let hospital_turrets = config.hospital_turret_source()?;
                if hospital_turrets.is_some() && bunkers.is_none() {
                    return Err(io::Error::other(
                        "acquisition_hospital_turrets_require_hospitals",
                    ));
                }
                let hospital_rockets = config.hospital_rocket_source()?;
                if hospital_rockets.is_some() && !setup.has_projectile_contacts() {
                    return Err(io::Error::other(
                        "acquisition_hospital_rockets_require_contacts",
                    ));
                }
                truck_turret_source = config.truck_turret_source()?.map(Arc::from);
                (
                    Some(Arc::new(setup)),
                    hospital_turrets.map(Arc::from),
                    hospital_rockets.map(Arc::from),
                    config.ground_turret_source()?.map(Arc::from),
                    config.apc_turret_source()?.map(Arc::from),
                    config.infantry_rocket_source()?.map(Arc::from),
                    config.guided_launcher_source()?.map(Arc::from),
                    config.gas_grenade_source()?.map(Arc::from),
                    config.flash_grenade_source()?.map(Arc::from),
                    config.underbarrel_launcher_source()?.map(Arc::from),
                )
            } else {
                if objectives.as_ref().is_some_and(|catalog| {
                    catalog.is_source_gameplay()
                        && !(policy.game_type == 2 && source.domination_gameplay.is_some())
                }) {
                    return Err(io::Error::other(if policy.game_type == 2 {
                        "domination_gameplay_configuration_required"
                    } else {
                        "acquisition_gameplay_configuration_required"
                    }));
                }
                (None, None, None, None, None, None, None, None, None, None)
            };
            let damage = source
                .character_damage_rules
                .as_ref()
                .map(character_damage_rules::Rules::load)
                .transpose()?;
            if acquisition.is_some() && damage.is_none() {
                return Err(io::Error::other(
                    "acquisition_gameplay_requires_character_damage_rules",
                ));
            }
            // Whoever is aboard a destroyed APC is hurt by them.
            if interdiction_ground.is_some() && damage.is_none() {
                return Err(io::Error::other(
                    "interdiction_ground_requires_character_damage_rules",
                ));
            }
            if let Some(rules) = &damage {
                rules
                    .validate_match(20231, &spawns)
                    .map_err(io::Error::other)?;
            }
            let (
                domination,
                hospital_turret_source,
                ground_turret_source,
                hospital_rocket_source,
                infantry_rocket_source,
                guided_launcher_source,
                gas_grenade_source,
                flash_grenade_source,
                underbarrel_launcher_source,
            ) = if let Some(path) = &source.domination_gameplay {
                if policy.game_type != 2
                    || domination_round.is_none()
                    || vehicles.is_none()
                    || damage.is_none()
                    || collision
                        .as_ref()
                        .is_none_or(|world| world.stats().triangles == 0)
                {
                    return Err(io::Error::other(
                        "domination_gameplay_requires_source_world_resources",
                    ));
                }
                let config = domination_gameplay_config::Configuration::load(path)?;
                let catalog = objectives
                    .as_mut()
                    .ok_or_else(|| io::Error::other("domination_gameplay_requires_objectives"))?;
                config.mark_permanent_completions(catalog)?;
                let objectives = Arc::new(catalog.clone());
                let bunkers = bunkers
                    .as_ref()
                    .ok_or_else(|| io::Error::other("domination_gameplay_requires_hospitals"))?;
                let source = config.hospital_turret_source()?.map(Arc::from);
                let rocket_source = config.hospital_rocket_source()?.map(Arc::from);
                let ground_turret_source = config.ground_turret_source()?.map(Arc::from);
                truck_turret_source = config.truck_turret_source()?.map(Arc::from);
                let world = config.build_for(
                    objectives,
                    &mut spawns,
                    bunkers,
                    vehicles.as_ref().unwrap(),
                )?;
                if let Some(contacts) = &world.state.projectile_contacts {
                    contacts
                        .validate_static(collision.as_ref().ok_or_else(|| {
                            io::Error::other("hospital_rockets_require_static_world")
                        })?)
                        .map_err(io::Error::other)?;
                }
                (
                    Some(world),
                    source,
                    ground_turret_source,
                    rocket_source,
                    config.infantry_rocket_source()?.map(Arc::from),
                    config.guided_launcher_source()?.map(Arc::from),
                    config.gas_grenade_source()?.map(Arc::from),
                    config.flash_grenade_source()?.map(Arc::from),
                    config.underbarrel_launcher_source()?.map(Arc::from),
                )
            } else {
                (
                    None,
                    acquisition_hospital_turrets,
                    acquisition_ground_turrets,
                    acquisition_hospital_rockets,
                    acquisition_rocket_source,
                    acquisition_guided_source,
                    acquisition_gas_source,
                    acquisition_flash_source,
                    acquisition_underbarrel_source,
                )
            };
            let (guided_launcher_source, underbarrel_launcher_source) =
                if source.guided_launchers.is_some() || source.underbarrel_launchers.is_some() {
                    if !teams::static_world_weapons(policy.game_type) {
                        return Err(profile_error(
                            &profile_id,
                            &"launchers_require_gameplay_config",
                        ));
                    }
                    (
                        static_world::launcher_source(source.guided_launchers.as_deref())?,
                        static_world::launcher_source(source.underbarrel_launchers.as_deref())?,
                    )
                } else {
                    (guided_launcher_source, underbarrel_launcher_source)
                };
            if source.active_abilities_disabled && source.active_abilities.is_some() {
                return Err(profile_error(
                    &source.profile_id,
                    &"active_abilities_disabled_conflicts_with_manifest",
                ));
            }
            let ability_manifest = if source.active_abilities_disabled {
                None
            } else {
                active_ability_config::manifest_path(
                    source.active_abilities,
                    source
                        .acquisition_gameplay
                        .as_deref()
                        .or(source.domination_gameplay.as_deref()),
                    spawns.map_name(),
                )?
            };
            let active_abilities = ability_manifest
                .as_ref()
                .map(|path| {
                    if acquisition.is_none() && domination.is_none() {
                        return Err(io::Error::other(
                            "active_abilities_require_gameplay_provider",
                        ));
                    }
                    let world = collision.as_ref().ok_or_else(|| {
                        io::Error::other("active_abilities_require_collision_world")
                    })?;
                    let catalog = objectives.as_ref().ok_or_else(|| {
                        io::Error::other("active_abilities_require_objective_catalog")
                    })?;
                    let objective_path = source.objective_catalog.as_ref().ok_or_else(|| {
                        io::Error::other("active_abilities_require_objective_catalog")
                    })?;
                    active_ability_config::load_for_catalogs(
                        path,
                        &spawns,
                        world,
                        catalog,
                        objective_path,
                    )
                    .map(Arc::new)
                })
                .transpose()?;
            let sabotage_structures = source
                .sabotage_structures
                .as_ref()
                .map(|path| {
                    let catalog = objectives.as_ref().ok_or_else(|| {
                        io::Error::other("sabotage_structures_require_objective_catalog")
                    })?;
                    if policy.game_type != 0 || collision.is_none() {
                        return Err(io::Error::other(
                            "sabotage_structures_require_sabotage_world",
                        ));
                    }
                    sabotage_structures::Assets::load(path, spawns.map_name(), catalog)
                        .map(Arc::new)
                        .map_err(io::Error::other)
                })
                .transpose()?;
            let profile_static_resupply = source
                .human_static_resupply
                .as_ref()
                .map(|path| {
                    if policy.game_type != 0 && !is_interdiction && !three_faction
                        || acquisition.is_some()
                        || domination.is_some()
                    {
                        return Err(io::Error::other("profile_static_resupply_unsupported_mode"));
                    }
                    crate::human_static_resupply::Catalog::load(path).map(Arc::new)
                })
                .transpose()?;
            let map_border = source
                .map_border
                .as_ref()
                .map(|path| {
                    let borders = crate::map_border::Borders::load(path)?;
                    borders.bind(&spawns).map_err(io::Error::other)?;
                    Ok::<_, io::Error>(Arc::new(borders))
                })
                .transpose()?;
            let vehicle_routes = source
                .vehicle_routes
                .as_ref()
                .map(|path| {
                    let named = |error: &dyn std::fmt::Display| {
                        let error = format!("{}: {error}", path.display());
                        profile_error(&source.profile_id, &error)
                    };
                    let grounds = vehicles
                        .as_ref()
                        .ok_or_else(|| named(&"vehicle_routes_require_ground_vehicles"))?;
                    let routes =
                        crate::vehicle_routes::Routes::load(path).map_err(|e| named(&e))?;
                    routes
                        .bind(spawns.map_name(), grounds)
                        .map_err(|e| named(&e))?;
                    let objective = |index: u16| {
                        let mut bound = objectives.iter().flat_map(|c| c.bound_objects());
                        bound.any(|(_, object)| object == index)
                            || interdiction
                                .as_ref()
                                .is_some_and(|config| config.capture_at(index).is_some())
                    };
                    let arrival = |token: u32| {
                        acquisition.as_ref().is_some_and(|setup| {
                            let mut chains = setup.controller.chains().iter();
                            chains.any(|chain| chain.arrival_token == token)
                        })
                    };
                    routes
                        .check_objectives(objective, arrival)
                        .map_err(|e| named(&e))?;
                    Ok::<_, io::Error>(Arc::new(routes))
                })
                .transpose()?;
            let (attacking_faction, defending_faction, factions, owner_faction) =
                Sides::from_policy(&policy).fields();
            let large = world_capacity::is_large_for(policy.team_capacity, teams);
            let summary = Summary {
                profile_id: source.profile_id.clone(),
                game_type: policy.game_type,
                attacking_faction,
                defending_faction,
                factions,
                owner_faction,
                maximum_players: policy.team_capacity * teams.len(),
                team_capacity: policy.team_capacity,
                squad_capacity: None,
                squad_counts: None,
                bot_fill_total: None,
                human_capacity: large
                    .then(|| world_capacity::human_capacity_for(policy.team_capacity, teams)),
                human_team_capacity: large
                    .then(|| world_capacity::human_team_capacity_for(policy.team_capacity, teams)),
            };
            profiles.insert(
                source.profile_id,
                Loaded {
                    summary,
                    spawns,
                    objectives,
                    active_abilities,
                    collision,
                    navmesh,
                    vehicles,
                    damage,
                    acquisition,
                    domination_round,
                    domination,
                    escalation,
                    interdiction,
                    interdiction_ground,
                    bunkers,
                    hospital_turret_source,
                    hospital_rocket_source,
                    hospital_rockets: None,
                    infantry_rocket_source,
                    guided_launcher_source,
                    infantry_rockets: None,
                    guided_launchers: None,
                    gas_grenade_source,
                    flash_grenade_source,
                    smoke_grenades: None,
                    gas_grenades: None,
                    flash_grenades: None,
                    underbarrel_launcher_source,
                    underbarrel_launchers: None,
                    ground_turret_source,
                    acquisition_apc_turret_source,
                    truck_turret_source,
                    bots,
                    sabotage_structures,
                    profile_static_resupply,
                    map_border,
                    vehicle_routes,
                },
            );
        }
        Ok(Self {
            profiles,
            default_bot_fill_total: None,
            smoke_grenade_rules: None,
            static_world: BTreeMap::new(),
        })
    }

    /// Apply the worker's `--bot-fill-total` to every profile that has a bot
    /// population but no explicit `bot_fill_total` of its own.
    pub fn set_default_bot_fill_total(&mut self, total: usize) -> Result<(), &'static str> {
        if total == 0 {
            return Err("invalid_bot_fill_total");
        }
        if !self.profiles.values().any(|profile| profile.bots.is_some()) {
            return Err("bot_fill_total_requires_profile_bot_population");
        }
        self.default_bot_fill_total = Some(total);
        Ok(())
    }

    /// Whether any profile describes a world above the legacy size, which
    /// only a Horizon that understands `world_capacity_v1` may accept.
    pub fn has_large_world(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.summary.human_capacity.is_some())
    }

    /// Profile ids with objectives, split by whether their catalog carries
    /// FRAGO geometry (`frago_geometry`, `no_frago_geometry`).
    pub fn frago_geometry(&self) -> (Vec<&str>, Vec<&str>) {
        let with_objectives = || {
            self.profiles.iter().filter_map(|(id, profile)| {
                profile
                    .objectives
                    .as_ref()
                    .map(|catalog| (id.as_str(), catalog.has_frago_geometry()))
            })
        };
        (
            with_objectives().filter(|p| p.1).map(|p| p.0).collect(),
            with_objectives().filter(|p| !p.1).map(|p| p.0).collect(),
        )
    }

    pub fn has_bot_fill(&self) -> bool {
        self.profiles.values().any(|profile| profile.bots.is_some())
    }

    /// Whether any row is a three-faction (Escalation) row, which only a
    /// Horizon that understands `three_faction_profiles_v1` may accept.
    pub fn has_three_faction_profiles(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.summary.factions.is_some())
    }

    /// Validate every profile's bots against that profile's own spawn catalog,
    /// collision, navmesh and global items/names by running the ordinary bot
    /// population checks on a scratch engine that holds only that world. The
    /// settled population is kept for selection, which performs no I/O.
    pub fn validate_bots(
        &mut self,
        inputs: &BotValidationInputs<'_>,
    ) -> Result<(), BotValidationError> {
        let default_total = self.default_bot_fill_total;
        for (profile_id, loaded) in &mut self.profiles {
            let Some(mut bots) = loaded.bots.take() else {
                continue;
            };
            let result = validate_profile_bots(loaded, &mut bots, default_total, inputs);
            if result.is_ok() {
                loaded.summary.bot_fill_total = bots.total;
            }
            loaded.bots = Some(bots);
            result.map_err(|code| BotValidationError {
                profile_id: profile_id.clone(),
                code,
            })?;
        }
        Ok(())
    }
    /// Use the worker's `--smoke-grenade-rules` for every profile. Each
    /// profile binds them to its own objective catalog when bound.
    pub fn set_smoke_grenade_rules(&mut self, source: Arc<[u8]>) -> Result<(), &'static str> {
        if self.smoke_grenade_rules.is_some() {
            return Err("smoke_grenade_source_conflict");
        }
        self.smoke_grenade_rules = Some(source);
        Ok(())
    }

    pub fn bind_smoke_grenades(
        &mut self,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        let Some(source) = self.smoke_grenade_rules.as_ref() else {
            return Ok(());
        };
        for profile in self.profiles.values_mut() {
            if !matches!(
                (
                    profile.summary.game_type,
                    &profile.acquisition,
                    &profile.domination
                ),
                (0, None, None) | (1, Some(_), None) | (2, None, Some(_))
            ) {
                return Err("smoke_grenade_mode_required");
            }
            let objectives = profile
                .objectives
                .as_ref()
                .ok_or("smoke_grenade_objectives_required")?;
            profile.smoke_grenades = Some(Arc::new(crate::smoke_grenades::Catalog::from_bytes(
                source,
                items,
                &objectives.source().source_image_sha256,
            )?));
        }
        Ok(())
    }

    pub fn has_smoke_grenades(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.smoke_grenades.is_some())
    }

    pub fn bind_gas_grenades(
        &mut self,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values_mut() {
            let Some(source) = profile.gas_grenade_source.as_ref() else {
                continue;
            };
            if !matches!(
                (
                    profile.summary.game_type,
                    &profile.acquisition,
                    &profile.domination
                ),
                (1, Some(_), None) | (2, None, Some(_))
            ) {
                return Err("gas_grenade_mode_required");
            }
            if profile.acquisition.as_ref().is_some_and(|setup| {
                setup.structural.is_none() || setup.filter_rows[6] & (1 << 21) == 0
            }) || profile
                .domination
                .as_ref()
                .is_some_and(|world| world.frag_blast_collision().filter_rows[6] & (1 << 21) == 0)
                || profile.damage.is_none()
            {
                return Err("gas_grenade_world_required");
            }
            let objectives = profile
                .objectives
                .as_ref()
                .ok_or("gas_grenade_objectives_required")?;
            profile.gas_grenades = Some(Arc::new(crate::gas_grenades::Catalog::from_bytes(
                source,
                items,
                &objectives.source().source_image_sha256,
            )?));
        }
        Ok(())
    }

    pub fn has_gas_grenades(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.gas_grenades.is_some())
    }

    pub fn bind_flash_grenades(
        &mut self,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values_mut() {
            let Some(source) = profile.flash_grenade_source.as_ref() else {
                continue;
            };
            if !matches!(
                (
                    profile.summary.game_type,
                    &profile.acquisition,
                    &profile.domination
                ),
                (1, Some(_), None) | (2, None, Some(_))
            ) {
                return Err("flash_grenade_mode_required");
            }
            if profile.acquisition.as_ref().is_some_and(|setup| {
                setup.structural.is_none()
                    || !setup.has_projectile_contacts()
                    || setup.filter_rows[24] != 0x0040_0601
                    || setup.filter_rows[6] & (1 << 21) == 0
            }) || profile.domination.as_ref().is_some_and(|world| {
                world.state.projectile_contacts.is_none()
                    || world.frag_blast_collision().filter_rows[24] != 0x0040_0601
                    || world.frag_blast_collision().filter_rows[6] & (1 << 21) == 0
            }) || profile.damage.is_none()
            {
                return Err("flash_grenade_world_required");
            }
            let objectives = profile
                .objectives
                .as_ref()
                .ok_or("flash_grenade_objectives_required")?;
            profile.flash_grenades = Some(Arc::new(crate::flash_grenades::Catalog::from_bytes(
                source,
                items,
                &objectives.source().source_image_sha256,
            )?));
        }
        Ok(())
    }

    pub fn has_flash_grenades(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.flash_grenades.is_some())
    }

    pub fn bind_underbarrel_launchers(
        &mut self,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values_mut() {
            let Some(source) = profile.underbarrel_launcher_source.as_ref() else {
                continue;
            };
            if teams::static_world_weapons(profile.summary.game_type) {
                static_world::validate_launcher_world(profile)?;
                profile.underbarrel_launchers =
                    Some(Arc::new(crate::underbarrel_launchers::Catalog::from_bytes(
                        source,
                        items,
                        crate::retail_build::V212.engine,
                    )?));
                continue;
            }
            crate::underbarrel_launchers::map_support(
                match (
                    profile.summary.game_type,
                    &profile.acquisition,
                    &profile.domination,
                ) {
                    (1, Some(setup), None) => {
                        acquisition_gameplay_config::validate_infantry_rocket_support(setup)
                    }
                    (2, None, Some(world)) => {
                        domination_gameplay_config::validate_infantry_rocket_support(world)
                    }
                    _ => Err("infantry_rocket_mode_required"),
                },
            )?;
            if profile.damage.is_none() || profile.collision.is_none() || profile.vehicles.is_none()
            {
                return Err("underbarrel_launcher_world_resources_required");
            }
            let objectives = profile
                .objectives
                .as_ref()
                .ok_or("underbarrel_launcher_objectives_required")?;
            profile.underbarrel_launchers =
                Some(Arc::new(crate::underbarrel_launchers::Catalog::from_bytes(
                    source,
                    items,
                    &objectives.source().source_image_sha256,
                )?));
        }
        Ok(())
    }

    pub fn has_underbarrel_launchers(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.underbarrel_launchers.is_some())
    }

    /// Fit the optional launcher to each profile's current source ELF and receivers.
    pub fn bind_infantry_rockets(
        &mut self,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values_mut() {
            let Some(source) = profile.infantry_rocket_source.as_ref() else {
                continue;
            };
            match (
                profile.summary.game_type,
                &profile.acquisition,
                &profile.domination,
            ) {
                (1, Some(setup), None) => {
                    acquisition_gameplay_config::validate_infantry_rocket_support(setup)?
                }
                (2, None, Some(world)) => {
                    domination_gameplay_config::validate_infantry_rocket_support(world)?
                }
                _ => return Err("infantry_rocket_mode_required"),
            }
            if profile.damage.is_none() || profile.collision.is_none() || profile.vehicles.is_none()
            {
                return Err("infantry_rocket_world_resources_required");
            }
            let objectives = profile
                .objectives
                .as_ref()
                .ok_or("infantry_rocket_objectives_required")?;
            let catalog = crate::infantry_rockets::Catalog::from_bytes(
                source,
                items,
                &objectives.source().source_image_sha256,
            )?;
            profile.infantry_rockets = Some(Arc::new(catalog));
        }
        Ok(())
    }

    pub fn has_infantry_rockets(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.infantry_rockets.is_some())
    }

    pub fn bind_guided_launchers(
        &mut self,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values_mut() {
            let Some(source) = profile.guided_launcher_source.as_ref() else {
                continue;
            };
            if teams::static_world_weapons(profile.summary.game_type) {
                static_world::validate_launcher_world(profile)?;
                profile.guided_launchers =
                    Some(Arc::new(crate::guided_launchers::Catalog::from_bytes(
                        source,
                        items,
                        crate::retail_build::V212.engine,
                    )?));
                continue;
            }
            match (
                profile.summary.game_type,
                &profile.acquisition,
                &profile.domination,
            ) {
                (1, Some(setup), None) => {
                    acquisition_gameplay_config::validate_infantry_rocket_support(setup)?
                }
                (2, None, Some(world)) => {
                    domination_gameplay_config::validate_infantry_rocket_support(world)?
                }
                _ => return Err("guided_launcher_mode_required"),
            }
            if profile.damage.is_none() || profile.collision.is_none() || profile.vehicles.is_none()
            {
                return Err("guided_launcher_world_resources_required");
            }
            let objectives = profile
                .objectives
                .as_ref()
                .ok_or("guided_launcher_objectives_required")?;
            let catalog = crate::guided_launchers::Catalog::from_bytes(
                source,
                items,
                &objectives.source().source_image_sha256,
            )?;
            profile.guided_launchers = Some(Arc::new(catalog));
        }
        Ok(())
    }

    pub fn has_guided_launchers(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.guided_launchers.is_some())
    }

    /// Bind source-qualified hospital weapons before advertising profile readiness.
    pub fn bind_hospital_turrets(
        &mut self,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values_mut() {
            let Some(source) = profile.hospital_turret_source.take() else {
                continue;
            };
            let bunkers = profile
                .bunkers
                .as_mut()
                .ok_or("hospital_turret_world_required")?;
            let objectives = profile
                .objectives
                .as_ref()
                .ok_or("hospital_turret_objectives_required")?;
            if let Some(rocket_source) = profile.hospital_rocket_source.take() {
                let domination_contacts = profile
                    .domination
                    .as_ref()
                    .is_some_and(|world| world.state.projectile_contacts.is_some());
                let acquisition_contacts = profile
                    .acquisition
                    .as_ref()
                    .is_some_and(|setup| setup.has_projectile_contacts());
                if !domination_contacts && !acquisition_contacts {
                    return Err("hospital_rockets_require_contacts");
                }
                profile.hospital_rockets =
                    Some(Arc::new(crate::hospital_rockets::Catalog::from_bytes(
                        &rocket_source,
                        items,
                        &source,
                        &objectives.source().source_image_sha256,
                    )?));
            }
            bunkers.hospital_turrets = crate::hospital_turrets::qualify(
                &source,
                bunkers,
                &profile.spawns,
                items,
                &objectives.source().source_image_sha256,
            )
            .map_err(|_| "invalid_match_profile_hospital_turrets")?;
        }
        Ok(())
    }

    /// Bind optional indexed Ground gunner rules before creating a match.
    pub fn bind_ground_turrets(
        &mut self,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values_mut() {
            if let Some(setup) = &profile.interdiction_ground {
                let grounds = profile
                    .vehicles
                    .as_mut()
                    .ok_or("ground_turret_catalog_required")?;
                setup
                    .bind_turrets(grounds, &profile.spawns, items)
                    .map_err(|_| "invalid_match_profile_ground_turrets")?;
                continue;
            }
            let escort_or_domination = profile.ground_turret_source.as_deref();
            let acquisition_apc = profile.acquisition_apc_turret_source.as_deref();
            let truck = profile.truck_turret_source.as_deref();
            if escort_or_domination.is_none() && acquisition_apc.is_none() && truck.is_none() {
                if let Some(grounds) = &profile.vehicles {
                    grounds.validate_acquisition_apc_turrets()?;
                    grounds.validate_truck_turrets()?;
                }
                continue;
            }
            let grounds = profile
                .vehicles
                .as_mut()
                .ok_or("ground_turret_catalog_required")?;
            let objectives = profile
                .objectives
                .as_ref()
                .ok_or("ground_turret_objectives_required")?;
            let native_elf = &objectives.source().source_image_sha256;
            if profile.acquisition.is_some() {
                crate::ground_turrets::bind_acquisition(
                    grounds,
                    &profile.spawns,
                    items,
                    native_elf,
                    escort_or_domination,
                    acquisition_apc,
                    truck,
                )
                .map_err(|_| "invalid_match_profile_ground_turrets")?;
            } else {
                crate::ground_turrets::bind_domination(
                    grounds,
                    &profile.spawns,
                    items,
                    native_elf,
                    escort_or_domination,
                    truck,
                )
                .map_err(|_| "invalid_match_profile_ground_turrets")?;
            }
        }
        Ok(())
    }

    pub fn validate_runtime(
        &self,
        items: &item_catalog::ItemCatalog,
        wire: wire_profile::WireProfile,
    ) -> Result<(), &'static str> {
        if wire.application_id() != 20231 || items.application_id() != 20231 {
            return Err("match_profiles_require_explicit_retail_application");
        }
        if self.has_acquisition_gameplay()
            || self.has_domination_gameplay()
            || self.has_interdiction_ground()
        {
            items.retail_combat()?;
        }
        for loaded in self.profiles.values() {
            if let Some(catalog) = &loaded.profile_static_resupply {
                catalog.bind(
                    &loaded.spawns,
                    loaded.collision.as_ref(),
                    loaded.supply_engine_sha256(catalog)?,
                    items,
                )?;
            }
            if let Some(world) = &loaded.domination {
                world.validate_human_static_resupply(
                    &loaded.spawns,
                    loaded.collision.as_ref(),
                    items,
                )?;
                world.validate_frag_ground(
                    items,
                    loaded.collision.as_ref(),
                    loaded.spawns.map_name(),
                )?;
                world.validate_frag_helo(
                    items,
                    loaded.collision.as_ref(),
                    loaded.spawns.map_name(),
                )?;
                world.validate_hospital_blast(
                    items,
                    loaded.collision.as_ref(),
                    loaded.spawns.map_name(),
                )?;
            }
            if let Some(setup) = &loaded.acquisition {
                setup.validate_human_static_resupply(
                    &loaded.spawns,
                    loaded.collision.as_ref(),
                    loaded
                        .objectives
                        .as_ref()
                        .ok_or("acquisition_objectives_required")?,
                    items,
                )?;
                setup.validate_frag_character_blast(items, loaded.collision.as_ref())?;
                if setup.has_frag_ground_areas() {
                    setup.validate_frag_ground(
                        items,
                        loaded.collision.as_ref(),
                        loaded
                            .vehicles
                            .as_ref()
                            .ok_or("acquisition_frag_ground_requires_vehicles")?,
                        loaded
                            .objectives
                            .as_ref()
                            .ok_or("acquisition_frag_ground_requires_objectives")?,
                    )?;
                }
            }
            if loaded
                .domination
                .as_ref()
                .is_some_and(|world| world.state.frag_character_blast)
            {
                crate::domination_gameplay_config::validate_frag_character_inputs(
                    items,
                    loaded.collision.as_ref(),
                    loaded.spawns.map_name(),
                )?;
            }
            objective_catalog::validate_configuration(
                loaded.objectives.as_ref(),
                loaded.spawns.map_name(),
                loaded.spawns.match_profile(),
                wire,
            )?;
            for faction in loaded.spawns.match_profile().factions {
                items.validate_bootstrap_faction(faction)?;
            }
        }
        Ok(())
    }
    /// Validate the map-specific static exclusion input for every enabled
    /// Acquisition world before a worker advertises the registry.
    pub fn validate_acquisition_static_partitions(
        &self,
        partitions: &[static_collision_partition::Partition],
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values() {
            let Some(setup) = &profile.acquisition else {
                continue;
            };
            let partition = partitions
                .iter()
                .find(|p| p.map_name() == profile.spawns.map_name())
                .ok_or("match_profile_acquisition_static_partition_missing")?;
            partition.require_excluded(6, &setup.filter_rows)?;
        }
        Ok(())
    }

    pub fn has_platoon_abilities(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .active_abilities
                .as_ref()
                .is_some_and(|setup| setup.has_platoon_effects())
        })
    }
    pub fn has_squad_only_abilities(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .active_abilities
                .as_ref()
                .is_some_and(|setup| !setup.has_platoon_effects())
        })
    }

    pub fn has_legacy_company_abilities(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile.spawns.match_profile().game_type == 2
                && profile
                    .active_abilities
                    .as_ref()
                    .is_some_and(|setup| !setup.has_strategic_effects())
        })
    }

    pub fn has_active_abilities(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.active_abilities.is_some())
    }

    /// Whether any profile places its Sabotage objectives' own collision.
    pub fn has_sabotage_structures(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.sabotage_structures.is_some())
    }

    pub fn has_domination_gameplay(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.domination.is_some())
    }

    pub fn has_hospital_rockets(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.hospital_rockets.is_some())
    }

    /// Some profile brings its map's team borders.
    pub fn has_map_borders(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.map_border.is_some())
    }

    pub fn has_human_static_resupply(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile.profile_static_resupply.is_some()
                || profile
                    .acquisition
                    .as_ref()
                    .is_some_and(|setup| setup.has_human_static_resupply())
                || profile
                    .domination
                    .as_ref()
                    .is_some_and(|world| world.state.human_static_resupply.is_some())
        })
    }

    /// Some Acquisition profile binds its field-hospital turrets (seat 0).
    pub fn has_acquisition_hospital_turrets(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile.acquisition.is_some()
                && profile
                    .bunkers
                    .as_ref()
                    .is_some_and(|world| !world.hospital_turrets.is_empty())
        })
    }

    pub fn has_acquisition_apc_crew(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile.vehicles.as_ref().is_some_and(|grounds| {
                grounds.has_acquisition_apc_crew()
                    && grounds.validate_acquisition_apc_turrets().is_ok()
            })
        })
    }

    pub fn has_frag_ground_areas(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .acquisition
                .as_ref()
                .is_some_and(|setup| setup.has_frag_ground_areas())
                || profile
                    .domination
                    .as_ref()
                    .is_some_and(|world| world.has_frag_ground_areas())
        })
    }

    pub fn has_frag_helo_areas(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .domination
                .as_ref()
                .is_some_and(|world| world.has_helo_frag_damage_areas())
        })
    }

    pub fn has_hospital_blast_areas(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .domination
                .as_ref()
                .is_some_and(|world| world.has_hospital_blast_areas())
        })
    }

    pub fn has_frag_character_blast(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .acquisition
                .as_ref()
                .is_some_and(|setup| setup.frag_character_blast)
                || profile
                    .domination
                    .as_ref()
                    .is_some_and(|world| world.state.frag_character_blast)
        })
    }

    pub fn has_hospital_rocket_helo(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .domination
                .as_ref()
                .is_some_and(|world| world.state.hospital_rocket_helo_areas.is_some())
        })
    }

    pub fn has_hospital_rocket_ground(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .domination
                .as_ref()
                .is_some_and(|world| world.state.hospital_rocket_ground.is_some())
        })
    }

    pub fn has_projectile_contacts(&self) -> bool {
        self.profiles.values().any(|profile| {
            profile
                .acquisition
                .as_ref()
                .is_some_and(|setup| setup.has_projectile_contacts())
                || profile
                    .domination
                    .as_ref()
                    .is_some_and(|world| world.state.projectile_contacts.is_some())
        })
    }

    /// Validate current immutable static partitions before advertising mode2.
    pub fn validate_domination_static_partitions<'a>(
        &self,
        partitions: impl IntoIterator<Item = &'a static_collision_partition::Partition>,
    ) -> Result<(), &'static str> {
        let partitions: Vec<_> = partitions.into_iter().collect();
        for profile in self.profiles.values() {
            let Some(world) = &profile.domination else {
                continue;
            };
            let partition = partitions
                .iter()
                .find(|p| p.map_name() == profile.spawns.map_name())
                .ok_or("match_profile_domination_static_partition_missing")?;
            partition.require_excluded(6, &world.state.filter_rows)?;
            partition.require_excluded(21, &world.state.filter_rows)?;
        }
        Ok(())
    }

    /// Whether any Interdiction profile has ground vehicles.
    pub fn has_interdiction_ground(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.interdiction_ground.is_some())
    }

    /// Vehicles never meet static geometry in the queries that clear a
    /// respawning vehicle's place; each Interdiction map with vehicles needs
    /// the partition that says so.
    pub fn validate_interdiction_static_partitions<'a>(
        &self,
        partitions: impl IntoIterator<Item = &'a static_collision_partition::Partition> + Clone,
    ) -> Result<(), &'static str> {
        for profile in self.profiles.values() {
            let Some(setup) = &profile.interdiction_ground else {
                continue;
            };
            partitions
                .clone()
                .into_iter()
                .find(|p| p.map_name() == profile.spawns.map_name())
                .ok_or("match_profile_interdiction_static_partition_missing")?
                .require_excluded(6, &setup.filter_rows)?;
        }
        Ok(())
    }

    pub fn has_acquisition_gameplay(&self) -> bool {
        self.profiles
            .values()
            .any(|profile| profile.acquisition.is_some())
    }

    pub(crate) fn party_summaries(&self) -> Vec<Summary> {
        self.profiles
            .values()
            .map(|loaded| {
                let mut summary = loaded.summary.clone();
                let policy = loaded.spawns.match_profile();
                let counts = PerTeam::from_fn(policy.team_count, |team| {
                    loaded
                        .spawns
                        .map_pool()
                        .squads
                        .iter()
                        .filter(|squad| squad.team == team)
                        .count()
                });
                if policy.auto_assign_teams && counts.iter().all(|count| *count > 0) {
                    summary.squad_capacity = Some(policy.squad_capacity.min(policy.team_capacity));
                    summary.squad_counts = Some(counts);
                }
                summary
            })
            .collect()
    }

    pub fn summaries(&self) -> Vec<Summary> {
        self.profiles.values().map(|p| p.summary.clone()).collect()
    }
}
fn validate_profile_bots(
    loaded: &Loaded,
    bots: &mut ProfileBots,
    default_total: Option<usize>,
    inputs: &BotValidationInputs<'_>,
) -> Result<(), &'static str> {
    if bots.validated {
        return Ok(());
    }
    let total = bots
        .total
        .or(default_total)
        .ok_or("match_profile_bot_fill_total_required")?;
    // Bot resupply is qualified for Sabotage (0), Acquisition (1), Domination
    // (2), Escalation and Interdiction; the catalog itself pins each map to its one mode.
    if bots.resupply.is_some()
        && !matches!(
            loaded.summary.game_type,
            0..=2 | crate::teams::ESCALATION_GAME_TYPE | crate::teams::INTERDICTION_GAME_TYPE
        )
    {
        return Err("bot_resupply_requires_qualified_mode");
    }
    let names = bots.names.clone().unwrap_or_else(|| inputs.names.clone());
    let resources = EngineResources::for_application(
        Arc::clone(inputs.items),
        loaded.spawns.clone(),
        loaded.bunkers.clone(),
        inputs.wire_profiles.clone(),
        20231,
    )?
    .with_bot_names(names.clone());
    let mut scratch = Engine::from_resources(io::sink(), u64::MAX, resources);
    scratch.collision_world = loaded.collision.clone();
    scratch.navmesh_world = loaded.navmesh.clone();
    scratch.fall_damage_rules = inputs.fall_damage_rules.cloned();
    let mut scratch = scratch.with_bot_population(bots.population.clone(), total)?;
    scratch.install_bot_kits(bots.kits.clone())?;
    if let Some(catalog) = bots.resupply.clone() {
        scratch.configure_bot_resupply_catalog(catalog)?;
    }
    if let Some(policy) = bots.approach.clone() {
        scratch.configure_bot_resupply_approach_policy(policy)?;
    }
    bots.population = scratch
        .bot_registry
        .config
        .take()
        .ok_or("bot_population_unavailable")?;
    bots.total = Some(total);
    bots.names = Some(names);
    bots.validated = true;
    Ok(())
}
fn absolute(path: &Path) -> io::Result<()> {
    if path.is_absolute() {
        Ok(())
    } else {
        Err(io::Error::other("match_profiles_require_absolute_paths"))
    }
}
impl<W: Write> Engine<W> {
    pub fn with_match_profiles(mut self, mut registry: Registry) -> Result<Self, &'static str> {
        if self.runtime_application_id != Some(20231)
            || self.active.is_some()
            || !self.peers.is_empty()
            || self.match_profiles.is_some()
            || self.active_abilities.is_some()
            || self.acquisition_gameplay.is_some()
            || self.domination_round.is_some()
            || self.domination_gameplay.is_some()
            || self.smoke_grenades.is_some()
        {
            return Err("match_profiles_require_idle_explicit_retail_engine");
        }
        if self.bot_registry.config.is_some()
            || self.bunker_world.is_some()
            || self.bunker_exit_policy.is_some()
            || self
                .leadership
                .as_ref()
                .is_some_and(|leadership| !leadership.supports_match_profiles())
            || self.development_dummy
        {
            return Err("match_profiles_unsupported_world_extras");
        }
        let supports_platoon = self
            .leadership
            .as_ref()
            .is_some_and(|leadership| leadership.supports_platoon_election());
        if registry.has_platoon_abilities() && !supports_platoon {
            return Err("active_abilities_require_native_platoon_leadership");
        }
        if registry.has_squad_only_abilities() && supports_platoon {
            return Err("platoon_leadership_requires_complete_active_abilities");
        }
        if registry.has_active_abilities()
            && !self
                .leadership
                .as_ref()
                .is_some_and(leadership_runtime::LeadershipRuntime::supports_match_profiles)
        {
            return Err("active_abilities_require_native_leadership");
        }
        if registry.has_legacy_company_abilities()
            && self
                .leadership
                .as_ref()
                .is_some_and(|l| l.supports_oic_election())
        {
            return Err("oic_leadership_requires_strategic_effects");
        }
        registry.validate_runtime(&self.item_catalog, self.wire_profile)?;
        registry
            .validate_bots(&BotValidationInputs {
                items: &self.item_catalog,
                wire_profiles: &self.wire_profiles,
                names: &self.bot_names,
                fall_damage_rules: self.fall_damage_rules.as_ref(),
            })
            .map_err(|error| error.code)?;
        registry.bind_hospital_turrets(&self.item_catalog)?;
        registry.bind_ground_turrets(&self.item_catalog)?;
        registry.bind_infantry_rockets(&self.item_catalog)?;
        registry.bind_static_world_weapons(&self.item_catalog);
        registry.bind_guided_launchers(&self.item_catalog)?;
        registry.bind_smoke_grenades(&self.item_catalog)?;
        registry.bind_gas_grenades(&self.item_catalog)?;
        registry.bind_flash_grenades(&self.item_catalog)?;
        registry.bind_underbarrel_launchers(&self.item_catalog)?;
        if self.dynamic_body_resources.is_none() {
            if registry.profiles.values().any(|profile| {
                profile.guided_launchers.is_some()
                    && !teams::static_world_weapons(profile.summary.game_type)
            }) {
                return Err("guided_launchers_require_dynamic_bodies");
            }
            if registry.has_flash_grenades() {
                return Err("flash_grenades_require_dynamic_bodies");
            }
            if registry.has_gas_grenades() {
                return Err("gas_grenades_require_dynamic_bodies");
            }
            if registry.has_domination_gameplay() {
                return Err("domination_profiles_require_dynamic_bodies");
            }
            if registry.has_projectile_contacts() {
                return Err("acquisition_projectile_contacts_require_dynamic_bodies");
            }
            if registry.has_interdiction_ground() {
                return Err("interdiction_ground_requires_dynamic_bodies");
            }
        }
        registry.validate_domination_static_partitions(
            self.acquisition_static_partitions
                .values()
                .map(AsRef::as_ref),
        )?;
        registry.validate_interdiction_static_partitions(
            self.acquisition_static_partitions
                .values()
                .map(AsRef::as_ref),
        )?;
        if let Some(resources) = &self.dynamic_body_resources {
            resources.validate_profiles(&registry)?;
        }
        self.match_profiles = Some(registry);
        Ok(self)
    }
    pub(crate) fn retire_match_selection(&mut self) {
        if let Some(selected) = self.selected_match.take() {
            self.retired_formations.insert(selected.formation_id);
            self.active_abilities = None;
            self.hospital_rockets = None;
            self.infantry_rockets = None;
            self.guided_launchers = None;
            self.guided_warnings = Default::default();
            self.smoke_grenades = None;
            self.gas_grenades = None;
            self.flash_grenades = None;
            self.underbarrel_launchers = None;
            self.hospital_rocket_ground = None;
            self.frag_character_blast = false;
            self.static_world_frag_blast = false;
            self.projectile_contacts = None;
            if let Some(leadership) = &mut self.leadership {
                leadership.clear_held_roles();
            }
        }
    }
    pub(crate) fn select_match_profile(
        &mut self,
        formation_id: String,
        profile_id: String,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        if self.failed {
            return Err("recorder_unavailable");
        }
        let registry = self
            .match_profiles
            .as_ref()
            .ok_or("match_profiles_disabled")?;
        if self.retired_formations.contains(&formation_id) {
            return Err("match_formation_retired");
        }
        if let Some(selected) = &self.selected_match {
            if selected.formation_id == formation_id && selected.profile_id == profile_id {
                return Ok(Vec::new());
            }
            if selected.formation_id == formation_id {
                return Err("match_formation_profile_conflict");
            }
        }
        let rollover = self.match_terminal.is_some();
        if rollover {
            self.check_cohort_rollover()?;
        } else if self.active.is_some() || !self.peers.is_empty() {
            return Err("match_profile_selection_locked");
        }
        if self.retired_formations.len() >= 4096 {
            return Err("match_formation_history_full");
        }
        let loaded = registry
            .profiles
            .get(&profile_id)
            .ok_or("unknown_match_profile")?
            .clone();
        let static_world = registry
            .static_world
            .get(&profile_id)
            .cloned()
            .unwrap_or_default();
        let character_weapons = registry.character_weapon_report(&profile_id);
        if let (Some(resources), Some(vehicles)) = (&self.dynamic_body_resources, &loaded.vehicles)
        {
            resources.validate_vehicles(vehicles)?;
        }
        if loaded
            .bots
            .as_ref()
            .is_some_and(|bots| !bots.validated || bots.total.is_none())
        {
            return Err("match_profile_bots_unvalidated");
        }
        if !self.bot_resupply_revisions_available() {
            return Err("bot_resupply_catalog_revision_exhausted");
        }
        // Allocate everything before the durable acknowledgement. A failed record
        // must leave the previously selected world, identity and outboxes intact.
        let selected = SelectedMatch {
            formation_id,
            profile_id,
            game_type: loaded.summary.game_type,
            attacking_faction: loaded.summary.attacking_faction,
            defending_faction: loaded.summary.defending_faction,
            factions: loaded.summary.factions,
            owner_faction: loaded.summary.owner_faction,
            admission_epoch: if self.party_reservations.enabled() {
                Some(
                    self.round_number
                        .checked_add(1)
                        .ok_or("round_number_exhausted")?,
                )
            } else {
                None
            },
        };
        let world = loaded
            .objectives
            .as_ref()
            .map(objective_control::ObjectiveWorld::new);
        let active_abilities = loaded
            .active_abilities
            .map(|setup| setup.runtime())
            .transpose()?;
        let acquisition_round = loaded
            .acquisition
            .as_ref()
            .map(|setup| acquisition_round::Round::new(setup.rules));
        let acquisition_gameplay = loaded
            .acquisition
            .map(acquisition_gameplay_engine::Runtime::from_setup);
        let mut ground_runtime = loaded
            .vehicles
            .as_ref()
            .map(acquisition_ground_runtime::Runtime::from_catalog)
            .transpose()?;
        if let Some(runtime) = &acquisition_gameplay {
            acquisition_gameplay_config::configure_ground(
                ground_runtime
                    .as_mut()
                    .ok_or("acquisition_gameplay_requires_ground_vehicles")?,
                &runtime.setup.ground_capabilities,
            )?;
        }
        if let Some(world) = &loaded.domination {
            world.configure_ground(
                ground_runtime
                    .as_mut()
                    .ok_or("domination_gameplay_requires_ground_vehicles")?,
            )?;
        }
        if let Some(setup) = &loaded.interdiction_ground {
            setup.configure(
                ground_runtime
                    .as_mut()
                    .ok_or("interdiction_ground_requires_ground_vehicles")?,
            )?;
        }
        self.record(
            json!({"op":"match_profile_selected","selected_match":selected,
                "character_weapons":character_weapons}),
            wall,
        )?;
        if rollover {
            self.archive_terminal_cohort();
        }
        self.retire_match_selection();
        self.reset_objective_world();
        // Install this profile's own validated population (or none); bots never
        // carry another world's map-bound slots or providers into this one.
        let bot_fill = loaded.bots.is_some();
        let (bot_resupply, bot_approach) = match loaded.bots {
            Some(bots) => {
                self.bot_registry = bot_registry::BotRegistry::for_validated_population(
                    bots.population,
                    bots.total.unwrap_or_default(),
                );
                if let Some(names) = bots.names {
                    self.bot_names = names;
                }
                // Validated with this profile's population above.
                self.bot_kits = bots.kits;
                (bots.resupply, bots.approach)
            }
            None => {
                self.bot_registry = Default::default();
                self.bot_kits = None;
                (None, None)
            }
        };
        self.spawn_catalog = Some(loaded.spawns);
        self.bunker_world = loaded.bunkers;
        if let (Some(world), Some(config)) =
            (&mut self.bunker_world, &self.development_hospital_health)
        {
            world.apply_development_health(config);
        }
        self.objective_catalog = loaded.objectives;
        self.objective_world = world;
        self.collision_world = loaded.collision;
        self.navmesh_world = loaded.navmesh;
        self.ground_vehicles = loaded.vehicles;
        self.ground_runtime = ground_runtime;
        self.acquisition_gameplay = acquisition_gameplay;
        self.active_abilities = active_abilities;
        self.acquisition_round = acquisition_round;
        self.domination_round = loaded.domination_round;
        self.install_escalation_config(loaded.escalation);
        self.interdiction_config = loaded.interdiction;
        self.map_border = loaded.map_border;
        self.vehicle_routes = loaded.vehicle_routes;
        self.interdiction = None;
        self.interdiction_ground = loaded
            .interdiction_ground
            .map(interdiction_ground::Runtime::new);
        self.projectile_contacts = match (&self.acquisition_gameplay, &loaded.domination) {
            (Some(runtime), None) => runtime.setup.projectile_contacts.clone(),
            (None, Some(world)) => world.state.projectile_contacts.clone(),
            _ => None,
        };
        self.hospital_rockets = loaded.hospital_rockets;
        // A profile has either represented launcher rows or, in Sabotage,
        // rows derived for its static world; never both.
        self.infantry_rockets = loaded.infantry_rockets.or(static_world.rockets());
        self.static_world_frag_blast = static_world.frags();
        self.guided_launchers = loaded.guided_launchers;
        self.guided_warnings = Default::default();
        self.smoke_grenades = loaded.smoke_grenades;
        self.gas_grenades = loaded.gas_grenades;
        self.flash_grenades = loaded.flash_grenades;
        self.underbarrel_launchers = loaded.underbarrel_launchers;
        self.hospital_rocket_ground = loaded
            .domination
            .as_ref()
            .and_then(|world| world.state.hospital_rocket_ground.clone());
        self.frag_character_blast = self
            .acquisition_gameplay
            .as_ref()
            .is_some_and(|runtime| runtime.setup.frag_character_blast)
            || loaded
                .domination
                .as_ref()
                .is_some_and(|world| world.state.frag_character_blast);
        self.domination_gameplay = loaded.domination;
        self.profile_static_resupply = loaded.profile_static_resupply;
        self.sabotage_structures = loaded.sabotage_structures.map(|assets| {
            // Placed packs collide with what the character movement row does.
            let row = self.collision_world.as_ref().and_then(|world| {
                world
                    .query_row(crate::bot_structure_collision::CHARACTER_QUERY_LAYER)
                    .or(world.character_movement_layers())
            });
            sabotage_structures::Runtime::new(assets, row.unwrap_or(u32::MAX))
        });
        self.character_damage_rules = loaded.damage;
        self.development_dummy_position = self
            .spawn_catalog
            .as_ref()
            .and_then(|s| s.alternate_position());
        self.team_waves = self.empty_team_waves();
        self.parachute_waves.clear();
        self.next_repair.clear();
        self.pending_bunker_damage.clear();
        self.last_published_rosters.clear();
        self.shared_drain_cursor = 0;
        self.world_epoch = None;
        self.match_epoch = None;
        self.last_world_tick = None;
        self.automatic_repair = Default::default();
        self.automatic_heal = Default::default();
        self.alpha_turret = Default::default();
        self.alpha_turret_reporter = None;
        self.install_profile_bot_resupply(bot_resupply, bot_approach);
        // Bot-filled profiles default to a one-human start; others keep the
        // one-human-per-team formation default.
        let teams = self.team_count();
        if bot_fill {
            self.minimum_players = 1;
            self.minimum_players_per_team = PerTeam::filled(teams, 0);
        } else {
            self.minimum_players = teams.len();
            self.minimum_players_per_team = PerTeam::filled(teams, 1);
        }
        self.maximum_players = loaded.summary.admitted_humans();
        self.match_started = self.starts_without_quorum();
        self.party_reservations.clear();
        self.selected_match = Some(selected);
        Ok(Vec::new())
    }
}

#[cfg(test)]
impl Registry {
    /// With the world `engine` plays, and its bots, as `profile_id`.
    pub(crate) fn with_world_for_test<W: Write>(
        mut self,
        profile_id: &str,
        engine: &Engine<W>,
        total: usize,
    ) -> Self {
        let loaded = self.profiles.get_mut(profile_id).unwrap();
        loaded.spawns = engine.spawn_catalog.clone().unwrap();
        loaded.summary.game_type = loaded.spawns.match_profile().game_type;
        loaded.objectives = engine.objective_catalog.clone();
        loaded.collision = engine.collision_world.clone();
        loaded.navmesh = engine.navmesh_world.clone();
        loaded.bunkers = engine.bunker_world.clone();
        loaded.damage = None;
        loaded.bots = Some(ProfileBots {
            population: engine.bot_registry.config.clone().unwrap(),
            total: Some(total),
            names: None,
            kits: None,
            resupply: None,
            approach: None,
            validated: true,
        });
        self
    }
}

#[path = "match_profile_static_world.rs"]
pub(crate) mod static_world;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    struct Files(PathBuf);
    impl Files {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "mag-synthetic-profiles-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn write(&self, name: &str, data: Value) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
            path
        }
        fn spawns(&self, mode: i8, attacker: u8, defender: u8) -> PathBuf {
            self.write(&format!("{mode}-{attacker}-{defender}.json"), json!({
                "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC profile registry",
                "active":{"map_name":format!("synthetic_home_{defender}"),"squad_index":0,"default_spawn":0,"available":[0]},
                "match_profile":{"game_type":mode,"auto_assign_teams":true,"team_capacity":1,"squad_capacity":1,"attacking_faction":attacker,"has_bunkers":false,"has_objectives":false},
                "maps":[{"name":format!("synthetic_home_{defender}"),"owner_faction":defender,"spawn_count":1,
                    "locations":[{"index":0,"token":7,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}],
                    "squads":[{"index":0,"team":0,"platoon":0,"squad":0,"faction":null,"available":[0],"default_spawn":0},
                    {"index":16,"team":1,"platoon":0,"squad":0,"faction":defender,"available":[0],"default_spawn":0}]}]
            }))
        }
        fn registry(&self) -> Registry {
            let rows: Vec<_> = (0..2).flat_map(|mode| (0..3).flat_map(move |attacker| (0..3).filter(move |defender| *defender != attacker).map(move |defender| (mode, attacker, defender)))).map(|(mode, attacker, defender)| {
                json!({"profile_id":format!("p-{mode}-{attacker}-{defender}"),"spawn_catalog":self.spawns(mode, attacker, defender)})
            }).collect();
            Registry::load(self.write(
                "manifest.json",
                json!({"format":"mag_match_profiles_v1","profiles":rows}),
            ))
            .unwrap()
        }
    }
    impl Drop for Files {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn base_engine<W: Write>(files: &Files, writer: W, maximum_log: u64) -> Engine<W> {
        let resources = EngineResources::for_application(
            crate::resources::tests::retail_items(),
            spawn_catalog::SpawnCatalog::load(files.spawns(0, 0, 1)).unwrap(),
            None,
            crate::resources::tests::wire_profiles(),
            20231,
        )
        .unwrap();
        Engine::from_resources(writer, maximum_log, resources)
    }
    fn engine<W: Write>(files: &Files, writer: W, maximum_log: u64) -> Engine<W> {
        base_engine(files, writer, maximum_log)
            .with_match_profiles(files.registry())
            .unwrap()
    }

    fn party_wire() -> Value {
        let members = [0, 1].map(|index| {
            json!({
                "reservation_id": format!("synthetic-party-member-{index}"),
                "player_id": index, "account_id": index + 1,
                "session_key": "aaaaaaaaaaaaaaaa", "access_key": "bbbbbbbbbbbbbbbb",
                "character": {"name": format!("Synthetic Player {index}"), "faction": 0,
                    "head": 0, "voice": 0, "universe_id": 26}
            })
        });
        json!({
            "v": BRIDGE_VERSION, "op": "reserve_party", "request_id": "party-reserve",
            "formation_id": "party-formation", "profile_id": "party-profile",
            "cohort_id": "cohort-a", "world_id": 7, "admission_epoch": 1,
            "members": members
        })
    }

    #[test]
    fn party_bridge_accepts_bounded_group_request() {
        let candidate = serde_json::to_vec(&party_wire()).unwrap();
        parse_request(&candidate).expect("the worker understands the group reservation");
    }

    fn party_worker(files: &Files, enable: bool) -> Engine<Vec<u8>> {
        let path = files.spawns(0, 0, 1);
        let mut spawn: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        spawn["match_profile"]["team_capacity"] = json!(4);
        spawn["match_profile"]["squad_capacity"] = json!(2);
        let squads = spawn["maps"][0]["squads"].as_array_mut().unwrap();
        for index in [0, 1] {
            let mut second = squads[index].clone();
            second["index"] = json!(index * 16 + 1);
            second["squad"] = json!(1);
            squads.push(second);
        }
        let manifest = files.write("party-profiles.json", json!({
            "format":"mag_match_profiles_v1",
            "profiles":[{"profile_id":"party-profile","spawn_catalog":files.write("party-spawn.json",spawn)}]
        }));
        let mut engine = base_engine(files, Vec::new(), 100_000)
            .with_match_profiles(Registry::load(&manifest).unwrap())
            .unwrap();
        if enable {
            engine.configure_party_reservations().unwrap();
        }
        let selected = select(&mut engine, "party-formation", "party-profile");
        assert!(selected.ok, "{:?}", selected.error);
        assert_eq!(
            selected.selected_match.unwrap().admission_epoch,
            enable.then_some(1)
        );
        engine
    }

    fn party_order(engine: &mut Engine<Vec<u8>>, value: &Value) -> Response {
        let request = parse_request(&serde_json::to_vec(value).unwrap()).unwrap();
        engine.handle(request, Duration::from_millis(10), 1)
    }

    fn opposing_party_wire() -> Value {
        let mut reply = party_wire();
        reply["cohort_id"] = json!("cohort-b");
        for (offset, row) in reply["members"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            row["reservation_id"] = json!(format!("synthetic-opponent-{offset}"));
            row["player_id"] = json!(offset + 2);
            row["account_id"] = json!(offset + 3);
            row["character"]["faction"] = json!(1);
        }
        reply
    }

    fn party_release_wire(value: &Value) -> Value {
        let mut release = value.clone();
        release.as_object_mut().unwrap().remove("members");
        release["op"] = json!("release_party");
        release["request_id"] = json!("party-rollback");
        release
    }

    #[test]
    fn party_bridge_is_opt_in_and_reports_exact_selected_epoch() {
        let files = Files::new();
        for enable in [false, true] {
            let mut engine = party_worker(&files, enable);
            let hello =
                serde_json::to_value(engine.describe_worker("hello".into(), false)).unwrap();
            assert_eq!(
                hello["capabilities"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("party_reservation_v1")),
                enable
            );
            assert_eq!(
                hello["match_profiles"][0]["squad_capacity"],
                if enable { json!(2) } else { Value::Null }
            );
            assert_eq!(
                hello["match_profiles"][0]["squad_counts"],
                if enable { json!([2, 2]) } else { Value::Null }
            );
            let selected = select(&mut engine, "party-formation", "party-profile");
            assert!(selected.ok);
            assert_eq!(
                selected.selected_match.unwrap().admission_epoch,
                enable.then_some(1)
            );
            let response = party_order(&mut engine, &party_wire());
            assert_eq!(response.ok, enable);
            if !enable {
                assert_eq!(
                    response.error.as_deref(),
                    Some("party_reservations_disabled")
                );
                assert!(
                    !serde_json::to_value(response)
                        .unwrap()
                        .as_object()
                        .unwrap()
                        .contains_key("party_reservation")
                );
            }
        }
    }

    #[test]
    fn party_bridge_reserves_two_opposing_parties_before_any_claim() {
        let files = Files::new();
        let mut engine = party_worker(&files, true);
        let mut attacking = party_wire();
        attacking["members"].as_array_mut().unwrap().reverse();
        let defending = opposing_party_wire();
        let start = engine.sequence;
        let first = party_order(&mut engine, &attacking);
        assert!(first.ok, "{:?}", first.error);
        let first = first.party_reservation.unwrap();
        assert_eq!(first.status, party_reservation::Status::Reserved);
        assert_eq!(
            first.reservation_ids,
            ["synthetic-party-member-1", "synthetic-party-member-0"]
        );
        assert_eq!(
            (first.team, first.squad, first.admission_epoch),
            (Some(0), Some(0), 1)
        );
        assert_eq!(engine.sequence, start + 1);
        assert_eq!(engine.round_number, 1);

        let second = party_order(&mut engine, &defending);
        assert!(second.ok, "{:?}", second.error);
        let second = second.party_reservation.unwrap();
        assert_eq!(
            (second.team, second.squad, second.admission_epoch),
            (Some(1), Some(16), 1)
        );
        assert_eq!(engine.sequence, start + 2);
        assert_eq!(engine.round_number, 1);
        assert_eq!(engine.peers.len(), 4);
        for (ids, squad) in [(&first.reservation_ids, 0), (&second.reservation_ids, 16)] {
            for id in ids {
                assert_eq!(engine.peers[id].squad_catalog.squad_index(), squad);
                assert!(engine.peers[id].claimed.is_none());
            }
        }
        assert!(!String::from_utf8_lossy(&engine.writer).contains("aaaaaaaaaaaaaaaa"));
        attacking["request_id"] = json!("retry");
        assert_eq!(
            party_order(&mut engine, &attacking).party_reservation,
            Some(first)
        );
        assert_eq!(engine.sequence, start + 2);
    }

    #[test]
    fn party_bridge_later_denial_and_refused_record_never_install_partial_members() {
        let files = Files::new();
        let mut engine = party_worker(&files, true);
        let first = party_order(&mut engine, &party_wire())
            .party_reservation
            .unwrap();
        let snapshot = engine.writer.clone();
        let mut second = opposing_party_wire();
        second["members"][1]["account_id"] = json!(1);
        let denied = party_order(&mut engine, &second);
        assert_eq!(denied.error.as_deref(), Some("party_member_conflict"));
        assert_eq!(engine.writer, snapshot);
        assert_eq!(
            engine.peers.keys().cloned().collect::<Vec<_>>(),
            first.reservation_ids
        );
        let mut divergent = party_wire();
        divergent["members"][0]["access_key"] = json!("cccccccccccccccc");
        assert_eq!(
            party_order(&mut engine, &divergent).error.as_deref(),
            Some("party_cohort_conflict")
        );
        engine.max_log = engine.written;
        let response = party_order(&mut engine, &opposing_party_wire());
        assert_eq!(response.error.as_deref(), Some("log_limit_reached"));
        assert_eq!(engine.writer, snapshot);
        assert_eq!(engine.peers.len(), 2);
        assert_eq!(engine.round_number, 1);
    }

    #[test]
    fn party_bridge_rollback_and_preemptive_tombstones_fence_empty_rounds() {
        let files = Files::new();
        let mut engine = party_worker(&files, true);
        let attacking = party_wire();
        let defending = opposing_party_wire();
        let early = party_order(&mut engine, &party_release_wire(&defending))
            .party_reservation
            .unwrap();
        assert_eq!(early.status, party_reservation::Status::Released);
        assert!(early.reservation_ids.is_empty());
        assert_eq!(
            party_order(&mut engine, &defending).error.as_deref(),
            Some("party_cohort_released")
        );
        let accepted = party_order(&mut engine, &attacking)
            .party_reservation
            .unwrap();
        let release = party_release_wire(&attacking);
        let removed = party_order(&mut engine, &release)
            .party_reservation
            .unwrap();
        assert_eq!(removed.status, party_reservation::Status::Released);
        assert_eq!(removed.reservation_ids, accepted.reservation_ids);
        assert_eq!((removed.team, removed.squad), (None, None));
        assert!(engine.peers.is_empty() && engine.active.is_none());
        assert!(engine.selected_match.is_none());
        let observed_sequence = engine.sequence;
        assert_eq!(
            party_order(&mut engine, &release).party_reservation,
            Some(removed)
        );
        assert_eq!(engine.sequence, observed_sequence);
        assert_eq!(
            party_order(&mut engine, &attacking).error.as_deref(),
            Some("party_cohort_released")
        );
        let mut fresh_group = opposing_party_wire();
        fresh_group["cohort_id"] = json!("new-cohort");
        assert_eq!(
            party_order(&mut engine, &fresh_group).error.as_deref(),
            Some("party_formation_stale")
        );
        let new = select(&mut engine, "next-formation", "party-profile");
        assert_eq!(new.selected_match.unwrap().admission_epoch, Some(2));
        assert_eq!(
            party_order(&mut engine, &release).error.as_deref(),
            Some("party_formation_stale")
        );
    }

    #[test]
    fn party_bridge_can_roll_back_two_accepted_cohorts_with_exact_retries() {
        let files = Files::new();
        for refuse_record in [false, true] {
            let mut engine = party_worker(&files, true);
            let a = party_wire();
            let b = opposing_party_wire();
            let first = party_order(&mut engine, &a).party_reservation.unwrap();
            let second = party_order(&mut engine, &b).party_reservation.unwrap();
            let mut alien = b.clone();
            alien["world_id"] = json!(8);
            assert_eq!(
                party_order(&mut engine, &alien).error.as_deref(),
                Some("party_world_conflict")
            );
            let a_release = party_release_wire(&a);
            let b_release = party_release_wire(&b);
            if refuse_record {
                let snapshot = engine.writer.clone();
                engine.max_log = engine.written;
                assert_eq!(
                    party_order(&mut engine, &b_release).error.as_deref(),
                    Some("log_limit_reached")
                );
                assert_eq!(engine.peers.len(), 4);
                assert_eq!(engine.writer, snapshot);
                continue;
            }
            let b_removed = party_order(&mut engine, &b_release)
                .party_reservation
                .unwrap();
            assert_eq!(b_removed.reservation_ids, second.reservation_ids);
            assert_eq!(
                engine.peers.keys().cloned().collect::<Vec<_>>(),
                first.reservation_ids
            );
            let a_removed = party_order(&mut engine, &a_release)
                .party_reservation
                .unwrap();
            assert!(engine.peers.is_empty());
            let sequence = engine.sequence;
            assert_eq!(
                party_order(&mut engine, &a_release).party_reservation,
                Some(a_removed)
            );
            assert_eq!(
                party_order(&mut engine, &b_release).party_reservation,
                Some(b_removed)
            );
            assert_eq!(engine.sequence, sequence);
        }
    }

    #[test]
    fn party_bridge_real_claim_protects_whole_group_and_admits_a_late_group() {
        let files = Files::new();
        let mut engine = party_worker(&files, true);
        let attacking = party_wire();
        let accepted = party_order(&mut engine, &attacking)
            .party_reservation
            .unwrap();
        let mut claim = engine
            .wire_profile
            .wire_message_type(3)
            .to_be_bytes()
            .to_vec();
        claim.extend([1; 36]);
        claim.extend([0; 12]); // Empty clan/keys, and the four-byte address.
        let event = json!({
            "v": BRIDGE_VERSION, "op":"event","request_id":"claim-group-player",
            "reservation_id":accepted.reservation_ids[0], "world_id":7, "player_id":0,
            "transport":"tcp","direction":"client_to_server","rt_type":61,"plugin_id":1,
            "payload_hex":protocol::encode_hex(&claim)
        });
        let claimed = party_order(&mut engine, &event);
        assert!(claimed.ok, "{:?}", claimed.error);
        assert!(!claimed.messages.is_empty());
        let before = engine.sequence;
        assert_eq!(
            party_order(&mut engine, &party_release_wire(&attacking))
                .error
                .as_deref(),
            Some("party_already_claimed")
        );
        assert_eq!(
            party_order(&mut engine, &attacking).party_reservation,
            Some(accepted)
        );
        assert_eq!(engine.sequence, before);
        // The running match still admits a whole new group, late, together.
        let late = party_order(&mut engine, &opposing_party_wire());
        assert!(late.ok, "{:?}", late.error);
        let late = late.party_reservation.unwrap();
        assert_eq!((late.team, late.squad), (Some(1), Some(16)));
        assert_eq!(engine.sequence, before + 1);
        assert_eq!(engine.active.iter().count() + engine.peers.len(), 4);
        assert!(String::from_utf8_lossy(&engine.writer).contains("\"late_entry\":true"));
    }

    #[test]
    fn party_bridge_requires_one_squad_even_when_the_side_has_room() {
        let files = Files::new();
        let mut engine = party_worker(&files, true);
        let mut attacking = party_wire();
        for row in attacking["members"].as_array_mut().unwrap() {
            let mut solo = row.clone();
            solo["op"] = json!("reserve");
            solo["v"] = json!(BRIDGE_VERSION);
            solo["world_id"] = json!(7);
            solo["request_id"] = json!("solo-before-party");
            let reserved = party_order(&mut engine, &solo);
            assert!(reserved.ok, "{:?}", reserved.error);
            row["reservation_id"] = json!(format!("synthetic-new-member-{}", row["player_id"]));
            row["player_id"] = json!(row["player_id"].as_u64().unwrap() + 2);
            row["account_id"] = json!(row["account_id"].as_u64().unwrap() + 2);
        }
        assert_eq!(engine.squad_reservation_count(0), 1);
        assert_eq!(engine.squad_reservation_count(1), 1);
        let before = engine.sequence;
        assert_eq!(
            party_order(&mut engine, &attacking).error.as_deref(),
            Some("party_no_room")
        );
        assert_eq!(engine.sequence, before);
        assert_eq!(engine.active.iter().count() + engine.peers.len(), 2);
    }

    fn leadership_catalog() -> leadership_passives::LeadershipCatalog {
        leadership_passives::LeadershipCatalog::from_json(
            &json!({
                "schema_version":1,"application_id":20231,
                "source":{"member":"scripts/character_leadership_abilities.zpr",
                    "member_sha256":"a".repeat(64),"archive_sha256":"b".repeat(64),
                    "extractor":"synthetic","projector":"synthetic"},
                "max_separation_range":15.0,"refresh_hold_ms":400,"removal_grace_ms":200,
                "levels":[
                    {"level":0,"name":"none","modifiers":[]},
                    {"level":1,"name":"squad","modifiers":[{"kind":"kCharModIncapacitatedTime","value":0.5}]},
                    {"level":2,"name":"platoon","modifiers":[{"kind":"kCharModReloadTime","value":0.1}]},
                    {"level":3,"name":"officer","modifiers":[{"kind":"kCharModAutoHeal","value":0.1}]}
                ]
            }).to_string(),
        ).unwrap()
    }

    fn native_leadership_policy() -> leadership_runtime::RolePolicy {
        native_policy_with_bindings(json!([]))
    }

    fn native_policy_with_bindings(bindings: Value) -> leadership_runtime::RolePolicy {
        leadership_runtime::RolePolicy::from_json(
            &json!({
                "schema_version":2,"application_id":20231,
                "squad_leader":"native","development_bindings":bindings,
                "native_election":{
                    "source_sha256":"a".repeat(64),"squad_level_weight":1.0,"squad_mslc_weight":5.0,
                    "default_record":{"leadership_level":1,"nominations":1,"matches_since_last_command":0}
                }
            }).to_string(),
        ).unwrap()
    }

    #[test]
    fn registry_accepts_native_leadership_in_either_builder_order() {
        let files = Files::new();
        assert!(
            base_engine(&files, Vec::new(), 100_000)
                .with_leadership_passives(leadership_catalog(), native_leadership_policy())
                .unwrap()
                .with_match_profiles(files.registry())
                .unwrap()
                .native_leader_election()
        );
        assert!(
            engine(&files, Vec::new(), 100_000)
                .with_leadership_passives(leadership_catalog(), native_leadership_policy())
                .unwrap()
                .native_leader_election()
        );
    }

    #[test]
    fn registry_legacy_active_abilities_reject_platoon_election_in_both_builder_orders() {
        const ERROR: &str = "platoon_leadership_requires_complete_active_abilities";
        let files = Files::new();
        let legacy_registry = || {
            let mut registry = files.registry();
            let profile = registry.profiles.get_mut("p-1-0-1").unwrap();
            let mut setup = crate::active_ability_engine_tests::configured()
                .active_abilities
                .unwrap()
                .setup;
            Arc::make_mut(&mut setup).map_name = profile.spawns.map_name().to_owned();
            profile.active_abilities = Some(setup);
            registry
        };
        assert_eq!(
            base_engine(&files, Vec::new(), 100_000)
                .with_leadership_passives(
                    leadership_catalog(),
                    platoon_leadership_policy().unwrap()
                )
                .unwrap()
                .with_match_profiles(legacy_registry())
                .err(),
            Some(ERROR)
        );
        assert_eq!(
            base_engine(&files, Vec::new(), 100_000)
                .with_leadership_passives(leadership_catalog(), native_leadership_policy())
                .unwrap()
                .with_match_profiles(legacy_registry())
                .unwrap()
                .with_leadership_passives(
                    leadership_catalog(),
                    platoon_leadership_policy().unwrap()
                )
                .err(),
            Some(ERROR)
        );
    }

    #[test]
    fn registry_still_rejects_first_member_leadership_in_either_builder_order() {
        let files = Files::new();
        let legacy = leadership_runtime::RolePolicy::from_json(
            r#"{"schema_version":1,"application_id":20231,"first_member_squad_leader":true,"development_bindings":[]}"#,
        ).unwrap();
        assert_eq!(
            base_engine(&files, Vec::new(), 100_000)
                .with_leadership_passives(leadership_catalog(), legacy.clone())
                .unwrap()
                .with_match_profiles(files.registry())
                .err(),
            Some("match_profiles_unsupported_world_extras")
        );
        assert_eq!(
            engine(&files, Vec::new(), 100_000)
                .with_leadership_passives(leadership_catalog(), legacy)
                .err(),
            Some("match_profiles_unsupported_world_extras")
        );
    }

    #[test]
    fn registry_rejects_native_leadership_with_development_bindings() {
        let files = Files::new();
        let policy = native_policy_with_bindings(json!([
            {"account_id":1,"character_id":1,"native_role":1}
        ]));
        assert_eq!(
            engine(&files, Vec::new(), 100_000)
                .with_development_control()
                .with_leadership_passives(leadership_catalog(), policy.clone())
                .err(),
            Some("match_profiles_unsupported_world_extras")
        );
        let mut fixed = base_engine(&files, Vec::new(), 100_000)
            .with_development_control()
            .with_leadership_passives(leadership_catalog(), policy)
            .unwrap();
        reserve_leader(&mut fixed, 0, 1, Value::Null);
        fixed.reconcile_squad_leaders().unwrap();
        assert_eq!(
            fixed.command_leadership_role(fixed.active.as_ref().unwrap()),
            None
        );
        // A registry is only installable before admission. Check the shared
        // predicate independently of the idle-engine guard.
        fixed.active = None;
        assert_eq!(
            fixed.with_match_profiles(files.registry()).err(),
            Some("match_profiles_unsupported_world_extras")
        );
    }

    fn reserve_leader(
        engine: &mut Engine<Vec<u8>>,
        player: u16,
        faction: u8,
        leadership: Value,
    ) -> String {
        let id = format!("synthetic-leader-reservation-{player}");
        let result = engine.handle(
            Request::Reserve {
                v: BRIDGE_VERSION,
                request_id: format!("reserve-{player}"),
                reservation_id: id.clone(),
                world_id: 7,
                player_id: player,
                account_id: u32::from(player) + 1,
                session_key: "aaaaaaaaaaaaaaaa".into(),
                access_key: "bbbbbbbbbbbbbbbb".into(),
                character: serde_json::from_value(json!({
                    "name": format!("Synthetic Leader {player}"),
                    "faction": faction,"head":0,"voice":0,"universe_id":26,
                    "character_id":u32::from(player)+1,
                    "leadership":leadership
                }))
                .unwrap(),
            },
            Duration::ZERO,
            1,
        );
        assert!(result.ok, "{:?}", result.error);
        let actor = engine
            .active
            .iter_mut()
            .chain(engine.peers.values_mut())
            .find(|actor| actor.reservation.id == id)
            .unwrap();
        crate::spawn_progression::tests::ready(actor);
        id
    }

    fn domination_spawns(files: &Files) -> Value {
        let path = files.spawns(2, 0, 1);
        let mut spawn: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        spawn["match_profile"]["team_capacity"] = json!(32);
        spawn["match_profile"]["squad_capacity"] = json!(4);
        let squads: Vec<_> = (0..32)
            .map(|index| {
                let team = index / 16;
                json!({"index":index,"team":team,"platoon":index % 16 / 4,"squad":index % 4,
                    "faction":if team == 0 { None } else { Some(1) },"available":[0],"default_spawn":0})
            })
            .collect();
        spawn["maps"][0]["squads"] = json!(squads);
        spawn
    }

    fn leadership_match(files: &Files) -> Engine<Vec<u8>> {
        leadership_match_with_policy(files, native_leadership_policy())
    }

    fn leadership_match_with_policy(
        files: &Files,
        policy: leadership_runtime::RolePolicy,
    ) -> Engine<Vec<u8>> {
        let path = files.write("leadership-spawns.json", domination_spawns(files));
        let manifest = files.write(
            "leadership-profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[{
                "profile_id":"domination","spawn_catalog":path
            }]}),
        );
        let mut engine = base_engine(files, Vec::new(), 100_000)
            .with_match_profiles(Registry::load(manifest).unwrap())
            .unwrap()
            .with_leadership_passives(leadership_catalog(), policy)
            .unwrap();
        assert!(select(&mut engine, "leadership-1", "domination").ok);
        engine
    }

    #[test]
    fn registry_native_command_roles_follow_saved_nominations_and_held_squad_identity() {
        use crate::active_abilities::CommandRole;

        let files = Files::new();
        let mut engine = leadership_match(&files);
        let record = |leadership_level, nominations, matches_since_last_command| {
            json!({"leadership_level":leadership_level,"nominations":nominations,
                "matches_since_last_command":matches_since_last_command})
        };
        let fallback = reserve_leader(&mut engine, 0, 0, Value::Null);
        let masked = reserve_leader(&mut engine, 1, 0, record(0, 1, 100));
        let ranked = reserve_leader(&mut engine, 2, 0, record(1, 1, 10));
        let defender = reserve_leader(&mut engine, 3, 1, record(1, 1, 1));
        let squad = Arc::new(engine.spawn_catalog.as_ref().unwrap().for_squad(0).unwrap());
        for id in [&masked, &ranked] {
            engine.peers.get_mut(id).unwrap().squad_catalog = squad.clone();
        }
        assert_eq!(engine.peers[&masked].nominations, 0);
        assert_eq!(engine.peers[&fallback].nominations, 1);
        assert_eq!(
            engine.active.as_ref().unwrap().squad_catalog.squad_index(),
            16
        );
        assert!(!engine.match_started);
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(engine.command_leadership_role(&engine.peers[&ranked]), None);

        engine.match_started = true;
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(engine.command_leadership_role(&engine.peers[&masked]), None);
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&fallback]),
            None
        );
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&ranked]),
            Some(CommandRole::SquadLeader)
        );
        let defender_actor = engine.active.as_ref().unwrap();
        assert_eq!(defender_actor.reservation.id, defender);
        assert_eq!(
            engine.command_leadership_role(defender_actor),
            Some(CommandRole::SquadLeader)
        );

        let mut former = engine.peers.remove(&ranked).unwrap();
        let original_id = std::mem::replace(&mut former.reservation.id, "new-reservation".into());
        assert_eq!(engine.command_leadership_role(&former), None);
        former.reservation.id = original_id;
        let created = former.initial_objects.take();
        assert_eq!(engine.command_leadership_role(&former), None);
        former.initial_objects = created;
        former.squad_catalog = Arc::new(squad.for_squad(1).unwrap());
        assert_eq!(engine.command_leadership_role(&former), None);
        former.squad_catalog = squad;
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(engine.command_leadership_role(&former), None);
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&fallback]),
            Some(CommandRole::SquadLeader)
        );
    }

    fn platoon_leadership_policy() -> Result<leadership_runtime::RolePolicy, io::Error> {
        leadership_runtime::RolePolicy::from_json(
            &json!({
                "schema_version":3,"application_id":20231,
                "squad_leader":"native","development_bindings":[],
                "native_election":{
                    "source_sha256":"a".repeat(64),"squad_level_weight":1.0,"squad_mslc_weight":5.0,
                    "default_record":{"leadership_level":1,"nominations":1,"matches_since_last_command":0}
                },
                "platoon_election":{"level_weight":2.0,"mslc_weight":1.0}
            }).to_string(),
        )
    }

    fn oic_policy() -> leadership_runtime::RolePolicy {
        leadership_runtime::RolePolicy::from_json(
            &json!({
                "schema_version":4,"application_id":20231,
                "squad_leader":"native","development_bindings":[],
                "native_election":{
                    "source_sha256":"a".repeat(64),"squad_level_weight":1.0,"squad_mslc_weight":5.0,
                    "default_record":{"leadership_level":1,"nominations":1,"matches_since_last_command":0}
                },
                "platoon_election":{"level_weight":2.0,"mslc_weight":1.0},
                "company_election":{"level_weight":2.0,"mslc_weight":1.0}
            }).to_string(),
        ).unwrap()
    }

    #[test]
    fn company_promotion_replaces_previous_authority_and_refills_it_atomically() {
        use crate::active_abilities::CommandRole::PlatoonLeader;

        let files = Files::new();
        let mut engine = leadership_match_with_policy(&files, oic_policy());
        let first = reserve_leader(
            &mut engine,
            0,
            0,
            json!({
                "leadership_level":3,"nominations":3,"matches_since_last_command":4
            }),
        );
        reserve_leader(
            &mut engine,
            1,
            0,
            json!({
                "leadership_level":3,"nominations":3,"matches_since_last_command":1
            }),
        );
        let squad = engine.active.as_ref().unwrap().squad_catalog.clone();
        engine.active.as_mut().unwrap().squad_catalog = squad.for_squad(0).unwrap().into();
        engine.match_started = true;
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&first]),
            Some(PlatoonLeader)
        );

        let accepted = engine.requested_nominations(&engine.peers[&first], 0xff);
        assert_eq!(accepted, Some(7));
        engine.peers.get_mut(&first).unwrap().nominations = accepted.unwrap();
        let saved_limit = engine.max_log;
        engine.max_log = engine.written;
        assert_eq!(
            engine.reconcile_squad_leaders().err(),
            Some("log_limit_reached")
        );
        assert_eq!(engine.company_leader_index(0), u16::MAX);
        assert_eq!(engine.platoon_leader_index(0), 0);

        engine.max_log = saved_limit;
        engine.failed = false;
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(engine.company_leader_index(0), 0);
        assert_eq!(engine.company_leader_index(1), u16::MAX);
        assert_eq!(engine.platoon_leader_index(0), 1);
        assert_eq!(
            engine.strategic_leadership_team(&engine.peers[&first]),
            Some(0)
        );
        assert_eq!(engine.command_leadership_role(&engine.peers[&first]), None);
        assert_eq!(
            engine.strategic_leadership_team(engine.active.as_ref().unwrap()),
            None
        );

        engine.peers.get_mut(&first).unwrap().nominations = 3;
        assert_eq!(
            engine.strategic_leadership_team(&engine.peers[&first]),
            None
        );
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(engine.company_leader_index(0), u16::MAX);
        assert_eq!(engine.platoon_leader_index(0), 1);
    }

    #[test]
    fn company_nomination_requires_saved_tier_three_and_domination_policy() {
        let files = Files::new();
        let mut engine = leadership_match_with_policy(&files, oic_policy());
        let party = reserve_leader(
            &mut engine,
            0,
            0,
            json!({
                "leadership_level":2,"nominations":7,"matches_since_last_command":0
            }),
        );
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(actor.reservation.id, party);
        assert_eq!(actor.nominations, 3);
        assert_eq!(engine.requested_nominations(actor, 7), Some(3));

        let legacy = leadership_match_with_policy(&files, platoon_leadership_policy().unwrap());
        let mut character = actor.reservation.character.clone();
        character.leadership.as_mut().unwrap().leadership_level = 3;
        assert_eq!(legacy.initial_nominations(&character), 3);
        assert_eq!(engine.initial_nominations(&character), 7);
        let mut acquisition = base_engine(&files, Vec::new(), 100_000)
            .with_leadership_passives(leadership_catalog(), oic_policy())
            .unwrap();
        acquisition.spawn_catalog =
            Some(spawn_catalog::SpawnCatalog::load(files.spawns(1, 0, 1)).unwrap());
        assert_eq!(acquisition.initial_nominations(&character), 3);
        assert_eq!(character.leadership.unwrap().nominations, 7);
    }

    #[test]
    fn native_platoon_promotion_vacates_squad_and_refills_it_atomically() {
        use crate::active_abilities::CommandRole::{PlatoonLeader, SquadLeader};

        let files = Files::new();
        let mut engine = leadership_match_with_policy(&files, platoon_leadership_policy().unwrap());
        let first = reserve_leader(
            &mut engine,
            0,
            0,
            json!({
                "leadership_level":3,"nominations":5,"matches_since_last_command":2
            }),
        );
        let second = reserve_leader(
            &mut engine,
            1,
            0,
            json!({
                "leadership_level":2,"nominations":3,"matches_since_last_command":2
            }),
        );
        let squad = engine.active.as_ref().unwrap().squad_catalog.clone();
        engine.active.as_mut().unwrap().squad_catalog = squad.for_squad(0).unwrap().into();
        assert_eq!(engine.peers[&first].nominations, 1);
        engine.active.as_mut().unwrap().nominations = 1;
        engine.match_started = true;
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&first]),
            Some(SquadLeader)
        );

        engine.peers.get_mut(&first).unwrap().nominations = 3;
        engine.active.as_mut().unwrap().nominations = 3;
        let saved_log = engine.max_log;
        engine.max_log = engine.written;
        assert!(engine.reconcile_squad_leaders().is_err());
        assert_eq!(
            engine.squad_leader_index(
                0,
                &[
                    0,
                    1,
                    u16::MAX,
                    u16::MAX,
                    u16::MAX,
                    u16::MAX,
                    u16::MAX,
                    u16::MAX
                ]
            ),
            0
        );
        engine.max_log = saved_log;
        engine.failed = false;
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&first]),
            Some(PlatoonLeader)
        );
        assert_eq!(engine.active.as_ref().unwrap().reservation.id, second);
        assert_eq!(
            engine.command_leadership_role(engine.active.as_ref().unwrap()),
            Some(SquadLeader)
        );

        engine.peers.get_mut(&first).unwrap().nominations = 1;
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&first]),
            Some(SquadLeader)
        );
        assert_eq!(
            engine.command_leadership_role(engine.active.as_ref().unwrap()),
            Some(PlatoonLeader)
        );

        engine.active.take();
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&first]),
            Some(SquadLeader)
        );
    }

    #[test]
    fn native_platoon_election_scores_all_squads_with_platoon_weights() {
        use crate::active_abilities::CommandRole::{PlatoonLeader, SquadLeader};

        let files = Files::new();
        let policy = platoon_leadership_policy().unwrap();
        assert!(policy.supports_platoon_election());
        assert!(!native_leadership_policy().supports_platoon_election());
        let mut engine = leadership_match_with_policy(&files, policy);
        let first = reserve_leader(
            &mut engine,
            0,
            0,
            json!({
                "leadership_level":2,"nominations":3,"matches_since_last_command":3
            }),
        );
        reserve_leader(
            &mut engine,
            1,
            0,
            json!({
                "leadership_level":2,"nominations":3,"matches_since_last_command":0
            }),
        );
        let actor = engine.active.as_mut().unwrap();
        actor.reservation.character.progression = Some(progression::ProgressionSnapshot {
            level: 3,
            ..Default::default()
        });
        actor.squad_catalog = actor.squad_catalog.for_squad(1).unwrap().into();
        assert_eq!(engine.platoon_leader_index(0), u16::MAX);

        engine.match_started = true;
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(engine.platoon_leader_index(0), 1);
        assert_eq!(
            engine.command_leadership_role(engine.active.as_ref().unwrap()),
            Some(PlatoonLeader)
        );
        assert_eq!(
            engine.command_leadership_role(&engine.peers[&first]),
            Some(SquadLeader)
        );

        let actor = engine.active.as_mut().unwrap();
        actor.squad_catalog = actor.squad_catalog.for_squad(4).unwrap().into();
        assert_eq!(
            engine.command_leadership_role(engine.active.as_ref().unwrap()),
            None
        );
        engine.reconcile_squad_leaders().unwrap();
        assert_eq!(engine.platoon_leader_index(0), 0);
        assert_eq!(engine.platoon_leader_index(1), 1);
    }

    #[test]
    fn leadership_formation_retry_and_failed_selection_preserve_held_roles() {
        let files = Files::new();
        for fail_selection in [false, true] {
            let mut engine = leadership_match(&files);
            reserve_leader(&mut engine, 0, 0, Value::Null);
            engine.match_started = true;
            engine.reconcile_squad_leaders().unwrap();
            let mut members = [u16::MAX; 8];
            members[0] = 0;
            assert_eq!(engine.squad_leader_index(0, &members), 0);
            assert!(select(&mut engine, "leadership-1", "domination").ok);
            assert_eq!(engine.squad_leader_index(0, &members), 0);
            // Exercise the selection boundary with held roster state left over.
            engine.active.take().unwrap();
            if fail_selection {
                engine.max_log = engine.written;
            }
            let result = select(&mut engine, "leadership-2", "domination");
            assert_eq!(result.ok, !fail_selection, "{:?}", result.error);
            assert_eq!(
                engine.squad_leader_index(0, &members),
                if fail_selection { 0 } else { u16::MAX }
            );
        }
    }
    fn select<W: Write>(engine: &mut Engine<W>, formation: &str, profile: &str) -> Response {
        engine.handle(
            Request::SelectMatchProfile {
                v: BRIDGE_VERSION,
                request_id: "select".into(),
                formation_id: formation.into(),
                profile_id: profile.into(),
            },
            Duration::ZERO,
            1,
        )
    }
    fn reserve<W: Write>(engine: &mut Engine<W>) -> Response {
        reserve_id(engine, "synthetic-reservation-0001")
    }
    fn reserve_id<W: Write>(engine: &mut Engine<W>, reservation: &str) -> Response {
        engine.handle(Request::Reserve { v: BRIDGE_VERSION, request_id: "reserve".into(), reservation_id:reservation.into(), world_id: 7, player_id: 0, account_id: 3, session_key: "aaaaaaaaaaaaaaaa".into(), access_key: "bbbbbbbbbbbbbbbb".into(), character: serde_json::from_value(json!({"name":"Synthetic Player","faction":0,"head":0,"voice":0,"universe_id":26})).unwrap() }, Duration::ZERO, 1)
    }
    fn release<W: Write>(engine: &mut Engine<W>) -> Response {
        engine.handle(
            Request::Release {
                v: BRIDGE_VERSION,
                request_id: "release".into(),
                reservation_id: "synthetic-reservation-0001".into(),
            },
            Duration::ZERO,
            1,
        )
    }
    fn add_gameplay_profile<W: Write>(engine: &mut Engine<W>) {
        let sample = crate::spawn_progression::tests::dynamic_bodies::acquisition_gameplay_tests::capture_fixture();
        let spawns = sample.spawn_catalog.unwrap();
        let policy = spawns.match_profile();
        engine.match_profiles.as_mut().unwrap().profiles.insert(
            "acquisition-world".into(),
            Loaded {
                active_abilities: None,
                summary: Summary {
                    profile_id: "acquisition-world".into(),
                    game_type: 1,
                    attacking_faction: Some(policy.attacking_faction),
                    defending_faction: Some(policy.defending_faction),
                    factions: None,
                    owner_faction: None,
                    team_capacity: policy.team_capacity,
                    squad_capacity: None,
                    squad_counts: None,
                    bot_fill_total: None,
                    human_capacity: None,
                    human_team_capacity: None,
                    maximum_players: policy.team_capacity * 2,
                },
                spawns,
                objectives: sample.objective_catalog,
                collision: sample.collision_world,
                navmesh: sample.navmesh_world,
                vehicles: sample.ground_vehicles,
                damage: None,
                domination_round: None,
                domination: None,
                escalation: None,
                interdiction: None,
                interdiction_ground: None,
                bunkers: None,
                hospital_turret_source: None,
                hospital_rocket_source: None,
                hospital_rockets: None,
                infantry_rocket_source: None,
                guided_launcher_source: None,
                infantry_rockets: None,
                guided_launchers: None,
                gas_grenade_source: None,
                flash_grenade_source: None,
                smoke_grenades: None,
                gas_grenades: None,
                flash_grenades: None,
                underbarrel_launcher_source: None,
                underbarrel_launchers: None,
                ground_turret_source: None,
                acquisition_apc_turret_source: None,
                truck_turret_source: None,
                acquisition: Some(sample.acquisition_gameplay.unwrap().setup),
                bots: None,
                sabotage_structures: None,
                profile_static_resupply: None,
                map_border: None,
                vehicle_routes: None,
            },
        );
    }

    #[test]
    fn profile_bunkers_require_all_three_bound_inputs() {
        let files = Files::new();
        for name in ["placements.json", "structures.json", "allocation.json"] {
            files.write(name, json!({}));
        }
        let plain = files.spawns(0, 0, 1);
        for fields in [
            json!({"bunker_placement": files.0.join("placements.json")}),
            json!({
                "bunker_placement": files.0.join("placements.json"),
                "bunker_structure": files.0.join("structures.json"),
                "bunker_allocation": files.0.join("allocation.json"),
            }),
        ] {
            let mut profile = json!({"profile_id":"fake","spawn_catalog":plain});
            profile
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            let manifest = files.write(
                "manifest.json",
                json!({"format":"mag_match_profiles_v1","profiles":[profile]}),
            );
            assert_eq!(
                Registry::load(manifest).err().unwrap().to_string(),
                "unexpected_match_profile_bunkers"
            );
        }
    }

    /// The worker runs from any directory: every member a row names resolves
    /// against the manifest's own.
    #[test]
    fn every_relative_member_resolves_against_the_manifest_directory() {
        let members = [
            "spawn_catalog",
            "objective_catalog",
            "active_abilities",
            "collision_world",
            "collision_coverage",
            "collision_filter_rows",
            "navmesh_world",
            "movement_profile",
            "bot_body_profile",
            "ground_vehicles",
            "character_damage_rules",
            "acquisition_gameplay",
            "domination_round",
            "domination_gameplay",
            "escalation_config",
            "interdiction_config",
            "bunker_placement",
            "bunker_structure",
            "bunker_allocation",
            "bot_population",
            "bot_names",
            "bot_kits",
            "bot_resupply_catalog",
            "bot_resupply_approach_policy",
            "sabotage_structures",
            "human_static_resupply",
            "map_border",
            "vehicle_routes",
        ];
        let mut row = json!({"profile_id":"relative"});
        for member in members {
            row[member] = json!(format!("{member}.json"));
        }
        let mut source: Source = serde_json::from_value(row).unwrap();
        let mut paths: Vec<_> = source
            .paths_mut()
            .map(|path| path.to_str().unwrap().to_owned())
            .collect();
        let mut expected = members.map(|member| format!("{member}.json"));
        paths.sort();
        expected.sort();
        assert_eq!(paths, expected);

        // A relative world and its filter rows load from another directory, and
        // a missing file is named in full.
        let files = Files::new();
        assert_ne!(std::env::current_dir().unwrap(), files.0);
        files.write(
            "world.json",
            json!({"format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
                "metadata":{"map_name":"synthetic_home_1","build":"synthetic","coverage":"provisional",
                    "provenance":["synthetic"],"unknowns":["Not a game map"]},
                "instances":[{"id":"floor","vertices_xyz":[[0.,0.,0.],[9.,0.,0.],[9.,0.,9.]],
                    "triangles":[[0,2,1]]}]}),
        );
        files.write("rows.json", json!(vec![u32::MAX; 32]));
        files.spawns(0, 0, 1);
        let load = |rows: &str| {
            Registry::load(files.write(
                "manifest.json",
                json!({"format":"mag_match_profiles_v1","profiles":[{"profile_id":"relative",
                    "spawn_catalog":"0-0-1.json","collision_world":"world.json",
                    "collision_filter_rows":rows}]}),
            ))
        };
        load("rows.json").unwrap();
        let missing = load("absent.json").err().unwrap().to_string();
        assert!(
            missing.contains(files.0.join("absent.json").to_str().unwrap()),
            "{missing}"
        );
    }

    #[test]
    fn a_map_border_is_checked_at_startup_and_installed_with_its_profile() {
        use crate::map_border::tests::{document, square};
        let files = Files::new();
        let load = |map: &str, high: f64| {
            let border = files.write(
                "border.json",
                document(map, &[square(1., high), square(1., high)]),
            );
            Registry::load(files.write(
                "manifest.json",
                json!({"format":"mag_match_profiles_v1","profiles":[
                    {"profile_id":"bordered","spawn_catalog":files.spawns(0, 0, 1),"map_border":border},
                    {"profile_id":"plain","spawn_catalog":files.spawns(0, 0, 2)}]}),
            ))
        };
        // The synthetic spawn is at (2, 2).
        for (map, high, error) in [
            ("synthetic_home_2", 9., "map_border_map_mismatch"),
            ("synthetic_home_1", 1.5, "map_border_excludes_a_spawn"),
        ] {
            assert_eq!(load(map, high).err().unwrap().to_string(), error);
        }
        assert!(!files.registry().has_map_borders());
        for (profile, bordered) in [("bordered", true), ("plain", false)] {
            let registry = load("synthetic_home_1", 9.).unwrap();
            assert!(registry.has_map_borders());
            let mut engine = base_engine(&files, Vec::new(), 100_000)
                .with_match_profiles(registry)
                .unwrap();
            assert!(engine.map_border.is_none());
            engine
                .select_match_profile("formation".into(), profile.into(), 1)
                .unwrap();
            assert_eq!(engine.map_border.is_some(), bordered);
        }
    }

    /// An Acquisition profile with two parked vehicles; `routes` is its
    /// `vehicle_routes` member's document.
    fn routed_profile(files: &Files, routes: Option<Value>) -> Value {
        use crate::vehicle_routes::tests::{spawns, vehicles};
        let spawns = files.write("routed-spawns.json", spawns());
        let loaded = spawn_catalog::SpawnCatalog::load(&spawns).unwrap();
        let vehicles = vehicles(loaded.source_sha256().unwrap());
        let mut row = json!({"profile_id":"routed","spawn_catalog":spawns,
            "ground_vehicles":files.write("routed-vehicles.json", vehicles)});
        if let Some(routes) = routes {
            row["vehicle_routes"] = json!(files.write("routes.json", routes));
        }
        row
    }
    fn routed_registry(files: &Files, rows: &[Value]) -> io::Result<Registry> {
        Registry::load(files.write(
            "routed.json",
            json!({"format":"mag_match_profiles_v1","profiles":rows}),
        ))
    }

    #[test]
    fn a_profile_without_routes_loads_as_before() {
        use crate::vehicle_routes::tests::{MAP, document, road};
        let files = Files::new();
        let registry = routed_registry(&files, &[routed_profile(&files, None)]).unwrap();
        let mut engine = base_engine(&files, Vec::new(), 100_000)
            .with_match_profiles(registry)
            .unwrap();
        engine
            .select_match_profile("formation".into(), "routed".into(), 1)
            .unwrap();
        assert!(engine.ground_vehicles.is_some());
        assert!(engine.vehicle_routes.is_none());

        // A file that is named is checked at startup, and an error says which.
        let start = |map: &str, vehicle: u16, vehicles: bool, goal: Value| {
            let road = road("main", vehicle, goal, 0);
            let mut row = routed_profile(&files, Some(document(map, vec![road])));
            if !vehicles {
                row.as_object_mut().unwrap().remove("ground_vehicles");
            }
            routed_registry(&files, &[row])
                .err()
                .map(|error| error.to_string())
        };
        let line = || json!("bunker_line");
        assert_eq!(start(MAP, 1, true, line()), None);
        for (map, vehicle, vehicles, goal, error) in [
            ("synthetic_home_2", 1, true, line(), "map_mismatch"),
            (MAP, 7, true, line(), "unknown_vehicle: road \"main\""),
            (MAP, 1, false, line(), "require_ground_vehicles"),
            // The profile has neither objectives nor an Acquisition.
            (
                MAP,
                1,
                true,
                json!({"objective":4}),
                "unknown_objective: road \"main\"",
            ),
            (
                MAP,
                1,
                true,
                json!({"delivery":4}),
                "unknown_delivery: road \"main\"",
            ),
        ] {
            let found = start(map, vehicle, vehicles, goal).unwrap();
            assert!(found.starts_with("match profile routed: "), "{found}");
            let error = format!("routes.json: vehicle_routes_{error}");
            assert!(found.ends_with(&error), "{found}");
        }
        let mut other = document(MAP, vec![road("main", 1, line(), 0)]);
        other["format"] = json!("mag_map_borders");
        let row = routed_profile(&files, Some(other));
        let found = routed_registry(&files, &[row]).err().unwrap().to_string();
        assert!(found.starts_with("match profile routed: "), "{found}");
        assert!(
            found.ends_with("routes.json: invalid_vehicle_routes"),
            "{found}"
        );
    }

    #[test]
    fn selecting_a_profile_installs_its_routes_and_the_next_one_removes_them() {
        use crate::vehicle_routes::{
            Goal,
            tests::{MAP, document, road},
        };
        let files = Files::new();
        let routes = document(MAP, vec![road("main", 1, json!("bunker_line"), 0)]);
        let routed = routed_profile(&files, Some(routes));
        let mut plain = routed_profile(&files, None);
        plain["profile_id"] = json!("plain");
        let registry = routed_registry(&files, &[routed, plain]).unwrap();
        let mut engine = base_engine(&files, Vec::new(), 100_000)
            .with_match_profiles(registry)
            .unwrap();
        assert!(engine.vehicle_routes.is_none());
        for (formation, profile, roads) in [
            ("formation-1", "routed", 1),
            ("formation-2", "plain", 0),
            ("formation-3", "routed", 1),
        ] {
            let selected = select(&mut engine, formation, profile);
            assert!(selected.ok, "{:?}", selected.error);
            let found = engine
                .vehicle_routes
                .iter()
                .flat_map(|routes| routes.to(1, Goal::BunkerLine))
                .count();
            assert_eq!(found, roads, "{profile}");
        }
    }

    #[test]
    fn profile_static_resupply_needs_its_mode_and_is_bound_at_startup() {
        let files = Files::new();
        let catalog = files.write(
            "static-supply.json",
            crate::human_static_resupply::tests::document_for("mag_cosmodrome_final", 0, 5),
        );
        let manifest = |mode: i8| {
            files.write(
                "manifest.json",
                json!({"format":"mag_match_profiles_v1","profiles":[{
                    "profile_id":"supply","spawn_catalog":files.spawns(mode, 0, 1),
                    "human_static_resupply":catalog,
                }]}),
            )
        };
        assert_eq!(
            Registry::load(manifest(1)).err().unwrap().to_string(),
            "profile_static_resupply_unsupported_mode"
        );
        let registry = Registry::load(manifest(0)).unwrap();
        assert!(registry.has_human_static_resupply());
        assert_eq!(
            base_engine(&files, Vec::new(), u64::MAX)
                .with_match_profiles(registry)
                .err(),
            Some("sabotage_static_resupply_requires_objective_catalog")
        );
        assert!(!files.registry().has_human_static_resupply());
    }

    #[test]
    fn acquisition_registry_requires_retail_combat_authority() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert!(engine.item_catalog.retail_combat().is_err());
        assert!(
            engine
                .match_profiles
                .as_ref()
                .unwrap()
                .validate_runtime(&engine.item_catalog, engine.wire_profile)
                .is_ok()
        );
        add_gameplay_profile(&mut engine);
        assert_eq!(
            engine
                .match_profiles
                .as_ref()
                .unwrap()
                .validate_runtime(&engine.item_catalog, engine.wire_profile),
            Err("retail_combat_unavailable")
        );
    }

    #[test]
    fn acquisition_selection_replays_current_formation_and_resets_a_fresh_formation() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        add_gameplay_profile(&mut engine);
        assert!(
            engine
                .match_profiles
                .as_ref()
                .unwrap()
                .has_acquisition_gameplay()
        );
        assert!(select(&mut engine, "acquisition-1", "acquisition-world").ok);
        let runtime = engine.acquisition_gameplay.as_mut().unwrap();
        runtime
            .state
            .request_state(100, replication::ObjectiveState::Locked)
            .unwrap();
        let round = engine.acquisition_round.as_mut().unwrap();
        let before = round.points();
        round
            .apply_score(acquisition_round::ScoreIntent {
                team: 1,
                delta: -200,
            })
            .unwrap();
        assert_eq!(round.points()[1], before[1] - 200);

        assert!(select(&mut engine, "acquisition-1", "acquisition-world").ok);
        assert_eq!(
            engine.acquisition_round.as_ref().unwrap().points()[1],
            before[1] - 200
        );
        assert_eq!(
            engine
                .acquisition_gameplay
                .as_ref()
                .unwrap()
                .state
                .pending_transitions()
                .count(),
            1
        );

        assert!(select(&mut engine, "acquisition-2", "acquisition-world").ok);
        assert_eq!(engine.acquisition_round.as_ref().unwrap().points(), before);
        assert_eq!(
            engine
                .acquisition_gameplay
                .as_ref()
                .unwrap()
                .state
                .pending_transitions()
                .count(),
            0
        );
        assert!(
            engine
                .ground_runtime
                .as_ref()
                .unwrap()
                .get(4)
                .is_some_and(|v| v.state == 0)
        );

        assert!(select(&mut engine, "sabotage-1", "p-0-0-1").ok);
        assert!(engine.acquisition_gameplay.is_none() && engine.acquisition_round.is_none());
    }

    #[test]
    fn infantry_rocket_registry_requires_mode_and_contacts_before_readiness() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        add_gameplay_profile(&mut engine);
        let items = Arc::clone(&engine.item_catalog);
        let registry = engine.match_profiles.as_mut().unwrap();
        assert!(!registry.has_infantry_rockets());
        registry
            .profiles
            .get_mut("acquisition-world")
            .unwrap()
            .infantry_rocket_source = Some(Arc::from(&b"{}"[..]));
        assert_eq!(
            registry.bind_infantry_rockets(&items),
            Err("infantry_rocket_contact_bindings_required")
        );
        let source = registry.profiles.get_mut("acquisition-world").unwrap();
        source.summary.game_type = 0;
        assert_eq!(
            registry.bind_infantry_rockets(&items),
            Err("infantry_rocket_mode_required")
        );
        assert!(!registry.has_infantry_rockets());
    }

    #[test]
    fn underbarrel_registry_requires_contact_support_and_clears_on_profile_switch() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        add_gameplay_profile(&mut engine);
        let items = Arc::clone(&engine.item_catalog);
        let registry = engine.match_profiles.as_mut().unwrap();
        let profile = registry.profiles.get_mut("acquisition-world").unwrap();
        profile.underbarrel_launcher_source = Some(Arc::from(&b"{}"[..]));
        assert_eq!(
            registry.bind_underbarrel_launchers(&items),
            Err("underbarrel_launcher_contact_bindings_required")
        );
        assert!(!registry.has_underbarrel_launchers());

        let profile = registry.profiles.get_mut("acquisition-world").unwrap();
        profile.underbarrel_launcher_source = None;
        profile.underbarrel_launchers = Some(Arc::new(
            crate::underbarrel_launchers::tests::synthetic_catalog(),
        ));
        assert!(select(&mut engine, "underbarrel-enabled", "acquisition-world").ok);
        assert!(engine.underbarrel_launchers.is_some());
        assert!(select(&mut engine, "underbarrel-disabled", "p-0-0-1").ok);
        assert!(engine.underbarrel_launchers.is_none());
    }

    #[test]
    fn acquisition_projectile_contacts_survive_replay_and_clear_on_profile_switch() {
        use crate::domination_projectile_collision::{ContactBindings, acquisition_tests};

        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        add_gameplay_profile(&mut engine);
        let profile = engine
            .match_profiles
            .as_mut()
            .unwrap()
            .profiles
            .get_mut("acquisition-world")
            .unwrap();
        let raw = serde_json::to_vec(&acquisition_tests::acquisition()).unwrap();
        let contacts = Arc::new(ContactBindings::from_acquisition_json(&raw).unwrap());
        Arc::get_mut(profile.acquisition.as_mut().unwrap())
            .unwrap()
            .projectile_contacts = Some(Arc::clone(&contacts));

        for _ in 0..2 {
            assert!(select(&mut engine, "acquisition-contacts", "acquisition-world").ok);
            assert!(Arc::ptr_eq(
                engine.projectile_contacts.as_ref().unwrap(),
                &contacts
            ));
            assert!(engine.domination_gameplay.is_none());
        }
        assert!(select(&mut engine, "switch-without-contacts", "p-0-0-1").ok);
        assert!(engine.projectile_contacts.is_none() && engine.acquisition_gameplay.is_none());
    }

    #[test]
    fn failed_profile_selection_preserves_existing_acquisition_authority() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        add_gameplay_profile(&mut engine);
        assert!(select(&mut engine, "acquisition-1", "acquisition-world").ok);
        let round = engine.acquisition_round.as_mut().unwrap();
        round
            .apply_score(acquisition_round::ScoreIntent {
                team: 1,
                delta: -400,
            })
            .unwrap();
        let committed = round.clone();
        let old_setup = Arc::clone(&engine.acquisition_gameplay.as_ref().unwrap().setup);
        let old_ground = engine.ground_runtime.clone();
        let old_selected = engine.selected_match.clone();
        engine.max_log = engine.written;

        let response = select(&mut engine, "failed-switch", "p-0-0-1");
        assert_eq!(response.error.as_deref(), Some("log_limit_reached"));
        assert_eq!(engine.selected_match, old_selected);
        assert_eq!(engine.acquisition_round.as_ref(), Some(&committed));
        assert_eq!(engine.ground_runtime, old_ground);
        assert!(Arc::ptr_eq(
            &engine.acquisition_gameplay.as_ref().unwrap().setup,
            &old_setup
        ));
    }

    #[test]
    fn domination_profiles_require_all_squads_and_bounded_admission() {
        let files = Files::new();
        let mut spawn = domination_spawns(&files);
        let path = files.write("domination-spawns.json", spawn.clone());
        let manifest = files.write(
            "domination-profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[{
                "profile_id":"domination","spawn_catalog":path
            }]}),
        );
        let mut engine = engine(&files, Vec::new(), 100_000);
        engine.match_profiles = Some(Registry::load(&manifest).unwrap());
        let selected = select(&mut engine, "formation-domination", "domination");
        assert!(selected.ok, "{:?}", selected.error);
        assert_eq!(selected.selected_match.unwrap().game_type, 2);
        assert_eq!(engine.admission_capacity(), 64);
        assert_eq!(engine.allocate_squad(0).unwrap().squad_index(), 0);
        assert_eq!(engine.allocate_squad(1).unwrap().squad_index(), 16);
        assert_eq!(
            engine.allocate_squad(2).unwrap_err(),
            "unsupported_match_character"
        );

        spawn["match_profile"]["team_capacity"] = json!(8);
        spawn["match_profile"]["squad_capacity"] = json!(2);
        files.write("domination-spawns.json", spawn.clone());
        assert_eq!(
            Registry::load(&manifest).unwrap().summaries()[0].maximum_players,
            16
        );
        // Retail eight-member squads; the Squad object holds no more than eight.
        spawn["match_profile"]["squad_capacity"] = json!(8);
        files.write("domination-spawns.json", spawn.clone());
        assert_eq!(
            Registry::load(&manifest).unwrap().summaries()[0].maximum_players,
            16
        );
        spawn["match_profile"]["squad_capacity"] = json!(9);
        files.write("domination-spawns.json", spawn.clone());
        assert!(Registry::load(&manifest).is_err());

        spawn["match_profile"]["team_capacity"] = json!(32);
        spawn["match_profile"]["squad_capacity"] = json!(4);
        // Fifteen squads can still seat 32 players. The authored 16th squad
        // must be present independently of the local seat limit.
        spawn["maps"][0]["squads"].as_array_mut().unwrap().pop();
        files.write("domination-spawns.json", spawn);
        assert_eq!(
            Registry::load(&manifest).err().unwrap().to_string(),
            "unsupported_match_profile_policy"
        );
    }

    /// A world of `team` characters per side over `squads` eight-member
    /// squads on each side.
    fn eight_member_spawns(files: &Files, mode: i8, team: usize, squads: usize) -> PathBuf {
        let mut spawn: Value =
            serde_json::from_slice(&std::fs::read(files.spawns(mode, 0, 1)).unwrap()).unwrap();
        spawn["match_profile"]["team_capacity"] = json!(team);
        spawn["match_profile"]["squad_capacity"] = json!(8);
        let squads: Vec<_> = (0..2)
            .flat_map(|side| (0..squads).map(move |k| (side, k)))
            .map(|(side, k)| {
                json!({"index":side * 16 + k,"team":side,"platoon":k / 4,"squad":k % 4,
                    "faction":if side == 0 { None } else { Some(1) },"available":[0],"default_spawn":0})
            })
            .collect();
        spawn["maps"][0]["squads"] = json!(squads);
        files.write(&format!("eight-{mode}-{team}.json"), spawn)
    }

    fn hello(engine: &mut Engine<Vec<u8>>) -> Value {
        let response = engine.handle(
            Request::Hello {
                v: BRIDGE_VERSION,
                request_id: "hello".into(),
            },
            Duration::ZERO,
            1,
        );
        assert!(response.ok, "{:?}", response.error);
        serde_json::to_value(response).unwrap()
    }

    #[test]
    fn worlds_above_the_legacy_size_advertise_a_separate_human_cap() {
        let files = Files::new();
        let manifest = files.write(
            "large-profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[
                {"profile_id":"acquisition-128","spawn_catalog":eight_member_spawns(&files, 1, 64, 8)},
                {"profile_id":"domination-256","spawn_catalog":eight_member_spawns(&files, 2, 128, 16)},
                {"profile_id":"domination-64","spawn_catalog":eight_member_spawns(&files, 2, 32, 16)},
            ]}),
        );
        let mut engine = engine(&files, Vec::new(), 100_000);
        engine.match_profiles = Some(Registry::load(&manifest).unwrap());
        let hello = hello(&mut engine);
        assert!(
            hello["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!(world_capacity::CAPABILITY))
        );
        let row = |id: &str| {
            hello["match_profiles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["profile_id"] == id)
                .unwrap()
                .clone()
        };
        // maximum_players and team_capacity keep meaning the world's size.
        let acquisition = row("acquisition-128");
        assert_eq!(
            [
                &acquisition["maximum_players"],
                &acquisition["team_capacity"],
                &acquisition["human_capacity"],
                &acquisition["human_team_capacity"]
            ],
            [&json!(128), &json!(64), &json!(32), &json!(16)]
        );
        let domination = row("domination-256");
        assert_eq!(
            [
                &domination["maximum_players"],
                &domination["team_capacity"],
                &domination["human_capacity"],
                &domination["human_team_capacity"]
            ],
            [&json!(256), &json!(128), &json!(32), &json!(16)]
        );
        // A legacy-size world, here with retail eight-member Domination squads,
        // keeps today's row: every seat may be human.
        let legacy = row("domination-64");
        assert_eq!(legacy["maximum_players"], 64);
        assert!(legacy.get("human_capacity").is_none());
        assert!(legacy.get("human_team_capacity").is_none());

        // Selecting the large world admits humans against the human cap.
        assert!(select(&mut engine, "formation-large", "acquisition-128").ok);
        assert_eq!(engine.admission_capacity(), 128);
        assert_eq!(engine.maximum_players, 32);
        let configure = |engine: &mut Engine<Vec<u8>>, maximum, teams| {
            engine.handle(
                Request::ConfigureMatch {
                    v: BRIDGE_VERSION,
                    request_id: "configure".into(),
                    minimum_players: 2,
                    minimum_players_per_team: PerTeam::from(teams),
                    maximum_players: maximum,
                    application_id: 20231,
                    protocol: None,
                },
                Duration::ZERO,
                1,
            )
        };
        assert_eq!(
            configure(&mut engine, 64, [1, 1]).error.as_deref(),
            Some("invalid_match_limits")
        );
        assert_eq!(
            configure(&mut engine, 32, [17, 1]).error.as_deref(),
            Some("invalid_team_quorum")
        );
        let configured = configure(&mut engine, 32, [1, 1]);
        assert!(configured.ok, "{:?}", configured.error);
        assert_eq!(engine.maximum_players, 32);
        // The legacy world still admits its whole capacity.
        assert!(select(&mut engine, "formation-legacy", "domination-64").ok);
        assert_eq!(engine.maximum_players, 64);
    }

    #[test]
    fn worlds_beyond_the_character_pool_are_refused() {
        let files = Files::new();
        let path = eight_member_spawns(&files, 2, 128, 16);
        let manifest = files.write(
            "pool-profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[
                {"profile_id":"too-large","spawn_catalog":path}
            ]}),
        );
        assert!(Registry::load(&manifest).is_ok());
        let mut spawn: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        spawn["match_profile"]["team_capacity"] = json!(129);
        files.write("eight-2-128.json", spawn);
        assert!(Registry::load(&manifest).is_err());
    }

    #[test]
    fn all_six_ordered_pairings_per_mode_are_preloaded_and_advertised() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        let response = engine.handle(
            Request::Hello {
                v: BRIDGE_VERSION,
                request_id: "hello".into(),
            },
            Duration::ZERO,
            1,
        );
        assert!(response.ok);
        assert!(response.capabilities.contains(&CAPABILITY.to_owned()));
        // No world above the legacy size: no capability and no human caps.
        assert!(
            !response
                .capabilities
                .contains(&world_capacity::CAPABILITY.to_owned())
        );
        assert!(
            serde_json::to_value(&response.match_profiles)
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row.get("human_capacity").is_none())
        );
        assert_eq!(response.match_profiles.len(), 12);
        for summary in response.match_profiles {
            let selection = select(
                &mut engine,
                &format!("formation-{}", summary.profile_id),
                &summary.profile_id,
            );
            assert!(selection.ok, "{:?}", selection.error);
            let selected = selection.selected_match.unwrap();
            assert_eq!(
                (
                    selected.game_type,
                    selected.attacking_faction,
                    selected.defending_faction
                ),
                (
                    summary.game_type,
                    summary.attacking_faction,
                    summary.defending_faction
                )
            );
            assert_eq!(
                engine.map_name(),
                format!("synthetic_home_{}", selected.defending_faction.unwrap())
            );
            assert_eq!(summary.maximum_players, 2);
            assert_eq!(summary.team_capacity, 1);
        }
    }
    #[test]
    fn reserve_gate_active_conflict_retry_and_retired_formation() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert_eq!(
            reserve(&mut engine).error.as_deref(),
            Some("match_profile_not_selected")
        );
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        assert!(reserve(&mut engine).ok);
        let sequence = engine.sequence;
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        assert_eq!(
            engine.sequence, sequence,
            "exact retry writes no duplicate selection"
        );
        assert_eq!(
            select(&mut engine, "formation-1", "p-1-0-2")
                .error
                .as_deref(),
            Some("match_formation_profile_conflict")
        );
        assert_eq!(
            select(&mut engine, "formation-2", "p-1-0-2")
                .error
                .as_deref(),
            Some("match_profile_selection_locked")
        );
        assert!(release(&mut engine).ok);
        assert!(engine.selected_match.is_none());
        assert_eq!(
            reserve(&mut engine).error.as_deref(),
            Some("match_profile_not_selected")
        );
        assert_eq!(
            select(&mut engine, "formation-1", "p-0-0-1")
                .error
                .as_deref(),
            Some("match_formation_retired")
        );
        assert!(select(&mut engine, "formation-2", "p-1-0-2").ok);
        assert_eq!(
            reserve(&mut engine).error.as_deref(),
            Some("reservation_id_retired")
        );
        assert!(reserve_id(&mut engine, "synthetic-reservation-0002").ok);
    }
    #[test]
    fn idle_switch_clears_world_state_and_keeps_global_catalogs() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        let items = Arc::clone(&engine.item_catalog);
        engine.match_epoch = Some(Duration::from_secs(1));
        engine.world_epoch = engine.match_epoch;
        engine.last_world_tick = engine.match_epoch;
        engine.parachute_waves.insert((0, Duration::ZERO), 1);
        engine
            .next_repair
            .insert("old-world".into(), Duration::ZERO);
        engine
            .pending_bunker_damage
            .push_back((0, 5., "old-world".into()));
        assert!(select(&mut engine, "formation-2", "p-1-0-2").ok);
        assert!(
            engine.match_epoch.is_none()
                && engine.world_epoch.is_none()
                && engine.last_world_tick.is_none()
        );
        assert!(
            engine.parachute_waves.is_empty()
                && engine.next_repair.is_empty()
                && engine.pending_bunker_damage.is_empty()
        );
        assert!(Arc::ptr_eq(&items, &engine.item_catalog));
        assert!(
            engine.collision_world.is_none()
                && engine.navmesh_world.is_none()
                && engine.ground_vehicles.is_none()
                && engine.character_damage_rules.is_none()
        );
        assert_eq!(engine.map_name(), "synthetic_home_2");
    }
    #[test]
    fn pending_selection_survives_actor_release_and_independent_switch() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        assert!(reserve(&mut engine).ok);
        let receipt = loadout_selection::CommittedLoadoutSelection {
            layout_revision: 0,
            selection_id: "synthetic-selection".into(),
            reservation_id: "synthetic-reservation-0001".into(),
            world_id: 7,
            player_id: 0,
            account_id: "synthetic-account".into(),
            character_id: 4,
            revision: 1,
            inventory_index: 0,
        };
        engine.active.as_mut().unwrap().pending_loadout_selection = Some(receipt.clone());
        assert!(release(&mut engine).ok);
        assert_eq!(
            engine.pending_loadout_selections().as_slice(),
            std::slice::from_ref(&receipt)
        );
        assert!(select(&mut engine, "formation-2", "p-1-0-2").ok);
        assert_eq!(engine.pending_loadout_selections(), vec![receipt.clone()]);
        let response = engine.handle(
            Request::LoadoutSelectionSettled {
                v: BRIDGE_VERSION,
                request_id: "settle".into(),
                reservation_id: receipt.reservation_id,
                world_id: 7,
                player_id: 0,
                selection_id: receipt.selection_id,
                revision: 1,
                status: loadout_selection::SelectionStatus::Persisted,
            },
            Duration::ZERO,
            1,
        );
        assert!(response.ok);
        assert!(engine.pending_loadout_selections().is_empty());
        assert!(select(&mut engine, "formation-2", "p-1-0-2").ok);
    }
    #[test]
    fn journal_failure_is_atomic_and_does_not_ack_a_different_world() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        engine.max_log = engine.written;
        let response = select(&mut engine, "formation-2", "p-1-0-2");
        assert_eq!(response.error.as_deref(), Some("log_limit_reached"));
        assert!(response.selected_match.is_none());
        assert_eq!(
            engine.selected_match.as_ref().unwrap().formation_id,
            "formation-1"
        );
        assert_eq!(engine.map_name(), "synthetic_home_1");
        assert!(!engine.retired_formations.contains("formation-1"));
    }
    #[test]
    fn registry_match_configuration_requires_two_human_sides() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        assert_eq!(engine.minimum_players, 2);
        assert_eq!(engine.minimum_players_per_team, [1; 2]);
        for (minimum, teams, expected) in
            [(1, [0, 0], false), (2, [1, 0], false), (2, [1, 1], true)]
        {
            let response = engine.handle(
                Request::ConfigureMatch {
                    v: BRIDGE_VERSION,
                    request_id: "configure".into(),
                    minimum_players: minimum,
                    minimum_players_per_team: PerTeam::from(teams),
                    maximum_players: 2,
                    application_id: 20231,
                    protocol: None,
                },
                Duration::ZERO,
                1,
            );
            assert_eq!(response.ok, expected, "{:?}", response.error);
        }
    }

    // Synthetic bot-filled profiles: an invented flat floor and two slots per
    // world, validated against the profile's own map rather than the base.
    fn bot_floor(files: &Files, defender: u8) -> PathBuf {
        files.write(&format!("floor-{defender}.json"), json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":format!("synthetic_home_{defender}"),"build":"synthetic","coverage":"provisional",
                "provenance":["Synthetic profile bot floor"],"unknowns":["Not a game map"],
                "physics_regions":[{"min":[-10.,-5.,-10.],"max":[10.,8.,10.],"ground_verified":true,
                    "obstacles_verified":true,"provenance":["Synthetic floor"]}]},
            "instances":[{"id":"floor","vertices_xyz":[[-10.,0.,-10.],[10.,0.,-10.],[10.,0.,10.],[-10.,0.,10.]],
                "triangles":[[0,2,1],[0,3,2]]}]
        }))
    }
    fn bot_population(files: &Files, map: &str) -> PathBuf {
        files.write(&format!("population-{map}.json"), json!({
            "format":"mag_bot_population_v1","map_name":map,"firearms":{"enabled":false},
            "slots":[{"team":0,"position":{"x":2.,"y":0.,"z":2.}},{"team":1,"position":{"x":6.,"y":0.,"z":2.}}]
        }))
    }
    fn bot_names_file(files: &Files, names: &[&str]) -> PathBuf {
        let entries: Vec<_> = names.iter().map(|name| json!({"name": name})).collect();
        files.write(
            &format!("names-{}.json", names.len()),
            json!({"entries": entries}),
        )
    }
    /// Row "bots" (Sabotage 0 vs 1) fills with bots; row "plain" (1 vs 0) does not.
    fn bot_manifest(files: &Files, bots: Value) -> PathBuf {
        let mut row = json!({
            "profile_id":"bots","spawn_catalog":files.spawns(0, 0, 1),
            "collision_world":bot_floor(files, 1),
        });
        for (key, value) in bots.as_object().unwrap() {
            row[key] = value.clone();
        }
        files.write(
            "bot-profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[
                row, {"profile_id":"plain","spawn_catalog":files.spawns(0, 1, 0)}
            ]}),
        )
    }
    fn bot_ready_row(files: &Files) -> Value {
        json!({
            "bot_population": bot_population(files, "synthetic_home_1"),
            "bot_fill_total": 2,
            "bot_names": bot_names_file(files, &["Profile Alpha", "Profile Bravo"]),
        })
    }
    fn bot_base_engine(files: &Files) -> Engine<Vec<u8>> {
        let resources = EngineResources::for_application(
            Arc::new(crate::bot_registry::identity_tests::bootstrap_items()),
            spawn_catalog::SpawnCatalog::load(files.spawns(0, 0, 1)).unwrap(),
            None,
            crate::resources::tests::wire_profiles(),
            20231,
        )
        .unwrap();
        Engine::from_resources(Vec::new(), 100_000, resources)
    }
    fn configure_quorum(
        engine: &mut Engine<Vec<u8>>,
        minimum: usize,
        teams: [usize; 2],
    ) -> Response {
        engine.handle(
            Request::ConfigureMatch {
                v: BRIDGE_VERSION,
                request_id: "configure".into(),
                minimum_players: minimum,
                minimum_players_per_team: PerTeam::from(teams),
                maximum_players: 2,
                application_id: 20231,
                protocol: None,
            },
            Duration::ZERO,
            1,
        )
    }

    #[test]
    fn bot_filled_profile_is_advertised_installed_and_starts_with_one_human() {
        let files = Files::new();
        let registry = Registry::load(bot_manifest(&files, bot_ready_row(&files))).unwrap();
        let mut engine = bot_base_engine(&files)
            .with_match_profiles(registry)
            .unwrap();
        // No bots run in the unselected base world.
        assert!(!engine.bot_registry.enabled());
        let hello = serde_json::to_value(engine.describe_worker("hello".into(), false)).unwrap();
        assert!(
            hello["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!(BOT_FILL_CAPABILITY))
        );
        let rows = hello["match_profiles"].as_array().unwrap();
        let row = |id: &str| rows.iter().find(|row| row["profile_id"] == id).unwrap();
        assert_eq!(row("bots")["bot_fill_total"], json!(2));
        assert!(row("plain").get("bot_fill_total").is_none());

        assert!(select(&mut engine, "formation-bots", "bots").ok);
        assert!(engine.bot_registry.enabled());
        assert_eq!(engine.bot_names.name_for(0), Some("Profile Alpha"));
        assert_eq!(
            (engine.minimum_players, engine.minimum_players_per_team),
            (1, PerTeam::from([0, 0]))
        );
        assert!(
            engine.match_started,
            "one bot-filled human starts the world"
        );
        let one = configure_quorum(&mut engine, 1, [0, 0]);
        assert!(one.ok, "{:?}", one.error);
        assert!(configure_quorum(&mut engine, 1, [1, 0]).ok);

        // The lone human's side keeps that seat; the bot fills the other side.
        assert!(reserve(&mut engine).ok);
        engine
            .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
            .unwrap();
        let teams: Vec<_> = engine
            .bot_registry
            .bots
            .values()
            .map(|bot| bot.target.squad.team())
            .collect();
        assert_eq!(teams, [1]);
    }

    #[test]
    fn selecting_a_profile_forgets_the_posts_of_the_last_match() {
        use crate::bot_crews::{Crew, Crews};
        use crate::seated_death::SeatIdentity;
        let files = Files::new();
        for next in ["bots", "plain"] {
            let registry = Registry::load(bot_manifest(&files, bot_ready_row(&files))).unwrap();
            let mut worker = bot_base_engine(&files)
                .with_match_profiles(registry)
                .unwrap();
            let engine = &mut worker;
            assert!(select(engine, "formation-first", "bots").ok);
            let gun = SeatIdentity::Bunker {
                index: Some(5),
                seat: 0,
            };
            let crew = Crew {
                bot: 200,
                generation: 1,
            };
            engine.bot_crews.man(gun, crew);
            assert!(select(engine, "formation-next", next).ok);
            assert_eq!(engine.bot_crews, Crews::default(), "{next}");
        }
    }

    #[test]
    fn selecting_a_profile_without_bots_clears_bots_and_keeps_two_human_sides() {
        let files = Files::new();
        let registry = Registry::load(bot_manifest(&files, bot_ready_row(&files))).unwrap();
        let mut worker = bot_base_engine(&files)
            .with_match_profiles(registry)
            .unwrap();
        let engine = &mut worker;
        assert!(select(engine, "formation-bots", "bots").ok);
        assert!(engine.bot_registry.enabled());
        assert!(select(engine, "formation-plain", "plain").ok);
        assert!(!engine.bot_registry.enabled());
        assert_eq!(
            (engine.minimum_players, engine.minimum_players_per_team),
            (2, PerTeam::from([1, 1]))
        );
        assert_eq!(
            configure_quorum(engine, 1, [0, 0]).error.as_deref(),
            Some("match_profiles_require_two_human_sides")
        );
        assert!(configure_quorum(engine, 2, [1, 1]).ok);
        // A registry without any bot rows advertises nothing new.
        let plain = self::engine(&files, Vec::new(), 100_000);
        let hello = serde_json::to_value(plain.describe_worker("hello".into(), false)).unwrap();
        assert!(
            !hello["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!(BOT_FILL_CAPABILITY))
        );
        assert!(
            hello["match_profiles"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row.get("bot_fill_total").is_none())
        );
    }

    #[test]
    fn profile_bots_are_refused_at_startup_against_their_own_world() {
        let files = Files::new();
        let refused = |row: Value| {
            let mut registry = Registry::load(bot_manifest(&files, row)).unwrap();
            let names = bot_names::Catalog::default();
            let items = Arc::new(crate::bot_registry::identity_tests::bootstrap_items());
            let error = registry
                .validate_bots(&BotValidationInputs {
                    items: &items,
                    wire_profiles: &crate::resources::tests::wire_profiles(),
                    names: &names,
                    fall_damage_rules: None,
                })
                .unwrap_err();
            assert_eq!(error.profile_id, "bots");
            assert!(error.to_string().starts_with("match profile bots: "));
            error.code
        };
        // A population authored for another map never runs in this world.
        let mut row = bot_ready_row(&files);
        row["bot_population"] = json!(bot_population(&files, "synthetic_home_0"));
        assert_eq!(refused(row), "bot_population_map_profile_mismatch");
        let mut row = bot_ready_row(&files);
        row["bot_names"] = json!(bot_names_file(&files, &["Only One"]));
        assert_eq!(refused(row), "bot_names_insufficient_capacity");
        let mut row = bot_ready_row(&files);
        row["bot_fill_total"] = json!(4);
        row["bot_names"] = json!(bot_names_file(&files, &["N1", "N2", "N3", "N4"]));
        assert_eq!(refused(row), "bot_population_capacity");
        let mut row = bot_ready_row(&files);
        row.as_object_mut().unwrap().remove("bot_fill_total");
        assert_eq!(refused(row), "match_profile_bot_fill_total_required");
        // A slot beyond this profile's verified floor has no supported ground.
        let mut row = bot_ready_row(&files);
        row["bot_population"] = json!(files.write("off-floor.json", json!({
            "format":"mag_bot_population_v1","map_name":"synthetic_home_1","firearms":{"enabled":false},
            "slots":[{"team":0,"position":{"x":2.,"y":0.,"z":2.}},{"team":1,"position":{"x":60.,"y":0.,"z":2.}}]
        })));
        assert_eq!(refused(row), "bot_physics_geometry_coverage_unknown");

        // The engine applies the same validation before installing a registry.
        let mut row = bot_ready_row(&files);
        row["bot_population"] = json!(bot_population(&files, "synthetic_home_0"));
        assert_eq!(
            bot_base_engine(&files)
                .with_match_profiles(Registry::load(bot_manifest(&files, row)).unwrap())
                .err(),
            Some("bot_population_map_profile_mismatch")
        );

        // A worker-wide default fills rows without their own total.
        let mut row = bot_ready_row(&files);
        row.as_object_mut().unwrap().remove("bot_fill_total");
        let mut registry = Registry::load(bot_manifest(&files, row)).unwrap();
        registry.set_default_bot_fill_total(2).unwrap();
        let mut engine = bot_base_engine(&files)
            .with_match_profiles(registry)
            .unwrap();
        assert!(select(&mut engine, "formation-default", "bots").ok);
        assert!(engine.bot_registry.enabled());
        assert_eq!(
            files.registry().set_default_bot_fill_total(2),
            Err("bot_fill_total_requires_profile_bot_population")
        );
    }

    #[test]
    fn profile_bot_settings_are_bound_to_a_population_and_supported_scope() {
        let files = Files::new();
        let load_error = |row: Value| {
            Registry::load(bot_manifest(&files, row))
                .err()
                .unwrap()
                .to_string()
        };
        assert_eq!(
            load_error(json!({"bot_fill_total": 2})),
            "match profile bots: match_profile_bot_settings_require_population"
        );
        assert_eq!(
            load_error(json!({"bot_kits": files.write("kits.json", json!({}))})),
            "match profile bots: match_profile_bot_settings_require_population"
        );
        let kits = files.write("kits.json", json!({"format":"mag_bot_kits_v1"}));
        let mut row = bot_ready_row(&files);
        row["bot_kits"] = json!(kits);
        assert_eq!(load_error(row), "match profile bots: invalid_bot_kits");
        // A well-formed catalog is still checked against the worker's items.
        let kits = files.write("kits.json", crate::bot_kits::tests::document());
        let mut row = bot_ready_row(&files);
        row["bot_kits"] = json!(kits);
        let registry = Registry::load(bot_manifest(&files, row)).unwrap();
        assert_eq!(
            bot_base_engine(&files).with_match_profiles(registry).err(),
            Some("bot_kits_require_retail_armory")
        );
        let mut row = bot_ready_row(&files);
        row["bot_resupply_approach_policy"] = json!(files.write("approach.json", json!({})));
        assert_eq!(
            load_error(row),
            "match profile bots: bot_resupply_approach_requires_provider_catalog"
        );
        let regional = files.write(
            "regional.json",
            json!({
                "format":"mag_bot_population_v1","map_name":"synthetic_home_1","regional_team":0,
                "slots":[{"team":0,"position":{"x":2.,"y":0.,"z":2.}}]
            }),
        );
        let mut row = bot_ready_row(&files);
        row["bot_population"] = json!(regional);
        assert!(load_error(row).starts_with("match profile bots: "));
        // Global populations stay refused: they belong to one map.
        let global: crate::bot_registry::BotPopulation = serde_json::from_slice(
            &std::fs::read(bot_population(&files, "synthetic_home_1")).unwrap(),
        )
        .unwrap();
        let registry = Registry::load(bot_manifest(&files, bot_ready_row(&files))).unwrap();
        assert_eq!(
            bot_base_engine(&files)
                .with_match_profiles(registry)
                .unwrap()
                .with_bot_population(global, 2)
                .err(),
            Some("match_profiles_unsupported_world_extras")
        );
    }

    #[test]
    fn terminal_selection_archives_old_members_and_failure_leaves_them_live() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        assert!(reserve(&mut engine).ok);
        let old_match = engine.reward_match_id.clone().unwrap();
        let mut next = engine.round.clone();
        next.scores = Some([0, 1000].into());
        next.outcome = Some(match_flow::Outcome {
            winner: 1,
            major: true,
            deadline: Duration::from_secs(5),
            finalized: false,
        });
        engine
            .commit_round_update(next, vec![], vec![], Duration::from_secs(2), 2)
            .unwrap();
        let max = engine.max_log;
        engine.max_log = engine.written;
        assert_eq!(
            select(&mut engine, "formation-2", "p-1-0-2")
                .error
                .as_deref(),
            Some("log_limit_reached")
        );
        assert!(engine.results_cohorts.is_empty());
        assert!(engine.active.is_some());
        assert_eq!(
            engine.selected_match.as_ref().unwrap().formation_id,
            "formation-1"
        );
        engine.max_log = max;
        engine.failed = false;
        assert!(select(&mut engine, "formation-2", "p-1-0-2").ok);
        assert!(engine.active.is_none() && engine.peers.is_empty());
        assert_eq!(engine.results_cohorts[&old_match].actors.len(), 1);
        assert!(engine.round.outcome.is_none());
        assert!(reserve_id(&mut engine, "synthetic-fresh-profile-reservation").ok);
        assert_eq!(engine.active.as_ref().unwrap().match_experience, 0);
        assert_eq!(
            select(&mut engine, "formation-1", "p-0-0-1")
                .error
                .as_deref(),
            Some("match_formation_retired")
        );
    }

    #[test]
    fn pending_rewards_survive_idle_switch_without_blocking_next_cohort() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        let reward = progression::RewardEvent {
            match_id: "synthetic-match".into(),
            reward_id: "synthetic-reward".into(),
            reservation_id: "synthetic-reservation-0001".into(),
            world_id: 7,
            player_id: 0,
            account_id: "synthetic-account".into(),
            character_id: 4,
            kind: progression::RewardKind::EnemyKilled,
            units: 1,
            leadership: None,
            frago: None,
        };
        engine.commit_rewards(vec![reward.clone()]);
        assert!(select(&mut engine, "formation-2", "p-1-0-2").ok);
        assert_eq!(engine.pending_reward_batch(), [reward]);
        assert_eq!(
            engine.selected_match.as_ref().unwrap().formation_id,
            "formation-2"
        );
    }

    #[test]
    fn expiry_retires_selection_and_reservation_and_preserves_selection_receipt() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 100_000);
        assert!(select(&mut engine, "formation-1", "p-0-0-1").ok);
        assert!(reserve(&mut engine).ok);
        engine.active.as_mut().unwrap().pending_loadout_selection =
            Some(loadout_selection::CommittedLoadoutSelection {
                layout_revision: 0,
                selection_id: "synthetic-selection".into(),
                reservation_id: "synthetic-reservation-0001".into(),
                world_id: 7,
                player_id: 0,
                account_id: "synthetic-account".into(),
                character_id: 4,
                revision: 1,
                inventory_index: 0,
            });
        engine
            .expire_world_peers(Duration::from_secs(121), 122)
            .unwrap();
        assert!(engine.active.is_none() && engine.peers.is_empty());
        assert!(engine.selected_match.is_none());
        assert!(engine.retired_formations.contains("formation-1"));
        assert!(
            engine
                .released_reservations
                .contains("synthetic-reservation-0001")
        );
        assert_eq!(engine.pending_loadout_selections().len(), 1);
        assert!(select(&mut engine, "formation-2", "p-1-0-2").ok);
        assert_eq!(engine.pending_loadout_selections().len(), 1);
    }

    #[test]
    fn loaded_world_resources_are_source_bound_and_removed_by_resource_less_switch() {
        let files = Files::new();
        let spawn = files.spawns(0, 0, 1);
        let catalog = spawn_catalog::SpawnCatalog::load(&spawn).unwrap();
        let collision = files.write("collision.json", json!({"format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":"synthetic_home_1","build":"synthetic","coverage":"provisional","provenance":["SYNTHETIC floor"],"unknowns":["Not a game map"]},
            "instances":[{"id":"floor","vertices_xyz":[[0.,0.,0.],[4.,0.,0.],[0.,0.,4.]],"triangles":[[0,2,1]]}]}));
        let damage = files.write("damage-good.json", json!({"schema_version":1,"application_id":20231,"map_name":"synthetic_home_1","game_type":0,"friendly_fire_multiplier":0.5,"provenance":{"source":"synthetic","spawn_catalog_sha256":catalog.source_sha256().unwrap()}}));
        let registry = Registry::load(files.write("worlds.json", json!({"format":"mag_match_profiles_v1","profiles":[
            {"profile_id":"with-world","spawn_catalog":spawn,"collision_world":collision,"character_damage_rules":damage},
            {"profile_id":"without-world","spawn_catalog":files.spawns(1,0,2)}]}))).unwrap();
        let mut engine = engine(&files, Vec::new(), 100_000);
        engine.match_profiles = Some(registry);
        assert!(select(&mut engine, "formation-1", "with-world").ok);
        assert!(engine.collision_world.is_some());
        assert_eq!(
            engine
                .character_damage_rules
                .as_ref()
                .unwrap()
                .friendly_fire_multiplier(),
            0.5
        );
        assert!(select(&mut engine, "formation-2", "without-world").ok);
        assert!(engine.collision_world.is_none() && engine.character_damage_rules.is_none());
    }

    #[test]
    fn collision_coverage_sidecar_binds_to_the_profile_world_and_covers_its_navmesh() {
        use sha2::Digest;
        let files = Files::new();
        let spawn = files.spawns(0, 0, 1);
        let collision = files.write("collision.json", json!({"format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":"synthetic_home_1","build":"synthetic","coverage":"provisional","provenance":["SYNTHETIC floor"],"unknowns":["Not a game map"]},
            "instances":[{"id":"floor","vertices_xyz":[[0.,0.,0.],[10.,0.,0.],[10.,0.,10.],[0.,0.,10.]],"triangles":[[0,2,1],[0,3,2]]}]}));
        let world_sha256 = navmesh::sha256(&std::fs::read(&collision).unwrap());
        let region = crate::collision::PhysicsRegion {
            min: [0., -3., 0.],
            max: [10., 3., 10.],
            ground_verified: true,
            obstacles_verified: true,
            provenance: vec!["SYNTHETIC assertion".into()],
        };
        let sidecar = |world: &str| {
            json!({"format":"mag_collision_coverage_v1","map_name":"synthetic_home_1",
                "world_sha256":world,"basis":"operator_assertion","provenance":["SYNTHETIC"],
                "physics_regions":[region]})
        };
        let coverage = files.write("coverage.json", sidecar(&world_sha256));
        let foreign = files.write("foreign.json", sidecar(&"f".repeat(64)));
        let vertices: Vec<[f32; 3]> =
            vec![[0., 0., 0.], [10., 0., 0.], [10., 0., 10.], [0., 0., 10.]];
        let triangles: Vec<[u32; 3]> = vec![[0, 2, 1], [0, 3, 2]];
        let mut geometry = sha2::Sha256::new();
        geometry.update(b"MAG-NAV-GEOMETRY-v1\0");
        geometry.update(4u32.to_le_bytes());
        geometry.update(2u32.to_le_bytes());
        for value in vertices.iter().flatten() {
            geometry.update(value.to_le_bytes());
        }
        for value in triangles.iter().flatten() {
            geometry.update(value.to_le_bytes());
        }
        let artifact = navmesh::bake(navmesh::BakeInput {
            format: "mag_navmesh_bake_input_v1".into(),
            map_name: "synthetic_home_1".into(),
            world_sha256: world_sha256.clone(),
            geometry_sha256: format!("{:x}", geometry.finalize()),
            bounds: navmesh::Bounds {
                min: region.min,
                max: region.max,
            },
            physics_regions: vec![region.clone()],
            vertices,
            triangles,
        })
        .unwrap();
        let mesh = files.write("mesh.json", serde_json::to_value(&artifact).unwrap());
        let load = |name: &str, row: Value| {
            Registry::load(files.write(
                name,
                json!({"format":"mag_match_profiles_v1","profiles":[row]}),
            ))
        };
        let row = json!({"profile_id":"covered","spawn_catalog":spawn,
            "collision_world":collision,"navmesh_world":mesh});
        assert_eq!(
            load("uncovered.json", row.clone())
                .err()
                .unwrap()
                .to_string(),
            "navmesh_geometry_coverage_unknown"
        );
        let mut wrong = row.clone();
        wrong["collision_coverage"] = json!(foreign);
        assert_eq!(
            load("foreign-profiles.json", wrong)
                .err()
                .unwrap()
                .to_string(),
            "collision_coverage_world_mismatch"
        );
        let orphan =
            json!({"profile_id":"covered","spawn_catalog":spawn,"collision_coverage":coverage});
        assert_eq!(
            load("orphan.json", orphan).err().unwrap().to_string(),
            "match_profile_collision_coverage_requires_collision"
        );
        let mut covered = row;
        covered["collision_coverage"] = json!(coverage);
        let registry = load("covered.json", covered.clone()).unwrap();
        let world = registry.profiles["covered"].collision.as_ref().unwrap();
        assert_eq!(world.source_sha256(), world_sha256);
        assert!(world.metadata().physics_regions.is_empty());
        assert_eq!(
            world.coverage_sidecar().unwrap().world_sha256(),
            world_sha256
        );
        assert!(registry.profiles["covered"].navmesh.is_some());

        // Two sides of one map name the same mesh, world and body: one load.
        let mut twin = covered.clone();
        twin["profile_id"] = json!("covered-twin");
        let shared = Registry::load(files.write(
            "shared.json",
            json!({"format":"mag_match_profiles_v1","profiles":[covered, twin]}),
        ))
        .unwrap();
        assert!(Arc::ptr_eq(
            shared.profiles["covered"].navmesh.as_ref().unwrap(),
            shared.profiles["covered-twin"].navmesh.as_ref().unwrap()
        ));

        // A mesh baked from another world: the world is read against the
        // digest the mesh records, and the error names the file and both.
        let mut stranger = artifact.clone();
        stranger.world_sha256 = "e".repeat(64);
        let stranger = files.write("stranger.json", serde_json::to_value(&stranger).unwrap());
        let error = load(
            "stranger-profiles.json",
            json!({"profile_id":"covered","spawn_catalog":spawn,
                "collision_world":collision,"navmesh_world":stranger}),
        )
        .err()
        .unwrap()
        .to_string();
        assert!(
            error.starts_with(&format!(
                "collision_world_hash_mismatch: {}: expected sha256 {}, read sha256 {world_sha256}",
                collision.display(),
                "e".repeat(64)
            )),
            "{error}"
        );
    }

    #[test]
    fn disk_writer_failure_never_installs_or_acknowledges_selection() {
        struct BrokenWriter;
        impl Write for BrokenWriter {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("synthetic disk failure"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let files = Files::new();
        let mut engine = engine(&files, BrokenWriter, 100_000);
        let response = select(&mut engine, "formation-1", "p-1-0-2");
        assert_eq!(response.error.as_deref(), Some("recorder_unavailable"));
        assert!(response.selected_match.is_none() && engine.selected_match.is_none());
        assert_eq!(engine.map_name(), "synthetic_home_1");
        assert_eq!(
            reserve(&mut engine).error.as_deref(),
            Some("match_profile_not_selected")
        );
    }

    #[test]
    fn portable_registry_uses_moved_manifest_directory_for_relative_paths() {
        let files = Files::new();
        let original = files.0.join("prepared");
        let moved = files.0.join("installed");
        std::fs::create_dir_all(original.join("catalogs")).unwrap();
        std::fs::rename(files.spawns(0, 0, 1), original.join("catalogs/spawns.json")).unwrap();
        let save = |directory: &Path, spawn: &str| {
            let path = directory.join("profiles.json");
            std::fs::write(
                &path,
                json!({"format":"mag_match_profiles_v1","profiles":[
                {"profile_id":"invented","spawn_catalog":spawn}]})
                .to_string(),
            )
            .unwrap();
            path
        };
        save(&original, "catalogs/spawns.json");
        std::fs::rename(&original, &moved).unwrap();
        let loaded = Registry::load(moved.join("profiles.json")).unwrap();
        assert_eq!(loaded.summaries()[0].profile_id, "invented");

        std::fs::copy(
            moved.join("catalogs/spawns.json"),
            files.0.join("outside.json"),
        )
        .unwrap();
        for rejected in ["../outside.json", "", "catalogs/missing.json"] {
            assert!(
                Registry::load(save(&moved, rejected)).is_err(),
                "{rejected:?}"
            );
        }
    }

    #[test]
    fn manifest_rejects_duplicates_missing_sources_and_incoherent_worlds() {
        let files = Files::new();
        let spawn = files.spawns(0, 0, 1);
        let row = json!({"profile_id":"profile","spawn_catalog":spawn});
        assert!(
            Registry::load(files.write(
                "duplicate.json",
                json!({"format":"mag_match_profiles_v1","profiles":[row.clone(),row.clone()]})
            ))
            .is_err()
        );
        assert!(Registry::load(files.write("relative.json", json!({"format":"mag_match_profiles_v1","profiles":[{"profile_id":"profile","spawn_catalog":"relative.json"}]}))).is_err());
        assert!(Registry::load(files.write("missing.json", json!({"format":"mag_match_profiles_v1","profiles":[{"profile_id":"profile","spawn_catalog":files.0.join("missing-source.json")}]}))).is_err());
        let damage = files.write("damage.json", json!({"schema_version":1,"application_id":20231,"map_name":"synthetic_home_1","game_type":0,"friendly_fire_multiplier":1.,"provenance":{"source":"synthetic","spawn_catalog_sha256":"0".repeat(64)}}));
        let mut wrong = row.clone();
        wrong["character_damage_rules"] = json!(damage);
        assert!(
            Registry::load(files.write(
                "bad-damage.json",
                json!({"format":"mag_match_profiles_v1","profiles":[wrong]})
            ))
            .is_err()
        );
        let mut wrong = row;
        wrong["navmesh_world"] = json!(files.0.join("mesh.json"));
        assert!(
            Registry::load(files.write(
                "bad-navmesh.json",
                json!({"format":"mag_match_profiles_v1","profiles":[wrong]})
            ))
            .is_err()
        );
    }

    /// A Sabotage row whose objective catalog names `elf`, optionally beside a
    /// plain game-type-1 row that has no gameplay configuration.
    fn smoke_registry(files: &Files, elf: &str, plain_acquisition: bool) -> Registry {
        let spawns = files.write("smoke-sabotage-spawns.json", json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC smoke registry",
            "active":{"map_name":"synthetic_home_1","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":0,"auto_assign_teams":true,"team_capacity":1,"squad_capacity":1,"attacking_faction":0,"has_bunkers":false,"has_objectives":true},
            "maps":[{"name":"synthetic_home_1","owner_faction":1,"spawn_count":1,
                "locations":[{"index":0,"token":7,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}],
                "squads":[{"index":0,"team":0,"platoon":0,"squad":0,"faction":null,"available":[0],"default_spawn":0},
                {"index":16,"team":1,"platoon":0,"squad":0,"faction":1,"available":[0],"default_spawn":0}]}]
        }));
        let squads: Vec<_> = (0..8)
            .map(|slot| {
                json!({
                    "team": slot / 4, "squad_index": slot / 4 * 16 + slot % 4,
                    "initial_objective_index": 117,
                    "authored_objectives": [{"object_index": 117, "order": 1}]
                })
            })
            .collect();
        let objectives = files.write("smoke-sabotage-objectives.json", json!({
            "schema_version": 1, "format": "mag_retail_objective_catalog",
            "application_id": 20231, "protocol": crate::protocol::ProtocolInfo::RETAIL_PROTOCOL,
            "game_type": 0, "map_name": "synthetic_home_1", "entity_family": 12, "network_type": 12,
            "source": {
                "authored_catalog_sha256": "0".repeat(64), "binding_capture_sha256": "1".repeat(64),
                "startup_proof_sha256": "2".repeat(64), "source_image_sha256": elf,
                "capture_qualification": "bounded_concurrent_token_slot_capture"
            },
            "objects": [{"token": "0x76543210", "object_index": 117, "initial_state": 1}],
            "squads": squads
        }));
        let mut rows = vec![
            json!({"profile_id":"sabotage","spawn_catalog":spawns,"objective_catalog":objectives}),
        ];
        if plain_acquisition {
            rows.push(json!({"profile_id":"acquisition","spawn_catalog":files.spawns(1, 0, 1)}));
        }
        Registry::load(files.write(
            "smoke-manifest.json",
            json!({"format":"mag_match_profiles_v1","profiles":rows}),
        ))
        .unwrap()
    }

    /// The Acquisition fixture row, plus a Domination row built from the
    /// synthetic Domination world, both bound to the retail executable.
    fn add_smoke_gameplay_profiles<W: Write>(engine: &mut Engine<W>, elf: &str) {
        add_gameplay_profile(engine);
        let fixture = crate::domination_gameplay_engine::tests::structural_repair::repair_fixture();
        let profiles = &mut engine.match_profiles.as_mut().unwrap().profiles;
        let mut domination = profiles.remove("acquisition-world").unwrap();
        domination.summary.profile_id = "domination-world".into();
        domination.summary.game_type = 2;
        domination.acquisition = None;
        domination.objectives = fixture.objective_catalog.clone();
        domination.domination = fixture.domination_gameplay.clone();
        profiles.insert("domination-world".into(), domination);
        add_gameplay_profile(engine);
        for profile in engine
            .match_profiles
            .as_mut()
            .unwrap()
            .profiles
            .values_mut()
        {
            profile.objectives = profile
                .objectives
                .take()
                .map(|catalog| catalog.with_source_image(elf));
        }
    }

    #[test]
    fn one_worker_smoke_flag_reaches_every_mode_on_selection() {
        use crate::smoke_grenades::tests::{
            SYNTHETIC_ELF, synthetic_item_id, synthetic_rules_and_items,
        };
        let files = Files::new();
        let (rules, items) = synthetic_rules_and_items();
        let mut engine = base_engine(&files, Vec::new(), 100_000)
            .with_match_profiles(smoke_registry(&files, SYNTHETIC_ELF, false))
            .unwrap();
        add_smoke_gameplay_profiles(&mut engine, SYNTHETIC_ELF);
        let registry = engine.match_profiles.as_mut().unwrap();
        registry.set_smoke_grenade_rules(Arc::from(rules)).unwrap();
        registry.bind_smoke_grenades(&items).unwrap();
        let bound: BTreeMap<_, _> = registry
            .profiles
            .iter()
            .map(|(id, profile)| {
                (
                    id.clone(),
                    Arc::clone(profile.smoke_grenades.as_ref().unwrap()),
                )
            })
            .collect();
        assert_eq!(
            bound.keys().map(String::as_str).collect::<Vec<_>>(),
            ["acquisition-world", "domination-world", "sabotage"]
        );

        for (formation, profile, mode) in [
            ("smoke-sabotage", "sabotage", 0),
            ("smoke-acquisition", "acquisition-world", 1),
            ("smoke-sabotage-again", "sabotage", 0),
        ] {
            let selected = select(&mut engine, formation, profile);
            assert!(selected.ok, "{profile}: {:?}", selected.error);
            assert_eq!(engine.match_profile().game_type, mode);
            assert!(Arc::ptr_eq(
                engine.smoke_grenades.as_ref().unwrap(),
                &bound[profile]
            ));
            for faction in 0..3 {
                let throw = engine
                    .grenade_parameters(faction, synthetic_item_id(faction))
                    .expect("every mode throws the stock smoke");
                assert_eq!(
                    (
                        throw.fuse_ms,
                        throw.authored_lifetime_ms,
                        throw.initial_count
                    ),
                    (2000, 9000, 2)
                );
                assert_eq!(throw.damage.character, 0.0);
            }
        }
        // The same install gate a fixed worker uses accepts each mode's catalog.
        let domination =
            crate::domination_gameplay_engine::tests::structural_repair::repair_fixture();
        assert_eq!(domination.match_profile().game_type, 2);
        assert!(
            domination
                .with_smoke_grenades(Arc::clone(&bound["domination-world"]))
                .is_ok()
        );
        assert!(
            base_engine(&files, Vec::new(), 100_000)
                .with_smoke_grenades(Arc::clone(&bound["sabotage"]))
                .is_ok()
        );
    }

    #[test]
    fn worker_smoke_flag_binds_through_the_registry_install() {
        use crate::smoke_grenades::tests::{SYNTHETIC_ELF, synthetic_rules_and_items};
        let files = Files::new();
        let (rules, items) = synthetic_rules_and_items();
        let mut registry = smoke_registry(&files, SYNTHETIC_ELF, false);
        registry.set_smoke_grenade_rules(Arc::from(rules)).unwrap();
        let mut engine = base_engine(&files, Vec::new(), 100_000);
        engine.item_catalog = Arc::new(items);
        let engine = engine.with_match_profiles(registry).unwrap();
        assert!(engine.match_profiles.as_ref().unwrap().has_smoke_grenades());
        // Without the flag no profile has smoke, whatever its mode.
        let mut engine = engine_without_smoke(&files);
        add_smoke_gameplay_profiles(&mut engine, SYNTHETIC_ELF);
        let registry = engine.match_profiles.as_mut().unwrap();
        registry
            .bind_smoke_grenades(&synthetic_rules_and_items().1)
            .unwrap();
        assert!(!registry.has_smoke_grenades());
    }

    fn engine_without_smoke(files: &Files) -> Engine<Vec<u8>> {
        base_engine(files, Vec::new(), 100_000)
            .with_match_profiles(smoke_registry(
                files,
                crate::smoke_grenades::tests::SYNTHETIC_ELF,
                false,
            ))
            .unwrap()
    }

    #[test]
    fn worker_smoke_flag_refuses_profiles_it_cannot_bind() {
        use crate::smoke_grenades::tests::{SYNTHETIC_ELF, synthetic_rules_and_items};
        let files = Files::new();
        let (rules, items) = synthetic_rules_and_items();
        let rules: Arc<[u8]> = Arc::from(rules);

        // One worker-wide source; a second is a conflict, not a replacement.
        let mut registry = smoke_registry(&files, SYNTHETIC_ELF, false);
        registry
            .set_smoke_grenade_rules(Arc::clone(&rules))
            .unwrap();
        assert_eq!(
            registry.set_smoke_grenade_rules(Arc::from(&b"other"[..])),
            Err("smoke_grenade_source_conflict")
        );
        assert!(Arc::ptr_eq(
            registry.smoke_grenade_rules.as_ref().unwrap(),
            &rules
        ));

        // Every profile binds to its own objective catalog's executable.
        let mut registry = files.registry();
        registry
            .set_smoke_grenade_rules(Arc::clone(&rules))
            .unwrap();
        assert_eq!(
            registry.bind_smoke_grenades(&items),
            Err("smoke_grenade_objectives_required")
        );
        // A game-type-1 row without Acquisition gameplay cannot carry smoke.
        let mut registry = smoke_registry(&files, SYNTHETIC_ELF, true);
        registry
            .set_smoke_grenade_rules(Arc::clone(&rules))
            .unwrap();
        assert_eq!(
            registry.bind_smoke_grenades(&items),
            Err("smoke_grenade_mode_required")
        );
        let mut registry = smoke_registry(&files, &"3".repeat(64), false);
        registry
            .set_smoke_grenade_rules(Arc::clone(&rules))
            .unwrap();
        assert_eq!(
            registry.bind_smoke_grenades(&items),
            Err("smoke_grenade_source_mismatch")
        );
        let mut registry = smoke_registry(&files, SYNTHETIC_ELF, false);
        registry
            .set_smoke_grenade_rules(Arc::from(&b"{}"[..]))
            .unwrap();
        assert_eq!(
            registry.bind_smoke_grenades(&items),
            Err("invalid_smoke_grenade_rules")
        );
        assert!(!registry.has_smoke_grenades());

        // A base world carrying fixed-profile smoke cannot become a registry.
        let catalog =
            crate::smoke_grenades::Catalog::from_bytes(&rules, &items, SYNTHETIC_ELF).unwrap();
        let mut registry = smoke_registry(&files, SYNTHETIC_ELF, false);
        registry.set_smoke_grenade_rules(rules).unwrap();
        let mut fixed = base_engine(&files, Vec::new(), 100_000);
        fixed.item_catalog = Arc::new(items);
        let fixed = fixed.with_smoke_grenades(Arc::new(catalog)).unwrap();
        assert_eq!(
            fixed.with_match_profiles(registry).err(),
            Some("match_profiles_require_idle_explicit_retail_engine")
        );
    }

    /// Two-team bridge output recorded before the team count existed. Every
    /// line must stay byte-identical (docs/three-team-design.md, Test plan).
    fn bridge_lines(engine: &Engine<Vec<u8>>, op: &str) -> Vec<String> {
        String::from_utf8(engine.writer.clone())
            .unwrap()
            .lines()
            .filter(|line| line.contains(&format!("\"op\":\"{op}\"")))
            .map(str::to_owned)
            .collect()
    }
    #[test]
    fn golden_two_team_bridge_output_is_unchanged() {
        let profiles = |hello: &str| hello[hello.find("\"match_profiles\":").unwrap()..].to_owned();
        let files = Files::new();
        let engine = party_worker(&files, true);
        let hello = serde_json::to_string(&engine.describe_worker("hello".into(), false)).unwrap();
        assert_eq!(
            profiles(&hello),
            r#""match_profiles":[{"profile_id":"party-profile","game_type":0,"attacking_faction":0,"defending_faction":1,"maximum_players":8,"team_capacity":4,"squad_capacity":2,"squad_counts":[2,2]}]}"#
        );
        let mut engine = self::engine(&files, Vec::new(), 1_000_000);
        let hello = serde_json::to_string(&engine.describe_worker("hello".into(), false)).unwrap();
        assert_eq!(
            profiles(&hello),
            concat!(
                r#""match_profiles":[{"profile_id":"p-0-0-1","game_type":0,"attacking_faction":0,"defending_faction":1,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-0-0-2","game_type":0,"attacking_faction":0,"defending_faction":2,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-0-1-0","game_type":0,"attacking_faction":1,"defending_faction":0,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-0-1-2","game_type":0,"attacking_faction":1,"defending_faction":2,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-0-2-0","game_type":0,"attacking_faction":2,"defending_faction":0,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-0-2-1","game_type":0,"attacking_faction":2,"defending_faction":1,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-1-0-1","game_type":1,"attacking_faction":0,"defending_faction":1,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-1-0-2","game_type":1,"attacking_faction":0,"defending_faction":2,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-1-1-0","game_type":1,"attacking_faction":1,"defending_faction":0,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-1-1-2","game_type":1,"attacking_faction":1,"defending_faction":2,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-1-2-0","game_type":1,"attacking_faction":2,"defending_faction":0,"maximum_players":2,"team_capacity":1},"#,
                r#"{"profile_id":"p-1-2-1","game_type":1,"attacking_faction":2,"defending_faction":1,"maximum_players":2,"team_capacity":1}]}"#
            )
        );
        assert!(select(&mut engine, "formation-golden", "p-1-2-0").ok);
        let configured = engine.handle(
            Request::ConfigureMatch {
                v: BRIDGE_VERSION,
                request_id: "configure".into(),
                minimum_players: 2,
                minimum_players_per_team: [1, 1].into(),
                maximum_players: 2,
                application_id: 20231,
                protocol: None,
            },
            Duration::ZERO,
            1,
        );
        assert!(configured.ok, "{:?}", configured.error);
        assert_eq!(
            bridge_lines(&engine, "match_profile_selected"),
            [
                r#"{"character_weapons":{"frag_blast":null,"infantry_rockets":null},"op":"match_profile_selected","selected_match":{"attacking_faction":2,"defending_faction":0,"formation_id":"formation-golden","game_type":1,"profile_id":"p-1-2-0"},"sequence":1,"unix_seconds":1}"#
            ]
        );
        assert_eq!(
            bridge_lines(&engine, "match_configured"),
            [
                r#"{"application_id":20231,"header_bits":148,"inventory_item_bits":12,"maximum_players":2,"minimum_players":2,"minimum_players_per_team":[1,1],"object_type_bits":20,"op":"match_configured","sequence":2,"stat_encoding":"unsigned_continuation_u32","unix_seconds":1}"#
            ]
        );
        // The typed selection still serialises in its declared field order.
        assert_eq!(
            serde_json::to_string(engine.selected_match.as_ref().unwrap()).unwrap(),
            r#"{"formation_id":"formation-golden","profile_id":"p-1-2-0","game_type":1,"attacking_faction":2,"defending_faction":0}"#
        );
    }

    /// A synthetic Escalation catalog: three teams of `squads` eight-member
    /// squads, team i playing `factions[i]`, on a map whose home is `owner`.
    fn escalation_catalog(factions: [u8; 3], owner: u8, team: usize, squads: usize) -> Value {
        let squads: Vec<_> = (0..3_usize)
            .flat_map(|side| (0..squads).map(move |k| (side, k)))
            .map(|(side, k)| {
                json!({"index":side * 16 + k,"team":side,"platoon":k / 4,"squad":k % 4,
                    "faction":factions[side],"available":[0],"default_spawn":0})
            })
            .collect();
        json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC escalation",
            "active":{"map_name":"synthetic_escalation","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":4,"auto_assign_teams":true,"team_capacity":team,"squad_capacity":8,
                "factions":factions,"spawn_wave_ms":[20000,20000,20000],
                "initial_spawn_delay_ms":[15000,15000,15000],"maximum_points":[800,800,800],
                "has_bunkers":false,"has_objectives":false},
            "maps":[{"name":"synthetic_escalation","owner_faction":owner,"spawn_count":1,
                "locations":[{"index":0,"token":7,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}],
                "squads":squads}]
        })
    }
    fn escalation_registry(files: &Files, catalog: Value) -> io::Result<Registry> {
        let path = files.write("escalation-spawns.json", catalog);
        Registry::load(files.write(
            "escalation-profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[
                {"profile_id":"escalation-synthetic","spawn_catalog":path},
                {"profile_id":"sabotage","spawn_catalog":files.spawns(0, 0, 1)}
            ]}),
        ))
    }
    fn configure_teams(
        engine: &mut Engine<Vec<u8>>,
        minimum: usize,
        teams: PerTeam<usize>,
        protocol: Option<u32>,
    ) -> Response {
        engine.handle(
            Request::ConfigureMatch {
                v: BRIDGE_VERSION,
                request_id: "configure".into(),
                minimum_players: minimum,
                minimum_players_per_team: teams,
                maximum_players: 32,
                application_id: 20231,
                protocol,
            },
            Duration::ZERO,
            1,
        )
    }

    #[test]
    fn three_faction_profile_rows_replace_the_pair_and_advertise_the_capability() {
        let files = Files::new();
        // Team slots are the level's; factions are the match's choice per slot.
        let registry =
            escalation_registry(&files, escalation_catalog([1, 0, 2], 0, 32, 4)).unwrap();
        assert!(registry.has_three_faction_profiles());
        assert!(registry.has_large_world());
        let mut engine = base_engine(&files, Vec::new(), 1_000_000)
            .with_match_profiles(registry)
            .unwrap();
        let hello = serde_json::to_string(&engine.describe_worker("hello".into(), false)).unwrap();
        assert!(hello.contains(&format!("\"{}\"", teams::THREE_FACTION_PROFILES_CAPABILITY)));
        assert!(hello.contains(concat!(
            r#"{"profile_id":"escalation-synthetic","game_type":4,"factions":[1,0,2],"owner_faction":0,"#,
            r#""maximum_players":96,"team_capacity":32,"human_capacity":32,"human_team_capacity":16}"#
        )));
        // The two-faction row beside it is unchanged.
        assert!(hello.contains(
            r#"{"profile_id":"sabotage","game_type":0,"attacking_faction":0,"defending_faction":1,"maximum_players":2,"team_capacity":1}"#
        ));
        let party = engine.match_profiles.as_ref().unwrap().party_summaries();
        assert_eq!(party[0].squad_counts, Some(PerTeam::from([4, 4, 4])));
        assert_eq!(party[0].team_factions(), Some(PerTeam::from([1, 0, 2])));
        assert_eq!(party[1].team_factions(), Some(PerTeam::from([0, 1])));

        // Selection carries the same choice and sizes the world for three teams.
        assert!(select(&mut engine, "formation-escalation", "escalation-synthetic").ok);
        let line = bridge_lines(&engine, "match_profile_selected")
            .pop()
            .unwrap();
        assert!(line.contains(
            r#""selected_match":{"factions":[1,0,2],"formation_id":"formation-escalation","game_type":4,"owner_faction":0,"profile_id":"escalation-synthetic"}"#
        ));
        assert_eq!(engine.team_count(), TeamCount::THREE);
        assert_eq!(engine.team_waves.team_count(), TeamCount::THREE);
        assert!(engine.team_waves.iter().all(Option::is_none));
        assert_eq!(engine.admission_capacity(), 96);
        assert_eq!(engine.maximum_players, 32);
        assert_eq!(engine.human_team_capacity(), 16);
        assert_eq!(
            (engine.minimum_players, engine.minimum_players_per_team),
            (3, PerTeam::from([1, 1, 1]))
        );
        let policy = engine.match_profile();
        assert_eq!(
            (0..4)
                .map(|team| policy.faction_of(team))
                .collect::<Vec<_>>(),
            [Some(1), Some(0), Some(2), None]
        );
        assert_eq!(policy.owner_faction, 0);
        assert_eq!(policy.maximum_points, [800, 800, 800]);

        // Selecting the two-team row returns every team-sized value to two.
        assert!(select(&mut engine, "formation-sabotage", "sabotage").ok);
        assert_eq!(engine.team_count(), TeamCount::TWO);
        assert_eq!(engine.team_waves.team_count(), TeamCount::TWO);
        assert_eq!(engine.minimum_players_per_team, [1, 1]);
    }

    #[test]
    fn three_teams_configure_only_for_escalation_on_1793() {
        let files = Files::new();
        let registry =
            escalation_registry(&files, escalation_catalog([0, 1, 2], 2, 32, 4)).unwrap();
        let mut engine = base_engine(&files, Vec::new(), 1_000_000)
            .with_match_profiles(registry)
            .unwrap();
        assert!(select(&mut engine, "formation-escalation", "escalation-synthetic").ok);
        // v1.0 (protocol 1740) never serves three teams, and says why.
        let refused = configure_teams(&mut engine, 3, [1, 1, 1].into(), None);
        assert_eq!(
            refused.error.as_deref(),
            Some("three_teams_require_escalation_1793_profile")
        );
        assert_eq!(
            bridge_lines(&engine, "gameplay_team_count_refused").len(),
            1
        );
        assert!(bridge_lines(&engine, "match_configured").is_empty());
        engine.enable_protocol_1793(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            protocol_v212::live::LiveConfig::default(),
        );
        // Two minima for a three-team world are refused, as are zeros without bots.
        assert_eq!(
            configure_teams(&mut engine, 2, [1, 1].into(), Some(1793))
                .error
                .as_deref(),
            Some("invalid_team_quorum")
        );
        assert_eq!(
            configure_teams(&mut engine, 2, [1, 0, 1].into(), Some(1793))
                .error
                .as_deref(),
            Some("match_profiles_require_two_human_sides")
        );
        assert_eq!(
            configure_teams(&mut engine, 3, [17, 1, 1].into(), Some(1793))
                .error
                .as_deref(),
            Some("invalid_team_quorum")
        );
        let configured = configure_teams(&mut engine, 3, [1, 1, 1].into(), Some(1793));
        assert!(configured.ok, "{:?}", configured.error);
        let line = bridge_lines(&engine, "match_configured").pop().unwrap();
        assert!(
            line.contains(r#""minimum_players_per_team":[1,1,1]"#),
            "{line}"
        );
        assert_eq!(engine.minimum_players_per_team, [1, 1, 1]);
    }

    /// `catalog` with one more spawn point, of kind `kind`, no squad uses.
    fn with_extra_point(mut catalog: Value, kind: &str) -> Value {
        let map = &mut catalog["maps"][0];
        let mut point = json!({"index":1,"token":8,"kind":kind,"active":false,
            "position":{"x":4.,"y":0.,"z":4.}});
        if kind == "parachute" {
            point["parachute"] = json!({"forward":[0.,0.,1.],"spacing_m":1.,"yaw":0});
        }
        map["spawn_count"] = json!(2);
        map["locations"].as_array_mut().unwrap().push(point);
        catalog
    }
    /// A 1793 world of one human per team.
    fn configure_212(engine: &mut Engine<Vec<u8>>) -> Response {
        let teams = engine.team_count();
        engine.handle(
            Request::ConfigureMatch {
                v: BRIDGE_VERSION,
                request_id: "configure".into(),
                minimum_players: teams.len(),
                minimum_players_per_team: PerTeam::filled(teams, 1),
                maximum_players: teams.len(),
                application_id: 20231,
                protocol: Some(1793),
            },
            Duration::ZERO,
            1,
        )
    }
    /// What the 2.12 GameInfo a new joiner's claim is answered with says about
    /// the level: its name, the asset faction byte and the vehicle spawn byte.
    /// The joiner leaves again.
    fn joins_212(engine: &mut Engine<Vec<u8>>, reservation: &str) -> (String, i8, u8) {
        use protocol_v212::first_match;
        let opt_in = protocol_v212::OptIn::from_value(Some("1")).unwrap();
        let reserved = reserve_id(engine, reservation);
        assert!(reserved.ok, "{:?}", reserved.error);
        let claim = first_match::ClaimReservation {
            np_identity: &[0x42; 36],
            clan: b"",
            public_key: b"pk",
            private_key: b"vk",
            symmetric_key: b"sk",
            voice_port_available: false,
            console_open_psid: first_match::ConsoleOpenPsid::from_bytes([7; 16]),
        }
        .encode(opt_in)
        .unwrap();
        let info = protocol::ProtocolInfo {
            protocol: 1793,
            build: 0,
        }
        .encode();
        let mut reply = Vec::new();
        for payload in [info, claim] {
            let response = engine.handle(
                Request::Event {
                    v: BRIDGE_VERSION,
                    request_id: "event".into(),
                    reservation_id: reservation.into(),
                    world_id: 7,
                    player_id: 0,
                    transport: Transport::Tcp,
                    direction: Direction::ClientToServer,
                    rt_type: 0x3d,
                    plugin_id: Some(1),
                    payload_hex: protocol::encode_hex(&payload),
                },
                Duration::ZERO,
                1,
            );
            assert!(response.ok, "{:?}", response.error);
            reply = response.messages;
        }
        let bytes = protocol::decode_hex(&reply[0].payload_hex);
        let level = first_match::GameInfo::decode(opt_in, &bytes)
            .unwrap()
            .level_name;
        let released = engine.handle(
            Request::Release {
                v: BRIDGE_VERSION,
                request_id: "release".into(),
                reservation_id: reservation.into(),
            },
            Duration::ZERO,
            1,
        );
        assert!(released.ok, "{:?}", released.error);
        // Message ID, name length and name, two u32 and three team factions.
        let assets = bytes[2 + 2 + level.len() + 8 + 3] as i8;
        (level, assets, *bytes.last().unwrap())
    }

    #[test]
    fn a_212_joiner_is_told_the_selected_levels_asset_faction_and_vehicle_spawns() {
        let files = Files::new();
        let two = |attacker, defender| -> Value {
            serde_json::from_slice(&std::fs::read(files.spawns(0, attacker, defender)).unwrap())
                .unwrap()
        };
        let three = |factions, owner| escalation_catalog(factions, owner, 32, 4);
        // Each row: level, catalog, kind of its extra point, and the asset
        // faction and vehicle spawn byte expected. Two teams send team 1's
        // faction; three send none, so that each keeps its own.
        let rows = [
            ("two-foot", two(0, 1), "on_foot", 1, 0),
            ("two-insertion", two(0, 2), "insertion", 2, 0),
            ("two-alternate", two(1, 0), "alternate", 0, 0),
            // Vehicle points and unused on-foot points both have this kind.
            ("two-unsupported", two(0, 1), "unsupported", 1, 0),
            ("two-vehicle", two(0, 2), "vehicle_passenger", 2, 1),
            ("two-bunker", two(1, 0), "bunker_passenger", 0, 1),
            ("two-drop", two(0, 1), "parachute", 1, 1),
            ("three-foot", three([1, 0, 2], 0), "alternate", -1, 0),
            (
                "three-vehicle",
                three([0, 2, 1], 2),
                "vehicle_passenger",
                -1,
                1,
            ),
            (
                "three-bunker",
                three([1, 2, 0], 1),
                "bunker_passenger",
                -1,
                1,
            ),
        ];
        let profiles: Vec<_> = rows
            .iter()
            .map(|(level, catalog, kind, ..)| {
                let mut catalog = with_extra_point(catalog.clone(), kind);
                catalog["maps"][0]["name"] = json!(level);
                catalog["active"]["map_name"] = json!(level);
                let path = files.write(&format!("{level}-spawns.json"), catalog);
                json!({"profile_id":level,"spawn_catalog":path})
            })
            .collect();
        let registry = Registry::load(files.write(
            "level-profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":profiles}),
        ))
        .unwrap();
        let mut engine = base_engine(&files, Vec::new(), 1_000_000)
            .with_match_profiles(registry)
            .unwrap();
        engine.enable_protocol_1793(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            protocol_v212::live::LiveConfig::default(),
        );
        // One worker plays every level in turn, so each value also has to
        // replace the one before it.
        for (order, (level, _, _, assets, vehicles)) in
            rows.iter().chain(rows.iter().rev()).enumerate()
        {
            assert!(select(&mut engine, &format!("formation-{order}"), level).ok);
            let configured = configure_212(&mut engine);
            assert!(configured.ok, "{level}: {:?}", configured.error);
            assert_eq!(
                joins_212(&mut engine, &format!("synthetic-reservation-{order:04}")),
                (level.to_string(), *assets, *vehicles),
                "{order}"
            );
        }
        // A joiner between a selection and its configuration is told the name
        // of the selected map, so the rest is that level's too.
        assert!(select(&mut engine, "formation-foot", "two-foot").ok);
        assert!(configure_212(&mut engine).ok);
        assert!(select(&mut engine, "formation-bunker", "two-bunker").ok);
        assert_eq!(
            joins_212(&mut engine, "synthetic-reservation-last"),
            ("two-bunker".into(), 0, 1)
        );
    }

    #[test]
    fn two_team_worlds_refuse_three_minima() {
        let files = Files::new();
        let mut engine = engine(&files, Vec::new(), 1_000_000);
        assert!(select(&mut engine, "formation-two", "p-0-0-1").ok);
        assert_eq!(
            configure_teams(&mut engine, 3, [1, 1, 1].into(), None)
                .error
                .as_deref(),
            Some("invalid_team_quorum")
        );
        assert!(bridge_lines(&engine, "gameplay_team_count_refused").is_empty());
    }

    #[test]
    fn three_faction_rows_are_escalation_only_and_refuse_two_team_inputs() {
        let files = Files::new();
        assert!(escalation_registry(&files, escalation_catalog([2, 0, 1], 1, 8, 1)).is_ok());
        let error = |catalog: Value| {
            escalation_registry(&files, catalog)
                .err()
                .map(|error| error.to_string())
        };
        // Game type 4 with two teams, or three teams for another mode.
        let mut two = escalation_catalog([0, 1, 2], 1, 8, 1);
        let profile = two["match_profile"].as_object_mut().unwrap();
        profile.remove("factions");
        profile.insert("attacking_faction".into(), json!(0));
        for key in ["spawn_wave_ms", "initial_spawn_delay_ms", "maximum_points"] {
            profile.insert(key.into(), json!([10, 10]));
        }
        two["maps"][0]["squads"] = json!(
            two["maps"][0]["squads"].as_array().unwrap()[..2]
                .iter()
                .cloned()
                .map(|mut squad| {
                    if squad["team"] == 0 {
                        squad["faction"] = Value::Null;
                    }
                    squad
                })
                .collect::<Vec<_>>()
        );
        // The catalog itself refuses game type 4 on two teams.
        assert_eq!(error(two).as_deref(), Some("invalid_three_faction_profile"));
        let mut other_mode = escalation_catalog([0, 1, 2], 1, 8, 1);
        other_mode["match_profile"]["game_type"] = json!(0);
        assert_eq!(
            error(other_mode).as_deref(),
            Some("invalid_three_faction_profile")
        );
        // Inputs whose modules only handle two teams.
        let path = files.write(
            "escalation-objectives-spawns.json",
            escalation_catalog([0, 1, 2], 1, 8, 1),
        );
        let refused = Registry::load(files.write(
            "escalation-objectives.json",
            json!({"format":"mag_match_profiles_v1","profiles":[
                {"profile_id":"escalation","spawn_catalog":path,"ground_vehicles":path}
            ]}),
        ));
        assert_eq!(
            refused.err().map(|error| error.to_string()).as_deref(),
            Some("three_faction_profile_unsupported_input")
        );
    }
}
