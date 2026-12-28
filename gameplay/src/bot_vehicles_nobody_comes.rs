//! Why no bot comes for a player who waits in their squad's APC, for the log.
//!
//! This only tells. `call_apc_crews` has decided by then, and the reason is the
//! first that applies in the order below. Nothing is looked at for it that isn't
//! known, and nothing is told as long as something is open.
use super::{apcs::WORTH_M, crews::*, *};
use crate::bot_seats::living;

/// Nothing more is told of a vehicle for so long.
const TELLS_EVERY: Duration = Duration::from_secs(10);
/// It is seen this often whether the reason has changed since.
const ASKS_EVERY: Duration = Duration::from_millis(500);

/// What was told last of a vehicle while the same players wait in it.
#[derive(Default)]
pub(super) struct Told {
    /// None again after a bot has been called.
    reason: Option<&'static str>,
    at: Option<Duration>,
    asked_at: Option<Duration>,
}

impl Told {
    fn is_silent(&self, now: Duration) -> bool {
        let within = |at: Option<Duration>, time| at.is_some_and(|at| now < at + time);
        within(self.at, TELLS_EVERY) || within(self.asked_at, ASKS_EVERY)
    }

    pub(super) fn note_called(&mut self) {
        self.reason = None;
    }
}

/// A reason, and what only that one has to say.
type Reason = (&'static str, Option<(&'static str, Value)>);

/// What the reason is asked for.
struct Asked {
    /// Where the APC goes from where it is.
    goal: Option<Goal>,
    /// Where it would go: the same, or a post it can't get to.
    to: Option<Goal>,
    /// The vehicle nobody drives that keeps it off a road there.
    parked: Option<u16>,
    waited: Duration,
}

impl<W: Write> Engine<W> {
    /// No bot has been called to this APC. `goal` is where it would go.
    pub(super) fn tell_nobody_comes(
        &mut self,
        vehicle: Key,
        squad: u16,
        goal: Option<Goal>,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = vehicle.index;
        let Some(waited) = self.has_waited(index, now) else {
            return Ok(());
        };
        let told = self.bot_vehicles.calls.told.entry(index).or_default();
        if told.is_silent(now) {
            return Ok(());
        }
        told.asked_at = Some(now);
        let before = told.reason;
        let asked = self.ask(index, squad, goal, waited);
        let Some((reason, more)) = self.why_nobody_comes(vehicle, squad, &asked, now) else {
            return Ok(());
        };
        let goal = asked.to;
        if before == Some(reason) {
            return Ok(());
        }
        let mut row = VehicleCrew::new(vehicle, goal.unwrap_or(Goal::BunkerLine), now)
            .receipt("nobody_comes", now);
        if goal.is_none() {
            row["for"] = Value::Null;
        }
        row["reason"] = json!(reason);
        row["waited_ms"] = json!(waited.as_millis() as u64);
        if let Some((name, value)) = more {
            row[name] = value;
        }
        if let Some(left) = goal.and_then(|goal| self.road_left(index, goal)) {
            row["left_m"] = json!(rounded(left));
        }
        if let Some((metres, why)) = self.nearest_bot(vehicle, squad) {
            row["nearest_bot_m"] = json!(rounded(metres));
            row["nearest_bot"] = json!(why);
        }
        self.record(row, wall)?;
        let told = self.bot_vehicles.calls.told.entry(index).or_default();
        (told.reason, told.at) = (Some(reason), Some(now));
        Ok(())
    }

    /// In Domination an APC takes the bunker line, or has no goal, if it can't get
    /// to its post. A vehicle parked on the road to that is what stops it then.
    fn ask(&self, vehicle: u16, squad: u16, goal: Option<Goal>, waited: Duration) -> Asked {
        let parked = |goal: Goal| {
            let mut roads = self.roads_to(vehicle, goal).into_iter();
            roads.find_map(|road| self.held_by(vehicle, road))
        };
        let post = self.goal_out_of_reach(vehicle, squad);
        let passed = post.filter(|post| Some(*post) != goal);
        let (to, parked) = match passed.and_then(|post| Some((post, parked(post)?))) {
            Some((post, other)) => (Some(post), Some(other)),
            None => (goal.or(post), goal.and_then(parked)),
        };
        Asked {
            goal,
            to,
            parked,
            waited,
        }
    }

