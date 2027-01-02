//! Native combat event planning; authoritative state is read-only.
use super::*;

pub(super) fn hit<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    mut request: bullet_hit::NetMessageHit,
) -> Result<Value, &'static str> {
    let reported_hit_location = request.hit_location;
    let indexed_hospital = ctx.active.is_indexed_hospital_gunner();
    let gunner_kind = ctx.engine.ground_gunner_kind(ctx.active);
    let ground_gunner = gunner_kind.is_some();
    let ground_target = request.defender >> 24 == 1;
    let domination = ctx.engine.domination_gameplay.is_some();
    let helo_target = domination && request.defender >> 24 == 2;
    let vehicle_helo_primary = helo_target
        && matches!(
            gunner_kind,
            Some(ground_turrets::PolicyKind::Apc | ground_turrets::PolicyKind::Truck)
        );
    if let Some(kind) = gunner_kind {
        use ground_turrets::PolicyKind;
        let denial = if !ctx.accepted_client_route {
            Some(match kind {
                PolicyKind::Apc => "ground_apc_primary_requires_native_client_route",
                PolicyKind::Escort => "ground_escort_primary_requires_native_client_route",
                PolicyKind::Truck => "ground_truck_primary_requires_native_client_route",
            })
        } else if !ctx.engine.match_started || !ctx.engine.round_combat_allowed(ctx.now) {
            Some(match kind {
                PolicyKind::Apc => "ground_apc_primary_requires_active_round",
                PolicyKind::Escort => "ground_escort_primary_requires_active_round",
                PolicyKind::Truck => "ground_truck_primary_requires_active_round",
            })
        } else if request.defender >> 16 != 0x0380
            && !(ground_target && ctx.engine.ground_gunner_accepts_ground_target(ctx.active))
            && !vehicle_helo_primary
        {
            Some(match kind {
                PolicyKind::Apc => "ground_apc_primary_requires_character_target",
                PolicyKind::Escort => "ground_escort_primary_requires_supported_target",
                PolicyKind::Truck => "ground_truck_primary_requires_supported_target",
            })
        } else {
            None
        };
        if let Some(code) = denial {
            plan.gameplay_denial = Some(code);
            return Ok(json!({"type":"bullet_hit","target_id":request.defender}));
        }
    }
    if indexed_hospital
        && (!ctx.accepted_client_route
            || !ctx.engine.match_started
            || !ctx.engine.round_combat_allowed(ctx.now))
    {
        plan.gameplay_denial = Some(if !ctx.accepted_client_route {
            "hospital_primary_requires_native_client_route"
        } else {
            "hospital_primary_requires_active_round"
        });
        return Ok(json!({"type":"bullet_hit","target_id":request.defender}));
    }
    if helo_target {
        let result = if ctx.accepted_client_route {
            ctx.engine
                .prepare_domination_helo_hit(ctx.active, &request, ctx.now)
        } else {
            Err("helo_hit_requires_native_client_route")
        };
        return Ok(match result {
            Ok(hit) => {
                plan.helo_runtime = Some(hit.fleet);
                plan.helo_damage_relay.extend(hit.packet);
                plan.helo_damage_requires_creation = indexed_hospital || vehicle_helo_primary;
                hit.audit
            }
            Err(code) => {
                plan.gameplay_denial = Some(code);
                json!({"type":"domination_helo_bullet_hit","target_id":request.defender})
            }
        });
    }
    if ground_target
        && (ctx.engine.acquisition_gameplay.is_some()
            || domination
            || ctx.engine.interdiction_ground.is_some())
    {
        let result = if ctx.accepted_client_route {
            ctx.engine
                .prepare_acquisition_ground_hit(ctx.active, &request, ctx.now)
        } else {
            Err("ground_hit_requires_native_client_route")
        };
        return Ok(match result {
            Ok(hit) => {
                plan.ground_runtime = Some(hit.after);
                plan.ground_damage_relay = hit.packet;
                hit.audit
            }
            Err(code) => {
                plan.gameplay_denial = Some(code);
                json!({"type":"ground_bullet_hit","target_id":request.defender,"client_data":request.client_data})
            }
        });
    }
    let active = ctx.active;
    let now = ctx.now;
    let next_sequence = ctx.next_sequence;
    let history_available = ctx.history_available;
    // Shooter identity comes from the acknowledged Horizon reservation;
    // the wire has no attacker or unique shot ID. Repeated bytes can be shots.
    let mut profile_item = None;
    let mut ordinary_retail_firearm = false;
    let mut ground_primary = false;
    let mut death_weapon = None;
    let mut damage_kind = None;
    let mut damage_calculation = None;
    let mut applied = None;
    let peer_target = ctx.engine.peers.values().find(|p| {
        0x03800000 | u32::from(p.reservation.player) == request.defender
            && p.ready_for_updates
            && !p.is_mounted()
    });
    let registry_target = ctx.engine.bot_combat_snapshots().into_iter().find(|b| {
        ctx.engine.is_registry_bot(b.object_index)
            && (0x03800000 | u32::from(b.object_index)) == request.defender
    });
    let retail_target = active.development_target.as_ref().filter(|target| {
        active.wire_profile.application_id() == 20231
            && request.defender == dummy::OBJECT_ID
            && active.dummy_created
            && target.roster_published
            && ctx.engine.development_target_replication_enabled(active)
    });
    // A downed bot, like a downed human, takes finishing damage at 0 HP.
    let downed_bot = registry_target.and_then(|b| {
        ctx.engine
            .bot_registry
            .bots
            .get(&b.object_index)
            .and_then(|bot| bot.downed)
    });
    let target_health = registry_target
        .filter(|b| b.health_quarter_points > 0 || downed_bot.is_some())
        .map(|b| b.health_quarter_points)
        .or_else(|| {
            peer_target
                .and_then(|p| match p.life {
                    CharacterLife::Alive {
                        health_quarter_points,
                        ..
                    } => Some(health_quarter_points),
                    CharacterLife::Incapacitated { .. } => Some(0),
                    _ => None,
                })
                .or_else(|| {
                    if request.defender == dummy::OBJECT_ID
                        && (ctx.engine.development_dummy_enabled() || retail_target.is_some())
                        && retail_target.is_none_or(|t| {
                            t.runtime.is_none_or(|r| {
                                !matches!(r.phase, development_target::BotPhase::Dead)
                            })
                        })
                    {
                        active.dummy_health.filter(|hp| *hp > 0)
                    } else {
                        None
                    }
                })
        });
    if peer_target.is_none()
        && registry_target.is_none()
        && retail_target.is_none()
        && (!ctx.engine.development_dummy_enabled() || request.defender != dummy::OBJECT_ID)
    {
        plan.gameplay_denial = Some("unsupported_bullet_target");
    } else if !active.entered_game
        || !active.ready_for_updates
        || !active.life.is_alive()
        || ((active.ground_seat.is_some() && !ground_gunner)
            || active.mounted_seat.is_some_and(|seat| seat != 0))
    {
        plan.gameplay_denial = Some("bullet_requires_living_armed_shooter");
    } else if target_health.is_none() {
        plan.gameplay_denial = Some("bullet_target_not_alive");
    } else if !history_available {
        plan.gameplay_denial = Some("replication_history_limit");
    } else {
        let resolved = (|| {
            let profile = ctx.engine.bullet_profile(active, &request)?;
            ordinary_retail_firearm =
                matches!(profile, CharacterHitProfile::Retail(_)) && !active.is_mounted();
            ground_primary = matches!(
                profile,
                CharacterHitProfile::GroundApcPrimary(_)
                    | CharacterHitProfile::GroundEscortPrimary(_)
            );
            death_weapon = match profile {
                CharacterHitProfile::Retail(_) if ordinary_retail_firearm => {
                    Some(death_notifications::Weapon::Firearm(profile.item_id()))
                }
                CharacterHitProfile::Melee(_) if !active.is_mounted() => {
                    Some(death_notifications::Weapon::Melee(profile.item_id()))
                }
                CharacterHitProfile::HospitalPrimary(bullet)
                | CharacterHitProfile::GroundApcPrimary(bullet)
                | CharacterHitProfile::GroundEscortPrimary(bullet) => {
                    Some(death_notifications::Weapon::MountedPrimary(bullet))
                }
                _ => None,
            };
            profile_item = Some(profile.item_id());
            damage_kind = Some(profile.kind());
            let distance = request
                .hit_origin
                .iter()
                .zip(request.hit_dest)
                .map(|(a, b)| (*a - b) * (*a - b))
                .sum::<f32>()
                .sqrt();
            // Damage, replication, notices and kill credit share this location.
            let target_team = peer_target
                .map(Active::team)
                .or_else(|| registry_target.map(|bot| bot.team))
                .or_else(|| retail_target.map(|target| target.squad.team()));
            request.hit_location = ctx.engine.character_hit_location(
                profile.item_id(),
                distance,
                reported_hit_location,
                target_team == Some(active.team()),
            );
            let target_inventory = peer_target
                .and_then(|p| p.current_inventory_handle)
                .map_or(0, |h| h.inventory_index);
            let target_kit = if let Some(target) = registry_target {
                ctx.engine
                    .registry_bot_loadout(target.object_index)
                    .ok_or("missing_target_loadout")?
                    .clone()
            } else if let Some(target) = retail_target {
                target.loadout.clone()
            } else if let Some(peer) = peer_target {
                peer.equipped_loadout()
                    .or_else(|| {
                        // Preserve the existing pre-inventory target fallback.
                        if peer.current_inventory_handle.is_none() {
                            peer.reservation.character.replication_loadout(
                                &ctx.engine.item_catalog,
                                target_inventory,
                                peer.wire_profile,
                            )
                        } else {
                            None
                        }
                    })
                    .ok_or("missing_target_loadout")?
            } else {
                ctx.engine
                    .item_catalog
                    .valor_loadout(target_inventory)
                    .ok_or("missing_target_loadout")?
            };
            let armor = if active.wire_profile.application_id() == 20231 {
                armor::ArmorProfile::from_retail_loadout(
                    &target_kit,
                    ctx.engine.item_catalog.retail_combat()?,
                )?
            } else {
                armor::ArmorProfile::from_loadout_with_catalog(
                    &target_kit,
                    &ctx.engine.item_catalog,
                )?
            }
            .with_modifiers(
                &peer_target.map_or_else(skill_catalog::OwnedModifiers::default, |p| {
                    plan.leadership.modifiers(p)
                }),
            )
            .with_incoming_base(ctx.engine.character_incoming_base(
                0x0380_0000 | u32::from(active.reservation.player),
                request.defender,
                active.reservation.world,
            ))?;
            let armor = if peer_target
                .is_some_and(|p| matches!(p.life, CharacterLife::Incapacitated { .. }))
                || downed_bot.is_some()
            {
                armor.for_incapacitated(ctx.engine.item_catalog.retail_combat()?)?
            } else {
                armor
            };
            let (calculation, amount, damage) = damage::resolve_character_hit(
                profile.raw_character_damage(
                    distance,
                    request.penetration_fraction(),
                    request.hit_location,
                )?,
                armor,
                profile.kind(),
                0x03800000 | u32::from(active.reservation.player),
                request.client_data,
                target_health.unwrap(),
            )?;
            damage_calculation = Some(calculation);
            let Some(damage) = damage else {
                return Ok(None);
            };
            Ok::<_, &'static str>(Some((amount, damage)))
        })();
        let assists = if ctx.accepted_client_route
            && let Ok(effect) = &resolved
        {
            let collapsed = effect.is_some_and(|(_, damage)| damage.health_quarter_points == 0);
            if ordinary_retail_firearm {
                let target = peer_target
                    .map(firearm_assists::Fighter::human)
                    .or_else(|| {
                        registry_target.map(|bot| firearm_assists::Fighter {
                            index: bot.object_index,
                            reservation: None,
                            generation: bot.generation,
                        })
                    });
                target.and_then(|target| {
                    firearm_assists::Plan::prepare(
                        ctx.engine,
                        active.reservation.world,
                        now,
                        firearm_assists::Fighter::human(active),
                        target,
                        collapsed,
                    )
                })
            } else if ground_primary && collapsed {
                peer_target.and_then(|victim| {
                    firearm_assists::Plan::prepare_ground_primary(ctx.engine, active, victim, now)
                })
            } else {
                None
            }
        } else {
            None
        };
        if let Some(assists) = assists {
            let frame = plan.frago_frame(ctx.engine);
            let victim_position = peer_target
                .and_then(|actor| ctx.engine.frago_character_position(actor, frame))
                .or_else(|| registry_target.map(|bot| frago::point(bot.position)));
            plan.combat
                .new_rewards
                .extend(assists.rewards(ctx.engine, victim_position, frame));
            statistics::firearm_assists(plan, &assists);
            plan.combat.firearm_assists = Some(assists);
        }
        match resolved {
            Err(code) => plan.gameplay_denial = Some(code),
            Ok(None) => (),
            Ok(Some((amount, mut damage))) => {
                let mut bot_downed_after = None;
                if let Some(bot) = registry_target {
                    let (model, downed) =
                        ctx.engine
                            .plan_bot_damage(bot.object_index, amount, damage, now)?;
                    damage = model;
                    bot_downed_after = downed;
                    if downed_bot.is_some_and(|d| !d.state.is_expired(now)) && downed.is_none() {
                        statistics::finished(plan, active, bot.team);
                        if bot.team != active.team()
                            && let Some(recipient) =
                                progression::RewardRecipient::from_active(active)
                        {
                            plan.combat.new_rewards.push(recipient.event(
                                format!(
                                    "finish-{}-bot-{:04x}-{:08x}-{}",
                                    active.reservation.id,
                                    bot.object_index,
                                    bot.generation,
                                    next_sequence
                                ),
                                progression::RewardKind::EnemyFinished,
                                1,
                            ));
                        }
                    }
                }
                // The initial collapse owns the kill; finishing a downed
                // body adds no second kill, notice or K/D entry.
                let collapsed =
                    damage.health_quarter_points == 0 && target_health.is_some_and(|hp| hp > 0);
                if let Some(peer) = peer_target {
                    let (model, life) = ctx.engine.plan_human_damage(peer, amount, damage, now)?;
                    damage = model;
                    plan.combat
                        .peer_lives
                        .push((peer.reservation.id.clone(), life));
                    if matches!(peer.life,CharacterLife::Incapacitated {downed,..} if !downed.is_expired(now))
                        && matches!(life, CharacterLife::AwaitingRespawn { .. })
                    {
                        statistics::finished(plan, active, peer.team());
                        if peer.team() != active.team()
                            && let Some(recipient) =
                                progression::RewardRecipient::from_active(active)
                        {
                            plan.combat.new_rewards.push(recipient.event(
                                format!(
                                    "finish-{}-{}-{}",
                                    active.reservation.id, peer.reservation.id, next_sequence
                                ),
                                progression::RewardKind::EnemyFinished,
                                1,
                            ));
                        }
                    }
                }
                if let Some(weapon) = death_weapon
                    && (peer_target.is_some() || registry_target.is_some())
                    && let Some(notification) = ctx.engine.plan_weapon_death(
                        active.reservation.world,
                        active.reservation.player,
                        request.defender as u16,
                        weapon,
                        request.hit_location,
                        damage,
                    )?
                {
                    plan.combat.death_notifications.push(notification);
                }
                // The result is final once the match is terminal, but the
                // ending window still admits damage. Leave the frozen counter
                // alone instead of refusing the shot, as queued frags do.
                if ordinary_retail_firearm
                    && collapsed
                    && ctx.engine.match_terminal.is_none()
                    && let Some(bot) = registry_target
                {
                    plan.combat.bot_firearm_kd = Some(bot_firearm_kd::Plan::prepare(
                        ctx.engine,
                        active.reservation.world,
                        None,
                        Some(bot_firearm_kd::Life {
                            index: bot.object_index,
                            generation: bot.generation,
                            team: bot.team,
                            health: bot.health_quarter_points,
                        }),
                    )?);
                }
                if collapsed && peer_target.is_none() {
                    statistics::target_killed(
                        plan,
                        active,
                        registry_target.map_or_else(
                            || retail_target.map_or(1, |t| t.squad.team()),
                            |b| b.team,
                        ),
                    );
                }
                if collapsed
                    && let Some(bot) = registry_target
                    && active.team() != bot.team
                    && let Some(recipient) = progression::RewardRecipient::from_active(active)
                {
                    let reward = ctx.engine.frago_combat_reward(
                        recipient.bot_killed_collapse(
                            bot.object_index,
                            bot.generation,
                            ctx.engine.bot_revivals(bot.object_index),
                        ),
                        active,
                        Some(crate::frago::point(bot.position)),
                        plan.frago_frame(ctx.engine),
                    );
                    plan.combat.new_rewards.push(reward);
                }
                if damage.health_quarter_points == 0
                    && peer_target.is_none()
                    && request.defender == dummy::OBJECT_ID
                    && (ctx.engine.development_dummy_enabled() || retail_target.is_some())
                    && let Some(recipient) = progression::RewardRecipient::from_active(active)
                {
                    plan.combat.new_rewards.push(recipient.event(
                        if let Some(target) = retail_target {
                            format!(
                                "kill-{}-target-owner-{:08x}-bot-{:08x}",
                                active.reservation.id,
                                target.generation,
                                target.runtime.map_or(1, |r| r.generation)
                            )
                        } else {
                            format!("kill-{}-dummy-00000001", active.reservation.id)
                        },
                        progression::RewardKind::EnemyKilled,
                        1,
                    ));
                }
                let update = ctx.engine.character_damage_update(
                    next_sequence,
                    now.as_millis() as u32,
                    request.defender as u16,
                    damage,
                    damage.health_quarter_points == 0,
                );
                let packet = plan.replication.character_packet(
                    ctx.engine.character_packets(update)?,
                    active.reservation.player,
                );
                applied = Some(json!({"amount_hp":amount,
                    "health_before_quarter_points":target_health,
                    "health_after_quarter_points":damage.health_quarter_points,
                    "replication_sequence":next_sequence,
                    "target_owner_life_generation":retail_target.map(|t| t.generation),
                    "target_bot_life_generation":retail_target.map(|t| t.runtime.map_or(1, |r| r.generation))}));
                if let Some(peer) = peer_target {
                    if let Some((generation, _)) = peer.life.damage_health() {
                        plan.combat.peer_damage.push((
                            peer.reservation.id.clone(),
                            generation,
                            damage,
                        ));
                    }
                    plan.replication.damage_delta = Some(packet.clone());
                } else if let Some(bot) = registry_target {
                    plan.combat.bot_damage.push((
                        bot.object_index,
                        bot.generation,
                        damage,
                        bot_downed_after,
                    ));
                    plan.replication.damage_delta = Some(packet.clone());
                } else {
                    plan.combat.dummy_health = Some(damage.health_quarter_points);
                    if damage.health_quarter_points == 0
                        && let Some(runtime) = retail_target.and_then(|t| t.runtime)
                    {
                        plan.combat.bot_runtime = Some(development_target::BotRuntime {
                            phase: development_target::BotPhase::Dead,
                            since: now,
                            last_update: now,
                            physics_motion: None,
                            ..runtime
                        });
                    }
                    plan.replication.dummy_delta = Some(packet.clone());
                }
                plan.outgoing = Some(packet);
            }
        }
    }
    let mut audit = json!({"type":"bullet_hit","target_id":request.defender,
        "gear_index":request.gear_index,"magazine":request.fire_mode,
        "hit_location":request.hit_location,"client_data":request.client_data,
        "origin":request.hit_origin,"destination":request.hit_dest,
        "penetration_milli":request.penetration_milli,
        "weapon_item":profile_item,"damage_kind":damage_kind,"damage_calculation":damage_calculation,"applied_damage":applied,
        "hit_authority":"client_reported",
        "collision_audit":collision_audit(ctx.engine.collision_world.as_ref(), ctx.engine.map_name(), request.hit_origin, request.hit_dest),
        "ammo_authority":"observed_only_no_fire_event"});
    if ctx.engine.v212.is_some() {
        audit["reported_hit_location"] = json!(reported_hit_location);
    }
    // Name the life state behind a refused hit so each refusal can be told
    // apart: a late round on a body that already died, or a shooter the
    // server holds down or dead while its client keeps firing.
    if let Some(code @ ("bullet_target_not_alive" | "bullet_requires_living_armed_shooter")) =
        plan.gameplay_denial
    {
        let target = if let Some(peer) = peer_target {
            json!({"kind":"human","life":life_audit(peer.life, now)})
        } else if let Some(bot) = registry_target {
            let runtime = ctx
                .engine
                .bot_registry
                .bots
                .get(&bot.object_index)
                .and_then(|b| b.target.runtime);
            let life = if bot.health_quarter_points > 0 {
                json!({"state":"alive","health_quarter_points":bot.health_quarter_points})
            } else if let Some(down) = downed_bot {
                json!({"state":"downed",
                    "downed_for_ms":now.saturating_sub(down.at).as_millis() as u64,
                    "expired":down.state.is_expired(now)})
            } else {
                json!({"state":"dead",
                    "dead_for_ms":runtime.map(|r| now.saturating_sub(r.since).as_millis() as u64)})
            };
            json!({"kind":"bot","generation":bot.generation,"life":life})
        } else {
            json!({"kind":"other"})
        };
        let refusal = json!({"code":code,"target":target,"shooter":{
            "entered_game":active.entered_game,
            "ready_for_updates":active.ready_for_updates,
            "life":life_audit(active.life, now),
            "mounted_seat":active.mounted_seat,
            "ground_seat":active.ground_seat.is_some(),
            "ground_gunner":ground_gunner}});
        audit
            .as_object_mut()
            .unwrap()
            .insert("refusal".into(), refusal);
    }
    if active.wire_profile.application_id() == 20231 {
        let audit = audit.as_object_mut().unwrap();
        if indexed_hospital || ground_gunner {
            audit.remove("magazine");
        }
        audit.insert("fire_mode".into(), json!(request.fire_mode));
        // Name the equipment behind an ordinary firearm refusal so gaps in
        // weapon or attachment coverage are visible in the event log.
        if plan.gameplay_denial.is_some_and(|code| {
            code.starts_with("unsupported_bullet") || code.starts_with("unsupported_retail_bullet")
        }) && let Some(kit) = active.equipped_loadout()
            && let Some(slots) = kit.current_inventory().map(|inventory| inventory.slots)
        {
            let attachment_slots: &[usize] = match request.gear_index {
                0 => &[15, 16, 17],
                1 => &[19, 20],
                _ => &[],
            };
            let weapon = slots
                .get(usize::from(request.gear_index))
                .copied()
                .flatten();
            let attachments: serde_json::Map<String, serde_json::Value> = attachment_slots
                .iter()
                .filter_map(|&slot| slots[slot].map(|item| (slot.to_string(), json!(item))))
                .collect();
            audit.insert(
                "refused_equipment".into(),
                json!({"gear":request.gear_index,"weapon":weapon,"attachments":attachments}),
            );
        }
    }
    Ok(audit)
}

