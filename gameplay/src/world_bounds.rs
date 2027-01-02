//! Deaths for leaving the world or the team's map border
//! (docs/retail-v212-integration.md, "Leaving the world" and "Crossing the map
//! border").
//!
//! The 2.12 server settings give every map the same kill box: a character
//! below -300 m, or outside the 0-2048 m world square, takes 1000 damage of
//! type 1 from itself. That is what Kill Self does, so a death here is
//! published, counted and followed by a respawn exactly like one.
//!
//! The border is a flat X/Z outline per team, on maps whose profile brings one
//! (`map_border`): a human outside its own team's outline takes the same 1000
//! damage as an explosion. Bots are judged only when the switch says so,
//! because their routes do not know the borders.
//!
//! Who is judged, each world tick:
//!
//! - Living humans on foot or under a parachute, at the last position their
//!   own client reported. A position the server chose (a spawn, a vehicle
//!   exit, a correction) is never judged; the client's next report is.
//! - Living bots that are not in a seat, at their simulated position.
//!
//! Who is not: anyone in a seat (vehicle, helicopter insertion or bunker),
//! because the vehicle places them and they can always get out, after which
//! they are on foot; anyone downed or dead, or not in the match yet (loading,
//! on the deploy screen or waiting to spawn); and everyone once the round has
//! ended.
//!
//! The owner reports of a life's first moments may still have been sent by
//! the previous one, whose body can lie, or keep falling, outside. A life is
//! therefore judged only once its client has reported a position inside, or
//! after [`SPAWN_GRACE`].
use crate::*;
use replication::CharacterDamage;

/// How long a new life may be reported outside before its first report inside.
pub(crate) const SPAWN_GRACE: Duration = Duration::from_secs(3);

/// Heights below this kill.
const MINIMUM_Y: f64 = -300.;
/// The world square's side: X and Z run from 0 to this.
const WORLD_SIDE: f64 = 2048.;

/// Whether a position is outside the kill box.
fn outside_kill_box([x, y, z]: [f64; 3]) -> bool {
    y < MINIMUM_Y || !(0. ..=WORLD_SIDE).contains(&x) || !(0. ..=WORLD_SIDE).contains(&z)
}

/// Which rule a character broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    KillBox,
    MapBorder,
}
impl Cause {
    fn name(self) -> &'static str {
        match self {
            Self::KillBox => "kill_box",
            Self::MapBorder => "map_border",
        }
    }
    /// The terminal damage model. The attacker is always the victim.
    fn damage(self, character_id: u32, health: u16) -> Result<CharacterDamage, &'static str> {
        match self {
            Self::KillBox => damage::ResolvedDamage::kill_self(character_id, health),
            Self::MapBorder => damage::ResolvedDamage::terminal_self(
                character_id,
                health,
                damage::DamageKind::Explosive,
            ),
        }
    }
    /// The damage source type named by the death notice.
    fn source_type(self) -> u32 {
        match self {
            // Kill Self's own source.
            Self::KillBox => 0,
            // The border's own source, as the 2.12 server names it.
            Self::MapBorder => 8,
        }
    }
}
/// Whether a human's current life has been reported inside yet.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Watch {
    life: Option<(u64, u32)>,
    since: Duration,
    entered: bool,
}
impl Watch {
    /// Takes this tick's look at a living human. `outside` is `None` when
    /// there is no client-reported position to judge. Returns whether the
    /// character dies.
    fn observe(
        &mut self,
        round: u64,
        generation: u32,
        outside: Option<bool>,
        now: Duration,
    ) -> bool {
        if self.life != Some((round, generation)) {
            *self = Self {
                life: Some((round, generation)),
                since: now,
                entered: false,
            };
        }
        match outside {
            None => false,
            Some(false) => {
                self.entered = true;
                false
            }
            Some(true) => self.entered || now.saturating_sub(self.since) >= SPAWN_GRACE,
        }
    }
}

/// A character this tick kills.
struct Victim {
    /// `None` for a bot.
    reservation: Option<String>,
    index: u16,
    team: u8,
    generation: u32,
    health: u16,
    position: [f64; 3],
    cause: Cause,
}

