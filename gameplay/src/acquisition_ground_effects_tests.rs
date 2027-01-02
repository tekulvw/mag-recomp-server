//! Vehicle Update consumers through the same transaction used by the world tick.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn destruction_scene(wall: bool) -> collision::CollisionWorld {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "mag-destruction-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut instances = vec![json!({
        "id":"invented-floor", "vertices_xyz":[[950.,2.,980.],[1120.,2.,980.],[950.,2.,1080.],[1120.,2.,1080.]],
        "triangles":[[0,1,2],[1,2,3]]
    })];
    if wall {
        instances.push(json!({
            "id":"invented-blocking-wall", "vertices_xyz":[[1001.5,2.,995.],[1001.5,9.,995.],
                [1001.5,2.,1005.],[1001.5,9.,1005.]],"triangles":[[0,1,2],[1,2,3]]
        }));
    }
    std::fs::write(
        &path,
        json!({
            "format":"mag_collision_world", "schema_version":1, "coordinate_space":"world",
            "metadata":{"map_name":"synthetic_arena","build":"synthetic","provenance":["synthetic"],
                "unknowns":[],"coverage":"provisional"},
            "instances":instances,
        })
        .to_string(),
    )
    .unwrap();
    let world = collision::CollisionWorld::load(&path, Default::default()).unwrap();
    std::fs::remove_file(path).unwrap();
    world
}

fn destruction_fixture(wall: bool) -> Engine<Vec<u8>> {
    destruction_fixture_with_bot_origin(wall, false)
}

fn destruction_fixture_with_bot_origin(wall: bool, detached: bool) -> Engine<Vec<u8>> {
    let mut engine =
        ground_firearm_fixture(135., false).with_collision_world(destruction_scene(wall));
    let sha = engine
        .spawn_catalog
        .as_ref()
        .unwrap()
        .source_sha256()
        .unwrap();
    let rules = character_damage_rules::Rules::from_json(&json!({
        "schema_version":1,"application_id":20231,"map_name":"synthetic_arena","game_type":1,
        "friendly_fire_multiplier":0.5,"provenance":{"spawn_catalog_sha256":sha,"source":"synthetic"}
    }).to_string()).unwrap();
    engine = engine.with_character_damage_rules(rules).unwrap();
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(4).unwrap().key;
    runtime
        .configure(
            key,
            ground::Capabilities {
                destruction: Some(ground::Destruction {
                    damage: 70.,
                    full_radius: 8.,
                    half_radius: 4.,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let shooter = engine.active.as_mut().unwrap();
    let occupant = engine.peers.get_mut("synthetic-reservation-0000").unwrap();
    occupant.ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: 4,
        seat: 0,
    });
    for actor in [occupant, &mut *shooter] {
        actor.reservation.character.account_id = Some(format!(
            "invented-ground-actor-{}",
            actor.reservation.player
        ));
        actor
            .reservation
            .character
            .loadouts
            .as_mut()
            .unwrap()
            .inventories[0][12] = Some(3);
        actor.current_inventory_handle = Some(replication::InventoryHandle {
            update_id: 1,
            inventory_index: 0,
        });
        actor.spawned_loadout = actor.reservation.character.replication_loadout(
            &engine.item_catalog,
            0,
            actor.wire_profile,
        );
    }
    shooter.tracking.server_position(
        replication::CharacterPosition {
            x: 1003.,
            y: 3.,
            z: 1000.,
        },
        player_tracking::PositionOrigin::ServerExit,
        3300,
    );
    if detached {
        let source = crate::objective_control::BotPlantSource {
            player: 1,
            allocation: 23,
            life: 1,
            team: 1,
            world: 1,
            round: engine.round_number,
        };
        let runtime = engine.ground_runtime.as_mut().unwrap();
        runtime
            .apply_blast_with_bot_origin(key, 135., u32::MAX, Some(source))
            .unwrap();
    } else {
        ground_hit(&mut engine, 3300).unwrap();
    }
    engine
        .tick_acquisition_objectives(Duration::from_millis(3300), 3)
        .unwrap();
    assert_eq!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(4)
            .unwrap()
            .state,
        3
    );
    assert!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(4)
            .unwrap()
            .health_quarter_points
            > 0
    );
    engine
}