    fn why_nobody_comes(
        &self,
        vehicle: Key,
        squad: u16,
        asked: &Asked,
        now: Duration,
    ) -> Option<Reason> {
        let index = vehicle.index;
        let Some(to) = asked.to else {
            return Some(("no_post", None));
        };
        // Not if it would go on from there.
        if asked.goal == Some(to) && self.is_there(vehicle, to) {
            return Some(("arrived", None));
        }
        if asked.goal.is_some()
            && let Some(left) = self.bot_vehicles.left.get(&index)
        {
            return Some(("given_up", Some(("given_up_for", json!(left.reason)))));
        }
        if self.call_is_held(index, now) {
            return Some(("held", None));
        }
        if let Some(again_at) = self.bot_vehicles.calls.again_at.get(&index) {
            let again_in = again_at.saturating_sub(now).as_millis() as u64;
            return Some(("again_later", Some(("again_in_ms", json!(again_in)))));
        }
        if !self.somebody_comes(vehicle, squad) {
            return Some(("no_bot", None));
        }
        // `no_way_back` has said more of this place to who waits now.
        let told = self.told_no_way_back(vehicle, to);
        if told.is_some_and(|told| told + asked.waited >= now) {
            return None;
        }
        if self.road_left(index, to)? < WORTH_M {
            return Some(("at_the_end", None));
        }
        let parked = asked.parked.map(|other| ("parked", json!(other)));
        match parked {
            Some(_) => Some(("parked_on", parked)),
            None => Some(("off_the_road", None)),
        }
    }

    /// How much there is of the road with the most left from where a vehicle
    /// stands.
    fn road_left(&self, vehicle: u16, goal: Goal) -> Option<f64> {
        let roads = self.roads_to(vehicle, goal).into_iter();
        let left = roads.filter_map(|road| {
            let place = self.joins_at(vehicle, road)?;
            Some(place.track.length() - place.from)
        });
        left.max_by(f64::total_cmp)
    }

    /// The vehicle nobody drives that keeps this one off a road that is worth it:
    /// on that road or on the only way there, or right behind if it has to go back.
    fn held_by(&self, vehicle: u16, road: &Arc<Route>) -> Option<u16> {
        let place = self.joins_at(vehicle, road)?;
        if place.track.length() - place.from < WORTH_M {
            return None;
        }
        let beside = || self.held_beside(vehicle, road);
        let parked = self.parked_on(vehicle, road).or_else(beside);
        parked.filter(|other| !self.is_driven(*other)).or_else(|| {
            let out = self.way_out(vehicle, road)?;
            match self.stands_behind(vehicle, &out)? {
                Wait::Vehicle(other) if !self.is_driven(other) => Some(other),
                _ => None,
            }
        })
    }

    /// How far the nearest living bot of the squad is from its APC, and what keeps
    /// it from coming, as `somebody_comes` sees it.
    fn nearest_bot(&self, vehicle: Key, squad: u16) -> Option<(f64, &'static str)> {
        let place = self.current(vehicle)?.pose.position;
        let bots = self.bot_registry.bots.iter().filter_map(|(&bot, held)| {
            let ours = held.target.squad.squad_index() == squad && living(held).is_ok();
            let at = held.target.runtime.filter(|_| ours)?.position;
            Some((apart(at, place), bot, held, at))
        });
        let (metres, bot, held, at) = bots.min_by(|a, b| a.0.total_cmp(&b.0))?;
        let why = if !self.may_ride(bot) {
            "threatened"
        } else if metres > rides::LONGEST_WAY_M {
            "too_far"
        } else if self.walks_to_player(place, squad, bot, at).is_none() {
            "at_the_post"
        } else if let Some(generation) = self.free_for_ride(vehicle.index, bot, held) {
            let unfit = &self.bot_vehicles.unfit;
            if unfit.contains_key(&Crew { bot, generation }) {
                "found_no_way"
            } else {
                "free"
            }
        } else {
            "other_work"
        };
        Some((metres, why))
    }
}
