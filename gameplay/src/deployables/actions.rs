use super::*;
use crate::{
    event_decode::DecodedEvent, protocol::GameMessage, retail_combat::RetailBulletProfile,
};

enum Change {
    Place(Box<Mine>, Option<u16>),
    Remove(u16),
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
        let mut cleanup = None;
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
                // A placement never creates a flying projectile, even on success.
                // Return only the sender's free, authenticated prediction slot.
                cleanup = self
                    .free_owner_projectile_slot(a, req)
                    .map(|slot| {
                        crate::projectile_replication::ProjectileRemoval {
                            slot,
                            object_index: a.reservation.player,
                        }
                        .encode_with_profile(
                            1,
                            now.as_millis() as u32,
                            self.wire_profile,
                        )
                    })
                    .transpose()?;
                (
                    "place",
                    json!({"gear":gear,"item":item,"slot":req.projectile_index,"position":req.position,"target":req.target_id}),
                    if cleanup.is_some() {
                        self.plan_placement(a, state, req, (item, *rule), now)
                    } else {
                        Err("mine_invalid_or_busy_projectile_slot")
                    },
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
        } else {
            change
        };
        let outcome = match &change {
            Ok(Change::Place(m, retired)) => {
                json!({"index":m.index(),"source":m.source,"replaced":retired})
            }
            Ok(Change::Remove(index)) => json!({"disarmed":index}),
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
        if let Some(packet) = cleanup {
            self.active.as_mut().unwrap().queue_shared(packet);
        }
        let Ok(change) = change else { return Ok(true) };
        let state = self.deployables.as_mut().unwrap();
        match change {
            Change::Place(m, retired) => {
                state.last.insert(allocation, now);
                if let Some(index) = retired {
                    state.live.remove(&index);
                }
                state.dirty = true;
                let key = (allocation, m.source.life_generation, m.source.item);
                *state.spent.entry(key).or_default() += 1;
                state.last_serial = m.serial;
                state.cursor = (m.index() + 1) % CAP;
                state.live.insert(m.index(), *m);
            }
            Change::Remote(indices) => {
                for index in indices {
                    state.live.get_mut(&index).unwrap().fired = true
                }
            }
            Change::Remove(index) => {
                state.live.remove(&index);
                state.dirty = true;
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
        let allowed_gear = if rule.kind == Kind::Remote {
            req.ammo_index == 7
        } else {
            crate::GRENADE_GEARS.contains(&req.ammo_index)
        };
        if !allowed_gear {
            return Err("invalid_mine_gear");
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
            .is_some_and(|t| now.saturating_sub(*t) < Duration::from_secs(1))
        {
            return Err("mine_refire");
        }
        // The active limit spans lives and refills. A triggered blast is
        // committed and must finish, even if the owner places another mine.
        let eligible = state
            .live
            .values()
            .filter(|m| m.source.world == a.reservation.world && !m.fired && m.exploded.is_none());
        let owned = eligible
            .clone()
            .filter(|m| m.current(a, self.round_number) && m.source.item == item);
        let free = (0..CAP)
            .map(|i| (i + state.cursor) % CAP)
            .find(|i| !state.live.contains_key(i));
        // Reuse a required per-item retirement before evicting another player's mine.
        let retired = if owned.clone().count() >= usize::from(rule.count) {
            owned.min_by_key(|m| m.serial)
        } else if free.is_none() {
            eligible.min_by_key(|m| m.serial)
        } else {
            None
        }
        .map(Mine::index);
        let index = free.or(retired).ok_or("mine_pool_full")?;
        let feet = point(a.tracking.sample.ok_or("mine_pose_required")?.position);
        let mut origin = req.position;
        if length(delta(feet, origin)) > 2.5 || origin[1] < feet[1] - 1.5 {
            return Err("mine_out_of_reach");
        }
        // The reported point must have support. Lift the blast a little clear of the surface.
        let world = self.collision_world.as_ref().ok_or("mine_world_required")?;
        let [x, y, z] = origin.map(f64::from);
        let floor = world
            .raycast_row_bounded(
                [x, y + 0.25, z],
                [x, f64::from(feet[1]) - 1.5, z],
                world.query_row(collision::PROJECTILE_QUERY_LAYER),
                &mut 50000,
            )
            .map_err(|_| "mine_ground_query_failed")?
            .nearest
            .ok_or("mine_no_ground")?;
        origin[1] = floor.position[1] as f32 + 0.08;
        let mut eye = feet;
        eye[1] += 1.;
        if length(delta(feet, origin)) > 2.5
            || (origin[1] - feet[1]).abs() > 1.5
            || !self.mine_visible(eye, origin)?
        {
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
            spawn_index: a.spawn_inventory_index,
            rule,
            origin,
            forward: dir.map(|x| x / magnitude),
            rotation: req.rotation_xyzw,
            placed: now,
            serial: state.last_serial + 1,
            vehicle_trigger: None,
            damage: 0.,
            fired: false,
            exploded: None,
        };
        m.packet(0, now, self.wire_profile)?;
        Ok(Change::Place(Box::new(m), retired))
    }

    fn plan_mine_interaction(&self, a: &Active, state: &State, index: u16) -> Result<Change> {
        let m = state.live.get(&index).ok_or("mine_missing")?;
        let detector = a.equipped_loadout().is_some_and(|kit| {
            kit.current_inventory()
                .is_some_and(|inv| inv.slots.contains(&Some(DETECTOR)))
        });
        let mut eye = point(a.tracking.sample.ok_or("mine_pose_required")?.position);
        eye[1] += 1.;
        if m.fired
            || m.source.world != a.reservation.world
            || !detector
            || (m.source.team == a.team() && !m.current(a, self.round_number))
            || length(delta(eye, m.origin)) > 2.5
            || !self.mine_visible(eye, m.origin)?
        {
            return Err("mine_interaction_denied");
        }
        Ok(Change::Remove(index))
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
        if m.source.team == a.team() && !m.current(a, self.round_number) {
            return Err("mine_friendly_hit");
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
