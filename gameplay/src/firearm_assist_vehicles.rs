//! 1793 vehicle and turret damage. Only validated damage candidates can
//! supply a contributor. Decay may settle a prior hit, never create one.
use super::*;

// Internal-only slots outside the translated stat range. Native 23 and 26
// already mean something else in the engine's intermediate row.
pub(crate) const VEHICLE_STAT: u8 = 0xfc;
pub(crate) const TURRET_STAT: u8 = 0xfd;

#[derive(Clone)]
pub(super) struct Contributors {
    spawn: (u32, u16),
    team: u8,
    hits: Ledger,
    critical: Option<Actor>,
}

#[derive(Clone, Copy)]
pub(crate) struct Damage {
    object: u32,
    spawn: (u32, u16),
    team: u8,
    wire: replication::VehicleDamage,
}

impl Damage {
    pub(crate) fn turret(
        index: u16,
        generation: u32,
        team: u8,
        wire: replication::VehicleDamage,
    ) -> Self {
        Self {
            object: 0x0d80_0000 | u32::from(index),
            spawn: (generation, 0),
            team,
            wire,
        }
    }
    pub(crate) fn ground(vehicle: &acquisition_ground_runtime::Vehicle, team: u8) -> Self {
        Self {
            object: vehicle.key.object_id(),
            spawn: (vehicle.key.generation, vehicle.spawn_counter),
            team,
            wire: vehicle.damage_wire(),
        }
    }
    pub(crate) fn helo(carrier: &domination_helo::Carrier) -> Self {
        // The Domination fleet is assigned team zero by its creation record.
        Self {
            object: 0x0280_0000 | u32::from(carrier.source.object_index),
            spawn: (carrier.damage.life, 0),
            team: 0,
            wire: carrier.damage.wire,
        }
    }
    fn turret_hit(self) -> bool {
        self.object >> 24 == 13
    }
}

impl<W: Write> Engine<W> {
    pub(crate) fn vehicle_assist_damage(
        &self,
        ground: Option<&acquisition_ground_runtime::Runtime>,
        fleet: Option<&domination_helo::FleetRuntime>,
        patch: Option<&structures::HospitalDamagePatch>,
    ) -> Vec<Damage> {
        let mut hits = Vec::new();
        if self.v212.is_none() || self.firearm_assists.vehicle_rules().is_none() {
            return hits;
        }
        if let (Some(before), Some(after)) = (&self.ground_runtime, ground) {
            for v in after.vehicles() {
                if let Some(old) = before.get(v.key.index)
                    && old.key == v.key
                    && old.spawn_counter == v.spawn_counter
                    && v.health_hp() < old.health_hp()
                    && let Some(creation) = self.current_ground_vehicle(v.key.index)
                {
                    hits.push(Damage::ground(v, creation.team));
                }
            }
        }
        if let (Some(before), Some(after)) = (
            self.domination_gameplay
                .as_ref()
                .and_then(|d| d.state.helo.as_ref()),
            fleet,
        ) {
            for (old, new) in before.carriers.iter().zip(&after.carriers) {
                if new.damage.life == old.damage.life
                    && new.damage.health_hp() < old.damage.health_hp()
                {
                    hits.push(Damage::helo(new));
                }
            }
        }
        if let (Some(world), Some(patch)) = (&self.bunker_world, patch) {
            hits.extend(patch.assist_damage(world));
        }
        hits
    }

