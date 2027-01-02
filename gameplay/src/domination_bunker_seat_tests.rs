//! Indexed hospital routing through real Engine event planning and recording.
use super::*;
use crate::spawn_progression::dispatch;

pub(crate) fn fixture() -> Engine<Vec<u8>> {
    fixture_for_mode(2)
}

/// SYNTHETIC: two indexed hospitals (5 at point 1, 6 at point 2) for the
/// defending squads of a Domination (2) or Acquisition (1) profile.
pub(crate) fn fixture_for_mode(game_type: u8) -> Engine<Vec<u8>> {
    let mut engine = bunker_team_tests::fixture(1, 1, true);
    engine.wire_profile = engine.wire_profiles.profile(20231).unwrap();
    let squads: Vec<_> = (0..32)
        .map(|i| {
            json!({"index":i,"team":i/16,"platoon":i%16/4,"squad":i%4,
        "faction":if i<16 {None} else {Some(0)},"available":if i<16 {vec![0]} else {vec![1,2]},
        "default_spawn":if i<16 {0} else {1}})
        })
        .collect();
    let spawns=spawn_catalog::SpawnCatalog::from_json(&json!({
        "format":"mag_spawn_catalog","schema_version":1,"source":"synthetic hospital events",
        "active":{"map_name":"hospital_test","squad_index":16,"default_spawn":1,"available":[1,2]},
        "match_profile":{"game_type":game_type,"auto_assign_teams":true,"attacking_faction":1,
            "has_bunkers":true,"has_objectives":false,"maximum_points":[111,222]},
        "maps":[{"name":"hospital_test","owner_faction":0,"spawn_count":3,
            "runtime_indices_verified":true,"runtime_indices_basis":"synthetic",
            "squads":squads,"locations":[
                {"index":0,"token":100,"kind":"insertion","position":{"x":0.,"y":0.,"z":0.}},
                {"index":1,"token":101,"kind":"bunker_passenger","position":{"x":0.,"y":0.,"z":0.}},
                {"index":2,"token":102,"kind":"bunker_passenger","position":{"x":0.,"y":0.,"z":0.}},
            ]}],
    }).to_string()).unwrap();
    let actor = engine.active.as_mut().unwrap();
    actor.squad_catalog = std::sync::Arc::new(spawns.for_squad(16).unwrap());
    actor.wire_profile = engine.wire_profile;
    actor.outbound_sequence = 4;
    actor.tracking.server_position(
        replication::CharacterPosition {
            x: 0.,
            y: 0.,
            z: 0.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        1,
    );
    engine.spawn_catalog = Some(spawns);
    engine.objective_catalog = None;
    engine.objective_world = None;
    engine.match_started = true;
    let world = engine.bunker_world.as_mut().unwrap();
    let mut bunker = world.bunkers.remove(&0).unwrap();
    bunker.repair_points = vec![[0., 0., 0.]];
    bunker.exit = Some(vehicle_exit::BunkerExitPolicy {
        transform: vehicle_exit::BunkerTransform {
            position: replication::CharacterPosition {
                x: 0.,
                y: 0.,
                z: 0.,
            },
            rotation_xyzw: [0., 0., 0., 1.],
        },
        candidates: vec![vehicle_exit::ExitCandidate {
            ranking_offset: [1., 0., 0.],
            position_offset: [2., 0., 0.],
        }],
    });
    bunker.hospital = Some(HospitalAccess {
        mount_radii: vec![2.],
        max_occupancy: 12,
        passenger_seats: 12,
        direct_damage: game_type == 2,
    });
    bunker.spawn = 1;
    world.bunkers.insert(5, bunker.clone());
    bunker.spawn = 2;
    world.bunkers.insert(6, bunker);
    engine
}
/// Move hospital `index`, its mount point and its exit 2 m along +x, to `at`.
pub(crate) fn place_hospital(engine: &mut Engine<Vec<u8>>, index: u16, at: [f32; 3]) {
    let world = engine.bunker_world.as_mut().unwrap();
    let bunker = world.bunkers.get_mut(&index).unwrap();
    bunker.repair_points = vec![at];
    place_exit(engine, index, at);
}
/// Another hospital like `like`, with a turret of its own, standing `at`.
pub(crate) fn add_hospital(engine: &mut Engine<Vec<u8>>, like: u16, index: u16, at: [f32; 3]) {
    let world = engine.bunker_world.as_mut().unwrap();
    let bunker = world.bunkers[&like].clone();
    world.bunkers.insert(index, bunker);
    let turret = world.hospital_turrets[&like].clone();
    world.hospital_turrets.insert(index, turret);
    place_hospital(engine, index, at);
}
/// No hospital but `index`, which belongs to `side`: its team and faction.
pub(crate) fn only_hospital(engine: &mut Engine<Vec<u8>>, index: u16, side: (u8, u8)) {
    let world = engine.bunker_world.as_mut().unwrap();
    world.bunkers.retain(|&other, _| other == index);
    world.hospital_turrets.retain(|&other, _| other == index);
    let bunker = world.bunkers.get_mut(&index).unwrap();
    (bunker.team, bunker.faction) = side;
}
/// Its authored exits only, relative to `at`.
pub(crate) fn place_exit(engine: &mut Engine<Vec<u8>>, index: u16, [x, y, z]: [f32; 3]) {
    let world = engine.bunker_world.as_mut().unwrap();
    let exit = &mut world.bunkers.get_mut(&index).unwrap().exit;
    exit.as_mut().unwrap().transform.position = replication::CharacterPosition { x, y, z };
}
/// Its exits at `exits`, relative to where it stands.
pub(crate) fn place_exits(engine: &mut Engine<Vec<u8>>, index: u16, exits: &[[f32; 3]]) {
    let world = engine.bunker_world.as_mut().unwrap();
    let policy = &mut world.bunkers.get_mut(&index).unwrap().exit;
    let candidates = &mut policy.as_mut().unwrap().candidates;
    let first = candidates[0];
    candidates.clear();
    candidates.extend(
        exits
            .iter()
            .map(|&position_offset| crate::vehicle_exit::ExitCandidate {
                position_offset,
                ..first
            }),
    );
}
/// Hospital `index` in action again after [`destroy_hospital`].
pub(crate) fn rebuild_hospital(engine: &mut Engine<Vec<u8>>, index: u16) {
    let world = engine.bunker_world.as_mut().unwrap();
    world.bunkers.get_mut(&index).unwrap().vehicle_state = VehicleState::Operational;
}
/// Hospital `index` with no health left, as the last hit on it leaves it.
pub(crate) fn empty_health(engine: &mut Engine<Vec<u8>>, index: u16, attacker: u32) {
    let world = engine.bunker_world.as_mut().unwrap();
    let bunker = world.bunkers.get_mut(&index).unwrap();
    bunker.health.damage(10_000.).unwrap();
    bunker.damage.last_attacker = attacker;
}
/// Hospital `index` destroyed, as its objective cycle leaves it.
pub(crate) fn destroy_hospital(engine: &mut Engine<Vec<u8>>, index: u16) {
    let world = engine.bunker_world.as_mut().unwrap();
    world.bunkers.get_mut(&index).unwrap().vehicle_state = VehicleState::Destroyed;
}
fn mount(engine: &mut Engine<Vec<u8>>, index: u16, seat: u32) -> Vec<OutboundMessage> {
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    wire.extend((0x0d00_0000 | u32::from(index)).to_be_bytes());
    wire.extend(seat.to_be_bytes());
    wire.extend(0x0380_0000u32.to_be_bytes());
    dispatch(engine, &wire, 1000).unwrap()
}
fn peer(engine: &mut Engine<Vec<u8>>, index: u16, seat: u8) {
    let mut actor = fixture().active.take().unwrap();
    actor.reservation.id = "synthetic-hospital-peer".into();
    actor.reservation.player = 1;
    actor.mounted_bunker = Some(index);
    actor.mounted_seat = Some(seat);
    engine.peers.insert(actor.reservation.id.clone(), actor);
}
#[test]
fn same_passenger_seat_is_independent_between_hospitals_and_replays_once() {
    let mut engine = fixture();
    peer(&mut engine, 5, 12);
    assert!(mount(&mut engine, 5, 12).is_empty());
    let mounted = mount(&mut engine, 6, 12);
    assert!(!mounted.is_empty());
    assert_eq!(engine.active.as_ref().unwrap().mounted_bunker, Some(6));
    assert_eq!(engine.active.as_ref().unwrap().mounted_seat, Some(12));
    assert_eq!(
        engine
            .active
            .as_ref()
            .unwrap()
            .owner_fields
            .state
            .unwrap()
            .user_data,
        [13, 6, 12]
    );
    let replay = mount(&mut engine, 6, 12);
    assert_eq!(mounted[0].payload_hex, replay[0].payload_hex);
    assert_eq!(engine.active.as_ref().unwrap().seat_transitions.len(), 1);
    assert_eq!(engine.bunker_ownership_after(5, u16::MAX, None).owner, 1);
    assert_eq!(engine.bunker_ownership_after(6, u16::MAX, None).owner, 0);
    assert!(engine.alpha_owner().is_none());
}
#[test]
fn source_hospital_mount_preserves_side_health_range_and_supported_seat_guards() {
    for guard in [
        "side",
        "dead",
        "disabled",
        "range",
        "uncreated",
        "gunner",
        "seat",
    ] {
        let mut engine = fixture();
        let actor = engine.active.as_mut().unwrap();
        match guard {
            "side" => actor.reservation.character.faction = 1,
            "dead" => actor.life = CharacterLife::AwaitingRespawn { generation: 1 },
            "range" => actor.tracking.server_position(
                replication::CharacterPosition {
                    x: 99.,
                    y: 0.,
                    z: 0.,
                },
                player_tracking::PositionOrigin::ServerSpawn,
                1,
            ),
            "uncreated" => actor.emplacement_creation = None,
            "disabled" => {
                engine
                    .bunker_world
                    .as_mut()
                    .unwrap()
                    .bunkers
                    .get_mut(&5)
                    .unwrap()
                    .vehicle_state = replication::VehicleState::Destroyed
            }
            _ => (),
        }
        let seat = if guard == "gunner" {
            0
        } else if guard == "seat" {
            13
        } else {
            12
        };
        assert!(mount(&mut engine, 5, seat).is_empty(), "{guard}");
        assert!(
            engine.active.as_ref().unwrap().mounted_seat.is_none(),
            "{guard}"
        );
    }
}

/// Ask for a passenger seat of hospital 5, whose mount point (radius 2 m) is
/// `mount_above_feet` over the player's feet and `beside` metres to the side.
fn board_from(game_type: u8, beside: f32, mount_above_feet: f32) -> Result<(), String> {
    let mut engine = fixture_for_mode(game_type);
    let world = engine.bunker_world.as_mut().unwrap();
    world.bunkers.get_mut(&5).unwrap().repair_points = vec![[40., 10., -7.]];
    engine.active.as_mut().unwrap().tracking.server_position(
        replication::CharacterPosition {
            x: 40. + beside,
            y: 10. - mount_above_feet,
            z: -7.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        1,
    );
    let logged = engine.writer.len();
    let sent = !mount(&mut engine, 5, 12).is_empty();
    assert_eq!(
        engine.active.as_ref().unwrap().mounted_seat,
        sent.then_some(12)
    );
    if sent {
        return Ok(());
    }
    let row = String::from_utf8(engine.writer[logged..].to_vec()).unwrap();
    let row: Value = serde_json::from_str(row.lines().next().unwrap()).unwrap();
    Err(row["gameplay_denial"].as_str().unwrap().into())
}
const OUT_OF_RANGE: &str = "bunker_mount_position_unavailable_or_out_of_range";

/// Places a real 2.12 client showed the boarding prompt from, all at mount
/// points with a radius of 2 m: how far beside the point, and how far the point
/// was above the feet.
const PROMPT_SEEN: [(f32, f32); 7] = [
    (1.77, 1.01),
    // Towards the point: where the prompt appeared, and closer.
    (2.38, 2.00),
    (2.07, 1.97),
    (2.38, 1.97),
    (0.58, 1.97),
    // Along the bunker's wall, and facing it.
    (2.0, 1.89),
    (1.9, 1.89),
];

#[test]
fn a_player_boards_wherever_a_client_showed_the_prompt() {
    for game_type in [1, 2] {
        for (beside, mount_above_feet) in PROMPT_SEEN {
            assert_eq!(
                board_from(game_type, beside, mount_above_feet),
                Ok(()),
                "{beside} m beside, {mount_above_feet} m below"
            );
        }
    }
}

#[test]
fn boarding_reaches_a_metre_past_the_radius_of_the_mount_point() {
    for game_type in [1, 2] {
        for mount_above_feet in [0.02, 0.5, 1.01, 1.89, 2.0, 2.68] {
            let at = |beside| board_from(game_type, beside, mount_above_feet);
            assert_eq!(at(2.98), Ok(()), "{mount_above_feet}");
            assert_eq!(at(3.02), Err(OUT_OF_RANGE.into()), "{mount_above_feet}");
            assert_eq!(at(-3.02), Err(OUT_OF_RANGE.into()), "{mount_above_feet}");
        }
    }
}

#[test]
fn the_height_of_the_mount_point_does_not_shorten_the_reach_on_the_bunkers_level() {
    for game_type in [1, 2] {
        for mount_above_feet in [2.02, 2.3, 2.68] {
            for beside in [0., 1.0, 2.38, 2.98] {
                assert_eq!(
                    board_from(game_type, beside, mount_above_feet),
                    Ok(()),
                    "{mount_above_feet} m below, {beside} m beside"
                );
            }
        }
    }
}

#[test]
fn a_mount_point_on_another_level_stays_out_of_reach() {
    for game_type in [1, 2] {
        // From a floor below, then from high above.
        for mount_above_feet in [2.72, 3.0, 6.0, -2.02, -2.5, -3.5] {
            for beside in [0., 1.0, 2.38] {
                assert_eq!(
                    board_from(game_type, beside, mount_above_feet),
                    Err(OUT_OF_RANGE.into()),
                    "{mount_above_feet} m above, {beside} m beside"
                );
            }
        }
    }
}

#[test]
fn a_player_with_its_feet_above_the_mount_point_boards_within_the_radius() {
    for game_type in [1, 2] {
        // In a jump, or on a crate, a step or a wreck.
        assert_eq!(board_from(game_type, 1.5, -0.5), Ok(()));
        assert_eq!(board_from(game_type, 1.7, -1.0), Ok(()));
        assert_eq!(board_from(game_type, 0., -1.98), Ok(()));
        // The distance from the feet counts, without the margin.
        assert_eq!(board_from(game_type, 1.77, -1.0), Err(OUT_OF_RANGE.into()));
        assert_eq!(board_from(game_type, 2.02, -0.02), Err(OUT_OF_RANGE.into()));
    }
}

#[test]
fn a_player_high_above_the_mount_point_stays_out_of_reach() {
    for game_type in [1, 2] {
        assert_eq!(board_from(game_type, 0., -2.5), Err(OUT_OF_RANGE.into()));
        assert_eq!(board_from(game_type, 1.5, -2.5), Err(OUT_OF_RANGE.into()));
    }
}

#[test]
fn the_reach_follows_the_authored_radius_of_each_mount_point() {
    let mut engine = fixture();
    let world = engine.bunker_world.as_mut().unwrap();
    let bunker = world.bunkers.get_mut(&5).unwrap();
    // The near point is on another level, the far one has a smaller radius.
    bunker.repair_points = vec![[0., 9., 0.], [10., 1., 0.]];
    bunker.hospital.as_mut().unwrap().mount_radii = vec![2., 0.5];
    let hospital = world.hospital(5).unwrap();
    let at =
        |x: f32, z: f32| hospital.in_boarding_range(replication::CharacterPosition { x, y: 0., z });
    assert!(at(8.52, 0.) && at(11.48, 0.) && at(10., -1.48) && at(11.05, 1.05));
    assert!(!at(0., 0.) && !at(8.48, 0.) && !at(10., -1.52) && !at(11.07, 1.07));
}

pub(crate) fn occupant_fixture() -> (
    Engine<Vec<u8>>,
    BTreeMap<u32, acquisition_character_effects::NativeState>,
) {
    let mut engine = crate::human_kill_reward_tests::enable_incoming_base(
        crate::human_kill_reward_tests::fixture(),
        0.25,
    );
    engine.bunker_world = fixture().bunker_world.take();
    let active = engine.active.as_mut().unwrap();
    active.mounted_bunker = Some(5);
    active.mounted_seat = Some(12);
    let peer = engine.peers.values_mut().next().unwrap();
    peer.mounted_bunker = Some(6);
    peer.mounted_seat = Some(12);
    let native = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .map(|actor| {
            (
                0x0380_0000 | u32::from(actor.reservation.player),
                acquisition_character_effects::NativeState {
                    invulnerability: Some(0),
                    associated_vehicle: Some(protocol::VictimWasMounted::AssociatedVehicle),
                },
            )
        })
        .collect();
    (engine, native)
}

#[test]
fn hospital_occupant_damage_records_before_install_and_preserves_the_other_hospital() {
    let (mut engine, mut native) = occupant_fixture();
    let candidate = engine
        .prepare_hospital_occupants(5, u32::MAX, &native, Duration::from_secs(1))
        .unwrap();
    assert_eq!(candidate.audit().len(), 1);
    assert_eq!(candidate.audit()[0]["bunker_index"], 5);
    assert!(engine.active.as_ref().unwrap().life.is_alive());
    assert_eq!(engine.active.as_ref().unwrap().mounted_bunker, Some(5));
    engine
        .record_acquisition_character_effects(candidate, &mut native, 1)
        .unwrap();
    assert!(!engine.active.as_ref().unwrap().life.is_alive());
    assert!(engine.active.as_ref().unwrap().mounted_seat.is_none());
    assert!(engine.active.as_ref().unwrap().mounted_bunker.is_none());
    let other = engine.peers.values().next().unwrap();
    assert!(other.life.is_alive());
    assert_eq!(other.mounted_bunker, Some(6));
    assert_eq!(other.mounted_seat, Some(12));
}

#[test]
fn late_occupant_resolution_failure_rolls_back_health_seats_and_publications() {
    let (mut engine, mut native) = occupant_fixture();
    let peer = engine.peers.values_mut().next().unwrap();
    peer.mounted_bunker = Some(5);
    peer.mounted_seat = Some(11);
    native.remove(&(0x0380_0000 | u32::from(engine.active.as_ref().unwrap().reservation.player)));
    let before = engine.writer.len();
    assert_eq!(
        engine
            .prepare_hospital_occupants(5, u32::MAX, &native, Duration::from_secs(1))
            .err(),
        Some("bunker_occupant_native_state_missing")
    );
    assert_eq!(engine.writer.len(), before);
    for actor in engine.active.iter().chain(engine.peers.values()) {
        assert!(actor.life.is_alive());
        assert_eq!(actor.mounted_bunker, Some(5));
        assert!(actor.mounted_seat.is_some());
        assert!(actor.pending_notifications.is_empty());
    }
}

#[test]
fn failed_occupant_evidence_record_leaves_authority_mounted_and_alive() {
    let (mut engine, mut native) = occupant_fixture();
    let candidate = engine
        .prepare_hospital_occupants(5, u32::MAX, &native, Duration::from_secs(1))
        .unwrap();
    engine.max_log = engine.written;
    assert!(
        engine
            .record_acquisition_character_effects(candidate, &mut native, 1)
            .is_err()
    );
    assert!(engine.active.as_ref().unwrap().life.is_alive());
    assert_eq!(engine.active.as_ref().unwrap().mounted_bunker, Some(5));
    assert_eq!(engine.active.as_ref().unwrap().mounted_seat, Some(12));
}

#[test]
fn queued_hospital_respawn_uses_its_own_body_and_authored_passenger_capacity() {
    let mut engine = fixture();
    let seat_position = replication::CharacterPosition {
        x: 11.,
        y: 3.,
        z: 17.,
    };
    engine
        .bunker_world
        .as_mut()
        .unwrap()
        .bunkers
        .get_mut(&6)
        .unwrap()
        .exit
        .as_mut()
        .unwrap()
        .transform
        .position = seat_position;
    let actor = engine.active.as_mut().unwrap();
    actor.squad_spawn = 2;
    actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
        spawn_point_index: 2,
    });
    actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
    actor.pending_spawn_deadline = Some(Duration::from_millis(100));
    actor.mounted_seat = None;
    actor.mounted_bunker = None;
    actor.round_scores = Some([111, 222].into());
    for tick in 100..108 {
        let header = replication::UpdateHeader {
            sequence: engine.active.as_ref().unwrap().latest_owner_sequence + 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: tick,
        };
        let packet = replication::ObjectUpdate { header, wire: &[] }
            .encode_empty_with_profile(engine.wire_profile)
            .unwrap();
        dispatch(&mut engine, &packet, u64::from(tick)).unwrap();
        if engine.active.as_ref().unwrap().life.is_alive() {
            break;
        }
    }
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.life.is_alive(), "{:?}", actor.life);
    assert_eq!(actor.mounted_bunker, Some(6));
    assert_eq!(actor.mounted_seat, Some(12));
    assert_eq!(actor.owner_fields.state.unwrap().user_data, [13, 6, 12]);
    assert_eq!(actor.tracking.sample.unwrap().position, seat_position);
}