#[test]
fn acquisition_ground_effects_critical_death_kills_occupant_and_recapture_restores_same_vehicle() {
    let mut engine = destruction_fixture(false);
    enable_vehicle_xp(&mut engine);
    engine
        .active
        .as_mut()
        .unwrap()
        .reservation
        .character
        .frago_bonus_enabled = None;
    let key = engine.ground_runtime.as_ref().unwrap().get(4).unwrap().key;
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let ground = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(ground.key, key);
    assert_eq!(ground.state, 4);
    assert_eq!(ground.body, ground::Body::Inactive);
    let occupant = &engine.peers["synthetic-reservation-0000"];
    assert!(!occupant.life.is_alive());
    assert!(occupant.ground_seat.is_none());
    // The vehicle's death publishes the occupant leaving its seat.
    let terminal = crate::seated_death::tests::terminal_for(
        occupant.pending_shared.iter().map(Vec::as_slice),
        occupant.reservation.player,
        engine.wire_profile,
    );
    crate::seated_death::tests::assert_seated_exit(&terminal);
    assert_eq!(occupant.last_damage.last_attacker, 0x0380_0001);
    let world = engine.objective_world.as_ref().unwrap();
    assert_eq!(
        world.state(FIRST_CAPTURE),
        Some(ObjectiveState::Deactivated)
    );
    assert_eq!(
        world.state(FIRST_CAPTURE + 1),
        Some(ObjectiveState::Inactive)
    );
    let record = engine
        .writer
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|row| row["op"] == "acquisition_objective_tick" && row["timestamp_ms"] == 7300)
        .unwrap();
    let effects = record["effects"].as_array().unwrap();
    let ordered = [
        "KillOccupants",
        "DestructionExplosion",
        "RequestFspDeactivation",
        "RemovePhysics",
    ]
    .map(|phase| {
        effects
            .iter()
            .position(|row| {
                row["effect"]
                    .as_str()
                    .is_some_and(|effect| effect.starts_with(phase))
            })
            .unwrap()
    });
    assert!(ordered.windows(2).all(|pair| pair[0] < pair[1]));
    let victim_hp = engine
        .active
        .as_ref()
        .unwrap()
        .life
        .damage_health()
        .unwrap()
        .1;
    assert!(
        victim_hp > 0 && victim_hp < 400,
        "unoccluded on-foot player should take radial damage"
    );

    engine
        .tick_acquisition_objectives(Duration::from_millis(28_000), 5)
        .unwrap();
    assert_eq!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(4)
            .unwrap()
            .state,
        4
    );
    let shooter = engine.active.take().unwrap();
    engine.peers.insert(shooter.reservation.id.clone(), shooter);
    engine.active = engine.peers.remove("synthetic-reservation-0000");
    let actor = engine.active.as_mut().unwrap();
    actor.life = CharacterLife::Alive {
        generation: 2,
        health_quarter_points: 400,
    };
    actor.tracking.server_position(
        replication::CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerExit,
        28_100,
    );
    let request = protocol::ObjectiveInteraction {
        kind: protocol::ObjectiveInteractionKind::Activate,
        target_object_id: 0x0c80_0000 | u32::from(FIRST_CAPTURE),
        actor_index: 0,
        trigger_index: 0,
    };
    assert!(
        !dispatch(&mut engine, &request.encode(), 28_100)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        engine
            .objective_world
            .as_ref()
            .unwrap()
            .state(FIRST_CAPTURE),
        Some(ObjectiveState::Activating)
    );
    engine
        .tick_acquisition_objectives(Duration::from_millis(31_100), 6)
        .unwrap();
    engine.tick_acquisition_ground_registration(6).unwrap();
    let restored = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(restored.key, key);
    assert_eq!(restored.health_quarter_points, 600);
    assert!(engine.ground_vehicle_is_operational(4));

    // Recapture reused the allocation. A second lethal hit must pay again.
    let first = vehicle_awards(&engine);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].frago, None);
    let occupant = engine.active.take().unwrap();
    engine
        .peers
        .insert(occupant.reservation.id.clone(), occupant);
    engine.active = engine.peers.remove(&first[0].reservation_id);
    ground_hit(&mut engine, 31_200).unwrap();
    engine
        .tick_acquisition_objectives(Duration::from_millis(31_200), 7)
        .unwrap();
    engine
        .tick_acquisition_objectives(Duration::from_millis(35_200), 8)
        .unwrap();
    let rewards = vehicle_awards(&engine);
    assert_eq!(rewards.len(), 2);
    assert_ne!(rewards[0].reward_id, rewards[1].reward_id);
}

