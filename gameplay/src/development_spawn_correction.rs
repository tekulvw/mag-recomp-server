//! `--development-spawn-correction FACTION:x,y,z`: a test-only server push of
//! a player's own Character position, a fixed delay after each life starts.
//!
//! Off by default; with no point configured nothing here runs and no record,
//! message or tracked state changes. Repeating the flag for one faction gives
//! it an ordered list of points: each player's first life in a round goes to
//! the first point, the second life to the second, and so on, wrapping after
//! the last. A new round (a new `round_number`) starts the list again.
//! With a point for the player's faction
//! (0 Valor, 1 Raven, 2 SVER), the world tick notes each new life once the
//! player has entered the game, and after the delay queues one ordinary
//! reliable Character update carrying only field 5 (position) to every
//! recipient in the world, the owner included. The update takes its
//! per-recipient sequence when it drains, so it is newer than anything the
//! owner already holds. The server's tracked position moves at once, as a
//! `ServerCorrection`, so owner reports are queued until the owner
//! acknowledges the push (CorrectionAck items for type 3, field 5), and the
//! fall tracker restarts from the new height.
//!
//! A pushed correction the owner has not acknowledged after [`ACK_TIMEOUT`]
//! is abandoned, so a client that never answers cannot pin its tracked
//! position for the rest of the life. A player who is seated when the delay
//! ends is left alone for that life.
//!
//! Records (`op: development_spawn_correction`): `queued` when the update is
//! queued, `sent` with the owner's bound sequence once it drains, `resolved`
//! when the pending correction clears (normally the owner's ACK, which the
//! event record also logs as `correction_ack`), `abandoned` after the
//! timeout, and `skipped` for a seated player.
use crate::*;

/// The delay from a life's start to its correction when none is configured.
pub const DEFAULT_DELAY: Duration = Duration::from_secs(3);
/// The longest delay accepted.
pub const MAX_DELAY: Duration = Duration::from_secs(120);
/// How long a pushed correction may wait for the owner's ACK.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(5);

/// The most points one faction's list may hold.
pub const MAX_POINTS_PER_FACTION: usize = 8;

/// The configured points, by faction in life order, and the delay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    points: [[Option<replication::CharacterPosition>; MAX_POINTS_PER_FACTION]; 3],
    delay: Duration,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            points: [[None; MAX_POINTS_PER_FACTION]; 3],
            delay: DEFAULT_DELAY,
        }
    }
}
impl Config {
    /// `FACTION:x,y,z`, with the faction as 0/1/2 or valor/raven/sver.
    pub fn parse_point(value: &str) -> Result<(u8, replication::CharacterPosition), &'static str> {
        const INVALID: &str = "invalid_development_spawn_correction";
        let (faction, point) = value.split_once(':').ok_or(INVALID)?;
        let faction = match faction.trim().to_ascii_lowercase().as_str() {
            "0" | "valor" => 0,
            "1" | "raven" => 1,
            "2" | "sver" => 2,
            _ => return Err(INVALID),
        };
        let values = point
            .split(',')
            .map(|v| v.trim().parse::<f32>().map_err(|_| INVALID))
            .collect::<Result<Vec<_>, _>>()?;
        let [x, y, z] = values[..] else {
            return Err(INVALID);
        };
        let position = correction_ack::quantized(replication::CharacterPosition { x, y, z })
            .map_err(|_| INVALID)?;
        Ok((faction, position))
    }
    /// Appends a point to one faction's list, in life order.
    pub fn with_point(
        mut self,
        faction: u8,
        position: replication::CharacterPosition,
    ) -> Result<Self, &'static str> {
        let slot = self
            .points
            .get_mut(usize::from(faction))
            .ok_or("invalid_development_spawn_correction")?
            .iter_mut()
            .find(|slot| slot.is_none())
            .ok_or("too_many_development_spawn_correction_points")?;
        *slot = Some(correction_ack::quantized(position)?);
        Ok(self)
    }
    pub fn with_delay(mut self, delay: Duration) -> Result<Self, &'static str> {
        if delay > MAX_DELAY {
            return Err("invalid_development_spawn_correction_delay");
        }
        self.delay = delay;
        Ok(self)
    }
    pub fn is_empty(&self) -> bool {
        (0..3).all(|faction| self.points(faction).is_empty())
    }
    /// One faction's points, in life order.
    pub fn points(&self, faction: u8) -> Vec<replication::CharacterPosition> {
        self.points
            .get(usize::from(faction))
            .map(|list| list.iter().map_while(|p| *p).collect())
            .unwrap_or_default()
    }
    /// The point for a player's `life`-th life in a round (0-based), wrapping.
    pub fn point(&self, faction: u8, life: u32) -> Option<replication::CharacterPosition> {
        let points = self.points(faction);
        (!points.is_empty()).then(|| points[life as usize % points.len()])
    }
    pub fn delay(&self) -> Duration {
        self.delay
    }
    /// For the startup record.
    pub fn describe(&self) -> Value {
        json!({"delay_ms":self.delay.as_millis() as u64,"ack_timeout_ms":ACK_TIMEOUT.as_millis() as u64,
            "points":(0..3u8).flat_map(|f| self.points(f).into_iter().enumerate()
                .map(move |(i, p)| json!({"faction":f,"index":i,"position":p}))).collect::<Vec<_>>()})
    }
}

