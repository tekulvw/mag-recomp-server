use super::*;

struct Target {
    id: u32,
    vehicle: bool,
    team: u8,
    position: Point,
    speed: f32,
}

impl Mine {
    fn triggers(&self, target: &Target) -> bool {
        let r = self.rule;
        if r.kind == Kind::Remote
            || (r.kind == Kind::Vehicle) != target.vehicle
            || self.source.team == target.team
            || target.speed < r.speed
        {
            return false;
        }
        let offset = delta(target.position, self.origin);
        offset[1].abs() <= r.height
            && length(offset) <= r.radius
            && self.cone(offset, r.trigger_cos)
    }
}

fn inactive(index: u16, now: Duration, profile: WireProfile) -> Result<Vec<u8>> {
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

    pub(crate) fn mine_ground_in_cone(&self, id: u32, offset: Point) -> bool {
        self.deployables
            .as_ref()
            .and_then(|s| s.live.get(&(id as u16)))
            .is_some_and(|m| m.source.projectile_id == id && m.cone(offset, m.rule.blast_cos))
    }

    fn sample_mine_targets(&mut self, now: Duration) -> Vec<Target> {
        let state = self.deployables.as_ref().unwrap();
        let elapsed = state.sampled.map_or(CHECK, |t| now.saturating_sub(t));
        if elapsed < CHECK {
            return Vec::new();
        }
        let mut positions = BTreeMap::new();
        let mut targets = Vec::new();
        let mut add = |key: (u32, u32), vehicle, team, position| {
            let speed = state.previous.get(&key).map_or(0., |&old| {
                length(delta(position, old)) / elapsed.as_secs_f32()
            });
            positions.insert(key, position);
            targets.push(Target {
                id: key.0,
                vehicle,
                team,
                position,
                speed,
            });
        };
        for a in self.active.iter().chain(self.peers.values()) {
            if a.life.is_alive()
                && a.entered_game
                && a.ready_for_updates
                && !a.is_mounted()
                && let Some(sample) = a.tracking.sample
            {
                add(
                    (
                        0x0380_0000 | u32::from(a.reservation.player),
                        a.allocation_sequence as u32,
                    ),
                    false,
                    a.team(),
                    point(sample.position),
                );
            }
        }
        for b in self.bot_combat_snapshots() {
            if b.health_quarter_points > 0 {
                add(
                    (0x0300_0000 | u32::from(b.object_index), b.generation),
                    false,
                    b.team,
                    point(b.position),
                );
            }
        }
        if let Some(ground) = &self.ground_runtime {
            for v in ground
                .vehicles()
                .filter(|v| v.state == 2 && !v.is_dead() && !v.is_dying())
            {
                if let Some(row) = self.current_ground_vehicle(v.key.index) {
                    add(
                        (v.key.object_id(), v.key.generation),
                        true,
                        row.team,
                        point(v.pose.position),
                    );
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
        let state = self.deployables.as_ref().unwrap();
        if state.live.is_empty()
            && state.spent.is_empty()
            && state.last.is_empty()
            && state.recipients.values().all(BTreeMap::is_empty)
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
        state
            .last
            .retain(|id, _| fighting && actors.contains_key(id));
        state.recipients.retain(|id, _| actors.contains_key(id));
        let stale: Vec<_> = state
            .live
            .values()
            .filter(|m| {
                !fighting
                    || !actors
                        .get(&m.source.allocation_sequence)
                        .is_some_and(|a| m.current(a, self.round_number))
            })
            .map(Mine::index)
            .collect();
        if !stale.is_empty() {
            self.record(json!({"op":"deployable_retire","indices":stale}), wall)?;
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
            if m.fired {
                due.push(m.clone());
                continue;
            }
            if !m.armed(now) {
                continue;
            }
            for t in targets.iter().filter(|t| m.triggers(t)) {
                if queries == 0 {
                    break;
                }
                queries -= 1;
                next = (m.index() + 1) % CAP;
                let mut anchor = t.position;
                anchor[1] += 0.6;
                if self.mine_visible(m.origin, anchor).unwrap_or(false) {
                    triggers.push(json!({"index":m.index(),"target":t.id,"position":t.position,"speed":t.speed}));
                    due.push(m.clone());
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
            self.deployables
                .as_mut()
                .unwrap()
                .live
                .get_mut(&m.index())
                .unwrap()
                .fired = true
        }
        let mut messages = Vec::new();
        for m in due.into_iter().take(4) {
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
        self.publish_mines(now)?;
        Ok(messages)
    }

    // Reconcile each recipient independently, including late joiners. Removals
    // precede reuse. Slow recipients resume from their own reliable FIFO.
    fn publish_mines(&mut self, now: Duration) -> Result<()> {
        let state = self.deployables.as_mut().unwrap();
        for a in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|a| a.initial_objects.is_some() && !a.replication_backlogged)
        {
            let known = state.recipients.entry(a.allocation_sequence).or_default();
            let mut room = a
                .shared_queue_limit
                .saturating_sub(a.ordinary_shared_len())
                .min(8);
            let gone = known
                .iter()
                .filter(|(i, placed)| state.live.get(i).is_none_or(|m| m.placed != **placed))
                .map(|(&i, _)| i)
                .take(room)
                .collect::<Vec<_>>();
            for i in gone {
                a.queue_shared(inactive(i, now, self.wire_profile)?);
                known.remove(&i);
                room -= 1;
            }
            for (&i, m) in &state.live {
                if room == 0 {
                    break;
                }
                // State zero runs the native proximity strategy. Arming is local.
                if m.source.world == a.reservation.world && known.get(&i) != Some(&m.placed) {
                    a.queue_shared(m.packet(0, now, self.wire_profile)?);
                    known.insert(i, m.placed);
                    room -= 1;
                }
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
        let world = m.source.world;
        let packet = m.packet(2, now, self.wire_profile)?;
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
            effects.check_extra_shared(self, world, 2)?;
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
                self.deployables.as_mut().unwrap().live.remove(&m.index());
                return Ok(Vec::new());
            }
        };
        self.record(
            json!({"op":"deployable_blast","index":m.index(),"source":m.source,"origin":m.origin,
            "effects":effects.audit(),"ground":ground.as_ref().map(|g|&g.audit)}),
            wall,
        )?;
        let messages = self.install_character_effects_after_record(effects, &mut native);
        let mut damage = None;
        if let Some(g) = ground {
            if let Some(after) = g.after {
                self.ground_runtime = Some(after);
                self.revoke_stale_bot_ground_turrets();
            }
            damage = g.packet;
        }
        let state = self.deployables.as_mut().unwrap();
        state.live.remove(&m.index());
        for a in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|a| a.initial_objects.is_some() && a.reservation.world == world)
        {
            a.queue_shared(packet.clone());
            state
                .recipients
                .entry(a.allocation_sequence)
                .or_default()
                .insert(m.index(), m.placed);
            if let Some(p) = &damage {
                a.queue_shared(p.clone())
            }
        }
        Ok(messages)
    }
}
