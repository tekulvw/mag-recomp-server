use super::*;
use crate::{
    event_decode::DecodedEvent, protocol::GameMessage, retail_combat::RetailBulletProfile,
};

enum Change {
    Place(Box<Mine>, Vec<u8>),
    Remove(u16, bool),
    Remote(Vec<u16>),
    Hit(u16, f32),
}

fn equipped(actor: &Active, gear: u8) -> Option<u16> {
    let kit = actor.equipped_loadout()?;
    *kit.current_inventory()?.slots.get(usize::from(gear))?
}

impl<W: Write> Engine<W> {
    // The caller has checked the native client route and reservation triple.
    pub(crate) fn deployable_event(
        &mut self,
        event: &DecodedEvent<'_>,
        now: Duration,
        wall: u64,
    ) -> Result<bool> {
        let a = self.active.as_ref().ok_or("no_reservation")?;
        let state = self.deployables.as_ref().ok_or("deployables_disabled")?;
        let (action, detail, change) = match &event.message {
            Ok(GameMessage::FireGrenade(req)) => {
                let gear = req.ammo_index;
                let Some(item) = equipped(a, gear) else {
                    return Ok(false);
                };
                let Some(rule) = state
                    .catalog
                    .0
                    .get(&(a.reservation.character.faction, item))
                else {
                    return Ok(false);
                };
                (
                    "place",
                    json!({"gear":gear,"item":item,"slot":req.projectile_index,"position":req.position,"target":req.target_id}),
                    self.plan_placement(a, state, req, (item, *rule), now),
                )
            }
            Ok(GameMessage::Hit(hit)) if hit.defender >> 24 == 4 => (
                "shoot",
                json!({"defender":hit.defender,"gear":hit.gear_index}),
                self.plan_mine_hit(a, state, hit),
            ),
            _ => match event.bytes {
                [2, 0x38, gear] => {
                    let indices: Vec<_> = state
                        .live
                        .values()
                        .filter(|m| {
                            m.current(a, self.round_number)
                                && m.rule.kind == Kind::Remote
                                && m.armed(now)
                                && !m.fired
                        })
                        .map(Mine::index)
                        .collect();
                    let valid = *gear == 7 && equipped(a, 7) == Some(REMOTE) && !indices.is_empty();
                    (
                        "remote",
                        json!({"gear":gear,"indices":indices}),
                        valid
                            .then_some(Change::Remote(indices))
                            .ok_or("mine_remote_unavailable"),
                    )
                }
                [2, 0x39, hi, lo] => {
                    let index = u16::from_be_bytes([*hi, *lo]);
                    (
                        "interact",
                        json!({"index":index}),
                        self.plan_mine_interaction(a, state, index),
                    )
                }
                [2, 0x38 | 0x39, ..] => (
                    "invalid",
                    json!({"length":event.bytes.len(),"message":event.bytes[1]}),
                    Err("invalid_mine_message_length"),
                ),
                _ => return Ok(false),
            },
        };
        let allocation = a.allocation_sequence;
        let change = if !self.match_started
            || !self.round_combat_allowed(now)
            || !a.entered_game
            || !a.ready_for_updates
            || !a.life.is_alive()
            || a.is_mounted()
            || a.initial_objects.is_none()
        {
            Err("mine_requires_live_on_foot_player")
        } else if state.last.get(&allocation).is_some_and(|(time, bytes)| {
            now.saturating_sub(*time) < Duration::from_millis(100)
                || (bytes == event.bytes && now.saturating_sub(*time) < Duration::from_secs(1))
        }) {
            Err("mine_duplicate_or_too_fast")
        } else {
            change
        };
        let outcome = match &change {
            Ok(Change::Place(m, _)) => json!({"index":m.index(),"source":m.source,"squad":m.squad}),
            Ok(Change::Remove(_, pickup)) => json!({"pickup":pickup}),
            Ok(Change::Hit(_, hp)) => json!({"damage":hp}),
            _ => Value::Null,
        };
        self.record(
            json!({
                "op":"deployable", "action":action, "player":a.reservation.player,
                "request":detail, "result":outcome, "denial":change.as_ref().err()
            }),
            wall,
        )?;
        let Ok(change) = change else { return Ok(true) };
        let state = self.deployables.as_mut().unwrap();
        state.last.insert(allocation, (now, event.bytes.to_vec()));
        match change {
            Change::Place(m, cleanup) => {
                let key = (allocation, m.source.life_generation, m.source.item);
                *state.spent.entry(key).or_default() += 1;
                state.cursor = (m.index() + 1) % CAP;
                state.live.insert(m.index(), *m);
                self.active.as_mut().unwrap().queue_shared(cleanup);
            }
            Change::Remote(indices) => {
                for index in indices {
                    state.live.get_mut(&index).unwrap().fired = true
                }
            }
            Change::Remove(index, pickup) => {
                let m = state.live.remove(&index).unwrap();
                if pickup
                    && let Some(count) =
                        state
                            .spent
                            .get_mut(&(allocation, m.source.life_generation, m.source.item))
                {
                    *count = count.saturating_sub(1);
                }
            }
            Change::Hit(index, hp) => {
                let mine = state.live.get_mut(&index).unwrap();
                mine.damage += hp;
                mine.fired = mine.damage >= mine.rule.threshold;
            }
        }
        Ok(true)
    }

