//! Authenticated ordinary frag against a normally captured synthetic Escort.
use super::*;
use crate::{hospital_rocket_runtime::LaunchSource, infantry_rockets::Blast};
use std::sync::Arc;

const ESCORT: u16 = 4;

fn ground_blast_fixture(friendly: bool) -> Engine<Vec<u8>> {
    let mut engine = ground_firearm_fixture(0., friendly);
    let structural = crate::acquisition_structural::connected_tests::fixture()
        .acquisition_gameplay
        .unwrap()
        .setup
        .structural
        .clone()
        .unwrap();
    let runtime = engine.acquisition_gameplay.as_mut().unwrap();
    crate::acquisition_gameplay_engine::test_support::install_structural_fixture(
        runtime, structural,
    );
    let setup = Arc::get_mut(&mut runtime.setup).unwrap();
    // Static wall uses raw root 9, child 0, mirroring the source filter pair.
    setup.filter_rows[24] |= (1 << 22) | 1;
    setup.filter_rows[22] |= 1 << 24;
    setup.frag_ground_areas = Some(Arc::new(
        crate::acquisition_frag_ground::Catalog::synthetic(41, 42, 12345),
    ));
    let mut areas = vec![json!({"armor_area":0,"multiplier":1.}); 16];
    areas[6] = json!({"armor_area":2,"multiplier":0.5});
    setup.ground_damage = Some(
        serde_json::from_value(json!({
            "friendly_fire_multiplier":0.5,
            "profiles":[{"vehicle_type_token":12345,"faction":1,"max_health":150.,
                "critical_loss_percent_per_second":0.,
                "armor":{"rating":10.,"prevention":0.5,"coverage":[0.,0.,0.5,0.]}}],
            "areas":areas,
        }))
        .unwrap(),
    );
    engine.item_catalog = crate::human_kill_reward_tests::vehicle_grenade_items_with_cover(100.);
    let ground = engine.ground_runtime.as_mut().unwrap();
    let escort = ground.get(ESCORT).unwrap();
    assert_eq!(escort.state, 2);
    let position = escort.pose.position;
    ground
        .force_pose(
            escort.key,
            ground::Pose {
                position,
                rotation: [0., 1., 0., 0.],
            },
        )
        .unwrap();
    engine.collision_world = Some(scene(&engine, position.z + 20., Some(255)));

    let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
    let actor = engine.active.as_mut().unwrap();
    actor.ground_vehicle_batch = batches;
    actor.tracking.server_position(
        CharacterPosition {
            x: position.x + 15.,
            ..position
        },
        crate::player_tracking::PositionOrigin::ServerSpawn,
        3200,
    );
    engine
}

fn fixture(friendly: bool) -> Engine<Vec<u8>> {
    let mut engine = ground_blast_fixture(friendly);
    let actor = engine.active.as_mut().unwrap();
    let mut kit = actor.spawned_loadout.take().unwrap();
    kit.inventories[0].slots[4] = Some(4);
    actor.spawned_loadout = Some(kit);
    actor.grenade_remaining = 1;
    let launch = crate::hospital_rocket_runtime::tests::launch_wire(&engine, 3, 4);
    assert!(!dispatch(&mut engine, &launch, 3300).unwrap().is_empty());
    assert!(engine.active.as_ref().unwrap().projectiles.get(3).is_some());
    engine
}

fn rocket_source(engine: &Engine<Vec<u8>>) -> LaunchSource {
    let actor = engine.active.as_ref().unwrap();
    LaunchSource {
        from_bunker: true,
        allocation_sequence: actor.allocation_sequence,
        reservation: actor.reservation.id.clone(),
        world: actor.reservation.world,
        round: engine.round_number,
        match_id: actor.reward_match_id.clone(),
        character_id: actor.reservation.character.character_id,
        player: actor.reservation.player,
        life_generation: actor.life.damage_health().unwrap().0,
        team: actor.team(),
        item: 400,
        projectile_id: 0x1380_0000 | u32::from(actor.reservation.player),
    }
}

const ROCKET_BLAST: Blast = Blast {
    half_radius_m: 4.,
    outer_radius_m: 6.,
    material_penetration: 1.7,
    character_hp: 1.,
    vehicle_hp: 200.,
};

