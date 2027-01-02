//! Local admission and evidence sink. SCERT authentication remains in Horizon.
pub mod acquisition_atomic;
pub mod acquisition_character_effects;
pub mod acquisition_control;
pub mod acquisition_damage_metadata;
mod acquisition_delivery;
pub mod acquisition_gameplay;
pub mod acquisition_gameplay_config;
pub mod acquisition_gameplay_engine;
pub mod acquisition_ground_damage;
mod acquisition_ground_effects;
pub mod acquisition_ground_runtime;
mod acquisition_match_flow;
pub mod acquisition_objective_runtime;
pub mod acquisition_round;
pub mod acquisition_score_rate;
pub mod acquisition_spawn_blockers;
pub mod acquisition_spawn_effects;
pub mod acquisition_structural;
mod acquisition_vehicle_wave_effects;
pub mod acquisition_vehicle_waves;
pub mod acquisition_volume_damage;
pub mod acquisition_volume_effects;
pub mod acquisition_volume_geometry;
pub mod acquisition_world;
pub mod active_abilities;
pub mod active_ability_config;
pub mod active_ability_effects;
pub mod active_ability_engine;
#[cfg(test)]
mod active_ability_engine_tests;
mod active_ability_gas_world;
pub mod active_ability_precision;
#[cfg(test)]
mod active_ability_publication_tests;
pub mod active_ability_sensor;
pub mod active_ability_state;
#[cfg(test)]
mod active_ability_v212_play_tests;
#[cfg(test)]
mod active_ability_v212_tests;
mod actor_collision;
pub mod admin_kill;
mod admission;
pub mod armor;
pub mod ballistics;
pub mod blast_rules;
pub mod blast_visibility;
pub mod bootstrap_loadouts;
mod bot_absent_clients;
mod bot_armed_objectives;
mod bot_assault;
mod bot_blast;
mod bot_breach;
mod bot_cover;
#[cfg(test)]
mod bot_cover_tests;
mod bot_crews;
mod bot_demolition;
mod bot_vehicles;
// Filled by the three-team bot work; declared here so it never edits this file.
mod bot_escalation_objectives;
mod bot_firearm_kd;
pub mod bot_firearms;
mod bot_ground_seats;
mod bot_gunners;
pub mod bot_healing;
pub mod bot_incapacitation;
mod bot_interdiction_objectives;
pub mod bot_kits;
mod bot_medic_approach;
pub mod bot_names;
pub mod bot_navigation;
mod bot_objectives;
mod bot_parachute;
mod bot_perception;
#[cfg(test)]
mod bot_perception_tests;
pub mod bot_physics;
mod bot_progress;
mod bot_regional_collision;
pub mod bot_registry;
mod bot_repair;
pub mod bot_resupply;
pub mod bot_resupply_approach_policy;
pub mod bot_resupply_catalog;
mod bot_road_breach;
mod bot_seats;
mod bot_shots;
mod bot_spawn_selection;
mod bot_squad_orders;
#[cfg(test)]
mod bot_squad_packing_tests;
mod bot_stat_publication;
mod bot_structure_collision;
#[cfg(test)]
mod bot_teammate_healing_tests;
mod bot_traffic_costs;
mod bot_traffic_flow;
pub mod bullet_hit;
mod bunker_seats;
pub mod capsule_sweep;
pub mod collision;
pub mod collision_coverage;
#[cfg(test)]
mod command_ability_world_tests;
pub mod control_plane;
mod convex_penetration;
pub mod correction_ack;
pub mod damage;
mod death_notifications;
pub mod dev_placement;
mod development_bot_movement;
pub mod development_hospital_health;
pub mod development_spawn_correction;
mod direct_replies;
mod domination_aircraft_links;
pub mod domination_callbacks;
pub mod domination_control;
pub mod domination_fsp;
pub mod domination_fsp_bindings;
pub mod domination_gameplay_config;
pub mod domination_gameplay_effects;
pub mod domination_gameplay_engine;
pub mod domination_gameplay_provider;
#[cfg(test)]
mod domination_idle_tests;
pub mod domination_match_flow;
pub mod domination_objective_runtime;
pub mod domination_repair_runtime;
pub mod domination_structural_effects;
pub mod domination_structural_world;
pub mod dynamic_collision;
pub mod dynamic_collision_runtime;
// Escalation (2.12 three-faction mode); filled by the Escalation rules work,
// declared here so that work never edits this file (docs/three-team-design.md).
mod escalation_config;
#[cfg(test)]
mod escalation_engine_tests;
mod escalation_match_flow;
mod escalation_objectives;
mod escalation_rules;
mod escalation_spawns;
#[cfg(test)]
mod human_kill_reward_tests;
mod human_static_resupply;
pub mod incapacitation;
mod incapacitation_runtime;
#[cfg(test)]
mod incapacitation_tests;
mod interdiction_config;
mod interdiction_ground;
mod interdiction_rules;
pub mod leadership_passives;
pub mod leadership_progression;
pub mod leadership_runtime;
#[cfg(test)]
mod melee_death_tests;
pub mod metrics;
pub mod navmesh;
mod navmesh_structure_gates;
#[cfg(test)]
mod owner_skills_tests;
#[cfg(test)]
mod platoon_ability_engine_tests;
#[cfg(test)]
mod platoon_ability_publication_tests;
#[cfg(test)]
mod platoon_effect_engine_tests;
pub mod retail_movement;
mod squad_order_engine;
#[cfg(test)]
mod squad_order_engine_tests;
pub mod squad_orders;
pub mod static_collision_partition;
mod static_supply_heal;
pub mod strategic_abilities;
mod strategic_engine;
#[cfg(test)]
mod strategic_engine_tests;
pub mod strategic_replication;
mod strategic_waves;
pub mod structure_damage;
#[cfg(test)]
mod structure_damage_engine_tests;
pub mod structure_damage_world;
pub use development_bot_movement::{BotMove, BotMoveMode};
mod development_target;
pub use development_target::BotScript;
pub mod dummy;
mod event_decode;
mod events;
pub mod fall_damage;
mod firearm_assist_publication;
pub mod firearm_assists;
use event_decode::DecodedEvent;
mod frago;
mod ground_repair;
mod helo_repair;
mod leadership_auto_heal;
mod leadership_auto_repair;
mod objective_counters;
mod objective_rewards;
mod repair_rewards;
mod resources;
mod reward_outbox;
mod v212_surplus;
mod vehicle_hit_areas;
mod vehicle_routes;
mod verified_read;
mod world_bounds;
mod world_tick;
pub use resources::EngineResources;
/// Whether two certified drops can never be served at the same time (their
/// launch pads, flights or landings can meet). Used by offline exit search.
#[doc(hidden)]
pub fn drop_passages_exclusive(
    a: &navmesh::DropLink,
    b: &navmesh::DropLink,
    entry_buffer_m: f64,
) -> bool {
    bot_traffic_flow::passages_exclusive(a, b, entry_buffer_m)
}
mod acquisition_frag_ground;
pub mod async_log;
mod ballistic_projectile_motion;
mod character_coalescing;
pub mod character_damage_rules;
mod character_frag_damage;
mod character_seats;
pub mod domination_helo;
mod domination_helo_damage;
mod domination_helo_engine;
mod domination_projectile_collision;
pub mod flash_grenades;
#[cfg(test)]
mod flash_runtime_tests;
pub mod gas_grenades;
mod ground_exits;
mod ground_seats;
mod ground_turrets;
pub mod ground_vehicles;
pub mod guided_launcher_motion;
mod guided_launcher_warnings;
pub mod guided_launchers;
pub mod headless_sim;
#[cfg(test)]
mod headless_sim_tests;
pub mod healing;
mod helo_redeploy;
mod hospital_blast_areas;
mod hospital_redeploy;
mod hospital_rocket_ground;
mod hospital_rocket_helo;
mod hospital_rocket_runtime;
pub mod hospital_rockets;
mod hospital_turret_wire;
mod hospital_turrets;
mod infantry_rocket_runtime;
pub mod infantry_rockets;
pub mod item_catalog;
mod loadout_refresh;
#[cfg(test)]
mod loadout_refresh_tests;
pub mod loadout_selection;
#[cfg(test)]
mod loadout_selection_tests;
pub mod loadouts;
mod map_border;
mod match_cohorts;
mod match_flow;
pub mod match_profiles;
mod multiplayer;
pub mod objective_catalog;
pub mod objective_control;
pub mod objective_range;
mod owner_movement;
pub mod owner_update;
#[cfg(test)]
mod party_late_entry_tests;
pub mod party_reservation;
pub mod player_tracking;
pub mod progression;
mod progression_refresh;
pub mod projectile;
pub mod projectile_contact;
pub mod projectile_motion;
pub mod projectile_replication;
mod projectile_scene;
pub mod protocol;
pub mod protocol_v212;
pub mod replication;
pub mod reply_budget;
pub mod retail_armory;
mod retail_build;
pub mod retail_combat;
#[cfg(test)]
mod retail_firearm_coverage_tests;
pub mod retail_melee;
pub mod rotating_log;
mod round_clock;
pub mod sabotage_structures;
mod score_clock;
mod seated_death;
pub mod skill_catalog;
#[cfg(test)]
mod smoke_admission_tests;
pub mod smoke_grenades;
mod smoke_runtime;
#[cfg(test)]
mod smoke_runtime_tests;
#[cfg(test)]
mod smoke_sabotage_tests;
pub mod smoke_volume_replication;
pub mod spawn_catalog;
mod spawn_progression;
pub mod static_world_frags;
mod structural_repair_authority;
pub mod structure_catalog;
pub mod structures;
pub mod teams;
pub mod telemetry;
pub mod tick_timing;
pub mod turret;
pub mod underbarrel_launchers;
pub mod vehicle_collision;
mod vehicle_contacts;
mod vehicle_driving;
pub mod vehicle_exit;
pub mod weapon_scavenge;
mod weapon_swap;
pub mod wire_profile;
pub mod worker_drain;
pub mod worker_identity;
pub mod world_capacity;
#[cfg(test)]
mod world_capacity_tests;
pub mod world_stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub const BRIDGE_VERSION: u8 = 2;
/// Background job threads whose owners join them and handle a panic as an
/// ordinary failure. A served worker treats a panic on any other thread as
/// fatal to the process.
pub const JOINED_JOB_THREADS: [&str; 3] = [
    "bot-cover-map",
    "bot-cover-structures",
    "bot-structure-analysis",
];
pub const MAX_LINE: usize = 65_536;
pub const MAX_PAYLOAD: usize = 16_384;
pub const MAX_LOG: u64 = 64 * 1024 * 1024;
pub const IO_DEADLINE: Duration = Duration::from_secs(2);
pub const ACTIVE_MAP_NAME: &str = "mag_unalaska_final";
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Character {
    pub name: String,
    pub faction: u8,
    pub head: u8,
    pub voice: u8,
    pub universe_id: u32,
    #[serde(default)]
    pub character_id: Option<u32>,
    #[serde(default)]
    pub loadouts: Option<Box<loadouts::SavedLoadouts>>,
    #[serde(default, deserialize_with = "deserialize_skills")]
    pub skills: Option<[u32; 5]>,
    #[serde(default)]
    pub account_id: Option<String>,
    /// Persistent account binding for kit choice, independent of XP opt-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loadout_account_id: Option<String>,
    #[serde(default)]
    pub progression: Option<progression::ProgressionSnapshot>,
    #[serde(default)]
    pub leadership: Option<leadership_runtime::LeadershipRecord>,
    /// Horizon advertises complete authored leadership settlement data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leadership_progression_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frago_bonus_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frago_action_bonus_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frago_objective_bonus_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extended_objective_rewards_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair_rewards_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assist_rewards_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub career_statistics: Option<bool>,
}
fn deserialize_skills<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<[u32; 5]>, D::Error> {
    <[u32; 5]>::deserialize(deserializer).map(Some)
}
/// Both loadout equipment gears can hold a throwable. The client names the
/// gear it threw from in the launch request's ammo index.
pub(crate) const GRENADE_GEARS: [u8; 2] = [4, 5];