    fn plan_placement(
        &self,
        a: &Active,
        state: &State,
        req: &protocol::FireGrenade,
        (item, rule): (u16, Rule),
        now: Duration,
    ) -> Result<Change> {
        let CharacterLife::Alive { generation, .. } = a.life else {
            return Err("mine_life_required");
        };
        if req.shooter_client_index != a.reservation.player
            || req.shooter_id != 0x0380_0000 | u32::from(a.reservation.player)
        {
            return Err("mine_unowned_shooter");
        }
        let allowed_gear = if rule.kind == Kind::Remote {
            req.ammo_index == 7
        } else {
            crate::GRENADE_GEARS.contains(&req.ammo_index)
        };
        if !allowed_gear
            || req.projectile_index
                >= u16::from(crate::projectile::projectile_slot_count(self.wire_profile))
        {
            return Err("invalid_mine_gear_or_slot");
        }
        let slot = req.projectile_index as u8;
        if a.hospital_rocket_flights.occupies(slot)
            || a.infantry_rocket_state.occupies(slot)
            || a.projectiles.get(slot).is_some_and(|f| !f.completed)
            || self.projectile_cleanup_pending(a, slot)
        {
            return Err("mine_projectile_slot_busy");
        }
        if state
            .spent
            .get(&(a.allocation_sequence, generation, item))
            .copied()
            .unwrap_or_default()
            >= rule.count
        {
            return Err("mine_stock_exhausted");
        }
        if state
            .last
            .get(&a.allocation_sequence)
            .is_some_and(|(t, _)| now.saturating_sub(*t) < Duration::from_secs(1))
        {
            return Err("mine_refire");
        }
        let index = (0..CAP)
            .map(|i| (i + state.cursor) % CAP)
            .find(|i| !state.live.contains_key(i))
            .ok_or("mine_pool_full")?;
        let feet = point(a.tracking.sample.ok_or("mine_pose_required")?.position);
        let mut origin = req.position;
        if length(delta(feet, origin)) > 2.5 || (feet[1] - origin[1]).abs() > 1.5 {
            return Err("mine_out_of_reach");
        }
        // The reported point must have support. Lift the blast a little clear of the surface.
        let world = self.collision_world.as_ref().ok_or("mine_world_required")?;
        let [x, y, z] = origin.map(f64::from);
        let floor = world
            .raycast_row_bounded(
                [x, y + 0.25, z],
                [x, y - 2., z],
                world.query_row(collision::PROJECTILE_QUERY_LAYER),
                &mut 50000,
            )
            .map_err(|_| "mine_ground_query_failed")?
            .nearest
            .ok_or("mine_no_ground")?;
        origin[1] = floor.position[1] as f32 + 0.08;
        let mut eye = feet;
        eye[1] += 1.;
        if (origin[1] - feet[1]).abs() > 1.5 || !self.mine_visible(eye, origin)? {
            return Err("mine_placement_obstructed");
        }
        let [x, y, z, w] = req.rotation_xyzw;
        let norm = x * x + y * y + z * z + w * w;
        if !(0.9..=1.1).contains(&norm) {
            return Err("mine_invalid_rotation");
        }
        let dir = [2. * (x * z + w * y), 0., norm - 2. * (x * x + y * y)];
        let magnitude = length(dir);
        if magnitude < 0.01 {
            return Err("mine_invalid_facing");
        }
        let source = LaunchSource {
            reservation: a.reservation.id.clone(),
            allocation_sequence: a.allocation_sequence,
            world: a.reservation.world,
            round: self.round_number,
            match_id: a.reward_match_id.clone(),
            character_id: a.reservation.character.character_id,
            player: a.reservation.player,
            life_generation: generation,
            team: a.team(),
            item,
            projectile_id: 0x0480_0000 | u32::from(index),
        };
        let m = Mine {
            source,
            squad: a.squad_catalog.squad_index(),
            rule,
            origin,
            forward: dir.map(|x| x / magnitude),
            rotation: req.rotation_xyzw,
            placed: now,
            damage: 0.,
            fired: false,
        };
        m.packet(0, now, self.wire_profile)?;
        let cleanup = crate::projectile_replication::ProjectileRemoval {
            slot,
            object_index: a.reservation.player,
        }
        .encode_with_profile(1, now.as_millis() as u32, self.wire_profile)?;
        Ok(Change::Place(Box::new(m), cleanup))
    }

