//! SYNTHETIC progress-watchdog and unreachable-objective regressions on the
//! raised slab of `bot_offmesh_stop_tests`, authored in code. No game
//! catalogs, meshes or captures.
use super::offmesh_stop_tests::slab_engine;
use super::*;

const SLAB_CENTRE_X: f64 = 15.;

/// A bot walking a route that does not move (boxed in by the bots around it)
/// passes through other bots after `PASS_AFTER` and is re-planned after
/// `REPLAN_AFTER`; the tick's actor grid lets it pass. A bot that keeps
/// walking is never touched.
#[test]
fn a_walking_bot_that_stays_put_passes_through_bots_and_is_replanned() {
    let (mut engine, id) = slab_engine(SLAB_CENTRE_X);
    let mesh = engine.navmesh_world.clone().unwrap();
    let map = engine.map_name().to_string();
    let bot = engine.bot_registry.bots.get_mut(&id).unwrap();
    let movement = development_bot_movement::BotMove {
        mode: development_bot_movement::BotMoveMode::Navmesh,
        destination: replication::CharacterPosition {
            x: 18.,
            y: 3.,
            z: 22.,
        },
        duration_ms: 120_000,
        update_ms: 250,
        yaw: None,
        sprint: false,
    };
    bot.target
        .begin_registry_move_with_drop_costs(
            mesh,
            &map,
            movement.clone(),
            Duration::ZERO,
            400,
            None,
            Some(ROLE_GOAL_TOLERANCE_M),
            &Default::default(),
            None,
            0.,
        )
        .unwrap();
    bot.task.goal = Some(movement.destination);
    assert!(matches!(
        bot.target.runtime.unwrap().phase,
        BotPhase::Relocating
    ));
    let seconds = |s: u64| Duration::from_secs(s);
    for s in 0..=7 {
        engine.tick_bot_progress(seconds(s), 1).unwrap();
    }
    assert!(!engine.bot_registry.bots[&id].progress.passing(seconds(7)));
    engine.tick_bot_progress(seconds(8), 1).unwrap();
    assert!(engine.bot_registry.bots[&id].progress.passing(seconds(8)));
    // The tick's grid: another bot's probe passes through it.
    let grid = engine.actor_grid(seconds(8)).unwrap();
    let here = engine.bot_registry.bots[&id]
        .target
        .runtime
        .unwrap()
        .physical_position();
    assert!(!grid.occupied(id + 1, here, grid.probe()).unwrap());
    for s in 9..=15 {
        engine.tick_bot_progress(seconds(s), 1).unwrap();
    }
    assert!(engine.bot_registry.bots[&id].target.pending_move.is_some());
    engine.tick_bot_progress(seconds(16), 1).unwrap();
    let bot = &engine.bot_registry.bots[&id];
    assert!(bot.target.pending_move.is_none() && bot.task.goal.is_none());
    assert!(matches!(
        bot.target.runtime.unwrap().phase,
        BotPhase::Complete
    ));
    let out = String::from_utf8_lossy(&engine.writer).into_owned();
    assert!(out.contains(r#""action":"pass_through_bots""#), "{out}");
    assert!(out.contains(r#""action":"replan""#), "{out}");
    // Settled, with nowhere to go, it is never stuck.
    for s in 17..60 {
        engine.tick_bot_progress(seconds(s), 1).unwrap();
    }
    assert!(!engine.bot_registry.bots[&id].progress.passing(seconds(60)));
}

/// From the middle of a raised slab no walking route reaches the ground off
/// its far corner; the nearest approach is the slab's own corner, and a goal
/// it cannot get meaningfully closer to has none.
#[test]
fn the_nearest_approach_is_where_the_ground_ends_towards_the_goal() {
    let (engine, _) = slab_engine(SLAB_CENTRE_X);
    let mesh = engine.navmesh_world.as_ref().unwrap();
    let here = [SLAB_CENTRE_X, 3., 15.];
    let goal = [28., 0., 28.];
    assert!(mesh.component_id(here).unwrap() != mesh.component_id(goal).unwrap());
    let approach = nearest_approach(mesh, here, goal).unwrap();
    assert!((approach[1] - 3.).abs() < 0.2, "{approach:?}");
    assert!(approach[0] > 18.5 && approach[2] > 23.5, "{approach:?}");
    // One step beyond the slab's east edge: under 5 m closer.
    assert_eq!(nearest_approach(mesh, here, [21.5, 0., 15.]), None);
    assert!(unreachable("navmesh_ground_segment_incomplete"));
    assert!(!unreachable("bot_objective_occupied"));
}
