//! Bot lives follow their squad's currently active spawn set.
//!
//! Objective progression (Sabotage forward insertions), Domination spawn
//! effects and Acquisition spawn changes all move a squad's runtime spawn
//! choices in the world's spawn catalog. Humans respawn at their squad's
//! current point; this module applies the same rules to population bots.
//!
//! Policy, evaluated whenever a bot life starts (population allocation and
//! every respawn wave), deterministic for identical world state:
//!
//! 1. The squad's current spawn (a human member's shared squad spawn, else the
//!    runtime default) once it differs from the squad's authored default.
//!    While it is still the authored default the bot keeps its population
//!    source spawn, so match starts are unchanged.
//! 2. Other points the squad gained at runtime, most recently added first.
//! 3. The bot's population source spawn.
//! 4. The squad's remaining authored points in authored order.
//!
//! Only points the squad may use now, that are active and whose arrival a
//! server-simulated body can take (insertion, alternate, on-foot, parachute)
//! are considered; seat, vehicle, helicopter and unsupported points are not.
//! The source spawn always uses the bot's own population slot, waiting while a
//! body occupies it exactly as before. Any other point uses a cached list of
//! grounded, collision-covered placements whose navmesh component a complete
//! route from the bot's population slot reaches; the first placement no
//! body occupies wins, else the next point is tried. A point without such a
//! placement is skipped and reported once with its reason. When nothing else
//! qualifies the population slot is the fallback.
//!
//! With a navmesh, a squad that defends the objective it works on now
//! (`bot_squad_current_objective`), or works on one other than its lane
//! objective (its human leader's FRAGO, or the nearest objective of its team
//! once its lane is exhausted), instead ranks every point it may use now,
//! including an operational hospital of its side and a natively routed field
//! hospital, toward that objective. Forward spawns (such a hospital, a point
//! the squad gained at runtime, or its runtime default once the mode moved
//! it) come first whenever they route there, then the squad's other points;
//! within each group the shorter navmesh route goes first. Points that do not
//! route there are skipped, near-equal points are spread per bot, and the
//! population slot is the last fallback. When no point routes to that
//! objective a defended lane objective is tried, then the order above. With
//! `squad_orders.spawn_at_current_objective` off only defending squads (whose
//! lane objective their own team owns) rank, toward their lane objective.
//!
//! Routes respect the structures standing now, so every cached qualification
//! is dropped when the navmesh installs gates for a new structure snapshot.
//!
//! Parachute points: the server has no airborne descent model for bot bodies.
//! Bots arrive landed on the first supporting surface below each authored drop
//! line position (the same line human parachutists are spaced along), then on
//! a small ring around the first landing.
use super::*;

