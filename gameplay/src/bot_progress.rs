//! Progress watchdog for registry bots.
//!
//! Every way a bot waits for another body is local: it stops, turns or steps
//! aside when the next bit of its path is taken. A crowd packed body to body
//! (a spawn wave queueing at the one exit of a raised deploy pad) can leave no
//! bot a clear step; each waits on a neighbour that waits on it, the waits do
//! not count against any move deadline, and re-planning starts the same walk
//! from the same spot. A live Domination squad stood like this for fifteen
//! minutes until the round ended.
//!
//! The watchdog only looks at where the bot is. A living bot that has
//! somewhere to go (it is walking a route, or its route stopped short of its
//! goal, or it waits for a drop passage) and has not moved `PROGRESS_M` for
//! `PASS_AFTER` passes through other bots' bodies (`ActorGrid::set_passing`)
//! for `PASS_FOR`, renewed while it stays put. The bots around it pass
//! through it as well, so a jam of any shape dissolves. Humans stay solid.
//! A bot still in place `REPLAN_AFTER` (a queued drop waiter:
//! `QUEUED_REPLAN_AFTER`) after it started passing has its task planned
//! again from where it stands, at most once per `REPLAN_EVERY`.
//!
//! Passing other bots does not help a bot lodged in a placed structure: a
//! body that already overlaps a bunker or gate mesh (a structure placed where
//! its data says it is not, or one that appeared on the bot outside an
//! enclosed room) is held by the faces around the overlap, and every re-plan
//! starts from the same spot. When the watchdog starts or renews passing for
//! a bot whose standing body overlaps a placed structure, that bot also
//! passes through placed structures (`ActorGrid::set_structure_passing`) for
//! the same `PASS_FOR`, so it can walk out. A bot that only stands against a
//! structure does not overlap it and stays held: a closed gate still stops
//! everyone, and structure floors and roofs still carry every bot.
use super::*;
use crate::development_target::BotPhase;
use std::time::Duration;

/// Moving this far (horizontally, or this far vertically) counts as progress.
pub(crate) const PROGRESS_M: f64 = 1.5;
/// Standing still this long with somewhere to go starts passing.
pub(crate) const PASS_AFTER: Duration = Duration::from_secs(8);
/// One passing grant; renewed while the bot is still in place.
pub(crate) const PASS_FOR: Duration = Duration::from_secs(6);
/// Standing still this long with somewhere to go re-plans the task.
pub(crate) const REPLAN_AFTER: Duration = Duration::from_secs(16);
/// A bot queued for a drop passage legitimately waits its turn; it is only
/// re-planned after this long without moving.
pub(crate) const QUEUED_REPLAN_AFTER: Duration = Duration::from_secs(60);
/// Least time between two re-plans of one stuck bot.
pub(crate) const REPLAN_EVERY: Duration = Duration::from_secs(10);

/// What the watchdog asks of the bot this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Decision {
    /// It starts (or renews) passing through other bots now.
    pub pass: bool,
    /// Its task should be planned again from where it stands.
    pub replan: bool,
    /// How long it has stood in place with somewhere to go.
    pub stuck: Duration,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Watch {
    anchor: Option<[f64; 3]>,
    since: Duration,
    passing_until: Duration,
    leaving_structures_until: Duration,
    replanned_at: Option<Duration>,
    generation: u32,
}

impl Watch {
    /// Whether the bot passes through other bots' bodies at `now`.
    pub(crate) fn passing(&self, now: Duration) -> bool {
        now < self.passing_until
    }

    /// Whether the bot passes through placed structures at `now`.
    pub(crate) fn leaving_structures(&self, now: Duration) -> bool {
        now < self.leaving_structures_until
    }

    /// Let the bot pass through placed structures for as long as its current
    /// passing grant lasts.
    fn leave_structures(&mut self) {
        self.leaving_structures_until = self.passing_until;
    }

