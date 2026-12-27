//! A player who waits in their squad's APC gets a bot to drive it.
//!
//! The squad's bots fetch their APC only if the ride is worth the walk (see
//! `rides`). Bots that start nearer to the fight never do, and a player who sits
//! at the gun would wait there for good. So once a player of the squad has been
//! aboard for [`WAITS_FOR`], off the wheel and without a break, the nearest free
//! bot comes, however little the ride is worth to it. The others go by the rule
//! as ever. The squad's time to itself comes first, and there has to be a road
//! the APC would take anyway.
//!
//! Until it has set off, the crew is there for that player. It is over when they
//! take the wheel before the bot is aboard, and when the bot doesn't make it. Then
//! nobody is called for [`CALLS_AGAIN_AFTER`]. If they get out, it is a crew like
//! any other from then on.
//!
//! The driver may get in while the player at the gun fights, but doesn't take
//! them out of it: it waits until [`FIGHTS_FOR`] after their last shot, and while
//! a gunner of the bots would have somebody to shoot at.
use super::{crews::*, *};
use crate::{bot_crews::free_for_crew, bot_gunners::Lookout, character_seats::Count};

const WAITS_FOR: Duration = Duration::from_secs(10);
const CALLS_AGAIN_AFTER: Duration = Duration::from_secs(20);
const FIGHTS_FOR: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Calls {
    /// Since when each player has waited, by vehicle.
    waiting: BTreeMap<(u16, u16), (Key, Duration)>,
    /// When a bot may be called to each vehicle again.
    again_at: BTreeMap<u16, Duration>,
    /// When a player last fired the gun of each vehicle.
    fired_at: BTreeMap<u16, Duration>,
}

/// What only a crew has that a player's waiting has called.
#[derive(Default)]
pub(super) struct Call {
    /// Its bot has been chosen. There is no second one.
    pub(super) sent: bool,
    /// What a bot at the gun would see.
    lookout: Option<Lookout>,
    /// The player at the gun fights.
    fights: bool,
}

impl VehicleCrew {
    fn call(&self) -> Option<&Call> {
        self.squad.as_ref()?.call.as_ref()
    }

    /// The call, until the APC has set off.
    fn call_to_start(&mut self) -> Option<&mut Call> {
        let squad = self.squad.as_mut().filter(|squad| !squad.off)?;
        squad.call.as_mut()
    }

    /// Whether the bot that is to drive the player is still to be chosen.
    pub(super) fn wants_a_driver(&self) -> bool {
        self.call().is_some_and(|call| !call.sent)
    }

    pub(super) fn note_sent(&mut self) {
        if let Some(call) = self.call_to_start() {
            call.sent = true;
        }
    }

    /// Whether the driver leaves the APC where it is for the player's fight.
    pub(super) fn waits_for_a_fight(&mut self) -> bool {
        self.call_to_start().is_some_and(|call| call.fights)
    }
}

impl<W: Write> Engine<W> {
    /// The client of the player at the gun of `vehicle` has reported a shot.
    pub(crate) fn note_player_fired(&mut self, vehicle: u16, now: Duration) {
        if self.bots_drive_apcs() {
            self.bot_vehicles.calls.fired_at.insert(vehicle, now);
        }
    }

    /// See who waits in the APC of their squad, and since when.
    pub(super) fn note_waiting(&mut self, apcs: &[(Key, u16)], now: Duration) {
        let mut waiting = BTreeMap::new();
        for &(key, squad) in apcs {
            let index = key.index;
            let mut riders = self
                .ground_occupants(index, Count::PlayersOnly)
                .filter(|holder| holder.squad == squad)
                .peekable();
            if riders.peek().is_none()
                || self.player_has_wheel(index)
                || self.head_start(index, now).is_some()
                || self.bot_vehicles.drives(index)
                || !self.stands(key, now)
            {
                continue;
            }
            for holder in riders {
                let who = (index, holder.character);
                let before = self.bot_vehicles.calls.waiting.get(&who);
                let before = before.filter(|(vehicle, _)| *vehicle == key);
                waiting.insert(who, before.copied().unwrap_or((key, now)));
            }
        }
        let calls = &mut self.bot_vehicles.calls;
        calls.waiting = waiting;
        calls.again_at.retain(|_, again_at| now < *again_at);
    }

    /// Whether a player has waited long enough in this APC, and a bot of the
    /// squad would come.
    pub(super) fn player_calls(&self, vehicle: Key, squad: u16, now: Duration) -> bool {
        let calls = &self.bot_vehicles.calls;
        let mut waiting = calls
            .waiting
            .range((vehicle.index, 0)..=(vehicle.index, u16::MAX));
        waiting.any(|(_, (_, since))| now.saturating_sub(*since) >= WAITS_FOR)
            && !calls.again_at.contains_key(&vehicle.index)
            && self.somebody_comes(vehicle, squad)
    }