impl Active {
    /// Whether its EnterGame counts: it claimed, reported ready and was given
    /// its initial objects.
    pub(crate) fn may_enter_game(&self) -> bool {
        self.claimed.is_some() && self.initial_objects.is_some() && self.ready_for_updates
    }
    /// Remaining throws for the item in an equipment gear.
    fn grenade_count(&self, gear: u8) -> u8 {
        if gear == GRENADE_GEARS[1] {
            self.gear5_grenade_remaining
        } else {
            self.grenade_remaining
        }
    }
    fn set_grenade_count(&mut self, gear: u8, remaining: u8) {
        if gear == GRENADE_GEARS[1] {
            self.gear5_grenade_remaining = remaining;
        } else {
            self.grenade_remaining = remaining;
        }
    }
    /// Equipment published for this life is independent of future saved edits.
    fn equipped_loadout(&self) -> Option<replication::CharacterLoadout> {
        let handle = self.current_inventory_handle?;
        let mut kit = self.spawned_loadout.clone()?;
        kit.handle = handle;
        kit.primary.inventory_update_id = handle.update_id;
        Some(kit)
    }
    /// Character field18. Nominations and leadership level follow native
    /// Initialize/SetNominations; specialty remains the existing fixed value.
    fn mag_info(&self, level: u8) -> replication::MagCharacterInfo {
        let c = &self.reservation.character;
        replication::MagCharacterInfo {
            nominations: self.nominations,
            level,
            leadership_level: self.leadership_level,
            skill_specialty: 4,
            head_id: c.head,
            voice_id: c.voice,
        }
    }
}
impl Character {
    fn loadout(
        &self,
        catalog: &item_catalog::ItemCatalog,
        index: u8,
        profile: wire_profile::WireProfile,
    ) -> Option<replication::CharacterLoadout> {
        // Legacy authority resolver. Retail combat uses its separate catalog;
        // saved retail replication uses the disk-backed Armory below.
        if !profile.catalog_item_ids_valid() {
            return None;
        }
        match &self.loadouts {
            Some(saved) => saved.loadout(catalog, index),
            None => catalog.valor_loadout(index),
        }
    }
    /// Equipment replication has a separately verified, optional retail source.
    /// The authority resolver above deliberately remains prototype-only.
    fn replication_loadout(
        &self,
        catalog: &item_catalog::ItemCatalog,
        index: u8,
        profile: wire_profile::WireProfile,
    ) -> Option<replication::CharacterLoadout> {
        if profile.application_id() == 20231 {
            if let (Some(saved), Some(armory)) = (&self.loadouts, catalog.retail_armory()) {
                catalog.validate_saved_item_bindings(saved).ok()?;
                return armory.saved_loadout(self.faction, saved, index);
            }
            return catalog.bootstrap_loadout(self.faction, index);
        }
        self.loadout(catalog, index, profile)
    }
    fn replication_default_inventory_index(
        &self,
        catalog: &item_catalog::ItemCatalog,
        profile: wire_profile::WireProfile,
    ) -> Option<u8> {
        if profile.application_id() == 20231 {
            if catalog.retail_armory().is_some()
                && let Some(saved) = &self.loadouts
            {
                return Some(saved.selected_index);
            }
            if let Some(index) = catalog.bootstrap_default_inventory_index(self.faction) {
                return Some(index);
            }
        }
        self.loadouts.as_ref().map(|saved| saved.selected_index)
    }
    fn initial_inventory_index(&self) -> u8 {
        self.loadouts
            .as_ref()
            .map_or(0, |saved| saved.selected_index)
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    Tcp,
    Udp,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    ClientToServer,
}

// Explicit variants avoid serde flatten's interaction with unknown-field checks.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Hello {
        #[serde(default)]
        career_statistics: bool,
        v: u8,
        request_id: String,
    },
    SelectMatchProfile {
        v: u8,
        request_id: String,
        formation_id: String,
        profile_id: String,
    },
    ConfigureMatch {
        v: u8,
        request_id: String,
        minimum_players: usize,
        /// One entry per team of the selected profile; omitted, two zeros.
        #[serde(default)]
        minimum_players_per_team: teams::PerTeam<usize>,
        maximum_players: usize,
        #[serde(default = "wire_profile::default_application_id")]
        application_id: u32,
        /// The clients' ProtocolInfo value. Bridges that omit it serve the
        /// application's legacy protocol (1725 prototype, 1740 retail v1.0).
        #[serde(default)]
        protocol: Option<u32>,
    },
    Reserve {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        account_id: u32,
        session_key: String,
        access_key: String,
        character: Character,
    },
    ReserveParty {
        v: u8,
        request_id: String,
        formation_id: String,
        profile_id: String,
        cohort_id: String,
        world_id: u32,
        admission_epoch: u64,
        members: Vec<party_reservation::Member>,
    },
    ReleaseParty {
        v: u8,
        request_id: String,
        formation_id: String,
        profile_id: String,
        cohort_id: String,
        world_id: u32,
        admission_epoch: u64,
    },
    Event {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        transport: Transport,
        direction: Direction,
        rt_type: u8,
        plugin_id: Option<u8>,
        payload_hex: String,
    },
    RefreshLoadouts {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        account_id: String,
        character_id: u32,
        revision: u64,
        loadouts: Box<loadouts::SavedLoadouts>,
    },
    LoadoutSelectionSettled {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        selection_id: String,
        revision: u64,
        status: loadout_selection::SelectionStatus,
    },
    RefreshProgression {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        account_id: String,
        character_id: u32,
        progression: progression::ProgressionSnapshot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leadership: Option<leadership_runtime::LeadershipRecord>,
    },
    ProgressionCommitted {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        reward_id: String,
        progression: progression::ProgressionSnapshot,
        match_experience: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leadership: Option<leadership_runtime::LeadershipRecord>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        match_leadership_points: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        match_frago_points: Option<u32>,
    },
    DevelopmentSpawnTarget {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        spawn_id: String,
        expected_generation: u32,
        position: replication::CharacterPosition,
        #[serde(default)]
        bot_script: Option<BotScript>,
    },
    DevelopmentMoveBot {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        movement_id: String,
        expected_owner_generation: u32,
        expected_bot_generation: u32,
        movement: BotMove,
    },
    DevelopmentDamage {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        damage_id: String,
        target_character_id: u32,
        expected_generation: u32,
        damage: damage::ResolvedDamage,
    },
    DevelopmentArmDemolition {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        object_index: u16,
    },
    DevelopmentStructureDamage {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        damage_id: String,
        target_object_id: u32,
        amount_hp: f32,
    },
    /// Operator kill of one admitted human (see `admin_kill`).
    AdminKill {
        v: u8,
        request_id: String,
        reservation_id: String,
        world_id: u32,
        player_id: u16,
        operator: String,
        #[serde(default)]
        reason: Option<String>,
    },
    Release {
        v: u8,
        request_id: String,
        reservation_id: String,
    },
}
impl Request {
    /// Classification through the native typed codec, without exporting packet
    /// bytes or identity material into performance telemetry.
    pub fn is_gameplay_update(&self) -> bool {
        if let Self::Event {
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex,
            ..
        } = self
        {
            if validate_payload_hex(payload_hex).is_err() {
                return false;
            }
            // Telemetry classifies only the application tag. Full native decode
            // belongs to Engine with its idle-selected wire profile.
            payload_hex.get(..4) == Some("0007")
        } else {
            false
        }
    }
    fn header(&self) -> (u8, &str) {
        match self {
            Self::Hello { v, request_id, .. }
            | Self::ConfigureMatch { v, request_id, .. }
            | Self::SelectMatchProfile { v, request_id, .. }
            | Self::Reserve { v, request_id, .. }
            | Self::ReserveParty { v, request_id, .. }
            | Self::ReleaseParty { v, request_id, .. }
            | Self::Event { v, request_id, .. }
            | Self::RefreshProgression { v, request_id, .. }
            | Self::ProgressionCommitted { v, request_id, .. }
            | Self::LoadoutSelectionSettled { v, request_id, .. }
            | Self::RefreshLoadouts { v, request_id, .. }
            | Self::DevelopmentSpawnTarget { v, request_id, .. }
            | Self::DevelopmentMoveBot { v, request_id, .. }
            | Self::DevelopmentDamage { v, request_id, .. }
            | Self::DevelopmentArmDemolition { v, request_id, .. }
            | Self::DevelopmentStructureDamage { v, request_id, .. }
            | Self::AdminKill { v, request_id, .. }
            | Self::Release { v, request_id, .. } => (*v, request_id),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutboundMessage {
    pub reservation_id: String,
    pub world_id: u32,
    pub player_id: u16,
    pub plugin_id: u8,
    pub payload_hex: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub v: u8,
    pub request_id: String,
    pub ok: bool,
    pub error: Option<String>,
    pub messages: Vec<OutboundMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rewards: Vec<progression::RewardEvent>,
    /// A negotiated poll hit the byte limit before listing all owners.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_statistics: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "loadout_selection::deserialize_batch"
    )]
    pub loadout_selections: Vec<loadout_selection::CommittedLoadoutSelection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_terminal: Option<match_flow::MatchTerminal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub match_profiles: Vec<match_profiles::Summary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_match: Option<match_profiles::SelectedMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub party_reservation: Option<party_reservation::Reply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_identity: Option<worker_identity::WorkerIdentity>,
    /// Served world-stream frame position, sent only to subscribers that ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_stream: Option<world_stream::Position>,
    /// World-stream relay table, sent only to subscribers that ask (`voice_groups_v1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_groups: Option<voice_routing::VoiceGroups>,
    /// The worker is shutting down and admits no one, sent only to subscribers
    /// that ask (`worker_drain_v1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_draining: Option<bool>,
    /// What an applied `admin_kill` did, sent only in its own reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin_kill: Option<admin_kill::Outcome>,
}
impl Response {
    pub fn success(request_id: String) -> Self {
        Self {
            v: BRIDGE_VERSION,
            request_id,
            ok: true,
            error: None,
            messages: Vec::new(),
            rewards: Vec::new(),
            more_statistics: None,
            loadout_selections: Vec::new(),
            capabilities: Vec::new(),
            match_terminal: None,
            match_profiles: Vec::new(),
            selected_match: None,
            party_reservation: None,
            worker_identity: None,
            world_stream: None,
            voice_groups: None,
            worker_draining: None,
            admin_kill: None,
        }
    }

