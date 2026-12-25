//! Breach jobs: squads that open an Escort's road and keep it open.
//!
//! Specified in docs/bot-breach-order.md ("Jobs for a road"). A job names the
//! structures that must be destroyed on one vehicle's road, in the order the
//! attackers reach them. It works beside the lanes' plan (bot_breach), which
//! passes a defence by after a while and never comes back to one that was
//! repaired. A job reads the live state, has no give-up time and ends only
//! with its vehicle, the match, or a call that clears it.
//!
//! - A job's work is the first obstacle on its list that stands. That
//!   obstacle has one squad at once and a second one after 90 s, however many
//!   vehicles wait behind it.
//! - All jobs together take at most half of the team's free squads, so the
//!   objective is never left alone. First squads come before second ones and
//!   older jobs before younger ones; the rest wait.
//! - A squad led by a player is taken only when there is no other.
//! - A squad stays until nothing on the road stands, unless it has no bots
//!   left, its leader gives an order, or one of the rules above needs it
//!   elsewhere.
//!
//! Each bot tick is O(jobs x (obstacles + squads)); without jobs it is one
//! comparison.
//!
//! [`Reach`] keeps a job's supporters from searching the same way to a place
//! behind a standing gate again and again.
#![cfg_attr(not(test), allow(dead_code))] // Set by the Escort crews, which come next.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

/// How long a road may stay blocked before a second squad joins.
const SECOND_SQUAD_AFTER: Duration = Duration::from_secs(90);
const SQUADS_PER_OBSTACLE: usize = 2;
/// All jobs of a team together take one of this many of its free squads.
const SQUADS_PER_WORKING_SQUAD: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Job {
    pub vehicle: u16,
    pub team: u8,
    /// What must be destroyed, in the attackers' approach order: first the one
    /// they can reach with all the others still standing. That is not the
    /// order the vehicle meets them in, and the route files don't have it, so
    /// the caller sorts. It also leaves out what must stay whole (a need with
    /// `destroyed: false`, such as a bridge).
    pub obstacles: Vec<u16>,
    pub since: Duration,
}

/// A squad with bots that could take a job.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Helper {
    pub squad: u16,
    pub team: u8,
    /// A player leads it.
    pub human_order: bool,
    pub distance_m: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Change {
    Opened(Job),
    Assigned {
        vehicle: u16,
        squad: u16,
        obstacle: u16,
        second: bool,
    },
    Released {
        vehicle: u16,
        squad: u16,
        reason: &'static str,
    },
    Broken {
        vehicle: u16,
        obstacle: u16,
    },
    Repaired {
        vehicle: u16,
        obstacle: u16,
    },
    Cleared {
        vehicle: u16,
        reason: &'static str,
    },
}
impl Change {
    fn record(&self, now: Duration) -> Value {
        let (event, vehicle, mut row) = match self {
            Self::Opened(job) => (
                "opened",
                job.vehicle,
                json!({"team":job.team,"obstacles":job.obstacles}),
            ),
            Self::Assigned {
                vehicle,
                squad,
                obstacle,
                second,
            } => (
                if *second { "second_squad" } else { "assigned" },
                *vehicle,
                json!({"squad_index":squad,"objective":obstacle}),
            ),
            Self::Released {
                vehicle,
                squad,
                reason,
            } => (
                "released",
                *vehicle,
                json!({"squad_index":squad,"reason":reason}),
            ),
            Self::Broken { vehicle, obstacle } => {
                ("broken", *vehicle, json!({"objective":obstacle}))
            }
            Self::Repaired { vehicle, obstacle } => {
                ("repaired", *vehicle, json!({"objective":obstacle}))
            }
            Self::Cleared { vehicle, reason } => ("cleared", *vehicle, json!({"reason":reason})),
        };
        row["op"] = json!("bot_road_breach");
        row["event"] = json!(event);
        row["timestamp_ms"] = json!(now.as_millis() as u64);
        row["vehicle_index"] = json!(vehicle);
        row
    }
}

