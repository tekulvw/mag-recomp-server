//! Which bots of a squad fetch its APC: those for whom the ride is worth the walk.
//!
//! It is if the bot walks less that way than straight to where the squad fights,
//! and is there in at most [`TIMES_AS_LONG`] times the time. Fetching the APC is
//! seldom faster, for its road is longer and its seats have to be filled. But it
//! brings armour, a gun and a place to spawn at. So a squad fetches it from its
//! start points, and nobody turns back for it half way or from the fight.
//!
//! The walk to the fight counts as the straight line there. It is never shorter
//! than that, so the rule errs on the side of walking on.
use super::{crews::*, *};
use crate::retail_movement::WALK_FORWARD_MPS;

/// The ride may take a bot this many times as long as walking.
const TIMES_AS_LONG: f64 = 2.5;
/// Nobody walks farther than this to an APC, whatever it saves: no squad starts
/// farther from its own, and finding a longer way takes milliseconds.
pub(super) const LONGEST_WAY_M: f64 = 200.;

/// A ride a squad's bots can have.
pub(super) struct Ride {
    from: CharacterPosition,
    /// Where the squad fights.
    fight: CharacterPosition,
    /// How far from there the ride ends, and how long it takes to there.
    ends_m: f64,
    takes_s: f64,
}

impl Ride {
    /// How far a bot that stands here may have to walk to the APC, if the ride
    /// is worth it for that bot at all.
    pub(super) fn longest_walk(&self, bot: CharacterPosition) -> Option<f64> {
        let directly = apart(bot, self.fight);
        let less = directly - self.ends_m;
        let ride = self.takes_s * WALK_FORWARD_MPS;
        let longest = less.min(TIMES_AS_LONG * directly - self.ends_m - ride);
        let longest = longest.min(LONGEST_WAY_M);
        (apart(bot, self.from) <= longest).then_some(longest)
    }
}

impl<W: Write> Engine<W> {
    /// The ride of `squad` in its APC to `goal` from where that stands. None
    /// without a road there, and if nobody knows where the squad fights: then it
    /// isn't worth the walk for anybody.
    pub(super) fn ride(&self, vehicle: Key, squad: u16, goal: Goal) -> Option<Ride> {
        let objective = match goal {
            Goal::Objective(objective) => objective,
            _ => self.bot_squad_current_objective(squad)?,
        };
        let ([x, y, z], _) = self.bot_objective_center(objective)?;
        let fight = CharacterPosition { x, y, z };
        let index = vehicle.index;
        let road = *self.roads_to(index, goal).first()?;
        let [x, y, z] = road.points.last()?.map(|part| part as f32);
        let out = self.way_out(index, road);
        let place = self.place_after(index, road, out.as_ref())?;
        let back = out.map_or(0., |out| out.metres);
        let left = place.track.length() - place.from;
        Some(Ride {
            from: self.current(vehicle)?.pose.position,
            fight,
            ends_m: apart(CharacterPosition { x, y, z }, fight),
            takes_s: back / WALKING_MPS + left / CRUISE_MPS,
        })
    }

    /// Whether nobody threatens this bot now: one that fights stays, unless it
    /// stands right beside its APC for a ride. Whether it is free is for
    /// `free_for_ride` to say.
    pub(super) fn may_ride(&self, bot: u16) -> bool {
        self.stands_by(bot) || !self.bot_perception.holds(bot)
    }

    /// How far a bot of the APC's squad may have to walk to it, if it is to go.
    pub(super) fn walks_to_ride(
        &self,
        ride: &Ride,
        bot: u16,
        at: CharacterPosition,
    ) -> Option<f64> {
        self.may_ride(bot).then(|| ride.longest_walk(at))?
    }

    /// How many free bots of a squad would go with its APC.
    pub(super) fn apc_bots(&self, vehicle: Key, squad: u16, goal: Goal) -> usize {
        let Some(ride) = self.ride(vehicle, squad, goal) else {
            return 0;
        };
        let bots = self.bot_registry.bots.iter();
        bots.filter(|&(&bot, held)| {
            held.target.squad.squad_index() == squad
                && held.target.runtime.is_some_and(|runtime| {
                    self.walks_to_ride(&ride, bot, runtime.position).is_some()
                })
                && self
                    .free_for_ride(vehicle.index, bot, held)
                    .is_some_and(|generation| {
                        let bot = Crew { bot, generation };
                        !self.bot_vehicles.unfit.contains_key(&bot)
                    })
        })
        .count()
    }
}