fn rocket_origin(engine: &Engine<Vec<u8>>) -> [f64; 3] {
    let position = engine.current_ground_vehicle(ESCORT).unwrap().position;
    [
        f64::from(position.x),
        f64::from(position.y),
        f64::from(position.z) + 2.,
    ]
}

#[test]
fn acquisition_infantry_rocket_prepares_classified_escort_damage_without_installing() {
    for (friendly, expected_health) in [(false, 390), (true, 502)] {
        let mut engine = ground_blast_fixture(friendly);
        let source = rocket_source(&engine);
        let actor = engine.active.as_mut().unwrap();
        actor.life = CharacterLife::AwaitingRespawn {
            generation: source.life_generation,
        };
        let before = engine.ground_runtime.clone();
        let queued = actor.pending_shared.len();
        let log_bytes = engine.written;
        let result = engine
            .prepare_infantry_rocket_acquisition_ground(
                &source,
                rocket_origin(&engine),
                ROCKET_BLAST,
                Duration::from_millis(3400),
            )
            .unwrap();
        let after = result.after.unwrap();
        let damage = after.get(ESCORT).unwrap().damage_wire();
        // 200 vehicle HP × .75 falloff, optional .5 FF, subtract 10,
        // then × .5 area × .75 coverage. The 1 HP Character channel is separate.
        assert_eq!(damage.health_quarter_points, expected_health);
        assert_eq!(damage.last_location_and_type, 0xa6);
        assert_eq!(damage.last_user_data, 128 | 512);
        assert_eq!(damage.last_source_object, u32::MAX);
        assert_eq!(damage.last_attacker, 0x0380_0000 | u32::from(source.player));
        let packet = result.packet.unwrap();
        let profile = engine.wire_profile;
        let update = replication::ObjectUpdate::decode_with_profile(&packet, profile).unwrap();
        assert_eq!(update.header.object_type_mask, 1 << 1);
        let mut bits = replication::BitReader::with_profile(&packet, profile);
        bits.position = 16 + 32 + 32 + 16 + profile.object_type_bits() + 32;
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(16), Ok(u32::from(ESCORT)));
        assert_eq!(bits.read(19), Ok(1)); // Field 18 only.
        assert_eq!(bits.read(8), Ok(0xa6));
        assert_eq!(bits.read(16).unwrap() & 0xfff, u32::from(expected_health));
        assert_eq!(bits.read(32), Ok(0x0380_0000 | u32::from(source.player)));
        assert_eq!(bits.read(32), Ok(u32::MAX));
        assert_eq!(bits.read(32), Ok(128 | 512));
        assert_eq!(bits.read(12), Ok(0)); // Remaining fields and object list end.
        assert_eq!(result.audit.len(), 1); // Both source roots belong to the same Escort.
        assert_eq!(result.audit[0]["projectile_id"], source.projectile_id);
        assert_eq!(result.audit[0]["friendly"], friendly);
        assert!(result.audit[0].get("slot").is_none());
        assert!(engine.ground_runtime == before);
        assert_eq!(engine.written, log_bytes);
        assert_eq!(engine.active.as_ref().unwrap().pending_shared.len(), queued);
    }
}

#[test]
fn acquisition_underbarrel_blast_applies_authored_redux_to_escort_candidate() {
    let engine = ground_blast_fixture(false);
    let source = rocket_source(&engine);
    let origin = rocket_origin(&engine);
    let now = Duration::from_millis(3400);
    let shape = crate::hospital_rockets::Blast {
        character_hp: ROCKET_BLAST.character_hp,
        vehicle_hp: ROCKET_BLAST.vehicle_hp,
        half_radius_m: ROCKET_BLAST.half_radius_m,
        outer_radius_m: ROCKET_BLAST.outer_radius_m,
        material_penetration: ROCKET_BLAST.material_penetration,
        objective_hp: 0.,
    };
    let original = engine
        .prepare_infantry_rocket_acquisition_ground(&source, origin, ROCKET_BLAST, now)
        .unwrap();
    let qualified = engine
        .prepare_underbarrel_acquisition_ground(
            &source,
            origin,
            crate::item_catalog::TargetDamageParameters {
                amount: shape.vehicle_hp,
                armor_pierce: 0.,
                armor_redux: 0.1,
            },
            shape,
            now,
        )
        .unwrap();
    assert_eq!(original.audit[0]["amount_hp"], 52.5);
    assert_eq!(qualified.audit[0]["amount_hp"], 56.);
    let after = qualified.after.unwrap();
    let wire = after.get(ESCORT).unwrap().damage_wire();
    assert_eq!(wire.health_quarter_points, 376);
    assert_eq!(wire.last_location_and_type, 0xa6);
    assert!(qualified.packet.is_some());
    assert_eq!(vehicle_damage(&engine).health_quarter_points, 600);
}

