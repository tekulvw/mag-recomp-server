//! Authenticated Domination Structural repair callbacks with synthetic assets.
use super::*;
use crate::{
    CharacterLife, DecodedEvent, Direction, Engine, OutboundMessage, Transport,
    acquisition_structural::connected_tests::{
        assert_tool_completion_counters, bind_repair_counter_squad, select_tool_actor,
        terrain_and_assets,
    },
    domination_gameplay_effects::{OwnedAssignment, Structural},
    domination_gameplay_provider::{State, World},
    domination_structural_world::SequenceCollisionState,
    objective_catalog::ObjectiveRepairRule,
    progression::RewardKind,
    spawn_progression::{engine, ready, reserve},
    structural_repair_authority::tests::{
        equip_synthetic_repair_kit, synthetic_repair_bunker_world,
    },
};

pub(crate) fn repair_fixture() -> Engine<Vec<u8>> {
    let (mut runtime, _, spawns, round) = fixture();
    runtime.started = true;
    let mut objectives = (*runtime.setup.catalog).clone();
    objectives.objects[0].initial_state = ObjectiveState::Completed as u8;
    objectives.objects[0].repair = Some(ObjectiveRepairRule {
        owner_team: 1,
        can_repair: true,
        repair_ms: 1000,
        minimum_repair_ms: 1000,
    });
    let structural = structural_fixture(&objectives, 0., 0.);
    let (assets, terrain_materials) = terrain_and_assets(structural.catalog());
    let mut engine = engine();
    reserve(&mut engine, 0);
    equip_synthetic_repair_kit(&mut engine);
    engine.bunker_world = Some(synthetic_repair_bunker_world());
    let actor = engine.active.as_mut().unwrap();
    ready(actor);
    actor.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    actor.squad_catalog = Arc::new(spawns.for_squad(16).unwrap());
    actor.reservation.character.account_id = Some("synthetic-repairer".into());
    actor.reservation.character.repair_rewards_enabled = Some(true);
    actor.reservation.character.frago_action_bonus_enabled = Some(true);
    engine.match_started = true;
    objectives.frago = Some(serde_json::from_value(json!({
        "schema_version":1,"map_name":"synthetic","game_type":2,
        "source":{"authored_catalog_sha256":objectives.source().authored_catalog_sha256,
            "progression_catalog_sha256":"b".repeat(64),"source_image_sha256":objectives.source().source_image_sha256},
        "vehicle_range":7.,"objectives":[{"object_index":0,"position":[1.,2.,1.],"radius":5.},
            {"object_index":1,"position":[2.,2.,1.],"radius":5.}]
    })).unwrap());
    engine.objective_world = Some(ObjectiveWorld::new(&objectives));
    engine.objective_catalog = Some(objectives.clone());
    engine.spawn_catalog = Some(spawns);
    engine.domination_round = Some(round);
    let mut assignments = [None; 32];
    assignments[16] = Some(OwnedAssignment {
        assignment: crate::acquisition_objective_runtime::Assignment {
            primary_index: 1,
            tagged_object: u32::MAX,
        },
        manual_tag: u32::MAX,
    });
    engine.domination_gameplay = Some(World {
        runtime,
        state: State {
            objectives: Arc::new(objectives),
            structural,
            assets,
            hospital_hulks: None,
            hospital_blast_areas: None,
            hospital_turret_yaws: Default::default(),
            hospital_rocket_ground: None,
            hospital_rocket_helo_areas: None,
            helo_frag_damage_areas: None,
            frag_character_blast: false,
            frag_ground_areas: None,
            human_static_resupply: None,
            projectile_contacts: None,
            helo: None,
            helo_collision: None,
            helo_damage: None,
            root_poses: Default::default(),
            trigger_positions: Default::default(),
            filter_rows: [0; 32],
            terrain_materials,
            ground_respawn_physics: None,
            ground_damage: Arc::new(
                serde_json::from_value(json!({
                    "friendly_fire_multiplier":0.25,"profiles":[],
                    "areas":vec![json!({"armor_area":0,"multiplier":1.});16]
                }))
                .unwrap(),
            ),
            ground_capabilities: Default::default(),
            ground_material_penetration: 0.,
            vehicle_waves: None,
            published_vehicle_deadlines: Default::default(),
            last_ground_update: None,
            known_empty_vehicle_spawns: Default::default(),
            disabled_helo_spawns: Default::default(),
            platoons: Default::default(),
            assignments,
            ability_enabled: [u16::MAX; 8],
            collisions: SequenceCollisionState::default(),
            initial_collisions: Default::default(),
            area: Default::default(),
        },
    });
    engine
}

