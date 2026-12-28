//! A player who waits in their squad's APC gets a bot to drive it.
//!
//! The squad's bots fetch their APC only if the ride is worth the walk (see
//! `rides`). Bots that start nearer to the fight never do, and a player who sits
//! at the gun would wait there for good. So once a player of the squad has been
//! aboard for [`WAITS_FOR`], off the wheel and without a break, the nearest free
//! bot comes (one who passes through the wheel without driving takes no time off
//! anybody's), however little the ride is worth to it. The others go by the rule
//! as ever. The squad's time to itself comes first, and there has to be a road
//! the APC would take anyway.
//!
//! Until it has set off, the crew is there for that player. It is over when they
//! drive or stay at the wheel before the bot is aboard (see `players`), and when
//! the bot doesn't make it. Then
//! nobody is called for [`CALLS_AGAIN_AFTER`], nor after one that is lost on the
//! way. If they get out, it is a crew like any other from then on.
//!
//! If the bot that stands by the APC (see `standby`) is away for the moment, the
//! call is held for it: anybody else would have farther to go. That ends
//! [`HELD_FOR_ITS_OWN`] after the call was due, whatever keeps it.
//!
//! No crew, however it came, drives a player of the squad out of a fight. While
//! one is at the gun the driver may get in, but the APC doesn't make its first
//! start until [`FIGHTS_FOR`] after their last shot, nor while a gunner of the bots
//! would have somebody to shoot at. The latter holds it for [`HELD_BY_TARGETS`]
//! after the last shot or after the driver has come, whichever was later.
use super::{crews::*, players::AtWheel, *};
use crate::{
    bot_gunners::{Lookout, Seen},
    character_seats::Count,
};

const WAITS_FOR: Duration = Duration::from_secs(10);
const CALLS_AGAIN_AFTER: Duration = Duration::from_secs(20);
const HELD_FOR_ITS_OWN: Duration = Duration::from_secs(20);
const FIGHTS_FOR: Duration = Duration::from_secs(10);
const HELD_BY_TARGETS: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Calls {
    /// Since when each player has waited, by vehicle.
    waiting: BTreeMap<(u16, u16), (Key, Duration)>,
    /// When that was noted last.
    noted_at: Duration,
    /// When a bot may be called to each vehicle again.
    pub(super) again_at: BTreeMap<u16, Duration>,
    /// What was told of each vehicle in which a player waits in vain.
    pub(super) told: BTreeMap<u16, nobody_comes::Told>,
    /// When a player last fired the gun of each vehicle, and who.
    fired_at: BTreeMap<u16, (Key, u16, Duration)>,
    seen: Seen,
}

/// What only a crew has that a player's waiting has called.
#[derive(Default)]
pub(super) struct Call {
    /// Its bot has been chosen. There is no second one.
    pub(super) sent: bool,
    /// When it last waited for the bot that stands by, which was away.
    held_at: Option<Duration>,
}

/// The fight of the player at the gun.
#[derive(Default)]
pub(super) struct Fight {
    /// What a bot at the gun would see.
    lookout: Option<Lookout>,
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
}

impl<W: Write> Engine<W> {
    /// The client of `player`, who is at the gun of `vehicle`, has reported a shot.
    pub(crate) fn note_player_fired(&mut self, vehicle: u16, player: u16, now: Duration) {
        let key = self
            .ground_runtime
            .as_ref()
            .and_then(|all| all.get(vehicle))
            .map(|vehicle| vehicle.key);
        if let Some(key) = key
            && self.bots_drive_apcs()
        {
            let fired_at = &mut self.bot_vehicles.calls.fired_at;
            fired_at.insert(vehicle, (key, player, now));
        }
    }