/// A character life for a refusal audit: its state, and for a downed life
/// how long it still has before bleeding out.
fn life_audit(life: CharacterLife, now: Duration) -> Value {
    match life {
        CharacterLife::AwaitingFirstSpawn => json!({"state":"awaiting_first_spawn"}),
        CharacterLife::Alive {
            generation,
            health_quarter_points,
        } => json!({"state":"alive","generation":generation,
            "health_quarter_points":health_quarter_points}),
        CharacterLife::Incapacitated { generation, downed } => {
            json!({"state":"downed","generation":generation,
                "bleeds_out_in_ms":downed.deadline.saturating_sub(now).as_millis() as u64,
                "expired":downed.is_expired(now)})
        }
        CharacterLife::AwaitingRespawn { generation } => {
            json!({"state":"dead","generation":generation})
        }
    }
}

pub(super) fn fire_grenade<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::FireGrenade,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    if ((ctx.engine.infantry_rockets.is_some() || ctx.engine.guided_launchers.is_some())
        && request.ammo_index == infantry_rockets::GEAR_SLOT)
        || (ctx.engine.underbarrel_launchers.is_some() && request.ammo_index == 17)
    {
        return Ok(fire_infantry_rocket(ctx, plan, request));
    }
    if ctx.engine.hospital_rockets.is_some()
        && active.mounted_bunker.is_some()
        && active.mounted_seat == Some(0)
    {
        return Ok(fire_hospital_rocket(ctx, plan, request));
    }
    let now = ctx.now;
    let next_sequence = ctx.next_sequence;
    let history_available = ctx.history_available;
    let bytes = ctx.decoded.bytes;
    let owned = request.shooter_id == (0x03800000 | u32::from(active.reservation.player))
        && request.shooter_client_index == active.reservation.player;
    let qualified_route = ctx.accepted_client_route
        || (ctx.engine.acquisition_gameplay.is_none()
            && ctx.engine.domination_gameplay.is_none()
            && ctx.engine.interdiction_ground.is_none());
    let eligible = qualified_route
        && active.entered_game
        && active.ready_for_updates
        && active.life.is_alive()
        && owned;
    let mut created = false;
    let mut over_budget = false;
    // Either equipment gear can hold the throwable; the request names it.
    let gear = request.ammo_index;
    let grenade_gear = crate::GRENADE_GEARS.contains(&gear);
    let remaining = active.grenade_count(gear);
    let kit = active.equipped_loadout();
    let grenade_item = kit
        .as_ref()
        .filter(|_| grenade_gear)
        .and_then(|k| k.current_inventory())
        .and_then(|i| i.slots[usize::from(gear)]);
    let gas = grenade_item.is_some_and(|id| {
        ctx.engine
            .gas_grenades
            .as_deref()
            .and_then(|catalog| catalog.variant(active.reservation.character.faction, id))
            .is_some()
    });
    let grenade = grenade_item.and_then(|id| {
        ctx.engine
            .grenade_parameters(active.reservation.character.faction, id)
    });
    if !qualified_route {
        plan.gameplay_denial = Some("grenade_requires_native_client_route");
    } else if !owned {
        plan.gameplay_denial = Some("unowned_projectile_shooter");
    } else if !eligible || active.is_mounted() {
        plan.gameplay_denial = Some("projectile_requires_living_on_foot_character");
    } else if gas && !gas_grenades::owns_poison_skill(active) {
        plan.gameplay_denial = Some("gas_grenade_requires_owned_skill");
    } else if !grenade_gear
        || request.projectile_index
            >= u16::from(projectile::projectile_slot_count(ctx.engine.wire_profile))
        || grenade.is_none()
    {
        plan.gameplay_denial = Some("unsupported_projectile_item_or_slot");
    } else if active
        .hospital_rocket_flights
        .occupies(request.projectile_index as u8)
        || active
            .infantry_rocket_state
            .occupies(request.projectile_index as u8)
    {
        plan.gameplay_denial = Some("projectile_slot_in_use");
    } else if ctx
        .engine
        .projectile_cleanup_pending(active, request.projectile_index as u8)
    {
        plan.gameplay_denial = Some("projectile_cleanup_pending");
    } else if active
        .projectiles
        .get(request.projectile_index as u8)
        .is_some_and(|flight| {
            !flight.completed
                && (now.as_millis() as u64).saturating_sub(flight.launched_at_ms)
                    >= flight.expiry_after_ms
        })
    {
        // A periodic owner update expires/removes this object before reuse.
        plan.gameplay_denial = Some("projectile_expiry_pending");
    } else if !history_available {
        plan.gameplay_denial = Some("replication_history_limit");
    } else if let CharacterLife::Alive { generation, .. } = active.life {
        let slot = request.projectile_index as u8;
        let mut flights = active.projectiles.clone();
        match flights.admit_parameters(
            slot,
            generation,
            now.as_millis() as u64,
            active.latest_owner_sequence,
            bytes,
            grenade_item.ok_or("missing_grenade_item")?,
            grenade.ok_or("unsupported_grenade_item")?,
            ctx.engine.item_catalog.grenade_expiry_grace_ms(),
            ctx.engine.wire_profile,
        ) {
            Ok(projectile::LaunchDisposition::Duplicate { .. }) => (),
            Ok(projectile::LaunchDisposition::Created {
                generation: flight_generation,
            }) => {
                let creation = projectile::ProjectileCreation {
                    slot,
                    object_index: active.reservation.player,
                    owner_index: active.reservation.player,
                    ammo_token: grenade.ok_or("unsupported_grenade_item")?.ammo_token,
                    position: replication::CharacterPosition {
                        x: request.position[0],
                        y: request.position[1],
                        z: request.position[2],
                    },
                    rotation_xyzw: request.rotation_xyzw,
                    shooter_id: request.shooter_id,
                };
                let encoded = creation.encode_with_profile(
                    replication::UpdateHeader {
                        sequence: next_sequence,
                        nak_sequence: 0,
                        client_index: 0,
                        object_type_mask: 1 << (16 + slot),
                        timestamp_ms: now.as_millis() as u32,
                    },
                    ctx.engine.wire_profile,
                );
                match encoded {
                    Ok(packet) => {
                        plan.combat
                            .projectile_replicas
                            .remember_creation(flight_generation, creation)?;
                        plan.outgoing = Some(packet.clone());
                        plan.replication.projectile_delta = Some(packet);
                        if ctx.engine.flash_grenades.as_ref().is_some_and(|c| {
                            c.variant(
                                active.reservation.character.faction,
                                grenade_item.unwrap_or(0),
                            )
                            .is_some()
                        }) {
                            flights.set_flash_source(
                                slot,
                                flight_generation,
                                crate::flash_grenades::LaunchSource::from_actor(
                                    active,
                                    ctx.engine.round_number,
                                    generation,
                                ),
                            )?;
                        }
                        if gas {
                            flights.set_poison_source(
                                slot,
                                flight_generation,
                                gas_grenades::LaunchSource::from_actor(
                                    active,
                                    ctx.engine.round_number,
                                    slot,
                                ),
                            )?;
                        }
                        plan.combat.new_projectiles = Some(flights);
                        // The client refills its own stock at a supply point,
                        // and the server cannot witness every refill: a pulse
                        // lands only after a full interval inside the box,
                        // and a world without a supply catalog sees none. An
                        // empty count is therefore no reason to refuse a
                        // throw the client could make; record it instead.
                        plan.combat.new_grenade_remaining =
                            Some((gear, remaining.saturating_sub(1)));
                        over_budget = remaining == 0;
                        created = true;
                    }
                    Err(code) => plan.gameplay_denial = Some(code),
                }
            }
            Err(code) => plan.gameplay_denial = Some(code),
        }
    }
    if plan.gameplay_denial.is_some() {
        plan.combat.released_projectile_slot = refused_projectile_slot(ctx, &request);
    }
    let mut audit = json!({"type":"fire_grenade","eligible":eligible,"owned":owned,
        "position":request.position,"rotation_xyzw":request.rotation_xyzw,
        "initial_velocity":request.initial_velocity,"ammo_index":request.ammo_index,
        "throw_power":request.throw_power,"target_id":request.target_id,
        "shooter_id":request.shooter_id,"shooter_client_index":request.shooter_client_index,
        "projectile_index":request.projectile_index,"projectile_created":created,"damage_applied":false,
        "ammo_remaining":plan.combat.new_grenade_remaining.map_or(remaining, |(_, left)| left)});
    let fields = audit.as_object_mut().unwrap();
    if over_budget {
        fields.insert("ammo_over_budget".into(), json!(true));
    }
    if let Some(slot) = plan.combat.released_projectile_slot {
        fields.insert("released_projectile_slot".into(), json!(slot));
    }
    Ok(audit)
}

