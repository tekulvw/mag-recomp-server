//! Opt-in, world-owned population. Human transport slots and bot occupancy are separate.
use super::*;
pub use crate::bot_objectives::ObjectivePolicy;
use development_bot_movement::{DropAdmission, DropPassage, DropPhase};
use development_target::{BotPhase, BotRuntime, Target};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotSlot {
    pub team: u8,
    #[serde(default)]
    pub squad: Option<u16>,
    #[serde(default)]
    pub source_spawn: Option<u16>,
    pub position: replication::CharacterPosition,
    #[serde(default)]
    pub goal: Option<replication::CharacterPosition>,
    #[serde(default)]
    pub sprint: bool,
}
pub use crate::bot_regional_collision::RegionalCollision;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotPopulation {
    pub format: String,
    pub map_name: String,
    pub slots: Vec<BotSlot>,
    #[serde(default)]
    pub autonomous: bool,
    #[serde(default)]
    pub objective_policy: Option<ObjectivePolicy>,
    #[serde(default)]
    pub firearms: crate::bot_firearms::Policy,
    #[serde(default)]
    pub healing: crate::bot_healing::Policy,
    #[serde(default)]
    pub incapacitation: crate::bot_incapacitation::Policy,
    #[serde(default)]
    pub perception: crate::bot_perception::Policy,
    #[serde(default)]
    pub cover: crate::bot_cover::Policy,
    #[serde(default)]
    pub repair: crate::bot_repair::Policy,
    #[serde(default)]
    pub demolition: crate::bot_demolition::Policy,
    #[serde(default)]
    pub blast: crate::bot_blast::Policy,
    #[serde(default)]
    pub squad_orders: crate::bot_squad_orders::Policy,
    #[serde(default)]
    pub breach: crate::bot_breach::Policy,
    #[serde(default)]
    pub assault: crate::bot_assault::Policy,
    #[serde(default)]
    pub regional_collision: Option<RegionalCollision>,
    #[serde(default)]
    pub regional_team: Option<u8>,
    /// Ladders bots climb between navmesh islands
    /// (`bot_escalation_objectives::ladders`).
    #[serde(default)]
    pub ladder_links: Vec<crate::bot_escalation_objectives::ladders::LadderLink>,
}
impl BotPopulation {
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, &'static str> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|_| "bot_population_unavailable")?
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "bot_population_unavailable")?;
        if bytes.len() > 1024 * 1024 {
            return Err("bot_population_file_limit");
        }
        let config: Self = serde_json::from_slice(&bytes).map_err(|_| "invalid_bot_population")?;
        config.validate()?;
        Ok(config)
    }
    fn validate(&self) -> Result<(), &'static str> {
        if let Some(scope) = &self.regional_collision {
            scope.validate()?;
        }
        if self.format != "mag_bot_population_v1"
            || self.map_name.is_empty()
            || self.slots.len() > 256
            || self.slots.is_empty()
        {
            return Err("invalid_bot_population");
        }
        if let Some(team) = self.regional_team {
            if team > 1 || self.regional_collision.is_none() {
                return Err("bot_population_regional_team_requires_collision_scope");
            }
            if self.slots.iter().any(|slot| {
                slot.team != team || slot.squad.is_none() || slot.source_spawn.is_none()
            }) {
                return Err("bot_population_regional_team_requires_source_slots");
            }
        }
        self.firearms.validate()?;
        self.healing.validate()?;
        self.incapacitation.validate()?;
        self.perception.validate()?;
        self.cover.validate()?;
        self.repair.validate()?;
        self.demolition.validate()?;
        self.blast.validate()?;
        self.breach.validate()?;
        self.assault.validate()?;
        crate::bot_escalation_objectives::ladders::validate_links(&self.ladder_links)?;
        if let Some(policy) = &self.objective_policy {
            policy.validate()?;
        }
        // Slots may name a third team; the world's team count is checked when
        // the population is installed (`with_bot_population`).
        let teams = crate::teams::TeamCount::THREE;
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.squad.is_some() != slot.source_spawn.is_some() {
                return Err("bot_spawn_binding_incomplete");
            }
            if let Some(squad) = slot.squad
                && replication::SquadAddress::from_index_for_teams(teams, squad)?.team()
                    != slot.team
            {
                return Err("bot_spawn_binding_team_mismatch");
            }
            if !teams.contains(slot.team) {
                return Err("invalid_bot_team");
            }
            slot.position.validate()?;
            if let Some(goal) = slot.goal {
                goal.validate()?;
            }
            for other in &self.slots[..i] {
                if distance(slot.position, other.position) < 0.71 {
                    return Err("bot_spawn_slots_overlap");
                }
            }
        }
        Ok(())
    }
}
/// The most bot snapshots one recipient is given in a batch. The next batch
/// waits until this one has drained. Sixteen is about two replies' worth of
/// whole snapshots under the per-recipient byte allowance.
const BOT_SNAPSHOT_BATCH: usize = 16;
#[derive(Default)]
pub(crate) struct BotRegistry {
    pub(super) config: Option<BotPopulation>,
    total: usize,
    pub(super) bots: BTreeMap<u16, WorldBot>,
    generations: BTreeMap<u16, u32>,
    /// Shared with staged character effects, which capture it in every tick.
    known: Arc<BTreeMap<String, BTreeSet<u16>>>,
    /// Per recipient, the FIFO frame number (counted like
    /// `shared_frames_drained`) through which its latest paced batch of bot
    /// snapshots is queued. The next batch waits until that frame drains.
    snapshot_batch_through: BTreeMap<String, u64>,
    pub(super) stats_publication: crate::bot_stat_publication::State,
    reservations: BTreeMap<u16, (crate::actor_collision::Reservation, Duration)>,
    /// A bot has sat in a ground vehicle since the server started. From then on
    /// people who leave one get out clear of the bots around it
    /// ([`Engine::touching_is_occupied`]), also where nobody drives it.
    pub(crate) ground_seats_used: bool,
    last_wait_receipt: Option<Duration>,
    collision_evidence: Option<String>,
    regional_unavailable: Option<&'static str>,
    pub(super) director: crate::bot_objectives::Director,
    drop_queues: BTreeMap<u32, PassageQueue>,
    /// Last physical clearance per passage; with convoys several services
    /// overlap, so the delay book records inter-clearance headway instead.
    passage_last_clear: BTreeMap<u32, Duration>,
    pub(super) failed_passages: BTreeMap<u32, Duration>,
    pub(super) traffic_cursor: u16,
    pub(super) firearm_cursor: u16,
    pub(super) delay_book: crate::bot_traffic_costs::Book,
    /// Sides whose bots have taken their first lives this match; a side
    /// waits for its first wave only before then. One entry per possible
    /// team; a two-team world never uses the third.
    pub(super) sides_started: [bool; crate::teams::MAX_TEAMS],
    /// How far each side is with starting bots at its bunker guns.
    pub(crate) first_starts: [crate::bot_crews::FirstStarts; crate::teams::MAX_TEAMS],
    /// The structure gates the spawn caches below were routed through.
    pub(super) spawn_route_gates: Option<(u64, u32)>,
    /// Placements per (spawn point, population source spawn).
    pub(super) spawn_qualification:
        BTreeMap<(u16, u16), Result<crate::bot_spawn_selection::QualifiedPoint, &'static str>>,
    /// Qualifications above that were routed through earlier structure
    /// gates. They stay in use until revalidated (bot_spawn_selection).
    pub(super) stale_spawn_qualification: BTreeSet<(u16, u16)>,
    /// When each stale qualification's revalidation was last queued.
    pub(super) spawn_revalidated_at: BTreeMap<(u16, u16), Duration>,
    /// Lane qualifications below routed through earlier structure gates, and
    /// when each one's revalidation was last queued, as for points.
    pub(super) stale_lane_spawns: BTreeSet<(u16, u16, bool)>,
    pub(super) lane_revalidated_at: BTreeMap<(u16, u16, bool), Duration>,
    /// The time of the latest spawn-route prefetch pass, for revalidations a
    /// spawn choice queues.
    pub(super) spawn_route_clock: Duration,
    /// Grounded placements per spawn point before routing, for the collision
    /// world they were probed in. Structure gate changes leave them alone:
    /// they depend only on static collision and authored hospital exits.
    pub(super) spawn_candidates: crate::bot_spawn_selection::CandidateCache,
    /// Defender placements and route lengths per (spawn point, lane objective,
    /// whether the point is the bot's own population slot).
    pub(super) lane_spawns:
        BTreeMap<(u16, u16, bool), Result<crate::bot_spawn_selection::LaneSpawn, &'static str>>,
    /// Per squad: whether its population slots can route to any objective
    /// (see `squad_routable`). Static for the installed population.
    squad_routes: BTreeMap<u16, bool>,
    /// The off-tick check filling `squad_routes` (see `cache_squad_routes`).
    squad_route_job: Option<std::sync::mpsc::Receiver<BTreeMap<u16, bool>>>,
}
#[derive(Clone)]
pub(super) struct WorldBot {
    name_index: u16,
    pub(super) allocation_generation: u32,
    pub(super) firearm_kd: crate::bot_firearm_kd::Totals,
    pub(super) target: Target,
    pub(super) slot: usize,
    pub(super) role_slot: u8,
    /// The varied kit and appearance chosen when the bot joined, if any.
    pub(super) kit: Option<BotKit>,
    /// What the bot carries by itself, kept while its body holds another
    /// weapon (`weapon_swap`).
    own_loadout: Option<replication::CharacterLoadout>,
    pub(super) traffic_yield: Option<crate::bot_traffic_flow::Yield>,
    pub(super) traffic_yield_cursor: usize,
    pub(super) traffic_progress: Option<crate::bot_traffic_flow::Progress>,
    pub(super) holding_access: Option<crate::bot_traffic_flow::HoldingAccess>,
    pub(super) delay_episode: Option<crate::bot_traffic_costs::Episode>,
    pub(super) reconsider: Option<crate::bot_traffic_costs::Reconsideration>,
    pub(super) reconsider_at: Duration,
    pub(super) reconsider_history: BTreeMap<u32, Duration>,
    pub(super) drop_waiting: Option<u32>,
    pub(super) drop_committed: bool,
    pub(super) drop_permit: Option<u32>,
    cleared_drop_routes: BTreeMap<u32, (u32, Duration)>,
    pub(super) drop_queue_passage: Option<DropPassage>,
    pub(super) drop_holding_goal: Option<replication::CharacterPosition>,
    pub(super) drop_holding_attempt: usize,
    /// Holding candidates checked without finding a spot since this ticket
    /// was issued; a full ring of misses lets the waiter hold where it stands.
    pub(super) drop_holding_misses: usize,
    pub(super) holding_retry_at: Duration,
    /// (holding goal, last position with progress, when) while walking to it.
    pub(super) holding_progress: Option<HoldingProgress>,
    pub(super) drop_resume: bool,
    pub(super) drop_egress: bool,
    pub(super) drop_retreat: bool,
    pub(super) drop_retreat_preentry: bool,
    pub(super) drop_reroute: bool,
    pub(super) drop_resume_failure_at: Option<Duration>,
    pub(super) drop_queue_approach: Vec<[[f64; 3]; 2]>,
    pub(super) drop_approach_ready: bool,
    pub(super) drop_queue_since: Option<Duration>,
    pub(super) health: u16,
    pub(super) damage_revision: u64,
    pub(super) damage: replication::CharacterDamage,
    pub(super) yaw: u16,
    /// Published Character stance (0 standing, 1 crouched).
    pub(super) stance: u8,
    pub(super) firearm: crate::bot_firearms::State,
    pub(super) resupply: Option<crate::bot_resupply::Session>,
    pub(super) resupply_seek: Option<crate::bot_resupply::Seek>,
    pub(super) resupply_planning: Option<crate::bot_resupply::PlanningReservation>,
    pub(super) resupply_planning_retry_at: Duration,
    pub(super) healing: crate::bot_healing::State,
    pub(super) received_healing: Option<crate::bot_healing::Received>,
    /// Set while this life is downed (health 0, waiting for a medic).
    pub(super) downed: Option<crate::bot_incapacitation::BotDowned>,
    /// Revivals in this life; a later collapse is a new kill.
    pub(super) revivals: u32,
    /// The downed teammate this medic is walking to, if any.
    pub(super) medic_approach: Option<crate::bot_medic_approach::Approach>,
    /// The objective task a downed life had, resumed when it is revived.
    pub(super) task_before_down: Option<crate::bot_objectives::Task>,
    /// The spawn point this life started at, when it used one.
    pub(super) life_spawn: Option<u16>,
    /// Set while this life comes down under its parachute.
    pub(crate) descent: Option<crate::bot_parachute::Descent>,
    /// Set while this life is on a ladder (`bot_escalation_objectives::ladders`).
    pub(crate) climb: Option<crate::bot_escalation_objectives::ladders::Climb>,
    pub(super) move_attempted: bool,
    due_respawn_wave: Option<(u32, Duration)>,
    respawn_wait: Option<Duration>,
    last_move_receipt: Option<Duration>,
    omitted_healthy_steps: u32,
    last_move_since: Option<Duration>,
    last_navigation_status: Option<String>,
    pub(super) task: crate::bot_objectives::Task,
    /// Whether this life still gets anywhere (`bot_progress`).
    pub(super) progress: crate::bot_progress::Watch,
    /// When a failed movement or idle step of this bot was last recorded.
    step_failed_at: Option<Duration>,
    /// Held still by the test-only dev placement file (`dev_placement`):
    /// no movement, firing, healing, cover or objective work while set.
    pub(crate) dev_held: bool,
    /// The seat this bot holds, if any (`character_seats`).
    pub(crate) seat: Option<crate::character_seats::BotSeat>,
    /// It is on its way to a gun (`bot_crews`), which moves it meanwhile.
    pub(crate) crew_walk: bool,
}
/// A bot's varied kit identity and appearance; kept for all its lives.
#[derive(Clone, Debug)]
pub(super) struct BotKit {
    pub(super) id: String,
    pub(super) role: crate::bot_kits::Role,
    pub(super) head: u8,
    pub(super) voice: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PassageLife {
    id: u16,
    generation: u32,
}
struct PassageOwner {
    life: PassageLife,
    supply_owner: Option<(u32, String)>,
    passage: DropPassage,
    last_position: replication::CharacterPosition,
    progress_at: Duration,
    entered: bool,
    cert_started: bool,
}
impl PassageOwner {
    fn safely_cancel_supply_before_entry(
        &self,
        cancelled_parent: Option<&str>,
        safe_outside: bool,
    ) -> bool {
        !self.cert_started
            && safe_outside
            && cancelled_parent.is_some()
            && self
                .supply_owner
                .as_ref()
                .map(|(_, parent)| parent.as_str())
                == cancelled_parent
    }
}

#[derive(Default)]
struct PassageQueue {
    owner: Option<PassageOwner>,
    /// Earlier owners already in certified flight or landed but not yet clear.
    /// They keep their permit; the next ticket may approach behind them.
    departing: Vec<PassageOwner>,
    waiting: std::collections::VecDeque<PassageLife>,
    probe_cursor: usize,
    /// Since when the passage has had waiters, no owner and no staged waiter.
    idle_since: Option<Duration>,
}
/// A permit holder inside its passage (certified flight started, landed
/// but not clear) that has not moved 0.5 m for this long is frozen there.
const PASSAGE_STALL: Duration = Duration::from_secs(20);
/// Any other permit holder not moving for this long, whatever its state,
/// gives the permit up. Longer than `PASSAGE_STALL`, so a follower held back
/// by a frozen convoy member ahead of it outlasts that member's recovery.
const PERMIT_STALL: Duration = Duration::from_secs(45);
/// The release reason of a permit holder that has stood still too long
/// (`PASSAGE_STALL` inside its passage, `PERMIT_STALL` otherwise), if any.
fn holder_stall(owner: &PassageOwner, now: Duration) -> Option<&'static str> {
    let still = now.saturating_sub(owner.progress_at);
    if owner.cert_started {
        (still >= PASSAGE_STALL).then_some("stalled_in_passage")
    } else {
        (still >= PERMIT_STALL).then_some("stalled_holding_permit")
    }
}
/// Whether a passage that has waiters, no owner and no staged waiter has been
/// idle for `grant_ms` (`0`: never), starting the idle clock on first call.
fn crowd_grant_due(idle_since: &mut Option<Duration>, now: Duration, grant_ms: u64) -> bool {
    grant_ms > 0
        && now.saturating_sub(*idle_since.get_or_insert(now)) >= Duration::from_millis(grant_ms)
}

/// The waiter a crowded idle passage grants: of the `eligible` waiters
/// (queue index, route distance to the launch), the one nearest the launch
/// whose approach is `clear`; ties keep ticket order. In a single file along
/// the route that is the waiter at the front.
fn crowd_grant(
    eligible: impl IntoIterator<Item = (usize, f64)>,
    clear: impl FnMut(&usize) -> bool,
) -> Option<usize> {
    let mut eligible: Vec<_> = eligible.into_iter().collect();
    eligible.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    eligible.into_iter().map(|(index, _)| index).find(clear)
}
impl PassageQueue {
    fn holders(&self) -> impl Iterator<Item = &PassageOwner> {
        self.owner.iter().chain(&self.departing)
    }
    /// Whether a ready bot may take a new ticket. Any holder is excluded, not
    /// only the owner: a departing convoy member that has landed and walked
    /// out of the passage falls back to its queue-time snapshot (an
    /// approaching phase), and queueing it again would freeze it beside the
    /// landing and block every follower behind it.
    fn issues_ticket(&self, life: PassageLife) -> bool {
        !self.holders().any(|o| o.life == life) && !self.waiting.contains(&life)
    }
    /// A holder never also waits for the passage it holds.
    fn retire_held_tickets(&mut self) {
        let held: Vec<_> = self.holders().map(|o| o.life).collect();
        self.waiting.retain(|life| !held.contains(life));
    }
    /// Drop every ticket and permit object `id` holds here, whatever its life,
    /// and return them as (life, role) with role `owner`, `departing` or
    /// `waiting`.
    fn forget(&mut self, id: u16) -> Vec<(PassageLife, &'static str)> {
        let mut forgotten = Vec::new();
        if self.owner.as_ref().is_some_and(|o| o.life.id == id) {
            forgotten.extend(self.owner.take().map(|o| (o.life, "owner")));
        }
        self.departing.retain(|o| {
            let keep = o.life.id != id;
            if !keep {
                forgotten.push((o.life, "departing"));
            }
            keep
        });
        self.waiting.retain(|life| {
            let keep = life.id != id;
            if !keep {
                forgotten.push((*life, "waiting"));
            }
            keep
        });
        if !forgotten.is_empty() {
            self.probe_cursor = 0;
        }
        forgotten
    }
}
fn intersects(a: crate::actor_collision::Bounds, b: crate::actor_collision::Bounds) -> bool {
    (0..3).all(|i| a.min[i] <= b.max[i] && a.max[i] >= b.min[i])
}
/// A body still on (or just above) a passage's launch pad has not left it.
fn on_launch_pad(p: [f64; 3], launch: [f64; 3], entry_buffer_m: f64) -> bool {
    let body = bot_physics::Body::default();
    let reach = entry_buffer_m + body.radius;
    (p[0] - launch[0]).abs() <= reach
        && (p[2] - launch[2]).abs() <= reach
        && (p[1] - launch[1]).abs() < body.height
}
/// Whether an earlier convoy member still occupies the landing a follower
/// would arrive at. Followers never enter a certificate until it is vacated.
fn landing_occupied(p: [f64; 3], supported: bool, landing: [f64; 3], gap_m: f64) -> bool {
    !supported
        || ((p[0] - landing[0]).hypot(p[2] - landing[2]) < gap_m
            && (p[1] - landing[1]).abs() < bot_physics::Body::default().height)
}
type HoldingProgress = (
    replication::CharacterPosition,
    replication::CharacterPosition,
    Duration,
);
/// Tracks the last time a bot walking to its holding spot made 0.5 m of
/// progress. Cleared when it has no spot, has arrived or is not walking; reset
/// when the spot changes. The restage rule compares the time to the policy.
fn next_holding_progress(
    previous: Option<HoldingProgress>,
    goal: Option<replication::CharacterPosition>,
    position: replication::CharacterPosition,
    relocating: bool,
    arrival_m: f64,
    now: Duration,
) -> Option<HoldingProgress> {
    let goal = goal.filter(|g| relocating && distance(*g, position) > arrival_m)?;
    match previous {
        Some((g, p, since)) if distance(g, goal) <= 0.01 && distance(p, position) < 0.5 => {
            Some((g, p, since))
        }
        _ => Some((goal, position, now)),
    }
}
fn runtime_landing_occupied(runtime: BotRuntime, landing: [f64; 3], gap_m: f64) -> bool {
    landing_occupied(
        runtime.physical_position(),
        runtime.physics_motion.is_some_and(|m| m.grounded) && !runtime.navmesh_state.on_player,
        landing,
        gap_m,
    )
}
fn blocked_preentry_can_yield(
    runtime: BotRuntime,
    protected: crate::actor_collision::Bounds,
) -> bool {
    runtime.physics_motion.is_some_and(|m| {
        let body = crate::actor_collision::Bounds::body(m.position, Default::default());
        let horizontally_clear = body.max[0] < protected.min[0]
            || body.min[0] > protected.max[0]
            || body.max[2] < protected.min[2]
            || body.min[2] > protected.max[2];
        !runtime.navmesh_state.on_player
            && m.blocked
            && !m.grounded
            && m.vertical_velocity == 0.
            && m.slide_velocity == [0., 0.]
            && horizontally_clear
    })
}
#[derive(Clone, Copy, Debug)]
pub struct BotCombatSnapshot {
    pub object_index: u16,
    pub generation: u32,
    pub position: replication::CharacterPosition,
    pub health_quarter_points: u16,
    pub team: u8,
    pub yaw: Option<u16>,
}
fn point(p: replication::CharacterPosition) -> [f64; 3] {
    [p.x.into(), p.y.into(), p.z.into()]
}
fn position(p: [f64; 3]) -> replication::CharacterPosition {
    replication::CharacterPosition {
        x: p[0] as f32,
        y: p[1] as f32,
        z: p[2] as f32,
    }
}
fn distance(a: replication::CharacterPosition, b: replication::CharacterPosition) -> f64 {
    let a = point(a);
    let b = point(b);
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}
pub(crate) fn initial_damage() -> replication::CharacterDamage {
    replication::CharacterDamage {
        last_location_and_type: 0,
        health_quarter_points: 400,
        conditions: 0,
        last_attacker: u32::MAX,
        last_source_object: u32::MAX,
        last_user_data: 0,
    }
}
impl BotRegistry {
    pub(super) fn supply_passage_obligation(
        &self,
        object_id: u16,
        generation: u32,
        drop_id: u32,
    ) -> bool {
        let Some(bot) = self.bots.get(&object_id) else {
            return false;
        };
        let Some(runtime) = bot.target.runtime.filter(|r| r.generation == generation) else {
            return false;
        };
        let life = PassageLife {
            id: object_id,
            generation,
        };
        if self.drop_queues.get(&drop_id).is_some_and(|queue| {
            queue.waiting.contains(&life) || queue.holders().any(|owner| owner.life == life)
        }) {
            return true;
        }
        let buffer = self
            .config
            .as_ref()
            .and_then(|config| config.objective_policy.as_ref())
            .map_or(0., |policy| policy.drop_entry_buffer_m);
        if bot
            .drop_queue_passage
            .is_some_and(|passage| passage.id == drop_id)
        {
            return true;
        }
        bot.target
            .registry_drop_status(drop_id, buffer)
            .filter(|passage| passage.id == drop_id)
            .is_some_and(|passage| {
                matches!(passage.phase, DropPhase::Traversing | DropPhase::Landed)
                    || intersects(
                        crate::actor_collision::Bounds::body(
                            runtime.physical_position(),
                            Default::default(),
                        ),
                        passage.protected_bounds,
                    )
            })
    }

