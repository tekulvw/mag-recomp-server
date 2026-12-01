//! Escalation (2.12, three teams) in the running engine: the match the
//! selected profile's `escalation_config` drives, its objective requests,
//! StateActor publications, round scores, kills and results
//! (docs/escalation-gameplay.md).
//!
//! The rules live in `escalation_match_flow`; this module only moves their
//! [`Step`]s into the engine: objective rows with their owner and controller
//! (`encode_with_teams_with_profile`), the round scores and outcome through
//! the shared round publication, and statistic credits into each human's
//! `reward_statistics`. Two-team worlds never have a match, so none of this
//! runs for them.
use super::*;
use crate::{
    escalation_config::{Config, Token},
    escalation_match_flow::{EscalationMatch, StatCredit, Step},
    escalation_objectives::{Action, Actor, PointState},
    match_flow::ScorePublication,
    objective_control::ObjectiveActor,
    replication::{
        ObjectiveControlDelta, ObjectiveControlSnapshot, ObjectiveState, ObjectiveStateActor,
        ObjectiveTeams,
    },
    teams::TeamCount,
};
use std::{collections::BTreeMap, sync::Arc};

/// Objective update pages and how many objectives they carry.
type Bootstrap = (Vec<Vec<u8>>, usize);

/// An objective's network ID is this base with its pool index.
const OBJECTIVE_ID_BASE: u32 = 0x0c80_0000;

fn wire_state(state: PointState) -> ObjectiveState {
    match state {
        PointState::Inactive => ObjectiveState::Inactive,
        PointState::Deactivated => ObjectiveState::Deactivated,
        PointState::Activating => ObjectiveState::Activating,
        PointState::Activated => ObjectiveState::Activated,
        PointState::Deactivating => ObjectiveState::Deactivating,
        PointState::Completed => ObjectiveState::Completed,
        PointState::Locked => ObjectiveState::Locked,
        PointState::Neutral => ObjectiveState::Neutral,
    }
}

/// Append `from` to `into`, in order.
fn merge(into: &mut Step, from: Step) {
    into.objectives.extend(from.objectives);
    into.objective_entries.extend(from.objective_entries);
    into.scores.extend(from.scores);
    into.stats.extend(from.stats);
    into.outcome = into.outcome.or(from.outcome);
    into.records.extend(from.records);
}

/// The current control rows of `tokens` (each once, in objective order) and
/// their owner and controller teams, as the three-team encoders take them.
fn objective_rows(
    game: &EscalationMatch,
    config: &Config,
    tokens: impl IntoIterator<Item = Token>,
) -> (Vec<ObjectiveControlDelta>, Vec<(u16, ObjectiveTeams)>) {
    let mut rows = BTreeMap::new();
    for token in tokens {
        let (Some(index), Some(point)) = (config.object_index(token), game.game().point(token))
        else {
            continue;
        };
        let published = point.published();
        let (expiration_time_ms, deactivation_time_ms) = point.timers();
        let row = ObjectiveControlDelta {
            object_index: index,
            state_actor: ObjectiveStateActor {
                state: wire_state(published.state),
                change_time_ms: published.change_time_ms,
                actor_index: published.actor,
            },
            expiration_time_ms,
            deactivation_time_ms,
            health_percent: 100,
        };
        // During Activated the native client uses owner to distinguish the
        // team defending the capture from its capturer. Logical ownership may
        // already have changed on activation; retain the previous wire owner
        // until completion. Other states keep their existing publication.
        let wire_owner = if published.state == PointState::Activated {
            point
                .running_capture()
                .map_or(published.owner, |(before, _)| {
                    before.unwrap_or(replication::NO_TEAM)
                })
        } else {
            published.owner
        };
        let teams = ObjectiveTeams {
            owner: wire_owner,
            controller: published.controller,
        };
        rows.insert(index, (row, (index, teams)));
    }
    rows.into_values().unzip()
}