    pub fn error(request_id: String, error: &str) -> Self {
        Self {
            ok: false,
            error: Some(error.to_owned()),
            ..Self::success(request_id)
        }
    }
}
fn identifier(value: &str, min: usize) -> bool {
    (min..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn credential(value: &str) -> bool {
    value.len() == 16
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}
#[derive(Debug)]
pub struct ParseError {
    pub request_id: String,
    pub code: &'static str,
}

pub fn parse_request(line: &[u8]) -> Result<Request, ParseError> {
    validate_request(line).map_err(|code| ParseError {
        request_id: recover_request_id(line),
        code,
    })
}

fn validate_reservation_fields(
    reservation_id: &str,
    account_id: u32,
    session_key: &str,
    access_key: &str,
    character: &Character,
) -> Result<(), &'static str> {
    if !identifier(reservation_id, 16) {
        return Err("invalid_reservation_id");
    }
    if account_id == 0 {
        return Err("invalid_account_id");
    }
    if !credential(session_key) || !credential(access_key) {
        return Err("invalid_credentials");
    }
    if character.name.is_empty()
        || character.name.len() > 32
        || !character
            .name
            .bytes()
            .all(|b| b.is_ascii_graphic() || b == b' ')
    {
        return Err("invalid_character_name");
    }
    if character.account_id.is_some() != character.progression.is_some() {
        return Err("incomplete_progression_identity");
    }
    if let Some(account) = &character.account_id
        && (account.is_empty()
            || account.len() > 32
            || !account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || character.character_id.is_none_or(|id| id == 0))
    {
        return Err("invalid_progression_identity");
    }
    if let Some(account) = &character.loadout_account_id {
        if account.is_empty()
            || account.len() > 32
            || !account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || character.character_id.is_none_or(|id| id == 0)
        {
            return Err("invalid_loadout_persistence_identity");
        }
        if character
            .account_id
            .as_ref()
            .is_some_and(|xp| xp != account)
        {
            return Err("loadout_account_identity_mismatch");
        }
    }
    if let Some(state) = character.progression {
        state.validate()?
    }
    Ok(())
}

fn recover_request_id(line: &[u8]) -> String {
    // Only recover a bounded valid correlation ID, never echo credentials or arbitrary JSON.
    if line.len() > MAX_LINE {
        return String::new();
    }
    serde_json::from_slice::<Value>(line)
        .ok()
        .and_then(|v| {
            v.get("request_id")
                .and_then(Value::as_str)
                .filter(|id| identifier(id, 1))
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

fn validate_request(line: &[u8]) -> Result<Request, &'static str> {
    if line.len() > MAX_LINE {
        return Err("line_too_long");
    }
    let request: Request = serde_json::from_slice(line).map_err(|_| "invalid_json_or_schema")?;
    request.validate()?;
    Ok(request)
}

impl Request {
    fn validate(&self) -> Result<(), &'static str> {
        let (version, request_id) = self.header();
        if version != BRIDGE_VERSION {
            return Err("unsupported_version");
        }
        if !identifier(request_id, 1) {
            return Err("invalid_request_id");
        }
        match self {
            Request::Hello { .. } => {}
            Request::SelectMatchProfile {
                formation_id,
                profile_id,
                ..
            } => {
                if !identifier(formation_id, 1) || !identifier(profile_id, 1) {
                    return Err("invalid_match_selection_identity");
                }
            }
            Request::ConfigureMatch {
                minimum_players,
                minimum_players_per_team,
                maximum_players,
                ..
            } => {
                if *minimum_players == 0
                    || minimum_players > maximum_players
                    || *maximum_players > world_capacity::MAX_ADMITTED_HUMANS
                    || minimum_players_per_team.iter().any(|n| n > maximum_players)
                    || minimum_players_per_team
                        .iter()
                        .fold(0_usize, |sum, n| sum.saturating_add(*n))
                        > *maximum_players
                {
                    return Err("invalid_match_limits");
                }
            }
            Request::Reserve {
                reservation_id,
                account_id,
                session_key,
                access_key,
                character,
                ..
            } => {
                validate_reservation_fields(
                    reservation_id,
                    *account_id,
                    session_key,
                    access_key,
                    character,
                )?;
            }
            Request::ReserveParty {
                formation_id,
                profile_id,
                cohort_id,
                admission_epoch,
                members,
                ..
            } => {
                party_reservation::validate_scope(
                    formation_id,
                    profile_id,
                    cohort_id,
                    *admission_epoch,
                )?;
                if members.is_empty() || members.len() > world_capacity::MAX_ADMITTED_HUMANS {
                    return Err("invalid_party_member_count");
                }
                for member in members {
                    member.validate()?;
                }
            }
            Request::ReleaseParty {
                formation_id,
                profile_id,
                cohort_id,
                admission_epoch,
                ..
            } => {
                party_reservation::validate_scope(
                    formation_id,
                    profile_id,
                    cohort_id,
                    *admission_epoch,
                )?;
            }
            Request::Event {
                reservation_id,
                payload_hex,
                ..
            } => {
                if !identifier(reservation_id, 16) {
                    return Err("invalid_reservation_id");
                }
                validate_payload_hex(payload_hex)?;
            }
            Request::AdminKill {
                reservation_id,
                operator,
                reason,
                ..
            } => {
                if !identifier(reservation_id, 16) {
                    return Err("invalid_reservation_id");
                }
                admin_kill::validate(operator, reason.as_deref())?;
            }
            Request::RefreshLoadouts {
                reservation_id,
                account_id,
                character_id,
                revision,
                loadouts,
                ..
            } => {
                if !identifier(reservation_id, 16)
                    || !identifier(account_id, 1)
                    || account_id.len() > 32
                    || *character_id == 0
                    || *revision == 0
                {
                    return Err("invalid_refresh_loadouts_identity");
                }
                if loadouts.selected_index >= 5 {
                    return Err("invalid_saved_inventory_index");
                }
            }
            Request::LoadoutSelectionSettled {
                reservation_id,
                selection_id,
                revision,
                ..
            } => {
                if !identifier(reservation_id, 16) || !identifier(selection_id, 1) || *revision == 0
                {
                    return Err("invalid_loadout_selection_identity");
                }
            }
            Request::RefreshProgression {
                reservation_id,
                account_id,
                character_id,
                progression,
                leadership,
                ..
            } => {
                if !identifier(reservation_id, 16)
                    || !identifier(account_id, 1)
                    || account_id.len() > 32
                    || *character_id == 0
                {
                    return Err("invalid_refresh_progression_identity");
                }
                progression.validate()?;
                leadership_progression::validate_snapshot(*leadership, None)?;
            }
            Request::ProgressionCommitted {
                reservation_id,
                reward_id,
                progression,
                match_experience,
                leadership,
                match_leadership_points,
                match_frago_points,
                ..
            } => {
                if !identifier(reservation_id, 16) {
                    return Err("invalid_reservation_id");
                }
                if reward_id.is_empty()
                    || reward_id.len() > 128
                    || !reward_id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return Err("invalid_reward_id");
                }
                progression.validate()?;
                leadership_progression::validate_snapshot(*leadership, *match_leadership_points)?;
                frago::validate_snapshot(*match_frago_points, *match_experience)?;
                if *match_experience > i32::MAX as u32 {
                    return Err("invalid_match_experience");
                }
            }
            Request::DevelopmentSpawnTarget {
                reservation_id,
                spawn_id,
                position,
                bot_script,
                ..
            } => {
                if !identifier(reservation_id, 16) || !identifier(spawn_id, 1) {
                    return Err("invalid_target_spawn_identity");
                }
                position.validate()?;
                if let Some(script) = bot_script {
                    script.validate(*position)?;
                }
            }
            Request::DevelopmentMoveBot {
                reservation_id,
                movement_id,
                movement,
                ..
            } => {
                if !identifier(reservation_id, 16) || !identifier(movement_id, 1) {
                    return Err("invalid_bot_move_identity");
                }
                movement.validate()?;
            }
            Request::DevelopmentDamage {
                reservation_id,
                damage_id,
                damage,
                ..
            } => {
                if !identifier(reservation_id, 16) {
                    return Err("invalid_reservation_id");
                }
                if !identifier(damage_id, 1) {
                    return Err("invalid_damage_id");
                }
                damage.validate()?;
            }
            Request::DevelopmentArmDemolition { reservation_id, .. } => {
                if !identifier(reservation_id, 16) {
                    return Err("invalid_reservation_id");
                }
            }
            Request::DevelopmentStructureDamage {
                reservation_id,
                damage_id,
                amount_hp,
                ..
            } => {
                if !identifier(reservation_id, 16) || !identifier(damage_id, 1) {
                    return Err("invalid_structure_damage_identity");
                }
                if !amount_hp.is_finite() || *amount_hp <= 0.0 || *amount_hp > 1000.0 {
                    return Err("invalid_structure_damage_amount");
                }
            }
            Request::Release { reservation_id, .. } => {
                if !identifier(reservation_id, 16) {
                    return Err("invalid_reservation_id");
                }
            }
        }
        Ok(())
    }
}

fn validate_payload_hex(hex: &str) -> Result<(), &'static str> {
    if hex.len() > MAX_PAYLOAD * 2 {
        return Err("payload_too_long");
    }
    if !hex.len().is_multiple_of(2) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid_hex");
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct Reservation {
    id: String,
    world: u32,
    player: u16,
    account: u32,
    session_key: String,
    access_key: String,
    character: Character,
}
struct Claimed {
    wire: Vec<u8>,
    game_info: protocol::GameInfo,
    np_identity: [u8; 36],
}
// A local history bound, not a native protocol limit. Retain immutable packets
// until acknowledgement retirement is traced; never recycle sequence numbers.
const MAX_REPLICATION_HISTORY: usize = 1024;
/// World-owned schedule, independent of any player's queue membership or life.
/// Each match side retains its own configured schedule, including shared factions.
#[derive(Clone, Copy, Debug)]
struct TeamWaveClock {
    /// The next wave the clock is anchored to; strategic renewal moves it.
    first_deadline: Duration,
    period: Duration,
    /// The side's first wave as the schedule started, which renewal and
    /// period changes leave in place.
    first_wave: Duration,
}
impl TeamWaveClock {
    /// A schedule whose first wave is at `first_deadline`.
    fn starting(first_deadline: Duration, period: Duration) -> Self {
        Self {
            first_deadline,
            period,
            first_wave: first_deadline,
        }
    }
    fn next_after(self, now: Duration) -> Result<Duration, &'static str> {
        if now < self.first_deadline {
            return Ok(self.first_deadline);
        }
        let remainder = (now - self.first_deadline).as_nanos() % self.period.as_nanos();
        now.checked_add(self.period - Duration::from_nanos(remainder as u64))
            .ok_or("wave_clock_overflow")
    }
}
#[derive(Clone, Copy, Debug)]
enum CharacterLife {
    AwaitingFirstSpawn,
    Alive {
        generation: u32,
        health_quarter_points: u16,
    },
    Incapacitated {
        generation: u32,
        downed: incapacitation::Downed,
    },
    AwaitingRespawn {
        generation: u32,
    },
}
impl CharacterLife {
    fn is_alive(self) -> bool {
        matches!(self, Self::Alive { .. })
    }
    fn damage_health(self) -> Option<(u32, u16)> {
        match self {
            Self::Alive {
                generation,
                health_quarter_points,
            } => Some((generation, health_quarter_points)),
            Self::Incapacitated { generation, .. } => Some((generation, 0)),
            _ => None,
        }
    }
    fn next_generation(self) -> Option<u32> {
        match self {
            Self::AwaitingFirstSpawn => Some(1),
            Self::AwaitingRespawn { generation } => generation.checked_add(1),
            Self::Alive { .. } | Self::Incapacitated { .. } => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FragTargetAllocation {
    Human(u64),
    Bot(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingDamageSource {
    Falling,
    Other,
    OrdinaryRetailFrag {
        owner: firearm_assists::FragOwner,
        world: u32,
        round: u64,
        target_allocation: FragTargetAllocation,
    },
}

#[derive(Clone)]
struct PendingDamage {
    target_character_id: u32,
    target_reservation_id: Option<String>,
    id: String,
    generation: u32,
    damage: damage::ResolvedDamage,
    source: PendingDamageSource,
}
enum CharacterHitProfile {
    OnFoot(ballistics::BallisticProfile),
    Retail(retail_combat::RetailBulletProfile),
    HospitalPrimary(retail_combat::RetailBulletProfile),
    GroundApcPrimary(retail_combat::RetailBulletProfile),
    GroundEscortPrimary(retail_combat::RetailBulletProfile),
    Melee(retail_melee::RetailMeleeProfile),
    Alpha(turret::AlphaMinigunProfile),
}
impl CharacterHitProfile {
    fn kind(&self) -> damage::DamageKind {
        match self {
            Self::Melee(_) => damage::DamageKind::Swipe,
            _ => damage::DamageKind::Bullet,
        }
    }
    fn item_id(&self) -> u16 {
        match self {
            Self::OnFoot(p) => p.item_id(),
            Self::Retail(p)
            | Self::HospitalPrimary(p)
            | Self::GroundApcPrimary(p)
            | Self::GroundEscortPrimary(p) => p.item_id(),
            Self::Melee(p) => p.item_id(),
            Self::Alpha(p) => p.item_id(),
        }
    }
    fn raw_character_damage(
        &self,
        distance: f32,
        scale: f32,
        location: u8,
    ) -> Result<armor::RawCharacterDamage, &'static str> {
        match self {
            Self::OnFoot(p) => p.raw_character_damage(distance, scale, location),
            Self::Retail(p)
            | Self::HospitalPrimary(p)
            | Self::GroundApcPrimary(p)
            | Self::GroundEscortPrimary(p) => p.raw_character_damage(distance, scale, location),
            Self::Melee(p) => p.raw_character_damage(distance, scale, location),
            Self::Alpha(p) => p.raw_character_damage(distance, scale, location),
        }
    }
}
#[derive(Clone)]
struct ProjectileCleanup {
    due: Duration,
    removal: projectile_replication::ProjectileRemoval,
}
#[derive(Clone)]
struct ProjectilePublication {
    include_owner: bool,
    wire: Vec<u8>,
}
struct Active {
    wire_profile: wire_profile::WireProfile,
    reservation: Reservation,
    /// Recorded admission identity; remains stable across this actor's respawns.
    allocation_sequence: u64,
    modifiers: skill_catalog::OwnedModifiers,
    leadership: Option<leadership_runtime::CachedLeadership>,
    /// Saved leadership level, including the native policy's fallback record.
    leadership_level: u8,
    /// Replicated magInfo nominations after retail leadership-level masking.
    nominations: u8,
    last_event: Duration,
    claimed: Option<Claimed>,
    ready_for_updates: bool,
    initial_objects: Option<Vec<u8>>,
    spawn_delta: Option<Vec<u8>>,
    life: CharacterLife,
    revive_state_pending: bool,
    tracking: player_tracking::PlayerTracking,
    fall_tracker: fall_damage::Tracker,
    pending_damage: Option<PendingDamage>,
    last_damage: replication::CharacterDamage,
    healing: Option<progression::HealingSession>,
    healing_sequence: u64,
    reward_match_id: String,
    match_experience: u32,
    career: career_statistics::Tracking,
    reward_statistics: std::collections::BTreeMap<u8, i32>,
    repair_credit: repair_rewards::State,
    next_heal_allowed: Duration,
    projectiles: projectile::ProjectileFlights,
    hospital_rocket_flights: hospital_rocket_runtime::Flights,
    infantry_rocket_state: infantry_rocket_runtime::State,
    smoke_volumes: smoke_runtime::State,
    projectile_replicas: projectile_replication::ProjectileReplicas,
    projectile_cleanup: [Option<ProjectileCleanup>; projectile::MAX_PROJECTILE_SLOTS],
    projectile_publications: Vec<ProjectilePublication>,
    /// Remaining throws for the item in equipment gear 4.
    grenade_remaining: u8,
    /// Remaining throws for the item in the second equipment gear, 5.
    gear5_grenade_remaining: u8,
    flash_yaw: Option<flash_grenades::YawWitness>,
    static_resupply: Vec<human_static_resupply::Session>,
    observed_primary: Option<replication::InventoryItem>,
    observed_secondary: Option<replication::InventoryItem>,
    primary_equipped: bool,
    dummy_created: bool,
    development_target: Option<development_target::Target>,
    /// This life's `--development-spawn-correction` progress.
    spawn_correction: Option<development_spawn_correction::LifeCorrection>,
    /// Whether this life's client has moved its character (2.12 worlds).
    movement_watch: Option<owner_movement::Watch>,
    /// Whether this life has been reported inside the world yet (2.12 worlds).
    bounds_watch: world_bounds::Watch,
    target_commands: std::collections::BTreeMap<
        String,
        (u32, replication::CharacterPosition, Option<BotScript>),
    >,
    dummy_health: Option<u16>,
    latest_owner_sequence: u32,
    grenade_damage: std::collections::VecDeque<PendingDamage>,
    damage_commands: std::collections::BTreeMap<String, (u32, damage::ResolvedDamage)>,
    replication_history: Vec<Vec<u8>>,
    outbound_sequence: u32,
    /// Direct messages that did not fit in the bridge reply they were made for;
    /// see `direct_replies`. They go out before `pending_shared`.
    pending_direct: std::collections::VecDeque<Vec<u8>>,
    pending_shared: std::collections::VecDeque<Vec<u8>>,
    /// Successfully recorded FIFO frames consumed by this reservation.
    shared_frames_drained: u64,
    statistics_cursor: u16,
    prefer_statistics: bool,
    pending_firearm_assist_rows:
        std::collections::BTreeMap<u16, firearm_assist_publication::Pending>,
    /// The talk channel this client last selected (message `0x0259`), with voice routing on.
    /// Advisory: it never widens what the player may transmit to.
    talk_channel: Option<voice_routing::TalkChannel>,
    /// Contiguous one-time hospital bootstrap inside the reliable FIFO.
    hospital_bootstrap: std::ops::Range<usize>,
    smoke_bootstrap: std::ops::Range<usize>,
    /// FIFO frame numbers (counted like `shared_frames_drained`) of queued
    /// objective and spawn state, which nothing re-sends; it has its own bound.
    state_frames: std::collections::VecDeque<u64>,
    /// The bots this client has created, or will once its queue drains. Unlike
    /// `BotRegistry::known`, a stay on the deploy screen does not end this: the
    /// client keeps them until it is told that they have gone.
    /// Shared, since staged effects capture it for every client in every tick.
    created_bots: std::sync::Arc<std::collections::BTreeSet<u16>>,
    /// FIFO frame numbers of what waits for this client of bots it takes no
    /// updates of now, and what it was not told: see `bot_absent_clients`.
    absent_frames: std::collections::VecDeque<u64>,
    missed_guns: std::collections::BTreeSet<bot_gunners::GunMount>,
    /// FIFO frame numbers of this player's own queued seat changes.
    seat_frames: std::collections::VecDeque<u64>,
    /// FIFO frame number of this player's last queued respawn, and whether it
    /// is into a seat.
    queued_respawn: Option<(u64, bool)>,
    /// When the server put the player in its current seat, or, if that had to
    /// wait in the queue, the last event before it was sent.
    seat_since: Option<Duration>,
    /// Health and respawn replies must join the FIFO until scheduled health,
    /// or the player's own queued seat change, respawn into a seat or weapon
    /// exchange, drains.
    ordered_health_pending: bool,
    replication_backlogged: bool,
    /// Reliable shared-frame bound for this recipient, from the world size.
    shared_queue_limit: usize,
    objective_delta: Option<Vec<u8>>,
    objective_assigned: bool,
    objective_needs_clear: bool,
    emplacement_creation: Option<Vec<u8>>,
    ground_vehicle_batch: usize,
    /// Ground vehicles whose damage changed while the client was not ready. It
    /// gets their current damage once when it is ready again.
    missed_ground_damage: std::collections::BTreeSet<u16>,
    mounted_seat: Option<u8>,
    /// Explicit family13 identity for source-bound hospitals; legacy Alpha uses None.
    mounted_bunker: Option<u16>,
    ground_seat: Option<ground_seats::PassengerSeat>,
    helo_seat: Option<domination_helo::PassengerSeat>,
    helo_creation_sent: bool,
    /// The same as `missed_ground_damage`, for helicopters.
    missed_helo_damage: std::collections::BTreeSet<u16>,
    seat_transitions: Vec<Vec<u8>>,
    /// The seat the current dead life left; see seated_death.rs.
    terminal_seat: Option<seated_death::SeatIdentity>,
    last_exit: Option<protocol::DismountSeat>,
    /// The ground vehicle this character last left, and when. Its own vehicle
    /// cannot run it over for a short grace period after it gets out.
    ground_exit: Option<(u16, Duration)>,
    weapon_scavenge: weapon_scavenge::PlayerState,
    match_clock_started: Option<Duration>,
    last_clock_points: i16,
    round_scores: Option<teams::PerTeam<i16>>,
    pending_notifications: std::collections::VecDeque<match_flow::Publication>,
    end_announced: bool,
    results_announced: bool,
    postgame_announced: bool,
    current_inventory_handle: Option<replication::InventoryHandle>,
    spawned_loadout: Option<replication::CharacterLoadout>,
    selected_loadout: Option<protocol::SelectLoadout>,
    loadout_selection_revision: u64,
    last_loadout_refresh: Option<loadout_refresh::AppliedRefresh>,
    pending_loadout_selection: Option<loadout_selection::CommittedLoadoutSelection>,
    selected_spawn: Option<protocol::CharacterSpawnSelection>,
    squad_spawn: u16,
    squad_catalog: std::sync::Arc<spawn_catalog::SpawnCatalog>,
    pending_spawn_deadline: Option<Duration>,
    /// The player left the respawn queue (CancelRespawn) after this death.
    /// A dead character otherwise rejoins the queue for the next team wave
    /// on its own; only a new confirmation or the next life clears this.
    respawn_held: bool,
    published_wave_deadline: Option<Duration>,
    entered_game: bool,
    owner_fields: player_tracking::ClientCharacterFields,
    /// The protocol a refused client's ProtocolInfo named. Set once; the
    /// reservation's later events are refused without being decoded.
    refused_protocol: Option<u32>,
}
/// Bridge error for a claim the client's profile cannot decode.
const CLAIM_REFUSED: &str = "claim_refused";
impl Active {
    fn is_indexed_hospital_gunner(&self) -> bool {
        self.wire_profile.application_id() == 20231
            && self.mounted_bunker.is_some()
            && self.mounted_seat == Some(0)
    }
}

/// The writer is flushed before a request is acknowledged or state changes.
/// Once recording fails this process remains unavailable, preserving evidence.
pub struct Engine<W: Write> {
    wire_profiles: wire_profile::WireProfileCatalog,
    wire_profile: wire_profile::WireProfile,
    /// Explicit production resources bind this instance to one application.
    /// Legacy development constructors permit profile changes before admission.
    runtime_application_id: Option<u32>,
    writer: W,
    match_profiles: Option<match_profiles::Registry>,
    selected_match: Option<match_profiles::SelectedMatch>,
    party_reservations: party_reservation::State,
    retired_formations: std::collections::BTreeSet<String>,
    retired_loadout_selections:
        std::collections::BTreeMap<String, loadout_selection::CommittedLoadoutSelection>,
    active: Option<Active>,
    peers: std::collections::BTreeMap<String, Active>,
    minimum_players: usize,
    minimum_players_per_team: teams::PerTeam<usize>,
    maximum_players: usize,
    match_started: bool,
    /// The limits above came from an accepted `configure_match`, not the
    /// singleton development default.
    match_configured: bool,
    /// Served bridge workers refuse admission until `configure_match` has been
    /// accepted. In-process harnesses keep the singleton default.
    require_match_configuration: bool,
    career_statistics_enabled: bool,
    /// The operator's `MAG_GAMEPLAY_PROTOCOL_1793=1` opt-in and its explicit
    /// assumptions. Without it a 1793 `configure_match` stays refused.
    v212_enabled: Option<(protocol_v212::OptIn, protocol_v212::live::LiveConfig)>,
    /// The live 1793 transcoder of a world configured for protocol 1793.
    v212: Option<protocol_v212::live::Dialect>,
    /// Gameplay messages held per 1793 recipient until it can take them.
    v212_holds: Option<protocol_v212::hold::Holds<OutboundMessage>>,
    /// GameState #0 as the engine last set it, per 1793 recipient.
    v212_game_state:
        std::collections::BTreeMap<String, protocol_v212::live_objects::GameStateFields>,
    /// Engine ↔ 2.12 ObjectUpdate sequences per 1793 recipient (identity until
    /// an update is split).
    v212_sequences: std::collections::BTreeMap<String, protocol_v212::live::SequenceMap>,
    /// Whose player sits in which ground vehicle, and the follow interval its
    /// client has for it, per 1793 recipient.
    v212_followers: std::collections::BTreeMap<String, protocol_v212::follow::Follower>,
    /// Each 1793 recipient's last own StatUpdate (v1.0 bytes), sent again as
    /// its full end-of-game sheet at the next CharacterStatsComplete.
    v212_final_rows: std::collections::BTreeMap<String, Vec<u8>>,
    /// Converted messages that exceeded a reply.
    v212_surplus: v212_surplus::Surplus,
    /// How often each (direction, message, reason) was dropped by the 1793
    /// transcoder.
    v212_noted: std::collections::BTreeMap<(bool, u16, &'static str), u64>,
    /// The (direction, message, reason, player) already recorded: each client's
    /// first of each is recorded, so one client's note never hides another's.
    v212_noted_players: std::collections::BTreeSet<(bool, u16, &'static str, u16)>,
    /// Wall time of the request being handled, for records made outside a plan.
    last_wall_secs: u64,
    /// The last planned event's gameplay denial, read back by `admin_kill`.
    last_gameplay_denial: Option<&'static str>,
    /// The current event's Character update, when the character's own client
    /// gets another form of it than its peers (see `weapon_scavenge`).
    split_update: Option<weapon_scavenge::CharacterPackets>,
    world_epoch: Option<Duration>,
    bot_registry: bot_registry::BotRegistry,
    bot_crews: bot_crews::Crews,
    bot_vehicles: bot_vehicles::Vehicles,
    bot_gunners: bot_gunners::Gunners,
    bot_perception: bot_perception::World,
    bot_cover: bot_cover::World,
    /// Spawn-route qualification jobs that run off the world tick.
    bot_spawn_routes: bot_spawn_selection::SpawnRoutes,
    bot_names: bot_names::Catalog,
    /// Opt-in varied bot kits; bots keep the bootstrap kit when absent.
    bot_kits: Option<std::sync::Arc<bot_kits::Catalog>>,
    world_tick_enabled: bool,
    last_world_tick: Option<Duration>,
    /// Opt-in per-phase world-tick time (headless diagnostics).
    tick_timing: Option<tick_timing::TickTiming>,
    /// Off-tick analysis of the bot structure snapshot, while it runs.
    bot_structure_analysis: Option<bot_structure_collision::Analysis>,
    /// Key of the structure snapshot the last analysis was started for.
    bot_structure_analysed: Option<(u64, u32)>,
    automatic_repair: leadership_auto_repair::State,
    automatic_heal: leadership_auto_heal::State,
    match_epoch: Option<Duration>,
    alpha_turret: turret::ClientTurretFields,
    alpha_turret_reporter: Option<(String, u32)>,
    team_waves: teams::PerTeam<Option<TeamWaveClock>>,
    shared_drain_cursor: u16,
    shared_deferral: multiplayer::SharedDeferral,
    /// `--coalesce-character-replication`: join consecutive queued Character
    /// deltas into one update per recipient (see `character_coalescing`).
    coalesce_character_replication: bool,
    /// `--owner-skills-record`: write the owner's stored skill record as
    /// Character field20 in its own creation. Off by default until a lab run
    /// shows the client's downed timer is unaffected (docs/incapacitation.md).
    owner_skills_record: bool,
    /// `--idle-mount-position`: apply the 2.12 mount position rule to v1.0
    /// worlds too (docs/ground-vehicles.md). 1793 worlds always use it.
    idle_mount_position: bool,
    /// `--per-recipient-reply-budget`: each recipient gets its own allowance
    /// of shared frames per reply (see `reply_budget`).
    per_recipient_reply_budget: bool,
    /// `--voice-routing`: decode the talk channel and publish `voice_groups` (see
    /// `voice_routing`). `None` keeps the stream and message summaries unchanged.
    voice: Option<voice_routing::Publisher>,
    last_published_rosters: std::collections::BTreeMap<u16, ([u16; 8], u16)>,
    sequence: u64,
    written: u64,
    max_log: u64,
    failed: bool,
    development_control: bool,
    development_grenade_radius: bool,
    development_dummy: bool,
    development_dummy_position: Option<replication::CharacterPosition>,
    /// `--development-spawn-correction`; `None` leaves every output unchanged.
    development_spawn_correction: Option<development_spawn_correction::Config>,
    /// `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE`; `None` reads nothing.
    dev_placement: Option<dev_placement::State>,
    /// `--development-hospital-health`; `None` leaves every output unchanged.
    development_hospital_health: Option<development_hospital_health::Config>,
    collision_world: Option<collision::CollisionWorld>,
    navmesh_world: Option<std::sync::Arc<navmesh::NavMesh>>,
    spawn_catalog: Option<spawn_catalog::SpawnCatalog>,
    ground_vehicles: Option<ground_vehicles::Catalog>,
    ground_runtime: Option<acquisition_ground_runtime::Runtime>,
    acquisition_round: Option<acquisition_round::Round>,
    domination_round: Option<acquisition_round::Round>,
    domination_gameplay: Option<domination_gameplay_provider::World>,
    /// The selected Escalation profile's `escalation_config`; `None` for
    /// every other world.
    escalation_config: Option<std::sync::Arc<escalation_config::Config>>,
    /// The running Escalation match (three-team worlds with a config only).
    escalation: Option<escalation_match_flow::EscalationMatch>,
    interdiction_config: Option<std::sync::Arc<interdiction_config::Config>>,
    /// The selected 2.12 map's team borders (`world_bounds`); no rule without.
    map_border: Option<std::sync::Arc<map_border::Borders>>,
    /// The prepared roads of the selected map's vehicles; no bot drives without.
    vehicle_routes: Option<std::sync::Arc<vehicle_routes::Routes>>,
    interdiction: Option<interdiction_rules::Interdiction>,
    /// Interdiction's ground vehicles; `None` unless its profile opts in.
    interdiction_ground: Option<interdiction_ground::Runtime>,
    /// Collision the Sabotage objectives place in their current states.
    sabotage_structures: Option<sabotage_structures::Runtime>,
    /// Static supply points a Sabotage, Escalation or Interdiction profile names.
    profile_static_resupply: Option<std::sync::Arc<human_static_resupply::Catalog>>,
    hospital_rockets: Option<std::sync::Arc<hospital_rockets::Catalog>>,
    infantry_rockets: Option<std::sync::Arc<infantry_rockets::Catalog>>,
    guided_launchers: Option<std::sync::Arc<guided_launchers::Catalog>>,
    guided_warnings: guided_launcher_warnings::Ledger,
    inherited_leadership: inherited_leadership::State,
    underbarrel_launchers: Option<std::sync::Arc<underbarrel_launchers::Catalog>>,
    smoke_grenades: Option<std::sync::Arc<smoke_grenades::Catalog>>,
    gas_cooldowns: active_ability_gas_world::GasCooldowns,
    gas_grenades: Option<std::sync::Arc<gas_grenades::Catalog>>,
    flash_grenades: Option<std::sync::Arc<flash_grenades::Catalog>>,
    hospital_rocket_ground: Option<std::sync::Arc<hospital_rocket_ground::Catalog>>,
    frag_character_blast: bool,
    /// Sabotage frag Character blast against the static map world.
    static_world_frag_blast: bool,
    projectile_contacts: Option<std::sync::Arc<domination_projectile_collision::ContactBindings>>,
    acquisition_gameplay: Option<acquisition_gameplay_engine::Runtime>,
    squad_orders: Option<squad_order_engine::Runtime>,
    /// (side, objective) of objectives a side completed since the last squad
    /// order publication; their tags are cleared there (squad_order_engine).
    completed_squad_tags: Vec<(u8, u16)>,
    acquisition_effect_origin: std::sync::Arc<()>,
    acquisition_static_partitions:
        std::collections::BTreeMap<String, std::sync::Arc<static_collision_partition::Partition>>,
    dynamic_body_resources: Option<dynamic_collision_runtime::Resources>,
    parachute_waves: std::collections::BTreeMap<(u16, Duration), usize>,
    objective_catalog: Option<objective_catalog::ObjectiveCatalog>,
    objective_world: Option<objective_control::ObjectiveWorld>,
    score_clock: score_clock::Clock,
    round: match_flow::Round,
    round_number: u64,
    reward_match_id: Option<String>,
    round_participants:
        std::collections::BTreeMap<progression::ParticipantKey, progression::RoundParticipation>,
    match_terminal: Option<match_flow::MatchTerminal>,
    results_cohorts: std::collections::BTreeMap<String, match_cohorts::ResultsCohort>,
    /// The Horizon process that last subscribed (`control_plane_rebind_v1`).
    control_plane: Option<String>,
    /// Set once on SIGTERM: no new admissions (`worker_drain_v1`).
    draining: bool,
    released_reservations: std::collections::BTreeSet<String>,
    release_order: std::collections::VecDeque<String>,
    bunker_world: Option<structures::BunkerWorld>,
    bunker_exit_policy: Option<vehicle_exit::BunkerExitPolicy>,
    pending_bunker_damage: std::collections::VecDeque<(u16, f32, String)>,
    // Receipt-time cooldown retained for prototype structure repairs.
    next_repair: std::collections::BTreeMap<String, Duration>,
    item_catalog: std::sync::Arc<item_catalog::ItemCatalog>,
    skill_catalog: Option<skill_catalog::SkillCatalog>,
    leadership: Option<leadership_runtime::LeadershipRuntime>,
    active_abilities: Option<active_ability_engine::Runtime>,
    // Source identity, world and activation-time team during a single strike.
    active_ability_damage_team: Option<(u32, u32, u8)>,
    fall_damage_rules: Option<fall_damage::Rules>,
    vehicle_collision_rules: Option<vehicle_collision::Rules>,
    /// What vehicles driven by bots do to people (`vehicle_contacts`).
    vehicle_contacts: vehicle_contacts::State,
    incapacitation_rules: Option<incapacitation::Rules>,
    character_damage_rules: Option<character_damage_rules::Rules>,
    firearm_assists: firearm_assists::State,
    bot_resupply: bot_resupply::State,
    pending_rewards: std::collections::BTreeMap<String, progression::RewardEvent>,
    reward_order: reward_outbox::Order,
    reward_backlog: reward_outbox::Backlog,
    committed_rewards: std::collections::BTreeMap<String, progression::CommittedReward>,
    committed_reward_order: std::collections::VecDeque<String>,
}
impl<W: Write> Engine<W> {
    pub fn with_fall_damage_rules(mut self, rules: fall_damage::Rules) -> Self {
        self.fall_damage_rules = Some(rules);
        self
    }
    /// Opt in to ground-vehicle impact damage with caller-loaded rules.
    pub fn with_vehicle_collision_rules(
        mut self,
        rules: vehicle_collision::Rules,
    ) -> Result<Self, &'static str> {
        rules.validate()?;
        self.vehicle_collision_rules = Some(rules);
        Ok(self)
    }
    pub fn with_skill_catalog(mut self, catalog: skill_catalog::SkillCatalog) -> Self {
        self.skill_catalog = Some(catalog);
        self
    }
    fn alpha_turret_authority(
        &self,
        active: &Active,
    ) -> Result<turret::AlphaTurretAuthority, &'static str> {
        turret::AlphaTurretAuthority::authorize(
            active.reservation.player,
            active.entered_game,
            active.ready_for_updates,
            active.life.is_alive(),
            active.mounted_seat,
            self.alpha_owner()
                .filter(|(_, seat)| *seat == 0)
                .map(|(player, _)| player),
        )
    }
    fn ground_gunner_accepts_ground_target(&self, actor: &Active) -> bool {
        match self.ground_gunner_kind(actor) {
            Some(ground_turrets::PolicyKind::Apc) => {
                self.domination_gameplay.is_some() || self.interdiction_ground.is_some()
            }
            Some(ground_turrets::PolicyKind::Escort) => self.acquisition_gameplay.is_some(),
            Some(ground_turrets::PolicyKind::Truck) => {
                self.domination_gameplay.is_some() || self.acquisition_gameplay.is_some()
            }
            None => false,
        }
    }

    fn mounted_primary_profile(
        &self,
        active: &Active,
        request: &bullet_hit::NetMessageHit,
    ) -> Result<CharacterHitProfile, &'static str> {
        if self.is_ground_gunner(active) {
            let qualified = self.ground_primary_for_actor(active, request)?;
            let kind = qualified.kind;
            let profile = retail_combat::RetailBulletProfile::from_ground_primary(
                self.item_catalog.retail_combat()?,
                qualified,
                request,
            )?;
            return Ok(match kind {
                ground_turrets::PolicyKind::Apc => CharacterHitProfile::GroundApcPrimary(profile),
                ground_turrets::PolicyKind::Escort | ground_turrets::PolicyKind::Truck => {
                    CharacterHitProfile::GroundEscortPrimary(profile)
                }
            });
        }
        if active.is_indexed_hospital_gunner() {
            let qualified = self.hospital_primary_for_actor(active, request)?;
            return Ok(CharacterHitProfile::HospitalPrimary(
                retail_combat::RetailBulletProfile::from_hospital_primary(
                    self.item_catalog.retail_combat()?,
                    qualified,
                    request,
                )?,
            ));
        }
        Err("ground_hit_requires_living_onfoot_actor")
    }

    fn bullet_profile(
        &self,
        active: &Active,
        request: &bullet_hit::NetMessageHit,
    ) -> Result<CharacterHitProfile, &'static str> {
        let ground_gunner = self.is_ground_gunner(active);
        if ground_gunner || active.is_indexed_hospital_gunner() {
            if request.defender >> 16 != 0x0380 {
                return Err(match self.ground_gunner_kind(active) {
                    Some(ground_turrets::PolicyKind::Apc) => {
                        "ground_apc_primary_requires_character_target"
                    }
                    Some(ground_turrets::PolicyKind::Escort) => {
                        "ground_escort_primary_requires_character_target"
                    }
                    Some(ground_turrets::PolicyKind::Truck) => {
                        "ground_truck_primary_requires_character_target"
                    }
                    None => "hospital_primary_requires_character_target",
                });
            }
            return self.mounted_primary_profile(active, request);
        }
        if active.mounted_seat == Some(0) {
            let authority = self.alpha_turret_authority(active)?;
            let generation = match active.life {
                CharacterLife::Alive { generation, .. } => generation,
                _ => return Err("turret_requires_living_exclusive_owner"),
            };
            if self.alpha_turret_reporter.as_ref()
                != Some(&(active.reservation.id.clone(), generation))
            {
                return Err("turret_equipment_unavailable");
            }
            return Ok(CharacterHitProfile::Alpha(
                authority.minigun_profile_from_equipped_with_catalog(
                    self.alpha_turret
                        .primary
                        .ok_or("turret_equipment_unavailable")?,
                    request.gear_index,
                    request.fire_mode,
                    &self.item_catalog,
                )?,
            ));
        }
        let handle = active
            .current_inventory_handle
            .ok_or("bullet_inventory_unavailable")?;
        if active.wire_profile.application_id() == 20231 {
            let mut kit = active
                .equipped_loadout()
                .ok_or("unsupported_retail_bullet_inventory")?;
            kit.handle = handle;
            if request.gear_index == 2 {
                if active.is_mounted() {
                    return Err("melee_requires_on_foot");
                }
                let attacker_yaw = active
                    .owner_fields
                    .yaw
                    .ok_or("melee_attacker_facing_unavailable")?;
                let defender_yaw = self
                    .peers
                    .values()
                    .find(|p| (0x03800000 | u32::from(p.reservation.player)) == request.defender)
                    .and_then(|p| p.owner_fields.yaw)
                    .or_else(|| {
                        self.bot_combat_snapshots()
                            .into_iter()
                            .find(|b| (0x03800000 | u32::from(b.object_index)) == request.defender)
                            .and_then(|b| b.yaw)
                    })
                    .ok_or("melee_defender_facing_unavailable")?;
                return Ok(CharacterHitProfile::Melee(
                    retail_melee::RetailMeleeProfile::from_kit(
                        self.item_catalog.retail_combat()?,
                        &kit,
                        request.gear_index,
                        request.fire_mode,
                        active.modifiers.value("kCharModKnifeReach"),
                        attacker_yaw,
                        defender_yaw,
                    )?,
                ));
            }
            let equipped = if active.primary_equipped {
                active.observed_primary
            } else {
                active.observed_secondary
            }
            .ok_or("bullet_equipped_item_unavailable")?;
            return Ok(CharacterHitProfile::Retail(
                retail_combat::RetailBulletProfile::from_equipped_with_items(
                    &self.item_catalog,
                    &kit,
                    equipped,
                    request.gear_index,
                    request.fire_mode,
                    !active.is_mounted(),
                )?,
            ));
        }
        let mut kit = active
            .equipped_loadout()
            .filter(|_| active.wire_profile.catalog_item_ids_valid())
            .ok_or("unsupported_bullet_inventory")?;
        kit.handle = handle;
        kit.primary.inventory_update_id = handle.update_id;
        let equipped = if active.primary_equipped {
            active.observed_primary
        } else {
            active.observed_secondary
        }
        .ok_or("bullet_equipped_item_unavailable")?;
        Ok(CharacterHitProfile::OnFoot(
            ballistics::BallisticProfile::from_equipped_with_catalog(
                &kit,
                equipped,
                request.gear_index,
                request.fire_mode,
                &self.item_catalog,
            )?,
        ))
    }
    /// Match policy of the selected map; Alyeska Domination when no catalog is loaded.
    pub fn match_profile(&self) -> spawn_catalog::MatchProfile {
        self.spawn_catalog
            .as_ref()
            .map(|c| c.match_profile())
            .unwrap_or_default()
    }
    /// Teams in the selected world: 2, or 3 for an Escalation profile.
    pub fn team_count(&self) -> teams::TeamCount {
        self.match_profile().team_count
    }
    /// No wave running for any team of the selected world.
    fn empty_team_waves(&self) -> teams::PerTeam<Option<TeamWaveClock>> {
        teams::PerTeam::filled(self.team_count(), None)
    }
    pub fn map_name(&self) -> &str {
        self.spawn_catalog
            .as_ref()
            .map_or(ACTIVE_MAP_NAME, |c| c.map_name())
    }
    pub fn with_objective_catalog(
        mut self,
        catalog: objective_catalog::ObjectiveCatalog,
    ) -> Result<Self, &'static str> {
        if self.domination_round.is_some() {
            return Err("domination_round_objective_catalog_locked");
        }
        catalog.validate_match(self.map_name(), self.match_profile())?;
        if let Some(spawns) = &self.spawn_catalog {
            spawns.validate_objectives(Some(&catalog))?;
        }
        self.objective_world = Some(objective_control::ObjectiveWorld::new(&catalog));
        self.objective_catalog = Some(catalog);
        Ok(self)
    }
    fn validate_objective_configuration(
        &self,
        profile: wire_profile::WireProfile,
    ) -> Result<(), &'static str> {
        if let Some(spawns) = &self.spawn_catalog {
            spawns.validate_objectives(self.objective_catalog.as_ref())?;
        }
        // Interactive mode2 catalogs require the complete class-entry backend;
        // the independently configurable score/result clock is insufficient.
        if self
            .objective_catalog
            .as_ref()
            .is_some_and(|c| c.is_domination_gameplay())
            && self.domination_gameplay.is_none()
        {
            return Err("domination_gameplay_configuration_required");
        }
        objective_catalog::validate_configuration(
            self.objective_catalog.as_ref(),
            self.map_name(),
            self.match_profile(),
            profile,
        )
    }