#[derive(Clone, Debug)]
struct Road {
    job: Job,
    /// Whether each obstacle stood when last looked at.
    stood: BTreeMap<u16, bool>,
}
impl Road {
    /// The first obstacle that stands; one never looked at counts.
    fn work(&self) -> Option<u16> {
        self.job
            .obstacles
            .iter()
            .copied()
            .find(|o| self.stood.get(o) != Some(&false))
    }
}

/// A squad at work on a road.
#[derive(Clone, Copy, Debug)]
struct Held {
    team: u8,
    vehicle: u16,
    /// What it worked when last looked at.
    obstacle: u16,
    /// Squads that joined earlier have a lower number.
    joined: u32,
}

/// An obstacle that is the work of one or more jobs now.
struct Front {
    obstacle: u16,
    team: u8,
    /// Since when the oldest of them waits.
    since: Duration,
    /// Those jobs' vehicles, the oldest job first.
    vehicles: Vec<u16>,
}

#[derive(Clone, Default)]
pub(crate) struct Jobs {
    roads: BTreeMap<u16, Road>,
    held: BTreeMap<u16, Held>,
    joined: u32,
    /// Not recorded yet.
    changes: Vec<Change>,
}
impl Jobs {
    /// Add or replace the job for a vehicle; keeps `since` while any of its
    /// obstacles is the same. A job without obstacles is none.
    ///
    /// A job doesn't know that a player took the vehicle, or that it has
    /// passed an obstacle that is repaired behind it: whoever set the job
    /// clears it, or sets it again without that obstacle.
    pub(crate) fn set(&mut self, mut job: Job) {
        if job.obstacles.is_empty() {
            return self.clear(job.vehicle);
        }
        let mut stood = BTreeMap::new();
        let old = self.roads.remove(&job.vehicle);
        if let Some(old) = old.filter(|old| old.job.team == job.team) {
            stood = old.stood;
            stood.retain(|o, _| job.obstacles.contains(o));
            if job.obstacles.iter().any(|o| old.job.obstacles.contains(o)) {
                job.since = old.job.since;
            } else {
                self.changes.push(Change::Opened(job.clone()));
            }
        } else {
            self.changes.push(Change::Opened(job.clone()));
        }
        self.roads.insert(job.vehicle, Road { job, stood });
    }

    pub(crate) fn clear(&mut self, vehicle: u16) {
        self.end(vehicle, "released");
    }

    fn end(&mut self, vehicle: u16, reason: &'static str) {
        if self.roads.remove(&vehicle).is_some() {
            self.changes.push(Change::Cleared { vehicle, reason });
        }
    }

    /// Send the squads (see the module's rules), each to the obstacle its
    /// `distance_m` was measured to.
    pub(crate) fn assign(
        &mut self,
        squads: &[Helper],
        standing: impl Fn(u16) -> bool,
        now: Duration,
    ) {
        self.place(squads, standing, |helper, _| helper.distance_m, now);
    }

    /// As `assign`, with each squad's distance to each obstacle.
    fn place(
        &mut self,
        squads: &[Helper],
        standing: impl Fn(u16) -> bool,
        distance: impl Fn(&Helper, u16) -> f64,
        now: Duration,
    ) {
        self.look(standing, now);
        self.follow(squads);
        let teams: BTreeSet<u8> = self.roads.values().map(|r| r.job.team).collect();
        for team in teams {
            let squads: Vec<Helper> = squads.iter().copied().filter(|h| h.team == team).collect();
            let fronts = self.fronts(team);
            // At least one, or a lone squad would never open a road.
            let limit = (squads.len() / SQUADS_PER_WORKING_SQUAD).max(1);
            self.release_surplus(&squads, &fronts, limit);
            self.fill(&squads, &fronts, limit, &distance, now);
        }
    }

    /// The first obstacle still standing on the squad's road.
    pub(crate) fn work_of(&self, squad: u16) -> Option<u16> {
        let held = self.held.get(&squad)?;
        self.work_at(held.vehicle, held.team)
    }

    /// How long the road has been blocked; `None` without a job or once
    /// nothing on it stands.
    pub(crate) fn waited(&self, vehicle: u16, now: Duration) -> Option<Duration> {
        let road = self.roads.get(&vehicle)?;
        road.work()?;
        Some(now.saturating_sub(road.job.since))
    }

