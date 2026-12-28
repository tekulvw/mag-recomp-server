// SYNTHETIC: every floor, structure and exit point here is authored in code;
// no game catalogs or captures.
use super::*;
use crate::collision::{CollisionLimits, CollisionWorld};
use crate::domination_structural_world::SequenceCollisionState;
use crate::dynamic_collision::Pose;

/// A flat floor at y = 0 over x 0..40, z 0..20.
fn floor() -> CollisionWorld {
    CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":"synthetic","build":"synthetic","coverage":"provisional",
                "provenance":["synthetic"],"unknowns":["Not a game map"]},
            "instances":[{"id":"floor",
                "vertices_xyz":[[0.,0.,0.],[40.,0.,0.],[40.,0.,20.],[0.,0.,20.]],
                "triangles":[[0,2,1],[0,3,2]]}]
        })
        .to_string()
        .as_bytes(),
        CollisionLimits::default(),
    )
    .unwrap()
}

/// Axis-aligned solid boxes (min, max), local to the structure's pose.
fn boxes(parts: &[([f64; 3], [f64; 3])]) -> CollisionWorld {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for (lo, hi) in parts {
        let n = vertices.len() as u32;
        for k in 0..8 {
            vertices.push([
                if k & 1 == 0 { lo[0] } else { hi[0] },
                if k & 2 == 0 { lo[1] } else { hi[1] },
                if k & 4 == 0 { lo[2] } else { hi[2] },
            ]);
        }
        for f in [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ] {
            triangles.push([n + f[0], n + f[1], n + f[2]]);
            triangles.push([n + f[0], n + f[2], n + f[3]]);
        }
    }
    CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":"synthetic","build":"synthetic","coverage":"provisional",
                "provenance":["synthetic"],"unknowns":[]},
            "instances":[{"id":"structure","vertices_xyz":vertices,"triangles":triangles}]
        })
        .to_string()
        .as_bytes(),
        CollisionLimits::default(),
    )
    .unwrap()
}

/// A hospital structure centred on (20, 0, 10): a 3 m high core and a 0.15 m
/// high apron reaching 8 m out, like a bunker whose floor its exits stand on.
fn bunker(extra: &[([f64; 3], [f64; 3])]) -> SequenceCollisionState {
    let mut parts = vec![
        ([-3., 0., -3.], [3., 3., 3.]),
        ([-8., 0., -8.], [8., 0.15, 8.]),
    ];
    parts.extend_from_slice(extra);
    let mut sequences = SequenceCollisionState::default();
    sequences.synthetic_structure_mesh(64, Pose::at([20., 0., 10.]), boxes(&parts), Some(9));
    sequences
}

/// Authored exits 6.5 m either side of the core, at the floor height under
/// the apron (as the source data places them).
const AUTHORED: [[f64; 3]; 2] = [[26.5, 0., 10.], [13.5, 0., 10.]];

fn world<'a>(scene: &'a CollisionWorld, structures: &'a SequenceCollisionState) -> ExitWorld<'a> {
    ExitWorld {
        scene,
        structures: Some(structures),
        acquisition: None,
    }
}

/// Where the squad starts on foot, clear of the bunker.
const INSERTION: replication::CharacterPosition = replication::CharacterPosition {
    x: 2.,
    y: 0.,
    z: 3.,
};

fn free(_: replication::CharacterPosition, _: bool) -> Result<bool, &'static str> {
    Ok(false)
}

#[test]
fn an_exit_inside_the_bunkers_own_floor_steps_up_onto_it() {
    let scene = floor();
    let structures = bunker(&[]);
    // The previous check: the standing box at the authored height cuts the apron.
    let [x, y, z] = AUTHORED[0];
    let mut budget = 1_000_000;
    assert!(
        structures
            .positive_box_hit([x, y + 0.9, z], [0.35, 0.9, 0.35], &mut budget)
            .unwrap()
    );
    let choice = world(&scene, &structures)
        .choose(&[0, 1], &AUTHORED, None, free)
        .unwrap();
    assert_eq!((choice.candidate, choice.fallback), (0, None));
    let p = choice.position;
    assert_eq!((p.x, p.z), (26.5, 10.));
    // Feet just above the 0.15 m apron, never inside it.
    assert!(p.y > 0.15 && p.y < 0.25, "{p:?}");
}

#[test]
fn feet_clear_a_lip_under_the_edge_of_the_footprint() {
    let scene = floor();
    let structures = bunker(&[]);
    // 0.2 m past the apron's edge: the centre is over the floor, one side of
    // the body over the apron.
    let p = world(&scene, &structures)
        .stand_at(28.2, 10., 0.)
        .unwrap()
        .unwrap();
    assert!(p.y > 0.15 && p.y < 0.25, "{p:?}");
}

