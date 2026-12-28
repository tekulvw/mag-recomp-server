//! Bot mode of `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE`: hold one bot still,
//! placed first if asked, so a lab client has a target that stays put; or put
//! one at a bunker's gun, so a lab client can take it from a bot.
//!
//! `{"id":..,"bot":{"index":N,"hold_seconds":S}}` holds bot N (its object
//! index; its character id is `0x0380_0000 | N`) where it stands for S
//! seconds (default [`DEFAULT_HOLD_SECONDS`], at most [`MAX_HOLD_SECONDS`]).
//! With `position` (and optionally `yaw_deg` and `snap_to_ground`, as in the
//! on-foot mode) it is first placed there. With
//! `"in_front_of_player":{"player":P,"distance_m":D}` instead it is placed D
//! metres straight ahead of player P's last accepted position and facing, on
//! the ground below, facing the same way as the player (its back to them;
//! `yaw_deg` overrides that facing). `"bot":{"index":N,"release":true}` ends
//! a hold early.
//!
//! The placement is the bots' own force-position correction (the one the
//! Acquisition character moves use): the route, task, passage state and
//! actor reservation restart at the new spot, and one ordinary Character
//! update (field 5, and field 7 with a facing) goes to every client that
//! holds the bot, the same way each bot step is published. Clients that meet
//! the bot later get it in its snapshot, which reads the same state.
//!
//! While held the bot takes no route, task, operator role, cover, traffic
//! yield, medic approach, resupply, healing (its own, or a bot medic's) and
//! does not aim or fire. It still stands under the bots' idle physics, and
//! damage reaches it as it reaches any bot. The hold ends, with one
//! `dev_bot_hold_ended` record, when it expires, is released or replaced,
//! when the bot is downed or killed, or when the bot leaves the world.
//!
//! `{"id":..,"bot":{"index":N,"gun":H}}` seats bot N at the gun of hospital H
//! and makes it the crew of that gun's post, with `MAG_GAMEPLAY_V212_BOT_CREWS`
//! naming `turrets`. Only how far away the bot is goes unchecked. It is an
//! ordinary gunner from then on, not a held bot (`bot_crews`): it yields to
//! players and goes back. `release` takes it out of the bunker, from whichever
//! seat it is in.
use super::*;
use crate::{bot_crews::Crew, bot_seats, development_target::BotPhase, seated_death::SeatIdentity};

/// Hold length when a request names none.
pub const DEFAULT_HOLD_SECONDS: f32 = 60.;
/// The longest hold.
pub const MAX_HOLD_SECONDS: f32 = 300.;
/// Accepted `in_front_of_player.distance_m`.
pub const IN_FRONT_RANGE_M: std::ops::RangeInclusive<f32> = 0.5..=50.;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BotRequest {
    /// The bot's object index, `object_index` in bot records.
    pub index: u16,
    /// Seconds to hold, (0, 300]; 60 when absent.
    #[serde(default)]
    pub hold_seconds: Option<f32>,
    /// Seat the bot at the gun of this hospital instead of holding it.
    #[serde(default)]
    pub gun: Option<u16>,
    /// End this bot's hold, or its time in a bunker, instead.
    #[serde(default)]
    pub release: bool,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InFrontOf {
    /// The player (Character object) index, `player_id` in records.
    pub player: u16,
    /// Horizontal distance ahead of the player's feet.
    pub distance_m: f32,
}
impl BotRequest {
    pub(super) fn check(&self, request: &Request, targeted: bool) -> Result<(), &'static str> {
        if targeted || request.vehicle.is_some() {
            return Err("bot_takes_no_other_target");
        }
        if self.release {
            if self.hold_seconds.is_some()
                || self.gun.is_some()
                || request.position.is_some()
                || request.in_front_of_player.is_some()
                || request.yaw_deg.is_some()
                || request.snap_to_ground
            {
                return Err("release_takes_nothing_else");
            }
            return Ok(());
        }
        if self.gun.is_some() {
            if self.hold_seconds.is_some() {
                return Err("gun_takes_no_hold");
            }
            if request.position.is_some()
                || request.in_front_of_player.is_some()
                || request.yaw_deg.is_some()
                || request.snap_to_ground
            {
                return Err("gun_takes_no_position");
            }
            return Ok(());
        }
        if self
            .hold_seconds
            .is_some_and(|s| !s.is_finite() || s <= 0. || s > MAX_HOLD_SECONDS)
        {
            return Err("invalid_hold_seconds");
        }
        if let Some(front) = request.in_front_of_player {
            if request.position.is_some() {
                return Err("position_or_in_front_of_player");
            }
            if !IN_FRONT_RANGE_M.contains(&front.distance_m) {
                return Err("invalid_distance");
            }
        }
        Ok(())
    }
    /// The hold's length.
    pub fn hold(&self) -> Duration {
        Duration::from_secs_f32(self.hold_seconds.unwrap_or(DEFAULT_HOLD_SECONDS))
    }
}

