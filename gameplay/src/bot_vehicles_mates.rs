//! Bots on foot that stand in the way of a bot's vehicle step aside.
//!
//! When a trip waits for a teammate, the free bots its body would touch within
//! [`CLEARS_M`] are sent to the nearest place beside the road, wait there until
//! it has passed, and go back to their work, or to the APC they stand by.
//! Players are never moved, and neither is a bot that arms, defuses, repairs or
//! does anything else a crew must not take it from.
use super::{crews::*, *};
use crate::vehicle_contacts::InTheWay;

/// How far ahead the road is cleared.
const CLEARS_M: f64 = 15.;
/// One look along it goes this far.
const LOOKS_M: f64 = 3.;
/// They stand at least this far from where the body comes: their own is 0.4 m
/// wide to each side.
pub(super) const ROOM_M: f64 = 0.8;
/// Places tried: so far beside the middle of the body's side, and so far along
/// the road from where the bot stands.
const BESIDE_M: [f64; 4] = [1.2, 2., 3., 4.5];
const ALONG_M: [f64; 5] = [0., 2., -2., 5., -5.];
/// Two bots don't get the same place.
const BETWEEN_M: f64 = 1.;
const LONGEST_WAY_M: f64 = 20.;
/// They are let go after this long, whatever the vehicle does.
const LONGEST: Duration = Duration::from_secs(20);
/// One that found no place, or was let go, is not asked again for this long.
const RESTS: Duration = Duration::from_secs(3);

/// A bot on its way out of a vehicle's way, or beside the road until it passes.
pub(crate) struct Step {
    bot: Crew,
    vehicle: Key,
    goal: CharacterPosition,
    /// Where the bot stood, as places on the road are counted.
    along: f64,
    since: Duration,
}

impl<W: Write> Engine<W> {
    /// Let those go whose vehicle has passed, and send the next one aside.
    pub(super) fn tick_steps(
        &mut self,
        routes: &mut usize,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let over: Vec<_> = self
            .bot_vehicles
            .steps
            .values()
            .filter(|step| self.step_over(step, now))
            .map(|step| step.bot)
            .collect();
        for bot in over {
            self.bot_vehicles.steps.remove(&bot.bot);
            if self.walk_over(bot).is_none() && self.back_to_its_apc(bot, now) {
                continue;
            }
            self.bot_vehicles.unfit.insert(bot, now + RESTS);
            self.release_walker(bot, now);
        }
        if *routes == 0 {
            return Ok(());
        }
        for vehicle in self.trips_in_turn() {
            let trip = &self.bot_vehicles.trips[&vehicle];
            if !matches!(trip.waits_for, Some(Wait::Teammate(_))) {
                continue;
            }
            let Some((bot, along)) = self.next_in_the_way(trip, now) else {
                continue;
            };
            *routes -= 1;
            let Some((goal, target)) = self.plan_step(trip, bot, along, now) else {
                self.bot_vehicles.unfit.insert(bot, now + RESTS);
                return Ok(());
            };
            let row = json!({"op":"bot_vehicle_crew","event":"steps_aside",
                "timestamp_ms":now.as_millis() as u64,"vehicle_index":vehicle,
                "generation":trip.vehicle.generation,"object_index":bot.bot,
                "object_generation":bot.generation});
            let step = Step {
                bot,
                vehicle: trip.vehicle,
                goal,
                along,
                since: now,
            };
            self.begin_bot_walk(bot, Some(target), row, now, wall)?;
            self.bot_vehicles.steps.insert(bot.bot, step);
            return Ok(());
        }
        Ok(())
    }

    pub(super) fn end_steps(&mut self, now: Duration) {
        for (_, step) in std::mem::take(&mut self.bot_vehicles.steps) {
            self.release_walker(step.bot, now);
        }
    }