    /// Whether some bot of the squad would come to drive its player.
    pub(super) fn somebody_comes(&self, vehicle: Key, squad: u16) -> bool {
        let Some(place) = self.current(vehicle).map(|apc| apc.pose.position) else {
            return false;
        };
        let mut bots = self.bot_registry.bots.iter();
        bots.any(|(&bot, held)| {
            held.target.squad.squad_index() == squad
                && held.target.runtime.is_some_and(|runtime| {
                    self.walks_to_player(place, squad, bot, runtime.position)
                        .is_some()
                })
                && free_for_crew(held).is_some_and(|generation| {
                    let bot = Crew { bot, generation };
                    !self.bot_vehicles.unfit.contains_key(&bot)
                })
        })
    }

    /// How far a bot of the squad that stands `at` may have to walk to the APC at
    /// `place` for a player who waits there, if it leaves what it does at all.
    pub(super) fn walks_to_player(
        &self,
        place: CharacterPosition,
        squad: u16,
        bot: u16,
        at: CharacterPosition,
    ) -> Option<f64> {
        let objective = self.bot_squad_current_objective(squad);
        let objective = objective.and_then(|objective| self.bot_objective_center(objective));
        let is_there = objective.is_some_and(|([x, y, z], _)| {
            apart(at, CharacterPosition { x, y, z }) <= AT_OBJECTIVE_M
        });
        let comes = self.may_ride(bot) && !is_there && apart(at, place) <= rides::LONGEST_WAY_M;
        comes.then_some(rides::LONGEST_WAY_M)
    }

    /// Bring the call of a crew that has not set off up to date. Returns why the
    /// crew is over, if it is.
    pub(super) fn advance_call(
        &mut self,
        crew: &mut VehicleCrew,
        looks: bool,
        now: Duration,
        wall: u64,
    ) -> Result<Option<&'static str>, &'static str> {
        let index = crew.vehicle.index;
        let Some(number) = crew.squad.as_ref().map(|squad| squad.index) else {
            return Ok(None);
        };
        let Some(sent) = crew.call_to_start().map(|call| call.sent) else {
            return Ok(None);
        };
        let aboard = self.bots_aboard(index).count();
        if aboard == 0 && self.player_has_wheel(index) {
            return Ok(Some("player_drives"));
        }
        if !self.squad_rides(index, number) {
            self.end_call(crew, number, now, wall)?;
            return Ok(None);
        }
        let nobody = aboard + crew.walking().len() == 0;
        let long = now.saturating_sub(crew.open_since) >= CALLS_AGAIN_AFTER;
        if nobody && (sent || long) {
            return Ok(Some("nobody_near"));
        }
        if looks {
            let before = crew.call_to_start().and_then(|call| call.lookout.take());
            let gun = self.gun_of(index).map(|gun| gun.seat);
            let mut players = self.ground_occupants(index, Count::PlayersOnly);
            let at_gun = players.any(|holder| Some(holder.seat.number()) == gun);
            let lookout = self.look_out(index, before, now)?;
            let fired = self.bot_vehicles.calls.fired_at.get(&index);
            let fired = fired.is_some_and(|at| now.saturating_sub(*at) < FIGHTS_FOR);
            if let Some(call) = crew.call_to_start() {
                call.fights = at_gun && fired || lookout.as_ref().is_some_and(Lookout::has_target);
                call.lookout = lookout;
            }
        }
        Ok(None)
    }

    /// The player is gone. From here on the crew is one like any other: those on
    /// their way go on if the ride is worth the rest of the walk.
    fn end_call(
        &mut self,
        crew: &mut VehicleCrew,
        squad: u16,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let ride = self.ride(crew.vehicle, squad, crew.goal);
        for (walker, ..) in crew.walking() {
            let bot = self.bot_registry.bots.get(&walker.bot);
            let at = bot.and_then(|held| held.target.runtime);
            let worth = ride.as_ref().zip(at);
            let worth = worth.and_then(|(ride, at)| ride.longest_walk(at.position));
            if worth.is_none() {
                self.release_walker_of(crew, walker, "not_needed", now, wall)?;
            }
        }
        if let Some(squad) = &mut crew.squad {
            squad.call = None;
        }
        Ok(())
    }

    /// A crew is over. If a player had called it, the next call has to wait.
    pub(super) fn note_call_over(&mut self, crew: &VehicleCrew, now: Duration) {
        if crew.call().is_some() {
            let again_at = &mut self.bot_vehicles.calls.again_at;
            again_at.insert(crew.vehicle.index, now + CALLS_AGAIN_AFTER);
        }
    }
}