#[test]
fn a_full_hospital_without_an_alternate_starts_the_life_on_foot_at_its_point() {
    let mut engine = fixture();
    for seat in 1..=12 {
        let mut actor = fixture().active.take().unwrap();
        actor.reservation.id = format!("synthetic-hospital-passenger-{seat}");
        actor.reservation.player = u16::from(seat);
        actor.mounted_bunker = Some(6);
        actor.mounted_seat = Some(seat);
        engine.peers.insert(actor.reservation.id.clone(), actor);
    }
    let active = engine.active.as_mut().unwrap();
    active.selected_spawn = Some(protocol::CharacterSpawnSelection {
        spawn_point_index: 2,
    });
    active.squad_spawn = 2;
    active.life = CharacterLife::AwaitingRespawn { generation: 1 };
    active.pending_spawn_deadline = Some(Duration::from_millis(100));
    active.round_scores = Some([111, 222].into());
    let original = replication::CharacterPosition {
        x: 21.,
        y: 4.,
        z: 29.,
    };
    active
        .tracking
        .server_position(original, player_tracking::PositionOrigin::ServerSpawn, 1);
    let header = replication::UpdateHeader {
        sequence: active.latest_owner_sequence + 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 0,
        timestamp_ms: 100,
    };
    let packet = replication::ObjectUpdate { header, wire: &[] }
        .encode_empty_with_profile(engine.wire_profile)
        .unwrap();
    dispatch(&mut engine, &packet, 100).unwrap();
    // The fixture's defending squads own only hospital points, so the life
    // starts on foot at the selected hospital point itself, never seated.
    let active = engine.active.as_ref().unwrap();
    assert!(active.life.is_alive(), "{:?}", active.life);
    assert_ne!(active.tracking.sample.unwrap().position, original);
    assert_eq!(active.mounted_bunker, None);
    assert_eq!(active.mounted_seat, None);
}

