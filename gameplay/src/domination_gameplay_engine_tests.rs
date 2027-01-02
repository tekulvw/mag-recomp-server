use super::*;
use crate::{acquisition_round::Rules, protocol};
use serde_json::{Value, json};

#[path = "domination_bot_capture_tests.rs"]
mod bot_capture;
#[path = "domination_bot_demolition_tests.rs"]
mod bot_demolition;
#[path = "domination_bot_repair_tests.rs"]
mod bot_repair;
#[path = "domination_structural_repair_tests.rs"]
pub(crate) mod structural_repair;

const FSP: u32 = 203;
const FIRST: u32 = 10;
const NEXT: u32 = 11;

fn test_time(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn fixture() -> (Runtime, ObjectiveWorld, SpawnCatalog, Round) {
    fixture_with_permanent(&[])
}

/// The fixture with the given objective tokens marked as permanent completions.
fn fixture_with_permanent(permanent: &[u32]) -> (Runtime, ObjectiveWorld, SpawnCatalog, Round) {
    let hash = "1".repeat(64);
    let squads: Vec<_> = (0..32)
        .map(|s| {
            json!({"index":s,"team":s/16,"platoon":s%16/4,"squad":s%4,
            "faction":if s>=16 { Some(0) } else { None },"available":[s/16],"default_spawn":s/16})
        })
        .collect();
    let orders: Vec<_> = (0..32)
        .map(|s| {
            json!({"squad_index":s,"team":s/16,"initial_objective_index":65535,
            "authored_objectives":[{"object_index":0,"order":1},{"object_index":1,"order":2}]})
        })
        .collect();
    let source = json!({"level_archive_sha256":hash,"level_clv_sha256":hash}).to_string();
    let spawns = SpawnCatalog::from_json(&json!({
        "format":"mag_spawn_catalog","schema_version":1,"source":source,
        "active":{"map_name":"synthetic","squad_index":0,"default_spawn":0,"available":[0]},
        "match_profile":{"game_type":2,"auto_assign_teams":true,"team_capacity":16,"squad_capacity":1,
            "attacking_faction":1,"has_bunkers":false,"has_objectives":true},
        "maps":[{"name":"synthetic","owner_faction":0,"spawn_count":3,
            "runtime_indices_verified":true,"runtime_indices_basis":"SYNTHETIC slot proof","squads":squads,
            "locations":[
                {"index":0,"token":201,"kind":"insertion","position":{"x":1.,"y":2.,"z":1.}},
                {"index":1,"token":202,"kind":"insertion","position":{"x":2.,"y":2.,"z":1.}},
                {"index":2,"token":FSP,"kind":"on_foot","active":false,"position":{"x":3.,"y":2.,"z":1.}}
            ],
        }],
    }).to_string()).unwrap();
    let startup_raw = json!({
        "schema":"mag_domination_mission_start_requests_v1",
        "status":"ORIGINAL_AUTHORED_AND_STATIC_NATIVE_STARTUP_REQUESTS_BOUND",
        "source":{"authored_metadata_sha256":hash,"native_program_sha256":hash},
        "maps":[{"map_name":"synthetic","source":{"archive_sha256":hash,"clv_sha256":hash},
            "objectives":[
                {"token":"0x0000000a","client_network_index":0,"property_class":"ObjectiveDemolitionStructuralProperties",
                    "property_active":{"value":true},"saved_desired_state":1,"transition_request":1,
                    "current_network_state_after_mission_start":null,"sim_network_index":null},
                {"token":"0x0000000b","client_network_index":1,"property_class":"ObjectiveSecureAndHoldProperties",
                    "property_active":{"value":true},"saved_desired_state":0,"transition_request":0,
                    "current_network_state_after_mission_start":null,"sim_network_index":null}
            ],
        }],
    }).to_string().into_bytes();
    let mut objectives = ObjectiveCatalog::from_json(&json!({
        "format":"mag_retail_objective_catalog","schema_version":1,"application_id":20231,
        "protocol":protocol::ProtocolInfo::RETAIL_PROTOCOL,"game_type":2,"map_name":"synthetic",
        "entity_family":12,"network_type":12,
        "source":{"authored_catalog_sha256":hash,"binding_capture_sha256":hash,
            "startup_proof_sha256":format!("{:x}", Sha256::digest(&startup_raw)),"source_image_sha256":hash,
            "capture_qualification":"native_source_gameplay"},
        "objects":[
            {"token":"0x0000000a","object_index":0,"initial_state":0,"native_class":"structural",
             "demolition":{"owner_team":1,"arm_ms":10,"detonate_ms":30,"defuse_ms":10,
                "can_defuse":true,"activation_score":0,"deactivation_score":0,
                "position":[1.,2.,1.],"trigger_count":1,"maximum_distance_m":5.,
                "distance_policy":"authored_trigger_box","trigger_volumes":[
                    {"centre":[1.,2.,1.],"axes":[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],"half_extents":[1.,1.,1.]}
                ]}},
            {"token":"0x0000000b","object_index":1,"initial_state":0,"native_class":"secure_hold",
             "interaction":{"owner_team":1,"activate_ms":37,"complete_ms":43,"deactivate_ms":47,
                 "can_deactivate":true,"position":[4.,2.,1.],"trigger_count":1,"maximum_distance_m":5.,
                 "distance_policy":"authored_trigger_box","trigger_volumes":[
                     {"centre":[4.,2.,1.],"axes":[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],"half_extents":[1.,1.,1.]}
                 ]}}
        ], "squads":orders,
    }).to_string()).unwrap();
    objectives
        .mark_permanent_completions(permanent.iter().copied())
        .unwrap();
    let objectives = Arc::new(objectives);
    let controller = domination_control::Catalog::from_json(json!({
        "format":"mag_domination_control","schema_version":1,"game_archive_sha256":hash,
        "metadata_sha256":hash,"script_sha256":[hash],
        "maps":[{"name":"synthetic","level_archive_sha256":hash,"level_clv_sha256":hash,
            "bindings":[{"binding_token":77,"entries":[
                {"delay_ms":0,"rules":[{"conditions":[],"commands":[
                    {"kind":"set_state","objective_token":NEXT,"state":"completed","caller":"none"},
                    {"kind":"score_rate","team":1,"amount":1,"frequency_ms":8,"objectives":[]},
                    {"kind":"ability","platoon_token":31,"ability":"sensor","enabled":true}
                ]}]},
                {"delay_ms":5,"rules":[{
                    "conditions":[{"objective_token":NEXT,"state":"completed","equal":true}],
                    "commands":[{"kind":"ability","platoon_token":31,"ability":"sensor","enabled":false}]
                }]}
            ]}],
            "hooks":[{"objective_token":FIRST,"event":"deactivated","binding_token":77,"resolved":true}],
        }],
    }).to_string().as_bytes()).unwrap();
    let full_squads: Vec<_> = (0..32)
        .map(|index| {
            let (points, base) = if index < 16 {
                (vec![201], 201)
            } else {
                (vec![202, FSP], 202)
            };
            json!({"index":index,"points":points,"category_zero":base})
        })
        .collect();
    let fsp_raw = json!({
        "format":"mag_domination_fsp_bindings_v1","metadata_sha256":hash,
        "spawn_catalog_sha256":spawns.source_sha256().unwrap(),"map_name":"synthetic",
        "points":[{"token":201,"index":0,"team":0,"user_class":0},
                  {"token":202,"index":1,"team":1,"user_class":0},
                  {"token":FSP,"index":2,"team":1,"user_class":0}],
        "links":[{"objective_token":FIRST,"spawn_token":FSP,"fsp_type":0}],
        "squads":full_squads,
    })
    .to_string()
    .into_bytes();
    let schedule = json!({
        "schema":"mag_domination_structural_sim_schedule_v1",
        "status":"RETAIL_SIM_SOURCE_ORDER_AND_COMPLETION_PREDICATE_BOUND",
        "retail_elf_sha256":hash,"metadata_sha256":hash,"client_source_bindings_sha256":hash,
        "completed_predicate":[5,7],
        "maps":[{"map":"synthetic","ordered_tokens":["0x0000000a","0x0000000b"]}],
    })
    .to_string();
    let setup = Setup::from_sources(
        objectives.clone(),
        &spawns,
        &controller,
        &startup_raw,
        schedule.as_bytes(),
        &fsp_raw,
    )
    .unwrap();
    let runtime = Runtime::new(Arc::new(setup), NonZeroUsize::new(8).unwrap());
    let world = ObjectiveWorld::new(&objectives);
    let round = Round::new(Rules {
        starting_points: [61, 79],
        major_percent: 36,
        end_delay_ms: 200,
    });
    (runtime, world, spawns, round)
}

#[derive(Default)]
struct Spy {
    calls: Vec<(&'static str, u16)>,
    fail_ability: bool,
    fail_sequence: bool,
    allow_strike_lifecycle: bool,
    precision_trigger: bool,
    allow_callback_actor: bool,
    callback_actors: std::cell::RefCell<Vec<u32>>,
}

impl ExternalEffects for Spy {
    fn prepare_class_prefix(
        &mut self,
        entry: NativeEntry,
        _: &ObjectiveWorld,
        spawns: &SpawnCatalog,
    ) -> Result<(), &'static str> {
        if entry.delta.object_index == 0 && !self.allow_strike_lifecycle {
            assert!(!spawns.point_active(2));
        }
        self.calls.push(("class_prefix", entry.delta.object_index));
        Ok(())
    }

    fn prepare_vehicles(
        &mut self,
        requests: &[VehicleRequest],
        completer: Option<u16>,
    ) -> Result<(), &'static str> {
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].point.token, FSP);
        // The entry's actor (the completing player), if any.
        self.calls.push(("vehicle", completer.unwrap_or(u16::MAX)));
        Ok(())
    }

    fn prepare_class_entry(
        &mut self,
        entry: NativeEntry,
        world: &ObjectiveWorld,
        spawns: &SpawnCatalog,
    ) -> Result<(), &'static str> {
        if !self.allow_strike_lifecycle {
            assert!(spawns.point_active(2));
        }
        assert_eq!(
            world.state(entry.delta.object_index),
            Some(entry.delta.state_actor.state)
        );
        self.calls.push(("class_suffix", entry.delta.object_index));
        Ok(())
    }

    fn prepare_explosion(
        &mut self,
        entry: NativeEntry,
        _: &ObjectiveWorld,
    ) -> Result<(), &'static str> {
        if !self.allow_strike_lifecycle {
            return Err("unexpected_explosion");
        }
        assert_eq!(
            entry.active_trigger_index,
            (!self.precision_trigger).then_some(0)
        );
        self.calls.push(("explosion", entry.delta.object_index));
        Ok(())
    }

    fn prepare_ability(
        &mut self,
        context: Context,
        platoon: u32,
        ability: Ability,
        enabled: bool,
    ) -> Result<(), &'static str> {
        assert_eq!(context.transition.objective_token, FIRST);
        assert_eq!(context.caller_object_id, 0x0c80_0000);
        assert_eq!(platoon, 31);
        assert_eq!(ability, Ability::Sensor);
        self.calls
            .push((if enabled { "immediate" } else { "delayed" }, 0));
        if self.fail_ability {
            Err("synthetic_ability_failure")
        } else {
            Ok(())
        }
    }

    fn callback_actor(&self, id: u32) -> Result<Option<Actor>, &'static str> {
        if !self.allow_callback_actor {
            return Err("unexpected_callback_actor");
        }
        if id & 0xffff_0000 != 0x0380_0000 {
            return Err("unexpected_callback_actor_family");
        }
        self.callback_actors.borrow_mut().push(id);
        Ok(Some(Actor {
            player: id as u16,
            generation: 42,
            team: 0,
        }))
    }

    fn refresh_assignments(
        &mut self,
        entry: NativeEntry,
        _: &ObjectiveCatalog,
        _: &ObjectiveWorld,
        _: &SpawnCatalog,
    ) -> Result<(), &'static str> {
        self.calls.push(("assignment", entry.delta.object_index));
        Ok(())
    }
    fn prepare_sequence(
        &mut self,
        entry: NativeEntry,
        token: u32,
        now: u32,
        _: &ObjectiveWorld,
    ) -> Result<Option<ObjectiveSequenceDelta>, &'static str> {
        assert_eq!(token, FIRST + u32::from(entry.delta.object_index));
        self.calls.push(("sequence", entry.delta.object_index));
        if self.fail_sequence {
            return Err("synthetic_sequence_failure");
        }
        Ok(Some(ObjectiveSequenceDelta {
            object_index: entry.delta.object_index,
            sequence_index: i32::from(entry.delta.object_index) - 1,
            start_time_ms: now,
        }))
    }
}