#[test]
fn acquisition_ground_effects_blocked_blast_and_failed_record_preserve_authority() {
    let mut engine = destruction_fixture(true);
    let ground = engine.ground_runtime.clone();
    engine.max_log = engine.written;
    assert_eq!(
        engine
            .tick_acquisition_objectives(Duration::from_millis(7300), 4)
            .err(),
        Some("log_limit_reached")
    );
    assert_eq!(engine.ground_runtime, ground);
    assert!(engine.peers["synthetic-reservation-0000"].life.is_alive());
    assert_eq!(
        engine
            .acquisition_gameplay
            .as_ref()
            .unwrap()
            .last_ground_update,
        Some(Duration::from_millis(3300))
    );

    let mut engine = destruction_fixture(true);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    assert!(!engine.peers["synthetic-reservation-0000"].life.is_alive());
    assert_eq!(
        engine
            .active
            .as_ref()
            .unwrap()
            .life
            .damage_health()
            .unwrap()
            .1,
        400
    );
}

#[test]
fn acquisition_ground_effects_delivery_inert_timer_advances_without_objective_changes() {
    let mut engine = delivery::delivery_fixture();
    delivery::position(&mut engine, 1000., 1040.);
    engine
        .tick_acquisition_objectives(Duration::from_millis(3400), 3)
        .unwrap();
    engine
        .tick_acquisition_objectives(Duration::from_millis(7400), 4)
        .unwrap();
    let v = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(v.state, 8);
    assert_eq!(v.inert_seconds, 8.);
    engine
        .tick_acquisition_objectives(Duration::from_millis(15400), 5)
        .unwrap();
    let v = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(v.state, 7);
    assert_eq!(v.body, ground::Body::Inactive);
}