#[test]
fn acquisition_infantry_rocket_respects_material_cover_and_source_round() {
    let mut engine = ground_blast_fixture(false);
    let source = rocket_source(&engine);
    let origin = rocket_origin(&engine);
    let now = Duration::from_millis(3400);
    engine.collision_world = Some(scene(&engine, origin[2] as f32 - 1., Some(255)));
    let covered = engine
        .prepare_infantry_rocket_acquisition_ground(&source, origin, ROCKET_BLAST, now)
        .unwrap();
    assert!(covered.after.is_none());
    assert!(covered.packet.is_none());
    assert!(covered.audit.is_empty());

    let previous_round = LaunchSource {
        round: source.round.wrapping_add(1),
        ..source
    };
    assert_eq!(
        engine
            .prepare_infantry_rocket_acquisition_ground(&previous_round, origin, ROCKET_BLAST, now)
            .err(),
        Some("stale_hospital_rocket_character_source")
    );
    assert_eq!(vehicle_damage(&engine).health_quarter_points, 600);
}

fn scene(engine: &Engine<Vec<u8>>, z: f32, material: Option<u8>) -> collision::CollisionWorld {
    let position = engine.current_ground_vehicle(ESCORT).unwrap().position;
    let (x, y) = (position.x, position.y);
    collision::CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":engine.map_name(),"build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[]},
            "instances":[{"id":"frag-wall","vertices_xyz":[[x-4.,y-4.,z],[x+4.,y-4.,z],[x,y+4.,z]],
                "triangles":[[0,1,2]],"material_index":material,
                "collision":{"filter_info":9,"ray_child_filter_info":0,"convex_radius":0.,
                    "provenance":"synthetic","child_filter_policy":"uniform"}}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

fn terminal(engine: &Engine<Vec<u8>>) -> Vec<u8> {
    let position = engine.current_ground_vehicle(ESCORT).unwrap().position;
    grenade_report_for_slot(
        engine,
        200,
        CharacterPosition {
            z: position.z + 2.,
            ..position
        },
        3,
    )
}

fn last_event(engine: &Engine<Vec<u8>>) -> Value {
    engine
        .writer
        .split(|&byte| byte == b'\n')
        .rev()
        .filter_map(|row| serde_json::from_slice::<Value>(row).ok())
        .find(|row| row["op"] == "event")
        .unwrap()
}

fn vehicle_damage(engine: &Engine<Vec<u8>>) -> replication::VehicleDamage {
    engine
        .ground_runtime
        .as_ref()
        .unwrap()
        .get(ESCORT)
        .unwrap()
        .damage_wire()
}

#[test]
fn acquisition_frag_ground_native_area_changes_escort_health_once() {
    for (friendly, expected_health) in [(false, 502), (true, 558)] {
        let mut engine = fixture(friendly);
        let wire = terminal(&engine);
        dispatch(&mut engine, &wire, 3400).unwrap();
        let after = engine.ground_runtime.clone().unwrap();
        let damage = after.get(ESCORT).unwrap().damage_wire();
        // 100 × .75 falloff, optional .5 FF, subtract 10, then × .5 area × .75 coverage.
        assert_eq!(damage.health_quarter_points, expected_health);
        assert_eq!(damage.last_attacker, 0x0380_0000 | u32::from(!friendly));
        assert_eq!(damage.last_location_and_type, 0xa6);
        assert_eq!(damage.last_user_data, 128 | 512); // Negative Z points away from blast.
        assert_eq!(damage.last_source_object, u32::MAX);
        let event = last_event(&engine);
        let rows = event["decoded"]["ground_grenade_checks"]
            .as_array()
            .unwrap();
        assert_eq!(rows.len(), 1); // Both registered collision roots overlap.
        assert_eq!(rows[0]["root"], "chassis");
        assert_eq!(
            rows[0]["projectile_id"],
            0x1380_0000_u32 | u32::from(!friendly)
        );
        dispatch(&mut engine, &wire, 3401).unwrap();
        assert!(engine.ground_runtime.as_ref() == Some(&after));
    }
}

#[test]
fn acquisition_frag_ground_accepts_wheel_only_overlap() {
    let mut engine = fixture(false);
    let active = engine.active.take();
    let peers = std::mem::take(&mut engine.peers);
    let mut document = support::fixture();
    document["templates"][0]["roots"][0]["translation"] = json!([0., 20., 0.]);
    let catalog = Catalog::from_json(&document.to_string()).unwrap();
    engine = engine
        .with_dynamic_collision_bodies(
            catalog,
            RuntimeBindings {
                character_template: "invented-character".to_owned(),
                vehicles: vec![crate::dynamic_collision_runtime::VehicleBinding {
                    vehicle_type_token: 12345,
                    faction: 1,
                    template: "invented-vehicle".to_owned(),
                    hulk_template: None,
                }],
            },
        )
        .unwrap();
    engine.active = active;
    engine.peers = peers;
    let wire = terminal(&engine);
    dispatch(&mut engine, &wire, 3400).unwrap();
    assert_eq!(vehicle_damage(&engine).health_quarter_points, 502);
    assert_eq!(
        last_event(&engine)["decoded"]["ground_grenade_checks"][0]["root"],
        "wheel"
    );
}

#[test]
fn acquisition_frag_ground_uses_accepted_same_event_driver_pose() {
    let mut engine = fixture(true);
    let before = engine.current_ground_vehicle(ESCORT).unwrap().position;
    let moved = CharacterPosition {
        z: before.z - 1.,
        ..before
    };
    let actor = engine.active.as_mut().unwrap();
    actor.ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: ESCORT,
        seat: 0,
    });
    let player = actor.reservation.player;
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .begin_driver(ESCORT, 3300)
        .unwrap();

    let mut bits = replication::BitWriter::with_profile(engine.wire_profile);
    UpdateHeader {
        sequence: 200,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: (1 << 1) | (1 << 19),
        timestamp_ms: 3400,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(ESCORT.into(), 16).unwrap();
    bits.write(0, 25).unwrap();
    bits.write(1, 1).unwrap(); // Ground position field25.
    moved.encode(&mut bits).unwrap();
    bits.write(0, 5).unwrap();
    bits.write(1, 1).unwrap();
    bits.write(player.into(), 16).unwrap();
    projectile::ProjectileOwnerFields {
        state: Some(2),
        position: Some(CharacterPosition {
            z: before.z + 2.,
            ..before
        }),
        rotation_xyzw: None,
    }
    .encode_fields(&mut bits)
    .unwrap();
    bits.write(0, 1).unwrap();
    dispatch(&mut engine, &bits.finish(), 3400).unwrap();
    assert_eq!(
        engine.current_ground_vehicle(ESCORT).unwrap().position,
        moved
    );
    // Three metres to the moved model origin yields 0.625 rather than 0.75.
    assert_eq!(
        vehicle_damage(&engine).health_quarter_points,
        568,
        "{}",
        last_event(&engine)
    );
}