fn structural_fixture(
    objectives: &ObjectiveCatalog,
    area_radius: f32,
    area_value: f32,
) -> Structural {
    blast_structural_fixture(objectives, 0., area_radius, area_value)
}

/// The synthetic structural effects with an instantaneous blast of
/// `blast_radius` metres (both damage radii).
pub(crate) fn blast_structural_fixture(
    objectives: &ObjectiveCatalog,
    blast_radius: f32,
    area_radius: f32,
    area_value: f32,
) -> Structural {
    let states = [
        "Inactive",
        "Deactivated",
        "Activating",
        "Activated",
        "Deactivating",
        "Repairing",
        "Repaired",
        "Completed",
        "Locked",
        "Retaking",
        "Retaken",
        "CancelRetaken",
    ];
    let asset_hash = "a".repeat(64);
    let pose = json!({"translation":[1.,2.,1.],"rotation":[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]]});
    let placements = ["0x0000000a", "0x0000000b"]
        .map(|token| json!({"objective_token":token,"definition_token":"0x000000aa","pose":pose}));
    Structural::from_json(&json!({
        "schema":"mag_domination_structural_effect_inputs_v1","map":"synthetic",
        "metadata_sha256":objectives.source().authored_catalog_sha256,"level_archive_sha256":asset_hash,
        "level_clv_sha256":asset_hash,"global_data_sha256":asset_hash,"physics_sha256":asset_hash,
        "collision_resources":{},"unresolved_collision_tokens":[],
        "definitions":{"0x000000aa":{"definition_sha256":asset_hash,
            "state_sequence_indices":BTreeMap::from_iter(states.map(|name| (name,-2))),
            "sequence_tokens":[],"blast_properties":{"SubType":1,"FullDamageRadius":blast_radius,
                "HalfDamageRadius":blast_radius,"DamageValue":0.,"MaterialPenetration":0.,
                "CharacterDamageOverTimeRadius":area_radius,"CharacterDamageOverTimeValue":area_value}}},
        "placements":placements,"sequences":{}
    }).to_string(), objectives, "synthetic", &asset_hash, &asset_hash).unwrap()
}

#[test]
fn domination_apc_startup_gate_requires_visibility_only_for_active_structural_area_damage() {
    use crate::spawn_progression::tests::ground_vehicle_runtime::domination_apc_catalog;

    let (runtime, ..) = fixture();
    let objectives = &runtime.setup.catalog;
    let unqualified = domination_apc_catalog(false);
    for (radius, value) in [(0., 0.), (0., 5.), (5., 0.)] {
        assert_eq!(
            structural_fixture(objectives, radius, value).validate_ground_area_seats(&unqualified),
            Ok(())
        );
    }
    let active = structural_fixture(objectives, 5., 5.);
    assert_eq!(
        active.validate_ground_area_seats(&unqualified),
        Err("domination_structural_ground_seat_visibility_required")
    );
    assert_eq!(
        active.validate_ground_area_seats(&domination_apc_catalog(true)),
        Ok(())
    );
}

pub(crate) fn repair(
    engine: &mut Engine<Vec<u8>>,
    now_ms: u64,
) -> Result<Vec<OutboundMessage>, &'static str> {
    let wire = [0x02, 0x1d, 0x0c, 0x80, 0x00, 0x00];
    let actor = engine.active.as_ref().unwrap();
    let event = crate::events::EventInput {
        reservation_id: actor.reservation.id.clone(),
        world_id: actor.reservation.world,
        player_id: actor.reservation.player,
        transport: Transport::Tcp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(&wire),
    };
    let decoded = DecodedEvent::with_profile(&wire, event.player_id, engine.wire_profile, false);
    engine.handle_event(event, &decoded, test_time(now_ms), 1)
}

#[test]
fn accepted_structural_queue_credits_repaired_object_context_before_hp_changes() {
    let mut engine = repair_fixture();
    let messages = repair(&mut engine, 200).unwrap();
    let world = engine.objective_world.as_ref().unwrap();
    assert_eq!(world.state(0), Some(ObjectiveState::Completed));
    assert_eq!(world.snapshot(1, 0).objectives[0].health_percent, 0);
    let rewards = engine.pending_reward_batch();
    assert_eq!(rewards.len(), 1);
    assert_eq!(rewards[0].kind, RewardKind::RepairUnits);
    assert_eq!(rewards[0].units, 1);
    assert_eq!(rewards[0].frago, Some(true));
    assert!(
        messages
            .iter()
            .any(|message| message.payload_hex == "02040000012301")
    );
}

