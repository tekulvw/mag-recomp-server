// SYNTHETIC: every mesh here is authored in code; no game catalogs or captures.
use super::*;

const START: Point = [3., 0., 3.];
const GOAL: Point = [295., 0., 17.];

/// A 300 m by 24 m floor of 2 m cells with a regular pattern of holes. It
/// spans six tiles and yields many small polygons, so a search across it needs
/// more nodes than a deliberately small query pool holds.
fn perforated_strip() -> BakeInput {
    floor(12, |x, z| matches!(x % 5, 2 | 3) && z % 4 == 2)
}

/// A perforated 300 m by 60 m floor split along z = 30 m by a cut that is open
/// only past x = 250 m, so crossing it means walking to the far end and back.
fn split_field() -> BakeInput {
    floor(30, |x, z| {
        (z == 15 && x < 125) || (matches!(x % 5, 2 | 3) && z % 4 == 2)
    })
}

fn floor(rows: i32, hole: impl Fn(i32, i32) -> bool) -> BakeInput {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for x in 0..150 {
        for z in 0..rows {
            if hole(x, z) {
                continue;
            }
            let (x, z) = ((2 * x) as f32, (2 * z) as f32);
            let n = vertices.len() as u32;
            vertices.extend([
                [x, 0., z],
                [x + 2., 0., z],
                [x + 2., 0., z + 2.],
                [x, 0., z + 2.],
            ]);
            triangles.extend([[n, n + 2, n + 1], [n, n + 3, n + 2]]);
        }
    }
    let mut digest = Sha256::new();
    digest.update(b"MAG-NAV-GEOMETRY-v1\0");
    digest.update((vertices.len() as u32).to_le_bytes());
    digest.update((triangles.len() as u32).to_le_bytes());
    for x in vertices.iter().flatten() {
        digest.update(x.to_le_bytes());
    }
    for x in triangles.iter().flatten() {
        digest.update(x.to_le_bytes());
    }
    let (min, max) = ([0., -2., 0.], [300., 6., 2. * rows as f64]);
    BakeInput {
        format: "mag_navmesh_bake_input_v1".into(),
        map_name: "synthetic".into(),
        world_sha256: "0".repeat(64),
        geometry_sha256: format!("{:x}", digest.finalize()),
        bounds: Bounds { min, max },
        physics_regions: vec![crate::collision::PhysicsRegion {
            min,
            max,
            ground_verified: true,
            obstacles_verified: true,
            provenance: vec!["synthetic floor".into()],
        }],
        vertices,
        triangles,
    }
}

fn strip(node_limit: c_int) -> NavMesh {
    static ARTIFACT: std::sync::OnceLock<Artifact> = std::sync::OnceLock::new();
    load(
        ARTIFACT.get_or_init(|| bake(perforated_strip()).unwrap()),
        node_limit,
    )
}

fn field(node_limit: c_int) -> NavMesh {
    static ARTIFACT: std::sync::OnceLock<Artifact> = std::sync::OnceLock::new();
    load(
        ARTIFACT.get_or_init(|| bake(split_field()).unwrap()),
        node_limit,
    )
}

fn load(artifact: &Artifact, node_limit: c_int) -> NavMesh {
    NavMesh::load_artifact(
        artifact.clone(),
        &"0".repeat(64),
        "synthetic",
        false,
        node_limit,
        None,
        false,
    )
    .unwrap()
}

/// A pool that a direct search across the strip exhausts while each staged
/// piece still fits.
const SMALL_POOL: c_int = 1024;

