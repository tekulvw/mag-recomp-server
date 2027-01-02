//! Explicit 1793 Interdiction profile: post callbacks, opposing-team ticket
//! bleed and the shared round/reward publication paths.
use super::*;
use crate::{
    escalation_objectives::{Action, Actor},
    interdiction_config::Config,
    interdiction_rules::{Interdiction, Step},
    objective_control::ObjectiveActor,
    replication::{ObjectiveControlDelta, ObjectiveControlSnapshot, ObjectiveStateActor},
};

fn rows(game: &Interdiction, config: &Config) -> Vec<ObjectiveControlDelta> {
    let mut rows: Vec<_> = game
        .snapshot()
        .into_iter()
        .filter_map(|(token, p)| {
            Some(ObjectiveControlDelta {
                object_index: config.object_index(token)?,
                state_actor: ObjectiveStateActor {
                    state: p.state,
                    change_time_ms: p.change_time_ms,
                    actor_index: p.actor,
                },
                expiration_time_ms: p.expiration_time_ms.unwrap_or(0),
                deactivation_time_ms: p.deactivation_time_ms.unwrap_or(0),
                health_percent: 100,
            })
        })
        .collect();
    rows.sort_by_key(|row| row.object_index);
    rows
}

impl<W: Write> Engine<W> {
    pub(crate) fn fresh_interdiction(&self) -> Result<Option<Interdiction>, &'static str> {
        if self.match_profile().game_type != crate::teams::INTERDICTION_GAME_TYPE {
            return Ok(None);
        }
        let config = self
            .interdiction_config
            .as_ref()
            .ok_or("interdiction_config_required")?;
        config.validate_match(self.map_name(), &self.match_profile())?;
        Ok(Some(Interdiction::new(config)))
    }

    pub(crate) fn interdiction_bootstrap(
        &self,
        sequence: u32,
        timestamp_ms: u32,
    ) -> Result<Option<Vec<Vec<u8>>>, &'static str> {
        let (Some(game), Some(config)) = (&self.interdiction, &self.interdiction_config) else {
            return Ok(None);
        };
        let objectives = rows(game, config);
        Ok(Some(
            ObjectiveControlSnapshot {
                sequence,
                timestamp_ms,
                objectives,
            }
            .encode_bootstrap_batches(self.wire_profile)?,
        ))
    }

    pub(crate) fn tick_interdiction(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let mut messages = self.tick_interdiction_ground(now, wall)?;
        let Some(mut game) = self.interdiction.clone() else {
            return Ok(messages);
        };
        let config = self
            .interdiction_config
            .clone()
            .ok_or("interdiction_config_required")?;
        let mut step = Step::default();
        // A fresh match has no outcome and may be started only once. The shared
        // round's scores distinguish that initial tick from subsequent polls.
        let starting = self.round.scores.is_none();
        if starting {
            let Some(epoch) = self
                .match_epoch
                .or_else(|| self.active.as_ref().and_then(|a| a.match_clock_started))
            else {
                return Ok(messages);
            };
            step = game.start(epoch.as_millis() as u32)?;
        }
        let now_ms = now.as_millis() as u32;
        let (requested, records) = self.interdiction_bot_requests(&mut game, now_ms);
        step.objective_entries.extend(requested.objective_entries);
        // Living bots hold posts as humans do (`escalation_actors` lists both).
        let actors = self.escalation_actors();
        let reach = self.v212_capture_reach_m();
        let next = game.tick_with_contact(now_ms, |token, holder| {
            actors
                .get(&holder.character)
                .is_some_and(|&(generation, team, position)| {
                    generation == holder.generation
                        && team == holder.team
                        && config
                            .captures()
                            .find(|p| p.token == token)
                            .is_some_and(|p| p.range().contains_with_reach(position, reach))
                })
        });
        step.objective_entries.extend(next.objective_entries);
        step.scores.extend(next.scores);
        step.outcome = step.outcome.or(next.outcome);
        for record in records {
            self.record(record, wall)?;
        }
        messages.extend(self.commit_interdiction(game, step, now, wall)?);
        if starting {
            self.queue_round_clock_end();
        }
        Ok(messages)
    }

    /// Bots act on the posts the way humans do (docs/interdiction-gameplay.md,
    /// "Bots"): a living, grounded bot standing in a post's trigger asks the
    /// rules for what the bots' board lets its team do there (capture the
    /// post, or stop the other team's running capture), and lets go of a hold
    /// once it leaves the trigger. A request the rules refuse changes nothing.
    /// Returns the accepted steps and their records.
    fn interdiction_bot_requests(
        &self,
        game: &mut Interdiction,
        now_ms: u32,
    ) -> (Step, Vec<serde_json::Value>) {
        let mut step = Step::default();
        let mut records = Vec::new();
        let (Some(config), Some(board)) = (&self.interdiction_config, self.bot_escalation_board())
        else {
            return (step, records);
        };
        let enabled = self.bot_registry.config.as_ref().is_some_and(|c| {
            c.autonomous
                && c.objective_policy
                    .as_ref()
                    .is_some_and(|p| p.interactions_enabled)
        });
        if !enabled || !self.match_started || self.match_terminal.is_some() {
            return (step, records);
        }
        let reach = self.v212_capture_reach_m();
        for point in config.captures() {
            let Some(holder) = game.point(point.token).and_then(|p| p.holder()) else {
                continue;
            };
            let Some(runtime) = self
                .bot_registry
                .bots
                .get(&holder.character)
                .and_then(|bot| bot.target.runtime.as_ref())
            else {
                continue;
            };
            if point.range().contains_with_reach(runtime.position, reach) {
                continue;
            }
            if let Ok(released) = game.request(point.token, Action::Release, holder, true, now_ms) {
                records.push(json!({"op":"bot_objective_action",
                    "object_index":holder.character,"generation":runtime.generation,
                    "objective":point.object_index,"action":"release","accepted":true,
                    "reason":"interdiction_left_trigger","team":holder.team,
                    "position":runtime.position,"timestamp_ms":now_ms}));
                step.objective_entries.extend(released.objective_entries);
            }
        }
        for (&id, bot) in &self.bot_registry.bots {
            let Some(runtime) = bot.target.runtime.as_ref() else {
                continue;
            };
            if bot.health == 0
                || bot.climb.is_some()
                || bot.seated()
                || !runtime.physics_motion.is_some_and(|m| m.grounded)
            {
                continue;
            }
            let team = bot.target.squad.team();
            for point in config.captures() {
                let Some(kind) = board.interaction(point.object_index, team) else {
                    continue;
                };
                if !point.range().contains_with_reach(runtime.position, reach)
                    || game.point(point.token).and_then(|p| p.holder()).is_some()
                {
                    continue;
                }
                let action = match kind {
                    protocol::ObjectiveInteractionKind::Deactivate => Action::Stop,
                    _ => Action::Capture,
                };
                let by = Actor {
                    character: id,
                    generation: u64::from(runtime.generation),
                    team,
                };
                if let Ok(accepted) = game.request(point.token, action, by, true, now_ms) {
                    records.push(json!({"op":"bot_objective_action",
                        "object_index":id,"generation":runtime.generation,
                        "objective":point.object_index,"action":kind as u8,"accepted":true,
                        "reason":"interdiction_request_accepted","team":team,
                        "position":runtime.position,"timestamp_ms":now_ms}));
                    step.objective_entries.extend(accepted.objective_entries);
                }
            }
        }
        (step, records)
    }

    pub(super) fn event_interdiction_interaction(
        &mut self,
        event: &EventInput,
        request: protocol::ObjectiveInteraction,
        actor: ObjectiveActor,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        use protocol::ObjectiveInteractionKind as Kind;
        let config = self
            .interdiction_config
            .clone()
            .ok_or("interdiction_config_required")?;
        let mut game = self
            .interdiction
            .clone()
            .ok_or("interdiction_match_required")?;
        let point = (request.target_object_id & 0xffff_0000 == 0x0c80_0000)
            .then(|| config.capture_at(request.target_object_id as u16))
            .flatten();
        let Some(point) = point else {
            return self.deny_objective_interaction(
                event,
                request,
                "interdiction_post_required",
                now,
                wall,
            );
        };
        use replication::ObjectiveState as State;
        let state = game.point(point.token).map(|p| p.published().state);
        let action = match (request.kind, state, actor.team) {
            (Kind::Release, _, _) => Action::Release,
            (Kind::Activate | Kind::Deactivate, Some(State::Neutral), _) => Action::Capture,
            (Kind::Activate, Some(State::Deactivated), 0)
            | (Kind::Deactivate, Some(State::Completed), 1) => Action::Capture,
            (Kind::Deactivate, Some(State::Activated), 1)
            | (Kind::Activate, Some(State::Retaken), 0) => Action::Stop,
            _ => {
                return self.deny_objective_interaction(
                    event,
                    request,
                    "interdiction_action_disallowed",
                    now,
                    wall,
                );
            }
        };
        let by = Actor {
            character: actor.player,
            generation: u64::from(actor.generation),
            team: actor.team,
        };
        let range = if point.trigger_volumes.is_empty() {
            point.range()
        } else {
            let Some(trigger) = point
                .trigger_volumes
                .get(usize::from(request.trigger_index))
            else {
                return self.deny_objective_interaction(
                    event,
                    request,
                    "interdiction_trigger_required",
                    now,
                    wall,
                );
            };
            crate::objective_range::ObjectiveRange {
                position: point.position,
                maximum_distance_m: point.maximum_distance_m,
                volumes: std::slice::from_ref(trigger),
            }
        };
        let in_range = range.contains_with_reach(actor.position, self.v212_capture_reach_m());
        let step = match game.request(point.token, action, by, in_range, now.as_millis() as u32) {
            Ok(step) => step,
            Err("interdiction_not_holding") if action == Action::Release => Step::default(),
            Err(code) => return self.deny_objective_interaction(event, request, code, now, wall),
        };
        let reply = protocol::ObjectiveInteraction {
            kind: Kind::Ack,
            actor_index: event.player_id,
            ..request
        };
        self.record(json!({"op":"objective_interaction","mode":"interdiction",
            "player_id":event.player_id,"reservation_id":event.reservation_id,
            "target_object_id":request.target_object_id,"action":request.kind as u8,
            "reason":"interdiction_request_accepted","in_range":in_range,"timestamp_ms":now.as_millis() as u64}),wall)?;
        if let Some(active) = &mut self.active {
            active.last_event = now;
        }
        let mut messages = vec![OutboundMessage {
            reservation_id: event.reservation_id.clone(),
            world_id: event.world_id,
            player_id: event.player_id,
            plugin_id: 1,
            payload_hex: protocol::encode_hex(&reply.encode()),
        }];
        messages.extend(self.commit_interdiction(game, step, now, wall)?);
        Ok(messages)
    }

    fn interdiction_rewards(&self, step: &Step, config: &Config) -> Vec<progression::RewardEvent> {
        use progression::RewardKind as Kind;
        use replication::ObjectiveState::*;
        step.objective_entries
            .iter()
            .filter_map(|(token, entry)| {
                let kind = match (entry.previous, entry.published.state) {
                    (Activating, Activated)
                    | (Deactivating, Deactivated)
                    | (Retaking, Retaken)
                    | (CancelRetaken, Completed) => Kind::PrimaryObjectiveActivated,
                    (Activated, Completed) | (Retaken, Deactivated) => {
                        Kind::PrimaryObjectiveSecured
                    }
                    _ => return None,
                };
                let by = entry.by?;
                let actor = self.active.iter().chain(self.peers.values()).find(|a| {
                    a.reservation.player == by.character
                        && a.team() == by.team
                        && a.entered_game
                        && a.claimed.is_some()
                        && a.reservation
                            .character
                            .extended_objective_rewards_enabled
                            .unwrap_or(false)
                })?;
                let recipient = progression::RewardRecipient::from_active(actor)?;
                let index = config.object_index(*token)?;
                Some(recipient.event(
                    format!(
                        "int-objective-{:016x}-{index}-{}-{}-{}-{}-{}-{}",
                        self.round_number,
                        entry.published.change_time_ms,
                        entry.previous as u8,
                        entry.published.state as u8,
                        by.generation,
                        kind.statistic()?,
                        recipient.reservation_id
                    ),
                    kind,
                    1,
                ))
            })
            .collect()
    }

    fn commit_interdiction(
        &mut self,
        game: Interdiction,
        step: Step,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let config = self
            .interdiction_config
            .clone()
            .ok_or("interdiction_config_required")?;
        let ordinary = self.interdiction_rewards(&step, &config);
        progression::check_rewards(&ordinary)?;
        let packet = if step.objective_entries.is_empty() {
            None
        } else {
            let objectives = rows(&game, &config);
            Some(
                ObjectiveControlSnapshot {
                    sequence: 1,
                    timestamp_ms: now.as_millis() as u32,
                    objectives,
                }
                .encode_with_profile(self.wire_profile)?,
            )
        };
        let mut next = self.round.clone();
        next.scores = Some(game.scores().into());
        let mut results = Vec::new();
        if let Some(outcome) = step.outcome.filter(|_| next.outcome.is_none()) {
            let end = crate::match_flow::Outcome {
                winner: outcome.winner,
                major: outcome.major,
                deadline: now.saturating_add(Duration::from_millis(u64::from(
                    outcome.end_ms.saturating_sub(now.as_millis() as u32),
                ))),
                finalized: false,
            };
            for actor in self
                .active
                .iter()
                .chain(self.peers.values())
                .filter(|a| a.entered_game && a.claimed.is_some())
            {
                if let Some(recipient) = progression::RewardRecipient::from_active(actor) {
                    results.push(self.match_result_reward(actor, &recipient, &end));
                }
            }
            next.outcome = Some(end);
        }
        if let Some(outcome) = &mut next.outcome
            && now >= outcome.deadline
        {
            outcome.finalized = true;
        }
        for reward in &ordinary {
            self.record(json!({"op":"objective_reward","reward":reward}), wall)?;
        }
        let effects = step
            .scores
            .iter()
            .map(|s| json!({"team":s.team,"points":s.points,"reason":s.reason as u8}))
            .collect();
        self.commit_round_update_with_stats(next, results, effects, now, wall, |engine| {
            for reward in &ordinary {
                if reward.kind == progression::RewardKind::PrimaryObjectiveSecured
                    && let Some(actor) = engine
                        .active
                        .iter_mut()
                        .chain(engine.peers.values_mut())
                        .find(|a| a.career_enabled() && a.reservation.id == reward.reservation_id)
                {
                    let secured = actor.reward_statistics.entry(130).or_default();
                    *secured = secured.saturating_add(1);
                }
            }
        })?;
        self.commit_rewards(ordinary);
        if let Some(packet) = packet {
            for actor in self
                .active
                .iter_mut()
                .chain(self.peers.values_mut())
                .filter(|a| a.receives_objective_state())
            {
                actor.queue_state_shared(packet.clone());
            }
        }
        self.publish_bot_interdiction_board(&game, &config)?;
        self.interdiction = Some(game);
        self.publish_round_update(
            now,
            crate::match_flow::ScorePublication::Escalation {
                primary: [false; 3],
            },
        )
    }
}