    /// Remove a departed bot from every passage queue: its permit, convoy
    /// slot and waiting tickets. A retired body is gone from the world, so a
    /// passage it owned is physically clear and the next waiter may be
    /// granted. Returns (passage, life, role) for each entry removed.
    fn forget_passage_entries(&mut self, id: u16) -> Vec<(u32, PassageLife, &'static str)> {
        let mut forgotten = Vec::new();
        for (&passage, queue) in &mut self.drop_queues {
            forgotten.extend(
                queue
                    .forget(id)
                    .into_iter()
                    .map(|(life, role)| (passage, life, role)),
            );
        }
        self.drop_queues
            .retain(|_, q| q.holders().next().is_some() || !q.waiting.is_empty());
        forgotten
    }
    pub(super) fn traffic_protected(&self, exclude: u16) -> Vec<crate::actor_collision::Bounds> {
        self.drop_queues
            .values()
            .flat_map(|q| q.holders())
            .filter(|o| o.life.id != exclude)
            .map(|o| o.passage.protected_bounds)
            .collect()
    }
    pub(super) fn traffic_lanes(&self, exclude: u16) -> Vec<Vec<[[f64; 3]; 2]>> {
        self.traffic_lanes_inner(exclude, true)
    }
    pub(super) fn traffic_lanes_for_yield(&self, exclude: u16) -> Vec<Vec<[[f64; 3]; 2]>> {
        self.traffic_lanes_inner(exclude, false)
    }
    fn traffic_lanes_inner(&self, exclude: u16, own_yield: bool) -> Vec<Vec<[[f64; 3]; 2]>> {
        self.drop_queues
            .values()
            .filter_map(|q| {
                q.owner.as_ref().map(|o| o.life.id).or_else(|| {
                    q.waiting
                        .iter()
                        .find(|life| {
                            self.bots
                                .get(&life.id)
                                .is_some_and(|b| b.drop_approach_ready)
                        })
                        .map(|life| life.id)
                })
            })
            .filter(|id| *id != exclude)
            .filter_map(|id| self.bots.get(&id))
            .map(|b| b.drop_queue_approach.clone())
            .chain(
                self.bots
                    .iter()
                    .filter(|(id, _)| own_yield || **id != exclude)
                    .filter_map(|(_, b)| b.traffic_yield.as_ref())
                    .filter(|y| y.requester != exclude && !y.resume)
                    .map(|y| y.lane.clone()),
            )
            .chain(
                self.bots
                    .values()
                    .filter_map(|b| b.holding_access.as_ref())
                    .filter(|a| a.requester != exclude)
                    .map(|a| a.lane.clone()),
            )
            .collect()
    }
    pub(super) fn reserved_passages(&self, query: u16, buffer: f64) -> Vec<(u16, u32)> {
        let owners: BTreeMap<_, _> = self
            .drop_queues
            .iter()
            .flat_map(|(&passage, q)| q.holders().map(move |o| (o.life.id, passage)))
            .collect();
        self.bots
            .iter()
            .filter(|&(id, b)| *id != query && b.health > 0 && !b.drop_reroute)
            .filter_map(|(&id, b)| {
                owners
                    .get(&id)
                    .copied()
                    .or(b.drop_waiting)
                    .or_else(|| b.planned_drop(buffer).map(|p| p.id))
                    .map(|p| (id, p))
            })
            .collect()
    }
    pub(super) fn owner_remaining(
        &self,
        passage: u32,
        query: u16,
        now: Duration,
        service: f64,
        maximum: f64,
    ) -> Option<f64> {
        let owner = self.drop_queues.get(&passage)?.owner.as_ref()?;
        if owner.life.id == query {
            return None;
        }
        let b = self.bots.get(&owner.life.id)?;
        if b.health == 0 || b.target.runtime.unwrap().generation != owner.life.generation {
            return None;
        }
        let elapsed = b
            .delay_episode
            .as_ref()
            .and_then(|e| e.granted)
            .map_or(0., |at| now.saturating_sub(at).as_secs_f64());
        let stalled = now.saturating_sub(owner.progress_at).as_secs_f64();
        Some((service - elapsed).max(stalled).clamp(0., maximum))
    }
    /// The first of the squads (32, or 48 with a third team) whose
    /// [`Self::members`] include bot `index` (its own squad), or `u16::MAX`,
    /// without scanning every squad.
    pub(crate) fn squad_of(&self, index: u16) -> u16 {
        self.bots
            .get(&index)
            .map(|b| b.target.squad.squad_index())
            .filter(|squad| *squad < 16 * crate::teams::MAX_TEAMS as u16)
            .unwrap_or(u16::MAX)
    }
    pub(crate) fn members(&self, squad: u16) -> impl Iterator<Item = u16> + '_ {
        self.bots
            .iter()
            .filter(move |(_, b)| b.target.squad.squad_index() == squad)
            .map(|(&id, _)| id)
    }
    pub(crate) fn regional_collision_enabled(&self) -> bool {
        self.config
            .as_ref()
            .is_some_and(|config| config.regional_collision.is_some())
    }

    pub(crate) fn enabled(&self) -> bool {
        self.config.is_some()
    }

    /// A fresh world-owned registry for a population already validated against
    /// the world it will run in (a selected match profile).
    pub(crate) fn for_validated_population(config: BotPopulation, total: usize) -> Self {
        Self {
            config: Some(config),
            total,
            ..Default::default()
        }
    }
}
impl WorldBot {
    /// Put the body of a bot that has just died in a seat where the update of
    /// its death says it lies.
    pub(crate) fn lie_at(&mut self, exit: &replication::TerminalSeatExit) {
        if let Some(runtime) = &mut self.target.runtime {
            runtime.position = exit.position;
        }
        self.target.position = exit.position;
        self.yaw = exit.packed_yaw;
    }
    /// Leave another weapon with this body; the bot's own kit is kept.
    pub(crate) fn carry_single_inventory(&mut self, kit: replication::CharacterLoadout) {
        let own = std::mem::replace(&mut self.target.loadout, kit);
        self.own_loadout.get_or_insert(own);
        self.firearm = Default::default();
    }
    /// A new life has the bot's own kit, under a version its clients have not
    /// seen yet.
    fn take_back_own_loadout(&mut self) {
        let Some(own) = self.own_loadout.take() else {
            return;
        };
        let left = std::mem::replace(&mut self.target.loadout, own);
        let update_id = replication::next_inventory_update_id(left.handle.update_id);
        let kit = &mut self.target.loadout;
        kit.handle.update_id = update_id;
        kit.primary.inventory_update_id = update_id;
    }
    pub(super) fn has_supply_action(&self) -> bool {
        self.resupply.is_some() || self.resupply_seek.is_some() || self.resupply_planning.is_some()
    }
    fn apply_damage_health(&mut self, health: u16) {
        if health < self.health {
            self.damage_revision = self.damage_revision.wrapping_add(1);
        }
        self.health = health;
    }
    pub(super) fn bind_delay_episode(&mut self, now: Duration, buffer: f64) {
        self.delay_episode = self.target.next_registry_drop(buffer).map(|p| {
            crate::bot_traffic_costs::Episode::new(
                crate::bot_traffic_costs::Key {
                    generation: self.target.runtime.unwrap().generation,
                    objective: self.task.objective,
                    role_slot: self.role_slot,
                    passage: p.id,
                },
                now,
            )
        });
    }
    pub(super) fn idle_queued_waiter(&self, arrival: f64) -> bool {
        self.health > 0
            && self.drop_waiting.is_some()
            && self.drop_permit.is_none()
            && !self.drop_committed
            && self.target.runtime.is_some_and(|r| {
                matches!(r.phase, BotPhase::Complete)
                    && !r.navmesh_state.on_player
                    && r.physics_motion.is_some_and(|m| m.grounded)
                    && self
                        .drop_holding_goal
                        .is_some_and(|g| distance(g, r.position) <= arrival)
            })
    }
    pub(super) fn can_reconsider(&self, buffer: f64, arrival: f64) -> bool {
        let Some(r) = self.target.runtime else {
            return false;
        };
        let Some(p) = self.planned_drop(buffer).or(self.drop_queue_passage) else {
            return false;
        };
        self.health > 0
            && self.drop_permit.is_none()
            && !self.drop_committed
            && self.traffic_yield.is_none()
            && !self.drop_resume
            && !self.drop_reroute
            && !self.drop_retreat
            && !self.drop_egress
            && !self.drop_retreat_preentry
            && !self.task.recovering
            && self.task.role_goal.is_some()
            && !r.navmesh_state.on_player
            && !r.navmesh_state.navigation_aborted
            && r.physics_motion.is_some_and(|m| m.grounded)
            && p.phase == DropPhase::Approaching
            && !intersects(
                crate::actor_collision::Bounds::body(r.physical_position(), Default::default()),
                p.protected_bounds,
            )
            && self.drop_holding_goal.is_none_or(|g| {
                self.drop_approach_ready
                    && matches!(r.phase, BotPhase::Complete)
                    && distance(g, r.position) <= arrival
            })
    }
    pub(super) fn supply_passage_seek(&self) -> Option<&crate::bot_resupply::Seek> {
        self.resupply_seek
            .as_ref()
            .filter(|seek| seek.owns(self) && seek.allowed_drop_id().is_some())
    }

    fn supply_allows_passage(&self, drop_id: u32) -> bool {
        !self.has_supply_action()
            || self.supply_passage_seek().is_some_and(|seek| {
                seek.allowed_drop_id() == Some(drop_id) && !seek.cancellation_pending()
            })
    }

    /// One bot's movement or idle step failed. A failing bot must not stop
    /// the world tick: before this, the first such error returned from the
    /// whole bot pass, every bot after it in index order stood still and
    /// every later world phase (objectives, waves, firearms) was skipped, on
    /// every tick from then on. A live-data headless Domination run froze so
    /// for 950 s. The bot's move is abandoned and its task planned again;
    /// the failure is recorded at most once a second per bot.
    fn step_failed(
        &mut self,
        id: u16,
        reason: &'static str,
        moving: bool,
        now: Duration,
    ) -> Option<Value> {
        self.target.pending_move = None;
        if let Some(runtime) = self.target.runtime.as_mut() {
            if matches!(runtime.phase, BotPhase::Relocating) {
                runtime.phase = BotPhase::Complete;
            }
            runtime.navmesh_state.navigation_aborted = true;
            runtime.last_update = now;
        }
        if moving {
            self.task.replan_from_here(now);
        }
        if self
            .step_failed_at
            .is_some_and(|at| now.saturating_sub(at) < Duration::from_secs(1))
        {
            return None;
        }
        self.step_failed_at = Some(now);
        let r = self.target.runtime?;
        Some(
            json!({"op":"bot_step_failed","timestamp_ms":now.as_millis() as u64,"object_index":id,
            "generation":r.generation,"reason":reason,"moving":moving,"position":r.position,
            "motion":r.physics_motion}),
        )
    }
    fn release_supply_passage(&mut self, drop_id: u32, cleared: bool) {
        // Freeze the still-owned parent at this safe pose. The seek must query a
        // fresh walking continuation before it can follow another segment.
        self.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
        self.holding_access = None;
        self.drop_approach_ready = false;
        self.drop_queue_approach.clear();
        self.drop_resume_failure_at = None;
        self.drop_queue_passage = None;
        self.drop_queue_since = None;
        self.drop_holding_goal = None;
        self.drop_resume = false;
        self.drop_retreat = false;
        self.drop_egress = false;
        self.drop_reroute = false;
        self.drop_retreat_preentry = false;
        self.resupply_seek
            .as_mut()
            .unwrap()
            .passage_released(drop_id, cleared);
    }

    pub(super) fn planned_drop(&self, entry_buffer_m: f64) -> Option<DropPassage> {
        let runtime = self.target.runtime?;
        let route = self.target.registry_route()?;
        route
            .waypoint_kinds
            .iter()
            .enumerate()
            .filter_map(|(i, kind)| (*kind == navmesh::WaypointKind::DropStart).then_some(i))
            .find_map(|i| {
                let id = route.waypoint_drop_ids[i]?;
                if self.cleared_drop_routes.get(&id) == Some(&(runtime.generation, runtime.since)) {
                    return None;
                }
                self.target
                    .registry_drop_status(id, entry_buffer_m)
                    .filter(|p| p.phase != DropPhase::Cleared)
            })
    }
    pub(crate) fn snapshot(
        &self,
        now: Duration,
        profile: wire_profile::WireProfile,
        mark_final_deaths: bool,
    ) -> Result<Vec<u8>, &'static str> {
        let runtime = self.target.runtime.ok_or("bot_runtime_missing")?;
        let descent = self.descent.filter(|_| self.health > 0);
        let climb = self.climb.filter(|_| self.health > 0);
        let seat = self.seat.filter(|_| self.health > 0);
        let physical = replication::CharacterRespawn {
            sequence: 1,
            timestamp_ms: now.as_millis() as u32,
            object_index: self.target.object_index,
            state: if self.health == 0 {
                weapon_scavenge::death_state(mark_final_deaths, self.downed.is_none())
            } else if descent.is_some() {
                crate::bot_parachute::parachute_state()
            } else if let Some(climb) = climb {
                climb.state()
            } else if let Some(seat) = seat {
                seat.state()
            } else {
                replication::CharacterState {
                    state: 1,
                    stance: self.stance,
                    user_data: [0; 3],
                }
            },
            // A recipient that meets the bot under its parachute sees it at
            // its current height.
            position: descent.map_or(runtime.position, |d| d.position(now)),
            pitch: self.firearm.packed_pitch(),
            yaw: self.yaw,
            damage: self.damage,
        };
        let mut loadout = self.target.loadout.clone();
        loadout.primary = self.firearm.item(loadout.primary);
        dummy::character_snapshot(
            self.target.object_index,
            1,
            now.as_millis() as u32,
            &loadout,
            self.target.faction,
            profile,
            self.target
                .display_name
                .as_deref()
                .ok_or("bot_name_index")?,
            self.target.squad,
            Some(&physical),
            self.appearance(),
        )
    }
    /// Head and voice presented in the character's MagCharacterInfo.
    pub(super) fn appearance(&self) -> dummy::Appearance {
        self.kit
            .as_ref()
            .map_or_else(Default::default, |kit| dummy::Appearance {
                head: kit.head,
                voice: kit.voice,
            })
    }
}
/// The side a shrinking population retires a bot from: the fullest, ties to
/// the higher team (two teams: team 0 only when it has more).
fn fullest_side(counts: impl Iterator<Item = (u8, usize)>) -> u8 {
    counts
        .max_by_key(|&(team, count)| (count, team))
        .map_or(0, |(team, _)| team)
}
/// The order a growing population tries its sides in: the emptiest first,
/// ties to the lower team (two teams: team 0 unless it has more).
fn fill_order(counts: impl Iterator<Item = (u8, usize)>) -> Vec<u8> {
    let mut order: Vec<_> = counts.collect();
    order.sort_by_key(|&(team, count)| (count, team));
    order.into_iter().map(|(team, _)| team).collect()
}
fn regional_slot_source_active(catalog: &spawn_catalog::SpawnCatalog, slot: &BotSlot) -> bool {
    let (Some(squad), Some(source)) = (slot.squad, slot.source_spawn) else {
        return false;
    };
    catalog
        .selected_squad(squad)
        .is_some_and(|s| s.team == slot.team)
        && catalog
            .available_for_squad(squad)
            .is_some_and(|points| points.contains(&source))
        && catalog.point_active(source)
        && catalog.point(source).is_some_and(|point| {
            matches!(
                point.kind,
                spawn_catalog::SpawnKind::Insertion
                    | spawn_catalog::SpawnKind::Alternate
                    | spawn_catalog::SpawnKind::OnFoot
            )
        })
}

/// The body a bot occupies in the actor grid: the default box, or the
/// runtime capsule (only its dimensions matter there).
fn grid_body(body: bot_physics::Body) -> bot_physics::Body {
    bot_physics::Body::default().with_shape(body.shape)
}
/// Reserve a bot's current pose: its capsule for a capsule body, the default
/// box (as before capsule bodies) otherwise.
pub(crate) fn reserve_pose(
    actors: &mut crate::actor_collision::ActorGrid,
    id: u16,
    feet: [f64; 3],
    body: bot_physics::Body,
) -> Result<(), &'static str> {
    actors.insert_reserved_body(id, feet, grid_body(body))
}
/// Reserve the space a bot's move covered: the capsule trail along its path
/// for a capsule body, the swept box (keeping its current pose) otherwise.
fn reserve_path(
    actors: &mut crate::actor_collision::ActorGrid,
    id: u16,
    reservation: crate::actor_collision::Reservation,
    body: bot_physics::Body,
) -> Result<(), &'static str> {
    if body.shape.capsule().is_some() {
        actors.insert_reserved_path(id, &reservation.path, grid_body(body), reservation.bounds)
    } else {
        actors.insert_reserved_path(
            id,
            &reservation.path[1..],
            grid_body(body),
            reservation.bounds,
        )
    }
}
pub(crate) fn human_in_actor_grid(a: &Active, now: Duration) -> bool {
    a.ready_for_updates
        && a.entered_game
        && a.initial_objects.is_some()
        && a.spawn_delta.is_some()
        && a.life.is_alive()
        && !a.is_mounted()
        && a.tracking.sample.is_some()
        && now.saturating_sub(a.last_event) < IDLE_TIMEOUT
}

