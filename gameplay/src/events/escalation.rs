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
    escalation_objectives::{Action, Actor, NO_TEAM, Point, PointState},
    match_flow::ScorePublication,
    objective_control::ObjectiveActor,
    protocol_v212::live::EscHeldState,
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

/// The state of an objective the rules move (the primary-phase marker, the
/// helicopter forward spawns, the inert ones), sent as the rules name it.
/// Capture points go out through [`capture_wire`] instead.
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

/// One objective as 2.12 clients are sent it, with the rules' own state for
/// the record.
#[derive(Clone, Copy, Debug)]
struct WireRow {
    row: ObjectiveControlDelta,
    teams: ObjectiveTeams,
    rule_state: PointState,
}

/// The state a capture point its team holds goes out in: Deactivated, or
/// Completed for a hold after a capture with `MAG_GAMEPLAY_V212_ESC_HELD_STATE=7`.
fn held_state(rule: PointState, held: EscHeldState) -> ObjectiveState {
    match (rule, held) {
        (PointState::Completed, EscHeldState::Completed) => ObjectiveState::Completed,
        _ => ObjectiveState::Deactivated,
    }
}

/// What 2.12 clients are sent for a capture point (A, B, C or D). The rules
/// keep their own states (rewards and holds key on them); only the
/// publication differs, because the 2.12 client reads the states for three
/// teams this way:
///
/// - The minimap colours a point by its owner (u8@10): Ally for the owner's
///   team, Enemy for the others. Deactivated (1) keeps that colour, Neutral
///   (13) is neutral, Activating/Activated/Deactivating (2-4) are the
///   contested look for everyone, and Completed (7) inverts it (the Sabotage
///   "taken from its owner" meaning), as Locked (9) does with its team taken
///   from field 6 bit 7.
/// - The "Securing X" banners exist only on Activated (3), entered from any
///   state but Deactivating (4), and "Secured X" on Deactivated (1) or
///   Completed (7). The client stores the update's owner and controller, then
///   walks to its state, entering every state on the way, so a banner sees
///   the new owner. Its attacker is the StateActor actor's team when the
///   actor is set and is not the owner's.
/// - Locking (9) from Neutral or Deactivated passes 2, 3 and 7, so a point
///   locked with an actor raises a banner. Without one it is silent; the
///   rules leave an actor only on the point whose capture caused the lock.
/// - The progress bar starts only on entering Activating (2) or Deactivating
///   (4), for the player who is the actor, and runs to the update's
///   expiration or deactivation time.
/// - "Deactivate" is offered on Activated (3) to every team that is not
///   attacking. Without a controller that is every team but the actor's; with
///   one it is the owner alone on an owned point. So a running capture is sent
///   without a controller, and both other teams can stop it.
///
/// So:
///
/// | Rules | Sent: state, actor, owner, controller |
/// |---|---|
/// | Neutral, or held by no team | 13, -, none, none |
/// | The capturer's hold (Activating) | 2, the capturer, the owner (none from Neutral), none |
/// | The capture running (Activated) | 3, the capturer, the owner, none |
/// | Another team stopping it (Deactivating) | 4, the stopper, the owner, none |
/// | Held (Completed after a capture, Deactivated after a defence or D's opening) | 1 (see [`held_state`]), -, the holder, the holder |
/// | Locked | 9, the capturer if its capture caused the lock (else none), owner and controller kept; field 6 = 0 |
/// | Inactive | 0, as the rules have it |
///
/// A completed capture is sent in two updates (see `completion_rows`).
fn capture_wire(point: &Point, held: EscHeldState) -> (ObjectiveStateActor, ObjectiveTeams) {
    use ObjectiveState as S;
    let published = point.published();
    let (state, actor_index, owner, controller) = match published.state {
        PointState::Neutral => (S::Neutral, published.actor, NO_TEAM, NO_TEAM),
        PointState::Activating | PointState::Activated | PointState::Deactivating => (
            wire_state(published.state),
            published.actor,
            published.owner,
            NO_TEAM,
        ),
        PointState::Completed | PointState::Deactivated => match point.owner() {
            Some(team) => (
                held_state(published.state, held),
                published.actor,
                team,
                team,
            ),
            None => (S::Neutral, published.actor, NO_TEAM, NO_TEAM),
        },
        PointState::Locked => (
            S::Locked,
            published.actor,
            published.owner,
            published.controller,
        ),
        PointState::Inactive => (
            S::Inactive,
            published.actor,
            published.owner,
            published.controller,
        ),
    };
    (
        ObjectiveStateActor {
            state,
            change_time_ms: published.change_time_ms,
            actor_index,
        },
        ObjectiveTeams { owner, controller },
    )
}