    /// What the jobs' squads work now.
    pub(crate) fn worked(&self) -> BTreeSet<u16> {
        self.held.keys().filter_map(|s| self.work_of(*s)).collect()
    }

    /// Whether a squad of `team` works `obstacle` for a job now.
    pub(crate) fn works(&self, team: u8, obstacle: u16) -> bool {
        self.held
            .values()
            .any(|held| held.team == team && self.work_at(held.vehicle, team) == Some(obstacle))
    }

    /// The work on the vehicle's road if it is one of `team`.
    fn work_at(&self, vehicle: u16, team: u8) -> Option<u16> {
        let road = self.roads.get(&vehicle).filter(|r| r.job.team == team)?;
        road.work()
    }

    /// No jobs and nothing left to record.
    pub(crate) fn is_idle(&self) -> bool {
        self.roads.is_empty() && self.changes.is_empty()
    }

    /// See which obstacles stand.
    fn look(&mut self, standing: impl Fn(u16) -> bool, now: Duration) {
        for (&vehicle, road) in &mut self.roads {
            let blocked = road.work().is_some();
            for &obstacle in &road.job.obstacles {
                let stands = standing(obstacle);
                match (road.stood.insert(obstacle, stands), stands) {
                    (Some(true), false) => self.changes.push(Change::Broken { vehicle, obstacle }),
                    (Some(false), true) => {
                        self.changes.push(Change::Repaired { vehicle, obstacle })
                    }
                    _ => {}
                }
            }
            if !blocked && road.work().is_some() {
                road.job.since = now;
            }
        }
    }

    /// Keep each squad with its road. One whose road is open or gone goes on
    /// at the same obstacle for another vehicle, or is free.
    fn follow(&mut self, squads: &[Helper]) {
        let old = std::mem::take(&mut self.held);
        for (squad, mut held) in old {
            let Some(helper) = squads.iter().find(|h| h.squad == squad) else {
                self.changes.push(Change::Released {
                    vehicle: held.vehicle,
                    squad,
                    reason: "unavailable",
                });
                continue;
            };
            let work = |v: u16| self.work_at(v, helper.team);
            if let Some(obstacle) = work(held.vehicle) {
                held.obstacle = obstacle;
            } else if let Some(vehicle) = self
                .by_age(helper.team)
                .into_iter()
                .find(|v| work(*v) == Some(held.obstacle))
            {
                held.vehicle = vehicle;
                self.changes.push(Change::Assigned {
                    vehicle,
                    squad,
                    obstacle: held.obstacle,
                    second: false,
                });
            } else {
                continue;
            }
            self.held.insert(squad, held);
        }
    }

    fn by_age(&self, team: u8) -> Vec<u16> {
        let mut roads: Vec<_> = self
            .roads
            .values()
            .filter(|r| r.job.team == team)
            .map(|r| (r.job.since, r.job.vehicle))
            .collect();
        roads.sort_unstable();
        roads.into_iter().map(|(_, vehicle)| vehicle).collect()
    }

    /// The team's fronts, the one that waits longest first.
    fn fronts(&self, team: u8) -> Vec<Front> {
        let mut fronts: Vec<Front> = Vec::new();
        for vehicle in self.by_age(team) {
            let road = &self.roads[&vehicle];
            let Some(obstacle) = road.work() else {
                continue;
            };
            match fronts.iter_mut().find(|f| f.obstacle == obstacle) {
                Some(front) => front.vehicles.push(vehicle),
                None => fronts.push(Front {
                    obstacle,
                    team,
                    since: road.job.since,
                    vehicles: vec![vehicle],
                }),
            }
        }
        fronts
    }

    /// The squads at a front, in the order they joined.
    fn crew(&self, front: &Front) -> Vec<u16> {
        let mut crew: Vec<_> = self
            .held
            .iter()
            .filter(|(_, held)| front.vehicles.contains(&held.vehicle))
            .map(|(&squad, held)| (held.joined, squad))
            .collect();
        crew.sort_unstable();
        crew.into_iter().map(|(_, squad)| squad).collect()
    }