const RING_GRID_M: f64 = 1.0;
const RING_RADIUS_STEPS: i32 = 3;
const PARACHUTE_RING_RADIUS_STEPS: i32 = 2;
const PARACHUTE_GROUND_SEARCH_M: f64 = 400.0;
const AUTHORED_GROUND_SEARCH_M: f64 = 3.0;
const ROUTE_ATTEMPTS: usize = 4;
const MIN_SEPARATION_M: f64 = 0.71;
/// Squads spread over points whose route to their objective is within
/// this distance of the shortest one.
const FORWARD_SPREAD_M: f64 = 20.0;
/// A spawn route ends within this distance of the objective centre.
const LANE_GOAL_RADIUS_M: f64 = 5.0;
const HOSPITAL_RING_RADIUS_STEPS: i32 = 1;
/// Field hospitals have no exit data; bots stand within this many 1 m rings
/// of the authored point, on ground the navmesh routes to the lane from.
const FIELD_HOSPITAL_RING_RADIUS_STEPS: i32 = 6;
/// A human spawning at an on-foot point (insertion, alternate or on-foot
/// kind) stands exactly on its authored position, and its client does not
/// step aside from a body already there. While a side has a human, its bots
/// start at least this far (horizontally) from every such point: one body
/// width and a little more, so a bot and a human never start inside each
/// other and stay stuck there.
pub(crate) const HUMAN_SPAWN_CLEARANCE_M: f64 = 0.75;
/// A point on another floor (more than this above or below) is clear.
const HUMAN_SPAWN_CLEARANCE_HEIGHT_M: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arrival {
    PopulationSlot,
    AuthoredPoint,
    ParachuteLanding,
    /// Outside an operational Domination hospital, at its authored exits.
    HospitalExit,
    /// On foot beside a standing Acquisition field hospital the squad is
    /// natively routed to.
    FieldHospital,
}
impl Arrival {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::PopulationSlot => "population_slot",
            Self::AuthoredPoint => "authored_point",
            Self::ParachuteLanding => "parachute_landing",
            Self::HospitalExit => "hospital_exit",
            Self::FieldHospital => "field_hospital",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LifeSpawn {
    pub position: replication::CharacterPosition,
    /// The point used; `None` for a population slot without a source binding.
    pub spawn_point: Option<u16>,
    pub arrival: Arrival,
    /// The objective the point was ranked toward and the route length from
    /// the point to it, when the life was ranked by route.
    pub objective: Option<(u16, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LifeSpawnChoice {
    Spawn(LifeSpawn),
    /// The population slot is the choice and a body occupies it.
    Wait,
}

#[derive(Clone, Debug)]
pub(crate) struct QualifiedPoint {
    positions: Vec<replication::CharacterPosition>,
    arrival: Arrival,
}

/// Points in the order a bot life tries them: placements, arrival and the
/// route length to the ranked objective (`None` for the unranked fallback).
type RankedOrder = Vec<(
    u16,
    Vec<replication::CharacterPosition>,
    Arrival,
    Option<f64>,
)>;

/// A spawn point proven to route to the objective a squad is ranked toward.
#[derive(Clone, Debug)]
pub(crate) struct LaneSpawn {
    /// Placements in the routed navmesh component; empty for the bot's own
    /// population slot, which always arrives at its slot.
    qualified: QualifiedPoint,
    route_m: f64,
}

fn point(p: replication::CharacterPosition) -> [f64; 3] {
    [f64::from(p.x), f64::from(p.y), f64::from(p.z)]
}

/// A queued spawn route is not answered yet. The point is skipped for this
/// life and neither cached nor reported.
pub(crate) const SPAWN_ROUTE_PENDING: &str = "bot_spawn_route_pending";
const SPAWN_ROUTE_PREFETCH_INTERVAL: Duration = Duration::from_secs(1);
/// How often a qualification from earlier structure gates is routed again
/// (`refresh_spawn_route_caches`).
const REVALIDATE_INTERVAL: Duration = Duration::from_secs(15);
/// Spawn points whose placements one prefetch pass may probe. Probing a point
/// costs a few milliseconds (a parachute point's drop line searches 400 m
/// down per jumper), so a pass that meets more uncached points stops there and
/// resumes on the next tick instead of building every point's placements in
/// one tick. A work count rather than a clock keeps simulations deterministic.
pub(crate) const SPAWN_PREFETCH_PROBES_PER_TICK: usize = 2;

type Candidates = (Vec<replication::CharacterPosition>, Arrival);

/// Placements per spawn point for one collision world (see
/// `bot_spawn_candidates`).
#[derive(Default)]
pub(crate) struct CandidateCache {
    world: Option<String>,
    points: std::collections::BTreeMap<u16, Result<Candidates, &'static str>>,
    /// Points probed (cache misses) since the counter was last read.
    pub(crate) probes: usize,
}

/// Which cache a spawn-route job fills: a defender lane spawn (point, lane
/// objective, population slot) or a point qualification (point, source spawn).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SpawnRouteKey {
    Lane(u16, u16, bool),
    Point(u16, u16),
}

#[derive(Clone, Copy, Debug)]
enum SpawnRouteKind {
    /// From a placement to the lane objective.
    Lane { goal: [f64; 3], slot: bool },
    /// From the bot's population slot to a placement.
    Point { home: [f64; 3] },
}

/// Everything a qualification needs that is not the world itself: navmesh
/// routes only, so it can run on another thread.
pub(crate) struct SpawnRouteJob {
    mesh: std::sync::Arc<navmesh::NavMesh>,
    rules: Option<fall_damage::Rules>,
    candidates: Vec<replication::CharacterPosition>,
    arrival: Arrival,
    kind: SpawnRouteKind,
    #[cfg(test)]
    delay: Option<Duration>,
}

pub(crate) enum SpawnRouteResult {
    Lane(Result<LaneSpawn, &'static str>),
    Point(Result<QualifiedPoint, &'static str>),
}

struct SpawnRouteAnswer {
    key: SpawnRouteKey,
    mesh: std::sync::Arc<navmesh::NavMesh>,
    gates: Option<(u64, u32)>,
    result: SpawnRouteResult,
}

impl SpawnRouteJob {
    /// One complete route proves the point: for a lane, from a placement to
    /// near the objective (a planted charge's console may wall off the
    /// objective's own point); for a point, from the population slot to a
    /// placement (spawns are often left through one-way drops, so the reverse
    /// direction is not required). At most `ROUTE_ATTEMPTS` placements on the
    /// navmesh are tried.
    fn run(self) -> SpawnRouteResult {
        #[cfg(test)]
        if let Some(delay) = self.delay {
            std::thread::sleep(delay);
        }
        let mesh = &*self.mesh;
        let mut routed = None;
        let mut attempts = 0;
        let mut last = "bot_spawn_navmesh_uncovered";
        for &candidate in &self.candidates {
            let Ok(component) = mesh.component_id(point(candidate)) else {
                continue;
            };
            if attempts == ROUTE_ATTEMPTS {
                break;
            }
            attempts += 1;
            let (route, incomplete) = match self.kind {
                SpawnRouteKind::Lane { goal, .. } => (
                    spawn_route(
                        mesh,
                        self.rules.as_ref(),
                        point(candidate),
                        goal,
                        LANE_GOAL_RADIUS_M,
                        true,
                    ),
                    "bot_lane_route_incomplete",
                ),
                SpawnRouteKind::Point { home } => (
                    spawn_route(
                        mesh,
                        self.rules.as_ref(),
                        home,
                        point(candidate),
                        0.5,
                        false,
                    ),
                    "bot_spawn_navmesh_disconnected",
                ),
            };
            match route {
                Ok(route) if route.status == navmesh::Status::Complete => {
                    routed = Some((component, route.length_m));
                    break;
                }
                Ok(_) => last = incomplete,
                Err(reason) => last = reason,
            }
        }
        let routed = routed.ok_or(last);
        match self.kind {
            SpawnRouteKind::Lane { slot, .. } => {
                SpawnRouteResult::Lane(routed.map(|(component, route_m)| {
                    let positions = if slot {
                        Vec::new()
                    } else {
                        separated(mesh, self.candidates, component)
                    };
                    LaneSpawn {
                        qualified: QualifiedPoint {
                            positions,
                            arrival: self.arrival,
                        },
                        route_m,
                    }
                }))
            }
            SpawnRouteKind::Point { .. } => {
                SpawnRouteResult::Point(routed.map(|(component, _)| QualifiedPoint {
                    positions: separated(mesh, self.candidates, component),
                    arrival: self.arrival,
                }))
            }
        }
    }
}

fn spawn_route(
    mesh: &navmesh::NavMesh,
    rules: Option<&fall_damage::Rules>,
    from: [f64; 3],
    to: [f64; 3],
    radius: f64,
    beside: bool,
) -> Result<navmesh::Route, &'static str> {
    if let Some(rules) = rules {
        if beside {
            mesh.route_with_drops_beside(from, to, radius, rules, 400)
        } else {
            mesh.route_with_drops(from, to, radius, rules, 400)
        }
        .map_err(|e| e.0)
    } else if mesh.artifact().drop_links.is_empty() {
        mesh.route_to(from, to, radius, beside).map_err(|e| e.0)
    } else {
        Err("bot_navmesh_fall_rules_required")
    }
}

/// Spawn-route qualification off the world tick. A qualification that fails
/// can search the whole navmesh once per placement (a lane wall-off on a
/// large map costs tens of milliseconds per attempt), and a side's first wave
/// asks for dozens at once; inline, that held the world for seconds. Jobs run
/// one at a time on a worker thread and answer on a later tick.
/// A queued job with the structure gates its caller's caches hold.
type QueuedSpawnRoute = (SpawnRouteKey, Option<(u64, u32)>, SpawnRouteJob);

pub(crate) struct SpawnRoutes {
    /// Run jobs on the calling thread (unit tests, unchanged expectations).
    pub(crate) inline: bool,
    /// Headless simulation: queue as live, but wait for the answers before
    /// the next tick so runs stay deterministic.
    pub(crate) blocking: bool,
    pub(super) pending: std::collections::BTreeSet<SpawnRouteKey>,
    pub(super) last_prefetch: Option<Duration>,
    /// The last prefetch pass stopped at its probe budget; the next tick
    /// continues it without waiting for the interval.
    pub(super) prefetch_resume: bool,
    jobs: Option<std::sync::mpsc::Sender<QueuedSpawnRoute>>,
    answers: Option<std::sync::mpsc::Receiver<SpawnRouteAnswer>>,
    held: Vec<SpawnRouteAnswer>,
    #[cfg(test)]
    pub(crate) test_delay: Option<Duration>,
}
// Not derived: unit tests route inline by default (`cfg!(test)`).
#[allow(clippy::derivable_impls)]
impl Default for SpawnRoutes {
    fn default() -> Self {
        Self {
            inline: cfg!(test),
            blocking: false,
            pending: Default::default(),
            last_prefetch: None,
            prefetch_resume: false,
            jobs: None,
            answers: None,
            held: Vec::new(),
            #[cfg(test)]
            test_delay: None,
        }
    }
}
impl SpawnRoutes {
    /// Queue a job; give it back when no worker thread can take it.
    fn queue(
        &mut self,
        key: SpawnRouteKey,
        gates: Option<(u64, u32)>,
        job: SpawnRouteJob,
    ) -> Result<(), Box<SpawnRouteJob>> {
        if self.jobs.is_none() {
            let (jobs, inbox) = std::sync::mpsc::channel::<QueuedSpawnRoute>();
            let (outbox, answers) = std::sync::mpsc::channel();
            let worker = std::thread::Builder::new()
                .name("bot-spawn-routes".into())
                .spawn(move || {
                    crate::navmesh::lower_worker_priority();
                    for (key, gates, job) in inbox {
                        let mesh = job.mesh.clone();
                        let result = job.run();
                        if outbox
                            .send(SpawnRouteAnswer {
                                key,
                                mesh,
                                gates,
                                result,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                });
            if worker.is_err() {
                return Err(Box::new(job));
            }
            self.jobs = Some(jobs);
            self.answers = Some(answers);
        }
        let sender = self.jobs.as_ref().expect("started");
        match sender.send((key, gates, job)) {
            Ok(()) => {
                self.pending.insert(key);
                Ok(())
            }
            Err(std::sync::mpsc::SendError((_, _, job))) => {
                self.jobs = None;
                self.answers = None;
                Err(Box::new(job))
            }
        }
    }
    fn answered(&mut self) -> Vec<SpawnRouteAnswer> {
        let mut answers = std::mem::take(&mut self.held);
        if let Some(receiver) = &self.answers {
            answers.extend(receiver.try_iter());
        }
        answers
    }
    fn wait_for_pending(&mut self) {
        let Some(receiver) = &self.answers else {
            return;
        };
        while self
            .pending
            .iter()
            .any(|key| !self.held.iter().any(|answer| answer.key == *key))
        {
            match receiver.recv() {
                Ok(answer) => self.held.push(answer),
                Err(_) => break,
            }
        }
    }
    /// Drop every queued key; answers still in flight are discarded.
    pub(crate) fn forget(&mut self) {
        self.pending.clear();
        self.held.clear();
        self.last_prefetch = None;
        self.prefetch_resume = false;
    }
}

fn ring(radius_steps: i32) -> impl Iterator<Item = [f64; 2]> {
    (1..=radius_steps).flat_map(|radius| {
        (-radius..=radius).flat_map(move |x| {
            (-radius..=radius)
                .filter(move |z| x.abs().max(z.abs()) == radius)
                .map(move |z| [f64::from(x) * RING_GRID_M, f64::from(z) * RING_GRID_M])
        })
    })
}

impl<W: Write> Engine<W> {
    /// The team of squad `squad` in this world (a third team's squads are
    /// 32..48), or `None` for a squad the world does not have.
    pub(crate) fn bot_squad_team(&self, squad: u16) -> Option<u8> {
        replication::SquadAddress::from_index_for_teams(self.team_count(), squad)
            .ok()
            .map(|s| s.team())
    }

    /// Fixed-region populations keep their bound slots; every other
    /// population with spawn-bound slots follows the active spawn set.
    fn bot_population_follows_active_spawns(&self) -> bool {
        self.bot_registry
            .config
            .as_ref()
            .is_some_and(|c| c.regional_team.is_none() && c.regional_collision.is_none())
    }

    /// Ordered usable points for one bot life (policy steps 1-4).
    pub(crate) fn bot_spawn_order(&self, squad: u16, home: u16) -> Vec<u16> {
        let Some(catalog) = &self.spawn_catalog else {
            return Vec::new();
        };
        let authored_default = catalog
            .selected_squad(squad)
            .map(|binding| catalog.locally_selectable(squad, binding.default_spawn));
        let preferred = self
            .squad_spawn_for(squad)
            .map(|current| catalog.locally_selectable(squad, current))
            .filter(|&current| Some(current) != authored_default)
            .unwrap_or(home);
        let mut order = vec![preferred];
        order.extend(catalog.runtime_added_points(squad));
        order.push(home);
        if let Some(binding) = catalog.selected_squad(squad) {
            order.extend(binding.available.iter().copied());
        }
        let mut seen = std::collections::BTreeSet::new();
        order.retain(|&index| seen.insert(index));
        order.retain(|&index| catalog.bot_arrival_point(squad, index).is_some());
        order
    }

    /// The squad's lane objective and its centre when the squad's team owns
    /// it, i.e. the squad's bots defend it now. Before the objective world
    /// assigns lanes (a population placed before the match starts) the
    /// squad's authored initial assignment stands in.
    pub(crate) fn bot_defended_lane(&self, squad: u16) -> Option<(u16, [f64; 3])> {
        let team = self.bot_squad_team(squad)?;
        let lane = self.bot_squad_lane(squad).or_else(|| {
            self.initial_objective_index(squad)
                .ok()
                .filter(|&index| index != u16::MAX)
        })?;
        let (center, owner) = self.bot_objective_center(lane)?;
        (owner == team).then(|| (lane, center.map(f64::from)))
    }

    fn bot_spawn_at_current_objective(&self) -> bool {
        self.bot_registry
            .config
            .as_ref()
            .is_none_or(|c| c.squad_orders.spawn_at_current_objective)
    }

    /// The objectives a squad's bot lives are ranked toward, in order, each
    /// with its centre. The objective the squad works on now (its human
    /// leader's FRAGO, else its lane, else the nearest objective of its team)
    /// comes first when the squad defends it or it is not the squad's lane
    /// objective. Its lane objective (the lane defence it breaks first, see
    /// bot_breach) and the mode's own lane objective follow when the squad
    /// defends them, for when no point routes to the ones before. Before lanes
    /// exist the authored initial assignment stands in. An attacking squad on
    /// its lane gets none and keeps the active-spawn order. With
    /// `spawn_at_current_objective` off, only a defended lane is ranked
    /// toward, as before.
    pub(crate) fn bot_spawn_goals(&self, squad: u16) -> Vec<(u16, [f64; 3])> {
        if !self.bot_spawn_at_current_objective() {
            return self.bot_defended_lane(squad).into_iter().collect();
        }
        let Some(team) = self.bot_squad_team(squad) else {
            return Vec::new();
        };
        let lane = self.bot_squad_lane(squad).or_else(|| {
            self.initial_objective_index(squad)
                .ok()
                .filter(|&index| index != u16::MAX)
        });
        let current = self.bot_squad_current_objective(squad).or(lane);
        let mut goals: Vec<(u16, [f64; 3])> = Vec::new();
        for (objective, off_lane) in [
            (current, current != lane),
            (lane, false),
            (self.bot_mode_lane(squad), false),
        ] {
            let Some(objective) = objective else {
                continue;
            };
            if goals.iter().any(|goal| goal.0 == objective) {
                continue;
            }
            if let Some((center, owner)) = self.bot_objective_center(objective)
                && (off_lane || owner == team)
            {
                goals.push((objective, center.map(f64::from)));
            }
        }
        goals
    }

    /// An operational Domination hospital of the squad's own side that the
    /// squad may spawn at now (its point is linked and active).
    fn bot_hospital_point(&self, squad: u16, index: u16) -> bool {
        let Some(catalog) = &self.spawn_catalog else {
            return false;
        };
        let Some(team) = self.bot_squad_team(squad) else {
            return false;
        };
        let Some(faction) = self.match_profile().faction_of(team) else {
            return false;
        };
        catalog
            .available_for_squad(squad)
            .is_some_and(|points| points.contains(&index))
            && catalog.point_active(index)
            && catalog
                .point(index)
                .is_some_and(|p| matches!(p.kind, spawn_catalog::SpawnKind::BunkerPassenger))
            && self
                .bunker_world
                .as_ref()
                .and_then(|world| world.hospital_at_spawn(index))
                .is_some_and(|h| h.operational && h.team == team && h.faction == faction)
    }

    /// The shared squad spawn a human member of the squad leads with, once it
    /// differs from the squad's authored default.
    fn bot_led_squad_spawn(&self, squad: u16) -> Option<u16> {
        let catalog = self.spawn_catalog.as_ref()?;
        let current = self
            .peers
            .values()
            .chain(self.active.iter())
            .filter(|a| a.squad_catalog.squad_index() == squad)
            .min_by_key(|a| a.reservation.player)?
            .squad_spawn;
        let current = catalog.locally_selectable(squad, current);
        let authored = catalog
            .selected_squad(squad)
            .map(|binding| catalog.locally_selectable(squad, binding.default_spawn));
        (Some(current) != authored).then_some(current)
    }

    /// Whether a bot of `team` starting at `at` would stand on a point
    /// where a human of its side spawns (see `HUMAN_SPAWN_CLEARANCE_M`).
    /// A side without a human keeps every spot.
    pub(crate) fn on_human_spawn_point(
        &self,
        team: u8,
        at: replication::CharacterPosition,
    ) -> bool {
        if !self
            .active
            .iter()
            .chain(self.peers.values())
            .any(|human| human.team() == team)
        {
            return false;
        }
        self.spawn_catalog.as_ref().is_some_and(|catalog| {
            catalog.map_pool().locations.iter().any(|point| {
                matches!(
                    point.kind,
                    spawn_catalog::SpawnKind::Insertion
                        | spawn_catalog::SpawnKind::Alternate
                        | spawn_catalog::SpawnKind::OnFoot
                ) && f64::from(point.position.x - at.x).hypot(f64::from(point.position.z - at.z))
                    < HUMAN_SPAWN_CLEARANCE_M
                    && f64::from(point.position.y - at.y).abs() < HUMAN_SPAWN_CLEARANCE_HEIGHT_M
            })
        })
    }

    /// A bot's own population slot, or Wait while a body stands on it. A
    /// slot on a human spawn point gives way to the nearest free supported
    /// spot beside it, if any. A fixed-region population keeps its slot,
    /// which is bound to its source point by design.
    fn bot_slot_choice(
        &self,
        actor: u16,
        team: u8,
        bound: &crate::bot_registry::BotSlot,
        actors: &crate::actor_collision::ActorGrid,
    ) -> Result<LifeSpawnChoice, &'static str> {
        if actors.occupied(actor, point(bound.position), actors.probe())? {
            return Ok(LifeSpawnChoice::Wait);
        }
        let mut position = bound.position;
        if self.bot_population_follows_active_spawns() && self.on_human_spawn_point(team, position)
        {
            let body = self.bot_movement_body();
            let beside: Vec<_> = ring(RING_RADIUS_STEPS)
                .filter_map(|[dx, dz]| {
                    let raw = replication::CharacterPosition {
                        x: (f64::from(bound.position.x) + dx) as f32,
                        y: bound.position.y,
                        z: (f64::from(bound.position.z) + dz) as f32,
                    };
                    crate::bot_objectives::supported_interval(
                        self.collision_world.as_ref(),
                        self.map_name(),
                        raw,
                        1.5,
                        AUTHORED_GROUND_SEARCH_M,
                        body,
                    )
                    .ok()
                })
                .collect();
            if let Some(free) = self.free_bot_placement(actor, team, &beside, actors)? {
                position = free;
            }
        }
        Ok(LifeSpawnChoice::Spawn(LifeSpawn {
            position,
            spawn_point: bound.source_spawn,
            arrival: Arrival::PopulationSlot,
            objective: None,
        }))
    }

    /// Where a bot life in `squad`, bound to population `slot`, starts now.
    /// `actor` is the bot's own object index (excluded from occupancy).
    pub(crate) fn choose_bot_life_spawn(
        &mut self,
        actor: u16,
        squad: u16,
        slot: usize,
        actors: &crate::actor_collision::ActorGrid,
        receipts: &mut Vec<Value>,
    ) -> Result<LifeSpawnChoice, &'static str> {
        let bound = self
            .bot_registry
            .config
            .as_ref()
            .ok_or("bot_population_unavailable")?
            .slots
            .get(slot)
            .cloned()
            .ok_or("bot_population_slot")?;
        let team = self.bot_squad_team(squad).ok_or("invalid_squad_index")?;
        let Some(home) = bound
            .source_spawn
            .filter(|_| self.bot_population_follows_active_spawns())
        else {
            return self.bot_slot_choice(actor, team, &bound, actors);
        };
        self.refresh_spawn_route_caches();
        self.collect_bot_spawn_routes(receipts);
        if self.navmesh_world.is_some() {
            let current = self.bot_spawn_at_current_objective();
            for goal in self.bot_spawn_goals(squad) {
                let (order, routed) =
                    self.bot_ranked_spawn_order(actor, squad, home, bound.position, goal, receipts);
                // Nothing routes to this objective: try the next one.
                if !routed && current {
                    continue;
                }
                for (index, positions, arrival, route_m) in order {
                    let objective = route_m.map(|m| (goal.0, m));
                    if index == home {
                        if let LifeSpawnChoice::Spawn(spawn) =
                            self.bot_slot_choice(actor, team, &bound, actors)?
                        {
                            return Ok(LifeSpawnChoice::Spawn(LifeSpawn { objective, ..spawn }));
                        }
                        continue;
                    }
                    if let Some(position) =
                        self.free_bot_placement(actor, team, &positions, actors)?
                    {
                        return Ok(LifeSpawnChoice::Spawn(LifeSpawn {
                            position,
                            spawn_point: Some(index),
                            arrival,
                            objective,
                        }));
                    }
                }
                return self.bot_slot_choice(actor, team, &bound, actors);
            }
        }
        for index in self.bot_spawn_order(squad, home) {
            if index == home {
                return self.bot_slot_choice(actor, team, &bound, actors);
            }
            let Ok(qualified) = self.qualify_bot_spawn(index, home, bound.position, receipts)
            else {
                continue;
            };
            if let Some(position) =
                self.free_bot_placement(actor, team, &qualified.positions, actors)?
            {
                return Ok(LifeSpawnChoice::Spawn(LifeSpawn {
                    position,
                    spawn_point: Some(index),
                    arrival: qualified.arrival,
                    objective: None,
                }));
            }
        }
        self.bot_slot_choice(actor, team, &bound, actors)
    }

    /// The first placement no body occupies, off the points where humans of
    /// `team` spawn, that the static world still supports; a later blocker
    /// skips the spot.
    fn free_bot_placement(
        &self,
        actor: u16,
        team: u8,
        positions: &[replication::CharacterPosition],
        actors: &crate::actor_collision::ActorGrid,
    ) -> Result<Option<replication::CharacterPosition>, &'static str> {
        if positions.is_empty() {
            return Ok(None);
        }
        let terrain =
            bot_physics::WorldTerrain::new(self.collision_world.as_ref(), self.map_name())
                .map_err(|e| e.code())?;
        let movement_body = self.bot_movement_body();
        for &position in positions {
            if !actors.occupied(actor, point(position), actors.probe())?
                && !self.on_human_spawn_point(team, position)
                && terrain.start_motion(point(position), movement_body).is_ok()
            {
                return Ok(Some(position));
            }
        }
        Ok(None)
    }

    /// Cached spawn routes hold only for the structure gates they were
    /// planned through: a destroyed or repaired structure opens or seals ways.
    /// A qualification (point or lane, usable or not) from earlier gates stays
    /// in use, marked stale, and is routed again at most once per
    /// `REVALIDATE_INTERVAL` per key. Gates change between almost every wave
    /// of a Domination match, and routing every point and lane again after
    /// each change kept the shared navmesh worker busy: once world ticks took
    /// the navmesh first (#427), it answered a tenth of the lane checks it had.
    /// With inline routing (synthetic tests) they are routed again at once.
    fn refresh_spawn_route_caches(&mut self) {
        let gates = self
            .navmesh_world
            .as_ref()
            .and_then(|mesh| mesh.structure_gate_key());
        if self.bot_registry.spawn_route_gates != gates {
            if self.bot_spawn_routes.inline {
                self.bot_registry.spawn_qualification.clear();
                self.bot_registry.lane_spawns.clear();
                self.bot_spawn_routes.forget();
            } else {
                let keys = self.bot_registry.spawn_qualification.keys().copied();
                self.bot_registry.stale_spawn_qualification.extend(keys);
                let keys = self.bot_registry.lane_spawns.keys().copied();
                self.bot_registry.stale_lane_spawns.extend(keys);
                // Routes already queued still answer, through the gates they
                // were planned with; the answers are kept as stale ones
                // instead of being thrown away and routed once more.
                self.bot_spawn_routes.last_prefetch = None;
                self.bot_spawn_routes.prefetch_resume = false;
            }
            self.bot_registry.spawn_route_gates = gates;
        }
    }

    /// Whether a stale lane qualification is due to be routed again.
    fn lane_revalidation_due(&self, key: (u16, u16, bool), now: Duration) -> bool {
        self.bot_registry.stale_lane_spawns.contains(&key)
            && self
                .bot_registry
                .lane_revalidated_at
                .get(&key)
                .is_none_or(|&queued| now >= queued + REVALIDATE_INTERVAL)
    }

    /// A defender's forward spawn: an operational hospital of its side, a
    /// natively routed field hospital, or a point the squad gained at runtime
    /// (a forward spawn the match opened for it).
    ///
    /// With `spawn_at_current_objective` the squad's runtime default also
    /// counts once the mode moved it off the authored default (an Acquisition
    /// LALO drop zone while its platoon's anti-aircraft is down).
    fn bot_forward_spawn(&self, squad: u16, index: u16) -> bool {
        let Some(catalog) = &self.spawn_catalog else {
            return false;
        };
        let moved_default = || {
            self.bot_spawn_at_current_objective()
                && catalog.default_for_squad(squad) == Some(index)
                && catalog
                    .selected_squad(squad)
                    .is_some_and(|binding| binding.default_spawn != index)
        };
        self.bot_hospital_point(squad, index)
            || catalog.native_unselectable_default(squad) == Some(index)
            || catalog.runtime_added_points(squad).contains(&index)
            || moved_default()
    }

    /// Route-ranked policy: every point the squad may use now (including an
    /// operational hospital of its side) that routes to `goal`. Forward
    /// spawns go before the squad's other points, so squads hold their
    /// forward positions while they stand; within each group the shortest
    /// route goes first. Points within `FORWARD_SPREAD_M` of the group's
    /// shortest are rotated per bot so a squad spreads over equally forward
    /// points. A human member's led squad spawn goes first when it routes.
    /// The bot's own population slot is always last as the fallback. The
    /// flag says whether any point routed.
    fn bot_ranked_spawn_order(
        &mut self,
        actor: u16,
        squad: u16,
        home: u16,
        home_position: replication::CharacterPosition,
        goal: (u16, [f64; 3]),
        receipts: &mut Vec<Value>,
    ) -> (RankedOrder, bool) {
        let points = self.bot_defender_points(squad, home);
        let mut ranked = Vec::new();
        for index in points {
            if let Ok(spawn) = self.lane_spawn(index, home, home_position, goal, receipts) {
                let rear = !self.bot_forward_spawn(squad, index);
                ranked.push((rear, spawn.route_m, index, spawn.qualified));
            }
        }
        ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        if let Some(&(rear, best, _, _)) = ranked.first() {
            let near = ranked
                .iter()
                .take_while(|r| r.0 == rear && r.1 <= best + FORWARD_SPREAD_M)
                .count();
            ranked[..near].rotate_left(usize::from(actor) % near);
        }
        if let Some(led) = self.bot_led_squad_spawn(squad)
            && let Some(at) = ranked.iter().position(|r| r.2 == led)
        {
            let led = ranked.remove(at);
            ranked.insert(0, led);
        }
        let routed = !ranked.is_empty();
        let mut order: Vec<_> = ranked
            .into_iter()
            .map(|(_, route_m, index, qualified)| {
                (index, qualified.positions, qualified.arrival, Some(route_m))
            })
            .collect();
        if !order.iter().any(|entry| entry.0 == home) {
            order.push((home, Vec::new(), Arrival::PopulationSlot, None));
        }
        (order, routed)
    }

    /// Every point a defending squad may use now: its ordinary order, then an
    /// operational hospital of its side and a natively routed field hospital.
    fn bot_defender_points(&self, squad: u16, home: u16) -> Vec<u16> {
        let mut points = self.bot_spawn_order(squad, home);
        if let Some(available) = self
            .spawn_catalog
            .as_ref()
            .and_then(|c| c.available_for_squad(squad))
            .map(<[u16]>::to_vec)
        {
            for index in available {
                if !points.contains(&index) && self.bot_hospital_point(squad, index) {
                    points.push(index);
                }
            }
        }
        if let Some(index) = self
            .spawn_catalog
            .as_ref()
            .and_then(|c| c.native_unselectable_default(squad))
            && !points.contains(&index)
        {
            points.push(index);
        }
        points
    }

    /// Queue the spawn routes the population will ask for, so lives at the
    /// next wave can already use their forward points: defender lane routes
    /// (also while humans wait for the first wave), and the point routes of
    /// squads without ranked goals (attackers on their lane), for each point
    /// their active-spawn order tries before the population slot (an open
    /// parachute drop zone, a human leader's squad spawn). A structure gate
    /// change clears these, so each pass queues them again. Asked for only
    /// when a life spawns, a point route was still pending at every wave and
    /// the bot fell back to its slot. At most once a second; never routes
    /// inline.
    pub(crate) fn prefetch_bot_spawn_routes(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        self.bot_registry.spawn_route_clock = now;
        if self.bot_spawn_routes.inline
            || (!self.bot_spawn_routes.prefetch_resume
                && self
                    .bot_spawn_routes
                    .last_prefetch
                    .is_some_and(|last| now < last + SPAWN_ROUTE_PREFETCH_INTERVAL))
            || self.navmesh_world.is_none()
        {
            return Ok(());
        }
        self.bot_spawn_routes.last_prefetch = Some(now);
        self.bot_spawn_routes.prefetch_resume = false;
        let probes_before = self.bot_registry.spawn_candidates.probes;
        // Squad fill ranking reads this before the first bots are placed.
        self.cache_squad_routes(wall)?;
        if !self.bot_population_follows_active_spawns() {
            return Ok(());
        }
        self.refresh_spawn_route_caches();
        let slots: Vec<_> = self
            .bot_registry
            .config
            .as_ref()
            .map(|c| {
                c.slots
                    .iter()
                    .filter_map(|s| Some((s.squad?, s.source_spawn?, s.position)))
                    .collect()
            })
            .unwrap_or_default();
        let mut seen = std::collections::BTreeSet::new();
        let mut ungoaled = std::collections::BTreeMap::new();
        let mut point_homes = std::collections::BTreeSet::new();
        for (squad, home, position) in slots {
            // A squad without goals takes the first point of its active-spawn
            // order that qualifies, up to its population slot.
            if point_homes.insert((squad, home))
                && *ungoaled
                    .entry(squad)
                    .or_insert_with(|| self.bot_spawn_goals(squad).is_empty())
            {
                for index in self.bot_spawn_order(squad, home) {
                    if index == home {
                        break;
                    }
                    let route_key = SpawnRouteKey::Point(index, home);
                    let key = (index, home);
                    let revalidate = self.bot_registry.stale_spawn_qualification.contains(&key)
                        && self
                            .bot_registry
                            .spawn_revalidated_at
                            .get(&key)
                            .is_none_or(|&queued| now >= queued + REVALIDATE_INTERVAL);
                    if (self.bot_registry.spawn_qualification.contains_key(&key) && !revalidate)
                        || self.bot_spawn_routes.pending.contains(&route_key)
                    {
                        continue;
                    }
                    if !self.bot_spawn_candidates_cached(index)
                        && self.bot_registry.spawn_candidates.probes - probes_before
                            >= SPAWN_PREFETCH_PROBES_PER_TICK
                    {
                        self.bot_spawn_routes.prefetch_resume = true;
                        return Ok(());
                    }
                    // A point without placements is cached (and reported) when
                    // a bot asks.
                    if let Ok(job) = self.point_route_job(index, position) {
                        let gates = self.bot_registry.spawn_route_gates;
                        if self.bot_spawn_routes.queue(route_key, gates, job).is_err() {
                            return Ok(());
                        }
                        if revalidate {
                            self.bot_registry.spawn_revalidated_at.insert(key, now);
                        }
                    }
                }
            }
            let Some(lane) = self.bot_defended_lane(squad) else {
                continue;
            };
            for index in self.bot_defender_points(squad, home) {
                let slot = index == home;
                let key = (index, lane.0, slot);
                let route_key = SpawnRouteKey::Lane(index, lane.0, slot);
                let revalidate = self.lane_revalidation_due(key, now);
                if !seen.insert(key)
                    || (self.bot_registry.lane_spawns.contains_key(&key) && !revalidate)
                    || self.bot_spawn_routes.pending.contains(&route_key)
                {
                    continue;
                }
                // Probe at most a few uncached points per tick; the rest wait
                // for the next pass.
                if !slot
                    && !self.bot_spawn_candidates_cached(index)
                    && self.bot_registry.spawn_candidates.probes - probes_before
                        >= SPAWN_PREFETCH_PROBES_PER_TICK
                {
                    self.bot_spawn_routes.prefetch_resume = true;
                    return Ok(());
                }
                // Points without placements are cached (and reported) when a
                // bot asks; only routes are queued here. Receipts are written
                // when a bot's spawn choice collects the answer.
                if let Ok(job) = self.lane_route_job(index, slot.then_some(position), lane.1) {
                    let gates = self.bot_registry.spawn_route_gates;
                    if self.bot_spawn_routes.queue(route_key, gates, job).is_err() {
                        return Ok(());
                    }
                    if revalidate {
                        self.bot_registry.lane_revalidated_at.insert(key, now);
                    }
                }
            }
        }
        Ok(())
    }

    /// Cached per (point, ranked objective, population slot) until the
    /// structure gates change. An uncached key is routed on the spawn-route
    /// worker; until it answers the point is `bot_spawn_route_pending`, which
    /// is neither cached nor reported, so the bot uses its next point.
    fn lane_spawn(
        &mut self,
        index: u16,
        home: u16,
        home_position: replication::CharacterPosition,
        (objective, goal): (u16, [f64; 3]),
        receipts: &mut Vec<Value>,
    ) -> Result<LaneSpawn, &'static str> {
        let slot = index == home;
        let key = (index, objective, slot);
        self.collect_bot_spawn_routes(receipts);
        let route_key = SpawnRouteKey::Lane(index, objective, slot);
        if let Some(cached) = self.bot_registry.lane_spawns.get(&key).cloned() {
            // A stale answer stays in use; one the prefetch does not cover (a
            // goal other than the defended lane) is routed again from here.
            let now = self.bot_registry.spawn_route_clock;
            if !self.bot_spawn_routes.inline
                && self.lane_revalidation_due(key, now)
                && !self.bot_spawn_routes.pending.contains(&route_key)
                && let Ok(job) = self.lane_route_job(index, slot.then_some(home_position), goal)
            {
                let gates = self.bot_registry.spawn_route_gates;
                if self.bot_spawn_routes.queue(route_key, gates, job).is_ok() {
                    self.bot_registry.lane_revalidated_at.insert(key, now);
                }
            }
            return cached;
        }
        if self.bot_spawn_routes.pending.contains(&route_key) {
            return Err(SPAWN_ROUTE_PENDING);
        }
        let result = match self.lane_route_job(index, slot.then_some(home_position), goal) {
            Ok(job) => match self.run_or_queue_spawn_route(route_key, job) {
                Some(SpawnRouteResult::Lane(result)) => result,
                Some(SpawnRouteResult::Point(_)) => unreachable!("lane job"),
                None => return Err(SPAWN_ROUTE_PENDING),
            },
            Err(reason) => Err(reason),
        };
        self.store_lane_spawn(key, result.clone(), receipts);
        result
    }

    fn store_lane_spawn(
        &mut self,
        (index, objective, slot): (u16, u16, bool),
        result: Result<LaneSpawn, &'static str>,
        receipts: &mut Vec<Value>,
    ) {
        match &result {
            Ok(spawn) => receipts.push(json!({"op":"bot_lane_spawn_qualified",
                "spawn_point_index":index,"objective":objective,"population_slot":slot,
                "arrival":spawn.qualified.arrival.code(),
                "placements":spawn.qualified.positions.len(),"route_m":spawn.route_m})),
            Err(reason) => receipts.push(json!({"op":"bot_lane_spawn_unusable",
                "spawn_point_index":index,"objective":objective,"population_slot":slot,
                "reason":reason})),
        }
        self.bot_registry
            .lane_spawns
            .insert((index, objective, slot), result);
        self.bot_registry
            .stale_lane_spawns
            .remove(&(index, objective, slot));
    }

    /// The world-side half of a lane qualification: the placements to try
    /// (cheap ground probes against the collision world). The routes run in
    /// `SpawnRouteJob::run`.
    fn lane_route_job(
        &mut self,
        index: u16,
        slot: Option<replication::CharacterPosition>,
        goal: [f64; 3],
    ) -> Result<SpawnRouteJob, &'static str> {
        let mesh = self
            .navmesh_world
            .clone()
            .ok_or("bot_navmesh_unavailable")?;
        let (candidates, arrival) = match slot {
            Some(position) => (vec![position], Arrival::PopulationSlot),
            None => self.bot_spawn_candidates(index)?,
        };
        Ok(SpawnRouteJob {
            mesh,
            rules: self.fall_damage_rules.clone(),
            candidates,
            arrival,
            kind: SpawnRouteKind::Lane {
                goal,
                slot: slot.is_some(),
            },
            #[cfg(test)]
            delay: self.bot_spawn_routes.test_delay,
        })
    }

    /// Run a job now (tests, or no worker thread), or queue it. `None` means
    /// queued: the answer arrives through `collect_bot_spawn_routes`.
    fn run_or_queue_spawn_route(
        &mut self,
        key: SpawnRouteKey,
        job: SpawnRouteJob,
    ) -> Option<SpawnRouteResult> {
        if self.bot_spawn_routes.inline {
            return Some(job.run());
        }
        let gates = self.bot_registry.spawn_route_gates;
        match self.bot_spawn_routes.queue(key, gates, job) {
            Ok(()) => None,
            Err(job) => Some(job.run()),
        }
    }

    /// Store every answered spawn-route job that is still current: same
    /// navmesh and the structure gates its caches were routed through.
    pub(crate) fn collect_bot_spawn_routes(&mut self, receipts: &mut Vec<Value>) {
        let gates = self.bot_registry.spawn_route_gates;
        for answer in self.bot_spawn_routes.answered() {
            if !self.bot_spawn_routes.pending.remove(&answer.key)
                || !self
                    .navmesh_world
                    .as_ref()
                    .is_some_and(|mesh| std::sync::Arc::ptr_eq(mesh, &answer.mesh))
            {
                continue;
            }
            // An answer routed through gates that have changed since is kept,
            // stale, until its revalidation (`refresh_spawn_route_caches`).
            let stale = answer.gates != gates;
            match (answer.key, answer.result) {
                (SpawnRouteKey::Lane(index, objective, slot), SpawnRouteResult::Lane(result)) => {
                    let key = (index, objective, slot);
                    self.store_lane_spawn(key, result, receipts);
                    if stale {
                        self.bot_registry.stale_lane_spawns.insert(key);
                    }
                }
                (SpawnRouteKey::Point(index, home), SpawnRouteResult::Point(result)) => {
                    self.store_spawn_qualification((index, home), result, receipts);
                    if stale {
                        self.bot_registry
                            .stale_spawn_qualification
                            .insert((index, home));
                    }
                }
                _ => {}
            }
        }
    }

    /// Headless simulation: wait (outside the timed phases) for queued spawn
    /// routes, so each is stored on the tick after it was asked for whatever
    /// the host's speed.
    pub(crate) fn wait_bot_spawn_routes(&mut self, wall: u64) -> Result<(), &'static str> {
        if !self.bot_spawn_routes.blocking {
            return Ok(());
        }
        self.bot_spawn_routes.wait_for_pending();
        match self.wait_bot_squad_routes() {
            Some(routes) => self.apply_squad_routes(routes, wall),
            None => Ok(()),
        }
    }

