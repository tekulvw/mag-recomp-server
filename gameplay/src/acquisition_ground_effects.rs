//! Ordered ground updates inside the owned Acquisition callback.
use super::*;
use crate::{
    acquisition_character_effects::{self as character, NativeState},
    acquisition_gameplay_engine::Runtime,
    acquisition_ground_damage::Policy,
    acquisition_ground_runtime::{self as ground, Effect, Key},
    acquisition_vehicle_waves::VehicleWaves,
    acquisition_volume_damage::TargetKind,
    domination_structural_effects::InstantaneousBlast,
    domination_structural_world::{AreaDamageState, BlastCollision, BlastSource},
    dynamic_collision::QueryLimits,
    dynamic_collision::{Geometry, Pose, geometry},
    item_catalog::TargetDamageParameters,
};
use std::collections::BTreeMap;

struct Effects<'a> {
    now: Duration,
    native: &'a mut BTreeMap<u32, NativeState>,
    changes: &'a mut BTreeMap<u16, u32>,
    audit: Vec<Value>,
    messages: Vec<OutboundMessage>,
    helo_doses: Vec<crate::domination_helo_damage::RadialDose>,
}

pub(crate) struct GroundFrame<'a> {
    pub now: Duration,
    pub dt: f32,
    pub waves: &'a mut VehicleWaves,
    pub policy: Option<&'a Policy>,
    pub filter_row: u32,
    pub limits: QueryLimits,
    pub domination_blast: Option<(BlastCollision<'a>, f32)>,
}

#[derive(Default)]
pub(crate) struct GroundUpdate {
    pub audit: Vec<Value>,
    pub messages: Vec<OutboundMessage>,
    pub forced_fsp: Vec<(u32, u32, u8)>,
    pub helo_doses: Vec<crate::domination_helo_damage::RadialDose>,
}