impl<W: Write> Engine<W> {
    /// A permit holder frozen too long (`holder_stall`) has given its permit
    /// up. One frozen inside its passage stands at the passage's landing when
    /// a body fits there on supported ground (nobody else there, on the
    /// walking mesh); otherwise, and for a holder that never entered, it
    /// stays where it is. Either way it leaves the passage, its route is
    /// dropped and its task is planned again from where it now stands.
    fn recover_stalled_holder(
        &mut self,
        owner: &PassageOwner,
        drop_id: u32,
        actors: &mut crate::actor_collision::ActorGrid,
        now: Duration,
    ) -> Result<Value, &'static str> {
        let id = owner.life.id;
        let body = self.bot_movement_body();
        let landing = owner.passage.landing;
        // Already down on the landing's floor (it only stopped short of
        // walking clear): it stays where it is.
        let down = self
            .bot_registry
            .bots
            .get(&id)
            .and_then(|b| b.target.runtime)
            .and_then(|r| r.physics_motion)
            .is_some_and(|m| {
                m.grounded
                    && (m.position[1] - landing[1]).abs() <= body.max_step
                    && self
                        .navmesh_world
                        .as_ref()
                        .is_none_or(|mesh| mesh.component_id(m.position).is_ok())
            });
        let placed = if owner.cert_started
            && !down
            && !actors.occupied(id, landing, actors.probe())?
            && let Ok(terrain) =
                bot_physics::WorldTerrain::new(self.collision_world.as_ref(), self.map_name())
            && let Ok(start) = terrain.start_motion(landing, body)
            && let Ok(settled) = terrain
                .with_actors(crate::actor_collision::Query {
                    grid: actors,
                    actor: id,
                })
                .advance(start, [0.; 3], 0.5, body)
            && settled.grounded
            && (settled.position[1] - landing[1]).abs() <= body.max_step
            && self
                .navmesh_world
                .as_ref()
                .is_none_or(|mesh| mesh.component_id(settled.position).is_ok())
        {
            Some(settled)
        } else {
            None
        };
        let Some(b) = self.bot_registry.bots.get_mut(&id).filter(|b| {
            b.target
                .runtime
                .is_some_and(|r| r.generation == owner.life.generation)
        }) else {
            return Ok(
                json!({"op":"bot_drop_owner_recovery","timestamp_ms":now.as_millis() as u64,"drop_id":drop_id,"object_index":id,"generation":owner.life.generation,"placed":false,"life_gone":true}),
            );
        };
        let mut runtime = b.target.runtime.unwrap();
        let from = runtime.position;
        if let Some(motion) = placed {
            let position = replication::CharacterPosition {
                x: motion.position[0] as f32,
                y: motion.position[1] as f32,
                z: motion.position[2] as f32,
            };
            let mut navmesh = development_bot_movement::NavmeshRuntime::default();
            if runtime.navmesh_state.fall.is_some() {
                let mut fall = fall_damage::PhysicalTracker::default();
                fall.reset(runtime.generation, motion)?;
                navmesh.fall = Some(fall);
            }
            navmesh.movement = runtime.navmesh_state.movement;
            runtime.position = position;
            runtime.physics_motion = Some(motion);
            runtime.navmesh_state = navmesh;
            b.target.position = position;
            self.bot_registry.reservations.remove(&id);
            // Later checks this pass (another frozen holder's landing) see it.
            reserve_pose(actors, id, motion.position, body)?;
        }
        runtime.navigation_waypoint = 0;
        runtime.phase = BotPhase::Complete;
        runtime.since = now;
        runtime.last_update = now;
        runtime.navmesh_state.navigation_aborted = false;
        b.target.runtime = Some(runtime);
        b.target.pending_move = None;
        b.drop_queue_passage = None;
        b.drop_queue_since = None;
        b.drop_holding_goal = None;
        b.drop_resume = false;
        b.drop_retreat = false;
        b.drop_retreat_preentry = false;
        b.drop_egress = false;
        b.delay_episode = None;
        b.task.replan_from_here(now);
        Ok(
            json!({"op":"bot_drop_owner_recovery","timestamp_ms":now.as_millis() as u64,"drop_id":drop_id,
            "object_index":id,"generation":owner.life.generation,"entered":owner.cert_started,
            "stalled_ms":now.saturating_sub(owner.progress_at).as_millis() as u64,
            "from":from,"landing":landing,"placed":placed.is_some(),"position":runtime.position}),
        )
    }
    pub(super) fn bot_movement_body(&self) -> bot_physics::Body {
        self.navmesh_world
            .as_ref()
            .map_or_else(bot_physics::Body::default, |mesh| mesh.body())
    }

    /// Varied bot kits for this world's bots. Every kit and apparel item is
    /// checked against the loaded item catalog and both match factions.
    pub fn with_bot_kits(
        mut self,
        kits: std::sync::Arc<crate::bot_kits::Catalog>,
    ) -> Result<Self, &'static str> {
        self.install_bot_kits(Some(kits))?;
        Ok(self)
    }
    pub(crate) fn install_bot_kits(
        &mut self,
        kits: Option<std::sync::Arc<crate::bot_kits::Catalog>>,
    ) -> Result<(), &'static str> {
        if let Some(catalog) = &kits {
            catalog.validate_items(&self.item_catalog)?;
            let profile = self.match_profile();
            for &faction in profile.factions.iter() {
                if !catalog.covers(faction) {
                    return Err("bot_kits_missing_match_faction");
                }
            }
        }
        self.bot_kits = kits;
        Ok(())
    }
    /// The kit a newly joining bot carries for all its lives: a varied kit
    /// when a kit catalog is installed, otherwise the faction bootstrap kit.
    fn bot_life_kit(
        &self,
        faction: u8,
        squad: replication::SquadAddress,
        role_slot: u8,
        name_index: u16,
    ) -> Result<(replication::CharacterLoadout, Option<BotKit>), &'static str> {
        let Some(kits) = self.bot_kits.as_ref() else {
            let inventory = self
                .item_catalog
                .bootstrap_default_inventory_index(faction)
                .ok_or("missing_retail_target_loadout")?;
            let loadout = self
                .item_catalog
                .bootstrap_loadout(faction, inventory)
                .ok_or("missing_retail_target_loadout")?;
            return Ok((loadout, None));
        };
        use crate::bot_kits::Role;
        let config = self.bot_registry.config.as_ref().unwrap();
        let engineer_tool = self
            .bot_repair_tool()
            .map(|tool| tool.item_id)
            .filter(|&tool| self.item_catalog.is_retail_repair_tool(tool));
        let assigned = if config.healing.medic(role_slot) {
            Some(Role::Medic)
        } else if config.repair.enabled
            && config.repair.engineer_role_slots.contains(&role_slot)
            && engineer_tool.is_some()
        {
            Some(Role::Engineer)
        } else {
            None
        };
        let squad_roles: Vec<_> = self
            .bot_registry
            .bots
            .values()
            .filter(|b| b.target.squad == squad)
            .filter_map(|b| b.kit.as_ref().map(|k| k.role))
            .collect();
        let chosen = kits.choose(
            &self.item_catalog,
            crate::bot_kits::Request {
                faction,
                name_index,
                salt: self
                    .selected_match
                    .as_ref()
                    .map_or("", |m| m.formation_id.as_str()),
                assigned,
                squad_roles: &squad_roles,
            },
        )?;
        Ok((
            chosen.loadout,
            Some(BotKit {
                id: chosen.kit_id,
                role: chosen.role,
                head: chosen.head,
                voice: chosen.voice,
            }),
        ))
    }
    pub fn with_bot_population(
        mut self,
        mut config: BotPopulation,
        total: usize,
    ) -> Result<Self, &'static str> {
        if self.match_profiles.is_some() {
            return Err("match_profiles_unsupported_world_extras");
        }
        if config.objective_policy.is_none() {
            config.objective_policy = Some(ObjectivePolicy::bundled());
        }
        config.validate()?;
        if self.development_dummy_enabled() {
            return Err("bot_population_conflicts_with_legacy_dummy");
        }
        if total > self.bot_names.len() {
            return Err("bot_names_insufficient_capacity");
        }
        let teams = self.team_count();
        if !(2..=256).contains(&total)
            || total > self.admission_capacity_for(20231)
            || total > self.match_profile().team_capacity * teams.len()
        {
            return Err("bot_population_capacity");
        }
        // Every slot plays one of this world's teams.
        for slot in &config.slots {
            if !teams.contains(slot.team) {
                return Err("invalid_bot_team");
            }
            if let Some(squad) = slot.squad {
                replication::SquadAddress::from_index_for_teams(teams, squad)?;
            }
        }
        if config.map_name != self.map_name() {
            return Err("bot_population_map_profile_mismatch");
        }
        if config.autonomous
            && total > 32
            && config
                .slots
                .iter()
                .any(|s| s.squad.is_none() || s.source_spawn.is_none())
        {
            return Err("bot_population_full_match_spawn_binding_required");
        }
        if config.regional_team.is_none() {
            for team in teams.teams() {
                if config.slots.iter().filter(|s| s.team == team).count()
                    < total.div_ceil(teams.len())
                {
                    return Err("bot_population_insufficient_slots");
                }
            }
        }
        if let Some(mesh) = &self.navmesh_world
            && (config.autonomous || config.slots.iter().any(|s| s.goal.is_some()))
            && mesh
                .artifact()
                .drop_links
                .iter()
                .any(|link| (link.speed - retail_movement::WALK_FORWARD_MPS).abs() > 1e-9)
        {
            return Err("bot_navmesh_drop_speed_profile");
        }
        for &faction in self.match_profile().factions.iter() {
            let index = self
                .item_catalog
                .bootstrap_default_inventory_index(faction)
                .ok_or("missing_retail_target_loadout")?;
            let kit = self
                .item_catalog
                .bootstrap_loadout(faction, index)
                .ok_or("missing_retail_target_loadout")?;
            if config.firearms.enabled {
                crate::bot_firearms::validate_weapon_recoil(&self.item_catalog, &kit)?;
            }
        }
        if let Some(mesh) = &self.navmesh_world
            && mesh.artifact().movement_profile_sha256.is_some()
        {
            mesh.validate_coverage(
                self.collision_world
                    .as_ref()
                    .ok_or("bot_navmesh_geometry_unavailable")?,
            )
            .map_err(|e| e.0)?;
        }
        // Ladders join islands of the mesh bots walk; without one there is
        // nothing to join and they are refused.
        if !config.ladder_links.is_empty() {
            crate::bot_escalation_objectives::ladders::validate_on_mesh(
                self.navmesh_world
                    .as_ref()
                    .ok_or("ladder_links_require_navmesh")?,
                &config.ladder_links,
            )?;
        }
        if self
            .navmesh_world
            .as_ref()
            .and_then(|mesh| mesh.regional_coverage())
            .is_some()
            && (config.regional_collision.is_none() || config.autonomous)
        {
            return Err("bot_regional_walking_requires_fixed_region");
        }
        let regional_static = config
            .regional_collision
            .as_ref()
            .map(|scope| {
                let world = scope.static_world(&self)?;
                scope.validate_spawn_clearance(&self)?;
                if let Some(mesh) = &self.navmesh_world {
                    scope.validate_navmesh(mesh.artifact())?;
                }
                self.acquisition_gameplay
                    .as_ref()
                    .ok_or("bot_regional_structural_unavailable")?
                    .bot_regional_structural_bounds(&scope.structural_clv_sha256, &mut 262_144)?;
                Ok(scope.guarded_world(world, &[]))
            })
            .transpose()?;
        let terrain = bot_physics::WorldTerrain::new(
            regional_static.as_ref().or(self.collision_world.as_ref()),
            self.map_name(),
        )
        .map_err(|e| e.code())?;
        let body = self.bot_movement_body();
        if config.slots.iter().any(|s| s.squad.is_some())
            && config.slots.iter().any(|s| s.squad.is_none())
        {
            return Err("bot_population_mixed_spawn_binding");
        }
        if config.regional_team.is_none()
            && config.slots.iter().all(|s| s.squad.is_some())
            && total == self.match_profile().team_capacity * teams.len()
        {
            for squad in &self
                .spawn_catalog
                .as_ref()
                .ok_or("spawn_catalog_unavailable")?
                .map_pool()
                .squads
            {
                if config
                    .slots
                    .iter()
                    .filter(|s| s.squad == Some(squad.index))
                    .count()
                    < self.match_profile().squad_capacity
                {
                    return Err("bot_population_insufficient_squad_slots");
                }
            }
        }
        for slot in &mut config.slots {
            if let (Some(squad), Some(source)) = (slot.squad, slot.source_spawn) {
                let catalog = self
                    .spawn_catalog
                    .as_ref()
                    .ok_or("spawn_catalog_unavailable")?;
                if !catalog
                    .available_for_squad(squad)
                    .is_some_and(|available| available.contains(&source))
                {
                    return Err("bot_spawn_binding_not_authored_for_squad");
                }
                let anchor = catalog
                    .point(source)
                    .filter(|s| {
                        s.active
                            && !matches!(
                                s.kind,
                                spawn_catalog::SpawnKind::Unsupported
                                    | spawn_catalog::SpawnKind::BunkerPassenger
                                    | spawn_catalog::SpawnKind::VehiclePassenger
                            )
                    })
                    .ok_or("bot_spawn_binding_inactive")?;
                if config.regional_team.is_some() {
                    if !regional_slot_source_active(catalog, slot)
                        || slot.position != anchor.position
                    {
                        return Err("bot_population_regional_spawn_source_mismatch");
                    }
                    let scope = config.regional_collision.as_ref().unwrap();
                    if slot
                        .goal
                        .is_some_and(|goal| !scope.contains_body(point(goal), body))
                    {
                        return Err("bot_population_regional_goal_outside");
                    }
                } else if (slot.position.x - anchor.position.x)
                    .hypot(slot.position.z - anchor.position.z)
                    > 8.
                {
                    return Err("bot_spawn_binding_offset_limit");
                }
            }
            terrain
                .require_horizontal_coverage(point(slot.position), point(slot.position), body)
                .map_err(|e| e.code())?;
            let motion = terrain
                .start_motion(point(slot.position), body)
                .map_err(|e| e.code())?;
            let motion = terrain
                .advance(motion, [0.; 3], 1., body)
                .map_err(|e| e.code())?;
            if !motion.grounded || motion.blocked {
                return Err("bot_population_unsupported_spawn");
            }
            slot.position = position(motion.position);
            if slot.goal.is_some() || config.autonomous {
                self.navmesh_world
                    .as_ref()
                    .ok_or("bot_navmesh_unavailable")?
                    .validate_coverage(
                        self.collision_world
                            .as_ref()
                            .ok_or("bot_navmesh_geometry_unavailable")?,
                    )
                    .map_err(|e| e.0)?;
            }
        }
        config.validate()?;
        self.bot_registry = BotRegistry {
            config: Some(config),
            total,
            ..Default::default()
        };
        Ok(self)
    }
    pub(crate) fn registry_bot_loadout(&self, id: u16) -> Option<&replication::CharacterLoadout> {
        self.bot_registry.bots.get(&id).map(|b| &b.target.loadout)
    }
    pub(crate) fn is_registry_bot(&self, id: u16) -> bool {
        self.bot_registry.bots.contains_key(&id)
    }
    /// Current authoritative human tracking and living bots only. Recent swept
    /// bot bounds reserve published paths, so later bots cannot cross them.
    pub(super) fn actor_grid(
        &self,
        now: Duration,
    ) -> Result<crate::actor_collision::ActorGrid, &'static str> {
        use crate::actor_collision::ActorGrid;
        let mut grid = ActorGrid::with_probe_shape(self.bot_movement_body().shape);
        // Bodies take the runtime body's shape (a box unless a body profile
        // selects a capsule); only its dimensions matter here.
        let body = bot_physics::Body::default().with_shape(self.bot_movement_body().shape);
        for a in self
            .active
            .iter()
            .chain(self.peers.values())
            .filter(|a| human_in_actor_grid(a, now))
        {
            if let Some(sample) = a.tracking.sample {
                grid.insert_body(a.reservation.player, point(sample.position), body)?;
            }
        }
        for bot in self
            .bot_combat_snapshots()
            .into_iter()
            .filter(|b| b.health_quarter_points > 0)
        {
            let physical = self
                .bot_registry
                .bots
                .get(&bot.object_index)
                .and_then(|b| b.target.runtime)
                .or_else(|| {
                    self.active
                        .iter()
                        .chain(self.peers.values())
                        .filter_map(|a| a.development_target.as_ref())
                        .find(|t| t.object_index == bot.object_index)
                        .and_then(|t| t.runtime)
                })
                .map_or_else(|| point(bot.position), BotRuntime::physical_position);
            if let Some((reserved, until)) = self.bot_registry.reservations.get(&bot.object_index)
                && *until > now
            {
                if body.shape.capsule().is_some() {
                    // A capsule bot reserves the path its capsule followed.
                    let [from, to] = reserved.path;
                    grid.insert_reserved_path(
                        bot.object_index,
                        &[from, to, physical],
                        body,
                        reserved.bounds,
                    )?;
                } else {
                    grid.insert_reserved_path(
                        bot.object_index,
                        &[physical],
                        body,
                        reserved.bounds,
                    )?;
                }
            } else {
                grid.insert_reserved_body(bot.object_index, physical, body)?;
            }
        }
        for (&id, bot) in &self.bot_registry.bots {
            if bot.health > 0 && bot.progress.passing(now) {
                grid.set_passing(id);
            }
            if bot.health > 0 && bot.progress.leaving_structures(now) {
                grid.set_structure_passing(id);
            }
        }
        Ok(grid)
    }
    /// Every bot that can be shot or run into, dead ones included: the bots
    /// on foot, since seated people cannot be.
    pub fn bot_combat_snapshots(&self) -> Vec<BotCombatSnapshot> {
        self.bot_snapshots(|bot| !bot.seated())
    }
    /// Every bot that scans and surveillance can find: the
    /// [`Self::bot_combat_snapshots`] and the seated bots, since seated
    /// players are found too.
    pub(crate) fn detectable_bots(&self) -> Vec<BotCombatSnapshot> {
        self.bot_snapshots(|_| true)
    }
    fn bot_snapshots(&self, include: impl Fn(&WorldBot) -> bool) -> Vec<BotCombatSnapshot> {
        let mut result: Vec<_> = self
            .bot_registry
            .bots
            .iter()
            .filter(|(_, b)| include(b))
            .map(|(&object_index, b)| {
                let r = b.target.runtime.unwrap();
                BotCombatSnapshot {
                    object_index,
                    generation: r.generation,
                    position: r.position,
                    health_quarter_points: b.health,
                    team: b.target.squad.team(),
                    yaw: Some(b.yaw),
                }
            })
            .collect();
        for a in self.active.iter().chain(self.peers.values()) {
            if a.dummy_created
                && let Some(t) = &a.development_target
                && let Some(r) = t.runtime
            {
                result.push(BotCombatSnapshot {
                    object_index: t.object_index,
                    generation: r.generation,
                    position: r.position,
                    health_quarter_points: a.dummy_health.unwrap_or(0),
                    team: t.squad.team(),
                    yaw: None,
                });
            }
        }
        result
    }
    /// The generation of every one of [`Self::detectable_bots`] for Character
    /// `index`, in that order, without building the snapshot of every other
    /// bot. Detection identities are made from it.
    pub(crate) fn bot_combat_generations(&self, index: u16) -> impl Iterator<Item = u32> + '_ {
        let bot = self
            .bot_registry
            .bots
            .get(&index)
            .map(|b| b.target.runtime.unwrap().generation);
        let dummies = self
            .active
            .iter()
            .chain(self.peers.values())
            .filter_map(move |a| {
                let t = a.development_target.as_ref().filter(|_| a.dummy_created)?;
                let r = t.runtime?;
                (t.object_index == index).then_some(r.generation)
            });
        bot.into_iter().chain(dummies)
    }
    /// Whether this bot lies on the field waiting for a medic. It has no health
    /// then either, but is not dead.
    pub(crate) fn bot_is_downed(&self, index: u16) -> bool {
        let bot = self.bot_registry.bots.get(&index);
        bot.is_some_and(|bot| bot.downed.is_some())
    }
    /// The number of [`Self::detectable_bots`]. Detection visits the Character
    /// slots below the world's count of characters, and a seated bot still
    /// fills its slot: without it the highest slot would never be visited.
    pub(crate) fn bot_combat_snapshot_count(&self) -> usize {
        self.bot_registry.bots.len()
            + self
                .active
                .iter()
                .chain(self.peers.values())
                .filter(|a| {
                    a.dummy_created
                        && a.development_target
                            .as_ref()
                            .is_some_and(|t| t.runtime.is_some())
                })
                .count()
    }
    /// External damage admission publishes once; planned events use commit_bot_damage
    /// after their audit record and provide their own already-staged publication.
    pub fn apply_bot_damage(
        &mut self,
        id: u16,
        generation: u32,
        damage: replication::CharacterDamage,
        now: Duration,
    ) -> Result<(), &'static str> {
        let packet = self
            .character_damage_update(
                2,
                now.as_millis() as u32,
                id,
                damage,
                damage.health_quarter_points == 0,
            )
            .encode_with_profile(self.wire_profile)?;
        self.commit_bot_damage(id, generation, damage, now)?;
        self.broadcast_bot_state_packet(id, packet);
        Ok(())
    }
    /// Commit terminal or ordinary damage to a living bot. Damage planned
    /// with [`Self::plan_bot_damage`] commits its downed outcome through
    /// [`Self::commit_planned_bot_damage`] instead.
    pub(crate) fn commit_bot_damage(
        &mut self,
        id: u16,
        generation: u32,
        damage: replication::CharacterDamage,
        now: Duration,
    ) -> Result<(), &'static str> {
        self.commit_planned_bot_damage(id, generation, damage, None, now)
    }
    /// `downed` is the bot's downed state after this hit, as planned: `Some`
    /// for a hit that downs it or a downed hit that does not finish it. A bot
    /// left with no health also leaves its seat: build the update that shows
    /// its death ([`Self::character_damage_update`]) before this.
    pub(crate) fn commit_planned_bot_damage(
        &mut self,
        id: u16,
        generation: u32,
        damage: replication::CharacterDamage,
        downed: Option<incapacitation::Downed>,
        now: Duration,
    ) -> Result<(), &'static str> {
        self.install_bot_damage(id, generation, damage, downed, now)?;
        if damage.health_quarter_points == 0 {
            self.tell_absent_clients_of_a_seated_death(id, damage, now)?;
            self.release_bot_seat(id, now)?;
        }
        Ok(())
    }
    /// [`Self::commit_planned_bot_damage`] without the seat, for a caller that
    /// frees it and tells the clients itself. The body of a bot that dies in a
    /// seat lies at the exit its update names, where the clients put it.
    pub(crate) fn install_bot_damage(
        &mut self,
        id: u16,
        generation: u32,
        damage: replication::CharacterDamage,
        downed: Option<incapacitation::Downed>,
        now: Duration,
    ) -> Result<(), &'static str> {
        let exit = (damage.health_quarter_points == 0)
            .then(|| self.seated_bot_death_exit(id))
            .flatten();
        if let Some(bot) = self.bot_registry.bots.get_mut(&id) {
            let mut runtime = bot.target.runtime.ok_or("bot_runtime_missing")?;
            if runtime.generation != generation
                || (bot.health == 0 && bot.downed.is_none())
                || damage.health_quarter_points > bot.health
                || (downed.is_some() != (damage.conditions & 2 != 0))
                || (downed.is_some() && damage.health_quarter_points != 0)
            {
                return Err("stale_bot_damage");
            }
            if let Some(current) = bot.downed.as_mut() {
                // Hits on a downed body only finish it or add to its budget.
                bot.damage = damage;
                match downed {
                    Some(next) => current.state = next,
                    None => {
                        bot.downed = None;
                        bot.task_before_down = None;
                        runtime.since = now;
                        runtime.last_update = now;
                    }
                }
                bot.target.runtime = Some(runtime);
                return Ok(());
            }
            // A body hit in the air goes down on its landing spot.
            let motion = bot.descent.map(|d| d.motion).or(runtime.physics_motion);
            bot.apply_damage_health(damage.health_quarter_points);
            bot.damage = damage;
            if bot.health == 0 {
                bot.descent = None;
                bot.downed = downed.map(|state| {
                    crate::bot_incapacitation::BotDowned::new(
                        state,
                        now,
                        motion,
                        &self.bot_registry.config,
                    )
                });
                bot.firearm = Default::default();
                bot.resupply = None;
                bot.resupply_seek = None;
                bot.resupply_planning = None;
                bot.resupply_planning_retry_at = Duration::ZERO;
                bot.healing = Default::default();
                bot.received_healing = None;
                runtime.phase = BotPhase::Dead;
                runtime.since = now;
                runtime.last_update = now;
                runtime.physics_motion = None;
                // A downed life resumes this task if it is revived.
                let task = std::mem::take(&mut bot.task);
                bot.task_before_down = bot.downed.is_some().then_some(task);
                bot.delay_episode = None;
                bot.reconsider = None;
                bot.reconsider_history.clear();
                bot.traffic_yield = None;
                bot.traffic_yield_cursor = 0;
                bot.traffic_progress = None;
                bot.holding_access = None;
                bot.drop_queue_passage = None;
                bot.drop_queue_since = None;
                bot.drop_holding_goal = None;
                bot.drop_resume = false;
                bot.drop_egress = false;
                bot.drop_retreat = false;
                bot.drop_retreat_preentry = false;
                bot.drop_reroute = false;
                bot.drop_resume_failure_at = None;
                bot.drop_queue_approach.clear();
                bot.holding_retry_at = Duration::ZERO;
                bot.drop_approach_ready = false;
                bot.drop_holding_attempt = 0;
                bot.drop_holding_misses = 0;
                self.bot_registry.reservations.remove(&id);
                bot.target.pending_move = None;
            }
            bot.target.runtime = Some(runtime);
            if let Some(exit) = exit {
                bot.lie_at(&exit);
            }
            return Ok(());
        }
        for a in self.active.iter_mut().chain(self.peers.values_mut()) {
            if let Some(t) = a.development_target.as_mut()
                && t.object_index == id
                && let Some(mut r) = t.runtime
            {
                if r.generation != generation
                    || !a
                        .dummy_health
                        .is_some_and(|hp| hp > 0 && damage.health_quarter_points <= hp)
                {
                    return Err("stale_bot_damage");
                }
                a.dummy_health = Some(damage.health_quarter_points);
                if damage.health_quarter_points == 0 {
                    r.phase = BotPhase::Dead;
                    r.since = now;
                    r.last_update = now;
                    r.physics_motion = None;
                    t.pending_move = None;
                }
                t.runtime = Some(r);
                return Ok(());
            }
        }
        Err("bot_not_found")
    }
    pub(super) fn broadcast_bot_packet(&mut self, packet: Vec<u8>) {
        // Shared character deltas (human lives, damage a bot deals) for ready
        // clients. A loading client (not ready_for_updates) is not drained and
        // is sent every bot again when ready, so queuing these for it would only
        // fill its bounded reliable queue. A bot's own state uses
        // `broadcast_bot_state_packet`, which also waits for the drain gate.
        // Ground vehicles are created once and never sent again: their updates
        // use `broadcast_ground_packet`.
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.initial_objects.is_some() && a.ready_for_updates)
        {
            recipient.queue_shared(packet.clone());
        }
    }
    /// Ground vehicle updates. A client's creation list is sent once, so it
    /// needs every later change, on its deploy screen (`ready_for_updates`
    /// false) too. The queue drains only once the client is ready and holds the
    /// whole list.
    ///
    /// A client without any of the list is no exception, although the list
    /// carries the state at the time it is sent. Rocket hits, driving and seat
    /// changes are queued for it by other senders and drain after the list. The
    /// changes from here must follow them, or the client would end on an older
    /// value.
    ///
    /// Damage alone can change on every world tick (a burning vehicle), which
    /// would fill the queue of a client that stays on its deploy screen. Only
    /// the last value matters, so it is noted here and sent once when the client
    /// is ready again (`events::control::client_ready`).
    pub(crate) fn broadcast_ground_packet(&mut self, packet: Vec<u8>) {
        let damaged = ground_vehicles::damage_only_vehicles(&packet, self.wire_profile);
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.initial_objects.is_some())
        {
            match &damaged {
                _ if recipient.ready_for_updates => recipient.queue_shared(packet.clone()),
                Some(vehicles) => recipient.missed_ground_damage.extend(vehicles),
                None => recipient.queue_state_shared(packet.clone()),
            }
        }
    }
    /// Objective world deltas, unlike bot frames, are never re-sent when a
    /// client returns from its deploy screen (`ready_for_updates` false). A
    /// client that already holds the objective bootstrap keeps receiving them
    /// there and drains them in order once ready; one still waiting for its
    /// bootstrap gets the current state in that snapshot instead.
    pub(crate) fn broadcast_objective_packet(&mut self, packet: Vec<u8>) {
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.receives_objective_state())
        {
            recipient.queue_state_shared(packet.clone());
        }
    }
    /// Shared spawn availability deltas. The initial objects carry the squad
    /// spawns a client starts from, and a client on its deploy screen needs
    /// every later change to choose a spawn.
    pub(crate) fn broadcast_spawn_packet(&mut self, packet: Vec<u8>) {
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.initial_objects.is_some())
        {
            recipient.queue_state_shared(packet.clone());
        }
    }
    /// Bot `index`'s own movement, life or removal, for the recipients that
    /// already hold its snapshot (see [`Self::tick_bots`]). A recipient still
    /// waiting for that snapshot gets the bot's current state in it, so these
    /// deltas would only fill its bounded queue, and would describe a Character
    /// its client has not created yet.
    pub(super) fn broadcast_bot_state_packet(&mut self, index: u16, packet: Vec<u8>) {
        let gate = self.shared_drain_gate();
        let known = &self.bot_registry.known;
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| {
                a.initial_objects.is_some()
                    && gate.admits(a)
                    && known
                        .get(&a.reservation.id)
                        .is_some_and(|bots| bots.contains(&index))
            })
        {
            recipient.queue_shared(packet.clone());
        }
    }
    /// A bot's seat change in a hospital: `joint` for the recipients
    /// [`Self::broadcast_bot_state_packet`] reaches, and `alone`, the hospital
    /// half, for any other that has created the hospitals. One that has the bot
    /// but takes no updates of it now has the change wait in its queue
    /// ([`Self::tell_absent_clients`]).
    pub(crate) fn broadcast_bot_seat_packets(
        &mut self,
        change: bot_absent_clients::SeatChange,
        joint: Vec<u8>,
        alone: Vec<u8>,
    ) -> Result<(), &'static str> {
        let index = change.bot;
        let gate = self.shared_drain_gate();
        let known = &self.bot_registry.known;
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.initial_objects.is_some())
        {
            if gate.admits(recipient)
                && known
                    .get(&recipient.reservation.id)
                    .is_some_and(|bots| bots.contains(&index))
            {
                recipient.queue_shared(joint.clone());
            } else if gate.admits(recipient) && !recipient.created_bots.contains(&index) {
                recipient.queue_shared(alone.clone());
            }
        }
        self.tell_absent_clients(change, &[joint], &[alone])?;
        self.show_bot_again(index);
        Ok(())
    }
    /// A bot's change of seat in a ground vehicle: `joint` for the recipients
    /// [`Self::broadcast_bot_state_packet`] reaches, and `alone`, what the
    /// vehicle itself has of it, for any other that has created the vehicle.
    /// One that has the bot but takes no updates of it now has the change wait
    /// in its queue ([`Self::tell_absent_clients`]).
    pub(crate) fn broadcast_bot_ground_packets(
        &mut self,
        change: bot_absent_clients::SeatChange,
        joint: &[Vec<u8>],
        alone: &[Vec<u8>],
    ) -> Result<(), &'static str> {
        self.bot_registry.ground_seats_used = true;
        let gate = self.shared_drain_gate();
        // Every admitted client has created all vehicles.
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.initial_objects.is_some() && gate.admits(a))
        {
            let packets = if self
                .bot_registry
                .shown_to(&recipient.reservation.id, change.bot)
            {
                joint
            } else if !recipient.created_bots.contains(&change.bot) {
                alone
            } else {
                &[]
            };
            for packet in packets {
                recipient.queue_shared(packet.clone());
            }
        }
        self.tell_absent_clients(change, joint, alone)?;
        self.show_bot_again(change.bot);
        Ok(())
    }
    /// Give bot `index`'s whole state once more to the clients that know it but
    /// miss an update sent now, such as one on its deploy screen: each gets a
    /// new snapshot when it is ready ([`Self::tick_bots`]).
    pub(crate) fn show_bot_again(&mut self, index: u16) {
        let gate = self.shared_drain_gate();
        for recipient in self.peers.values().chain(self.active.iter()) {
            if !gate.admits(recipient)
                && self.bot_registry.shown_to(&recipient.reservation.id, index)
                && let Some(known) =
                    Arc::make_mut(&mut self.bot_registry.known).get_mut(&recipient.reservation.id)
            {
                known.remove(&index);
            }
        }
    }
    pub(super) fn broadcast_known_bot_heal(&mut self, index: u16, packet: Vec<u8>) {
        let known = &self.bot_registry.known;
        for recipient in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|actor| {
                actor.ready_for_updates
                    && actor.initial_objects.is_some()
                    && known
                        .get(&actor.reservation.id)
                        .is_some_and(|bots| bots.contains(&index))
            })
        {
            recipient.queue_shared(packet.clone());
        }
    }

    pub(super) fn retire_bot_for_human(
        &mut self,
        index: u16,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if let Some(bot) = self.bot_registry.bots.get(&index) {
            let r = bot.target.runtime.unwrap();
            self.release_retiring_bot_objectives(
                objective_control::ObjectiveActor {
                    player: index,
                    team: bot.target.squad.team(),
                    generation: r.generation,
                    position: r.position,
                },
                now,
                wall,
            )?;
            self.release_bot_seat(index, now)?;
        }
        if self.bot_registry.bots.remove(&index).is_some() {
            self.retire_damage_attacker(index);
            self.bot_registry.reservations.remove(&index);
            // A queue entry must not outlive its bot: the next admission pass
            // reads the owner's approach lane from the registry.
            for (drop_id, life, role) in self.bot_registry.forget_passage_entries(index) {
                self.record(
                    json!({"op":"bot_drop_admission","timestamp_ms":now.as_millis() as u64,
                        "drop_id":drop_id,"object_index":life.id,"generation":life.generation,
                        "action":"released","reason":"retired_for_human","queue_role":role}),
                    wall,
                )?;
            }
            let packet = replication::multiplayer::CharacterRemoval {
                sequence: 1,
                timestamp_ms: now.as_millis() as u32,
                player: index,
            }
            .encode_with_profile(self.wire_profile)?;
            let gate = self.shared_drain_gate();
            self.broadcast_bot_state_packet(index, packet.clone());
            // One that takes no bot updates now, such as one on its deploy
            // screen, still has the bot. Nothing tells it of this later.
            for recipient in self.peers.values_mut().chain(self.active.iter_mut()) {
                let current = gate.admits(recipient)
                    && self
                        .bot_registry
                        .known
                        .get(&recipient.reservation.id)
                        .is_some_and(|known| known.contains(&index));
                if recipient.forget_bot(index) && !current {
                    recipient.queue_uncounted(std::slice::from_ref(&packet));
                }
            }
            for known in Arc::make_mut(&mut self.bot_registry.known).values_mut() {
                known.remove(&index);
            }
            self.bot_registry.stats_publication.retire(index);
            self.queue_roster(now)?;
        }
        Ok(())
    }
    /// The wave deadline a dead bot's next life is due at, once reached.
    /// Once a dead life reaches its wave, the deadline is retained through an
    /// occupied spawn and the team's clock rollover.
    pub(crate) fn due_bot_respawn(
        &self,
        id: u16,
        now: Duration,
        respawn_delays: impl Into<crate::teams::PerTeam<u32>>,
    ) -> Result<Option<Duration>, &'static str> {
        let respawn_delays = respawn_delays.into();
        let bot = &self.bot_registry.bots[&id];
        // A downed bot joins its wave only once it bleeds out or is finished.
        if bot.health != 0 || bot.downed.is_some() {
            return Ok(None);
        }
        let runtime = bot.target.runtime.ok_or("bot_runtime_missing")?;
        let config = self.bot_registry.config.as_ref().unwrap();
        if config.regional_team.is_some()
            && self.spawn_catalog.as_ref().is_none_or(|catalog| {
                !regional_slot_source_active(catalog, &config.slots[bot.slot])
            })
        {
            return Ok(None);
        }
        let team = usize::from(bot.target.squad.team());
        let deadline = match bot.due_respawn_wave {
            Some((generation, deadline)) if generation == runtime.generation => deadline,
            _ => match self.team_waves[team] {
                Some(clock) => clock.next_after(runtime.since)?,
                None => runtime
                    .since
                    .saturating_add(Duration::from_millis(respawn_delays[team].into())),
            },
        };
        Ok((now >= deadline).then_some(deadline))
    }
    pub(crate) fn tick_bots(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        if self.match_terminal.is_some() {
            for bot in self.bot_registry.bots.values_mut() {
                bot.task.operator = false;
            }
            return Ok(Vec::new());
        }
        let mark_final_deaths = self.marks_final_deaths();
        self.tick_legacy_bot(now, wall)?;
        if !self.bot_registry.enabled() || self.wire_profile.application_id() != 20231 {
            return Ok(Vec::new());
        }
        if !self
            .peers
            .values()
            .chain(self.active.iter())
            .any(|a| a.ready_for_updates && a.initial_objects.is_some())
        {
            return Ok(Vec::new());
        }
        // Route defender spawns off the tick while the side waits for its
        // first wave (see `prefetch_bot_spawn_routes`).
        self.prefetch_bot_spawn_routes(now, wall)?;
        // Start the first population once a real human reaches on foot, or
        // once a side's first wave is due (see `bot_team_first_wave`).
        // Thereafter its world-owned lives/routes continue through human death.
        if self.bot_registry.bots.is_empty()
            && !self.peers.values().chain(self.active.iter()).any(|a| {
                a.entered_game && a.ready_for_updates && a.life.is_alive() && !a.is_mounted()
            })
            && !self
                .team_count()
                .teams()
                .any(|team| self.bot_team_first_wave(team).is_some_and(|due| due <= now))
        {
            return Ok(Vec::new());
        }
        if let Some(world) = &self.collision_world
            && self.bot_registry.collision_evidence.as_deref() != Some(world.source_sha256())
        {
            let fingerprint = world.source_sha256().to_owned();
            self.record(json!({"op":"bot_collision_world","collision_world_sha256":fingerprint,"collision_metadata":world.metadata(),"collision_stats":world.stats()}),wall)?;
            self.bot_registry.collision_evidence = Some(fingerprint);
        }
        self.bot_registry
            .reservations
            .retain(|_, (_, until)| *until > now);
        let body = self.bot_movement_body();
        // Before the actor grid: it lets the bots this marks pass (bot_progress).
        self.tick_bot_progress(now, wall)?;
        let mut actors = self.actor_grid(now)?;
        let population = self.tick_timing_start();
        self.reconcile_bot_population(now, wall, &mut actors)?;
        // New recipients get one coherent creation+inventory+current-life snapshot per bot,
        // once their shared FIFO drains. A late joiner into a full world stays
        // ready but undrained while its hospital and vehicle creations arrive one
        // client update at a time; 255 snapshots plus every bot's deltas would
        // fill its bounded queue and evict it before its first spawn.
        let gate = self.shared_drain_gate();
        let recipients: Vec<_> = self
            .peers
            .values()
            .chain(self.active.iter())
            .filter(|a| a.initial_objects.is_some() && gate.admits(a))
            .map(|a| a.reservation.id.clone())
            .collect();
        Arc::make_mut(&mut self.bot_registry.known).retain(|id, _| recipients.contains(id));
        self.bot_registry
            .snapshot_batch_through
            .retain(|id, _| recipients.contains(id));
        self.bot_registry
            .stats_publication
            .retain_recipients(&recipients);
        self.tell_missed_guns(&recipients, now)?;
        for id in recipients {
            let recipient = self
                .active
                .as_mut()
                .filter(|a| a.reservation.id == id)
                .or_else(|| self.peers.get_mut(&id))
                .unwrap();
            // Pace the snapshots a recipient still lacks. A reply carries only a
            // few whole snapshots, and every snapshotted bot's deltas queue behind
            // its snapshot at once. A joiner handed all 255 snapshots of a full
            // world, with 255 bots publishing behind them, overflowed its bound
            // within two seconds. Snapshots therefore go in batches, each queued
            // once the previous one has drained.
            let known = Arc::make_mut(&mut self.bot_registry.known)
                .entry(id.clone())
                .or_default();
            let missing = self.bot_registry.bots.len().saturating_sub(known.len());
            let batch_drained = self
                .bot_registry
                .snapshot_batch_through
                .get(&id)
                .is_none_or(|through| recipient.shared_frames_drained >= *through);
            let room = if !batch_drained {
                0
            } else if missing <= BOT_SNAPSHOT_BATCH {
                missing
            } else {
                recipient.bot_snapshot_room().min(BOT_SNAPSHOT_BATCH)
            };
            let mut packets = Vec::new();
            for (&index, bot) in &self.bot_registry.bots {
                if packets.len() >= room {
                    break;
                }
                if !known.contains(&index) {
                    packets.push((
                        index,
                        bot.allocation_generation,
                        bot.snapshot(now, self.wire_profile, mark_final_deaths)?,
                    ));
                }
            }
            for (index, allocation, packet) in packets {
                let queued = recipient.pending_shared.len();
                let through = recipient
                    .shared_frames_drained
                    .checked_add(queued as u64 + 1)
                    .ok_or("bot_snapshot_queue_position_exhausted")?;
                recipient.queue_shared(packet);
                if recipient.pending_shared.len() > queued {
                    known.insert(index);
                    std::sync::Arc::make_mut(&mut recipient.created_bots).insert(index);
                    self.bot_registry
                        .stats_publication
                        .register(&id, index, allocation, through);
                    self.bot_registry
                        .snapshot_batch_through
                        .insert(id.clone(), through);
                }
            }
        }
        self.queue_roster(now)?;
        self.tick_timing_end(crate::tick_timing::Phase::BotsPopulation, population);
        crate::tick_timing::timed!(self, crate::tick_timing::Phase::BotsDrops, {
            self.tick_resupply_planning(now, wall)?;
            self.tick_resupply_drop_interruptions(now, wall)?;
            self.tick_drop_admissions(now, wall)
        })?;
        crate::tick_timing::timed!(
            self,
            crate::tick_timing::Phase::BotsObjectives,
            self.tick_bot_objectives(now, wall, &actors)
        )?;
        let mut packets = Vec::new();
        let mut receipts = Vec::new();
        let map = self.map_name().to_string();
        let regional = self
            .bot_registry
            .config
            .as_ref()
            .unwrap()
            .regional_collision
            .clone();
        let respawn_delays = self.match_profile().spawn_wave_ms;
        let mut perception_holds = self.bot_perception.held_ids();
        // A bot the cover layer is moving keeps walking.
        perception_holds.retain(|id| !self.bot_cover.controls(*id));
        let ids: Vec<_> = self.bot_registry.bots.keys().copied().collect();
        for id in ids {
            // Capture after previous candidates have updated Character state.
            let guarded_world = match regional
                .as_ref()
                .map(|scope| scope.capture(self, now, Some(id)))
                .transpose()
            {
                Ok(world) => {
                    self.bot_registry.regional_unavailable = None;
                    world
                }
                Err(reason) => {
                    for bot in self.bot_registry.bots.values_mut() {
                        bot.target.hold_regional_step(now);
                    }
                    if self.bot_registry.regional_unavailable != Some(reason) {
                        receipts.push(
                            json!({"op":"bot_regional_collision_unavailable","reason":reason}),
                        );
                        self.bot_registry.regional_unavailable = Some(reason);
                    }
                    break;
                }
            };
            // A due dead life chooses its spawn (the squad's active set) first.
            let life_spawn = match self.due_bot_respawn(id, now, respawn_delays)? {
                Some(deadline) => {
                    let bot = &self.bot_registry.bots[&id];
                    let (squad, slot) = (bot.target.squad.squad_index(), bot.slot);
                    Some((
                        deadline,
                        self.choose_bot_life_spawn(id, squad, slot, &actors, &mut receipts)?,
                    ))
                }
                None => None,
            };
            let motion_world = guarded_world.as_ref().or(self.collision_world.as_ref());
            let bot = self.bot_registry.bots.get_mut(&id).unwrap();
            let runtime = bot.target.runtime.unwrap();
            if bot.health == 0 {
                let Some((deadline, choice)) = life_spawn else {
                    continue;
                };
                bot.due_respawn_wave = Some((runtime.generation, deadline));
                let crate::bot_spawn_selection::LifeSpawnChoice::Spawn(spawn) = choice else {
                    if bot
                        .respawn_wait
                        .is_none_or(|last| now.saturating_sub(last) >= Duration::from_secs(1))
                    {
                        receipts.push(json!({"op":"bot_respawn_waiting","object_index":id,"generation":runtime.generation,"reason":"player_body_occupied"}));
                        bot.respawn_wait = Some(now);
                    }
                    continue;
                };
                bot.target.position = spawn.position;
                let drop_zone = (spawn.arrival
                    == crate::bot_spawn_selection::Arrival::ParachuteLanding)
                    .then(|| {
                        let catalog = self.spawn_catalog.as_ref()?;
                        let point = catalog.point(spawn.spawn_point?)?;
                        let pose = point.parachute?;
                        Some((point.position.y, pose.yaw))
                    })
                    .flatten();
                let mut runtime = BotRuntime::spawned(now, bot.target.position);
                runtime.generation = self.bot_registry.generations[&id]
                    .checked_add(1)
                    .ok_or("bot_generation_exhausted")?;
                let terrain =
                    bot_physics::WorldTerrain::new(motion_world, &map).map_err(|e| e.code())?;
                match terrain.start_motion(runtime.physical_position(), body) {
                    Ok(motion) => runtime.physics_motion = Some(motion),
                    Err(bot_physics::PhysicsError::RegionalBlocked) => continue,
                    Err(error) => return Err(error.code()),
                }
                bot.respawn_wait = None;
                bot.climb = None;
                // Its death freed the seat (`commit_planned_bot_damage`).
                bot.seat = None;
                // A drop zone life starts in the air above its landing spot
                // (bot_parachute).
                bot.descent = drop_zone.and_then(|(airborne_y, _)| {
                    crate::bot_parachute::Descent::plan(
                        spawn.position,
                        airborne_y,
                        now,
                        runtime.physics_motion?,
                    )
                });
                if let Some(descent) = bot.descent {
                    runtime.physics_motion = Some(descent.airborne_motion());
                }
                self.bot_registry.generations.insert(id, runtime.generation);
                runtime.phase = BotPhase::Complete;
                bot.target.runtime = Some(runtime);
                bot.due_respawn_wave = None;
                bot.health = 400;
                bot.stance = 0;
                bot.yaw = bot.descent.and(drop_zone).map_or(0, |(_, yaw)| yaw);
                bot.damage_revision = 0;
                bot.firearm = Default::default();
                bot.take_back_own_loadout();
                bot.resupply = None;
                bot.resupply_seek = None;
                bot.resupply_planning = None;
                bot.resupply_planning_retry_at = Duration::ZERO;
                bot.healing = Default::default();
                bot.received_healing = None;
                bot.downed = None;
                bot.revivals = 0;
                bot.medic_approach = None;
                bot.task_before_down = None;
                bot.life_spawn = spawn.spawn_point;
                bot.damage = initial_damage();
                bot.move_attempted = false;
                bot.task = Default::default();
                bot.last_move_receipt = None;
                bot.omitted_healthy_steps = 0;
                bot.last_move_since = None;
                bot.last_navigation_status = None;
                bot.dev_held = false;
                bot.crew_walk = false;
                reserve_pose(
                    &mut actors,
                    id,
                    bot.target.runtime.unwrap().physical_position(),
                    body,
                )?;
                let respawn = match bot.descent {
                    Some(descent) => dummy::airborne_respawn_for(
                        id,
                        2,
                        now.as_millis() as u32,
                        descent.position(now),
                        bot.yaw,
                        &bot.target.loadout,
                        self.wire_profile,
                    )?,
                    None => dummy::respawn_for(
                        id,
                        2,
                        now.as_millis() as u32,
                        bot.target.position,
                        &bot.target.loadout,
                        self.wire_profile,
                    )?,
                };
                packets.push((id, respawn));
                receipts.push(json!({"op":"bot_respawn","object_index":id,
                    "generation":runtime.generation,"spawn_point_index":spawn.spawn_point,
                    "arrival":spawn.arrival.code(),"position":spawn.position,
                    "descent_ms":bot.descent.map(|d| d.lands.saturating_sub(now).as_millis() as u64),
                    "objective":spawn.objective.map(|o| o.0),
                    "objective_route_m":spawn.objective.map(|o| o.1)}));
            }
            // Under its parachute a bot only comes down (bot_parachute).
            if bot.descent.is_some() {
                self.tick_bot_descent(id, now, &mut packets, &mut receipts)?;
                continue;
            }
            // On a ladder a bot only climbs (bot_escalation_objectives::ladders).
            if bot.climb.is_some() {
                self.tick_bot_climb(id, now, &mut packets, &mut receipts)?;
                continue;
            }
            // In a seat a bot stays in it (bot_seats).
            if bot.seated() {
                continue;
            }
            // A bot the dev placement file holds stands where it was put.
            if bot.dev_held {
                bot.target.stop_registry_move();
            }
            if !bot.has_supply_action()
                && !bot.dev_held
                && !self.bot_registry.config.as_ref().unwrap().autonomous
                && !bot.move_attempted
            {
                bot.move_attempted = true;
                let slot = &self.bot_registry.config.as_ref().unwrap().slots[bot.slot];
                if let Some(goal) = slot.goal {
                    let movement = BotMove {
                        mode: BotMoveMode::Navmesh,
                        destination: goal,
                        duration_ms: 120000,
                        update_ms: 250,
                        yaw: None,
                        sprint: slot.sprint,
                    };
                    let result = bot.target.begin_registry_move(
                        self.navmesh_world
                            .clone()
                            .ok_or("bot_navmesh_unavailable")?,
                        &map,
                        movement,
                        now,
                        bot.health,
                        self.fall_damage_rules.as_ref(),
                    );
                    if let Err(reason) = result {
                        receipts.push(json!({"op":"bot_move_stopped","object_index":id,"generation":bot.target.runtime.unwrap().generation,"reason":reason}));
                    }
                }
            }
            if bot.resupply.is_none()
                && matches!(bot.target.runtime.unwrap().phase, BotPhase::Relocating)
                && perception_holds.contains(&id)
            {
                // Reacting to a threat: keep the route, but do not walk it.
                // Waiting by choice is neither an objective nor a traffic stall.
                bot.target.hold_for_perception(now)?;
                bot.task.hold_progress(now);
                if let Some(progress) = bot.traffic_progress.as_mut() {
                    progress.at = now;
                }
            } else if bot.resupply.is_none()
                && matches!(bot.target.runtime.unwrap().phase, BotPhase::Relocating)
            {
                let start = bot.target.runtime.unwrap().physical_position();
                let movement = bot.target.movement_step_with_drop_admission(
                    1,
                    now,
                    self.wire_profile,
                    mark_final_deaths,
                    motion_world,
                    &map,
                    body,
                    bot.health,
                    self.fall_damage_rules.as_ref(),
                    Some(crate::actor_collision::Query {
                        grid: &actors,
                        actor: id,
                    }),
                    if self.bot_registry.config.as_ref().unwrap().autonomous {
                        DropAdmission::Permit {
                            drop_id: bot.drop_permit,
                            entry_buffer_m: self
                                .bot_registry
                                .config
                                .as_ref()
                                .unwrap()
                                .objective_policy
                                .as_ref()
                                .unwrap()
                                .drop_entry_buffer_m,
                        }
                    } else {
                        DropAdmission::Unrestricted
                    },
                );
                let movement = match movement {
                    Err(reason) if reason == bot_physics::PhysicsError::RegionalBlocked.code() => {
                        bot.target.hold_regional_step(now);
                        None
                    }
                    Err(reason) => {
                        if let Some(receipt) = bot.step_failed(id, reason, true, now) {
                            receipts.push(receipt);
                        }
                        None
                    }
                    Ok(step) => step,
                };
                if let Some(mut step) = movement {
                    step.receipt["movement_purpose"] =
                        json!(match step.receipt["navigation"]["planner"].as_str() {
                            Some("physics_validated_aborted_drop_egress") => "aborted_drop_egress",
                            Some("physics_validated_aborted_drop_retreat") =>
                                "aborted_drop_retreat",
                            Some("physics_validated_precommit_passage_retreat") =>
                                "precommit_passage_retreat",
                            _ if bot.target.registry_ground_recovery() => "mesh_recovery",
                            _ if bot.resupply_seek.is_some() => "resupply",
                            _ if bot.crew_walk && self.bot_vehicles.has(id) => "vehicle",
                            _ if bot.crew_walk => "bunker_gun",
                            _ if bot.traffic_yield.is_some() => "traffic_yield",
                            _ if bot.drop_holding_goal.is_some() => "drop_holding",
                            _ => "objective_or_fixed_goal",
                        });
                    if let Some(hp) = step.health {
                        bot.apply_damage_health(hp);
                        bot.damage.health_quarter_points = hp;
                    }
                    if let Some(yaw) = step.receipt["facing_yaw"].as_u64() {
                        bot.yaw = yaw as u16;
                    }
                    bot.target.runtime = Some(step.runtime);
                    if matches!(step.runtime.phase, BotPhase::Dead) {
                        bot.target.pending_move = None;
                    }
                    if bot.health > 0 {
                        let bounds = step.swept_bounds.unwrap_or_else(|| {
                            crate::actor_collision::Bounds::body(
                                step.runtime.physical_position(),
                                bot_physics::Body::default(),
                            )
                        });
                        let reservation = crate::actor_collision::Reservation {
                            bounds,
                            path: [start, step.runtime.physical_position()],
                        };
                        self.bot_registry
                            .reservations
                            .insert(id, (reservation, now + Duration::from_millis(250)));
                        reserve_path(&mut actors, id, reservation, body)?;
                    } else {
                        actors.remove(id);
                        self.bot_registry.reservations.remove(&id);
                    }
                    packets.push((id, step.packet));
                    let status = step.receipt["navigation"]["status"].as_str();
                    let transition = status != bot.last_navigation_status.as_deref()
                        || bot.last_move_since != Some(runtime.since);
                    bot.last_navigation_status = status.map(str::to_owned);
                    bot.last_move_since = Some(runtime.since);
                    let has_events = step.receipt["ground_events"]
                        .as_array()
                        .is_some_and(|v| !v.is_empty())
                        || step.receipt["navigation"]["certified_drop_events"]
                            .as_array()
                            .is_some_and(|v| !v.is_empty())
                        || step.receipt["navigation"]["landing_hits"]
                            .as_array()
                            .is_some_and(|v| !v.is_empty());
                    let routine = step.receipt["phase"] == "move"
                        && step.health.is_none()
                        && !transition
                        && !has_events
                        && step.receipt["physics_error"].is_null()
                        && step.receipt["navigation_error"].is_null();
                    if routine
                        && bot
                            .last_move_receipt
                            .is_some_and(|last| now.saturating_sub(last) < Duration::from_secs(1))
                    {
                        bot.omitted_healthy_steps = bot.omitted_healthy_steps.saturating_add(1);
                    } else {
                        let mut receipt = step.receipt;
                        receipt["routine_audit"] = json!(routine);
                        receipt["healthy_steps_omitted"] = json!(bot.omitted_healthy_steps);
                        receipt["routine_audit_period_ms"] = json!(1000);
                        bot.omitted_healthy_steps = 0;
                        bot.last_move_receipt = Some(now);
                        receipts.push(receipt);
                    }
                }
            } else if bot.health > 0
                && let Some(step) = {
                    let result = bot.target.idle_registry_step(
                        now,
                        self.wire_profile,
                        mark_final_deaths,
                        motion_world,
                        &map,
                        body,
                        bot.health,
                        self.fall_damage_rules.as_ref(),
                        crate::actor_collision::Query {
                            grid: &actors,
                            actor: id,
                        },
                    );
                    #[cfg(test)]
                    if let Ok(Some(step)) = &result
                        && let Some(after) = step.runtime.physics_motion
                        && !after.grounded
                        && after.blocked
                        && after.vertical_velocity == 0.
                        && after.slide_velocity == [0.; 2]
                        && bot
                            .target
                            .runtime
                            .unwrap()
                            .physics_motion
                            .is_some_and(|before| {
                                !before.grounded
                                    && before.blocked
                                    && before.vertical_velocity == 0.
                                    && before.slide_velocity == [0.; 2]
                                    && before.position == after.position
                            })
                        && std::env::var("MAG_BOT_IDLE_STALL_TRACE_IDS").is_ok_and(|ids| {
                            ids.split(',').any(|v| v.parse::<u16>().ok() == Some(id))
                        })
                        && let Ok(dir) = std::env::var("MAG_BOT_IDLE_STALL_TRACE_DIR")
                    {
                        let path = format!("{dir}/idle-stalled-{id}.json");
                        let runtime = bot.target.runtime.unwrap();
                        let entries:Vec<_>=actors.diagnostic_entries().into_iter().map(|(id,bounds,allow_overlap_escape)|json!({"id":id,"min":bounds.min,"max":bounds.max,"allow_overlap_escape":allow_overlap_escape})).collect();
                        let temp = format!("{path}.next");
                        std::fs::write(&temp,serde_json::to_vec_pretty(&json!({"actor":id,"timestamp_ms":now.as_millis()as u64,"last_update_ms":runtime.last_update.as_millis()as u64,"generation":runtime.generation,"motion":runtime.physics_motion,"after_motion":after,"on_player":runtime.navmesh_state.on_player,"actors":entries})).unwrap()).unwrap();
                        std::fs::rename(temp, path).unwrap();
                    }
                    #[cfg(test)]
                    if let Err(reason) = &result
                        && let Ok(dir) = std::env::var("MAG_BOT_REPLAY_LOG_DIR")
                    {
                        let runtime = bot.target.runtime.unwrap();
                        let entries:Vec<_>=actors.diagnostic_entries().into_iter().map(|(id,bounds,allow_overlap_escape)|json!({"id":id,"min":bounds.min,"max":bounds.max,"allow_overlap_escape":allow_overlap_escape})).collect();
                        let evidence = json!({"actor":id,"timestamp_ms":now.as_millis()as u64,"last_update_ms":runtime.last_update.as_millis()as u64,"motion":runtime.physics_motion,"error":reason,"actors":entries});
                        std::fs::write(
                            format!("{dir}/idle-failure-input.json"),
                            serde_json::to_vec_pretty(&evidence).unwrap(),
                        )
                        .unwrap();
                    }
                    match result {
                        Err(reason)
                            if reason == bot_physics::PhysicsError::RegionalBlocked.code() =>
                        {
                            bot.target.hold_regional_step(now);
                            None
                        }
                        Err(reason) => {
                            if let Some(receipt) = bot.step_failed(id, reason, false, now) {
                                receipts.push(receipt);
                            }
                            None
                        }
                        Ok(step) => step,
                    }
                }
            {
                bot.target.runtime = Some(step.runtime);
                if let Some(hp) = step.health {
                    bot.apply_damage_health(hp);
                    bot.damage.health_quarter_points = hp;
                }
                if bot.health > 0 {
                    reserve_pose(&mut actors, id, step.runtime.physical_position(), body)?;
                } else {
                    bot.target.pending_move = None;
                    actors.remove(id);
                    self.bot_registry.reservations.remove(&id);
                }
                if !step.packet.is_empty() {
                    packets.push((id, step.packet));
                    receipts.push(step.receipt);
                }
            }
        }
        for receipt in receipts {
            self.record(receipt, wall)?;
        }
        for (id, packet) in packets {
            self.broadcast_bot_state_packet(id, packet);
        }
        Ok(Vec::new())
    }
    /// Fair admission to shared certified passages. Ordinary role routes remain
    /// intact; the follower holds supported current poses outside entry until granted.
    fn tick_drop_admissions(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        if !self
            .bot_registry
            .config
            .as_ref()
            .is_some_and(|c| c.autonomous)
        {
            return Ok(());
        }
        let policy = self
            .bot_registry
            .config
            .as_ref()
            .unwrap()
            .objective_policy
            .as_ref()
            .unwrap()
            .clone();
        let mut receipts = Vec::new();
        self.bot_registry
            .failed_passages
            .retain(|_, until| *until > now);
        let owned: BTreeSet<_> = self
            .bot_registry
            .drop_queues
            .values()
            .flat_map(|q| q.holders().map(|o| o.life.id))
            .collect();
        let mesh = self.navmesh_world.clone();
        for b in self.bot_registry.bots.values_mut() {
            b.drop_waiting = None;
            b.drop_committed = false;
            b.drop_permit = None;
            if b.health == 0 {
                b.delay_episode = None;
                b.reconsider = None;
                b.reconsider_history.clear();
                b.traffic_yield = None;
                b.traffic_yield_cursor = 0;
                b.traffic_progress = None;
                b.holding_access = None;
                b.drop_queue_passage = None;
                b.drop_queue_since = None;
                b.drop_holding_goal = None;
                b.drop_resume = false;
                b.drop_egress = false;
                b.drop_retreat = false;
                b.drop_retreat_preentry = false;
                b.drop_reroute = false;
                b.drop_resume_failure_at = None;
                b.drop_queue_approach.clear();
                b.holding_retry_at = Duration::ZERO;
                b.drop_holding_misses = 0;
                b.drop_approach_ready = false;
                continue;
            }
            if b.has_supply_action() && b.supply_passage_seek().is_none() {
                continue;
            }
            let r = b.target.runtime.unwrap();
            if let Some(seek) = b.supply_passage_seek()
                && let Some(drop_id) = seek.allowed_drop_id()
                && (seek.cancellation_pending() || b.drop_reroute)
                && !owned.contains(&b.target.object_index)
                && r.physics_motion.is_some_and(|m| m.grounded)
                && !r.navmesh_state.on_player
            {
                let passage = b
                    .drop_queue_passage
                    .filter(|p| p.id == drop_id)
                    .or_else(|| {
                        b.target
                            .registry_drop_status(drop_id, policy.drop_entry_buffer_m)
                    });
                if passage.is_none_or(|p| {
                    !intersects(
                        crate::actor_collision::Bounds::body(
                            r.physical_position(),
                            Default::default(),
                        ),
                        p.protected_bounds,
                    )
                }) {
                    b.release_supply_passage(drop_id, false);
                    continue;
                }
            }
            if let Some(p) = b
                .target
                .registry_aborted_drop_retreat(policy.drop_entry_buffer_m)
                && r.navmesh_state.navigation_aborted
                && p.phase != DropPhase::Retreated
            {
                b.drop_retreat = true;
                b.drop_retreat_preentry = false;
                self.bot_registry
                    .failed_passages
                    .entry(p.id)
                    .or_insert(now + Duration::from_millis(policy.drop_failure_cooldown_ms));
            }
            if let Some(p) = b
                .target
                .registry_grounded_passage_retreat(policy.drop_entry_buffer_m)
            {
                if p.phase == DropPhase::Retreated && !owned.contains(&b.target.object_index) {
                    let actual_component = mesh
                        .as_ref()
                        .and_then(|m| m.component_id(r.physical_position()).ok());
                    let launch_component =
                        mesh.as_ref().and_then(|m| m.component_id(p.launch).ok());
                    receipts.push(json!({"op":"bot_drop_admission","timestamp_ms":now.as_millis()as u64,"drop_id":p.id,"object_index":b.target.object_index,"generation":r.generation,"action":"released","reason":"preentry_retreat_clear","actual_position":r.position,"actual_component":actual_component,"launch_component":launch_component,"left_spawn_component":actual_component.is_some() && actual_component!=launch_component}));
                    b.drop_reroute = true;
                    b.drop_retreat = false;
                    b.drop_retreat_preentry = false;
                    b.drop_resume = false;
                    b.drop_holding_goal = None;
                } else if r.navmesh_state.navigation_aborted {
                    b.drop_retreat = true;
                    b.drop_retreat_preentry = true;
                }
            }
            if let Some(p) = b.drop_queue_passage
                && !b.drop_retreat
                && !b.drop_reroute
                && p.phase == DropPhase::Approaching
                && (r.navmesh_state.navigation_aborted
                    || (!owned.contains(&b.target.object_index)
                        && matches!(r.phase, BotPhase::Complete)))
                && r.physics_motion.is_some_and(|m| m.grounded)
                && !r.navmesh_state.on_player
                && intersects(
                    crate::actor_collision::Bounds::body(r.physical_position(), Default::default()),
                    p.protected_bounds,
                )
                && b.target
                    .registry_drop_status(p.id, policy.drop_entry_buffer_m)
                    .is_some_and(|s| s.phase == DropPhase::Approaching)
            {
                // A body already inside a gate cannot take a holding route whose
                // entire envelope must avoid that gate. Physically retreat first.
                b.drop_retreat = true;
                b.drop_retreat_preentry = true;
            }
        }
        let passages: BTreeMap<_, _> = self
            .bot_registry
            .bots
            .iter()
            .filter(|(_, b)| b.health > 0 && !b.drop_reroute)
            .filter_map(|(&id, b)| {
                b.planned_drop(policy.drop_entry_buffer_m)
                    .or(b.drop_queue_passage)
                    .filter(|p| b.supply_allows_passage(p.id))
                    .map(|p| (id, p))
            })
            .collect();
        for (&id, b) in &mut self.bot_registry.bots {
            let r = b.target.runtime.unwrap();
            // Progress toward a holding spot; a body-blocked walk restages early.
            b.holding_progress = next_holding_progress(
                b.holding_progress,
                b.drop_holding_goal,
                r.position,
                matches!(r.phase, BotPhase::Relocating),
                policy.arrival_m,
                now,
            );
            let key = passages
                .get(&id)
                .filter(|_| !b.has_supply_action())
                .map(|p| crate::bot_traffic_costs::Key {
                    generation: r.generation,
                    objective: b.task.objective,
                    role_slot: b.role_slot,
                    passage: p.id,
                });
            if b.delay_episode.as_ref().is_some_and(|e| Some(e.key) != key) {
                b.delay_episode = None;
                b.reconsider = None;
                b.reconsider_history.clear();
            }
            if b.delay_episode.is_none()
                && !owned.contains(&id)
                && let Some(key) = key
            {
                b.delay_episode = Some(crate::bot_traffic_costs::Episode::new(key, now));
            }
        }
        let mut actors = self.actor_grid(now)?;
        let mut traffic_budget = policy.drop_traffic_query_budget;
        let mut yield_requests = BTreeSet::new();
        let exclusive = self.passage_exclusions(&policy);
        let mut queues = std::mem::take(&mut self.bot_registry.drop_queues);
        for passage in passages.values() {
            queues.entry(passage.id).or_default();
        }
        // Passages with any holder (owner or departing convoy member), with the
        // owner's uncommitted approach lane that crossing queues must keep open.
        let mut active_access: BTreeMap<u32, Vec<[[f64; 3]; 2]>> = queues
            .iter()
            .filter(|(_, q)| q.holders().next().is_some())
            .map(|(&id, q)| {
                (
                    id,
                    q.owner
                        .as_ref()
                        .filter(|o| !o.cert_started)
                        // An owner whose bot has left keeps no lane open; the
                        // holder pass below releases it as `life_removed_noncollidable`.
                        .and_then(|o| self.bot_registry.bots.get(&o.life.id))
                        .map_or_else(Vec::new, |b| b.drop_queue_approach.clone()),
                )
            })
            .collect();
        // Give every passage a bounded work share, even when an earlier queue
        // has an expensive blocked approach. Older tickets win crossing access.
        let queue_budget = policy.drop_traffic_query_budget / queues.len().max(1);
        let mut queue_order: Vec<_> = queues.keys().copied().collect();
        queue_order.sort_by_key(|id| {
            (
                queues[id]
                    .waiting
                    .iter()
                    .filter_map(|life| {
                        self.bot_registry
                            .bots
                            .get(&life.id)
                            .and_then(|b| b.drop_queue_since)
                    })
                    .min()
                    .unwrap_or(now),
                *id,
            )
        });
        for drop_id in queue_order {
            let q = queues.get_mut(&drop_id).unwrap();
            q.waiting.retain(|life| {
                self.bot_registry.bots.get(&life.id).is_some_and(|b| {
                    b.health > 0 && b.target.runtime.unwrap().generation == life.generation
                }) && passages.get(&life.id).is_some_and(|p| p.id == drop_id)
            });
            let mut rotate = None;
            let mut released_clear = BTreeSet::new();
            let holders: Vec<(PassageOwner, bool)> = q
                .departing
                .drain(..)
                .map(|o| (o, false))
                .chain(q.owner.take().map(|o| (o, true)))
                .collect();
            for (mut held, primary) in holders {
                let owner = &mut held;
                let b = self.bot_registry.bots.get_mut(&owner.life.id).filter(|b| {
                    b.health > 0
                        && b.target.runtime.unwrap().generation == owner.life.generation
                        && owner
                            .supply_owner
                            .as_ref()
                            .is_none_or(|(allocation, _)| b.allocation_generation == *allocation)
                });
                let mut release = None;
                if let Some(b) = b {
                    let r = b.target.runtime.unwrap();
                    let status = b
                        .target
                        .registry_drop_status(drop_id, policy.drop_entry_buffer_m);
                    if let Some(p) = status {
                        owner.passage = p;
                    }
                    let inside = intersects(
                        crate::actor_collision::Bounds::body(
                            r.physical_position(),
                            Default::default(),
                        ),
                        owner.passage.protected_bounds,
                    );
                    owner.cert_started |= matches!(
                        owner.passage.phase,
                        DropPhase::Traversing | DropPhase::Landed
                    );
                    if let Some(e) = b.delay_episode.as_mut() {
                        if owner.cert_started {
                            e.entered.get_or_insert(now);
                        }
                        if owner.cert_started
                            && r.physics_motion.is_some_and(|m| {
                                m.grounded
                                    && m.position[1]
                                        <= owner.passage.landing[1]
                                            + bot_physics::Body::default().max_step
                            })
                            && !r.navmesh_state.on_player
                        {
                            e.landed.get_or_insert(now);
                        }
                    }
                    owner.entered |= inside
                        || matches!(
                            owner.passage.phase,
                            DropPhase::Traversing | DropPhase::Landed
                        );
                    if distance(owner.last_position, r.position) >= 0.5 {
                        owner.last_position = r.position;
                        owner.progress_at = now;
                    }
                    let safe_outside = r.physics_motion.is_some_and(|m| m.grounded)
                        && !r.navmesh_state.on_player
                        && !inside;
                    // An unentered contact-stopped body outside the entire XZ
                    // passage column cannot be certified flight. Yield its permit,
                    // retain its ticket and let normal idle gravity settle it.
                    let blocked_outside =
                        blocked_preentry_can_yield(r, owner.passage.protected_bounds);
                    let clear_distance = distance(r.position, position(owner.passage.landing));
                    let cancelled_supply = b
                        .supply_passage_seek()
                        .filter(|seek| {
                            seek.allowed_drop_id() == Some(drop_id) && seek.cancellation_pending()
                        })
                        .map(|seek| seek.parent_id());
                    let release_cancelled =
                        owner.safely_cancel_supply_before_entry(cancelled_supply, safe_outside);
                    let matches_cancelled_parent = cancelled_supply.is_some()
                        && owner
                            .supply_owner
                            .as_ref()
                            .map(|(_, parent)| parent.as_str())
                            == cancelled_supply;
                    if matches_cancelled_parent
                        && !owner.cert_started
                        && inside
                        && r.physics_motion.is_some_and(|m| m.grounded)
                        && !r.navmesh_state.on_player
                        && !b.drop_retreat_preentry
                    {
                        b.drop_retreat = true;
                        b.drop_retreat_preentry = true;
                        b.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                    }
                    if release_cancelled {
                        b.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                        release = Some("supply_cancelled_before_entry");
                        released_clear.insert(owner.life.id);
                    } else if status.is_some_and(|p| p.phase == DropPhase::Retreated)
                        && safe_outside
                    {
                        release = Some(if b.drop_retreat_preentry {
                            "preentry_retreat_clear"
                        } else {
                            "aborted_retreat_clear"
                        });
                        released_clear.insert(owner.life.id);
                    } else if !owner.cert_started && b.drop_reroute && safe_outside {
                        release = Some("reroute_before_entry");
                    } else if owner.cert_started
                        && r.physics_motion.is_some_and(|m| {
                            m.position[1]
                                <= owner.passage.landing[1] + bot_physics::Body::default().max_step
                        })
                        && safe_outside
                        && clear_distance >= policy.drop_clearance_m
                        && (status.is_none() || owner.passage.phase == DropPhase::Cleared)
                    {
                        release = Some("cleared");
                        released_clear.insert(owner.life.id);
                    } else if !owner.cert_started
                        && safe_outside
                        && !passages
                            .get(&owner.life.id)
                            .is_some_and(|p| p.id == drop_id)
                    {
                        release = Some("route_changed_before_entry");
                    } else if !owner.cert_started
                        && (safe_outside || blocked_outside)
                        && now.saturating_sub(owner.progress_at)
                            >= Duration::from_millis(policy.drop_preentry_stall_ms)
                    {
                        rotate = Some(owner.life);
                        release = Some(if blocked_outside {
                            "stalled_before_entry_blocked_contact"
                        } else {
                            "stalled_before_entry"
                        });
                    } else if let Some(reason) = holder_stall(owner, now) {
                        // A holder frozen where no rule above lets it go (part
                        // way down, or holding its permit in a state the pre-entry
                        // stall does not cover) would hold the passage forever.
                        if !owner.cert_started && primary {
                            rotate = Some(owner.life);
                        }
                        release = Some(reason);
                    }
                } else {
                    release = Some("life_removed_noncollidable");
                }
                if let Some(reason) = release {
                    let recovery =
                        matches!(reason, "aborted_retreat_clear" | "preentry_retreat_clear");
                    let r = self
                        .bot_registry
                        .bots
                        .get(&owner.life.id)
                        .and_then(|b| b.target.runtime);
                    let actual_component = r.and_then(|r| {
                        mesh.as_ref()
                            .and_then(|m| m.component_id(r.physical_position()).ok())
                    });
                    let launch_component = mesh
                        .as_ref()
                        .and_then(|m| m.component_id(owner.passage.launch).ok());
                    if owner.supply_owner.is_none()
                        && let Some(b) = self.bot_registry.bots.get_mut(&owner.life.id)
                        && let Some(e) = b.delay_episode.take()
                        && reason == "cleared"
                    {
                        let key = crate::bot_traffic_costs::Key {
                            generation: b.target.runtime.unwrap().generation,
                            objective: b.task.objective,
                            role_slot: b.role_slot,
                            passage: drop_id,
                        };
                        let p = b.target.runtime.unwrap().physical_position();
                        let free_departure = (p[0] - owner.passage.landing[0])
                            .hypot(p[2] - owner.passage.landing[2])
                            / retail_movement::WALK_FORWARD_MPS;
                        if let Some(mut sample) = e.sample(key, now, free_departure) {
                            // Convoy services overlap: the passage's capacity is the
                            // interval between clearances, not one body's service.
                            if let (Some(&last), Some(granted)) = (
                                self.bot_registry.passage_last_clear.get(&drop_id),
                                e.granted,
                            ) && last >= granted
                            {
                                sample.service_s =
                                    sample.service_s.min(now.saturating_sub(last).as_secs_f64());
                            }
                            self.bot_registry.delay_book.record(
                                drop_id,
                                now,
                                sample,
                                policy.drop_congestion_headway_s,
                                &policy.drop_delay,
                            );
                            self.bot_registry
                                .delay_book
                                .approaches
                                .insert(drop_id, e.approach.clone());
                            receipts.push(json!({"op":"bot_drop_delay_sample","timestamp_ms":now.as_millis()as u64,"object_index":owner.life.id,"generation":owner.life.generation,"drop_id":drop_id,"sample":sample,"assigned_ms":e.assigned.as_millis()as u64,"queued_ms":e.queued.map(|t|t.as_millis()as u64),"granted_ms":e.granted.map(|t|t.as_millis()as u64),"entered_ms":e.entered.map(|t|t.as_millis()as u64),"landed_ms":e.landed.map(|t|t.as_millis()as u64),"free_approach_s":e.free_approach_s,"free_traversal_s":e.free_traversal_s,"free_departure_s":free_departure,"estimate":self.bot_registry.delay_book.estimate(drop_id,now,policy.drop_congestion_headway_s,&policy.drop_delay)}));
                        }
                    }
                    receipts.push(json!({"op":"bot_drop_admission","timestamp_ms":now.as_millis()as u64,"drop_id":drop_id,"object_index":owner.life.id,"generation":owner.life.generation,"action":"released","reason":reason,"convoy_member":!primary,"actual_position":r.map(|r|r.position),"actual_component":actual_component,"launch_component":launch_component,"left_spawn_component":actual_component.is_some() && actual_component!=launch_component}));
                    if matches!(reason, "stalled_in_passage" | "stalled_holding_permit") {
                        let receipt =
                            self.recover_stalled_holder(owner, drop_id, &mut actors, now)?;
                        receipts.push(receipt);
                    }
                    if reason == "cleared" {
                        self.bot_registry.passage_last_clear.insert(drop_id, now);
                    }
                    if let Some(b) = self.bot_registry.bots.get_mut(&owner.life.id)
                        && let Some((allocation, parent)) = owner.supply_owner.as_ref()
                        && b.allocation_generation == *allocation
                        && b.target
                            .runtime
                            .is_some_and(|r| r.generation == owner.life.generation)
                        && b.supply_passage_seek()
                            .is_some_and(|seek| seek.parent_id() == parent.as_str())
                        && (reason == "cleared"
                            || recovery
                            || matches!(
                                reason,
                                "supply_cancelled_before_entry"
                                    | "reroute_before_entry"
                                    | "route_changed_before_entry"
                                    | "stalled_in_passage"
                                    | "stalled_holding_permit"
                            ))
                    {
                        let r = b.target.runtime.unwrap();
                        b.cleared_drop_routes
                            .insert(drop_id, (r.generation, r.since));
                        b.release_supply_passage(drop_id, reason == "cleared");
                        continue;
                    }
                    if let Some(b) = self.bot_registry.bots.get_mut(&owner.life.id)
                        && (reason == "cleared"
                            || recovery
                            || reason == "life_removed_noncollidable")
                    {
                        if reason == "cleared" || recovery {
                            let r = b.target.runtime.unwrap();
                            b.cleared_drop_routes
                                .insert(drop_id, (r.generation, r.since));
                        }
                        b.drop_queue_passage = recovery.then_some(owner.passage);
                        b.drop_queue_since = None;
                        b.drop_holding_goal = None;
                        b.drop_resume = false;
                        b.drop_retreat = false;
                        b.drop_egress = false;
                        if recovery {
                            b.drop_reroute = true;
                            self.bot_registry.failed_passages.insert(
                                drop_id,
                                now + Duration::from_millis(policy.drop_failure_cooldown_ms),
                            );
                        }
                        b.drop_retreat_preentry = false;
                    }
                    continue;
                }
                if primary {
                    q.owner = Some(held);
                } else {
                    q.departing.push(held);
                }
            }
            q.retire_held_tickets();
            if q.holders().next().is_none() {
                active_access.remove(&drop_id);
            } else if q.owner.as_ref().is_none_or(|o| o.cert_started) {
                active_access.insert(drop_id, Vec::new());
            }
            q.waiting.retain(|life| {
                let Some(b) = self.bot_registry.bots.get_mut(&life.id) else { return false; };
                let r = b.target.runtime.unwrap();
                if r.generation != life.generation || !b.supply_allows_passage(drop_id) {
                    return false;
                }
                if b.drop_reroute { return false; }
                let failed = self.bot_registry.failed_passages.get(&drop_id).is_some_and(|until|*until>now);
                if failed && !b.drop_committed && r.physics_motion.is_some_and(|m|m.grounded) && !r.navmesh_state.on_player
                    && b.drop_queue_passage.is_some_and(|p| !intersects(crate::actor_collision::Bounds::body(r.physical_position(),Default::default()),p.protected_bounds)) {
                    b.drop_reroute=true; b.drop_resume=false;
                    receipts.push(json!({"op":"bot_drop_admission","timestamp_ms":now.as_millis()as u64,"drop_id":drop_id,"object_index":life.id,"generation":life.generation,"action":"reroute_requested","reason":"failed_passage_cooldown"}));
                    return false;
                }
                true
            });
            let mut ready: Vec<_> = passages
                .iter()
                .filter(|&(id, p)| {
                    p.id == drop_id
                        && !released_clear.contains(id)
                        && !self.bot_registry.bots[id].drop_reroute
                        && !self.bot_registry.bots[id].drop_retreat_preentry
                        && p.phase == DropPhase::Approaching
                        && p.route_distance_to_launch <= policy.drop_queue_distance_m
                        && self.bot_registry.bots[id]
                            .target
                            .runtime
                            .unwrap()
                            .physics_motion
                            .is_some_and(|m| m.grounded)
                        && !self.bot_registry.bots[id]
                            .target
                            .runtime
                            .unwrap()
                            .navmesh_state
                            .on_player
                })
                .map(|(&id, p)| (id, *p))
                .collect();
            ready.sort_by(|a, b| {
                a.1.route_distance_to_launch
                    .total_cmp(&b.1.route_distance_to_launch)
                    .then(a.0.cmp(&b.0))
            });
            for (id, passage) in ready {
                let life = PassageLife {
                    id,
                    generation: self.bot_registry.bots[&id]
                        .target
                        .runtime
                        .unwrap()
                        .generation,
                };
                if !q.issues_ticket(life) || rotate == Some(life) {
                    continue;
                }
                q.waiting.push_back(life);
                let b = self.bot_registry.bots.get_mut(&id).unwrap();
                b.drop_queue_passage = Some(passage);
                b.drop_queue_since.get_or_insert(now);
                if let Some(e) = b.delay_episode.as_mut() {
                    e.queued.get_or_insert(now);
                }
                b.drop_queue_approach.clear();
                b.holding_retry_at = Duration::ZERO;
                b.drop_holding_misses = 0;
                b.drop_approach_ready = false;
                if let Some(route) = b.target.registry_route()
                    && let Some(end) = route
                        .waypoint_drop_ids
                        .iter()
                        .position(|d| *d == Some(drop_id))
                {
                    let mut remaining = policy.drop_entry_lane_m;
                    for i in (1..=end).rev() {
                        let to = route.waypoints[i];
                        let mut from = route.waypoints[i - 1];
                        let length = ((from[0] - to[0]).powi(2) + (from[2] - to[2]).powi(2)).sqrt();
                        if length > remaining {
                            let f = remaining / length;
                            from =
                                std::array::from_fn(|axis| to[axis] + (from[axis] - to[axis]) * f);
                        }
                        b.drop_queue_approach.push([from, to]);
                        remaining -= length;
                        if remaining <= 0. {
                            break;
                        }
                    }
                }
                // Freeze the original approach while bounded holding work is pending.
                // Route intent/cursor remain available; no pose or Motion is changed.
                b.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                receipts.push(json!({"op":"bot_drop_admission","timestamp_ms":now.as_millis()as u64,"drop_id":drop_id,"object_index":id,"generation":life.generation,"action":"queued","queue_length":q.waiting.len(),"launch":passage.launch,"distance_to_launch":passage.distance_to_launch}));
            }
            if let Some(life) = rotate {
                self.bot_registry
                    .bots
                    .get_mut(&life.id)
                    .unwrap()
                    .target
                    .runtime
                    .as_mut()
                    .unwrap()
                    .phase = BotPhase::Complete;
                q.waiting.push_back(life);
            }
            // Convoy: once the owner has physically left the launch pad in
            // certified flight, it keeps its permit as a departing member and the
            // next ticket may approach. A follower still enters only after the
            // shared landing is vacated (see the permit assignment below).
            if let Some(o) = q.owner.as_ref()
                && policy.drop_convoy_limit > 0
                && q.departing.len() < policy.drop_convoy_limit
                && o.cert_started
                && self
                    .bot_registry
                    .bots
                    .get(&o.life.id)
                    .and_then(|b| b.target.runtime)
                    .is_some_and(|r| {
                        !on_launch_pad(
                            r.physical_position(),
                            o.passage.launch,
                            policy.drop_entry_buffer_m,
                        )
                    })
            {
                let o = q.owner.take().unwrap();
                receipts.push(json!({"op":"bot_drop_admission","timestamp_ms":now.as_millis()as u64,"drop_id":drop_id,"object_index":o.life.id,"generation":o.life.generation,"action":"convoy_departing","departing":q.departing.len()+1,"queue_length":q.waiting.len()}));
                q.departing.push(o);
            }
            if q.owner.is_none() {
                // A fresh run cannot normally find an already traversing actor,
                // but never revoke in-flight physics if admission starts mid-step.
                let flying = passages
                    .iter()
                    .find(|(id, p)| {
                        p.id == drop_id
                            && !released_clear.contains(*id)
                            && !q.departing.iter().any(|d| d.life.id == **id)
                            && matches!(p.phase, DropPhase::Traversing | DropPhase::Landed)
                    })
                    .map(|(&id, _)| PassageLife {
                        id,
                        generation: self.bot_registry.bots[&id]
                            .target
                            .runtime
                            .unwrap()
                            .generation,
                    });
                let probes = policy.candidate_checks_per_tick.min(q.waiting.len());
                let candidate_budget = queue_budget / probes.max(1);
                let mut indices: Vec<_> = (0..probes)
                    .map(|offset| (q.probe_cursor + offset) % q.waiting.len())
                    .collect();
                q.probe_cursor = (q.probe_cursor + probes) % q.waiting.len().max(1);
                // Within each fair probe window preserve original ticket age.
                indices.sort_unstable();
                let staged = indices.into_iter().find(|&index| {
                    let life = &q.waiting[index];
                    let mut traffic_budget = candidate_budget;
                    let b = &self.bot_registry.bots[&life.id];
                    let ready = b.drop_approach_ready
                        && b.target.runtime.is_some_and(|r| {
                            matches!(r.phase, BotPhase::Complete)
                                && !r.navmesh_state.navigation_aborted
                                && r.physics_motion.is_some_and(|m| m.grounded)
                                && !r.navmesh_state.on_player
                                && b.drop_queue_passage.is_some_and(|p| {
                                    !intersects(
                                        crate::actor_collision::Bounds::body(
                                            r.physical_position(),
                                            Default::default(),
                                        ),
                                        p.protected_bounds,
                                    )
                                })
                                && b.drop_holding_goal
                                    .is_some_and(|g| distance(g, r.position) <= 0.6)
                        });
                    if !ready {
                        return false;
                    }
                    if active_access.iter().any(|(&other, lane)| {
                        other != drop_id
                            && (exclusive.contains(&(other.min(drop_id), other.max(drop_id)))
                                || crate::bot_traffic_flow::lanes_conflict(
                                    &b.drop_queue_approach,
                                    lane,
                                    &mut traffic_budget,
                                ))
                    }) {
                        return false;
                    }
                    match crate::bot_traffic_flow::approach_blocker(
                        &actors,
                        life.id,
                        &b.drop_queue_approach,
                        &mut traffic_budget,
                    ) {
                        Ok(Some(blocker)) => {
                            yield_requests.insert(blocker);
                            false
                        }
                        Ok(None) => true,
                        Err(_) => false,
                    }
                });
                // A crowd can fill every staging spot and freeze its waiters on
                // the approach itself; then no waiter is staged and the passage
                // would stay idle. After `drop_crowd_grant_ms` of that, grant the
                // waiter nearest the launch whose own approach is clear: in a
                // single file along the route it is the one at the front.
                let mut crowd = false;
                let staged = if flying.is_some() || staged.is_some() {
                    q.idle_since = None;
                    staged
                } else if !crowd_grant_due(&mut q.idle_since, now, policy.drop_crowd_grant_ms) {
                    None
                } else {
                    let eligible = q.waiting.iter().enumerate().filter_map(|(index, life)| {
                        let b = &self.bot_registry.bots[&life.id];
                        let r = b.target.runtime?;
                        let p = b.drop_queue_passage?;
                        (matches!(r.phase, BotPhase::Complete)
                            && !r.navmesh_state.navigation_aborted
                            && r.physics_motion.is_some_and(|m| m.grounded)
                            && !r.navmesh_state.on_player
                            && !b.drop_queue_approach.is_empty()
                            && !intersects(
                                crate::actor_collision::Bounds::body(
                                    r.physical_position(),
                                    Default::default(),
                                ),
                                p.protected_bounds,
                            ))
                        .then(|| {
                            let along = passages
                                .get(&life.id)
                                .map_or(f64::INFINITY, |s| s.route_distance_to_launch);
                            (index, along)
                        })
                    });
                    let found = crowd_grant(eligible, |&index| {
                        let b = &self.bot_registry.bots[&q.waiting[index].id];
                        let mut traffic_budget = candidate_budget;
                        !active_access.iter().any(|(&other, lane)| {
                            other != drop_id
                                && (exclusive.contains(&(other.min(drop_id), other.max(drop_id)))
                                    || crate::bot_traffic_flow::lanes_conflict(
                                        &b.drop_queue_approach,
                                        lane,
                                        &mut traffic_budget,
                                    ))
                        }) && matches!(
                            crate::bot_traffic_flow::approach_blocker(
                                &actors,
                                q.waiting[index].id,
                                &b.drop_queue_approach,
                                &mut traffic_budget,
                            ),
                            Ok(None)
                        )
                    });
                    crowd = found.is_some();
                    found
                };
                if let Some(life) =
                    flying.or_else(|| staged.and_then(|index| q.waiting.remove(index)))
                {
                    q.idle_since = None;
                    q.waiting.retain(|v| *v != life);
                    let b = self.bot_registry.bots.get_mut(&life.id).unwrap();
                    let r = b.target.runtime.unwrap();
                    let p = passages[&life.id];
                    b.reconsider = None;
                    if let Some(e) = b.delay_episode.as_mut() {
                        let free_approach = b
                            .drop_queue_approach
                            .iter()
                            .map(|s| (s[1][0] - s[0][0]).hypot(s[1][2] - s[0][2]))
                            .sum::<f64>()
                            / retail_movement::WALK_FORWARD_MPS;
                        let free_traversal = (p.launch[0] - p.landing[0])
                            .hypot(p.launch[2] - p.landing[2])
                            / retail_movement::WALK_FORWARD_MPS;
                        e.grant(now, free_approach, free_traversal);
                        e.approach = b.drop_queue_approach.clone();
                    }
                    let entered = matches!(p.phase, DropPhase::Traversing | DropPhase::Landed)
                        || intersects(
                            crate::actor_collision::Bounds::body(
                                r.physical_position(),
                                Default::default(),
                            ),
                            p.protected_bounds,
                        );
                    active_access.insert(
                        drop_id,
                        if matches!(p.phase, DropPhase::Traversing | DropPhase::Landed) {
                            Vec::new()
                        } else {
                            b.drop_queue_approach.clone()
                        },
                    );
                    q.owner = Some(PassageOwner {
                        life,
                        supply_owner: b
                            .supply_passage_seek()
                            .map(|seek| (b.allocation_generation, seek.parent_id().to_owned())),
                        passage: p,
                        last_position: r.position,
                        progress_at: now,
                        entered,
                        cert_started: matches!(p.phase, DropPhase::Traversing | DropPhase::Landed),
                    });
                    if crowd {
                        // Unstaged: resume the frozen route through this passage.
                        let b = self.bot_registry.bots.get_mut(&life.id).unwrap();
                        b.drop_holding_goal = None;
                        b.drop_resume = true;
                    }
                    receipts.push(json!({"op":"bot_drop_admission","timestamp_ms":now.as_millis()as u64,"drop_id":drop_id,"object_index":life.id,"generation":life.generation,"action":"granted","queue_length":q.waiting.len(),"crowd":crowd}));
                }
            }
            let landing_busy = q.departing.iter().any(|d| {
                self.bot_registry
                    .bots
                    .get(&d.life.id)
                    .and_then(|b| b.target.runtime)
                    .is_some_and(|r| {
                        runtime_landing_occupied(
                            r,
                            d.passage.landing,
                            policy.drop_convoy_landing_gap_m,
                        )
                    })
            });
            for d in &q.departing {
                if let Some(b) = self.bot_registry.bots.get_mut(&d.life.id) {
                    b.drop_permit = Some(drop_id);
                    b.drop_committed = d.entered;
                    b.drop_egress = b
                        .target
                        .registry_aborted_drop(policy.drop_entry_buffer_m)
                        .is_some();
                }
            }
            if let Some(owner) = &q.owner
                && let Some(b) = self.bot_registry.bots.get_mut(&owner.life.id)
            {
                // A follower walks up behind a departing member but its permit
                // to enter the certificate waits for the landing to be vacated.
                b.drop_permit = (owner.entered || !landing_busy).then_some(drop_id);
                b.drop_committed = owner.entered;
                b.drop_egress = b
                    .target
                    .registry_aborted_drop(policy.drop_entry_buffer_m)
                    .is_some();
                if b.drop_holding_goal.is_some()
                    && !owner.entered
                    && !b.drop_retreat
                    && !b.drop_retreat_preentry
                {
                    b.drop_resume = true;
                }
            }
            for life in &q.waiting {
                if let Some(b) = self.bot_registry.bots.get_mut(&life.id) {
                    b.drop_waiting = Some(drop_id);
                }
            }
        }
        // Refresh the owner's actual remaining route, including the approach
        // from its holding pad. Other queues must keep this physical lane open.
        for q in queues.values() {
            if let Some(owner) = &q.owner {
                let b = self.bot_registry.bots.get_mut(&owner.life.id).unwrap();
                if let Some(route) = b.target.registry_route() {
                    let r = b.target.runtime.unwrap();
                    if let Some(approach) = crate::bot_traffic_flow::approach_prefix(
                        r.physical_position(),
                        route,
                        r.navigation_waypoint,
                        owner.passage.id,
                    ) {
                        b.drop_queue_approach = approach;
                    }
                }
                if !owner.cert_started
                    && let Ok(Some(blocker)) = crate::bot_traffic_flow::approach_blocker(
                        &actors,
                        owner.life.id,
                        &b.drop_queue_approach,
                        &mut traffic_budget,
                    )
                {
                    yield_requests.insert(blocker);
                }
            }
        }
        // Only queued, supported nonowners can yield. Humans and committed
        // certificates remain authoritative obstacles. Reuse bounded holding
        // planning and normal collision movement; never rewrite the actual pose.
        let owner_ids: BTreeSet<_> = queues
            .values()
            .flat_map(|q| q.holders().map(|o| o.life.id))
            .collect();
        for id in yield_requests {
            if owner_ids.contains(&id) {
                continue;
            }
            if let Some(b) = self.bot_registry.bots.get_mut(&id)
                && b.drop_waiting.is_some()
                && b.target.runtime.is_some_and(|r| {
                    r.physics_motion.is_some_and(|m| m.grounded) && !r.navmesh_state.on_player
                })
                && b.drop_holding_goal.is_some_and(|goal| {
                    distance(goal, b.target.runtime.unwrap().position) <= policy.arrival_m
                })
            {
                b.drop_holding_goal = None;
                b.drop_approach_ready = false;
                b.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                receipts.push(json!({"op":"bot_traffic_yield","timestamp_ms":now.as_millis()as u64,"object_index":id,"drop_id":b.drop_waiting,"action":"yield_requested","reason":"blocks_approach"}));
            }
        }
        queues.retain(|_, q| q.holders().next().is_some() || !q.waiting.is_empty());
        self.bot_registry.drop_queues = queues;
        self.tick_local_traffic(now, &policy, &actors, &mut receipts)?;
        for receipt in receipts {
            self.record(receipt, wall)?;
        }
        Ok(())
    }
    fn tick_legacy_bot(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        // Compatibility admin target: identity/life gates remain unchanged, only the clock moves.
        let body = self.bot_movement_body();
        let map = self.map_name().to_owned();
        let mark_final_deaths = self.marks_final_deaths();
        let mut actors = self.actor_grid(now)?;
        let mut packets = Vec::new();
        let mut receipts = Vec::new();
        for actor in self.active.iter_mut().chain(self.peers.values_mut()) {
            if !actor.dummy_created || !actor.ready_for_updates || !actor.entered_game {
                continue;
            }
            let Some(target) = actor.development_target.as_mut() else {
                continue;
            };
            if !matches!(actor.life,CharacterLife::Alive{generation,..} if generation==target.generation)
            {
                continue;
            }
            let start = target.runtime.map(BotRuntime::physical_position);
            if let Some(step) = target.script_step_with_actors(
                2,
                now,
                self.wire_profile,
                mark_final_deaths,
                self.collision_world.as_ref(),
                &map,
                body,
                actor.dummy_health.unwrap_or(0),
                self.fall_damage_rules.as_ref(),
                Some(crate::actor_collision::Query {
                    grid: &actors,
                    actor: target.object_index,
                }),
            )? {
                if let Some(hp) = step.health {
                    actor.dummy_health = Some(hp);
                }
                target.runtime = Some(step.runtime);
                if matches!(step.runtime.phase, BotPhase::Dead) {
                    target.pending_move = None;
                }
                if actor.dummy_health.is_some_and(|hp| hp > 0) {
                    let bounds = step.swept_bounds.unwrap_or_else(|| {
                        crate::actor_collision::Bounds::body(
                            step.runtime.physical_position(),
                            bot_physics::Body::default(),
                        )
                    });
                    let end = step.runtime.physical_position();
                    let reservation = crate::actor_collision::Reservation {
                        bounds,
                        path: [start.unwrap_or(end), end],
                    };
                    reserve_path(&mut actors, target.object_index, reservation, body)?;
                    self.bot_registry.reservations.insert(
                        target.object_index,
                        (reservation, now + Duration::from_secs(1)),
                    );
                } else {
                    actors.remove(target.object_index);
                }
                packets.push(step.packet);
                receipts.push(step.receipt);
            }
        }
        for receipt in receipts {
            self.record(receipt, wall)?;
        }
        for packet in packets {
            self.broadcast_bot_packet(packet);
        }
        Ok(())
    }
    /// Humans and bots currently holding seats in one squad.
    fn squad_occupants(&self, squad: u16) -> usize {
        self.squad_reservation_count(squad) + self.bot_registry.members(squad).count()
    }
    /// Bots fill squads in ascending rank: squads a human occupies first, then
    /// squads whose spawns can route to an objective, then the fullest, then
    /// squads that share an authored objective with an occupied squad of the
    /// other side, then the lowest squad index, so platoons fill in order and
    /// both sides head for the same objectives.
    fn bot_fill_rank(&self, squad: u16) -> (bool, bool, std::cmp::Reverse<usize>, bool) {
        (
            self.squad_reservation_count(squad) == 0,
            self.bot_registry.squad_routes.get(&squad) == Some(&false),
            std::cmp::Reverse(self.squad_occupants(squad)),
            !self.shares_objectives_with_opponents(squad),
        )
    }
    /// Whether `squad`'s authored objectives meet those of the other side's
    /// occupied squads. Neutral (true) without an objective catalog, without
    /// an authored list for the squad or while the other side is empty.
    fn shares_objectives_with_opponents(&self, squad: u16) -> bool {
        let (Some(catalog), Some(spawns)) =
            (self.objective_catalog.as_ref(), self.spawn_catalog.as_ref())
        else {
            return true;
        };
        let Some(own) = catalog.authored_objectives(squad) else {
            return true;
        };
        let squads = &spawns.map_pool().squads;
        let team = squads.iter().find(|s| s.index == squad).map(|s| s.team);
        let mut opponents = squads
            .iter()
            .filter(|s| Some(s.team) != team && self.squad_occupants(s.index) > 0)
            .filter_map(|s| catalog.authored_objectives(s.index))
            .peekable();
        if opponents.peek().is_none() {
            return true;
        }
        opponents
            .flatten()
            .any(|objective| own.contains(&objective))
    }
    /// Population slots checked per squad when deciding whether it can route.
    const ROUTE_CHECK_SLOTS: usize = 4;
    /// Work out, once per installed population, which squads' spawns cannot
    /// reach any objective on the navmesh, walking or through certified drops.
    /// A squad counts as unroutable only when at least one of its slots is
    /// on the navmesh and none of them reaches an objective; missing
    /// navigation data or an off-mesh slot never demotes a squad.
    ///
    /// The check routes from up to `ROUTE_CHECK_SLOTS` slots per squad to
    /// every objective until one reaches; on a large map with walled-off
    /// objectives that is seconds of navmesh search, so outside unit tests it
    /// runs on a worker thread. Until it answers, squads rank as routable
    /// (the same as missing navigation data); the answer is applied on a
    /// later tick, normally while humans wait for the first wave.
    pub(crate) fn cache_squad_routes(&mut self, wall: u64) -> Result<(), &'static str> {
        if let Some(job) = &self.bot_registry.squad_route_job {
            match job.try_recv() {
                Ok(routes) => {
                    self.bot_registry.squad_route_job = None;
                    return self.apply_squad_routes(routes, wall);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(()),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.bot_registry.squad_route_job = None;
                }
            }
        }
        let Some(config) = self.bot_registry.config.as_ref() else {
            return Ok(());
        };
        let Some(catalog) = self.spawn_catalog.as_ref() else {
            return Ok(());
        };
        let squads: Vec<u16> = catalog
            .map_pool()
            .squads
            .iter()
            .map(|s| s.index)
            .filter(|squad| !self.bot_registry.squad_routes.contains_key(squad))
            .collect();
        if squads.is_empty() {
            return Ok(());
        }
        let (Some(mesh), Some(rules), Some(objectives)) = (
            self.navmesh_world.as_ref(),
            self.fall_damage_rules.as_ref(),
            self.objective_catalog.as_ref(),
        ) else {
            self.bot_registry
                .squad_routes
                .extend(squads.into_iter().map(|squad| (squad, true)));
            return Ok(());
        };
        let goals: Vec<[f64; 3]> = objectives
            .objects
            .iter()
            .filter_map(|o| {
                o.interaction
                    .as_ref()
                    .map(|r| r.position)
                    .or_else(|| o.demolition.as_ref().map(|r| r.position))
            })
            .map(|p| p.map(f64::from))
            .collect();
        let starts: Vec<(u16, Vec<[f64; 3]>)> = squads
            .into_iter()
            .map(|squad| {
                let slots = config
                    .slots
                    .iter()
                    .filter(|s| s.squad == Some(squad))
                    .take(Self::ROUTE_CHECK_SLOTS)
                    .map(|slot| point(slot.position))
                    .collect();
                (squad, slots)
            })
            .collect();
        let (mesh, rules) = (mesh.clone(), rules.clone());
        if !self.bot_spawn_routes.inline {
            let (answer, job) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("bot-squad-routes".into())
                .spawn({
                    let (mesh, rules, goals, starts) =
                        (mesh.clone(), rules.clone(), goals.clone(), starts.clone());
                    move || {
                        crate::navmesh::lower_worker_priority();
                        let _ = answer.send(squad_routes(&mesh, &rules, &goals, &starts));
                    }
                });
            if spawned.is_ok() {
                self.bot_registry.squad_route_job = Some(job);
                return Ok(());
            }
        }
        let routes = squad_routes(&mesh, &rules, &goals, &starts);
        self.apply_squad_routes(routes, wall)
    }
    /// Headless simulation: wait for the squad route check outside the timed
    /// phases, then apply it on this tick.
    pub(crate) fn wait_bot_squad_routes(&mut self) -> Option<BTreeMap<u16, bool>> {
        let job = self.bot_registry.squad_route_job.take()?;
        job.recv().ok()
    }
    pub(crate) fn apply_squad_routes(
        &mut self,
        routes: BTreeMap<u16, bool>,
        wall: u64,
    ) -> Result<(), &'static str> {
        let mut unroutable = Vec::new();
        for (squad, routable) in routes {
            if self.bot_registry.squad_routes.contains_key(&squad) {
                continue;
            }
            if !routable {
                unroutable.push(squad);
            }
            self.bot_registry.squad_routes.insert(squad, routable);
        }
        if !unroutable.is_empty() {
            self.record(
                json!({"op":"bot_population_unroutable_squads","squads":unroutable,
                    "reason":"no_route_from_spawn_to_any_objective"}),
                wall,
            )?;
        }
        Ok(())
    }
    /// The bot a shrinking population retires first: the reverse of the fill
    /// order (the last-filled squad, then its highest character index), so the
    /// squads that remain stay packed.
    fn last_filled_bot(&self, team: Option<u8>) -> Option<u16> {
        self.bot_registry
            .bots
            .iter()
            .filter(|(_, b)| team.is_none_or(|team| b.target.squad.team() == team))
            .max_by_key(|(id, b)| {
                let squad = b.target.squad.squad_index();
                (self.bot_fill_rank(squad), squad, **id)
            })
            .map(|(&id, _)| id)
    }
    /// The first spawn wave a side's bots wait for before their first
    /// lives, or None when they need not wait. A side with a human confirmed
    /// waits for its own first wave, unless one of its humans is already
    /// alive. A side without a human or clock counts as confirmed when
    /// another side's first human did (the earliest such side), so each side
    /// keeps its authored initial spawn delay: retail defenders come in
    /// before attackers.
    ///
    /// Both count from the schedule's first wave, never from the wave the
    /// clock is renewed to: with strategics a clock's next wave is always
    /// ahead, so a lone defender's attackers counting from it never came in.
    pub(crate) fn bot_team_first_wave(&self, team: u8) -> Option<Duration> {
        let humans = |side: usize| {
            self.peers
                .values()
                .chain(self.active.iter())
                .filter(move |a| usize::from(a.team()) == side)
        };
        let team = usize::from(team);
        if humans(team).any(|a| a.entered_game && a.life.is_alive()) {
            return None;
        }
        if let Some(clock) = self.team_waves[team] {
            return humans(team).next().map(|_| clock.first_wave);
        }
        let delays = self.match_profile().initial_spawn_delay_ms;
        // When each other side's first human confirmed, from its clock.
        self.team_waves
            .others(team as u8)
            .filter_map(|(other, clock)| {
                let other = usize::from(other);
                humans(other).next()?;
                clock
                    .as_ref()?
                    .first_wave
                    .checked_sub(Duration::from_millis(u64::from(delays[other])))
            })
            .min()?
            .checked_add(Duration::from_millis(u64::from(delays[team])))
    }

    pub(crate) fn reconcile_bot_population(
        &mut self,
        now: Duration,
        wall: u64,
        actors: &mut crate::actor_collision::ActorGrid,
    ) -> Result<(), &'static str> {
        let body = self.bot_movement_body();
        let humans: Vec<_> = self
            .active
            .iter()
            .chain(self.peers.values())
            .map(|a| {
                (
                    a.reservation.player,
                    a.team(),
                    a.tracking.sample.map(|s| s.position),
                )
            })
            .collect();
        let config = self.bot_registry.config.as_ref().unwrap().clone();
        let mut desired = self.bot_registry.total.saturating_sub(humans.len());
        if let Some(team) = config.regional_team {
            let team_humans = humans.iter().filter(|human| human.1 == team).count();
            desired = desired
                .min(
                    self.match_profile()
                        .team_capacity
                        .saturating_sub(team_humans),
                )
                .min(config.slots.len());
        }
        let human_ids: BTreeSet<_> = humans.iter().map(|h| h.0).collect();
        let collisions: Vec<_> = self
            .bot_registry
            .bots
            .keys()
            .copied()
            .filter(|id| human_ids.contains(id))
            .collect();
        for id in collisions {
            self.retire_bot_for_human(id, now, wall)?;
        }
        while self.bot_registry.bots.len() > desired {
            let counts = |team| {
                humans.iter().filter(|h| h.1 == team).count()
                    + self
                        .bot_registry
                        .bots
                        .values()
                        .filter(|b| b.target.squad.team() == team)
                        .count()
            };
            let team = fullest_side(self.team_count().teams().map(|team| (team, counts(team))));
            let id = self
                .last_filled_bot(Some(team))
                .or_else(|| self.last_filled_bot(None))
                .unwrap();
            self.retire_bot_for_human(id, now, wall)?;
        }
        // A forced ID replacement may remove the other side's bot. Retire an
        // overfull-side bot, then refill the underfull side; never evict humans.
        let teams = self.team_count();
        if config.regional_team.is_none() {
            for team in teams.teams() {
                loop {
                    let count = humans.iter().filter(|h| h.1 == team).count()
                        + self
                            .bot_registry
                            .bots
                            .values()
                            .filter(|b| b.target.squad.team() == team)
                            .count();
                    if count <= self.bot_registry.total.div_ceil(teams.len()) {
                        break;
                    }
                    let Some(id) = self.last_filled_bot(Some(team)) else {
                        break;
                    };
                    self.retire_bot_for_human(id, now, wall)?;
                }
            }
        }
        // Human reservations own squad space before their initial snapshot is
        // published. A late admission can replace a bot in a different squad;
        // retire any newly overfull squad and refill the actual vacancies below.
        let squads: Vec<_> = self
            .spawn_catalog
            .as_ref()
            .ok_or("spawn_catalog_unavailable")?
            .map_pool()
            .squads
            .iter()
            .map(|s| s.index)
            .collect();
        for squad in squads {
            while self.squad_reservation_count(squad) + self.bot_registry.members(squad).count()
                > self.match_profile().squad_capacity
            {
                let Some(id) = self.bot_registry.members(squad).max() else {
                    break;
                };
                self.retire_bot_for_human(id, now, wall)?;
            }
        }
        if self.bot_registry.bots.len() < desired {
            self.cache_squad_routes(wall)?;
        }
        // The first wave each side's bots wait for, as the humans set it;
        // bots allocated below do not move it. A side that has started
        // refills at any time.
        let first_waves: Vec<_> = teams
            .teams()
            .map(|team| self.bot_team_first_wave(team))
            .collect();
        let sides_started = self.bot_registry.sides_started;
        let due = |team: u8| first_waves[usize::from(team)].is_none_or(|due| due <= now);
        let wait = self.first_bots_wait_for();
        for team in teams.teams().filter(|&team| due(team)) {
            if !sides_started[usize::from(team)] {
                self.note_first_bots_wait(team, wait, now, wall)?;
            }
        }
        let started = |team: u8| sides_started[usize::from(team)] || wait.is_none() && due(team);
        let mut placed = BTreeSet::new();
        while self.bot_registry.bots.len() < desired {
            let counts = |team| {
                humans.iter().filter(|h| h.1 == team).count()
                    + self
                        .bot_registry
                        .bots
                        .values()
                        .filter(|b| b.target.squad.team() == team)
                        .count()
            };
            // A side whose first wave is still ahead waits for it; the other
            // sides fill meanwhile, up to their share. The emptiest side
            // fills first (ties: the lower team).
            let team = match config.regional_team {
                Some(team) => team,
                None => {
                    let share = self.bot_registry.total.div_ceil(teams.len());
                    match fill_order(teams.teams().map(|team| (team, counts(team))))
                        .into_iter()
                        .find(|&team| started(team) && counts(team) < share)
                    {
                        Some(team) => team,
                        None => break,
                    }
                }
            };
            if !started(team) {
                break;
            }
            let used: BTreeSet<_> = self.bot_registry.bots.values().map(|b| b.slot).collect();
            let catalog = self
                .spawn_catalog
                .as_ref()
                .ok_or("spawn_catalog_unavailable")?;
            // Pack squads in fill order instead of spreading bots over them.
            let capacity = self.match_profile().squad_capacity;
            let mut squads: Vec<_> = catalog
                .map_pool()
                .squads
                .iter()
                .filter(|s| s.team == team)
                .filter(|s| self.squad_occupants(s.index) < capacity)
                .map(|s| (self.bot_fill_rank(s.index), s.index))
                .collect();
            squads.sort_unstable();
            let selected = squads.into_iter().find_map(|(_, squad)| {
                config
                    .slots
                    .iter()
                    .enumerate()
                    .find(|(i, s)| {
                        s.team == team
                            && s.squad.is_none_or(|bound| bound == squad)
                            && !used.contains(i)
                            && (config.regional_team.is_none()
                                || regional_slot_source_active(catalog, s))
                            && !actors
                                .occupied(u16::MAX, point(s.position), actors.probe())
                                .unwrap_or(true)
                    })
                    .map(|(i, s)| (squad, i, s))
            });
            let Some((squad, slot_index, slot)) = selected else {
                if self
                    .bot_registry
                    .last_wait_receipt
                    .is_none_or(|last| now.saturating_sub(last) >= Duration::from_secs(1))
                {
                    self.record(json!({"op":"bot_population_waiting","reason":"spawn_slots_occupied","team":team,"desired_bots":desired,"actual_bots":self.bot_registry.bots.len()}),wall)?;
                    self.bot_registry.last_wait_receipt = Some(now);
                }
                break;
            };
            // Bots leave the human range for last; see world_capacity.
            let Some(index) = world_capacity::bot_index_order_for(
                self.match_profile().team_capacity,
                teams,
                self.admission_capacity(),
            )
            .find(|i| !human_ids.contains(i) && !self.bot_registry.bots.contains_key(i)) else {
                return Err("bot_population_no_free_character_index");
            };
            let squad = replication::SquadAddress::from_index_for_teams(teams, squad)?;
            let used_roles: BTreeSet<_> = self
                .bot_registry
                .bots
                .values()
                .filter(|b| b.target.squad == squad)
                .map(|b| b.role_slot)
                .collect();
            let role_slot = (0..8)
                .find(|role| !used_roles.contains(role))
                .ok_or("bot_population_no_free_role")?;
            let faction = self
                .match_profile()
                .faction_of(team)
                .ok_or("invalid_bot_team")?;
            let generation = self
                .bot_registry
                .generations
                .get(&index)
                .copied()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("bot_generation_exhausted")?;
            // A refill mid-match starts at the squad's active spawn as well.
            let mut life_receipts = Vec::new();
            let spawn = match self.choose_bot_life_spawn(
                index,
                squad.squad_index(),
                slot_index,
                actors,
                &mut life_receipts,
            )? {
                crate::bot_spawn_selection::LifeSpawnChoice::Spawn(spawn) => spawn,
                // The slot was free when selected above.
                crate::bot_spawn_selection::LifeSpawnChoice::Wait => {
                    crate::bot_spawn_selection::LifeSpawn {
                        position: slot.position,
                        spawn_point: slot.source_spawn,
                        arrival: crate::bot_spawn_selection::Arrival::PopulationSlot,
                        objective: None,
                    }
                }
            };
            for receipt in life_receipts {
                self.record(receipt, wall)?;
            }
            let mut runtime = BotRuntime::spawned(now, spawn.position);
            runtime.generation = generation;
            runtime.phase = BotPhase::Complete;
            let guarded_world = match config
                .regional_collision
                .as_ref()
                .map(|scope| scope.capture(self, now, None))
                .transpose()
            {
                Ok(world) => world,
                Err(_) => break,
            };
            let terrain = bot_physics::WorldTerrain::new(
                guarded_world.as_ref().or(self.collision_world.as_ref()),
                self.map_name(),
            )
            .map_err(|e| e.code())?;
            match terrain.start_motion(runtime.physical_position(), body) {
                Ok(motion) => runtime.physics_motion = Some(motion),
                Err(bot_physics::PhysicsError::RegionalBlocked) => break,
                Err(error) => return Err(error.code()),
            }
            let used_names: BTreeSet<_> = self
                .bot_registry
                .bots
                .values()
                .map(|b| b.name_index)
                .collect();
            let name_index = (0..self.bot_names.len() as u16)
                .find(|i| !used_names.contains(i))
                .ok_or("bot_name_index_exhausted")?;
            let display_name = self
                .bot_names
                .name_for(name_index)
                .ok_or("bot_name_index")?
                .to_owned();
            let (loadout, kit) = self.bot_life_kit(faction, squad, role_slot, name_index)?;
            // Squad medics carry the item that heals others, and squad
            // engineers the mode's repair tool; each swaps its own role
            // slot's self-healing item. A varied kit for those slots already
            // carries the item, so the swap leaves it unchanged.
            let loadout = crate::bot_healing::medic_loadout(
                &self.bot_registry.config.as_ref().unwrap().healing,
                role_slot,
                &self.item_catalog,
                loadout,
            );
            let loadout = crate::bot_repair::engineer_loadout(
                &self.bot_registry.config.as_ref().unwrap().repair,
                role_slot,
                &self.item_catalog,
                self.bot_repair_tool().map(|tool| tool.item_id),
                loadout,
            );
            // A side containing only bots still owns a shared schedule. Adopt
            // the same authored first-participant policy as human confirmation,
            // while preserving both initial bot admission and an existing phase.
            let new_clock = if self.team_waves[usize::from(team)].is_none() {
                let policy = self.match_profile();
                let first_deadline = match first_waves[usize::from(team)] {
                    Some(due) => due,
                    None => now
                        .checked_add(Duration::from_millis(u64::from(
                            policy.initial_spawn_delay_ms[usize::from(team)],
                        )))
                        .ok_or("wave_clock_overflow")?,
                };
                Some(TeamWaveClock::starting(
                    first_deadline,
                    Duration::from_millis(u64::from(self.strategic_spawn_interval(
                        team,
                        policy.spawn_wave_ms[usize::from(team)],
                    )?)),
                ))
            } else {
                None
            };
            let mut spawn_receipt = json!({"op":"bot_population_spawn","name":display_name,"name_index":name_index,"object_index":index,"generation":generation,"team":team,"squad_index":squad.squad_index(),"source_spawn":slot.source_spawn,"slot":slot_index,"spawn_point_index":spawn.spawn_point,"arrival":spawn.arrival.code(),"position":spawn.position,"objective":spawn.objective.map(|o| o.0),"objective_route_m":spawn.objective.map(|o| o.1)});
            if let Some(kit) = &kit {
                spawn_receipt["kit"] = json!(kit.id);
                spawn_receipt["kit_role"] = json!(kit.role.code());
                spawn_receipt["role_slot"] = json!(role_slot);
                spawn_receipt["head"] = json!(kit.head);
                spawn_receipt["voice"] = json!(kit.voice);
                spawn_receipt["primary"] = json!(loadout.inventories[0].slots[0]);
            }
            self.record(spawn_receipt, wall)?;
            if let Some(clock) = new_clock {
                self.team_waves[usize::from(team)] = Some(clock);
            }
            self.bot_registry.sides_started[usize::from(team)] = true;
            self.bot_registry.generations.insert(index, generation);
            placed.insert(index);
            self.retire_damage_attacker(index);
            self.bot_registry.bots.insert(
                index,
                WorldBot {
                    name_index,
                    stance: 0,
                    allocation_generation: generation,
                    firearm_kd: Default::default(),
                    target: Target {
                        object_index: index,
                        display_name: Some(display_name),
                        generation: 0,
                        position: spawn.position,
                        faction,
                        squad,
                        roster_published: true,
                        loadout,
                        script: None,
                        runtime: Some(runtime),
                        pending_move: None,
                        move_commands: Default::default(),
                    },
                    slot: slot_index,
                    role_slot,
                    kit,
                    own_loadout: None,
                    traffic_yield: None,
                    traffic_yield_cursor: 0,
                    traffic_progress: None,
                    holding_access: None,
                    delay_episode: None,
                    reconsider: None,
                    reconsider_at: Duration::ZERO,
                    reconsider_history: BTreeMap::new(),
                    drop_waiting: None,
                    drop_committed: false,
                    drop_permit: None,
                    cleared_drop_routes: BTreeMap::new(),
                    drop_queue_passage: None,
                    drop_holding_goal: None,
                    drop_holding_attempt: 0,
                    drop_holding_misses: 0,
                    holding_retry_at: Duration::ZERO,
                    holding_progress: None,
                    drop_resume: false,
                    drop_egress: false,
                    drop_retreat: false,
                    drop_retreat_preentry: false,
                    drop_reroute: false,
                    drop_resume_failure_at: None,
                    drop_queue_approach: Vec::new(),
                    drop_approach_ready: false,
                    drop_queue_since: None,
                    health: 400,
                    damage_revision: 0,
                    damage: initial_damage(),
                    yaw: 0,
                    firearm: Default::default(),
                    resupply: None,
                    resupply_seek: None,
                    resupply_planning: None,
                    resupply_planning_retry_at: Duration::ZERO,
                    healing: Default::default(),
                    received_healing: None,
                    downed: None,
                    revivals: 0,
                    medic_approach: None,
                    task_before_down: None,
                    life_spawn: spawn.spawn_point,
                    descent: None,
                    climb: None,
                    move_attempted: false,
                    due_respawn_wave: None,
                    respawn_wait: None,
                    last_move_receipt: None,
                    omitted_healthy_steps: 0,
                    last_move_since: None,
                    last_navigation_status: None,
                    task: Default::default(),
                    progress: Default::default(),
                    step_failed_at: None,
                    dev_held: false,
                    seat: None,
                    crew_walk: false,
                },
            );
            reserve_pose(actors, index, runtime.physical_position(), body)?;
        }
        let full = self.bot_registry.bots.len() >= desired;
        for team in teams.teams().filter(|&team| started(team)) {
            let bots = self.bot_registry.bots.values();
            let on_side = humans.iter().filter(|h| h.1 == team).count()
                + bots.filter(|b| b.target.squad.team() == team).count();
            let complete = full || on_side >= self.bot_registry.total.div_ceil(teams.len());
            self.start_first_bots(team, &placed, complete, actors, now, wall)?;
        }
        Ok(())
    }
    /// Remove the bots that hold a seat from a world nobody is left in, as
    /// [`Self::clear_bot_world`] removes them all: their hospitals and vehicles
    /// are about to be reset. The next player's arrival fills their places.
    /// Bots on their way to a seat stay, and forget it.
    pub(crate) fn clear_seated_bots(&mut self) {
        self.forget_crews();
        self.forget_vehicles();
        let registry = &mut self.bot_registry;
        let seated: Vec<_> = registry
            .bots
            .iter()
            .filter(|(_, bot)| bot.seated())
            .map(|(&index, _)| index)
            .collect();
        for index in seated {
            registry.bots.remove(&index);
            registry.reservations.remove(&index);
            Arc::make_mut(&mut registry.known)
                .values_mut()
                .for_each(|known| {
                    known.remove(&index);
                });
            registry.stats_publication.retire(index);
        }
        self.revoke_stale_bot_turrets();
    }
    pub(super) fn clear_bot_world(&mut self) {
        self.bot_registry.bots.clear();
        self.forget_crews();
        self.forget_vehicles();
        self.bot_gunners.forget_vehicles();
        self.revoke_stale_bot_turrets();
        self.bot_registry.known = Default::default();
        self.bot_registry.stats_publication = Default::default();
        self.bot_registry.reservations.clear();
        self.bot_registry.director = Default::default();
        self.bot_registry.drop_queues.clear();
        self.bot_registry.passage_last_clear.clear();
        self.bot_registry.delay_book = Default::default();
        self.bot_registry.collision_evidence = None;
        self.bot_registry.regional_unavailable = None;
        self.bot_registry.firearm_cursor = 0;
        self.bot_registry.spawn_qualification.clear();
        self.bot_registry.stale_spawn_qualification.clear();
        self.bot_registry.spawn_revalidated_at.clear();
        self.bot_registry.stale_lane_spawns.clear();
        self.bot_registry.lane_revalidated_at.clear();
        self.bot_registry.lane_spawns.clear();
        self.bot_registry.spawn_route_gates = None;
        self.bot_registry.spawn_candidates = Default::default();
        self.bot_spawn_routes.forget();
        self.bot_registry.sides_started = Default::default();
        self.bot_registry.first_starts = Default::default();
    }
}

