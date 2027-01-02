//! Domination ground vehicles a 2.12 world never sends: no body, blast or
//! respawn clearance, while their lifecycle goes on. Synthetic sources.
use super::*;
use crate::{
    acquisition_ground_effects::GroundFrame,
    acquisition_spawn_effects::Clearance,
    acquisition_vehicle_waves::VehicleWaves,
    acquisition_volume_damage::TargetKind,
    domination_fsp::{SpawnIdentity, VehicleHook},
    domination_structural_world::{BlastCollision, SequenceCollisionState},
    protocol_v212::{
        OptIn,
        live::{Dialect, LiveConfig},
    },
};

/// The client's families: v1.0, or a 2.12 world sending the named ones.
const V1: Option<&str> = None;
const DEPLOYED: Option<&str> = Some("emplacement,turret");
const WITH_GROUND: Option<&str> = Some("emplacement,turret,ground");

/// A motor-pool truck at [`TARGET`] and the player, on foot, at `at`.
fn world(families: Option<&str>, at: CharacterPosition) -> Engine<Vec<u8>> {
    let mut engine = fixture(MOTOR_POOL, 1, true);
    engine.v212 = families.map(|families| {
        Dialect::new(
            OptIn::from_value(Some("1")).unwrap(),
            LiveConfig::default()
                .with_vehicles(Some(families), None, None)
                .unwrap(),
        )
    });
    let spawn_hash = engine.spawn_catalog.as_ref().unwrap().source_sha256();
    engine.character_damage_rules = Some(
        character_damage_rules::Rules::from_json(
            &json!({
                "schema_version":1,"application_id":20231,"map_name":engine.map_name(),
                "game_type":2,"friendly_fire_multiplier":0.5,
                "provenance":{"spawn_catalog_sha256":spawn_hash.unwrap(),"source":"synthetic"}
            })
            .to_string(),
        )
        .unwrap(),
    );
    let map = engine.map_name().to_owned();
    let partition = crate::static_collision_partition::Partition::from_json(
        &json!({
            "format":"mag_static_filter_partition","schema_version":1,"map_name":map,
            "scope":"initial_compiled_collision_and_type1_terrain",
            "source":{"native_binding_sha256":"a".repeat(64),
                "root_inventory_sha256":"b".repeat(64),"level_archive_sha256":"c".repeat(64),
                "compiled_catalog_sha256":"d".repeat(64)},
            "root_count":1,"root_filters":[{"filter_info":9,"root_count":1}]
        })
        .to_string(),
    )
    .unwrap();
    engine
        .acquisition_static_partitions
        .insert(map, Arc::new(partition));
    engine
        .domination_gameplay
        .as_mut()
        .unwrap()
        .state
        .ground_respawn_physics = Some(Default::default());
    let actor = engine.active.as_mut().unwrap();
    actor
        .tracking
        .server_position(at, player_tracking::PositionOrigin::ServerSpawn, 1000);
    engine
}

fn alive_at_full_health(engine: &Engine<Vec<u8>>) -> bool {
    matches!(
        engine.active.as_ref().unwrap().life,
        CharacterLife::Alive {
            health_quarter_points: 400,
            ..
        }
    )
}

fn ground_bodies(engine: &Engine<Vec<u8>>) -> usize {
    engine
        .dynamic_collision_snapshot(u32::MAX)
        .unwrap()
        .bodies()
        .iter()
        .filter(|body| body.target.kind == TargetKind::GroundVehicle)
        .count()
}

/// Destroy the truck and run the vehicle update that sets off its blast.
/// Leaves the destroyed truck in the world.
fn blow_up_truck(engine: &mut Engine<Vec<u8>>) -> Vec<Value> {
    truck_blast(engine, false)
}

