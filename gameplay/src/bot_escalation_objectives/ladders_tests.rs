//! SYNTHETIC ladder links: a generated ground floor and a separate raised
//! platform, joined only by a ladder. No game data.
use super::*;

fn at(x: f32, y: f32, z: f32) -> replication::CharacterPosition {
    replication::CharacterPosition { x, y, z }
}

/// The ladder from the ground floor (y 0, x 0..22) up to the platform (y 3,
/// x 24..30).
fn link() -> LadderLink {
    LadderLink {
        id: 7,
        foot: at(21., 0., 10.),
        bottom: at(22.8, 0., 10.),
        top: at(22.8, 3., 10.),
        head: at(25., 3., 10.),
        user_data: [1, 2, 3],
    }
}

#[test]
fn ladder_links_are_validated() {
    assert_eq!(validate_links(&[link()]), Ok(()));
    let refused = |edit: &dyn Fn(&mut LadderLink)| {
        let mut l = link();
        edit(&mut l);
        validate_links(&[l])
    };
    assert_eq!(refused(&|l| l.id = 0), Err("invalid_ladder_link"));
    // The top below the bottom.
    assert_eq!(refused(&|l| l.top.y = -1.), Err("invalid_ladder_link"));
    // A climbing line of nothing, or of more than 32 m.
    assert_eq!(refused(&|l| l.top = l.bottom), Err("invalid_ladder_link"));
    assert_eq!(
        refused(&|l| {
            l.top.y = 40.;
            l.head.y = 40.;
        }),
        Err("invalid_ladder_link")
    );
    // A floor point too far from its end of the line.
    assert_eq!(refused(&|l| l.foot.x = 18.), Err("invalid_ladder_link"));
    assert_eq!(refused(&|l| l.head.x = 26.), Err("invalid_ladder_link"));
    // Off the wire's coordinate range.
    assert_eq!(refused(&|l| l.foot.x = -1.), Err("invalid_ladder_link"));
    assert_eq!(
        refused(&|l| l.head.y = f32::NAN),
        Err("invalid_ladder_link")
    );
    let mut twin = link();
    twin.foot.z = 11.;
    assert_eq!(
        validate_links(&[link(), twin.clone()]),
        Err("duplicate_ladder_link")
    );
    twin.id = 8;
    assert_eq!(validate_links(&[link(), twin]), Ok(()));
    assert_eq!(
        validate_links(&vec![link(); 65]),
        Err("invalid_ladder_link")
    );
    // The file form: user data defaults to zeros; unknown fields are refused.
    let parsed: LadderLink = serde_json::from_value(json!({"id":3,
        "foot":{"x":1.,"y":0.,"z":1.},"bottom":{"x":2.,"y":0.,"z":1.},
        "top":{"x":2.,"y":4.,"z":1.},"head":{"x":3.,"y":4.,"z":1.}}))
    .unwrap();
    assert_eq!(parsed.user_data, [0; 3]);
    assert!(
        serde_json::from_value::<LadderLink>(json!({"id":3,"rungs":4,
        "foot":{"x":1.,"y":0.,"z":1.},"bottom":{"x":2.,"y":0.,"z":1.},
        "top":{"x":2.,"y":4.,"z":1.},"head":{"x":3.,"y":4.,"z":1.}}))
        .is_err()
    );
}

#[test]
fn the_first_ladder_of_the_shortest_chain_is_taken_in_the_right_direction() {
    // Islands: 0 ground, 1 and 2 platforms on it, 3 reached only from 1.
    let ends = [
        (Some(0), Some(1)),
        (Some(0), Some(2)),
        (Some(1), Some(3)),
        // A second ladder onto 1, after the first in link order.
        (Some(0), Some(1)),
        // A ladder whose head is on no island is never used.
        (Some(2), None),
    ];
    assert_eq!(first_hop(&ends, 0, 1), Some((0, Direction::Up)));
    assert_eq!(first_hop(&ends, 1, 0), Some((0, Direction::Down)));
    assert_eq!(first_hop(&ends, 0, 3), Some((0, Direction::Up)));
    assert_eq!(first_hop(&ends, 3, 2), Some((2, Direction::Down)));
    assert_eq!(first_hop(&ends, 2, 3), Some((1, Direction::Down)));
    assert_eq!(first_hop(&ends, 1, 1), None);
    // An island no ladder reaches.
    assert_eq!(first_hop(&ends, 0, 9), None);
    assert_eq!(first_hop(&[], 0, 1), None);
}

