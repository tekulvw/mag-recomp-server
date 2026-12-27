//! SYNTHETIC transforms and offsets; no map catalog values or captured expectations.
use mag_gameplay::{
    replication::{CharacterPosition, CharacterRespawn},
    vehicle_exit::{BunkerExitPolicy, BunkerTransform, ExitCandidate},
};
fn policy() -> BunkerExitPolicy {
    BunkerExitPolicy {
        transform: BunkerTransform {
            position: CharacterPosition {
                x: 20.,
                y: 10.,
                z: 30.,
            },
            rotation_xyzw: [0., 0., 0., 1.],
        },
        candidates: vec![
            ExitCandidate {
                ranking_offset: [-2., 0., 0.],
                position_offset: [-3., -1., 0.],
            },
            ExitCandidate {
                ranking_offset: [2., 0., 0.],
                position_offset: [3., -1., 0.],
            },
        ],
    }
}
#[test]
fn explicit_candidates_choose_camera_facing_without_map_defaults() {
    let policy = policy();
    // 90 degrees looks along +x and 270 along -x.
    let left = policy.exit(270).unwrap();
    let right = policy.exit(90).unwrap();
    assert_eq!((left.candidate_index, right.candidate_index), (0, 1));
    assert_eq!(
        (left.position.x, left.position.y, left.position.z),
        (17., 9., 30.)
    );
    assert_eq!(
        (right.position.x, right.position.y, right.position.z),
        (23., 9., 30.)
    );
    assert_eq!((left.packed_yaw, right.packed_yaw), (768, 256));
    let fallback = policy.exit(u32::MAX).unwrap();
    assert_eq!(fallback.candidate_index, 0);
    assert_eq!(fallback.packed_yaw, 0);
}
/// A bunker whose gun faces 20 degrees, with an exit on each side of the
/// gunner. The camera angle grows to the left: +x is on the left of +z.
#[test]
fn a_gunner_leaves_on_the_side_it_turned_to() {
    let mut policy = policy();
    let half = 10_f32.to_radians();
    policy.transform.rotation_xyzw = [0., half.sin(), 0., half.cos()];
    let [right, left] = [policy.candidates[0], policy.candidates[1]];
    for candidates in [[right, left], [left, right]] {
        policy.candidates = candidates.to_vec();
        // Slightly to each side, as measured in the game, then 60 degrees.
        for (camera, side) in [(357, right), (27, left), (320, right), (80, left)] {
            let exit = policy.exit(camera).unwrap();
            assert_eq!(
                policy.candidates[exit.candidate_index].position_offset, side.position_offset,
                "camera {camera}"
            );
            // The player goes on looking where the camera looked.
            assert_eq!(u32::from(exit.packed_yaw), camera * 1024 / 360);
        }
    }
}
#[test]
fn the_earlier_of_two_equally_near_exits_is_chosen() {
    let mut policy = policy();
    for camera in [0, 180, 360] {
        assert_eq!(policy.exit(camera).unwrap().candidate_index, 0, "{camera}");
    }
    policy.candidates.reverse();
    for camera in [0, 180, 360] {
        assert_eq!(policy.exit(camera).unwrap().candidate_index, 0, "{camera}");
    }
}
#[test]
fn explicit_transform_rotates_model_offsets_and_rejects_invalid_geometry() {
    let mut policy = policy();
    policy.transform.rotation_xyzw = [
        0.,
        std::f32::consts::FRAC_1_SQRT_2,
        0.,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let exit = policy.exit(u32::MAX).unwrap();
    assert!((exit.position.x - 20.).abs() < 0.0001);
    assert!((exit.position.z - 33.).abs() < 0.0001);
    // The f32 quaternion approximation is truncated by the wire yaw quantizer.
    assert_eq!(exit.packed_yaw, 255);
    policy.transform.rotation_xyzw = [0.; 4];
    assert_eq!(policy.validate(), Err("invalid_bunker_exit_policy"));
    policy.transform.rotation_xyzw = [0., 0., 0., 1.];
    policy.candidates[0].ranking_offset = [0.; 3];
    assert!(policy.exit(0).is_err());
    policy.candidates.clear();
    assert!(policy.exit(0).is_err());
}
#[test]
fn supplied_respawn_position_is_preserved_and_invalid_position_rejected() {
    let point = CharacterPosition {
        x: 24.,
        y: 8.,
        z: 12.,
    };
    let respawn = CharacterRespawn::at_position(17, point);
    assert_eq!(
        (respawn.position.x, respawn.position.y, respawn.position.z),
        (24., 8., 12.)
    );
    assert!(respawn.encode().is_ok());
    let invalid = CharacterPosition {
        x: f32::NAN,
        ..point
    };
    assert!(CharacterRespawn::at_position(17, invalid).encode().is_err());
}