impl<W: Write> Engine<W> {
    /// A new match for the selected world: an Escalation profile with three
    /// teams and an `escalation_config`; `None` for every other world. The
    /// 2.12 test lever `MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD` names A, B or C by
    /// objective index; any other index refuses the world.
    pub(crate) fn fresh_escalation(&self) -> Result<Option<EscalationMatch>, &'static str> {
        self.fresh_escalation_with(self.v212_dev())
    }
    /// [`Self::fresh_escalation`] with these test levers (a world being
    /// configured has not installed its dialect yet).
    pub(crate) fn fresh_escalation_with(
        &self,
        dev: crate::protocol_v212::live::DevLevers,
    ) -> Result<Option<EscalationMatch>, &'static str> {
        match &self.escalation_config {
            Some(config) if self.team_count() == TeamCount::THREE => {
                let mut game =
                    EscalationMatch::new(config, self.map_name(), &self.match_profile())?;
                let o = &config.objectives;
                let holds = dev
                    .escalation_prehold
                    .holds()
                    .map(|(team, index)| {
                        [&o.a, &o.b, &o.c]
                            .into_iter()
                            .find(|p| p.object_index == index)
                            .map(|p| (team, p.token))
                            .ok_or("escalation_prehold_not_a_sub_objective")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                game.set_prehold(holds)?;
                Ok(Some(game))
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn install_escalation_config(&mut self, config: Option<Arc<Config>>) {
        self.escalation_config = config;
        // `configure_match` starts the match for this world.
        self.escalation = None;
    }

    /// Every objective of the match for a joining client, owners included,
    /// with the number of objectives; `None` outside Escalation.
    pub(crate) fn escalation_bootstrap(
        &self,
        sequence: u32,
        timestamp_ms: u32,
    ) -> Result<Option<Bootstrap>, &'static str> {
        let (Some(game), Some(config)) = (&self.escalation, &self.escalation_config) else {
            return Ok(None);
        };
        let (rows, teams) =
            objective_rows(game, config, game.snapshot().into_iter().map(|(t, _)| t));
        let count = rows.len();
        let packets = ObjectiveControlSnapshot {
            sequence,
            timestamp_ms,
            objectives: rows,
        }
        .encode_bootstrap_batches_with_teams(&teams, self.wire_profile)?;
        Ok(Some((packets, count)))
    }

    /// Living on-foot holders and their latest position, keyed by character index.
    fn escalation_actors(&self) -> BTreeMap<u16, (u64, u8, replication::CharacterPosition)> {
        let mut actors: BTreeMap<u16, (u64, u8, replication::CharacterPosition)> = self
            .peers
            .values()
            .chain(self.active.iter())
            .filter_map(objectives::actor)
            .map(|actor| {
                (
                    actor.player,
                    (u64::from(actor.generation), actor.team, actor.position),
                )
            })
            .collect();
        for (&id, bot) in &self.bot_registry.bots {
            if bot.health > 0
                && let Some(runtime) = bot.target.runtime.as_ref()
            {
                actors.entry(id).or_insert((
                    u64::from(runtime.generation),
                    bot.target.squad.team(),
                    runtime.position,
                ));
            }
        }
        actors
    }

    /// Start the match with the round's clock, then advance it: bots' requests
    /// on the points they stand on, holds, captures, D's opening, bleeds, the
    /// clock end and the end of the round.
    pub(crate) fn tick_escalation(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let Some(mut game) = self.escalation.clone() else {
            return Ok(Vec::new());
        };
        let now_ms = now.as_millis() as u32;
        let mut step = Step::default();
        if game.game().started_ms().is_none() {
            let Some(epoch) = self
                .match_epoch
                .or_else(|| self.active.as_ref().and_then(|a| a.match_clock_started))
            else {
                return Ok(Vec::new());
            };
            step = game.start(epoch.as_millis() as u32)?;
        }
        merge(&mut step, self.escalation_bot_requests(&mut game, now_ms));
        let actors = self.escalation_actors();
        let config = self
            .escalation_config
            .as_ref()
            .ok_or("escalation_config_required")?;
        let reach = self.v212_capture_reach_m();
        merge(
            &mut step,
            game.tick_with_contact(now_ms, |token, holder: Actor| {
                actors
                    .get(&holder.character)
                    .is_some_and(|&(generation, team, position)| {
                        generation == holder.generation
                            && team == holder.team
                            && config
                                .captures()
                                .find(|p| p.token == token)
                                .is_some_and(|point| {
                                    point.range().contains_with_reach(position, reach)
                                })
                    })
            }),
        );
        self.commit_escalation_step(game, step, now, wall)
    }

    /// Bots act on the capture points the way humans do: a living, grounded
    /// bot standing in a point's trigger captures it when its team may (the
    /// board's `interaction`), or stops another team's capture of its team's
    /// point. A request the rules refuse (a capture already running, a locked
    /// point) changes nothing.
    fn escalation_bot_requests(&self, game: &mut EscalationMatch, now_ms: u32) -> Step {
        let mut step = Step::default();
        let (Some(config), Some(board)) = (&self.escalation_config, self.bot_escalation_board())
        else {
            return step;
        };
        let enabled = self.bot_registry.config.as_ref().is_some_and(|c| {
            c.autonomous
                && c.objective_policy
                    .as_ref()
                    .is_some_and(|p| p.interactions_enabled)
        });
        if !enabled || !self.match_started || self.match_terminal.is_some() {
            return step;
        }
        let reach = self.v212_capture_reach_m();
        // A bot holding a point lets go when it leaves the trigger, as a
        // client releases its hold (a lost life ends it in the rules' tick).
        for point in config.captures() {
            let Some(holder) = game.game().point(point.token).and_then(|p| p.holder()) else {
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
            if let Ok(mut released) =
                game.request(point.token, Action::Release, holder, true, now_ms)
            {
                released.records.push(json!({"op":"bot_objective_action",
                    "object_index":holder.character,"generation":runtime.generation,
                    "objective":point.object_index,"action":"release","accepted":true,
                    "reason":"escalation_left_trigger","team":holder.team,
                    "position":runtime.position,"timestamp_ms":now_ms}));
                merge(&mut step, released);
            }
        }
        for (&id, bot) in &self.bot_registry.bots {
            let Some(runtime) = bot.target.runtime.as_ref() else {
                continue;
            };
            if bot.health == 0
                || bot.climb.is_some()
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
                    || game
                        .game()
                        .point(point.token)
                        .and_then(|p| p.holder())
                        .is_some()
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
                if let Ok(mut accepted) = game.request(point.token, action, by, true, now_ms) {
                    accepted.records.push(json!({"op":"bot_objective_action",
                        "object_index":id,"generation":runtime.generation,
                        "objective":point.object_index,"action":kind as u8,"accepted":true,
                        "reason":"escalation_request_accepted","team":team,
                        "position":runtime.position,"timestamp_ms":now_ms}));
                    merge(&mut step, accepted);
                }
            }
        }
        step
    }

    /// Hand the bots the points as the rules hold them now
    /// (`bot_escalation_objectives`). During D's opening delay D is shown
    /// open for the escalating team already, so every team moves towards it
    /// before it opens; the rules still refuse requests until it does.
    fn publish_bot_escalation_board(
        &mut self,
        game: &EscalationMatch,
        config: &Config,
    ) -> Result<(), &'static str> {
        use crate::bot_escalation_objectives::Board;
        let board = Board::from_escalation(game.game(), config, |token| {
            config
                .captures()
                .find(|p| p.token == token)
                .map(|p| (p.object_index, p.position))
        })
        .ok()
        .map(|mut board| {
            if let crate::escalation_rules::Phase::Opening { team, .. } = game.game().phase() {
                let d = &mut board.points[3];
                d.owner = Some(team);
                d.capturing = None;
                d.locked = false;
            }
            board
        });
        self.set_bot_escalation_board(board)
    }

    /// A client's Activate (capture), Deactivate (stop an enemy capture of
    /// its team's point) or Release on A, B, C or D.
    pub(super) fn event_escalation_interaction(
        &mut self,
        event: &EventInput,
        request: protocol::ObjectiveInteraction,
        actor: ObjectiveActor,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        use protocol::ObjectiveInteractionKind as Kind;
        let config = self
            .escalation_config
            .clone()
            .ok_or("escalation_config_required")?;
        let mut game = self.escalation.clone().ok_or("escalation_match_required")?;
        let point = (request.target_object_id & 0xffff_0000 == OBJECTIVE_ID_BASE)
            .then(|| config.capture_at(request.target_object_id as u16))
            .flatten();
        let Some(point) = point else {
            return self.deny_objective_interaction(
                event,
                request,
                "escalation_objective_not_capturable",
                now,
                wall,
            );
        };
        let action = match request.kind {
            Kind::Activate => Action::Capture,
            Kind::Deactivate => Action::Stop,
            _ => Action::Release,
        };
        let by = Actor {
            character: actor.player,
            generation: u64::from(actor.generation),
            team: actor.team,
        };
        // The 2.12 client prompts from its own capsule, a little wider than
        // the server body (see `v212_capture_reach_m`).
        let in_range = point
            .range()
            .contains_with_reach(actor.position, self.v212_capture_reach_m());
        let holding = game
            .game()
            .point(point.token)
            .and_then(|p| p.holder())
            .is_some_and(|holder| holder.character == actor.player);
        let now_ms = now.as_millis() as u32;
        let (step, reason) = if action == Action::Release && !holding {
            // A client releases after its hold has already ended (the capture
            // runs on its own, or the server ended it on a lost life). Nothing
            // changes; a Nak would tell the client its release failed.
            (Step::default(), "escalation_release_without_hold")
        } else {
            match game.request(point.token, action, by, in_range, now_ms) {
                Ok(step) => (step, "escalation_request_accepted"),
                Err(code) => {
                    return self.deny_objective_interaction(event, request, code, now, wall);
                }
            }
        };
        let reply = protocol::ObjectiveInteraction {
            target_object_id: request.target_object_id,
            kind: Kind::Ack,
            actor_index: event.player_id,
            trigger_index: request.trigger_index,
        };
        self.record(
            json!({
                "op": "objective_interaction", "timestamp_ms": now.as_millis() as u64,
                "reservation_id": event.reservation_id, "world_id": event.world_id,
                "player_id": event.player_id, "target_object_id": request.target_object_id,
                "action": request.kind as u8, "transport": event.transport,
                "direction": event.direction, "rt_type": event.rt_type,
                "plugin_id": event.plugin_id,
                "payload_hex": event.payload_hex.to_ascii_lowercase(),
                "reply_kind": reply.kind as u8, "reason": reason,
                "escalation_action": format!("{action:?}").to_lowercase(),
                "team": actor.team, "in_range": in_range,
            }),
            wall,
        )?;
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
        messages.extend(self.commit_escalation_step(game, step, now, wall)?);
        Ok(messages)
    }

    /// Add Escalation statistic credits to the humans they name; bots keep
    /// no reward statistics.
    pub(crate) fn credit_escalation_stats<'a>(
        &mut self,
        credits: impl IntoIterator<Item = &'a StatCredit>,
    ) {
        for credit in credits {
            if let Some(actor) = self
                .active
                .iter_mut()
                .chain(self.peers.values_mut())
                .find(|actor| actor.reservation.player == credit.character)
            {
                let value = actor.reward_statistics.entry(credit.stat).or_default();
                *value = value.saturating_add(credit.amount);
            }
        }
    }

    /// `killer` (a human of `killer_team`) killed a member of `victim_team`.
    pub(crate) fn escalation_kill(&mut self, killer: u16, killer_team: u8, victim_team: u8) {
        let Some(game) = &mut self.escalation else {
            return;
        };
        let step = game.kill(killer, killer_team, victim_team);
        self.credit_escalation_stats(&step.stats);
    }

    /// Use the shared reward outbox for attributed secure-and-hold callbacks.
    /// Like native objective callbacks, completion resolves the currently allocated
    /// character slot; it need not still be alive or standing at the point.
    fn escalation_objective_rewards(
        &self,
        step: &Step,
        config: &Config,
    ) -> Vec<progression::RewardEvent> {
        use progression::RewardKind as Kind;
        let mut rewards = Vec::new();
        for (token, entry) in &step.objective_entries {
            let kind = match (entry.previous, entry.published.state) {
                (PointState::Activating, PointState::Activated)
                | (PointState::Deactivating, PointState::Deactivated) => {
                    Kind::PrimaryObjectiveActivated
                }
                (PointState::Activated, PointState::Completed) => Kind::PrimaryObjectiveSecured,
                _ => continue,
            };
            let Some(by) = entry.by else { continue };
            let Some(actor) = self.active.iter().chain(self.peers.values()).find(|a| {
                a.reservation.player == by.character
                    && a.team() == by.team
                    && a.entered_game
                    && a.claimed.is_some()
                    && a.reservation
                        .character
                        .extended_objective_rewards_enabled
                        .unwrap_or(false)
            }) else {
                continue;
            };
            let Some(recipient) = progression::RewardRecipient::from_active(actor) else {
                continue;
            };
            let Some(index) = config.object_index(*token) else {
                continue;
            };
            rewards.push(recipient.event(
                format!(
                    "esc-objective-{:016x}-{}-{}-{}-{}-{}-{}-{}",
                    self.round_number,
                    index,
                    entry.published.change_time_ms,
                    entry.previous as u8,
                    entry.published.state as u8,
                    by.generation,
                    kind.statistic().expect("objective statistic"),
                    recipient.reservation_id,
                ),
                kind,
                1,
            ));
        }
        rewards
    }

    /// Commit one step of the match: its records, the changed objectives
    /// (with their owners and controllers), its statistic credits, the round
    /// scores with their ScoreChange reasons, and the outcome.
    fn commit_escalation_step(
        &mut self,
        mut game: EscalationMatch,
        step: Step,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let config = self
            .escalation_config
            .clone()
            .ok_or("escalation_config_required")?;
        let now_ms = now.as_millis() as u32;
        let (rows, teams) = objective_rows(&game, &config, step.objectives.iter().map(|(t, _)| *t));
        let packet = if rows.is_empty() {
            None
        } else {
            Some(
                ObjectiveControlSnapshot {
                    sequence: 1,
                    timestamp_ms: now_ms,
                    objectives: rows.clone(),
                }
                .encode_with_teams_with_profile(&[], &teams, self.wire_profile)?,
            )
        };
        let mut next = self.round.clone();
        next.scores = Some(game.round_scores());
        // A team's ScoreChange carries reason 3 when D's capture changed its
        // points in this step, and reason 4 (its bleed) otherwise.
        let mut primary = [false; 3];
        let effects: Vec<Value> = step
            .scores
            .iter()
            .map(|score| {
                if score.reason == protocol::ScoreChangeReason::PrimaryObjective {
                    primary[usize::from(score.team.min(2))] = true;
                }
                json!({"team":score.team,"points":score.points,"reason":score.reason as u8})
            })
            .collect();
        let objective_rewards = self.escalation_objective_rewards(&step, &config);
        self.check_reward_capacity(&objective_rewards)?;
        let mut rewards = Vec::new();
        let mut results = Vec::new();
        if let Some(outcome) = step.outcome.filter(|_| next.outcome.is_none()) {
            let end = EscalationMatch::round_outcome(&outcome, now, now_ms);
            let humans: Vec<_> = self
                .peers
                .values()
                .chain(self.active.iter())
                .filter(|a| a.entered_game && a.claimed.is_some())
                .map(|a| (a.reservation.player, a.team()))
                .collect();
            // End-of-round credits reach the final statistics and rewards.
            results = game.results(humans);
            for actor in self
                .peers
                .values()
                .chain(self.active.iter())
                .filter(|a| a.entered_game && a.claimed.is_some())
            {
                if let Some(recipient) = progression::RewardRecipient::from_active(actor) {
                    rewards.push(self.match_result_reward(actor, &recipient, &end));
                }
            }
            next.outcome = Some(end);
        }
        if let Some(outcome) = &mut next.outcome
            && now >= outcome.deadline
        {
            outcome.finalized = true;
        }
        for record in step.records {
            self.record(record, wall)?;
        }
        if packet.is_some() {
            self.record(
                json!({"op":"escalation_objectives","timestamp_ms":now_ms,
                    "objectives":rows.iter().zip(&teams).map(|(row, (_, teams))| json!({
                        "object_index":row.object_index,"state":row.state_actor.state as u8,
                        "actor_index":row.state_actor.actor_index,
                        "expiration_time_ms":row.expiration_time_ms,
                        "deactivation_time_ms":row.deactivation_time_ms,
                        "owner":teams.owner,"controller":teams.controller})).collect::<Vec<_>>()}),
                wall,
            )?;
        }
        if !step.stats.is_empty() || !results.is_empty() {
            self.record(
                json!({"op":"escalation_stats","timestamp_ms":now_ms,
                    "stats":step.stats.iter().chain(&results).map(|c| json!({
                        "character":c.character,"stat":c.stat,"amount":c.amount}))
                        .collect::<Vec<_>>()}),
                wall,
            )?;
        }
        for reward in &objective_rewards {
            self.record(json!({"op":"objective_reward","reward":reward}), wall)?;
        }
        self.commit_round_update(next, rewards, effects, now, wall)?;
        self.commit_rewards(objective_rewards);
        self.credit_escalation_stats(&step.stats);
        self.credit_escalation_stats(&results);
        if let Some(packet) = packet {
            for recipient in self.peers.values_mut().chain(self.active.iter_mut()) {
                if recipient.receives_objective_state() {
                    recipient.queue_state_shared(packet.clone());
                }
            }
        }
        self.publish_bot_escalation_board(&game, &config)?;
        self.escalation = Some(game);
        self.publish_round_update(now, ScorePublication::Escalation { primary })
    }
}