    fn step_over(&self, step: &Step, now: Duration) -> bool {
        let trip = self.bot_vehicles.trips.get(&step.vehicle.index);
        let Some(trip) = trip.filter(|trip| trip.vehicle == step.vehicle) else {
            return true;
        };
        let rear = trip.drive.along() - trip.route.half_extents[1];
        rear > step.along + ROOM_M
            || now.saturating_sub(step.since) >= LONGEST
            || self.walk_over(step.bot).is_some()
    }

    /// The first bot in the way of a trip that may be sent aside, and where it
    /// stands along the road.
    fn next_in_the_way(&self, trip: &Trip, now: Duration) -> Option<(Crew, f64)> {
        let drive = &trip.drive;
        let from = drive.along();
        let looks = (CLEARS_M / LOOKS_M) as usize;
        (0..looks).find_map(|look| {
            let part = [look, look + 1].map(|n| from + n as f64 * LOOKS_M);
            let [near, far] = part.map(|s| drive.outline(s));
            let floor = drive.track().at(part[0])[1] - road::BODY_HEIGHT_M;
            let height = 2. * road::BODY_HEIGHT_M;
            let met = self.people_in_the_way(trip.vehicle.index, near, far, floor, height);
            let free = |person: InTheWay| {
                let held = self.bot_registry.bots.get(&person.character)?;
                let bot = Crew {
                    bot: person.character,
                    generation: self.may_step_aside(person.character, held)?,
                };
                let rests = self.bot_vehicles.unfit.get(&bot);
                let at = held.target.runtime?.position;
                let at = [at.x, at.y, at.z].map(f64::from);
                let rests = rests.is_some_and(|until| now < *until);
                (person.teammate && !rests).then_some((bot, drive.track().nearest(at).0))
            };
            met.into_iter().find_map(free)
        })
    }

    /// The nearest place beside the road the bot can walk to.
    fn plan_step(
        &self,
        trip: &Trip,
        bot: Crew,
        along: f64,
        now: Duration,
    ) -> Option<(CharacterPosition, development_target::Target)> {
        let mesh = self.navmesh_world.as_ref()?;
        let held = self.bot_registry.bots.get(&bot.bot)?;
        let here = held.target.runtime?.position;
        let floor = |at: CharacterPosition| {
            let at = [at.x, at.y, at.z].map(f64::from);
            mesh.component_id(at).ok()
        };
        let own = floor(here)?;
        let (drive, track) = (&trip.drive, trip.drive.track());
        let from = drive.along();
        let sweeps: Vec<_> = (0..=(CLEARS_M * 2.) as usize)
            .map(|n| drive.outline(from + n as f64))
            .collect();
        let [half_width, _] = trip.route.half_extents;
        let mut places: Vec<_> = ALONG_M
            .into_iter()
            .flat_map(|on| BESIDE_M.map(|off| (on, off)))
            .flat_map(|(on, off)| [1., -1.].map(|side| (on, side * (half_width + off))))
            .map(|(on, off)| {
                let s = along + on;
                let (before, after) = (track.at(s - 1.), track.at(s + 1.));
                let way = [after[0] - before[0], after[2] - before[2]];
                let long = way[0].hypot(way[1]).max(f64::EPSILON);
                let [x, y, z] = track.at(s);
                CharacterPosition {
                    x: (x + off * way[1] / long) as f32,
                    y: y as f32,
                    z: (z - off * way[0] / long) as f32,
                }
            })
            .collect();
        places.sort_by(|a, b| apart(here, *a).total_cmp(&apart(here, *b)));
        let clear = |at: &CharacterPosition| {
            let mut steps = self.bot_vehicles.steps.values();
            sweeps.iter().all(|body| gap(body, flat(*at)) >= ROOM_M)
                && steps.all(|other| apart(other.goal, *at) >= BETWEEN_M)
                && floor(*at) == Some(own)
        };
        let goal = places.into_iter().find(clear)?;
        let walk = self.plan_bot_walk(bot.bot, goal, LONGEST_WAY_M, now);
        walk.ok().map(|(target, _)| (goal, target))
    }
}