fn frame<'a>(
    ms: u64,
    world: &'a ObjectiveWorld,
    spawns: &'a SpawnCatalog,
    round: &'a Round,
) -> Frame<'a> {
    Frame {
        now: test_time(ms),
        world,
        spawns,
        round,
    }
}

#[test]
fn staged_mission_uses_committed_entries_and_preserves_qualified_order() {
    let (runtime, world, spawns, round) = fixture();
    let started = runtime
        .stage_mission_start(frame(100, &world, &spawns, &round), Spy::default())
        .unwrap();
    assert_eq!(started.world.state(0), Some(ObjectiveState::Inactive));
    assert!(started.deltas.is_empty());
    let accepted = started
        .runtime
        .stage_objective_update(
            frame(100, &started.world, &started.spawns, &started.round),
            &BTreeMap::new(),
            started.effects,
        )
        .unwrap();
    assert_eq!(accepted.world.state(0), Some(ObjectiveState::Deactivated));
    assert_eq!(accepted.world.state(1), Some(ObjectiveState::Completed));
    assert_eq!(accepted.spawns.default_for_squad(31), Some(2));
    assert_eq!(
        accepted.effects.calls,
        [
            ("class_prefix", 0),
            // No actor: the FSP vehicle hook has no completing player.
            ("vehicle", u16::MAX),
            ("class_suffix", 0),
            ("immediate", 0),
            ("assignment", 0),
            ("sequence", 0),
            // Secure desired Completed from Inactive traverses 1,2,3,7.
            ("class_prefix", 1),
            ("class_suffix", 1),
            ("assignment", 1),
            ("sequence", 1),
            ("class_prefix", 1),
            ("class_suffix", 1),
            ("assignment", 1),
            ("sequence", 1),
            ("class_prefix", 1),
            ("class_suffix", 1),
            ("assignment", 1),
            ("sequence", 1),
            ("class_prefix", 1),
            ("class_suffix", 1),
            ("assignment", 1),
            ("sequence", 1),
        ]
    );
    let profiles = crate::wire_profile::WireProfileCatalog::embedded();
    let profile = profiles.profile(20231).unwrap();
    let packet = accepted.objective_packet(3, 100, profile).unwrap().unwrap();
    let header = crate::replication::ObjectUpdate::decode_with_profile(&packet, profile)
        .unwrap()
        .header;
    assert_eq!(header.object_type_mask, 1 << 12);
    let mut bits = crate::replication::BitReader::with_profile(&packet, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    assert_eq!(bits.read(16), Ok(0));
    for field in 0..11 {
        let present = matches!(field, 2 | 3 | 4 | 6 | 9 | 10);
        assert_eq!(bits.read(1), Ok(u32::from(present)));
        match field {
            2 => {
                assert_eq!(bits.read(8), Ok(ObjectiveState::Deactivated as u32));
                assert_eq!(bits.read(32), Ok(100));
                assert_eq!(bits.read(16), Ok(u32::from(u16::MAX)));
            }
            3 | 4 => assert_eq!(bits.read(32), Ok(0)),
            6 => assert_eq!(bits.read(8), Ok(100)),
            9 => assert_eq!(bits.read(32), Ok(u32::MAX)),
            10 => assert_eq!(bits.read(32), Ok(100)),
            _ => {}
        }
    }
    assert_eq!(accepted.round.points(), round.points());
    let mut clock = accepted.round.clone();
    assert_eq!(clock.update_bleed(109), [None, Some(78)]);

    let too_soon = accepted
        .runtime
        .stage_callback_update(
            frame(104, &accepted.world, &accepted.spawns, &accepted.round),
            Spy::default(),
        )
        .unwrap();
    assert!(too_soon.effects.calls.is_empty());
    let delayed = too_soon
        .runtime
        .stage_callback_update(
            frame(105, &too_soon.world, &too_soon.spawns, &too_soon.round),
            Spy::default(),
        )
        .unwrap();
    assert_eq!(delayed.effects.calls, [("delayed", 0)]);
    let replay = delayed
        .runtime
        .stage_callback_update(
            frame(105, &delayed.world, &delayed.spawns, &delayed.round),
            Spy::default(),
        )
        .unwrap();
    assert!(replay.effects.calls.is_empty());
}

#[test]
fn missing_external_effect_refuses_candidate_without_mutating_initial_authority() {
    let (runtime, world, spawns, round) = fixture();
    let started = runtime
        .stage_mission_start(frame(100, &world, &spawns, &round), Spy::default())
        .unwrap();
    let result = started.runtime.stage_objective_update(
        frame(100, &started.world, &started.spawns, &started.round),
        &BTreeMap::new(),
        Spy {
            fail_ability: true,
            ..Default::default()
        },
    );
    assert_eq!(result.err(), Some("synthetic_ability_failure"));
    assert!(!started.spawns.point_active(2));
    assert_eq!(started.world.state(0), Some(ObjectiveState::Inactive));
    assert_eq!(started.world.state(1), Some(ObjectiveState::Inactive));
    assert_eq!(started.runtime.callbacks.pending_count(), 0);
    let mut clock = started.round.clone();
    assert_eq!(clock.update_bleed(109), [None, None]);

    let retried = started
        .runtime
        .stage_objective_update(
            frame(100, &started.world, &started.spawns, &started.round),
            &BTreeMap::new(),
            Spy::default(),
        )
        .unwrap();
    assert_eq!(retried.world.state(1), Some(ObjectiveState::Completed));
    assert_eq!(retried.runtime.callbacks.pending_count(), 1);
}

#[test]
fn permanent_completion_refuses_the_owner_retake() {
    use ObjectiveInteractionKind::{Deactivate, Nak};
    let (runtime, world, spawns, round) = fixture_with_permanent(&[NEXT]);
    let started = runtime
        .stage_mission_start(frame(100, &world, &spawns, &round), Spy::default())
        .unwrap();
    let root = started
        .runtime
        .stage_objective_update(
            frame(100, &started.world, &started.spawns, &started.round),
            &BTreeMap::new(),
            started.effects,
        )
        .unwrap();
    assert_eq!(root.world.state(1), Some(ObjectiveState::Completed));
    let actor = ObjectiveActor {
        player: 3,
        team: 1,
        generation: 5,
        position: crate::replication::CharacterPosition {
            x: 4.,
            y: 2.,
            z: 1.,
        },
    };
    let refused = root
        .runtime
        .stage_interaction(
            frame(101, &root.world, &root.spawns, &root.round),
            PlayerInteraction {
                request: ObjectiveInteraction {
                    target_object_id: 0x0c80_0001,
                    kind: Deactivate,
                    actor_index: 3,
                    trigger_index: 0,
                },
                actor,
                timer_modifier: 0.,
            },
            Spy::default(),
        )
        .unwrap();
    assert_eq!(refused.reply.kind, Nak);
    assert!(refused.candidate.deltas.is_empty());
    assert_eq!(
        refused.candidate.world.state(1),
        Some(ObjectiveState::Completed)
    );
    // Later updates leave it destroyed: there is no retake window to expire.
    let later = refused
        .candidate
        .runtime
        .stage_objective_update(
            frame(
                5_000,
                &refused.candidate.world,
                &refused.candidate.spawns,
                &refused.candidate.round,
            ),
            &BTreeMap::new(),
            Spy::default(),
        )
        .unwrap();
    assert_eq!(later.world.state(1), Some(ObjectiveState::Completed));
}

#[test]
fn player_start_and_release_commit_synchronously_with_reply_and_provider_guard() {
    use ObjectiveInteractionKind::{Ack, Deactivate, Nak, Release};
    let (runtime, world, spawns, round) = fixture();
    let started = runtime
        .stage_mission_start(frame(100, &world, &spawns, &round), Spy::default())
        .unwrap();
    let root = started
        .runtime
        .stage_objective_update(
            frame(100, &started.world, &started.spawns, &started.round),
            &BTreeMap::new(),
            started.effects,
        )
        .unwrap();
    assert_eq!(root.world.state(0), Some(ObjectiveState::Deactivated));
    assert_eq!(root.world.state(1), Some(ObjectiveState::Completed));
    let actor = ObjectiveActor {
        player: 3,
        team: 1,
        generation: 5,
        position: crate::replication::CharacterPosition {
            x: 4.,
            y: 2.,
            z: 1.,
        },
    };
    let command = |kind, player, trigger| PlayerInteraction {
        request: ObjectiveInteraction {
            target_object_id: 0x0c80_0001,
            kind,
            actor_index: player,
            trigger_index: trigger,
        },
        actor,
        timer_modifier: -0.2,
    };
    let wrong_actor = root
        .runtime
        .stage_interaction(
            frame(101, &root.world, &root.spawns, &root.round),
            command(Deactivate, 99, 0),
            Spy::default(),
        )
        .unwrap();
    assert_eq!(wrong_actor.reply.kind, Nak);
    assert!(wrong_actor.candidate.deltas.is_empty());

    let armed = root
        .runtime
        .stage_interaction(
            frame(101, &root.world, &root.spawns, &root.round),
            command(Deactivate, 3, 0),
            Spy::default(),
        )
        .unwrap();
    assert_eq!(armed.reply.kind, Ack);
    assert_eq!(armed.reply.trigger_index, 0);
    assert_eq!(
        armed.candidate.world.state(1),
        Some(ObjectiveState::Retaking)
    );
    assert_eq!(armed.candidate.deltas.len(), 1);
    assert_eq!(armed.candidate.deltas[0].expiration_time_ms, 101 + 37);
    let timed = root
        .runtime
        .stage_interaction_with_timing(
            frame(101, &root.world, &root.spawns, &root.round),
            command(Deactivate, 3, 0).request,
            actor,
            ActionTimingModifiers {
                secure_and_hold: -0.5,
                demolition: f32::NAN,
                ..Default::default()
            },
            0.0,
            Spy::default(),
        )
        .unwrap();
    assert_eq!(timed.reply.kind, Ack);
    assert_eq!(timed.candidate.deltas[0].expiration_time_ms, 101 + 18);
    assert_eq!(root.world.state(1), Some(ObjectiveState::Completed));
    assert_eq!(armed.candidate.runtime.callbacks.pending_count(), 1);

    let prior = armed.candidate;
    let failed = prior.runtime.stage_interaction(
        frame(102, &prior.world, &prior.spawns, &prior.round),
        command(Release, 3, u8::MAX),
        Spy {
            fail_sequence: true,
            ..Spy::default()
        },
    );
    assert_eq!(failed.err(), Some("synthetic_sequence_failure"));
    assert_eq!(prior.world.state(1), Some(ObjectiveState::Retaking));
    let released = prior
        .runtime
        .stage_interaction(
            frame(102, &prior.world, &prior.spawns, &prior.round),
            command(Release, 3, u8::MAX),
            Spy::default(),
        )
        .unwrap();
    assert_eq!(released.reply.kind, Ack);
    assert_eq!(released.reply.trigger_index, u8::MAX);
    assert_eq!(
        released.candidate.world.state(1),
        Some(ObjectiveState::Completed)
    );
    assert_eq!(
        released.candidate.world.state(0),
        Some(ObjectiveState::Deactivated)
    );
}

#[test]
fn engine_records_startup_before_installing_objective_requests() {
    let (mut runtime, world, spawns, round) = fixture();
    let mut engine = crate::human_kill_reward_tests::fixture();
    engine.objective_world = Some(world);
    engine.spawn_catalog = Some(spawns);
    engine.domination_round = Some(round);
    let original_revision = engine.sequence;
    engine.failed = true;
    assert_eq!(
        engine
            .commit_domination_mission_start(&mut runtime, test_time(1), 0)
            .unwrap_err(),
        "recorder_unavailable"
    );
    assert_eq!(engine.sequence, original_revision);
    assert!(!runtime.started);
    engine.failed = false;
    engine
        .commit_domination_mission_start(&mut runtime, test_time(1), 0)
        .unwrap();
    assert!(runtime.started);
    assert!(engine.sequence > original_revision);
    assert_eq!(
        engine.objective_world.as_ref().unwrap().state(0),
        Some(ObjectiveState::Inactive)
    );
}

#[test]
fn strike_entry_stages_existing_effects_and_progresses_without_a_held_actor() {
    use ObjectiveState::{Activated, Activating, Completed};

    let (runtime, world, spawns, round) = fixture();
    let started = runtime
        .stage_mission_start(frame(100, &world, &spawns, &round), Spy::default())
        .unwrap();
    let mut live = started
        .runtime
        .stage_objective_update(
            frame(100, &started.world, &started.spawns, &started.round),
            &BTreeMap::new(),
            started.effects,
        )
        .unwrap();

    let source = crate::structure_damage::Source {
        player: 3,
        generation: 5,
    };
    let transition = live
        .world
        .activate_destroyed_trigger(0, 0, source, test_time(101), -0.5)
        .unwrap()
        .unwrap();
    let owned_effects = || Spy {
        allow_strike_lifecycle: true,
        ..Spy::default()
    };
    assert_eq!(
        live.runtime
            .stage_objective_update(
                frame(101, &live.world, &live.spawns, &live.round),
                &BTreeMap::new(),
                owned_effects(),
            )
            .err(),
        Some("domination_gameplay_unconsumed_native_entries"),
    );
    assert_eq!(
        live.runtime
            .stage_structure_damage_entries(
                frame(101, &live.world, &live.spawns, &live.round),
                Spy {
                    fail_sequence: true,
                    ..owned_effects()
                },
            )
            .err(),
        Some("synthetic_sequence_failure"),
    );
    let strike = live
        .runtime
        .stage_structure_damage_entries(
            frame(101, &live.world, &live.spawns, &live.round),
            owned_effects(),
        )
        .unwrap();
    assert_eq!(strike.deltas, [transition]);
    assert_eq!(strike.world.state(0), Some(Activating));
    assert_eq!(strike.sequences.len(), 1);
    assert_eq!(
        strike.effects.calls,
        [
            ("class_prefix", 0),
            ("class_suffix", 0),
            ("assignment", 0),
            ("sequence", 0)
        ]
    );
    let empty = strike
        .runtime
        .stage_structure_damage_entries(
            frame(101, &strike.world, &strike.spawns, &strike.round),
            owned_effects(),
        )
        .unwrap();
    assert!(empty.deltas.is_empty());
    assert!(empty.effects.calls.is_empty());

    let armed = empty
        .runtime
        .stage_objective_update(
            frame(106, &empty.world, &empty.spawns, &empty.round),
            &BTreeMap::new(),
            empty.effects,
        )
        .unwrap();
    assert_eq!(armed.world.state(0), Some(Activated));
    assert_eq!(armed.deltas[0].state_actor.actor_index, source.player);
    let completed = armed
        .runtime
        .stage_objective_update(
            frame(136, &armed.world, &armed.spawns, &armed.round),
            &BTreeMap::new(),
            armed.effects,
        )
        .unwrap();
    assert_eq!(completed.world.state(0), Some(Completed));
    assert_eq!(completed.deltas[0].state_actor.actor_index, source.player);
    assert!(completed.effects.calls.contains(&("explosion", 0)));
}

#[test]
fn precision_completion_uses_the_normal_entry_and_rolls_back_on_effect_failure() {
    let (runtime, world, spawns, round) = fixture();
    let started = runtime
        .stage_mission_start(frame(100, &world, &spawns, &round), Spy::default())
        .unwrap();
    let mut live = started
        .runtime
        .stage_objective_update(
            frame(100, &started.world, &started.spawns, &started.round),
            &BTreeMap::new(),
            started.effects,
        )
        .unwrap();
    assert!(
        live.world
            .stage_precision_strike(
                0,
                Some(crate::structure_damage::Source {
                    player: 3,
                    generation: 5
                }),
            )
            .unwrap()
    );

    let spy = |fail_sequence| Spy {
        fail_sequence,
        allow_strike_lifecycle: true,
        precision_trigger: true,
        ..Spy::default()
    };
    let evaluate = |fail_sequence| {
        live.runtime.stage_objective_update(
            frame(101, &live.world, &live.spawns, &live.round),
            &BTreeMap::new(),
            spy(fail_sequence),
        )
    };
    assert_eq!(evaluate(true).err(), Some("synthetic_sequence_failure"));
    assert_eq!(live.world.state(0), Some(ObjectiveState::Deactivated));
    let candidate = evaluate(false).unwrap();
    assert_eq!(candidate.world.state(0), Some(ObjectiveState::Completed));
    assert_eq!(candidate.deltas[0].state_actor.actor_index, 3);
    assert!(!candidate.spawns.point_active(2));
    assert_eq!(candidate.deltas.len(), 1);
    assert_eq!(candidate.sequences.len(), 1);
    assert_eq!(
        candidate.effects.calls,
        [
            ("class_prefix", 0),
            ("class_suffix", 0),
            ("assignment", 0),
            ("sequence", 0),
            ("class_prefix", 0),
            ("class_suffix", 0),
            ("assignment", 0),
            ("sequence", 0),
            ("class_prefix", 0),
            // The completing actor (3) reaches the vehicle hook.
            ("vehicle", 3),
            ("class_suffix", 0),
            ("explosion", 0),
            ("assignment", 0),
            ("sequence", 0),
        ]
    );
}

#[test]
fn manual_tag_uses_the_normal_domination_assignment_refresh() {
    use crate::{
        acquisition_objective_runtime::Assignment, domination_gameplay_effects::OwnedAssignment,
        replication::MatchPhase,
    };
    let (runtime, mut world, spawns, _) = fixture();
    world
        .stage_native_state(0, ObjectiveState::Deactivated, None)
        .unwrap();
    world.tick_native_object(0, test_time(1), &BTreeMap::new());
    let catalog = &runtime.setup.catalog;
    let initial = OwnedAssignment::initial(catalog, 16).unwrap();
    const TARGET: u32 = 0x0100_0004;
    let manual = initial
        .with_manual_tag(16, TARGET, catalog, &world, &spawns, MatchPhase::Playing)
        .unwrap();
    assert_eq!(
        manual.assignment,
        Assignment {
            primary_index: 0,
            tagged_object: TARGET
        }
    );
    let cleared = manual
        .with_manual_tag(16, u32::MAX, catalog, &world, &spawns, MatchPhase::Playing)
        .unwrap();
    assert_eq!(
        cleared.assignment,
        Assignment {
            primary_index: 0,
            tagged_object: u32::MAX
        }
    );
    let skipped = manual
        .with_manual_tag(
            16,
            u32::MAX,
            catalog,
            &world,
            &spawns,
            MatchPhase::EndCountdown,
        )
        .unwrap();
    assert_eq!(skipped.assignment, manual.assignment);
    assert_eq!(skipped.manual_tag, u32::MAX);
}

#[path = "script_objective_actor_tests.rs"]
mod script_actor;

fn objective_packet_rows(packet: &[u8], profile: WireProfile) -> Vec<(u16, u16)> {
    use crate::replication::{BitReader, ObjectUpdate};

    assert!(packet.len() <= 1397);
    let header = ObjectUpdate::decode_with_profile(packet, profile)
        .unwrap()
        .header;
    assert_eq!(header.object_type_mask, 1 << 12);
    let mut bits = BitReader::with_profile(packet, profile);
    bits.position = profile.header_bits();
    let mut rows = Vec::new();
    while bits.read(1).unwrap() != 0 {
        let index = bits.read(16).unwrap() as u16;
        let mut mask = 0;
        for field in 0..11 {
            if bits.read(1).unwrap() == 0 {
                continue;
            }
            mask |= 1 << field;
            match field {
                2 => {
                    bits.read(8).unwrap();
                    bits.read(32).unwrap();
                    bits.read(16).unwrap();
                }
                3 | 4 | 9 | 10 => {
                    bits.read(32).unwrap();
                }
                6 => {
                    bits.read(8).unwrap();
                }
                _ => panic!("unexpected objective field {field}"),
            }
        }
        rows.push((index, mask));
    }
    rows
}

const CONTROL_FIELDS: u16 = (1 << 2) | (1 << 3) | (1 << 4) | (1 << 6);
const SEQUENCE_FIELDS: u16 = (1 << 9) | (1 << 10);

#[test]
fn domination_sequence_only_mission_start_tick_records_before_install_and_retries() {
    let (mut runtime, world, spawns, round) = fixture();
    // Keep the authored Inactive request for the constructor-Inactive SecureHold.
    // The other fixture objective's controller would complete it before its tick.
    Arc::get_mut(&mut runtime.setup)
        .unwrap()
        .startup
        .retain(|&(index, _)| index == 1);
    let mut engine = crate::human_kill_reward_tests::fixture();
    engine.objective_world = Some(world);
    engine.spawn_catalog = Some(spawns);
    engine.domination_round = Some(round);
    engine
        .commit_domination_mission_start(&mut runtime, test_time(100), 0)
        .unwrap();

    let installed = std::cell::Cell::new(0);
    let tick = |engine: &mut crate::Engine<Vec<u8>>, runtime: &mut Runtime, ms| {
        engine.commit_domination_gameplay(
            runtime,
            test_time(ms),
            0,
            BTreeMap::new(),
            |_, _, runtime, frame| {
                let (candidate, effects) = runtime
                    .stage_objective_update(
                        frame,
                        &BTreeMap::new(),
                        Spy {
                            allow_strike_lifecycle: true,
                            ..Spy::default()
                        },
                    )?
                    .detach_effects();
                assert!(candidate.deltas.is_empty());
                if ms == 116 {
                    assert_eq!(
                        candidate.sequences,
                        [ObjectiveSequenceDelta {
                            object_index: 1,
                            sequence_index: 0,
                            start_time_ms: 116,
                        }]
                    );
                    assert_eq!(
                        effects.calls,
                        [
                            ("class_prefix", 1),
                            ("class_suffix", 1),
                            ("assignment", 1),
                            ("sequence", 1),
                        ]
                    );
                } else {
                    assert!(candidate.sequences.is_empty());
                    assert!(effects.calls.is_empty());
                }
                let installed = &installed;
                Ok((
                    candidate,
                    EffectsCommit {
                        audit: Vec::new(),
                        messages: Vec::new(),
                        packets: Vec::new(),
                        install: move |_: &mut crate::Engine<Vec<u8>>| {
                            installed.set(installed.get() + effects.calls.len());
                        },
                    },
                ))
            },
        )
    };

    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.pending_shared.clear();
    }
    let revision = engine.sequence;
    let original_controls = engine
        .objective_world
        .as_ref()
        .unwrap()
        .snapshot(1, 100)
        .objectives;
    engine.failed = true;
    assert_eq!(
        tick(&mut engine, &mut runtime, 116).unwrap_err(),
        "recorder_unavailable"
    );
    assert_eq!(installed.get(), 0);
    assert_eq!(engine.sequence, revision);
    assert_eq!(
        engine
            .objective_world
            .as_ref()
            .unwrap()
            .snapshot(1, 100)
            .objectives,
        original_controls
    );
    assert!(
        engine
            .active
            .iter()
            .chain(engine.peers.values())
            .all(|actor| actor.pending_shared.is_empty())
    );

    engine.failed = false;
    tick(&mut engine, &mut runtime, 116).unwrap();
    assert_eq!(installed.get(), 4);
    let world = engine.objective_world.as_ref().unwrap();
    assert_eq!(world.snapshot(1, 100).objectives, original_controls);
    assert_eq!(world.state(1), Some(ObjectiveState::Inactive));
    for actor in engine.active.iter().chain(engine.peers.values()) {
        assert_eq!(actor.pending_shared.len(), 1);
        let packet = &actor.pending_shared[0];
        assert_eq!(
            objective_packet_rows(packet, engine.wire_profile),
            [(1, SEQUENCE_FIELDS)]
        );
        let mut bits = crate::replication::BitReader::with_profile(packet, engine.wire_profile);
        bits.position = engine.wire_profile.header_bits() + 1 + 16 + 10;
        assert_eq!(bits.read(32), Ok(0));
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(32), Ok(116));
    }
    tick(&mut engine, &mut runtime, 132).unwrap();
    assert_eq!(installed.get(), 4);
    assert!(
        engine
            .active
            .iter()
            .chain(engine.peers.values())
            .all(|actor| actor.pending_shared.len() == 1)
    );
}

