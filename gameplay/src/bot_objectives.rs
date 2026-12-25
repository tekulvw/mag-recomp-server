//! World-owned phase-aware tactical routes and bounded physical objective operators.
use super::*;
use development_target::BotPhase;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DestinationRole {
    pub name: String,
    pub back_m: f64,
    pub side_m: f64,
}
fn drop_policy_default(name: &str) -> serde_json::Value {
    static DEFAULT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    DEFAULT.get_or_init(|| {
        serde_json::from_str(include_str!("../data/synthetic-bot-objective-policy.json"))
            .expect("bundled policy JSON")
    })[name]
        .clone()
}
fn default_interactions() -> bool {
    true
}
fn default_failure_cooldown() -> u64 {
    drop_policy_default("drop_failure_cooldown_ms")
        .as_u64()
        .unwrap()
}
fn default_congestion_headway() -> f64 {
    drop_policy_default("drop_congestion_headway_s")
        .as_f64()
        .unwrap()
}
fn default_drop_delay() -> crate::bot_traffic_costs::Policy {
    serde_json::from_value(drop_policy_default("drop_delay")).expect("bundled drop-delay policy")
}
fn default_traffic_query_budget() -> usize {
    drop_policy_default("drop_traffic_query_budget")
        .as_u64()
        .unwrap() as usize
}
fn default_entry_buffer() -> f64 {
    drop_policy_default("drop_entry_buffer_m").as_f64().unwrap()
}
fn default_queue_distance() -> f64 {
    drop_policy_default("drop_queue_distance_m")
        .as_f64()
        .unwrap()
}
fn default_clearance() -> f64 {
    drop_policy_default("drop_clearance_m").as_f64().unwrap()
}
fn default_preentry_stall() -> u64 {
    drop_policy_default("drop_preentry_stall_ms")
        .as_u64()
        .unwrap()
}
fn default_entry_lane() -> f64 {
    drop_policy_default("drop_entry_lane_m").as_f64().unwrap()
}
fn default_egress_grid() -> f64 {
    drop_policy_default("drop_egress_grid_m").as_f64().unwrap()
}
fn default_holding_grid() -> f64 {
    drop_policy_default("drop_holding_grid_m").as_f64().unwrap()
}
fn default_holding_candidates() -> usize {
    drop_policy_default("drop_holding_candidate_limit")
        .as_u64()
        .unwrap() as usize
}
fn default_holding_stall() -> u64 {
    drop_policy_default("drop_holding_stall_ms")
        .as_u64()
        .unwrap()
}
fn default_drop_crossing_share() -> f64 {
    drop_policy_default("drop_crossing_share").as_f64().unwrap()
}
fn default_drop_convoy_limit() -> usize {
    drop_policy_default("drop_convoy_limit").as_u64().unwrap() as usize
}
fn default_drop_crowd_grant_ms() -> u64 {
    drop_policy_default("drop_crowd_grant_ms").as_u64().unwrap()
}
fn default_drop_convoy_landing_gap_m() -> f64 {
    drop_policy_default("drop_convoy_landing_gap_m")
        .as_f64()
        .unwrap()
}
fn default_drop_holding_scan() -> usize {
    drop_policy_default("drop_holding_scan").as_u64().unwrap() as usize
}
fn default_wave_backlog() -> usize {
    drop_policy_default("wave_backlog").as_u64().unwrap() as usize
}
fn default_wave_route_queries_per_tick() -> usize {
    drop_policy_default("wave_route_queries_per_tick")
        .as_u64()
        .unwrap() as usize
}
fn default_wave_candidate_checks_per_tick() -> usize {
    drop_policy_default("wave_candidate_checks_per_tick")
        .as_u64()
        .unwrap() as usize
}
fn default_drop_holding_progress_stall_ms() -> u64 {
    drop_policy_default("drop_holding_progress_stall_ms")
        .as_u64()
        .unwrap()
}
fn default_spawn_exit_goal_weight() -> f64 {
    drop_policy_default("spawn_exit_goal_weight")
        .as_f64()
        .unwrap()
}
fn default_wave_planning_slice_us() -> u64 {
    drop_policy_default("wave_planning_slice_us")
        .as_u64()
        .unwrap()
}
/// Disk-backed local policy; a population may override the complete policy object.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectivePolicy {
    #[serde(default = "default_interactions")]
    pub(super) interactions_enabled: bool,
    #[serde(default = "default_failure_cooldown")]
    pub(super) drop_failure_cooldown_ms: u64,
    #[serde(default = "default_drop_delay")]
    pub(super) drop_delay: crate::bot_traffic_costs::Policy,
    #[serde(default = "default_traffic_query_budget")]
    pub(super) drop_traffic_query_budget: usize,
    #[serde(default = "default_congestion_headway")]
    pub(super) drop_congestion_headway_s: f64,
    #[serde(default = "default_entry_lane")]
    pub(super) drop_entry_lane_m: f64,
    #[serde(default = "default_egress_grid")]
    pub(super) drop_egress_grid_m: f64,
    #[serde(default = "default_holding_grid")]
    pub(super) drop_holding_grid_m: f64,
    #[serde(default = "default_holding_candidates")]
    pub(super) drop_holding_candidate_limit: usize,
    #[serde(default = "default_holding_stall")]
    pub(super) drop_holding_stall_ms: u64,
    #[serde(default = "default_entry_buffer")]
    pub(super) drop_entry_buffer_m: f64,
    #[serde(default = "default_queue_distance")]
    pub(super) drop_queue_distance_m: f64,
    #[serde(default = "default_clearance")]
    pub(super) drop_clearance_m: f64,
    #[serde(default = "default_preentry_stall")]
    pub(super) drop_preentry_stall_ms: u64,
    #[serde(default = "default_drop_crossing_share")]
    pub(super) drop_crossing_share: f64,
    #[serde(default = "default_drop_convoy_limit")]
    pub(super) drop_convoy_limit: usize,
    #[serde(default = "default_drop_convoy_landing_gap_m")]
    pub(super) drop_convoy_landing_gap_m: f64,
    /// A passage with waiters but no owner and no staged waiter for this long
    /// grants the waiter nearest its launch whose approach is clear (`0`: never).
    #[serde(default = "default_drop_crowd_grant_ms")]
    pub(super) drop_crowd_grant_ms: u64,
    #[serde(default = "default_drop_holding_scan")]
    pub(super) drop_holding_scan: usize,
    #[serde(default = "default_wave_backlog")]
    pub(super) wave_backlog: usize,
    #[serde(default = "default_wave_route_queries_per_tick")]
    pub(super) wave_route_queries_per_tick: usize,
    #[serde(default = "default_wave_candidate_checks_per_tick")]
    pub(super) wave_candidate_checks_per_tick: usize,
    #[serde(default = "default_wave_planning_slice_us")]
    pub(super) wave_planning_slice_us: u64,
    /// A bot walking to its holding spot that makes no 0.5 m progress for
    /// this long (body-blocked) is restaged without waiting for the full stall.
    #[serde(default = "default_drop_holding_progress_stall_ms")]
    pub(super) drop_holding_progress_stall_ms: u64,
    /// Weight of the remaining distance to the goal when choosing the first
    /// drop out of a spawn: 0 picks the fastest exit, 1 the shortest route.
    #[serde(default = "default_spawn_exit_goal_weight")]
    pub(super) spawn_exit_goal_weight: f64,
    pub(super) planning_slice_us: u64,
    pub(super) candidate_checks_per_tick: usize,
    pub(super) route_queries_per_tick: usize,
    fresh_route_share: usize,
    retry_ms: Vec<u64>,
    stall_ms: u64,
    reservation_spacing_m: f64,
    pub(super) arrival_m: f64,
    recovery_m: f64,
    ground_search_m: f64,
    cache_limit: usize,
    candidate_offsets_m: Vec<[f64; 2]>,
    paired_squad_lateral_m: [f64; 4],
    reinforced_squad_lateral_m: [f64; 4],
    attack_roles: Vec<DestinationRole>,
    defend_roles: Vec<DestinationRole>,
    /// Converge/guard duties around armed objectives (`bot_armed_objectives`).
    #[serde(default)]
    pub(super) armed: crate::bot_armed_objectives::ArmedPolicy,
}
impl ObjectivePolicy {
    pub fn bundled() -> Self {
        serde_json::from_str(include_str!("../data/synthetic-bot-objective-policy.json"))
            .expect("validated bundled objective policy")
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.drop_delay.valid()
            || self.drop_delay.maximum_s < self.drop_congestion_headway_s
            || !(5000..=120000).contains(&self.drop_failure_cooldown_ms)
            || !(256..=65536).contains(&self.drop_traffic_query_budget)
            || !(1. ..=12.).contains(&self.drop_congestion_headway_s)
            || !(3. ..=12.).contains(&self.drop_entry_lane_m)
            || !(0.25..=1.).contains(&self.drop_egress_grid_m)
            || !(1.5..=4.).contains(&self.drop_holding_grid_m)
            || !(16..=256).contains(&self.drop_holding_candidate_limit)
            || !(5000..=30000).contains(&self.drop_holding_stall_ms)
            || !(0.5..=5.).contains(&self.drop_entry_buffer_m)
            || !(4. ..=32.).contains(&self.drop_queue_distance_m)
            || !(0.7..=4.).contains(&self.drop_clearance_m)
            || !(1000..=30000).contains(&self.drop_preentry_stall_ms)
            || !(100..=10000).contains(&self.planning_slice_us)
            || !(0. ..=1.).contains(&self.drop_crossing_share)
            || self.drop_convoy_limit > 8
            || !(0.75..=4.).contains(&self.drop_convoy_landing_gap_m)
            || self.drop_crowd_grant_ms > 60_000
            || !(1..=64).contains(&self.drop_holding_scan)
            || !(1..=256).contains(&self.wave_backlog)
            || !(1..=16).contains(&self.wave_route_queries_per_tick)
            || !(1..=64).contains(&self.wave_candidate_checks_per_tick)
            || !(100..=20000).contains(&self.wave_planning_slice_us)
            || !(0. ..=1.).contains(&self.spawn_exit_goal_weight)
            || !(1000..=30000).contains(&self.drop_holding_progress_stall_ms)
            || !self.armed.validate()
            || !(1..=32).contains(&self.candidate_checks_per_tick)
            || !(1..=4).contains(&self.route_queries_per_tick)
            || !(1..=8).contains(&self.fresh_route_share)
            || self.retry_ms.is_empty()
            || self.retry_ms.len() > 16
            || self.retry_ms.iter().any(|v| !(50..=30000).contains(v))
            || !(1000..=30000).contains(&self.stall_ms)
            || !(1.5..=8.).contains(&self.reservation_spacing_m)
            || !(0.1..=1.).contains(&self.arrival_m)
            || !(0.5..=4.).contains(&self.recovery_m)
            || !(0.5..=16.).contains(&self.ground_search_m)
            || !(128..=32768).contains(&self.cache_limit)
            || self
                .paired_squad_lateral_m
                .iter()
                .chain(self.reinforced_squad_lateral_m.iter())
                .any(|v| !v.is_finite() || v.abs() > 48.)
            || self.candidate_offsets_m.is_empty()
            || self.candidate_offsets_m.len() > 64
            || self
                .candidate_offsets_m
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || v.abs() > 16.)
            || [&self.attack_roles, &self.defend_roles]
                .into_iter()
                .any(|roles| {
                    roles.len() != 8
                        || roles.iter().any(|r| {
                            r.name.is_empty()
                                || r.name.len() > 32
                                || !r.back_m.is_finite()
                                || !(0. ..=64.).contains(&r.back_m)
                                || !r.side_m.is_finite()
                                || r.side_m.abs() > 64.
                        })
                })
        {
            return Err("invalid_bot_objective_policy");
        }
        Ok(())
    }
}
#[derive(Default)]
struct DropCostGeometry {
    mesh: std::sync::Weak<navmesh::NavMesh>,
    at: Option<Duration>,
    revision: u64,
    entry_buffer: f64,
    signature: Option<u64>,
    exclusive: std::sync::Arc<std::collections::BTreeSet<(u32, u32)>>,
    related: std::sync::Arc<crate::bot_traffic_costs::Relations>,
    rebuild_us: u64,
    quotes: u32,
}
impl DropCostGeometry {
    /// Per-navmesh static state: refreshed only when the mesh or buffer changes.
    fn refresh_static(&mut self, mesh: &std::sync::Arc<navmesh::NavMesh>, entry_buffer: f64) {
        if self.entry_buffer == entry_buffer
            && self
                .mesh
                .upgrade()
                .is_some_and(|old| std::sync::Arc::ptr_eq(&old, mesh))
        {
            return;
        }
        self.mesh = std::sync::Arc::downgrade(mesh);
        self.entry_buffer = entry_buffer;
        self.at = None;
        self.signature = None;
        self.exclusive = std::sync::Arc::new(crate::bot_traffic_flow::exclusive_pairs(
            &mesh.artifact().drop_links,
            entry_buffer,
        ));
    }
}
#[derive(Default)]
pub(super) struct Director {
    failed_operators: BTreeMap<(u16, u16, u32), Duration>,
    cost_geometry: std::cell::RefCell<DropCostGeometry>,
    fresh_cursor: u16,
    retry_cursor: u16,
    fresh_streak: usize,
    cache_world: Option<String>,
    cache: BTreeMap<CandidateKey, Result<replication::CharacterPosition, &'static str>>,
    holding_cache: BTreeMap<(u32, [u32; 3]), Result<replication::CharacterPosition, &'static str>>,
    /// Queue staging support, sampled in a narrow vertical window around the
    /// launch floor (kept apart from retreat/egress support sampling).
    staging_cache: BTreeMap<(u32, [u32; 3]), Result<replication::CharacterPosition, &'static str>>,
    pub(super) armed: crate::bot_armed_objectives::Book,
    pub(super) demolition: crate::bot_demolition::Book,
    pub(super) squad_orders: crate::bot_squad_orders::Book,
    pub(super) breach: crate::bot_breach::Book,
    /// Each attacking squad's wave on its open point (bot_assault).
    pub(super) waves: BTreeMap<u16, crate::bot_assault::Wave>,
    /// (medic, patient) pairs whose approach route failed, until when.
    pub(super) medic_failures: BTreeMap<(u16, crate::bot_medic_approach::Patient), Duration>,
    /// Escalation's points as its rules last committed them
    /// (bot_escalation_objectives).
    pub(super) escalation: Option<crate::bot_escalation_objectives::Board>,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct CandidateKey {
    objective: u16,
    squad: u16,
    role: u8,
    candidate: usize,
    raw: [u32; 3],
}
#[derive(Default, Clone)]
pub(super) struct Task {
    pub(super) operator: bool,
    pub(super) objective: Option<u16>,
    pub(super) goal: Option<replication::CharacterPosition>,
    pub(super) role_goal: Option<replication::CharacterPosition>,
    /// Armed-objective duty that replaces the squad's normal destination.
    pub(super) armed: Option<crate::bot_armed_objectives::Assignment>,
    generation: u32,
    pub(super) recovering: bool,
    /// After a refused objective interaction, the operator waits until then
    /// before asking again.
    pub(super) interaction_retry_at: Duration,
    /// The destroyed objective of its side this engineer is sent to repair.
    pub(super) repair: Option<u16>,
    /// When this engineer's repair tool may submit again.
    pub(super) repair_next_at: Duration,
    /// The bot waits at its squad's rally place before the push (bot_assault).
    pub(super) rally: bool,
    continuing: bool,
    routed: bool,
    wide: bool,
    unavailable_reported: bool,
    progress_distance: Option<(usize, f64)>,
    progress_at: Duration,
    retry_at: Duration,
    attempts: u32,
    candidate_attempts: usize,
    /// Since when every route this task asked for was out of reach.
    unreachable_since: Option<Duration>,
    /// The ladder this segment walks to and climbs: its goal is on another
    /// navmesh island (bot_escalation_objectives::ladders).
    pub(super) ladder: Option<crate::bot_escalation_objectives::ladders::Hop>,
    /// Off the ground since then.
    airborne_since: Option<Duration>,
    /// Waits before a gate for a road job, in this turn of the gates
    /// (bot_road_breach::Reach).
    gate_turn: Option<u32>,
}
impl Task {
    /// Whether the bot, if it is off the ground, has only just left it.
    fn in_short_hop(&self, now: Duration) -> bool {
        self.airborne_since
            .is_none_or(|since| now.saturating_sub(since) <= SHORT_HOP)
    }
    pub(crate) fn is_operator_for(&self, index: u16, generation: u32) -> bool {
        self.operator && self.objective == Some(index) && self.generation == generation
    }
    #[cfg(test)]
    pub(crate) fn set_life_for_test(&mut self, generation: u32) {
        self.generation = generation;
    }

    /// Keep the tactical destination, but never reuse the pre-supply corridor.
    pub(super) fn resume_after_supply(&mut self, now: Duration) {
        self.finish_segment(now);
        self.continuing = self.role_goal.is_some();
        self.recovering = false;
        self.progress_distance = None;
        self.progress_at = now;
    }

    /// A route paused by a perception reaction is waiting, not stalled.
    pub(super) fn hold_progress(&mut self, now: Duration) {
        self.progress_at = now;
    }