#[test]
fn enemy_actor_and_covered_queue_leave_repair_credit_unchanged() {
    let mut engine = repair_fixture();
    let spawns = engine.spawn_catalog.as_ref().unwrap();
    let owner = engine.active.as_ref().unwrap().squad_catalog.clone();
    engine.active.as_mut().unwrap().squad_catalog = Arc::new(spawns.for_squad(0).unwrap());
    assert_eq!(
        repair(&mut engine, 200).unwrap_err(),
        "structural_repair_requires_live_owner"
    );
    assert_eq!(engine.active.as_ref().unwrap().repair_credit.sequence, 0);
    assert!(engine.pending_reward_batch().is_empty());
    engine.active.as_mut().unwrap().squad_catalog = owner;
    repair(&mut engine, 200).unwrap();
    let accepted = engine.pending_reward_batch();
    assert!(repair(&mut engine, 201).unwrap().is_empty());
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.repair_credit.sequence, 1);
    assert_eq!(actor.reward_statistics.get(&35), Some(&1));
    assert_eq!(engine.pending_reward_batch(), accepted);
}

#[test]
fn covered_repair_latch_uses_the_domination_record_boundary() {
    let mut engine = repair_fixture();
    repair(&mut engine, 200).unwrap();
    let world = engine.objective_world.as_mut().unwrap();
    let begin = test_time(200);
    world.begin_native_tick(begin);
    world.tick_native_object(0, begin, &BTreeMap::new());
    world.take_native_entries();
    assert_eq!(world.state(0), Some(ObjectiveState::Repairing));
    world
        .stage_repair(
            0x0c80_0000,
            crate::domination_repair_runtime::Authority {
                actor: crate::domination_objective_runtime::Actor {
                    player: 77,
                    generation: 4,
                    team: 1,
                },
                live: true,
                tool_active: true,
                repair_rate: 1.,
            },
        )
        .unwrap();
    let credit_before = engine.active.as_ref().unwrap().repair_credit;
    let rewards_before = engine.pending_reward_batch();
    let completion_actor = |engine: &Engine<Vec<u8>>| {
        let mut world = engine.objective_world.clone().unwrap();
        let finish = test_time(1200);
        world.begin_native_tick(finish);
        world.tick_native_object(0, finish, &BTreeMap::new());
        let entry = world.take_native_entries().pop().unwrap();
        assert_eq!(entry.delta.state_actor.state, ObjectiveState::Repaired);
        entry.reward_actor
    };

    let limit = engine.max_log;
    engine.max_log = engine.written;
    assert_eq!(repair(&mut engine, 201).unwrap_err(), "log_limit_reached");
    assert_eq!(completion_actor(&engine), Some(77));

    engine.max_log = limit;
    engine.failed = false;
    assert!(repair(&mut engine, 201).unwrap().is_empty());
    assert_eq!(completion_actor(&engine), Some(0));
    assert_eq!(engine.active.as_ref().unwrap().repair_credit, credit_before);
    assert_eq!(engine.pending_reward_batch(), rewards_before);
}

