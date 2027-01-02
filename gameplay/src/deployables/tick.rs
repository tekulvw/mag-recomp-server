use super::*;

// Character field 4's six-bit state distinguishes prone from deployed prone.
const PRONE: u8 = 18;

struct Target {
    id: u32,
    generation: u32,
    vehicle: bool,
    team: u8,
    position: Point,
    previous: Point,
    speed: f32,
}

impl Target {
    fn closest_to(&self, origin: Point) -> Point {
        let path = delta(self.position, self.previous);
        let dot = |p: Point| (0..3).map(|i| path[i] * p[i]).sum::<f32>();
        let squared = dot(path);
        if squared == 0. {
            return self.position;
        }
        let t = (dot(delta(origin, self.previous)) / squared).clamp(0., 1.);
        std::array::from_fn(|i| self.previous[i] + t * path[i])
    }
}

impl Mine {
    fn trigger_point(&self, target: &Target) -> Option<Point> {
        let r = self.rule;
        if r.kind == Kind::Remote
            || (r.kind == Kind::Vehicle) != target.vehicle
            || self.source.team == target.team
            || target.speed < r.speed
        {
            return None;
        }
        let position = if target.vehicle {
            target.closest_to(self.origin)
        } else {
            target.position
        };
        let offset = delta(position, self.origin);
        (offset[1].abs() <= r.height
            && length(offset) <= r.radius
            && self.cone(offset, r.trigger_cos))
        .then_some(position)
    }
}

pub(super) fn inactive(index: u16, now: Duration, profile: WireProfile) -> Result<Vec<u8>> {
    let mut bits = BitWriter::with_profile(profile);
    UpdateHeader {
        sequence: 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 4,
        timestamp_ms: now.as_millis() as u32,
    }
    .encode(&mut bits)?;
    bits.write(1, 1)?;
    bits.write(index.into(), 16)?;
    bits.write(1, 1)?;
    bits.write(0, 8)?; // false, then seven unchanged fields
    bits.write(0, 1)?;
    Ok(bits.finish())
}

impl<W: Write> Engine<W> {
    pub(crate) fn is_live_mine_source(&self, id: u32, attacker: u32) -> bool {
        self.deployables
            .as_ref()
            .and_then(|s| s.live.get(&(id as u16)))
            .is_some_and(|m| {
                m.source.projectile_id == id
                    && m.source.round == self.round_number
                    && attacker == 0x0380_0000 | u32::from(m.source.player)
            })
    }

    pub(crate) fn mine_trigger_position(
        &self,
        id: u32,
        vehicle: TargetKey,
    ) -> Option<CharacterPosition> {
        let mine = self.deployables.as_ref()?.live.get(&(id as u16))?;
        let (key, [x, y, z]) = mine.vehicle_trigger?;
        (mine.source.projectile_id == id && key == vehicle).then_some(CharacterPosition { x, y, z })
    }

    pub(crate) fn mine_ground_in_cone(&self, id: u32, offset: Point) -> bool {
        self.deployables
            .as_ref()
            .and_then(|s| s.live.get(&(id as u16)))
            .is_some_and(|m| m.source.projectile_id == id && m.cone(offset, m.rule.blast_cos))
    }

    // Read the live seat before committing any effects of this blast. A latched
    // contact remembers a position, never a driver. Bots have no owned skills.
    pub(crate) fn vehicle_mine_resistance(
        &self,
        id: u32,
        key: crate::acquisition_ground_runtime::Key,
    ) -> f32 {
        if self.v212.is_none() || id >> 24 != 4 {
            return 0.;
        }
        let Some(mine) = self
            .deployables
            .as_ref()
            .and_then(|s| s.live.get(&(id as u16)))
        else {
            return 0.;
        };
        // 2.12 accepts Vehicle and CharacterAndVehicle. Remote uses Player (4).
        if mine.source.projectile_id != id
            || mine.rule.kind != Kind::Vehicle
            || self
                .ground_runtime
                .as_ref()
                .and_then(|g| g.get(key.index))
                .is_none_or(|v| v.key != key)
        {
            return 0.;
        }
        self.peers
            .values()
            .chain(self.active.iter())
            .find(|a| {
                a.reservation.world == mine.source.world
                    && self.ground_driver_authority(a, key.index)
            })
            .map_or(0., |a| a.modifiers.value("kCharModVehicleMineResistance"))
    }