#[test]
fn indexed_hospital_zero_is_not_a_legacy_alpha_occupant() {
    let mut engine = fixture();
    let hospital = engine
        .bunker_world
        .as_mut()
        .unwrap()
        .bunkers
        .remove(&5)
        .unwrap();
    engine
        .bunker_world
        .as_mut()
        .unwrap()
        .bunkers
        .insert(0, hospital);
    peer(&mut engine, 0, 12);
    assert_eq!(engine.alpha_owner(), None);
    assert_eq!(engine.alpha_ownership_after(u16::MAX, None).owner, 0x105);
    assert_eq!(engine.bunker_ownership_after(0, u16::MAX, None).owner, 1);
    engine.active.as_mut().unwrap().emplacement_creation = None;
    for tick in 100..120 {
        let header = replication::UpdateHeader {
            sequence: engine.active.as_ref().unwrap().latest_owner_sequence + 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: tick,
        };
        let packet = replication::ObjectUpdate { header, wire: &[] }
            .encode_empty_with_profile(engine.wire_profile)
            .unwrap();
        dispatch(&mut engine, &packet, u64::from(tick)).unwrap();
        if engine
            .active
            .as_ref()
            .unwrap()
            .emplacement_creation
            .is_some()
        {
            break;
        }
    }
    assert!(
        engine
            .active
            .as_ref()
            .unwrap()
            .emplacement_creation
            .is_some()
    );
}