/// The slot to hand back to the owner after a refused throw or launch.
///
/// The owner's client gives each throw or launch one of its few projectile
/// slots and frees it only when the server removes that projectile. A refused
/// request creates nothing, so without a removal its slot stays taken for the
/// rest of the session, across respawns. A handful of refusals then leave the
/// client unable to throw or fire a launcher again. Release the slot unless
/// the server still holds an object in it, which gets its own removal.
fn refused_projectile_slot<W: Write>(
    ctx: &PlanningContext<'_, W>,
    request: &protocol::FireGrenade,
) -> Option<u8> {
    let active = ctx.active;
    let player = active.reservation.player;
    if !ctx.accepted_client_route
        || active.initial_objects.is_none()
        || request.shooter_id != 0x0380_0000 | u32::from(player)
        || request.shooter_client_index != player
    {
        return None;
    }
    let slot = u8::try_from(request.projectile_index)
        .ok()
        .filter(|slot| *slot < projectile::projectile_slot_count(ctx.engine.wire_profile))?;
    let held = active
        .projectiles
        .get(slot)
        .is_some_and(|flight| !flight.completed)
        || active.projectile_replicas.holds(slot)
        || active.hospital_rocket_flights.occupies(slot)
        || active.infantry_rocket_state.occupies(slot)
        || ctx.engine.projectile_cleanup_pending(active, slot);
    (!held).then_some(slot)
}