#[test]
fn a_route_needing_more_nodes_than_the_pool_completes_in_stages() {
    let full = strip(QUERY_NODE_LIMIT).route(START, GOAL, 0.5).unwrap();
    assert_eq!(full.status, Status::Complete);
    assert_eq!(full.stages, 0, "the default pool routes the strip directly");
    assert!(
        full.search_nodes > SMALL_POOL as u32,
        "the fixture must need more nodes than the small pool: {}",
        full.search_nodes
    );

    let mesh = strip(SMALL_POOL);
    let staged = mesh.route(START, GOAL, 0.5).unwrap();
    assert_eq!(staged.status, Status::Complete);
    assert!(staged.stages > 1, "{staged:?}");
    assert_eq!(staged.waypoints.first(), Some(&staged.projected_start));
    assert_eq!(staged.waypoints.last(), Some(&staged.projected_goal));
    assert_eq!(staged.projected_goal, full.projected_goal);
    // Pieces join inside locally shortest paths, not at fixed crossing points.
    assert!(
        staged.length_m <= full.length_m * 1.05,
        "staged {} m against direct {} m",
        staged.length_m,
        full.length_m
    );
    let mut unique = staged.corridor_refs.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        staged.corridor_refs.len(),
        "no corridor loops"
    );
    for waypoint in &staged.waypoints {
        assert!(mesh.contains(*waypoint, &staged), "{waypoint:?}");
    }
    let again = mesh.route(START, GOAL, 0.5).unwrap();
    assert_eq!(again.waypoints, staged.waypoints);
    assert_eq!(again.corridor_refs, staged.corridor_refs);
    // The bot follows a bounded prefix of a complete staged route.
    let prefix = staged.bounded_prefix(192.).unwrap();
    assert!(prefix.length_m <= 192.000001);
    assert!(mesh.contains(prefix.projected_goal, &staged));
}

#[test]
fn staged_search_work_is_bounded_by_four_pools() {
    let staged = strip(SMALL_POOL).route(START, GOAL, 0.5).unwrap();
    assert!(staged.search_nodes <= 4 * SMALL_POOL as u32);
    // With a pool too small for any piece the route keeps the direct partial
    // result and reports exhaustion, still within the same hard bound.
    for pool in [8, 24] {
        let route = strip(pool).route(START, GOAL, 0.5).unwrap();
        assert_eq!(route.status, Status::OutOfNodes, "pool {pool}");
        assert!(
            route.search_nodes <= 4 * pool as u32,
            "pool {pool}: {route:?}"
        );
        assert!(!route.corridor_refs.is_empty());
    }
}

#[test]
fn routes_within_the_pool_are_unchanged() {
    let default = strip(QUERY_NODE_LIMIT);
    let small = strip(SMALL_POOL);
    let goal = [30., 0., 21.];
    let a = default.route(START, goal, 0.5).unwrap();
    let b = small.route(START, goal, 0.5).unwrap();
    assert_eq!(a.status, Status::Complete);
    assert_eq!((a.stages, b.stages), (0, 0));
    assert!(b.search_nodes <= SMALL_POOL as u32);
    assert_eq!(a.waypoints, b.waypoints);
    assert_eq!(a.corridor_refs, b.corridor_refs);
    // Direct routes serialize exactly as before staged routing existed.
    let json = serde_json::to_value(&a).unwrap();
    assert!(json.get("stages").is_none() && json.get("search_nodes").is_none());
}

#[test]
fn drop_aware_routes_use_staged_ground_segments() {
    let rules = crate::fall_damage::Rules {
        schema_version: 1,
        source_build: "synthetic".into(),
        application_id: 20231,
        min_height: 10.,
        damage_factor: 1.,
        minimum_damage_exclusive: 0.,
        jump_fall_state: 0,
        damage_type: 5,
        damage_source_type: 1,
    };
    let route = strip(SMALL_POOL)
        .route_with_drops(START, GOAL, 0.5, &rules, 400)
        .unwrap();
    assert_eq!(route.status, Status::Complete);
    assert!(route.stages > 1);
    assert!(route.length_m > 290.);
}

#[test]
fn the_coarse_order_leads_staged_pieces_around_a_long_obstacle() {
    let (start, goal) = ([3., 0., 10.], [3., 0., 50.]);
    let full = field(QUERY_NODE_LIMIT).route(start, goal, 0.5).unwrap();
    assert_eq!(full.status, Status::Complete);
    assert_eq!(full.stages, 0);
    assert!(full.length_m > 490., "{}", full.length_m);
    let pool = 3072;
    assert!(full.search_nodes > pool as u32, "{}", full.search_nodes);
    let mesh = field(pool);
    let staged = mesh.route(start, goal, 0.5).unwrap();
    assert_eq!(staged.status, Status::Complete, "pool {pool}: {staged:?}");
    assert!(staged.stages > 1);
    assert!(staged.search_nodes <= 4 * pool as u32);
    assert!(staged.waypoints.iter().any(|p| p[0] > 250.));
    assert!(
        staged.length_m <= full.length_m * 1.05,
        "staged {} m against direct {} m",
        staged.length_m,
        full.length_m
    );
}