#[test]
fn a_climb_steps_on_climbs_the_line_and_steps_off() {
    let start = Duration::from_secs(4);
    let from = [21., 0., 10.];
    let climb = Climb::plan(&link(), Direction::Up, from, start);
    let step_on = Duration::from_secs_f64(1.8 / STEP_MPS);
    let up = Duration::from_secs_f64(3. / CLIMB_MPS);
    let step_off = Duration::from_secs_f64(2.2 / STEP_MPS);
    assert!(
        climb
            .duration()
            .abs_diff(step_on + up + step_off)
            .as_micros()
            < 10
    );
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3);
    assert!(near(climb.position(start), from));
    assert!(near(climb.position(start + step_on), [22.8, 0., 10.]));
    // Halfway up the line, straight above its bottom.
    let mid = climb.position(start + step_on + up / 2);
    assert!(near(mid, [22.8, 1.5, 10.]), "{mid:?}");
    assert!(!climb.done(start + step_on + up));
    assert!(climb.done(start + climb.duration()));
    assert!(near(
        climb.position(start + Duration::from_secs(60)),
        [25., 3., 10.]
    ));
    assert_eq!(climb.exit(), [25., 3., 10.]);
    let state = climb.state();
    assert_eq!(
        (state.state, state.stance, state.user_data),
        (12, 0, [1, 2, 3])
    );
    // Down: from the head over the line to the foot.
    let down = Climb::plan(&link(), Direction::Down, [25., 3., 10.], start);
    assert!(near(
        down.position(start + Duration::from_secs_f64(2.2 / STEP_MPS)),
        [22.8, 3., 10.]
    ));
    assert_eq!(down.exit(), [21., 0., 10.]);
    assert_eq!(link().entry(Direction::Up), link().foot);
    assert_eq!(link().entry(Direction::Down), link().head);
}

/// A collision world and navmesh of two floors with a 2 m gap and a 3 m
/// rise between them: two walking islands.
fn islands() -> (collision::CollisionWorld, navmesh::NavMesh) {
    use sha2::{Digest, Sha256};
    let vertices: Vec<[f32; 3]> = vec![
        [0., 0., 0.],
        [22., 0., 0.],
        [22., 0., 20.],
        [0., 0., 20.],
        [24., 3., 0.],
        [30., 3., 0.],
        [30., 3., 20.],
        [24., 3., 20.],
    ];
    let triangles: Vec<[u32; 3]> = vec![[0, 2, 1], [0, 3, 2], [4, 6, 5], [4, 7, 6]];
    let raw = serde_json::to_vec(&json!({
        "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":"synthetic_arena","build":"synthetic","coverage":"provisional",
            "provenance":["Synthetic ladder islands"],"unknowns":["Not a game map"],
            "physics_regions":[{"min":[-1.,-5.,-1.],"max":[31.,10.,21.],"ground_verified":true,
                "obstacles_verified":true,"provenance":["Synthetic floors"]}]},
        "instances":[{"id":"floors","vertices_xyz":vertices,"triangles":triangles}]}))
    .unwrap();
    let world = collision::CollisionWorld::from_bytes(&raw, Default::default()).unwrap();
    let mut hash = Sha256::new();
    hash.update(b"MAG-NAV-GEOMETRY-v1\0");
    hash.update((vertices.len() as u32).to_le_bytes());
    hash.update((triangles.len() as u32).to_le_bytes());
    for v in vertices.iter().flatten() {
        hash.update(v.to_le_bytes());
    }
    for i in triangles.iter().flatten() {
        hash.update(i.to_le_bytes());
    }
    let artifact = navmesh::bake(navmesh::BakeInput {
        format: "mag_navmesh_bake_input_v1".into(),
        map_name: "synthetic_arena".into(),
        world_sha256: world.source_sha256().into(),
        geometry_sha256: format!("{:x}", hash.finalize()),
        bounds: navmesh::Bounds {
            min: [0., -1., 0.],
            max: [30., 6., 20.],
        },
        physics_regions: world.metadata().physics_regions.clone(),
        vertices,
        triangles,
    })
    .unwrap();
    let mesh = navmesh::NavMesh::load(artifact, world.source_sha256(), "synthetic_arena").unwrap();
    (world, mesh)
}