#[test]
fn indexed_hospital_rejects_legacy_damage_and_critical_decay() {
    let mut engine = fixture();
    let before = engine.bunker_world.as_ref().unwrap().bunkers[&5]
        .health
        .hp();
    let mut hit = vec![0; bullet_hit::WIRE_LEN];
    hit[..2].copy_from_slice(&bullet_hit::MESSAGE_ID.to_be_bytes());
    hit[9..13].copy_from_slice(&0x0d00_0005u32.to_be_bytes());
    hit[37..].copy_from_slice(&1000u16.to_be_bytes());
    dispatch(&mut engine, &hit, 1000).unwrap();
    assert!(
        std::str::from_utf8(&engine.writer)
            .unwrap()
            .contains("domination_hospital_damage_consumer_required")
    );
    assert_eq!(
        engine.bunker_world.as_ref().unwrap().bunkers[&5]
            .health
            .hp(),
        before
    );
    let hospital = engine
        .bunker_world
        .as_mut()
        .unwrap()
        .bunkers
        .get_mut(&5)
        .unwrap();
    hospital.health.damage(before - 1.).unwrap();
    hospital.profile.critical_loss_percent_per_second = 50.;
    assert_ne!(hospital.health.conditions() & 4, 0);
    let before = hospital.health.hp();
    assert!(
        engine
            .tick_bunkers(Duration::from_secs(2), 2)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        engine.bunker_world.as_ref().unwrap().bunkers[&5]
            .health
            .hp(),
        before
    );
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
}

