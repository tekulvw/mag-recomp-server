//! A bot boards, changes seat in, is shown in and leaves a ground vehicle.
//!
//! As at a hospital (`bot_seats`), a bot always moves in an update of its own,
//! and each operation checks and encodes everything first, then records it, and
//! only then changes the seat, the gun's grant and the bot, and tells the
//! clients. A bot at the wheel drives for the server, which stays the owner
//! clients are sent.
use crate::{
    bot_absent_clients::SeatChange,
    bot_crews::Crew,
    bot_gunners::GunMount,
    bot_seats::{BotExit, QUEUED_SEQUENCE, living},
    character_seats::{BotSeat, Count},
    ground_seats::PassengerSeat,
    ground_vehicles::{Creation, SERVER_OWNER, TurretUpdate},
    replication::CharacterPosition,
    seated_death::SeatIdentity,
    *,
};

/// A bot's move into a vehicle's seat, checked and encoded but not made.
pub(crate) struct GroundBoarding {
    bot: u16,
    generation: u32,
    from: Option<BotSeat>,
    to: BotSeat,
    seat: PassengerSeat,
    position: CharacterPosition,
    gun: Gun,
    joint: Vec<Vec<u8>>,
    alone: Vec<Vec<u8>>,
}

/// What a move does to the grant of the vehicle's gun.
enum Gun {
    Kept,
    Released,
    Granted(hospital_turrets::Runtime),
}

/// A bot's way out of a vehicle, checked and encoded but not taken.
pub(crate) struct GroundLeaving {
    bot: u16,
    generation: u32,
    seat: PassengerSeat,
    outcome: BotExit,
    /// The exit as recorded.
    exit: Value,
    pose: vehicle_exit::BunkerExit,
    /// The damage a removal ends the life with.
    dead: replication::CharacterDamage,
    releases_gun: bool,
    joint: Vec<Vec<u8>>,
    alone: Vec<Vec<u8>>,
}

impl GroundLeaving {
    pub(crate) fn bot(&self) -> u16 {
        self.bot
    }

    /// Where it is about to stand, if it will.
    pub(crate) fn place(&self) -> Option<CharacterPosition> {
        (self.outcome == BotExit::OnFoot).then_some(self.pose.position)
    }

    /// The `bot_seat` record of this move.
    pub(crate) fn receipt(&self, reason: &'static str, now: Duration) -> Value {
        json!({"op":"bot_seat","timestamp_ms":now.as_millis() as u64,"object_index":self.bot,
            "generation":self.generation,"vehicle_index":self.seat.vehicle_index,
            "from_seat":self.seat.seat,"to_seat":Value::Null,"reason":reason,"exit":self.exit})
    }
}

impl<W: Write> Engine<W> {
    /// Put `bot` into `seat`: from on foot anywhere, or from another seat of
    /// that vehicle. A driver may be shown in passenger seat `shown_at`, which
    /// it then holds as well. The caller decides whether it is near enough.
    pub(crate) fn seat_bot_in_vehicle(
        &mut self,
        bot: u16,
        seat: PassengerSeat,
        shown_at: Option<u8>,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let boarding = self.plan_ground_boarding(bot, seat, shown_at, now)?;
        self.take_ground_seat(boarding, reason, now, wall)
    }

