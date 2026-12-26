//! What a client that takes no bot updates now is still told of bots.
//!
//! A client on its deploy screen, still being sent the hospitals and vehicles,
//! or back but not yet shown a bot anew ([`Engine::tick_bots`]), gets none of
//! that bot's updates. The players' wait for it in its queue, so a bot's
//! changes of seat must wait there among them:
//! told only at the end that a bot has left, the client would first be told of
//! a player in the seat it still shows the bot in.
//!
//! These updates do not count toward the bound that disconnects a client. Only
//! so many wait: after [`WAITING`] of them the client is told that a bot that
//! moves has gone, once, and is shown it anew when it is back.
use crate::*;

/// How many of these updates may wait for one client.
const WAITING: usize = 256;
/// The sequence of an update of what a client already has. Its queue numbers
/// it again when it drains.
const DELTA: u32 = 2;

/// A gun whose owner a client was not told, once too much waits for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Gun {
    Hospital(u16),
    Vehicle(u16),
}

impl Gun {
    /// The gun of what `seat` is in.
    fn beside(seat: seated_death::SeatIdentity) -> Option<Self> {
        match seat {
            seated_death::SeatIdentity::Bunker { index, .. } => index.map(Self::Hospital),
            seated_death::SeatIdentity::Ground(seat) => Some(Self::Vehicle(seat.vehicle_index)),
            seated_death::SeatIdentity::Helo(_) => None,
        }
    }
}

/// A bot's change of seat, or its death in one, at `at`.
#[derive(Clone, Copy)]
pub(crate) struct SeatChange {
    pub(crate) bot: u16,
    /// The gun whose owner the update also tells.
    pub(crate) gun: Gun,
    /// Whether the bot was on foot before.
    pub(crate) boards: bool,
    pub(crate) at: Duration,
}

impl Active {
    /// Queue what never counts toward the bound that disconnects a client.
    pub(crate) fn queue_uncounted(&mut self, packets: &[Vec<u8>]) {
        if self.replication_backlogged {
            return;
        }
        for packet in packets {
            self.absent_frames.push_back(
                self.shared_frames_drained
                    .saturating_add(self.pending_shared.len() as u64),
            );
            self.pending_shared.push_back(packet.clone());
        }
    }

    /// The client has bot `index` no longer. Returns whether it had.
    pub(crate) fn forget_bot(&mut self, index: u16) -> bool {
        // Not even a copy for one it never had.
        self.created_bots.contains(&index)
            && std::sync::Arc::make_mut(&mut self.created_bots).remove(&index)
    }

    /// Whether `packets` now wait for this client. If too much does, `gun`'s
    /// owner is told when it is back.
    pub(crate) fn queue_absent(&mut self, gun: Gun, packets: &[Vec<u8>]) -> bool {
        let fits = self.absent_frames.len() + packets.len() <= WAITING;
        if fits {
            self.queue_uncounted(packets);
        } else {
            self.missed_guns.insert(gun);
        }
        fits
    }
}

