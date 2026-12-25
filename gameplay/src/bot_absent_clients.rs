//! What a client that takes no bot updates now is still told of bots.
//!
//! A client on its deploy screen, or back from it but not yet shown a bot anew
//! ([`Engine::tick_bots`]), gets none of that bot's updates. The players' wait
//! for it in its queue, so a bot's changes of seat must wait there among them:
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

    /// Whether `packets` now wait for this client. If too much does, `gun`'s
    /// owner is told when it is back.
    fn queue_absent(&mut self, gun: Gun, packets: &[Vec<u8>]) -> bool {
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
    /// the gun's owner, to one on its deploy screen that has not.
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
                    .snapshot(at, self.wire_profile)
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
        let met = self.have_met(gun);
        let registry = &self.bot_registry;
        for (recipient, met) in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .zip(met)
            .filter(|(a, _)| a.initial_objects.is_some())
        {
            let admitted = gate.admits(recipient);
            if admitted && registry.shown_to(&recipient.reservation.id, bot) {
                continue;
            }
            if recipient.created_bots.contains(&bot) {
                if !recipient.queue_absent(gun, joint) {
                    // Once for each bot at most: the client has it no longer.
                    recipient.created_bots.remove(&bot);
                    recipient.queue_uncounted(std::slice::from_ref(&gone));
                }
            } else if !admitted && met {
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

    /// Which clients, the peers before the active one, have created what `gun`
    /// is on.
    fn have_met(&self, gun: Gun) -> Vec<bool> {
        self.peers
            .values()
            .chain(self.active.iter())
            .map(|client| match gun {
                Gun::Hospital(_) => client.emplacement_creation.is_some(),
                Gun::Vehicle(index) => self.knows_ground_vehicle(client, index),
            })
            .collect()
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
        let all = vec![true; self.peers.len() + 1];
        self.tell_gun_owner(Gun::Hospital(index), &all, &[packet]);
        Ok(())
    }

    /// Queue `packets`, whose `gun` is now, for each client that `told` says,
    /// the peers before the active one.
    fn tell_gun_owner(&mut self, gun: Gun, told: &[bool], packets: &[Vec<u8>]) {
        let gate = self.shared_drain_gate();
        for (recipient, _) in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .zip(told)
            .filter(|(a, told)| **told && a.initial_objects.is_some())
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

    /// Tell every client that has vehicle `seat` is in that its gun is free, if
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
        let gun = Gun::Vehicle(index);
        self.tell_gun_owner(gun, &self.have_met(gun), &packets);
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
            let packets = guns
                .into_iter()
                .map(|gun| match gun {
                    Gun::Hospital(index) => Ok(vec![self.hospital_owner_now(index, now)?]),
                    Gun::Vehicle(index) => self.ground_gun_owner_now(index, now),
                })
                .collect::<Result<Vec<_>, _>>()?
                .concat();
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