/// The fixture's pool plus an HQ insertion (point 3) and an alternate
/// insertion (point 5) that defending squads also own; squad 17 has an APC
/// insertion (point 4) and the HQ insertion, squad 18 the APC and the
/// alternate.
fn catalog_with_hq() -> spawn_catalog::SpawnCatalog {
    let squads: Vec<_> = (0..32)
        .map(|i| {
            json!({"index":i,"team":i/16,"platoon":i%16/4,"squad":i%4,
            "faction":if i<16 {None} else {Some(0)},
            "available":match i {0..=15 => vec![0], 17 => vec![4,3], 18 => vec![4,5], _ => vec![3,5,1,2]},
            "default_spawn":match i {0..=15 => 0, 17 | 18 => 4, _ => 3}})
        })
        .collect();
    spawn_catalog::SpawnCatalog::from_json(&json!({
        "format":"mag_spawn_catalog","schema_version":1,"source":"synthetic hospital HQ fallback",
        "active":{"map_name":"hospital_test","squad_index":16,"default_spawn":3,"available":[3,5,1,2]},
        "match_profile":{"game_type":2,"auto_assign_teams":true,"attacking_faction":1,
            "has_bunkers":true,"has_objectives":false,"maximum_points":[111,222]},
        "maps":[{"name":"hospital_test","owner_faction":0,"spawn_count":6,
            "runtime_indices_verified":true,"runtime_indices_basis":"synthetic",
            "squads":squads,"locations":[
                {"index":0,"token":100,"kind":"insertion","position":{"x":0.,"y":0.,"z":0.}},
                {"index":1,"token":101,"kind":"bunker_passenger","position":{"x":0.,"y":0.,"z":0.}},
                {"index":2,"token":102,"kind":"bunker_passenger","position":{"x":0.,"y":0.,"z":0.}},
                {"index":3,"token":103,"kind":"insertion","position":{"x":5.,"y":0.,"z":7.}},
                {"index":4,"token":104,"kind":"vehicle_passenger","position":{"x":9.,"y":0.,"z":9.}},
                {"index":5,"token":105,"kind":"alternate","position":{"x":11.,"y":0.,"z":13.}},
            ]}],
    }).to_string()).unwrap()
}

fn tick_until_alive(engine: &mut Engine<Vec<u8>>) {
    for tick in 100..108 {
        let header = replication::UpdateHeader {
            sequence: engine.active.as_ref().unwrap().latest_owner_sequence + 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: tick,
        };
        let packet = replication::ObjectUpdate { header, wire: &[] }
            .encode_empty_with_profile(engine.wire_profile)
            .unwrap();
        dispatch(engine, &packet, u64::from(tick)).unwrap();
        if engine.active.as_ref().unwrap().life.is_alive() {
            break;
        }
    }
}

fn await_respawn_at(engine: &mut Engine<Vec<u8>>, selected: u16) {
    await_squad_respawn_at(engine, 16, selected);
}

