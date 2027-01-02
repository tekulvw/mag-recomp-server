//! Team/squad admission from the loaded authored match configuration.
use crate::*;

impl Active {
    pub(super) fn team(&self) -> u8 {
        // SquadCatalog validates the native squad address (below 16 per team)
        // on load/selection.
        (self.squad_catalog.squad_index() / 16) as u8
    }
}
impl<W: Write> Engine<W> {
    pub(super) fn admission_capacity(&self) -> usize {
        self.admission_capacity_for(self.wire_profile.application_id())
    }
    /// Characters (humans plus bots) the world holds.
    pub(super) fn admission_capacity_for(&self, application_id: u32) -> usize {
        let policy = self.match_profile();
        // Escalation and Interdiction are sized like the retail modes; anything else keeps
        // the legacy eight-character world.
        if application_id == 20231
            && (matches!(policy.game_type, 0..=3)
                || policy.game_type == crate::teams::ESCALATION_GAME_TYPE
                || policy.game_type == crate::teams::INTERDICTION_GAME_TYPE)
            && policy.auto_assign_teams
        {
            policy.team_capacity * policy.team_count.len()
        } else {
            8
        }
    }
    /// Humans the world admits: its whole capacity up to the legacy world
    /// size, and the separate human cap above it.
    pub(super) fn human_admission_capacity_for(&self, application_id: u32) -> usize {
        let world = self.admission_capacity_for(application_id);
        let teams = self.team_count();
        let team_capacity = world / teams.len();
        if world_capacity::is_large_for(team_capacity, teams) {
            world_capacity::human_capacity_for(team_capacity, teams)
        } else {
            world
        }
    }
    /// Humans one side admits; the world's team capacity up to the legacy
    /// world size.
    pub(super) fn human_team_capacity(&self) -> usize {
        let policy = self.match_profile();
        world_capacity::human_team_capacity_for(policy.team_capacity, policy.team_count)
    }
    /// Per-recipient reliable queue bound for this world's size.
    pub(super) fn shared_queue_limit(&self) -> usize {
        world_capacity::shared_queue_limit(self.admission_capacity())
    }
    pub(super) fn actor_matches_team(&self, actor: &Active) -> bool {
        self.match_profile().faction_of(actor.team()) == Some(actor.reservation.character.faction)
    }
    pub(super) fn squad_reservation_count(&self, squad: u16) -> usize {
        self.peers
            .values()
            .chain(self.active.iter())
            .filter(|a| a.squad_catalog.squad_index() == squad)
            .count()
    }
    pub(super) fn allocate_squad(
        &self,
        faction: u8,
    ) -> Result<spawn_catalog::SpawnCatalog, &'static str> {
        self.allocate_squad_for(faction, 1)
    }

    pub(super) fn allocate_squad_for(
        &self,
        faction: u8,
        members: usize,
    ) -> Result<spawn_catalog::SpawnCatalog, &'static str> {
        let catalog = self
            .spawn_catalog
            .as_ref()
            .ok_or("spawn_catalog_unavailable")?;
        let policy = catalog.match_profile();
        if !policy.auto_assign_teams {
            if faction != policy.defending_faction {
                return Err("unsupported_match_character");
            }
            return Ok(catalog.clone());
        }
        let preferred_team = catalog.squad_index() / 16;
        let mut teams = Vec::new();
        let mut faction_allowed = false;
        for team in policy.team_count.teams() {
            if policy.faction_of(team) != Some(faction) {
                continue;
            }
            faction_allowed = true;
            let count = self
                .peers
                .values()
                .chain(self.active.iter())
                .filter(|a| a.team() == team)
                .count();
            if count + members <= self.human_team_capacity() {
                teams.push((count, u16::from(team) != preferred_team, team));
            }
        }
        teams.sort_unstable();
        // The 2.12 test lever's squads first; teams with room only.
        if let Some(index) = self.v212_dev().squads.indexes().find(|index| {
            teams.iter().any(|(_, _, team)| {
                catalog
                    .map_pool()
                    .squads
                    .iter()
                    .any(|b| b.index == *index && b.team == *team)
            }) && self.squad_reservation_count(*index) + members <= policy.squad_capacity
        }) {
            return catalog.for_squad(index);
        }
        for (_, _, team) in teams {
            if let Some(binding) = catalog
                .map_pool()
                .squads
                .iter()
                .filter(|b| b.team == team)
                .map(|b| (self.squad_reservation_count(b.index), b.index))
                .filter(|(count, _)| count + members <= policy.squad_capacity)
                .min()
            {
                return catalog.for_squad(binding.1);
            }
        }
        Err(if faction_allowed {
            "match_full"
        } else {
            "unsupported_match_character"
        })
    }
}