#[test]
fn domination_sequence_publication_keeps_linked_rows_across_control_chunk_boundaries() {
    let (runtime, world, spawns, round) = fixture();
    let mut candidate = runtime
        .candidate(&frame(116, &world, &spawns, &round), ())
        .unwrap();
    candidate.deltas = (1..=50)
        .map(|slot| ObjectiveControlDelta {
            object_index: slot * 2,
            state_actor: crate::replication::ObjectiveStateActor {
                state: ObjectiveState::Deactivated,
                actor_index: u16::MAX,
                change_time_ms: 116,
            },
            expiration_time_ms: 0,
            deactivation_time_ms: 0,
            health_percent: 100,
        })
        .collect();
    candidate.sequences = (1..=101)
        .map(|index| ObjectiveSequenceDelta {
            object_index: index,
            sequence_index: 0,
            start_time_ms: 116,
        })
        .collect();

    let profile = crate::wire_profile::WireProfileCatalog::embedded()
        .profile(20231)
        .unwrap();
    let packets = candidate.objective_packets(116, profile).unwrap();
    let rows: Vec<_> = packets
        .iter()
        .map(|packet| objective_packet_rows(packet, profile))
        .collect();
    assert_eq!(rows.iter().map(Vec::len).collect::<Vec<_>>(), [48, 2, 51]);
    assert_eq!(
        rows[0],
        (1..=48)
            .map(|slot| (slot * 2, CONTROL_FIELDS | SEQUENCE_FIELDS))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        rows[1],
        [
            (98, CONTROL_FIELDS | SEQUENCE_FIELDS),
            (100, CONTROL_FIELDS | SEQUENCE_FIELDS)
        ]
    );
    assert_eq!(
        rows[2],
        (1..=101)
            .step_by(2)
            .map(|index| (index, SEQUENCE_FIELDS))
            .collect::<Vec<_>>()
    );

    // Cross-partition ordering and invalid values still reject the candidate.
    candidate.sequences.swap(0, 1);
    assert_eq!(
        candidate.objective_packets(116, profile).unwrap_err(),
        "invalid_objective_sequence_links"
    );
    candidate.sequences.swap(0, 1);
    candidate.sequences[1].sequence_index = -2;
    assert_eq!(
        candidate.objective_packets(116, profile).unwrap_err(),
        "invalid_objective_sequence_links"
    );
    candidate.sequences[1].sequence_index = 0;
    candidate.sequences[1].object_index = 1;
    assert_eq!(
        candidate.objective_packets(116, profile).unwrap_err(),
        "invalid_objective_sequence_links"
    );
    candidate.sequences[1].object_index = 2;
    candidate.deltas[48].object_index = candidate.deltas[47].object_index;
    assert_eq!(
        candidate.objective_packets(116, profile).unwrap_err(),
        "invalid_objective_control_delta"
    );
}