    /// Whether an APC with a driver since `ready_since` stays where it is for the
    /// fight of the player of its squad who is at the gun.
    pub(super) fn waits_for_a_fight(
        &mut self,
        crew: &mut VehicleCrew,
        ready_since: Duration,
        now: Duration,
    ) -> Result<bool, &'static str> {
        let index = crew.vehicle.index;
        let Some(squad) = crew.squad.as_mut().filter(|squad| !squad.off) else {
            return Ok(false);
        };
        let before = squad.fight.lookout.take();
        let gun = self.gun_of(index).map(|gun| gun.seat);
        let mut players = self.ground_occupants(index, Count::PlayersOnly);
        let gunner = players.find(|holder| {
            holder.squad == squad.index && Some(holder.seat.number()) == gun && !holder.unseen
        });
        let Some(player) = gunner.map(|holder| holder.character) else {
            return Ok(false);
        };
        drop(players);
        let fired = self.bot_vehicles.calls.fired_at.get(&index);
        let fired = fired.filter(|(key, by, _)| (*key, *by) == (crew.vehicle, player));
        let fired = fired.map(|(.., at)| *at);
        if fired.is_some_and(|at| now.saturating_sub(at) < FIGHTS_FOR) {
            return Ok(true);
        }
        let held_since = fired.map_or(ready_since, |at| at.max(ready_since));
        if now.saturating_sub(held_since) >= HELD_BY_TARGETS {
            return Ok(false);
        }
        let mut seen = std::mem::take(&mut self.bot_vehicles.calls.seen);
        let lookout = self.look_out((index, player), before, &mut seen, now)?;
        self.bot_vehicles.calls.seen = seen;
        let holds = lookout.as_ref().is_some_and(|out| !out.sees_nobody());
        squad.fight.lookout = lookout;
        Ok(holds)
    }

    /// See who waits in the APC of their squad, and since when.
    pub(super) fn note_waiting(&mut self, apcs: &[(Key, u16)], now: Duration) {
        let mut waiting = BTreeMap::new();
        let since_last = now.saturating_sub(self.bot_vehicles.calls.noted_at);
        for &(key, squad) in apcs {
            let index = key.index;
            let wheel = self.ground_driver_seat(index).map(|wheel| wheel.seat);
            let mut riders = self
                .ground_occupants(index, Count::PlayersOnly)
                .filter(|holder| holder.squad == squad)
                .peekable();
            if riders.peek().is_none()
                || self.player_drives(index)
                || self.head_start(index, now).is_some()
                || self.bot_vehicles.drives(index)
            {
                continue;
            }
            let stands = self.stands(key, now);
            for holder in riders {
                let who = (index, holder.character);
                let at_wheel = Some(holder.seat.number()) == wheel;
                let before = self.bot_vehicles.calls.waiting.get(&who);
                let before = before.filter(|(vehicle, _)| *vehicle == key);
                // Nobody has driven it since. Time at the wheel is no waiting, but
                // it takes nothing off what was before.
                let since = match before {
                    Some((_, since)) if at_wheel => *since + since_last,
                    Some((_, since)) => *since,
                    None if at_wheel || !stands => continue,
                    None => now,
                };
                waiting.insert(who, (key, since));
            }
        }
        let calls = &mut self.bot_vehicles.calls;
        calls.noted_at = now;
        let waits = |vehicle| waiting.range((vehicle, 0)..=(vehicle, u16::MAX)).next();
        calls.told.retain(|&vehicle, _| waits(vehicle).is_some());
        calls.waiting = waiting;
        calls.again_at.retain(|_, again_at| now < *again_at);
    }

    /// Since when some player has waited long enough in this vehicle.
    fn call_due(&self, vehicle: u16, now: Duration) -> Option<Duration> {
        let waiting = &self.bot_vehicles.calls.waiting;
        let waiting = waiting.range((vehicle, 0)..=(vehicle, u16::MAX));
        let due = waiting.map(|(_, (_, since))| *since + WAITS_FOR).min();
        due.filter(|due| now >= *due)
    }

    /// How long a player has waited in this vehicle, if that is long enough.
    pub(super) fn has_waited(&self, vehicle: u16, now: Duration) -> Option<Duration> {
        let due = self.call_due(vehicle, now)?;
        Some(now.saturating_sub(due) + WAITS_FOR)
    }

    /// Whether a player's call waits for the bot that stands by this APC, which
    /// is away for the moment.
    pub(super) fn call_is_held(&self, vehicle: u16, now: Duration) -> bool {
        let due = self.call_due(vehicle, now);
        due.is_some_and(|due| now < due + HELD_FOR_ITS_OWN) && self.standby_is_away(vehicle)
    }

    /// Whether a player has waited long enough in this APC, and a bot of the
    /// squad would come.
    pub(super) fn player_calls(&self, vehicle: Key, squad: u16, now: Duration) -> bool {
        let index = vehicle.index;
        self.call_due(index, now).is_some()
            && !self.call_is_held(index, now)
            && !self.bot_vehicles.calls.again_at.contains_key(&index)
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
                && self
                    .free_for_ride(vehicle.index, bot, held)
                    .is_some_and(|generation| {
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
        let free = self.stands_by(bot) || self.may_ride(bot) && !is_there;
        let comes = free && apart(at, place) <= rides::LONGEST_WAY_M;
        comes.then_some(rides::LONGEST_WAY_M)
    }

    /// Bring the call of a crew that has not set off up to date. Returns why the
    /// crew is over, if it is.
    pub(super) fn advance_call(
        &mut self,
        crew: &mut VehicleCrew,
        now: Duration,
        wall: u64,
    ) -> Result<Option<&'static str>, &'static str> {
        let index = crew.vehicle.index;
        let Some(number) = crew.squad.as_ref().map(|squad| squad.index) else {
            return Ok(None);
        };
        let held = self.call_is_held(index, now);
        let Some(call) = crew.call_to_start() else {
            return Ok(None);
        };
        if held && !call.sent {
            call.held_at = Some(now);
        }
        let (sent, held_at) = (call.sent, call.held_at);
        let aboard = self.bots_aboard(index).count();
        let at_wheel = self.at_wheel(index, now).filter(|_| aboard == 0);
        if let Some(reason) = at_wheel.and_then(AtWheel::keeps_bots_away) {
            return Ok(Some(reason));
        }
        if !self.squad_rides(index, number) {
            self.end_call(crew, number, now, wall)?;
            return Ok(None);
        }
        let nobody = aboard + crew.walking().len() == 0;
        // The time to look for one begins when the call waits for its own no more.
        let looks_since = held_at.map_or(crew.open_since, |held| held.max(crew.open_since));
        let long = now.saturating_sub(looks_since) >= CALLS_AGAIN_AFTER;
        if nobody && (sent || long) {
            return Ok(Some("nobody_near"));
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

    /// A crew is over. If a player had called it and has not been brought to the
    /// end of the road, the next call has to wait.
    pub(super) fn note_call_over(&mut self, crew: &VehicleCrew, reason: &str, now: Duration) {
        let brought = crew.squad.as_ref().is_some_and(|squad| squad.off) && reason == "arrived";
        if crew.call().is_some() && !brought {
            self.wait_with_next_call(crew.vehicle.index, now);
        }
    }

    /// The bot that was to drive a player is lost. The next one is not called at
    /// once.
    pub(super) fn wait_with_next_call(&mut self, vehicle: u16, now: Duration) {
        let again_at = &mut self.bot_vehicles.calls.again_at;
        again_at.insert(vehicle, now + CALLS_AGAIN_AFTER);
    }
}