    fn release(&mut self, squad: u16, reason: &'static str) {
        if let Some(held) = self.held.remove(&squad) {
            self.changes.push(Change::Released {
                vehicle: held.vehicle,
                squad,
                reason,
            });
        }
    }

    /// Let go what the rules no longer allow: more than two squads at one
    /// obstacle, more than `limit` in all (second squads first, then the
    /// youngest jobs'), and players' squads that a free one can relieve.
    fn release_surplus(&mut self, squads: &[Helper], fronts: &[Front], limit: usize) {
        let (mut firsts, mut seconds) = (Vec::new(), Vec::new());
        for front in fronts {
            for (rank, squad) in self.crew(front).into_iter().enumerate() {
                match rank {
                    0 => firsts.push(squad),
                    r if r < SQUADS_PER_OBSTACLE => seconds.push(squad),
                    _ => self.release(squad, "enough"),
                }
            }
        }
        firsts.append(&mut seconds);
        for squad in firsts.drain(limit.min(firsts.len())..) {
            self.release(squad, "enough");
        }
        let led = |squad: u16| squads.iter().any(|h| h.squad == squad && h.human_order);
        let mut relief = squads
            .iter()
            .filter(|h| !h.human_order && !self.held.contains_key(&h.squad))
            .count();
        for squad in firsts {
            if relief > 0 && led(squad) {
                relief -= 1;
                self.release(squad, "relieved");
            }
        }
    }

    /// Every front's first squad, then the second ones that are due.
    fn fill(
        &mut self,
        squads: &[Helper],
        fronts: &[Front],
        limit: usize,
        distance: &impl Fn(&Helper, u16) -> f64,
        now: Duration,
    ) {
        for front in fronts {
            if self.crew(front).is_empty() {
                let squad = self
                    .nearest(squads, front, limit, false, distance)
                    .or_else(|| self.spare(squads, fronts, front, distance))
                    .or_else(|| self.nearest(squads, front, limit, true, distance));
                self.join(squad, front, false);
            }
        }
        for front in fronts {
            if self.crew(front).len() == 1 && now.saturating_sub(front.since) >= SECOND_SQUAD_AFTER
            {
                let squad = self
                    .nearest(squads, front, limit, false, distance)
                    .or_else(|| self.nearest(squads, front, limit, true, distance));
                self.join(squad, front, true);
            }
        }
    }

    /// The nearest squad without a road, while the limit leaves room for one.
    fn nearest(
        &self,
        squads: &[Helper],
        front: &Front,
        limit: usize,
        led: bool,
        distance: &impl Fn(&Helper, u16) -> f64,
    ) -> Option<u16> {
        let working = squads.iter().filter(|h| self.held.contains_key(&h.squad));
        if working.count() >= limit {
            return None;
        }
        let free = squads
            .iter()
            .filter(|h| h.human_order == led && !self.held.contains_key(&h.squad));
        closest(free, front, distance)
    }

    /// The nearest of the other fronts' second squads.
    fn spare(
        &self,
        squads: &[Helper],
        fronts: &[Front],
        front: &Front,
        distance: &impl Fn(&Helper, u16) -> f64,
    ) -> Option<u16> {
        let seconds: Vec<u16> = fronts
            .iter()
            .filter_map(|f| self.crew(f).get(1).copied())
            .collect();
        closest(
            squads.iter().filter(|h| seconds.contains(&h.squad)),
            front,
            distance,
        )
    }

    fn join(&mut self, squad: Option<u16>, front: &Front, second: bool) {
        let Some(squad) = squad else {
            return;
        };
        self.release(squad, "needed_elsewhere");
        // For a vehicle that has no squad of its own yet: once the obstacle
        // falls, each goes on along its own road.
        let taken = |v: &u16| self.held.values().any(|held| held.vehicle == *v);
        let mut vehicles = front.vehicles.iter().copied();
        let vehicle = vehicles.find(|v| !taken(v)).unwrap_or(front.vehicles[0]);
        self.joined += 1;
        self.held.insert(
            squad,
            Held {
                team: front.team,
                vehicle,
                obstacle: front.obstacle,
                joined: self.joined,
            },
        );
        self.changes.push(Change::Assigned {
            vehicle,
            squad,
            obstacle: front.obstacle,
            second,
        });
    }
}