    /// A continuing task whose final destination the bot already stands on,
    /// for example after a cancelled supply walk that resumed the task, is
    /// done: there is nothing to route, and a zero-length route is no route.
    /// Settle it there instead of planning. True when it settled.
    fn settle_at_role_goal(
        &mut self,
        here: replication::CharacterPosition,
        arrival_m: f64,
        now: Duration,
        stall: Duration,
    ) -> bool {
        let Some(goal) = self.role_goal else {
            return false;
        };
        if !self.continuing || self.goal.is_some() || distance(goal, here) > arrival_m {
            return false;
        }
        self.goal = Some(goal);
        self.continuing = false;
        self.recovering = false;
        self.routed = true;
        self.progress_at = now;
        self.progress_distance = None;
        self.retry_at = now + stall;
        true
    }
    fn finish_segment(&mut self, now: Duration) {
        self.goal = None;
        self.retry_at = now;
    }
    /// Off a ladder on the far island: plan the rest of the way from here.
    pub(super) fn ladder_crossed(&mut self, now: Duration) {
        self.finish_segment(now);
        self.ladder = None;
        self.progress_distance = None;
        self.progress_at = now;
    }
    /// The bot stood in place too long (`bot_progress`): plan the task again
    /// from where it stands, starting from the next destination candidate.
    pub(super) fn replan_from_here(&mut self, now: Duration) {
        self.goal = None;
        self.continuing = false;
        self.recovering = false;
        self.routed = false;
        self.retry_at = now;
        self.candidate_attempts = self.candidate_attempts.saturating_add(1);
        self.progress_distance = None;
        self.progress_at = now;
        self.ladder = None;
    }
}
pub(crate) fn eligible(state: replication::ObjectiveState) -> bool {
    use replication::ObjectiveState::*;
    !matches!(state, Inactive | Completed | Locked)
}
/// Initial authored lanes; after one prerequisite completes, reinforce the other.
/// C remains unavailable through its real five-second delayed activation.
pub(crate) fn lane_assignment(
    catalog: &objective_catalog::ObjectiveCatalog,
    world: &objective_control::ObjectiveWorld,
    squad: u16,
) -> Option<u16> {
    if let Some(progression) = &catalog.progression {
        if world
            .state(progression.delayed_objective)
            .is_some_and(eligible)
        {
            return Some(progression.delayed_objective);
        }
        let live: Vec<_> = progression
            .prerequisites
            .iter()
            .copied()
            .filter(|id| world.state(*id).is_some_and(eligible))
            .collect();
        if live.len() == 1 {
            return live.first().copied();
        }
        if live.is_empty() {
            return None;
        }
    }
    catalog
        .dynamic_assignment(squad, |id| world.state(id))
        .ok()
        .filter(|id| *id != u16::MAX)
}
/// Supported shared actions only. A/B defenders have no capture action; they
/// may only deactivate an attacker capture inside its completion window.
pub(crate) fn operator_action<'a>(
    object: &'a objective_catalog::Objective,
    state: replication::ObjectiveState,
    team: u8,
    world: &objective_control::ObjectiveWorld,
) -> Option<(
    protocol::ObjectiveInteractionKind,
    crate::objective_range::ObjectiveRange<'a>,
)> {
    use protocol::ObjectiveInteractionKind::{Activate, Deactivate};
    use replication::ObjectiveState::{
        Activated, Activating, CancelRetaken, Completed, Deactivated, Deactivating, Repaired,
        Retaken, Retaking,
    };
    // A native secure-and-hold point (Domination): the attacking side secures
    // an open or retaken point, the owning side retakes a secured one. The
    // in-progress states keep the operator holding.
    if object.native_class == Some(objective_catalog::NativeClass::SecureHold)
        && let Some(r) = &object.interaction
    {
        let kind = match (team == r.owner_team, state) {
            (false, Deactivated | Activating | Retaken | CancelRetaken) => Activate,
            (true, Activated | Deactivating) if r.can_deactivate => Deactivate,
            // A permanent completion cannot be retaken.
            (true, Completed | Retaking) if r.can_deactivate && !r.permanent_completion => {
                Deactivate
            }
            _ => return None,
        };
        return Some((kind, r.range()));
    }
    if let Some(r) = &object.demolition {
        // A repaired structure may be armed again.
        let kind = if team != r.owner_team && matches!(state, Deactivated | Activating | Repaired) {
            Activate
        } else if team == r.owner_team && r.can_defuse && matches!(state, Activated | Deactivating)
        {
            Deactivate
        } else {
            return None;
        };
        Some((kind, r.range()))
    } else {
        let r = object.interaction.as_ref()?;
        if team != r.owner_team && matches!(state, Deactivated | Activating) {
            Some((Activate, r.range()))
        } else if team == r.owner_team
            && matches!(state, Activated | Deactivating)
            && world.defender_can_deactivate(object.object_index)
        {
            Some((Deactivate, r.range()))
        } else {
            None
        }
    }
}
/// [`operator_action`], except on an Escalation point: there the rules'
/// board decides (any team other than the owner captures; the owner stops a
/// capture), and the authored owner team means nothing.
pub(crate) fn mode_operator_action<'a>(
    board: Option<&crate::bot_escalation_objectives::Board>,
    object: &'a objective_catalog::Objective,
    state: replication::ObjectiveState,
    team: u8,
    world: &objective_control::ObjectiveWorld,
) -> Option<(
    protocol::ObjectiveInteractionKind,
    crate::objective_range::ObjectiveRange<'a>,
)> {
    match board.filter(|b| b.point(object.object_index).is_some()) {
        Some(board) => Some((
            board.interaction(object.object_index, team)?,
            object.interaction.as_ref()?.range(),
        )),
        None => operator_action(object, state, team, world),
    }
}
pub(crate) fn operator_safe(bot: &crate::bot_registry::WorldBot) -> bool {
    let r = bot.target.runtime.unwrap();
    r.physics_motion.is_some_and(|m| m.grounded) && operator_free(bot)
}
/// [`operator_safe`], but it may be off the ground.
fn operator_free(bot: &crate::bot_registry::WorldBot) -> bool {
    let r = bot.target.runtime.unwrap();
    bot.health > 0
        && !bot.has_supply_action()
        && !r.navmesh_state.on_player
        && !bot.drop_committed
        && bot.drop_waiting.is_none()
        && bot.drop_queue_passage.is_none()
        && bot.drop_permit.is_none()
        && bot.drop_holding_goal.is_none()
        && !bot.drop_resume
        && !bot.drop_egress
        && !bot.drop_retreat
        && !bot.drop_reroute
        && bot.traffic_yield.is_none()
        && !bot.on_crew_duty()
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
/// A step or a ledge on the way to an Escort's obstacle takes a planter off
/// the ground for a moment. It keeps the job for this long.
const SHORT_HOP: Duration = Duration::from_secs(1);
/// How long a task's routes may all be out of reach before it walks to the
/// nearest reachable approach instead (`nearest_approach`).
const UNREACHABLE_FALLBACK_AFTER: Duration = Duration::from_secs(20);
/// The approach must bring the bot at least this much closer to its goal.
pub(crate) const APPROACH_GAIN_M: f64 = 5.;
/// Route failures that say the destination cannot be reached from here, as
/// opposed to a busy spot, a planning budget or a blast zone.
fn unreachable(reason: &str) -> bool {
    matches!(
        reason,
        "navmesh_ground_segment_incomplete"
            | "navmesh_no_survivable_drop_route"
            | "bot_navigation_unreachable"
            | "bot_navigation_query_failed"
    )
}
/// The furthest point towards `goal` that the ground from `here` reaches
/// (the end of a partial walking route), when it brings the bot at least
/// `APPROACH_GAIN_M` closer to the goal.
fn nearest_approach(mesh: &navmesh::NavMesh, here: [f64; 3], goal: [f64; 3]) -> Option<[f64; 3]> {
    let route = mesh.route(here, goal, 0.75).ok()?;
    let end = *route.waypoints.last()?;
    let flat = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
    (flat(end, goal) + APPROACH_GAIN_M <= flat(here, goal)).then_some(end)
}
fn distance(a: replication::CharacterPosition, b: replication::CharacterPosition) -> f64 {
    point(a)
        .iter()
        .zip(point(b))
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}
fn role_candidate(
    center: [f32; 3],
    anchor: replication::CharacterPosition,
    role: &DestinationRole,
    offset: [f64; 2],
) -> replication::CharacterPosition {
    let dx = f64::from(anchor.x - center[0]);
    let dz = f64::from(anchor.z - center[2]);
    let len = dx.hypot(dz);
    let (x, z) = if len > 0.01 {
        (dx / len, dz / len)
    } else {
        (1., 0.)
    };
    let back = role.back_m + offset[0];
    let side = role.side_m + offset[1];
    position([
        f64::from(center[0]) + x * back - z * side,
        f64::from(center[1]) + 0.5,
        f64::from(center[2]) + z * back + x * side,
    ])
}
fn supported(
    world: Option<&collision::CollisionWorld>,
    map: &str,
    raw: replication::CharacterPosition,
    policy: &ObjectivePolicy,
    body: bot_physics::Body,
) -> Result<replication::CharacterPosition, &'static str> {
    supported_beside(
        world,
        map,
        raw,
        policy.ground_search_m,
        policy.ground_search_m,
        body,
        |_| true,
    )
}
/// How far above a nearby body's floor a spot beside it first looks for
/// ground: about one step, so a roof, canopy or floor overhead is not taken
/// for the floor the body stands on.
const LOCAL_FLOOR_UP_M: f64 = 1.;
/// Ground for a spot a short way beside a body (a recovery step, a traffic
/// pad, a staging spot by a launch), where `raw` is half a metre above that
/// body's floor. The plain search takes the highest surface within
/// `ground_search_m` above and below, which under a roof is the roof: a
/// different, usually unreachable navmesh floor, so every such spot fails to
/// route and the body never steps aside. Search from one step above the floor
/// downwards first, and only when that finds nothing fall back to the plain
/// search.
fn supported_local(
    world: Option<&collision::CollisionWorld>,
    map: &str,
    raw: replication::CharacterPosition,
    policy: &ObjectivePolicy,
    body: bot_physics::Body,
) -> Result<replication::CharacterPosition, &'static str> {
    supported_beside(
        world,
        map,
        raw,
        LOCAL_FLOOR_UP_M.min(policy.ground_search_m),
        policy.ground_search_m,
        body,
        |_| true,
    )
    .or_else(|_| supported(world, map, raw, policy, body))
}
/// A role route's goal must project onto the navmesh within this distance.
const ROLE_GOAL_TOLERANCE_M: f64 = 0.3;
/// The vertical column searched for a navmesh floor under or over a role spot.
const ROLE_FLOOR_RADIUS_M: f64 = 3.;
const ROLE_FLOOR_HEIGHT_M: f64 = 16.;
/// Nearest floors of that column tried for physical support.
const ROLE_FLOOR_TRIES: usize = 3;
/// A role spot is an offset from the objective at the objective's own height.
/// Around a raised or layered objective (a tower, a rooftop) that height can
/// be in the air, inside a structure, or on a ledge the eroded navmesh does
/// not reach, so no route can end there. The nearest navmesh floor in the
/// spot's vertical column then stands in for it, if it is physically
/// supported as well. A spot the original search supports on the navmesh is
/// kept unchanged.
fn supported_role(
    world: Option<&collision::CollisionWorld>,
    mesh: Option<&navmesh::NavMesh>,
    map: &str,
    raw: replication::CharacterPosition,
    policy: &ObjectivePolicy,
    body: bot_physics::Body,
) -> Result<replication::CharacterPosition, &'static str> {
    let direct = supported(world, map, raw, policy, body);
    let Some(mesh) = mesh else {
        return direct;
    };
    let on_mesh = |goal: replication::CharacterPosition| {
        mesh.goal_candidates(point(goal), ROLE_GOAL_TOLERANCE_M)
            .is_ok_and(|floors| !floors.is_empty())
    };
    if direct.is_ok_and(on_mesh) {
        return direct;
    }
    let Ok(mut floors) =
        mesh.column_candidates(point(raw), ROLE_FLOOR_RADIUS_M, ROLE_FLOOR_HEIGHT_M)
    else {
        return direct;
    };
    let from = point(raw);
    let gap = |p: &[f64; 3]| (0..3).map(|i| (p[i] - from[i]).powi(2)).sum::<f64>();
    floors.sort_by(|a, b| gap(&a.1).total_cmp(&gap(&b.1)));
    floors
        .into_iter()
        .take(ROLE_FLOOR_TRIES)
        .find_map(|(_, floor)| {
            supported_interval(
                world,
                map,
                position([floor[0], floor[1] + 0.5, floor[2]]),
                1.,
                1.,
                body,
            )
            .ok()
            .filter(|goal| on_mesh(*goal))
        })
        .map_or(direct, Ok)
}
fn supported_operator(
    world: Option<&collision::CollisionWorld>,
    map: &str,
    raw: replication::CharacterPosition,
    range: crate::objective_range::ObjectiveRange<'_>,
    body: bot_physics::Body,
) -> Result<replication::CharacterPosition, &'static str> {
    // Restrict support discovery to the trigger's own vertical span so a generic
    // upward ray cannot land on a roof above the action instead of its floor.
    let (up, down) = range.support_window(point(raw));
    // A spot moved beside an obstruction must still be inside the range.
    supported_beside(world, map, raw, up, down, body, |feet| {
        range.contains_planned(point(feet))
    })
}
/// What one column offers a body: feet standing on its ground, a start that
/// would put the body inside geometry above ground at `floor` height, or a
/// refusal (no ground, no coverage, a failed or malformed query).
enum ColumnSupport {
    Standing(replication::CharacterPosition),
    Obstructed { floor: f64 },
    Refused(&'static str),
}
/// The ground in `raw`'s column, searched `up` above and `down` below it, and
/// whether `body` dropped half a metre above that ground fits there and comes
/// to rest standing on it.
fn column_support(
    terrain: &bot_physics::WorldTerrain<'_>,
    raw: [f64; 3],
    up: f64,
    down: f64,
    body: bot_physics::Body,
) -> ColumnSupport {
    use ColumnSupport::*;
    let ground = match terrain.sample_ground(raw, up, down) {
        Ok(Some(ground)) => ground,
        Ok(None) => return Refused("bot_objective_unsupported"),
        Err(e) => return Refused(e.code()),
    };
    let p = [
        ground.position[0],
        ground.position[1] + 0.5,
        ground.position[2],
    ];
    if let Err(e) = terrain.require_horizontal_coverage(p, p, body) {
        return Refused(e.code());
    }
    let start = match terrain.start_motion(p, body) {
        Ok(start) => start,
        Err(bot_physics::PhysicsError::Obstructed) => {
            return Obstructed {
                floor: ground.position[1],
            };
        }
        Err(e) => return Refused(e.code()),
    };
    match terrain.advance(start, [0.; 3], 1., body) {
        Ok(m) if m.grounded && !m.blocked => Standing(position(m.position)),
        Ok(_) => Refused("bot_objective_unsupported"),
        Err(e) => Refused(e.code()),
    }
}
/// Feet where `body` stands on the ground in `raw`'s exact column, searched
/// `up` above and `down` below it. A body that would start inside geometry
/// there is refused as `bot_physics_start_obstructed`.
pub(crate) fn supported_interval(
    world: Option<&collision::CollisionWorld>,
    map: &str,
    raw: replication::CharacterPosition,
    up: f64,
    down: f64,
    body: bot_physics::Body,
) -> Result<replication::CharacterPosition, &'static str> {
    let terrain = bot_physics::WorldTerrain::new(world, map).map_err(|e| e.code())?;
    match column_support(&terrain, point(raw), up, down, body) {
        ColumnSupport::Standing(feet) => Ok(feet),
        ColumnSupport::Obstructed { .. } => Err(bot_physics::PhysicsError::Obstructed.code()),
        ColumnSupport::Refused(reason) => Err(reason),
    }
}
/// Rings, nearest first, searched around a spot whose body would start
/// inside geometry: past a wall's skin, around a crate or console, out of a
/// trigger's own prop. Two metres clears the props objective triggers are
/// built around; eight directions per ring.
const BESIDE_RADII_M: [f64; 6] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0];
const BESIDE_DIRECTIONS: u32 = 8;
/// As `supported_interval`, but a candidate spot is a place to stand near,
/// not an exact column. Spots are generated without the body's footprint (an
/// objective trigger's centre sits in its console, a recovery ring point or
/// role offset can land in a wall), so the body would start inside geometry
/// and the spot was wasted. Such a spot moves to the nearest column beside it
/// where the body stands on the same floor (within a step and its ground
/// snap of the obstructed spot's ground, never onto the prop's top or another
/// storey) and that `accept` admits. A spot that already fits is kept as it
/// is, and every other refusal is returned unchanged.
fn supported_beside(
    world: Option<&collision::CollisionWorld>,
    map: &str,
    raw: replication::CharacterPosition,
    up: f64,
    down: f64,
    body: bot_physics::Body,
    accept: impl Fn(replication::CharacterPosition) -> bool,
) -> Result<replication::CharacterPosition, &'static str> {
    let terrain = bot_physics::WorldTerrain::new(world, map).map_err(|e| e.code())?;
    let origin = point(raw);
    let floor = match column_support(&terrain, origin, up, down, body) {
        ColumnSupport::Standing(feet) => return Ok(feet),
        ColumnSupport::Refused(reason) => return Err(reason),
        ColumnSupport::Obstructed { floor } => floor,
    };
    let reach = body.max_step + body.ground_snap;
    for radius in BESIDE_RADII_M {
        for k in 0..BESIDE_DIRECTIONS {
            let angle = std::f64::consts::TAU * f64::from(k) / f64::from(BESIDE_DIRECTIONS);
            let column = [
                origin[0] + radius * angle.cos(),
                origin[1],
                origin[2] + radius * angle.sin(),
            ];
            if let ColumnSupport::Standing(feet) = column_support(&terrain, column, up, down, body)
                && (f64::from(feet.y) - floor).abs() <= reach
                && accept(feet)
            {
                return Ok(feet);
            }
        }
    }
    Err(bot_physics::PhysicsError::Obstructed.code())
}
impl Director {
    fn candidate_support(
        &mut self,
        key: CandidateKey,
        limit: usize,
        sample: impl FnOnce() -> Result<replication::CharacterPosition, &'static str>,
    ) -> (Result<replication::CharacterPosition, &'static str>, bool) {
        if let Some(value) = self.cache.get(&key) {
            return (*value, true);
        }
        let value = sample();
        if self.cache.len() >= limit {
            self.cache.pop_first();
        }
        self.cache.insert(key, value);
        (value, false)
    }
    fn choose_ready(
        &mut self,
        fresh: &[u16],
        retry: &[u16],
        policy: &ObjectivePolicy,
    ) -> Option<u16> {
        // Only eligible work participates. A backing-off/unreachable actor is
        // not a global barrier to physical recovery or optional reconsideration.
        self.choose(fresh, if fresh.is_empty() { retry } else { &[] }, policy)
    }
    fn choose(&mut self, fresh: &[u16], retry: &[u16], policy: &ObjectivePolicy) -> Option<u16> {
        let use_fresh =
            !fresh.is_empty() && (retry.is_empty() || self.fresh_streak < policy.fresh_route_share);
        let (ids, cursor) = if use_fresh {
            self.fresh_streak += 1;
            (fresh, &mut self.fresh_cursor)
        } else {
            self.fresh_streak = 0;
            (retry, &mut self.retry_cursor)
        };
        let id = ids
            .iter()
            .copied()
            .find(|id| *id > *cursor)
            .or_else(|| ids.first().copied())?;
        *cursor = id;
        Some(id)
    }
}
fn holding_offset(index: usize, grid: f64) -> [f64; 2] {
    ring_offset(index, grid, 2)
}
fn ring_offset(mut index: usize, grid: f64, first: i32) -> [f64; 2] {
    for radius in first..=32i32 {
        let mut ring = Vec::new();
        for x in -radius..=radius {
            for z in -radius..=radius {
                if x.abs().max(z.abs()) == radius {
                    ring.push([f64::from(x) * grid, f64::from(z) * grid]);
                }
            }
        }
        if index < ring.len() {
            return ring[index];
        }
        index -= ring.len();
    }
    [48., 48.]
}
/// Whether a bot standing at `p` stands in another bot's approach lane or a
/// protected passage, as the holding checks judge it.
fn in_traffic(
    p: [f64; 3],
    lanes: &[Vec<[[f64; 3]; 2]>],
    protected: &[crate::actor_collision::Bounds],
    policy: &ObjectivePolicy,
) -> bool {
    let bounds = crate::actor_collision::Bounds::body(p, bot_physics::Body::default());
    protected.iter().any(|b| boxes_intersect(bounds, *b))
        || lanes
            .iter()
            .any(|lane| crate::bot_traffic_flow::in_lane(p, lane, policy.reservation_spacing_m))
}
fn boxes_intersect(a: crate::actor_collision::Bounds, b: crate::actor_collision::Bounds) -> bool {
    (0..3).all(|i| a.min[i] <= b.max[i] && a.max[i] >= b.min[i])
}
impl<W: Write> Engine<W> {
    /// Escalation's operators: for each capture point (A-D) at most one bot
    /// of a team the rules let act on it (capture it, or stop a capture of its
    /// team's point), nearest the trigger first and keeping the bot already
    /// working it. The points and their triggers come from the rules and the
    /// map's `escalation_config` (or an Interdiction match's posts,
    /// `bot_interdiction_objectives`); neither mode has an objective catalog.
    /// A human holding a point keeps it. An operator that finds no standing
    /// place in the trigger rests like a catalog operator does.
    fn escalation_operators(
        &mut self,
        policy: &ObjectivePolicy,
        now: Duration,
        objective_of: impl Fn(u16, &crate::bot_registry::WorldBot) -> Option<u16>,
    ) -> BTreeMap<u16, u16> {
        let mut operators = BTreeMap::new();
        let Some(board) = self.bot_registry.director.escalation.as_ref() else {
            return operators;
        };
        let mut failed = Vec::new();
        for (point, holder) in self.bot_capture_points() {
            let index = point.object_index;
            if holder.is_some_and(|h| !self.bot_registry.bots.contains_key(&h.character)) {
                continue;
            }
            let anchor = position(point.range().anchor());
            // Interdiction drafts only a bot the rules would hear now (or
            // the bot already holding the post, which stays first); Escalation
            // drafts by the board alone.
            let teams = self.interdiction_post_teams(point.token);
            let mut choices = Vec::new();
            for (&id, bot) in &self.bot_registry.bots {
                let Some(r) = bot.target.runtime else {
                    continue;
                };
                let holding = holder
                    .is_some_and(|h| h.character == id && h.generation == u64::from(r.generation));
                let team = bot.target.squad.team();
                if objective_of(id, bot) != Some(index)
                    || !operator_safe(bot)
                    || board.interaction(index, team).is_none()
                    || teams
                        .as_ref()
                        .is_some_and(|t| !holding && !t.contains(&team))
                {
                    continue;
                }
                let key = (index, id, r.generation);
                if bot.task.operator && bot.task.goal.is_none() && bot.task.candidate_attempts >= 24
                {
                    failed.push(key);
                    continue;
                }
                if self
                    .bot_registry
                    .director
                    .failed_operators
                    .contains_key(&key)
                {
                    continue;
                }
                let stable = holding
                    || (bot.task.operator
                        && bot.task.objective == Some(index)
                        && bot.task.generation == r.generation);
                let first = teams.is_some() && holding;
                choices.push((!first, !stable, distance(r.position, anchor), id));
            }
            choices.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.1.cmp(&b.1))
                    .then(a.2.total_cmp(&b.2))
                    .then(a.3.cmp(&b.3))
            });
            if let Some((_, _, _, id)) = choices.first() {
                operators.insert(index, *id);
            }
        }
        let until = now + Duration::from_millis(policy.drop_failure_cooldown_ms);
        for key in failed {
            self.bot_registry
                .director
                .failed_operators
                .insert(key, until);
        }
        operators
    }
    /// The objective a squad's bots work on now (its lane), if any.
    /// Domination squads follow the mode runtime's own current assignment,
    /// the one their human members see. While their lane's defences stand,
    /// squads break those first (bot_breach). A squad with a job on an
    /// Escort's road works that, even once its lane is exhausted.
    pub(crate) fn bot_squad_lane(&self, squad: u16) -> Option<u16> {
        // Escalation squads follow their team's goals (bot_escalation_objectives).
        if self.bot_escalation_board().is_some() {
            return self.bot_escalation_goal(squad).map(|goal| goal.objective());
        }
        let breach = &self.bot_registry.director.breach;
        match self.bot_mode_lane(squad) {
            Some(lane) => Some(breach.instead_of(squad, lane).unwrap_or(lane)),
            None => breach.jobs.work_of(squad),
        }
    }
    /// An objective's centre and the team that owns (defends) it. An
    /// Escalation point's owner changes with its captures; a neutral one has
    /// no defender (`NO_OWNER`).
    pub(crate) fn bot_objective_center(&self, objective: u16) -> Option<([f32; 3], u8)> {
        if let Some(point) = self
            .bot_escalation_board()
            .and_then(|board| board.point(objective))
        {
            return Some((
                point.center,
                point
                    .owner
                    .unwrap_or(crate::bot_escalation_objectives::NO_OWNER),
            ));
        }
        let catalog = self.objective_catalog.as_ref()?;
        let object = catalog
            .objects
            .iter()
            .find(|o| o.object_index == objective)?;
        object
            .interaction
            .as_ref()
            .map(|r| (r.position, r.owner_team))
            .or_else(|| {
                object
                    .demolition
                    .as_ref()
                    .map(|r| (r.position, r.owner_team))
            })
            .or_else(|| self.bot_arrival_center(catalog, objective))
    }
    /// An Acquisition arrival (deliver the captured vehicle) has no
    /// interaction of its own: its place is the arrival trigger the vehicle
    /// must reach, and it belongs to the side that owns the capture before it.
    fn bot_arrival_center(
        &self,
        catalog: &objective_catalog::ObjectiveCatalog,
        objective: u16,
    ) -> Option<([f32; 3], u8)> {
        let setup = &self.acquisition_gameplay.as_ref()?.setup;
        let token = catalog
            .bound_objects()
            .find(|&(_, index)| index == objective)?
            .0;
        let chain = setup
            .controller
            .chains()
            .iter()
            .find(|chain| chain.arrival_token == token)?;
        let trigger = setup.arrival_triggers.get(&token)?;
        let (capture, _) = catalog.binding(chain.capture_token)?;
        let owner = catalog
            .objects
            .iter()
            .find(|o| o.object_index == capture)?
            .interaction
            .as_ref()?
            .owner_team;
        Some((trigger.centre, owner))
    }
    pub(super) fn drop_cost_quotes(
        &self,
        id: u16,
        now: Duration,
        policy: &ObjectivePolicy,
    ) -> BTreeMap<u32, crate::bot_traffic_costs::Cost> {
        let reservations = self
            .bot_registry
            .reserved_passages(id, policy.drop_entry_buffer_m);
        let Some(mesh) = &self.navmesh_world else {
            return BTreeMap::new();
        };
        let related = {
            use std::hash::{Hash, Hasher};
            let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
            for (&actor, b) in &self.bot_registry.bots {
                if b.health > 0
                    && let Some(p) = b.drop_queue_passage
                {
                    actor.hash(&mut fingerprint);
                    p.id.hash(&mut fingerprint);
                    b.drop_queue_approach.len().hash(&mut fingerprint);
                    for coordinate in b.drop_queue_approach.iter().flatten().flatten() {
                        coordinate.to_bits().hash(&mut fingerprint);
                    }
                }
            }
            let signature = fingerprint.finish();
            let mut cache = self.bot_registry.director.cost_geometry.borrow_mut();
            cache.refresh_static(mesh, policy.drop_entry_buffer_m);
            if cache.at != Some(now) {
                cache.at = Some(now);
                cache.rebuild_us = 0;
                cache.quotes = 0;
            }
            if cache.signature != Some(signature)
                || cache.revision != self.bot_registry.delay_book.revision
            {
                let began = Instant::now();
                let geometry: Vec<_> = mesh
                    .artifact()
                    .drop_links
                    .iter()
                    .map(|link| {
                        let mut approaches: Vec<_> = self
                            .bot_registry
                            .delay_book
                            .approaches
                            .get(&link.id)
                            .cloned()
                            .into_iter()
                            .collect();
                        approaches.extend(
                            self.bot_registry
                                .bots
                                .values()
                                .filter(|b| {
                                    b.health > 0
                                        && b.drop_queue_passage.is_some_and(|p| p.id == link.id)
                                        && !b.drop_queue_approach.is_empty()
                                })
                                .map(|b| b.drop_queue_approach.clone()),
                        );
                        crate::bot_traffic_costs::Passage {
                            id: link.id,
                            approaches,
                            slots: 0,
                            owner_remaining: None,
                            estimate: self.bot_registry.delay_book.estimate(
                                link.id,
                                now,
                                policy.drop_congestion_headway_s,
                                &policy.drop_delay,
                            ),
                            cooldown_s: 0.,
                        }
                    })
                    .collect();
                let mut budget = policy.drop_traffic_query_budget;
                cache.related = std::sync::Arc::new(crate::bot_traffic_costs::relations(
                    &geometry,
                    &cache.exclusive,
                    policy.drop_crossing_share,
                    &mut budget,
                ));
                cache.signature = Some(signature);
                cache.revision = self.bot_registry.delay_book.revision;
                cache.rebuild_us += began.elapsed().as_micros() as u64;
            }
            cache.quotes += 1;
            cache.related.clone()
        };
        // Reservations, owner progress and decaying estimates stay current for
        // every actor, including routes assigned earlier in the same batch.
        let passages: Vec<_> = mesh
            .artifact()
            .drop_links
            .iter()
            .map(|link| {
                let estimate = self.bot_registry.delay_book.estimate(
                    link.id,
                    now,
                    policy.drop_congestion_headway_s,
                    &policy.drop_delay,
                );
                crate::bot_traffic_costs::Passage {
                    id: link.id,
                    approaches: Vec::new(),
                    slots: reservations.iter().filter(|(_, p)| *p == link.id).count(),
                    owner_remaining: self.bot_registry.owner_remaining(
                        link.id,
                        id,
                        now,
                        estimate.service_s,
                        policy.drop_delay.maximum_s,
                    ),
                    estimate,
                    cooldown_s: self
                        .bot_registry
                        .failed_passages
                        .get(&link.id)
                        .map_or(0., |until| until.saturating_sub(now).as_secs_f64()),
                }
            })
            .collect();
        crate::bot_traffic_costs::costs_with_relations(&passages, &related)
    }
    /// Static exclusive passage pairs for the loaded navmesh (see
    /// `bot_traffic_flow::passages_exclusive`), shared by costing and admission.
    pub(super) fn passage_exclusions(
        &self,
        policy: &ObjectivePolicy,
    ) -> std::sync::Arc<std::collections::BTreeSet<(u32, u32)>> {
        let Some(mesh) = &self.navmesh_world else {
            return Default::default();
        };
        let mut cache = self.bot_registry.director.cost_geometry.borrow_mut();
        cache.refresh_static(mesh, policy.drop_entry_buffer_m);
        cache.exclusive.clone()
    }
    fn drop_route_costs(
        &self,
        id: u16,
        now: Duration,
        policy: &ObjectivePolicy,
    ) -> (BTreeMap<u32, f64>, BTreeMap<u32, f64>) {
        let quotes = self.drop_cost_quotes(id, now, policy);
        let demand = quotes
            .iter()
            .map(|(&id, q)| (id, q.queued_service_s))
            .collect();
        let costs = quotes
            .iter()
            .map(|(&id, q)| {
                (
                    id,
                    (q.total_s * retail_movement::WALK_FORWARD_MPS).min(1024.),
                )
            })
            .collect();
        (demand, costs)
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan_drop_reconsideration(
        &mut self,
        id: u16,
        now: Duration,
        policy: &ObjectivePolicy,
        started: &Instant,
        queries: &mut usize,
        receipts: &mut Vec<Value>,
    ) -> Result<(), &'static str> {
        let b = &self.bot_registry.bots[&id];
        if !b.can_reconsider(policy.drop_entry_buffer_m, policy.arrival_m) {
            self.bot_registry.bots.get_mut(&id).unwrap().reconsider = None;
            return Ok(());
        }
        let passage = b
            .planned_drop(policy.drop_entry_buffer_m)
            .or(b.drop_queue_passage)
            .unwrap();
        let goal = b.task.role_goal.unwrap();
        let r = b.target.runtime.unwrap();
        let key = crate::bot_traffic_costs::Key {
            generation: r.generation,
            objective: b.task.objective,
            role_slot: b.role_slot,
            passage: passage.id,
        };
        let origin = r.physical_position();
        let quotes = self.drop_cost_quotes(id, now, policy);
        let costs: BTreeMap<_, _> = quotes
            .iter()
            .map(|(&id, c)| {
                (
                    id,
                    (c.total_s * retail_movement::WALK_FORWARD_MPS).min(1024.),
                )
            })
            .collect();
        if costs.get(&passage.id).copied().unwrap_or(0.)
            < policy.drop_delay.minimum_gain_s * retail_movement::WALK_FORWARD_MPS
        {
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            b.reconsider = None;
            b.reconsider_at =
                crate::bot_traffic_costs::next_reconsideration(now, id, &policy.drop_delay);
            return Ok(());
        }
        if started.elapsed().as_micros() >= u128::from(policy.planning_slice_us) {
            return Ok(());
        }
        let valid_quote = b.reconsider.as_ref().is_some_and(|q| {
            q.key == key
                && q.goal == goal
                && (0..3)
                    .map(|axis| (q.origin[axis] - origin[axis]).powi(2))
                    .sum::<f64>()
                    <= 0.25f64.powi(2)
        });
        let mut baseline = valid_quote.then(|| b.reconsider.as_ref().unwrap().baseline.clone());
        if baseline.is_none()
            && let Some(route) = b
                .target
                .registry_route()
                .filter(|route| route.waypoint_drop_ids.contains(&Some(passage.id)))
        {
            // This is already a real role route. Trim its consumed prefix rather
            // than spending another route query merely to price the current plan.
            let mut current = route.clone();
            let cursor = r.navigation_waypoint.min(route.waypoints.len());
            current.waypoints = std::iter::once(origin)
                .chain(route.waypoints[cursor..].iter().copied())
                .collect();
            current.waypoint_kinds = std::iter::once(navmesh::WaypointKind::Walk)
                .chain(route.waypoint_kinds[cursor..].iter().copied())
                .collect();
            current.waypoint_drop_ids = std::iter::once(None)
                .chain(route.waypoint_drop_ids[cursor..].iter().copied())
                .collect();
            baseline = Some(current);
        }
        // A holding route no longer contains the original role path. Quote its
        // required exit in one quota tick, then query alternatives on a later tick.
        let baseline_query = baseline.is_none();
        let sprint = self.bot_registry.config.as_ref().unwrap().slots[b.slot].sprint;
        let map = self.map_name().to_owned();
        let b = self.bot_registry.bots.get_mut(&id).unwrap();
        b.reconsider = None;
        let old_pending = b.target.pending_move.take();
        let old_runtime = b.target.runtime;
        *queries += 1;
        let result = b.target.begin_registry_move_with_drop_costs(
            self.navmesh_world.clone().unwrap(),
            &map,
            BotMove {
                mode: BotMoveMode::Navmesh,
                destination: goal,
                duration_ms: 120000,
                update_ms: 250,
                yaw: None,
                sprint,
            },
            now,
            b.health,
            self.fall_damage_rules.as_ref(),
            Some(0.3),
            &costs,
            baseline_query.then_some(passage.id),
            policy.spawn_exit_goal_weight,
        );
        b.reconsider_at =
            crate::bot_traffic_costs::next_reconsideration(now, id, &policy.drop_delay);
        if let Err(reason) = result {
            b.target.pending_move = old_pending;
            b.target.runtime = old_runtime;
            receipts.push(json!({"op":"bot_drop_reconsider","timestamp_ms":now.as_millis()as u64,"object_index":id,"drop_id":passage.id,"action":"query_failed","reason":reason}));
            return Ok(());
        }
        if baseline_query {
            let route = b.target.registry_route().unwrap().clone();
            b.target.pending_move = old_pending;
            b.target.runtime = old_runtime;
            b.reconsider = Some(crate::bot_traffic_costs::Reconsideration {
                key,
                goal,
                origin,
                baseline: route,
            });
            b.reconsider_at = now;
            receipts.push(json!({"op":"bot_drop_reconsider","timestamp_ms":now.as_millis()as u64,"object_index":id,"drop_id":passage.id,"action":"baseline_quoted"}));
            return Ok(());
        }
        let baseline = baseline.unwrap();
        let candidate = b.target.registry_route().unwrap();
        let weight = policy.spawn_exit_goal_weight;
        let old_s =
            crate::bot_traffic_costs::route_exit_seconds(&baseline, 0, origin, &costs, weight);
        let new_s =
            crate::bot_traffic_costs::route_exit_seconds(candidate, 0, origin, &costs, weight);
        let old_hp = baseline.predicted_remaining_health;
        let new_hp = candidate.predicted_remaining_health;
        let next = b
            .target
            .next_registry_drop(policy.drop_entry_buffer_m)
            .map(|p| p.id);
        let recent_until = next
            .and_then(|id| b.reconsider_history.get(&id))
            .copied()
            .filter(|until| *until > now);
        let accepted = recent_until.is_none()
            && crate::bot_traffic_costs::worthwhile(
                old_s,
                new_s,
                old_hp,
                new_hp,
                passage.id,
                next,
                &policy.drop_delay,
            );
        if accepted {
            b.reconsider_history.retain(|_, until| *until > now);
            if b.reconsider_history.len() >= policy.drop_delay.reversal_history_limit
                && let Some(oldest) = b
                    .reconsider_history
                    .iter()
                    .min_by_key(|(_, until)| **until)
                    .map(|(&id, _)| id)
            {
                b.reconsider_history.remove(&oldest);
            }
            b.reconsider_history.insert(
                passage.id,
                now + Duration::from_millis(policy.drop_delay.reversal_ms),
            );
            // Relinquish the old uncommitted ticket. The admission pass removes
            // that life from its obsolete queue before the next physical step.
            b.drop_queue_passage = None;
            b.drop_queue_since = None;
            b.drop_waiting = None;
            b.drop_holding_goal = None;
            b.drop_queue_approach.clear();
            b.drop_approach_ready = false;
            b.drop_resume = false;
            b.drop_reroute = false;
            b.drop_resume_failure_at = None;
            b.delay_episode = None;
            b.task.goal = Some(b.target.registry_move_destination().unwrap_or(goal));
            b.task.recovering = false;
            b.task.progress_at = now;
            b.task.progress_distance = b.target.registry_route_progress();
            b.task.retry_at = now + Duration::from_millis(policy.stall_ms);
            b.bind_delay_episode(now, policy.drop_entry_buffer_m);
        } else {
            b.target.pending_move = old_pending;
            b.target.runtime = old_runtime;
            if let Some(until) = recent_until {
                b.reconsider_at = b.reconsider_at.max(until);
            }
        }
        receipts.push(json!({"op":"bot_drop_reconsider","timestamp_ms":now.as_millis()as u64,"object_index":id,"generation":r.generation,"drop_id":passage.id,"candidate_drop_id":next,"action":if accepted{"switched"}else{"retained"},"old_expected_s":old_s,"candidate_expected_s":new_s,"expected_gain_s":old_s-new_s,"recent_route_blocked":recent_until.is_some(),"minimum_gain_s":policy.drop_delay.minimum_gain_s,"minimum_gain_ratio":policy.drop_delay.minimum_gain_ratio,"old_remaining_hp":old_hp,"candidate_remaining_hp":new_hp,"forecast":quotes}));
        Ok(())
    }
    /// Actual stalled contacts create bounded local access requests. Supported
    /// enroute bots use stable physical-stall priority; humans and passage
    /// ownership remain untouched.
    pub(super) fn tick_local_traffic(
        &mut self,
        now: Duration,
        policy: &ObjectivePolicy,
        actors: &crate::actor_collision::ActorGrid,
        receipts: &mut Vec<Value>,
    ) -> Result<(), &'static str> {
        for b in self.bot_registry.bots.values_mut() {
            let r = b.target.runtime.unwrap();
            if b.health == 0 {
                b.traffic_progress = None;
                b.holding_access = None;
                continue;
            }
            if b.has_supply_action() {
                continue;
            }
            if b.traffic_progress.as_ref().is_none_or(|p| {
                p.generation != r.generation
                    || p.objective != b.task.objective
                    || p.role_slot != b.role_slot
                    || distance(p.position, r.position) >= 0.5
            }) {
                b.traffic_progress = Some(crate::bot_traffic_flow::Progress {
                    generation: r.generation,
                    objective: b.task.objective,
                    role_slot: b.role_slot,
                    position: r.position,
                    at: now,
                });
            }
        }
        let expired_access: Vec<_> = self
            .bot_registry
            .bots
            .iter()
            .filter_map(|(&id, b)| {
                let a = b.holding_access.as_ref()?;
                let obsolete = self
                    .bot_registry
                    .bots
                    .get(&a.requester)
                    .is_none_or(|source| {
                        let r = source.target.runtime.unwrap();
                        source.health == 0
                            || r.generation != a.generation
                            || r.since != a.source_since
                            || !matches!(r.phase, BotPhase::Relocating)
                            || source.drop_waiting.is_none()
                            || !crate::bot_traffic_flow::in_lane(
                                r.physical_position(),
                                &a.lane,
                                policy.reservation_spacing_m,
                            )
                    });
                (obsolete || now >= a.until).then_some(id)
            })
            .collect();
        for id in expired_access {
            self.bot_registry.bots.get_mut(&id).unwrap().holding_access = None;
        }
        let releases: Vec<_> = self
            .bot_registry
            .bots
            .iter()
            .filter_map(|(&id, b)| {
                let y = b.traffic_yield.as_ref()?;
                if y.resume {
                    return None;
                }
                let clear =
                    self.bot_registry
                        .bots
                        .get(&y.requester)
                        .is_none_or(|source| {
                            let r = source.target.runtime.unwrap();
                            source.health == 0
                                || r.generation != y.generation
                                || source.task.objective != y.objective
                                || source.role_slot != y.role_slot
                                || !crate::bot_traffic_flow::in_lane(
                                    r.physical_position(),
                                    &y.lane,
                                    policy.reservation_spacing_m,
                                )
                                || (!source.task.recovering
                                    && source.task.role_goal.is_some_and(|g| {
                                        distance(g, r.position) <= policy.arrival_m
                                    }))
                        });
                (clear
                    || now.saturating_sub(y.started)
                        >= Duration::from_millis(policy.drop_holding_stall_ms))
                .then_some(id)
            })
            .collect();
        for id in releases {
            self.bot_registry
                .bots
                .get_mut(&id)
                .unwrap()
                .traffic_yield
                .as_mut()
                .unwrap()
                .resume = true;
        }
        let mut active_requesters: std::collections::BTreeSet<_> = self
            .bot_registry
            .bots
            .values()
            .filter_map(|b| b.traffic_yield.as_ref().map(|y| y.requester))
            .collect();
        let mut sources: Vec<_> = self
            .bot_registry
            .bots
            .iter()
            .filter_map(|(&id, b)| {
                let r = b.target.runtime.unwrap();
                (b.health > 0
                    && !b.has_supply_action()
                    && b.traffic_yield.is_none()
                    && (b.drop_waiting.is_none() || b.drop_holding_goal.is_some())
                    && matches!(r.phase, BotPhase::Relocating)
                    && !r.navmesh_state.on_player
                    && r.physics_motion.is_some_and(|m| m.grounded)
                    && now.saturating_sub(b.traffic_progress.as_ref().map_or(now, |p| p.at))
                        >= Duration::from_millis(policy.stall_ms))
                .then_some(id)
            })
            .collect();
        sources.sort_by_key(|id| (*id <= self.bot_registry.traffic_cursor, *id));
        let limit = policy.candidate_checks_per_tick.min(sources.len());
        for id in sources.into_iter().take(limit) {
            self.bot_registry.traffic_cursor = id;
            let source = &self.bot_registry.bots[&id];
            // The source list predates this loop's requests. A newly selected
            // yielder must not issue a reciprocal request from that snapshot.
            if source.traffic_yield.is_some() {
                continue;
            }
            let source_priority = (source.traffic_progress.as_ref().unwrap().at, id);
            let r = source.target.runtime.unwrap();
            let Some(route) = source.target.registry_route() else {
                continue;
            };
            let lane = crate::bot_traffic_flow::local_prefix(
                r.physical_position(),
                route,
                r.navigation_waypoint,
                policy.drop_entry_lane_m,
            );
            let requester_generation = r.generation;
            let requester_objective = source.task.objective;
            let requester_role = source.role_slot;
            let source_since = r.since;
            let source_queued_at = source.drop_queue_since;
            let source_in_admission = self.bot_registry.traffic_lanes(id).iter().any(|lane| {
                crate::bot_traffic_flow::in_lane(
                    r.physical_position(),
                    lane,
                    policy.reservation_spacing_m,
                )
            });
            let mut budget = policy.drop_traffic_query_budget / limit.max(1);
            let Ok(Some(blocker)) =
                crate::bot_traffic_flow::approach_blocker(actors, id, &lane, &mut budget)
            else {
                continue;
            };
            let Some(b) = self.bot_registry.bots.get_mut(&blocker) else {
                continue;
            };
            if b.has_supply_action() || b.on_crew_duty() {
                continue;
            }
            let r = b.target.runtime.unwrap();
            if source_queued_at.is_some()
                && b.idle_queued_waiter(policy.arrival_m)
                && (source_queued_at <= b.drop_queue_since || source_in_admission)
            {
                b.holding_access = Some(crate::bot_traffic_flow::HoldingAccess {
                    requester: id,
                    generation: requester_generation,
                    source_since,
                    lane,
                    until: now + Duration::from_millis(policy.drop_holding_stall_ms),
                });
                b.drop_holding_goal = None;
                b.drop_approach_ready = false;
                b.reconsider = None;
                b.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                receipts.push(json!({"op":"bot_traffic_yield","timestamp_ms":now.as_millis()as u64,"object_index":blocker,"requester":id,"action":"queued_access_restage","reason":"queued_waiter_blocks_holding_access","source_queue_since_ms":source_queued_at.map(|t|t.as_millis()as u64),"blocker_queue_since_ms":b.drop_queue_since.map(|t|t.as_millis()as u64),"clears_admission":source_in_admission}));
                continue;
            }
            if b.health == 0
                || b.traffic_yield.is_some()
                || b.drop_waiting.is_some()
                || b.drop_queue_passage.is_some()
                || b.drop_committed
                || b.drop_permit.is_some()
                || active_requesters.contains(&blocker)
                || r.navmesh_state.on_player
                || !r.physics_motion.is_some_and(|m| m.grounded)
            {
                continue;
            }
            let idle = matches!(r.phase, BotPhase::Complete)
                && !b.task.recovering
                && b.task
                    .goal
                    .is_some_and(|g| distance(g, r.position) <= policy.arrival_m);
            let stalled_enroute = b.task.role_goal.is_some()
                && b.task.goal.is_some()
                && b.traffic_progress.as_ref().is_some_and(|p| {
                    now.saturating_sub(p.at) >= Duration::from_millis(policy.stall_ms)
                        && source_priority < (p.at, blocker)
                })
                && !self
                    .navmesh_world
                    .as_ref()
                    .unwrap()
                    .artifact()
                    .drop_links
                    .iter()
                    .any(|link| {
                        boxes_intersect(
                            crate::actor_collision::Bounds::body(
                                r.physical_position(),
                                Default::default(),
                            ),
                            development_bot_movement::protected_drop_bounds(
                                link,
                                policy.drop_entry_buffer_m,
                            ),
                        )
                    });
            if !idle && !stalled_enroute {
                continue;
            }
            if !idle {
                // Freeze only the selected supported ground job. Actual Motion,
                // HP, stamina and real role remain unchanged until safe staging.
                b.target.pending_move = None;
                b.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                b.reconsider = None;
            }
            b.traffic_yield = Some(crate::bot_traffic_flow::Yield {
                requester: id,
                generation: requester_generation,
                objective: requester_objective,
                role_slot: requester_role,
                lane,
                started: now,
                goal: None,
                attempt: 0,
                retry_at: now,
                resume: false,
            });
            active_requesters.insert(id);
            receipts.push(json!({"op":"bot_traffic_yield","timestamp_ms":now.as_millis()as u64,"object_index":blocker,"requester":id,"action":"requested","reason":if idle{"idle_role_blocks_local_access"}else{"stalled_enroute_blocks_local_access"},"physical_stall_since_ms":b.traffic_progress.as_ref().map(|p|p.at.as_millis()as u64),"requester_stall_since_ms":source_priority.0.as_millis()as u64}));
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan_traffic_yield(
        &mut self,
        id: u16,
        now: Duration,
        policy: &ObjectivePolicy,
        actors: &crate::actor_collision::ActorGrid,
        started: &Instant,
        queries: &mut usize,
        receipts: &mut Vec<Value>,
    ) -> Result<(), &'static str> {
        let b = &self.bot_registry.bots[&id];
        let y = b.traffic_yield.as_ref().unwrap();
        let resume = y.resume;
        let requester = y.requester;
        let goal = if resume {
            b.task
                .role_goal
                .or(b.task.goal)
                .ok_or("traffic_yield_role_invalidated")
        } else {
            let p = b.target.runtime.unwrap().physical_position();
            // Search nearby body-clearance pockets first. Keep a bounded
            // cursor across failed episodes instead of retesting the same
            // prefix whenever the request expires.
            let index = b.traffic_yield_cursor % policy.drop_holding_candidate_limit;
            let near = policy.drop_holding_candidate_limit / 2;
            let offset = if index < near {
                ring_offset(index, crate::bot_physics::Body::default().radius, 2)
            } else {
                holding_offset(index - near, policy.drop_holding_grid_m)
            };
            let raw = position([p[0] + offset[0], p[1] + 0.5, p[2] + offset[1]]);
            let key = CandidateKey {
                objective: b.task.objective.unwrap_or(u16::MAX),
                squad: b.target.squad.squad_index(),
                role: b.role_slot,
                candidate: index,
                raw: [raw.x.to_bits(), raw.y.to_bits(), raw.z.to_bits()],
            };
            let map = self.map_name().to_owned();
            let body = self.bot_movement_body();
            self.bot_registry
                .director
                .candidate_support(key, policy.cache_limit, || {
                    supported_local(self.collision_world.as_ref(), &map, raw, policy, body)
                })
                .0
        };
        let already_home = goal.as_ref().is_ok_and(|g| {
            distance(
                *g,
                self.bot_registry.bots[&id].target.runtime.unwrap().position,
            ) <= policy.arrival_m
        });
        if resume && (goal.is_err() || already_home) {
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            b.traffic_yield = None;
            b.target.pending_move = None;
            b.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
            b.task.retry_at = now;
            receipts.push(json!({"op":"bot_traffic_yield","timestamp_ms":now.as_millis()as u64,"object_index":id,"requester":requester,"action":"released","reason":if already_home{"already_at_role"}else{"role_invalidated"}}));
            return Ok(());
        }
        let result = (|| {
            let goal = goal?;
            if !resume {
                if self.bot_registry.bots[&id]
                    .task
                    .goal
                    .is_some_and(|original| {
                        distance(original, goal)
                            < policy
                                .arrival_m
                                .max(2. * crate::bot_physics::Body::default().radius)
                    })
                {
                    return Err("traffic_yield_no_displacement");
                }
                // A pad on another navmesh floor needs a drop or is out of
                // reach, and a pad route may not take a drop: refuse it
                // before spending a route query.
                if let Some(mesh) = self.navmesh_world.as_ref()
                    && let (Ok(from), Ok(to)) = (
                        mesh.component_id(
                            self.bot_registry.bots[&id]
                                .target
                                .runtime
                                .unwrap()
                                .physical_position(),
                        ),
                        mesh.component_id(point(goal)),
                    )
                    && from != to
                {
                    return Err("traffic_yield_other_floor");
                }
                // A temporary pad must clear the requester's continuation,
                // not merely sit beyond its short protected prefix. Use the
                // physical upright boxes, without widening the collider.
                let continuation = self
                    .bot_registry
                    .bots
                    .get(&requester)
                    .and_then(|source| {
                        let r = source.target.runtime.unwrap();
                        source.target.registry_route().map(|route| {
                            crate::bot_traffic_flow::local_prefix(
                                r.physical_position(),
                                route,
                                r.navigation_waypoint,
                                3. * policy.drop_entry_lane_m,
                            )
                        })
                    })
                    .unwrap_or_else(|| {
                        self.bot_registry.bots[&id]
                            .traffic_yield
                            .as_ref()
                            .unwrap()
                            .lane
                            .clone()
                    });
                let mut pad = crate::actor_collision::ActorGrid::default();
                pad.insert_reserved(
                    id,
                    crate::actor_collision::Bounds::body(point(goal), Default::default()),
                )?;
                let mut budget = policy.drop_traffic_query_budget;
                if crate::bot_traffic_flow::approach_blocker(
                    &pad,
                    requester,
                    &continuation,
                    &mut budget,
                )?
                .is_some()
                {
                    return Err("traffic_yield_blocks_continuation");
                }
                if self
                    .bot_registry
                    .traffic_lanes_for_yield(id)
                    .iter()
                    .any(|lane| {
                        crate::bot_traffic_flow::in_lane(
                            point(goal),
                            lane,
                            policy.reservation_spacing_m,
                        )
                    })
                    || self
                        .navmesh_world
                        .as_ref()
                        .unwrap()
                        .artifact()
                        .drop_links
                        .iter()
                        .any(|link| {
                            boxes_intersect(
                                crate::actor_collision::Bounds::body(
                                    point(goal),
                                    Default::default(),
                                ),
                                development_bot_movement::protected_drop_bounds(
                                    link,
                                    policy.drop_entry_buffer_m,
                                ),
                            )
                        })
                {
                    return Err("traffic_yield_protected");
                }
                if actors.occupied(id, point(goal), actors.probe())?
                    || self.bot_registry.bots.iter().any(|(&other, b)| {
                        other != id
                            && b.health > 0
                            && b.task
                                .goal
                                .into_iter()
                                .chain(b.drop_holding_goal)
                                .chain(b.traffic_yield.as_ref().and_then(|y| y.goal))
                                .any(|g| {
                                    boxes_intersect(
                                        crate::actor_collision::Bounds::body(
                                            point(g),
                                            Default::default(),
                                        ),
                                        crate::actor_collision::Bounds::body(
                                            point(goal),
                                            Default::default(),
                                        ),
                                    )
                                })
                    })
                {
                    return Err("traffic_yield_occupied");
                }
            }
            if started.elapsed().as_micros() >= u128::from(policy.planning_slice_us) {
                return Err("bot_planning_slice_yield");
            }
            *queries += 1;
            let map = self.map_name().to_owned();
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            let old_pending = b.target.pending_move.take();
            let old_runtime = b.target.runtime;
            let result = b.target.begin_registry_move_with_drop_costs(
                self.navmesh_world.clone().unwrap(),
                &map,
                BotMove {
                    mode: BotMoveMode::Navmesh,
                    destination: goal,
                    duration_ms: 120000,
                    update_ms: 250,
                    yaw: None,
                    sprint: false,
                },
                now,
                b.health,
                self.fall_damage_rules.as_ref(),
                Some(0.3),
                &BTreeMap::new(),
                None,
                policy.spawn_exit_goal_weight,
            );
            let rejection = result.err().or_else(|| {
                if resume {
                    return None;
                }
                let Some(route) = b.target.registry_route() else {
                    return Some("traffic_yield_route_missing");
                };
                if !route.waypoint_drop_ids.iter().all(Option::is_none) {
                    return Some("traffic_yield_route_requires_drop");
                }
                let local_limit = 2. * policy.drop_entry_lane_m;
                if route.length_m > local_limit {
                    return Some("traffic_yield_route_too_long");
                }
                let lane = crate::bot_traffic_flow::local_prefix(
                    b.target.runtime.unwrap().physical_position(),
                    route,
                    0,
                    local_limit,
                );
                let mut budget = policy.drop_traffic_query_budget;
                match crate::bot_traffic_flow::approach_blocker(actors, id, &lane, &mut budget) {
                    Ok(None) => None,
                    Ok(Some(_)) => Some("traffic_yield_route_occupied"),
                    Err(e) => Some(e),
                }
            });
            if let Some(reason) = rejection {
                b.target.pending_move = old_pending;
                b.target.runtime = old_runtime;
                return Err(reason);
            }
            if resume {
                b.task.goal = Some(b.target.registry_move_destination().unwrap_or(goal));
                b.task.recovering = false;
                b.task.progress_at = now;
                b.task.progress_distance = b.target.registry_route_progress();
                b.traffic_yield = None;
            } else {
                b.traffic_yield.as_mut().unwrap().goal = Some(goal);
            }
            Ok(goal)
        })();
        if resume && result.is_err() && !matches!(result, Err("bot_planning_slice_yield")) {
            // The role remains the goal. A failed return cannot occupy the
            // shared planner indefinitely; use ordinary supported recovery.
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            b.traffic_yield = None;
            b.target.pending_move = None;
            b.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
            b.task.retry_at = now;
            b.task.progress_at = now.saturating_sub(Duration::from_millis(policy.stall_ms));
        }
        if !resume && !matches!(result, Err("bot_planning_slice_yield")) {
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            b.traffic_yield_cursor =
                (b.traffic_yield_cursor + 1) % policy.drop_holding_candidate_limit;
        }
        if !matches!(result, Err("bot_planning_slice_yield"))
            && let Some(y) = self
                .bot_registry
                .bots
                .get_mut(&id)
                .unwrap()
                .traffic_yield
                .as_mut()
        {
            y.attempt += 1;
            y.retry_at = now + Duration::from_millis(policy.retry_ms[0]);
            if y.attempt >= policy.drop_holding_candidate_limit {
                y.resume = true;
            }
        }
        receipts.push(json!({"op":"bot_traffic_yield","timestamp_ms":now.as_millis()as u64,"object_index":id,"requester":requester,"action":if resume{"resume"}else{"stage"},"result":result}));
        Ok(())
    }
    /// The spot where a queued bot stands, as its own holding spot. The queue
    /// froze it on its walking route to the launch, so the spot is on the
    /// launch's floor and behind the ledge; it is only used when the bot is
    /// settled on the navmesh. The caller applies the usual protected, lane and
    /// spacing checks.
    fn holding_in_place(
        &self,
        id: u16,
        passage: development_bot_movement::DropPassage,
        policy: &ObjectivePolicy,
    ) -> Option<replication::CharacterPosition> {
        let r = self.bot_registry.bots[&id].target.runtime?;
        let mesh = self.navmesh_world.as_ref()?;
        let here = r.physical_position();
        let component = mesh.component_id(here).ok()?;
        let launch = passage.launch;
        let forward = [
            passage.landing[0] - launch[0],
            passage.landing[2] - launch[2],
        ];
        let length = forward[0].hypot(forward[1]);
        let beyond = length > 0.01
            && ((here[0] - launch[0]) * forward[0] + (here[2] - launch[2]) * forward[1]) / length
                > 0.5 * policy.drop_holding_grid_m;
        (matches!(r.phase, BotPhase::Complete)
            && r.physics_motion.is_some_and(|m| m.grounded)
            && !r.navmesh_state.on_player
            && !r.navmesh_state.navigation_aborted
            && !beyond
            && mesh
                .component_id(launch)
                .ok()
                .is_none_or(|launch| launch == component))
        .then_some(r.position)
    }
    /// For a capsule bot frozen inside an approach lane with no holding spot on
    /// the launch ring: the nearest supported spot around it, on the launch's
    /// navmesh component and not past the ledge, that keeps the lane spacing
    /// plus its own radius from every lane and clear of protected passages
    /// and other bodies. Rings of 1 to 3 m in 0.5 m steps, 8 directions; each
    /// spot's support is cached like the ring's.
    #[allow(clippy::too_many_arguments)]
    fn holding_beside_lanes(
        &mut self,
        id: u16,
        passage: development_bot_movement::DropPassage,
        map: &str,
        policy: &ObjectivePolicy,
        actors: &crate::actor_collision::ActorGrid,
        lanes: &[Vec<[[f64; 3]; 2]>],
        protected: &[crate::actor_collision::Bounds],
    ) -> Option<replication::CharacterPosition> {
        let mesh = self.navmesh_world.clone()?;
        let here = self.bot_registry.bots[&id]
            .target
            .runtime?
            .physical_position();
        // The launch's floor, or the bot's own when the launch sits just off
        // the eroded mesh (as `holding_in_place` allows).
        let component = mesh
            .component_id(passage.launch)
            .or_else(|_| mesh.component_id(here))
            .ok()?;
        let probe = actors.probe();
        let clearance = policy.reservation_spacing_m + probe.radius;
        let forward = [
            passage.landing[0] - passage.launch[0],
            passage.landing[2] - passage.launch[2],
        ];
        let length = forward[0].hypot(forward[1]);
        for step in 2..=6 {
            let radius = f64::from(step) * 0.5;
            for k in 0..8 {
                let angle = f64::from(k) * std::f64::consts::FRAC_PI_4;
                let raw = position([
                    here[0] + radius * angle.cos(),
                    here[1] + 0.5,
                    here[2] + radius * angle.sin(),
                ]);
                let key = (
                    passage.id,
                    [raw.x.to_bits(), raw.y.to_bits(), raw.z.to_bits()],
                );
                let support = match self.bot_registry.director.holding_cache.get(&key) {
                    Some(g) => *g,
                    None => {
                        let g = supported_local(
                            self.collision_world.as_ref(),
                            map,
                            raw,
                            policy,
                            self.bot_movement_body(),
                        );
                        if self.bot_registry.director.holding_cache.len() >= policy.cache_limit {
                            self.bot_registry.director.holding_cache.pop_first();
                        }
                        self.bot_registry.director.holding_cache.insert(key, g);
                        g
                    }
                };
                let Ok(spot) = support else {
                    continue;
                };
                let p = point(spot);
                let beyond = length > 0.01
                    && ((p[0] - passage.launch[0]) * forward[0]
                        + (p[2] - passage.launch[2]) * forward[1])
                        / length
                        > 0.5 * policy.drop_holding_grid_m;
                if beyond
                    || mesh.component_id(p).ok() != Some(component)
                    || boxes_intersect(
                        crate::actor_collision::Bounds::body(p, probe),
                        passage.protected_bounds,
                    )
                    || protected.iter().any(|b| {
                        boxes_intersect(crate::actor_collision::Bounds::body(p, probe), *b)
                    })
                    || lanes
                        .iter()
                        .any(|lane| crate::bot_traffic_flow::in_lane(p, lane, clearance))
                    || !matches!(actors.occupied(id, p, probe), Ok(false))
                {
                    continue;
                }
                return Some(spot);
            }
        }
        None
    }
    /// Queue staging around a launch: walk the candidate ring from `attempt`,
    /// rejecting with cheap static checks (in front of the ledge, support
    /// outside the launch floor's vertical window, a different navmesh
    /// component, protected/lane/occupied) before a route query is spent.
    /// Returns the first acceptable spot and how many candidates were skipped.
    #[allow(clippy::too_many_arguments)]
    fn scan_holding_candidate(
        &mut self,
        id: u16,
        passage: development_bot_movement::DropPassage,
        attempt: usize,
        map: &str,
        policy: &ObjectivePolicy,
        actors: &crate::actor_collision::ActorGrid,
        lanes: &[Vec<[[f64; 3]; 2]>],
        protected: &[crate::actor_collision::Bounds],
        started: &Instant,
    ) -> (Result<replication::CharacterPosition, &'static str>, usize) {
        let body = bot_physics::Body::default();
        let launch = passage.launch;
        let forward = {
            let d = [
                passage.landing[0] - launch[0],
                passage.landing[2] - launch[2],
            ];
            let len = d[0].hypot(d[1]);
            (len > 0.01).then(|| [d[0] / len, d[1] / len])
        };
        let mesh = self.navmesh_world.clone();
        let own = self.bot_registry.bots[&id]
            .target
            .runtime
            .unwrap()
            .physical_position();
        let source = mesh
            .as_ref()
            .and_then(|m| m.component_id(own).or_else(|_| m.component_id(launch)).ok());
        let mut last = "holding_no_candidate";
        let mut fallback = None;
        for k in 0..policy.drop_holding_scan {
            if k > 0 && started.elapsed().as_micros() >= u128::from(policy.planning_slice_us) {
                if let Some((goal, k)) = fallback {
                    return (Ok(goal), k);
                }
                return (Err(last), k - 1);
            }
            let index = (attempt + k) % policy.drop_holding_candidate_limit;
            let offset = holding_offset(index, policy.drop_holding_grid_m);
            // Spots past the ledge are below it or in the air: never usable.
            if forward.is_some_and(|f| {
                offset[0] * f[0] + offset[1] * f[1] > 0.5 * policy.drop_holding_grid_m
            }) {
                last = "holding_beyond_launch";
                continue;
            }
            let raw = position([
                launch[0] + offset[0],
                launch[1] + 0.5,
                launch[2] + offset[1],
            ]);
            let key = (
                passage.id,
                [raw.x.to_bits(), raw.y.to_bits(), raw.z.to_bits()],
            );
            let support = if let Some(g) = self.bot_registry.director.staging_cache.get(&key) {
                *g
            } else {
                // The same ground search as every other spot beside a body:
                // a spawn floor below the launch is a valid staging area, and
                // a roof over the launch is not taken for its floor. Other
                // floors are excluded by the navmesh component check.
                let g = supported_local(
                    self.collision_world.as_ref(),
                    map,
                    raw,
                    policy,
                    self.bot_movement_body(),
                );
                if self.bot_registry.director.staging_cache.len() >= policy.cache_limit {
                    self.bot_registry.director.staging_cache.pop_first();
                }
                self.bot_registry.director.staging_cache.insert(key, g);
                g
            };
            let goal = match support {
                Ok(goal) => goal,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            if let (Some(m), Some(source)) = (&mesh, source)
                && m.component_id(point(goal)).ok() != Some(source)
            {
                last = "holding_component";
                continue;
            }
            let bounds = crate::actor_collision::Bounds::body(point(goal), body);
            if boxes_intersect(bounds, passage.protected_bounds) {
                last = "holding_protected";
                continue;
            }
            if protected.iter().any(|b| boxes_intersect(bounds, *b))
                || lanes.iter().any(|lane| {
                    crate::bot_traffic_flow::in_lane(
                        point(goal),
                        lane,
                        policy.reservation_spacing_m,
                    )
                })
            {
                last = "holding_approach";
                continue;
            }
            let reserved = self.bot_registry.bots.iter().any(|(&other, b)| {
                other != id
                    && b.drop_holding_goal
                        .into_iter()
                        .chain(b.task.goal)
                        .any(|g| distance(g, goal) < policy.reservation_spacing_m)
            });
            match actors.occupied(id, point(goal), actors.probe()) {
                Ok(false) if !reserved => {
                    // Prefer a spot the bot can reach without walking through
                    // another body (two waiters swapping sides in a one-body
                    // corridor deadlock). In a crowd every path may cross
                    // someone; then the first otherwise valid spot is used.
                    let mut sweep_budget = 512;
                    if matches!(
                        crate::bot_traffic_flow::approach_blocker(
                            actors,
                            id,
                            &[[own, point(goal)]],
                            &mut sweep_budget,
                        ),
                        Ok(None)
                    ) {
                        return (Ok(goal), k);
                    }
                    fallback.get_or_insert((goal, k));
                    last = "holding_path_blocked";
                }
                Ok(_) => last = "holding_occupied",
                Err(e) => last = e,
            }
        }
        if let Some((goal, k)) = fallback {
            return (Ok(goal), k);
        }
        (Err(last), policy.drop_holding_scan.saturating_sub(1))
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan_drop_holding(
        &mut self,
        id: u16,
        now: Duration,
        wall: u64,
        policy: &ObjectivePolicy,
        actors: &crate::actor_collision::ActorGrid,
        started: &Instant,
        queries: &mut usize,
        receipts: &mut Vec<Value>,
    ) -> Result<(), &'static str> {
        let b = &self.bot_registry.bots[&id];
        let Some(passage) = b.drop_queue_passage else {
            return Ok(());
        };
        let supply = b
            .supply_passage_seek()
            .filter(|seek| seek.allowed_drop_id() == Some(passage.id));
        let supply_parent = supply.map(|seek| seek.parent_id().to_owned());
        let supply_goal = supply.map(|seek| position(seek.passage_resume_goal()));
        let egress = b.drop_egress;
        let retreat = b.drop_retreat;
        let preentry_retreat = b.drop_retreat_preentry;
        let reroute = b.drop_reroute;
        let physical_exit = egress || retreat;
        if supply.is_some_and(|seek| seek.cancellation_pending()) && !physical_exit {
            return Ok(());
        }
        if supply.is_some() && reroute {
            return Ok(());
        }
        let prepare = b.drop_waiting.is_some()
            && !b.drop_approach_ready
            && b.drop_holding_goal.is_some_and(|goal| {
                distance(goal, b.target.runtime.unwrap().position) <= policy.arrival_m
            })
            && matches!(b.target.runtime.unwrap().phase, BotPhase::Complete);
        let resume = b.drop_resume || physical_exit || reroute || prepare;
        let local_rejoin = !resume
            && b.target.runtime.unwrap().navmesh_state.navigation_aborted
            && self.navmesh_world.as_ref().is_some_and(|mesh| {
                mesh.component_id(b.target.runtime.unwrap().physical_position())
                    .is_err()
            });
        let lanes = self.bot_registry.traffic_lanes(id);
        let protected = self.bot_registry.traffic_protected(id);
        if resume
            && !physical_exit
            && !prepare
            && supply_goal.is_none()
            && b.task.goal.is_none()
            && b.task.role_goal.is_none()
        {
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            b.drop_resume = false;
            b.drop_holding_goal = None;
            if reroute {
                b.drop_reroute = false;
                b.drop_queue_passage = None;
                b.drop_queue_since = None;
            }
            b.task.retry_at = now;
            return Ok(());
        }
        let attempt = b.drop_holding_attempt;
        let misses = b.drop_holding_misses;
        let role_sprint = self.bot_registry.config.as_ref().unwrap().slots[b.slot].sprint;
        let map = self.map_name().to_owned();
        let mut skipped = 0;
        let mut in_place = false;
        let goal = if prepare {
            Ok(position(passage.launch))
        } else if resume && !physical_exit {
            supply_goal
                .or(b.task.role_goal)
                .or(b.task.goal)
                .ok_or("bot_drop_resume_goal_missing")
        } else if !physical_exit && !local_rejoin {
            let (goal, scanned) = self.scan_holding_candidate(
                id, passage, attempt, &map, policy, actors, &lanes, &protected, started,
            );
            skipped = scanned;
            match goal {
                // A whole ring around the launch without a usable spot: on a
                // narrow ledge or a layered platform the ring falls off the
                // launch's floor. Wait where the queue froze this bot instead.
                Err(reason) if misses + 1 + scanned >= policy.drop_holding_candidate_limit => {
                    match self.holding_in_place(id, passage, policy) {
                        // A capsule frozen inside another bot's approach lane
                        // (or a protected passage) cannot wait there: it
                        // steps just clear of it instead, if it can.
                        Some(here)
                            if actors.probe().shape.capsule().is_some()
                                && in_traffic(point(here), &lanes, &protected, policy) =>
                        {
                            match self.holding_beside_lanes(
                                id, passage, &map, policy, actors, &lanes, &protected,
                            ) {
                                Some(spot) => Ok(spot),
                                None => {
                                    in_place = true;
                                    Ok(here)
                                }
                            }
                        }
                        Some(here) => {
                            in_place = true;
                            Ok(here)
                        }
                        None => Err(reason),
                    }
                }
                goal => goal,
            }
        } else {
            let origin = if physical_exit || local_rejoin {
                point(b.target.runtime.unwrap().position)
            } else {
                passage.launch
            };
            let grid = if egress {
                policy.drop_egress_grid_m
            } else {
                policy.drop_holding_grid_m
            };
            let offset = if local_rejoin {
                let angle = (attempt % 8) as f64 * std::f64::consts::FRAC_PI_4;
                let radius = policy.recovery_m * (1. + ((attempt / 8) % 2) as f64);
                [angle.cos() * radius, angle.sin() * radius]
            } else if retreat {
                // Cover the known useful4m ring first, with full angular resolution.
                let angles = policy.drop_holding_candidate_limit;
                let radii = [4., 2., 6., 1., 3., 5., 7., 8.];
                let i = attempt % (angles * radii.len());
                let angle = (i % angles) as f64 * std::f64::consts::TAU / angles as f64;
                let radius = radii[i / angles];
                [angle.cos() * radius, angle.sin() * radius]
            } else {
                holding_offset(attempt % policy.drop_holding_candidate_limit, grid)
            };
            let raw = position([
                origin[0] + offset[0],
                origin[1] + 0.5,
                origin[2] + offset[1],
            ]);
            let key = (
                passage.id,
                [raw.x.to_bits(), raw.y.to_bits(), raw.z.to_bits()],
            );
            if let Some(g) = self.bot_registry.director.holding_cache.get(&key) {
                *g
            } else {
                // A staging spot by the launch or a rejoin step stays on its
                // own floor; an exit or retreat from an aborted drop keeps
                // the plain search, which may climb back to the launch floor.
                let search = if physical_exit {
                    supported
                } else {
                    supported_local
                };
                let g = search(
                    self.collision_world.as_ref(),
                    &map,
                    raw,
                    policy,
                    self.bot_movement_body(),
                );
                if self.bot_registry.director.holding_cache.len() >= policy.cache_limit {
                    self.bot_registry.director.holding_cache.pop_first();
                }
                self.bot_registry.director.holding_cache.insert(key, g);
                g
            }
        };
        let mut record_failure = None;
        let result = (|| {
            let goal = goal?;
            let body = bot_physics::Body::default();
            if physical_exit
                && (distance(goal, position(passage.landing)) < policy.drop_clearance_m
                    || boxes_intersect(
                        crate::actor_collision::Bounds::body(point(goal), body),
                        passage.protected_bounds,
                    ))
            {
                return Err("egress_goal_not_clear");
            }
            if (!resume || physical_exit)
                && (protected.iter().any(|bounds| {
                    boxes_intersect(
                        crate::actor_collision::Bounds::body(point(goal), body),
                        *bounds,
                    )
                }) || lanes.iter().any(|lane| {
                    crate::bot_traffic_flow::in_lane(
                        point(goal),
                        lane,
                        policy.reservation_spacing_m,
                    )
                }))
            {
                return Err("holding_approach");
            }
            if !resume {
                if boxes_intersect(
                    crate::actor_collision::Bounds::body(point(goal), body),
                    passage.protected_bounds,
                ) {
                    return Err("holding_protected");
                }
                if lanes.iter().any(|lane| {
                    crate::bot_traffic_flow::in_lane(
                        point(goal),
                        lane,
                        policy.reservation_spacing_m,
                    )
                }) {
                    return Err("holding_approach");
                }
                if self.bot_registry.bots.iter().any(|(&other, b)| {
                    other != id
                        && b.drop_holding_goal
                            .into_iter()
                            .chain(b.task.goal)
                            .any(|g| distance(g, goal) < policy.reservation_spacing_m)
                }) || actors.occupied(id, point(goal), actors.probe())?
                {
                    return Err("holding_occupied");
                }
            }
            if in_place {
                // Already standing on the spot: no route query is needed.
                let bot = self.bot_registry.bots.get_mut(&id).unwrap();
                bot.drop_holding_goal = Some(goal);
                bot.holding_retry_at = now;
                bot.drop_approach_ready = false;
                return Ok(goal);
            }
            if started.elapsed().as_micros() >= u128::from(policy.planning_slice_us) {
                return Err("bot_planning_slice_yield");
            }
            *queries += 1;
            // Admission reserves a specific physical certificate. A staged
            // actor must resume through that passage rather than recomputing
            // the static shortest exit and silently discarding its ticket.
            let reroute_costs = if reroute {
                self.drop_route_costs(id, now, policy).1
            } else {
                BTreeMap::new()
            };
            let supply_resume = if supply_parent.is_some() && resume && !prepare && !physical_exit {
                Some(self.prepare_resupply_drop_resume(id, actors, now))
            } else {
                None
            };
            let bot = self.bot_registry.bots.get_mut(&id).unwrap();
            let original_supply = supply_parent
                .as_ref()
                .map(|_| (bot.target.pending_move.clone(), bot.target.runtime));
            // The egress proof reads the failed pending route to identify the
            // committed certificate. It mutates the target only after success.
            let old_pending = if physical_exit {
                None
            } else {
                bot.target.pending_move.take()
            };
            let old_runtime = bot.target.runtime;
            let result = if let Some(candidate) = supply_resume {
                candidate.map(|prepared| prepared.install(&mut bot.target))
            } else if retreat {
                let world = self
                    .collision_world
                    .as_ref()
                    .ok_or("bot_collision_world_unavailable")?;
                let mesh = self
                    .navmesh_world
                    .clone()
                    .ok_or("bot_navmesh_unavailable")?;
                let movement = BotMove {
                    mode: BotMoveMode::Navmesh,
                    destination: goal,
                    duration_ms: 5000,
                    update_ms: 250,
                    yaw: None,
                    sprint: false,
                };
                let rules = self
                    .fall_damage_rules
                    .as_ref()
                    .ok_or("bot_fall_rules_unavailable")?;
                let query = Some(crate::actor_collision::Query {
                    grid: actors,
                    actor: id,
                });
                if preentry_retreat {
                    bot.target.begin_registry_grounded_passage_retreat(
                        world,
                        mesh,
                        &map,
                        movement,
                        now,
                        policy.drop_entry_buffer_m,
                        bot.health,
                        rules,
                        query,
                        passage.id,
                    )
                } else {
                    bot.target.begin_registry_aborted_drop_retreat(
                        world,
                        mesh,
                        &map,
                        movement,
                        now,
                        policy.drop_entry_buffer_m,
                        bot.health,
                        rules,
                        query,
                    )
                }
            } else if egress {
                bot.target.begin_registry_aborted_drop_egress(
                    self.collision_world
                        .as_ref()
                        .ok_or("bot_collision_world_unavailable")?,
                    self.navmesh_world
                        .clone()
                        .ok_or("bot_navmesh_unavailable")?,
                    &map,
                    BotMove {
                        mode: BotMoveMode::Navmesh,
                        destination: goal,
                        duration_ms: 5000,
                        update_ms: 250,
                        yaw: None,
                        sprint: false,
                    },
                    now,
                    policy.drop_entry_buffer_m,
                    bot.health,
                    self.fall_damage_rules
                        .as_ref()
                        .ok_or("bot_fall_rules_unavailable")?,
                    Some(crate::actor_collision::Query {
                        grid: actors,
                        actor: id,
                    }),
                )
            } else if local_rejoin {
                bot.target.begin_registry_ground_recovery(
                    self.collision_world
                        .as_ref()
                        .ok_or("bot_collision_world_unavailable")?,
                    self.navmesh_world
                        .clone()
                        .ok_or("bot_navmesh_unavailable")?,
                    &map,
                    BotMove {
                        mode: BotMoveMode::Navigation,
                        destination: goal,
                        duration_ms: 5000,
                        update_ms: 250,
                        yaw: None,
                        sprint: false,
                    },
                    now,
                    2. * policy.recovery_m,
                    policy.drop_entry_buffer_m,
                    crate::actor_collision::Query {
                        grid: actors,
                        actor: id,
                    },
                    policy.drop_traffic_query_budget,
                )
            } else {
                bot.target.begin_registry_move_with_drop_costs(
                    self.navmesh_world
                        .clone()
                        .ok_or("bot_navmesh_unavailable")?,
                    &map,
                    BotMove {
                        mode: BotMoveMode::Navmesh,
                        destination: goal,
                        duration_ms: 120000,
                        update_ms: 250,
                        yaw: None,
                        sprint: resume && role_sprint,
                    },
                    now,
                    bot.health,
                    self.fall_damage_rules.as_ref(),
                    Some(0.3),
                    &reroute_costs,
                    (resume && !reroute && !prepare).then_some(passage.id),
                    policy.spawn_exit_goal_weight,
                )
            };
            let safe = result.is_ok()
                && (physical_exit
                    || local_rejoin
                    || reroute
                    || (prepare
                        && bot
                            .target
                            .registry_route()
                            .is_some_and(|r| r.waypoint_drop_ids.iter().all(Option::is_none)))
                    || (resume
                        && !physical_exit
                        && bot
                            .target
                            .next_registry_drop(policy.drop_entry_buffer_m)
                            .is_some_and(|p| p.id == passage.id))
                    || bot.target.registry_route().is_some_and(|r| {
                        r.waypoint_drop_ids.iter().all(Option::is_none)
                            && (egress
                                || r.waypoints.windows(2).all(|w| {
                                    !boxes_intersect(
                                        crate::actor_collision::Bounds::body(w[0], body).union(
                                            crate::actor_collision::Bounds::body(w[1], body),
                                        ),
                                        passage.protected_bounds,
                                    )
                                }))
                    }));
            if !safe {
                if let Some((pending, _)) = original_supply {
                    bot.target.pending_move = pending;
                } else if !physical_exit {
                    bot.target.pending_move = old_pending;
                }
                bot.target.runtime = old_runtime;
                return Err(result.err().unwrap_or("holding_route_crosses_passage"));
            }
            if prepare {
                let r = bot.target.runtime.unwrap();
                let approach = bot.target.registry_route().map(|route| {
                    let mut from = r.physical_position();
                    route
                        .waypoints
                        .iter()
                        .map(|&to| {
                            let segment = [from, to];
                            from = to;
                            segment
                        })
                        .collect()
                });
                bot.target.pending_move = old_pending;
                bot.target.runtime = old_runtime;
                bot.drop_queue_approach = approach.ok_or("bot_drop_approach_missing")?;
                bot.drop_approach_ready = true;
                bot.drop_resume_failure_at = None;
                return Ok(goal);
            }
            if let Some(parent) = supply_parent.as_deref() {
                bot.target.set_registry_supply_parent(parent);
                let candidate = (bot.target.pending_move.take(), bot.target.runtime);
                let (pending, runtime) = original_supply.unwrap();
                bot.target.pending_move = pending;
                bot.target.runtime = runtime;
                if let Err(reason) = self.record(json!({
                    "op": "bot_supply_passage_child",
                    "object_index": id, "parent": parent, "drop_id": passage.id,
                    "stage": if physical_exit { "safe_exit" } else if resume { "resume" } else { "holding" },
                }), wall) {
                    record_failure = Some(reason);
                    return Err(reason);
                }
                let bot = self.bot_registry.bots.get_mut(&id).unwrap();
                bot.target.pending_move = candidate.0;
                bot.target.runtime = candidate.1;
            }
            let bot = self.bot_registry.bots.get_mut(&id).unwrap();
            if resume {
                if !physical_exit && supply_parent.is_none() {
                    bot.task.goal = Some(bot.target.registry_move_destination().unwrap_or(goal));
                    bot.task.recovering = false;
                }
                bot.drop_holding_goal = None;
                bot.drop_resume = false;
                bot.drop_egress = false;
                bot.drop_retreat = false;
                bot.drop_resume_failure_at = None;
                if reroute {
                    bot.drop_reroute = false;
                    bot.drop_queue_passage = None;
                    bot.drop_queue_since = None;
                    bot.bind_delay_episode(now, policy.drop_entry_buffer_m);
                }
                if supply_parent.is_none() {
                    bot.task.progress_at = now;
                    bot.task.progress_distance = bot.target.registry_route_progress();
                }
            } else {
                bot.drop_holding_goal = Some(goal);
                bot.holding_retry_at = now;
                bot.drop_approach_ready = false;
            }
            Ok(goal)
        })();
        if let Some(reason) = record_failure {
            return Err(reason);
        }
        if !resume && result.is_err() && !matches!(result, Err("bot_planning_slice_yield")) {
            self.bot_registry
                .bots
                .get_mut(&id)
                .unwrap()
                .holding_retry_at = now + Duration::from_millis(policy.retry_ms[0]);
        }
        if !matches!(result, Err("bot_planning_slice_yield")) && (!resume || physical_exit) {
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            b.drop_holding_attempt += 1 + skipped;
            if !physical_exit && !local_rejoin {
                b.drop_holding_misses = if result.is_ok() {
                    0
                } else {
                    misses + 1 + skipped
                };
            }
        }
        if prepare && result.is_err() && !matches!(result, Err("bot_planning_slice_yield")) {
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            let since = *b.drop_resume_failure_at.get_or_insert(now);
            if now.saturating_sub(since) >= Duration::from_millis(policy.drop_preentry_stall_ms) {
                b.drop_holding_goal = None;
                b.drop_approach_ready = false;
                b.drop_holding_attempt += 1;
                b.drop_resume_failure_at = None;
            }
        }
        if resume
            && !physical_exit
            && !reroute
            && !prepare
            && result.is_err()
            && !matches!(result, Err("bot_planning_slice_yield"))
        {
            let b = self.bot_registry.bots.get_mut(&id).unwrap();
            let since = *b.drop_resume_failure_at.get_or_insert(now);
            let r = b.target.runtime.unwrap();
            if now.saturating_sub(since) >= Duration::from_millis(policy.drop_preentry_stall_ms)
                && !b.drop_committed
                && r.physics_motion.is_some_and(|m| m.grounded)
                && !r.navmesh_state.on_player
                && !boxes_intersect(
                    crate::actor_collision::Bounds::body(point(r.position), Default::default()),
                    passage.protected_bounds,
                )
            {
                b.drop_reroute = true;
                b.drop_resume = false;
                self.bot_registry.failed_passages.insert(
                    passage.id,
                    now + Duration::from_millis(policy.drop_failure_cooldown_ms),
                );
            }
        }
        receipts.push(json!({"op":"bot_drop_holding","timestamp_ms":now.as_millis()as u64,"object_index":id,"drop_id":passage.id,"action":if prepare{"prepare"}else if retreat{if preentry_retreat{"preentry_retreat"}else{"abort_retreat"}}else if egress{"egress"}else if reroute{"reroute"}else if resume{"resume"}else if in_place{"stage_in_place"}else{"stage"},"result":result,"selected_next_drop":self.bot_registry.bots[&id].target.next_registry_drop(policy.drop_entry_buffer_m).map(|p|p.id)}));
        Ok(())
    }
    pub(super) fn tick_bot_objectives(
        &mut self,
        now: Duration,
        wall: u64,
        actors: &crate::actor_collision::ActorGrid,
    ) -> Result<(), &'static str> {
        let Some(config) = self.bot_registry.config.as_ref().filter(|c| c.autonomous) else {
            return Ok(());
        };
        let policy = config
            .objective_policy
            .as_ref()
            .expect("population policy initialized")
            .clone();
        let started = Instant::now();
        let world = self
            .collision_world
            .as_ref()
            .map(|w| w.source_sha256().to_owned());
        if self.bot_registry.director.cache_world != world {
            self.bot_registry.director.cache.clear();
            self.bot_registry.director.holding_cache.clear();
            self.bot_registry.director.cache_world = world;
        }
        let mut receipts = Vec::new();
        // Resolve once per authored squad, rather than making each bot choose
        // lanes: its human leader's FRAGO, else its lane (bot_squad_orders).
        let assigned = self.bot_squad_objectives(now, wall)?;
        let mut duties = self.plan_armed_duties(&policy.armed, now, &mut receipts);
        // Attackers inside an armed charge's blast leave it (bot_blast).
        let zones = self.armed_blast_zones();
        self.plan_blast_evacuations(&zones, &mut duties, now, &mut receipts);
        let centers: BTreeMap<u16, [f64; 3]> = if duties.is_empty() {
            BTreeMap::new()
        } else {
            self.armed_objectives()
                .into_iter()
                .map(|a| (a.index, a.center))
                .chain(zones.values().map(|z| (z.objective, z.center)))
                .collect()
        };
        // An engineer sent to repair a destroyed objective of its side goes
        // there instead of its squad's lane.
        let repairs = self.plan_repair_duties();
        // A demolition team takes bots without another duty that do not hold
        // an action elsewhere (bot_demolition).
        let demolitions = {
            let mut busy: std::collections::BTreeSet<u16> =
                duties.keys().chain(repairs.keys()).copied().collect();
            if let Some((catalog, world)) = self
                .objective_catalog
                .as_ref()
                .zip(self.objective_world.as_ref())
            {
                busy.extend(
                    catalog
                        .objects
                        .iter()
                        .filter(|o| o.demolition.is_none())
                        .filter_map(|o| world.interaction_owner(o.object_index))
                        .map(|(id, _, _)| id),
                );
            }
            self.plan_demolition_duties(now, &busy, &mut receipts)
        };
        // An armed-objective duty replaces the squad's lane for that bot, then
        // a repair duty, then a demolition duty.
        let target_of = |id: u16, squad: u16| {
            duties.get(&id).map(|d| d.objective).or_else(|| {
                repairs
                    .get(&id)
                    .or_else(|| demolitions.get(&id))
                    .copied()
                    .map_or(assigned[&squad], Some)
            })
        };
        // Attacking squads gather before they push into an open point
        // (bot_assault). Only bots working on the squad's objective count:
        // not downed bots or gunners, nor medics on their way to a downed
        // teammate.
        let assault = self.bot_assault_policy();
        let rallying = {
            let mut members: BTreeMap<u16, Vec<[f64; 3]>> = BTreeMap::new();
            if assault.is_some() {
                for (&id, bot) in &self.bot_registry.bots {
                    let squad = bot.target.squad.squad_index();
                    if bot.health > 0
                        && bot.downed.is_none()
                        && bot.medic_approach.is_none()
                        && !bot.in_a_crew()
                        && let Some(r) = bot.target.runtime
                        && target_of(id, squad) == assigned[&squad]
                    {
                        members.entry(squad).or_default().push(point(r.position));
                    }
                }
            }
            self.plan_assault_waves(assault.as_ref(), &assigned, &members, now, &mut receipts)
        };
        // Secure-and-hold points whose attackers stand on the point's ring.
        let points: BTreeSet<u16> = match (&assault, &self.objective_catalog) {
            (Some(_), Some(catalog)) => catalog
                .objects
                .iter()
                .filter(|o| o.native_class == Some(objective_catalog::NativeClass::SecureHold))
                .map(|o| o.object_index)
                .collect(),
            _ => BTreeSet::new(),
        };
        let guard_outer = |objective: u16| match &assault {
            Some(a) if points.contains(&objective) => a.hold_radius_m[1],
            _ => policy.armed.guard_radius_m[1],
        };
        let rallies = |id: u16, squad: u16| {
            rallying.contains(&squad) && target_of(id, squad) == assigned[&squad]
        };
        let mut operators = BTreeMap::new();
        if policy.interactions_enabled
            && self.match_started
            && self.match_terminal.is_none()
            && self.bot_escalation_board().is_some()
        {
            self.bot_registry
                .director
                .failed_operators
                .retain(|_, until| *until > now);
            // The bot's objective, while it may be drafted to act on it.
            let objective_of = |id: u16, bot: &crate::bot_registry::WorldBot| {
                let squad = bot.target.squad.squad_index();
                (!rallies(id, squad) && (bot.medic_approach.is_none() || duties.contains_key(&id)))
                    .then(|| target_of(id, squad))
                    .flatten()
            };
            operators = self.escalation_operators(&policy, now, objective_of);
        } else if policy.interactions_enabled
            && self.match_started
            && self.match_terminal.is_none()
            && let Some((catalog, world)) = self
                .objective_catalog
                .as_ref()
                .zip(self.objective_world.as_ref())
        {
            self.bot_registry
                .director
                .failed_operators
                .retain(|_, until| *until > now);
            let jobs = &self.bot_registry.director.breach.jobs;
            for object in &catalog.objects {
                let index = object.object_index;
                let owner = world.interaction_owner(index);
                // An authenticated human owns their entire accepted hold.
                if owner.is_some_and(|(id, _, _)| !self.bot_registry.bots.contains_key(&id)) {
                    continue;
                }
                let state = world.state(index).unwrap();
                let disarm_open = self.disarm_open(index, now, &policy.armed);
                let mut choices = Vec::new();
                for (&id, bot) in &self.bot_registry.bots {
                    let r = bot.target.runtime.unwrap();
                    // A medic on its way to a downed teammate is not drafted
                    // for an ordinary interaction; an armed duty releases it.
                    if target_of(id, bot.target.squad.squad_index()) != Some(index)
                        || !(operator_safe(bot)
                            || (jobs.works(bot.target.squad.team(), index)
                                && bot.task.is_operator_for(index, r.generation)
                                && bot.task.in_short_hop(now)
                                && operator_free(bot)))
                        || rallies(id, bot.target.squad.squad_index())
                        || (bot.medic_approach.is_some() && !duties.contains_key(&id))
                    {
                        continue;
                    }
                    let team = bot.target.squad.team();
                    let Some(range) = mode_operator_action(
                        self.bot_registry.director.escalation.as_ref(),
                        object,
                        state,
                        team,
                        world,
                    )
                    .map(|(_, range)| range)
                    .or_else(|| {
                        (repairs.get(&id) == Some(&index))
                            .then(|| crate::bot_repair::repair_range(object, world, team))
                            .flatten()
                    }) else {
                        continue;
                    };
                    let key = (index, id, r.generation);
                    if bot.task.operator
                        && bot.task.goal.is_none()
                        && bot.task.candidate_attempts >= 24
                    {
                        self.bot_registry.director.failed_operators.insert(
                            key,
                            now + Duration::from_millis(policy.drop_failure_cooldown_ms),
                        );
                    }
                    if self
                        .bot_registry
                        .director
                        .failed_operators
                        .contains_key(&key)
                    {
                        continue;
                    }
                    let stable = owner.is_some_and(|(p, g, _)| p == id && g == r.generation)
                        || (bot.task.operator
                            && bot.task.objective == Some(index)
                            && bot.task.generation == r.generation);
                    // Outnumbered defenders clear the area before starting a
                    // disarm (only defenders have an action on an armed objective).
                    if !stable && !disarm_open {
                        continue;
                    }
                    choices.push((!stable, distance(r.position, position(range.anchor())), id));
                }
                choices.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
                if let Some((_, _, id)) = choices.first() {
                    operators.insert(index, *id);
                }
            }
        }
        // Medics walk to downed teammates ahead of ordinary objective
        // movement, but after every duty above (bot_medic_approach).
        let approaching = {
            let mut busy: std::collections::BTreeSet<u16> = duties
                .keys()
                .chain(repairs.keys())
                .chain(demolitions.keys())
                .chain(operators.values())
                .copied()
                .collect();
            if let Some((catalog, world)) = self
                .objective_catalog
                .as_ref()
                .zip(self.objective_world.as_ref())
            {
                busy.extend(
                    catalog
                        .objects
                        .iter()
                        .filter_map(|o| world.interaction_owner(o.object_index))
                        .map(|(id, _, _)| id),
                );
            }
            let timing = self.tick_timing_start();
            let approaching = self.tick_bot_medic_approaches(now, &busy, &mut receipts)?;
            self.tick_timing_end(crate::tick_timing::Phase::BotsMedics, timing);
            approaching
        };
        // Which turn of the gates this is, while a road is opened.
        let breach = &mut self.bot_registry.director.breach;
        let gate_turn = (!breach.jobs.is_idle()).then(|| {
            let mesh = self.navmesh_world.as_ref();
            breach.reach.see(mesh.and_then(|m| m.structure_gate_key()))
        });
        let mut covered = self.bot_cover.controlled_ids();
        let mut preempted: Vec<u16> = approaching.intersection(&covered).copied().collect();
        let mut mounts = Vec::new();
        for (&id, bot) in &mut self.bot_registry.bots {
            let r = bot.target.runtime.unwrap();
            if bot.health == 0 {
                bot.task = Default::default();
                continue;
            }
            // On a ladder a bot keeps its task until it steps off.
            // A bot in or on its way to a seat, or held by the dev placement
            // file, takes none.
            if bot.has_supply_action()
                || approaching.contains(&id)
                || bot.climb.is_some()
                || bot.on_crew_duty()
            {
                continue;
            }
            let settled = operator_safe(bot);
            let t = &mut bot.task;
            if t.generation != r.generation {
                *t = Task {
                    generation: r.generation,
                    ..Default::default()
                };
            }
            if r.physics_motion.is_some_and(|m| m.grounded) {
                t.airborne_since = None;
            } else {
                t.airborne_since.get_or_insert(now);
            }
            let armed = duties.get(&id).copied();
            let target = target_of(id, bot.target.squad.squad_index());
            t.repair = repairs.get(&id).copied().filter(|_| armed.is_none());
            let wide = armed.is_none()
                && target.is_some_and(|objective| {
                    assigned
                        .iter()
                        .filter(|(s, o)| {
                            **s / 16 == bot.target.squad.squad_index() / 16
                                && **o == Some(objective)
                        })
                        .count()
                        > 2
                });
            let operator = target.is_some_and(|index| operators.get(&index) == Some(&id));
            let rally = !operator && rallies(id, bot.target.squad.squad_index());
            let changed = t.objective != target
                || t.wide != wide
                || t.operator != operator
                || t.armed != armed
                || t.rally != rally;
            if changed {
                if t.operator != operator {
                    receipts.push(json!({"op":"bot_objective_operator","object_index":id,"generation":r.generation,"objective":target,"selected":operator,"timestamp_ms":now.as_millis()as u64}));
                }
                t.operator = operator;
                t.goal = None;
                t.role_goal = None;
                t.continuing = false;
                bot.delay_episode = None;
                bot.reconsider = None;
                bot.reconsider_history.clear();
                bot.reconsider_at =
                    crate::bot_traffic_costs::next_reconsideration(now, id, &policy.drop_delay);
                bot.drop_approach_ready = false;
                t.wide = wide;
                t.armed = armed;
                t.rally = rally;
                t.objective = target;
                t.routed = false;
                t.retry_at = now;
                t.candidate_attempts = 0;
                t.attempts = 0;
                t.unavailable_reported = false;
                t.unreachable_since = None;
                t.ladder = None;
                t.gate_turn = None;
                // A new duty taken by a bot already covering the objective
                // keeps its spot: it stops here instead of walking to a ring place.
                // A guard inside its objective's blast zone walks out instead.
                if let Some(duty) = armed.filter(|_| !operator && settled)
                    && let Some(center) = centers.get(&duty.objective)
                    && (f64::from(r.position.x) - center[0])
                        .hypot(f64::from(r.position.z) - center[2])
                        <= match duty.duty {
                            crate::bot_armed_objectives::Duty::Guard => guard_outer(duty.objective),
                            crate::bot_armed_objectives::Duty::Converge => {
                                duty.duty.ring(&policy.armed)[1]
                            }
                        }
                    && !zones.get(&duty.objective).is_some_and(|zone| {
                        zone.attackers == bot.target.squad.team()
                            && zone.contains([r.position.x.into(), 0., r.position.z.into()])
                    })
                {
                    t.goal = Some(r.position);
                    t.role_goal = Some(r.position);
                    t.routed = true;
                    t.retry_at = now + Duration::from_millis(policy.stall_ms);
                    bot.target.pending_move = None;
                    bot.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                    receipts.push(json!({"op":"bot_objective_task","timestamp_ms":now.as_millis()as u64,"object_index":id,"objective":duty.objective,"destination_role":duty.duty.code(),"role":if duty.duty == crate::bot_armed_objectives::Duty::Converge {"defend"} else {"attack"},"goal":r.position,"held_position":true}));
                }
            }
            // A bot fighting from cover keeps its task; a new duty, operator
            // selection or objective takes it back (its route is reset above).
            if covered.contains(&id) {
                if changed {
                    preempted.push(id);
                } else {
                    t.progress_at = now;
                    continue;
                }
            }
            if let Some(y) = bot.traffic_yield.as_mut() {
                if t.goal.is_none() && t.role_goal.is_none() {
                    y.resume = true;
                }
                t.progress_at = now;
                continue;
            }
            // It waited before a gate; a gate has changed or the job is over.
            if t.gate_turn.is_some() && t.gate_turn != gate_turn {
                t.gate_turn = None;
                t.goal = None;
                t.role_goal = None;
                t.continuing = false;
                t.routed = false;
                t.retry_at = now;
            }
            if let Some((waypoint, remaining)) = bot.target.registry_route_progress()
                && t.progress_distance.is_none_or(|(old, d)| {
                    waypoint > old || (waypoint == old && remaining + 0.5 <= d)
                })
            {
                t.progress_distance = Some((waypoint, remaining));
                t.progress_at = now;
            }
            let mut arrived = t
                .goal
                .is_some_and(|g| distance(g, r.position) <= policy.arrival_m);
            // At the ladder this segment walked to: climb it
            // (bot_escalation_objectives::ladders).
            if let Some(hop) = t.ladder
                && t.goal.is_some()
                && (arrived
                    || distance(hop.entry, r.position)
                        <= crate::bot_escalation_objectives::ladders::MOUNT_M)
                && r.physics_motion.is_some_and(|m| m.grounded)
                && !bot.drop_committed
                && bot.drop_waiting.is_none()
            {
                t.goal = None;
                t.progress_at = now;
                mounts.push((id, hop));
                continue;
            }
            if arrived && t.continuing && !bot.drop_committed && bot.drop_waiting.is_none() {
                receipts.push(json!({"op":"bot_objective_segment_complete","object_index":id,"objective":t.objective,"position":r.position,"final_goal":t.role_goal,"timestamp_ms":now.as_millis()as u64}));
                t.finish_segment(now);
                arrived = false;
            }
            if arrived && t.recovering {
                t.goal = None;
                t.recovering = false;
                t.retry_at = now;
                arrived = false;
            }
            let grounded =
                r.physics_motion.is_some_and(|m| m.grounded) && !r.navmesh_state.on_player;
            if !grounded {
                continue;
            }
            // A committed passage keeps its physical route even if objective
            // intent changes while departure is still grounded or landing uncleared.
            if bot.drop_committed && !bot.drop_egress {
                t.progress_at = now;
                continue;
            }
            if t.goal.is_none()
                && bot.drop_holding_goal.is_none()
                && bot.drop_queue_passage.is_none()
                && bot.drop_permit.is_none()
                && matches!(r.phase, BotPhase::Relocating)
            {
                bot.target.pending_move = None;
                bot.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
            }
            if target.is_none() && !t.unavailable_reported {
                t.unavailable_reported = true;
                receipts.push(json!({"op":"bot_objective_waiting","timestamp_ms":now.as_millis()as u64,"object_index":id,"assigned_objective":null,"reason":"bot_objective_unavailable","planning_query":false}));
            }
            if bot.drop_waiting.is_some() {
                t.progress_at = now;
                t.retry_at = now + Duration::from_millis(policy.stall_ms);
            }
            if arrived {
                continue;
            }
        }
        for (id, hop) in mounts {
            let mounted = self.start_bot_climb(id, hop, now);
            let bot = self.bot_registry.bots.get_mut(&id).unwrap();
            if !mounted {
                // The link is gone or the bot cannot climb now: plan again.
                bot.task.replan_from_here(now);
            }
            receipts.push(
                json!({"op":"bot_ladder_mount","timestamp_ms":now.as_millis()as u64,
                "object_index":id,"ladder":hop.link,"direction":hop.direction.code(),
                "mounted":mounted,"objective":bot.task.objective,
                "climb_ms":bot.climb.map(|c| c.duration().as_millis() as u64)}),
            );
        }
        for id in preempted {
            covered.remove(&id);
            self.preempt_cover(id, now, wall)?;
        }
        // A spawn wave puts dozens of bots on the planner at once: each needs a
        // first route and then a queue staging spot. Under that backlog the
        // shared per-tick budget is raised so the wave leaves together instead
        // of being routed a few bots per tick.
        let backlog = self
            .bot_registry
            .bots
            .values()
            .filter(|b| {
                b.health > 0
                    && !b.has_supply_action()
                    && b.target.runtime.is_some_and(|r| {
                        r.physics_motion.is_some_and(|m| m.grounded) && !r.navmesh_state.on_player
                    })
                    // A bot whose objective cannot be placed is backing off;
                    // it is not a wave waiting for its first route.
                    && ((b.task.objective.is_some()
                        && !b.task.routed
                        && !b.task.unavailable_reported)
                        || (b.drop_waiting.is_some() && b.drop_holding_goal.is_none()))
            })
            .count();
        let wave = backlog >= policy.wave_backlog;
        let policy = if wave {
            ObjectivePolicy {
                route_queries_per_tick: policy
                    .route_queries_per_tick
                    .max(policy.wave_route_queries_per_tick),
                candidate_checks_per_tick: policy
                    .candidate_checks_per_tick
                    .max(policy.wave_candidate_checks_per_tick),
                planning_slice_us: policy.planning_slice_us.max(policy.wave_planning_slice_us),
                ..policy
            }
        } else {
            policy
        };
        let mut candidates = 0;
        let mut queries = 0;
        let mut cache_hits = 0;
        let mut selected_ids = std::collections::BTreeSet::new();
        // Escalation operators stand in the trigger the map's config names.
        let escalation_config = self.escalation_config.clone();
        let interdiction_config = self.interdiction_config.clone();
        while candidates < policy.candidate_checks_per_tick
            && queries < policy.route_queries_per_tick
            && started.elapsed().as_micros() < u128::from(policy.planning_slice_us)
        {
            let mut fresh = Vec::new();
            let mut retry = Vec::new();
            for (&id, b) in &self.bot_registry.bots {
                // Cover owns its bots' movement until it hands them back, a
                // medic approach owns its medic's, a ladder its climber's and
                // a crew its gunner's (bot_crews).
                if covered.contains(&id)
                    || approaching.contains(&id)
                    || b.climb.is_some()
                    || b.on_crew_duty()
                {
                    continue;
                }
                let supply_passage = b.supply_passage_seek();
                if b.has_supply_action() && supply_passage.is_none() {
                    continue;
                }
                let r = b.target.runtime.unwrap();
                let t = &b.task;
                let active_retreat = b
                    .target
                    .registry_aborted_drop_retreat(policy.drop_entry_buffer_m)
                    .or_else(|| {
                        b.target
                            .registry_grounded_passage_retreat(policy.drop_entry_buffer_m)
                    });
                if active_retreat
                    .is_some_and(|p| p.phase == development_bot_movement::DropPhase::Retreating)
                    && matches!(r.phase, BotPhase::Relocating)
                    && !r.navmesh_state.navigation_aborted
                {
                    continue;
                }
                let traffic_job = b.traffic_yield.as_ref().is_some_and(|y| {
                    now >= y.retry_at
                        && (y.resume
                            || y.goal.is_none()
                            || r.navmesh_state.navigation_aborted
                            || (matches!(r.phase, BotPhase::Relocating)
                                && now.saturating_sub(r.since)
                                    > Duration::from_millis(policy.drop_holding_stall_ms)))
                });
                if traffic_job
                    && supply_passage.is_none()
                    && !selected_ids.contains(&id)
                    && b.health > 0
                    && r.physics_motion.is_some_and(|m| m.grounded)
                    && !r.navmesh_state.on_player
                {
                    retry.push(id);
                    continue;
                }
                if b.traffic_yield.is_some() {
                    continue;
                }
                let holding_job = (b.drop_waiting.is_some()
                    && (b.drop_holding_goal.is_none()
                        || (!b.drop_approach_ready
                            && matches!(r.phase, BotPhase::Complete)
                            && b.drop_holding_goal
                                .is_some_and(|g| distance(g, r.position) <= policy.arrival_m))
                        || r.navmesh_state.navigation_aborted
                        || (b
                            .drop_holding_goal
                            .is_some_and(|g| distance(g, r.position) > policy.arrival_m)
                            && (!matches!(r.phase, BotPhase::Relocating)
                                || now.saturating_sub(r.since)
                                    > Duration::from_millis(policy.drop_holding_stall_ms)
                                || b.holding_progress.is_some_and(|(_, _, since)| {
                                    now.saturating_sub(since)
                                        >= Duration::from_millis(
                                            policy.drop_holding_progress_stall_ms,
                                        )
                                }))))
                    || b.drop_resume
                    || b.drop_egress
                    || b.drop_retreat
                    || b.drop_reroute)
                    && supply_passage.is_none_or(|seek| {
                        if seek.cancellation_pending() {
                            b.drop_egress || b.drop_retreat
                        } else {
                            !b.drop_reroute
                        }
                    });
                if holding_job
                    && (now >= b.holding_retry_at
                        || b.drop_resume
                        || b.drop_egress
                        || b.drop_retreat
                        || b.drop_reroute)
                    && !selected_ids.contains(&id)
                    && b.health > 0
                    && r.physics_motion.is_some_and(|m| m.grounded)
                    && !r.navmesh_state.on_player
                {
                    retry.push(id);
                    continue;
                }
                if supply_passage.is_some() {
                    continue;
                }
                if !selected_ids.contains(&id)
                    && now >= b.reconsider_at
                    && b.can_reconsider(policy.drop_entry_buffer_m, policy.arrival_m)
                {
                    retry.push(id);
                    continue;
                }
                if selected_ids.contains(&id)
                    || b.drop_waiting.is_some()
                    || b.drop_committed
                    || b.health == 0
                    || t.objective.is_none()
                    || now < t.retry_at
                    || !r.physics_motion.is_some_and(|m| m.grounded)
                    || r.navmesh_state.on_player
                {
                    continue;
                }
                if t.goal
                    .is_some_and(|g| distance(g, r.position) <= policy.arrival_m)
                {
                    continue;
                }
                if t.goal.is_some()
                    && now.saturating_sub(t.progress_at) < Duration::from_millis(policy.stall_ms)
                    && matches!(r.phase, BotPhase::Relocating)
                {
                    continue;
                }
                if t.routed {
                    retry.push(id);
                } else {
                    fresh.push(id);
                }
            }
            let Some(id) = self
                .bot_registry
                .director
                .choose_ready(&fresh, &retry, &policy)
            else {
                break;
            };
            selected_ids.insert(id);
            candidates += 1;
            if self.bot_registry.bots[&id].traffic_yield.is_some() {
                self.plan_traffic_yield(
                    id,
                    now,
                    &policy,
                    actors,
                    &started,
                    &mut queries,
                    &mut receipts,
                )?;
                continue;
            }
            if now >= self.bot_registry.bots[&id].reconsider_at
                && self.bot_registry.bots[&id]
                    .can_reconsider(policy.drop_entry_buffer_m, policy.arrival_m)
            {
                self.plan_drop_reconsideration(
                    id,
                    now,
                    &policy,
                    &started,
                    &mut queries,
                    &mut receipts,
                )?;
                continue;
            }
            if self.bot_registry.bots[&id].drop_waiting.is_some()
                || self.bot_registry.bots[&id].drop_resume
                || self.bot_registry.bots[&id].drop_egress
                || self.bot_registry.bots[&id].drop_retreat
                || self.bot_registry.bots[&id].drop_reroute
            {
                self.plan_drop_holding(
                    id,
                    now,
                    wall,
                    &policy,
                    actors,
                    &started,
                    &mut queries,
                    &mut receipts,
                )?;
                continue;
            }
            {
                let bot = self.bot_registry.bots.get_mut(&id).unwrap();
                let here = bot.target.runtime.unwrap().position;
                let stall = Duration::from_millis(policy.stall_ms);
                if bot
                    .task
                    .settle_at_role_goal(here, policy.arrival_m, now, stall)
                {
                    bot.target.pending_move = None;
                    bot.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                    receipts.push(json!({"op":"bot_objective_settled","timestamp_ms":now.as_millis() as u64,"object_index":id,"objective":bot.task.objective,"goal":here}));
                    continue;
                }
            }
            let bot = &self.bot_registry.bots[&id];
            let objective = bot.task.objective.unwrap();
            let squad = bot.target.squad.squad_index();
            let Some((center, owner)) = self.bot_objective_center(objective) else {
                // Nothing to place a destination around. Back off like any
                // other unplannable candidate and say so once, so these bots
                // cannot hold every candidate check of every tick and starve
                // the rest of the population.
                let t = &mut self.bot_registry.bots.get_mut(&id).unwrap().task;
                t.retry_at = now + Duration::from_millis(policy.stall_ms);
                if !t.unavailable_reported {
                    t.unavailable_reported = true;
                    receipts.push(json!({"op":"bot_objective_waiting","timestamp_ms":now.as_millis()as u64,"object_index":id,"squad_index":squad,"assigned_objective":objective,"reason":"bot_objective_unplaceable","planning_query":false}));
                }
                continue;
            };
            let defending = bot.target.squad.team() == owner;
            let operator = bot.task.operator;
            // An engineer sent to repair operates the objective through its
            // repair range rather than an interaction.
            let escalation_point = escalation_config
                .as_deref()
                .filter(|_| self.bot_registry.director.escalation.is_some())
                .and_then(|config| config.capture_at(objective))
                .or_else(|| {
                    interdiction_config
                        .as_deref()
                        .filter(|_| self.bot_registry.director.escalation.is_some())
                        .and_then(|config| config.capture_at(objective))
                });
            let operator_rule = operator
                .then(|| {
                    // An Escalation point's (or Interdiction post's)
                    // trigger, while the rules let the bot's team act on it
                    // (escalation_operators).
                    if let Some(point) = escalation_point {
                        return self
                            .bot_registry
                            .director
                            .escalation
                            .as_ref()?
                            .interaction(objective, bot.target.squad.team())
                            .map(|_| point.range());
                    }
                    let object = self
                        .objective_catalog
                        .as_ref()
                        .unwrap()
                        .objects
                        .iter()
                        .find(|o| o.object_index == objective)
                        .unwrap();
                    let world = self.objective_world.as_ref().unwrap();
                    let team = bot.target.squad.team();
                    mode_operator_action(
                        self.bot_registry.director.escalation.as_ref(),
                        object,
                        world.state(objective).unwrap(),
                        team,
                        world,
                    )
                    .map(|(_, range)| range)
                    .or_else(|| {
                        (bot.task.repair == Some(objective))
                            .then(|| crate::bot_repair::repair_range(object, world, team))
                            .flatten()
                    })
                })
                .flatten();
            let operator_role = DestinationRole {
                name: "operator".into(),
                back_m: 0.,
                side_m: 0.,
            };
            let armed = bot.task.armed.filter(|_| !operator);
            let armed_role = armed.map(|a| DestinationRole {
                name: a.duty.code().into(),
                back_m: 0.,
                side_m: 0.,
            });
            // Attackers of a secure-and-hold point stand on its ring, or wait
            // at their squad's rally place (bot_assault).
            let assault_role = assault
                .as_ref()
                .filter(|_| !operator && armed.is_none() && !defending)
                .filter(|_| points.contains(&objective))
                .map(|a| {
                    let rally = bot.task.rally;
                    let role = DestinationRole {
                        name: if rally { "rally" } else { "point_ring" }.into(),
                        back_m: 0.,
                        side_m: 0.,
                    };
                    (a, rally, role)
                });
            let role = if operator {
                &operator_role
            } else if let Some(role) = &armed_role {
                role
            } else if let Some((_, _, role)) = &assault_role {
                role
            } else if defending {
                &policy.defend_roles[usize::from(bot.role_slot)]
            } else {
                &policy.attack_roles[usize::from(bot.role_slot)]
            };
            let anchor = self
                .spawn_catalog
                .as_ref()
                .and_then(|c| c.default_for_squad(squad).and_then(|s| c.point(s)))
                .map_or(bot.target.position, |s| s.position);
            let attempt = bot.task.attempts;
            // A bot resting just off the navmesh cannot start any route, so
            // every attempt walks it back onto the mesh first.
            let offmesh = self
                .navmesh_world
                .as_ref()
                .is_some_and(|mesh| bot.target.supported_offmesh_stop(mesh));
            let recovering = offmesh || (bot.task.goal.is_some() && attempt % 2 == 1);
            let candidate_attempt = bot.task.candidate_attempts;
            let index = candidate_attempt % policy.candidate_offsets_m.len();
            let sector = if bot.task.wide {
                policy.reinforced_squad_lateral_m[usize::from(squad % 4)]
            } else {
                policy.paired_squad_lateral_m[usize::from(squad % 4)]
            };
            let mut offset = policy.candidate_offsets_m[index];
            offset[1] += sector;
            let mut raw = if let Some(range) = operator_rule {
                // Grounding and the range itself are checked again before the route is accepted.
                position(range.approach(candidate_attempt))
            } else if let Some(duty) = armed {
                position(crate::bot_armed_objectives::duty_point(
                    center.map(f64::from),
                    objective,
                    duty,
                    &Self::armed_policy_outside_blast(
                        &zones,
                        objective,
                        &self.assault_armed_policy(objective, &policy.armed, assault.as_ref()),
                    ),
                    candidate_attempt,
                ))
            } else if let Some((a, rally, _)) = &assault_role {
                let slot = usize::from(bot.role_slot) + 8 * usize::from(squad % 4);
                let center = center.map(f64::from);
                position(if *rally {
                    let home = [anchor.x.into(), anchor.y.into(), anchor.z.into()];
                    crate::bot_assault::ring_point(
                        crate::bot_assault::rally_point(center, home, a.rally_back_m),
                        [1.5, a.rally_radius_m / 2.],
                        slot,
                        candidate_attempt,
                    )
                } else {
                    crate::bot_assault::ring_point(center, a.hold_radius_m, slot, candidate_attempt)
                })
            } else {
                role_candidate(center, anchor, role, offset)
            };
            if bot.task.continuing
                && bot.task.goal.is_none()
                && let Some(final_goal) = bot.task.role_goal
            {
                raw = final_goal;
            }
            if recovering {
                let p = bot.target.runtime.unwrap().position;
                let a = f64::from((u32::from(id) + attempt / 2) % 8) * std::f64::consts::FRAC_PI_4;
                let radius = policy.recovery_m
                    * if offmesh {
                        1. + f64::from((attempt / 16) % 2)
                    } else {
                        1.
                    };
                raw = replication::CharacterPosition {
                    x: p.x + (a.cos() * radius) as f32,
                    y: p.y + 0.5,
                    z: p.z + (a.sin() * radius) as f32,
                };
                // Off the mesh, every other attempt aims at the closest mesh
                // point on this floor; the ring covers the rest.
                if offmesh
                    && attempt.is_multiple_of(2)
                    && let Some(nearest) = self.navmesh_world.as_ref().and_then(|mesh| {
                        nearest_floor_mesh_point(
                            mesh,
                            bot.target.runtime.unwrap().physical_position(),
                            2. * policy.recovery_m,
                        )
                    })
                {
                    raw = position([nearest[0], nearest[1] + 0.5, nearest[2]]);
                }
            }
            let key = CandidateKey {
                objective,
                squad,
                role: bot.role_slot,
                candidate: index,
                raw: [raw.x.to_bits(), raw.y.to_bits(), raw.z.to_bits()],
            };
            let map = self.map_name().to_string();
            // Support is static for this exact full-coordinate key, including
            // recovery candidates. Retain it before the soft-slice guard so
            // one expensive preflight cannot restart forever on every tick.
            let body = self.bot_movement_body();
            let (static_goal, cached) =
                self.bot_registry
                    .director
                    .candidate_support(key, policy.cache_limit, || {
                        if !recovering && let Some(range) = operator_rule {
                            supported_operator(
                                self.collision_world.as_ref(),
                                &map,
                                raw,
                                range,
                                body,
                            )
                        } else if recovering {
                            supported_local(self.collision_world.as_ref(), &map, raw, &policy, body)
                        } else {
                            supported_role(
                                self.collision_world.as_ref(),
                                self.navmesh_world.as_deref(),
                                &map,
                                raw,
                                &policy,
                                body,
                            )
                        }
                    });
            cache_hits += usize::from(cached);
            let reservations: Vec<_> = self
                .bot_registry
                .bots
                .iter()
                .filter(|(other, b)| **other != id && b.health > 0)
                .flat_map(|(_, b)| {
                    b.task
                        .goal
                        .into_iter()
                        .chain(b.drop_holding_goal)
                        .chain(b.traffic_yield.as_ref().and_then(|y| y.goal))
                })
                .collect();
            let (demand, drop_costs) = self.drop_route_costs(id, now, &policy);
            let t = &mut self.bot_registry.bots.get_mut(&id).unwrap().task;
            t.attempts = t.attempts.saturating_add(1);
            if !recovering {
                t.candidate_attempts = t.candidate_attempts.saturating_add(1);
            }
            t.retry_at = now
                + Duration::from_millis(
                    policy.retry_ms[(t.attempts as usize / policy.candidate_offsets_m.len())
                        .min(policy.retry_ms.len() - 1)],
                );
            let mut query_us = 0;
            let mut fallback = None;
            let mut ladder_hop = None;
            let ladders = self.bot_ladder_links().to_vec();
            // Whether the bot only supports the one that opens a road.
            let supporter = !operator
                && !recovering
                && self.bot_registry.director.breach.jobs.work_of(squad) == Some(objective);
            let mut gate_wait = None;
            let mut look_again = false;
            let result = (|| {
                let mut goal = static_goal?;
                if !recovering
                    && let Some(range) = operator_rule
                    && !range.contains_planned(point(goal))
                {
                    return Err("bot_operator_approach_out_of_range");
                }
                if self.navmesh_world.as_ref().is_some_and(|mesh| {
                    mesh.artifact().drop_links.iter().any(|link| {
                        let body = bot_physics::Body::default();
                        let mut protected = crate::actor_collision::Bounds::body(link.launch, body);
                        for sample in &link.trajectory {
                            protected = protected
                                .union(crate::actor_collision::Bounds::body(sample.position, body));
                        }
                        protected = protected.union(crate::actor_collision::Bounds {
                            min: [
                                link.launch[0] - policy.drop_entry_buffer_m,
                                link.launch[1],
                                link.launch[2] - policy.drop_entry_buffer_m,
                            ],
                            max: [
                                link.launch[0] + policy.drop_entry_buffer_m,
                                link.launch[1] + body.height,
                                link.launch[2] + policy.drop_entry_buffer_m,
                            ],
                        });
                        let target = crate::actor_collision::Bounds::body(point(goal), body);
                        (0..3).all(|axis| {
                            target.min[axis] <= protected.max[axis]
                                && target.max[axis] >= protected.min[axis]
                        })
                    })
                }) {
                    return Err("bot_objective_drop_passage_reserved");
                }
                if reservations
                    .iter()
                    .any(|p| distance(*p, goal) < policy.reservation_spacing_m)
                    || actors.occupied(id, point(goal), actors.probe())?
                {
                    return Err("bot_objective_occupied");
                }
                // Preflight work and a full route query consume separate bounded quotas.
                if started.elapsed().as_micros() >= u128::from(policy.planning_slice_us) {
                    return Err("bot_planning_slice_yield");
                }
                queries += 1;
                let query_started = Instant::now();
                let bot = self.bot_registry.bots.get_mut(&id).unwrap();
                let mesh = self
                    .navmesh_world
                    .clone()
                    .ok_or("bot_navmesh_unavailable")?;
                let local_rejoin = recovering && offmesh;
                let movement = BotMove {
                    mode: if local_rejoin {
                        BotMoveMode::Navigation
                    } else {
                        BotMoveMode::Navmesh
                    },
                    destination: goal,
                    duration_ms: if local_rejoin { 5000 } else { 120000 },
                    update_ms: 250,
                    yaw: None,
                    sprint: !local_rejoin
                        && self.bot_registry.config.as_ref().unwrap().slots[bot.slot].sprint,
                };
                let result = if local_rejoin {
                    bot.target.begin_registry_ground_recovery(
                        self.collision_world
                            .as_ref()
                            .ok_or("bot_collision_world_unavailable")?,
                        mesh,
                        &map,
                        movement,
                        now,
                        2. * policy.recovery_m,
                        policy.drop_entry_buffer_m,
                        crate::actor_collision::Query {
                            grid: actors,
                            actor: id,
                        },
                        policy.drop_traffic_query_budget,
                    )
                } else {
                    let route = |target: &mut crate::development_target::Target, destination| {
                        target.begin_registry_move_with_drop_costs(
                            mesh.clone(),
                            &map,
                            BotMove {
                                destination,
                                ..movement.clone()
                            },
                            now,
                            bot.health,
                            self.fall_damage_rules.as_ref(),
                            Some(ROLE_GOAL_TOLERANCE_M),
                            &drop_costs,
                            None,
                            policy.spawn_exit_goal_weight,
                        )
                    };
                    let here = bot.target.runtime.unwrap().physical_position();
                    let trip =
                        supporter.then(|| crate::bot_road_breach::Trip::new(here, point(goal)));
                    let reach = &mut self.bot_registry.director.breach.reach;
                    let shut = trip.and_then(|trip| reach.get(trip));
                    let first = if shut.is_some() {
                        Err("navmesh_ground_segment_incomplete")
                    } else {
                        route(&mut bot.target, goal)
                    };
                    let direct = match first {
                        result if shut.is_some() => result,
                        // On another navmesh island: walk to the first ladder
                        // towards it (bot_escalation_objectives::ladders).
                        Err(reason) if unreachable(reason) && !ladders.is_empty() => {
                            let here = bot.target.runtime.unwrap().physical_position();
                            match crate::bot_escalation_objectives::ladders::plan(
                                &mesh,
                                &ladders,
                                here,
                                point(goal),
                            ) {
                                Some(hop) => route(&mut bot.target, hop.entry)
                                    .map(|()| ladder_hop = Some(hop))
                                    .map_err(|_| reason),
                                None => Err(reason),
                            }
                        }
                        result => result,
                    };
                    match direct {
                        // A gate of the road is in the way: wait before it.
                        // Where the ground ends takes a second search, so that
                        // one waits for the next tick.
                        Err(reason) if unreachable(reason) && trip.is_some() && shut.is_none() => {
                            if let Some(trip) = trip {
                                reach.keep(trip, None);
                            }
                            look_again = true;
                            Err(reason)
                        }
                        Err(reason) if unreachable(reason) && trip.is_some() => {
                            let known = shut.flatten();
                            let searched = known.is_none();
                            let way = known.unwrap_or_else(|| {
                                let spacing = policy.reservation_spacing_m;
                                crate::bot_road_breach::Way::towards(
                                    &mesh,
                                    here,
                                    point(goal),
                                    spacing,
                                )
                            });
                            if let Some(trip) = trip.filter(|_| searched) {
                                reach.keep(trip, Some(way.clone()));
                            }
                            let team = bot.target.squad.team();
                            let safe = |at: [f64; 3]| {
                                !zones
                                    .values()
                                    .any(|z| z.attackers == team && z.contains(at))
                            };
                            let spot = way.spot(here, point(goal), |at| {
                                safe(at)
                                    && !reservations.iter().any(|p| {
                                        distance(*p, position(at)) < policy.reservation_spacing_m
                                    })
                                    && actors.occupied(id, at, actors.probe()) == Ok(false)
                            });
                            let walked = spot.map(|at| (at, route(&mut bot.target, position(at))));
                            match walked {
                                Some((at, Ok(()))) => {
                                    gate_wait = Some((goal, searched));
                                    goal = position(at);
                                    Ok(())
                                }
                                Some((_, Err(other))) if !unreachable(other) => Err(other),
                                // No better place: it stays where it is.
                                _ if safe(here) => {
                                    gate_wait = Some((goal, searched));
                                    goal = bot.target.runtime.unwrap().position;
                                    bot.target.pending_move = None;
                                    bot.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                                    let t = &mut bot.task;
                                    t.goal = Some(goal);
                                    t.role_goal = Some(goal);
                                    t.continuing = false;
                                    t.recovering = false;
                                    t.ladder = None;
                                    t.routed = true;
                                    t.progress_at = now;
                                    t.retry_at = now + Duration::from_millis(policy.stall_ms);
                                    query_us = query_started.elapsed().as_micros() as u64;
                                    return Ok(goal);
                                }
                                _ => Err(reason),
                            }
                        }
                        // Every candidate of this objective has been out of
                        // reach for a while: walk as far towards it as the
                        // ground goes instead of standing where it is.
                        Err(reason)
                            if unreachable(reason)
                                && operator_rule.is_none()
                                && bot.task.unreachable_since.is_some_and(|since| {
                                    now.saturating_sub(since) >= UNREACHABLE_FALLBACK_AFTER
                                }) =>
                        {
                            let here = bot.target.runtime.unwrap().physical_position();
                            match nearest_approach(&mesh, here, point(goal)) {
                                Some(approach) => {
                                    let approach = position(approach);
                                    route(&mut bot.target, approach).map(|()| {
                                        fallback = Some((goal, approach));
                                        goal = approach;
                                    })
                                }
                                None => Err(reason),
                            }
                        }
                        result => result,
                    }
                };
                query_us = query_started.elapsed().as_micros() as u64;
                result?;
                // An attacker does not walk into a charge's blast it is not
                // already in (bot_blast).
                let team = bot.target.squad.team();
                if let Some(points) = bot.target.registry_route_points() {
                    let mut walk = vec![point(bot.target.runtime.unwrap().position)];
                    walk.extend_from_slice(points);
                    if zones
                        .values()
                        .any(|zone| zone.attackers == team && zone.entered_by(&walk))
                    {
                        bot.target.pending_move = None;
                        bot.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                        return Err("bot_route_blast_zone");
                    }
                }
                let segment_goal = bot.target.registry_move_destination().unwrap_or(goal);
                let t = &mut bot.task;
                t.ladder = ladder_hop;
                t.goal = Some(segment_goal);
                t.continuing = !recovering && distance(segment_goal, goal) > policy.arrival_m;
                if !recovering {
                    if t.role_goal != Some(goal) {
                        bot.traffic_yield_cursor = 0;
                        bot.reconsider_history.clear();
                    }
                    t.role_goal = Some(goal);
                }
                t.recovering = recovering;
                bot.delay_episode = None;
                bot.reconsider = None;
                bot.reconsider_at =
                    crate::bot_traffic_costs::next_reconsideration(now, id, &policy.drop_delay);
                t.routed = true;
                t.progress_at = now;
                t.progress_distance = bot.target.registry_route_progress();
                t.retry_at = now + Duration::from_millis(policy.stall_ms);
                bot.move_attempted = true;
                bot.bind_delay_episode(now, policy.drop_entry_buffer_m);
                Ok(goal)
            })();
            {
                let t = &mut self.bot_registry.bots.get_mut(&id).unwrap().task;
                if look_again {
                    t.attempts = attempt;
                    t.candidate_attempts = candidate_attempt;
                    t.retry_at = now;
                }
                if result.is_ok() {
                    t.gate_turn = gate_turn.filter(|_| gate_wait.is_some());
                }
                match result {
                    Ok(_) => t.unreachable_since = None,
                    Err(reason) if unreachable(reason) => {
                        t.unreachable_since.get_or_insert(now);
                    }
                    Err(_) => {}
                }
            }
            if let (Ok(goal), Some(hop)) = (result, ladder_hop) {
                receipts.push(json!({"op":"bot_ladder_route","timestamp_ms":now.as_millis()as u64,"object_index":id,"squad_index":squad,"objective":objective,"goal":goal,"ladder":hop.link,"direction":hop.direction.code(),"entry":hop.entry}));
            }
            if let (Ok(_), Some((goal, approach))) = (result, fallback) {
                receipts.push(json!({"op":"bot_objective_fallback","timestamp_ms":now.as_millis()as u64,"object_index":id,"squad_index":squad,"objective":objective,"destination_role":role.name,"unreachable_goal":goal,"approach":approach}));
            }
            if let (Ok(spot), Some((goal, searched))) = (result, gate_wait) {
                receipts.push(json!({"op":"bot_breach_wait","timestamp_ms":now.as_millis()as u64,"object_index":id,"squad_index":squad,"objective":objective,"destination_role":role.name,"unreachable_goal":goal,"spot":spot,"searched":searched}));
            }
            if matches!(result, Err("bot_planning_slice_yield")) {
                let t = &mut self.bot_registry.bots.get_mut(&id).unwrap().task;
                t.attempts = attempt;
                t.candidate_attempts = candidate_attempt;
                t.retry_at = now;
                receipts.push(
                    json!({"op":"bot_planning_yield","object_index":id,"candidate_retained":true}),
                );
                break;
            }
            receipts.push(match result {
                Ok(goal)=>json!({"op":"bot_objective_task","timestamp_ms":now.as_millis()as u64,"object_index":id,"squad_index":squad,"objective":objective,"destination_role":role.name,"role_slot":self.bot_registry.bots[&id].role_slot,"reinforced_allocation":self.bot_registry.bots[&id].task.wide,"recovering":recovering,"segment_goal":self.bot_registry.bots[&id].task.goal,"continuing":self.bot_registry.bots[&id].task.continuing,"role":if defending{"defend"}else{"attack"},"goal":goal,"attempt":attempt,"planning_query_us":query_us,"drop_cost_equivalent_m":drop_costs,"drop_reserved_demand_s":demand,"drop_headway_s":policy.drop_congestion_headway_s,"selected_next_drop":self.bot_registry.bots[&id].target.next_registry_drop(policy.drop_entry_buffer_m).map(|p|p.id)}),
                Err(reason)=>json!({"op":"bot_objective_waiting","timestamp_ms":now.as_millis()as u64,"object_index":id,"squad_index":squad,"assigned_objective":objective,"destination_role":role.name,"reason":reason,"attempt":attempt,"planning_query":query_us>0,"planning_query_us":query_us}),
            });
        }
        if candidates > 0 {
            let geometry = {
                let cache = self.bot_registry.director.cost_geometry.borrow();
                json!({"rebuild_us":if cache.at==Some(now){cache.rebuild_us}else{0},"quotes":if cache.at==Some(now){cache.quotes}else{0}})
            };
            receipts.push(json!({"op":"bot_planning_slice","timestamp_ms":now.as_millis()as u64,"candidate_checks":candidates,"route_queries":queries,"cached_candidates":cache_hits,"cost_geometry":geometry,"elapsed_us":started.elapsed().as_micros()as u64,"soft_budget_us":policy.planning_slice_us,"wave":wave,"backlog":backlog}));
        }
        for receipt in receipts {
            self.record(receipt, wall)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod public_synthetic_policy_tests {
    #[test]
    fn reaching_an_intermediate_leg_preserves_the_final_objective() {
        let final_goal = super::position([300., 20., 300.]);
        let mut task = super::Task {
            objective: Some(4),
            goal: Some(super::position([100., 20., 100.])),
            role_goal: Some(final_goal),
            continuing: true,
            retry_at: std::time::Duration::from_secs(50),
            ..Default::default()
        };
        task.finish_segment(std::time::Duration::from_secs(12));
        assert!(task.goal.is_none());
        assert_eq!(task.objective, Some(4));
        assert_eq!(task.role_goal, Some(final_goal));
        assert!(task.continuing);
        assert_eq!(task.retry_at, std::time::Duration::from_secs(12));
    }
    #[test]
    fn supply_completion_replans_the_preserved_tactical_destination() {
        let final_goal = super::position([12., 0., 15.]);
        let mut task = super::Task {
            objective: Some(4),
            goal: Some(super::position([3., 0., 6.])),
            role_goal: Some(final_goal),
            recovering: true,
            routed: true,
            progress_distance: Some((5, 2.)),
            retry_at: std::time::Duration::from_secs(50),
            ..Default::default()
        };
        let now = std::time::Duration::from_secs(12);
        task.resume_after_supply(now);
        assert_eq!(task.objective, Some(4));
        assert_eq!(task.role_goal, Some(final_goal));
        assert!(task.goal.is_none() && task.continuing && task.routed);
        assert!(!task.recovering && task.progress_distance.is_none());
        assert_eq!(task.retry_at, now);
        assert_eq!(task.progress_at, now);
    }

    #[test]
    fn a_resumed_task_already_at_its_destination_settles_without_a_route() {
        let final_goal = super::position([12., 0., 15.]);
        let mut task = super::Task {
            objective: Some(4),
            role_goal: Some(final_goal),
            continuing: true,
            ..Default::default()
        };
        let now = std::time::Duration::from_secs(12);
        let stall = std::time::Duration::from_secs(3);
        // Half an arrival radius away: settle there.
        assert!(task.settle_at_role_goal(super::position([12.2, 0., 15.]), 0.5, now, stall));
        assert_eq!(task.goal, Some(final_goal));
        assert!(!task.continuing && task.routed && !task.recovering);
        assert_eq!(task.retry_at, now + stall);
        // Settled tasks, unfinished segments and far bots still plan.
        assert!(!task.settle_at_role_goal(final_goal, 0.5, now, stall));
        let mut far = super::Task {
            role_goal: Some(final_goal),
            continuing: true,
            ..Default::default()
        };
        assert!(!far.settle_at_role_goal(super::position([20., 0., 15.]), 0.5, now, stall));
        assert!(far.goal.is_none() && far.continuing);
        let mut mid_segment = super::Task {
            goal: Some(super::position([3., 0., 6.])),
            role_goal: Some(final_goal),
            continuing: true,
            ..Default::default()
        };
        assert!(!mid_segment.settle_at_role_goal(final_goal, 0.5, now, stall));
    }

    #[test]
    fn bundled_synthetic_policy_satisfies_bounds() {
        let policy = super::ObjectivePolicy::bundled();
        assert_eq!(policy.validate(), Ok(()));
        assert!(!policy.interactions_enabled);
    }
}
/// The closest walking-navmesh point within `radius` horizontally of a body
/// standing at `here`, on its own floor (at most one step up or down).
fn nearest_floor_mesh_point(
    mesh: &navmesh::NavMesh,
    here: [f64; 3],
    radius: f64,
) -> Option<[f64; 3]> {
    const FLOOR_BAND_M: f64 = 1.;
    mesh.column_candidates(here, radius.clamp(0.05, 5.), FLOOR_BAND_M)
        .ok()?
        .into_iter()
        .map(|(_, p)| p)
        .min_by(|a, b| {
            let d = |p: &[f64; 3]| (p[0] - here[0]).hypot(p[2] - here[2]);
            d(a).total_cmp(&d(b))
        })
}

#[cfg(test)]
#[path = "bot_drop_holding_tests.rs"]
mod drop_holding_tests;
#[cfg(test)]
#[path = "bot_local_floor_tests.rs"]
mod local_floor_tests;
#[cfg(test)]
#[path = "bot_obstructed_spot_tests.rs"]
mod obstructed_spot_tests;
#[cfg(test)]
#[path = "bot_offmesh_stop_tests.rs"]
pub(crate) mod offmesh_stop_tests;
#[cfg(test)]
#[path = "bot_progress_tests.rs"]
mod progress_tests;
#[cfg(test)]
#[path = "bot_role_goal_tests.rs"]
mod role_goal_tests;