fn await_squad_respawn_at(engine: &mut Engine<Vec<u8>>, squad: u16, selected: u16) {
    let spawns = catalog_with_hq();
    let actor = engine.active.as_mut().unwrap();
    actor.squad_catalog = std::sync::Arc::new(spawns.for_squad(squad).unwrap());
    actor.squad_spawn = selected;
    actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
        spawn_point_index: selected,
    });
    actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
    actor.pending_spawn_deadline = Some(Duration::from_millis(100));
    actor.mounted_seat = None;
    actor.mounted_bunker = None;
    actor.round_scores = Some([111, 222].into());
    engine.spawn_catalog = Some(spawns);
}

#[test]
fn a_destroyed_selected_hospital_respawns_the_player_at_the_alternate_insertion() {
    let mut engine = fixture();
    await_respawn_at(&mut engine, 2);
    engine
        .bunker_world
        .as_mut()
        .unwrap()
        .apply_hospital_cycle(2, false, u32::MAX)
        .unwrap();
    tick_until_alive(&mut engine);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.life.is_alive(), "{:?}", actor.life);
    assert_eq!(actor.mounted_bunker, None);
    assert_eq!(actor.mounted_seat, None);
    let at = actor.tracking.sample.unwrap().position;
    assert_eq!((at.x, at.z), (11., 13.));
}

#[test]
fn an_operational_selected_hospital_still_seats_the_player() {
    let mut engine = fixture();
    await_respawn_at(&mut engine, 2);
    tick_until_alive(&mut engine);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.life.is_alive(), "{:?}", actor.life);
    assert_eq!(actor.mounted_bunker, Some(6));
}

#[test]
fn a_hospital_destroyed_by_damage_retires_its_spawn_until_restored() {
    let mut world = fixture().bunker_world.take().unwrap();
    let mut spawns = catalog_with_hq();
    for squad in 16..32u16 {
        let hospital = 1 + squad % 2;
        spawns.set_runtime_squad_default(squad, hospital).unwrap();
    }
    let category_zero = std::array::from_fn(|squad| if squad < 16 { 0 } else { 3 });
    let retire = |spawns: &mut spawn_catalog::SpawnCatalog, world: &BunkerWorld| {
        crate::domination_gameplay_provider::retire_destroyed_hospital_spawns(
            spawns,
            world,
            &category_zero,
        )
        .unwrap()
    };
    assert!(retire(&mut spawns, &world).is_empty());
    world.apply_hospital_cycle(2, false, u32::MAX).unwrap();
    assert_eq!(retire(&mut spawns, &world), [2]);
    assert!(!spawns.point_active(2));
    assert!(spawns.point_active(1));
    for squad in 16..32u16 {
        let expected = if squad % 2 == 1 { 3 } else { 1 };
        assert_eq!(spawns.default_for_squad(squad), Some(expected), "{squad}");
    }
    // Retired once; the other hospital and the attackers are untouched.
    assert!(retire(&mut spawns, &world).is_empty());
    assert_eq!(spawns.default_for_squad(0), Some(0));
    // The FSP activation that restores the hospital reactivates its point.
    world.apply_hospital_cycle(2, true, u32::MAX).unwrap();
    spawns.set_runtime_point_active(2, 102, true).unwrap();
    spawns.set_runtime_squad_default(17, 2).unwrap();
    assert!(retire(&mut spawns, &world).is_empty());
    assert!(spawns.for_squad(17).unwrap().alpha(2).is_some());
}

#[test]
fn an_apc_insertion_without_its_vehicle_starts_the_life_at_the_alternate_insertion() {
    // Squad 18 defaults to an APC insertion (point 4). With no ground vehicle
    // to seat the player, the same wave starts the life on foot at the
    // squad's alternate insertion (point 5).
    let mut engine = fixture();
    engine.ground_vehicles = None;
    await_squad_respawn_at(&mut engine, 18, 4);
    tick_until_alive(&mut engine);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.life.is_alive(), "{:?}", actor.life);
    assert!(actor.ground_seat.is_none());
    let at = actor.tracking.sample.unwrap().position;
    assert_eq!((at.x, at.z), (11., 13.));
    let log = String::from_utf8(engine.writer.clone()).unwrap();
    assert!(
        log.contains(
            r#""spawn_fallback":{"reason":"ground_vehicle_catalog_required","selected":4,"used":5}"#
        ),
        "{log}"
    );
}

#[test]
fn an_apc_insertion_without_an_alternate_starts_the_life_on_foot_at_the_vehicle_point() {
    // Squad 17 has no alternate insertion, so the life starts on foot at the
    // APC insertion point itself rather than at its other (category 0) point.
    let mut engine = fixture();
    engine.ground_vehicles = None;
    await_squad_respawn_at(&mut engine, 17, 4);
    tick_until_alive(&mut engine);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.life.is_alive(), "{:?}", actor.life);
    let at = actor.tracking.sample.unwrap().position;
    assert_eq!((at.x, at.z), (9., 9.));
}

#[test]
fn a_full_hospital_starts_the_life_at_the_alternate_insertion() {
    let mut engine = fixture();
    for seat in 1..=12 {
        let mut actor = fixture().active.take().unwrap();
        actor.reservation.id = format!("synthetic-hospital-passenger-{seat}");
        actor.reservation.player = u16::from(seat);
        actor.mounted_bunker = Some(6);
        actor.mounted_seat = Some(seat);
        engine.peers.insert(actor.reservation.id.clone(), actor);
    }
    await_respawn_at(&mut engine, 2);
    tick_until_alive(&mut engine);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.life.is_alive(), "{:?}", actor.life);
    assert_eq!(actor.mounted_bunker, None);
    assert_eq!(actor.mounted_seat, None);
    let at = actor.tracking.sample.unwrap().position;
    assert_eq!((at.x, at.z), (11., 13.));
}