    /// Observe the bot at `position`; `expects` says it has somewhere to go,
    /// `queued` that it waits its turn for a drop passage.
    pub(crate) fn observe(
        &mut self,
        now: Duration,
        position: [f64; 3],
        expects: bool,
        queued: bool,
    ) -> Decision {
        let moved = self.anchor.is_none_or(|a| {
            (position[0] - a[0]).hypot(position[2] - a[2]) >= PROGRESS_M
                || (position[1] - a[1]).abs() >= PROGRESS_M
        });
        if moved || !expects {
            self.anchor = Some(position);
            self.since = now;
            self.replanned_at = None;
            return Decision::default();
        }
        let stuck = now.saturating_sub(self.since);
        let mut decision = Decision {
            stuck,
            ..Default::default()
        };
        if stuck >= PASS_AFTER && !self.passing(now) {
            self.passing_until = now + PASS_FOR;
            decision.pass = true;
        }
        let replan_after = if queued {
            QUEUED_REPLAN_AFTER
        } else {
            REPLAN_AFTER
        };
        if stuck >= replan_after
            && self
                .replanned_at
                .is_none_or(|at| now.saturating_sub(at) >= REPLAN_EVERY)
        {
            self.replanned_at = Some(now);
            decision.replan = true;
        }
        decision
    }

    /// A new life starts afresh where it spawned.
    pub(crate) fn for_life(&mut self, generation: u32) {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Self::default()
            };
        }
    }
}

/// A route that stopped further than this from its goal still has
/// somewhere to go.
const SHORT_OF_GOAL_M: f64 = 2.;