    fn initial_objective_index(&self, squad: u16) -> Result<u16, &'static str> {
        if let Some(gameplay) = &self.domination_gameplay {
            return gameplay
                .assigned_objective(squad)
                .ok_or("objective_squad_not_configured");
        }
        if let Some(gameplay) = &self.acquisition_gameplay {
            return gameplay
                .state
                .squad(squad)
                .map(|s| s.assignment.primary_index)
                .ok_or("objective_squad_not_configured");
        }
        match &self.objective_catalog {
            Some(catalog) => {
                if let Some(world) = &self.objective_world {
                    catalog.dynamic_assignment(squad, |index| world.state(index))
                } else {
                    catalog.initial_assignment(squad)
                }
            }
            None => Err("retail_objective_catalog_required"),
        }
    }
    pub fn with_spawn_catalog(mut self, catalog: spawn_catalog::SpawnCatalog) -> Self {
        self.development_dummy_position = catalog.alternate_position();
        self.spawn_catalog = Some(catalog);
        self
    }
    /// Explicit lab opt-in. Bridge is never published on a host/game port.
    /// Opt in to joining consecutive queued Character deltas into one update
    /// per recipient when the shared queues drain.
    pub fn with_character_replication_coalescing(mut self) -> Self {
        self.coalesce_character_replication = true;
        self
    }
    /// Opt in to sending the owner's stored skill record (Character field20)
    /// in its own creation, which the client needs to offer revives.
    pub fn with_owner_skills_record(mut self) -> Self {
        self.owner_skills_record = true;
        self
    }
    /// Opt in to counting a standing v1.0 player's idle updates as proof of
    /// position when it mounts a ground vehicle.
    pub fn with_idle_mount_position(mut self) -> Self {
        self.idle_mount_position = true;
        self
    }
    pub(crate) fn idle_updates_confirm_mount_position(&self) -> bool {
        self.v212.is_some() || self.idle_mount_position
    }
    /// Opt in to a shared-frame allowance per recipient in every reply, and
    /// advertise `reply_budget::CAPABILITY` so Horizon accepts the larger replies.
    pub fn with_per_recipient_reply_budget(mut self) -> Self {
        self.per_recipient_reply_budget = true;
        self
    }
    /// 2.12 hospitals lose only their turret to damage
    /// (`MAG_GAMEPLAY_V212_HOSPITAL_TURRET_WRECK`, on by default for 2.12).
    pub(crate) fn turret_wreck_wire(&self) -> crate::structures::WreckWire {
        self.v212
            .map(|dialect| dialect.config().turret_wreck_wire)
            .unwrap_or_default()
    }
    pub(crate) fn hospital_turret_wreck(&self) -> bool {
        self.v212
            .is_some_and(|dialect| dialect.config().hospital_turret_wreck)
    }
    /// How much further than the server body radius (0.35 m) a 2.12
    /// Acquisition or Escalation character reaches a capture trigger: the 2.12 client
    /// prompts from its standing capsule (radius 0.43 m plus 0.07 m keep
    /// distance, `character.zpr`), so 0.15 m. 0 for v1.0 and other modes.
    pub(crate) fn v212_capture_reach_m(&self) -> f64 {
        if self.v212.is_some()
            && (self.acquisition_gameplay.is_some()
                || self.escalation.is_some()
                || self.interdiction.is_some())
        {
            0.5 - crate::bot_physics::Body::default().radius
        } else {
            0.0
        }
    }
    /// The 2.12 test levers (`MAG_GAMEPLAY_V212_DEV_*`); all off for v1.0.
    /// The 2.12 order hold (`MAG_GAMEPLAY_V212_ORDER_HOLD_MS`); zero for v1.0.
    pub(crate) fn v212_order_hold(&self) -> Duration {
        self.v212
            .map(|dialect| dialect.config().order_hold)
            .unwrap_or_default()
    }
    /// The 2.12 teammate damage scale set by
    /// `MAG_GAMEPLAY_V212_TEAM_DAMAGE_SCALE`; `None` when unset or for v1.0.
    pub(crate) fn v212_team_damage_scale(&self) -> Option<f32> {
        self.v212
            .and_then(|dialect| dialect.config().team_damage_scale)
            .map(protocol_v212::live::TeamDamageScale::get)
    }
    /// The crews bots form (`MAG_GAMEPLAY_V212_BOT_CREWS`); none for v1.0.
    pub(crate) fn v212_bot_crews(&self) -> protocol_v212::live::BotCrews {
        self.v212
            .map(|dialect| dialect.config().bot_crews)
            .unwrap_or_default()
    }
    /// The state a held Escalation point goes out in
    /// (`MAG_GAMEPLAY_V212_ESC_HELD_STATE`); the default for v1.0.
    pub(crate) fn v212_esc_held_state(&self) -> protocol_v212::live::EscHeldState {
        self.v212
            .map(|dialect| dialect.config().esc_held_state)
            .unwrap_or_default()
    }
    pub(crate) fn v212_dev(&self) -> protocol_v212::live::DevLevers {
        self.v212
            .map(|dialect| dialect.config().dev)
            .unwrap_or_default()
    }
    /// Starts hospitals at the configured health (`--development-hospital-health`).
    pub fn with_development_hospital_health(
        mut self,
        config: development_hospital_health::Config,
    ) -> Self {
        if !config.is_empty() {
            if let Some(world) = &mut self.bunker_world {
                world.apply_development_health(&config);
            }
            self.development_hospital_health = Some(config);
        }
        self
    }
    /// Resets the hospitals for a new match, then applies
    /// `--development-hospital-health` and records what it set.
    pub(crate) fn reset_bunker_world(&mut self, wall: u64) -> Result<(), &'static str> {
        let Some(world) = &mut self.bunker_world else {
            return Ok(());
        };
        world.reset();
        if let Some(config) = &self.development_hospital_health {
            let applied = world.apply_development_health(config);
            self.record(
                json!({"op":"development_hospital_health","hospitals":applied.iter()
                    .map(|(index, points, conditions)| json!({"index":index,
                        "quarter_points":points,"conditions":conditions}))
                    .collect::<Vec<_>>()}),
                wall,
            )?;
        }
        Ok(())
    }
    pub fn with_development_grenade_radius(mut self) -> Self {
        self.development_grenade_radius = true;
        self
    }
    pub(crate) fn development_dummy_enabled(&self) -> bool {
        self.development_dummy && self.wire_profile.catalog_item_ids_valid()
    }
    /// Refuse `reserve`/`reserve_party` with `match_not_configured` until a
    /// `configure_match` is accepted. The served bridge enables this so a
    /// restarted worker can never admit a player under the singleton default.
    pub fn require_match_configuration(&mut self) {
        self.require_match_configuration = true;
    }
    /// Explicit local target; never admitted as a fake connected client.
    pub fn with_development_dummy(mut self) -> Self {
        self.development_dummy = true;
        self
    }
    /// Lab override validated before any admission. Does not alter stored Player.
    pub fn with_development_dummy_position(
        mut self,
        position: replication::CharacterPosition,
    ) -> Result<Self, &'static str> {
        dummy::respawn_at_with_catalog_and_profile(
            2,
            0,
            position,
            &self.item_catalog,
            self.wire_profile,
        )?;
        self.development_dummy_position = Some(position);
        Ok(self)
    }
    pub fn with_development_control(mut self) -> Self {
        self.development_control = true;
        self
    }
    /// Disk-loaded geometry is queried for evidence only until map placement,
    /// filters and dynamic geometry have independent client validation.
    pub fn with_collision_world(mut self, world: collision::CollisionWorld) -> Self {
        self.collision_world = Some(world);
        self.bind_movement_layers();
        self
    }
    pub fn with_navmesh_world(mut self, mesh: navmesh::NavMesh) -> Self {
        self.navmesh_world = Some(std::sync::Arc::new(mesh));
        self.bind_movement_layers();
        self
    }
    /// The navmesh's native query contexts so far and Detour's bytes for
    /// each (see `NavMesh::query_contexts`).
    pub fn navmesh_query_contexts(&self) -> Option<(usize, usize)> {
        self.navmesh_world
            .as_deref()
            .map(navmesh::NavMesh::query_contexts)
    }
    /// Bots move against the collision layers their navmesh was baked from.
    fn bind_movement_layers(&mut self) {
        if let Some(mesh) = &self.navmesh_world {
            let layers = mesh.artifact().character_movement_layers;
            self.collision_world = self
                .collision_world
                .take()
                .map(|world| world.with_character_movement_layers(layers));
        }
    }
    pub fn into_writer(self) -> W {
        self.writer
    }
    fn record(&mut self, mut value: Value, wall_secs: u64) -> Result<(), &'static str> {
        if self.failed {
            return Err("recorder_unavailable");
        }
        value["sequence"] = json!(self.sequence + 1);
        value["unix_seconds"] = json!(wall_secs);
        let mut bytes = serde_json::to_vec(&value).map_err(|_| "record_encode_failed")?;
        bytes.push(b'\n');
        if self.written + bytes.len() as u64 > self.max_log {
            self.failed = true;
            return Err("log_limit_reached");
        }
        if self
            .writer
            .write_all(&bytes)
            .and_then(|_| self.writer.flush())
            .is_err()
        {
            self.failed = true;
            return Err("recorder_unavailable");
        }
        self.written += bytes.len() as u64;
        self.sequence += 1;
        Ok(())
    }
    pub fn handle(&mut self, request: Request, now: Duration, wall_secs: u64) -> Response {
        let Some(dialect) = self.v212 else {
            return self.handle_v1(request, now, wall_secs);
        };
        // Horizon accepts gameplay only on these replies. Control operations
        // must leave due holds queued for the next event or world-stream frame.
        let carries_messages = matches!(
            &request,
            Request::Event { .. }
                | Request::Release { .. }
                | Request::ProgressionCommitted { .. }
                | Request::RefreshProgression { .. }
                | Request::LoadoutSelectionSettled { .. }
                | Request::Hello { .. }
                | Request::AdminKill { .. }
        );
        // A Reserve replay keeps the same live transcoder. Reset only after a
        // new admission succeeds; retirement cleans up at retire_reservation_id.
        let reset_reservation = match &request {
            Request::Reserve { reservation_id, .. }
                if self.reservation_actor(reservation_id).is_none()
                    && self.results_owner(reservation_id).is_none() =>
            {
                Some(reservation_id.clone())
            }
            _ => None,
        };
        let request = match self.v212_inbound(dialect, request, now, wall_secs) {
            Ok(request) => request,
            Err(response) => return *response,
        };
        let entering_reservation = match &request {
            Request::Event {
                reservation_id,
                payload_hex,
                rt_type: 0x3d,
                plugin_id: Some(1),
                ..
            } if payload_hex == "0007" => Some(reservation_id.clone()),
            _ => None,
        };
        let mut response = self.handle_v1(request, now, wall_secs);
        if response.ok {
            // The shared engine validates identity, route and entry readiness.
            // Raw EnterGame bytes alone must never open a recipient's holds.
            if let Some(reservation_id) = entering_reservation
                && (self
                    .reservation_actor(&reservation_id)
                    .is_some_and(|actor| actor.entered_game)
                    // Its match was archived while it loaded: it enters for the results.
                    || self
                        .results_owner(&reservation_id)
                        .and_then(|cohort| cohort.actors.get(&reservation_id))
                        .is_some_and(Active::may_enter_game))
                && let Some(holds) = self.v212_holds.as_mut()
            {
                holds.entered(&reservation_id);
            }
            if let Some(reservation_id) = reset_reservation {
                self.v212_sequences.remove(&reservation_id);
                self.v212_game_state.remove(&reservation_id);
                self.v212_final_rows.remove(&reservation_id);
                self.v212_followers.remove(&reservation_id);
                self.v212_surplus.forget(&reservation_id);
                if let Some(holds) = self.v212_holds.as_mut() {
                    holds.forget(&reservation_id);
                }
            }
            if carries_messages {
                self.v212_outbound(dialect, &mut response, now, wall_secs);
                let carries_waiting = !self.world_tick_enabled;
                self.bound_v212_reply(&mut response, carries_waiting, wall_secs);
            }
        }
        response
    }
    /// Enables protocol 1793 worlds behind the live transcoder. Call only with
    /// the operator's `MAG_GAMEPLAY_PROTOCOL_1793=1` opt-in.
    pub fn enable_protocol_1793(
        &mut self,
        opt_in: protocol_v212::OptIn,
        config: protocol_v212::live::LiveConfig,
    ) {
        self.v212_enabled = Some((opt_in, config));
    }
    /// Refuses a world whose settings ask for bots it hasn't the rules for:
    /// they don't stop for enemies, so without the collision rules they would
    /// drive through them.
    pub fn check_bot_crews(&self) -> Result<(), &'static str> {
        let crews = self.v212_enabled.as_ref();
        let crews = crews.map_or_else(Default::default, |(_, config)| config.bot_crews);
        if self.vehicle_collision_rules.is_some() {
            Ok(())
        } else if crews.escorts {
            Err("v212_bot_escorts_need_vehicle_collision_rules")
        } else if crews.apcs {
            Err("v212_bot_apcs_need_vehicle_collision_rules")
        } else {
            Ok(())
        }
    }
    /// Rewrites a 1793 client event to its v1.0 form. A message the engine has
    /// no counterpart for is answered with success and recorded once by
    /// number and length; an invalid one is refused. Payload bytes are never
    /// recorded here, so a 2.12 claim's OpenPSID cannot reach the log.
    fn v212_inbound(
        &mut self,
        dialect: protocol_v212::live::Dialect,
        mut request: Request,
        now: Duration,
        wall_secs: u64,
    ) -> Result<Request, Box<Response>> {
        if request.validate().is_err() {
            return Ok(request);
        }
        let Request::Event {
            request_id,
            payload_hex,
            reservation_id,
            world_id,
            player_id,
            direction: Direction::ClientToServer,
            rt_type,
            plugin_id,
            ..
        } = &mut request
        else {
            return Ok(request);
        };
        let bytes = protocol::decode_hex(payload_hex);
        let wire = bytes
            .get(..2)
            .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
        if let Some(corpse) = dialect.weapon_scavenge_corpse(&bytes)
            && (*rt_type, *plugin_id) == (0x3d, Some(1))
        {
            match self.request_weapon_scavenge(
                reservation_id,
                *world_id,
                *player_id,
                corpse,
                now,
                wall_secs,
            ) {
                Ok(true) => return Err(Box::new(Response::success(request_id.clone()))),
                // Not an admitted player's own message: ignored below, as
                // without the setting.
                Ok(false) => {}
                Err(code) => return Err(Box::new(Response::error(request_id.clone(), code))),
            }
        }
        match dialect.inbound(&bytes) {
            Ok(protocol_v212::live::Inbound::Forward(mut v1)) => {
                // NAKs and correction acknowledgements name 2.12 sequences.
                if let Some(map) = self.v212_sequences.get(reservation_id.as_str())
                    && !map.is_identity()
                {
                    if let Some((_, nak)) = protocol_v212::live::update_sequences(&v1)
                        && nak != 0
                    {
                        protocol_v212::live::set_update_nak(&mut v1, map.inbound(nak));
                    }
                    protocol_v212::live::map_correction_ack_server_sequences(&mut v1, |s| {
                        map.inbound(s)
                    });
                }
                *payload_hex = protocol::encode_hex(&v1);
                Ok(request)
            }
            Ok(protocol_v212::live::Inbound::Ignore(reason)) => {
                let (request_id, reservation_id, player_id) =
                    (request_id.clone(), reservation_id.clone(), *player_id);
                if let Err(code) = self.note_v212(
                    true,
                    wire,
                    reason,
                    &reservation_id,
                    player_id,
                    bytes.len(),
                    wall_secs,
                ) {
                    return Err(Box::new(Response::error(request_id, code)));
                }
                Err(Box::new(Response::success(request_id)))
            }
            Err(reason) => {
                let (request_id, reservation_id, player_id) =
                    (request_id.clone(), reservation_id.clone(), *player_id);
                if let Err(code) = self.note_v212(
                    true,
                    wire,
                    reason,
                    &reservation_id,
                    player_id,
                    bytes.len(),
                    wall_secs,
                ) {
                    return Err(Box::new(Response::error(request_id, code)));
                }
                Err(Box::new(Response::error(request_id, reason)))
            }
        }
    }
    /// Rewrites every engine message to its 2.12 form, in order. A message
    /// with no 2.12 form is dropped and recorded once per number and reason.
    fn v212_outbound(
        &mut self,
        dialect: protocol_v212::live::Dialect,
        response: &mut Response,
        now: Duration,
        wall_secs: u64,
    ) {
        // World ticks also use this boundary; an error cannot deliver or consume holds.
        if !response.ok {
            return;
        }
        let mut messages = std::mem::take(&mut response.messages).into_iter();
        while let Some(message) = messages.next() {
            let bytes = protocol::decode_hex(&message.payload_hex);
            let wire = bytes
                .get(..2)
                .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
            let mut out = if wire == 0x0005 {
                // Read now, like the map name in this GameInfo, so both are
                // about one level.
                let vehicles = self
                    .spawn_catalog
                    .as_ref()
                    .is_some_and(spawn_catalog::SpawnCatalog::has_vehicle_spawns);
                dialect.with_vehicle_spawns(vehicles).outbound(&bytes)
            } else {
                dialect.outbound(&bytes)
            };
            if wire == 0x0005 {
                self.correct_clock_end(&mut out.messages, now);
            }
            // A recipient's last own StatUpdate before CharacterStatsComplete
            // is its end-of-game sheet, which 2.12 takes again with the
            // trailing bit set just before Complete. The bounded drain can
            // split the end-of-game rows over replies, so the row is kept
            // per recipient rather than looked for in this reply alone.
            if wire == 0x0204 && bytes.get(2..4) == Some(&message.player_id.to_be_bytes()) {
                self.v212_final_rows
                    .insert(message.reservation_id.clone(), bytes.clone());
            } else if wire == 0x0205
                && let Some(row) = self.v212_final_rows.remove(&message.reservation_id)
            {
                // Its own row already noted any stat without a 2.12 ID.
                out.messages
                    .splice(0..0, dialect.final_sheet(&row).messages);
            }
            // For the recipient whose own player got into or out of a ground
            // vehicle, behind this update and with a number of its own.
            let carried = [response.messages.as_slice(), messages.as_slice()];
            let follow = self.v212_follow(dialect, &message, &bytes, &mut out, carried);
            // A split update's parts take consecutive 2.12 sequences; later
            // updates follow them (identity until the first split).
            let mut first_sequence = None;
            if let Some((sequence, _)) = protocol_v212::live::update_sequences(&bytes) {
                let is_update = |m: &Vec<u8>| m.starts_with(&[0x00, 0x08]);
                let parts = out.messages.iter().filter(|m| is_update(m)).count().max(1);
                let map = self
                    .v212_sequences
                    .entry(message.reservation_id.clone())
                    .or_default();
                let extra = usize::from(follow.is_some());
                let first = map.outbound(sequence, (parts + extra) as u32);
                first_sequence = Some(first);
                let mut next = first;
                for part in out.messages.iter_mut().filter(|m| is_update(m)) {
                    protocol_v212::live::set_update_sequence(part, next);
                    next = next.wrapping_add(1);
                }
                for part in out.deferred.iter_mut().filter(|m| is_update(m)) {
                    protocol_v212::live::set_update_sequence(part, first);
                }
                if let Some(mut follow) = follow {
                    let last = first.wrapping_add(parts as u32);
                    protocol_v212::live::set_update_sequence(&mut follow, last);
                    // Behind the vehicle, wherever that waits.
                    if dialect.defers_ground() {
                        out.deferred.push(follow);
                    } else {
                        out.messages.push(follow);
                    }
                }
            }
            if dialect.config().hexdump {
                // ObjectUpdates, CharacterStats(+Complete) and ClockEndGameTime.
                let dumped = |m: &&Vec<u8>| {
                    matches!(
                        m.get(..2),
                        Some([0x00, 0x08]) | Some([0x02, 0x15 | 0x16 | 0x0e])
                    )
                };
                for payload in out.messages.iter().filter(dumped) {
                    let _ = self.record(
                        json!({"op":"v212_update_hex","reservation_id":message.reservation_id,
                            "player_id":message.player_id,"hex":protocol::encode_hex(payload)}),
                        wall_secs,
                    );
                }
            }
            for reason in out.notes {
                // A full log already stops the engine; the message still goes out.
                let _ = self.note_v212(
                    false,
                    wire,
                    reason,
                    &message.reservation_id,
                    message.player_id,
                    bytes.len(),
                    wall_secs,
                );
            }
            for payload in out.messages {
                let gameplay = !protocol_v212::hold::passes(&payload);
                let outbound = OutboundMessage {
                    payload_hex: protocol::encode_hex(&payload),
                    ..message.clone()
                };
                let outbound = match self.v212_holds.as_mut() {
                    Some(holds) => {
                        let config = dialect.config();
                        let state = self
                            .v212_game_state
                            .entry(message.reservation_id.clone())
                            .or_default();
                        let preview = (payload.starts_with(&[0x00, 0x08])
                            && state.observe(&bytes, config.squad_entries, &config.indices))
                        .then(|| {
                            let mut p = state.full_update(config.game_state_flags);
                            if let Some(first) = first_sequence {
                                protocol_v212::live::set_update_sequence(&mut p, first);
                            }
                            let size = p.len();
                            (
                                OutboundMessage {
                                    payload_hex: protocol::encode_hex(&p),
                                    ..message.clone()
                                },
                                size,
                            )
                        });
                        holds.offer(
                            &message.reservation_id,
                            (outbound, payload.len()),
                            gameplay,
                            preview,
                            now,
                        )
                    }
                    None => Some(outbound),
                };
                response.messages.extend(outbound);
            }
            for payload in out.deferred {
                let deferred = OutboundMessage {
                    payload_hex: protocol::encode_hex(&payload),
                    ..message.clone()
                };
                let now_out = match self.v212_holds.as_mut() {
                    Some(holds) => holds.defer(&message.reservation_id, (deferred, payload.len())),
                    None => Some(deferred),
                };
                response.messages.extend(now_out);
            }
        }
        let surplus = &self.v212_surplus;
        let holds = self.v212_holds.as_ref();
        self.bot_vehicles.held_updates_leave(now, |id| {
            surplus.waits_for(id) || holds.is_some_and(|holds| holds.waits_for(id))
        });
        let Some(holds) = self.v212_holds.as_mut() else {
            return;
        };
        let (waiting, waiting_bytes) = self.v212_surplus.size();
        let bytes: usize = response
            .messages
            .iter()
            .map(|m| m.payload_hex.len() / 2)
            .sum();
        let (released, stages) = holds.drain(
            now,
            protocol_v212::hold::REPLY_MESSAGES.saturating_sub(response.messages.len() + waiting),
            protocol_v212::hold::REPLY_BYTES.saturating_sub(bytes + waiting_bytes),
        );
        response.messages.extend(released);
        for stage in stages {
            let mut record = json!({"op":"v212_snapshot_stage","reservation_id":stage.reservation_id,
                "stage":stage.stage,"trigger":stage.trigger,"queued":stage.queued});
            if stage.stage == "gamestate_sent"
                && let Some(state) = self.v212_game_state.get(&stage.reservation_id)
            {
                // Every field as sent: recorded values, else defaults.
                record["game_state_fields"] = json!(state.describe());
                record["game_state_flags_override"] = json!(dialect.config().game_state_flags);
            }
            let _ = self.record(record, wall_secs);
        }
    }
    /// The update that tells `message`'s recipient how to follow the ground
    /// vehicles its own player got into or left ([`protocol_v212::follow`]), to
    /// go out behind `out`, the 2.12 form of engine update `v1`. `carried`: what
    /// the reply has already, in 2.12 form, and what is still to come, in v1.0
    /// form. Horizon refuses a reply past its limits as a whole, so without room
    /// for one more there is none, not even for a `v1` sent again: that leaves
    /// the number it had unused, and the client can ask for it once more.
    fn v212_follow(
        &mut self,
        dialect: protocol_v212::live::Dialect,
        message: &OutboundMessage,
        v1: &[u8],
        out: &mut protocol_v212::live::Outbound,
        carried: [&[OutboundMessage]; 2],
    ) -> Option<Vec<u8>> {
        let interval = dialect.config().follow_interval()?;
        let (sequence, _) = protocol_v212::live::update_sequences(v1)?;
        let limits = self.shared_reply_limits();
        if !out.news.is_empty() && !self.v212_followers.contains_key(&message.reservation_id) {
            let id = message.reservation_id.clone();
            self.v212_followers.insert(id, Default::default());
        }
        let follower = self.v212_followers.get_mut(&message.reservation_id)?;
        let changes = follower.changes(sequence, message.player_id, &out.news, interval);
        if changes.is_empty() {
            return None;
        }
        let Ok(follow) = dialect.follow_update(v1, &changes) else {
            out.notes.push("v212_vehicle_follow_not_encoded");
            return None;
        };
        // What waits already goes ahead of it.
        let (waiting, waiting_bytes) = self.v212_surplus.size();
        let mut count = 1 + waiting;
        let mut bytes = follow.len() + waiting_bytes;
        let mut add = |length: usize| {
            count += 1;
            bytes += length;
        };
        let [done, to_come] = carried;
        done.iter().for_each(|m| add(m.payload_hex.len() / 2));
        let own = out.messages.iter().chain(&out.deferred);
        own.for_each(|m| add(m.len()));
        for message in to_come {
            let v1 = protocol::decode_hex(&message.payload_hex);
            // It can grow, or become several.
            let out = dialect.outbound(&v1);
            let own = out.messages.iter().chain(&out.deferred);
            own.for_each(|m| add(m.len()));
            // CharacterStatsComplete goes out behind one more sheet.
            if v1.starts_with(&[0x02, 0x05]) {
                add(replication::MAX_UPDATE_BYTES);
            }
        }
        if count > limits.messages || bytes > limits.payload_bytes {
            return None;
        }
        follower.sent(sequence, changes);
        Some(follow)
    }
    #[allow(clippy::too_many_arguments)]
    fn note_v212(
        &mut self,
        from_client: bool,
        wire: u16,
        reason: &'static str,
        reservation_id: &str,
        player_id: u16,
        payload_bytes: usize,
        wall_secs: u64,
    ) -> Result<(), &'static str> {
        let count = self
            .v212_noted
            .entry((from_client, wire, reason))
            .or_default();
        *count += 1;
        if !self
            .v212_noted_players
            .insert((from_client, wire, reason, player_id))
        {
            return Ok(());
        }
        self.record(
            json!({"op":"v212_transcode_note","direction":if from_client {"client"} else {"server"},
                "message":format!("{wire:#06x}"),"reason":reason,"reservation_id":reservation_id,
                "player_id":player_id,"payload_bytes":payload_bytes}),
            wall_secs,
        )
    }
    /// Whether a 1793 world's clients never receive this mount: hospitals
    /// (emplacements) or ground vehicles, when their family is not sent.
    /// Whether a 1793 client was never sent ground vehicle `index` (the
    /// `ground` family off, or `MAG_GAMEPLAY_V212_GROUND_ONLY` naming another).
    pub(crate) fn v212_ground_hidden(&self, index: u16) -> bool {
        self.v212
            .is_some_and(|dialect| !dialect.config().indices.vehicles().ground_sent(index))
    }
    /// Whether ground vehicle `index` of a Domination or Interdiction world
    /// exists only in the simulation, because no client was sent it. Such a
    /// vehicle keeps its respawn cycle and wave, but has no collision body (so blasts and
    /// projectiles pass it), and never blasts, moves or crushes a character.
    /// Objectives and scoring do not read vehicles.
    pub(crate) fn unsent_ground(&self, index: u16) -> bool {
        matches!(
            self.match_profile().game_type,
            2 | teams::INTERDICTION_GAME_TYPE
        ) && self.v212_ground_hidden(index)
    }
    /// Whether a 1793 world's clients never receive its helicopters (the
    /// `helo` family off).
    pub(crate) fn v212_helo_hidden(&self) -> bool {
        self.v212
            .is_some_and(|dialect| !dialect.config().indices.vehicles().helos())
    }
    pub(crate) fn v212_mount_hidden(&self, hospital: bool) -> bool {
        self.v212.is_some_and(|dialect| {
            let families = dialect.config().indices.vehicles();
            if hospital {
                !families.emplacements()
            } else {
                !families.ground()
            }
        })
    }
    /// How often the 1793 transcoder dropped or changed something, by
    /// (from the client, message number, reason).
    pub fn v212_notes(&self) -> &std::collections::BTreeMap<(bool, u16, &'static str), u64> {
        &self.v212_noted
    }
    fn handle_v1(&mut self, request: Request, now: Duration, wall_secs: u64) -> Response {
        let refresh = matches!(&request, Request::RefreshProgression { .. });
        if !refresh {
            self.last_wall_secs = wall_secs;
        }
        let request_id = request.header().1.to_owned();
        // Public callers can construct Request without going through parse_request.
        if let Err(code) = request.validate() {
            return Response::error(
                if identifier(&request_id, 1) {
                    request_id
                } else {
                    String::new()
                },
                code,
            );
        }
        if self.require_match_configuration
            && !self.match_configured
            && matches!(
                &request,
                Request::Reserve { .. } | Request::ReserveParty { .. }
            )
        {
            return Response::error(request_id, "match_not_configured");
        }
        if self.refuses_while_draining(&request) {
            return Response::error(request_id, worker_drain::REFUSAL);
        }
        if let Request::AdminKill {
            reservation_id,
            world_id,
            player_id,
            operator,
            reason,
            ..
        } = request
        {
            return self.admin_kill(
                request_id,
                reservation_id,
                world_id,
                player_id,
                operator,
                reason,
                now,
                wall_secs,
            );
        }
        if let Some(result) = self.handle_party_request(&request, now, wall_secs) {
            return match result {
                Ok(reply) => Response {
                    party_reservation: Some(reply),
                    ..Response::success(request_id)
                },
                Err(code) => Response::error(request_id, code),
            };
        }
        // A client whose ProtocolInfo named another protocol is never decoded
        // again: 2.12 reuses v1.0 message numbers for different messages.
        if let Request::Event { reservation_id, .. } = &request
            && self
                .reservation_actor(reservation_id)
                .is_some_and(|actor| actor.refused_protocol.is_some())
        {
            return Response::error(request_id, wire_profile::CLIENT_PROTOCOL_REFUSED);
        }
        // Public validation above guarantees bounded, valid hex. Own the bytes
        // here so every wrapper and planner can borrow one complete decode.
        let bytes = match &request {
            Request::Event { payload_hex, .. } => protocol::decode_hex(payload_hex),
            _ => Vec::new(),
        };
        let decoded = match &request {
            Request::Event {
                reservation_id,
                player_id,
                ..
            } => {
                let retained = self.results_owner(reservation_id);
                Some(DecodedEvent::with_vehicle_ownership(
                    &bytes,
                    *player_id,
                    retained.map_or(self.wire_profile, |c| c.profile),
                    retained.is_none() && self.ground_driver_enabled(),
                    retained.is_none() && self.has_hospital_turrets(),
                    retained.is_none() && self.has_ground_turrets(),
                ))
            }
            _ => None,
        };
        if let Some(code) = self.refuse_client_protocol(&request, decoded.as_ref(), wall_secs) {
            return Response::error(request_id, code);
        }
        if let Some(code) = self.refuse_undecodable_claim(&request, decoded.as_ref(), wall_secs) {
            return Response::error(request_id, code);
        }
        let hello = matches!(&request, Request::Hello { .. });
        // A legacy single worker can also receive configure_match before
        // its new control plane binds and discards the previous outbox.
        let configuring = matches!(&request, Request::ConfigureMatch { .. });
        let wants_sheets = matches!(
            &request,
            Request::Hello {
                career_statistics: true,
                ..
            }
        );
        let selection = matches!(&request, Request::SelectMatchProfile { .. });
        let terminal_allowed = matches!(
            &request,
            Request::Event { .. } | Request::Release { .. } | Request::ProgressionCommitted { .. }
        );
        // A retained operation can arrive while a different cohort is itself
        // terminal. Its metadata must name the same exact cohort as its payload.
        let terminal_context = match &request {
            Request::Event { reservation_id, .. } | Request::Release { reservation_id, .. } => self
                .results_owner(reservation_id)
                .map(|c| Some(c.terminal.clone()))
                .or_else(|| {
                    self.released_reservations
                        .contains(reservation_id)
                        .then_some(None)
                }),
            Request::ProgressionCommitted { reward_id, .. } if reward_id.starts_with("career-") => {
                Some(None)
            }
            Request::ProgressionCommitted { reward_id, .. } => self
                .pending_rewards
                .get(reward_id)
                .and_then(|r| self.results_cohorts.get(&r.match_id))
                .map(|c| Some(c.terminal.clone()))
                .or_else(|| {
                    self.committed_rewards
                        .contains_key(reward_id)
                        .then_some(None)
                }),
            _ => None,
        };
        let result = self.apply_shared(request, decoded.as_ref(), now, wall_secs);
        if result.is_ok() && !self.world_tick_enabled && !hello {
            self.checkpoint_statistics(now);
        }
        match result {
            Ok(_) if refresh => Response::success(request_id),
            Ok(messages) => {
                let mut response = Response {
                    messages,
                    loadout_selections: self.pending_loadout_selections(),
                    selected_match: if selection {
                        self.selected_match.clone()
                    } else {
                        None
                    },
                    match_terminal: if terminal_allowed {
                        terminal_context.unwrap_or_else(|| self.match_terminal.clone())
                    } else {
                        None
                    },
                    ..if hello {
                        self.discovery_response(request_id)
                    } else {
                        Response::success(request_id)
                    }
                };
                if hello || configuring {
                    self.poll_rewards(&mut response, wants_sheets);
                } else {
                    response.rewards = self.offered_rewards(now);
                }
                response
            }
            Err(code) => Response::error(request_id, code),
        }
    }
    fn reservation_actor(&self, reservation_id: &str) -> Option<&Active> {
        self.active
            .as_ref()
            .filter(|actor| actor.reservation.id == reservation_id)
            .or_else(|| self.peers.get(reservation_id))
    }
    /// Pins a refusal on a client whose ProtocolInfo (0x0002, the same layout in
    /// every retail protocol) does not name its profile's protocol. The refusal is
    /// recorded before it takes effect; every later event from that reservation is
    /// refused without being decoded.
    fn refuse_client_protocol(
        &mut self,
        request: &Request,
        decoded: Option<&DecodedEvent<'_>>,
        wall_secs: u64,
    ) -> Option<&'static str> {
        let (
            Request::Event {
                reservation_id,
                world_id,
                player_id,
                ..
            },
            Some(DecodedEvent {
                message: Ok(protocol::GameMessage::ProtocolInfo(info)),
                ..
            }),
        ) = (request, decoded)
        else {
            return None;
        };
        let actor = self.reservation_actor(reservation_id)?;
        let expected = if self.v212.is_some() {
            wire_profile::RETAIL_V212_PROTOCOL
        } else {
            actor.wire_profile.protocol()
        };
        if info.protocol == expected
            || actor.reservation.world != *world_id
            || actor.reservation.player != *player_id
        {
            return None;
        }
        let reason = wire_profile::protocol_refusal(
            actor.wire_profile.application_id(),
            Some(info.protocol),
        )
        .map_or(
            wire_profile::CLIENT_PROTOCOL_REFUSED,
            wire_profile::ProtocolRefusal::code,
        );
        if let Err(code) = self.record(
            json!({"op":"client_protocol_refused","reservation_id":reservation_id,
                "player_id":player_id,"protocol":info.protocol,"build":info.build,
                "expected_protocol":expected,"reason":reason}),
            wall_secs,
        ) {
            return Some(code);
        }
        let actor = if self
            .active
            .as_ref()
            .is_some_and(|actor| actor.reservation.id == *reservation_id)
        {
            self.active.as_mut()
        } else {
            self.peers.get_mut(reservation_id)
        }?;
        actor.refused_protocol = Some(info.protocol);
        Some(wire_profile::CLIENT_PROTOCOL_REFUSED)
    }
    /// A 2.12-shaped claim that this profile cannot decode is refused and recorded
    /// by length only. 2.12 appends the console OpenPSID, a hardware identifier
    /// that must never reach the evidence log, which records every other event's
    /// raw payload. A v1.0 claim never has that shape, so v1.0 is unchanged.
    fn refuse_undecodable_claim(
        &mut self,
        request: &Request,
        decoded: Option<&DecodedEvent<'_>>,
        wall_secs: u64,
    ) -> Option<&'static str> {
        let (
            Request::Event {
                reservation_id,
                player_id,
                ..
            },
            Some(DecodedEvent {
                bytes,
                message: Err(reason),
                ..
            }),
        ) = (request, decoded)
        else {
            return None;
        };
        let profile = self.reservation_actor(reservation_id)?.wire_profile;
        let claim = profile.wire_message_type(0x0003).to_be_bytes();
        if bytes.get(..2) != Some(&claim[..]) || !protocol_v212::first_match::has_claim_shape(bytes)
        {
            return None;
        }
        if let Err(code) = self.record(
            json!({"op":"claim_refused","reservation_id":reservation_id,"player_id":player_id,
                "payload_bytes":bytes.len(),"reason":reason}),
            wall_secs,
        ) {
            return Some(code);
        }
        Some(CLAIM_REFUSED)
    }
    fn discovery_response(&self, request_id: String) -> Response {
        let mut capabilities = vec![
            match_cohorts::CAPABILITY.into(),
            loadout_selection::CAPABILITY.into(),
            loadout_refresh::CAPABILITY.into(),
            loadout_refresh::LAYOUT_CAPABILITY.into(),
            frago::CAPABILITY.into(),
            frago::ACTION_CAPABILITY.into(),
            frago::OBJECTIVE_CAPABILITY.into(),
            objective_rewards::EXTENDED_CAPABILITY.into(),
            repair_rewards::CAPABILITY.into(),
            firearm_assists::XP_CAPABILITY.into(),
            admin_kill::CAPABILITY.into(),
        ];
        // The lobby learns the worker's capabilities before configure_match
        // selects its first protocol. Admission still requires 1793.
        if self.career_available() {
            capabilities.push("career_statistics_v1".into());
            capabilities.push("career_statistics_subscription_v1".into());
        }
        if self.per_recipient_reply_budget {
            capabilities.push(reply_budget::CAPABILITY.into());
        }
        if self.voice.is_some() {
            capabilities.push(voice_routing::CAPABILITY.into());
        }
        let match_profiles = self
            .match_profiles
            .as_ref()
            .map_or_else(Vec::new, |registry| {
                capabilities.push(match_profiles::CAPABILITY.into());
                if registry.has_bot_fill() {
                    capabilities.push(match_profiles::BOT_FILL_CAPABILITY.into());
                }
                // Only rows above the legacy world size carry human caps; a
                // registry without one keeps its discovery reply unchanged.
                if registry.has_large_world() {
                    capabilities.push(world_capacity::CAPABILITY.into());
                }
                // Only a registry with an Escalation row advertises it, so no
                // existing world's discovery reply changes.
                if registry.has_three_faction_profiles() {
                    capabilities.push(teams::THREE_FACTION_PROFILES_CAPABILITY.into());
                }
                if self.party_reservations.enabled() {
                    capabilities.push(party_reservation::CAPABILITY.into());
                    capabilities.push(party_reservation::LATE_ENTRY_CAPABILITY.into());
                    registry.party_summaries()
                } else {
                    registry.summaries()
                }
            });
        Response {
            capabilities,
            match_profiles,
            ..Response::success(request_id)
        }
    }

    /// Configured hello never advances gameplay or settles an outbox receipt.
    /// Only the exact validated fence permits reading the pending batches.
    pub fn describe_worker(
        &mut self,
        request_id: String,
        fenced: bool,
        career_statistics: bool,
    ) -> Response {
        let mut response = self.discovery_response(request_id);
        response
            .capabilities
            .push(worker_identity::CAPABILITY.into());
        if fenced {
            self.poll_rewards(&mut response, career_statistics);
            response.loadout_selections = self.pending_loadout_selections();
        }
        response
    }

    fn apply(
        &mut self,
        request: Request,
        decoded: Option<&DecodedEvent<'_>>,
        now: Duration,
        wall_secs: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        // Process owner fields and projectile reports even when world durability
        // needs a reply. The bridge permits one reply per event, so defer health
        // publication while a spawn/replay packet has priority. Periodic clocks
        // yield to pending durability so idle one-update-per-second clients
        // cannot starve world health changes.
        let health_update = matches!(
            &request,
            Request::Event {
                transport: Transport::Udp,
                rt_type: 0x3d,
                plugin_id: Some(1),
                ..
            }
        ) && decoded.and_then(DecodedEvent::owner_update).is_some_and(
            |(update, _)| update.header.client_index == 0 && update.header.nak_sequence == 0,
        );
        let messages = self.apply_core(request, decoded, now, wall_secs)?;
        if messages.is_empty()
            && health_update
            && let Some(decoded) = decoded
        {
            if let Some(messages) = self.structure_event(&decoded.message, now, wall_secs)? {
                return Ok(messages);
            }
            if let Some(messages) = self.tick_bunkers(now, wall_secs)? {
                return Ok(messages);
            }
        }
        Ok(messages)
    }
    fn apply_core(
        &mut self,
        request: Request,
        decoded: Option<&DecodedEvent<'_>>,
        now: Duration,
        wall_secs: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        if self.failed {
            return Err("recorder_unavailable");
        }
        if self
            .active
            .as_ref()
            .is_some_and(|a| now.saturating_sub(a.last_event) >= IDLE_TIMEOUT)
        {
            let id = self.active.as_ref().unwrap().reservation.id.clone();
            self.record(json!({"op":"expired","reservation_id":id}), wall_secs)?;
            self.retire_reservation_id(&id);
            let mut removed = self.active.take().unwrap();
            self.remember_round_participant(&mut removed, now);
            if self.peers.is_empty() {
                self.reset_empty_gameplay_world();
                self.clear_bot_world();
                self.team_waves = self.empty_team_waves();
                self.shared_drain_cursor = 0;
                self.last_published_rosters.clear();
                self.world_epoch = None;
                self.match_epoch = None;
                self.match_started = self.starts_without_quorum();
            }
        }
        match request {
            Request::ReserveParty { .. } | Request::ReleaseParty { .. } => {
                Err("party_reservation_requires_bridge_handler")
            }
            Request::SelectMatchProfile {
                formation_id,
                profile_id,
                ..
            } => self.select_match_profile(formation_id, profile_id, wall_secs),
            Request::Hello { .. } => self
                .record(
                    json!({"op":"ready","bridge_version":BRIDGE_VERSION}),
                    wall_secs,
                )
                .map(|_| Vec::new()),
            Request::ProgressionCommitted { .. }
            | Request::RefreshProgression { .. }
            | Request::LoadoutSelectionSettled { .. }
            | Request::RefreshLoadouts { .. }
            | Request::AdminKill { .. } => {
                unreachable!("handled before actor selection")
            }
            Request::ConfigureMatch {
                minimum_players,
                minimum_players_per_team,
                maximum_players,
                application_id,
                protocol,
                ..
            } => {
                // Select by protocol first: 2.12 shares the retail application
                // ID, and its clients must never reach the v1.0 message table.
                // With the operator's opt-in, 1793 selects the live transcoder
                // in front of the v1.0 retail engine.
                let dialect = match (protocol, self.v212_enabled) {
                    (Some(wire_profile::RETAIL_V212_PROTOCOL), Some((opt_in, config)))
                        if application_id == 20231 =>
                    {
                        let owners: Vec<(u16, u8)> = self
                            .objective_catalog
                            .as_ref()
                            .map(|catalog| catalog.owner_teams().collect())
                            .unwrap_or_default();
                        let acquisition: Vec<(u16, u8, bool)> = self
                            .acquisition_gameplay
                            .as_ref()
                            .map(|runtime| runtime.state.owner_teams().collect())
                            .unwrap_or_default();
                        let interdiction_posts: Vec<u16> = self
                            .interdiction_config
                            .as_ref()
                            .filter(|_| {
                                self.match_profile().game_type == teams::INTERDICTION_GAME_TYPE
                            })
                            .map(|config| config.captures().map(|post| post.object_index).collect())
                            .unwrap_or_default();
                        Some(
                            protocol_v212::live::Dialect::new(opt_in, config)
                                .with_interdiction_objectives(interdiction_posts)
                                .with_objective_owners(owners)
                                .with_acquisition_objectives(acquisition)
                                .with_team_count(self.team_count()),
                        )
                    }
                    _ => None,
                };
                if let Some(refusal) = wire_profile::protocol_refusal(application_id, protocol)
                    && dialect.is_none()
                {
                    self.record(
                        json!({"op":"gameplay_protocol_refused","application_id":application_id,
                            "protocol":protocol,"reason":refusal.code()}),
                        wall_secs,
                    )?;
                    return Err(refusal.code());
                }
                if self.match_profile().game_type == teams::INTERDICTION_GAME_TYPE
                    && dialect.is_none()
                {
                    return Err("interdiction_requires_protocol_1793");
                }
                if self.map_border.is_some() && dialect.is_none() {
                    return Err("map_border_requires_protocol_1793");
                }
                // Three teams exist only for a selected Escalation profile on a
                // 1793 world; anything else is refused here, never at runtime.
                let teams = self.team_count();
                if teams != teams::TeamCount::TWO
                    && (self.match_profiles.is_none()
                        || self.selected_match.is_none()
                        || self.match_profile().game_type != teams::ESCALATION_GAME_TYPE
                        || dialect.is_none())
                {
                    self.record(
                        json!({"op":"gameplay_team_count_refused","application_id":application_id,
                            "protocol":protocol,"team_count":teams,
                            "game_type":self.match_profile().game_type}),
                        wall_secs,
                    )?;
                    return Err("three_teams_require_escalation_1793_profile");
                }
                if minimum_players_per_team.team_count() != teams {
                    return Err("invalid_team_quorum");
                }
                // A selected bot-filled profile may start with one human; bots
                // fill both sides. Every other profile keeps one human per side.
                let bot_filled = self.selected_match.is_some() && self.bot_registry.enabled();
                if self.match_profiles.is_some()
                    && !bot_filled
                    && (minimum_players < 2 || minimum_players_per_team.contains(&0))
                {
                    return Err("match_profiles_require_two_human_sides");
                }
                if self
                    .runtime_application_id
                    .is_some_and(|selected| selected != application_id)
                {
                    return Err("runtime_application_mismatch");
                }
                if minimum_players == 0
                    || minimum_players > maximum_players
                    || maximum_players > self.human_admission_capacity_for(application_id)
                {
                    return Err("invalid_match_limits");
                }
                self.validate_team_quorum(minimum_players_per_team, maximum_players)?;
                if self.active.is_some() || !self.peers.is_empty() {
                    // A reconnecting legacy Horizon re-sends its configuration.
                    // The same limits on a configured worker are confirmed without
                    // touching the running match; anything else stays locked.
                    // Profile formations always configure an empty world.
                    if self.match_configured
                        && self.match_profiles.is_none()
                        && self.v212 == dialect
                        && self.wire_profile.application_id() == application_id
                        && self.minimum_players == minimum_players
                        && self.minimum_players_per_team == minimum_players_per_team
                        && self.maximum_players == maximum_players
                    {
                        self.record(json!({"op":"match_configuration_confirmed","application_id":application_id,"minimum_players":minimum_players,"minimum_players_per_team":minimum_players_per_team,"maximum_players":maximum_players}),wall_secs)?;
                        return Ok(Vec::new());
                    }
                    return Err("match_configuration_locked");
                }
                let profile = self
                    .wire_profiles
                    .profile(application_id)?
                    .with_team_count(teams)?;
                if application_id == 20231 {
                    self.item_catalog
                        .validate_bootstrap_profile(&self.match_profile())?;
                }
                self.validate_objective_configuration(profile)?;
                // Escalation's match starts with each configured world.
                let escalation = self
                    .fresh_escalation_with(dialect.map(|d| d.config().dev).unwrap_or_default())?;
                let interdiction = self.fresh_interdiction()?;
                if maximum_players > 1 && self.development_dummy && profile.catalog_item_ids_valid()
                {
                    return Err("dummy_slot_conflicts_with_multiplayer");
                }
                let mut configured = json!({"op":"match_configured","application_id":application_id,"object_type_bits":profile.object_type_bits(),"header_bits":profile.header_bits(),"inventory_item_bits":profile.inventory_item_bits(),"stat_encoding":profile.stat_encoding(),"minimum_players":minimum_players,"minimum_players_per_team":minimum_players_per_team,"maximum_players":maximum_players});
                if let Some(dialect) = dialect {
                    let config = dialect.config();
                    configured["protocol"] = json!(wire_profile::RETAIL_V212_PROTOCOL);
                    configured["v212_squad_entries"] = json!(config.squad_entries);
                    configured["v212_snapshot_types"] = json!(config.snapshot_type_numbers());
                    configured["v212_hexdump"] = json!(config.hexdump);
                    configured["v212_snapshot_hold"] = json!(config.hold.describe());
                    configured["v212_gamestate_flags"] = json!(config.game_state_flags);
                    configured["v212_fields"] = json!(config.fields.describe());
                    configured["v212_drop_messages"] = json!(config.dropped_messages());
                    configured["v212_defer_types"] = json!(config.defer_type_numbers());
                    configured["v212_defer_delay_ms"] =
                        json!(config.defer_delay.as_millis() as u64);
                    configured["v212_round_seconds"] = json!(config.round_seconds);
                    configured["v212_stateactor_extra"] = json!(config.indices.state_extra());
                    configured["v212_objective_states"] = json!(config.indices.describe_states());
                    configured["v212_vehicles"] = json!(config.indices.vehicles().describe());
                    configured["v212_turret_inventory_slots"] =
                        json!(config.indices.vehicles().turret_inventory_slots());
                    configured["v212_turret_create_first"] =
                        json!(config.indices.vehicles().turret_create_first());
                    configured["v212_emplacement_only"] =
                        json!(config.indices.vehicles().emplacement_only());
                    configured["v212_ground_only"] = json!(config.indices.vehicles().ground_only());
                    configured["v212_ground_throttle"] =
                        json!(config.indices.vehicles().ground_throttle());
                    configured["v212_vehicle_wave_deadlines"] =
                        json!(config.vehicle_wave_deadlines);
                    configured["v212_order_hold_ms"] = json!(config.order_hold.as_millis() as u64);
                    let crews = config.bot_crews.describe();
                    if !crews.is_empty() {
                        configured["v212_bot_crews"] = json!(crews);
                        self.describe_bot_escorts(config.bot_crews, &mut configured);
                        self.describe_bot_apcs(config.bot_crews, &mut configured);
                    }
                    if config.bot_crews.turrets {
                        configured["v212_bot_crew_starts"] = json!(config.bot_crew_starts);
                    }
                    if config.bot_crews.apcs {
                        configured["v212_bot_apc_starts"] = json!(config.bot_apc_starts);
                    }
                    configured["v212_team_damage_scale"] =
                        json!(config.team_damage_scale.map(|scale| scale.get()));
                    configured["v212_kill_box"] = json!(config.kill_box);
                    configured["v212_weapon_scavenge"] = json!(config.weapon_scavenge.describe());
                    // `no_data`: this map's profile names no border file.
                    let no_border = self.map_border.is_none()
                        && config.map_border != protocol_v212::live::MapBorderRule::Off;
                    configured["v212_map_border"] = json!(if no_border {
                        "no_data"
                    } else {
                        config.map_border.name()
                    });
                    configured["v212_ground_create_fields"] =
                        json!(config.indices.vehicles().ground_create_fields());
                    if config.bot_crews.vehicles() {
                        configured["v212_vehicle_follow_ms"] = json!(config.vehicle_follow_ms);
                        configured["wheel_pause_ms"] = json!(config.wheel_pause_ms);
                    }
                    configured["v212_ground_rotation"] =
                        json!(config.indices.vehicles().ground_rotation());
                    configured["v212_dev_acq_capture_ms"] = json!(config.dev.acq_capture_ms);
                    configured["v212_dev_acq_auto_deliver_ms"] =
                        json!(config.dev.acq_auto_deliver_ms);
                    configured["v212_dev_spawn_point"] =
                        json!(config.dev.spawn_point.map(|point| point.describe()));
                    configured["v212_dev_escalation_prehold"] =
                        json!(config.dev.escalation_prehold.describe());
                    configured["v212_dev_squad"] = json!(config.dev.squads.describe());
                    configured["v212_dev_force_bunker_exit_fallback"] =
                        json!(config.dev.force_bunker_exit_fallback);
                    configured["v212_dev_placement_file"] = json!(
                        self.dev_placement
                            .as_ref()
                            .map(|state| state.path().display().to_string())
                    );
                    configured["v212_esc_held_state"] = json!(config.esc_held_state.describe());
                    configured["v212_hospital_turret_wreck"] = json!(config.hospital_turret_wreck);
                    configured["v212_turret_wreck_wire"] =
                        json!(config.turret_wreck_wire.describe());
                    configured["v212_objective_field_overrides"] =
                        json!(config.indices.describe_objective_field_overrides());
                    configured["v212_seat_mount_messages"] =
                        json!(config.seat_mount_messages.describe());
                    if !config.indices.is_empty() {
                        use protocol_v212::live_objects::IndexKind;
                        configured["v212_squad_index_map"] =
                            json!(config.indices.describe(IndexKind::Squad));
                        configured["v212_objective_index_map"] =
                            json!(config.indices.describe(IndexKind::Objective));
                        configured["v212_emplacement_index_map"] =
                            json!(config.indices.describe(IndexKind::Emplacement));
                    }
                }
                if teams == teams::TeamCount::THREE {
                    configured["escalation_rules"] = json!(escalation.is_some());
                }
                if self.interdiction_ground.is_some() {
                    configured["interdiction_ground"] = json!(true);
                }
                self.record(configured, wall_secs)?;
                self.escalation = escalation;
                // Bunker and helicopter spawns open as the match's objectives say.
                self.sync_escalation_forward_spawns(now)?;
                self.interdiction = interdiction;
                self.v212 = dialect;
                // Players still on a finished match's results keep their holds.
                let old_holds = self.v212_holds.take();
                self.v212_holds = dialect.map(|d| {
                    let holds = protocol_v212::hold::Holds::new(d.config().hold)
                        .with_deferred_delay(d.config().defer_delay);
                    match old_holds {
                        Some(old) => holds.with_kept(old, |id| self.results_owner(id).is_some()),
                        None => holds,
                    }
                });
                self.minimum_players = minimum_players;
                self.minimum_players_per_team = minimum_players_per_team;
                self.wire_profile = profile;
                self.maximum_players = maximum_players;
                self.match_started = self.starts_without_quorum();
                self.match_configured = true;
                Ok(Vec::new())
            }
            Request::Reserve {
                reservation_id,
                world_id,
                player_id,
                account_id,
                session_key,
                access_key,
                character,
                ..
            } => {
                if self.match_profiles.is_some() && self.selected_match.is_none() {
                    return Err("match_profile_not_selected");
                }
                self.validate_objective_configuration(self.wire_profile)?;
                if self.active.is_none() && self.peers.is_empty() {
                    self.reset_bunker_world(wall_secs)?;
                    self.next_repair.clear();
                    self.pending_bunker_damage.clear();
                }
                let candidate = Reservation {
                    id: reservation_id,
                    world: world_id,
                    player: player_id,
                    account: account_id,
                    session_key,
                    access_key,
                    character,
                };
                if usize::from(player_id) >= self.maximum_players {
                    return Err("invalid_player_slot");
                }
                let modifiers = self.validate_admission_character(&candidate.character)?;
                if let Some(active) = &self.active {
                    return if active.reservation == candidate {
                        Ok(Vec::new())
                    } else {
                        Err("reservation_conflict")
                    };
                }
                // Validate and allocate before recording/acknowledging admission.
                let mut squad_catalog = self.allocate_squad(candidate.character.faction)?;
                let shared_spawn = self
                    .squad_spawn_for(squad_catalog.squad_index())
                    .ok_or("missing_squad_spawn")?;
                let shared_spawn = squad_catalog.set_runtime_default_or_available(shared_spawn)?;
                let round_number = if self.peers.is_empty() {
                    self.round_number
                        .checked_add(1)
                        .ok_or("round_number_exhausted")?
                } else {
                    self.round_number
                };
                self.record(
                    json!({"op":"reserved","reservation_id":candidate.id,"world_id":world_id,
                    "player_id":player_id,"account_id":account_id,"character":candidate.character,
                    "team":squad_catalog.squad_index()/16,"squad_index":squad_catalog.squad_index()}),
                    wall_secs,
                )?;
                self.install_reserved(
                    admission::PreparedAdmission {
                        candidate,
                        modifiers,
                        squad_catalog,
                        shared_spawn,
                        round_number,
                    },
                    now,
                );
                Ok(Vec::new())
            }
            Request::DevelopmentArmDemolition {
                reservation_id,
                world_id,
                player_id,
                object_index,
                ..
            } => self.seed_development_demolition(
                &reservation_id,
                world_id,
                player_id,
                object_index,
                now,
                wall_secs,
            ),
            Request::DevelopmentStructureDamage {
                reservation_id,
                world_id,
                player_id,
                damage_id,
                target_object_id,
                amount_hp,
                ..
            } => self.queue_development_bunker_damage(
                &reservation_id,
                world_id,
                player_id,
                &damage_id,
                target_object_id,
                amount_hp,
                wall_secs,
            ),
            Request::DevelopmentSpawnTarget {
                reservation_id,
                world_id,
                player_id,
                spawn_id,
                expected_generation,
                position,
                bot_script,
                ..
            } => self.queue_development_target(
                &reservation_id,
                world_id,
                player_id,
                spawn_id,
                expected_generation,
                position,
                bot_script,
                wall_secs,
            ),
            Request::DevelopmentMoveBot {
                reservation_id,
                world_id,
                player_id,
                movement_id,
                expected_owner_generation,
                expected_bot_generation,
                movement,
                ..
            } => self.queue_development_bot_move(
                &reservation_id,
                world_id,
                player_id,
                movement_id,
                expected_owner_generation,
                expected_bot_generation,
                movement,
                now,
                wall_secs,
            ),
            Request::DevelopmentDamage {
                reservation_id,
                world_id,
                player_id,
                damage_id,
                target_character_id,
                expected_generation,
                damage,
                ..
            } => {
                if !self.development_control {
                    return Err("development_control_disabled");
                }
                damage.validate()?;
                let active = self.active.as_ref().ok_or("no_reservation")?;
                if active.reservation.id != reservation_id
                    || active.reservation.world != world_id
                    || active.reservation.player != player_id
                {
                    return Err("identity_mismatch");
                }
                if target_character_id != (0x03800000 | u32::from(active.reservation.player)) {
                    return Err("unowned_damage_target");
                }
                if let Some(previous) = active.damage_commands.get(&damage_id) {
                    return if *previous == (expected_generation, damage) {
                        Ok(Vec::new())
                    } else {
                        Err("damage_id_conflict")
                    };
                }
                let CharacterLife::Alive { generation, .. } = active.life else {
                    return Err("damage_requires_living_character");
                };
                if generation != expected_generation {
                    return Err("damage_life_mismatch");
                }
                if active.is_mounted() {
                    return Err("mounted_damage_not_supported");
                }
                if !active.entered_game || !active.ready_for_updates {
                    return Err("damage_requires_ready_character");
                }
                if active.pending_damage.is_some() {
                    return Err("damage_queue_full");
                }
                if active.damage_commands.len() >= 64 {
                    return Err("damage_command_limit");
                }
                if self.maximum_players == 1
                    && !self.world_tick_enabled
                    && active.replication_history.len() >= MAX_REPLICATION_HISTORY
                {
                    return Err("replication_history_limit");
                }
                self.record(json!({"op":"development_damage_queued","reservation_id":reservation_id,"world_id":world_id,"player_id":player_id,
                    "damage_id":damage_id,"life_generation":generation,"damage":damage}),wall_secs)?;
                let active = self.active.as_mut().unwrap();
                active
                    .damage_commands
                    .insert(damage_id.clone(), (generation, damage));
                active.pending_damage = Some(PendingDamage {
                    source: PendingDamageSource::Other,
                    target_character_id: (0x03800000 | u32::from(active.reservation.player)),
                    target_reservation_id: Some(active.reservation.id.clone()),
                    id: damage_id,
                    generation,
                    damage,
                });
                Ok(Vec::new())
            }
            Request::Event {
                reservation_id,
                world_id,
                player_id,
                transport,
                direction,
                rt_type,
                plugin_id,
                payload_hex,
                ..
            } => self.handle_event(
                events::EventInput {
                    reservation_id,
                    world_id,
                    player_id,
                    transport,
                    direction,
                    rt_type,
                    plugin_id,
                    payload_hex,
                },
                decoded.expect("validated Event has a decoded context"),
                now,
                wall_secs,
            ),

            Request::Release { reservation_id, .. } => {
                if let Some(active) = &self.active {
                    if active.reservation.id != reservation_id {
                        return Err("identity_mismatch");
                    }
                    self.record(
                        json!({"op":"released","reservation_id":reservation_id}),
                        wall_secs,
                    )?;
                    self.retire_reservation_id(&reservation_id);
                    let mut removed = self.active.take().unwrap();
                    self.remember_round_participant(&mut removed, now);
                    if self.peers.is_empty() {
                        self.reset_empty_gameplay_world();
                        self.clear_bot_world();
                        self.team_waves = self.empty_team_waves();
                        self.shared_drain_cursor = 0;
                        self.last_published_rosters.clear();
                        self.world_epoch = None;
                        self.match_epoch = None;
                        self.match_started = self.starts_without_quorum();
                    }
                }
                Ok(Vec::new())
            }
        }
    }
}