/// One player's correction for its current life.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LifeCorrection {
    generation: u32,
    /// The round this player's lives are counted in.
    round: u64,
    /// This life's 0-based place among the player's lives in that round.
    life: u32,
    phase: Phase,
}
#[derive(Clone, Copy, Debug)]
enum Phase {
    Waiting {
        due: Duration,
        position: replication::CharacterPosition,
    },
    Sent {
        at: Duration,
        position: replication::CharacterPosition,
        /// The owner's recipient sequence, once the update drained to it.
        sequence: Option<u32>,
    },
    Done,
}
impl LifeCorrection {
    /// Called when the owner's drained Character update bound the pending
    /// correction to `sequence`; true the first time for a sent correction.
    pub(crate) fn bound(&mut self, sequence: u32) -> bool {
        match &mut self.phase {
            Phase::Sent {
                sequence: slot @ None,
                ..
            } => {
                *slot = Some(sequence);
                true
            }
            _ => false,
        }
    }
}

enum Step {
    Start(u32, replication::CharacterPosition),
    Send(replication::CharacterPosition),
    Skip,
    Resolved,
    Abandon,
}

impl<W: Write> Engine<W> {
    pub fn with_development_spawn_correction(mut self, config: Config) -> Self {
        self.development_spawn_correction = (!config.is_empty()).then_some(config);
        self
    }
    /// Runs every world tick; a no-op without a configured point.
    pub(crate) fn tick_development_spawn_corrections(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(config) = self.development_spawn_correction else {
            return Ok(());
        };
        let ids: Vec<String> = self
            .active
            .iter()
            .chain(self.peers.values())
            .map(|actor| actor.reservation.id.clone())
            .collect();
        for id in ids {
            self.step_spawn_correction(&config, &id, now, wall)?;
        }
        Ok(())
    }
    fn spawn_correction_actor(&self, id: &str) -> Option<&Active> {
        self.active
            .as_ref()
            .filter(|a| a.reservation.id == id)
            .or_else(|| self.peers.get(id))
    }
    fn spawn_correction_actor_mut(&mut self, id: &str) -> Option<&mut Active> {
        if self.active.as_ref().is_some_and(|a| a.reservation.id == id) {
            self.active.as_mut()
        } else {
            self.peers.get_mut(id)
        }
    }
    fn step_spawn_correction(
        &mut self,
        config: &Config,
        id: &str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(actor) = self.spawn_correction_actor(id) else {
            return Ok(());
        };
        let faction = actor.reservation.character.faction;
        let count = config.points(faction).len();
        if count == 0 {
            return Ok(());
        }
        let CharacterLife::Alive { generation, .. } = actor.life else {
            return Ok(());
        };
        if !actor.entered_game || !actor.ready_for_updates || actor.initial_objects.is_none() {
            return Ok(());
        }
        let round = self.round_number;
        let step = match actor.spawn_correction {
            Some(life) if life.generation == generation && life.round == round => {
                match life.phase {
                    Phase::Waiting { due, position } if now >= due => {
                        if actor.is_mounted() {
                            Step::Skip
                        } else {
                            Step::Send(position)
                        }
                    }
                    Phase::Sent { .. } if !actor.tracking.correction_pending() => Step::Resolved,
                    Phase::Sent { at, .. } if now >= at.saturating_add(ACK_TIMEOUT) => {
                        Step::Abandon
                    }
                    _ => return Ok(()),
                }
            }
            previous => {
                // The player's next life in this round, or its first.
                let life = previous
                    .filter(|p| p.round == round)
                    .map_or(0, |p| p.life.saturating_add(1));
                Step::Start(
                    life,
                    config
                        .point(faction, life)
                        .ok_or("development_spawn_correction_point_missing")?,
                )
            }
        };
        let life = match step {
            Step::Start(life, _) => life,
            _ => actor.spawn_correction.map_or(0, |l| l.life),
        };
        // Only a list of more than one point names its place in the records.
        let cycle = (count > 1).then(
            || json!({"life_index":life,"point_index":life as usize % count,"point_count":count}),
        );
        let player = actor.reservation.player;
        let world = actor.reservation.world;
        let base = json!({"op":"development_spawn_correction","reservation_id":id,"player_id":player,
            "world_id":world,"faction":faction,"generation":generation,
            "timestamp_ms":now.as_millis() as u64});
        let with = |mut base: Value, extra: Value| {
            if let (Some(base), Value::Object(extra)) = (base.as_object_mut(), extra) {
                base.extend(extra);
            }
            base
        };
        let base = match cycle {
            Some(cycle) => with(base, cycle),
            None => base,
        };
        match step {
            Step::Start(life, position) => {
                let due = now
                    .checked_add(config.delay)
                    .ok_or("development_spawn_correction_time_overflow")?;
                self.spawn_correction_actor_mut(id)
                    .ok_or("development_spawn_correction_actor_missing")?
                    .spawn_correction = Some(LifeCorrection {
                    generation,
                    round,
                    life,
                    phase: Phase::Waiting { due, position },
                });
            }
            Step::Skip => {
                self.record(
                    with(base, json!({"phase":"skipped","reason":"mounted"})),
                    wall,
                )?;
                self.spawn_correction_actor_mut(id)
                    .ok_or("development_spawn_correction_actor_missing")?
                    .spawn_correction = Some(LifeCorrection {
                    generation,
                    round,
                    life,
                    phase: Phase::Done,
                });
            }
            Step::Send(position) => {
                let fields = player_tracking::ClientCharacterFields {
                    position: Some(position),
                    ..Default::default()
                };
                let packet = replication::multiplayer::CharacterOwnerDelta {
                    // Each recipient's own sequence replaces this on drain.
                    sequence: 1,
                    timestamp_ms: now.as_millis() as u32,
                    player,
                    fields: &fields,
                }
                .encode_with_profile(self.wire_profile)?;
                let mut fall = actor.fall_tracker.clone();
                fall.reset(
                    generation,
                    actor.tracking.accepted_position_sequence,
                    position.y,
                )?;
                let from = actor.tracking.sample.map(|sample| sample.position);
                let recipients: Vec<u16> = self
                    .active
                    .iter()
                    .chain(self.peers.values())
                    .filter(|a| a.reservation.world == world && a.initial_objects.is_some())
                    .map(|a| a.reservation.player)
                    .collect();
                self.record(
                    with(
                        base,
                        json!({"phase":"queued","position":position,"from":from,
                        "recipients":recipients,"publication_hex":protocol::encode_hex(&packet)}),
                    ),
                    wall,
                )?;
                let actor = self
                    .spawn_correction_actor_mut(id)
                    .ok_or("development_spawn_correction_actor_missing")?;
                actor.fall_tracker = fall;
                actor.tracking.server_position(
                    position,
                    player_tracking::PositionOrigin::ServerCorrection,
                    now.as_millis() as u64,
                );
                actor.owner_fields.position = Some(position);
                actor.spawn_correction = Some(LifeCorrection {
                    generation,
                    round,
                    life,
                    phase: Phase::Sent {
                        at: now,
                        position,
                        sequence: None,
                    },
                });
                for recipient in self
                    .active
                    .iter_mut()
                    .chain(self.peers.values_mut())
                    .filter(|a| a.reservation.world == world && a.initial_objects.is_some())
                {
                    recipient.queue_shared(packet.clone());
                }
            }
            Step::Resolved | Step::Abandon => {
                let abandon = matches!(step, Step::Abandon);
                let Some(Phase::Sent {
                    position, sequence, ..
                }) = actor.spawn_correction.map(|l| l.phase)
                else {
                    return Err("development_spawn_correction_not_sent");
                };
                let mut tracking = actor.tracking.clone();
                // Like an ACK that releases a queued report, an abandoned
                // push hands peers the owner's own newest position.
                let adopted = if abandon {
                    tracking.abandon_correction()
                } else {
                    None
                };
                let publication = adopted
                    .map(|sample| {
                        let fields = player_tracking::ClientCharacterFields {
                            position: Some(sample.position),
                            ..Default::default()
                        };
                        replication::multiplayer::CharacterOwnerDelta {
                            sequence: 1,
                            timestamp_ms: now.as_millis() as u32,
                            player,
                            fields: &fields,
                        }
                        .encode_with_profile(self.wire_profile)
                    })
                    .transpose()?;
                let sample = tracking.sample;
                self.record(
                    with(
                        base,
                        json!({"phase":if abandon {"abandoned"} else {"resolved"},
                        "position":position,"update_sequence":sequence,
                        "tracked_position":sample.map(|s| s.position),
                        "tracked_origin":sample.map(|s| s.origin),
                        "accepted_position_sequence":tracking.accepted_position_sequence,
                        "adopted_owner_report":adopted.map(|s| json!({"position":s.position,"client_sequence":s.client_sequence}))}),
                    ),
                    wall,
                )?;
                let actor = self
                    .spawn_correction_actor_mut(id)
                    .ok_or("development_spawn_correction_actor_missing")?;
                actor.tracking = tracking;
                if let Some(sample) = adopted {
                    actor.owner_fields.position = Some(sample.position);
                }
                actor.spawn_correction = Some(LifeCorrection {
                    generation,
                    round,
                    life,
                    phase: Phase::Done,
                });
                if let Some(packet) = publication {
                    for recipient in self
                        .active
                        .iter_mut()
                        .chain(self.peers.values_mut())
                        .filter(|a| {
                            a.reservation.world == world
                                && a.reservation.player != player
                                && a.initial_objects.is_some()
                        })
                    {
                        recipient.queue_shared(packet.clone());
                    }
                }
            }
        }
        Ok(())
    }
    /// Records the owner sequence each sent correction drained with.
    pub(crate) fn record_spawn_corrections_bound(
        &mut self,
        bound: Vec<(String, u16, u32)>,
        wall: u64,
    ) -> Result<(), &'static str> {
        for (id, player, sequence) in bound {
            self.record(
                json!({"op":"development_spawn_correction","phase":"sent","reservation_id":id,
                    "player_id":player,"update_sequence":sequence}),
                wall,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "development_spawn_correction_tests.rs"]
mod tests;