/// The current rows of `tokens` (each once, in objective order).
fn objective_rows(
    game: &EscalationMatch,
    config: &Config,
    held: EscHeldState,
    tokens: impl IntoIterator<Item = Token>,
) -> Vec<WireRow> {
    let mut rows = BTreeMap::new();
    for token in tokens {
        let (Some(index), Some(point)) = (config.object_index(token), game.game().point(token))
        else {
            continue;
        };
        let published = point.published();
        let (expiration_time_ms, deactivation_time_ms) = point.timers();
        let capture = config.captures().any(|p| p.token == token);
        let (state_actor, teams) = if capture {
            capture_wire(point, held)
        } else {
            (
                ObjectiveStateActor {
                    state: wire_state(published.state),
                    change_time_ms: published.change_time_ms,
                    actor_index: published.actor,
                },
                ObjectiveTeams {
                    owner: published.owner,
                    controller: published.controller,
                },
            )
        };
        // A locked point's minimap team is field 6 bit 7, a two-team rule;
        // send 0 rather than a team the third one cannot have.
        let health_percent = if capture && state_actor.state == ObjectiveState::Locked {
            0
        } else {
            100
        };
        rows.insert(
            index,
            WireRow {
                row: ObjectiveControlDelta {
                    object_index: index,
                    state_actor,
                    expiration_time_ms,
                    deactivation_time_ms,
                    health_percent,
                },
                teams,
                rule_state: published.state,
            },
        );
    }
    rows.into_values().collect()
}

/// The capture points whose capture ended in this step with a hold (a
/// completed capture or a defence), each sent first as up to two rows ahead
/// of its current one:
///
/// 1. after a completed capture, still Activated (3), but already owned and
///    controlled by the new holder;
/// 2. held (1), unless the point's current row (sent next) is that already.
///
/// The change to Deactivated raises "Secured X", which names the new holder:
/// the client stores an update's owner before it changes the state. The first
/// row therefore only repeats the owner early and raises nothing by itself.
/// After a defence the owner is the holder already, so 4 goes straight to 1. The second row keeps the
/// hold visible when the rules moved the point on in the same step (the
/// capture that escalates locks A to C; a capture of D resets it). A capture
/// given up during its hold goes back in one row: nobody secured anything.
fn completion_rows(
    config: &Config,
    held: EscHeldState,
    step: &Step,
    current: &[WireRow],
) -> [Vec<WireRow>; 2] {
    let mut ends = BTreeMap::new();
    for (token, entry) in &step.objective_entries {
        let ended = matches!(
            (entry.previous, entry.published.state),
            (PointState::Activated, PointState::Completed)
                | (PointState::Deactivating, PointState::Deactivated)
        );
        if ended
            && entry.published.owner != NO_TEAM
            && config.captures().any(|p| p.token == *token)
            && let Some(index) = config.object_index(*token)
        {
            ends.insert(index, *entry);
        }
    }
    let mut settle = Vec::new();
    let mut hold = Vec::new();
    for (index, entry) in ends {
        let teams = ObjectiveTeams {
            owner: entry.published.owner,
            controller: entry.published.owner,
        };
        let row = |state| WireRow {
            row: ObjectiveControlDelta {
                object_index: index,
                state_actor: ObjectiveStateActor {
                    state,
                    change_time_ms: entry.published.change_time_ms,
                    actor_index: entry.published.actor,
                },
                expiration_time_ms: 0,
                deactivation_time_ms: 0,
                health_percent: 100,
            },
            teams,
            rule_state: entry.published.state,
        };
        if entry.published.state == PointState::Completed {
            settle.push(row(ObjectiveState::Activated));
        }
        let held_row = row(held_state(entry.published.state, held));
        let shown = current.iter().any(|now| {
            now.row.object_index == index
                && now.row.state_actor.state == held_row.row.state_actor.state
                && now.teams == teams
        });
        if !shown {
            hold.push(held_row);
        }
    }
    [settle, hold]
}