#[cfg(test)]
#[path = "bot_three_team_tests.rs"]
pub(crate) mod three_team_tests;
#[cfg(test)]
pub(crate) mod identity_tests {
    use super::*;
    use crate::resources::tests::{retail_items, wire_profiles};
    /// Synthetic retail items with bootstrap loadouts for all three factions.
    pub(crate) fn bootstrap_items() -> item_catalog::ItemCatalog {
        bootstrap_items_for(&[0, 1, 2])
    }
    /// Starting loadouts for `factions` only.
    pub(crate) fn bootstrap_items_for(factions: &[u8]) -> item_catalog::ItemCatalog {
        with_bootstrap_loadouts(retail_items(), factions)
    }
    /// `items` with a starting loadout of item 2 for `factions`.
    pub(crate) fn with_bootstrap_loadouts(
        items: std::sync::Arc<item_catalog::ItemCatalog>,
        factions: &[u8],
    ) -> item_catalog::ItemCatalog {
        let mut proof = json!({"verified_binding":{"validated":true,"positions_compared":667,"blank_positions_compared":25,"blank_zero_empirically_verified":true}});
        for name in [
            "original_retail_elf_sha256",
            "snapshot_sha256",
            "catalog_sha256",
            "rules_sha256",
            "owner_attestation_sha256",
            "gear_slots_sha256",
            "comparator_sha256",
        ] {
            proof[name] = json!("a".repeat(64));
        }
        let mut kit = vec![None; 22];
        kit[..3].fill(Some(2));
        let rows:Vec<_>=(0..5).map(|i|json!({"update_id":1,"items":if i<3 {kit.clone()} else {vec![None;22]},"primary_ammo":if i<3 {7}else{0}})).collect();
        let bootstrap=crate::bootstrap_loadouts::BootstrapLoadouts::from_json(&json!({"schema_version":1,"application_id":20231,"provenance":proof,
            "factions":factions.iter().map(|f|json!({"faction":f,"class_ref":"CharacterClassInfo0","loadouts":rows})).collect::<Vec<_>>()}).to_string()).unwrap();
        std::sync::Arc::try_unwrap(items)
            .ok()
            .unwrap()
            .with_bootstrap_loadouts(bootstrap)
    }
    pub(crate) fn engine(prefix: &str) -> Engine<Vec<u8>> {
        let items = bootstrap_items();
        let names=crate::bot_names::Catalog::from_json(&serde_json::to_vec(&json!({"entries":[{"name":format!("{prefix} Alpha")},{"name":format!("{prefix} Bravo")}]})).unwrap()).unwrap();
        let spawns:spawn_catalog::SpawnCatalog=serde_json::from_value(json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC identity test",
            "active":{"map_name":"synthetic_arena","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"has_bunkers":false,"has_objectives":false},
            "maps":[{"name":"synthetic_arena","owner_faction":2,"spawn_count":1,
                "locations":[{"index":0,"token":1,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}],
                "squads":[{"index":0,"team":0,"platoon":0,"squad":0,"faction":null,"available":[0],"default_spawn":0},
                {"index":16,"team":1,"platoon":0,"squad":0,"faction":2,"available":[0],"default_spawn":0}]}]})).unwrap();
        let resources = EngineResources::for_application(
            std::sync::Arc::new(items),
            spawns,
            None,
            wire_profiles(),
            20231,
        )
        .unwrap()
        .with_bot_names(names);
        let mut engine = Engine::from_resources(Vec::new(), 100_000, resources);
        engine.maximum_players = 2;
        let world = json!({"format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":"synthetic_arena","build":"synthetic","coverage":"provisional","provenance":["Synthetic identity test floor"],"unknowns":["Not a game map"],
            "physics_regions":[{"min":[-10.,-5.,-10.],"max":[10.,8.,10.],"ground_verified":true,"obstacles_verified":true,"provenance":["Synthetic floor"]}]},
            "instances":[{"id":"floor","vertices_xyz":[[-10.,0.,-10.],[10.,0.,-10.],[10.,0.,10.],[-10.,0.,10.]],"triangles":[[0,2,1],[0,3,2]]}]});
        engine = engine.with_collision_world(
            collision::CollisionWorld::from_bytes(
                &serde_json::to_vec(&world).unwrap(),
                collision::CollisionLimits::default(),
            )
            .unwrap(),
        );
        let config:BotPopulation=serde_json::from_value(json!({"format":"mag_bot_population_v1","map_name":"synthetic_arena","firearms":{"enabled":false},"slots":[
            {"team":0,"position":{"x":2.,"y":0.,"z":2.}}, {"team":1,"position":{"x":6.,"y":0.,"z":2.}}]})).unwrap();
        engine.with_bot_population(config, 2).unwrap()
    }
    pub(crate) fn populated_engine(prefix: &str) -> Engine<Vec<u8>> {
        let mut engine = engine(prefix);
        engine
            .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
            .unwrap();
        engine
    }

    /// Run the bots `target` already has under this module's population
    /// settings, as a world of `total` characters.
    pub(crate) fn adopt_population(target: &mut Engine<Vec<u8>>, total: usize) {
        let mut config = engine("Synthetic Settings").bot_registry.config;
        config.as_mut().unwrap().map_name = target.map_name().to_owned();
        let registry = &mut target.bot_registry;
        registry.config = config;
        registry.total = total;
        registry.generations = registry
            .bots
            .iter()
            .map(|(&id, bot)| (id, bot.target.runtime.unwrap().generation))
            .collect();
    }

    #[test]
    fn indexed_combat_generations_match_the_full_snapshot_scan() {
        let mut engine = populated_engine("Synthetic Generations");
        let first = *engine.bot_registry.bots.keys().next().unwrap();
        // A second life changes the identity a detection must match.
        let bot = engine.bot_registry.bots.get_mut(&first).unwrap();
        let mut runtime = bot.target.runtime.unwrap();
        runtime.generation += 4;
        bot.target.runtime = Some(runtime);
        let snapshots = engine.bot_combat_snapshots();
        assert!(snapshots.len() >= 2);
        assert_eq!(engine.bot_combat_snapshot_count(), snapshots.len());
        // A bot that sits down stays detectable, under the same identity.
        let seat = crate::seated_death::SeatIdentity::Bunker {
            index: Some(5),
            seat: 1,
        };
        crate::character_seats::tests::sit(&mut engine, first, seat);
        assert_eq!(engine.bot_combat_snapshots().len(), snapshots.len() - 1);
        assert_eq!(engine.detectable_bots().len(), snapshots.len());
        assert_eq!(engine.bot_combat_snapshot_count(), snapshots.len());
        for index in 0..=u16::from(u8::MAX) {
            let scanned: Vec<_> = snapshots
                .iter()
                .filter(|b| b.object_index == index)
                .map(|b| b.generation)
                .collect();
            assert_eq!(
                engine.bot_combat_generations(index).collect::<Vec<_>>(),
                scanned,
                "{index}"
            );
            assert_eq!(
                engine.current_detection_identity(index),
                scanned
                    .first()
                    .map(|g| crate::active_ability_engine::bot_identity(index, *g))
            );
            let squad = (0..32)
                .find(|s| engine.bot_registry.members(*s).any(|id| id == index))
                .unwrap_or(u16::MAX);
            assert_eq!(engine.bot_registry.squad_of(index), squad, "{index}");
        }
    }

    #[test]
    fn profiled_bot_population_settles_and_rests_on_the_selected_slope() {
        use crate::navmesh::{BakeInput, Bounds, MovementProfile, NavMesh};
        use sha2::{Digest, Sha256};
        let vertices = [[0., 0., 0.], [10., 11., 0.], [10., 11., 10.], [0., 0., 10.]];
        let triangles = [[0u32, 2, 1], [0, 3, 2]];
        let min = [-1., -3., -1.];
        let max = [11., 15., 11.];
        let raw = serde_json::to_vec(&json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":"synthetic_arena","build":"synthetic","coverage":"provisional",
                "provenance":["synthetic incline"],"unknowns":[],"physics_regions":[
                    {"min":min,"max":max,"ground_verified":true,"obstacles_verified":true,
                     "provenance":["synthetic bounded incline"]}]},
            "instances":[{"id":"ramp","vertices_xyz":vertices,"triangles":triangles}]
        }))
        .unwrap();
        let world = collision::CollisionWorld::from_bytes(&raw, Default::default()).unwrap();
        let mut hash = Sha256::new();
        hash.update(b"MAG-NAV-GEOMETRY-v1\0");
        hash.update(4u32.to_le_bytes());
        hash.update(2u32.to_le_bytes());
        for x in vertices.into_iter().flatten() {
            hash.update((x as f32).to_le_bytes());
        }
        for index in triangles.into_iter().flatten() {
            hash.update(index.to_le_bytes());
        }
        let input = BakeInput {
            format: "mag_navmesh_bake_input_v1".into(),
            map_name: "synthetic_arena".into(),
            world_sha256: world.source_sha256().to_owned(),
            geometry_sha256: format!("{:x}", hash.finalize()),
            bounds: Bounds { min, max },
            physics_regions: world.metadata().physics_regions.clone(),
            vertices: vertices.map(|p| p.map(|x| x as f32)).to_vec(),
            triangles: triangles.to_vec(),
        };
        let profile = MovementProfile::synthetic(54.);
        let artifact = crate::navmesh::bake_with_movement_profile(input, &profile).unwrap();
        let slope_mesh = NavMesh::load_with_movement_profile(
            artifact,
            world.source_sha256(),
            "synthetic_arena",
            &profile,
        )
        .unwrap();
        let mut other_raw = raw;
        other_raw.push(b' ');
        let other_world =
            collision::CollisionWorld::from_bytes(&other_raw, Default::default()).unwrap();
        assert_eq!(
            slope_mesh.validate_coverage(&other_world).unwrap_err().0,
            "navmesh_source_mismatch"
        );
        let mut e = engine("Synthetic Slope");
        let mut config = e.bot_registry.config.take().unwrap();
        config.slots[0].position = replication::CharacterPosition {
            x: 2.,
            y: 3.2,
            z: 2.,
        };
        config.slots[1].position = replication::CharacterPosition {
            x: 6.,
            y: 7.6,
            z: 5.,
        };
        let mut e = e
            .with_collision_world(world)
            .with_navmesh_world(slope_mesh)
            .with_bot_population(config, 2)
            .unwrap_or_else(|reason| panic!("{reason}"));
        e.reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
            .unwrap();
        assert_eq!(e.bot_registry.bots.len(), 2);
        let reserve = e.handle(
            Request::Reserve {
                v: BRIDGE_VERSION,
                request_id: "synthetic-slope-reserve".into(),
                reservation_id: "synthetic-slope-profile-recipient".into(),
                world_id: 1,
                player_id: 0,
                account_id: 1,
                session_key: "aaaaaaaaaaaaaaaa".into(),
                access_key: "bbbbbbbbbbbbbbbb".into(),
                character: serde_json::from_value(json!({"name":"Synthetic Slope Observer",
                    "faction":2,"head":0,"voice":0,"universe_id":26,"character_id":1}))
                .unwrap(),
            },
            Duration::ZERO,
            1,
        );
        assert!(reserve.ok, "{:?}", reserve.error);
        crate::spawn_progression::ready(e.active.as_mut().unwrap());
        let now = Duration::from_millis(250);
        e.tick_bots(now, 1).unwrap();
        let (&id, bot) = e.bot_registry.bots.iter_mut().next().unwrap();
        let idle = bot.target.runtime.unwrap();
        assert_eq!(idle.last_update, now);
        assert!(idle.physics_motion.unwrap().grounded);
        let mesh = e.navmesh_world.clone().unwrap();
        bot.target
            .begin_registry_move(
                mesh,
                "synthetic_arena",
                BotMove {
                    mode: BotMoveMode::Navmesh,
                    destination: replication::CharacterPosition {
                        x: idle.position.x + 1.0,
                        y: idle.position.y + 1.1,
                        z: idle.position.z,
                    },
                    duration_ms: 4000,
                    update_ms: 100,
                    yaw: None,
                    sprint: false,
                },
                now,
                400,
                None,
            )
            .unwrap();
        let walked_at = Duration::from_millis(750);
        e.tick_bots(walked_at, 2).unwrap();
        let walked = e.bot_registry.bots[&id].target.runtime.unwrap();
        assert!(
            walked.position.x - idle.position.x > 0.2,
            "idle {:?}, followed {:?}",
            idle.position,
            walked.position
        );
        assert!(walked.physics_motion.unwrap().grounded);

        e.commit_bot_damage(
            id,
            walked.generation,
            replication::CharacterDamage {
                health_quarter_points: 0,
                ..initial_damage()
            },
            walked_at,
        )
        .unwrap();
        let respawn_at = Duration::from_secs(120);
        e.tick_bots(respawn_at, 3).unwrap();
        let respawned = e.bot_registry.bots[&id].target.runtime.unwrap();
        assert_eq!(respawned.generation, walked.generation + 1);
        e.tick_bots(respawn_at + now, 3).unwrap();
        let rested = e.bot_registry.bots[&id].target.runtime.unwrap();
        assert!(rested.physics_motion.unwrap().grounded);
        assert_eq!(rested.position, idle.position);
    }

    #[test]
    fn external_identities_reach_real_allocation_audit_and_client_snapshots() {
        let mut a = engine("Synthetic First");
        let mut b = engine("Synthetic Second");
        for (engine, prefix) in [(&mut a, "Synthetic First"), (&mut b, "Synthetic Second")] {
            engine
                .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
                .unwrap();
            assert_eq!(engine.bot_registry.bots.len(), 2);
            let names: std::collections::BTreeSet<_> = engine
                .bot_registry
                .bots
                .values()
                .map(|b| b.target.display_name.as_deref().unwrap().to_owned())
                .collect();
            assert_eq!(
                names,
                std::collections::BTreeSet::from([
                    format!("{prefix} Alpha"),
                    format!("{prefix} Bravo")
                ])
            );
            for bot in engine.bot_registry.bots.values() {
                let snapshot = bot
                    .snapshot(Duration::ZERO, engine.wire_profile, false)
                    .unwrap();
                let expected = format!(
                    "{prefix} {}",
                    if bot.name_index == 0 {
                        "Alpha"
                    } else {
                        "Bravo"
                    }
                );
                let runtime = bot.target.runtime.unwrap();
                let physical = replication::CharacterRespawn {
                    sequence: 1,
                    timestamp_ms: 0,
                    object_index: bot.target.object_index,
                    state: replication::CharacterState {
                        state: 1,
                        stance: 0,
                        user_data: [0; 3],
                    },
                    position: runtime.position,
                    pitch: bot.firearm.packed_pitch(),
                    yaw: bot.yaw,
                    damage: bot.damage,
                };
                let mut loadout = bot.target.loadout.clone();
                loadout.primary = bot.firearm.item(loadout.primary);
                let expected_packet = dummy::character_snapshot(
                    bot.target.object_index,
                    1,
                    0,
                    &loadout,
                    bot.target.faction,
                    engine.wire_profile,
                    &expected,
                    bot.target.squad,
                    Some(&physical),
                    bot.appearance(),
                )
                .unwrap();
                assert_eq!(
                    snapshot, expected_packet,
                    "selected external identity must reach the native character snapshot"
                );
            }
            let records: Vec<serde_json::Value> = String::from_utf8(engine.writer.clone())
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .filter(|d: &serde_json::Value| d["op"] == "bot_population_spawn")
                .collect();
            assert_eq!(records.len(), 2);
            assert!(
                records
                    .iter()
                    .all(|r| names.contains(r["name"].as_str().unwrap()))
            );
        }
    }
}