#[test]
fn detached_bot_origin_reaches_ground_critical_occupant_blast_and_fsp() {
    let mut engine = destruction_fixture_with_bot_origin(false, true);
    let before = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    // First 100 ms critical tick reduces 15 HP by 0.45 before projection.
    assert_eq!(before.health_quarter_points, 58);
    let origin = before.bot_plant_source.unwrap();
    assert_eq!(origin.team, 1);

    // Use the second existing synthetic Escort allocation and its own source
    // spawn identity. Place it within the first vehicle's inner blast radius.
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let second = runtime.get(5).unwrap();
    let second_key = second.key;
    let respawn = ground::QualifiedRespawn {
        spawn_point_index: second.source_spawn_point_index,
        spawn_point_token: second.source_spawn_point_token,
        active: true,
        pose: ground::Pose {
            position: replication::CharacterPosition {
                x: 997.,
                y: 3.,
                z: 1000.,
            },
            rotation: second.pose.rotation,
        },
    };
    runtime
        .respawn_existing(second_key, respawn, false)
        .unwrap();
    runtime.update(second_key, 0., 0).unwrap();

    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let ground = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(ground.state, 4);
    assert_eq!(ground.bot_plant_source, Some(origin));
    assert_eq!(ground.damage_wire().last_attacker, u32::MAX);
    let second = engine.ground_runtime.as_ref().unwrap().get(5).unwrap();
    assert_eq!(second.key, second_key);
    let second_hp = second.health_quarter_points;
    assert_eq!(second.bot_plant_source, Some(origin));
    assert_eq!(second.damage_wire().last_attacker, u32::MAX);
    let occupant = &engine.peers["synthetic-reservation-0000"];
    assert!(!occupant.life.is_alive());
    assert_eq!(occupant.last_damage.last_attacker, u32::MAX);
    let nearby = engine.active.as_ref().unwrap();
    assert!(nearby.life.damage_health().unwrap().1 < 400);
    assert_eq!(nearby.last_damage.last_attacker, u32::MAX);
    let record = engine
        .writer
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|row| row["op"] == "acquisition_objective_tick" && row["timestamp_ms"] == 7300)
        .unwrap();
    let effects = record["effects"].as_array().unwrap();
    let chained: Vec<_> = effects
        .iter()
        .filter(|row| {
            row["op"] == "acquisition_destruction_ground_blast"
                && row["target"] == second_key.object_id()
        })
        .collect();
    // This legacy destruction collector emits one dose for each overlapping
    // represented root. Each root observes the same model-origin falloff.
    assert_eq!(chained.len(), 2, "{chained:?}");
    assert_ne!(chained[0]["root"], chained[1]["root"]);
    assert!(chained.iter().all(|row| row["hp"] == 43.75));
    assert_eq!(second_hp, 250); // 150 HP minus two positive 43.75 HP root doses.
    assert!(effects.iter().any(|row| {
        row["op"] == "acquisition_ground_forced_fsp_source"
            && row["source_team"] == 1
            && row["attacker"] == u32::MAX
    }));
}

#[test]
fn detached_ground_damage_origin_survives_repair_and_changes_only_on_applied_damage() {
    let mut engine = ground_firearm_fixture(0., false);
    let source = crate::objective_control::BotPlantSource {
        player: 1,
        allocation: 23,
        life: 1,
        team: 1,
        world: 1,
        round: engine.round_number,
    };
    let ground = engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(4).unwrap().key;
    ground
        .apply_blast_with_bot_origin(key, 50., u32::MAX, Some(source))
        .unwrap();
    assert_eq!(ground.get(4).unwrap().bot_plant_source, Some(source));
    ground.heal_percent(key, 2.).unwrap();
    assert_eq!(ground.get(4).unwrap().bot_plant_source, Some(source));
    assert!(
        ground
            .apply_explosion_damage(key, 0., 0x0380_0001)
            .unwrap()
            .is_empty()
    );
    assert_eq!(ground.get(4).unwrap().bot_plant_source, Some(source));
    ground.apply_explosion_damage(key, 1., 0x0380_0001).unwrap();
    assert_eq!(ground.get(4).unwrap().bot_plant_source, None);
    assert_eq!(
        ground.get(4).unwrap().damage_wire().last_attacker,
        0x0380_0001
    );
}

/// A client may say at any time that it is not ready. Its living character is
/// killed with the vehicle it sits in like any other, and the world goes on.
#[test]
fn a_dying_vehicle_kills_an_occupant_who_reports_not_ready() {
    let mut engine = destruction_fixture(false);
    let occupant = "synthetic-reservation-0000";
    peer_reports_ready(&mut engine, occupant, false, 7250);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let occupant = &engine.peers[occupant];
    assert!(!occupant.life.is_alive());
    assert!(occupant.ground_seat.is_none());
}

#[test]
fn a_dying_vehicles_blast_hurts_a_player_who_reports_not_ready() {
    let mut engine = destruction_fixture(false);
    report_ready(&mut engine, false, 7250);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let life = engine.active.as_ref().unwrap().life;
    assert!(life.damage_health().unwrap().1 < 400);
}

