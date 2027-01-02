//! Optional retail firearm assist accounting for current Character allocations.
use crate::*;
use serde::Deserialize;
use std::{collections::BTreeMap, io::Read, path::Path};

#[path = "firearm_assist_vehicles.rs"]
mod vehicles;
pub(crate) use vehicles::{Damage as VehicleDamage, TURRET_STAT, VEHICLE_STAT};

const RETAIL_APPLICATION_ID: u32 = 20231;
const MAX_RULE_BYTES: u64 = 65_536;
const CONTRIBUTORS: usize = 5;
const VICTIM_PRUNE_INTERVAL_MS: u128 = 1_000;
pub(super) const STAT: u8 = 11;

/// Authored assist lifetime projected from the original retail settings.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub schema_version: u8,
    pub application_id: u32,
    pub assist_timeout_ms: u32,
    pub v212: Option<VehicleRules>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleRules {
    pub protocol: u32,
    pub vehicle_timeout_ms: u32,
    pub turret_timeout_ms: u32,
}

impl Rules {
    #[cfg(test)]
    pub(crate) fn synthetic_1793() -> Self {
        Self {
            schema_version: 2,
            application_id: 20231,
            assist_timeout_ms: 5000,
            v212: Some(VehicleRules {
                protocol: 1793,
                vehicle_timeout_ms: 20,
                turret_timeout_ms: 40,
            }),
        }
    }
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_RULE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_RULE_BYTES {
            return Err(io::Error::other("firearm_assist_rules_too_large"));
        }
        let rules: Self = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        rules.validate().map_err(io::Error::other)?;
        Ok(rules)
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.application_id != RETAIL_APPLICATION_ID
            || !matches!(
                (self.schema_version, self.v212),
                (1, None) | (2, Some(VehicleRules { protocol: 1793, .. }))
            )
        {
            return Err("invalid_firearm_assist_rules");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Allocation {
    Human(u64),
    Bot(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Actor {
    index: u16,
    allocation: Allocation,
    team: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Victim {
    actor: Actor,
    generation: u32,
}

impl Victim {
    fn matches<W: Write>(self, engine: &Engine<W>, world: u32, alive: bool) -> bool {
        let index = self.actor.index;
        match self.actor.allocation {
            Allocation::Human(sequence) => engine
                .active
                .iter()
                .chain(engine.peers.values())
                .find(|human| human.reservation.world == world && human.reservation.player == index)
                .is_some_and(|human| {
                    human.allocation_sequence == sequence
                        && self.actor.team.is_none_or(|team| team == human.team())
                        && match human.life {
                            CharacterLife::Alive {
                                generation,
                                health_quarter_points,
                            } => {
                                alive && generation == self.generation && health_quarter_points > 0
                            }
                            CharacterLife::Incapacitated { generation, .. }
                            | CharacterLife::AwaitingRespawn { generation } => {
                                !alive && generation == self.generation
                            }
                            CharacterLife::AwaitingFirstSpawn => false,
                        }
                }),
            Allocation::Bot(allocation) => {
                engine.bot_registry.bots.get(&index).is_some_and(|bot| {
                    bot.allocation_generation == allocation
                        && self
                            .actor
                            .team
                            .is_none_or(|team| team == bot.target.squad.team())
                        && (bot.health > 0) == alive
                        && bot.target.runtime.is_some_and(|runtime| {
                            runtime.generation == self.generation
                                && matches!(runtime.phase, development_target::BotPhase::Dead)
                                    != alive
                        })
                })
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    actor: Actor,
    expiry_ms: u128,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ledger([Option<Entry>; CONTRIBUTORS]);

impl Ledger {
    fn remember(&mut self, actor: Actor, expiry_ms: u128) {
        let position = self
            .0
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.actor.index == actor.index))
            .or_else(|| self.0.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                self.0
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, entry)| entry.unwrap().expiry_ms)
                    .unwrap()
                    .0
            });
        self.0[position] = Some(Entry { actor, expiry_ms });
    }

    fn eligible(&self, killer: Actor, now_ms: u128) -> impl Iterator<Item = Actor> + '_ {
        self.0
            .iter()
            .flatten()
            .filter(move |entry| entry.actor != killer && now_ms <= entry.expiry_ms)
            .map(|entry| entry.actor)
    }
}

#[derive(Clone, Default)]
pub(super) struct State {
    rules: Option<Rules>,
    scope: Option<(u32, u64)>,
    victims: BTreeMap<u16, (Victim, Ledger)>,
    next_victim_prune_ms: u128,
    vehicles: BTreeMap<u32, vehicles::Contributors>,
    revision: u64,
}

impl State {
    pub(super) fn vehicle_rules(&self) -> Option<VehicleRules> {
        self.rules?.v212
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn enabled(&self) -> bool {
        self.rules.is_some()
    }

    pub(super) fn clear_round(&mut self) {
        if self.scope.take().is_some() {
            self.advance();
        }
        self.victims.clear();
        self.next_victim_prune_ms = 0;
        self.vehicles.clear();
    }

    pub(super) fn forget_victim(&mut self, index: u16) {
        if self.enabled() {
            self.victims.remove(&index);
            self.advance();
        }
    }

    fn advance(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

/// Live identities supplied by ordinary firearm admission. The engine resolves
/// them again against the installed Character before preparing accounting.
#[derive(Clone, Copy)]
pub(super) struct Fighter<'a> {
    pub(super) index: u16,
    pub(super) reservation: Option<&'a str>,
    pub(super) generation: u32,
}

impl<'a> Fighter<'a> {
    pub(super) fn human(actor: &'a Active) -> Self {
        Self {
            index: actor.reservation.player,
            reservation: Some(&actor.reservation.id),
            generation: actor
                .life
                .damage_health()
                .map_or(0, |(generation, _)| generation),
        }
    }

    fn current<W: Write>(self, engine: &Engine<W>, world: u32) -> Option<(Actor, u8)> {
        if usize::from(self.index) >= crate::world_capacity::MAX_WORLD_CHARACTERS {
            return None;
        }
        if let Some(reservation) = self.reservation {
            let human = engine
                .active
                .iter()
                .chain(engine.peers.values())
                .find(|actor| {
                    actor.reservation.world == world
                        && actor.reservation.player == self.index
                        && actor.reservation.id == reservation
                })?;
            if (human.is_mounted() && engine.v212.is_none())
                || !matches!(human.life, CharacterLife::Alive { generation, health_quarter_points }
                    if generation == self.generation && health_quarter_points > 0)
            {
                return None;
            }
            return Some((
                Actor {
                    index: self.index,
                    allocation: Allocation::Human(human.allocation_sequence),
                    team: engine.v212.map(|_| human.team()),
                },
                human.team(),
            ));
        }
        let bot = engine.bot_registry.bots.get(&self.index)?;
        let runtime = bot.target.runtime?;
        if bot.health == 0
            || runtime.generation != self.generation
            || matches!(runtime.phase, development_target::BotPhase::Dead)
        {
            return None;
        }
        Some((
            Actor {
                index: self.index,
                allocation: Allocation::Bot(bot.allocation_generation),
                team: engine.v212.map(|_| bot.target.squad.team()),
            },
            bot.target.squad.team(),
        ))
    }
}

struct Award {
    actor: Actor,
    reservation: Option<String>,
    before: i32,
    after: i32,
}

/// Identity retained across a queued frag or an attributed world effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FragOwner {
    allocation: u64,
    team: u8,
}

impl FragOwner {
    pub(crate) fn capture(owner: &Active) -> Self {
        Self {
            allocation: owner.allocation_sequence,
            team: owner.team(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct GroundCrew {
    gunner: Victim,
    vehicle: acquisition_ground_runtime::Key,
    spawn_counter: u16,
    driver: Option<Victim>,
}

impl GroundCrew {
    fn human<W: Write>(engine: &Engine<W>, actor: &Active) -> Victim {
        Victim {
            actor: Actor {
                index: actor.reservation.player,
                allocation: Allocation::Human(actor.allocation_sequence),
                team: engine.v212.map(|_| actor.team()),
            },
            generation: Fighter::human(actor).generation,
        }
    }

    fn capture<W: Write>(engine: &Engine<W>, gunner: &Active) -> Option<Self> {
        let seat = gunner.ground_seat?;
        // An admitted 1793 shot may precede the owner's seated-state echo.
        // Require the echo for crew sharing and for legacy shots.
        let confirmed = engine.current_ground_gunner_kind(gunner).is_some();
        if !engine.ground_gunner_authority(gunner, seat.vehicle_index)
            || (!confirmed && engine.v212.is_none())
        {
            return None;
        }
        Self::from_seat(
            engine,
            Self::human(engine, gunner),
            gunner.reservation.world,
            gunner.team(),
            seat.vehicle_index,
            confirmed,
        )
    }

    fn bot<W: Write>(engine: &Engine<W>, world: u32, gunner: Victim) -> Option<Self> {
        engine.v212?;
        if !gunner.matches(engine, world, true) {
            return None;
        }
        let bot_gunners::GunMount::Ground(index) =
            engine.gun_of_bot(gunner.actor.index, gunner.generation)?
        else {
            return None;
        };
        Self::from_seat(engine, gunner, world, gunner.actor.team?, index, true)
    }

    fn from_seat<W: Write>(
        engine: &Engine<W>,
        gunner: Victim,
        world: u32,
        team: u8,
        index: u16,
        confirmed: bool,
    ) -> Option<Self> {
        let vehicle = engine.ground_runtime.as_ref()?.get(index)?;
        let mut drivers = engine
            .active
            .iter()
            .chain(engine.peers.values())
            .filter(|driver| {
                confirmed
                    && driver.reservation.world == world
                    && driver.team() == team
                    && driver.reservation.character.faction == vehicle.faction
                    && driver
                        .owner_fields
                        .state
                        .is_some_and(|state| state.state == 14)
                    && engine.ground_driver_authority(driver, index)
            });
        let driver = drivers.next().filter(|_| drivers.next().is_none());
        Some(Self {
            gunner,
            vehicle: vehicle.key,
            spawn_counter: vehicle.spawn_counter,
            driver: driver.map(|actor| Self::human(engine, actor)),
        })
    }
}

enum Source {
    Firearm(Victim),
    GroundPrimary(GroundCrew),
    Retained {
        index: u16,
        owner: FragOwner,
    },
    Rocket {
        index: u16,
        allocation: u64,
        team: u8,
    },
}

impl Source {
    fn matches<W: Write>(&self, engine: &Engine<W>, world: u32) -> bool {
        match *self {
            Self::Firearm(source) => source.matches(engine, world, true),
            Self::GroundPrimary(crew)
                if matches!(crew.gunner.actor.allocation, Allocation::Bot(_)) =>
            {
                GroundCrew::bot(engine, world, crew.gunner) == Some(crew)
            }
            Self::GroundPrimary(crew) => {
                engine
                    .active
                    .iter()
                    .chain(engine.peers.values())
                    .any(|gunner| {
                        gunner.reservation.world == world
                            && gunner.reservation.player == crew.gunner.actor.index
                            && GroundCrew::capture(engine, gunner) == Some(crew)
                    })
            }
            Self::Rocket {
                index,
                allocation,
                team,
            } => engine
                .active
                .iter()
                .chain(engine.peers.values())
                .any(|actor| {
                    actor.reservation.world == world
                        && actor.reservation.player == index
                        && actor.allocation_sequence == allocation
                        && actor.team() == team
                }),
            Self::Retained { index, owner } => engine
                .active
                .iter()
                .chain(engine.peers.values())
                .any(|actor| {
                    actor.reservation.world == world
                        && actor.reservation.player == index
                        && FragOwner::capture(actor) == owner
                }),
        }
    }
}

pub(crate) const XP_CAPABILITY: &str = "assist_rewards_v1";

pub(super) struct Plan {
    scope: (u32, u64),
    revision: u64,
    source: Source,
    victim: Victim,
    after: Option<Ledger>,
    awards: Vec<Award>,
}

impl Plan {
    pub(super) fn prepare<W: Write>(
        engine: &Engine<W>,
        world: u32,
        now: Duration,
        source: Fighter<'_>,
        target: Fighter<'_>,
        collapsed: bool,
    ) -> Option<Self> {
        let (actor, team) = source.current(engine, world)?;
        let identity = Source::Firearm(Victim {
            actor,
            generation: source.generation,
        });
        Self::prepare_hit(
            engine,
            world,
            now,
            (actor, team, identity),
            target,
            collapsed,
        )
    }

    /// The strike/gas collector has checked its retained reservation before
    /// setting this context. A bare last-attacker slot cannot prove ownership.
    pub(super) fn prepare_command<W: Write>(
        engine: &Engine<W>,
        world: u32,
        attacker: u32,
        now: Duration,
        target: Fighter<'_>,
        collapsed: bool,
    ) -> Option<Self> {
        engine.v212?;
        let (id, strike_world, team) = engine.active_ability_damage_team?;
        if (id, strike_world) != (attacker, world) {
            return None;
        }
        let owner = engine
            .active
            .iter()
            .chain(engine.peers.values())
            .find(|a| {
                a.reservation.world == world
                    && a.team() == team
                    && attacker == (0x0380_0000 | u32::from(a.reservation.player))
            })?;
        Self::prepare_retained_hit(
            engine,
            now,
            owner,
            FragOwner::capture(owner),
            target,
            collapsed,
        )
    }

    pub(super) fn prepare_bot_ground_primary<W: Write>(
        engine: &Engine<W>,
        world: u32,
        now: Duration,
        source: Fighter<'_>,
        target: Fighter<'_>,
        collapsed: bool,
    ) -> Option<Self> {
        let (actor, team) = source.current(engine, world)?;
        let crew = GroundCrew::bot(
            engine,
            world,
            Victim {
                actor,
                generation: source.generation,
            },
        )?;
        Self::prepare_hit(
            engine,
            world,
            now,
            (actor, team, Source::GroundPrimary(crew)),
            target,
            collapsed,
        )
    }

    pub(super) fn prepare_ground_primary<W: Write>(
        engine: &Engine<W>,
        gunner: &Active,
        victim: Fighter<'_>,
        now: Duration,
        collapsed: bool,
    ) -> Option<Self> {
        let crew = GroundCrew::capture(engine, gunner)?;
        Self::prepare_hit(
            engine,
            gunner.reservation.world,
            now,
            (
                crew.gunner.actor,
                gunner.team(),
                Source::GroundPrimary(crew),
            ),
            victim,
            collapsed,
        )
    }

    pub(super) fn prepare_retained_hit<W: Write>(
        engine: &Engine<W>,
        now: Duration,
        owner: &Active,
        binding: FragOwner,
        target: Fighter<'_>,
        collapsed: bool,
    ) -> Option<Self> {
        if FragOwner::capture(owner) != binding {
            return None;
        }
        let index = owner.reservation.player;
        let actor = Actor {
            index,
            allocation: Allocation::Human(binding.allocation),
            team: engine.v212.map(|_| binding.team),
        };
        // The queue retains doses owed to peers after its owner dies or respawns.
        Self::prepare_hit(
            engine,
            owner.reservation.world,
            now,
            (
                actor,
                binding.team,
                Source::Retained {
                    index,
                    owner: binding,
                },
            ),
            target,
            collapsed,
        )
    }

    pub(super) fn prepare_rocket<W: Write>(
        engine: &Engine<W>,
        source: &crate::hospital_rocket_runtime::LaunchSource,
        now: Duration,
        target: Fighter<'_>,
        collapsed: bool,
    ) -> Option<Self> {
        let identity = Source::Rocket {
            index: source.player,
            allocation: source.allocation_sequence,
            team: source.team,
        };
        if source.round != engine.round_number || !identity.matches(engine, source.world) {
            return None;
        }
        Self::prepare_hit(
            engine,
            source.world,
            now,
            (
                Actor {
                    index: source.player,
                    allocation: Allocation::Human(source.allocation_sequence),
                    team: engine.v212.map(|_| source.team),
                },
                source.team,
                identity,
            ),
            target,
            collapsed,
        )
    }

    fn prepare_hit<W: Write>(
        engine: &Engine<W>,
        world: u32,
        now: Duration,
        (killer, killer_team, source): (Actor, u8, Source),
        target: Fighter<'_>,
        collapsed: bool,
    ) -> Option<Self> {
        let rules = engine.firearm_assists.rules?;
        if engine.wire_profile.application_id() != rules.application_id
            || !engine.match_started
            || engine.match_terminal.is_some()
            || !engine.round_combat_allowed(now)
        {
            return None;
        }
        let (actor, victim_team) = target.current(engine, world)?;
        if killer.index == actor.index
            || (killer_team == victim_team && (!collapsed || engine.v212.is_some()))
        {
            return None;
        }
        let victim = Victim {
            actor,
            generation: target.generation,
        };
        let scope = (world, engine.round_number);
        let mut ledger = engine
            .firearm_assists
            .victims
            .get(&actor.index)
            .filter(|(key, _)| engine.firearm_assists.scope == Some(scope) && *key == victim)
            .map(|(_, rows)| rows.clone())
            .unwrap_or_default();
        // Duration's whole-millisecond range plus any u32 timeout fits in u128.
        let now_ms = now.as_millis();
        if killer_team != victim_team {
            let expiry = now_ms + u128::from(rules.assist_timeout_ms);
            ledger.remember(killer, expiry);
            if let Source::GroundPrimary(crew) = source
                && let Some(driver) = crew.driver
            {
                ledger.remember(driver.actor, expiry);
            }
        }
        let awards = if collapsed {
            ledger
                .eligible(killer, now_ms)
                .filter_map(|actor| Self::award(engine, world, actor))
                .collect()
        } else {
            Vec::new()
        };
        Some(Self {
            scope,
            revision: engine.firearm_assists.revision,
            source,
            victim,
            after: (!collapsed).then_some(ledger),
            awards,
        })
    }

    fn award<W: Write>(engine: &Engine<W>, world: u32, actor: Actor) -> Option<Award> {
        let (reservation, before) = match actor.allocation {
            Allocation::Human(sequence) => {
                let human = engine
                    .active
                    .iter()
                    .chain(engine.peers.values())
                    .find(|human| {
                        human.reservation.world == world
                            && human.reservation.player == actor.index
                            && human.allocation_sequence == sequence
                            && actor.team.is_none_or(|team| team == human.team())
                    })?;
                (
                    Some(human.reservation.id.clone()),
                    human.reward_statistics.get(&STAT).copied().unwrap_or(0),
                )
            }
            Allocation::Bot(allocation) => {
                let bot = engine.bot_registry.bots.get(&actor.index).filter(|bot| {
                    bot.allocation_generation == allocation
                        && actor
                            .team
                            .is_none_or(|team| team == bot.target.squad.team())
                })?;
                (None, bot.firearm_kd.assists)
            }
        };
        Some(Award {
            actor,
            reservation,
            before,
            after: before.saturating_add(1),
        })
    }

    pub(super) fn humans(&self) -> impl Iterator<Item = &str> {
        self.awards
            .iter()
            .filter_map(|award| award.reservation.as_deref())
    }

    pub(super) fn stage<W: Write>(
        self,
        engine: &Engine<W>,
        position: Option<[f32; 3]>,
        audit: &mut Value,
    ) -> Result<Settlement, &'static str> {
        self.check_before_record(engine)?;
        let statistics = events::plan_bot_firearm_assists(engine, &self, position)?;
        statistics.validate()?;
        audit["assists"] = json!(self.audit());
        audit["assist_settlement"] = statistics.audit();
        Ok(Settlement {
            plan: self,
            statistics,
        })
    }

    pub(super) fn rewards<W: Write>(
        &self,
        engine: &Engine<W>,
        victim_position: Option<[f32; 3]>,
        frame: crate::frago::Frame<'_>,
    ) -> Vec<crate::progression::RewardEvent> {
        self.humans()
            .filter_map(|reservation| {
                let actor = engine
                    .active
                    .iter()
                    .chain(engine.peers.values())
                    .find(|actor| actor.reservation.id == reservation)?;
                if actor.wire_profile.application_id() != 20231
                    || actor.reservation.character.assist_rewards_enabled != Some(true)
                {
                    return None;
                }
                let recipient = crate::progression::RewardRecipient::from_active(actor)?;
                let victim = self.victim;
                let identity = format!(
                    "human-assist-v1-{}-{}-{}-{}",
                    actor.reservation.id, engine.sequence, victim.actor.index, victim.generation
                );
                Some(engine.frago_combat_reward(
                    recipient.event(identity, crate::progression::RewardKind::EnemyKillAssist, 1),
                    actor,
                    victim_position,
                    frame,
                ))
            })
            .collect()
    }

    pub(super) fn audit(&self) -> Vec<Value> {
        self.awards
            .iter()
            .map(|award| {
                json!({
                    "player_id": award.actor.index,
                    "victim_player_id": self.victim.actor.index,
                    "before": award.before,
                    "after": award.after,
                })
            })
            .collect()
    }

    fn current<W: Write>(&self, engine: &Engine<W>, victim_alive: bool) -> bool {
        let (world, round) = self.scope;
        engine.round_number == round
            && engine.firearm_assists.revision == self.revision
            && engine
                .active
                .iter()
                .chain(engine.peers.values())
                .any(|actor| actor.reservation.world == world)
            && self.source.matches(engine, world)
            && self.victim.matches(engine, world, victim_alive)
    }

    pub(super) fn check_before_record<W: Write>(
        &self,
        engine: &Engine<W>,
    ) -> Result<(), &'static str> {
        if !self.current(engine, true)
            || self.awards.iter().any(|award| {
                Self::award(engine, self.scope.0, award.actor)
                    .is_none_or(|current| current.before != award.before)
            })
        {
            return Err("stale_firearm_assist_plan");
        }
        Ok(())
    }

    /// Called after the enclosing damage record and installed damage. Human
    /// awards use the event's staged ordinary statistic publication.
    pub(super) fn install<W: Write>(self, engine: &mut Engine<W>) -> Result<(), &'static str> {
        if !self.current(engine, self.after.is_some())
            || self.awards.iter().any(|award| {
                Self::award(engine, self.scope.0, award.actor).is_none_or(|current| {
                    award.reservation.is_none() && current.before != award.before
                })
            })
        {
            return Err("stale_firearm_assist_plan");
        }
        let state = &mut engine.firearm_assists;
        if state.scope != Some(self.scope) {
            state.clear_round();
            state.scope = Some(self.scope);
        }
        if let Some(after) = self.after {
            state
                .victims
                .insert(self.victim.actor.index, (self.victim, after));
            state.advance();
        } else {
            state.forget_victim(self.victim.actor.index);
        }
        for award in self.awards {
            match award.actor.allocation {
                Allocation::Human(allocation) => {
                    engine.queue_human_firearm_assist(award.actor.index, allocation, self.scope.0)
                }
                Allocation::Bot(_) => {
                    engine
                        .bot_registry
                        .bots
                        .get_mut(&award.actor.index)
                        .expect("validated current bot assist contributor")
                        .firearm_kd
                        .assists = award.after;
                }
            }
        }
        Ok(())
    }
}

/// A detached damage callback commits both halves on its owned candidate.
pub(super) struct Settlement {
    plan: Plan,
    statistics: events::CharacterEffectConsequences,
}
impl Settlement {
    pub(super) fn commit<W: Write>(
        self,
        engine: &mut Engine<W>,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        self.plan.install(engine)?;
        Ok(self.statistics.commit(engine))
    }
}

impl<W: Write> Engine<W> {
    pub fn with_firearm_assist_rules(mut self, rules: Rules) -> Result<Self, &'static str> {
        rules.validate()?;
        if self.wire_profile.application_id() != rules.application_id {
            return Err("firearm_assist_rules_application_mismatch");
        }
        self.firearm_assists.clear_round();
        self.firearm_assists.rules = Some(rules);
        self.firearm_assists.advance();
        Ok(self)
    }

    /// Detached world damage candidates reach this only after their outer record.
    pub(super) fn prune_firearm_assist_victims(&mut self, now: Duration) {
        let Some((world, round)) = self.firearm_assists.scope else {
            return;
        };
        if round != self.round_number {
            self.firearm_assists.clear_round();
            return;
        }
        if self.firearm_assists.victims.is_empty() {
            return;
        }
        // Settlement checks identity and inclusive deadlines independently of cleanup.
        // Keep the legacy protocol's per-event identity checks unchanged.
        let now_ms = now.as_millis();
        if self.v212.is_some() {
            if now_ms < self.firearm_assists.next_victim_prune_ms {
                return;
            }
            self.firearm_assists.next_victim_prune_ms = now_ms + VICTIM_PRUNE_INTERVAL_MS;
        }
        let mut victims = std::mem::take(&mut self.firearm_assists.victims);
        let original_len = victims.len();
        let mut expired = false;
        victims.retain(|_, (victim, ledger)| {
            if self.v212.is_some() {
                for slot in &mut ledger.0 {
                    if slot.take_if(|entry| entry.expiry_ms < now_ms).is_some() {
                        expired = true;
                    }
                }
                if ledger.0.iter().all(Option::is_none) {
                    return false;
                }
            }
            victim.matches(self, world, true)
        });
        if expired || victims.len() != original_len {
            self.firearm_assists.advance();
        }
        self.firearm_assists.victims = victims;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v212_assist_rejects_incomplete_and_cross_protocol_rules() {
        let mut rules = Rules::synthetic_1793();
        assert!(rules.validate().is_ok());
        rules.v212.as_mut().unwrap().protocol = 1740;
        assert!(rules.validate().is_err());
        rules.v212 = None;
        assert!(rules.validate().is_err());
        let mut legacy = Rules::synthetic_1793();
        legacy.schema_version = 1;
        assert!(legacy.validate().is_err());
    }

    fn bot(index: u16) -> Actor {
        Actor {
            index,
            allocation: Allocation::Bot(1),
            team: None,
        }
    }

    #[test]
    fn v212_assist_pruning_is_rate_limited_and_keeps_credit_through_expiry() {
        let mut engine = crate::human_kill_reward_tests::fixture()
            .with_firearm_assist_rules(Rules::synthetic_1793())
            .unwrap();
        engine.v212 = Some(protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            Default::default(),
        ));
        let human = engine.active.as_ref().unwrap();
        let victim = GroundCrew::human(&engine, human);
        let slot = victim.actor.index;
        let mut ledger = Ledger::default();
        ledger.remember(bot(2), 999);
        ledger.remember(bot(3), 1000);
        ledger.remember(bot(4), 2000);
        engine.firearm_assists.scope = Some((human.reservation.world, engine.round_number));
        engine
            .firearm_assists
            .victims
            .insert(slot, (victim, ledger));
        let revision = engine.firearm_assists.revision();

        engine.prune_firearm_assist_victims(Duration::from_millis(1000));
        let remaining = &engine.firearm_assists.victims[&slot].1;
        assert_eq!(remaining.0.iter().flatten().count(), 2);
        assert_eq!(
            remaining.eligible(bot(5), 1000).collect::<Vec<_>>(),
            [bot(3), bot(4)]
        );
        assert_eq!(engine.firearm_assists.revision(), revision + 1);

        // Between sweeps an expired row cannot earn credit or cause another scan.
        engine.prune_firearm_assist_victims(Duration::from_millis(1999));
        let remaining = &engine.firearm_assists.victims[&slot].1;
        assert_eq!(remaining.0.iter().flatten().count(), 2);
        assert_eq!(
            remaining.eligible(bot(5), 1999).collect::<Vec<_>>(),
            [bot(4)]
        );
        assert_eq!(engine.firearm_assists.revision(), revision + 1);

        engine.prune_firearm_assist_victims(Duration::from_millis(2000));
        let remaining = &engine.firearm_assists.victims[&slot].1;
        assert_eq!(remaining.0.iter().flatten().count(), 1);
        assert_eq!(
            remaining.eligible(bot(5), 2000).collect::<Vec<_>>(),
            [bot(4)]
        );
        engine.prune_firearm_assist_victims(Duration::from_millis(3000));
        assert!(engine.firearm_assists.victims.is_empty());
    }

    #[test]
    fn lethal_sixth_contributor_replaces_first_on_expiry_tie_before_awarding() {
        let mut ledger = Ledger::default();
        for index in 1..=5 {
            ledger.remember(bot(index), 41);
        }
        ledger.remember(bot(6), 42);
        let awarded: Vec<_> = ledger
            .eligible(bot(6), 41)
            .map(|actor| actor.index)
            .collect();
        assert_eq!(awarded, [2, 3, 4, 5]);
        assert_eq!(ledger.eligible(bot(6), 42).count(), 0);
    }

    #[test]
    fn refresh_changes_expiry_without_claiming_another_slot() {
        let mut ledger = Ledger::default();
        for index in 1..=5 {
            ledger.remember(bot(index), 41);
        }
        ledger.remember(bot(1), 42);
        ledger.remember(bot(6), 42);
        let awarded: Vec<_> = ledger
            .eligible(bot(6), 41)
            .map(|actor| actor.index)
            .collect();
        assert_eq!(awarded, [1, 3, 4, 5]);
        assert_eq!(ledger.eligible(bot(6), 42).collect::<Vec<_>>(), [bot(1)]);
    }

    #[test]
    fn new_hit_from_replacement_slot_starts_its_own_credit_in_same_lane() {
        let mut ledger = Ledger::default();
        for index in 1..=5 {
            ledger.remember(bot(index), 41);
        }
        let replacement = Actor {
            index: 3,
            allocation: Allocation::Human(9),
            team: None,
        };
        ledger.remember(replacement, 42);
        let awarded: Vec<_> = ledger.eligible(bot(6), 41).collect();
        assert_eq!(awarded, [bot(1), bot(2), replacement, bot(4), bot(5)]);
    }
}