#[cfg(test)]
mod convoy_tests {
    use super::*;
    #[test]
    fn an_idle_crowded_passage_grants_the_clear_waiter_at_the_front() {
        let ms = Duration::from_millis;
        // The idle clock starts on the first idle tick and is due after the grace.
        let mut idle = None;
        assert!(!crowd_grant_due(&mut idle, ms(1000), 1500));
        assert_eq!(idle, Some(ms(1000)));
        assert!(!crowd_grant_due(&mut idle, ms(2400), 1500));
        assert!(crowd_grant_due(&mut idle, ms(2500), 1500));
        // Zero disables it, however long the passage idles.
        let mut never = Some(Duration::ZERO);
        assert!(!crowd_grant_due(&mut never, ms(60_000), 0));
        // Nearest the launch first, whatever the ticket order; ties keep
        // ticket order; a waiter whose approach is blocked is passed over.
        let eligible = [(0, 7.5), (1, 2.0), (2, 4.0), (3, 2.0)];
        assert_eq!(crowd_grant(eligible, |_| true), Some(1));
        assert_eq!(crowd_grant(eligible, |&i| i != 1), Some(3));
        assert_eq!(crowd_grant(eligible, |&i| i == 0), Some(0));
        assert_eq!(crowd_grant(eligible, |_| false), None);
        assert_eq!(crowd_grant([], |_| true), None);
    }