#[test]
fn a_destination_on_another_island_is_reached_over_its_ladder() {
    let (_, mesh) = islands();
    let ground = [5., 0., 10.];
    let platform = [27., 3., 10.];
    let (from, to) = (
        component_near(&mesh, ground).unwrap(),
        component_near(&mesh, platform).unwrap(),
    );
    assert_ne!(from, to, "the floors are separate islands");
    // The walking route alone cannot get there.
    assert_ne!(
        mesh.route(ground, platform, 0.75).unwrap().status,
        navmesh::Status::Complete
    );
    assert_eq!(validate_on_mesh(&mesh, &[link()]), Ok(()));
    let up = plan(&mesh, &[link()], ground, platform).unwrap();
    assert_eq!(
        up,
        Hop {
            link: 7,
            direction: Direction::Up,
            entry: link().foot
        }
    );
    // Each leg the ladder leaves is walkable.
    assert_eq!(
        mesh.route(ground, point(up.entry), 0.75).unwrap().status,
        navmesh::Status::Complete
    );
    assert_eq!(
        mesh.route(point(link().head), platform, 0.75)
            .unwrap()
            .status,
        navmesh::Status::Complete
    );
    let down = plan(&mesh, &[link()], platform, ground).unwrap();
    assert_eq!((down.direction, down.entry), (Direction::Down, link().head));
    // Same island, or no ladder: nothing to climb.
    assert_eq!(plan(&mesh, &[link()], ground, [15., 0., 15.]), None);
    assert_eq!(plan(&mesh, &[], ground, platform), None);
    // A ladder whose head is in the air is refused.
    let mut floating = link();
    floating.head.y = 6.;
    floating.top.y = 6.;
    assert_eq!(
        validate_on_mesh(&mesh, &[floating]),
        Err("ladder_link_off_navmesh")
    );
}

/// A populated two-bot engine on the islands, its ladder installed and
/// one bot standing at the ladder's foot.
fn climber() -> (Engine<Vec<u8>>, u16) {
    let (world, mesh) = islands();
    let mut engine = crate::bot_registry::identity_tests::engine("Synthetic Ladder")
        .with_collision_world(world)
        .with_navmesh_world(mesh);
    engine.bot_registry.config.as_mut().unwrap().ladder_links = vec![link()];
    engine
        .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
        .unwrap();
    let id = *engine.bot_registry.bots.keys().next().unwrap();
    let body = engine.bot_movement_body();
    let terrain =
        bot_physics::WorldTerrain::new(engine.collision_world.as_ref(), "synthetic_arena").unwrap();
    let motion = terrain.start_motion([21., 0.2, 10.], body).unwrap();
    let motion = terrain.advance(motion, [0.; 3], 1., body).unwrap();
    assert!(motion.grounded);
    let runtime = engine
        .bot_registry
        .bots
        .get_mut(&id)
        .unwrap()
        .target
        .runtime
        .as_mut()
        .unwrap();
    runtime.physics_motion = Some(motion);
    runtime.position = position(motion.position);
    (engine, id)
}