fn fire_infantry_rocket<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::FireGrenade,
) -> Value {
    use infantry_rocket_runtime::LaunchDisposition;
    let candidate = if !ctx.accepted_client_route {
        Err("infantry_rocket_requires_native_client_route")
    } else if !ctx.history_available {
        Err("replication_history_limit")
    } else {
        ctx.engine.plan_infantry_rocket_launch(
            ctx.active,
            request,
            ctx.decoded.bytes,
            ctx.now,
            ctx.next_sequence,
            &plan.leadership.modifiers(ctx.active),
        )
    };
    match candidate {
        Ok(LaunchDisposition::Created(launch)) => {
            plan.outgoing = Some(launch.packet.clone());
            plan.replication.projectile_delta = Some(launch.packet.clone());
            let audit = launch.audit.clone();
            plan.combat.infantry_rocket_launch = Some(launch);
            audit
        }
        Ok(LaunchDisposition::Duplicate) => {
            json!({"type":"infantry_rocket_launch","disposition":"duplicate",
                "slot":request.projectile_index})
        }
        Err(reason) => {
            plan.gameplay_denial = Some(reason);
            plan.combat.released_projectile_slot = refused_projectile_slot(ctx, &request);
            json!({"type":"infantry_rocket_launch","disposition":"denied",
                "slot":request.projectile_index,"reason":reason,
                "released_projectile_slot":plan.combat.released_projectile_slot})
        }
    }
}

