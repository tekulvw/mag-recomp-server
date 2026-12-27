//! One bot of a squad with players stays by the squad's APC for them.
//!
//! The squad's bots start on foot far ahead, and one that is called back for a
//! player who waits aboard may never arrive (see `calls`). So when they first
//! come in, one starts beside the APC instead (see `starts`). It leaves the APC
//! to the players for the whole of their time with it ([`apcs`]), and shoots at
//! whom it sees like any bot. Then it is the first the APC's crew takes: for a
//! player who has waited long enough, or because the ride is worth it.
//!
//! It goes to fight like the others as soon as a player has driven off or the
//! APC is lost, when nobody is aboard and no crew is wanted, and
//! [`WITHOUT_A_RIDE`] after the players' time in any case. Nobody takes the
//! place of one that dies: from then on a driver is called as ever.
use super::{crews::*, *};
use crate::{bot_crews::free_for_crew, bot_registry::WorldBot};

/// How long it still waits for a ride once the players' time is over.
const WITHOUT_A_RIDE: Duration = Duration::from_secs(20);

pub(super) struct Standby {
    bot: Crew,
    apc: Key,
    /// Where the APC was to go then, for the records.
    goal: Goal,
    since: Duration,
}

impl Standby {
    fn receipt(&self, event: &'static str, now: Duration) -> Value {
        let mut row = VehicleCrew::new(self.apc, self.goal, now).receipt(event, now);
        row["object_index"] = json!(self.bot.bot);
        row["object_generation"] = json!(self.bot.generation);
        row
    }
}

impl<W: Write> Engine<W> {
    /// `bot` waits beside this APC from now on, at the place where it starts.
    pub(super) fn stand_by(
        &mut self,
        (apc, goal): (Key, Goal),
        bot: Crew,
        place: CharacterPosition,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let standby = Standby {
            bot,
            apc,
            goal,
            since: now,
        };
        let mut row = standby.receipt("stays", now);
        row["position"] = json!(place);
        self.record(row, wall)?;
        self.bot_vehicles.standbys.insert(apc.index, standby);
        Ok(())
    }

    /// Whether this bot waits beside some APC.
    pub(super) fn stands_by(&self, bot: u16) -> bool {
        let mut all = self.bot_vehicles.standbys.values();
        all.any(|standby| standby.bot.bot == bot)
    }

    /// The life of a bot that this vehicle's crew may have: one that is free, or
    /// the one that waits beside it.
    pub(super) fn free_for_ride(&self, vehicle: u16, bot: u16, held: &WorldBot) -> Option<u32> {
        let standby = self.bot_vehicles.standbys.get(&vehicle);
        match standby.filter(|standby| standby.bot.bot == bot) {
            Some(standby) => {
                let waits = self.walk_over(standby.bot).is_none();
                waits.then_some(standby.bot.generation)
            }
            None => free_for_crew(held),
        }
    }

    /// `bot` is in a crew now, if it stood by.
    pub(super) fn end_standby(&mut self, bot: u16) {
        let all = &mut self.bot_vehicles.standbys;
        all.retain(|_, standby| standby.bot.bot != bot);
    }

    /// Let those go for whom there is nothing to wait for any more. The players'
    /// time with their APCs is up to date.
    pub(super) fn check_standbys(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        let over = |standby: &Standby| {
            let index = standby.apc.index;
            let drives = self.player_has_wheel(index);
            let time = self.players_time(index);
            let until = time.unwrap_or(standby.since + apcs::HEAD_START);
            if let Some(reason) = self.walk_over(standby.bot) {
                Some(reason)
            } else if self.current(standby.apc).is_none() {
                Some("vehicle_gone")
            } else if !self.stands_at_its_start(index) || drives && now >= until {
                Some("player_drives")
            } else {
                (now >= until + WITHOUT_A_RIDE).then_some("no_ride")
            }
        };
        let all = self.bot_vehicles.standbys.iter();
        let over: Vec<_> = all
            .filter_map(|(&vehicle, standby)| Some((vehicle, over(standby)?)))
            .collect();
        for (vehicle, reason) in over {
            self.release_standby(vehicle, reason, now, wall)?;
            if reason == "died" {
                self.wait_with_next_call(vehicle, now);
            }
        }
        Ok(())
    }

    /// Whether somebody stands by this APC and a player of the squad is aboard.
    pub(super) fn waits_for_a_rider(&self, vehicle: u16, squad: u16) -> bool {
        self.bot_vehicles.standbys.contains_key(&vehicle) && self.squad_rides(vehicle, squad)
    }

    /// The APC is to have no crew now, though its players' time is over. Whoever
    /// stands by goes, unless a player is aboard who may still get a ride.
    pub(super) fn standby_not_needed(
        &mut self,
        vehicle: u16,
        squad: u16,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if self.waits_for_a_rider(vehicle, squad) {
            return Ok(());
        }
        self.release_standby(vehicle, "not_needed", now, wall)
    }

    /// The match is over.
    pub(super) fn release_standbys(
        &mut self,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let all: Vec<_> = self.bot_vehicles.standbys.keys().copied().collect();
        for vehicle in all {
            self.release_standby(vehicle, reason, now, wall)?;
        }
        Ok(())
    }

    fn release_standby(
        &mut self,
        vehicle: u16,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(standby) = self.bot_vehicles.standbys.get(&vehicle) else {
            return Ok(());
        };
        let bot = standby.bot;
        let mut row = standby.receipt("released", now);
        row["reason"] = json!(reason);
        self.record(row, wall)?;
        self.bot_vehicles.standbys.remove(&vehicle);
        self.release_walker(bot, now);
        Ok(())
    }
}