    fn sample_mine_targets(&mut self, now: Duration) -> Vec<Target> {
        let state = self.deployables.as_ref().unwrap();
        let elapsed = state.sampled.map_or(CHECK, |t| now.saturating_sub(t));
        if elapsed < CHECK {
            return Vec::new();
        }
        let mut positions = BTreeMap::new();
        let mut targets = Vec::new();
        let mut sample_target = |key: (u32, u32), vehicle, team, position| {
            let previous = state.previous.get(&key).copied().unwrap_or(position);
            let speed = length(delta(position, previous)) / elapsed.as_secs_f32();
            positions.insert(key, position);
            Target {
                id: key.0,
                generation: key.1,
                vehicle,
                team,
                position,
                previous,
                speed,
            }
        };
        for a in self.active.iter().chain(self.peers.values()) {
            if a.life.is_alive()
                && a.entered_game
                && a.ready_for_updates
                && !a.is_mounted()
                && let Some(sample) = a.tracking.sample
            {
                let target = sample_target(
                    (
                        0x0380_0000 | u32::from(a.reservation.player),
                        a.allocation_sequence as u32,
                    ),
                    false,
                    a.team(),
                    point(sample.position),
                );
                // Keep the speed baseline for the next upright sample. On foot
                // only claymores check proximity. Blast victims are independent.
                if self.v212.is_some()
                    && !a.revive_state_pending
                    && a.owner_fields.state.is_some_and(|s| s.state == PRONE)
                    && a.modifiers.value("kCharModBypassMinesWhileProne") > 0.
                {
                    continue;
                }
                targets.push(target);
            }
        }
        for b in self.bot_combat_snapshots() {
            if b.health_quarter_points > 0 {
                targets.push(sample_target(
                    (0x0300_0000 | u32::from(b.object_index), b.generation),
                    false,
                    b.team,
                    point(b.position),
                ));
            }
        }
        if let Some(ground) = &self.ground_runtime {
            for v in ground
                .vehicles()
                .filter(|v| v.state == 2 && !v.is_dead() && !v.is_dying())
            {
                if let Some(row) = self.current_ground_vehicle(v.key.index) {
                    targets.push(sample_target(
                        (v.key.object_id(), v.key.generation),
                        true,
                        row.team,
                        point(v.pose.position),
                    ));
                }
            }
        }
        let state = self.deployables.as_mut().unwrap();
        state.previous = positions;
        state.sampled = Some(now);
        targets
    }