impl<W: Write> Engine<W> {
    pub(crate) fn stage_acquisition_ground_updates(
        &mut self,
        runtime: &mut Runtime,
        ground: &mut ground::Runtime,
        now: Duration,
        native: &mut BTreeMap<u32, NativeState>,
        changes: &mut BTreeMap<u16, u32>,
        _entry_actors: &mut BTreeMap<u32, u16>,
    ) -> Result<(Vec<Value>, Vec<OutboundMessage>), &'static str> {
        let dt = runtime
            .last_ground_update
            .map_or(Ok(Duration::ZERO), |last| {
                now.checked_sub(last)
                    .ok_or("acquisition_ground_update_time_regression")
            })?
            .as_secs_f32();
        let update = self.stage_ground_updates(
            GroundFrame {
                now,
                dt,
                waves: runtime
                    .vehicle_waves
                    .as_mut()
                    .ok_or("acquisition_vehicle_waves_unavailable")?,
                policy: runtime.setup.ground_damage.as_ref(),
                filter_row: runtime.setup.filter_rows[6],
                limits: runtime.setup.physics.query_limits,
                domination_blast: None,
            },
            ground,
            native,
            changes,
        )?;
        for (objective, attacker, team) in update.forced_fsp {
            runtime
                .state
                .request_forced_fsp_deactivation(objective, attacker, team)?;
        }
        runtime.last_ground_update = Some(now);
        Ok((update.audit, update.messages))
    }

    pub(crate) fn stage_ground_updates(
        &mut self,
        mut frame: GroundFrame<'_>,
        ground: &mut ground::Runtime,
        native: &mut BTreeMap<u32, NativeState>,
        changes: &mut BTreeMap<u16, u32>,
    ) -> Result<GroundUpdate, &'static str> {
        let now = frame.now;
        let dt = frame.dt;
        let mut forced_fsp = Vec::new();
        let mut output = Effects {
            now,
            native,
            changes,
            audit: Vec::new(),
            messages: Vec::new(),
            helo_doses: Vec::new(),
        };
        let keys: Vec<_> = ground.vehicles().map(|vehicle| vehicle.key).collect();
        for key in keys {
            let before = ground
                .get(key.index)
                .ok_or("stale_acquisition_ground_candidate")?;
            let timed = self.v212.is_some() && before.timed_wreck();
            let timer_running = before.inert_seconds > 0. || before.is_dying();
            let team = self
                .ground_vehicles
                .as_ref()
                .and_then(|catalog| catalog.vehicle(key.index))
                .ok_or("unknown_ground_vehicle")?
                .team;
            let next_spawn = u64::from(frame.waves.next_timestamp(team)?);
            let mut events = if before.is_dying() {
                frame
                    .policy
                    .ok_or("ground_damage_policy_required")?
                    .advance_critical(ground, key, dt)?
            } else {
                Vec::new()
            };
            events.extend(ground.update_wave(key, dt, next_spawn, timed)?);
            if !events.is_empty() {
                *ground = self.stage_ground_events(
                    &mut frame,
                    ground,
                    &events,
                    &mut output,
                    &mut forced_fsp,
                )?;
            } else if timer_running && dt > 0. {
                output.audit.push(
                    json!({"op":"acquisition_ground_timer","vehicle":key.object_id(),"dt":dt}),
                );
            }
            if timed && self.round.outcome.is_none() {
                let now_ms = now.as_millis() as u32;
                // Check after QueueRespawn. A stalled Domination tick can both
                // admit and drain this key before another ground update runs.
                let due =
                    frame.domination_blast.is_some() && frame.waves.due_for(team, key, now_ms);
                let events = if due {
                    ground.clear_queued_wreck(key)?
                } else {
                    ground.expire_wreck(key, now_ms, next_spawn as u32)?
                };
                if !events.is_empty() {
                    self.stage_wreck(&mut frame, ground, &events, &mut output)?;
                }
            }
        }
        Ok(GroundUpdate {
            audit: output.audit,
            messages: output.messages,
            forced_fsp,
            helo_doses: output.helo_doses,
        })
    }

    fn stage_ground_events(
        &mut self,
        frame: &mut GroundFrame<'_>,
        ground: &ground::Runtime,
        events: &[ground::LifecycleEvent],
        output: &mut Effects<'_>,
        forced_fsp: &mut Vec<(u32, u32, u8)>,
    ) -> Result<ground::Runtime, &'static str> {
        let previous = self
            .ground_runtime
            .take()
            .ok_or("ground_vehicle_runtime_required")?;
        self.ground_runtime = Some(ground.clone());
        let result = self.consume_acquisition_ground_events(frame, events, output, forced_fsp);
        let after = self
            .ground_runtime
            .replace(previous)
            .ok_or("ground_vehicle_runtime_required")?;
        result.map(|()| after)
    }

    /// The hulk has already been removed. On blast failure discard only its
    /// damage, so the wave can commit and never retry the same broken blast.
    fn stage_wreck(
        &mut self,
        frame: &mut GroundFrame<'_>,
        ground: &mut ground::Runtime,
        events: &[ground::LifecycleEvent],
        output: &mut Effects<'_>,
    ) -> Result<(), &'static str> {
        let Some(event) = events.first() else {
            return Ok(());
        };
        let key = event.vehicle;
        let retired = ground.get(key.index).is_some_and(|v| v.attacker_retired);
        let savepoint = self.character_effect_savepoint();
        let mut native = output.native.clone();
        let mut changes = output.changes.clone();
        let mut blast = Effects {
            now: frame.now,
            native: &mut native,
            changes: &mut changes,
            audit: vec![],
            messages: vec![],
            helo_doses: vec![],
        };
        let mut after =
            match self.stage_ground_events(frame, ground, events, &mut blast, &mut Vec::new()) {
                Ok(after) => after,
                Err(error) => {
                    self.restore_character_effect_savepoint(savepoint)?;
                    output
                        .audit
                        .push(json!({"op":"acquisition_vehicle_wave_wreck_blast_skipped",
                    "level":"warning","vehicle":key.object_id(),"error":error}));
                    return Ok(());
                }
            };
        if retired {
            after.preserve_attackers(ground);
        }
        for dose in &mut blast.helo_doses {
            dose.wreck = Some(crate::domination_helo_damage::WreckSource {
                vehicle: key.object_id(),
                attacker_retired: retired,
            });
        }
        output.audit.extend(blast.audit);
        output.messages.extend(blast.messages);
        output.helo_doses.extend(blast.helo_doses);
        *output.native = native;
        *output.changes = changes;
        *ground = after;
        Ok(())
    }

    /// Acquisition and Interdiction drain the wave before their ground update.
    /// Consume a missed hulk before respawn resets its health, pose and attacker.
    pub(crate) fn stage_missed_wreck(
        &mut self,
        mut frame: GroundFrame<'_>,
        ground: &mut ground::Runtime,
        key: Key,
        native: &mut BTreeMap<u32, NativeState>,
        changes: &mut BTreeMap<u16, u32>,
    ) -> Result<(Vec<Value>, Vec<OutboundMessage>), &'static str> {
        let events = ground.clear_queued_wreck(key)?;
        let mut output = Effects {
            now: frame.now,
            native,
            changes,
            audit: vec![],
            messages: vec![],
            helo_doses: vec![],
        };
        self.stage_wreck(&mut frame, ground, &events, &mut output)?;
        Ok((output.audit, output.messages))
    }

    fn consume_acquisition_ground_events(
        &mut self,
        frame: &mut GroundFrame<'_>,
        events: &[ground::LifecycleEvent],
        output: &mut Effects<'_>,
        forced_fsp: &mut Vec<(u32, u32, u8)>,
    ) -> Result<(), &'static str> {
        for event in events {
            let key = event.vehicle;
            output.audit.push(
                json!({"op":"acquisition_ground_effect","vehicle":key.object_id(),
                "effect": format!("{:?}", event.effect)}),
            );
            let bot_plant = self
                .ground_runtime
                .as_ref()
                .and_then(|ground| ground.get(key.index))
                .filter(|vehicle| vehicle.key == key)
                .and_then(|vehicle| vehicle.bot_plant_source);
            match event.effect {
                Effect::StateChanged(state) => {
                    let mask = output.changes.entry(key.index).or_default();
                    *mask |= 1 << 5;
                    if matches!(state, 3 | 4 | 5 | 7)
                        && self.ground_turret_policy(key.index).is_some()
                    {
                        *mask |= 1 << 6;
                    }
                    if matches!(state, 4 | 5 | 7) && self.ground_driver_seat(key.index).is_some() {
                        *mask |= 1 << 1;
                    }
                }
                Effect::DamageChanged { .. } => {
                    *output.changes.entry(key.index).or_default() |= 1 << 18
                }
                Effect::KillOccupants { attacker, position } => {
                    let targets: Vec<_> = self
                        .active
                        .iter()
                        .chain(self.peers.values())
                        .filter(|actor| {
                            actor
                                .ground_seat
                                .is_some_and(|seat| seat.vehicle_index == key.index)
                        })
                        .filter_map(|actor| {
                            actor
                                .life
                                .damage_health()
                                .map(|(generation, _)| character::Target {
                                    character_id: 0x0380_0000 | u32::from(actor.reservation.player),
                                    generation,
                                    world: actor.reservation.world,
                                })
                        })
                        .collect();
                    let bots = self.bot_occupant_targets(key.index);
                    for target in targets.into_iter().chain(bots) {
                        self.apply_ground_character_effect(
                            target,
                            character::Request::VehicleDeathOccupant {
                                last_attacker: attacker,
                                vehicle_vector: [position.x, position.y, position.z],
                            },
                            bot_plant,
                            output,
                        )?;
                    }
                }
                Effect::DestructionExplosion(destruction)
                | Effect::WreckExplosion { destruction, .. } => {
                    let position = match event.effect {
                        Effect::WreckExplosion { position, .. } => {
                            if self.v212_ground_hidden(key.index) {
                                output.audit.push(json!({"op":"unsent_ground_wreck_blast_skipped","vehicle":key.object_id()}));
                                continue;
                            }
                            position
                        }
                        _ => {
                            self.ground_runtime
                                .as_ref()
                                .and_then(|r| r.get(key.index))
                                .ok_or("unknown_ground_vehicle")?
                                .pose
                                .position
                        }
                    };
                    let origin = [position.x, position.y, position.z];
                    if frame.domination_blast.is_some() {
                        self.stage_domination_ground_explosion(
                            frame,
                            key,
                            destruction,
                            origin,
                            output,
                        )?;
                    } else {
                        self.stage_acquisition_destruction_explosion(
                            frame,
                            key,
                            destruction,
                            origin,
                            output,
                        )?;
                    }
                }
                Effect::RequestFspDeactivation {
                    objective,
                    attacker,
                    forced: true,
                } => {
                    let world = self
                        .active
                        .iter()
                        .chain(self.peers.values())
                        .next()
                        .ok_or("acquisition_ground_world_missing")?
                        .reservation
                        .world;
                    let team = match bot_plant {
                        Some(source)
                            if source.world == world && source.round == self.round_number =>
                        {
                            source.team
                        }
                        Some(_) => return Err("stale_bot_plant_ground_source"),
                        None => self.character_team_in_world(attacker, world).unwrap_or(0),
                    };
                    if bot_plant.is_some() {
                        output
                            .audit
                            .push(json!({"op":"acquisition_ground_forced_fsp_source",
                            "objective":objective,"source_team":team,"attacker":attacker}));
                    }
                    forced_fsp.push((objective, attacker, team));
                }
                Effect::DismountOccupants => {
                    let vehicle = self
                        .current_ground_vehicle(key.index)
                        .ok_or("unknown_ground_vehicle")?;
                    let bots = self.stage_acquisition_ground_ejection(&vehicle, output.now)?;
                    for (bot, receipt) in bots {
                        output.audit.push(receipt);
                        let id = 0x0380_0000 | u32::from(bot);
                        if let Some(state) = output.native.get_mut(&id) {
                            state.associated_vehicle =
                                Some(protocol::VictimWasMounted::NoAssociatedVehicle);
                        }
                    }
                    for actor in self
                        .active
                        .iter()
                        .chain(self.peers.values())
                        .filter(|actor| !actor.is_mounted())
                    {
                        let id = 0x0380_0000 | u32::from(actor.reservation.player);
                        if let Some(state) = output.native.get_mut(&id) {
                            state.associated_vehicle =
                                Some(protocol::VictimWasMounted::NoAssociatedVehicle);
                        }
                    }
                }
                Effect::QueueRespawn => {
                    let team = self
                        .ground_vehicles
                        .as_ref()
                        .and_then(|catalog| catalog.vehicle(key.index))
                        .ok_or("unknown_ground_vehicle")?
                        .team;
                    frame.waves.queue(team, key)?;
                    let ground = self
                        .ground_runtime
                        .as_mut()
                        .ok_or("ground_vehicle_runtime_required")?;
                    for queued in ground.admit_queued_respawn(key)? {
                        output.audit.push(json!({"op":"acquisition_ground_effect",
                            "vehicle":key.object_id(),"effect":format!("{:?}", queued.effect)}));
                    }
                    *output.changes.entry(key.index).or_default() |= 1 << 5;
                }
                Effect::VehicleDestroyed { .. }
                | Effect::RemovePhysics
                | Effect::AddPhysics
                | Effect::ActivateHulk { .. }
                | Effect::DeactivateHulk
                | Effect::SpawnDelaySet(_) => {}
                _ => return Err("unexpected_acquisition_ground_update_effect"),
            }
        }
        Ok(())
    }

    /// The living bots aboard vehicle `index`, by seat.
    fn bot_occupant_targets(&self, index: u16) -> Vec<character::Target> {
        let mut aboard: Vec<_> = self.bots_aboard(index).collect();
        aboard.sort_by_key(|(_, seat)| seat.seat);
        let world = self
            .active
            .iter()
            .chain(self.peers.values())
            .map(|actor| actor.reservation.world)
            .next();
        aboard
            .into_iter()
            .filter_map(|(bot, _)| {
                let held = &self.bot_registry.bots[&bot];
                Some(character::Target {
                    character_id: 0x0380_0000 | u32::from(bot),
                    generation: held.target.runtime.filter(|_| held.health > 0)?.generation,
                    world: world?,
                })
            })
            .collect()
    }

    fn apply_ground_character_effect(
        &mut self,
        target: character::Target,
        request: character::Request,
        bot_plant: Option<crate::objective_control::BotPlantSource>,
        output: &mut Effects<'_>,
    ) -> Result<(), &'static str> {
        let state = output
            .native
            .get_mut(&target.character_id)
            .ok_or("acquisition_character_native_state_missing")?;
        let plan = self.plan_character_effect_with_bot_origin(
            target, request, *state, output.now, bot_plant,
        )?;
        output.audit.push(plan.audit().clone());
        output
            .messages
            .extend(self.commit_acquisition_character_effect(plan, state)?);
        Ok(())
    }

    fn stage_domination_ground_explosion(
        &mut self,
        frame: &GroundFrame<'_>,
        key: Key,
        blast: ground::Destruction,
        origin: [f32; 3],
        output: &mut Effects<'_>,
    ) -> Result<(), &'static str> {
        if self.unsent_ground(key.index) {
            output
                .audit
                .push(json!({"op":"domination_unsent_ground_blast_skipped",
                "vehicle":key.object_id()}));
            return Ok(());
        }
        let (collision, material_penetration) = frame
            .domination_blast
            .ok_or("domination_ground_blast_context_required")?;
        let source = self
            .ground_runtime
            .as_ref()
            .and_then(|r| r.get(key.index))
            .filter(|vehicle| vehicle.key == key)
            .ok_or("stale_domination_ground_candidate")?;
        let mut work = self.collect_domination_blast(
            BlastSource::Ground {
                body_id: key.object_id(),
            },
            source.blast_attacker(),
            InstantaneousBlast {
                origins: vec![origin],
                inner_radius: blast.half_radius,
                outer_radius: blast.full_radius,
                damage: blast.damage,
                material_penetration,
            },
            collision,
        )?;
        if let crate::domination_structural_world::DamageWork::Blast { bot_plant, .. } = &mut work {
            *bot_plant = source.bot_plant_source;
        }
        let result = self.stage_domination_damage_with_ground(
            &mut AreaDamageState::default(),
            output.native,
            frame.now,
            std::slice::from_ref(&work),
            frame.policy,
        )?;
        output.helo_doses.extend(result.helo_doses);
        output.audit.extend(result.audit);
        output.messages.extend(result.messages);
        for index in result.changed_ground {
            *output.changes.entry(index).or_default() |= 1 << 18;
        }
        Ok(())
    }

    fn stage_acquisition_destruction_explosion(
        &mut self,
        frame: &GroundFrame<'_>,
        key: Key,
        blast: ground::Destruction,
        origin: [f32; 3],
        output: &mut Effects<'_>,
    ) -> Result<(), &'static str> {
        if blast.damage == 0. || blast.full_radius == 0. {
            return Ok(());
        }
        if blast.half_radius <= 0. || blast.half_radius >= blast.full_radius {
            return Err("invalid_acquisition_ground_destruction_radii");
        }
        let scene = self
            .collision_world
            .as_ref()
            .filter(|scene| {
                scene.stats().triangles != 0
                    && self
                        .spawn_catalog
                        .as_ref()
                        .is_some_and(|spawns| spawns.map_name() == scene.metadata().map_name)
            })
            .ok_or("acquisition_destruction_collision_world_required")?
            .clone();
        // Blast exposure crosses what the retail blast row collides with.
        let blast_row = self
            .acquisition_gameplay
            .as_ref()
            .map(|runtime| runtime.setup.filter_rows[crate::collision::BLAST_QUERY_LAYER])
            .or_else(|| scene.query_row(crate::collision::BLAST_QUERY_LAYER));
        let source = self
            .ground_runtime
            .as_ref()
            .and_then(|ground| ground.get(key.index))
            .filter(|vehicle| vehicle.key == key)
            .ok_or("stale_acquisition_ground_candidate")?;
        let attacker = source.blast_attacker();
        let bot_plant = source.bot_plant_source;
        let source_id = u64::from(key.object_id());
        let snapshot = self.dynamic_collision_snapshot(frame.filter_row)?;
        let world = snapshot.context().0.world_id;
        let radius = Geometry::Sphere {
            radius: f64::from(blast.full_radius),
        };
        let limits = frame.limits;
        let mut budget = limits.max_support_points;
        let mut los_budget = 1_000_000;
        let attacker_team = match bot_plant {
            Some(source) if source.world == world && source.round == self.round_number => {
                Some(source.team)
            }
            Some(_) => return Err("stale_bot_plant_ground_source"),
            None => self.character_team_in_world(attacker, world),
        };
        for body in snapshot.bodies() {
            if body.target.key.id == source_id
                || frame.filter_row & (1 << body.layer) == 0
                || !geometry::penetrates(
                    &radius,
                    Pose::at(origin.map(f64::from)),
                    &body.shape,
                    body.pose,
                    limits,
                    &mut budget,
                )?
            {
                continue;
            }
            let id = u32::try_from(body.target.key.id)
                .map_err(|_| "invalid_acquisition_explosion_target")?;
            let character_target = character::Target {
                character_id: id,
                generation: body.target.key.generation,
                world,
            };
            let ground_target = Key {
                index: id as u16,
                generation: body.target.key.generation,
            };
            let point = match body.target.kind {
                TargetKind::Character => {
                    let actor = self
                        .active
                        .iter()
                        .chain(self.peers.values())
                        .find(|a| a.reservation.player == id as u16);
                    // The qualified ground seats of all supported models protect occupants from this radius callback.
                    let seated_bot = actor.is_none()
                        && self
                            .bot_registry
                            .bots
                            .get(&(id as u16))
                            .and_then(|bot| bot.seat?.ground())
                            .is_some();
                    if seated_bot
                        || actor.is_some_and(|a| {
                            a.ground_seat.is_some() || a.life.damage_health().is_none()
                        })
                    {
                        continue;
                    }
                    let height = actor.map_or(2., |a| {
                        a.owner_fields.state.map_or(2., |state| {
                            [2., 0.8, 0.3, 1.8]
                                .get(usize::from(state.stance))
                                .copied()
                                .unwrap_or(1.)
                        })
                    });
                    let mut point = self.acquisition_character_position(character_target)?;
                    point[1] += height;
                    point
                }
                TargetKind::GroundVehicle => {
                    let Some(vehicle) = self
                        .ground_runtime
                        .as_ref()
                        .and_then(|r| r.get(ground_target.index))
                        .filter(|v| {
                            v.key == ground_target && !v.is_dead() && !matches!(v.state, 4 | 5)
                        })
                    else {
                        continue;
                    };
                    [
                        vehicle.pose.position.x,
                        vehicle.pose.position.y,
                        vehicle.pose.position.z,
                    ]
                }
                _ => return Err("unsupported_acquisition_explosion_target"),
            };
            let direction: [f32; 3] = std::array::from_fn(|axis| point[axis] - origin[axis]);
            let distance = direction.iter().map(|v| v * v).sum::<f32>().sqrt();
            let scale = destruction_scale(blast, distance);
            if scale <= 0. {
                continue;
            }
            // Replacement hard LOS over the authored compiled map. Runtime
            // material penetration and dynamic occluders are separate fidelity work.
            if distance > 0.
                && scene
                    .raycast_row_bounded(
                        origin.map(f64::from),
                        point.map(f64::from),
                        blast_row,
                        &mut los_budget,
                    )
                    .map_err(|_| "acquisition_destruction_static_los_failed")?
                    .nearest
                    .is_some_and(|hit| hit.fraction < 1.)
            {
                output
                    .audit
                    .push(json!({"op":"acquisition_destruction_static_los_blocked","target":id}));
                continue;
            }
            match body.target.kind {
                TargetKind::Character => {
                    self.apply_ground_character_effect(
                        character_target,
                        character::Request::VehicleExplosion {
                            raw_hp: blast.damage * scale,
                            from_direction: if distance > 0. {
                                direction.map(|v| v / distance)
                            } else {
                                [0.; 3]
                            },
                            attacker,
                        },
                        bot_plant,
                        output,
                    )?;
                }
                TargetKind::GroundVehicle => {
                    let creation = self
                        .current_ground_vehicle(ground_target.index)
                        .ok_or("unknown_ground_vehicle")?;
                    let hp = frame
                        .policy
                        .ok_or("ground_damage_policy_required")?
                        .blast_amount(
                            &creation,
                            TargetDamageParameters {
                                amount: blast.damage,
                                armor_pierce: 0.,
                                armor_redux: 0.,
                            },
                            scale,
                            attacker_team == Some(body.target.team),
                        )?;
                    let changes = self
                        .ground_runtime
                        .as_mut()
                        .ok_or("ground_vehicle_runtime_required")?
                        .apply_blast_with_bot_origin(ground_target, hp, attacker, bot_plant)?;
                    if !changes.is_empty() {
                        *output.changes.entry(ground_target.index).or_default() |= 1 << 18;
                        output.audit.push(json!({"op":"acquisition_destruction_ground_blast","target":id,"hp":hp,"root":body.root}));
                    }
                }
                _ => return Err("unsupported_acquisition_explosion_target"),
            }
        }
        Ok(())
    }
}

fn destruction_scale(blast: ground::Destruction, distance: f32) -> f32 {
    if distance <= blast.half_radius {
        (-0.5_f32).mul_add(distance / blast.half_radius, 1.)
    } else if distance < blast.full_radius {
        (-0.5_f32).mul_add(
            (distance - blast.half_radius) / (blast.full_radius - blast.half_radius),
            0.5,
        )
    } else {
        0.
    }
}