fn vehicle_awards(engine: &Engine<Vec<u8>>) -> Vec<progression::RewardEvent> {
    engine
        .pending_reward_batch()
        .into_iter()
        .filter(|r| serde_json::to_value(r.kind).unwrap() == "enemy_vehicle_destroyed")
        .collect()
}

fn enable_vehicle_xp(engine: &mut Engine<Vec<u8>>) {
    let actor = engine.active.as_mut().unwrap();
    let character = &mut actor.reservation.character;
    character.character_id = Some(77);
    character.account_id = Some("synthetic-destroyer".into());
    character.frago_bonus_enabled = Some(true);
    character.vehicle_destroyed_rewards_enabled = Some(true);
    crate::frago_tests::configure_geometry(engine);
}

#[test]
fn vehicle_xp_only_on_recorded_destruction_and_one_ack() {
    let mut engine = destruction_fixture(true);
    let hello = engine.describe_worker("vehicle-test".into(), false);
    assert!(
        hello
            .capabilities
            .iter()
            .any(|c| c == "vehicle_destroyed_rewards_v1")
    );
    enable_vehicle_xp(&mut engine);
    engine
        .acquisition_gameplay
        .as_mut()
        .unwrap()
        .state
        .squad_mut(16)
        .unwrap()
        .assignment
        .tagged_object = 0x0100_0004;
    assert!(vehicle_awards(&engine).is_empty());
    let limit = engine.max_log;
    engine.max_log = engine.written;
    assert_eq!(
        engine
            .tick_acquisition_objectives(Duration::from_millis(7300), 4)
            .err(),
        Some("log_limit_reached")
    );
    assert!(vehicle_awards(&engine).is_empty());
    engine.max_log = limit;
    engine.failed = false;
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let awards = vehicle_awards(&engine);
    assert_eq!(awards.len(), 1);
    assert_eq!(
        (awards[0].player_id, awards[0].units, awards[0].frago),
        (1, 1, Some(true))
    );
    assert_eq!(awards[0].kind.statistic(), Some(18));
    engine
        .tick_acquisition_objectives(Duration::from_millis(8000), 5)
        .unwrap();
    assert_eq!(vehicle_awards(&engine).len(), 1);
    for _ in 0..2 {
        let response = crate::extended_objective_reward_tests::ack(&mut engine, &awards[0]);
        assert!(response.ok, "{:?}", response.error);
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(actor.reward_statistics.get(&18), Some(&1));
        assert_eq!(actor.reward_statistics.get(&3), Some(&20));
        assert_eq!(actor.match_experience, 40);
    }
}

#[test]
fn vehicle_xp_legacy_admission_and_detached_bot_are_unpaid() {
    for detached in [false, true] {
        let mut engine = destruction_fixture_with_bot_origin(true, detached);
        if detached {
            enable_vehicle_xp(&mut engine);
        }
        engine
            .tick_acquisition_objectives(Duration::from_millis(7300), 4)
            .unwrap();
        assert!(vehicle_awards(&engine).is_empty());
    }
}