fn fire_hospital_rocket<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::FireGrenade,
) -> Value {
    use crate::hospital_rocket_runtime::LaunchDisposition;
    let candidate = if !ctx.accepted_client_route {
        Err("hospital_rocket_requires_native_client_route")
    } else if !ctx.history_available {
        Err("replication_history_limit")
    } else {
        ctx.engine.plan_hospital_rocket_launch(
            ctx.active,
            request,
            ctx.decoded.bytes,
            ctx.now,
            ctx.next_sequence,
        )
    };
    match candidate {
        Ok(LaunchDisposition::Created(launch)) => {
            plan.hospital_turret = Some((launch.hospital, launch.turret));
            plan.combat.new_hospital_rocket = Some((launch.slot, launch.flight));
            plan.replication.projectile_delta = Some(launch.packet.clone());
            plan.outgoing = Some(launch.packet);
            launch.audit
        }
        Ok(LaunchDisposition::Duplicate) => {
            json!({"type":"hospital_rocket_launch","disposition":"duplicate",
                "slot":request.projectile_index})
        }
        Err(reason) => {
            plan.gameplay_denial = Some(reason);
            json!({"type":"hospital_rocket_launch","disposition":"denied",
                "slot":request.projectile_index,"reason":reason})
        }
    }
}

pub(super) fn heal<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::Heal,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let now = ctx.now;
    let kit = active.equipped_loadout();
    let item = kit
        .as_ref()
        .ok_or("healing_inventory_unavailable")
        .and_then(|kit| {
            healing::HealItem::from_loadout_with_catalog(
                kit,
                request.gear_slot,
                &ctx.engine.item_catalog,
            )
        });
    let mut accepted = false;
    if !active.entered_game || !active.ready_for_updates || !active.life.is_alive() {
        plan.gameplay_denial = Some("healing_requires_living_character");
    } else if active.is_mounted() {
        plan.gameplay_denial = Some("mounted_healing_not_supported");
    } else if now < active.next_heal_allowed {
        plan.gameplay_denial = Some("healing_cooldown");
    } else if let Err(code) = item {
        plan.gameplay_denial = Some(code);
    } else {
        let item = item.unwrap();
        let sequence = active
            .healing_sequence
            .checked_add(1)
            .ok_or("healing_sequence_exhausted")?;
        let mut targets = std::collections::BTreeSet::new();
        for target_id in &request.target_ids {
            if !targets.insert(*target_id) {
                continue;
            }
            let own_id = 0x03800000 | u32::from(active.reservation.player);
            let target = if *target_id == own_id {
                Some(active)
            } else {
                ctx.engine
                    .peers
                    .values()
                    .find(|peer| (0x03800000 | u32::from(peer.reservation.player)) == *target_id)
            };
            let Some(target) = target else {
                if ctx.accepted_client_route
                    && let Some(session) = ctx.engine.prepare_received_bot_healing(
                        active,
                        *target_id,
                        item,
                        sequence,
                        now,
                        &plan.leadership.modifiers(active),
                    )?
                {
                    plan.combat.bot_healing.push(session);
                    accepted = true;
                }
                continue;
            };
            if target.team() != active.team()
                || !target.entered_game
                || !target.ready_for_updates
                || target.is_mounted()
            {
                continue;
            }
            let CharacterLife::Alive {
                generation,
                health_quarter_points,
            } = target.life
            else {
                continue;
            };
            if target.healing.is_some()
                || health_quarter_points
                    >= plan
                        .leadership
                        .modifiers(target)
                        .max_health_quarter_points()?
            {
                continue;
            }
            let effect = healing::HealingEffect::new_for_recipient(
                item,
                generation,
                now,
                &ctx.engine.item_catalog,
                &plan.leadership.modifiers(active),
                &plan.leadership.modifiers(target),
            )?;
            let session = progression::HealingSession {
                effect,
                healer: progression::RewardRecipient::from_active(active),
                effect_id: format!(
                    "heal-{}-{sequence:016x}-{:04x}-{generation:08x}",
                    active.reservation.id, target.reservation.player
                ),
            };
            if *target_id == own_id {
                plan.combat.new_healing = Some(Some(session));
            } else {
                plan.combat
                    .peer_healing
                    .push((target.reservation.id.clone(), generation, session));
            }
            accepted = true;
        }
        if accepted {
            plan.combat.new_healing_sequence = Some(sequence);
            let recharge = if ctx.engine.v212.is_some() {
                active.modifiers.value("kCharModHealRechargeRate")
            } else {
                0.
            };
            plan.combat.new_heal_allowed = Some(
                now.checked_add(item.cooldown_with_recharge(&ctx.engine.item_catalog, recharge)?)
                    .ok_or("healing_clock_overflow")?,
            );
        } else if active.healing.is_some()
            && request
                .target_ids
                .contains(&(0x03800000 | u32::from(active.reservation.player)))
        {
            plan.gameplay_denial = Some("healing_cooldown");
        } else if request.target_ids.as_slice()
            == [0x03800000 | u32::from(active.reservation.player)]
        {
            plan.gameplay_denial = Some("healing_full_health");
        } else {
            plan.gameplay_denial = Some("ineligible_healing_targets");
        }
    }
    Ok(
        json!({"type":"heal","target_ids":request.target_ids,"gear_slot":request.gear_slot,
        "accepted":accepted,"policy":"same_team_authored_ticks_healer_and_recipient_modifiers"}),
    )
}