    #[test]
    fn convoy_member_departs_only_off_the_pad_and_followers_wait_for_a_vacated_landing() {
        let launch = [10., 5., 10.];
        let buffer = 1.5;
        // Standing at the edge or still at launch height just past it: not departed.
        assert!(on_launch_pad([10., 5., 10.], launch, buffer));
        assert!(on_launch_pad([11.8, 5.2, 10.], launch, buffer));
        // Fallen below the launch body height or carried beyond the pad: departed.
        assert!(!on_launch_pad([11., 3.0, 10.], launch, buffer));
        assert!(!on_launch_pad([12.2, 5., 10.], launch, buffer));
        let landing = [14., 1., 10.];
        let gap = 1.0;
        // In flight (unsupported) always occupies the landing.
        assert!(landing_occupied([12., 3., 10.], false, landing, gap));
        // Landed and still within the gap: occupied.
        assert!(landing_occupied([14.5, 1., 10.], true, landing, gap));
        // Landed and a body diameter plus margin away: vacated.
        assert!(!landing_occupied([15.1, 1., 10.], true, landing, gap));
        // A different floor above the landing does not occupy it.
        assert!(!landing_occupied([14., 4., 10.], true, landing, gap));
        assert!(
            crate::bot_objectives::ObjectivePolicy::bundled().drop_convoy_landing_gap_m
                > 2. * bot_physics::Body::default().radius,
            "the bundled gap must keep two bodies from overlapping at the landing"
        );
    }