#[test]
fn vehicle_xp_domination_helo_destruction_uses_its_current_order_once() {
    let mut engine =
        crate::domination_structural_world::hospital_rocket_helo_damage::tests::frag_fixture(true);
    engine.match_started = true;
    enable_vehicle_xp(&mut engine);
    let player = engine.active.as_ref().unwrap().reservation.player;
    let state = &mut engine.domination_gameplay.as_mut().unwrap().state;
    let carrier = &mut state.helo.as_mut().unwrap().carriers[0];
    let profile = state
        .helo_damage
        .as_ref()
        .unwrap()
        .profile(carrier.source.faction)
        .unwrap();
    let thresholds = engine
        .bunker_world
        .as_ref()
        .unwrap()
        .damage_catalog()
        .rules();
    assert!(
        carrier
            .damage
            .apply(
                carrier.published_state,
                profile,
                thresholds,
                crate::domination_helo_damage::DamageDose {
                    hp: 200.,
                    attacker: 0x0380_0000 | u32::from(player),
                    allocation: Some(engine.active.as_ref().unwrap().allocation_sequence),
                    location_and_type: 0xa0,
                    source_object: u32::MAX,
                    user_data: 0,
                }
            )
            .unwrap()
    );
    state.assignments[16]
        .as_mut()
        .unwrap()
        .assignment
        .tagged_object = 0x0280_0000 | u32::from(carrier.source.object_index);
    engine
        .tick_domination_objectives(Duration::from_millis(1010), 2)
        .unwrap();
    let awards = vehicle_awards(&engine);
    assert_eq!(awards.len(), 1);
    assert_eq!((awards[0].player_id, awards[0].frago), (player, Some(true)));
    engine
        .tick_domination_objectives(Duration::from_millis(1020), 3)
        .unwrap();
    assert_eq!(vehicle_awards(&engine).len(), 1);
}

#[test]
fn vehicle_xp_rejects_friendly_reused_slot_non_retail_and_disabled_admissions() {
    for case in [
        "friendly",
        "reused",
        "prototype",
        "disabled",
        "missing_account",
    ] {
        let mut engine = destruction_fixture(true);
        enable_vehicle_xp(&mut engine);
        let actor = engine.active.as_mut().unwrap();
        match case {
            "friendly" => {
                actor.squad_catalog = engine.peers["synthetic-reservation-0000"]
                    .squad_catalog
                    .clone()
            }
            "reused" => actor.allocation_sequence += 1,
            "prototype" => actor.wire_profile = wire_profile::WireProfile::prototype(),
            "disabled" => {
                actor
                    .reservation
                    .character
                    .vehicle_destroyed_rewards_enabled = Some(false)
            }
            "missing_account" => actor.reservation.character.account_id = None,
            _ => unreachable!(),
        }
        engine
            .tick_acquisition_objectives(Duration::from_millis(7300), 4)
            .unwrap();
        assert!(vehicle_awards(&engine).is_empty(), "{case}");
    }
}

#[test]
fn vehicle_xp_domination_pays_for_the_enemy_apc_but_not_a_friendly_motor_pool_vehicle() {
    let mut engine = crate::domination_structural_world::combined_ground_rocket_fixture(true);
    engine.match_started = true;
    enable_vehicle_xp(&mut engine);
    engine.objective_catalog.as_mut().unwrap().frago = None;
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.team(), 1);
    let attacker = 0x0380_0000 | u32::from(actor.reservation.player);
    let runtime = engine.ground_runtime.as_mut().unwrap();
    for index in [0, 8] {
        let key = runtime.get(index).unwrap().key;
        runtime
            .configure(
                key,
                ground::Capabilities {
                    destruction: Some(ground::Destruction {
                        damage: 0.,
                        full_radius: 0.,
                        half_radius: 0.,
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        runtime.apply_lethal(key, attacker, true).unwrap();
        runtime.bind_attacker(index, Some(actor.allocation_sequence));
    }
    engine
        .tick_domination_objectives(Duration::from_millis(1100), 2)
        .unwrap();
    let rewards = vehicle_awards(&engine);
    assert_eq!(rewards.len(), 1);
    let record: Value = serde_json::from_slice(
        engine
            .writer
            .split(|&b| b == b'\n')
            .rfind(|line| !line.is_empty())
            .unwrap(),
    )
    .unwrap();
    assert!(
        record["character_effects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["op"] == "vehicle_destroyed_reward"
                && row["vehicle"] == 0x0100_0000
                && row["reward"]["reward_id"] == rewards[0].reward_id)
    );
    assert_eq!(rewards[0].frago, None);
}
