//! Breach jobs: squads that open an Escort's road and keep it open.
//!
//! Specified in docs/bot-breach-order.md ("Jobs for a road"). A job names the
//! structures that must be destroyed on one vehicle's road, in road order.
//! It works beside the lanes' plan (bot_breach), which passes a defence by
//! after a while and never comes back to one that was repaired. A job reads
//! the live state, has no give-up time and ends only with its vehicle, the
//! match, or a call that clears it.
//!
//! - A job has one squad at once and a second one once it is 90 s old and the
//!   road still blocked: the nearest squad without another job, a squad led
//!   by a player only when there is no other. Two jobs share a squad only
//!   while every squad of the team has one.
//! - A job's squads work the first obstacle that stands. Once none does they
//!   are free, until one is repaired.
//! - A squad keeps its job until then, unless it has no bots left, its leader
//!   gives an order, or it is a player's (or shared) and another gets free.
//!
//! Each bot tick is O(jobs x (obstacles + squads)); without jobs it is one
//! comparison.
#![cfg_attr(not(test), allow(dead_code))] // Set by the Escort crews, which come next.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// How long a road may stay blocked before a second squad joins.
const SECOND_SQUAD_AFTER: Duration = Duration::from_secs(90);
const SQUADS_PER_JOB: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Job {
    pub vehicle: u16,
    pub team: u8,
    /// What must be destroyed, in road order.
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
        obstacle: Option<u16>,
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
    /// In the order they joined.
    squads: Vec<u16>,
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

#[derive(Clone, Default)]
pub(crate) struct Jobs {
    roads: BTreeMap<u16, Road>,
    /// Not recorded yet.
    changes: Vec<Change>,
}
impl Jobs {
    /// Add or replace the job for a vehicle; keeps `since` while any of its
    /// obstacles is the same.
    pub(crate) fn set(&mut self, mut job: Job) {
        let mut road = match self.roads.remove(&job.vehicle) {
            Some(road) if road.job.team == job.team => road,
            _ => Road {
                job: Job {
                    obstacles: Vec::new(),
                    ..job
                },
                squads: Vec::new(),
                stood: BTreeMap::new(),
            },
        };
        if job.obstacles.iter().any(|o| road.job.obstacles.contains(o)) {
            job.since = road.job.since;
        } else {
            self.changes.push(Change::Opened(job.clone()));
        }
        road.stood.retain(|o, _| job.obstacles.contains(o));
        road.job = job;
        self.roads.insert(road.job.vehicle, road);
    }

    pub(crate) fn clear(&mut self, vehicle: u16) {
        self.end(vehicle, "released");
    }

    fn end(&mut self, vehicle: u16, reason: &'static str) {
        if self.roads.remove(&vehicle).is_some() {
            self.changes.push(Change::Cleared { vehicle, reason });
        }
    }

    /// One squad per job, a second after 90 s; squads led by a player only if
    /// no other is left. Takes the same steps as `refresh_road_jobs`, which
    /// measures the distances for each job.
    pub(crate) fn assign(
        &mut self,
        squads: &[Helper],
        standing: impl Fn(u16) -> bool,
        now: Duration,
    ) {
        self.review(squads, standing, now);
        for vehicle in self.wanting(now) {
            self.take(vehicle, squads);
        }
    }

    /// The first obstacle still standing on the squad's road.
    pub(crate) fn work_of(&self, squad: u16) -> Option<u16> {
        self.roads
            .values()
            .filter(|r| r.squads.contains(&squad))
            .filter_map(|r| Some((r.job.since, r.work()?)))
            .min_by_key(|(since, _)| *since)
            .map(|(_, obstacle)| obstacle)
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
        self.roads
            .values()
            .filter(|r| !r.squads.is_empty())
            .filter_map(Road::work)
            .collect()
    }

    /// No jobs and nothing left to record.
    pub(crate) fn is_idle(&self) -> bool {
        self.roads.is_empty() && self.changes.is_empty()
    }

    fn has_job(&self, squad: u16) -> bool {
        self.roads.values().any(|r| r.squads.contains(&squad))
    }

    /// See which obstacles stand, and let go the squads that no longer fit.
    fn review(&mut self, squads: &[Helper], standing: impl Fn(u16) -> bool, now: Duration) {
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
            if road.work().is_none() {
                road.squads.clear();
            } else if !blocked {
                road.job.since = now;
            }
            let team = road.job.team;
            let changes = &mut self.changes;
            road.squads.retain(|&squad| {
                let here = squads.iter().any(|h| h.squad == squad && h.team == team);
                if !here {
                    changes.push(Change::Released {
                        vehicle,
                        squad,
                        reason: "unavailable",
                    });
                }
                here
            });
        }
        // A player's squad, or one with two jobs, makes room for a free one.
        let mut free: Vec<&Helper> = squads.iter().filter(|h| !self.has_job(h.squad)).collect();
        let mut busy: BTreeSet<u16> = BTreeSet::new();
        for vehicle in self.by_age() {
            let road = self.roads.get_mut(&vehicle).unwrap();
            let team = road.job.team;
            let changes = &mut self.changes;
            road.squads.retain(|&squad| {
                let shared = !busy.insert(squad);
                let player = squads.iter().any(|h| h.squad == squad && h.human_order);
                let relief = free
                    .iter()
                    .position(|h| h.team == team && (shared || (player && !h.human_order)));
                if let Some(i) = relief {
                    free.remove(i);
                    changes.push(Change::Released {
                        vehicle,
                        squad,
                        reason: "relieved",
                    });
                }
                relief.is_none()
            });
        }
    }

    fn by_age(&self) -> Vec<u16> {
        let mut roads: Vec<_> = self
            .roads
            .values()
            .map(|r| (r.job.since, r.job.vehicle))
            .collect();
        roads.sort_unstable();
        roads.into_iter().map(|(_, vehicle)| vehicle).collect()
    }

    /// The jobs that want a squad now, one entry per squad: every job's first
    /// before any job's second, the oldest job first.
    fn wanting(&self, now: Duration) -> Vec<u16> {
        let blocked: Vec<u16> = self
            .by_age()
            .into_iter()
            .filter(|v| self.roads[v].work().is_some())
            .collect();
        let first = blocked.iter().filter(|v| self.roads[v].squads.is_empty());
        let second = blocked.iter().filter(|v| {
            let road = &self.roads[v];
            road.squads.len() < SQUADS_PER_JOB
                && now.saturating_sub(road.job.since) >= SECOND_SQUAD_AFTER
        });
        first.chain(second).copied().collect()
    }

    /// Give a job the best squad there is.
    fn take(&mut self, vehicle: u16, squads: &[Helper]) {
        let Some(road) = self.roads.get(&vehicle) else {
            return;
        };
        let second = !road.squads.is_empty();
        let best = squads
            .iter()
            .filter(|h| h.team == road.job.team && !road.squads.contains(&h.squad))
            .map(|h| (self.has_job(h.squad), h))
            // A second squad that has another road to open is no help.
            .filter(|(busy, _)| !(second && *busy))
            .min_by(|(a_busy, a), (b_busy, b)| {
                (a_busy, a.human_order)
                    .cmp(&(b_busy, b.human_order))
                    .then(a.distance_m.total_cmp(&b.distance_m))
                    .then(a.squad.cmp(&b.squad))
            })
            .map(|(_, h)| h.squad);
        if let Some(squad) = best {
            let road = self.roads.get_mut(&vehicle).unwrap();
            road.squads.push(squad);
            let obstacle = road.work();
            self.changes.push(Change::Assigned {
                vehicle,
                squad,
                obstacle,
                second,
            });
        }
    }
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
        for vehicle in jobs.by_age() {
            if !self.match_started || self.match_terminal.is_some() {
                jobs.end(vehicle, "match_over");
            } else if let Some(reason) = self.road_vehicle_gone(vehicle) {
                jobs.end(vehicle, reason);
            }
        }
        if !jobs.roads.is_empty() {
            let world = self.objective_world.as_ref();
            let mut helpers = self.road_helpers();
            jobs.review(
                &helpers,
                |o| crate::bot_breach::standing(world.and_then(|w| w.state(o))),
                now,
            );
            let wanting = jobs.wanting(now);
            if !wanting.is_empty() {
                let places = self.squad_places();
                for vehicle in wanting {
                    let at = jobs.roads[&vehicle]
                        .work()
                        .and_then(|o| self.bot_objective_center(o))
                        .map(|(at, _)| at.map(f64::from));
                    for helper in &mut helpers {
                        helper.distance_m = at
                            .zip(places.get(&helper.squad))
                            .map_or(f64::INFINITY, |(a, b)| (a[0] - b[0]).hypot(a[2] - b[2]));
                    }
                    jobs.take(vehicle, &helpers);
                }
            }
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

#[cfg(test)]
#[path = "bot_road_breach_tests.rs"]
mod tests;
