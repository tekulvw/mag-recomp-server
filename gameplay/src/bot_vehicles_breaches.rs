//! Which obstacles bots break for the vehicles that wait for a road.
//!
//! A job is asked for the first closed obstacle ahead of a vehicle that has its
//! driver, or is next to get one, and for [`OBSTACLES_AT_ONCE`] obstacles at a
//! time on the whole map. An obstacle that still stands after [`TURN`] gives
//! way to one on another road, if a vehicle waits for that without a job: the
//! crews of its own vehicles get out, and those come back when it is their turn
//! again.
use super::{crews::*, *};
use crate::bot_road_breach::Job;

/// So many obstacles are worked at the same time on the whole map.
const OBSTACLES_AT_ONCE: usize = 2;
/// How long an obstacle is worked while a vehicle on another road waits.
const TURN: Duration = Duration::from_secs(5 * 60);

/// An obstacle on the road of one vehicle, asked to be broken.
#[derive(Clone, Debug)]
pub(super) struct Ask {
    pub vehicle: u16,
    pub obstacle: u16,
    /// 0 with a driver, 1 with one on the way, 2 without.
    pub stage: u8,
    /// Squads may be at work on it already.
    pub asked: bool,
    /// When the vehicle last gave its turn to another.
    pub gave: Option<Duration>,
}

/// Those that are worked: for [`OBSTACLES_AT_ONCE`] obstacles, first those that
/// have been, then those of the vehicles that have had no turn or whose turn was
/// the longest ago, the nearest to setting off first.
pub(super) fn asks(mut all: Vec<Ask>) -> Vec<Ask> {
    all.sort_by_key(|ask| (ask.stage > 1, !ask.asked, ask.gave, ask.stage, ask.vehicle));
    let mut open = BTreeSet::new();
    all.retain(|ask| {
        open.contains(&ask.obstacle) || open.len() < OBSTACLES_AT_ONCE && open.insert(ask.obstacle)
    });
    all
}

impl<W: Write> Engine<W> {
    /// Have the first obstacle ahead of the vehicles broken, for those that have
    /// a driver or are next to get one.
    pub(super) fn ask_for_roads(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        let jobs = &self.bot_registry.director.breach.jobs;
        let before = jobs.asked();
        if before.is_empty() && self.bot_vehicles.crews.is_empty() {
            return Ok(());
        }
        // Nobody opens a road for a squad's APC.
        let crews = self.bot_vehicles.crews.values();
        let crews = crews.filter(|crew| crew.wanted && crew.squad.is_none());
        let all = crews.filter_map(|crew| {
            let index = crew.vehicle.index;
            let first = crew.places.first();
            let wheel = self.ground_driver_seat(index)?.seat;
            // Without that place a player has the wheel.
            let first = first.filter(|place| place.seat == wheel)?;
            let asked = before.iter().any(|(vehicle, _)| *vehicle == index);
            let stage = match first.duty {
                Duty::Aboard => 0,
                Duty::Walking { .. } => 1,
                Duty::Open => 2,
            };
            let obstacle = self.first_obstacle(crew.vehicle, crew.goal)?;
            (asked || stage < 2).then_some(Ask {
                vehicle: index,
                obstacle,
                stage,
                asked,
                gave: self.bot_vehicles.turns.get(&index).copied(),
            })
        });
        let chosen = asks(all.collect());
        let jobs: Vec<_> = chosen
            .iter()
            .filter_map(|ask| {
                let catalog = self.ground_vehicles.as_ref()?;
                // Another vehicle's wait for the same obstacle counts on.
                let same = before.iter().filter(|(_, of)| of.contains(&ask.obstacle));
                let waited = same
                    .filter_map(|(vehicle, _)| jobs.waited(*vehicle, now))
                    .max();
                Some(Job {
                    vehicle: ask.vehicle,
                    team: catalog.vehicle(ask.vehicle)?.team,
                    obstacles: vec![ask.obstacle],
                    since: now.saturating_sub(waited.unwrap_or_default()),
                })
            })
            .collect();
        let book = &mut self.bot_registry.director.breach.jobs;
        for job in jobs {
            book.set(job);
        }
        for (vehicle, _) in before {
            if !chosen.iter().any(|ask| ask.vehicle == vehicle) {
                book.clear(vehicle);
            }
        }
        self.give_turns(&chosen, now, wall)
    }