fn claim(engine: &mut Engine<Vec<u8>>, game_type: i8) {
    let actor = engine.active.as_mut().unwrap();
    actor.claimed = Some(Claimed {
        wire: Vec::new(),
        np_identity: [0; 36],
        game_info: protocol::GameInfo {
            client_index: actor.reservation.player,
            level_name: "hospital_test".into(),
            start_time_ms: 0,
            attacking_faction: 1,
            defending_faction: 0,
            maximum_points: [111, 222],
            current_points: [111, 222],
            game_type,
        },
    });
}

fn change_squad(engine: &mut Engine<Vec<u8>>, squad: u8) -> Option<bool> {
    let mut wire = 0x0202u16.to_be_bytes().to_vec();
    wire.push(squad);
    dispatch(engine, &wire, 1000)
        .unwrap()
        .iter()
        .map(|frame| protocol::decode_hex(&frame.payload_hex))
        .find(|payload| payload.len() == 3 && payload[..2] == [0x02, 0x03])
        .map(|payload| payload[2] & 0x80 != 0)
}

fn squad_member(engine: &mut Engine<Vec<u8>>, player: u16, squad: u16) {
    let mut actor = fixture().active.take().unwrap();
    actor.reservation.id = format!("synthetic-squad-member-{player}");
    actor.reservation.player = player;
    actor.squad_catalog = std::sync::Arc::new(actor.squad_catalog.for_squad(squad).unwrap());
    actor.squad_spawn = actor.squad_catalog.default_spawn();
    engine.peers.insert(actor.reservation.id.clone(), actor);
}

#[test]
fn a_domination_player_can_join_another_squad_in_the_same_platoon() {
    let mut engine = fixture();
    claim(&mut engine, 2);
    assert!(engine.indexed_hospital_seats());
    assert_eq!(change_squad(&mut engine, 17), Some(true));
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.squad_catalog.squad_index(), 17);
    assert_eq!(actor.squad_spawn, 1);
    // And back again: the change is not a one-way exception.
    assert_eq!(change_squad(&mut engine, 16), Some(true));
    assert_eq!(
        engine.active.as_ref().unwrap().squad_catalog.squad_index(),
        16
    );
}

#[test]
fn a_domination_squad_change_keeps_the_platoon_and_capacity_rules() {
    let mut engine = fixture();
    claim(&mut engine, 2);
    // The current squad, another platoon and the other side are refused.
    for target in [16, 20, 1] {
        assert_eq!(change_squad(&mut engine, target), Some(false), "{target}");
        assert_eq!(
            engine.active.as_ref().unwrap().squad_catalog.squad_index(),
            16
        );
    }
    // A target squad already at the configured capacity (at most eight) is
    // refused; a squad with one free place admits the change.
    let capacity = engine.match_profile().squad_capacity as u16;
    assert!(capacity <= 8);
    for player in 1..capacity {
        squad_member(&mut engine, player, 18);
    }
    for player in capacity..2 * capacity {
        squad_member(&mut engine, player, 19);
    }
    assert_eq!(change_squad(&mut engine, 19), Some(false));
    assert_eq!(change_squad(&mut engine, 18), Some(true));
    assert_eq!(
        engine.active.as_ref().unwrap().squad_catalog.squad_index(),
        18
    );
}

#[test]
fn an_acquisition_profile_with_field_hospitals_still_allows_squad_changes() {
    let mut engine = fixture_for_mode(1);
    claim(&mut engine, 1);
    assert_eq!(change_squad(&mut engine, 17), Some(true));
    assert_eq!(
        engine.active.as_ref().unwrap().squad_catalog.squad_index(),
        17
    );
}

#[test]
fn a_1793_world_without_hospitals_starts_a_hospital_life_on_foot() {
    // The 2.12 client never receives hospitals while emplacements are off, so
    // a life selected at one starts on foot at the alternate insertion.
    let mut engine = fixture();
    await_respawn_at(&mut engine, 2);
    engine.v212 = Some(crate::protocol_v212::live::Dialect::new(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        crate::protocol_v212::live::LiveConfig::default(),
    ));
    assert!(engine.v212_mount_hidden(true) && engine.v212_mount_hidden(false));
    tick_until_alive(&mut engine);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.life.is_alive(), "{:?}", actor.life);
    assert_eq!(actor.mounted_bunker, None);
    assert_eq!(actor.mounted_seat, None);
    let at = actor.tracking.sample.unwrap().position;
    assert_eq!((at.x, at.z), (11., 13.));
    let log = String::from_utf8(engine.writer.clone()).unwrap();
    assert!(
        log.contains(r#""reason":"v212_hospital_not_sent""#),
        "{log}"
    );
    // With emplacements sent, the hospital seats the player as before.
    let mut engine = fixture();
    await_respawn_at(&mut engine, 2);
    let config = crate::protocol_v212::live::LiveConfig::default()
        .with_vehicles(Some("emplacement"), None, None)
        .unwrap();
    engine.v212 = Some(crate::protocol_v212::live::Dialect::new(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config,
    ));
    assert!(!engine.v212_mount_hidden(true));
    tick_until_alive(&mut engine);
    assert_eq!(engine.active.as_ref().unwrap().mounted_bunker, Some(6));
}