/// `distance` metres ahead of `feet` along packed yaw `packed` (0-1023 from
/// +z, north, towards +x, west), at the same height.
pub fn in_front(feet: replication::CharacterPosition, packed: u16, distance: f32) -> [f32; 3] {
    let yaw = f32::from(packed % 1024) / 1024. * std::f32::consts::TAU;
    [
        feet.x + distance * yaw.sin(),
        feet.y,
        feet.z + distance * yaw.cos(),
    ]
}

/// One held bot.
#[derive(Clone, Debug)]
pub(crate) struct BotHold {
    request_id: String,
    allocation: u32,
    generation: u32,
    started: Duration,
    until: Duration,
}

/// A bot request ready to commit once its record is written.
pub(crate) enum BotPlan {
    Hold {
        index: u16,
        allocation: u32,
        generation: u32,
        position: replication::CharacterPosition,
        yaw: Option<u16>,
        packet: Vec<u8>,
        until: Duration,
    },
    Release {
        index: u16,
    },
    Gun {
        seat: SeatIdentity,
        crew: Crew,
        boarding: Box<bot_seats::Boarding>,
    },
    LeaveBunker(Box<bot_seats::Leaving>),
}

/// The hospital and seat a bot is in, if it is in one.
fn bunker_seat(bot: &crate::bot_registry::WorldBot) -> Option<(u16, u8)> {
    match bot.seat?.seat {
        SeatIdentity::Bunker {
            index: Some(index),
            seat,
        } => Some((index, seat)),
        _ => None,
    }
}

/// Whether a bot is on foot and at nothing a request must not cut into.
fn free_on_foot(
    bot: &crate::bot_registry::WorldBot,
    record: &mut Value,
) -> Result<(), &'static str> {
    if bot.climb.is_some() || bot.seated() {
        return Err("bot_mounted");
    }
    if bot.descent.is_some() {
        return Err("bot_parachuting");
    }
    if let Some(busy) = busy_with(bot) {
        record["busy_with"] = json!(busy);
        return Err("bot_busy");
    }
    Ok(())
}

/// A refusal of the gunner seat, as this request names it.
fn gun_refusal(code: &'static str) -> &'static str {
    match code {
        "bot_seat_occupied" => "bot_gun_taken",
        "bot_seat_already_held" => "bot_already_at_gun",
        "bot_seat_side_mismatch" => "bot_gun_side_mismatch",
        "bot_seat_turret_destroyed" | "bot_seat_bunker_not_operational" => {
            "bot_gun_not_operational"
        }
        "bot_seat_unknown_bunker" | "bot_seat_turret_unqualified" => "bot_gun_not_found",
        "bot_seat_bunker_full" => "bot_gun_bunker_full",
        other => other,
    }
}

/// What a bot is doing that a hold, or a seat, must not cut into.
pub(crate) fn busy_with(bot: &crate::bot_registry::WorldBot) -> Option<&'static str> {
    if bot.has_supply_action() {
        Some("resupply")
    } else if bot.drop_committed
        || bot.drop_waiting.is_some()
        || bot.drop_permit.is_some()
        || bot.drop_queue_passage.is_some()
        || bot.drop_holding_goal.is_some()
        || bot.holding_access.is_some()
        || bot.drop_resume
        || bot.drop_egress
        || bot.drop_retreat
        || bot.drop_reroute
    {
        Some("passage")
    } else if bot.task.operator {
        Some("objective_operator")
    } else if bot.traffic_yield.is_some() {
        Some("traffic_yield")
    } else {
        None
    }
}