#[test]
fn domination_sequence_only_publication_respects_sequence_packet_bounds() {
    let (runtime, world, spawns, round) = fixture();
    let mut candidate = runtime
        .candidate(&frame(116, &world, &spawns, &round), ())
        .unwrap();
    candidate.sequences = (0..128)
        .map(|index| ObjectiveSequenceDelta {
            object_index: index,
            sequence_index: 0,
            start_time_ms: 116,
        })
        .collect();
    let profile = crate::wire_profile::WireProfileCatalog::embedded()
        .profile(20231)
        .unwrap();
    let packets = candidate.objective_packets(116, profile).unwrap();
    assert_eq!(packets.len(), 2);
    assert_eq!(
        objective_packet_rows(&packets[0], profile),
        (0..96)
            .map(|index| (index, SEQUENCE_FIELDS))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        objective_packet_rows(&packets[1], profile),
        (96..128)
            .map(|index| (index, SEQUENCE_FIELDS))
            .collect::<Vec<_>>()
    );
    candidate.sequences[127].object_index = 128;
    assert_eq!(
        candidate.objective_packets(116, profile).unwrap_err(),
        "invalid_objective_sequence_links"
    );
}

const BAKU: &str = "mag_baku_final";
const BAKU_LEVEL: &str = "d65df6f53bc824f574de5cd6be8abebe4bd552547ab2b3b8d0206fcaeead55d8";
const BAKU_CLV: &str = "be77631333ceb10beb67c8a8145b8cc902cbece3a75a35ef1ce68b502dd3247a";