impl<W: Write> Engine<W> {
    /// Watch every registry bot's progress (see the module comment). Runs
    /// before the tick's actor grid is built, which takes passing bots from
    /// here.
    pub(super) fn tick_bot_progress(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let covered = self.bot_cover.controlled_ids();
        let held = self.bot_perception.held_ids();
        let structures = self
            .collision_world
            .as_ref()
            .and_then(|w| w.bot_structures_arc().cloned());
        let body = self.bot_movement_body();
        let mut receipts = Vec::new();
        for (&id, bot) in &mut self.bot_registry.bots {
            let Some(r) = bot.target.runtime else {
                continue;
            };
            bot.progress.for_life(r.generation);
            let walking =
                matches!(r.phase, BotPhase::Relocating) && bot.target.pending_move.is_some();
            let short = r.navmesh_state.navigation_aborted
                && bot.task.goal.is_some_and(|g| {
                    (f64::from(g.x) - f64::from(r.position.x))
                        .hypot(f64::from(g.z) - f64::from(r.position.z))
                        > SHORT_OF_GOAL_M
                });
            let queued = bot.drop_waiting.is_some() && bot.drop_permit.is_none();
            // Fighting, in cover, downed, coming down under a parachute,
            // crossing a drop or using a supply point all stand still on purpose.
            let expects = bot.health > 0
                && bot.downed.is_none()
                && bot.descent.is_none()
                && !bot.drop_committed
                && !bot.has_supply_action()
                && !covered.contains(&id)
                && !held.contains(&id)
                && !bot.held_still()
                && (walking || short || queued);
            let position = r.physical_position();
            let decision = bot.progress.observe(now, position, expects, queued);
            if decision.pass {
                receipts.push(json!({"op":"bot_progress_recovery","timestamp_ms":now.as_millis() as u64,
                    "object_index":id,"generation":r.generation,"squad_index":bot.target.squad.squad_index(),
                    "action":"pass_through_bots","stuck_ms":decision.stuck.as_millis() as u64,
                    "position":position,"objective":bot.task.objective,"queued_drop":bot.drop_waiting,
                    "walking":walking,"navigation_aborted":r.navmesh_state.navigation_aborted}));
                // A body lodged in a placed structure walks out through it.
                if let Some(structures) = structures.as_deref()
                    && !structures.enclosed(position)
                    && structures.body_penetrates(position, body).unwrap_or(false)
                {
                    bot.progress.leave_structures();
                    receipts.push(json!({"op":"bot_progress_recovery","timestamp_ms":now.as_millis() as u64,
                        "object_index":id,"generation":r.generation,"squad_index":bot.target.squad.squad_index(),
                        "action":"pass_through_structures","stuck_ms":decision.stuck.as_millis() as u64,
                        "position":position,"objective":bot.task.objective}));
                }
            }
            if decision.replan {
                if queued {
                    // Leave the passage queue and route again (as a failed
                    // passage's waiters do).
                    bot.drop_reroute = true;
                    bot.drop_resume = false;
                } else if bot.drop_permit.is_none() {
                    bot.target.pending_move = None;
                    bot.target.runtime.as_mut().unwrap().phase = BotPhase::Complete;
                }
                bot.task.replan_from_here(now);
                receipts.push(json!({"op":"bot_progress_recovery","timestamp_ms":now.as_millis() as u64,
                    "object_index":id,"generation":r.generation,"squad_index":bot.target.squad.squad_index(),
                    "action":"replan","stuck_ms":decision.stuck.as_millis() as u64,
                    "position":position,"objective":bot.task.objective,"queued_drop":bot.drop_waiting}));
            }
        }
        for receipt in receipts {
            self.record(receipt, wall)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(seconds: f64) -> Duration {
        Duration::from_secs_f64(seconds)
    }

    #[test]
    fn a_bot_standing_still_with_somewhere_to_go_passes_then_replans() {
        let mut w = Watch::default();
        let p = [10., 0., 10.];
        assert_eq!(w.observe(s(0.), p, true, false), Decision::default());
        let mut passes = Vec::new();
        let mut replans = Vec::new();
        for tick in 1..=200 {
            let now = s(tick as f64 * 0.25);
            // Shuffling in place inside the jam is not progress.
            let jitter = [p[0] + 0.3 * (tick % 3) as f64, 0., p[2]];
            let d = w.observe(now, jitter, true, false);
            if d.pass {
                passes.push(now);
            }
            if d.replan {
                replans.push(now);
            }
            assert_eq!(w.passing(now), now >= PASS_AFTER, "{now:?}");
        }
        // Passing starts after 8 s and is renewed back to back.
        assert_eq!(passes[0], PASS_AFTER);
        assert!(passes.windows(2).all(|p| p[1] - p[0] == PASS_FOR));
        // Re-planning starts after 16 s, every 10 s at most.
        assert_eq!(replans, vec![s(16.), s(26.), s(36.), s(46.)]);
    }

    #[test]
    fn moving_or_having_nowhere_to_go_is_never_stuck() {
        let mut w = Watch::default();
        for tick in 0..400 {
            let now = s(tick as f64 * 0.25);
            // Walking at 1 m/s.
            let d = w.observe(now, [tick as f64 * 0.25, 0., 0.], true, false);
            assert!(!d.pass && !d.replan && d.stuck < s(1.6), "{tick} {d:?}");
        }
        let mut w = Watch::default();
        for tick in 0..400 {
            // Holding its point, settled at its goal.
            let d = w.observe(s(tick as f64 * 0.25), [0.; 3], false, false);
            assert_eq!(d, Decision::default());
        }
        assert!(!w.passing(s(100.)));
    }

    #[test]
    fn a_queued_waiter_passes_early_but_is_replanned_only_after_a_minute() {
        let mut w = Watch::default();
        let mut first_replan = None;
        for tick in 0..=300 {
            let now = s(tick as f64 * 0.25);
            let d = w.observe(now, [0.; 3], true, true);
            if d.replan && first_replan.is_none() {
                first_replan = Some(now);
            }
        }
        assert!(w.passing(s(75.)));
        assert_eq!(first_replan, Some(QUEUED_REPLAN_AFTER));
    }

    #[test]
    fn progress_restarts_the_clock_and_a_new_life_forgets_the_old_one() {
        let mut w = Watch::default();
        w.observe(s(0.), [0.; 3], true, false);
        assert!(w.observe(s(9.), [0.; 3], true, false).pass);
        // It got out: 2 m away. Passing runs out on its own.
        assert_eq!(
            w.observe(s(10.), [2., 0., 0.], true, false),
            Decision::default()
        );
        assert!(w.passing(s(14.)) && !w.passing(s(15.)));
        assert!(!w.observe(s(17.), [2., 0., 0.], true, false).pass);
        assert!(w.observe(s(18.), [2., 0., 0.], true, false).pass);
        w.for_life(2);
        assert!(!w.passing(s(18.)));
        assert_eq!(
            w.observe(s(19.), [2., 0., 0.], true, false),
            Decision::default()
        );
    }
}