impl<W: Write> Engine<W> {
    pub(super) fn plan_dev_bot(
        &self,
        request: &Request,
        bot: BotRequest,
        now: Duration,
        record: &mut Value,
    ) -> Result<Plan, &'static str> {
        let index = bot.index;
        record["object_index"] = json!(index);
        if bot.release {
            let plan = if self
                .dev_placement
                .as_ref()
                .is_some_and(|state| state.holds.contains_key(&index))
            {
                BotPlan::Release { index }
            } else {
                let held = self.bot_registry.bots.get(&index);
                let (bunker, seat) = held.and_then(bunker_seat).ok_or("bot_not_held")?;
                record["bunker_index"] = json!(bunker);
                record["from_seat"] = json!(seat);
                BotPlan::LeaveBunker(Box::new(self.plan_leaving(index, now)?))
            };
            record["action"] = json!("release");
            return Ok(Plan::Bot(plan));
        }
        record["action"] = json!(if bot.gun.is_some() { "gun" } else { "hold" });
        if bot.gun.is_some() && !self.v212_bot_crews().turrets {
            return Err("bot_crews_off");
        }
        let found = self.bot_registry.bots.get(&index).ok_or("bot_not_found")?;
        let runtime = found.target.runtime.ok_or("bot_not_alive")?;
        record["generation"] = json!(runtime.generation);
        if found.health == 0
            || found.downed.is_some()
            || matches!(runtime.phase, BotPhase::Dead)
            || runtime.physics_motion.is_none()
        {
            return Err("bot_not_alive");
        }
        if let Some(bunker) = bot.gun {
            return self.plan_dev_gun(found, index, bunker, now, record);
        }
        free_on_foot(found, record)?;
        record["from"] = json!(runtime.position);
        let (requested, snap, yaw) = match request.in_front_of_player {
            Some(front) => {
                let player = self
                    .active
                    .iter()
                    .chain(self.peers.values())
                    .find(|a| a.reservation.player == front.player)
                    .ok_or("player_not_found")?;
                let feet = player
                    .tracking
                    .sample
                    .ok_or("player_position_unknown")?
                    .position;
                let facing = player.owner_fields.yaw.ok_or("player_yaw_unknown")? % 1024;
                record["player_position"] = json!(feet);
                record["player_packed_yaw"] = json!(facing);
                let ahead = in_front(feet, facing, front.distance_m);
                record["requested_position"] = json!(ahead);
                // Facing the way the player faces: its back to them.
                (Some(ahead), true, request.packed_yaw().or(Some(facing)))
            }
            None => (
                request.position,
                request.snap_to_ground,
                request.packed_yaw(),
            ),
        };
        let position = match requested {
            Some(requested) => {
                let point =
                    self.dev_placement_point(requested, snap, CHARACTER_CLEARANCE_M, true, record)?;
                self.dev_bot_fit(point)?
            }
            None => runtime.position,
        };
        let hold = bot.hold();
        let until = now.checked_add(hold).ok_or("hold_clock_overflow")?;
        let fields = player_tracking::ClientCharacterFields {
            position: Some(position),
            yaw,
            ..Default::default()
        };
        let packet = replication::multiplayer::CharacterOwnerDelta {
            sequence: 2,
            timestamp_ms: now.as_millis() as u32,
            player: index,
            fields: &fields,
        }
        .encode_with_profile(self.wire_profile)?;
        record["final_position"] = json!(position);
        record["packed_yaw"] = json!(yaw);
        record["hold_ms"] = json!(hold.as_millis() as u64);
        record["mechanism"] = json!("bot_character_position_correction");
        record["publication_hex"] = json!(protocol::encode_hex(&packet));
        Ok(Plan::Bot(BotPlan::Hold {
            index,
            allocation: found.allocation_generation,
            generation: runtime.generation,
            position,
            yaw,
            packet,
            until,
        }))
    }

    /// Bot `index` to the gun of hospital `bunker`, from on foot anywhere or
    /// from another seat there. Everything but the way to it is checked as for
    /// any gunner.
    fn plan_dev_gun(
        &self,
        found: &crate::bot_registry::WorldBot,
        index: u16,
        bunker: u16,
        now: Duration,
        record: &mut Value,
    ) -> Result<Plan, &'static str> {
        const GUN: u8 = 0;
        let aboard = bunker_seat(found).filter(|(own, _)| *own == bunker);
        record["bunker_index"] = json!(bunker);
        record["from_seat"] = json!(aboard.map(|(_, seat)| seat));
        if aboard.is_none() {
            free_on_foot(found, record)?;
            if found.dev_held {
                record["busy_with"] = json!("dev_hold");
                return Err("bot_busy");
            }
        }
        let boarding = self
            .plan_boarding(index, bunker, GUN, now)
            .map_err(gun_refusal)?;
        // A bot that is making way for a player is still this gun's own.
        // Without its post it would sit in its passenger seat for good.
        if self
            .post_bot_aboard(bunker, GUN)
            .is_some_and(|crew| crew != index)
        {
            return Err("bot_gun_taken");
        }
        Ok(Plan::Bot(BotPlan::Gun {
            seat: SeatIdentity::Bunker {
                index: Some(bunker),
                seat: GUN,
            },
            crew: Crew {
                bot: index,
                generation: bot_seats::living(found)?,
            },
            boarding: Box::new(boarding),
        }))
    }

    /// Where a bot body fits at `point`: settled out of geometry it overlaps
    /// slightly, refused inside a wall. Unchecked without a collision world.
    fn dev_bot_fit(
        &self,
        point: replication::CharacterPosition,
    ) -> Result<replication::CharacterPosition, &'static str> {
        let Some(world) = self.collision_world.as_ref().filter(|scene| {
            scene.stats().triangles != 0 && scene.metadata().map_name == self.map_name()
        }) else {
            return Ok(point);
        };
        let terrain =
            bot_physics::WorldTerrain::new(Some(world), self.map_name()).map_err(|e| e.code())?;
        let motion = terrain
            .start_motion(
                [point.x.into(), point.y.into(), point.z.into()],
                self.bot_movement_body(),
            )
            .map_err(|e| match e {
                bot_physics::PhysicsError::Obstructed => "position_blocked",
                e => e.code(),
            })?;
        correction_ack::quantized(replication::CharacterPosition {
            x: motion.position[0] as f32,
            y: motion.position[1] as f32,
            z: motion.position[2] as f32,
        })
        .map_err(|_| "position_invalid")
    }

    pub(super) fn commit_dev_bot(
        &mut self,
        plan: BotPlan,
        request: &Request,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let (index, allocation, generation, position, yaw, packet, until) = match plan {
            BotPlan::Release { index } => {
                return self.end_dev_bot_hold(index, "released", now, wall);
            }
            BotPlan::Gun {
                seat,
                crew,
                boarding,
            } => {
                // Nobody else is on the way to that gun from now on, nor this
                // bot to another.
                let meant = |post, walker: Crew| post == seat || walker.bot == crew.bot;
                self.stop_walkers(meant, "dev_placement", now, wall)?;
                self.board_bot(*boarding, "dev_placement", now, wall)?;
                self.bot_crews.man(seat, crew);
                return Ok(());
            }
            BotPlan::LeaveBunker(leaving) => {
                return self
                    .leave_bunker(*leaving, "dev_placement", now, wall)
                    .map(|_| ());
            }
            BotPlan::Hold {
                index,
                allocation,
                generation,
                position,
                yaw,
                packet,
                until,
            } => (index, allocation, generation, position, yaw, packet, until),
        };
        if self
            .dev_placement
            .as_ref()
            .is_some_and(|state| state.holds.contains_key(&index))
        {
            self.end_dev_bot_hold(index, "replaced", now, wall)?;
        }
        // Hand back what owns the body now: a cover episode stands it up, a
        // medic approach ends.
        self.preempt_cover(index, now, wall)?;
        if self
            .bot_registry
            .bots
            .get(&index)
            .is_some_and(|bot| bot.medic_approach.is_some())
        {
            let receipt = self.end_medic_approach(index, "dev_hold", now);
            self.record(receipt, wall)?;
        }
        self.bot_registry
            .correct_character_position(index, generation, position, now)?;
        let bot = self
            .bot_registry
            .bots
            .get_mut(&index)
            .ok_or("bot_not_found")?;
        if let Some(yaw) = yaw {
            bot.yaw = yaw;
        }
        bot.dev_held = true;
        self.broadcast_bot_state_packet(index, packet);
        if let Some(state) = self.dev_placement.as_mut() {
            state.holds.insert(
                index,
                BotHold {
                    request_id: request.id.clone(),
                    allocation,
                    generation,
                    started: now,
                    until,
                },
            );
        }
        Ok(())
    }

    /// Ends holds whose bot was downed, killed or removed, or whose time ran
    /// out. Runs before the bots plan each tick.
    pub(super) fn follow_dev_bot_holds(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(state) = self.dev_placement.as_ref().filter(|s| !s.holds.is_empty()) else {
            return Ok(());
        };
        let mut ended = Vec::new();
        for (&index, hold) in &state.holds {
            let bot = self
                .bot_registry
                .bots
                .get(&index)
                .filter(|bot| bot.allocation_generation == hold.allocation);
            let reason = match bot {
                None => "bot_removed",
                Some(bot) => match bot.target.runtime {
                    Some(r) if r.generation == hold.generation => {
                        if bot.downed.is_some() {
                            "downed"
                        } else if bot.health == 0 || matches!(r.phase, BotPhase::Dead) {
                            "killed"
                        } else if now >= hold.until {
                            "expired"
                        } else {
                            continue;
                        }
                    }
                    _ => "killed",
                },
            };
            ended.push((index, reason));
        }
        for (index, reason) in ended {
            self.end_dev_bot_hold(index, reason, now, wall)?;
        }
        Ok(())
    }

    /// Records the end of bot `index`'s hold and returns the bot to its
    /// ordinary planning.
    fn end_dev_bot_hold(
        &mut self,
        index: u16,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(hold) = self
            .dev_placement
            .as_mut()
            .and_then(|state| state.holds.remove(&index))
        else {
            return Ok(());
        };
        let bot = self
            .bot_registry
            .bots
            .get_mut(&index)
            .filter(|bot| bot.allocation_generation == hold.allocation);
        let position = bot
            .as_ref()
            .and_then(|bot| bot.target.runtime)
            .map(|r| r.position);
        let health = bot.as_ref().map(|bot| bot.health);
        if let Some(bot) = bot {
            bot.dev_held = false;
        }
        self.record(
            json!({"op":"dev_bot_hold_ended","request_id":hold.request_id,
                "object_index":index,"generation":hold.generation,"reason":reason,
                "held_ms":now.saturating_sub(hold.started).as_millis() as u64,
                "position":position,"health_quarter_points":health,
                "timestamp_ms":now.as_millis() as u64}),
            wall,
        )
    }

    /// Whether the dev placement file holds bot `index` still.
    #[cfg(test)]
    pub(crate) fn dev_bot_held(&self, index: u16) -> bool {
        self.dev_placement
            .as_ref()
            .is_some_and(|state| state.holds.contains_key(&index))
    }
}