/// A synthetic 2.12 census objective layer for two Baku objectives: an
/// active Structural point (authored initial state 1) that starts
/// Deactivated and an active SecureAndHold point (authored 0) that stays
/// Inactive.
fn census_layer(metadata: &str) -> Value {
    json!({
        "format":"mag_v212_objective_slot_bindings","schema_version":1,"map_name":BAKU,
        "row":{"mode":"domination"},"client_entity_family":13,
        "source":{"engine_sha256":crate::retail_build::V212.engine,"census_sha256":["c".repeat(64)],
            "authored_sha256":{"domination_metadata":[metadata]},
            "joiner":"tools/extraction/join-v212-pool-census.py","qualification":"v212_pool_census"},
        "objects":[
            {"token":"0x0000000a","object_index":0,"packed_id":"0x0d800000","class":"ClientObjectiveDemolitionStructural","triggers":[]},
            {"token":"0x0000000b","object_index":1,"packed_id":"0x0d800001","class":"ClientObjectiveSecureAndHold","triggers":[]}
        ],
        "unbound_authored_tokens":[],"unauthored_entries":[],
        "ordered_tokens":["0x0000000a","0x0000000b"],
        "startup":{"desired_mapping":{"0":0,"1":1},"initializer_network_state_request":null,
            "observed":[
                {"token":"0x0000000a","object_index":0,"authored_initial_state":1,"authored_active":true,
                    "level_loaded_state":0,"mission_started_state":1},
                {"token":"0x0000000b","object_index":1,"authored_initial_state":0,"authored_active":true,
                    "level_loaded_state":0,"mission_started_state":0}
            ],"late_changes":null}
    })
}

