//! Who sits where: one record for players and bots.
//!
//! A player's seat stays in its `Active` mirrors and a bot's in
//! `WorldBot::seat`. Every check that asks whether a seat is taken goes through
//! [`Engine::seat_holders`], so it sees both. The v1.0 single bunker
//! (`alpha_*`) and helicopters keep their own checks: bots never sit there.
use crate::{seated_death::SeatIdentity, *};

/// The seat a bot holds, and since when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BotSeat {
    pub(crate) seat: SeatIdentity,
    /// Where clients see it, if not there. Only a driver has one: a passenger
    /// seat of its vehicle, so that the wheel looks free to a player.
    pub(crate) shown_at: Option<SeatIdentity>,
    pub(crate) since: Duration,
}

impl BotSeat {
    /// Held and shown in the same seat.
    pub(crate) fn at(seat: SeatIdentity, since: Duration) -> Self {
        Self {
            seat,
            shown_at: None,
            since,
        }
    }

    /// The seat clients are shown.
    pub(crate) fn shown(&self) -> SeatIdentity {
        self.shown_at.unwrap_or(self.seat)
    }

    /// The seat it holds, if that is one of a ground vehicle.
    pub(crate) fn ground(&self) -> Option<ground_seats::PassengerSeat> {
        match self.seat {
            SeatIdentity::Ground(seat) => Some(seat),
            _ => None,
        }
    }

    /// The seated Character state clients are sent: state 14 with the
    /// vehicle's family and index, and the seat.
    pub(crate) fn state(&self) -> replication::CharacterState {
        match self.shown() {
            SeatIdentity::Bunker { index, seat } => replication::CharacterState {
                state: 14,
                stance: 0,
                user_data: [13, index.unwrap_or(0) as u8, seat],
            },
            SeatIdentity::Ground(seat) => seat.character_state(),
            SeatIdentity::Helo(seat) => seat.character_state(),
        }
    }
}

/// A character in a seat, player or bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SeatHolder {
    pub(crate) character: u16,
    pub(crate) seat: SeatIdentity,
    pub(crate) squad: u16,
    pub(crate) world: u32,
    pub(crate) bot: bool,
    /// A seat kept by a driver clients see elsewhere. It is taken, but its
    /// holder has a row of its own already: do not count it again.
    pub(crate) unseen: bool,
}

/// Whose seats a check counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Count {
    Everyone,
    PlayersOnly,
}

impl bot_registry::WorldBot {
    pub(crate) fn seated(&self) -> bool {
        self.seat.is_some()
    }

    /// Its position and facing, for [`Engine::seat_exit`].
    pub(crate) fn tracked_pose(&self) -> Option<(replication::CharacterPosition, u16)> {
        let position = correction_ack::quantized(self.target.position).ok()?;
        Some((position, self.yaw & 1023))
    }

    /// Whether something other than its own work holds this bot's body: a
    /// seat, or the test-only dev placement file.
    pub(crate) fn held_still(&self) -> bool {
        self.dev_held || self.seated()
    }

    /// Whether it is in a seat, or on its way to a gun (`bot_crews`).
    pub(crate) fn in_a_crew(&self) -> bool {
        self.seated() || self.crew_walk
    }

    /// Whether nothing else may move this bot or give it work: it is held
    /// still, or on its way to a gun or a vehicle.
    pub(crate) fn on_crew_duty(&self) -> bool {
        self.held_still() || self.crew_walk
    }
}

impl<W: Write> Engine<W> {
    /// Every occupied seat: the players', then the bots'. A driver shown in
    /// another seat has two rows, so that neither is given to anyone else: the
    /// shown seat, then the held one as `unseen`.
    pub(crate) fn seat_holders(&self) -> impl Iterator<Item = SeatHolder> + '_ {
        let world = self.bot_world();
        self.peers
            .values()
            .chain(self.active.iter())
            .filter_map(|actor| {
                Some(SeatHolder {
                    character: actor.reservation.player,
                    seat: actor.seat_identity()?,
                    squad: actor.squad_catalog.squad_index(),
                    world: actor.reservation.world,
                    bot: false,
                    unseen: false,
                })
            })
            .chain(self.bot_registry.bots.iter().flat_map(move |(id, bot)| {
                let shown = bot.seat.map(|held| SeatHolder {
                    character: *id,
                    seat: held.shown(),
                    squad: bot.target.squad.squad_index(),
                    world,
                    bot: true,
                    unseen: false,
                });
                let held = shown.and_then(|shown| {
                    let seat = bot.seat?.seat;
                    (seat != shown.seat).then_some(SeatHolder {
                        seat,
                        unseen: true,
                        ..shown
                    })
                });
                shown.into_iter().chain(held)
            }))
    }

    /// The seats taken in hospital `index`, as (seat, character).
    pub(crate) fn bunker_occupants(
        &self,
        index: u16,
        count: Count,
    ) -> impl Iterator<Item = (u8, u16)> + '_ {
        self.seat_holders()
            .filter(move |holder| count == Count::Everyone || !holder.bot)
            .filter_map(move |holder| match holder.seat {
                SeatIdentity::Bunker {
                    index: Some(own),
                    seat,
                } if own == index => Some((seat, holder.character)),
                _ => None,
            })
    }

    /// Every seat taken in ground vehicle `vehicle`. Skip the `unseen` rows to
    /// count characters.
    pub(crate) fn ground_occupants(
        &self,
        vehicle: u16,
        count: Count,
    ) -> impl Iterator<Item = SeatHolder> + '_ {
        self.seat_holders().filter(move |holder| {
            (count == Count::Everyone || !holder.bot)
                && matches!(holder.seat, SeatIdentity::Ground(seat) if seat.vehicle_index == vehicle)
        })
    }

    /// The world bots are in: the one its subscribers share, as
    /// `accepts_subscription_world` requires. With no subscriber there is no
    /// player's world to compare it with, and it is 0.
    fn bot_world(&self) -> u32 {
        self.peers
            .values()
            .chain(self.active.iter())
            .map(|actor| actor.reservation.world)
            .chain(
                self.results_cohorts
                    .values()
                    .map(|cohort| cohort.terminal.world_id),
            )
            .next()
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "character_seats_tests.rs"]
pub(crate) mod tests;
