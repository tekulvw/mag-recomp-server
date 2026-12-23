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

fn free(_: replication::CharacterPosition) -> Result<bool, &'static str> {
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

#[test]
fn a_walled_in_exit_is_moved_to_a_nearby_clear_place() {
    let scene = floor();
    // A 3 m pillar slightly narrower than a body stands on each exit.
    let structures = bunker(&[
        ([6.2, 0., -0.3], [6.8, 3., 0.3]),
        ([-6.8, 0., -0.3], [-6.2, 3., 0.3]),
    ]);
    let exits = world(&scene, &structures);
    assert_eq!(exits.stand_at(26.5, 10., 0.).unwrap(), None);
    let choice = exits.choose(&[0, 1], &AUTHORED, None, free).unwrap();
    assert_eq!(choice.fallback, Some("nearby_search"));
    let p = choice.position;
    let [x, z] = [f64::from(p.x), f64::from(p.z)];
    assert!(exits.body_clear(x, f64::from(p.y), z, 0.).unwrap());
    assert!((x - 26.5).hypot(z - 10.) <= 3.01, "{p:?}");
}

#[test]
fn other_bodies_move_the_exit_and_never_keep_the_occupant_inside() {
    let scene = floor();
    let structures = bunker(&[]);
    let exits = world(&scene, &structures);
    // A body on the preferred exit: the other authored exit is used.
    let near_first = |p: replication::CharacterPosition| Ok((f64::from(p.x) - 26.5).abs() < 0.7);
    let choice = exits.choose(&[0, 1], &AUTHORED, None, near_first).unwrap();
    assert_eq!((choice.candidate, choice.fallback), (1, None));
    // Bodies everywhere: the best clear standing point anyway.
    let choice = exits
        .choose(&[0, 1], &AUTHORED, None, |_| Ok(true))
        .unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback),
        (0, Some("occupied_point"))
    );
    assert!(choice.position.y > 0.15);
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