    /// Let the next road have its turn if one of those that are worked has had
    /// the time for its own.
    fn give_turns(&mut self, chosen: &[Ask], now: Duration, wall: u64) -> Result<(), &'static str> {
        let worked: BTreeSet<_> = chosen.iter().map(|ask| ask.obstacle).collect();
        if worked.len() < OBSTACLES_AT_ONCE {
            return Ok(());
        }
        let jobs = &self.bot_registry.director.breach.jobs;
        let had_its_time = |ask: &&Ask| {
            let waited = jobs.waited(ask.vehicle, now);
            waited.is_some_and(|waited| waited >= TURN)
        };
        let mut over = chosen.iter().filter(had_its_time).peekable();
        if over.peek().is_none() {
            return Ok(());
        }
        let next = self
            .captured_escorts()
            .into_iter()
            .filter(|(vehicle, _)| {
                self.ground_shown_owner(vehicle.index) == ground_vehicles::SERVER_OWNER
                    && !self.has_tipped_over(*vehicle)
            })
            .filter(|(vehicle, goal)| {
                let obstacle = self.first_obstacle(*vehicle, *goal);
                obstacle.is_some_and(|obstacle| !worked.contains(&obstacle))
            })
            .map(|(vehicle, _)| vehicle.index)
            .min_by_key(|vehicle| (self.bot_vehicles.turns.get(vehicle), *vehicle));
        // The first of them whose vehicles all stand.
        let theirs = over.find_map(|over| {
            let its = chosen.iter().filter(|ask| ask.obstacle == over.obstacle);
            let vehicles = its.map(|ask| {
                let crew = self.bot_vehicles.crews.get(&ask.vehicle)?;
                self.stands(crew.vehicle, now).then_some(crew.vehicle)
            });
            vehicles.collect::<Option<Vec<_>>>()
        });
        let (Some(next), Some(theirs)) = (next, theirs) else {
            return Ok(());
        };
        for vehicle in theirs {
            self.give_up(vehicle, "gives_turn", now, wall)?;
            self.bot_vehicles.turns.insert(vehicle.index, now);
        }
        self.bot_vehicles.left.remove(&next);
        Ok(())
    }

    /// Whether a job for this obstacle on a main road would be worked now.
    pub(super) fn may_be_opened(&self, road: &Route, obstacle: u16) -> bool {
        let mut needs = road.needs.iter();
        let asked = self.bot_registry.director.breach.jobs.asked();
        let mut worked: BTreeSet<_> = asked.iter().flat_map(|(_, of)| of).copied().collect();
        worked.insert(obstacle);
        needs.any(|need| need.objective == obstacle && need.destroyed)
            && worked.len() <= OBSTACLES_AT_ONCE
    }

    /// The first thing that must be destroyed ahead of an Escort.
    fn first_obstacle(&self, vehicle: Key, goal: Goal) -> Option<u16> {
        let index = vehicle.index;
        if goal == Goal::Aside {
            return None;
        }
        if let Some(trip) = self.bot_vehicles.trips.get(&index) {
            let (_, objective) = trip.gates.nearest(trip.drive.along())?;
            let mut needs = trip.route.needs.iter();
            let falls = needs.any(|need| need.objective == objective && need.destroyed);
            return falls.then_some(objective);
        }
        let route = self.vehicle_routes.as_ref()?.to(index, goal).next()?;
        let track = self.track(route).ok()?;
        let (from, off) = track.nearest(ground_under(self.current(vehicle)?.pose));
        let first = self.first_need(route, &track, from, |need| need.destroyed);
        first.filter(|_| off <= NEAR_THE_ROAD_M)
    }
}
