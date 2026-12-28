//! How long the client of a player aboard a ground vehicle takes to follow each
//! position the server sends of it.
//!
//! The 2.12 GroundVehicle's field 2 (`update_rate`, u16, ms) is that interval.
//! At its default of 0 the client uses 50 ms, and the vehicle rolls on for about
//! 0.17 s after its last position (calculated); at 150 ms for about 0.28 s. The
//! client of a player who takes the wheel of a rolling vehicle gets no position
//! in the last 100 ms before (`bot_vehicles_wheel_pause.rs`), and the vehicle
//! must still be moving on its screen when they are over. So the client of a
//! player in a seat gets a longer interval for that vehicle right after the
//! update that seats it, and 0 again after the one that ends it. The interval
//! alone does not decide whether the new driver starts from a standstill: in the
//! lab that happened with either.
//!
//! The lab's data also support that a client takes the interval for a vehicle it
//! already has (about 90 % sure, not certain).
//!
//! Nobody else is told. A longer interval shows the vehicle further behind, and
//! the server judges rockets, and whom a bot's vehicle runs over, by where the
//! vehicle really is.
//!
//! A [`Follower`] reads what its own client is sent, not what the engine holds:
//! a seat change can wait behind other updates, and a vehicle must be there
//! before it can be told anything. Each change goes out as an update with a
//! sequence number of its own ([`super::live::SequenceMap`]), so a client that
//! misses it asks for it as for any other.
use std::collections::{BTreeMap, VecDeque};

use super::live_objects::News;

/// A ground vehicle's index and the interval it gets.
pub type Change = (u16, u16);

/// The updates whose changes are kept for a repeat: as many as
/// [`super::live::SequenceMap`] keeps numbers of.
const CHANGES_KEPT: usize = 1024;

/// One 1793 client's ground vehicles and whose seat its player holds.
#[derive(Clone, Debug, Default)]
pub struct Follower {
    /// The vehicle its player sits in.
    aboard: Option<u16>,
    /// The vehicles it holds, with the interval each has.
    vehicles: BTreeMap<u16, u16>,
    /// The latest engine update it saw; one up to here is sent again.
    latest: u32,
    /// The changes sent with an engine update, by its sequence.
    sent: VecDeque<(u32, Vec<Change>)>,
}
impl Follower {
    /// The changes to send behind engine update `sequence`, which tells the
    /// client of `player` this `news`; an update sent again has the changes it
    /// had the first time. They stay owed, and come up again behind later
    /// updates, until [`Self::sent`].
    pub(crate) fn changes(
        &mut self,
        sequence: u32,
        player: u16,
        news: &[News],
        interval: u16,
    ) -> Vec<Change> {
        if sequence <= self.latest {
            let sent = self.sent.iter().find(|(at, _)| *at == sequence);
            return sent.map_or_else(Vec::new, |(_, changes)| changes.clone());
        }
        self.latest = sequence;
        for news in news {
            match *news {
                News::Seated(seat) if seat.character == player => {
                    self.aboard = seat.ground_vehicle();
                }
                News::NotSeated(character) if character == player => self.aboard = None,
                // The client builds it anew, with the default.
                News::GroundCreated(vehicle) => {
                    self.vehicles.insert(vehicle, 0);
                }
                News::Seated(_) | News::NotSeated(_) => {}
            }
        }
        let aboard = self.aboard;
        let wanted = |vehicle| if aboard == Some(vehicle) { interval } else { 0 };
        self.vehicles
            .iter()
            .filter(|(vehicle, has)| **has != wanted(**vehicle))
            .map(|(vehicle, _)| (*vehicle, wanted(*vehicle)))
            .collect()
    }
    /// The changes [`Self::changes`] gave for `sequence` go out. For an update
    /// sent again that says nothing new.
    pub(crate) fn sent(&mut self, sequence: u32, changes: Vec<Change>) {
        let known = self.sent.back().is_some_and(|(at, _)| *at == sequence);
        if sequence < self.latest || known {
            return;
        }
        self.vehicles.extend(changes.iter().copied());
        self.sent.push_back((sequence, changes));
        if self.sent.len() > CHANGES_KEPT {
            self.sent.pop_front();
        }
    }
}
