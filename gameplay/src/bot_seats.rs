//! A bot boards, changes and leaves a hospital seat.
//!
//! A bot always moves in or out of a seat in an update of its own. Each
//! operation checks and encodes everything first, then records it, and only
//! then changes the seat, the turret grant and the bot, and tells the clients:
//! a refusal or a failed record leaves all of them as they were. A bot that
//! dies or is removed in its seat frees it through [`Engine::release_bot_seat`]
//! instead, once the caller has recorded that.
use crate::{
    bot_absent_clients::SeatChange,
    bot_gunners::GunMount,
    bot_registry::WorldBot,
    character_seats::{BotSeat, Count},
    seated_death::SeatIdentity,
    *,
};

/// How a bot left its seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BotExit {
    /// It stands at a clear place beside the hospital.
    OnFoot,
    /// There was no such place. The life ended with nobody to credit, and the
    /// bot comes back with its side's next wave.
    Removed,
}

/// A bot's move into a seat, checked and encoded but not made.
pub(crate) struct Boarding {
    bot: u16,
    generation: u32,
    index: u16,
    from: Option<u8>,
    seat: u8,
    position: replication::CharacterPosition,
    turret: Option<hospital_turrets::Runtime>,
    joint: Vec<u8>,
    alone: Vec<u8>,
}

/// A bot's way out of its seat, checked and encoded but not taken.
pub(crate) struct Leaving {
    bot: u16,
    generation: u32,
    index: u16,
    seat: u8,
    outcome: BotExit,
    /// The exit as recorded.
    exit: Value,
    pose: vehicle_exit::BunkerExit,
    /// The damage a removal ends the life with.
    dead: replication::CharacterDamage,
    turret: Option<hospital_turrets::Runtime>,
    joint: Vec<u8>,
    alone: Vec<u8>,
}

/// How a bot makes room for a player.
pub(crate) enum WayOut {
    Seat(Box<Boarding>),
    Outside(Box<Leaving>),
}

impl WayOut {
    /// The seat it moves to, or None on foot.
    pub(crate) fn seat(&self) -> Option<u8> {
        match self {
            Self::Seat(boarding) => Some(boarding.seat),
            Self::Outside(_) => None,
        }
    }
}

/// The character update reaches clients through their reliable queue, which
/// numbers it again when it drains. The seat encoder refuses less than this.
pub(crate) const QUEUED_SEQUENCE: u32 = 5;

/// The life of a bot that can be seated or unseated.
pub(crate) fn living(bot: &WorldBot) -> Result<u32, &'static str> {
    bot.target
        .runtime
        .filter(|_| bot.health > 0 && bot.downed.is_none())
        .map(|runtime| runtime.generation)
        .ok_or("bot_not_alive")
}

impl<W: Write> Engine<W> {
    /// Seat `bot` in hospital `index`: from on foot anywhere, or from another
    /// seat of that hospital. The caller decides whether it is near enough.
    #[cfg(test)]
    pub(crate) fn seat_bot(
        &mut self,
        bot: u16,
        index: u16,
        seat: u8,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let boarding = self.plan_boarding(bot, index, seat, now)?;
        self.board_bot(boarding, reason, now, wall)
    }