/// Domination setup from a census-bound 2.12 catalog whose binding capture
/// and startup proof are `layer`, on the level `(archive, clv)`.
fn census_setup(layer: &Value, level: (&str, &str)) -> Result<Setup, &'static str> {
    census_setup_with_schedule(layer, level, |_| {})
}

/// As [`census_setup`], with the Sim schedule changed by `edit` first.
fn census_setup_with_schedule(
    layer: &Value,
    level: (&str, &str),
    edit: impl Fn(&mut Value),
) -> Result<Setup, &'static str> {
    let engine = crate::retail_build::V212.engine;
    let metadata = "1".repeat(64);
    let layer_raw = layer.to_string().into_bytes();
    let census = format!("{:x}", Sha256::digest(&layer_raw));
    let squads: Vec<_> = (0..32)
        .map(|s| {
            json!({"index":s,"team":s/16,"platoon":s%16/4,"squad":s%4,
            "faction":if s>=16 { Some(0) } else { None },"available":[s/16],"default_spawn":s/16})
        })
        .collect();
    let orders: Vec<_> = (0..32)
        .map(|s| {
            json!({"squad_index":s,"team":s/16,"initial_objective_index":65535,
            "authored_objectives":[{"object_index":0,"order":1},{"object_index":1,"order":2}]})
        })
        .collect();
    let source = json!({"level_archive_sha256":level.0,"level_clv_sha256":level.1}).to_string();
    let spawns = SpawnCatalog::from_json(&json!({
        "format":"mag_spawn_catalog","schema_version":1,"source":source,
        "active":{"map_name":BAKU,"squad_index":0,"default_spawn":0,"available":[0]},
        "match_profile":{"game_type":2,"auto_assign_teams":true,"team_capacity":16,"squad_capacity":1,
            "attacking_faction":1,"has_bunkers":false,"has_objectives":true},
        "maps":[{"name":BAKU,"owner_faction":0,"spawn_count":2,
            "runtime_indices_verified":true,"runtime_indices_basis":"SYNTHETIC slot proof","squads":squads,
            "locations":[
                {"index":0,"token":201,"kind":"insertion","position":{"x":1.,"y":2.,"z":1.}},
                {"index":1,"token":202,"kind":"insertion","position":{"x":2.,"y":2.,"z":1.}}
            ],
        }],
    }).to_string()).unwrap();
    let catalog = Arc::new(ObjectiveCatalog::from_json(&json!({
        "format":"mag_retail_objective_catalog","schema_version":1,"application_id":20231,
        "protocol":protocol::ProtocolInfo::RETAIL_PROTOCOL,"game_type":2,"map_name":BAKU,
        "entity_family":12,"network_type":12,
        "source":{"authored_catalog_sha256":metadata,"binding_capture_sha256":census,
            "startup_proof_sha256":census,"source_image_sha256":engine,
            "capture_qualification":"v212_pool_census"},
        "objects":[
            {"token":"0x0000000a","object_index":0,"initial_state":0,"native_class":"structural"},
            {"token":"0x0000000b","object_index":1,"initial_state":0,"native_class":"secure_hold"}
        ], "squads":orders,
    }).to_string()).unwrap());
    let controller = domination_control::Catalog::from_json(json!({
        "format":"mag_domination_control","schema_version":1,"game_archive_sha256":"2".repeat(64),
        "metadata_sha256":metadata,"script_sha256":["2".repeat(64)],
        "maps":[{"name":BAKU,"level_archive_sha256":level.0,"level_clv_sha256":level.1,
            "bindings":[{"binding_token":77,"entries":[{"delay_ms":0,"rules":[{"conditions":[],
                "commands":[{"kind":"set_state","objective_token":NEXT,"state":"completed","caller":"none"}]}]}]}],
            "hooks":[{"objective_token":FIRST,"event":"deactivated","binding_token":77,"resolved":true}]}],
    }).to_string().as_bytes()).unwrap();
    let full_squads: Vec<_> = (0..32)
        .map(|index| {
            let base = if index < 16 { 201 } else { 202 };
            json!({"index":index,"points":[base],"category_zero":base})
        })
        .collect();
    let fsp_raw = json!({
        "format":"mag_domination_fsp_bindings_v1","metadata_sha256":metadata,
        "spawn_catalog_sha256":spawns.source_sha256().unwrap(),"map_name":BAKU,
        "points":[{"token":201,"index":0,"team":0,"user_class":0},
                  {"token":202,"index":1,"team":1,"user_class":0}],
        "links":[],"squads":full_squads,
    })
    .to_string()
    .into_bytes();
    let mut schedule = json!({
        "schema":"mag_domination_structural_sim_schedule_v1",
        "status":"RETAIL_SIM_SOURCE_ORDER_AND_COMPLETION_PREDICATE_BOUND",
        "retail_elf_sha256":engine,"metadata_sha256":metadata,"client_source_bindings_sha256":census,
        "completed_predicate":[5,7],
        "maps":[{"map":BAKU,"ordered_tokens":["0x0000000a","0x0000000b"]}],
    });
    edit(&mut schedule);
    let schedule = schedule.to_string();
    Setup::from_sources(
        catalog,
        &spawns,
        &controller,
        &layer_raw,
        schedule.as_bytes(),
        &fsp_raw,
    )
}

