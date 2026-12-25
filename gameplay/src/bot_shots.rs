//! What a bot's shot does, whichever gun it came from.
//!
//! The caller picks the target, aims, fires and writes the record of the shot.
//! [`Engine::plan_bot_shot`] works out everything a hit changes and adds it to
//! that record without changing anything; [`Engine::commit_bot_shot`] makes
//! the change once the record is written.
use crate::{
    bot_firearms::{Actor, Life},
    *,
};

/// A shot that hit.
pub(super) struct BotShot {
    pub shooter: Actor,
    pub weapon: death_notifications::Weapon,
    pub target: Actor,
    /// Where it hit: the location `amount` and `resolved` were worked out for.
    /// The death notice names it.
    pub location: u8,
    /// The damage, and the target's state after it (None: it changes nothing),
    /// as `damage::resolve_character_hit` gives them.
    pub amount: f32,
    pub resolved: Option<replication::CharacterDamage>,
}

/// Everything a hit changes, worked out but not changed.
pub(super) struct PlannedBotShot {
    target: Actor,
    damage: Option<PlannedDamage>,
    assists: Option<firearm_assists::Plan>,
    assist_statistics: Option<events::CharacterEffectConsequences>,
}

struct PlannedDamage {
    damage: replication::CharacterDamage,
    human_life: Option<CharacterLife>,
    bot_downed: Option<incapacitation::Downed>,
    death_notification: Option<death_notifications::Plan>,
    bot_kd: Option<bot_firearm_kd::Plan>,
    human_death: Option<events::BotKilledHuman>,
    /// The victim's update, for the clients.
    packet: Vec<u8>,
}

impl PlannedBotShot {
    pub(super) fn check_before_record<W: Write>(
        &self,
        engine: &Engine<W>,
    ) -> Result<(), &'static str> {
        if let Some(assists) = &self.assists {
            assists.check_before_record(engine)?;
        }
        Ok(())
    }
}

