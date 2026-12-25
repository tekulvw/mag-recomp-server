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
fn boxes(parts: &[([f64; 3], [f64; 3])], map: &str) -> CollisionWorld {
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
            "metadata":{"map_name":map,"build":"synthetic","coverage":"provisional",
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
    sequences.synthetic_structure_mesh(
        64,
        Pose::at([20., 0., 10.]),
        boxes(&parts, "synthetic"),
        Some(9),
    );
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

#[test]
fn the_exit_with_the_nearest_free_place_is_used() {
    let scene = floor();
    let structures = bunker(&[]);
    // The preferred exit is crowded for 2 m around, the other for 0.7 m.
    let choice = world(&scene, &structures)
        .choose(&[0, 1], &AUTHORED, None, |p, _| {
            Ok(near(p, AUTHORED[0]) < 2. || near(p, AUTHORED[1]) < 0.7)
        })
        .unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback),
        (1, Some("nearby_search"))
    );
    assert!((0.7..0.8).contains(&near(choice.position, AUTHORED[1])));
}

#[test]
fn a_place_without_room_to_step_away_is_not_used() {
    let scene = floor();
    // Walls 0.4 m from the exit on every side: a body fits, and no more.
    let (x, near, far) = (6.5, 0.4, 0.5);
    let structures = bunker(&[
        ([x - far, 0., -far], [x - near, 3., far]),
        ([x + near, 0., -far], [x + far, 3., far]),
        ([x - far, 0., -far], [x + far, 3., -near]),
        ([x - far, 0., near], [x + far, 3., far]),
    ]);
    let exits = world(&scene, &structures);
    assert!(exits.body_clear(26.5, 0.2, 10., 0.).unwrap());
    assert_eq!(exits.stand_at(26.5, 10., 0.).unwrap(), None);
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
}

/// A slab from 0.5 m to 1.5 m over the hospital: no room to stand anywhere
/// near its exits.
const SLAB: ([f64; 3], [f64; 3]) = ([-14., 0.5, -9.], [14., 1.5, 9.]);
const INSERTION: replication::CharacterPosition = replication::CharacterPosition {
    x: 2.,
    y: 0.,
    z: 3.,
};
const REFUSED: Result<(), &str> = Err("bunker_exit_no_qualified_current_candidate");

#[test]
fn with_no_standing_place_the_occupant_goes_to_the_alternate_insertion() {
    let scene = floor();
    let structures = bunker(&[SLAB]);
    let exits = world(&scene, &structures);
    let choice = exits
        .choose(&[1, 0], &AUTHORED, Some(INSERTION), free)
        .unwrap();
    assert_eq!(
        (choice.candidate, choice.fallback),
        (1, Some("alternate_insertion"))
    );
    let p = choice.position;
    assert_eq!((p.x, p.z), (INSERTION.x, INSERTION.z));
    // On its floor.
    assert!((0. ..0.1).contains(&p.y), "{p:?}");
    // A squad without one stays inside, rather than in the geometry.
    let refused = exits.choose(&[1, 0], &AUTHORED, None, free);
    assert_eq!(refused.map(|_| ()), REFUSED);
}

#[test]
fn a_blocked_insertion_is_replaced_by_a_clear_place_in_the_open_beside_it() {
    let scene = floor();
    // Relative to the structure's centre at (20, 10): a pillar on the
    // insertion, and a wall 0.6 m further on that hides the places behind it.
    let pillar = ([-18.3, 0., -7.3], [-17.7, 3., -6.7]);
    let wall = ([-17.2, 0., -10.], [-17.1, 3., -4.]);
    let structures = bunker(&[SLAB, pillar, wall]);
    let exits = world(&scene, &structures);
    assert_eq!(exits.stand_at(2., 3., 0.).unwrap(), None);
    // No line from inside the pillar is open, so no place beside it counts.
    let p = exits.at_insertion(INSERTION, &free).unwrap();
    assert_eq!(p, None);
    // Beside it instead: the point is clear but too low to stand under.
    let beam = ([-18.3, 1.2, -7.3], [-17.7, 1.6, -6.7]);
    let structures = bunker(&[SLAB, beam, wall]);
    let exits = world(&scene, &structures);
    assert_eq!(exits.stand_at(2., 3., 0.).unwrap(), None);
    let p = exits.at_insertion(INSERTION, &free).unwrap().unwrap();
    let [x, feet, z] = [p.x, p.y, p.z].map(f64::from);
    assert!(exits.body_clear(x, feet, z, 0.).unwrap(), "{p:?}");
    assert!((x - 2.).hypot(z - 3.) <= 3.01, "{p:?}");
    assert!(x < 2.8, "behind the wall: {p:?}");
}