/// A perforated 300 m by 60 m floor cut into six 10 m lanes joined at
/// alternating ends, so a route from the first lane to the last snakes about
/// 1.8 km over far more polygons than a direct search's 1,024-polygon path.
fn serpentine() -> BakeInput {
    floor(30, |x, z| {
        let cut = z % 5 == 4 && z < 29;
        let open = if (z / 5) % 2 == 0 { x >= 145 } else { x < 5 };
        (cut && !open) || (matches!(x % 5, 2 | 3) && z % 4 == 2)
    })
}

#[test]
fn a_staged_route_carries_a_corridor_longer_than_a_direct_search() {
    static ARTIFACT: std::sync::OnceLock<Artifact> = std::sync::OnceLock::new();
    let mesh = load(
        ARTIFACT.get_or_init(|| bake(serpentine()).unwrap()),
        QUERY_NODE_LIMIT,
    );
    let (start, goal) = ([3., 0., 3.], [3., 0., 57.]);
    let route = mesh.route(start, goal, 0.5).unwrap();
    assert_eq!(route.status, Status::Complete, "{route:?}");
    assert!(route.stages > 1, "{}", route.stages);
    assert!(
        route.corridor_refs.len() > 1024,
        "the fixture must need a corridor over 1,024 polygons: {}",
        route.corridor_refs.len()
    );
    assert!(route.corridor_refs.len() <= MAX_ROUTE_CORRIDOR);
    assert!(route.length_m > 1500., "{}", route.length_m);
    for waypoint in &route.waypoints {
        assert!(mesh.contains(*waypoint, &route), "{waypoint:?}");
    }
}

/// `split_field` with placed floors (min, max in xz) at height 0 over its cut.
fn bridged_field(decks: &[([f32; 2], [f32; 2])]) -> Artifact {
    let mut input = split_field();
    for ([x0, z0], [x1, z1]) in decks {
        let n = input.vertices.len() as u32;
        input.vertices.extend([
            [*x0, 0., *z0],
            [*x1, 0., *z0],
            [*x1, 0., *z1],
            [*x0, 0., *z1],
        ]);
        input
            .triangles
            .extend([[n, n + 2, n + 1], [n, n + 3, n + 2]]);
    }
    let mut digest = Sha256::new();
    digest.update(b"MAG-NAV-GEOMETRY-v1\0");
    digest.update((input.vertices.len() as u32).to_le_bytes());
    digest.update((input.triangles.len() as u32).to_le_bytes());
    for x in input.vertices.iter().flatten() {
        digest.update(x.to_le_bytes());
    }
    for x in input.triangles.iter().flatten() {
        digest.update(x.to_le_bytes());
    }
    input.geometry_sha256 = format!("{:x}", digest.finalize());
    let floors = PlacedFloors {
        structures: vec!["objective-1-0-0".into()],
        triangles: 2 * decks.len() as u32,
    };
    bake_with_placed_floors(input, None, Layout::Auto, Some(floors)).unwrap()
}

/// Stand flat slabs (min, max in xz) as one structure of `mesh`.
fn stand_slabs(mesh: &NavMesh, slabs: &[([f64; 2], [f64; 2])]) {
    let (mut vertices, mut triangles) = (Vec::new(), Vec::new());
    for ([x0, z0], [x1, z1]) in slabs {
        let n = vertices.len();
        vertices.extend([
            [*x0, 0., *z0],
            [*x1, 0., *z0],
            [*x1, 0., *z1],
            [*x0, 0., *z1],
        ]);
        triangles.extend([[n, n + 2, n + 1], [n, n + 3, n + 2]]);
    }
    stand(mesh, &vertices, &triangles);
}