#[test]
fn acquisition_frag_ground_cover_and_missing_sources_keep_the_terminal() {
    for reason in [
        None,
        Some("acquisition_frag_ground_requires_structural"),
        Some("dynamic_body_resources_unavailable"),
    ] {
        let mut engine = fixture(false);
        match reason {
            None => {
                let position = engine.current_ground_vehicle(ESCORT).unwrap().position;
                engine.collision_world = Some(scene(&engine, position.z + 1., Some(255)));
            }
            Some("acquisition_frag_ground_requires_structural") => {
                crate::acquisition_gameplay_engine::test_support::disable_structural_fixture(
                    engine.acquisition_gameplay.as_mut().unwrap(),
                );
            }
            _ => engine.dynamic_body_resources = None,
        }
        let wire = terminal(&engine);
        dispatch(&mut engine, &wire, 3400).unwrap();
        let source = engine.active.as_ref().unwrap();
        let event = last_event(&engine);
        assert_eq!(
            vehicle_damage(&engine).health_quarter_points,
            600,
            "{event}"
        );
        assert!(source.projectiles.get(3).unwrap().completed);
        assert!(engine.projectile_cleanup_pending(source, 3));
        assert_eq!(event["gameplay_denial"].as_str(), reason, "{event}");
    }
}

#[test]
fn acquisition_frag_ground_rejects_stale_fuse_and_rolls_back_on_record_failure() {
    let mut engine = fixture(false);
    let wire = terminal(&engine);
    let before = engine.ground_runtime.clone();
    engine.active.as_mut().unwrap().latest_owner_sequence = 200;
    dispatch(&mut engine, &wire, 3400).unwrap();
    assert!(
        !engine
            .active
            .as_ref()
            .unwrap()
            .projectiles
            .get(3)
            .unwrap()
            .completed
    );
    assert!(engine.ground_runtime == before);
    let position = engine.current_ground_vehicle(ESCORT).unwrap().position;
    let fresh = grenade_report_for_slot(
        &engine,
        201,
        CharacterPosition {
            z: position.z + 2.,
            ..position
        },
        3,
    );
    engine.max_log = engine.written;
    assert_eq!(
        dispatch(&mut engine, &fresh, 3401).unwrap_err(),
        "log_limit_reached"
    );
    let actor = engine.active.as_ref().unwrap();
    assert!(!actor.projectiles.get(3).unwrap().completed);
    assert!(!engine.projectile_cleanup_pending(actor, 3));
    assert!(engine.ground_runtime == before);
}

