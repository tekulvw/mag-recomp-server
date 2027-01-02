//! Round-owned leadership commands over the normal Engine transaction.
use crate::{
    active_abilities::{
        Ability, CommandRequest, CommandRole, CommandTable, Rules, Side, V212_ABILITIES,
    },
    active_ability_effects::{Effect, EffectRules, Work},
    active_ability_sensor::{ObjectiveCursor, Surveillance},
    active_ability_state::{
        NativeAbilityData, NativeAbilityScope, NativeAbilityUpdate, NativeActivationOutcome,
        NativeCooldowns, NativeDetectionUpdate, native_ability_mask, native_command_availability,
    },
    domination_structural_effects::InstantaneousBlast,
    domination_structural_world::{AreaDamageState, BlastCollision},
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boundary {
    pub min_x: f32,
    pub min_z: f32,
    pub max_x: f32,
    pub max_z: f32,
}
impl Boundary {
    fn contains(&self, p: [f32; 3]) -> bool {
        p.into_iter().all(f32::is_finite)
            && p[0] >= self.min_x
            && p[0] <= self.max_x
            && p[2] >= self.min_z
            && p[2] <= self.max_z
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AntiAir {
    pub object_index: u16,
    pub position: [f32; 3],
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SensorObjective {
    pub object_index: u16,
    pub position: [f32; 3],
    pub category: u32,
    pub subtype: u32,
    pub team: u8,
    pub platoons: Vec<u16>,
}
#[derive(Clone, Debug)]
pub struct Setup {
    pub rules: Rules,
    pub map_name: String,
    pub boundary: Boundary,
    pub vertical_bounds: [f32; 2],
    pub aaa: Vec<AntiAir>,
    pub objectives: Vec<SensorObjective>,
    pub effects: Vec<(Side, u8, Ability, EffectRules)>,
    pub damage_triggers: Vec<crate::structure_damage_world::Rule>,
    pub precision_targets: Vec<crate::active_ability_precision::PrecisionTarget>,
}
impl Setup {
    pub fn has_strategic_effects(&self) -> bool {
        self.rules
            .strategic
            .iter()
            .any(|rule| rule.spawn_interval_modifier.is_some())
    }
    pub fn has_platoon_effects(&self) -> bool {
        self.effects
            .iter()
            .any(|(_, _, ability, _)| !matches!(ability, Ability::ClusterBomb | Ability::Sensor))
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        self.rules.validate()?;
        crate::structure_damage_world::World::new(&self.damage_triggers)?;
        NativeCooldowns::new(&self.rules)?;
        if self.has_strategic_effects() {
            crate::strategic_abilities::StrategicState::new(&self.rules)?;
        }

        if self.map_name.is_empty()
            || ![
                self.boundary.min_x,
                self.boundary.min_z,
                self.boundary.max_x,
                self.boundary.max_z,
            ]
            .into_iter()
            .all(f32::is_finite)
            || self.boundary.min_x >= self.boundary.max_x
            || self.boundary.min_z >= self.boundary.max_z
            || !self.vertical_bounds.into_iter().all(f32::is_finite)
            || self.vertical_bounds[0] >= self.vertical_bounds[1]
            || self
                .aaa
                .windows(2)
                .any(|r| r[0].object_index >= r[1].object_index)
            || self
                .aaa
                .iter()
                .any(|r| !r.position.into_iter().all(f32::is_finite))
            || self.precision_targets.iter().any(|r| {
                r.position
                    .is_some_and(|p| !p.into_iter().all(f32::is_finite))
            })
            || self.objectives.iter().any(|r| {
                !r.position.into_iter().all(f32::is_finite)
                    || r.team > 1
                    || r.platoons.iter().any(|p| *p >= 8)
            })
        {
            return Err("invalid_active_ability_map_binding");
        }
        let mut targets = BTreeSet::new();
        if self
            .precision_targets
            .iter()
            .any(|target| target.team > 1 || !targets.insert(target.object_index))
        {
            return Err("invalid_precision_target_binding");
        }
        let mut seen = BTreeSet::new();
        for &(side, faction, ability, rules) in &self.effects {
            if faction > 2 || !seen.insert((side == Side::Defender, faction, ability.code())) {
                return Err("invalid_active_ability_effect_binding");
            }
            Effect::new(ability, side, 0, true, [0.; 3], rules)?;
        }
        let full = self
            .effects
            .iter()
            .any(|(_, _, ability, _)| !matches!(ability, Ability::ClusterBomb | Ability::Sensor));
        let table = self.rules.command_table();
        // A 2.12 table holds one row per faction for both sides, and is only
        // used whole.
        let v212 = table == CommandTable::V212;
        let expected = match (v212, full) {
            (true, _) => 2 * 3 * V212_ABILITIES,
            (false, true) => 33,
            (false, false) => 12,
        };
        for side in [false, true] {
            for faction in 0..3 {
                for &ability in table.abilities() {
                    if v212 {
                        if !seen.contains(&(side, faction, ability.code())) {
                            return Err("incomplete_active_ability_effects");
                        }
                        continue;
                    }
                    if !full && !matches!(ability, Ability::ClusterBomb | Ability::Sensor) {
                        continue;
                    }
                    if side && ability == Ability::PrecisionStrike {
                        continue;
                    }
                    if !seen.contains(&(side, faction, ability.code())) {
                        return Err("incomplete_active_ability_effects");
                    }
                }
            }
        }
        if seen.len() != expected {
            return Err("incomplete_active_ability_effects");
        }
        Ok(())
    }
    pub(crate) fn runtime(self: Arc<Self>) -> Result<Runtime, &'static str> {
        self.validate()?;
        let structures = crate::structure_damage_world::World::new(&self.damage_triggers)?;
        Ok(Runtime {
            structures,
            cooldowns: NativeCooldowns::new(&self.rules)?,
            strategic: if self.has_strategic_effects() {
                Some(crate::strategic_abilities::StrategicState::new(
                    &self.rules,
                )?)
            } else {
                None
            },
            setup: self,
            units: BTreeMap::new(),
            effects: BTreeMap::new(),
            aaa_intercepts: BTreeMap::new(),
            command_enabled: None,
            surveillance: BTreeMap::new(),
            histories: BTreeMap::new(),
            detected: BTreeMap::new(),
            last_tick: None,
            version: 1,
            publications: BTreeMap::new(),
            area: AreaDamageState::default(),
            gas: crate::active_ability_gas_world::GasWorld::default(),
        })
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
struct Unit {
    data: [Option<NativeAbilityData>; V212_ABILITIES],
    active: u16,
}
#[derive(Clone, Debug)]
struct Running {
    assist_owner: Option<(u64, u8)>,
    effect: Effect,
    invoker: u16,
    world: u32,
    reservation: String,
    platoon: u16,
}
#[derive(Clone, Debug, Default)]
struct Published {
    companies: BTreeMap<u8, PublishedCompany>,
    platoons: BTreeMap<u16, PublishedPlatoon>,
    squads: BTreeMap<u16, Unit>,
    /// The marks this recipient has been shown, by the marked life.
    detections: BTreeMap<u16, Arc<str>>,
}
#[derive(Clone, Debug, PartialEq)]
struct PublishedCompany {
    leader: u16,
    snapshot: crate::strategic_abilities::CompanySnapshot,
}
#[derive(Clone, Debug, PartialEq)]
struct PublishedPlatoon {
    enabled: u16,
    leader: u16,
    unit: Unit,
}
#[derive(Clone, Debug)]
struct Motion {
    identity: Arc<str>,
    position: [f32; 3],
    at: Duration,
    sequence: Option<u32>,
    speed: f32,
}
/// One running mark. It is dropped the moment it ends; the recipients that
/// were shown it are told from their own published state.
#[derive(Clone, Debug)]
struct Detection {
    identity: Arc<str>,
    remaining: f32,
}
#[derive(Clone, Debug)]
struct ObjectiveSurveillance {
    sensor: Option<Surveillance>,
    cursor: ObjectiveCursor,
}
#[derive(Clone)]
pub(crate) struct Runtime {
    pub(crate) setup: Arc<Setup>,
    structures: crate::structure_damage_world::World,
    cooldowns: NativeCooldowns,
    pub(crate) strategic: Option<crate::strategic_abilities::StrategicState>,
    units: BTreeMap<NativeAbilityScope, Unit>,
    effects: BTreeMap<(NativeAbilityScope, u16), Running>,
    aaa_intercepts: BTreeMap<u16, u32>,
    command_enabled: Option<[u16; 8]>,
    surveillance: BTreeMap<u16, ObjectiveSurveillance>,
    histories: BTreeMap<u16, Motion>,
    detected: BTreeMap<u16, Detection>,
    last_tick: Option<Duration>,
    pub(crate) version: u64,
    publications: BTreeMap<String, Published>,
    area: AreaDamageState,
    gas: crate::active_ability_gas_world::GasWorld,
}
impl Runtime {
    pub(crate) fn reset(&mut self) {
        *self = Arc::clone(&self.setup)
            .runtime()
            .expect("validated ability setup");
    }
    pub(crate) fn command_table(&self) -> CommandTable {
        self.setup.rules.command_table()
    }
    fn mark(&mut self, target: &Target, seconds: f32) {
        self.mark_character_for(target.index, target.identity.clone(), seconds);
    }
    #[cfg(test)]
    pub(crate) fn marked_for_test(&self) -> Vec<u16> {
        self.detected.keys().copied().collect()
    }

    #[cfg(test)]
    pub(crate) fn version_for_test(&self) -> u64 {
        self.version
    }

    /// The orders a company has running.
    #[cfg(test)]
    pub(crate) fn company_for_test(&self, team: u8) -> Option<u16> {
        Some(self.strategic.as_ref()?.company(team)?.active_mask)
    }

    pub(crate) fn mark_character(&mut self, index: u16, identity: Arc<str>) {
        self.mark_character_for(
            index,
            identity,
            active_ability_sensor::MARK_DURATION.as_secs_f32(),
        );
    }
    fn mark_character_for(&mut self, index: u16, identity: Arc<str>, seconds: f32) {
        let mark = Detection {
            identity: identity.clone(),
            remaining: seconds,
        };
        let previous = self.detected.insert(index, mark);
        if previous.is_none_or(|previous| previous.identity != identity) {
            self.version += 1;
        }
    }
    pub(crate) fn refresh_command_team(&mut self, team: u8) -> Result<(), &'static str> {
        self.cooldowns.refresh_team(team)?;
        for (scope, unit) in &mut self.units {
            let owner = match scope {
                NativeAbilityScope::Squad(index) => index / 16,
                NativeAbilityScope::Platoon(index) => index / 4,
            };
            if owner == u16::from(team) {
                for data in unit.data.iter_mut().flatten() {
                    data.activate_time_ms = 0;
                }
            }
        }
        self.version += 1;
        Ok(())
    }
    pub(crate) fn available(&self, mode: u16, side: Side, role: CommandRole) -> u16 {
        native_command_availability(&self.setup.rules, mode, side, role)
            .unwrap_or(&[])
            .iter()
            .filter_map(|a| native_ability_mask(*a).ok())
            .fold(0, |mask, bit| mask | bit)
    }
}
#[derive(Clone)]
struct Target {
    index: u16,
    squad: u16,
    team: u8,
    identity: Arc<str>,
    position: [f32; 3],
    sample_at: Duration,
    sample_sequence: Option<u32>,
    speed: f32,
}

impl<W: Write> Engine<W> {
    pub fn with_active_abilities(mut self, setup: Setup) -> Result<Self, &'static str> {
        if self.active.is_some() || !self.peers.is_empty() || self.match_profiles.is_some() {
            return Err("active_abilities_require_idle_fixed_world");
        }
        if self.map_name() != setup.map_name || !matches!(self.match_profile().game_type, 1 | 2) {
            return Err("active_ability_match_mismatch");
        }
        if !self
            .leadership
            .as_ref()
            .is_some_and(|l| l.supports_match_profiles())
        {
            return Err("active_abilities_require_native_leadership");
        }
        let supports_platoon = self
            .leadership
            .as_ref()
            .is_some_and(|leadership| leadership.supports_platoon_election());
        let has_platoon_effects = setup.has_platoon_effects();
        if has_platoon_effects && !supports_platoon {
            return Err("active_abilities_require_native_platoon_leadership");
        }
        if !has_platoon_effects && supports_platoon {
            return Err("platoon_leadership_requires_complete_active_abilities");
        }
        if self.match_profile().game_type == 2
            && self
                .leadership
                .as_ref()
                .is_some_and(|l| l.supports_oic_election())
            && !setup.has_strategic_effects()
        {
            return Err("oic_leadership_requires_strategic_effects");
        }
        if !setup.damage_triggers.is_empty() && self.match_profile().game_type != 2 {
            return Err("structure_damage_requires_native_domination_objective_lifecycle");
        }
        self.active_abilities = Some(Arc::new(setup).runtime()?);
        Ok(self)
    }
    /// The configured rules' command table; v1.0's without a runtime.
    pub(crate) fn command_table(&self) -> CommandTable {
        self.active_abilities
            .as_ref()
            .map_or(CommandTable::V1, Runtime::command_table)
    }
    /// Whether a command may target this point. Surveillance has no target.
    /// 2.12 also keeps the point inside the invoking team's own map border,
    /// and asks neither question of a Precision Strike, whose target is an
    /// objective.
    fn command_target_inside(
        &self,
        setup: &Setup,
        team: u8,
        side: Side,
        ability: Ability,
        point: [f32; 3],
    ) -> bool {
        if ability == Ability::Sensor && side == Side::Defender {
            return true;
        }
        match setup.rules.command_table() {
            CommandTable::V1 => setup.boundary.contains(point),
            CommandTable::V212 => {
                ability == Ability::PrecisionStrike
                    || (setup.boundary.contains(point)
                        && !self.map_border.as_ref().is_some_and(|border| {
                            border.outside(team, point[0].into(), point[2].into())
                        }))
            }
        }
    }
    /// Called inside the Acquisition world candidate by qualified tactical-asset hooks.
    pub(crate) fn set_acquisition_command_enabled(
        &mut self,
        platoon: u16,
        mask: u16,
        enabled: bool,
    ) -> Result<(), &'static str> {
        let known = self
            .command_table()
            .abilities()
            .iter()
            .filter_map(|ability| native_ability_mask(*ability).ok())
            .fold(0, |known, bit| known | bit);
        if platoon >= 8 || mask == 0 || mask & !known != 0 {
            return Err("invalid_acquisition_command_mask");
        }
        let Some(runtime) = self.active_abilities.as_mut() else {
            return Ok(());
        };
        let row = &mut runtime.command_enabled.get_or_insert([u16::MAX; 8])[usize::from(platoon)];
        let next = if enabled { *row | mask } else { *row & !mask };
        if *row != next {
            *row = next;
            runtime.version += 1;
        }
        Ok(())
    }
    pub(crate) fn plan_command_ability(
        &self,
        actor: &Active,
        request: CommandRequest,
        now: Duration,
    ) -> Result<(Option<Runtime>, Value, Option<&'static str>), &'static str> {
        let denied = |reason| {
            Ok((
                None,
                json!({"type":"command_ability","accepted":false,"reason":reason,"ability":request.ability,"squad_index":request.squad_index}),
                Some(reason),
            ))
        };
        let Some(mut next) = self.active_abilities.clone() else {
            return denied("command_ability_execution_pending");
        };
        if !self.match_started || self.match_terminal.is_some() {
            return denied("match_not_playing");
        }
        if !actor.entered_game || !actor.ready_for_updates || actor.initial_objects.is_none() {
            return denied("command_actor_not_created");
        }
        let Some(role) = self.command_leadership_role(actor) else {
            return denied("command_requires_native_squad_leader");
        };
        match actor.life {
            CharacterLife::Alive { .. } => {}
            CharacterLife::AwaitingRespawn { .. } => return denied("command_character_dead"),
            CharacterLife::AwaitingFirstSpawn | CharacterLife::Incapacitated { .. } => {
                return denied("command_character_not_on_field");
            }
        }
        if next
            .strategic
            .as_ref()
            .is_some_and(|state| state.commands_locked(actor.team()))
        {
            return denied("command_company_jammed");
        }
        let squad = actor.squad_catalog.squad_index();
        let platoon = squad / 4;
        let scope = match role {
            CommandRole::SquadLeader => {
                if request.squad_index != squad {
                    return denied("command_wrong_squad");
                }
                NativeAbilityScope::Squad(squad)
            }
            CommandRole::PlatoonLeader => {
                // The retail client addresses a platoon via its canonical first squad.
                if request.squad_index != platoon * 4 {
                    return denied("command_wrong_platoon");
                }
                NativeAbilityScope::Platoon(platoon)
            }
        };
        let side = if actor.team() == 0 {
            Side::Attacker
        } else {
            Side::Defender
        };
        let mask = native_ability_mask(request.ability).unwrap_or(0);
        if mask == 0
            || next.available(self.match_profile().game_type as u16, side, role) & mask == 0
        {
            return denied("command_unavailable_in_mode");
        }
        // Every admitted command must have verified authored effect rules.
        let rules = next
            .setup
            .effects
            .iter()
            .find(|(s, f, a, _)| {
                (*s == side || request.ability == Ability::PrecisionStrike)
                    && *f == actor.reservation.character.faction
                    && *a == request.ability
            })
            .map(|r| r.3);
        let Some(rules) = rules else {
            return denied("command_effect_not_implemented");
        };
        if !self.command_target_inside(
            &next.setup,
            actor.team(),
            side,
            request.ability,
            request.position,
        ) {
            return denied("command_target_outside_level");
        }
        if request.ability == Ability::PrecisionStrike
            && !self.precision_target_allowed(request.target_id, actor.team())?
        {
            return denied("command_invalid_precision_target");
        }
        let now_ms = now.as_millis() as u32;
        if next
            .cooldowns
            .remaining_ms(scope, request.ability, now_ms, 0.)?
            != 0
        {
            return denied("command_cooldown");
        }
        let enabled = next.command_enabled.unwrap_or_else(|| {
            self.domination_gameplay
                .as_ref()
                .map_or([u16::MAX; 8], |w| w.state.ability_enabled)
        })[usize::from(platoon)]
            & mask
            != 0;
        let mut aaa = None;
        let mut success = enabled;
        if side == Side::Attacker {
            // A strike lands on its objective, whatever point the request names.
            let impact = if request.ability == Ability::PrecisionStrike {
                self.precision_target_position(request.target_id)
                    .unwrap_or(request.position)
            } else {
                request.position
            };
            let mut best = f32::MAX;
            let mut nearest = None;
            for candidate in &next.setup.aaa {
                let distance = distance_squared(candidate.position, impact);
                if distance < best {
                    best = distance;
                    nearest = Some(candidate);
                }
            }
            let Some(nearest) = nearest else {
                return denied("command_anti_air_unavailable");
            };
            let last = *next.aaa_intercepts.get(&nearest.object_index).unwrap_or(&0);
            if now_ms.wrapping_sub(last) < next.setup.rules.command_global_cooldown_ms as u32 {
                return denied("command_anti_air_cooldown");
            }
            let state = self
                .objective_world
                .as_ref()
                .and_then(|w| w.state(nearest.object_index))
                .ok_or("active_ability_anti_air_state_missing")?;
            let active = !matches!(state as u8, 5 | 7 | 9);
            success &= !active;
            aaa = Some(nearest.object_index);
        } else if !enabled {
            return denied("command_disabled_by_platoon");
        }
        let key = (scope, request.ability.code());
        let effect = match next.effects.get(&key) {
            Some(old) => old.effect.rearm(
                request.ability,
                side,
                now_ms,
                success,
                request.position,
                rules,
            )?,
            None => Effect::new(
                request.ability,
                side,
                now_ms,
                success,
                request.position,
                rules,
            )?,
        };
        if let Some(sensor) = effect.start_work() {
            for objective in &next.setup.objectives {
                if objective.platoons.contains(&platoon) {
                    next.surveillance
                        .entry(objective.object_index)
                        .or_insert(ObjectiveSurveillance {
                            sensor: None,
                            cursor: ObjectiveCursor::default(),
                        })
                        .sensor = Some(sensor);
                }
            }
        }
        next.effects.insert(
            key,
            Running {
                assist_owner: (self.v212.is_some() && self.firearm_assists.enabled())
                    .then_some((actor.allocation_sequence, actor.team())),
                effect,
                invoker: actor.reservation.player,
                world: actor.reservation.world,
                reservation: actor.reservation.id.clone(),
                platoon,
            },
        );
        let unit = next.units.entry(scope).or_default();
        unit.data[usize::from(request.ability.code() - 1)] = Some(NativeAbilityData {
            position: request.position,
            squad_index: request.squad_index,
            activate_time_ms: now_ms,
            enabled_at_start: success,
            target_id: request.target_id,
        });
        unit.active |= mask;
        next.cooldowns.record(
            scope,
            request.ability,
            now_ms,
            if success {
                NativeActivationOutcome::Activated
            } else {
                NativeActivationOutcome::AcceptedFailure
            },
        )?;
        if !success && let Some(index) = aaa {
            next.aaa_intercepts.insert(index, now_ms);
        }
        next.version += 1;
        Ok((
            Some(next),
            json!({"type":"command_ability","accepted":true,"enabled_at_start":success,"ability":request.ability,"squad_index":squad,"activate_time_ms":now_ms,"anti_air":aaa}),
            None,
        ))
    }
    /// Arm one accepted activation directly, for world fixtures that do not
    /// carry the native leadership election the command event requires.
    #[cfg(test)]
    pub(crate) fn arm_command_for_test(
        &mut self,
        player: u16,
        ability: Ability,
        position: [f32; 3],
        now: Duration,
    ) -> Result<(), &'static str> {
        let actor = self
            .active
            .iter()
            .chain(self.peers.values())
            .find(|actor| actor.reservation.player == player)
            .ok_or("command_actor_not_created")?;
        let squad = actor.squad_catalog.squad_index();
        let platoon = squad / 4;
        let side = if actor.team() == 0 {
            Side::Attacker
        } else {
            Side::Defender
        };
        let faction = actor.reservation.character.faction;
        let reservation = actor.reservation.id.clone();
        let world = actor.reservation.world;
        let game_type = self.match_profile().game_type as u16;
        let runtime = self
            .active_abilities
            .as_mut()
            .ok_or("command_ability_execution_pending")?;
        let rules = runtime
            .setup
            .effects
            .iter()
            .find(|(s, f, a, _)| {
                (*s == side || ability == Ability::PrecisionStrike)
                    && *f == faction
                    && *a == ability
            })
            .map(|row| row.3)
            .ok_or("command_effect_not_implemented")?;
        // The role whose list names the ability holds it, as in a request.
        let bit = native_ability_mask(ability)?;
        let lists = |role| runtime.available(game_type, side, role) & bit != 0;
        let squad_command = match (
            lists(CommandRole::SquadLeader),
            lists(CommandRole::PlatoonLeader),
        ) {
            (false, false) => matches!(
                ability,
                Ability::ClusterBomb | Ability::Sensor | Ability::MortarBarrage | Ability::ReconUav
            ),
            (squad, _) => squad,
        };
        let scope = if squad_command {
            NativeAbilityScope::Squad(squad)
        } else {
            NativeAbilityScope::Platoon(platoon)
        };
        let now_ms = now.as_millis() as u32;
        runtime.effects.insert(
            (scope, ability.code()),
            Running {
                assist_owner: (self.v212.is_some() && self.firearm_assists.enabled())
                    .then_some((actor.allocation_sequence, actor.team())),
                effect: Effect::new(ability, side, now_ms, true, position, rules)?,
                invoker: player,
                world,
                reservation,
                platoon,
            },
        );
        let unit = runtime.units.entry(scope).or_default();
        unit.data[usize::from(ability.code() - 1)] = Some(NativeAbilityData {
            position,
            squad_index: squad,
            activate_time_ms: now_ms,
            enabled_at_start: true,
            target_id: u32::MAX,
        });
        unit.active |= native_ability_mask(ability)?;
        runtime.version += 1;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn command_effect_active_for_test(&self, ability: Ability) -> bool {
        self.active_abilities.as_ref().is_some_and(|runtime| {
            runtime
                .effects
                .iter()
                .any(|(key, running)| key.1 == ability.code() && !running.effect.is_complete())
        })
    }

    fn command_source(&self, running: &Running) -> (u32, Option<crate::structure_damage::Source>) {
        let actor = self.active.iter().chain(self.peers.values()).find(|a| {
            running
                .assist_owner
                .is_none_or(|identity| identity == (a.allocation_sequence, a.team()))
                && a.reservation.player == running.invoker
                && a.reservation.id == running.reservation
                && a.reservation.world == running.world
        });
        let Some(actor) = actor else {
            return (u32::MAX, None);
        };
        let generation = match actor.life {
            CharacterLife::AwaitingFirstSpawn => 0,
            CharacterLife::Alive { generation, .. }
            | CharacterLife::Incapacitated { generation, .. }
            | CharacterLife::AwaitingRespawn { generation } => generation,
        };
        (
            0x0380_0000 | u32::from(running.invoker),
            Some(crate::structure_damage::Source {
                player: running.invoker,
                generation,
            }),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_command_blast(
        &mut self,
        runtime: &mut Runtime,
        running: &Running,
        native: &mut BTreeMap<u32, acquisition_character_effects::NativeState>,
        now: Duration,
        work: domination_structural_world::DamageWork,
        collision: BlastCollision<'_>,
        ground_policy: Option<&acquisition_ground_damage::Policy>,
        objectives: Option<&mut objective_control::ObjectiveWorld>,
    ) -> Result<domination_structural_world::DamageCommit, &'static str> {
        use domination_structural_world::{BlastSource, DamageWork};
        let DamageWork::Blast { source, blast, .. } = &work else {
            return Err("command_requires_blast_work");
        };
        let raw_damage = blast.damage;
        let structure_hits = if runtime.structures.has_targets()
            && matches!(
                source,
                BlastSource::AirStrike | BlastSource::CommandBomblet(_)
            ) {
            if (collision.filter_rows[19] | collision.filter_rows[24]) & (1 << 6) != 0 {
                return Err("structure_phantom_raycast_filter_unqualified");
            }
            runtime.structures.collect_with_scale(
                blast,
                collision.filter_rows[6],
                collision.limits,
                |distance| source.scale(blast, distance),
            )?
        } else {
            Vec::new()
        };
        let attacker = self.command_source(running).0;
        let team = running
            .assist_owner
            .map_or(u8::from(running.platoon >= 4), |(_, team)| team);
        let previous = self
            .active_ability_damage_team
            .replace((attacker, running.world, team));
        let result = (|| {
            let mut commit = self.stage_domination_damage_with_ground(
                &mut runtime.area,
                native,
                now,
                &[work],
                ground_policy,
            )?;
            if !structure_hits.is_empty() {
                commit.audit.extend(self.stage_structure_strike(
                    &mut runtime.structures,
                    objectives,
                    &structure_hits,
                    raw_damage,
                    attacker,
                    now,
                )?);
            }
            for dose in &mut commit.helo_doses {
                dose.source_team = Some(team);
                if self.firearm_assists.vehicle_rules().is_some() {
                    dose.command_allocation =
                        running.assist_owner.map(|(allocation, _)| allocation);
                }
            }
            Ok(commit)
        })();
        self.active_ability_damage_team = previous;
        result
    }

    fn ability_targets(&self, runtime: &mut Runtime, now: Duration) -> Vec<Target> {
        let mut targets = Vec::new();
        for actor in self.active.iter().chain(self.peers.values()) {
            let Some(sample) = actor.tracking.sample.as_ref() else {
                continue;
            };
            // The dead leave their last position behind; it is nobody's.
            if !actor.entered_game || !on_field(actor) {
                continue;
            }
            let p = sample.position;
            let position = [p.x, p.y, p.z];
            targets.push(Target {
                index: actor.reservation.player,
                squad: actor.squad_catalog.squad_index(),
                team: actor.team(),
                identity: detection_identity(actor),
                position,
                sample_at: Duration::from_millis(sample.received_at_ms),
                sample_sequence: sample.client_sequence,
                speed: -1.,
            });
        }
        for bot in self.detectable_bots() {
            if bot.health_quarter_points == 0 && !self.bot_is_downed(bot.object_index) {
                continue;
            }
            targets.push(Target {
                index: bot.object_index,
                squad: self.bot_registry.squad_of(bot.object_index),
                team: bot.team,
                identity: bot_identity(bot.object_index, bot.generation),
                position: [bot.position.x, bot.position.y, bot.position.z],
                sample_at: now,
                sample_sequence: None,
                speed: -1.,
            });
        }
        for target in &mut targets {
            if let Some(previous) = runtime.histories.get(&target.index)
                && previous.identity == target.identity
            {
                target.speed = previous.speed;
                if target.sample_at == previous.at && target.sample_sequence == previous.sequence {
                    continue;
                }
                if target.sample_at > previous.at {
                    target.speed = distance_squared(target.position, previous.position).sqrt()
                        / target.sample_at.saturating_sub(previous.at).as_secs_f32();
                }
            }
            runtime.histories.insert(
                target.index,
                Motion {
                    identity: target.identity.clone(),
                    position: target.position,
                    at: target.sample_at,
                    sequence: target.sample_sequence,
                    speed: target.speed,
                },
            );
        }
        targets
    }
    /// Invoked after native ground/character/wave work and before objective updates.
    /// The surrounding world callback records or restores this whole candidate.
    #[cfg(test)]
    pub(crate) fn stage_active_ability_update(
        &mut self,
        now: Duration,
        native: &mut BTreeMap<u32, acquisition_character_effects::NativeState>,
        collision: BlastCollision<'_>,
        ground_policy: Option<&acquisition_ground_damage::Policy>,
    ) -> Result<domination_structural_world::DamageCommit, &'static str> {
        let mut objectives = self
            .active_abilities
            .as_ref()
            .filter(|r| r.structures.has_targets() || !r.setup.precision_targets.is_empty())
            .and_then(|_| self.objective_world.clone());
        let has_world = objectives.is_some();
        let result = self.stage_active_ability_update_in_world(
            now,
            native,
            collision,
            ground_policy,
            objectives.as_mut(),
        );
        if result.is_ok() && has_world {
            self.objective_world = objectives;
        }
        result
    }

    pub(crate) fn stage_active_ability_update_in_world(
        &mut self,
        now: Duration,
        native: &mut BTreeMap<u32, acquisition_character_effects::NativeState>,
        collision: BlastCollision<'_>,
        ground_policy: Option<&acquisition_ground_damage::Policy>,
        mut objectives: Option<&mut objective_control::ObjectiveWorld>,
    ) -> Result<domination_structural_world::DamageCommit, &'static str> {
        let mut result = domination_structural_world::DamageCommit {
            audit: Vec::new(),
            messages: Vec::new(),
            changed_ground: BTreeSet::new(),
            helo_doses: Vec::new(),
        };
        let Some(mut runtime) = self.active_abilities.take() else {
            return Ok(result);
        };
        let active_effects = |runtime: &Runtime| {
            runtime
                .effects
                .values()
                .filter(|e| !e.effect.is_complete())
                .count()
        };
        let before = (runtime.version, active_effects(&runtime));
        let outcome = (|| {
            let dt = runtime
                .last_tick
                .map_or(0., |t| now.saturating_sub(t).as_secs_f32());
            runtime.last_tick = Some(now);
            let targets = self.ability_targets(&mut runtime, now);
            let marks = runtime.detected.len();
            runtime.detected.retain(|index, mark| {
                mark.remaining -= dt;
                mark.remaining > 0.
                    && self.current_detection_identity(*index).as_ref() == Some(&mark.identity)
            });
            runtime.version += (marks - runtime.detected.len()) as u64;
            if !self.match_started || self.match_terminal.is_some() {
                return Ok(());
            }
            self.stage_command_gas(
                &mut runtime,
                native,
                now,
                collision,
                objectives.as_deref_mut(),
                &mut result,
            )?;
            let now_ms = now.as_millis() as u32;
            let keys: Vec<_> = runtime.effects.keys().copied().collect();
            for key in keys {
                let previous = runtime.effects[&key].clone();
                if previous.effect.is_complete() {
                    continue;
                }
                let mut running = previous.clone();
                let staged = self.stage_command_effect(
                    &mut runtime,
                    key,
                    &mut running,
                    &targets,
                    native,
                    CommandFrame {
                        now,
                        collision,
                        ground_policy,
                    },
                    objectives.as_deref_mut(),
                    &mut result,
                );
                match staged {
                    Ok(()) => {}
                    Err(EffectFailure::Contained(error)) => {
                        // The failed work left no trace. End this activation
                        // cleanly so a deterministic failure cannot repeat.
                        running = previous;
                        running.effect = running.effect.abort(now_ms);
                        if key.1 == Ability::Sensor.code() {
                            runtime.clear_surveillance(running.platoon);
                        }
                        result
                            .audit
                            .push(json!({"op":"active_ability_effect_failed",
                            "timestamp_ms":now_ms,"ability":key.1,"scope":format!("{:?}", key.0),
                            "invoker":running.invoker,"reservation_id":running.reservation,
                            "world_id":running.world,"error":error}));
                    }
                    Err(EffectFailure::Fatal(error)) => return Err(error),
                }
                if running.effect.is_complete() {
                    runtime.units.entry(key.0).or_default().active &=
                        !native_ability_mask(Ability::from_code(key.1)?)?;
                    runtime.version += 1;
                }
                runtime.effects.insert(key, running);
            }
            self.stage_company_strategics(&mut runtime, now)?;
            // Objective type12 runs after squad/platoon managers. Preserve each cursor.
            let objectives = runtime.setup.objectives.clone();
            for objective in objectives {
                let Some(state) = runtime.surveillance.get_mut(&objective.object_index) else {
                    continue;
                };
                let Some(Surveillance { detector }) = state.sensor else {
                    continue;
                };
                if !active_ability_sensor::objective_supports_surveillance(
                    objective.category,
                    objective.subtype,
                ) {
                    continue;
                }
                let allocated = self
                    .active
                    .iter()
                    .chain(self.peers.values())
                    .filter(|a| a.initial_objects.is_some())
                    .count()
                    + self.bot_combat_snapshot_count();
                let slots = state.cursor.take(
                    u16::try_from(allocated)
                        .map_err(|_| "active_ability_character_pool_overflow")?,
                );
                for target in targets
                    .iter()
                    .filter(|t| slots.contains(&t.index) && t.team != objective.team)
                {
                    if detector.detects(objective.position, target.position, target.speed) {
                        runtime.mark(target, detector.hold_seconds());
                    }
                }
            }
            // An unchanged ability state is not a gameplay result. Callers
            // treat any audit row as a change, so report only a transition.
            let after = (runtime.version, active_effects(&runtime));
            if after != before {
                result.audit.push(json!({"op":"active_ability_update","timestamp_ms":now.as_millis() as u32,"active_effects":after.1,"version":after.0}));
            }
            Ok(())
        })();
        self.active_abilities = Some(runtime);
        outcome?;
        Ok(result)
    }
}
/// Time and world context shared by every command effect in one update.
#[derive(Clone, Copy)]
struct CommandFrame<'a, 'b> {
    now: Duration,
    collision: BlastCollision<'a>,
    ground_policy: Option<&'b acquisition_ground_damage::Policy>,
}

/// A failure inside one command effect's own work is contained. A failure to
/// restore the world after it is not, and still fails the whole update.
enum EffectFailure {
    Contained(&'static str),
    Fatal(&'static str),
}

/// Everything one command effect's world work can change, taken before that
/// work runs. Restoring it discards the work as a unit: character health,
/// deaths, notices, statistics, rewards and bot state (the fields the
/// enclosing character transaction already restores), the native protection
/// map, the ability runtime, the objective world, ground vehicles, bunkers and
/// the rows staged for the outer record.
struct EffectSavepoint {
    characters: crate::acquisition_character_effects::CharacterEffectSavepoint,
    native: BTreeMap<u32, acquisition_character_effects::NativeState>,
    runtime: Runtime,
    objectives: Option<objective_control::ObjectiveWorld>,
    ground: Option<acquisition_ground_runtime::Runtime>,
    bunkers: Option<crate::structures::BunkerWorld>,
    audit: usize,
    messages: usize,
    helo_doses: usize,
    changed_ground: BTreeSet<u16>,
}

impl EffectSavepoint {
    fn capture<W: Write>(
        engine: &Engine<W>,
        native: &BTreeMap<u32, acquisition_character_effects::NativeState>,
        runtime: &Runtime,
        objectives: Option<&objective_control::ObjectiveWorld>,
        result: &domination_structural_world::DamageCommit,
    ) -> Self {
        Self {
            characters: engine.character_effect_savepoint(),
            native: native.clone(),
            runtime: runtime.clone(),
            objectives: objectives.cloned(),
            ground: engine.ground_runtime.clone(),
            bunkers: engine.bunker_world.clone(),
            audit: result.audit.len(),
            messages: result.messages.len(),
            helo_doses: result.helo_doses.len(),
            changed_ground: result.changed_ground.clone(),
        }
    }

    fn restore<W: Write>(
        self,
        engine: &mut Engine<W>,
        native: &mut BTreeMap<u32, acquisition_character_effects::NativeState>,
        runtime: &mut Runtime,
        objectives: Option<&mut objective_control::ObjectiveWorld>,
        result: &mut domination_structural_world::DamageCommit,
    ) -> Result<(), &'static str> {
        engine.restore_character_effect_savepoint(self.characters)?;
        *native = self.native;
        *runtime = self.runtime;
        if let (Some(world), Some(saved)) = (objectives, self.objectives) {
            *world = saved;
        }
        engine.ground_runtime = self.ground;
        engine.bunker_world = self.bunkers;
        result.audit.truncate(self.audit);
        result.messages.truncate(self.messages);
        result.helo_doses.truncate(self.helo_doses);
        result.changed_ground = self.changed_ground;
        Ok(())
    }
}

impl Runtime {
    fn clear_surveillance(&mut self, platoon: u16) {
        for objective in &self.setup.objectives {
            if objective.platoons.contains(&platoon)
                && let Some(s) = self.surveillance.get_mut(&objective.object_index)
            {
                s.sensor = None;
            }
        }
    }
}

impl<W: Write> Engine<W> {
    /// Persistent command gas runs before this update's effects. A failed
    /// pulse is discarded and every command cloud dissipates, so the same
    /// cloud cannot fail every later update.
    fn stage_command_gas(
        &mut self,
        runtime: &mut Runtime,
        native: &mut BTreeMap<u32, acquisition_character_effects::NativeState>,
        now: Duration,
        collision: BlastCollision<'_>,
        objectives: Option<&mut objective_control::ObjectiveWorld>,
        result: &mut domination_structural_world::DamageCommit,
    ) -> Result<(), &'static str> {
        if runtime.gas.is_empty() {
            return Ok(());
        }
        let savepoint =
            EffectSavepoint::capture(self, native, runtime, objectives.as_deref(), result);
        match runtime.gas.stage(self, native, now, collision) {
            Ok((audit, messages)) => {
                result.audit.extend(audit);
                result.messages.extend(messages);
            }
            Err(error) => {
                savepoint.restore(self, native, runtime, objectives, result)?;
                runtime.gas = Default::default();
                runtime.version += 1;
                result.audit.push(json!({"op":"active_ability_gas_failed",
                    "timestamp_ms":now.as_millis() as u32,"error":error}));
            }
        }
        Ok(())
    }

    /// Prepare and stage one command effect for this update. Its world work
    /// runs against a savepoint and is discarded as a unit if it fails.
    #[allow(clippy::too_many_arguments)]
    fn stage_command_effect(
        &mut self,
        runtime: &mut Runtime,
        key: (NativeAbilityScope, u16),
        running: &mut Running,
        targets: &[Target],
        native: &mut BTreeMap<u32, acquisition_character_effects::NativeState>,
        frame: CommandFrame<'_, '_>,
        mut objectives: Option<&mut objective_control::ObjectiveWorld>,
        result: &mut domination_structural_world::DamageCommit,
    ) -> Result<(), EffectFailure> {
        let unit = runtime
            .units
            .get(&key.0)
            .ok_or(EffectFailure::Contained("active_ability_unit_missing"))?;
        let data = unit.data[usize::from(key.1 - 1)]
            .ok_or(EffectFailure::Contained("active_ability_data_missing"))?;
        let origin = self
            .spawn_catalog
            .as_ref()
            .and_then(|catalog| {
                catalog.selected_squad(data.squad_index).and_then(|squad| {
                    squad
                        .available
                        .iter()
                        .filter_map(|index| catalog.point(*index))
                        .find(|point| matches!(point.kind, spawn_catalog::SpawnKind::Alternate))
                })
            })
            .map(|point| [point.position.x, point.position.y, point.position.z]);
        let occupied = if key.1 == Ability::ReconUav.code() {
            (0..32).fold(0, |mask, squad| {
                let members = self.squad_members(squad, None);
                mask | u32::from(members.iter().any(|index| *index != u16::MAX)) << squad
            })
        } else {
            0
        };
        let (next, work) = running
            .effect
            .prepare_tick_in_world(frame.now.as_millis() as u32, origin, occupied)
            .map_err(EffectFailure::Contained)?;
        running.effect = next;
        let touches_world = !matches!(
            work,
            Work::Idle | Work::Complete | Work::ScanSquad(_) | Work::ClearSurveillance
        );
        let savepoint = touches_world.then(|| {
            EffectSavepoint::capture(self, native, runtime, objectives.as_deref(), result)
        });
        let staged = self.stage_command_work(
            runtime,
            running,
            data,
            work,
            targets,
            native,
            frame,
            objectives.as_deref_mut(),
            result,
        );
        match (staged, savepoint) {
            (Ok(()), _) => Ok(()),
            (Err(error), Some(savepoint)) => {
                savepoint
                    .restore(self, native, runtime, objectives, result)
                    .map_err(EffectFailure::Fatal)?;
                Err(EffectFailure::Contained(error))
            }
            (Err(error), None) => Err(EffectFailure::Contained(error)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_command_work(
        &mut self,
        runtime: &mut Runtime,
        running: &Running,
        data: NativeAbilityData,
        work: Work,
        targets: &[Target],
        native: &mut BTreeMap<u32, acquisition_character_effects::NativeState>,
        frame: CommandFrame<'_, '_>,
        mut objectives: Option<&mut objective_control::ObjectiveWorld>,
        result: &mut domination_structural_world::DamageCommit,
    ) -> Result<(), &'static str> {
        let CommandFrame {
            now,
            collision,
            ground_policy,
        } = frame;
        match work {
            Work::ClusterSample(sample) => {
                let attacker = self.command_source(running).0;
                if let Some(work) = self.collect_air_strike_blast(
                    attacker,
                    sample.xz,
                    runtime.setup.vertical_bounds,
                    InstantaneousBlast {
                        origins: Vec::new(),
                        damage: sample.blast.damage,
                        inner_radius: sample.blast.inner_radius,
                        outer_radius: sample.blast.outer_radius,
                        material_penetration: 0.,
                    },
                    collision,
                )? {
                    let mut commit = self.stage_command_blast(
                        runtime,
                        running,
                        native,
                        now,
                        work,
                        collision,
                        ground_policy,
                        objectives.as_deref_mut(),
                    )?;
                    result.audit.append(&mut commit.audit);
                    result.messages.append(&mut commit.messages);
                    result.changed_ground.append(&mut commit.changed_ground);
                    result.helo_doses.append(&mut commit.helo_doses);
                }
            }
            Work::PrecisionStrike => {
                let world = objectives
                    .as_deref_mut()
                    .ok_or("precision_objective_world_required")?;
                let source = self.command_source(running).1;
                let changed = self.stage_precision_strike(
                    world,
                    &runtime.setup.precision_targets,
                    data.target_id,
                    source,
                    running.invoker,
                    running.world,
                )?;
                result.audit.push(
                    json!({"op":"precision_strike_target","target_id":data.target_id,
                    "source":source.map(|s|s.player),"staged":changed}),
                );
            }
            Work::GuidedArtillery { origin, radius } => {
                let attacker = self.command_source(running).0;
                let work =
                    self.collect_guided_artillery_blast(attacker, origin, radius, collision)?;
                let mut commit = self.stage_command_blast(
                    runtime,
                    running,
                    native,
                    now,
                    work,
                    collision,
                    ground_policy,
                    objectives.as_deref_mut(),
                )?;
                result.audit.append(&mut commit.audit);
                result.messages.append(&mut commit.messages);
                result.changed_ground.append(&mut commit.changed_ground);
                result.helo_doses.append(&mut commit.helo_doses);
            }
            Work::GasBombardment { volume, bomblet } => {
                let attacker = self.command_source(running).0;
                if let Some(volume) = volume {
                    runtime.gas.register(
                        volume,
                        crate::active_ability_gas_world::GasSource {
                            allocation: running.assist_owner.map(|(allocation, _)| allocation),
                            attacker,
                            world: running.world,
                            team: running
                                .assist_owner
                                .map_or(u8::from(running.platoon >= 4), |(_, team)| team),
                            reservation: running.reservation.clone(),
                        },
                        now,
                    )?;
                }
                if let Some(sample) = bomblet
                    && let Some(work) = self.collect_command_bomblet(
                        attacker,
                        sample,
                        runtime.setup.vertical_bounds,
                        true,
                        collision,
                    )?
                {
                    let mut commit = self.stage_command_blast(
                        runtime,
                        running,
                        native,
                        now,
                        work,
                        collision,
                        ground_policy,
                        objectives.as_deref_mut(),
                    )?;
                    result.audit.append(&mut commit.audit);
                    result.messages.append(&mut commit.messages);
                    result.changed_ground.append(&mut commit.changed_ground);
                    result.helo_doses.append(&mut commit.helo_doses);
                }
            }
            Work::StrafingRun(sample) => {
                let attacker = self.command_source(running).0;
                if let Some(work) = self.collect_command_bomblet(
                    attacker,
                    sample,
                    [-1000., 1000.],
                    false,
                    collision,
                )? {
                    let mut commit = self.stage_command_blast(
                        runtime,
                        running,
                        native,
                        now,
                        work,
                        collision,
                        ground_policy,
                        objectives,
                    )?;
                    result.audit.append(&mut commit.audit);
                    result.messages.append(&mut commit.messages);
                    result.changed_ground.append(&mut commit.changed_ground);
                    result.helo_doses.append(&mut commit.helo_doses);
                }
            }
            Work::ScanSquad(scan) => {
                for target in targets.iter().filter(|t| t.squad == scan.slot) {
                    if scan
                        .detector
                        .detects(scan.origin, target.position, target.speed)
                    {
                        runtime.mark(target, scan.detector.hold_seconds());
                    }
                }
            }
            Work::ClearSurveillance => {
                for objective in &runtime.setup.objectives {
                    if objective.platoons.contains(&running.platoon)
                        && let Some(s) = runtime.surveillance.get_mut(&objective.object_index)
                    {
                        s.sensor = None;
                    }
                }
            }
            Work::Idle | Work::Complete => {}
        }
        Ok(())
    }
}
pub(crate) fn on_field(actor: &Active) -> bool {
    matches!(
        actor.life,
        CharacterLife::Alive { .. } | CharacterLife::Incapacitated { .. }
    )
}
pub(crate) fn detection_identity(actor: &Active) -> Arc<str> {
    let generation = match actor.life {
        CharacterLife::AwaitingFirstSpawn => 0,
        CharacterLife::Alive { generation, .. }
        | CharacterLife::Incapacitated { generation, .. }
        | CharacterLife::AwaitingRespawn { generation } => generation,
    };
    format!("human:{}:{}", actor.reservation.id, generation).into()
}
pub(crate) fn bot_identity(index: u16, generation: u32) -> Arc<str> {
    format!("bot:{index}:{generation}").into()
}
fn distance_squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = std::array::from_fn::<_, 3, _>(|i| a[i] - b[i]);
    (d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]
}

impl<W: Write> Engine<W> {
    /// Publish changed objects after the owning transaction. Each recipient's
    /// retained state advances only when all of its bounded packets are queued.
    pub(crate) fn queue_active_ability_state(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(runtime) = self.active_abilities.as_ref() else {
            return Ok(());
        };
        let mut next = runtime.clone();
        let actors: Vec<_> = self.active.iter().chain(self.peers.values()).collect();
        next.publications
            .retain(|id, _| actors.iter().any(|a| a.reservation.id == *id));
        let squads: BTreeSet<_> = actors
            .iter()
            .filter(|a| a.initial_objects.is_some())
            .map(|a| a.squad_catalog.squad_index())
            .chain(next.units.keys().filter_map(|scope| match scope {
                NativeAbilityScope::Squad(index) => Some(*index),
                NativeAbilityScope::Platoon(_) => None,
            }))
            .collect();
        let enabled = next.command_enabled.unwrap_or_else(|| {
            self.domination_gameplay
                .as_ref()
                .map_or([u16::MAX; 8], |w| w.state.ability_enabled)
        });
        let table = next.command_table();
        // The marks whose life still holds its slot, resolved once for everyone.
        let marked: BTreeMap<u16, Arc<str>> = next
            .detected
            .iter()
            .filter(|(index, mark)| {
                actors
                    .iter()
                    .find(|a| a.reservation.player == **index)
                    .is_some_and(|a| detection_identity(a) == mark.identity)
                    || self
                        .bot_combat_generations(**index)
                        .any(|generation| bot_identity(**index, generation) == mark.identity)
            })
            .map(|(index, mark)| (*index, mark.identity.clone()))
            .collect();
        let mut publications = Vec::new();
        for actor in actors
            .iter()
            .filter(|a| a.entered_game && a.ready_for_updates && a.initial_objects.is_some())
        {
            if actor.replication_backlogged {
                continue;
            }
            let mut published = next
                .publications
                .get(&actor.reservation.id)
                .cloned()
                .unwrap_or_default();
            let mut company_updates = Vec::new();
            if self.match_profile().game_type == 2
                && let Some(strategic) = &next.strategic
            {
                for team in 0..2 {
                    let value = PublishedCompany {
                        leader: self.company_leader_index(team),
                        snapshot: strategic.company(team).ok_or("invalid_strategic_team")?,
                    };
                    if published.companies.get(&team) == Some(&value) {
                        continue;
                    }
                    let mut update = crate::strategic_replication::CompanyUpdate::new(team);
                    if !published.companies.contains_key(&team) {
                        update.active = Some(true);
                        update.owner_index = Some(0x105);
                        update.available_mask = Some(value.snapshot.available_mask);
                        update.shadow_modifier_percent = Some(0);
                    }
                    update.data = value.snapshot.data;
                    update.leader_index = Some(value.leader);
                    update.active_mask = Some(value.snapshot.active_mask);
                    company_updates.push(update);
                    published.companies.insert(team, value);
                }
            }
            let mut platoon_updates = Vec::new();
            let mut squad_updates = Vec::new();
            let mut detections = Vec::new();
            for platoon in 0..8 {
                let value = PublishedPlatoon {
                    enabled: enabled[usize::from(platoon)],
                    leader: self.platoon_leader_index(platoon),
                    unit: next
                        .units
                        .get(&NativeAbilityScope::Platoon(platoon))
                        .cloned()
                        .unwrap_or_default(),
                };
                if published.platoons.get(&platoon) == Some(&value) {
                    continue;
                }
                let side = if platoon < 4 {
                    Side::Attacker
                } else {
                    Side::Defender
                };
                let mut update =
                    NativeAbilityUpdate::new(NativeAbilityScope::Platoon(platoon)).for_table(table);
                if !published.platoons.contains_key(&platoon) {
                    update.active = Some(true);
                    update.owner_index = Some(0x105);

                    update.available_mask = Some(next.available(
                        self.match_profile().game_type as u16,
                        side,
                        CommandRole::PlatoonLeader,
                    ));
                    update.shadow_modifier_percent = Some(0);
                }
                update.leader_index = Some(value.leader);
                update.data = value.unit.data;
                update.active_mask = Some(value.unit.active);
                update.enabled_mask = Some(value.enabled);
                platoon_updates.push(update);
                published.platoons.insert(platoon, value);
            }
            // A vacated squad can still have an active Unit or a previously
            // published mask. Publish only to recipients with that native object.
            let candidates: BTreeSet<_> = squads
                .iter()
                .chain(published.squads.keys())
                .copied()
                .collect();
            let catalog = &actor.squad_catalog;
            let selected_squad = catalog.squad_index();
            let auto_assign = catalog.match_profile().auto_assign_teams;
            for squad in candidates {
                let registered = if catalog.map_pool().squads.is_empty() {
                    squad == selected_squad
                } else {
                    catalog.selected_squad(squad).is_some_and(|binding| {
                        auto_assign
                            || (u16::from(binding.team) == selected_squad / 16
                                && u16::from(binding.platoon) == (selected_squad % 16) / 4)
                    })
                };
                if !registered {
                    continue;
                }
                let unit = next
                    .units
                    .get(&NativeAbilityScope::Squad(squad))
                    .cloned()
                    .unwrap_or_default();
                if published.squads.get(&squad) == Some(&unit) {
                    continue;
                }
                let side = if squad < 16 {
                    Side::Attacker
                } else {
                    Side::Defender
                };
                let mut update =
                    NativeAbilityUpdate::new(NativeAbilityScope::Squad(squad)).for_table(table);
                update.data = unit.data;
                update.active_mask = Some(unit.active);
                if !published.squads.contains_key(&squad) {
                    update.available_mask = Some(next.available(
                        self.match_profile().game_type as u16,
                        side,
                        CommandRole::SquadLeader,
                    ));
                    update.shadow_modifier_percent = Some(0);
                }
                squad_updates.push(update);
                published.squads.insert(squad, unit);
            }
            if published.detections != marked {
                let ended = published
                    .detections
                    .keys()
                    .filter(|index| !marked.contains_key(index))
                    .map(|index| (*index, false));
                let started = marked
                    .iter()
                    .filter(|(index, identity)| published.detections.get(index) != Some(identity))
                    .map(|(index, _)| (*index, true));
                detections.extend(ended.chain(started).map(|(character_index, detected)| {
                    NativeDetectionUpdate {
                        character_index,
                        globally_detected: Some(detected),
                        undetected_via_satellite_jammer: Some(false),
                    }
                }));
                detections.sort_by_key(|update| update.character_index);
                published.detections.clone_from(&marked);
            }
            let mut packets = Vec::new();
            // Eight 2.12 objects with all their data would not fit; six do.
            let batch = match table {
                CommandTable::V1 => 8,
                CommandTable::V212 => 6,
            };
            for chunk in platoon_updates.chunks(batch) {
                packets.push(NativeAbilityUpdate::encode_batch(
                    chunk,
                    2,
                    now.as_millis() as u32,
                    self.wire_profile,
                )?);
            }
            // Six full177-bit data fields per object still fit eight objects
            // under the1397-byte bridge budget.
            for chunk in squad_updates.chunks(batch) {
                packets.push(NativeAbilityUpdate::encode_batch(
                    chunk,
                    2,
                    now.as_millis() as u32,
                    self.wire_profile,
                )?);
            }
            if !company_updates.is_empty() {
                packets.push(crate::strategic_replication::CompanyUpdate::encode_batch(
                    &company_updates,
                    2,
                    now.as_millis() as u32,
                    self.wire_profile,
                )?);
            }
            for chunk in detections.chunks(48) {
                packets.push(NativeDetectionUpdate::encode_batch(
                    chunk,
                    2,
                    now.as_millis() as u32,
                    self.wire_profile,
                )?);
            }
            if packets.is_empty()
                || actor.ordinary_shared_len() + packets.len() > actor.shared_queue_limit
            {
                continue;
            }
            next.publications
                .insert(actor.reservation.id.clone(), published);
            publications.push((actor.reservation.id.clone(), packets));
        }
        if publications.is_empty() {
            return Ok(());
        }
        self.record(json!({"op":"active_ability_state_published","timestamp_ms":now.as_millis() as u32,"version":next.version,
            "recipients":publications.iter().map(|(id,p)|json!({"reservation_id":id,"packets":p.iter().map(|b|protocol::encode_hex(b)).collect::<Vec<_>>()})).collect::<Vec<_>>()}),wall)?;
        self.active_abilities = Some(next);
        for (id, packets) in publications {
            if let Some(actor) = self
                .active
                .iter_mut()
                .chain(self.peers.values_mut())
                .find(|a| a.reservation.id == id)
            {
                for packet in packets {
                    actor.queue_shared(packet);
                }
            }
        }
        Ok(())
    }
}