impl<W: Write> Engine<W> {
    /// Kills every character outside the world or its team's border. One look
    /// at a stored position per character; only a death records or publishes
    /// anything.
    pub(crate) fn tick_world_bounds(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        use protocol_v212::live::MapBorderRule;
        let Some(config) = self.v212.map(|dialect| dialect.config()) else {
            return Ok(Vec::new());
        };
        let border = self.map_border.clone();
        let border_for = |judged: bool| border.as_deref().filter(|_| judged);
        let human_border = border_for(config.map_border != MapBorderRule::Off);
        let bot_border = border_for(config.map_border == MapBorderRule::Everyone);
        if !config.kill_box && human_border.is_none()
            || self.match_terminal.is_some()
            || !self.round_combat_allowed(now)
        {
            return Ok(Vec::new());
        }
        // Without a human there is no world to publish to; bots wait.
        let Some(world) = self
            .active
            .iter()
            .chain(self.peers.values())
            .map(|actor| actor.reservation.world)
            .next()
        else {
            return Ok(Vec::new());
        };
        let cause = |[x, y, z]: [f64; 3], team, border: Option<&map_border::Borders>| {
            if config.kill_box && outside_kill_box([x, y, z]) {
                Some(Cause::KillBox)
            } else {
                border
                    .is_some_and(|border| border.outside(team, x, z))
                    .then_some(Cause::MapBorder)
            }
        };
        let round = self.round_number;
        let mut victims = Vec::new();
        for actor in self.active.iter_mut().chain(self.peers.values_mut()) {
            let CharacterLife::Alive {
                generation,
                health_quarter_points: health,
            } = actor.life
            else {
                continue;
            };
            if !actor.ready_for_updates || !actor.entered_game || actor.initial_objects.is_none() {
                continue;
            }
            let reported = actor
                .tracking
                .sample
                .filter(|sample| {
                    !actor.is_mounted()
                        && matches!(
                            sample.origin,
                            player_tracking::PositionOrigin::ClientReported
                        )
                })
                .map(|sample| [sample.position.x, sample.position.y, sample.position.z])
                .map(|position| position.map(f64::from));
            let team = actor.team();
            let broken = reported.map(|position| (position, cause(position, team, human_border)));
            let dies = actor.bounds_watch.observe(
                round,
                generation,
                broken.map(|(_, cause)| cause.is_some()),
                now,
            );
            if dies && let Some((position, Some(cause))) = broken {
                victims.push(Victim {
                    reservation: Some(actor.reservation.id.clone()),
                    index: actor.reservation.player,
                    team,
                    generation,
                    health,
                    position,
                    cause,
                });
            }
        }
        for (&index, bot) in &self.bot_registry.bots {
            let Some(runtime) = bot.target.runtime else {
                continue;
            };
            if bot.health == 0
                || bot.seated()
                || matches!(runtime.phase, development_target::BotPhase::Dead)
            {
                continue;
            }
            let position = runtime.physical_position();
            let team = bot.target.squad.team();
            if let Some(cause) = cause(position, team, bot_border) {
                victims.push(Victim {
                    reservation: None,
                    index,
                    team,
                    generation: runtime.generation,
                    health: bot.health,
                    position,
                    cause,
                });
            }
        }
        let mut messages = Vec::new();
        for victim in victims {
            messages.extend(self.kill_out_of_bounds(world, victim, now, wall)?);
        }
        Ok(messages)
    }

    /// One self-inflicted terminal death: planned whole, recorded, committed.
    fn kill_out_of_bounds(
        &mut self,
        world: u32,
        victim: Victim,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let Victim {
            reservation,
            index,
            team,
            generation,
            health,
            position,
            cause,
        } = victim;
        let character_id = 0x0380_0000 | u32::from(index);
        let damage = cause.damage(character_id, health)?;
        let packets = self.character_packets(self.character_damage_update(
            2,
            now.as_millis() as u32,
            index,
            damage,
            true,
        ))?;
        let notice = self.plan_out_of_bounds_death(world, index, cause.source_type())?;
        // A human's death and suicide; a bot has only the death.
        let mut statistics = None;
        let mut bot_death = None;
        if reservation.is_some() {
            statistics = Some(events::plan_character_effect_consequences(
                self,
                events::CharacterEffectInput {
                    world,
                    victim_id: index,
                    generation,
                    attacker: character_id,
                    damage,
                    life: Some(CharacterLife::AwaitingRespawn { generation }),
                    now,
                },
            )?);
        } else {
            bot_death = Some(bot_firearm_kd::Plan::prepare(
                self,
                world,
                None,
                Some(bot_firearm_kd::Life {
                    index,
                    generation,
                    team,
                    health,
                }),
            )?);
        }
        self.record(
            json!({"op":"out_of_bounds_death","cause":cause.name(),
                "timestamp_ms":now.as_millis() as u64,"reservation_id":reservation,
                "object_index":index,"team":team,"generation":generation,
                "position":position,"health_before_quarter_points":health,
                "death_notice":notice.as_ref().map(|notice| notice.audit())}),
            wall,
        )?;
        if let Some(id) = &reservation {
            let actor = self
                .active
                .as_mut()
                .filter(|actor| actor.reservation.id == *id)
                .or_else(|| self.peers.get_mut(id))
                .ok_or("stale_out_of_bounds_death")?;
            actor.apply_peer_damage(generation, damage, now)?;
            actor
                .grenade_damage
                .retain(|hit| hit.target_character_id != character_id);
            self.broadcast_character_packets(packets);
        } else {
            self.commit_bot_damage(index, generation, damage, now)?;
            self.broadcast_bot_state_packet(index, packets.shared().clone());
        }
        if let Some(plan) = bot_death {
            plan.install(self)?;
        }
        if let Some(notice) = notice {
            notice.commit(self);
        }
        self.prune_firearm_assist_victims(now);
        Ok(statistics.map_or_else(Vec::new, |plan| plan.commit(self)))
    }
}

#[cfg(test)]
#[path = "world_bounds_tests.rs"]
mod tests;