/// The control rows and the owner and controller list the three-team
/// encoders take.
fn split(rows: &[WireRow]) -> (Vec<ObjectiveControlDelta>, Vec<(u16, ObjectiveTeams)>) {
    rows.iter()
        .map(|r| (r.row, (r.row.object_index, r.teams)))
        .unzip()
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
        let rows = objective_rows(
            game,
            config,
            self.v212_esc_held_state(),
            game.snapshot().into_iter().map(|(t, _)| t),
        );
        let (rows, teams) = split(&rows);
        let count = rows.len();
        let packets = ObjectiveControlSnapshot {
            sequence,
            timestamp_ms,
            objectives: rows,
        }
        .encode_bootstrap_batches_with_teams(&teams, self.wire_profile)?;
        Ok(Some((packets, count)))
    }

    /// Escalation and Interdiction bots retain their original 2.12 contact
    /// radius, without the player position allowance. Planning stays inside.
    pub(super) fn bot_capture_reach_m(&self) -> f64 {
        if self.v212.is_some() {
            crate::objective_range::V212_CAPTURE_PAD_M - crate::bot_physics::Body::default().radius
        } else {
            0.0
        }
    }

    /// Living on-foot holders and their latest position, keyed by character index.
    pub(super) fn escalation_actors(
        &self,
    ) -> BTreeMap<u16, (u64, u8, replication::CharacterPosition, f64)> {
        let mut actors: BTreeMap<u16, (u64, u8, replication::CharacterPosition, f64)> = self
            .peers
            .values()
            .chain(self.active.iter())
            .filter_map(objectives::actor)
            .map(|actor| {
                (
                    actor.player,
                    (
                        u64::from(actor.generation),
                        actor.team,
                        actor.position,
                        self.player_trigger_reach_m(),
                    ),
                )
            })
            .collect();
        for (&id, bot) in &self.bot_registry.bots {
            if bot.health > 0
                && !bot.seated()
                && let Some(runtime) = bot.target.runtime.as_ref()
            {
                actors.entry(id).or_insert((
                    u64::from(runtime.generation),
                    bot.target.squad.team(),
                    runtime.position,
                    self.bot_capture_reach_m(),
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
        // A new round's match re-opens the spawns its objectives open.
        self.sync_escalation_forward_spawns(now)?;
        let now_ms = now.as_millis() as u32;
        let mut step = Step::default();
        let starting = game.game().started_ms().is_none();
        if starting {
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
        merge(
            &mut step,
            game.tick_with_contact(now_ms, |token, holder: Actor| {
                actors
                    .get(&holder.character)
                    .is_some_and(|&(generation, team, position, reach)| {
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
        let messages = self.commit_escalation_step(game, step, now, wall)?;
        if starting {
            self.queue_round_clock_end();
        }
        Ok(messages)
    }

    /// Bots act on the capture points the way humans do: a living, grounded
    /// bot standing in a point's trigger captures it when its team may (the
    /// board's `interaction`), or stops another team's capture, whoever owns
    /// the point. A request the rules refuse (a capturer's hold still running,
    /// a locked point) changes nothing.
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
        // A bot holding a point lets go when it leaves the trigger, as a
        // client releases its hold (a lost life ends it in the rules' tick).
        let reach = self.bot_capture_reach_m();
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

    /// A client's Activate (capture), Deactivate (stop another team's
    /// capture) or Release on A, B, C or D.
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
        // the server body (see `player_trigger_reach_m`).
        let in_range = point
            .range()
            .contains_with_reach(actor.position, self.player_trigger_reach_m());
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

    /// Use the shared reward outbox for attributed secure-and-hold callbacks:
    /// a capturer's finished hold and an owner's defence, and the completed
    /// capture for the character whose capture it was at the end. A stop that
    /// takes a capture over earns nothing until that capture completes.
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
    pub(crate) fn commit_escalation_step(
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
        let held = self.v212_esc_held_state();
        let current = objective_rows(
            &game,
            &config,
            held,
            step.objectives.iter().map(|(t, _)| *t),
        );
        let [settle, hold] = completion_rows(&config, held, &step, &current);
        // Each stage is its own update, in this order (see `completion_rows`).
        let stages: Vec<(&str, Vec<WireRow>)> =
            [("settle", settle), ("held", hold), ("current", current)]
                .into_iter()
                .filter(|(_, rows)| !rows.is_empty())
                .collect();
        let mut packets = Vec::with_capacity(stages.len());
        for (_, rows) in &stages {
            let (rows, teams) = split(rows);
            packets.push(
                ObjectiveControlSnapshot {
                    sequence: 1,
                    timestamp_ms: now_ms,
                    objectives: rows,
                }
                .encode_with_teams_with_profile(&[], &teams, self.wire_profile)?,
            );
        }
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
        progression::check_rewards(&objective_rewards)?;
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
        for (stage, rows) in &stages {
            self.record(
                json!({"op":"escalation_objectives","timestamp_ms":now_ms,"stage":stage,
                    "objectives":rows.iter().map(|r| json!({
                        "object_index":r.row.object_index,"state":r.row.state_actor.state as u8,
                        "rule_state":r.rule_state as u8,
                        "actor_index":r.row.state_actor.actor_index,
                        "expiration_time_ms":r.row.expiration_time_ms,
                        "deactivation_time_ms":r.row.deactivation_time_ms,
                        "health_percent":r.row.health_percent,
                        "owner":r.teams.owner,"controller":r.teams.controller}))
                        .collect::<Vec<_>>()}),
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
        for packet in packets {
            for recipient in self.peers.values_mut().chain(self.active.iter_mut()) {
                if recipient.receives_objective_state() {
                    recipient.queue_state_shared(packet.clone());
                }
            }
        }
        self.publish_bot_escalation_board(&game, &config)?;
        self.escalation = Some(game);
        self.sync_escalation_forward_spawns(now)?;
        self.publish_round_update(now, ScorePublication::Escalation { primary })
    }
}