    pub(crate) fn tick_deployables(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>> {
        self.tick_mines(now, wall, 4)
    }

    pub(super) fn tick_mines(
        &mut self,
        now: Duration,
        wall: u64,
        blast_limit: usize,
    ) -> Result<Vec<OutboundMessage>> {
        let state = self.deployables.as_ref().unwrap();
        if state.live.is_empty()
            && state.spent.is_empty()
            && state.last.is_empty()
            && !state.dirty
            && state.pending.is_empty()
        {
            return Ok(Vec::new());
        }
        let fighting = self.match_started && self.round_combat_allowed(now);
        let actors = self
            .active
            .iter()
            .chain(self.peers.values())
            .map(|a| (a.allocation_sequence, a))
            .collect::<BTreeMap<_, _>>();
        let state = self.deployables.as_mut().unwrap();
        state.spent.retain(|(id, life, _), _| {
            fighting
                && actors
                    .get(id)
                    .is_some_and(|a| a.life.damage_health().is_some_and(|(g, _)| g == *life))
        });
        state.last.retain(|id, time| {
            fighting
                && actors.contains_key(id)
                && now.saturating_sub(*time) < Duration::from_secs(1)
        });
        state.recipients.retain(|id, _| actors.contains_key(id));
        state.pending.retain(|id, _| actors.contains_key(id));
        if !state.live.is_empty() {
            for (&id, a) in &actors {
                if a.initial_objects.is_some()
                    && let std::collections::btree_map::Entry::Vacant(slot) =
                        state.recipients.entry(id)
                {
                    slot.insert(Replica::default());
                    state.pending.insert(id, a.reservation.id.clone());
                }
            }
        }
        let stale: Vec<_> = state
            .live
            .values()
            .filter(|m| {
                if let Some(t) = m.exploded {
                    return m.source.round != self.round_number
                        || now.saturating_sub(t) >= Duration::from_secs(2);
                }
                !fighting
                    || !actors
                        .get(&m.source.allocation_sequence)
                        .is_some_and(|a| m.current(a, self.round_number))
            })
            .map(Mine::index)
            .collect();
        if !stale.is_empty() {
            self.record(json!({"op":"deployable_retire","indices":stale}), wall)?;
            self.deployables.as_mut().unwrap().dirty = true;
            for i in stale {
                self.deployables.as_mut().unwrap().live.remove(&i);
            }
        }
        let targets = if self.deployables.as_ref().unwrap().live.is_empty() {
            let state = self.deployables.as_mut().unwrap();
            state.previous.clear();
            state.sampled = None;
            Vec::new()
        } else {
            self.sample_mine_targets(now)
        };
        let state = self.deployables.as_ref().unwrap();
        let mut due = Vec::new();
        let mut triggers = Vec::new();
        let mut queries = 32;
        let mut next = state.scan_start;
        // Rotate the first query under load so a crowded area cannot
        // permanently prevent checks elsewhere.
        for (_, m) in state
            .live
            .range(state.scan_start..)
            .chain(state.live.range(..state.scan_start))
        {
            if m.exploded.is_some() {
                continue;
            }
            if m.fired {
                due.push(m.clone());
                continue;
            }
            if !m.armed(now) {
                continue;
            }
            for t in &targets {
                let Some(position) = m.trigger_point(t) else {
                    continue;
                };
                if queries == 0 {
                    break;
                }
                queries -= 1;
                next = (m.index() + 1) % CAP;
                let mut anchor = position;
                if !t.vehicle {
                    anchor[1] += 0.6;
                }
                if self.mine_visible(m.origin, anchor).unwrap_or(false) {
                    triggers.push(json!({"index":m.index(),"target":t.id,"position":position,"speed":t.speed}));
                    let mut triggered = m.clone();
                    if t.vehicle {
                        triggered.vehicle_trigger = Some((
                            TargetKey {
                                id: u64::from(t.id),
                                generation: t.generation,
                            },
                            position,
                        ));
                    }
                    due.push(triggered);
                    break;
                }
            }
        }
        if !triggers.is_empty() {
            self.record(json!({"op":"deployable_trigger","triggers":triggers}), wall)?;
        }
        self.deployables.as_mut().unwrap().scan_start = next;
        // Keep triggered mines latched while processing at most four blasts per tick.
        for m in &due {
            let live = self
                .deployables
                .as_mut()
                .unwrap()
                .live
                .get_mut(&m.index())
                .unwrap();
            live.fired = true;
            live.vehicle_trigger = m.vehicle_trigger;
        }
        let mut messages = Vec::new();
        for m in due.into_iter().take(blast_limit) {
            if !self
                .active
                .iter()
                .chain(self.peers.values())
                .any(|a| m.current(a, self.round_number))
            {
                continue;
            }
            messages.extend(self.explode_mine(&m, now, wall)?);
        }
        let state = self.deployables.as_ref().unwrap();
        if state.dirty || !state.pending.is_empty() {
            self.publish_mines(now)?;
        }
        Ok(messages)
    }

    // Reconcile each recipient independently, including late joiners. Removals
    // precede reuse. Slow recipients resume from their own reliable FIFO.
    fn publish_mines(&mut self, now: Duration) -> Result<()> {
        let gate = self.shared_drain_gate();
        let state = self.deployables.as_mut().unwrap();
        if std::mem::take(&mut state.dirty) {
            for a in self
                .active
                .iter()
                .chain(self.peers.values())
                .filter(|a| a.initial_objects.is_some())
            {
                state
                    .pending
                    .entry(a.allocation_sequence)
                    .or_insert_with(|| a.reservation.id.clone());
            }
        }
        for (id, reservation) in std::mem::take(&mut state.pending) {
            let Some(a) = self
                .active
                .as_mut()
                .filter(|a| a.allocation_sequence == id)
                .or_else(|| self.peers.get_mut(&reservation))
            else {
                continue;
            };
            if a.allocation_sequence != id || a.replication_backlogged {
                continue;
            }
            let mut room = a.bot_snapshot_room().min(8);
            if a.initial_objects.is_none() || !gate.admits(a) || room == 0 {
                state.pending.insert(id, reservation);
                continue;
            }
            let known = &mut state.recipients.entry(id).or_default().known;
            let gone = known
                .iter()
                .filter(|(i, (serial, _))| state.live.get(i).is_none_or(|m| m.serial != *serial))
                .map(|(&i, _)| i)
                .take(room + 1)
                .collect::<Vec<_>>();
            let mut more = gone.len() > room;
            for i in gone.into_iter().take(room) {
                a.queue_shared(inactive(i, now, self.wire_profile)?);
                known.remove(&i);
                room -= 1;
            }
            for (&i, m) in &state.live {
                let snapshot = (m.serial, m.exploded.is_some());
                if m.source.world == a.reservation.world && known.get(&i) != Some(&snapshot) {
                    if room == 0 {
                        more = true;
                        break;
                    }
                    let code = if snapshot.1 { 2 } else { 0 };
                    a.queue_shared(m.packet(code, now, self.wire_profile)?);
                    known.insert(i, snapshot);
                    room -= 1;
                }
            }
            if more {
                state.pending.insert(id, reservation);
            }
        }
        Ok(())
    }

    fn mine_doses(&self, m: &Mine) -> Result<Vec<(character::Target, character::Request)>> {
        let blast = m.rule.blast;
        let origin = m.origin.map(f64::from);
        let world = m.source.world;
        let pose = OnFootBlastPose::default();
        let hits = if let Some(scene) = self.static_frag_world() {
            self.collect_static_frag_blast(
                scene,
                world,
                origin,
                blast.half_radius_m,
                blast.outer_radius_m,
                pose,
                &mut Vec::new(),
            )?
        } else {
            let collision = if let Some(d) = &self.domination_gameplay {
                d.frag_blast_collision()
            } else {
                self.acquisition_gameplay
                    .as_ref()
                    .and_then(|r| r.blast_collision())
                    .ok_or("mine_requires_blast_world")?
            };
            let scene = self.dynamic_collision_snapshot(collision.filter_rows[6])?;
            self.collect_character_blast(
                world,
                CharacterBlastShape {
                    origin,
                    half_radius_m: blast.half_radius_m,
                    outer_radius_m: blast.outer_radius_m,
                    material_penetration: blast.material_penetration,
                },
                collision,
                &scene,
                pose,
            )?
        };
        let attacker = self.hospital_rocket_blast_attacker(&m.source)?;
        Ok(hits
            .into_iter()
            .filter(|hit| m.cone(hit.direction.map(|v| v * hit.distance), m.rule.blast_cos))
            .map(|hit| {
                (
                    hit.target,
                    character::Request::HospitalRocketExplosion {
                        raw_hp: blast.character_hp * hit.scale,
                        from_direction: hit.direction,
                        attacker,
                        projectile_id: m.source.projectile_id,
                    },
                )
            })
            .collect())
    }

    fn explode_mine(&mut self, m: &Mine, now: Duration, wall: u64) -> Result<Vec<OutboundMessage>> {
        let prepare = (|| {
            let doses = self.mine_doses(m)?;
            let native = self.owned_acquisition_characters();
            let effects = self.prepare_rocket_character_effects(&m.source, &doses, &native, now)?;
            let ground = (self.ground_frag_areas().is_some() && self.ground_runtime.is_some())
                .then(|| {
                    self.prepare_underbarrel_acquisition_ground(
                        &m.source,
                        m.origin.map(f64::from),
                        TargetDamageParameters {
                            amount: m.rule.blast.vehicle_hp,
                            armor_pierce: 0.,
                            armor_redux: 0.,
                        },
                        m.rule.blast,
                        now,
                    )
                })
                .transpose()?;
            self.check_acquisition_character_effects(&effects, &native)?;
            Ok::<_, &'static str>((effects, native, ground))
        })();
        let (effects, mut native, ground) = match prepare {
            Ok(fx) => fx,
            Err("reward_notifications_full" | "hospital_rocket_publication_budget_exceeded") => {
                return Ok(Vec::new());
            }
            Err(reason) => {
                self.record(
                    json!({"op":"deployable_failed","index":m.index(),"reason":reason}),
                    wall,
                )?;
                let state = self.deployables.as_mut().unwrap();
                state.live.remove(&m.index());
                state.dirty = true;
                return Ok(Vec::new());
            }
        };
        self.record(
            json!({"op":"deployable_blast","index":m.index(),"source":m.source,"origin":m.origin,
            "effects":effects.audit(),"ground":ground.as_ref().map(|g|&g.audit)}),
            wall,
        )?;
        let messages = self.install_character_effects_after_record(effects, &mut native);
        if let Some(g) = ground {
            if let Some(after) = g.after {
                self.ground_runtime = Some(after);
                self.revoke_stale_bot_ground_turrets();
            }
            if let Some(packet) = g.packet {
                self.broadcast_ground_packet(packet);
            }
        }
        let state = self.deployables.as_mut().unwrap();
        state.live.get_mut(&m.index()).unwrap().exploded = Some(now);
        state.dirty = true;
        Ok(messages)
    }
}
