//! Ground-vehicle impact reports (`0x020d`) from the driving client.
//!
//! The driver's client names its vehicle and the character it touched. The
//! server checks that the sender is that vehicle's current driver, finds the
//! character, and applies the damage of `crate::vehicle_collision::Rules` as
//! ordinary typed damage: ExternalKinetic, at hit location 0, through the
//! victim's armor, friendly-fire base and owned modifiers, attributed to the
//! driver with the vehicle as its source object.
//!
//! The damage itself is [`plan_impact`], which a bot's vehicle uses too
//! (`crate::vehicle_contacts`).
use super::*;
use crate::vehicle_collision::{ReportKind, VehicleReport, closing_speed};

/// A character on foot that the vehicle can hit: a human in this world or a
/// registered bot.
pub(crate) enum Victim<'a> {
    Human(&'a Active),
    Bot(bot_registry::BotCombatSnapshot),
}
impl<'a> Victim<'a> {
    /// The living or downed character `defender`, if it is on foot.
    pub(crate) fn find<W: Write>(
        engine: &'a Engine<W>,
        world: u32,
        defender: u32,
        now: Duration,
    ) -> Option<Self> {
        engine
            .active
            .iter()
            .chain(engine.peers.values())
            .find(|peer| {
                0x0380_0000 | u32::from(peer.reservation.player) == defender
                    && peer.reservation.world == world
                    && on_foot_in_the_world(peer)
            })
            .map(Self::Human)
            .or_else(|| {
                engine
                    .bot_combat_snapshots()
                    .into_iter()
                    .find(|bot| {
                        engine.is_registry_bot(bot.object_index)
                            && 0x0380_0000 | u32::from(bot.object_index) == defender
                            && (bot.health_quarter_points > 0
                                || engine.bot_revivable(bot.object_index, now).is_some())
                    })
                    .map(Self::Bot)
            })
    }

    fn index(&self) -> u16 {
        match self {
            Self::Human(peer) => peer.reservation.player,
            Self::Bot(bot) => bot.object_index,
        }
    }

    pub(crate) fn team(&self) -> u8 {
        match self {
            Self::Human(peer) => peer.team(),
            Self::Bot(bot) => bot.team,
        }
    }

    /// The life it is in and its health, 0 while downed.
    pub(crate) fn life(&self) -> Option<(u32, u16)> {
        match self {
            Self::Human(peer) => peer.life.damage_health(),
            Self::Bot(bot) => Some((bot.generation, bot.health_quarter_points)),
        }
    }

    /// Alive and not downed.
    fn standing(&self) -> bool {
        match self {
            Self::Human(peer) => peer.life.is_alive(),
            Self::Bot(bot) => bot.health_quarter_points > 0,
        }
    }
}

/// Whether a vehicle can hit this player: on foot, alive or downed.
pub(crate) fn on_foot_in_the_world(player: &Active) -> bool {
    player.ready_for_updates
        && player.entered_game
        && !player.is_mounted()
        && player.life.damage_health().is_some()
}

/// The vehicle's side of an impact, its driver already checked.
pub(crate) struct Source {
    pub kind: ReportKind,
    pub vehicle: u16,
    pub vehicle_team: u8,
    pub vehicle_velocity: Option<[f32; 3]>,
    /// The driver's object ID, the attacker of record.
    pub driver: u32,
    /// The driver's life if it is a bot, whose kills are counted with its
    /// victim's death.
    pub bot_driver: Option<bot_firearm_kd::Life>,
    pub world: u32,
    /// Replication sequence of the damage update.
    pub sequence: u32,
    pub now: Duration,
}

/// What an impact does to its victim, whole and not yet made.
pub(crate) struct Impact {
    pub assists: Option<firearm_assists::Plan>,
    pub damage: replication::CharacterDamage,
    /// A human victim's life after it.
    pub life: Option<CharacterLife>,
    /// A bot victim's downed state after it.
    pub bot_downed: Option<incapacitation::Downed>,
    bot_finished: bool,
    /// It ended a life that was not downed before.
    pub killed: bool,
    pub bot_kd: Option<bot_firearm_kd::Plan>,
    pub notice: Option<death_notifications::CharacterEffectNotice>,
    /// The victim's damage update.
    pub packets: crate::weapon_scavenge::CharacterPackets,
}

struct Adjusted {
    amount: f32,
    damage: replication::CharacterDamage,
    calculation: Value,
}