    #[test]
    fn supply_passage_cancellation_requires_exact_parent_and_safe_preentry() {
        let mut owner = holder(1);
        assert!(!owner.safely_cancel_supply_before_entry(None, true));
        owner.supply_owner = Some((1, "supply:41".into()));
        owner.cert_started = false;
        assert!(owner.safely_cancel_supply_before_entry(Some("supply:41"), true));
        assert!(!owner.safely_cancel_supply_before_entry(Some("supply:42"), true));
        assert!(!owner.safely_cancel_supply_before_entry(Some("supply:41"), false));
        owner.cert_started = true;
        assert!(!owner.safely_cancel_supply_before_entry(Some("supply:41"), true));
    }

    fn holder(id: u16) -> PassageOwner {
        let at = [80., 123., 173.];
        PassageOwner {
            life: PassageLife { id, generation: 1 },
            supply_owner: None,
            // Queue-time snapshot: still reads as an approach from 10.9 m.
            passage: DropPassage {
                id: 1,
                launch: at,
                landing: [80., 119., 169.],
                protected_bounds: crate::actor_collision::Bounds::body(
                    at,
                    bot_physics::Body::default(),
                ),
                phase: DropPhase::Approaching,
                distance_to_launch: 10.88,
                route_distance_to_launch: 10.88,
            },
            last_position: replication::CharacterPosition {
                x: 79.7,
                y: 119.,
                z: 169.4,
            },
            progress_at: Duration::ZERO,
            entered: true,
            cert_started: true,
        }
    }