fn closest<'a>(
    squads: impl Iterator<Item = &'a Helper>,
    front: &Front,
    distance: &impl Fn(&Helper, u16) -> f64,
) -> Option<u16> {
    squads
        .filter(|h| h.team == front.team)
        .map(|h| (distance(h, front.obstacle), h.squad))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, squad)| squad)
}

impl<W: Write> Engine<W> {
    /// Bring the breach jobs up to date for this bot tick: end those whose
    /// vehicle or match is gone, see what stands, and send squads. Records
    /// `bot_road_breach` before anything changes.
    pub(super) fn refresh_road_jobs(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if self.bot_registry.director.breach.jobs.is_idle() {
            return Ok(());
        }
        let mut jobs = self.bot_registry.director.breach.jobs.clone();
        for vehicle in jobs.roads.keys().copied().collect::<Vec<_>>() {
            if !self.match_started || self.match_terminal.is_some() {
                jobs.end(vehicle, "match_over");
            } else if let Some(reason) = self.road_vehicle_gone(vehicle) {
                jobs.end(vehicle, reason);
            }
        }
        if !jobs.roads.is_empty() {
            let world = self.objective_world.as_ref();
            let places = std::cell::OnceCell::new();
            jobs.place(
                &self.road_helpers(),
                |o| crate::bot_breach::standing(world.and_then(|w| w.state(o))),
                |helper, obstacle| {
                    let places = places.get_or_init(|| self.squad_places());
                    self.bot_objective_center(obstacle)
                        .zip(places.get(&helper.squad))
                        .map_or(f64::INFINITY, |((a, _), b)| {
                            (f64::from(a[0]) - b[0]).hypot(f64::from(a[2]) - b[2])
                        })
                },
                now,
            );
        }
        // Not when a job is cleared: the next vehicle's may follow at once.
        if jobs.roads.is_empty() {
            jobs.held.clear();
        }
        for change in std::mem::take(&mut jobs.changes) {
            self.record(change.record(now), wall)?;
        }
        self.bot_registry.director.breach.jobs = jobs;
        Ok(())
    }

    /// Why a job's vehicle no longer needs a road: 3 to 5 are the states of a
    /// destroyed one, 8 is a delivered one.
    fn road_vehicle_gone(&self, vehicle: u16) -> Option<&'static str> {
        let vehicle = self.ground_runtime.as_ref()?.get(vehicle)?;
        match vehicle.state {
            8 => Some("delivered"),
            3..=5 => Some("destroyed"),
            _ if vehicle.is_dead() => Some("destroyed"),
            _ => None,
        }
    }

    /// The squads with bots, without those that follow their player's order:
    /// that order comes first (bot_squad_orders), so a job would wait for
    /// them in vain.
    fn road_helpers(&self) -> Vec<Helper> {
        let squads: BTreeMap<u16, u8> = self
            .bot_registry
            .bots
            .values()
            .map(|b| (b.target.squad.squad_index(), b.target.squad.team()))
            .collect();
        let ordered = &self.bot_registry.director.squad_orders.ordered;
        squads
            .into_iter()
            .filter(|(squad, _)| !ordered.contains(squad))
            .map(|(squad, team)| Helper {
                squad,
                team,
                human_order: self.squad_has_held_leader(squad),
                distance_m: f64::INFINITY,
            })
            .collect()
    }

    /// Where each squad's living bots are, on average.
    fn squad_places(&self) -> BTreeMap<u16, [f64; 3]> {
        let mut sums: BTreeMap<u16, ([f64; 3], f64)> = BTreeMap::new();
        for bot in self.bot_registry.bots.values().filter(|b| b.health > 0) {
            if let Some(runtime) = bot.target.runtime {
                let at = runtime.physical_position();
                let sum = sums.entry(bot.target.squad.squad_index()).or_default();
                (0..3).for_each(|axis| sum.0[axis] += at[axis]);
                sum.1 += 1.;
            }
        }
        sums.into_iter()
            .map(|(squad, (sum, n))| (squad, sum.map(|v| v / n)))
            .collect()
    }
}