impl<W: Write> Engine<W> {
    /// Tell `change` to the clients [`Self::broadcast_bot_state_packet`] does
    /// not reach: `joint` to one that has the bot, and `alone`, which names only
    /// the gun's owner, to one that is away and has not.
    ///
    /// One that is still being sent the hospitals or vehicles is away too. Its
    /// queue waits until it has created them, with players' changes in it, and
    /// is read after the owner the creation names.
    pub(crate) fn tell_absent_clients(
        &mut self,
        change: SeatChange,
        joint: &[Vec<u8>],
        alone: &[Vec<u8>],
    ) -> Result<(), &'static str> {
        let SeatChange { bot, gun, at, .. } = change;
        // The client may have missed that the bot died on foot and is back, so
        // one that boards is shown whole.
        let whole = change
            .boards
            .then(|| {
                self.bot_registry
                    .bots
                    .get(&bot)?
                    .snapshot(at, self.wire_profile, self.marks_final_deaths())
                    .ok()
            })
            .flatten()
            .map(|whole| [&[whole], alone].concat());
        let joint = whole.as_deref().unwrap_or(joint);
        let gone = replication::multiplayer::CharacterRemoval {
            sequence: 1,
            timestamp_ms: at.as_millis() as u32,
            player: bot,
        }
        .encode_with_profile(self.wire_profile)?;
        let gate = self.shared_drain_gate();
        let registry = &self.bot_registry;
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.initial_objects.is_some())
        {
            let admitted = gate.admits(recipient);
            if admitted && registry.shown_to(&recipient.reservation.id, bot) {
                continue;
            }
            if recipient.created_bots.contains(&bot) {
                if !recipient.queue_absent(gun, joint) {
                    // Once for each bot at most: the client has it no longer.
                    recipient.forget_bot(bot);
                    recipient.queue_uncounted(std::slice::from_ref(&gone));
                }
            } else if !admitted {
                recipient.queue_absent(gun, alone);
            }
        }
        Ok(())
    }

    /// Bot `bot` has just died of `damage`, and still holds its seat, if any.
    /// The clients that take its updates now are told by the caller.
    pub(crate) fn tell_absent_clients_of_a_seated_death(
        &mut self,
        bot: u16,
        damage: replication::CharacterDamage,
        now: Duration,
    ) -> Result<(), &'static str> {
        let seat = self.bot_registry.bots.get(&bot).and_then(|bot| bot.seat);
        let Some(gun) = seat.and_then(|held| Gun::beside(held.seat)) else {
            return Ok(());
        };
        let death = self
            .character_damage_update(DELTA, now.as_millis() as u32, bot, damage, true)
            .encode_with_profile(self.wire_profile)?;
        let change = SeatChange {
            bot,
            gun,
            boards: false,
            at: now,
        };
        // Whose gun it is then follows for everyone (`Self::release_bot_seat`).
        self.tell_absent_clients(change, &[death], &[])
    }

    /// A bot's life or place in the world has ended at hospital `index`: tell
    /// everyone whose the hospital and its gun are now.
    pub(crate) fn queue_bot_gun_release(
        &mut self,
        index: u16,
        now: Duration,
    ) -> Result<(), &'static str> {
        let ownership = self.bunker_ownership_after(index, u16::MAX, None);
        let packet = self.bunker_ownership_alone(index, ownership, None, now)?;
        self.tell_gun_owner(Gun::Hospital(index), &[packet]);
        Ok(())
    }

    /// Queue `packets`, whose `gun` is now, for every client.
    fn tell_gun_owner(&mut self, gun: Gun, packets: &[Vec<u8>]) {
        let gate = self.shared_drain_gate();
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.initial_objects.is_some())
        {
            if gate.admits(recipient) {
                for packet in packets {
                    recipient.queue_shared(packet.clone());
                }
            } else {
                recipient.queue_absent(gun, packets);
            }
        }
    }

    /// Tell every client that the gun of the vehicle `seat` is in is free, if
    /// that is the gun's seat.
    pub(crate) fn queue_ground_gun_release(
        &mut self,
        seat: ground_seats::PassengerSeat,
        now: Duration,
    ) -> Result<(), &'static str> {
        let index = seat.vehicle_index;
        if !self.ground_roles(index, seat.seat.into()).gunner {
            return Ok(());
        }
        let packets = self.ground_turret_revocation_packet(index, now)?;
        self.tell_gun_owner(Gun::Vehicle(index), &packets);
        Ok(())
    }

    /// Tell each of `recipients` that is back whose the guns are that it was
    /// not told of.
    pub(crate) fn tell_missed_guns(
        &mut self,
        recipients: &[String],
        now: Duration,
    ) -> Result<(), &'static str> {
        for id in recipients {
            let own = |a: &&mut Active| a.reservation.id == *id;
            let Some(recipient) = self
                .active
                .iter_mut()
                .chain(self.peers.get_mut(id))
                .find(own)
            else {
                continue;
            };
            let guns = std::mem::take(&mut recipient.missed_guns);
            if guns.is_empty() {
                continue;
            }
            let mut packets = Vec::new();
            for gun in guns {
                match gun {
                    Gun::Hospital(index) => {
                        let held = self
                            .hospital_turret(index)
                            .is_some_and(|turret| turret.has_grant());
                        if !held {
                            // It may have missed that its last gunner, a bot, left it full.
                            packets.extend(self.gun_at_rest(index, now)?);
                        }
                        packets.push(self.hospital_owner_now(index, now)?);
                    }
                    Gun::Vehicle(index) => packets.extend(self.ground_gun_owner_now(index, now)?),
                }
            }
            if let Some(recipient) = self
                .active
                .iter_mut()
                .chain(self.peers.get_mut(id))
                .find(own)
            {
                recipient.queue_uncounted(&packets);
            }
        }
        Ok(())
    }

    /// Queue for the active client whose hospital `index` and its gun are now.
    pub(crate) fn tell_active_whose_gun(
        &mut self,
        index: u16,
        now: Duration,
    ) -> Result<(), &'static str> {
        let packet = self.hospital_owner_now(index, now)?;
        if let Some(active) = &mut self.active {
            active.queue_absent(Gun::Hospital(index), &[packet]);
        }
        Ok(())
    }

    /// Who owns hospital `index` and its gun now.
    fn hospital_owner_now(&self, index: u16, now: Duration) -> Result<Vec<u8>, &'static str> {
        let ownership = self.bunker_ownership_after(index, u16::MAX, None);
        let granted = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital_turrets.get(&index))
            .filter(|_| ownership.turret_owner != u16::MAX)
            .map(|turret| turret.definition(true));
        self.bunker_ownership_alone(index, ownership, granted, now)
    }
}

#[cfg(test)]
#[path = "bot_absent_clients_tests.rs"]
pub(crate) mod tests;