#[test]
fn recorded_tool_repair_completion_credits_last_repairer_and_tagged_leader() {
    let mut e = repair_fixture();
    e.ground_runtime = Some(Default::default());
    let setup = &mut e.domination_gameplay.as_mut().unwrap().state;
    Arc::make_mut(&mut setup.known_empty_vehicle_spawns).insert(2);
    setup.ground_respawn_physics = Some(Default::default());

    let defenders = e.active.as_ref().unwrap().squad_catalog.clone();
    e.item_catalog = engine().item_catalog;
    reserve(&mut e, 1);
    let last = e.active.as_mut().unwrap();
    ready(last);
    last.squad_catalog = defenders;
    last.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    equip_synthetic_repair_kit(&mut e);
    let squad = bind_repair_counter_squad(&mut e, 0);

    select_tool_actor(&mut e, "synthetic-reservation-0000");
    repair(&mut e, 200).unwrap();
    e.tick_domination_objectives(test_time(200), 1).unwrap();
    assert_eq!(
        e.objective_world.as_ref().unwrap().state(0),
        Some(ObjectiveState::Repairing)
    );
    repair(&mut e, 201).unwrap();
    select_tool_actor(&mut e, "synthetic-reservation-0001");
    assert!(repair(&mut e, 202).unwrap().is_empty());
    e.domination_gameplay
        .as_mut()
        .unwrap()
        .set_manual_tag(
            squad,
            0x0c80_0000,
            e.objective_world.as_ref().unwrap(),
            e.spawn_catalog.as_ref().unwrap(),
            crate::replication::MatchPhase::Playing,
        )
        .unwrap();
    assert_tool_completion_counters(&e, 0);

    let finish = test_time(1200);
    let limit = e.max_log;
    e.max_log = e.written;
    assert_eq!(
        e.tick_domination_objectives(finish, 1).unwrap_err(),
        "log_limit_reached"
    );
    assert_eq!(
        e.objective_world.as_ref().unwrap().state(0),
        Some(ObjectiveState::Repairing)
    );
    assert_tool_completion_counters(&e, 0);

    e.max_log = limit;
    e.failed = false;
    let rewards = e.pending_reward_batch();
    e.tick_domination_objectives(finish, 1).unwrap();
    let row = e
        .objective_world
        .as_ref()
        .unwrap()
        .snapshot(1, 1200)
        .objectives[0];
    assert_eq!(row.state_actor.state, ObjectiveState::Repaired);
    assert_eq!(row.state_actor.actor_index, 1);
    assert_tool_completion_counters(&e, 1);
    e.tick_domination_objectives(test_time(1201), 1).unwrap();
    assert_tool_completion_counters(&e, 1);
    assert_eq!(e.pending_reward_batch(), rewards);
}

#[test]
fn failed_record_rolls_back_the_structural_queue_and_repair_credit() {
    let mut engine = repair_fixture();
    let limit = engine.max_log;
    engine.max_log = engine.written;
    assert_eq!(repair(&mut engine, 200).unwrap_err(), "log_limit_reached");
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.repair_credit, Default::default());
    assert!(!actor.reward_statistics.contains_key(&35));
    assert!(engine.pending_reward_batch().is_empty());
    engine.max_log = limit;
    engine.failed = false;
    repair(&mut engine, 200).unwrap(); // A leaked full contribution would reject the retry.
    assert_eq!(engine.pending_reward_batch().len(), 1);
    assert_eq!(engine.active.as_ref().unwrap().repair_credit.sequence, 1);
}