/// The size of the areas that share one search.
const START_AREA_M: f64 = 8.;
const GOAL_AREA_M: f64 = 4.;
/// Bots may stand this deep in a queue before a gate.
const SPOTS_PER_WAY: usize = 24;
/// Ways remembered at once; more are forgotten together.
const WAYS: usize = 512;

/// A start and a goal area.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Trip([i32; 6]);
impl Trip {
    pub(crate) fn new(here: [f64; 3], goal: [f64; 3]) -> Self {
        let area = |at: f64, size: f64| (at / size).floor() as i32;
        Self([
            area(here[0], START_AREA_M),
            area(here[1], GOAL_AREA_M),
            area(here[2], START_AREA_M),
            area(goal[0], GOAL_AREA_M),
            area(goal[1], GOAL_AREA_M),
            area(goal[2], GOAL_AREA_M),
        ])
    }
}

/// Where the ground ends on the way to a place that can't be reached: spots
/// for a queue, the farthest first.
#[derive(Clone, Debug, Default)]
pub(crate) struct Way(Arc<[[f64; 3]]>);
impl Way {
    /// Along the walking route from `here` that ends nearest to `goal`.
    pub(crate) fn towards(
        mesh: &crate::navmesh::NavMesh,
        here: [f64; 3],
        goal: [f64; 3],
        spacing_m: f64,
    ) -> Self {
        let Ok(route) = mesh.route(here, goal, 0.75) else {
            return Self::default();
        };
        let mut points = route.waypoints.iter().rev().copied();
        let Some(mut at) = points.next() else {
            return Self::default();
        };
        let mut spots = vec![at];
        let mut due = spacing_m;
        for next in points {
            let length = flat(at, next);
            let mut along = due;
            while along <= length && spots.len() < SPOTS_PER_WAY {
                let t = along / length;
                spots.push(std::array::from_fn(|i| at[i] + (next[i] - at[i]) * t));
                along += spacing_m;
            }
            due = along - length;
            at = next;
        }
        Self(spots.into())
    }

    /// The first free spot that is worth the walk from `here`.
    pub(crate) fn spot(
        &self,
        here: [f64; 3],
        goal: [f64; 3],
        free: impl Fn([f64; 3]) -> bool,
    ) -> Option<[f64; 3]> {
        self.0
            .iter()
            .copied()
            .filter(|&spot| {
                flat(spot, goal) + crate::bot_objectives::APPROACH_GAIN_M <= flat(here, goal)
            })
            .find(|&spot| free(spot))
    }
}
fn flat(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// The trips a job's supporters could not make past the gates that stand now.
/// A search that fails looks at all the ground there is, so each is made once
/// and forgotten when the gates change.
#[derive(Default)]
pub(crate) struct Reach {
    gates: Option<(u64, u32)>,
    /// Goes up whenever the gates change.
    turn: u32,
    /// With the way that comes nearest, once it has been looked for.
    shut: BTreeMap<Trip, Option<Way>>,
}
impl Reach {
    /// The gates that stand now; returns which turn of them this is.
    pub(crate) fn see(&mut self, gates: Option<(u64, u32)>) -> u32 {
        if self.gates != gates {
            self.gates = gates;
            self.turn = self.turn.wrapping_add(1);
            self.shut.clear();
        }
        self.turn
    }
    pub(crate) fn get(&self, trip: Trip) -> Option<Option<Way>> {
        self.shut.get(&trip).cloned()
    }
    pub(crate) fn keep(&mut self, trip: Trip, way: Option<Way>) {
        if self.shut.len() >= WAYS {
            self.shut.clear();
        }
        self.shut.insert(trip, way);
    }
}

#[cfg(test)]
#[path = "bot_road_breach_tests.rs"]
mod tests;