    /// Cached per (point, source spawn) until the structure gates change.
    fn qualify_bot_spawn(
        &mut self,
        index: u16,
        home: u16,
        home_position: replication::CharacterPosition,
        receipts: &mut Vec<Value>,
    ) -> Result<QualifiedPoint, &'static str> {
        self.collect_bot_spawn_routes(receipts);
        if let Some(cached) = self.bot_registry.spawn_qualification.get(&(index, home)) {
            return cached.clone();
        }
        let route_key = SpawnRouteKey::Point(index, home);
        if self.bot_spawn_routes.pending.contains(&route_key) {
            return Err(SPAWN_ROUTE_PENDING);
        }
        let result = match self.point_route_job(index, home_position) {
            Ok(job) => match self.run_or_queue_spawn_route(route_key, job) {
                Some(SpawnRouteResult::Point(result)) => result,
                Some(SpawnRouteResult::Lane(_)) => unreachable!("point job"),
                None => return Err(SPAWN_ROUTE_PENDING),
            },
            Err(reason) => Err(reason),
        };
        self.store_spawn_qualification((index, home), result.clone(), receipts);
        result
    }

    fn store_spawn_qualification(
        &mut self,
        (index, home): (u16, u16),
        result: Result<QualifiedPoint, &'static str>,
        receipts: &mut Vec<Value>,
    ) {
        match &result {
            Ok(qualified) => receipts.push(json!({"op":"bot_spawn_point_qualified",
                "spawn_point_index":index,"source_spawn":home,
                "arrival":qualified.arrival.code(),"placements":qualified.positions.len()})),
            Err(reason) => receipts.push(json!({"op":"bot_spawn_point_unusable",
                "spawn_point_index":index,"source_spawn":home,"reason":reason})),
        }
        self.bot_registry
            .spawn_qualification
            .insert((index, home), result);
        self.bot_registry
            .stale_spawn_qualification
            .remove(&(index, home));
    }

    /// Grounded, collision-covered placements for a point before routing:
    /// the authored position and a ring around it, a parachute point's
    /// landings, or a hospital's authored exits and the ring cells further
    /// from the hospital than each exit.
    fn bot_spawn_candidates_cached(&self, index: u16) -> bool {
        let world = self.collision_world.as_ref().map(|w| w.source_sha256());
        let cache = &self.bot_registry.spawn_candidates;
        cache.world.as_deref() == world && cache.points.contains_key(&index)
    }

    /// `bot_spawn_candidates_uncached`, probed once per point and collision
    /// world. The placements depend only on static collision, the authored
    /// point and a hospital's authored exits, so structure gate changes keep
    /// them; only the routes from them are qualified again. A hospital point
    /// whose hospital is not bound yet is probed again when asked.
    fn bot_spawn_candidates(&mut self, index: u16) -> Result<Candidates, &'static str> {
        let world = self
            .collision_world
            .as_ref()
            .map(|w| w.source_sha256().to_owned());
        let cache = &mut self.bot_registry.spawn_candidates;
        if cache.world != world {
            cache.points.clear();
            cache.world = world;
        }
        if let Some(cached) = cache.points.get(&index) {
            return cached.clone();
        }
        cache.probes += 1;
        let result = self.bot_spawn_candidates_uncached(index);
        if !matches!(result, Err("bot_spawn_hospital_unbound")) {
            self.bot_registry
                .spawn_candidates
                .points
                .insert(index, result.clone());
        }
        result
    }

    fn bot_spawn_candidates_uncached(&self, index: u16) -> Result<Candidates, &'static str> {
        let location = *self
            .spawn_catalog
            .as_ref()
            .and_then(|catalog| catalog.point(index))
            .ok_or("unknown_spawn_point")?;
        let world = self.collision_world.as_ref();
        let map = self.map_name();
        let body = self.bot_movement_body();
        let ground = |raw, up, down| {
            crate::bot_objectives::supported_interval(world, map, raw, up, down, body)
        };
        let offset = |anchor: replication::CharacterPosition, [dx, dz]: [f64; 2]| {
            replication::CharacterPosition {
                x: (f64::from(anchor.x) + dx) as f32,
                y: anchor.y,
                z: (f64::from(anchor.z) + dz) as f32,
            }
        };
        let mut last = "bot_spawn_unsupported";
        let mut candidates = Vec::new();
        match location.kind {
            spawn_catalog::SpawnKind::BunkerPassenger => {
                let hospital = self
                    .bunker_world
                    .as_ref()
                    .and_then(|world| world.hospital_at_spawn(index))
                    .ok_or("bot_spawn_hospital_unbound")?;
                let origin = hospital.position;
                let away = |p: replication::CharacterPosition| {
                    f64::from(p.x - origin.x).hypot(f64::from(p.z - origin.z))
                };
                let exits: Vec<_> = hospital.exit_policy.candidate_positions().collect();
                for raw in exits {
                    match ground(raw, 0.5, AUTHORED_GROUND_SEARCH_M) {
                        Ok(p) => candidates.push(p),
                        Err(reason) => last = reason,
                    }
                }
                let exits = candidates.clone();
                for exit in exits {
                    for cell in ring(HOSPITAL_RING_RADIUS_STEPS) {
                        let raw = offset(exit, cell);
                        if away(raw) > away(exit)
                            && let Ok(p) = ground(raw, 1.5, AUTHORED_GROUND_SEARCH_M)
                        {
                            candidates.push(p);
                        }
                    }
                }
                if candidates.is_empty() {
                    return Err(last);
                }
                return Ok((candidates, Arrival::HospitalExit));
            }
            spawn_catalog::SpawnKind::Unsupported => {
                // Only reached for a natively routed field hospital (see
                // `native_unselectable_default`); its structure may cover the
                // authored point, so no grounded anchor is required.
                for cell in std::iter::once([0., 0.]).chain(ring(FIELD_HOSPITAL_RING_RADIUS_STEPS))
                {
                    if let Ok(p) = ground(
                        offset(location.position, cell),
                        1.5,
                        AUTHORED_GROUND_SEARCH_M,
                    ) {
                        candidates.push(p);
                    }
                }
                if candidates.is_empty() {
                    return Err(last);
                }
                return Ok((candidates, Arrival::FieldHospital));
            }
            spawn_catalog::SpawnKind::Parachute => {
                for ordinal in 0..self.match_profile().squad_capacity.min(8) {
                    match ground(
                        location.parachute_position(ordinal)?,
                        0.5,
                        PARACHUTE_GROUND_SEARCH_M,
                    ) {
                        Ok(p) => candidates.push(p),
                        Err(reason) => last = reason,
                    }
                }
            }
            _ => match ground(location.position, 0.5, AUTHORED_GROUND_SEARCH_M) {
                Ok(p) => candidates.push(p),
                Err(reason) => last = reason,
            },
        }
        let parachute = matches!(location.kind, spawn_catalog::SpawnKind::Parachute);
        let anchor = *candidates.first().ok_or(last)?;
        let steps = if parachute {
            PARACHUTE_RING_RADIUS_STEPS
        } else {
            RING_RADIUS_STEPS
        };
        for cell in ring(steps) {
            if let Ok(p) = ground(offset(anchor, cell), 1.5, AUTHORED_GROUND_SEARCH_M) {
                candidates.push(p);
            }
        }
        Ok((
            candidates,
            if parachute {
                Arrival::ParachuteLanding
            } else {
                Arrival::AuthoredPoint
            },
        ))
    }

    fn point_route_job(
        &mut self,
        index: u16,
        home_position: replication::CharacterPosition,
    ) -> Result<SpawnRouteJob, &'static str> {
        let mesh = self
            .navmesh_world
            .clone()
            .ok_or("bot_navmesh_unavailable")?;
        let (candidates, arrival) = self.bot_spawn_candidates(index)?;
        Ok(SpawnRouteJob {
            mesh,
            rules: self.fall_damage_rules.clone(),
            candidates,
            arrival,
            kind: SpawnRouteKind::Point {
                home: point(home_position),
            },
            #[cfg(test)]
            delay: self.bot_spawn_routes.test_delay,
        })
    }
}

/// Candidates in one navmesh component, at least `MIN_SEPARATION_M` apart.
fn separated(
    mesh: &navmesh::NavMesh,
    candidates: Vec<replication::CharacterPosition>,
    component: i32,
) -> Vec<replication::CharacterPosition> {
    let mut positions: Vec<replication::CharacterPosition> = Vec::new();
    for candidate in candidates {
        if mesh.component_id(point(candidate)).ok() == Some(component)
            && positions.iter().all(|other| {
                (other.x - candidate.x).hypot(other.z - candidate.z) >= MIN_SEPARATION_M as f32
                    || (other.y - candidate.y).abs() > 2.0
            })
        {
            positions.push(candidate);
        }
    }
    positions
}

#[cfg(test)]
#[path = "bot_spawn_selection_tests.rs"]
mod tests;