fn delta(engine: &Engine<Vec<u8>>, id: u16, now: Duration, state: u8, user: [u8; 3]) -> Vec<u8> {
    let fields = player_tracking::ClientCharacterFields {
        state: Some(replication::CharacterState {
            state,
            stance: 0,
            user_data: user,
        }),
        position: Some(
            engine.bot_registry.bots[&id]
                .target
                .runtime
                .unwrap()
                .position,
        ),
        ..Default::default()
    };
    replication::multiplayer::CharacterOwnerDelta {
        sequence: 2,
        timestamp_ms: now.as_millis() as u32,
        player: id,
        fields: &fields,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap()
}

#[test]
fn a_bot_climbs_in_the_ladder_state_and_stands_on_the_far_island() {
    let (mut engine, id) = climber();
    let hop = Hop {
        link: 7,
        direction: Direction::Up,
        entry: link().foot,
    };
    let start = Duration::from_secs(10);
    assert!(engine.start_bot_climb(id, hop, start));
    // Already climbing: a second mount is refused.
    assert!(!engine.start_bot_climb(id, hop, start));
    let climb = engine.bot_registry.bots[&id].climb.unwrap();
    let runtime = engine.bot_registry.bots[&id].target.runtime.unwrap();
    assert!(!runtime.physics_motion.unwrap().grounded, "off the ground");
    assert!(engine.bot_registry.bots[&id].target.pending_move.is_none());

    let (mut packets, mut receipts) = (Vec::new(), Vec::new());
    engine
        .tick_bot_climb(id, start, &mut packets, &mut receipts)
        .unwrap();
    assert_eq!(packets, [(id, delta(&engine, id, start, 12, [1, 2, 3]))]);
    // Nothing between publications.
    packets.clear();
    let soon = start + Duration::from_millis(100);
    engine
        .tick_bot_climb(id, soon, &mut packets, &mut receipts)
        .unwrap();
    assert!(packets.is_empty());
    // On the line: rising, at the ladder's x.
    let mid = start + Duration::from_secs_f64(1.8 / STEP_MPS) + Duration::from_secs(1);
    engine
        .tick_bot_climb(id, mid, &mut packets, &mut receipts)
        .unwrap();
    let p = engine.bot_registry.bots[&id]
        .target
        .runtime
        .unwrap()
        .position;
    assert!(
        (p.x - 22.8).abs() < 0.01 && (p.y - 1.5).abs() < 0.05,
        "{p:?}"
    );
    assert_eq!(packets, [(id, delta(&engine, id, mid, 12, [1, 2, 3]))]);
    // The snapshot a newcomer gets shows it on the ladder too.
    assert_ne!(
        engine.bot_registry.bots[&id]
            .snapshot(mid, engine.wire_profile, false)
            .unwrap(),
        {
            let mut standing = engine.bot_registry.bots[&id].clone();
            standing.climb = None;
            standing.snapshot(mid, engine.wire_profile, false).unwrap()
        }
    );
    // Off the ladder: standing (state 1) on the platform, plan on from there.
    packets.clear();
    let end = start + climb.duration();
    engine
        .tick_bot_climb(id, end, &mut packets, &mut receipts)
        .unwrap();
    let bot = &engine.bot_registry.bots[&id];
    assert!(bot.climb.is_none());
    assert!(bot.task.ladder.is_none());
    let runtime = bot.target.runtime.unwrap();
    // Its body is placed at the head; physics grounds it on its next step,
    // as it does any new life.
    let motion = runtime.physics_motion.unwrap();
    assert_eq!(motion.position, [25., 3., 10.]);
    assert_eq!(runtime.position, link().head);
    assert_eq!(packets, [(id, delta(&engine, id, end, 1, [0; 3]))]);
    assert_eq!(receipts.last().unwrap()["op"], "bot_ladder_climbed");
    assert_eq!(receipts.last().unwrap()["direction"], "up");
    assert_eq!(receipts.last().unwrap()["placed"], true);
    let body = engine.bot_movement_body();
    let terrain =
        bot_physics::WorldTerrain::new(engine.collision_world.as_ref(), "synthetic_arena").unwrap();
    let settled = terrain.advance(motion, [0.; 3], 0.25, body).unwrap();
    assert!(
        settled.grounded && (settled.position[1] - 3.).abs() < 0.1,
        "{settled:?}"
    );
}

#[test]
fn a_bot_killed_on_a_ladder_leaves_it_and_an_unknown_ladder_is_not_mounted() {
    let (mut engine, id) = climber();
    let hop = Hop {
        link: 7,
        direction: Direction::Up,
        entry: link().foot,
    };
    assert!(!engine.start_bot_climb(id, Hop { link: 99, ..hop }, Duration::ZERO));
    assert!(engine.bot_registry.bots[&id].climb.is_none());
    assert!(engine.start_bot_climb(id, hop, Duration::ZERO));
    engine.bot_registry.bots.get_mut(&id).unwrap().health = 0;
    let (mut packets, mut receipts) = (Vec::new(), Vec::new());
    engine
        .tick_bot_climb(id, Duration::from_secs(1), &mut packets, &mut receipts)
        .unwrap();
    assert!(engine.bot_registry.bots[&id].climb.is_none());
    assert!(packets.is_empty() && receipts.is_empty());
    // A dead bot does not mount.
    assert!(!engine.start_bot_climb(id, hop, Duration::from_secs(2)));
}

#[test]
fn a_population_carries_its_ladders_only_onto_a_navmesh_they_stand_on() {
    let base = crate::bot_registry::identity_tests::engine("Synthetic Ladder Install");
    let mut config = base.bot_registry.config.clone().unwrap();
    config.ladder_links = vec![link()];
    let engine = |with_mesh: bool| {
        let (world, mesh) = islands();
        let mut e = crate::bot_registry::identity_tests::engine("Synthetic Ladder Install")
            .with_collision_world(world);
        e.bot_registry = Default::default();
        if with_mesh {
            e.with_navmesh_world(mesh)
        } else {
            e
        }
    };
    assert!(engine(true).with_bot_population(config.clone(), 2).is_ok());
    assert_eq!(
        engine(false).with_bot_population(config.clone(), 2).err(),
        Some("ladder_links_require_navmesh")
    );
    let mut floating = config;
    floating.ladder_links[0].head.y = 6.;
    floating.ladder_links[0].top.y = 6.;
    assert_eq!(
        engine(true).with_bot_population(floating, 2).err(),
        Some("ladder_link_off_navmesh")
    );
}