pub(super) fn kill_self<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::KillSelf,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let now = ctx.now;
    let next_sequence = ctx.next_sequence;
    let history_available = ctx.history_available;
    let eligible = active.entered_game && active.ready_for_updates;
    let owned = request.target_character_id == (0x03800000 | u32::from(active.reservation.player));
    let health_before = match active.life {
        CharacterLife::Alive {
            health_quarter_points,
            ..
        } => Some(health_quarter_points),
        CharacterLife::Incapacitated { .. } | CharacterLife::AwaitingRespawn { .. } => Some(0),
        CharacterLife::AwaitingFirstSpawn => None,
    };
    if eligible && !owned {
        plan.gameplay_denial = Some("unowned_damage_target");
    } else if eligible
        && owned
        && let Some((generation, _)) = active.life.damage_health()
    {
        let mut staged_helo = None;
        let mut staged_hospital_ownership = None;
        let association = if active.ground_seat.is_some() {
            ctx.engine.ground_redeploy_association(active)
        } else if active.helo_seat.is_some() {
            ctx.engine
                .prepare_helo_redeploy(active)
                .map(|(fleet, association)| {
                    staged_helo = Some(fleet);
                    association
                })
        } else if active.mounted_bunker.is_some() {
            ctx.engine
                .prepare_hospital_redeploy(active, now)
                .map(|prepared| {
                    staged_hospital_ownership = Some(prepared.ownership);
                    prepared.association
                })
        } else if active.is_mounted() {
            Err("mounted_death_not_supported")
        } else {
            Ok(protocol::VictimWasMounted::NoAssociatedVehicle)
        };
        if let Err(reason) = association {
            plan.gameplay_denial = Some(reason);
        } else if !history_available {
            plan.gameplay_denial = Some("replication_history_limit");
        } else {
            let damage = damage::ResolvedDamage::kill_self(
                request.target_character_id,
                health_before.unwrap(),
            )?;
            plan.combat.self_kill_notice =
                ctx.engine
                    .plan_self_kill_death(active, damage, association.unwrap())?;
            plan.combat.new_damage_model = Some(damage);
            let update = ctx.engine.character_damage_update(
                next_sequence,
                now.as_millis() as u32,
                active.reservation.player,
                damage,
                true,
            );
            if let Some(exit) = update.seated_exit {
                plan.session.server_position =
                    Some((exit.position, player_tracking::PositionOrigin::ServerExit));
            }
            let update = plan.replication.character_packet(
                ctx.engine.character_packets(update)?,
                active.reservation.player,
            );
            plan.combat.clear_pending_damage = true;
            plan.helo_runtime = staged_helo;
            plan.hospital_redeploy_ownership = staged_hospital_ownership;
            plan.outgoing = Some(update.clone());
            plan.replication.damage_delta = Some(update);
            plan.combat.new_life = Some(CharacterLife::AwaitingRespawn { generation });
        }
    }
    Ok(
        json!({"type":"kill_self","target_character_id":request.target_character_id,
        "eligible":eligible,"owned":owned,"health_before_quarter_points":health_before,
        "damage_sent":plan.replication.damage_delta.is_some(),
        "released_helo_seat":if plan.combat.new_life.is_some() { active.helo_seat.map(|seat|json!({"index":seat.object_index,"seat":seat.seat})) } else { None },
        "health_after_quarter_points":if plan.replication.damage_delta.is_some() {Some(0)} else {health_before},
        "replication_sequence":if plan.replication.damage_delta.is_some() {Some(next_sequence)} else {None}}),
    )
}