    /// The checks of a bot taking a seat: the move, or why it is refused.
    pub(crate) fn plan_boarding(
        &self,
        bot: u16,
        index: u16,
        seat: u8,
        now: Duration,
    ) -> Result<Boarding, &'static str> {
        let held = self.bot_registry.bots.get(&bot).ok_or("bot_not_found")?;
        let generation = living(held)?;
        let hospital = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .ok_or("bot_seat_unknown_bunker")?;
        let from = match held.seat.map(|held| held.seat) {
            None => None,
            Some(SeatIdentity::Bunker {
                index: Some(own),
                seat,
            }) if own == index => Some(seat),
            Some(_) => return Err("bot_seat_in_another_vehicle"),
        };
        if from == Some(seat) {
            return Err("bot_seat_already_held");
        }
        if from.is_none()
            && (held.dev_held
                || held.descent.is_some()
                || held.climb.is_some()
                || dev_placement::bot::busy_with(held).is_some())
        {
            return Err("bot_seat_bot_busy");
        }
        if !hospital.operational {
            return Err("bot_seat_bunker_not_operational");
        }
        if hospital.team != held.target.squad.team() || hospital.faction != held.target.faction {
            return Err("bot_seat_side_mismatch");
        }
        if seat > hospital.passenger_seats {
            return Err("bot_seat_invalid");
        }
        let mut occupants = 0;
        for (taken, _) in self.bunker_occupants(index, Count::Everyone) {
            if taken == seat {
                return Err("bot_seat_occupied");
            }
            occupants += 1;
        }
        if from.is_none() && occupants >= usize::from(hospital.max_occupancy) {
            return Err("bot_seat_bunker_full");
        }
        let (turret, definition) = if seat == 0 {
            if !hospital.turret_operational {
                return Err("bot_seat_turret_destroyed");
            }
            self.check_hospital_turret_queue(
                self.active
                    .iter()
                    .chain(self.peers.values())
                    .filter(|actor| actor.initial_objects.is_some()),
                1,
                |_| 0,
            )?;
            let (next, items) = self
                .hospital_turret(index)
                .ok_or("bot_seat_turret_unqualified")?
                .mount_bot(bot, generation, self.v212.is_some())?;
            (Some(next), Some(items))
        } else {
            (self.released_turret(index, from), None)
        };
        let position = self.hospital_seat_position(index, seat)?;
        position.validate()?;
        let ownership = self.bunker_ownership_after(index, bot, Some(seat));
        let joint = replication::AlphaSeatTransition {
            sequence: QUEUED_SEQUENCE,
            timestamp_ms: now.as_millis() as u32,
            action: replication::AlphaSeatAction::Mount {
                seat,
                client_index: bot,
            },
        }
        .encode_bunker_with_definition(
            index,
            bot,
            Some(ownership),
            definition,
            self.wire_profile,
        )?;
        let alone = self.bunker_ownership_alone(index, ownership, definition, now)?;
        Ok(Boarding {
            bot,
            generation,
            index,
            from,
            seat,
            position,
            turret,
            joint,
            alone,
        })
    }

    /// Record and make a move planned just before.
    pub(crate) fn board_bot(
        &mut self,
        boarding: Boarding,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Boarding {
            bot,
            generation,
            index,
            from,
            seat,
            position,
            turret,
            joint,
            alone,
        } = boarding;
        // What boarding ends goes in the same record: a second one could fail
        // with the bot already in the seat.
        let approaching = self.bot_registry.bots[&bot].medic_approach.is_some();
        let ended: Vec<_> = self
            .drop_cover_receipt(bot, now)
            .into_iter()
            .chain(approaching.then(|| self.medic_approach_receipt(bot, "seated", now)))
            .collect();
        self.record(
            json!({"op":"bot_seat","timestamp_ms":now.as_millis() as u64,"object_index":bot,
                "generation":generation,"bunker_index":index,"from_seat":from,"to_seat":seat,
                "reason":reason,"exit":Value::Null,"ended":ended}),
            wall,
        )?;

        // The seat itself shows the bot upright: no stand-up update first.
        self.bot_registry.bots.get_mut(&bot).unwrap().stance = 0;
        self.drop_cover(bot, now);
        if approaching {
            self.leave_medic_approach(bot, now);
        }
        self.bot_registry
            .place_seated(bot, generation, position, now)?;
        let held = self.bot_registry.bots.get_mut(&bot).unwrap();
        held.firearm.disengage();
        held.seat = Some(BotSeat::at(
            SeatIdentity::Bunker {
                index: Some(index),
                seat,
            },
            now,
        ));
        self.rest_bot_gun(bot, now)?;
        self.install_hospital_turret(index, turret);
        let change = SeatChange {
            bot,
            gun: GunMount::Hospital(index),
            boards: from.is_none(),
            at: now,
        };
        self.broadcast_bot_seat_packets(change, joint, alone)?;
        Ok(())
    }

    /// Take `bot` out of its hospital seat. It leaves where a player would,
    /// but only for a place that is clear: a bot is never put inside another
    /// body or a wall.
    #[cfg(test)]
    pub(crate) fn unseat_bot(
        &mut self,
        bot: u16,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<BotExit, &'static str> {
        let leaving = self.plan_leaving(bot, now)?;
        self.leave_bunker(leaving, reason, now, wall)
    }

    /// The checks of a bot leaving its seat: the way out, or why there is none.
    pub(crate) fn plan_leaving(&self, bot: u16, now: Duration) -> Result<Leaving, &'static str> {
        let held = self.bot_registry.bots.get(&bot).ok_or("bot_not_found")?;
        let Some(
            held_seat @ SeatIdentity::Bunker {
                index: Some(index),
                seat,
            },
        ) = held.seat.map(|held| held.seat)
        else {
            return Err("bot_not_in_a_bunker_seat");
        };
        let generation = living(held)?;
        let ownership = self.bunker_ownership_after(index, bot, None);
        let alone = self.bunker_ownership_alone(index, ownership, None, now)?;
        let turret = self.released_turret(index, Some(seat));
        let found = self.current_bunker_exit(index, bot, u32::MAX);
        let mut exit = match &found {
            Ok(qualified) => qualified.audit(),
            Err(error) => json!({"error":error}),
        };
        let clear = found
            .as_ref()
            .ok()
            .filter(|found| matches!(found.fallback, None | Some("nearby_search")))
            .map(|found| found.exit);
        let outcome = if clear.is_some() {
            BotExit::OnFoot
        } else {
            BotExit::Removed
        };
        exit["outcome"] = json!(match outcome {
            BotExit::OnFoot => "on_foot",
            BotExit::Removed => "removed",
        });
        let pose = match (clear, &found) {
            (Some(exit), _) => exit,
            (None, Ok(found)) => found.exit,
            (None, Err(_)) => {
                let exit = self
                    .seat_exit(bot, held.tracked_pose(), held_seat)
                    .ok_or("bot_seat_exit_unavailable")?;
                vehicle_exit::BunkerExit {
                    candidate_index: 0,
                    position: exit.position,
                    packed_yaw: exit.packed_yaw,
                }
            }
        };
        // Health 0 with no attacker: nobody is credited.
        let dead = replication::CharacterDamage {
            health_quarter_points: 0,
            ..bot_registry::initial_damage()
        };
        let joint = match outcome {
            BotExit::OnFoot => replication::AlphaSeatTransition {
                sequence: QUEUED_SEQUENCE,
                timestamp_ms: now.as_millis() as u32,
                action: replication::AlphaSeatAction::Exit {
                    yaw: pose.packed_yaw,
                    position: pose.position,
                },
            }
            .encode_for_bunker_with_profile(
                index,
                bot,
                Some(ownership),
                self.wire_profile,
            )?,
            // A client leaves the seat only for the exit pose sent with the
            // death (docs/seated-death-dismount.md).
            BotExit::Removed => replication::CharacterDamageUpdate {
                sequence: QUEUED_SEQUENCE,
                timestamp_ms: now.as_millis() as u32,
                object_index: bot,
                damage: dead,
                forced_state: Some(weapon_scavenge::death_state(
                    self.marks_final_deaths(),
                    true,
                )),
                seated_exit: Some(replication::TerminalSeatExit {
                    position: pose.position,
                    packed_yaw: pose.packed_yaw,
                    bunker_ownership: Some((index, ownership)),
                    ground_owner: None,
                }),
            }
            .encode_with_profile(self.wire_profile)?,
        };
        Ok(Leaving {
            bot,
            generation,
            index,
            seat,
            outcome,
            exit,
            pose,
            dead,
            turret,
            joint,
            alone,
        })
    }

    /// Record and take a way out planned just before.
    pub(crate) fn leave_bunker(
        &mut self,
        leaving: Leaving,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<BotExit, &'static str> {
        let Leaving {
            bot,
            generation,
            index,
            seat,
            outcome,
            exit,
            pose,
            dead,
            turret,
            joint,
            alone,
        } = leaving;
        self.record(
            json!({"op":"bot_seat","timestamp_ms":now.as_millis() as u64,"object_index":bot,
                "generation":generation,"bunker_index":index,"from_seat":seat,"to_seat":Value::Null,
                "reason":reason,"exit":exit}),
            wall,
        )?;

        self.bot_registry
            .correct_character_position(bot, generation, pose.position, now)?;
        let held = self.bot_registry.bots.get_mut(&bot).unwrap();
        held.seat = None;
        held.stance = 0;
        held.yaw = pose.packed_yaw;
        self.rest_bot_gun(bot, now)?;
        self.install_hospital_turret(index, turret);
        if outcome == BotExit::Removed {
            self.commit_bot_damage(bot, generation, dead, now)?;
        }
        let change = SeatChange {
            bot,
            gun: GunMount::Hospital(index),
            boards: false,
            at: now,
        };
        self.broadcast_bot_seat_packets(change, joint, alone)?;
        Ok(outcome)
    }

    /// The way of `bot` off its seat in hospital `index`: to a free passenger
    /// seat there if it `may_stay`, else out on foot. Err says why it has none.
    pub(crate) fn plan_giving_way(
        &self,
        bot: u16,
        index: u16,
        may_stay: bool,
        now: Duration,
    ) -> Result<WayOut, &'static str> {
        let free = self.free_bunker_passenger_seat(index).filter(|_| may_stay);
        if let Some(seat) = free
            && let Ok(boarding) = self.plan_boarding(bot, index, seat, now)
        {
            return Ok(WayOut::Seat(Box::new(boarding)));
        }
        let leaving = self.plan_leaving(bot, now)?;
        Ok(WayOut::Outside(Box::new(leaving)))
    }

    /// Whether every client that takes updates now has room for one more.
    pub(crate) fn room_for_seat_change(&self) -> Result<(), &'static str> {
        let gate = self.shared_drain_gate();
        self.check_hospital_turret_queue(
            self.active
                .iter()
                .chain(self.peers.values())
                .filter(|actor| actor.initial_objects.is_some() && gate.admits(actor)),
            1,
            |_| 0,
        )
    }

    /// Record and take a way planned just before.
    pub(crate) fn give_way(
        &mut self,
        way: WayOut,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        match way {
            WayOut::Seat(boarding) => self.board_bot(*boarding, reason, now, wall),
            WayOut::Outside(leaving) => self.leave_bunker(*leaving, reason, now, wall).map(|_| ()),
        }
    }

    /// The lowest passenger seat of hospital `index` nobody is in. Whether the
    /// hospital has room for one more is not asked: a bot that changes seat
    /// needs none. A life that starts there is given the highest one.
    pub(crate) fn free_bunker_passenger_seat(&self, index: u16) -> Option<u8> {
        let hospital = self.bunker_world.as_ref()?.hospital(index)?;
        let taken: Vec<_> = self
            .bunker_occupants(index, Count::Everyone)
            .map(|(seat, _)| seat)
            .collect();
        (1..=hospital.passenger_seats).find(|seat| !taken.contains(seat))
    }

    pub(crate) fn hospital_turret(&self, index: u16) -> Option<&hospital_turrets::Runtime> {
        self.bunker_world.as_ref()?.hospital_turrets.get(&index)
    }

    /// Turret `index` without its grant, if `from` is its gunner seat.
    fn released_turret(&self, index: u16, from: Option<u8>) -> Option<hospital_turrets::Runtime> {
        let mut turret = self
            .hospital_turret(index)
            .filter(|_| from == Some(0))?
            .clone();
        turret.revoke();
        Some(turret)
    }

    fn install_hospital_turret(&mut self, index: u16, turret: Option<hospital_turrets::Runtime>) {
        if let (Some(world), Some(turret)) = (&mut self.bunker_world, turret) {
            world.hospital_turrets.insert(index, turret);
        }
    }

    /// What a client that has not met the bot is told of the change.
    pub(crate) fn bunker_ownership_alone(
        &self,
        index: u16,
        ownership: replication::AlphaVehicleOwnership,
        definition: Option<hospital_turret_wire::InventoryDefinition>,
        now: Duration,
    ) -> Result<Vec<u8>, &'static str> {
        ownership.encode_bunker_update_with_definition(
            index,
            definition,
            1,
            now.as_millis() as u32,
            self.wire_profile,
        )
    }
}