#[test]
fn a_small_step_is_preferred_over_a_high_landing() {
    let scene = floor();
    // A 0.7 m block under the preferred exit: standable, but a high landing.
    let structures = bunker(&[([5.5, 0., -1.], [7.5, 0.7, 1.])]);
    let choice = world(&scene, &structures)
        .choose(&[0, 1], &AUTHORED, None, free)
        .unwrap();
    assert_eq!((choice.candidate, choice.fallback), (1, None));
    assert!(choice.position.y < 0.3, "{:?}", choice.position);
    // With only the high landing available it is still used.
    let choice = world(&scene, &structures)
        .choose(&[0], &AUTHORED, None, free)
        .unwrap();
    assert_eq!((choice.candidate, choice.fallback), (0, None));
    assert!(choice.position.y > 0.7, "{:?}", choice.position);
}

/// With every exit walled in, nothing shows which places nearby are outside.
#[test]
fn places_near_exits_that_are_all_walled_in_are_not_used() {
    let scene = floor();
    // A 3 m pillar slightly narrower than a body stands on each exit.
    let pillar = |x: f64| ([x - 0.3, 0., -0.3], [x + 0.3, 3., 0.3]);
    let structures = bunker(&[pillar(6.5), pillar(-6.5)]);
    let exits = world(&scene, &structures);
    assert_eq!(exits.stand_at(26.5, 10., 0.).unwrap(), None);
    assert!(exits.stand_at(28., 10., 0.).unwrap().is_some());
    let choice = exits
        .choose(&[0, 1], &AUTHORED, Some(INSERTION), free)
        .unwrap();
    assert_eq!(choice.fallback, Some("alternate_insertion"));
    // Beside one that is clear, places nearby are used.
    let structures = bunker(&[pillar(6.5)]);
    let choice = world(&scene, &structures)
        .choose(&[0, 1], &AUTHORED, Some(INSERTION), |p, _| {
            Ok(near(p, AUTHORED[1]) < 0.7)
        })
        .unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback),
        (1, Some("nearby_search"))
    );
}

#[test]
fn a_nearby_place_is_never_inside_the_bunker_or_behind_a_wall() {
    let scene = floor();
    let structures = bunker(&[]);
    let exits = world(&scene, &structures);
    // 2.2 m from the core, which is hollow and has room to stand.
    let exit = [[25.2, 0., 10.]];
    assert!(exits.stand_at(22.19, 10., 0.).unwrap().is_some());
    let choice = exits
        .choose(&[0], &exit, Some(INSERTION), |p, characters| {
            Ok(characters && p.x > 23.)
        })
        .unwrap();
    assert_eq!(choice.fallback, Some("occupied_point"));
    assert_eq!((choice.position.x, choice.position.z), (25.1875, 10.));
    // A free place on the far side of a thin wall, 1 m from the exit.
    let structures = bunker(&[([6., 0., -8.], [6.1, 3., 8.])]);
    let choice = world(&scene, &structures)
        .choose(&[0], &exit, Some(INSERTION), |p, characters| {
            Ok(characters && (23. ..26.).contains(&p.x))
        })
        .unwrap();
    assert_eq!(choice.fallback, Some("occupied_point"));
}

/// Horizontal distance.
fn near(p: replication::CharacterPosition, [x, _, z]: [f64; 3]) -> f64 {
    (f64::from(p.x) - x).hypot(f64::from(p.z) - z)
}

#[test]
fn other_bodies_move_the_exit_and_never_keep_the_occupant_inside() {
    let scene = floor();
    let structures = bunker(&[]);
    let exits = world(&scene, &structures);
    // A body on the preferred exit: the other authored exit is used.
    let near_first = |p: replication::CharacterPosition, _| Ok((f64::from(p.x) - 26.5).abs() < 0.7);
    let choice = exits.choose(&[0, 1], &AUTHORED, None, near_first).unwrap();
    assert_eq!((choice.candidate, choice.fallback), (1, None));
    // Players everywhere: the best clear standing point anyway.
    let players = |_, characters| Ok(characters);
    let choice = exits.choose(&[0, 1], &AUTHORED, None, players).unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback),
        (0, Some("occupied_point"))
    );
    assert!(choice.position.y > 0.15);
    // Never into a vehicle: the other exit, or else the insertion.
    let across_first = |p: replication::CharacterPosition, characters| {
        Ok(characters || near(p, AUTHORED[0]) < 0.7)
    };
    let choice = exits
        .choose(&[0, 1], &AUTHORED, None, across_first)
        .unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback),
        (1, Some("occupied_point"))
    );
    let across_both =
        |p, characters| {
            Ok(near(p, [2., 0., 3.]) > 4.
                && (characters || AUTHORED.iter().any(|e| near(p, *e) < 0.7)))
        };
    let choice = exits
        .choose(&[0, 1], &AUTHORED, Some(INSERTION), across_both)
        .unwrap();
    assert_eq!(choice.fallback, Some("alternate_insertion"));
    // A squad without one still gets out, at a point clear of anything solid.
    let choice = exits.choose(&[0, 1], &AUTHORED, None, across_both).unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback),
        (0, Some("occupied_point"))
    );
}