/// `--development-hospital-health` starts operational hospitals at the given
/// quarter points (per index or for all), keeps their maximum, reapplies on a
/// match reset and records it; repair still reaches full health.
#[test]
fn development_hospital_health_starts_low_and_repairs_to_full() {
    use crate::development_hospital_health::Config;
    let config = Config::default()
        .with_value("108")
        .unwrap()
        .with_value("6:500")
        .unwrap();
    let mut engine = fixture().with_development_hospital_health(config);
    let world = engine.bunker_world.as_ref().unwrap();
    let max = world.bunkers[&5].health.max;
    assert_eq!(world.bunkers[&5].damage.health_quarter_points, 108);
    assert_eq!(
        world.bunkers[&6].damage.health_quarter_points,
        500.min((max * 4.0) as u16)
    );
    assert_eq!(
        world.bunkers[&5].damage.conditions,
        world.bunkers[&5].health.conditions()
    );
    // A reset restores full health, then the lever applies again.
    engine.reset_bunker_world(0).unwrap();
    let world = engine.bunker_world.as_mut().unwrap();
    assert_eq!(world.bunkers[&5].damage.health_quarter_points, 108);
    assert_eq!(world.bunkers[&5].health.max, max, "maximum unchanged");
    world
        .bunkers
        .get_mut(&5)
        .unwrap()
        .health
        .repair(max)
        .unwrap();
    assert_eq!(world.bunkers[&5].health.wire_health(), (max * 4.0) as u16);
    let log = String::from_utf8_lossy(&engine.writer).to_string();
    assert!(
        log.contains(r#""op":"development_hospital_health""#),
        "{log}"
    );
    assert!(log.contains(r#""quarter_points":108"#), "{log}");
    // A destroyed hospital is left alone.
    let mut world = engine.bunker_world.clone().unwrap();
    world.bunkers.get_mut(&5).unwrap().vehicle_state = VehicleState::Destroyed;
    let applied = world.apply_development_health(&Config::default().with_value("40").unwrap());
    assert!(applied.iter().all(|(index, ..)| *index != 5));
}

/// 2.12: a hospital whose turret damage wrecked keeps its passenger seats;
/// only the gunner seat is closed until it is repaired.
#[test]
fn a_wrecked_turret_closes_only_the_gunner_seat() {
    let mut engine = fixture();
    crate::hospital_turrets::tests::enable_synthetic_hospital_turrets(&mut engine);
    let bunker = engine
        .bunker_world
        .as_mut()
        .unwrap()
        .bunkers
        .get_mut(&5)
        .unwrap();
    bunker.health.damage(10_000.0).unwrap();
    bunker.turret_wrecked = true;
    let hospital = engine.bunker_world.as_ref().unwrap().hospital(5).unwrap();
    assert!(hospital.operational && !hospital.turret_operational);
    assert!(mount(&mut engine, 5, 0).is_empty());
    let log = String::from_utf8_lossy(&engine.writer).to_string();
    assert!(log.contains("bunker_turret_destroyed"), "{log}");
    assert!(!mount(&mut engine, 5, 1).is_empty(), "a passenger seat");
    assert_eq!(engine.active.as_ref().unwrap().mounted_seat, Some(1));
}

/// A wrecked turret kills only its gunner (seat 0); passengers live. The
/// objective path (no seat filter) kills every occupant.
#[test]
fn a_turret_wreck_kills_only_the_gunner() {
    let (mut engine, mut native) = occupant_fixture();
    // The active player gunner of hospital 5, the peer a passenger there.
    engine.active.as_mut().unwrap().mounted_seat = Some(0);
    let peer = engine.peers.values_mut().next().unwrap();
    peer.mounted_bunker = Some(5);
    peer.mounted_seat = Some(3);
    let (audit, _) = engine
        .stage_bunker_occupants(5, u32::MAX, Some(0), &mut native, Duration::from_secs(1))
        .unwrap();
    assert_eq!(audit.len(), 1, "{audit:?}");
    assert_eq!(audit[0]["seat"], 0);

    let (mut engine, mut native) = occupant_fixture();
    engine.active.as_mut().unwrap().mounted_seat = Some(0);
    let peer = engine.peers.values_mut().next().unwrap();
    peer.mounted_bunker = Some(5);
    peer.mounted_seat = Some(3);
    let (audit, _) = engine
        .stage_bunker_occupants(5, u32::MAX, None, &mut native, Duration::from_secs(1))
        .unwrap();
    assert_eq!(audit.len(), 2, "the objective path kills everyone");
}

#[test]
fn kill_message_domination_hospital_and_fire_keep_the_reward_actor() {
    use crate::objective_control::{NativeClass, NativeEntry};
    use crate::replication::{ObjectiveControlDelta, ObjectiveState, ObjectiveStateActor};
    let (mut engine, mut native) = occupant_fixture();
    engine.v212 = crate::dev_placement::tests::v212();
    let mut area = domination_structural_world::AreaDamageState::default();
    let mut entry = NativeEntry {
        class: NativeClass::Structural,
        previous: ObjectiveState::Activated,
        delta: ObjectiveControlDelta {
            object_index: 7,
            state_actor: ObjectiveStateActor {
                state: ObjectiveState::Completed,
                change_time_ms: 1,
                actor_index: u16::MAX,
            },
            expiration_time_ms: 0,
            deactivation_time_ms: 0,
            health_percent: 0,
        },
        actor_generation: None,
        reward_actor: Some(0),
        active_trigger_index: Some(0),
        bot_plant: None,
    };
    area.observe_entry(&engine, entry);
    let destroyer = area.destroyer(&engine, 7).unwrap();
    let candidate = engine
        .prepare_hospital_occupants(
            5,
            0x0380_0000 | u32::from(destroyer),
            &native,
            Duration::from_secs(1),
        )
        .unwrap();
    engine
        .record_acquisition_character_effects(candidate, &mut native, 1)
        .unwrap();
    let victim = engine.active.as_ref().unwrap();
    let notices = death_notifications::deaths(victim);
    assert_eq!(notices.len(), 1);
    assert_eq!(&notices[0][2..7], &[0, 0, 0, 1, 5]);
    assert_eq!(victim.reward_statistics.get(&13), None);
    entry.delta.state_actor.state = ObjectiveState::Repairing;
    entry.reward_actor = Some(1);
    area.observe_entry(&engine, entry);
    assert_eq!(area.destroyer(&engine, 7), Some(0));
    engine
        .peers
        .values_mut()
        .next()
        .unwrap()
        .allocation_sequence += 1;
    assert_eq!(area.destroyer(&engine, 7), None);
    entry.delta.state_actor.state = ObjectiveState::Repaired;
    area.observe_entry(&engine, entry);
    engine
        .peers
        .values_mut()
        .next()
        .unwrap()
        .allocation_sequence -= 1;
    assert_eq!(area.destroyer(&engine, 7), None);
}