/// Guided Artillery's single point blast reaches the Escort through its
/// vehicle channel, ignores cover, and leaves a character in its radius alone.
#[test]
fn acquisition_guided_artillery_point_blast_destroys_the_escort_but_spares_characters() {
    use crate::domination_structural_world::{AreaDamageState, DamageWork};
    let mut engine = ground_blast_fixture(false);
    let position = engine.current_ground_vehicle(ESCORT).unwrap().position;
    let attacker = 0x0380_0000 | u32::from(engine.active.as_ref().unwrap().reservation.player);
    // The fixture's wall sits between this origin and the Escort; the point
    // blast has no cover ray. The character stands 15 m away, inside 30 m.
    let origin = [position.x + 5., position.y, position.z + 25.];
    let setup = Arc::clone(&engine.acquisition_gameplay.as_ref().unwrap().setup);
    let work = {
        let runtime = engine.acquisition_gameplay.as_ref().unwrap();
        let collision = runtime.blast_collision().unwrap();
        engine
            .collect_guided_artillery_blast(attacker, origin, 30., collision)
            .unwrap()
    };
    let DamageWork::Blast { observations, .. } = &work else {
        panic!("guided artillery must be a blast");
    };
    // Both of the Escort's collision roots overlap; nothing else does.
    assert!(!observations.is_empty());
    assert!(
        observations.iter().all(|seen| matches!(
            seen.target,
            crate::domination_structural_world::BlastTarget::Ground(_)
        )),
        "{observations:?}"
    );
    let before = engine.active.as_ref().unwrap().life.damage_health();
    let mut native = BTreeMap::new();
    let commit = engine
        .stage_domination_damage_with_ground(
            &mut AreaDamageState::default(),
            &mut native,
            Duration::from_millis(3400),
            std::slice::from_ref(&work),
            setup.ground_damage.as_ref(),
        )
        .unwrap();
    assert!(
        commit.changed_ground.contains(&ESCORT),
        "{:?}",
        commit.audit
    );
    assert_eq!(vehicle_damage(&engine).health_quarter_points, 0);
    assert_eq!(vehicle_damage(&engine).last_attacker, attacker);
    assert!(
        commit
            .audit
            .iter()
            .all(|row| row["on_character_hit"].is_null())
    );
    assert_eq!(engine.active.as_ref().unwrap().life.damage_health(), before);
}