/// The 2.12 Sim schedule producer
/// (`tools/extraction/project-retail-v212-domination-sim-schedule.py`) writes
/// one schedule per census row: the 2.12 engine, the 2.12 metadata and the
/// census objective layer the catalog is bound by, with its own provenance
/// blocks beside the fields the worker reads.
#[test]
fn census_bound_setup_takes_the_sim_order_from_a_v212_schedule_of_the_same_layer() {
    let metadata = "1".repeat(64);
    let level = (BAKU_LEVEL, BAKU_CLV);
    let setup = census_setup_with_schedule(&census_layer(&metadata), level, |schedule| {
        schedule["source_set"] = json!("retail-v2.12");
        schedule["order"] = json!({"basis":"v212_tick_walk_ascending_slot"});
        schedule["engine"] = json!({"completed_predicate":{"states":[5,7]}});
    })
    .unwrap();
    assert_eq!(setup.update_order, vec![0, 1]);
    let refused = |field: &str, value: Value| {
        census_setup_with_schedule(&census_layer(&metadata), level, |schedule| {
            schedule[field] = value.clone();
        })
        .err()
        .unwrap()
    };
    // Another engine (the v1.0 one), metadata or census layer is not this catalog's source.
    for (field, value) in [
        ("retail_elf_sha256", json!(crate::retail_build::V1.engine)),
        ("metadata_sha256", json!("2".repeat(64))),
        ("client_source_bindings_sha256", json!("e".repeat(64))),
        ("completed_predicate", json!([5, 8])),
    ] {
        assert_eq!(
            refused(field, value),
            "domination_gameplay_sim_source_mismatch",
            "{field}"
        );
    }
    assert_eq!(
        refused(
            "maps",
            json!([{"map":BAKU,"ordered_tokens":["0x0000000b","0x0000000a"]}])
        ),
        "domination_gameplay_sim_client_slot_mismatch"
    );
}