    /// The checks of a bot taking a seat: the move, or why it is refused.
    pub(crate) fn plan_ground_boarding(
        &self,
        bot: u16,
        seat: PassengerSeat,
        shown_at: Option<u8>,
        now: Duration,
    ) -> Result<GroundBoarding, &'static str> {
        let held = self.bot_registry.bots.get(&bot).ok_or("bot_not_found")?;
        let generation = living(held)?;
        let index = seat.vehicle_index;
        let vehicle = self
            .current_ground_vehicle(index)
            .ok_or("bot_seat_unknown_vehicle")?;
        let from = match held.seat {
            Some(own) if own.ground().is_none_or(|own| own.vehicle_index != index) => {
                return Err("bot_seat_in_another_vehicle");
            }
            own => own,
        };
        let own = from.and_then(|from| from.ground());
        let shown_at = shown_at.filter(|shown| *shown != seat.seat);
        let to = BotSeat {
            seat: SeatIdentity::Ground(seat),
            shown_at: shown_at.map(|seat| {
                SeatIdentity::Ground(PassengerSeat {
                    vehicle_index: index,
                    seat,
                })
            }),
            since: from.filter(|_| own == Some(seat)).map_or(now, |f| f.since),
        };
        if from == Some(to) {
            return Err("bot_seat_already_held");
        }
        if from.is_none()
            // A bot on its way to a hospital's gun would keep that post.
            && (held.dev_held
                || held.crew_walk
                || held.descent.is_some()
                || held.climb.is_some()
                || dev_placement::bot::busy_with(held).is_some())
        {
            return Err("bot_seat_bot_busy");
        }
        if !self.ground_vehicle_is_operational(index) {
            return Err("bot_seat_vehicle_not_operational");
        }
        if self.unsent_ground(index) || self.v212_mount_hidden(false) {
            return Err("bot_seat_vehicle_not_sent");
        }
        if vehicle.team != held.target.squad.team() || vehicle.faction != held.target.faction {
            return Err("bot_seat_side_mismatch");
        }
        // Without one nobody could get out again.
        if vehicle.exit_policy().is_none() {
            return Err("bot_seat_vehicle_without_exit");
        }
        let role = self.ground_roles(index, seat.seat.into());
        if (role.gunner && seat.seat != 1)
            || (!role.driver && !role.gunner && !vehicle.passenger_seats.contains(&seat.seat))
        {
            return Err("bot_seat_invalid");
        }
        if shown_at.is_some_and(|shown| !role.driver || !vehicle.passenger_seats.contains(&shown)) {
            return Err("bot_seat_shown_invalid");
        }
        if self
            .ground_occupants(index, Count::Everyone)
            .any(|other| other.character != bot && [to.seat, to.shown()].contains(&other.seat))
        {
            return Err("bot_seat_occupied");
        }
        if from.is_none() && self.ground_occupancy_full(&vehicle, Count::Everyone) {
            return Err("bot_seat_vehicle_full");
        }
        let left = own
            .map(|own| self.ground_roles(index, own.seat.into()))
            .unwrap_or_default();
        let (gun, turret) = if role.gunner {
            self.check_hospital_turret_queue(
                self.active
                    .iter()
                    .chain(self.peers.values())
                    .filter(|actor| actor.initial_objects.is_some()),
                1,
                |_| 0,
            )?;
            let (next, items) = self
                .ground_turret(index)
                .ok_or("bot_seat_turret_unqualified")?
                .mount_bot(bot, generation, self.v212.is_some())?;
            (Gun::Granted(next), Some(gun_owner(index, bot, Some(items))))
        } else if left.gunner {
            (Gun::Released, Some(gun_owner(index, u16::MAX, None)))
        } else {
            (Gun::Kept, None)
        };
        let position = self.ground_seat_position(seat)?;
        position.validate()?;
        let joint = ground_seats::transition_with_turret(
            QUEUED_SEQUENCE,
            now.as_millis() as u32,
            bot,
            to.state(),
            None,
            (
                (role.driver != left.driver).then_some((index, SERVER_OWNER)),
                turret,
            ),
            self.wire_profile,
        )?;
        Ok(GroundBoarding {
            bot,
            generation,
            from,
            to,
            seat,
            position,
            gun,
            joint: vec![joint],
            alone: self.gun_owner_alone(turret, now)?,
        })
    }

    /// Record and make a move planned just before.
    pub(crate) fn take_ground_seat(
        &mut self,
        boarding: GroundBoarding,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let GroundBoarding {
            bot,
            generation,
            from,
            to,
            seat,
            position,
            gun,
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
                "generation":generation,"vehicle_index":seat.vehicle_index,
                "from_seat":from.map(|from| from.seat.number()),"to_seat":seat.seat,
                "shown_seat":to.shown().number(),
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
        held.seat = Some(to);
        self.rest_bot_gun(bot, now)?;
        match gun {
            Gun::Kept => {}
            Gun::Released => self.revoke_ground_gunner(seat.vehicle_index),
            Gun::Granted(turret) => {
                if let Some(runtime) = &mut self.ground_runtime {
                    runtime.install_turret(seat.vehicle_index, turret);
                }
            }
        }
        let change = SeatChange {
            bot,
            gun: GunMount::Ground(seat.vehicle_index),
            boards: from.is_none(),
            at: now,
        };
        self.broadcast_bot_ground_packets(change, &joint, &alone)
    }

    /// Take `bot` out of its vehicle. It leaves where a player would, but only
    /// for a clear place beside the vehicle: a bot is never put inside another
    /// body or a wall. Without one its life ends there with nobody to credit,
    /// and it comes back with its side's next wave.
    pub(crate) fn bot_leaves_vehicle(
        &mut self,
        bot: u16,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<BotExit, &'static str> {
        let leaving = self.plan_ground_leaving(bot, &[], now)?;
        self.leave_ground_seat(leaving, reason, now, wall)
    }

    /// The checks of a bot leaving its vehicle, clear of the places in
    /// `reserved`: the way out, or why there is none.
    pub(crate) fn plan_ground_leaving(
        &self,
        bot: u16,
        reserved: &[CharacterPosition],
        now: Duration,
    ) -> Result<GroundLeaving, &'static str> {
        let held = self.bot_registry.bots.get(&bot).ok_or("bot_not_found")?;
        let generation = living(held)?;
        let seat = held
            .seat
            .and_then(|held| held.ground())
            .ok_or("bot_not_in_a_vehicle_seat")?;
        let index = seat.vehicle_index;
        let role = self.ground_roles(index, seat.seat.into());
        let found = self.bot_ground_exit(held, seat, reserved);
        let mut exit = match &found {
            Ok(qualified) => qualified.audit(),
            Err(error) => json!({"error":error}),
        };
        let clear = found
            .as_ref()
            .is_ok_and(|found| matches!(found.fallback, None | Some("nearby_search")));
        let outcome = if clear {
            BotExit::OnFoot
        } else {
            BotExit::Removed
        };
        exit["outcome"] = json!(match outcome {
            BotExit::OnFoot => "on_foot",
            BotExit::Removed => "removed",
        });
        let pose = match found {
            Ok(found) => found.exit,
            Err(_) => {
                let exit = self
                    .seat_exit(bot, held.tracked_pose(), SeatIdentity::Ground(seat))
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
        let driver = role.driver.then_some((index, SERVER_OWNER));
        let turret = role.gunner.then(|| gun_owner(index, u16::MAX, None));
        let alone = self.gun_owner_alone(turret, now)?;
        let joint = match outcome {
            BotExit::OnFoot => vec![ground_seats::transition_with_turret(
                QUEUED_SEQUENCE,
                now.as_millis() as u32,
                bot,
                replication::CharacterState {
                    state: 1,
                    stance: 0,
                    user_data: [0; 3],
                },
                Some(pose),
                (driver, turret),
                self.wire_profile,
            )?],
            // A client leaves the seat only for the exit pose sent with the
            // death (docs/seated-death-dismount.md). That update has no room
            // for the gun.
            BotExit::Removed => {
                let death = replication::CharacterDamageUpdate {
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
                        bunker_ownership: None,
                        ground_owner: driver,
                    }),
                }
                .encode_with_profile(self.wire_profile)?;
                alone.iter().cloned().chain([death]).collect()
            }
        };
        Ok(GroundLeaving {
            bot,
            generation,
            seat,
            outcome,
            exit,
            pose,
            dead,
            releases_gun: role.gunner,
            joint,
            alone,
        })
    }

    fn bot_ground_exit(
        &self,
        held: &bot_registry::WorldBot,
        seat: PassengerSeat,
        reserved: &[CharacterPosition],
    ) -> Result<ground_exits::QualifiedGroundExit, &'static str> {
        let mut vehicle = self
            .current_ground_vehicle(seat.vehicle_index)
            .ok_or("unknown_ground_vehicle")?;
        // The places beside a vehicle on its side turn with it, into the ground
        // and the air. Its crew gets out where they are when it stands.
        if bot_vehicles::is_on_its_side(vehicle.rotation) {
            vehicle.rotation = bot_vehicles::upright(vehicle.rotation);
        }
        let catalog = self
            .spawn_catalog
            .as_ref()
            .ok_or("spawn_catalog_unavailable")?;
        self.current_ground_exit_with_reserved(
            &vehicle,
            held.target.object_index,
            catalog,
            held.target.squad.squad_index(),
            reserved,
        )
    }

    /// Record and take a way out planned just before.
    pub(crate) fn leave_ground_seat(
        &mut self,
        leaving: GroundLeaving,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<BotExit, &'static str> {
        self.record(leaving.receipt(reason, now), wall)?;
        self.install_ground_leaving(leaving, now)
    }

    /// [`Self::leave_ground_seat`] for a caller that records
    /// [`GroundLeaving::receipt`] itself.
    pub(crate) fn install_ground_leaving(
        &mut self,
        leaving: GroundLeaving,
        now: Duration,
    ) -> Result<BotExit, &'static str> {
        let GroundLeaving {
            bot,
            generation,
            seat,
            outcome,
            pose,
            dead,
            releases_gun,
            joint,
            alone,
            ..
        } = leaving;
        self.bot_registry
            .correct_character_position(bot, generation, pose.position, now)?;
        let held = self.bot_registry.bots.get_mut(&bot).unwrap();
        held.seat = None;
        held.stance = 0;
        held.yaw = pose.packed_yaw;
        self.rest_bot_gun(bot, now)?;
        if releases_gun {
            self.revoke_ground_gunner(seat.vehicle_index);
        }
        if outcome == BotExit::Removed {
            self.commit_bot_damage(bot, generation, dead, now)?;
        }
        let change = SeatChange {
            bot,
            gun: GunMount::Ground(seat.vehicle_index),
            boards: false,
            at: now,
        };
        self.broadcast_bot_ground_packets(change, &joint, &alone)?;
        Ok(outcome)
    }

    /// The living bot at the wheel of `vehicle`, wherever it is shown.
    pub(crate) fn bot_driver(&self, vehicle: u16) -> Option<Crew> {
        let wheel = self.ground_driver_seat(vehicle)?.seat;
        let (bot, _) = self
            .bots_aboard(vehicle)
            .find(|(bot, seat)| seat.seat == wheel && self.bot_registry.bots[bot].health > 0)?;
        let runtime = self.bot_registry.bots[&bot].target.runtime?;
        Some(Crew {
            bot,
            generation: runtime.generation,
        })
    }

    /// The bots in `vehicle` with the seats they hold.
    pub(crate) fn bots_aboard(
        &self,
        vehicle: u16,
    ) -> impl Iterator<Item = (u16, PassengerSeat)> + '_ {
        self.bot_registry.bots.iter().filter_map(move |(&id, bot)| {
            let seat = bot.seat?.ground()?;
            (seat.vehicle_index == vehicle).then_some((id, seat))
        })
    }

    /// The lowest passenger seat of `vehicle` nobody is in or shown in. Whether
    /// the vehicle has room for one more is not asked: a bot that changes seat
    /// needs none. A life that starts aboard is given the highest one.
    pub(crate) fn free_ground_passenger_seat(&self, vehicle: u16) -> Option<u8> {
        let catalog = self.ground_vehicles.as_ref()?;
        let taken: Vec<_> = self
            .ground_occupants(vehicle, Count::Everyone)
            .map(|holder| holder.seat.number())
            .collect();
        let seats = &catalog.vehicle(vehicle)?.passenger_seats;
        seats
            .iter()
            .copied()
            .filter(|seat| !taken.contains(seat))
            .min()
    }

    /// Whose the gun of vehicle `index` is now. Nothing if it has none.
    pub(crate) fn ground_gun_owner_now(
        &self,
        index: u16,
        now: Duration,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        let gun = self.ground_turret_snapshot(index).map(|gun| {
            if gun.fields.primary.is_some() && self.v212.is_some() {
                return gun;
            }
            let owner = gun.turret_owner.unwrap_or(u16::MAX);
            gun_owner(index, owner, gun.definition.filter(|_| owner != u16::MAX))
        });
        self.gun_owner_alone(gun, now)
    }

    /// What a client that has not met the bot is told of the change.
    fn gun_owner_alone(
        &self,
        turret: Option<TurretUpdate>,
        now: Duration,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        TurretUpdate::encode_rows(
            1,
            now.as_millis() as u32,
            turret.as_slice(),
            self.wire_profile,
        )
    }

    /// Put everyone aboard `vehicle` where it is now, at rest: the bots, and
    /// the players whose place the server keeps. A player's client reports its
    /// own once it has moved in its seat, but nobody aboard falls.
    pub(crate) fn carry_occupants(
        &mut self,
        vehicle: u16,
        now: Duration,
    ) -> Result<(), &'static str> {
        let runtime = self
            .ground_runtime
            .as_ref()
            .ok_or("ground_vehicle_runtime_required")?;
        let bots = self.bot_places(vehicle, runtime);
        let mut players = Vec::new();
        for actor in self.active.iter().chain(self.peers.values()) {
            let Some(seat) = actor
                .ground_seat
                .filter(|seat| seat.vehicle_index == vehicle)
            else {
                continue;
            };
            let position = self.ground_seat_position(seat)?;
            let mut fall = actor.fall_tracker.clone();
            if let CharacterLife::Alive { generation, .. } = actor.life {
                fall.reset(
                    generation,
                    actor.tracking.accepted_position_sequence,
                    position.y,
                )?;
            }
            players.push((actor.reservation.player, position, fall));
        }
        self.place_carried(bots);
        for (player, position, fall) in players {
            let Some(actor) = self
                .active
                .iter_mut()
                .chain(self.peers.values_mut())
                .find(|actor| actor.reservation.player == player)
            else {
                continue;
            };
            actor.fall_tracker = fall;
            if let Some(origin) = actor.tracking.sample.map(|s| s.origin).filter(|origin| {
                matches!(
                    origin,
                    player_tracking::PositionOrigin::ServerMount
                        | player_tracking::PositionOrigin::ServerSpawn
                )
            }) {
                actor
                    .tracking
                    .server_position(position, origin, now.as_millis() as u64);
            }
        }
        Ok(())
    }

    /// Where the bots aboard `vehicle` are with it where `runtime` has it.
    pub(crate) fn bot_places(
        &self,
        vehicle: u16,
        runtime: &acquisition_ground_runtime::Runtime,
    ) -> Vec<(u16, CharacterPosition)> {
        self.bots_aboard(vehicle)
            .filter_map(|(bot, seat)| {
                let position = self.ground_seat_position_in(seat, runtime).ok()?;
                position.validate().ok()?;
                Some((bot, position))
            })
            .collect()
    }

    /// Move the bots found by [`Self::bot_places`].
    pub(crate) fn place_carried(&mut self, bots: Vec<(u16, CharacterPosition)>) {
        for (bot, position) in bots {
            self.bot_registry.carry_seated(bot, position);
        }
    }

    /// Take the bots aboard `vehicle` along with a player who drives it.
    pub(crate) fn carry_bots(&mut self, vehicle: u16) {
        if let Some(runtime) = &self.ground_runtime {
            let bots = self.bot_places(vehicle, runtime);
            self.place_carried(bots);
        }
    }

    /// The seats and places out of `vehicle` of every bot aboard, each clear of
    /// the others and of `reserved`, for a vehicle that lets everyone out.
    /// A bot without one is removed: it never keeps the vehicle waiting.
    pub(crate) fn plan_bots_out(
        &self,
        vehicle: &Creation,
        mut reserved: Vec<CharacterPosition>,
        now: Duration,
    ) -> Result<Vec<GroundLeaving>, &'static str> {
        let mut aboard: Vec<_> = self
            .bots_aboard(vehicle.index)
            .filter(|(bot, _)| living(&self.bot_registry.bots[bot]).is_ok())
            .collect();
        aboard.sort_by_key(|(_, seat)| seat.seat);
        let mut out = Vec::with_capacity(aboard.len());
        for (bot, _) in aboard {
            let leaving = self.plan_ground_leaving(bot, &reserved, now)?;
            reserved.extend(leaving.place());
            out.push(leaving);
        }
        Ok(out)
    }
}

/// The gun of vehicle `index` given to `owner`, or to nobody.
fn gun_owner(
    index: u16,
    owner: u16,
    definition: Option<hospital_turret_wire::InventoryDefinition>,
) -> TurretUpdate {
    TurretUpdate {
        index,
        driver_owner: None,
        turret_owner: Some(owner),
        definition,
        fields: Default::default(),
    }
}

#[cfg(test)]
#[path = "bot_ground_seats_tests.rs"]
pub(crate) mod tests;