    fn plan_mine_interaction(&self, a: &Active, state: &State, index: u16) -> Result<Change> {
        let m = state.live.get(&index).ok_or("mine_missing")?;
        let owner = m.current(a, self.round_number);
        let mut eye = point(a.tracking.sample.ok_or("mine_pose_required")?.position);
        eye[1] += 1.;
        if m.fired
            || m.source.world != a.reservation.world
            || (!owner && m.source.team == a.team())
            || length(delta(eye, m.origin)) > 2.5
            || !self.mine_visible(eye, m.origin)?
        {
            return Err("mine_interaction_denied");
        }
        Ok(Change::Remove(index, owner))
    }

    fn plan_mine_hit(
        &self,
        a: &Active,
        state: &State,
        h: &crate::bullet_hit::NetMessageHit,
    ) -> Result<Change> {
        let m = state.live.get(&(h.defender as u16)).ok_or("mine_missing")?;
        if m.fired
            || m.source.world != a.reservation.world
            || h.defender != m.source.projectile_id
            || length(delta(m.origin, h.hit_dest)) > m.rule.shoot_radius
            || length(delta(
                point(a.tracking.sample.ok_or("mine_pose_required")?.position),
                h.hit_origin,
            )) > 2.5
        {
            return Err("mine_invalid_hit");
        }
        let equipped = if a.primary_equipped {
            a.observed_primary
        } else {
            a.observed_secondary
        }
        .ok_or("mine_missing_firearm")?;
        let profile = RetailBulletProfile::from_equipped_with_items(
            &self.item_catalog,
            &a.equipped_loadout().ok_or("mine_loadout_required")?,
            equipped,
            h.gear_index,
            h.fire_mode,
            true,
        )?;
        let bullet = self
            .item_catalog
            .retail_combat()?
            .bullet_for_damage(profile.item_id())
            .map_err(|_| "mine_missing_firearm")?;
        let mut eye = point(a.tracking.sample.ok_or("mine_pose_required")?.position);
        eye[1] += 1.;
        if f64::from(length(delta(h.hit_origin, h.hit_dest))) > bullet.max_range
            || !self.mine_visible(eye, h.hit_origin)?
            || !self.mine_visible(h.hit_origin, m.origin)?
        {
            return Err("mine_shot_obstructed");
        }
        Ok(Change::Hit(m.index(), bullet.damage.mine as f32))
    }
}