#[test]
fn with_no_standing_place_the_occupant_goes_to_the_alternate_insertion() {
    let scene = floor();
    // A slab from 0.5 m to 1.5 m over the whole area: no room to stand
    // anywhere near the exits.
    let structures = bunker(&[([-14., 0.5, -9.], [14., 1.5, 9.])]);
    let exits = world(&scene, &structures);
    let alternate = replication::CharacterPosition {
        x: 2.,
        y: 0.,
        z: 3.,
    };
    let choice = exits
        .choose(&[1, 0], &AUTHORED, Some(alternate), free)
        .unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback, choice.position),
        (1, Some("alternate_insertion"), alternate)
    );
    let choice = exits.choose(&[1, 0], &AUTHORED, None, free).unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback),
        (1, Some("unqualified_authored_point"))
    );
}

#[test]
fn the_exit_record_names_the_point_lift_and_fallback() {
    let exit = QualifiedBunkerExit {
        exit: vehicle_exit::BunkerExit {
            candidate_index: 4,
            position: replication::CharacterPosition {
                x: 1.,
                y: 2.,
                z: 3.,
            },
            packed_yaw: 0,
        },
        lift_m: 0.25,
        fallback: Some("nearby_search"),
    };
    assert_eq!(
        exit.audit(),
        json!({"candidate_index":4,"position":[1.,2.,3.],"lift_m":0.25,
            "fallback":"nearby_search"})
    );
}

/// A vehicle whose origin is 1 m above the floor at (35, 10), with one exit
/// point 2 m along +x.
const VEHICLE: [f64; 3] = [35., 1., 10.];
const VEHICLE_EXITS: [[f64; 3]; 1] = [[2., -1., 0.]];

#[test]
fn a_place_beside_a_vehicle_has_nobody_on_it() {
    let scene = floor();
    let structures = bunker(&[]);
    let exits = world(&scene, &structures);
    let beside = |occupied: &dyn Fn(f64) -> bool| {
        crate::ground_exits::beside(&exits, VEHICLE, &VEHICLE_EXITS, &|p, characters| {
            Ok(characters && occupied(near(p, [37., 0., 10.])))
        })
        .unwrap()
        .map(|(_, p)| near(p, [37., 0., 10.]))
    };
    assert_eq!(beside(&|_| false), Some(0.));
    let moved = beside(&|from_exit| from_exit < 1.).unwrap();
    assert!((1. ..=3.01).contains(&moved), "{moved}");
    assert_eq!(beside(&|_| true), None);
}

#[test]
fn a_rise_in_the_ground_does_not_hide_a_place_beside_a_vehicle() {
    let scene = floor();
    // 0.5 m from the vehicle's origin, across its whole side.
    let across = |low, high| bunker(&[([15.5, low, -9.], [15.6, high, 9.])]);
    let find = |structures: &SequenceCollisionState| {
        let exits = world(&scene, structures);
        let place = crate::ground_exits::beside(&exits, VEHICLE, &VEHICLE_EXITS, &free).unwrap();
        place.map(|(_, p)| (p.x, p.z))
    };
    // Over the line to the origin, but not to 1 m above it.
    assert_eq!(find(&across(0., 1.2)), Some((37., 10.)));
    // The other way round, as under a branch.
    assert_eq!(find(&across(1.3, 3.)), Some((37., 10.)));
    assert_ne!(find(&across(0., 3.)), Some((37., 10.)));
}

#[test]
fn a_place_beside_a_vehicle_that_cannot_be_examined_costs_no_other() {
    let scene = floor();
    let world = ExitWorld {
        scene: &scene,
        structures: None,
        acquisition: None,
    };
    let (pose, offsets) = ([20., 0., 10.], [[2.5, 0., 0.], [-2.5, 0., 0.]]);
    let all = |occupied: &dyn Fn(replication::CharacterPosition) -> Result<bool, &'static str>| {
        let occupied = |at: replication::CharacterPosition, _: bool| occupied(at);
        ground_exits::all_beside(&world, pose, &offsets, &|_| true, &occupied, 6)
    };
    let free = all(&|_| Ok(false)).unwrap();
    assert_eq!(free.len(), 6);
    let bad = free[3].1;
    let found = all(&|at| if at == bad { Err("unclear") } else { Ok(false) }).unwrap();
    assert_eq!((found.len(), &found[..3]), (6, &free[..3]));
    assert!(found.iter().all(|(_, at)| *at != bad));
    // With no place at all it is said why.
    assert_eq!(all(&|_| Err("unclear")), Err("unclear"));
    // Somebody who gets out is refused as before.
    let first = |at: replication::CharacterPosition, _: bool| {
        if at == free[0].1 {
            Err("unclear")
        } else {
            Ok(false)
        }
    };
    assert_eq!(
        ground_exits::beside(&world, pose, &offsets, &first),
        Err("unclear")
    );
}