pub(crate) struct PreparedAdmission {
    pub(crate) candidate: Reservation,
    pub(crate) modifiers: skill_catalog::OwnedModifiers,
    pub(crate) squad_catalog: spawn_catalog::SpawnCatalog,
    pub(crate) shared_spawn: u16,
    pub(crate) round_number: u64,
}
impl<W: Write> Engine<W> {
    pub(crate) fn validate_admission_character(
        &self,
        character: &Character,
    ) -> Result<skill_catalog::OwnedModifiers, &'static str> {
        let modifiers = match character.skills {
            Some(owned) => self
                .skill_catalog
                .as_ref()
                .ok_or("skill_catalog_unavailable")?
                .resolve(character.faction, &owned)?,
            None => skill_catalog::OwnedModifiers::default(),
        };
        if let Some(saved) = &character.loadouts {
            if character.character_id.is_none_or(|id| id == 0) {
                return Err("invalid_saved_character_id");
            }
            if self.wire_profile.application_id() == 20231
                && let Some(armory) = self.item_catalog.retail_armory()
            {
                self.item_catalog.validate_saved_item_bindings(saved)?;
                armory.validate_saved(character.faction, saved)?;
            } else {
                saved.validate(&self.item_catalog)?;
            }
        }
        Ok(modifiers)
    }
    pub(crate) fn allocate_fresh_squad(
        &self,
        faction: u8,
    ) -> Result<spawn_catalog::SpawnCatalog, &'static str> {
        let mut catalog = self
            .spawn_catalog
            .clone()
            .ok_or("spawn_catalog_unavailable")?;
        catalog.reset_runtime();
        let policy = catalog.match_profile();
        if !policy.auto_assign_teams {
            if faction != policy.defending_faction {
                return Err("unsupported_match_character");
            }
            return Ok(catalog);
        }
        let preferred = catalog.squad_index() / 16;
        let mut teams = policy.teams_of(faction).collect::<Vec<_>>();
        if teams.is_empty() {
            return Err("unsupported_match_character");
        }
        if let Some(index) = self.v212_dev().squads.indexes().find(|index| {
            catalog
                .map_pool()
                .squads
                .iter()
                .any(|b| b.index == *index && teams.contains(&b.team))
        }) {
            return catalog.for_squad(index);
        }
        teams.sort_unstable_by_key(|t| (u16::from(*t) != preferred, *t));
        for team in teams {
            if let Some(index) = catalog
                .map_pool()
                .squads
                .iter()
                .filter(|b| b.team == team)
                .map(|b| b.index)
                .min()
            {
                return catalog.for_squad(index);
            }
        }
        Err("match_full")
    }
    /// A character handle identifies a slot, so damage retained across an
    /// allocation must not resolve to the incoming teammate or opponent.
    pub(crate) fn retire_damage_attacker(&mut self, player: u16) {
        if self.v212.is_none() {
            return;
        }
        self.retire_vehicle_attacker(player);
        if let Some(world) = &mut self.objective_world {
            world.retire_demolition_actor(player);
        }
        if let Some(gameplay) = &mut self.acquisition_gameplay {
            gameplay.retire_structural_caller(player);
        }
        let attacker = 0x0380_0000 | u32::from(player);
        // Heal and revive credit consult the patient's remembered attacker.
        for patient in self.active.iter_mut().chain(self.peers.values_mut()) {
            if patient.last_damage.last_attacker == attacker {
                patient.last_damage.last_attacker = u32::MAX;
            }
        }
        for bot in self.bot_registry.bots.values_mut() {
            if bot.damage.last_attacker == attacker {
                bot.damage.last_attacker = u32::MAX;
            }
        }
        if let Some(bunkers) = &mut self.bunker_world {
            bunkers.retire_attacker(attacker);
        }
    }

    pub(crate) fn install_reserved(&mut self, prepared: PreparedAdmission, now: Duration) {
        self.active = Some(self.admit_reserved(prepared, now));
    }

    pub(crate) fn admit_reserved(&mut self, prepared: PreparedAdmission, now: Duration) -> Active {
        let PreparedAdmission {
            candidate,
            modifiers,
            squad_catalog,
            shared_spawn,
            round_number,
        } = prepared;
        self.retire_damage_attacker(candidate.player);
        self.round_number = round_number;
        let reward_match_id = self
            .reward_match_id
            .get_or_insert_with(|| progression::round_identity(&candidate, self.round_number))
            .clone();
        let participation = progression::participant_key(&candidate)
            .and_then(|key| self.round_participants.get(&key))
            .cloned()
            .unwrap_or_default();
        let nominations = self.initial_nominations(&candidate.character);
        let leadership_level = self
            .leadership_record(&candidate.character)
            .or(candidate.character.leadership)
            .map_or(1, |record| record.leadership_level);
        Active {
            allocation_sequence: self.sequence,
            wire_profile: self.wire_profile,
            reservation: candidate,
            modifiers,
            leadership: None,
            leadership_level,
            nominations,
            last_event: now,
            claimed: None,
            ready_for_updates: false,
            initial_objects: None,
            spawn_delta: None,
            life: CharacterLife::AwaitingFirstSpawn,
            revive_state_pending: false,
            tracking: player_tracking::PlayerTracking::default(),
            fall_tracker: fall_damage::Tracker::default(),
            pending_damage: None,
            last_damage: replication::CharacterDamage {
                last_location_and_type: 0,
                health_quarter_points: 400,
                conditions: 0,
                last_attacker: 0,
                last_source_object: 0,
                last_user_data: 0,
            },
            healing: None,
            healing_sequence: 0,
            reward_match_id,
            match_experience: participation.match_experience,
            reward_statistics: participation.statistics,
            repair_credit: participation.repair_credit,
            next_heal_allowed: Duration::ZERO,
            projectiles: projectile::ProjectileFlights::default(),
            hospital_rocket_flights: Default::default(),
            infantry_rocket_state: Default::default(),
            smoke_volumes: Default::default(),
            projectile_replicas: projectile_replication::ProjectileReplicas::with_profile(
                self.wire_profile,
            ),
            projectile_cleanup: Default::default(),
            projectile_publications: Vec::new(),
            grenade_remaining: 0,
            gear5_grenade_remaining: 0,
            flash_yaw: None,
            static_resupply: Vec::new(),
            observed_primary: None,
            observed_secondary: None,
            primary_equipped: true,
            dummy_created: false,
            development_target: None,
            spawn_correction: None,
            movement_watch: None,
            bounds_watch: Default::default(),
            target_commands: std::collections::BTreeMap::new(),
            dummy_health: None,
            latest_owner_sequence: 0,
            grenade_damage: std::collections::VecDeque::new(),
            damage_commands: std::collections::BTreeMap::new(),
            replication_history: Vec::new(),
            outbound_sequence: 0,
            pending_direct: std::collections::VecDeque::new(),
            pending_shared: std::collections::VecDeque::new(),
            shared_frames_drained: 0,
            statistics_cursor: 0,
            prefer_statistics: false,
            pending_firearm_assist_rows: Default::default(),
            talk_channel: None,
            hospital_bootstrap: 0..0,
            smoke_bootstrap: 0..0,
            state_frames: Default::default(),
            created_bots: Default::default(),
            absent_frames: Default::default(),
            missed_guns: Default::default(),
            seat_frames: Default::default(),
            queued_respawn: None,
            seat_since: None,
            ordered_health_pending: false,
            replication_backlogged: false,
            shared_queue_limit: self.shared_queue_limit(),
            objective_delta: None,
            objective_assigned: false,
            objective_needs_clear: false,
            emplacement_creation: None,
            ground_vehicle_batch: 0,
            missed_ground_damage: Default::default(),
            mounted_seat: None,
            mounted_bunker: None,
            ground_seat: None,
            helo_seat: None,
            helo_creation_sent: false,
            missed_helo_damage: Default::default(),
            seat_transitions: Vec::new(),
            terminal_seat: None,
            last_exit: None,
            ground_exit: None,
            weapon_scavenge: Default::default(),
            match_clock_started: None,
            last_clock_points: self.match_profile().maximum_points[0],
            round_scores: None,
            pending_notifications: Default::default(),
            end_announced: false,
            results_announced: false,
            postgame_announced: false,
            current_inventory_handle: None,
            spawned_loadout: None,
            selected_loadout: None,
            loadout_selection_revision: 0,
            last_loadout_refresh: None,
            pending_loadout_selection: None,
            selected_spawn: None,
            squad_spawn: shared_spawn,
            squad_catalog: std::sync::Arc::new(squad_catalog),
            pending_spawn_deadline: None,
            respawn_held: false,
            published_wave_deadline: None,
            entered_game: false,
            owner_fields: player_tracking::ClientCharacterFields::default(),
            refused_protocol: None,
        }
    }
}