pub(super) fn plan<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    report: VehicleReport,
) -> Result<Value, &'static str> {
    let mut audit = json!({"type":"vehicle_report","kind":report.kind.name(),
        "vehicle_id":report.attacker,"target_id":report.defender});
    if let Err(code) = apply(ctx, plan, report, &mut audit) {
        plan.gameplay_denial = Some(code);
    }
    Ok(audit)
}

fn apply<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    report: VehicleReport,
    audit: &mut Value,
) -> Result<(), &'static str> {
    let engine = ctx.engine;
    let active = ctx.active;
    if !ctx.accepted_client_route {
        return Err("vehicle_report_requires_native_client_route");
    }
    if report.kind == ReportKind::Stuck {
        return Err("vehicle_stuck_report_unsupported");
    }
    // Retail helicopters inherit the base vehicle's handler, which does nothing.
    if report.attacker >> 24 == 2 {
        audit["outcome"] = json!("helicopter_collisions_have_no_effect");
        return Ok(());
    }
    if report.attacker & 0xffff_0000 != 0x0100_0000 {
        return Err("vehicle_report_requires_ground_vehicle");
    }
    let rules = engine
        .vehicle_collision_rules
        .as_ref()
        .ok_or("vehicle_collision_rules_missing")?;
    let index = report.attacker as u16;
    if !engine.ground_driver_authority(active, index) {
        return Err("vehicle_report_requires_vehicle_driver");
    }
    if !engine.match_started || !engine.round_combat_allowed(ctx.now) {
        return Err("vehicle_collision_requires_active_round");
    }
    if !ctx.history_available {
        return Err("replication_history_limit");
    }
    let vehicle = engine
        .ground_runtime
        .as_ref()
        .and_then(|runtime| runtime.get(index))
        .ok_or("unknown_ground_vehicle")?;
    let vehicle_team = engine
        .ground_vehicles
        .as_ref()
        .and_then(|catalog| catalog.vehicle(index))
        .ok_or("unknown_ground_vehicle")?
        .team;
    let world = active.reservation.world;
    let victim = Victim::find(engine, world, report.defender, ctx.now)
        .ok_or("unsupported_vehicle_collision_target")?;
    let (previous, latest) = vehicle.driver_motion();
    let source = Source {
        kind: report.kind,
        vehicle: index,
        vehicle_team,
        vehicle_velocity: rules.estimated_velocity(previous, latest, ctx.now.as_millis() as u64),
        driver: 0x0380_0000 | u32::from(active.reservation.player),
        bot_driver: None,
        world,
        sequence: ctx.next_sequence,
        now: ctx.now,
    };
    let Some(impact) = plan_impact(engine, &plan.leadership, &source, &victim, audit)? else {
        return Ok(());
    };

    // Everything is resolved; stage the effects.
    match &victim {
        Victim::Human(peer) => {
            let next = impact.life.ok_or("vehicle_collision_target_not_alive")?;
            plan.combat
                .peer_lives
                .push((peer.reservation.id.clone(), next));
            if matches!(peer.life, CharacterLife::Incapacitated { downed, .. } if !downed.is_expired(ctx.now))
                && matches!(next, CharacterLife::AwaitingRespawn { .. })
            {
                statistics::finished(plan, active, peer.team());
                if peer.team() != active.team()
                    && let Some(recipient) = progression::RewardRecipient::from_active(active)
                {
                    plan.combat.new_rewards.push(recipient.event(
                        format!(
                            "finish-{}-{}-{}",
                            active.reservation.id, peer.reservation.id, ctx.next_sequence
                        ),
                        progression::RewardKind::EnemyFinished,
                        1,
                    ));
                }
            }
            if let Some((generation, _)) = peer.life.damage_health() {
                plan.combat.peer_damage.push((
                    peer.reservation.id.clone(),
                    generation,
                    impact.damage,
                ));
            }
        }
        Victim::Bot(bot) => {
            plan.combat.bot_damage.push((
                bot.object_index,
                bot.generation,
                impact.damage,
                impact.bot_downed,
            ));
            if impact.bot_finished {
                statistics::finished(plan, active, bot.team);
                if active.team() != bot.team
                    && let Some(recipient) = progression::RewardRecipient::from_active(active)
                {
                    plan.combat.new_rewards.push(recipient.event(
                        format!(
                            "finish-{}-bot-{:04x}-{:08x}-{}",
                            active.reservation.id,
                            bot.object_index,
                            bot.generation,
                            ctx.next_sequence
                        ),
                        progression::RewardKind::EnemyFinished,
                        1,
                    ));
                }
            }
            if impact.killed {
                statistics::target_killed(plan, active, bot.team);
                if active.team() != bot.team
                    && let Some(recipient) = progression::RewardRecipient::from_active(active)
                {
                    let reward = engine.frago_combat_reward(
                        recipient.bot_killed_collapse(
                            bot.object_index,
                            bot.generation,
                            engine.bot_revivals(bot.object_index),
                        ),
                        active,
                        Some(crate::frago::point(bot.position)),
                        plan.frago_frame(engine),
                    );
                    plan.combat.new_rewards.push(reward);
                }
            }
            plan.combat.bot_firearm_kd = impact.bot_kd;
        }
    }
    if let Some(assists) = impact.assists {
        let (human, bot) = match victim {
            Victim::Human(peer) => (Some(peer), None),
            Victim::Bot(bot) => (None, Some(bot.position)),
        };
        plan.stage_assists(engine, assists, human, bot);
    }
    plan.combat.vehicle_impact_notice = impact.notice;
    let packet = plan
        .replication
        .character_packet(impact.packets, active.reservation.player);
    plan.replication.damage_delta = Some(packet.clone());
    plan.outgoing = Some(packet);
    Ok(())
}