impl<W: Write> Engine<W> {
    /// People who can be shot: on foot, alive, in this world.
    pub(super) fn bot_shot_actors(
        &self,
        world: u32,
        now: Duration,
    ) -> Result<Vec<Actor>, &'static str> {
        let catalog = self.item_catalog.retail_combat()?;
        let leadership = self.plan_leadership(now)?;
        let mut actors = Vec::new();
        for a in self.active.iter().chain(self.peers.values()).filter(|a| {
            a.reservation.world == world && a.entered_game && a.ready_for_updates && !a.is_mounted()
        }) {
            let CharacterLife::Alive {
                generation,
                health_quarter_points,
            } = a.life
            else {
                continue;
            };
            let Some(sample) = a.tracking.sample else {
                continue;
            };
            let kit = a.equipped_loadout();
            let armor = kit
                .and_then(|k| armor::ArmorProfile::from_retail_loadout(&k, catalog).ok())
                .map(|p| p.with_modifiers(&leadership.modifiers(a)));
            actors.push(Actor {
                life: Life {
                    id: a.reservation.player,
                    generation,
                    reservation: Some(a.reservation.id.clone()),
                },
                team: a.team(),
                feet: [
                    sample.position.x.into(),
                    sample.position.y.into(),
                    sample.position.z.into(),
                ],
                height: bot_physics::stance_height(
                    self.bot_movement_body(),
                    bot_physics::Stance::Standing,
                ),
                health: health_quarter_points,
                armor,
            });
        }
        for (&id, bot) in &self.bot_registry.bots {
            let r = bot.target.runtime.unwrap();
            // No bot aims at one under its parachute (bot_parachute), nor at
            // one in a seat, like the mounted players above.
            if bot.health == 0 || bot.descent.is_some() || bot.seated() {
                continue;
            }
            actors.push(Actor {
                life: Life {
                    id,
                    generation: r.generation,
                    reservation: None,
                },
                team: bot.target.squad.team(),
                feet: r.physical_position(),
                height: self.bot_cover.body_height(id, self.bot_movement_body()),
                health: bot.health,
                armor: armor::ArmorProfile::from_retail_loadout(&bot.target.loadout, catalog).ok(),
            });
        }
        Ok(actors)
    }

    /// Whether the bot sits at a bunker's gun and holds its grant.
    fn bot_mans_a_turret(&self, life: &Life) -> bool {
        self.bot_registry
            .bots
            .get(&life.id)
            .and_then(|bot| bot.seat)
            .is_some_and(|held| {
                matches!(held.seat, seated_death::SeatIdentity::Bunker { index: Some(index), seat: 0 }
                    if self.hospital_turret(index)
                        .is_some_and(|turret| turret.bot_grant(life.id, life.generation)))
            })
    }

    /// Work out what a hit changes. The assists and statistics go into
    /// `receipt`, the caller's record of the shot, and the records that follow
    /// it into `more`.
    ///
    /// The caller makes sure of these; each is an error here, and an error in a
    /// tick stops the world:
    /// - the match has started and has not ended;
    /// - `shooter` has the generation, team and health the bot has now, and
    ///   lives (a bot in a seat is not among [`Engine::bot_shot_actors`]);
    /// - `target` is from [`Engine::bot_shot_actors`] of this tick, with every
    ///   hit since then applied by [`Engine::commit_bot_shot`];
    /// - a shooter with [`death_notifications::Weapon::MountedPrimary`] sits
    ///   at a turret's gun and holds its grant.
    pub(super) fn plan_bot_shot(
        &self,
        world: u32,
        shot: BotShot,
        receipt: &mut Value,
        more: &mut Vec<Value>,
        now: Duration,
    ) -> Result<PlannedBotShot, &'static str> {
        let BotShot {
            shooter,
            weapon,
            target,
            location,
            amount,
            resolved,
        } = shot;
        // Without the grant the death notice would be left out in silence.
        if matches!(weapon, death_notifications::Weapon::MountedPrimary(_))
            && !self.bot_mans_a_turret(&shooter.life)
        {
            return Err("bot_shot_requires_a_turret_grant");
        }
        let mut firearm_assists = None;
        let mut assist_statistics = None;
        if let Some(assists) = firearm_assists::Plan::prepare(
            self,
            world,
            now,
            firearm_assists::Fighter {
                index: shooter.life.id,
                reservation: None,
                generation: shooter.life.generation,
            },
            firearm_assists::Fighter {
                index: target.life.id,
                reservation: target.life.reservation.as_deref(),
                generation: target.life.generation,
            },
            resolved.is_some_and(|damage| damage.health_quarter_points == 0),
        ) {
            receipt["firearm_assists"] = json!(assists.audit());
            if assists.humans().next().is_some() {
                let staged = events::plan_bot_firearm_assists(
                    self,
                    &assists,
                    Some(target.feet.map(|value| value as f32)),
                )?;
                staged.validate(self)?;
                receipt["assist_settlement"] = staged.audit();
                assist_statistics = Some(staged);
            }
            firearm_assists = Some(assists);
        }
        let mut planned = None;
        if let Some(mut damage) = resolved {
            let mut human_life = None;
            let mut human_death = None;
            let mut bot_downed = None;
            let mut bot_kd = None;
            if target.life.reservation.is_none() {
                let (model, downed) = self.plan_bot_damage(target.life.id, amount, damage, now)?;
                damage = model;
                bot_downed = downed;
                if downed.is_some() {
                    receipt["target_downed"] = json!(true);
                }
            }
            if let Some(reservation) = &target.life.reservation {
                let victim = self
                    .active
                    .iter()
                    .chain(self.peers.values())
                    .find(|a| {
                        a.reservation.id == *reservation && a.reservation.world == world
                            && a.reservation.player == target.life.id && a.team() == target.team
                            && matches!(a.life, CharacterLife::Alive {generation, health_quarter_points}
                                if generation == target.life.generation && health_quarter_points == target.health && health_quarter_points > 0)
                    })
                    .ok_or("stale_bot_firearm_target")?;
                let (model, life) = self.plan_human_damage(victim, amount, damage, now)?;
                damage = model;
                human_life = Some(life);
                more.push(json!({"op":"bot_firearm_lifecycle_planned","reservation_id":reservation,"life":format!("{life:?}"),"conditions":damage.conditions}));
                if damage.health_quarter_points == 0 {
                    for removal in victim.projectile_replicas.clone().take_all_removals() {
                        removal.encode_with_profile(
                            1,
                            now.as_millis() as u32,
                            victim.wire_profile,
                        )?;
                    }
                    human_death = Some(events::plan_bot_killed_human(
                        self,
                        victim,
                        target.life.generation,
                    )?);
                }
            }
            let death_notification = self.plan_weapon_death(
                world,
                shooter.life.id,
                target.life.id,
                weapon,
                location,
                damage,
            )?;
            if let Some(plan) = &death_notification {
                more.push(json!({"op":"bot_firearm_death_planned","timestamp_ms":now.as_millis() as u64,"notification":plan.audit()}));
            }
            if damage.health_quarter_points == 0 {
                let plan = bot_firearm_kd::Plan::prepare(
                    self,
                    world,
                    (shooter.team != target.team).then(|| shooter.bot_stat_life()),
                    target
                        .life
                        .reservation
                        .is_none()
                        .then(|| target.bot_stat_life()),
                )?;
                receipt["bot_firearm_kd"] = json!(plan.audit());
                bot_kd = Some(plan);
            }
            let packet = self
                .character_damage_update(
                    2,
                    now.as_millis() as u32,
                    target.life.id,
                    damage,
                    damage.health_quarter_points == 0,
                )
                .encode_with_profile(self.wire_profile)?;
            planned = Some(PlannedDamage {
                damage,
                human_life,
                bot_downed,
                death_notification,
                bot_kd,
                human_death,
                packet,
            });
        }
        Ok(PlannedBotShot {
            target,
            damage: planned,
            assists: firearm_assists,
            assist_statistics,
        })
    }

    /// Install a planned hit once its record is written: health, death,
    /// statistics and assists, and the victim's health in `actors` for the
    /// next shooter. Returns the victim's update, if the hit changed it.
    pub(super) fn commit_bot_shot(
        &mut self,
        plan: PlannedBotShot,
        actors: &mut [Actor],
        messages: &mut Vec<OutboundMessage>,
        now: Duration,
    ) -> Result<Option<Vec<u8>>, &'static str> {
        let PlannedBotShot {
            target,
            damage: planned,
            assists,
            assist_statistics,
        } = plan;
        let packet = if let Some(PlannedDamage {
            damage,
            human_life,
            bot_downed,
            death_notification,
            bot_kd,
            human_death,
            packet,
        }) = planned
        {
            if let Some(reservation) = &target.life.reservation {
                if let Some(plan) = death_notification {
                    self.commit_weapon_death(plan, damage, None, now)?;
                } else {
                    let victim = self
                        .active
                        .as_mut()
                        .filter(|a| a.reservation.id == *reservation)
                        .or_else(|| self.peers.get_mut(reservation))
                        .ok_or("stale_bot_firearm_target")?;
                    victim.apply_peer_damage(target.life.generation, damage, now)?;
                }
                if let Some(life) = human_life {
                    let victim = self
                        .active
                        .as_mut()
                        .filter(|a| a.reservation.id == *reservation)
                        .or_else(|| self.peers.get_mut(reservation))
                        .ok_or("stale_bot_firearm_target")?;
                    victim.life = life;
                }
            } else if let Some(plan) = death_notification {
                self.commit_weapon_death(plan, damage, bot_downed, now)?;
            } else {
                self.commit_planned_bot_damage(
                    target.life.id,
                    target.life.generation,
                    damage,
                    bot_downed,
                    now,
                )?;
            }
            if let Some(kd) = bot_kd {
                kd.install(self)?;
            }
            if let Some(death) = human_death {
                messages.extend(death.install(self)?);
            }
            if let Some(actor) = actors.iter_mut().find(|a| a.life == target.life) {
                actor.health = damage.health_quarter_points;
            }
            Some(packet)
        } else {
            None
        };
        if let Some(assists) = assists {
            assists.install(self)?;
        }
        if let Some(statistics) = assist_statistics {
            messages.extend(statistics.commit(self));
        }
        Ok(packet)
    }
}

#[cfg(test)]
#[path = "bot_shots_tests.rs"]
pub(crate) mod tests;
