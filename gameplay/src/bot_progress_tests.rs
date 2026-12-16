//! SYNTHETIC progress-watchdog and unreachable-objective regressions on the
//! raised slab of `bot_offmesh_stop_tests`, authored in code. No game
//! catalogs, meshes or captures.
use super::offmesh_stop_tests::slab_engine;
use super::*;

const SLAB_CENTRE_X: f64 = 15.;

/// The slab bot, walking a navmesh route towards the slab's far side.
fn walking_slab_bot() -> (Engine<Vec<u8>>, u16) {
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
    (engine, id)
}

/// A bot walking a route that does not move (boxed in by the bots around it)
/// passes through other bots after `PASS_AFTER` and is re-planned after
/// `REPLAN_AFTER`; the tick's actor grid lets it pass. A bot that keeps
/// walking is never touched.
#[test]
fn a_walking_bot_that_stays_put_passes_through_bots_and_is_replanned() {
    let (mut engine, id) = walking_slab_bot();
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
    assert!(
        !out.contains(r#""action":"pass_through_structures""#),
        "{out}"
    );
}

/// One solid box, local to its pose.
fn solid_box(lo: [f64; 3], hi: [f64; 3]) -> collision::CollisionWorld {
    let vertices: Vec<[f64; 3]> = (0..8)
        .map(|k| {
            [
                if k & 1 == 0 { lo[0] } else { hi[0] },
                if k & 2 == 0 { lo[1] } else { hi[1] },
                if k & 4 == 0 { lo[2] } else { hi[2] },
            ]
        })
        .collect();
    let mut triangles = Vec::new();
    for f in [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ] {
        triangles.push([f[0], f[1], f[2]]);
        triangles.push([f[0], f[2], f[3]]);
    }
    let raw = serde_json::to_vec(&json!({
        "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":"synthetic","build":"synthetic","coverage":"provisional",
            "provenance":["synthetic"],"unknowns":[]},
        "instances":[{"id":"structure","vertices_xyz":vertices,"triangles":triangles}]
    }))
    .unwrap();
    collision::CollisionWorld::from_bytes(&raw, Default::default()).unwrap()
}

/// Place one structure (a solid box) at `offset` from the bot's feet.
fn place_structure(engine: &mut Engine<Vec<u8>>, id: u16, offset: [f64; 3]) {
    let feet = engine.bot_registry.bots[&id]
        .target
        .runtime
        .unwrap()
        .physical_position();
    let at = std::array::from_fn(|i| feet[i] + offset[i]);
    let structures = crate::bot_structure_collision::StructureObstacles::from_surfaces(
        (1, 1),
        vec![(
            "objective-3-1-0".into(),
            crate::dynamic_collision::Pose::at(at),
            solid_box([-0.5, 0., -0.5], [0.5, 2.5, 0.5]),
        )],
    );
    engine
        .collision_world
        .as_mut()
        .unwrap()
        .set_bot_structures(Some(std::sync::Arc::new(structures)));
}

/// A stuck bot whose body overlaps a placed structure also passes through
/// structures while it passes through bots; one that only stands beside a
/// structure does not.
#[test]
fn a_stuck_bot_lodged_in_a_structure_passes_through_structures() {
    let seconds = |s: u64| Duration::from_secs(s);
    for (offset, lodged) in [([0.3, 0., 0.], true), ([1.2, 0., 0.], false)] {
        let (mut engine, id) = walking_slab_bot();
        place_structure(&mut engine, id, offset);
        for s in 0..=7 {
            engine.tick_bot_progress(seconds(s), 1).unwrap();
        }
        assert!(
            !engine.bot_registry.bots[&id]
                .progress
                .leaving_structures(seconds(7))
        );
        engine.tick_bot_progress(seconds(8), 1).unwrap();
        let progress = engine.bot_registry.bots[&id].progress;
        assert!(progress.passing(seconds(8)));
        assert_eq!(
            progress.leaving_structures(seconds(8)),
            lodged,
            "{offset:?}"
        );
        let grid = engine.actor_grid(seconds(8)).unwrap();
        assert_eq!(grid.passes_structures(id), lodged, "{offset:?}");
        assert!(!grid.passes_structures(id + 1));
        let out = String::from_utf8_lossy(&engine.writer).into_owned();
        assert_eq!(
            out.contains(r#""action":"pass_through_structures""#),
            lodged,
            "{out}"
        );
        // The grant runs out with the passing grant unless renewed.
        assert!(!progress.leaving_structures(seconds(8) + crate::bot_progress::PASS_FOR));
    }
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