/// A downed owner gives up its life: the bleed-out press or a respawn
/// confirmation that arrives while the server still holds it downed.
///
/// Retail does this in two places. The owner update handler, on a downed
/// state (7) report whose first state-userdata byte is 3 (the death state's
/// "bleeding out" substate, which the client enters when Bleed out is
/// pressed), clears the incapacitated condition. The respawn confirmation
/// handler first clears that condition on a downed character, then finds it
/// dead and queues it. Either way the death is the one the downed hit already
/// recorded, so this publishes the same body as a bleed-out expiry: the
/// original attribution with the downed condition bits cleared, and no new
/// death notice or statistics.
///
/// Returns the generation that is now dead, or `None` when the character is
/// not downed or the give-up cannot be published in this event.
pub(super) fn plan_downed_give_up<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
) -> Result<Option<u32>, &'static str> {
    let active = ctx.active;
    let CharacterLife::Incapacitated { generation, .. } = active.life else {
        return Ok(None);
    };
    if !active.entered_game || !active.ready_for_updates {
        return Ok(None);
    }
    if !ctx.history_available {
        plan.gameplay_denial = Some("replication_history_limit");
        return Ok(None);
    }
    if plan.outgoing.is_some()
        || plan.replication.damage_delta.is_some()
        || plan.combat.new_damage_model.is_some()
        || plan.combat.new_life.is_some()
    {
        plan.gameplay_denial = Some("downed_give_up_deferred");
        return Ok(None);
    }
    let damage = replication::CharacterDamage {
        health_quarter_points: 0,
        conditions: active.last_damage.conditions & !3,
        last_location_and_type: active.last_damage.last_location_and_type & 15,
        ..active.last_damage
    };
    let update = ctx.engine.character_damage_update(
        ctx.next_sequence,
        ctx.now.as_millis() as u32,
        active.reservation.player,
        damage,
        true,
    );
    let update = plan.replication.character_packet(
        ctx.engine.character_packets(update)?,
        active.reservation.player,
    );
    plan.combat.clear_pending_damage = true;
    plan.combat.new_damage_model = Some(damage);
    plan.combat.new_life = Some(CharacterLife::AwaitingRespawn { generation });
    plan.outgoing = Some(update.clone());
    plan.replication.damage_delta = Some(update);
    Ok(Some(generation))
}