#[test]
fn an_insertion_off_the_map_or_without_a_floor_is_not_used() {
    let scene = floor();
    let structures = bunker(&[SLAB]);
    let exits = world(&scene, &structures);
    for (x, y, z) in [
        // Beside the floor, under it, high above it, and off the map.
        (60., 0., 10.),
        (2., -5., 3.),
        (2., 30., 3.),
        (2047.9, 0., 2047.9),
    ] {
        let insertion = replication::CharacterPosition { x, y, z };
        let choice = exits.choose(&[0], &AUTHORED, Some(insertion), free);
        assert_eq!(choice.map(|_| ()), REFUSED, "{insertion:?}");
    }
    // Partly over the floor, but past the edge of the map.
    assert_eq!(exits.stand_at(-0.2, 3., 0.).unwrap(), None);
    assert!(exits.stand_at(0.2, 3., 0.).unwrap().is_some());
}

#[test]
fn players_at_the_insertion_move_the_exit_and_a_vehicle_on_it_blocks_it() {
    let scene = floor();
    let structures = bunker(&[SLAB]);
    let exits = world(&scene, &structures);
    let at = |p: replication::CharacterPosition| (f64::from(p.x) - 2.).hypot(f64::from(p.z) - 3.);
    // Somebody stands on the point: a place beside it.
    let p = exits
        .at_insertion(INSERTION, &|p, characters| Ok(characters && at(p) < 0.7))
        .unwrap()
        .unwrap();
    assert!((0.7..=3.01).contains(&at(p)), "{p:?}");
    // Players everywhere: the point itself, as for a crowded wave.
    let p = exits
        .at_insertion(INSERTION, &|_, characters| Ok(characters))
        .unwrap()
        .unwrap();
    assert!(at(p) < 0.01, "{p:?}");
    // Vehicles everywhere: nowhere, so nobody is put into one.
    let p = exits.at_insertion(INSERTION, &|_, _| Ok(true)).unwrap();
    assert_eq!(p, None);
}

