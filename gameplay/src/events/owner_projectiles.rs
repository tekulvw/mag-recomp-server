//! Resolve already admitted owner reports between packets. A tick has no
//! owner movement, sequence, direct reply, or connection activity of its own.
use super::*;

fn due_generation(actor: &Active, now: Duration) -> Option<u32> {
    let CharacterLife::Alive { generation, .. } = actor.life else {
        return None;
    };
    actor
        .projectiles
        .has_due_report(now.as_millis() as u64, generation)
        .then_some(generation)
}

impl<W: Write> Engine<W> {
    pub(crate) fn tick_reported_projectiles(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        // Choose a stable order independent of who sent the last packet.
        let mut owners: Vec<_> = self
            .active
            .iter()
            .chain(self.peers.values())
            .filter(|actor| {
                due_generation(actor, now).is_some()
                    || self.has_queued_blast(actor, &actor.grenade_damage, now)
            })
            .map(|actor| (actor.reservation.player, actor.reservation.id.clone()))
            .collect();
        owners.sort_unstable();
        let mut messages = Vec::new();
        for (_, id) in owners {
            // The event planners distinguish self from peers via the active
            // slot. Restore it even if evidence recording fails.
            let previous = self
                .active
                .as_ref()
                .filter(|a| a.reservation.id != id)
                .map(|a| a.reservation.id.clone());
            let switched = self.peers.contains_key(&id);
            if switched {
                if let Some(actor) = self.active.take() {
                    self.peers.insert(actor.reservation.id.clone(), actor);
                }
                self.active = self.peers.remove(&id);
            }
            let result = self.resolve_owner_projectiles(now, wall, &mut messages);
            if switched {
                self.peers.insert(id, self.active.take().unwrap());
                self.active = previous.and_then(|id| self.peers.remove(&id));
            }
            result?;
        }
        Ok(messages)
    }

    fn has_queued_blast(
        &self,
        actor: &Active,
        queue: &std::collections::VecDeque<PendingDamage>,
        now: Duration,
    ) -> bool {
        actor.ready_for_updates
            && self.round_combat_allowed(now)
            && queue.iter().any(|hit| match hit.source {
                PendingDamageSource::OrdinaryRetailFrag { .. } => true,
                PendingDamageSource::Other => self.development_grenade_radius,
                PendingDamageSource::Falling => false,
            })
    }

    fn resolve_owner_projectiles(
        &mut self,
        now: Duration,
        wall: u64,
        messages: &mut Vec<OutboundMessage>,
    ) -> Result<(), &'static str> {
        // A previous explosion this tick may have killed this thrower.
        let mut due = due_generation(self.active.as_ref().unwrap(), now);
        loop {
            let active = self.active.as_ref().unwrap();
            if due.is_none() && !self.has_queued_blast(active, &active.grenade_damage, now) {
                return Ok(());
            }
            let ctx = PlanningContext {
                engine: self,
                active,
                decoded: (),
                now,
                next_sequence: active.next_sequence()?,
                history_available: true,
                // The report already passed the authenticated owner gate.
                accepted_owner_route: true,
                accepted_client_route: false,
            };
            let mut plan = EventPlan::new(active);
            plan.leadership = self.plan_leadership(now)?;
            // Visit the slots once, including when a full volume pool defers
            // one. Then consume the bounded damage FIFO in recorded order.
            let queue = if let Some(generation) = due.take() {
                plan_terminals(
                    &ctx,
                    &mut plan,
                    active.projectiles.clone(),
                    generation,
                    true,
                )?;
                plan_flashes(&ctx, &mut plan, None)?;
                plan_grenade_blasts(&ctx, &mut plan, true, None)?
            } else {
                active.grenade_damage.clone()
            };
            if self.has_queued_blast(active, &queue, now) {
                update_actions::plan_pending_damage(&ctx, &mut plan, queue)?;
                // All recipients, including the thrower, use their world FIFO.
                plan.replication.ordered_health = plan.outgoing.take();
            }
            self.prepare_commit(&mut plan, now)?;
            crate::direct_replies::check_sizes(&plan.messages)?;
            let mut entry = json!({
                "op":"projectile_tick", "timestamp_ms":now.as_millis() as u64,
                "world_id":active.reservation.world, "player_id":active.reservation.player,
                "reservation_id":active.reservation.id, "round":self.round_number,
                "projectile_terminals":plan.audit.projectile_terminals,
                "smoke_terminals":plan.audit.smoke_terminals, "flash_terminals":plan.audit.flash_terminals,
                "grenade_blast_checks":plan.audit.grenade_blast_checks,
                "applied_damage":plan.audit.applied_damage, "gameplay_denial":plan.gameplay_denial,
                "rewards":plan.combat.new_rewards, "messages":plan.messages,
                "firearm_assists":plan.combat.firearm_assists.as_ref().map(firearm_assists::Plan::audit),
                "ordered_health":plan.replication.ordered_health.as_ref().map(|p| protocol::encode_hex(p)),
            });
            add_blast_audit(&mut entry, &plan);
            self.record(entry, wall)?;
            messages.extend(self.commit_plan(None, plan, now)?);
        }
    }
}