/// Stand one structure of this shape on `mesh`.
fn stand(mesh: &NavMesh, vertices: &[Point], triangles: &[[usize; 3]]) {
    let world = crate::collision::CollisionWorld::from_bytes(
        serde_json::json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":"synthetic","build":"synthetic","coverage":"provisional",
                "provenance":["synthetic"],"unknowns":[]},
            "instances":[{"id":"slabs","vertices_xyz":vertices,"triangles":triangles}]
        })
        .to_string()
        .as_bytes(),
        crate::collision::CollisionLimits::default(),
    )
    .unwrap();
    let mut sequences = crate::domination_structural_world::SequenceCollisionState::default();
    let pose = crate::dynamic_collision::Pose::at([0.; 3]);
    sequences.synthetic_structure_mesh(1, pose, world, Some(9));
    let snapshot = crate::bot_structure_collision::StructureObstacles::new(&sequences, 1 | 1 << 9);
    crate::navmesh_structure_gates::install_now(mesh, Some(&Arc::new(snapshot))).unwrap();
}

const ACROSS: (Point, Point) = ([3., 0., 10.], [3., 0., 50.]);

#[test]
fn staged_pieces_go_around_a_missing_placed_bridge() {
    let mesh = load(&bridged_field(&[([8., 29.], [14., 33.])]), 3072);
    let route = mesh.route(ACROSS.0, ACROSS.1, 0.5).unwrap();
    assert_eq!(route.status, Status::Complete, "{route:?}");
    assert!(route.stages > 1, "{}", route.stages);
    assert!(route.length_m > 490., "{}", route.length_m);
}

#[test]
fn staged_pieces_go_around_a_bridge_broken_in_the_middle() {
    let mesh = load(&bridged_field(&[([8., 29.], [14., 33.])]), 3072);
    stand_slabs(&mesh, &[([8., 29.], [14., 30.2]), ([8., 31.8], [14., 33.])]);
    let route = mesh.route(ACROSS.0, ACROSS.1, 0.5).unwrap();
    assert_eq!(route.status, Status::Complete, "{:?}", route.status);
    assert!(route.stages > 1, "{}", route.stages);
    assert!(route.length_m > 490., "{}", route.length_m);
}

#[test]
fn a_staged_route_off_a_broken_bridge_leaves_by_the_side_it_stands_on() {
    let mesh = load(&bridged_field(&[([8., 29.], [14., 33.])]), 3072);
    stand_slabs(&mesh, &[([8., 29.], [14., 30.7]), ([8., 31.8], [14., 33.])]);
    let start = [11., 0., 30.4];
    let route = mesh.route(start, ACROSS.1, 0.5).unwrap();
    assert!(!route.placed_floors.is_empty(), "starts on the deck");
    assert_eq!(route.status, Status::Complete, "{}", route.stages);
    assert!(route.stages > 1, "{}", route.stages);
    assert!(route.length_m > 480., "{}", route.length_m);
}

#[test]
fn staged_pieces_use_whichever_end_of_a_bridge_still_stands() {
    // Two parallel spans joined by a crossbar: one floor with two entries on
    // each bank. Far from the start, so the search has to be staged.
    let spans = [([110., 29.], [114., 33.]), ([118., 29.], [122., 33.])];
    let bar = ([114., 30.2], [118., 31.8]);
    let artifact = bridged_field(&[spans[0], spans[1], bar]);
    let (start, goal) = ([3., 0., 10.], [3., 0., 50.]);
    for standing in &spans {
        let mesh = load(&artifact, 1400);
        let slab = |(a, b): ([f32; 2], [f32; 2])| (a.map(f64::from), b.map(f64::from));
        stand_slabs(&mesh, &[slab(*standing)]);
        let route = mesh.route(start, goal, 0.5).unwrap();
        assert_eq!(route.status, Status::Complete, "{standing:?}");
        assert!(route.stages > 1, "{}", route.stages);
        assert!(route.length_m < 280., "{standing:?}: {}", route.length_m);
    }
}

/// A route from `start` with no limit and one of at most `longest_m`, each
/// with the nodes its search looked at.
fn both(
    mesh: &NavMesh,
    [start, goal]: [Point; 2],
    longest_m: f64,
) -> [(Result<Route, Error>, u32); 2] {
    [None, Some(longest_m)].map(|longest| {
        work::take();
        let route = mesh.route_within(start, goal, 0.5, false, longest);
        (route, work::take())
    })
}