/// The damage of one accepted contact, for a player's report and for a bot's
/// vehicle alike. `Ok(None)` when it has no effect; `audit` says why.
pub(crate) fn plan_impact<W: Write>(
    engine: &Engine<W>,
    leadership: &leadership_runtime::LeadershipPlan,
    source: &Source,
    victim: &Victim<'_>,
    audit: &mut Value,
) -> Result<Option<Impact>, &'static str> {
    let rules = engine
        .vehicle_collision_rules
        .as_ref()
        .ok_or("vehicle_collision_rules_missing")?;
    let now = source.now;
    let now_ms = now.as_millis() as u64;
    // Someone who just got out of this vehicle is not run over by it.
    if let Victim::Human(peer) = victim
        && let Some((left, at)) = peer.ground_exit
        && left == source.vehicle
        && now.saturating_sub(at) < Duration::from_millis(rules.recent_exit_grace_ms)
    {
        audit["outcome"] = json!("recent_occupant");
        return Ok(None);
    }
    let victim_velocity = match victim {
        Victim::Human(peer) => {
            let (previous, latest) = peer.tracking.client_motion();
            rules.estimated_velocity(previous, latest, now_ms)
        }
        // Bot motion has no sampled history here; it counts as standing still.
        Victim::Bot(_) => None,
    };
    let speed = closing_speed(source.vehicle_velocity, victim_velocity);
    let friendly_fire = (victim.team() == source.vehicle_team).then(|| {
        engine
            .character_damage_rules
            .as_ref()
            .map_or(1.0, |rules| rules.friendly_fire_multiplier())
    });
    audit["closing_speed_mps"] = json!(speed);
    audit["vehicle_velocity"] = json!(source.vehicle_velocity);
    audit["target_velocity"] = json!(victim_velocity);
    let Some(raw) = rules.raw_damage(source.kind, speed, friendly_fire) else {
        audit["outcome"] = json!("below_minimum_speed");
        return Ok(None);
    };
    audit["raw_damage_hp"] = json!(raw);
    let Some(adjusted) = resolve(engine, leadership, source, victim, raw)? else {
        audit["outcome"] = json!("no_damage");
        return Ok(None);
    };
    let mut damage = adjusted.damage;
    let killed = damage.health_quarter_points == 0 && victim.standing();
    let mut life = None;
    // A downed bot takes finishing damage; its kill belongs to the down.
    let mut bot_downed = None;
    let mut bot_finished = false;
    match victim {
        Victim::Human(peer) => {
            let (model, next) = engine.plan_human_damage(peer, adjusted.amount, damage, now)?;
            damage = model;
            life = Some(next);
        }
        Victim::Bot(bot) => {
            let was_downed = engine.bot_revivable(bot.object_index, now).is_some();
            let (model, downed) =
                engine.plan_bot_damage(bot.object_index, adjusted.amount, damage, now)?;
            damage = model;
            bot_downed = downed;
            bot_finished = was_downed && downed.is_none();
        }
    }
    let bot_victim = match victim {
        Victim::Human(_) => None,
        Victim::Bot(bot) => Some(bot_firearm_kd::Life {
            index: bot.object_index,
            generation: bot.generation,
            team: bot.team,
            health: bot.health_quarter_points,
        }),
    };
    let counted = source.bot_driver.is_some() || bot_victim.is_some();
    let bot_kd = (killed && counted && engine.match_terminal.is_none())
        .then(|| bot_firearm_kd::Plan::prepare(engine, source.world, source.bot_driver, bot_victim))
        .transpose()?;
    let vehicle_id = 0x0100_0000 | u32::from(source.vehicle);
    let defender = victim.index();
    let notice = killed
        .then(|| {
            engine.plan_vehicle_impact_death_notice(
                source.world,
                defender,
                source.driver,
                vehicle_id,
                rules.damage_source_type,
            )
        })
        .transpose()?;
    let packets = engine.character_packets(engine.character_damage_update(
        source.sequence,
        now_ms as u32,
        defender,
        damage,
        damage.health_quarter_points == 0,
    ))?;
    audit["damage_calculation"] = adjusted.calculation;
    audit["applied_damage"] = json!({"amount_hp":adjusted.amount,
        "health_after_quarter_points":damage.health_quarter_points,
        "replication_sequence":source.sequence});
    audit["death_notice"] = json!(notice.as_ref().map(|n| n.audit()));
    let assists = engine.v212.and_then(|_| {
        let driver = if let Some(bot) = source.bot_driver {
            firearm_assists::Fighter {
                index: bot.index,
                generation: bot.generation,
                reservation: None,
            }
        } else {
            let owner = engine.active.as_ref()?;
            if source.driver != 0x0380_0000 | u32::from(owner.reservation.player) {
                return None;
            }
            firearm_assists::Fighter::human(owner)
        };
        let target = match victim {
            Victim::Human(peer) => firearm_assists::Fighter::human(peer),
            Victim::Bot(bot) => firearm_assists::Fighter {
                index: bot.object_index,
                generation: bot.generation,
                reservation: None,
            },
        };
        firearm_assists::Plan::prepare(engine, source.world, now, driver, target, killed)
    });
    Ok(Some(Impact {
        assists,
        damage,
        life,
        bot_downed,
        bot_finished,
        killed,
        bot_kd,
        notice,
        packets,
    }))
}