    /// Apply only after the enclosing record or inside the rollback-protected
    /// command candidate. Rocket callers have checked the original allocation.
    pub(crate) fn credit_vehicle_hits(
        &mut self,
        world: u32,
        player: u16,
        hits: Vec<Damage>,
        now: Duration,
    ) {
        if hits.is_empty()
            || self.v212.is_none()
            || !self.match_started
            || self.match_terminal.is_some()
            || !self.round_combat_allowed(now)
        {
            return;
        }
        let Some(rules) = self.firearm_assists.vehicle_rules() else {
            return;
        };
        let Some(owner) = self
            .active
            .iter()
            .chain(self.peers.values())
            .find(|a| a.reservation.world == world && a.reservation.player == player)
        else {
            return;
        };
        let team = owner.team();
        let actor = Actor {
            index: player,
            allocation: Allocation::Human(owner.allocation_sequence),
            team: Some(team),
        };
        let scope = (world, self.round_number);
        for hit in hits {
            if hit.wire.last_attacker != 0x0380_0000 | u32::from(player) {
                continue;
            }
            let state = &mut self.firearm_assists;
            if state.scope != Some(scope) {
                state.clear_round();
                state.scope = Some(scope);
            }
            let mut rows = state
                .vehicles
                .remove(&hit.object)
                .filter(|r| r.spawn == hit.spawn && r.team == hit.team)
                .unwrap_or(Contributors {
                    spawn: hit.spawn,
                    team: hit.team,
                    hits: Ledger::default(),
                    critical: None,
                });
            state.advance();
            if team == hit.team {
                if hit.wire.conditions & 12 == 0 {
                    state.vehicles.insert(hit.object, rows);
                }
                continue;
            }
            let timeout = if hit.turret_hit() {
                rules.turret_timeout_ms
            } else {
                rules.vehicle_timeout_ms
            };
            rows.hits
                .remember(actor, now.as_millis() + u128::from(timeout));
            if hit.wire.health_quarter_points == 0 {
                self.settle_vehicle(world, hit, rows.hits, actor, now);
            } else {
                rows.critical = (hit.wire.conditions & 4 != 0).then_some(actor);
                state.vehicles.insert(hit.object, rows);
            }
        }
    }

    fn settle_vehicle(
        &mut self,
        world: u32,
        hit: Damage,
        ledger: Ledger,
        killer: Actor,
        now: Duration,
    ) {
        let (stat, kind) = if hit.turret_hit() {
            (TURRET_STAT, progression::RewardKind::EnemyTurretAssist)
        } else {
            (VEHICLE_STAT, progression::RewardKind::EnemyVehicleAssist)
        };
        let mut rewards = Vec::new();
        for contributor in ledger.eligible(killer, now.as_millis()) {
            let Allocation::Human(allocation) = contributor.allocation else {
                continue;
            };
            let Some(actor) = self
                .active
                .iter_mut()
                .chain(self.peers.values_mut())
                .find(|a| {
                    a.reservation.world == world
                        && a.reservation.player == contributor.index
                        && a.allocation_sequence == allocation
                        && Some(a.team()) == contributor.team
                })
            else {
                continue;
            };
            let total = actor.reward_statistics.entry(stat).or_default();
            *total = total.saturating_add(1);
            if actor.reservation.character.vehicle_assist_rewards_enabled == Some(true)
                && let Some(recipient) = progression::RewardRecipient::from_active(actor)
            {
                let id = format!(
                    "vehicle-assist-{}-{}-{}-{}",
                    actor.reservation.id, self.sequence, hit.object, self.firearm_assists.revision
                );
                rewards.push(recipient.event(id, kind, 1));
            }
            self.queue_human_firearm_assist(contributor.index, allocation, world);
        }
        self.commit_rewards(rewards);
    }