fn same(a: &Route, b: &Route) {
    assert_eq!((a.status, a.length_m), (b.status, b.length_m));
    assert_eq!(a.waypoints, b.waypoints);
    assert_eq!(a.corridor_refs, b.corridor_refs);
}

#[test]
fn a_route_within_the_limit_is_the_one_found_without_it() {
    let mesh = field(QUERY_NODE_LIMIT);
    let (mut within, mut beyond) = (0, 0);
    for n in 0..60 {
        let at = |a: i32, b: i32| {
            [
                f64::from(a % 145) * 2. + 1.,
                0.,
                f64::from(b % 29) * 2. + 1.,
            ]
        };
        let way = [at(37 * n, 11 * n), at(37 * n + 13 * (n % 7), 17 * n + 5)];
        let [(free, _), (limited, _)] = both(&mesh, way, 150.);
        let Some(free) = free.ok().filter(|route| route.status == Status::Complete) else {
            continue;
        };
        if free.length_m <= 150. {
            within += 1;
            same(&free, &limited.unwrap());
        } else {
            beyond += 1;
            assert_eq!(limited.unwrap_err(), Error(TOO_LONG));
        }
        // To the hair on either side of its own length.
        let length = free.length_m;
        same(&free, &both(&mesh, way, length)[1].0.clone().unwrap());
        let shorter = both(&mesh, way, length - 0.001)[1].0.clone();
        assert_eq!(shorter.unwrap_err(), Error(TOO_LONG), "{length}");
    }
    assert!(within > 10 && beyond > 10, "{within} {beyond}");
}

#[test]
fn a_search_ends_once_no_way_is_short_enough() {
    let mesh = field(QUERY_NODE_LIMIT);
    let across = [ACROSS.0, ACROSS.1];
    let [(free, all), (limited, few)] = both(&mesh, across, 150.);
    assert!(free.unwrap().length_m > 490.);
    assert_eq!(limited.unwrap_err(), Error(TOO_LONG));
    assert!(3 * few < all, "{few} of {all} nodes");
    // Looking first costs a route that is found little.
    let near = [START, [100., 0., 21.]];
    let [(free, all), (limited, more)] = both(&mesh, near, 150.);
    same(&free.unwrap(), &limited.unwrap());
    assert!(2 * more < 3 * all, "{more} against {all} nodes");
}

#[test]
fn a_way_round_a_structure_counts_and_ends_the_work_too() {
    // A wall inside the floor, from its edge to 6 m beside the way. The way
    // round is looked for up to 8 m beside a leg, and where the legs' corners are
    // depends on how the machine rounds: farther out it is found on some only.
    let mesh = strip(QUERY_NODE_LIMIT);
    let (x, z) = ([40.5, 40.9], [0., 9.]);
    let corners: Vec<Point> = [0., 3.]
        .into_iter()
        .flat_map(|y| {
            [
                [x[0], y, z[0]],
                [x[1], y, z[0]],
                [x[1], y, z[1]],
                [x[0], y, z[1]],
            ]
        })
        .collect();
    let sides = (0..4).flat_map(|n| {
        let m = (n + 1) % 4;
        [[n, m, m + 4], [n, m + 4, n + 4]]
    });
    stand(&mesh, &corners, &sides.collect::<Vec<_>>());
    let way = [[30., 0., 3.], [52., 0., 3.]];
    let free = mesh.route(way[0], way[1], 0.5).unwrap();
    assert!(free.waypoints.iter().any(|at| at[2] > 9.), "{free:?}");
    let [(_, all), (within, _)] = both(&mesh, way, free.length_m);
    same(&free, &within.unwrap());
    // The corners of the corridor alone would do; the way round the wall does not.
    let [_, (just, _)] = both(&mesh, way, free.length_m - 0.001);
    assert_eq!(just.unwrap_err(), Error(TOO_LONG));
    // Too long without the way round: none is looked for.
    let [_, (limited, few)] = both(&mesh, way, 23.);
    assert_eq!(limited.unwrap_err(), Error(TOO_LONG));
    assert!(2 * few < all, "{few} of {all} nodes");
}