/// The victim's adjusted damage: friendly-fire base and owned modifiers, then
/// its armor at hit location 0 with no armor reduction.
fn resolve<W: Write>(
    engine: &Engine<W>,
    leadership: &leadership_runtime::LeadershipPlan,
    source: &Source,
    victim: &Victim<'_>,
    raw: f32,
) -> Result<Option<Adjusted>, &'static str> {
    let catalog = engine.item_catalog.retail_combat()?;
    let (kit, modifiers, health) = match victim {
        Victim::Human(peer) => (
            peer.equipped_loadout()
                .or_else(|| {
                    if peer.current_inventory_handle.is_none() {
                        peer.reservation.character.replication_loadout(
                            &engine.item_catalog,
                            0,
                            peer.wire_profile,
                        )
                    } else {
                        None
                    }
                })
                .ok_or("missing_target_loadout")?,
            leadership.modifiers(peer),
            peer.life
                .damage_health()
                .ok_or("vehicle_collision_target_not_alive")?
                .1,
        ),
        Victim::Bot(bot) => (
            engine
                .registry_bot_loadout(bot.object_index)
                .ok_or("missing_target_loadout")?
                .clone(),
            skill_catalog::OwnedModifiers::default(),
            bot.health_quarter_points,
        ),
    };
    let armor = armor::ArmorProfile::from_retail_loadout(&kit, catalog)?
        .with_modifiers(&modifiers)
        .with_incoming_base(engine.character_incoming_base(
            source.driver,
            0x0380_0000 | u32::from(victim.index()),
            source.world,
        ))?;
    let armor = match victim {
        Victim::Human(peer) if matches!(peer.life, CharacterLife::Incapacitated { .. }) => {
            armor.for_incapacitated(catalog)?
        }
        Victim::Bot(bot) if engine.bot_revivable(bot.object_index, source.now).is_some() => {
            armor.for_incapacitated(catalog)?
        }
        _ => armor,
    };
    let hit = armor::RawCharacterDamage {
        amount_hp: raw,
        armor_rating_redux: 0.0,
        armor_prevention_redux: 0.0,
        hit_location: 0,
    };
    let kind = damage::DamageKind::ExternalKinetic;
    let calculation = armor.calculation(hit, kind)?;
    let amount = armor.adjust_for_kind(hit, kind)?;
    if amount == 0.0 {
        return Ok(None);
    }
    let damage = damage::ResolvedDamage {
        amount_hp: amount,
        kind,
        // Retail sends type 5 alone: a lethal impact can down, like a bullet.
        kinetic_response: false,
        location: 0,
        attacker_id: source.driver,
        source_object_id: 0x0100_0000 | u32::from(source.vehicle),
        user_data: 0,
    }
    .apply(health)?;
    Ok(Some(Adjusted {
        amount,
        damage,
        calculation,
    }))
}