    // Critical hulls stop accepting shots. Wait for actual destruction,
    // including slow damage over time, before checking the assist deadlines.
    pub(crate) fn tick_vehicle_assists(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some((world, round)) = self.firearm_assists.scope else {
            return Ok(());
        };
        if self.v212.is_none() || round != self.round_number || self.match_terminal.is_some() {
            return Ok(());
        }
        let mut finished = Vec::new();
        for (&object, rows) in &self.firearm_assists.vehicles {
            let Some(killer) = rows.critical else {
                continue;
            };
            let index = object as u16;
            let hit = match object >> 24 {
                1 => self
                    .ground_runtime
                    .as_ref()
                    .and_then(|r| r.get(index))
                    .map(|v| Damage::ground(v, rows.team)),
                2 => self
                    .domination_gameplay
                    .as_ref()
                    .and_then(|d| d.state.helo.as_ref())
                    .and_then(|f| f.carriers.iter().find(|v| v.source.object_index == index))
                    .map(Damage::helo),
                _ => self
                    .bunker_world
                    .as_ref()
                    .and_then(|w| w.turret_assist_damage(index)),
            };
            if let Some(hit) = hit
                && hit.spawn == rows.spawn
                && hit.team == rows.team
                && hit.wire.last_attacker == 0x0380_0000 | u32::from(killer.index)
            {
                if hit.wire.health_quarter_points == 0 {
                    finished.push((object, Some((hit, killer))));
                    continue;
                }
                if hit.wire.conditions & 4 != 0 {
                    continue;
                }
            }
            finished.push((object, None));
        }
        for (object, award) in finished {
            self.record(
                json!({"op":"vehicle_assist_decay","object":object,"destroyed":award.is_some()}),
                wall,
            )?;
            let rows = self.firearm_assists.vehicles.remove(&object).unwrap();
            self.firearm_assists.advance();
            if let Some((hit, killer)) = award {
                self.settle_vehicle(world, hit, rows.hits, killer, now);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
impl Engine<Vec<u8>> {
    pub(crate) fn enable_test_vehicle_assists(&mut self) {
        self.firearm_assists.rules = Some(Rules::synthetic_1793());
        self.v212.get_or_insert_with(|| {
            protocol_v212::live::Dialect::new(
                protocol_v212::OptIn::from_value(Some("1")).unwrap(),
                protocol_v212::live::LiveConfig::default()
                    .with_vehicles(Some("ground,helo,emplacement,turret"), None, None)
                    .unwrap(),
            )
        });
        self.match_started = true;
    }

    pub(crate) fn assert_active_contributed(&self, object: u32) {
        let actor = self.active.as_ref().unwrap();
        let expected = Actor {
            index: actor.reservation.player,
            allocation: Allocation::Human(actor.allocation_sequence),
            team: Some(actor.team()),
        };
        assert!(
            self.firearm_assists
                .vehicles
                .get(&object)
                .is_some_and(|rows| rows
                    .hits
                    .0
                    .iter()
                    .flatten()
                    .any(|entry| entry.actor == expected)),
            "no contribution for {object:#x} from {expected:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Engine<Vec<u8>> {
        let mut engine = human_kill_reward_tests::fixture()
            .with_firearm_assist_rules(Rules::synthetic_1793())
            .unwrap();
        engine.v212 = Some(protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            Default::default(),
        ));
        let actor = engine.active.as_mut().unwrap();
        actor.reservation.character.vehicle_assist_rewards_enabled = Some(true);
        engine.peers.values_mut().next().unwrap().squad_catalog = actor.squad_catalog.clone();
        engine
    }

    fn hit(engine: &mut Engine<Vec<u8>>, object: u32, spawn: u16, ms: u64, lethal: bool) {
        let actor = engine.active.as_ref().unwrap();
        let player = if lethal { 0 } else { 1 };
        let damage = Damage {
            object,
            spawn: (1, spawn),
            team: 1 - actor.team(),
            wire: replication::VehicleDamage {
                health_quarter_points: if lethal { 0 } else { 100 },
                last_attacker: 0x0380_0000 | u32::from(player),
                conditions: if lethal { 8 } else { 0 },
                last_source_object: u32::MAX,
                last_location_and_type: 1,
                last_user_data: 0,
            },
        };
        engine.credit_vehicle_hits(
            actor.reservation.world,
            player,
            vec![damage],
            Duration::from_millis(ms),
        );
    }

    #[test]
    fn v212_assists_separate_vehicle_turret_lifetimes_and_xp() {
        let mut engine = fixture();
        for object in [0x0100_0001, 0x0280_0001, 0x0d80_0001] {
            hit(&mut engine, object, 0, 1000, false);
            hit(&mut engine, object, 0, 1001, false);
        }
        hit(&mut engine, 0x0100_0001, 0, 1021, true);
        hit(&mut engine, 0x0100_0001, 0, 1021, true);
        hit(&mut engine, 0x0280_0001, 0, 1022, true);
        hit(&mut engine, 0x0d80_0001, 0, 1041, true);
        let stats = &engine.active.as_ref().unwrap().reward_statistics;
        assert_eq!(stats.get(&VEHICLE_STAT), Some(&1));
        assert_eq!(stats.get(&TURRET_STAT), Some(&1));
        assert!(!stats.contains_key(&STAT));
        let rewards = engine.pending_reward_batch();
        assert_eq!(
            rewards.iter().map(|r| r.kind).collect::<Vec<_>>(),
            [
                progression::RewardKind::EnemyVehicleAssist,
                progression::RewardKind::EnemyTurretAssist
            ]
        );
    }

    #[test]
    fn v212_vehicle_assists_cannot_follow_a_new_spawn_round_or_admission() {
        for change in 0..4 {
            let mut engine = fixture();
            hit(&mut engine, 0x0100_0002, 0, 1000, false);
            match change {
                0 => engine.round_number += 1,
                1 => engine.active.as_mut().unwrap().allocation_sequence += 1,
                2 => engine.v212 = None,
                _ => (),
            }
            hit(&mut engine, 0x0100_0002, u16::from(change == 3), 1001, true);
            assert!(engine.pending_reward_batch().is_empty());
            assert!(engine.active.as_ref().unwrap().reward_statistics.is_empty());
        }
    }
}