fn truck_blast(engine: &mut Engine<Vec<u8>>, wreck: bool) -> Vec<Value> {
    let mut ground = engine.ground_runtime.clone().unwrap();
    let key = ground.get(MOTOR_POOL).unwrap().key;
    ground
        .configure(
            key,
            ground::Capabilities {
                hulk_template: Some("invented-vehicle".into()),
                wreck_fades: wreck.then_some(ground::WreckFades {
                    fx_seconds: 3.,
                    hulk_seconds: 1.,
                }),
                destruction: Some(ground::Destruction {
                    damage: 300.,
                    full_radius: 8.,
                    half_radius: 4.,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    ground.apply_lethal(key, u32::MAX, !wreck).unwrap();
    if wreck {
        // Start the callback with a queued hulk, isolating the second blast.
        ground.update(key, 0., 10000).unwrap();
        ground.update(key, 0., 20000).unwrap();
        ground.admit_queued_respawn(key).unwrap();
    }
    let state = engine.domination_gameplay.as_ref().unwrap().state.clone();
    let mut rows = [0; 32];
    rows[6] = u32::MAX;
    let mut native = engine.owned_acquisition_characters();
    let update = engine
        .stage_ground_updates(
            GroundFrame {
                now: Duration::from_millis(if wreck { 16000 } else { 1100 }),
                dt: 0.,
                waves: &mut VehicleWaves::start(0, [20_000, 20_000]).unwrap(),
                policy: Some(&state.ground_damage),
                filter_row: rows[6],
                limits: Default::default(),
                domination_blast: Some((
                    BlastCollision {
                        filter_rows: &rows,
                        limits: Default::default(),
                        sequences: &SequenceCollisionState::default(),
                        material_costs: &Default::default(),
                        terrain_materials: None,
                    },
                    0.,
                )),
            },
            &mut ground,
            &mut native,
            &mut Default::default(),
        )
        .unwrap();
    // The vehicle itself is destroyed in every case.
    assert_eq!(
        ground.get(MOTOR_POOL).unwrap().state,
        if wreck { 6 } else { 5 }
    );
    engine.ground_runtime = Some(ground);
    update.audit
}

#[test]
fn only_a_sent_truck_hurts_a_player_when_it_blows_up() {
    let near = CharacterPosition { x: 5., ..TARGET };
    for (families, hurt) in [(V1, true), (WITH_GROUND, true), (DEPLOYED, false)] {
        let mut engine = world(families, near);
        let audit = blow_up_truck(&mut engine);
        assert_eq!(!alive_at_full_health(&engine), hurt, "{families:?}");
        let skipped = audit
            .iter()
            .any(|row| row["op"] == "domination_unsent_ground_blast_skipped");
        assert_eq!(skipped, !hurt, "{families:?}");
    }
}

#[test]
fn only_sent_vehicles_have_bodies() {
    let far = CharacterPosition { x: 20., ..TARGET };
    let all = ground_bodies(&world(V1, far));
    assert!(all > 0);
    assert_eq!(ground_bodies(&world(WITH_GROUND, far)), all);
    let hidden = world(DEPLOYED, far);
    assert_eq!(ground_bodies(&hidden), 0);
    // Still on the roster, so completeness checks keep holding.
    assert_eq!(
        hidden
            .dynamic_collision_snapshot(u32::MAX)
            .unwrap()
            .entity_count(),
        world(V1, far)
            .dynamic_collision_snapshot(u32::MAX)
            .unwrap()
            .entity_count()
    );
}

#[test]
fn a_frag_passes_a_truck_that_was_never_sent() {
    let far = CharacterPosition { x: 20., ..TARGET };
    for (families, health) in [(WITH_GROUND, 558), (DEPLOYED, 600)] {
        let mut engine = world(families, far);
        let wire = owner_terminal(&engine, 200);
        dispatch(&mut engine, &wire, 1100).unwrap();
        assert_eq!(
            damage_wire(&engine, MOTOR_POOL).health_quarter_points,
            health,
            "{families:?}"
        );
    }
}

#[test]
fn only_a_sent_truck_clears_its_spawn_of_players() {
    for (families, clears) in [(V1, true), (WITH_GROUND, true), (DEPLOYED, false)] {
        let mut engine = world(families, TARGET);
        let source = engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(MOTOR_POOL)
            .unwrap()
            .key;
        let mut filter_rows = [0; 32];
        filter_rows[6] = (1 << 6) | (1 << 21) | (1 << 22);
        filter_rows[21] = 1 << 6;
        let mut native = engine.owned_acquisition_characters();
        let (audit, _) = engine
            .stage_respawn_clearance(
                Clearance {
                    source,
                    physics: Default::default(),
                    filter_rows,
                    now: Duration::from_millis(1100),
                },
                &mut native,
                &mut Default::default(),
            )
            .unwrap();
        let at = engine.active.as_ref().unwrap().tracking.sample.unwrap();
        let untouched = alive_at_full_health(&engine) && at.position == TARGET;
        assert_eq!(!untouched, clears, "{families:?} {audit:?}");
        assert_eq!(audit.is_empty(), !clears, "{families:?}");
    }
}

#[test]
fn a_motor_pool_is_demolished_and_repaired_alike_whether_its_truck_is_sent() {
    let far = CharacterPosition { x: 60., ..TARGET };
    for families in [V1, WITH_GROUND, DEPLOYED] {
        let mut engine = world(families, far);
        let truck = engine.current_ground_vehicle(MOTOR_POOL).unwrap();
        let point = SpawnIdentity {
            native_id: 0x2380_0000 | u32::from(truck.spawn_point_index),
            token: truck.spawn_point_token,
        };
        let hook = |engine: &mut Engine<Vec<u8>>, hook| {
            let now = Duration::from_millis(1200);
            assert!(engine.run_motor_pool_hook(hook, point, now).unwrap());
            let truck = engine.ground_runtime.as_ref().unwrap();
            truck.get(MOTOR_POOL).unwrap().clone()
        };
        assert!(!hook(&mut engine, VehicleHook::OnFspDeactivate).spawn_cycle_enabled);
        blow_up_truck(&mut engine);
        let repaired = hook(&mut engine, VehicleHook::OnFspActivate);
        assert!(repaired.spawn_cycle_enabled, "{families:?}");
        assert_eq!(repaired.state, 2, "{families:?}");
        assert!(!repaired.is_dead(), "{families:?}");
        assert!(alive_at_full_health(&engine), "{families:?}");
    }
}

/// Domination's repaired motor pool.
#[test]
fn a_truck_appears_whoever_is_in_its_place() {
    use crate::acquisition_spawn_effects::clearance_tests::{Arrival, every_arrival_succeeds};
    let far = CharacterPosition { x: 60., ..TARGET };
    let now = Duration::from_millis(1200);
    let rows = |engine: &Engine<Vec<u8>>| {
        let mut rows = engine
            .domination_gameplay
            .as_ref()
            .unwrap()
            .state
            .filter_rows;
        rows[6] = (1 << 6) | (1 << 21) | (1 << 22);
        rows[21] = 1 << 6;
        rows
    };
    let destroyed = || {
        let mut engine = world(V1, far);
        blow_up_truck(&mut engine);
        let filter_rows = rows(&engine);
        let state = &mut engine.domination_gameplay.as_mut().unwrap().state;
        state.filter_rows = filter_rows;
        let catalog = engine.ground_vehicles.as_ref().unwrap();
        let place = catalog.vehicle(MOTOR_POOL).unwrap().position;
        Arrival { engine, place, now }
    };
    every_arrival_succeeds(destroyed, |engine| {
        let truck = engine.current_ground_vehicle(MOTOR_POOL).unwrap();
        let point = SpawnIdentity {
            native_id: 0x2380_0000 | u32::from(truck.spawn_point_index),
            token: truck.spawn_point_token,
        };
        engine.run_motor_pool_hook(VehicleHook::OnFspActivate, point, now)?;
        let ground = engine.ground_runtime.as_ref().unwrap();
        assert_eq!(ground.get(MOTOR_POOL).unwrap().state, 2);
        Ok(())
    });
}

#[test]
fn a_truck_that_blows_up_hurts_a_player_who_reports_not_ready() {
    let mut engine = world(V1, CharacterPosition { x: 5., ..TARGET });
    crate::spawn_progression::tests::report_ready(&mut engine, false, 1050);
    blow_up_truck(&mut engine);
    assert!(!alive_at_full_health(&engine));
}

#[test]
fn domination_wreck_blast_only_hurts_when_sent_on_1793() {
    for families in [V1, WITH_GROUND, DEPLOYED] {
        let mut engine = world(families, CharacterPosition { x: 5., ..TARGET });
        let audit = truck_blast(&mut engine, true);
        assert_eq!(
            !alive_at_full_health(&engine),
            families == WITH_GROUND,
            "{audit:?}"
        );
        assert_eq!(
            engine
                .ground_runtime
                .as_ref()
                .unwrap()
                .get(MOTOR_POOL)
                .unwrap()
                .wreck_cleared,
            families.is_some()
        );
    }
}

#[test]
fn domination_wreck_after_a_whole_skipped_wave_damages_the_helo_once() {
    for (already_queued, fail_helo) in [(true, false), (false, false), (false, true)] {
        let mut engine = world(
            Some("emplacement,turret,ground,helo"),
            CharacterPosition { x: 60., ..TARGET },
        );
        add_helo(&mut engine);
        let state = &mut engine.domination_gameplay.as_mut().unwrap().state;
        state.filter_rows[6] |= (1 << 6) | (1 << 21);
        state.filter_rows[21] = 1 << 6;
        let mut waves = VehicleWaves::start(0, [20000; 2]).unwrap();
        waves.tick(20000);
        let ground = engine.ground_runtime.as_mut().unwrap();
        // The repair fixture parks trucks one metre apart. Leave this spawn
        // clear so the next tick cannot be a spawn-blocker destruction.
        for index in 0..16 {
            if index != MOTOR_POOL {
                let vehicle = ground.get(index).unwrap();
                let mut pose = vehicle.pose;
                pose.position.z += 20.;
                ground.force_pose(vehicle.key, pose).unwrap();
            }
        }
        let key = ground.get(MOTOR_POOL).unwrap().key;
        ground
            .configure(
                key,
                ground::Capabilities {
                    hulk_template: Some("invented-vehicle".into()),
                    wreck_fades: Some(ground::WreckFades {
                        fx_seconds: 3.,
                        hulk_seconds: 1.,
                    }),
                    destruction: Some(ground::Destruction {
                        damage: 40.,
                        full_radius: 8.,
                        half_radius: 4.,
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        let destroyer = 0x0380_0001;
        ground.apply_lethal(key, destroyer, false).unwrap();
        ground.update(key, 0., 20000).unwrap();
        if already_queued {
            ground.update(key, 0., 40000).unwrap();
            ground.admit_queued_respawn(key).unwrap();
            waves.queue(1, key).unwrap();
        }
        state.vehicle_waves = Some(waves);
        state.helo.as_mut().unwrap().carriers[0]
            .damage
            .wire
            .last_attacker = 0x0380_0002;
        if !already_queued {
            engine.retire_vehicle_attacker(1);
        }
        if fail_helo {
            engine
                .domination_gameplay
                .as_mut()
                .unwrap()
                .state
                .helo_damage = None;
        }
        let audit = engine
            .run_ground_wave(Duration::from_millis(40100))
            .unwrap();
        assert_eq!(
            engine
                .ground_runtime
                .as_ref()
                .unwrap()
                .get(MOTOR_POOL)
                .unwrap()
                .state,
            2,
            "{audit:?}"
        );
        let damage = |e: &Engine<Vec<u8>>| {
            e.domination_gameplay
                .as_ref()
                .unwrap()
                .state
                .helo
                .as_ref()
                .unwrap()
                .carriers[0]
                .damage
                .wire
        };
        let after = damage(&engine);
        let hits: Vec<_> = audit
            .iter()
            .filter(|row| row["op"] == "domination_helo_radial_damage")
            .collect();
        if fail_helo {
            assert!(hits.is_empty());
            assert!(
                audit
                    .iter()
                    .any(|row| row["op"] == "domination_wreck_helo_damage_skipped")
            );
            assert_eq!(after.health_quarter_points, 400);
        } else {
            assert_eq!(hits.len(), 1, "{already_queued} {audit:?}");
            assert_eq!(
                hits[0]["attacker"],
                if already_queued { destroyer } else { u32::MAX }
            );
            assert!(after.health_quarter_points < 400);
        }
        assert_eq!(
            after.last_attacker,
            if already_queued {
                destroyer
            } else {
                0x0380_0002
            }
        );
        let next = engine
            .run_ground_wave(Duration::from_millis(40200))
            .unwrap();
        assert!(
            !next
                .iter()
                .any(|row| row["op"] == "domination_wreck_helo_damage_skipped")
        );
        let later = damage(&engine);
        assert_eq!(later.health_quarter_points, after.health_quarter_points);
        assert_eq!(later.last_attacker, after.last_attacker);
    }
}