/// Read exactly one bounded line with an absolute deadline, including slow input.
pub fn read_line(stream: &mut TcpStream, timeout: Duration) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut line = Vec::with_capacity(1024);
    let mut buffer = [0u8; 2048];
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "request deadline"))?;
        stream.set_read_timeout(Some(remaining))?;
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "missing newline",
            ));
        }
        if let Some(end) = buffer[..n].iter().position(|b| *b == b'\n') {
            if line.len() + end > MAX_LINE {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
            }
            // A connection carries one operation. Reject pipelined bytes in this read.
            if end + 1 != n {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "one request per connection",
                ));
            }
            line.extend_from_slice(&buffer[..end]);
            return Ok(line);
        }
        if line.len() + n > MAX_LINE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
        }
        line.extend_from_slice(&buffer[..n]);
    }
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum BulletCollisionAudit {
    NotLoaded,
    MapMismatch {
        supplied_map: String,
        expected_map: String,
    },
    QueryFailed {
        error: String,
    },
    Queried {
        metadata: collision::WorldMetadata,
        nearest: Option<collision::RayHit>,
        authority: &'static str,
    },
}
fn collision_audit(
    world: Option<&collision::CollisionWorld>,
    expected_map: &str,
    start: [f32; 3],
    end: [f32; 3],
) -> BulletCollisionAudit {
    let Some(world) = world else {
        return BulletCollisionAudit::NotLoaded;
    };
    if world.metadata().map_name != expected_map {
        return BulletCollisionAudit::MapMismatch {
            supplied_map: world.metadata().map_name.clone(),
            expected_map: expected_map.to_owned(),
        };
    }
    match world.raycast_segment(start.map(f64::from), end.map(f64::from)) {
        Ok(query) => BulletCollisionAudit::Queried {
            metadata: query.metadata.clone(),
            nearest: query.nearest,
            authority: "audit_only",
        },
        Err(error) => BulletCollisionAudit::QueryFailed {
            error: error.to_string(),
        },
    }
}

#[cfg(test)]
mod falling_damage_tests;

#[cfg(test)]
#[path = "../tests/support/dynamic_collision_fixture.rs"]
mod synthetic_dynamic_collision;

#[cfg(test)]
mod leadership_auto_heal_tests;
#[cfg(test)]
mod leadership_auto_repair_tests;

#[cfg(test)]
mod leadership_progression_tests;

#[cfg(test)]
mod frago_support_tests;
#[cfg(test)]
mod frago_tests;

#[cfg(test)]
mod manual_ground_repair_tests;

#[cfg(test)]
mod manual_ground_repair_domination_tests;
#[cfg(test)]
mod manual_helo_repair_tests;

#[cfg(test)]
mod objective_reward_tests;

#[cfg(test)]
mod extended_objective_reward_tests;

#[cfg(test)]
mod extended_objective_ack_tests;

#[cfg(test)]
mod extended_delivery_reward_tests;

#[cfg(test)]
mod objective_counter_tests;

#[cfg(test)]
mod script_objective_reward_tests;

#[cfg(test)]
mod objective_action_timing_event_tests;

mod career_statistics;
mod inherited_leadership;
pub mod voice_diagnostics;
pub mod voice_routing;
#[cfg(test)]
mod voice_routing_engine_tests;