impl<W: Write> Engine<W> {
    /// Free the seat of a bot whose life or place in the world ends, with its
    /// turret grant, and tell the clients who owns the hospital or the
    /// vehicle's gun now. The bot gets no exit pose here: a death carries it in
    /// its own update ([`Self::character_damage_update`]), which must be built
    /// first. It fails only for an index no bot can be seated in.
    pub(crate) fn release_bot_seat(&mut self, bot: u16, now: Duration) -> Result<(), &'static str> {
        self.rest_bot_gun(bot, now)?;
        match self.vacate_bot_seat(bot) {
            Some(SeatIdentity::Bunker {
                index: Some(index), ..
            }) => self.queue_bot_gun_release(index, now),
            Some(SeatIdentity::Ground(seat)) => self.queue_ground_gun_release(seat, now),
            _ => Ok(()),
        }
    }

    /// [`Self::release_bot_seat`] without telling anyone. Returns the seat the
    /// bot held. One it was only shown in is free with it.
    pub(crate) fn vacate_bot_seat(&mut self, bot: u16) -> Option<SeatIdentity> {
        let held = self.bot_registry.bots.get_mut(&bot)?;
        let life = held.target.runtime.map(|runtime| runtime.generation);
        let seat = held.seat.take()?.seat;
        self.show_bot_again(bot);
        let granted = |turret: &hospital_turrets::Runtime| {
            life.is_some_and(|life| turret.bot_grant(bot, life))
        };
        match seat {
            SeatIdentity::Bunker {
                index: Some(index), ..
            } => {
                if let Some(turret) = self
                    .bunker_world
                    .as_mut()
                    .and_then(|world| world.hospital_turrets.get_mut(&index))
                    .filter(|turret| granted(turret))
                {
                    turret.revoke();
                }
            }
            SeatIdentity::Ground(seat)
                if self.ground_turret(seat.vehicle_index).is_some_and(granted) =>
            {
                self.revoke_ground_gunner(seat.vehicle_index);
            }
            _ => {}
        }
        Some(seat)
    }
}

#[cfg(test)]
#[path = "bot_seats_tests.rs"]
pub(crate) mod tests;