#[test]
fn census_startup_supplies_the_mission_start_requests_on_the_v212_level() {
    let metadata = "1".repeat(64);
    let setup = census_setup(&census_layer(&metadata), (BAKU_LEVEL, BAKU_CLV)).unwrap();
    assert_eq!(
        setup.startup,
        vec![
            (0, ObjectiveState::Deactivated),
            (1, ObjectiveState::Inactive)
        ]
    );
    assert_eq!(setup.classes_by_index[&0], NativeClass::Structural);
    assert_eq!(setup.classes_by_index[&1], NativeClass::SecureHold);
    // An authored-inactive objective that stays put gets no request.
    let mut inactive = census_layer(&metadata);
    inactive["startup"]["observed"][1]["authored_active"] = json!(false);
    let setup = census_setup(&inactive, (BAKU_LEVEL, BAKU_CLV)).unwrap();
    assert_eq!(setup.startup, vec![(0, ObjectiveState::Deactivated)]);
}

#[test]
fn census_startup_refuses_foreign_levels_layers_and_unexplained_states() {
    let metadata = "1".repeat(64);
    let level = (BAKU_LEVEL, BAKU_CLV);
    let refused = |layer: &Value, level| census_setup(layer, level).err().unwrap();
    // Not the map's pinned 2.12 level.
    let other = "3".repeat(64);
    assert_eq!(
        refused(&census_layer(&metadata), (&other, BAKU_CLV)),
        "domination_gameplay_source_mismatch"
    );
    assert_eq!(
        refused(&census_layer(&metadata), (BAKU_LEVEL, &other)),
        "domination_gameplay_source_mismatch"
    );
    for (pointer, value) in [
        ("/format", json!("mag_v212_spawn_pool_bindings")),
        ("/map_name", json!("mag_canal_final")),
        ("/client_entity_family", json!(12)),
        (
            "/source/engine_sha256",
            json!(crate::retail_build::V1.engine),
        ),
        ("/source/qualification", json!("native_source_gameplay")),
        (
            "/source/authored_sha256/domination_metadata",
            json!(["4".repeat(64)]),
        ),
    ] {
        let mut layer = census_layer(&metadata);
        *layer.pointer_mut(pointer).unwrap() = value;
        assert_eq!(
            refused(&layer, level),
            "domination_gameplay_source_mismatch",
            "{pointer}"
        );
    }
    let mut no_startup = census_layer(&metadata);
    no_startup["startup"] = Value::Null;
    assert_eq!(
        refused(&no_startup, level),
        "domination_gameplay_census_startup_missing"
    );
    let mut moved = census_layer(&metadata);
    moved["objects"][1]["object_index"] = json!(2);
    assert_eq!(
        refused(&moved, level),
        "domination_gameplay_startup_inventory_mismatch"
    );
    let mut partial = census_layer(&metadata);
    partial["startup"]["observed"].as_array_mut().unwrap().pop();
    assert_eq!(
        refused(&partial, level),
        "domination_gameplay_startup_inventory_mismatch"
    );
    for (field, value, error) in [
        (
            "authored_active",
            Value::Null,
            "domination_gameplay_census_startup_active_unobserved",
        ),
        (
            "level_loaded_state",
            json!(1),
            "domination_gameplay_startup_binding_mismatch",
        ),
        (
            "mission_started_state",
            json!(7),
            "domination_gameplay_startup_binding_mismatch",
        ),
    ] {
        let mut layer = census_layer(&metadata);
        layer["startup"]["observed"][0][field] = value;
        assert_eq!(refused(&layer, level), error, "{field}");
    }
    // 2.12's Neutral state (13) is no startup request the engine supports.
    let mut neutral = census_layer(&metadata);
    neutral["startup"]["observed"][0]["authored_initial_state"] = Value::Null;
    neutral["startup"]["observed"][0]["mission_started_state"] = json!(13);
    assert_eq!(
        refused(&neutral, level),
        "domination_gameplay_unsupported_startup_state"
    );
    let mut inactive_moved = census_layer(&metadata);
    inactive_moved["startup"]["observed"][0]["authored_active"] = json!(false);
    assert_eq!(
        refused(&inactive_moved, level),
        "domination_gameplay_census_inactive_startup_moved"
    );
}