fn last_record(engine: &Engine<Vec<u8>>) -> serde_json::Value {
    serde_json::from_slice(
        engine
            .writer
            .split(|&b| b == b'\n')
            .rfind(|r| !r.is_empty())
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn tool_packet_in_flight_when_the_repairer_dies_is_an_audited_denial() {
    let mut engine = repair_fixture();
    engine.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 1 };
    let credit = engine.active.as_ref().unwrap().repair_credit;
    // Medius ends the session on any event error, so the late packet
    // must be refused as gameplay, not as a protocol failure.
    assert!(repair(&mut engine, 200).unwrap().is_empty());
    let record = last_record(&engine);
    assert_eq!(record["op"], "domination_structural_repair");
    assert_eq!(
        record["gameplay_denial"],
        "structural_repair_requires_live_actor"
    );
    let world = engine.objective_world.as_ref().unwrap();
    assert_eq!(world.state(0), Some(ObjectiveState::Completed));
    assert_eq!(engine.active.as_ref().unwrap().repair_credit, credit);
    assert!(engine.pending_reward_batch().is_empty());
}

#[test]
fn tool_packet_after_the_structure_is_repaired_is_an_audited_denial() {
    let mut e = repair_fixture();
    e.ground_runtime = Some(Default::default());
    let setup = &mut e.domination_gameplay.as_mut().unwrap().state;
    Arc::make_mut(&mut setup.known_empty_vehicle_spawns).insert(2);
    setup.ground_respawn_physics = Some(Default::default());
    repair(&mut e, 200).unwrap();
    e.tick_domination_objectives(test_time(200), 1).unwrap();
    repair(&mut e, 201).unwrap();
    e.tick_domination_objectives(test_time(1200), 1).unwrap();
    let world = e.objective_world.as_ref().unwrap();
    assert_eq!(world.state(0), Some(ObjectiveState::Repaired));
    let snapshot = world.snapshot(1, 1700).objectives[0];
    let credit = e.active.as_ref().unwrap().repair_credit;
    let rewards = e.pending_reward_batch();

    // The held tool fires again before the client sees the Repaired state.
    assert!(repair(&mut e, 1700).unwrap().is_empty());
    let record = last_record(&e);
    assert_eq!(record["op"], "domination_structural_repair");
    assert_eq!(
        record["gameplay_denial"],
        "structural_objective_not_repairable"
    );
    let world = e.objective_world.as_ref().unwrap();
    assert_eq!(world.snapshot(1, 1700).objectives[0], snapshot);
    assert_eq!(e.active.as_ref().unwrap().repair_credit, credit);
    assert_eq!(e.pending_reward_batch(), rewards);
}

#[test]
fn packets_in_flight_across_a_match_restart_keep_the_session() {
    let mut engine = repair_fixture();
    engine.domination_gameplay.as_mut().unwrap().runtime.reset();
    assert!(repair(&mut engine, 200).unwrap().is_empty());
    assert_eq!(
        last_record(&engine)["gameplay_denial"],
        "domination_gameplay_not_started"
    );
    let actor = engine.active.as_ref().unwrap();
    let wire = protocol::ObjectiveInteraction {
        target_object_id: 0x0c80_0000,
        kind: protocol::ObjectiveInteractionKind::Activate,
        actor_index: actor.reservation.player,
        trigger_index: 0,
    }
    .encode();
    let event = crate::events::EventInput {
        reservation_id: actor.reservation.id.clone(),
        world_id: actor.reservation.world,
        player_id: actor.reservation.player,
        transport: Transport::Udp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(&wire),
    };
    let decoded = DecodedEvent::with_profile(&wire, event.player_id, engine.wire_profile, false);
    let messages = engine
        .handle_event(event, &decoded, test_time(201), 1)
        .unwrap();
    let reply =
        protocol::ObjectiveInteraction::decode(&protocol::decode_hex(&messages[0].payload_hex))
            .unwrap();
    assert_eq!(reply.kind, protocol::ObjectiveInteractionKind::Nak);
    let record = last_record(&engine);
    assert_eq!(record["op"], "objective_interaction");
    assert_eq!(record["gameplay_denial"], "domination_gameplay_not_started");
}

#[test]
fn interaction_reach_repairs_the_target_surface_away_from_the_charge_box() {
    let mut engine = repair_fixture();
    crate::objective_control::trigger_box_tests::enable_v212(&mut engine);
    // Spawned at (100, 3, 100), far from the charge box. The synthetic tool
    // travels four metres with a two-metre radius.
    let place = |engine: &mut Engine<Vec<u8>>, index, x| {
        engine
            .domination_gameplay
            .as_mut()
            .unwrap()
            .state
            .collisions
            .synthetic_structure_roof(index, [x, 3., 100.], 1., None);
    };
    place(&mut engine, 1, 100.);
    place(&mut engine, 0, 107.1);
    repair(&mut engine, 200).unwrap();
    assert_eq!(
        engine.last_gameplay_denial,
        Some("structural_repair_out_of_range")
    );
    assert!(engine.pending_reward_batch().is_empty());
    place(&mut engine, 0, 106.9);
    repair(&mut engine, 1500).unwrap();
    assert_eq!(engine.pending_reward_batch().len(), 1);
}

#[test]
fn interaction_reach_exhausted_surface_budget_denies_repair_without_session_error() {
    let mut engine = repair_fixture();
    crate::objective_control::trigger_box_tests::enable_v212(&mut engine);
    let triangles = vec![[0, 1, 2]; crate::bot_structure_collision::STRUCTURE_WORK_LIMIT + 1];
    let payload = json!({
        "format":"mag_collision_world", "schema_version":1, "coordinate_space":"world",
        "metadata":{"map_name":"synthetic","build":"synthetic","coverage":"provisional",
            "provenance":["synthetic"],"unknowns":[]},
        "instances":[{"id":"dense", "material_index":1,
            "vertices_xyz":[[-1.,0.,-1.],[1.,0.,-1.],[1.,0.,1.]],"triangles":triangles}]
    });
    let mesh = crate::collision::CollisionWorld::from_bytes(
        &serde_json::to_vec(&payload).unwrap(),
        Default::default(),
    )
    .unwrap();
    engine
        .domination_gameplay
        .as_mut()
        .unwrap()
        .state
        .collisions
        .synthetic_structure_mesh(
            0,
            crate::dynamic_collision::Pose::at([100., 3., 100.]),
            mesh,
            None,
        );
    assert!(repair(&mut engine, 200).unwrap().is_empty());
    assert_eq!(
        engine.last_gameplay_denial,
        Some("structural_repair_out_of_range")
    );
    assert!(engine.pending_reward_batch().is_empty());
}