    #[test]
    fn a_landed_departing_member_is_never_queued_again_behind_its_own_convoy() {
        let departed = PassageLife {
            id: 16,
            generation: 1,
        };
        let follower = PassageLife {
            id: 40,
            generation: 1,
        };
        let fresh = PassageLife {
            id: 56,
            generation: 1,
        };
        let mut q = PassageQueue {
            owner: Some(holder(follower.id)),
            departing: vec![holder(departed.id)],
            ..Default::default()
        };
        assert!(
            !q.issues_ticket(departed),
            "a departing member must not take a ticket for the passage it holds"
        );
        assert!(!q.issues_ticket(follower), "nor may the owner");
        assert!(q.issues_ticket(fresh));
        q.waiting.push_back(fresh);
        assert!(!q.issues_ticket(fresh), "one ticket per bot");
        // State left by the live 0.5.0 defect heals on the next tick.
        q.waiting.push_front(departed);
        q.waiting.push_back(follower);
        q.retire_held_tickets();
        assert_eq!(q.waiting, [fresh]);
    }

    #[test]
    fn a_body_blocked_walk_to_a_holding_spot_stops_accruing_progress() {
        let at = |x: f32, z: f32| replication::CharacterPosition { x, y: 0., z };
        let spot = at(10., 0.);
        let s = Duration::from_secs;
        // Walking: progress is stamped when the walk starts.
        let p = next_holding_progress(None, Some(spot), at(0., 0.), true, 0.6, s(1));
        assert_eq!(p.map(|p| p.2), Some(s(1)));
        // Blocked: less than 0.5 m moved, the original stamp is kept.
        let blocked = next_holding_progress(p, Some(spot), at(0.3, 0.), true, 0.6, s(4));
        assert_eq!(
            blocked.map(|p| p.2),
            Some(s(1)),
            "no progress keeps the old time"
        );
        // Moving again: 0.5 m or more restamps.
        let moving = next_holding_progress(blocked, Some(spot), at(0.6, 0.), true, 0.6, s(5));
        assert_eq!(moving.map(|p| p.2), Some(s(5)));
        // A new spot starts a new walk.
        let respot =
            next_holding_progress(blocked, Some(at(-5., 0.)), at(0.3, 0.), true, 0.6, s(6));
        assert_eq!(respot.map(|p| p.2), Some(s(6)));
        // Arrived, not walking or no spot: nothing to track.
        assert!(next_holding_progress(p, Some(spot), at(9.8, 0.), true, 0.6, s(7)).is_none());
        assert!(next_holding_progress(p, Some(spot), at(1., 0.), false, 0.6, s(7)).is_none());
        assert!(next_holding_progress(p, None, at(1., 0.), true, 0.6, s(7)).is_none());
        assert!(
            crate::bot_objectives::ObjectivePolicy::bundled().drop_holding_progress_stall_ms
                < crate::bot_objectives::ObjectivePolicy::bundled().drop_holding_stall_ms,
            "a body-blocked walk must restage sooner than the full holding stall"
        );
    }
}

#[cfg(test)]
#[path = "multi_human_join_tests.rs"]
mod multi_human_join_tests;

#[cfg(test)]
#[path = "queued_grenade_reward_tests.rs"]
mod queued_grenade_reward_tests;

#[cfg(test)]
#[path = "bot_passage_retirement_tests.rs"]
mod bot_passage_retirement_tests;
#[cfg(test)]
#[path = "bot_passage_stall_tests.rs"]
mod bot_passage_stall_tests;

#[cfg(test)]
#[path = "healing_reward_relationship_tests.rs"]
pub(crate) mod healing_reward_relationship_tests;

/// Isolated snapshot of precisely the registry fields ordinary damage mutates.
pub(crate) struct CharacterDamageCandidate {
    bots: BTreeMap<u16, WorldBot>,
    reservations: BTreeMap<u16, (crate::actor_collision::Reservation, Duration)>,
    known: Arc<BTreeMap<String, BTreeSet<u16>>>,
}
#[cfg(test)]
impl BotRegistry {
    /// Whether `squad`'s spawns route to an objective, once checked.
    pub(crate) fn squad_route(&self, squad: u16) -> Option<bool> {
        self.squad_routes.get(&squad).copied()
    }
    /// Whether the off-tick squad route check is still running.
    pub(crate) fn squad_route_check_running(&self) -> bool {
        self.squad_route_job.is_some()
    }
    /// The bots a recipient holds snapshots of, if it has been snapshotted.
    pub(crate) fn known_bots(&self, reservation_id: &str) -> Option<&BTreeSet<u16>> {
        self.known.get(reservation_id)
    }
    /// The population's fill total, for a test that adds a human.
    pub(crate) fn set_total_for_test(&mut self, total: usize) {
        self.total = total;
    }
    /// The bots a recipient holds snapshots of, for a test to set.
    pub(crate) fn known_for_test(&mut self, reservation_id: &str) -> &mut BTreeSet<u16> {
        Arc::make_mut(&mut self.known)
            .entry(reservation_id.to_owned())
            .or_default()
    }
}
impl BotRegistry {
    /// Whether the client of `reservation` has bot `index`'s present snapshot,
    /// or will once its queue drains.
    pub(crate) fn shown_to(&self, reservation: &str, index: u16) -> bool {
        self.known
            .get(reservation)
            .is_some_and(|bots| bots.contains(&index))
    }
    pub(crate) fn character_damage_candidate(&self) -> CharacterDamageCandidate {
        CharacterDamageCandidate {
            bots: self.bots.clone(),
            reservations: self.reservations.clone(),
            known: self.known.clone(),
        }
    }
    pub(crate) fn install_character_damage_candidate(&mut self, state: CharacterDamageCandidate) {
        self.bots = state.bots;
        self.reservations = state.reservations;
        self.known = state.known;
    }
}

impl BotRegistry {
    /// Put a boarding bot at its seat, at rest. Nobody meets a seated body,
    /// so it reserves no path there.
    pub(crate) fn place_seated(
        &mut self,
        id: u16,
        generation: u32,
        position: replication::CharacterPosition,
        now: Duration,
    ) -> Result<(), &'static str> {
        self.correct_character_position(id, generation, position, now)?;
        self.reservations.remove(&id);
        if let Some(runtime) = self
            .bots
            .get_mut(&id)
            .and_then(|bot| bot.target.runtime.as_mut())
        {
            runtime.physics_motion = Some(bot_physics::Motion::new(point(position)));
        }
        Ok(())
    }
    /// Move seated bot `id` with its vehicle. It stays at rest in its seat, so
    /// nothing it was doing ends.
    pub(crate) fn carry_seated(&mut self, id: u16, position: replication::CharacterPosition) {
        if let Some(bot) = self.bots.get_mut(&id).filter(|bot| bot.seated()) {
            bot.target.position = position;
            if let Some(runtime) = bot.target.runtime.as_mut() {
                runtime.position = position;
                runtime.physics_motion = Some(bot_physics::Motion::new(point(position)));
            }
        }
    }
    /// Owned force-position correction invalidates old navigation reservations.
    /// The next normal bot tick resumes navigation from the corrected body. A
    /// downed bot only lies elsewhere: a revival finds it there, and its life,
    /// its clock and the task it resumes stand.
    pub(crate) fn correct_character_position(
        &mut self,
        id: u16,
        generation: u32,
        position: replication::CharacterPosition,
        now: Duration,
    ) -> Result<(), &'static str> {
        position.validate()?;
        let until = now
            .checked_add(Duration::from_millis(250))
            .ok_or("acquisition_move_time_overflow")?;
        let bot = self
            .bots
            .get_mut(&id)
            .ok_or("acquisition_character_missing")?;
        let mut runtime = bot.target.runtime.ok_or("bot_runtime_missing")?;
        if runtime.generation != generation || (bot.health == 0 && bot.downed.is_none()) {
            return Err("stale_acquisition_character_generation");
        }
        let point = [
            f64::from(position.x),
            f64::from(position.y),
            f64::from(position.z),
        ];
        let mut motion = runtime
            .physics_motion
            .or(bot.downed.and_then(|downed| downed.motion))
            .unwrap_or_else(|| bot_physics::Motion::new(point));
        motion.position = point;
        motion.blocked = false;
        motion.grounded = false;
        let mut navmesh = development_bot_movement::NavmeshRuntime::default();
        if runtime.navmesh_state.fall.is_some() {
            let mut fall = fall_damage::PhysicalTracker::default();
            fall.reset(generation, motion)?;
            navmesh.fall = Some(fall);
        }
        runtime.position = position;
        runtime.navmesh_state = navmesh;
        if let Some(downed) = bot.downed.as_mut() {
            downed.motion = downed.motion.map(|_| motion);
            bot.target.position = position;
            bot.target.runtime = Some(runtime);
            return Ok(());
        }
        runtime.physics_motion = Some(motion);
        runtime.navigation_waypoint = 0;
        runtime.phase = BotPhase::Complete;
        runtime.since = now;
        runtime.last_update = now;
        bot.target.position = position;
        bot.target.runtime = Some(runtime);
        bot.target.pending_move = None;
        bot.task = Default::default();
        bot.move_attempted = false;
        bot.delay_episode = None;
        bot.reconsider = None;
        bot.reconsider_history.clear();
        bot.traffic_yield = None;
        bot.traffic_yield_cursor = 0;
        bot.traffic_progress = None;
        bot.holding_access = None;
        bot.drop_queue_passage = None;
        bot.drop_queue_since = None;
        bot.drop_waiting = None;
        bot.drop_permit = None;
        bot.drop_committed = false;
        bot.drop_holding_goal = None;
        bot.drop_resume = false;
        bot.drop_egress = false;
        bot.drop_retreat = false;
        bot.drop_retreat_preentry = false;
        bot.drop_reroute = false;
        bot.drop_resume_failure_at = None;
        bot.drop_queue_approach.clear();
        bot.holding_retry_at = now;
        bot.drop_approach_ready = false;
        bot.drop_holding_attempt = 0;
        bot.drop_holding_misses = 0;
        self.reservations.insert(
            id,
            (
                actor_collision::Reservation {
                    bounds: actor_collision::Bounds::body(point, bot_physics::Body::default()),
                    path: [point; 2],
                },
                until,
            ),
        );
        Ok(())
    }
}

#[cfg(test)]
mod regional_team_tests {
    use super::*;

    fn configured_slot() -> Value {
        json!({
            "format":"mag_bot_population_v1","map_name":"synthetic_arena","regional_team":0,
            "firearms":{"enabled":false},
            "regional_collision":{
                "world_sha256":"a".repeat(64),"spawn_sha256":"b".repeat(64),
                "ground_sha256":"c".repeat(64),"dynamic_catalog_sha256":"d".repeat(64),
                "structural_clv_sha256":"e".repeat(64),"min":[0.,0.,0.],"max":[8.,8.,8.]
            },
            "slots":[{"team":0,"squad":0,"source_spawn":0,"position":{"x":2.,"y":1.,"z":2.}}]
        })
    }

    #[test]
    fn regional_team_population_accepts_one_explicit_source_slot() {
        let config: BotPopulation = serde_json::from_value(configured_slot())
            .expect("one team opts in alongside a concrete regional guard");
        assert_eq!(config.validate(), Ok(()));
    }
    fn fixture() -> (Engine<Vec<u8>>, Value) {
        let mut engine = crate::acquisition_structural::connected_tests::fixture();
        let identity = identity_tests::engine("Regional Source");
        engine.item_catalog = identity.item_catalog;
        engine.bot_names = identity.bot_names;
        let bounds = ([96., 0., 96.], [105., 9., 105.]);
        let world = json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":"synthetic_arena","build":"synthetic","coverage":"provisional",
                "provenance":["Synthetic source allocation"],"unknowns":["Synthetic only"],
                "physics_regions":[{"min":bounds.0,"max":bounds.1,"ground_verified":true,
                    "obstacles_verified":true,"provenance":["Synthetic floor"]}]},
            "instances":[{"id":"floor","vertices_xyz":[[96.,2.,96.],[105.,2.,96.],[105.,2.,105.],[96.,2.,105.]],
                "triangles":[[0,2,1],[0,3,2]]}]
        });
        let collision = collision::CollisionWorld::from_bytes(
            &serde_json::to_vec(&world).unwrap(),
            Default::default(),
        )
        .unwrap();
        let mut config = configured_slot();
        let slot = &mut config["slots"][0];
        slot["position"] = json!(
            engine
                .spawn_catalog
                .as_ref()
                .unwrap()
                .point(0)
                .unwrap()
                .position
        );
        config["regional_collision"] = json!({
            "world_sha256":collision.source_sha256(),
            "spawn_sha256":engine.spawn_catalog.as_ref().unwrap().source_sha256().unwrap(),
            "ground_sha256":engine.ground_vehicles.as_ref().unwrap().raw_sha256(),
            "dynamic_catalog_sha256":engine.dynamic_body_resources.as_ref().unwrap().catalog.fingerprint(),
            "structural_clv_sha256":"a".repeat(64),
            "min":bounds.0,"max":bounds.1
        });
        engine.collision_world = Some(collision);
        engine.active.as_mut().unwrap().owner_fields.state = Some(replication::CharacterState {
            state: 1,
            stance: 0,
            user_data: [0; 3],
        });
        (engine, config)
    }

    fn reserve_human(engine: &mut Engine<Vec<u8>>, player: u16, faction: u8) {
        let response = engine.handle(
            Request::Reserve {
                v: BRIDGE_VERSION,
                request_id: format!("synthetic-reserve-{player}"),
                reservation_id: format!("synthetic-regional-reservation-{player}"),
                world_id: 1,
                player_id: player,
                account_id: u32::from(player) + 1,
                session_key: "aaaaaaaaaaaaaaaa".into(),
                access_key: "bbbbbbbbbbbbbbbb".into(),
                character: serde_json::from_value(json!({
                    "name":format!("Synthetic {player}"), "faction":faction,"head":0,"voice":0,
                    "universe_id":26,"character_id":u32::from(player)+1
                }))
                .unwrap(),
            },
            Duration::ZERO,
            1,
        );
        assert!(response.ok, "{:?}", response.error);
    }

    #[test]
    fn regional_team_uses_source_slot_without_moving_human_and_refills_after_index_collision() {
        let (engine, config) = fixture();
        let mut engine = engine
            .with_bot_population(serde_json::from_value(config).unwrap(), 2)
            .unwrap();
        let original = engine.active.as_ref().unwrap();
        let (faction, squad) = (
            original.reservation.character.faction,
            original.squad_catalog.squad_index(),
        );
        let mut grid = engine.actor_grid(Duration::ZERO).unwrap();
        engine
            .reconcile_bot_population(Duration::ZERO, 1, &mut grid)
            .unwrap();
        assert_eq!(engine.bot_registry.bots.len(), 1);
        let (&id, bot) = engine.bot_registry.bots.first_key_value().unwrap();
        assert_eq!(bot.target.squad.squad_index(), 0);
        let point = bot.target.runtime.unwrap().physical_position();
        assert_eq!([point[0], point[2]], [100., 100.]);

        let actor = engine.active.as_mut().unwrap();
        actor.reservation.player = id;
        // The normal admission reservation takes precedence over a live bot ID.
        engine
            .reconcile_bot_population(Duration::from_millis(500), 1, &mut Default::default())
            .unwrap();
        assert_eq!(engine.bot_registry.bots.len(), 1);
        assert!(!engine.bot_registry.bots.contains_key(&id));
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(actor.reservation.player, id);
        assert_eq!(actor.reservation.character.faction, faction);
        assert_eq!(actor.squad_catalog.squad_index(), squad);

        let defending = engine.match_profile().defending_faction;
        reserve_human(&mut engine, 1, defending);
        engine
            .reconcile_bot_population(Duration::from_secs(1), 1, &mut Default::default())
            .unwrap();
        assert!(
            engine.bot_registry.bots.is_empty(),
            "both human reservations take the two fill seats"
        );
    }

    #[test]
    fn regional_team_does_not_substitute_another_squad_when_its_bound_squad_is_full() {
        let (mut engine, config) = fixture();
        engine.bot_names = Default::default();
        let capacity = engine.match_profile().squad_capacity;
        let mut engine = engine
            .with_bot_population(serde_json::from_value(config).unwrap(), capacity + 1)
            .unwrap();
        engine
            .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
            .unwrap();
        assert_eq!(engine.bot_registry.bots.len(), 1);
        let attack = engine.match_profile().attacking_faction;
        let crowded_squad = engine.spawn_catalog.as_ref().unwrap().for_squad(0).unwrap();
        for player in 1..capacity as u16 {
            reserve_human(&mut engine, player, attack);
            // Start from a legitimate same-team populated reservation roster,
            // independent of the separate admission owner's balancing policy.
            let actor = engine
                .active
                .iter_mut()
                .chain(engine.peers.values_mut())
                .find(|actor| actor.reservation.player == player)
                .unwrap();
            actor.squad_catalog = std::sync::Arc::new(crowded_squad.clone());
        }
        assert_eq!(engine.squad_reservation_count(0), capacity);
        engine
            .reconcile_bot_population(Duration::from_millis(250), 1, &mut Default::default())
            .unwrap();
        assert_eq!(engine.squad_reservation_count(0), capacity);
        assert!(
            engine.bot_registry.bots.is_empty(),
            "the full bound squad has priority over bot fill"
        );
    }

    #[test]
    fn regional_team_rejects_scope_and_source_mismatches() {
        let (engine, config) = fixture();
        let mut balanced = config.clone();
        balanced.as_object_mut().unwrap().remove("regional_team");
        assert_eq!(
            engine
                .with_bot_population(serde_json::from_value(balanced).unwrap(), 2)
                .err(),
            Some("bot_population_insufficient_slots")
        );
        for (field, value, error) in [
            (
                "regional_team",
                json!(2),
                "bot_population_regional_team_requires_collision_scope",
            ),
            (
                "regional_collision",
                Value::Null,
                "bot_population_regional_team_requires_collision_scope",
            ),
            (
                "slots",
                json!([{"team":1,"squad":16,"source_spawn":8,"position":{"x":2.,"y":1.,"z":2.}}]),
                "bot_population_regional_team_requires_source_slots",
            ),
            (
                "slots",
                json!([{"team":0,"position":{"x":2.,"y":1.,"z":2.}}]),
                "bot_population_regional_team_requires_source_slots",
            ),
        ] {
            let mut candidate = config.clone();
            candidate[field] = value;
            let parsed: BotPopulation = serde_json::from_value(candidate).unwrap();
            assert_eq!(parsed.validate(), Err(error));
        }
        for (field, value, expected) in [
            (
                "source_spawn",
                json!(8),
                "bot_spawn_binding_not_authored_for_squad",
            ),
            (
                "position",
                json!({"x":101.,"y":3.,"z":100.}),
                "bot_population_regional_spawn_source_mismatch",
            ),
            (
                "goal",
                json!({"x":106.,"y":3.,"z":100.}),
                "bot_population_regional_goal_outside",
            ),
        ] {
            let (engine, mut candidate) = fixture();
            candidate["slots"][0][field] = value;
            assert_eq!(
                engine
                    .with_bot_population(serde_json::from_value(candidate).unwrap(), 2)
                    .err(),
                Some(expected)
            );
        }
    }
}

/// Per squad: whether a population slot on the navmesh reaches any goal,
/// walking or through certified drops. A squad without a slot on the
/// navmesh, or a map without goals, counts as routable.
fn squad_routes(
    mesh: &navmesh::NavMesh,
    rules: &crate::fall_damage::Rules,
    goals: &[[f64; 3]],
    starts: &[(u16, Vec<[f64; 3]>)],
) -> BTreeMap<u16, bool> {
    starts
        .iter()
        .map(|(squad, slots)| {
            let mut on_mesh = false;
            let mut routes = goals.is_empty();
            for &start in slots {
                if mesh.component_id(start).is_err() {
                    continue;
                }
                on_mesh = true;
                if goals.iter().any(|&goal| {
                    mesh.route_with_drops(start, goal, 5., rules, 400)
                        .is_ok_and(|r| r.status == navmesh::Status::Complete)
                }) {
                    routes = true;
                    break;
                }
            }
            (*squad, routes || !on_mesh)
        })
        .collect()
}

#[cfg(test)]
#[path = "bot_v212_tests.rs"]
mod v212_tests;