/// Player 0 (squad 16, defending) in seat 12 of hospital 5 at (20, 0, 10),
/// whose only authored exit is at (22, 0, 10). Its squad's alternate insertion
/// is [`INSERTION`]; the attackers' is much nearer the hospital. `solid` is
/// added to the floor.
fn blocked_hospital(solid: &[([f64; 3], [f64; 3])]) -> Engine<Vec<u8>> {
    let mut engine = crate::structures::domination_bunker_seat_tests::fixture_for_mode(1);
    let squads: Vec<_> = (0..32)
        .map(|i| {
            let (available, faction) = if i < 16 {
                (json!([0, 3]), json!(null))
            } else {
                (json!([1, 2, 4]), json!(0))
            };
            json!({"index":i,"team":i/16,"platoon":i%16/4,"squad":i%4,"faction":faction,
                "default_spawn":available[0],"available":available})
        })
        .collect();
    let at = |index: u16, kind: &str, x: f64, z: f64| json!({"index":index,"token":100+index,"kind":kind,"position":{"x":x,"y":0.,"z":z}});
    let spawns = spawn_catalog::SpawnCatalog::from_json(
        &json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"synthetic hospital exits",
            "active":{"map_name":"hospital_test","squad_index":16,"default_spawn":1,
                "available":[1,2,4]},
            "match_profile":{"game_type":1,"auto_assign_teams":true,"attacking_faction":1,
                "has_bunkers":true,"has_objectives":false,"maximum_points":[111,222]},
            "maps":[{"name":"hospital_test","owner_faction":0,"spawn_count":5,
                "runtime_indices_verified":true,"runtime_indices_basis":"synthetic",
                "squads":squads,"locations":[
                    at(0, "insertion", 38., 2.),
                    at(1, "bunker_passenger", 20., 10.),
                    at(2, "bunker_passenger", 20., 10.),
                    at(3, "alternate", 37., 10.),
                    at(4, "alternate", INSERTION.x.into(), INSERTION.z.into()),
                ]}],
        })
        .to_string(),
    )
    .unwrap();
    engine
        .bunker_world
        .as_mut()
        .unwrap()
        .set_synthetic_hospital_transform(
            5,
            vehicle_exit::BunkerTransform {
                position: replication::CharacterPosition {
                    x: 20.,
                    y: 0.,
                    z: 10.,
                },
                rotation_xyzw: [0., 0., 0., 1.],
            },
        );
    let parts: Vec<_> = std::iter::once(([0., -0.5, 0.], [40., 0., 20.]))
        .chain(solid.iter().copied())
        .collect();
    let scene = boxes(&parts, engine.map_name());
    engine.collision_world = Some(scene);
    engine.dynamic_body_resources = crate::active_ability_engine_tests::configured()
        .with_dynamic_collision_bodies(
            dynamic_collision::Catalog::from_json(
                &crate::synthetic_dynamic_collision::fixture().to_string(),
            )
            .unwrap(),
            crate::dynamic_collision_runtime::RuntimeBindings {
                character_template: "invented-character".into(),
                vehicles: Vec::new(),
            },
        )
        .unwrap()
        .dynamic_body_resources;
    let actor = engine.active.as_mut().unwrap();
    actor.squad_catalog = std::sync::Arc::new(spawns.for_squad(16).unwrap());
    actor.mounted_bunker = Some(5);
    actor.mounted_seat = Some(12);
    engine.spawn_catalog = Some(spawns);
    engine
}

/// [`SLAB`] in world coordinates.
const WORLD_SLAB: ([f64; 3], [f64; 3]) = ([6., 0.5, 1.], [34., 1.5, 19.]);

/// The occupant asks to leave; returns the recorded event.
fn leave(engine: &mut Engine<Vec<u8>>) -> Value {
    let mut wire = 0x0217u16.to_be_bytes().to_vec();
    for word in [0x0d00_0005u32, 12, 0x0380_0000, 90] {
        wire.extend(word.to_be_bytes());
    }
    crate::spawn_progression::dispatch(engine, &wire, 1000).unwrap();
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["op"] == "event")
        .unwrap()
}

#[test]
fn a_boxed_in_hospital_sends_its_occupant_to_its_own_squads_insertion_alive() {
    let mut engine = blocked_hospital(&[WORLD_SLAB]);
    let event = leave(&mut engine);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.life.is_alive());
    assert_eq!(actor.mounted_seat, None, "{event}");
    let feet = actor.tracking.sample.unwrap().position;
    // Not the attackers' insertion, which is nearer.
    assert_eq!((feet.x, feet.z), (INSERTION.x, INSERTION.z));
    assert!((0. ..0.1).contains(&feet.y), "{feet:?}");
    let exit = &event["decoded"]["exit"];
    assert_eq!(exit["fallback"], json!("alternate_insertion"));
    assert_eq!(exit["bunker_index"], json!(5));
    assert_eq!(exit["map"], json!("hospital_test"));
}

#[test]
fn an_occupant_stays_inside_when_its_squads_insertion_is_blocked_too() {
    let buried = ([0., 0.5, 0.], [5.9, 1.5, 7.]);
    let mut engine = blocked_hospital(&[WORLD_SLAB, buried]);
    let event = leave(&mut engine);
    assert_eq!(
        event["gameplay_denial"],
        json!("bunker_exit_no_qualified_current_candidate")
    );
    assert_eq!(event["decoded"]["exit"], json!(null));
    assert_eq!(engine.active.as_ref().unwrap().mounted_seat, Some(12));
}

#[test]
fn a_body_stays_at_its_boxed_in_hospital() {
    let engine = blocked_hospital(&[WORLD_SLAB]);
    let exit = engine
        .seated_death_exit(engine.active.as_ref().unwrap())
        .unwrap();
    assert_eq!((exit.position.x, exit.position.z), (22., 10.));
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
